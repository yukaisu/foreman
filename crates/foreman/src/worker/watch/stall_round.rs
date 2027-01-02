//! AI 還在跑、但看起來卡住時派另一個 AI 去看：`Watcher::ring_stalls` 排進去（每輪巡完之後叫），
//! `Watcher::stall_round` 派與收（巡查第 3.7 步，在查停下原因之後）。查的 AI 本身與什麼時候響（`rings`）在 `worker/stall.rs`。
//!
//! 排進去：在跑、已經交給工人的 AI 格子（統籌工作起來看那格、程式格子、紅隊練習不看），`rings`（安靜太久、每做滿
//! `LONG_MIN` 分鐘）或 `repeat_rings`（同一個動作同樣的結果滿 `REPEAT_MIN` 次，看工人回報的 `Watcher.repeats`）說該響、
//! 這次執行還沒排過這一列就寫一列 `todo`；重複那種與做滿幾分鐘那種同時存一行細節（`repeat_detail`、`long_words`），
//! 派的時候原樣帶給查的 AI。
//! 這次執行已經真的看完 `LOOKS_MAX` 次，寫入那層直接記 `capped`。
//! 同一段安靜、同一種重複每秒都會再響：排過的記在 `Watcher.rung`，不再送寫入；第一次碰到某次執行時從資料檔讀回來填。
//!
//! 每筆還沒看完的（`todo`、`running`）照順序看：
//! 1. 那次執行已經不在跑（做完、被重試、被放棄）→ `skipped`，查的工人還活著就請它收。
//! 2. `running`：結果檔讀得到 → 收成 `done` 或 `gave_up`；工人不在又沒結果 → `gave_up`；看超過 `limit` → 請它收、`gave_up`。
//! 3. `todo`：這次執行已經看完 `LOOKS_MAX` 次 → `capped`；這段安靜已經被打斷（只有安靜那種看，`interrupted`）→ `skipped`；
//!    排了 `wait` 還沒派出去 → `gave_up`；
//!    同一次執行已有一列在看、兩種查的 AI 合起來沒空位、過不了起 AI 前那兩關 → 等（等的時候不整理、不寫資料檔）。
//!    重複那種、做滿幾分鐘那種響的時候本來就可能一直在動，不看有沒有新動作，只在那次執行結束時（第 1 步）不用看了。
//! 4. 派：在另一條執行緒整理紀錄，整理好那一輪照樣先走第 3 步（安靜有沒有被打斷），才起工人；準備時先記 `running` 再起。
//!    第 3 步用巡查開頭讀的那份執行，新動作要到這一輪寫完回報才進資料檔，晚一輪才看得到。
//!
//! 不重試：查的 AI 任何失敗、整理出錯、起工人回錯都直接 `gave_up`，下一段安靜照樣會再排。
//! 走到 `done`、`gave_up`、`skipped` 時刪掉它的資料夾（答案已在資料檔）。排了 `wait` 沒派出去、查的 AI 自己撞額度的
//! `gave_up` 記 `no_fault`（額度的事，不是那件工作的事）。
//!
//! 5. 照答案動手（`act_on_looked`）：看完（`done`、`gave_up`、`capped`）還沒判的，照響的先後交給 `store/stall.rs` 的 `act`，
//!    帶做事那支的工人這一輪在不在。卡住了停掉重做、要你看的停下等你，判法與規矩在那裡。

use super::checkup_round::Gathering;
use super::{Flow, UnitStart, Watcher, Who, ms};
use crate::store::stall::{
    Acted as StallActed, Key, Ring, StallCheck, StallWrite, State, before_line, ring_said,
};
use crate::store::{JobId, Millis, Read, RunRow, StoreError};
use crate::worker::checkup::{self, NotFound, when};
use crate::worker::message::{Finish, Launch, Outcome, read_finish, write_order};
use crate::worker::repeat::Repeat;
use crate::worker::service::{Services, WorkerCommand};
use crate::worker::stall::{
    self as looker, LOOKS_MAX, Live, Look, REPEAT_MIN, Why, gather_live, long_words, look_word,
    repeat_rings, rings,
};
use crate::workspace;
use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::time::Duration;

/// 整理紀錄的那一支（`stall::gather_live` 的樣子，不截時刻）：資料檔、執行資料夾的上層、（工作, 執行）、為什麼叫它、
/// 放那一包的資料夾。測試換成故意慢或出錯的。
pub type GatherLive = fn(&Path, &Path, (JobId, u64), &Why, &Path) -> Result<Vec<String>, String>;

/// 派看有沒有卡住的 AI 要用的設定。
#[derive(Debug, Clone)]
pub struct Stalls {
    /// 資料檔：整理紀錄的那條執行緒自己開一份讀的。
    pub db: PathBuf,
    /// 看超過多久就收掉、算沒看成。
    pub limit: Duration,
    /// 響了多久還沒派出去就放手。
    pub wait: Duration,
    pub gather: GatherLive,
}

impl Stalls {
    /// 正式的數字跟查停下原因那支共用（`store/checkup.rs` 的 `LIMIT`、`WAIT`，現在是 20、30 分鐘）：
    /// 兩種查的 AI 做的事一樣（整理一包紀錄、只讀檔看一遍），為什麼是這兩個數字與什麼時候調寫在那裡，調就一起調。
    /// 看卡住這邊另外要調的情況：巡查紀錄常看到「看超過 20 分鐘」、或真的卡住的一直「排了 30 分鐘還沒派出去」。
    pub fn new(db: PathBuf) -> Stalls {
        Stalls {
            db,
            limit: crate::store::checkup::LIMIT,
            wait: crate::store::checkup::WAIT,
            gather: real_gather,
        }
    }
}

fn real_gather(
    db: &Path,
    runs: &Path,
    key: (JobId, u64),
    why: &Why,
    into: &Path,
) -> Result<Vec<String>, String> {
    gather_live(db, runs, key, why, None, into)
}

/// 一列的資料夾（派工單、結果，紀錄那一包在裡面的 `pack/`）：`<執行資料夾上層>/stall-j<工作>-r<執行>-<訊號>-<第幾回>/`。
/// 不是 `j` 開頭：清舊執行資料夾、備份那幾支照 `j<工作>` 認資料夾，不會把它當成某件工作的。
pub fn stall_dir(run_root: &Path, k: &Key) -> PathBuf {
    run_root.join(format!(
        "stall-j{}-r{}-{}-{}",
        k.job,
        k.run,
        k.ring.as_str(),
        k.mark
    ))
}

/// 那次執行現在是不是還在跑。
enum RunNow {
    Yes(Option<Millis>),
    No,
    /// 讀不到，這一輪不動它。
    Unknown,
}

impl<V: Services> Watcher<V> {
    fn stall_unit_of(&self, k: &Key) -> String {
        self.names.stall_unit(k.job, k.run, k.ring.as_str(), k.mark)
    }

    /// 排進去（檔頭第一段）。列不出、讀不到的記一筆、這一輪不排；寫入那支停了這一輪就停。
    pub(super) fn ring_stalls(&mut self, now: Millis) {
        if self.config.stalls.is_none() {
            return;
        }
        let runs = match self.reader.open_runs() {
            Ok(r) => r,
            Err(e) => {
                self.error(format!("列不出在跑的執行，這一輪不看有沒有卡住：{e}"));
                return;
            }
        };
        let open: BTreeSet<(JobId, u64)> = runs.iter().map(|r| (r.job, r.run)).collect();
        self.rung.retain(|k, _| open.contains(k));
        self.repeats.retain(|k, _| open.contains(k));
        // 先照開始時刻算一次（交給工人一定在開始之後，照它算都不響就一定不響）：平常一輪不多讀。
        // 重複那種已經排過的（記在 `rung`）也不算：不然排過一列之後每秒都要多讀兩次資料檔。
        let lent: Vec<&RunRow> = runs.iter().filter(|r| r.worker.is_some()).collect();
        let early: Vec<Live> = (lent.iter())
            .map(|r| Live {
                job: r.job,
                run: r.run,
                handed_at: r.started_at,
                last_output_at: r.last_output_at,
            })
            .collect();
        // 排過的也不算：做滿幾分鐘那種一過 `LONG_MIN` 分鐘就每輪都響。照開始時刻算的那一回只會比真的大，排過了就一定是同一列。
        let mut maybe: BTreeSet<(JobId, u64)> = (rings(now, self.back_at, &early).into_iter())
            .filter(|(job, run, ring, mark)| {
                !(self.rung.get(&(*job, *run))).is_some_and(|s| s.contains(&(*ring, *mark)))
            })
            .map(|(job, run, ..)| (job, run))
            .collect();
        maybe.extend(
            (self.repeats.iter())
                .filter(|(k, reps)| {
                    let rung = self.rung.get(*k);
                    (reps.iter()).any(|r| {
                        r.times >= REPEAT_MIN
                            && !rung.is_some_and(|s| s.contains(&(Ring::Repeat, r.first_at)))
                    })
                })
                .map(|(k, _)| *k),
        );
        if maybe.is_empty() {
            return;
        }
        let handed = match self.reader.handed_times() {
            Ok(h) => h,
            Err(e) => {
                self.error(format!("查不到交給工人的時間，這一輪不看有沒有卡住：{e}"));
                return;
            }
        };
        let mut live = Vec::new();
        for r in lent.into_iter().filter(|r| maybe.contains(&(r.job, r.run))) {
            // 還沒交給工人：排隊的時間不算。
            let Some(&handed_at) = handed.get(&(r.job, r.run)) else {
                continue;
            };
            if self.ai_at_work(r) {
                live.push(Live {
                    job: r.job,
                    run: r.run,
                    handed_at,
                    last_output_at: r.last_output_at,
                });
            }
        }
        let mut due: Vec<(Key, Option<String>)> = (rings(now, self.back_at, &live).into_iter())
            .map(|(job, run, ring, mark)| {
                let detail = match ring {
                    Ring::Long => Some(long_words(mark)),
                    Ring::Quiet | Ring::Repeat => None,
                };
                (key_of(job, run, ring, mark), detail)
            })
            .collect();
        for l in &live {
            let reps = self
                .repeats
                .get(&(l.job, l.run))
                .map_or(&[][..], Vec::as_slice);
            for (job, run, ring, mark) in repeat_rings(l.job, l.run, reps) {
                let detail = reps.iter().find(|r| r.first_at == mark).map(repeat_detail);
                due.push((key_of(job, run, ring, mark), detail));
            }
        }
        for (key, detail) in due {
            if self.queue_stall(now, key, detail) == Err(Flow::Closed) {
                return;
            }
        }
    }

    /// 這次執行是 AI 在做的格子（不是統籌工作起來看那格、程式格子），表也不是紅隊練習。讀不到當成不是。
    fn ai_at_work(&mut self, r: &RunRow) -> bool {
        let readable = match self.reader.job(r.job) {
            Ok(Some(Read::Ok(x))) => x,
            Ok(_) => return false,
            Err(e) => {
                self.error(format!("工作 {}：讀不到，這一輪不看有沒有卡住：{e}", r.job));
                return false;
            }
        };
        let Some(table) = readable.table.as_ref() else {
            return false;
        };
        readable.row.job.is_running(r.step, r.run) && table.watched(r.step)
    }

    /// 響了：這次執行還沒排過這一列才送寫入。第一次碰到這次執行時從資料檔讀回排過哪些。
    fn queue_stall(&mut self, now: Millis, key: Key, detail: Option<String>) -> Result<(), Flow> {
        let run = (key.job, key.run);
        if !self.rung.contains_key(&run) {
            match self.reader.stall_checks(key.job, key.run) {
                Ok(rows) => {
                    let seen = rows.iter().map(|c| (c.key.ring, c.key.mark)).collect();
                    self.rung.insert(run, seen);
                }
                Err(e) => {
                    self.error(format!(
                        "工作 {} 執行 {}：排過哪些看卡住讀不到：{e}",
                        key.job, key.run
                    ));
                    return Ok(());
                }
            }
        }
        if self
            .rung
            .get(&run)
            .is_some_and(|s| s.contains(&(key.ring, key.mark)))
        {
            return Ok(());
        }
        if !self.put_stall(StallWrite::Queue { key, now, detail })? {
            return Ok(());
        }
        self.rung
            .entry(run)
            .or_default()
            .insert((key.ring, key.mark));
        // 寫入那層可能直接記了滿 3 次：讀回來照實寫巡查紀錄。
        let capped = (self.reader.stall_checks(key.job, key.run).ok())
            .and_then(|rows| rows.into_iter().find(|c| c.key == key))
            .is_some_and(|c| c.state == State::Capped);
        if capped {
            self.stall_note(
                now,
                &key,
                State::Capped,
                &format!("這次執行已經看完 {LOOKS_MAX} 次"),
                None,
            );
        }
        Ok(())
    }

    /// 一輪的派與收（檔頭第 1～4 步）。回這一輪之後還在看的工人，第 4 步不收它們。列不出要看的回 `Flow::Next`
    /// （呼叫的一方這一輪第 4 步整個跳過），寫入那支停了回 `Flow::Closed`。
    pub(super) fn stall_round(
        &mut self,
        now: Millis,
        alive: &BTreeSet<String>,
        runs: &[RunRow],
    ) -> Result<BTreeSet<String>, Flow> {
        let Some(cfg) = self.config.stalls.clone() else {
            return Ok(BTreeSet::new());
        };
        let open = match self.reader.open_stall_checks() {
            Ok(c) => c,
            Err(e) => {
                self.error(format!("列不出要看有沒有卡住的：{e}"));
                return Err(Flow::Next);
            }
        };
        let keys: BTreeSet<Key> = open.iter().map(|c| c.key).collect();
        self.stall_gathering.retain(|k, _| keys.contains(k));
        let by_run: BTreeMap<(JobId, u64), &RunRow> =
            runs.iter().map(|r| ((r.job, r.run), r)).collect();
        // 同一次執行一次只看一列：已經在看的那幾次。拿掉 tests/stall_flow.rs 同一次一列那支紅。
        let mut busy: BTreeSet<(JobId, u64)> = (open.iter())
            .filter(|c| c.state == State::Running)
            .map(|c| (c.key.job, c.key.run))
            .collect();
        let mut looking = BTreeSet::new();
        for c in &open {
            let r = by_run.get(&(c.key.job, c.key.run)).copied();
            if self.stall_one(now, &cfg, c, (alive, r), &mut busy)? {
                looking.insert(self.stall_unit_of(&c.key));
            }
        }
        self.act_on_looked(alive)?;
        Ok(looking)
    }

    /// 第 5 步：看完的照答案動手。列不出來、某一列判不成只記一筆，下一輪再來；寫入那支停了回 `Closed`。
    fn act_on_looked(&mut self, alive: &BTreeSet<String>) -> Result<(), Flow> {
        let looked = match self.reader.unacted_stall_checks() {
            Ok(l) => l,
            Err(e) => {
                self.error(format!("列不出看完卡住沒、要照答案動手的：{e}"));
                return Ok(());
            }
        };
        for c in looked {
            let k = c.key;
            let doer_alive = alive.contains(&self.names.unit(k.job, k.run));
            match self.handle.stall_act(k, doer_alive) {
                Ok(StallActed::Did {
                    action, refused, ..
                }) => {
                    let said = refused.map_or_else(
                        || action.said().to_string(),
                        |r| format!("{}（被拒：{r}）", action.said()),
                    );
                    let judged = match c.look {
                        Some(look) => format!("判斷：{}", look_word(look)),
                        None => ended_word(c.state),
                    };
                    self.current.checked.push(format!(
                        "看有沒有卡住：工作 {} 第 {} 次執行（{}）{judged} → 照答案：{said}",
                        k.job,
                        k.run,
                        k.ring.words()
                    ));
                }
                Ok(StallActed::Already | StallActed::Later) => {}
                Err(StoreError::Closed) => return Err(Flow::Closed),
                Err(e) => self.error(format!(
                    "工作 {}：照看卡住的答案動手時資料檔出錯，下一輪再判：{e}",
                    k.job
                )),
            }
        }
        Ok(())
    }

    /// 一筆（檔頭第 1～4 步）。回查的工人是不是還算在看（第 4 步不收它）。
    fn stall_one(
        &mut self,
        now: Millis,
        cfg: &Stalls,
        c: &StallCheck,
        (alive, r): (&BTreeSet<String>, Option<&RunRow>),
        busy: &mut BTreeSet<(JobId, u64)>,
    ) -> Result<bool, Flow> {
        let k = c.key;
        let unit = self.stall_unit_of(&k);
        let up = alive.contains(&unit);
        let dir = stall_dir(&self.config.run_root, &k);
        // 第 1 步。
        let last = match self.run_live(r) {
            RunNow::Yes(last) => last,
            RunNow::No => {
                if up {
                    self.wind_down(now, &unit);
                }
                self.stall_end(now, c, State::Skipped, fail("做事的 AI 已經結束"))?;
                return Ok(false);
            }
            RunNow::Unknown => return Ok(up && c.state == State::Running),
        };
        // 第 2 步。
        if c.state == State::Running {
            return self.watch_stall(now, cfg, c, up, &dir);
        }
        // 第 3 步。滿 3 次寫入那一刻數過，這裡再數一次：等別列看完的那段時間可能剛好湊滿。
        match self.looked(k.job, k.run) {
            Some(n) if n >= LOOKS_MAX => {
                let why = format!("這次執行已經看完 {LOOKS_MAX} 次");
                self.stall_end(now, c, State::Capped, fail(&why))?;
                return Ok(false);
            }
            Some(_) => {}
            None => return Ok(false),
        }
        if interrupted(k.ring, last, k.mark) {
            self.stall_end(now, c, State::Skipped, fail("派之前已經有新動作"))?;
            return Ok(false);
        }
        if now.saturating_sub(c.at) >= ms(cfg.wait) {
            // 排不到是額度或空位的事，照答案動手時不停下（同上）。
            let why = format!("排了 {} 分鐘還沒派出去", cfg.wait.as_secs() / 60);
            self.stall_end_as(now, c, State::GaveUp, fail(&why), true)?;
            return Ok(false);
        }
        // 滿位判在整理之前：滿位時不清資料夾、不寫資料檔、不發通知。
        if busy.contains(&(k.job, k.run)) || self.lookers_full() || self.check_blocked(now) {
            return Ok(false);
        }
        // 第 4 步。
        let started = self.start_stall(now, cfg, c, &dir)?;
        if started {
            busy.insert((k.job, k.run));
        }
        Ok(started)
    }

    /// 那次執行還在不在跑，在就連同最後一次有動作的時刻。
    fn run_live(&mut self, r: Option<&RunRow>) -> RunNow {
        let Some(r) = r else {
            return RunNow::No;
        };
        match self.reader.job(r.job) {
            Ok(Some(Read::Ok(x))) if x.row.job.is_running(r.step, r.run) => {
                RunNow::Yes(r.last_output_at)
            }
            Ok(_) => RunNow::No,
            Err(e) => {
                self.error(format!("工作 {}：讀不到，這一輪不看有沒有卡住：{e}", r.job));
                RunNow::Unknown
            }
        }
    }

    /// 這次執行真的看完幾次；讀不到記一筆、回 `None`（這一輪不動它）。
    fn looked(&mut self, job: JobId, run: u64) -> Option<usize> {
        match self.reader.stall_checks(job, run) {
            Ok(rows) => Some(rows.iter().filter(|c| c.state == State::Done).count()),
            Err(e) => {
                self.error(format!("工作 {job} 執行 {run}：看過幾次讀不到：{e}"));
                None
            }
        }
    }

    /// 第 2 步：在看的那列收答案、工人不在了放手、看太久收掉。
    fn watch_stall(
        &mut self,
        now: Millis,
        cfg: &Stalls,
        c: &StallCheck,
        up: bool,
        dir: &Path,
    ) -> Result<bool, Flow> {
        match read_finish(dir) {
            Ok(Some(finish)) => {
                if self.take_quota(now, (c.key.job, c.key.run), &finish) == Err(true) {
                    return Err(Flow::Closed);
                }
                // 看的 AI 自己撞額度：額度的事、不是那件工作的事，照答案動手時不停下。
                // 拿掉 tests/stall_act_flow.rs `a_looker_out_of_quota_or_never_sent_interrupts_nothing` 紅。
                let no_fault = matches!(finish.outcome, Outcome::QuotaHit);
                let got =
                    checkup::answer_with(&finish, &Look::ALL).map_err(|nf| with_error(&finish, nf));
                let state = if got.is_ok() {
                    State::Done
                } else {
                    State::GaveUp
                };
                self.stall_end_as(now, c, state, got, no_fault)?;
                return Ok(false);
            }
            Ok(None) => {}
            Err(e) => {
                let why = format!("查的 AI 交的結果讀不懂：{e}");
                self.stall_end(now, c, State::GaveUp, fail(&why))?;
                return Ok(false);
            }
        }
        if !up {
            self.stall_end(now, c, State::GaveUp, fail("查的工人沒交結果就不在了"))?;
            return Ok(false);
        }
        if now.saturating_sub(c.started_at.unwrap_or(c.at)) >= ms(cfg.limit) {
            self.wind_down(now, &self.stall_unit_of(&c.key));
            let why = format!("看超過 {} 分鐘", cfg.limit.as_secs() / 60);
            self.stall_end(now, c, State::GaveUp, fail(&why))?;
            return Ok(false);
        }
        Ok(true)
    }

    /// 第 4 步：還沒整理就丟到另一條執行緒整理；整理好了再看一次安靜，才起工人。回有沒有起。
    fn start_stall(
        &mut self,
        now: Millis,
        cfg: &Stalls,
        c: &StallCheck,
        dir: &Path,
    ) -> Result<bool, Flow> {
        let k = c.key;
        let files = match self.stall_gathering.remove(&k) {
            None => return self.start_stall_gather(now, cfg, c, dir),
            Some(Gathering::Busy(h)) if !h.is_finished() => {
                self.stall_gathering.insert(k, Gathering::Busy(h));
                return Ok(false);
            }
            Some(Gathering::Busy(h)) => match h.join() {
                Ok(Ok(files)) => files,
                Ok(Err(why)) => {
                    let why = format!("紀錄整理不出來：{why}");
                    self.stall_end(now, c, State::GaveUp, fail(&why))?;
                    return Ok(false);
                }
                Err(_) => {
                    self.stall_end(now, c, State::GaveUp, fail("整理紀錄時當掉了"))?;
                    return Ok(false);
                }
            },
            Some(Gathering::Ready(files)) => files,
        };
        let unit = self.stall_unit_of(&k);
        match self.start_unit(now, (k.job, Who::Beside), &unit, |me| {
            me.prepare_stall(now, c, &files, dir)
        }) {
            UnitStart::Started => Ok(true),
            UnitStart::Stopped(_) => Err(Flow::Closed),
            UnitStart::Unclear => {
                let why = "起查的工人時系統回錯（原文在巡查紀錄）";
                self.stall_end(now, c, State::GaveUp, fail(why))?;
                Ok(false)
            }
            // 同一輪被搶走最後一個空位：還是 todo，整理好的留著，下一輪再來。
            UnitStart::Busy(_) | UnitStart::NotYet => {
                self.stall_gathering.insert(k, Gathering::Ready(files));
                Ok(false)
            }
        }
    }

    /// 清掉這一列的資料夾，在另一條執行緒整理到現在為止的紀錄；這次執行前幾次看過的一起帶過去。
    fn start_stall_gather(
        &mut self,
        now: Millis,
        cfg: &Stalls,
        c: &StallCheck,
        dir: &Path,
    ) -> Result<bool, Flow> {
        let k = c.key;
        if let Err(e) = workspace::remove_tree(dir).and_then(|()| {
            std::fs::create_dir_all(dir).map_err(|e| format!("{} 建不起來：{e}", dir.display()))
        }) {
            self.error(format!("工作 {}：看卡住的資料夾準備不好：{e}", k.job));
            return Ok(false);
        }
        let handed =
            (self.reader.handed_times().ok()).and_then(|h| h.get(&(k.job, k.run)).copied());
        // 讀不到交給工人的時刻：安靜、重複那兩種的第幾回是時刻，拿來頂替；做滿幾分鐘那種的第幾回不是時刻，
        // 頂替了看的 AI 會讀到「1970 年交給 AI 做」，這一輪先不整理、下一輪再來。
        let handed_at = match (k.ring, handed) {
            (_, Some(at)) => at,
            (Ring::Quiet | Ring::Repeat, None) => k.mark,
            (Ring::Long, None) => {
                self.error(format!(
                    "工作 {}：查不到交給工人的時間，這一輪先不派看卡住的",
                    k.job
                ));
                return Ok(false);
            }
        };
        let before = match self.reader.stall_checks(k.job, k.run) {
            Ok(rows) => rows.iter().filter_map(before_line).collect(),
            Err(e) => {
                self.error(format!("工作 {}：前幾次看過的讀不到：{e}", k.job));
                return Ok(false);
            }
        };
        // 做滿幾分鐘那種從交給工人那刻算；第幾回不是時刻。
        let since = match k.ring {
            Ring::Quiet | Ring::Repeat => k.mark,
            Ring::Long => handed_at,
        };
        let why = Why {
            ring: ring_said(c),
            since,
            handed_at,
            now,
            before,
        };
        let (db, runs, gather, into) = (
            cfg.db.clone(),
            self.config.run_root.clone(),
            cfg.gather,
            dir.join("pack"),
        );
        let spawned = std::thread::Builder::new()
            .name(format!("stall-j{}", k.job))
            .spawn(move || gather(&db, &runs, (k.job, k.run), &why, &into));
        match spawned {
            Ok(h) => {
                self.stall_gathering.insert(k, Gathering::Busy(h));
            }
            Err(e) => {
                let why = format!("整理紀錄的執行緒開不起來：{e}");
                self.stall_end(now, c, State::GaveUp, fail(&why))?;
            }
        }
        Ok(false)
    }

    /// 起查的工人前的準備：寫派工單、先記 `running` 再回要起的指令（重開時看得到它可能起了）。
    /// 安靜有沒有被打斷在 `stall_one` 每輪先看過才會走到這裡。
    fn prepare_stall(
        &mut self,
        now: Millis,
        c: &StallCheck,
        files: &[String],
        dir: &Path,
    ) -> Result<WorkerCommand, UnitStart> {
        let k = c.key;
        let pack = dir.join("pack");
        let ready = self.ai_argv().and_then(|argv| {
            let places = self.guard_places(Some(&pack))?;
            let ai = Launch {
                kind: self.config.ai_kind,
                argv,
                env: self.config.ai_env.clone(),
                env_remove: self.config.ai_env_remove.clone(),
                cwd: None,
                guard: None,
                no_model_rules: self.config.no_model_rules,
            };
            let step = ("看有沒有卡住", looker::NOTE);
            let mut order =
                checkup::order_with(step, (k.job, k.run), pack.clone(), files, places, ai);
            // 撞額度照平常 AI 格子：工人當場收掉 AI、交撞額度，`take_quota` 停帳號（做事那支卡著時不會替你停）。
            // 拿掉這行 tests/stall_flow.rs 的 `a_quiet_ai_is_looked_at_beside_it` 紅；停帳號由 `a_looker_quota_hit_stops_the_account` 守。
            order.quota_pause = self.config.quota_pause;
            write_order(dir, &order).map_err(|e| format!("派工單寫不進 {}：{e}", dir.display()))
        });
        if let Err(e) = ready {
            self.error(format!(
                "工作 {}：看卡住的派工單組不出來，下一輪再試：{e}",
                k.job
            ));
            return Err(UnitStart::NotYet);
        }
        match self
            .handle
            .stall(set(k, State::Running, fail(""), false, now))
        {
            Ok(true) => {}
            // 這一列剛好不是 todo 了（不會發生在同一條執行緒，防著）：不起。
            Ok(false) => return Err(UnitStart::NotYet),
            Err(StoreError::Closed) => {
                return Err(UnitStart::Stopped(crate::engine::Dispatch::NotYet));
            }
            Err(e) => {
                self.error(format!("工作 {}：記不了正在看有沒有卡住：{e}", k.job));
                return Err(UnitStart::NotYet);
            }
        }
        let mut argv = self.config.worker_argv.clone();
        argv.push(dir.as_os_str().to_os_string());
        Ok(WorkerCommand {
            argv,
            env: self.config.worker_env.clone(),
        })
    }

    /// 走到最後（看完、沒看成、不用看了、滿 3 次）：寫那一列，真的寫到了才在巡查紀錄記一行、刪資料夾。
    fn stall_end(
        &mut self,
        now: Millis,
        c: &StallCheck,
        state: State,
        got: Result<(Look, String, String), NotFound>,
    ) -> Result<(), Flow> {
        self.stall_end_as(now, c, state, got, false)
    }

    /// 同 `stall_end`，`no_fault` 寫沒看成是不是額度的事。
    fn stall_end_as(
        &mut self,
        now: Millis,
        c: &StallCheck,
        state: State,
        got: Result<(Look, String, String), NotFound>,
        no_fault: bool,
    ) -> Result<(), Flow> {
        self.stall_gathering.remove(&c.key);
        let said = match &got {
            Ok((look, ..)) => format!("判斷：{}", look_word(*look)),
            Err(nf) => nf.why.clone(),
        };
        if self.put_stall(set(c.key, state, got, no_fault, now))? {
            self.stall_note(now, &c.key, state, &said, c.started_at);
            if state != State::Capped
                && let Err(e) = workspace::remove_tree(&stall_dir(&self.config.run_root, &c.key))
            {
                self.error(format!("工作 {}：看卡住的資料夾清不掉：{e}", c.key.job));
            }
        }
        Ok(())
    }

    /// 巡查紀錄那行：工作、執行、訊號、結果、判斷或原因、花多久。
    fn stall_note(
        &mut self,
        now: Millis,
        k: &Key,
        state: State,
        said: &str,
        started: Option<Millis>,
    ) {
        let took = started.map_or_else(String::new, |s| {
            format!("，看了 {} 秒", now.saturating_sub(s) / 1_000)
        });
        self.current.checked.push(format!(
            "看有沒有卡住：工作 {} 第 {} 次執行（{}）→ {}：{said}{took}",
            k.job,
            k.run,
            k.ring.words(),
            ended_word(state)
        ));
    }

    /// 寫那一列。寫入那支停了回 `Closed`（這一輪停）；其他錯記一筆、回沒寫到（下一輪照資料檔的再來一次）。
    fn put_stall(&mut self, w: StallWrite) -> Result<bool, Flow> {
        let job = match &w {
            StallWrite::Queue { key, .. } | StallWrite::Set { key, .. } => key.job,
        };
        match self.handle.stall(w) {
            Ok(wrote) => Ok(wrote),
            Err(StoreError::Closed) => Err(Flow::Closed),
            Err(e) => {
                self.error(format!("工作 {job}：看有沒有卡住記不上：{e}"));
                Ok(false)
            }
        }
    }
}

/// 最後一次有動作比這段安靜開始的那一刻新：安靜已經被打斷。重複那種本來就一直在動、第幾回是第一次回來的時刻，
/// 照這樣判每一列都會被丟掉，所以不判（拿掉這個分支 tests/stall_flow.rs 排了之後一直有動作照樣派那支紅）。
/// 做滿幾分鐘那種的第幾回不是時刻，響的時候 AI 本來就可能在動，它要抓的正是一直在動卻沒往前走的（tests/stall_flow.rs
/// 一直有輸出做滿 90 分鐘那支守）。
fn interrupted(ring: Ring, last: Option<Millis>, mark: Millis) -> bool {
    match ring {
        Ring::Quiet => last.is_some_and(|l| l > mark),
        Ring::Long | Ring::Repeat => false,
    }
}

fn key_of(job: JobId, run: u64, ring: Ring, mark: Millis) -> Key {
    Key {
        job,
        run,
        ring,
        mark,
    }
}

/// 重複那一列存的細節，一行白話：出現幾次、最近一次幾點、動作、回來的開頭（兩樣工人已經遮過、截過、接成一行）。
/// 回來的開頭用「」包起來，後面接的字不會被讀成工具輸出的一部分。改了這行的寫法要重考查的 AI（`stall_exam`），
/// tests/stall_flow.rs 比對整行。
fn repeat_detail(r: &Repeat) -> String {
    format!(
        "同一個動作、同樣的結果出現了 {} 次，最近一次在 {}。動作：{}。回來的開頭：「{}」",
        r.times,
        when(Some(r.last_at)),
        r.action,
        r.result
    )
}

fn fail(why: &str) -> Result<(Look, String, String), NotFound> {
    Err(NotFound {
        why: why.to_string(),
        did: None,
    })
}

/// Claude Code 自己回報出錯時原值接在原因前面（照查停下原因那支）。
fn with_error(finish: &Finish, mut nf: NotFound) -> NotFound {
    if let Some(err) = finish.ai_error.as_ref() {
        let raw = serde_json::to_string(err).unwrap_or_default();
        nf.why = format!("Claude Code 出錯（{raw}）：{}", nf.why);
    }
    nf
}

fn set(
    key: Key,
    state: State,
    got: Result<(Look, String, String), NotFound>,
    no_fault: bool,
    now: Millis,
) -> StallWrite {
    let (look, found, advice, why) = match got {
        Ok((l, f, a)) => (Some(l), Some(f), Some(a), None),
        Err(nf) => (None, nf.did, None, Some(nf.why).filter(|w| !w.is_empty())),
    };
    StallWrite::Set {
        key,
        state,
        look,
        found,
        advice,
        why,
        no_fault,
        now,
    }
}

/// 巡查紀錄那行寫的結局。
fn ended_word(state: State) -> String {
    match state {
        State::Done => "看完".to_string(),
        State::GaveUp => "沒看成".to_string(),
        State::Skipped => "不用看了".to_string(),
        State::Capped => format!("滿 {LOOKS_MAX} 次不派"),
        State::Todo | State::Running => "還在看".to_string(),
    }
}
