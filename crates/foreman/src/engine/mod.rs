//! 巡查：把資料檔裡還沒做完的要做的事一筆筆領出來，交給該做的人。
//!
//! - 叫 AI 做某一格、叫停：交給 `Hand`（做工人的那一塊）；它回「做完了」才標做完，「還不行」留著下一輪再交。
//! - 叫程式做某一格：巡查自己做（`program.rs`），先查外面做過沒才做，再把結果送給資料檔。
//! - 開子工作：照清單讀表（啟動時給的放表資料夾裡的 `<表名>.toml`）、凍結，整批交給資料檔一次開好，
//!   連這一筆標做完同一筆寫入。有一件開不成就一件都不開，送「沒做完」讓大工作停下等你，原因寫第幾件。
//! - 叫停：先放棄那一次執行開的、還沒結束的子工作（孫工作靠子工作自己那筆叫停，下一輪處理），都放完才交給 `Hand`。
//! - 推大工作往下走：要做的事那一圈之後，在等子工作、而且那一批全結束的，送「子工作都結束了」。
//!
//! 刻意這樣，改之前先讀：
//! - 領之前比執行編號：表裡的列是「當時算出來該做的」，工作之後被取消、換了執行編號，舊的那列還在。
//!   對不上就不做、直接標做完；叫停例外，照做。這樣在任何兩個步驟中間被砍掉重開，都接得上。
//! - 每一筆各自處理、出錯只跳過那一筆：一件工作壞了不會讓其他工作停住；讀不回來的工作不送任何事
//!   （送了也會被拒，每秒失敗一次），交給「要不要你出手」顯示成讀不出來。
//! - 領「叫 AI／程式做某一格」不另外判 `place::may_go`：能領到的都對得上現在的執行編號，在跑的工作
//!   資料檔保證在本週、按過開始（觸發器擋）；移出本週會換掉執行編號，比編號那一步就擋掉。
//!   開子工作、推大工作往下走要判：等子工作的大工作移出本週，狀態與執行編號都不變，比編號擋不到。
//!   資料檔那邊也擋（`store/apply.rs` 的 `walk`、`store/writer.rs` 的 `open_children`），這裡判只是省一次被拒。
//! - 這一輪自己寫進去的新要做的事，下一輪才領（清單在開頭列一次）。
//! - 重試不設上限：資料檔的 Db／Io 錯、外面出錯留著下一輪再來，重試只是再讀一次檔，不會做出東西；
//!   一直失敗會一直出現在 `Report.errors`。只有寫入的執行緒已經結束（`Closed`）時整輪停下、回 `Err`。

pub mod outside;
pub mod program;

use crate::cmd_table::read_under;
use crate::store::read::{Reader, WaitingParent};
use crate::store::writer::Handle;
use crate::store::{
    Act, Actor, Applied, EffectId, EffectRow, JobId, Millis, Move, MoveAct, NewChild, OpenChildren,
    Opened, Read, StoreError, Words,
};
use foreman_core::decide::{self, ChildSpec, Effect, Event, Refusal, Status};
use foreman_core::place;
use foreman_core::snapshot;
use foreman_core::table::{self, Body, FileError};
use outside::Outside;
use std::collections::BTreeSet;
use std::path::PathBuf;

/// 資料檔的寫入（正式是 `store::writer::Handle`；測試包一層，讓它在某一刻「死掉」）。
pub trait Store {
    fn apply(&self, act: Act) -> Result<Applied, StoreError>;
    fn mark_done(&self, effect: EffectId) -> Result<(), StoreError>;
    fn open_children(&self, req: OpenChildren) -> Result<Opened, StoreError>;
    fn move_job(&self, act: MoveAct) -> Result<Applied, StoreError>;
}

impl Store for Handle {
    fn apply(&self, act: Act) -> Result<Applied, StoreError> {
        Handle::apply(self, act)
    }
    fn mark_done(&self, effect: EffectId) -> Result<(), StoreError> {
        Handle::mark_done(self, effect)
    }
    fn open_children(&self, req: OpenChildren) -> Result<Opened, StoreError> {
        Handle::open_children(self, req)
    }
    fn move_job(&self, act: MoveAct) -> Result<Applied, StoreError> {
        Handle::move_job(self, act)
    }
}

/// AI 格子與叫停交給誰。
pub trait Hand {
    /// 叫 AI 做第 `step` 格。同一個執行編號可能交好幾次（回 `NotYet` 之後；回 `Done` 後還沒標做完就被砍），
    /// 交第二次不能起第二個。
    fn start(&mut self, now: Millis, job: JobId, step: usize, run: u64, entry: u32) -> Dispatch;
    /// 叫停帶這個編號的。會收到從沒交給它起過的編號（程式格子沒做完、取消時一律發叫停）：沒起過就回 `Done`。
    fn stop(&mut self, now: Millis, job: JobId, run: u64) -> Dispatch;
    /// 每一輪最後叫一次（收結果、看工人活不活，是它自己的事）。它自己的報告由 `Engine::hand` 拿。
    fn tick(&mut self, now: Millis);
}

/// 交出去的結果。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Dispatch {
    /// 交出去了（或叫停了）：這筆標做完。
    Done,
    /// 還不行：留著，下一輪再交。
    NotYet,
}

/// 沒有做工人的那一塊時用：AI 格子那筆一直留著，叫停一律算停了（沒有工人就沒東西要停）。
pub struct NoHand;

impl Hand for NoHand {
    fn start(&mut self, _: Millis, _: JobId, _: usize, _: u64, _: u32) -> Dispatch {
        Dispatch::NotYet
    }
    fn stop(&mut self, _: Millis, _: JobId, _: u64) -> Dispatch {
        Dispatch::Done
    }
    fn tick(&mut self, _: Millis) {}
}

/// 一輪巡查做了什麼。
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Report {
    /// 做了、標做完的筆數。
    pub done: u32,
    /// 不該再做（工作結束了、換了執行編號）、直接標做完的筆數。
    pub stale: u32,
    /// 交出去回「還不行」、或大工作不在本週先不開的子工作，留著的筆數。
    pub not_yet: u32,
    /// 放著不理的筆數（重送結果不會變的錯；重開程式後會再試一次）。
    pub parked: u32,
    /// 讀不回來、這一輪跳過的工作。
    pub unreadable: Vec<JobId>,
    /// 這一輪遇到的錯，一筆一句。
    pub errors: Vec<String>,
    /// 子工作都結束、推往下走的大工作件數。
    pub pushed: u32,
}

/// 一筆處理完的去向。
enum Outcome {
    Done,
    Stale,
    NotYet,
    /// 重送結果不會變：記在記憶體裡，之後每輪跳過，不標做完（留給人看）。
    Park(String),
    /// 讀不回來的工作：這一輪跳過，下一輪照樣跳過。
    Unreadable(JobId),
    /// 可能是暫時的錯：留著下一輪再來。
    Retry(String),
}

pub struct Engine<S: Store, H: Hand, O: Outside> {
    store: S,
    reader: Reader,
    hand: H,
    outside: O,
    /// 放步驟表的資料夾：子工作清單寫表名 `x`，就讀這裡的 `x.toml`。
    tables: PathBuf,
    parked: BTreeSet<EffectId>,
    /// 推往下走時遇到重送結果不會變的錯的（工作, 執行編號）：同一次執行不再推，重開程式後再試一次。
    no_push: BTreeSet<(JobId, u64)>,
}

impl<S: Store, H: Hand, O: Outside> Engine<S, H, O> {
    pub fn new(store: S, reader: Reader, hand: H, outside: O, tables: PathBuf) -> Self {
        Engine {
            store,
            reader,
            hand,
            outside,
            tables,
            parked: BTreeSet::new(),
            no_push: BTreeSet::new(),
        }
    }

    /// 拿 hand 本身（看它自己的報告）。
    pub fn hand(&self) -> &H {
        &self.hand
    }

    /// 一輪巡查。時間由叫它的一方傳（測試傳固定的）。只有寫入的執行緒已經結束（`Closed`）回 `Err`。
    pub fn tick(&mut self, now: Millis) -> Result<Report, StoreError> {
        let mut report = Report::default();
        let rows = match self.reader.open_effects() {
            Ok(rows) => rows,
            Err(e) => {
                report.errors.push(format!("列不出要做的事：{e}"));
                Vec::new()
            }
        };
        for row in rows {
            if self.parked.contains(&row.id) {
                report.parked += 1;
                continue;
            }
            let outcome = match self.claim(now, &row) {
                Ok(o) => o,
                Err(StoreError::Closed) => return Err(StoreError::Closed),
                Err(e) => Outcome::Retry(e.to_string()),
            };
            let say = |why: &str| format!("第 {} 筆（工作 {}）：{why}", row.id, row.job);
            match outcome {
                Outcome::Done | Outcome::Stale => {
                    match self.store.mark_done(row.id) {
                        Ok(()) if matches!(outcome, Outcome::Done) => report.done += 1,
                        Ok(()) => report.stale += 1,
                        Err(StoreError::Closed) => return Err(StoreError::Closed),
                        // 列出之後那一列不見了（只有繞過程式刪資料才會）：不再理它。
                        Err(e @ StoreError::NoSuchEffect(_)) => {
                            self.parked.insert(row.id);
                            report.errors.push(say(&e.to_string()));
                        }
                        // 下一輪會再做一次這一筆再標：程式格子靠先查不重做，交給 hand 的靠它的約定。
                        Err(e) => report.errors.push(say(&format!("標不了做完：{e}"))),
                    }
                }
                Outcome::NotYet => report.not_yet += 1,
                Outcome::Park(why) => {
                    self.parked.insert(row.id);
                    report.parked += 1;
                    report.errors.push(say(&why));
                }
                Outcome::Unreadable(job) => {
                    if !report.unreadable.contains(&job) {
                        report.unreadable.push(job);
                    }
                }
                Outcome::Retry(why) => report.errors.push(say(&why)),
            }
        }
        match self.reader.waiting_parents() {
            Ok(parents) => {
                for p in parents {
                    self.push(&p, &mut report)?;
                }
            }
            Err(e) => report.errors.push(format!("列不出等子工作的工作：{e}")),
        }
        self.hand.tick(now);
        Ok(report)
    }

    /// 大工作那一批子工作都結束了、能往下走，就送「子工作都結束了」。只有 `Closed` 回 `Err`。
    fn push(&mut self, p: &WaitingParent, report: &mut Report) -> Result<(), StoreError> {
        if p.total == 0 || p.open > 0 || !place::may_go(p.place, p.started) {
            return Ok(());
        }
        if self.no_push.contains(&(p.job, p.run)) {
            return Ok(());
        }
        let act = Act {
            job: p.job,
            event: Event::ChildrenDone {
                run: p.run,
                cancelled: p.cancelled,
            },
            actor: Actor::Program,
        };
        let say = |why: &str| format!("推工作 {} 往下走：{why}", p.job);
        match self.store.apply(act) {
            Ok(_) => report.pushed += 1,
            // 列出之後被取消、換了編號、移出本週：下一輪再看。
            Err(StoreError::Refused(
                Refusal::StaleRun { .. } | Refusal::Finished | Refusal::NotNow,
            )) => {}
            Err(
                StoreError::BadState { .. }
                | StoreError::BadSnapshot(_)
                | StoreError::NoSuchSnapshot(_),
            ) => {
                if !report.unreadable.contains(&p.job) {
                    report.unreadable.push(p.job);
                }
            }
            Err(e @ (StoreError::Db(_) | StoreError::Io(_))) => {
                report.errors.push(say(&e.to_string()))
            }
            Err(StoreError::Closed) => return Err(StoreError::Closed),
            // 重送結果不會變（例如表跟工作對不上）：同一次執行不再推。
            Err(e) => {
                self.no_push.insert((p.job, p.run));
                report.errors.push(say(&e.to_string()));
            }
        }
        Ok(())
    }

    /// 處理一筆，回它的去向。外層的 `Err` 只有讀資料檔本身出錯（下一輪再來）與 `Closed`。
    fn claim(&mut self, now: Millis, row: &EffectRow) -> Result<Outcome, StoreError> {
        let effect = match &row.effect {
            Ok(e) => e,
            // 檔被繞過程式改壞：不標做完，留著給人看。
            Err(why) => return Ok(Outcome::Retry(format!("讀不懂：{why}"))),
        };
        // 現在該是什麼狀態，這筆才還要做。
        let (step, run, entry, expect) = match *effect {
            // 叫停不管工作現在怎樣都照做，不讀工作（讀不回來的工作也照交）。
            // 先放棄那一次執行開的、還沒結束的子工作，都放完才交給 hand。
            Effect::Stop { run, .. } => {
                if let Some(o) = self.drop_children(row.job, run)? {
                    return Ok(o);
                }
                return Ok(match self.hand.stop(now, row.job, run) {
                    Dispatch::Done => Outcome::Done,
                    Dispatch::NotYet => Outcome::NotYet,
                });
            }
            Effect::Run { step, run, entry } => (step, run, entry, Status::Running { step, run }),
            Effect::OpenChildren {
                step, run, entry, ..
            } => (step, run, entry, Status::WaitingChildren { step, run }),
        };
        let readable = match self.reader.job(row.job)? {
            None => return Ok(Outcome::Park(format!("沒有工作 {}", row.job))),
            Some(Read::Unreadable(u)) => return Ok(Outcome::Unreadable(u.id)),
            Some(Read::Ok(r)) => r,
        };
        // 領之前比執行編號（要在用到表之前：做完、取消的工作讀回來沒有表）。
        if readable.row.job.status != expect {
            return Ok(Outcome::Stale);
        }
        if let Effect::OpenChildren { children, .. } = effect {
            // 大工作移出本週不換編號，比編號擋不到，要問去處。
            if !place::may_go(readable.row.place, readable.row.started) {
                return Ok(Outcome::NotYet);
            }
            return self.open_children(row, run, children);
        }
        let body = readable
            .table
            .as_ref()
            .and_then(|t| t.steps.get(step))
            .map(|s| &s.body);
        let (action, script) = match body {
            Some(Body::Ai { .. }) => {
                return Ok(match self.hand.start(now, row.job, step, run, entry) {
                    Dispatch::Done => Outcome::Done,
                    Dispatch::NotYet => Outcome::NotYet,
                });
            }
            Some(Body::Program { action, script, .. }) => (action.clone(), script.clone()),
            _ => return Ok(Outcome::Park(format!("第 {step} 格不是 AI 或程式格子"))),
        };
        // 腳本的內容在凍結裡（開工作那一刻讀的），不重讀檔。
        let files = match &script {
            None => None,
            Some(_) => match self.reader.frozen(&readable.row.fingerprint) {
                Ok(f) => Some(f.files),
                Err(StoreError::Db(e)) => return Ok(Outcome::Retry(e)),
                Err(_) => return Ok(Outcome::Unreadable(row.job)),
            },
        };
        let script = match (&script, &files) {
            (Some(path), Some(files)) => match files.get(path) {
                Some(text) => Some(program::Script { path, text }),
                None => return Ok(Outcome::Park(format!("凍結裡沒有腳本 {path}"))),
            },
            _ => None,
        };
        let event = match program::run(
            &mut self.outside,
            &action,
            row.job,
            step,
            run,
            entry,
            script,
        ) {
            Ok(e) => e,
            Err(why) => return Ok(Outcome::Retry(format!("對外動作出錯：{why}"))),
        };
        self.send(row.job, event)
    }

    /// 程式送一件事給資料檔，照結果分去向。
    fn send(&self, job: JobId, event: Event) -> Result<Outcome, StoreError> {
        let act = Act {
            job,
            event,
            actor: Actor::Program,
        };
        Ok(match self.store.apply(act) {
            Ok(_) => Outcome::Done,
            // 列出之後工作被取消、換了編號：這筆本來就不該做了。
            Err(StoreError::Refused(
                Refusal::StaleRun { .. } | Refusal::Finished | Refusal::NotNow,
            )) => Outcome::Stale,
            Err(
                StoreError::BadState { .. }
                | StoreError::BadSnapshot(_)
                | StoreError::NoSuchSnapshot(_),
            ) => Outcome::Unreadable(job),
            Err(e @ (StoreError::Db(_) | StoreError::Io(_))) => Outcome::Retry(e.to_string()),
            Err(StoreError::Closed) => return Err(StoreError::Closed),
            // 重送結果不會變（表跟工作對不上、沒有這件），或照理不會出現的（程式送的事不比版本號）。
            Err(e) => Outcome::Park(e.to_string()),
        })
    }

    /// 開一批子工作。每件：表名只收小寫英文、數字、`-` → 讀放表資料夾裡的 `<表名>.toml`（指到資料夾外面的連結拒絕）
    /// → 凍結（提示詞、腳本也從同一個資料夾讀）→ 表裡的 `name` 要等於表名。任何一件不過就一件都不開，
    /// 送「沒做完」讓大工作停下等你。全過才整批交給資料檔。
    fn open_children(
        &mut self,
        row: &EffectRow,
        run: u64,
        children: &[ChildSpec],
    ) -> Result<Outcome, StoreError> {
        let mut batch = Vec::with_capacity(children.len());
        for (i, spec) in children.iter().enumerate() {
            match self.load_child(spec) {
                Ok(child) => batch.push(child),
                Err(why) => {
                    let reason = format!("子工作開不成：第 {} 件{why}", i + 1);
                    return self.send(row.job, Event::Broken { run, reason });
                }
            }
        }
        let req = OpenChildren {
            effect: row.id,
            parent: row.job,
            run,
            children: batch,
        };
        Ok(match self.store.open_children(req) {
            // 已在開的那筆寫入裡標過做完，外層再標一次無害。
            Ok(Opened::Opened(_) | Opened::Already) => Outcome::Done,
            Ok(Opened::NotNow) => Outcome::NotYet,
            // 子工作那一邊不對（給的資料、表連走時對不上）：重送結果不會變，大工作停下等你。
            Err(e @ (StoreError::BadGiven(_) | StoreError::BadSnapshot(_))) => {
                let reason = format!("子工作開不成：{e}");
                return self.send(row.job, Event::Broken { run, reason });
            }
            Err(StoreError::Refused(Refusal::TableBroken { detail })) => {
                let reason = format!("子工作開不成：子工作的表走不下去：{detail}");
                return self.send(row.job, Event::Broken { run, reason });
            }
            // 列出之後大工作被取消、換了編號。
            Err(StoreError::Refused(_)) => Outcome::Stale,
            Err(StoreError::BadState { .. }) => Outcome::Unreadable(row.job),
            Err(e @ (StoreError::Db(_) | StoreError::Io(_))) => Outcome::Retry(e.to_string()),
            Err(StoreError::Closed) => return Err(StoreError::Closed),
            Err(e) => Outcome::Park(e.to_string()),
        })
    }

    /// 照清單的一件讀表、凍結、驗給的資料。不過回接在「第 i 件」後面的一句。
    fn load_child(&self, spec: &ChildSpec) -> Result<NewChild, String> {
        let name = &spec.table;
        let title = Words::new(&spec.title).ok_or_else(|| "的標題是空白".to_string())?;
        // 清單可能是 AI 寫的：表名只收小寫英文、數字、`-`，不讓它指到資料夾外面。
        if name.is_empty() || !table::is_name(name) {
            return Err(format!("的表名 {name:?} 只能用小寫英文、數字、-"));
        }
        let file = format!("{name}.toml");
        let read = |rel: &str| read_under(&self.tables, rel);
        let text = read(&file).map_err(|e| match e {
            FileError::Missing => format!("的表 {name} 找不到"),
            FileError::Outside => format!("的表 {name} 是指到放表資料夾外面的連結"),
            FileError::NotText => format!("的表 {name} 不是 UTF-8 文字"),
            FileError::Unreadable(why) => format!("的表 {name} 讀不了：{why}"),
        })?;
        let (snapshot, frozen) = snapshot::freeze(&text, &read).map_err(|problems| {
            let all: Vec<String> = problems.iter().map(|p| p.to_string()).collect();
            format!("的表 {name} 有錯：{}", all.join("；"))
        })?;
        if frozen.table.name != *name {
            return Err(format!(
                "的表 {name} 裡寫的 name 是 {}，跟表名對不上",
                frozen.table.name
            ));
        }
        // 資料檔開的時候還會再驗一次；這裡先驗，原因才寫得出是哪份表。
        if let Err(Refusal::BadGiven { detail }) =
            decide::new_job(&frozen.table, spec.facts.clone())
        {
            return Err(format!("給表 {name} 的資料不對：{detail}"));
        }
        Ok(NewChild {
            title,
            snapshot,
            given: spec.facts.clone(),
        })
    }

    /// 叫停前先放棄工作 `job` 第 `run` 次執行開的、還沒結束的子工作。每件都試一次，全部試完才看結果：
    /// 有狀態讀不回來、放不掉的回 `Park`；有其他錯回 `Retry`（下一輪整筆重來，放過的不會再放）；都放完回 `None`。
    fn drop_children(&mut self, job: JobId, run: u64) -> Result<Option<Outcome>, StoreError> {
        let kids = self.reader.children(job, run)?;
        if kids.is_empty() {
            return Ok(None);
        }
        let Some(reason) = Words::new(&format!("跟著父工作 {job} 放棄")) else {
            return Ok(Some(Outcome::Park("放棄原因組不出來".to_string())));
        };
        let (mut stuck, mut errors) = (Vec::new(), Vec::new());
        for kid in kids {
            let act = MoveAct {
                job: kid,
                mv: Move::Drop {
                    reason: reason.clone(),
                },
                actor: Actor::Program,
            };
            match self.store.move_job(act) {
                // 列出之後自己結束了：算已經結束。
                Ok(_) | Err(StoreError::Refused(Refusal::Finished)) => {}
                Err(StoreError::Closed) => return Err(StoreError::Closed),
                Err(StoreError::BadState { .. }) => stuck.push(kid),
                Err(e) => errors.push(format!("子工作 {kid}：{e}")),
            }
        }
        Ok(if !stuck.is_empty() {
            Some(Outcome::Park(format!(
                "子工作 {stuck:?} 狀態讀不回來，放不掉"
            )))
        } else if !errors.is_empty() {
            Some(Outcome::Retry(format!(
                "子工作沒放完：{}",
                errors.join("；")
            )))
        } else {
            None
        })
    }
}
