//! 出錯停下時派查原因的 AI（`Watcher::checkup_round`，巡查每輪在收尾之後叫）。查的 AI 本身在 `worker/checkup.rs`，
//! 排進「要查」在 `store/apply.rs` 的 `write`（跟停下同一筆）。
//!
//! 每筆還沒查完的（`todo`、`running`）照順序看：
//! 1. 工作已經不停在這次（按了重試、放棄、送回去修），或只差使用者按〔合併〕→ `skipped`，查的工人還活著就請它收。
//! 2. `running`：結果檔讀得到 → 收成 `done` 或 `gave_up`；查的工人活著、超過 `limit` → 請它收、`gave_up`；
//!    工人不在又沒結果 → `gave_up`。
//! 3. `todo`，查的工人活著（重開前起的）：派工單是這一次的 → 當成 `running`；是上一次停下留下的 → 請它收，等它不在。
//! 4. `todo`：停下滿 `wait` 還沒派出去 → `gave_up`；找不到真的跑過的那次 → `gave_up`；這件還有別的工人活著、
//!    已經 `most` 件在查、過不了起 AI 前那兩關（額度與帳號、本機保護清單）→ 等。
//! 5. 派：在另一條執行緒整理紀錄（整理要叫 `journalctl`，同步做會讓巡查停住），整理好才先記 `running`、再起工人。
//!
//! 6. 查完、還沒判做什麼的（`action` 空的）：照答案動手（`store/checkup.rs` 的 `act`），判、送、記同一筆；
//!    暫時寫不進去的下一輪再判。
//!
//! 查的 AI 怎麼失敗，工作都不會往下走、不會多送通知：這裡只寫 `checkups` 那一列。查完之後只有第 6 步會動工作。
//! 不重試：查的 AI 任何失敗、整理出錯、起工人回錯都直接 `gave_up`（暫時那兩種的重派由之後的線加）。

use super::{Flow, UnitStart, Watcher, ms};
use crate::engine::program::github::needs_merge_press;
use crate::store::checkup::{Acted, Action, Checkup, CheckupWrite, State};
use crate::store::{JobId, Millis, Read, StoreError};
use crate::worker::checkup::{self, Found, NotFound, Verdict};
use crate::worker::message::{Finish, Launch, read_finish, read_order, write_order};
use crate::worker::service::{Services, WorkerCommand};
use crate::workspace;
use foreman_core::decide::Status;
use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use std::thread::JoinHandle;
use std::time::Duration;

/// 整理紀錄的那一支（`checkup::gather` 的樣子，服務紀錄固定用真的）：資料檔、執行資料夾的上層、（工作, 真的跑過的那次）、
/// 放那一包的資料夾。測試換成故意慢或出錯的。
pub type Gather = fn(&Path, &Path, (JobId, u64), &Path) -> Result<Vec<String>, String>;

/// 派查原因的 AI 要用的設定。
#[derive(Debug, Clone)]
pub struct Checkups {
    /// 資料檔：整理紀錄的那條執行緒自己開一份讀的。
    pub db: PathBuf,
    /// 查超過多久就收掉、算沒查出來。
    pub limit: Duration,
    /// 停下多久還沒派出去就放手。
    pub wait: Duration,
    /// 同時最多查幾件。
    pub most: usize,
    pub gather: Gather,
}

impl Checkups {
    /// 正式的數字。查的 AI 考試時每題約 20 秒，20 分鐘是它卡住了；同時查 2 件：它只讀檔、不編譯，
    /// 跟寫程式的 AI 用同一份額度，多了會跟它們搶。30 分鐘：還沒派出去多半是額度或帳號停著，再等下去查到的也過時了。
    /// 什麼時候放寬：巡查紀錄常看到「查超過 20 分鐘」而它寫過的發現看得出還在往下查，才拉長 20 分鐘；
    /// 一次停下好幾件、常有人等滿 30 分鐘才放手，而額度看得出還有剩，才加到 3 件。
    /// 30 分鐘：放手的多半是額度或帳號停著、恢復時已經過了很久，才考慮拉長；拉長前先看停著的那段時間有沒有人已經自己處理掉。
    pub fn new(db: PathBuf) -> Checkups {
        Checkups {
            db,
            limit: Duration::from_secs(20 * 60),
            wait: Duration::from_secs(30 * 60),
            most: 2,
            gather: real_gather,
        }
    }
}

fn real_gather(
    db: &Path,
    runs: &Path,
    key: (JobId, u64),
    into: &Path,
) -> Result<Vec<String>, String> {
    checkup::gather(db, runs, key, &checkup::journal, into)
}

/// 查原因的資料夾（派工單、結果，紀錄那一包在裡面的 `pack/`）：`<執行資料夾上層>/j<工作>-rcheck/`。
pub fn check_dir(run_root: &Path, job: JobId) -> PathBuf {
    run_root.join(format!("j{job}-rcheck"))
}

/// 一件查原因整理到哪。
pub(super) enum Gathering {
    Busy(JoinHandle<Result<Vec<String>, String>>),
    /// 整理好了，裡面有哪幾個檔；還在等位置或那兩關。
    Ready(Vec<String>),
}

/// 工作現在是不是還停在這次。
enum Here {
    Yes,
    /// 不是了，或只差按〔合併〕：跳過的原因。
    No(String),
    /// 讀不到，這一輪不動它。
    Unknown,
}

impl<V: Services> Watcher<V> {
    /// 一輪的查原因，步驟見檔頭。回這一輪之後還在查的工人，第 4 步不收它們。列不出要查的回 `Flow::Next`
    /// （呼叫的一方這一輪第 4 步整個跳過），寫入那支停了回 `Flow::Closed`。
    pub(super) fn checkup_round(
        &mut self,
        now: Millis,
        alive: &BTreeSet<String>,
    ) -> Result<BTreeSet<String>, Flow> {
        let Some(cfg) = self.config.checkups.clone() else {
            return Ok(BTreeSet::new());
        };
        let open = match self.reader.open_checkups() {
            Ok(c) => c,
            Err(e) => {
                self.error(format!("列不出要查停下原因的工作：{e}"));
                return Err(Flow::Next);
            }
        };
        let keys: BTreeSet<(JobId, u64)> = open.iter().map(|c| (c.job, c.run)).collect();
        self.gathering.retain(|k, _| keys.contains(k));
        let mut busy = open.iter().filter(|c| c.state == State::Running).count();
        let mut checking = BTreeSet::new();
        for c in open {
            if self.checkup_one(now, &cfg, &c, alive, &mut busy)? {
                checking.insert(self.names.check_unit(c.job));
            }
        }
        self.act_round(now)?;
        Ok(checking)
    }

    /// 第 6 步：查完的照答案動手。列不出來、某一件判不成只記一筆，下一輪再來；寫入那支停了回 `Closed`。
    fn act_round(&mut self, now: Millis) -> Result<(), Flow> {
        let done = match self.reader.unacted_checkups() {
            Ok(d) => d,
            Err(e) => {
                self.error(format!("列不出查完要照答案動手的：{e}"));
                return Ok(());
            }
        };
        for c in done {
            match self.handle.checkup_act(c.job, c.run) {
                Ok(Some(a)) => {
                    let line = acted_line(now, &c, &a);
                    self.current.checked.push(line);
                }
                Ok(None) => {}
                Err(StoreError::Closed) => return Err(Flow::Closed),
                Err(e) => self.error(format!(
                    "工作 {}：照查到的答案動手時資料檔出錯，下一輪再判：{e}",
                    c.job
                )),
            }
        }
        Ok(())
    }

    /// 一筆（檔頭第 1～5 步）。回查的工人是不是還算在查（第 4 步不收它）。
    fn checkup_one(
        &mut self,
        now: Millis,
        cfg: &Checkups,
        c: &Checkup,
        alive: &BTreeSet<String>,
        busy: &mut usize,
    ) -> Result<bool, Flow> {
        let unit = self.names.check_unit(c.job);
        let up = alive.contains(&unit);
        let dir = check_dir(&self.config.run_root, c.job);
        let gave_up = |why: String| Err(NotFound { why, did: None });
        // 第 1 步。
        match self.still_here(c) {
            Here::Yes => {}
            Here::No(why) => {
                self.gathering.remove(&(c.job, c.run));
                if up {
                    self.wind_down(now, &unit);
                }
                self.check_end(now, c, State::Skipped, gave_up(why))?;
                return Ok(false);
            }
            Here::Unknown => return Ok(up && c.state == State::Running),
        }
        // 第 2 步。
        if c.state == State::Running {
            return self.watch_check(now, cfg, c, up, &dir);
        }
        // 第 3 步。拿掉這段 tests/checkup_flow.rs 重開那幾列紅。
        if up {
            let ours = matches!(read_order(&dir), Ok(Some(o)) if o.job == c.job && o.run == c.run);
            if !ours {
                self.wind_down(now, &unit);
                return Ok(false);
            }
            self.put_check(running(c, now))?;
            *busy += 1;
            return Ok(true);
        }
        // 第 4 步。
        if now.saturating_sub(c.at) >= ms(cfg.wait) {
            self.gathering.remove(&(c.job, c.run));
            let why = format!("停下 {} 分鐘還沒派出去", cfg.wait.as_secs() / 60);
            self.check_end(now, c, State::GaveUp, gave_up(why))?;
            return Ok(false);
        }
        let Some(ran) = c.ran else {
            let why = "找不到真的跑過的那次".to_string();
            self.check_end(now, c, State::GaveUp, gave_up(why))?;
            return Ok(false);
        };
        let prefix = self.names.job_prefix(c.job);
        let others = alive.iter().any(|u| u.starts_with(&prefix) && *u != unit);
        if others || *busy >= cfg.most || self.check_blocked(now) {
            return Ok(false);
        }
        // 第 5 步。
        self.start_check(now, cfg, c, ran, &dir, busy)
    }

    /// 工作現在是不是還停在這次；只差按〔合併〕的（判法同網頁那顆〔合併〕）算不是。
    fn still_here(&mut self, c: &Checkup) -> Here {
        let r = match self.reader.job(c.job) {
            Ok(Some(Read::Ok(r))) => r,
            Ok(None) => return Here::No("資料檔裡沒有這件".to_string()),
            Ok(Some(Read::Unreadable(_))) => return Here::No("這件讀不出來".to_string()),
            Err(e) => {
                self.error(format!("工作 {}：讀不到，這一輪不查停下原因：{e}", c.job));
                return Here::Unknown;
            }
        };
        let status = &r.row.job.status;
        if !matches!(status, Status::WaitingYou { run, .. } if *run == c.run) {
            return Here::No("工作已經不停在這次（按了重試、放棄或送回去修）".to_string());
        }
        let pr = match self.reader.pr_state(c.job) {
            Ok(pr) => pr.map(|(state, _)| state),
            Err(e) => {
                self.error(format!(
                    "工作 {}：PR 狀態讀不到，這一輪不查停下原因：{e}",
                    c.job
                ));
                return Here::Unknown;
            }
        };
        if needs_merge_press(status, r.table.as_ref(), pr.as_deref()) {
            return Here::No("只差你按〔合併〕，不用查".to_string());
        }
        Here::Yes
    }

    /// 第 2 步：在查的那件收答案、查太久收掉、工人不在了放手。
    fn watch_check(
        &mut self,
        now: Millis,
        cfg: &Checkups,
        c: &Checkup,
        up: bool,
        dir: &Path,
    ) -> Result<bool, Flow> {
        match read_finish(dir) {
            Ok(Some(finish)) => {
                if self.take_quota(now, (c.job, c.run), &finish) == Err(true) {
                    return Err(Flow::Closed);
                }
                match checkup::answer(&finish) {
                    Ok(found) => self.check_end(now, c, State::Done, Ok(found))?,
                    Err(nf) => self.ai_failed(now, c, Some(&finish), nf)?,
                }
                return Ok(false);
            }
            Ok(None) => {}
            Err(e) => {
                let why = format!("查的 AI 交的結果讀不懂：{e}");
                self.ai_failed(now, c, None, NotFound { why, did: None })?;
                return Ok(false);
            }
        }
        if !up {
            let why = "查的工人沒交結果就不在了".to_string();
            self.ai_failed(now, c, None, NotFound { why, did: None })?;
            return Ok(false);
        }
        if now.saturating_sub(c.started_at.unwrap_or(c.at)) >= ms(cfg.limit) {
            self.wind_down(now, &self.names.check_unit(c.job));
            let why = format!("查超過 {} 分鐘", cfg.limit.as_secs() / 60);
            self.ai_failed(now, c, None, NotFound { why, did: None })?;
            return Ok(false);
        }
        Ok(true)
    }

    /// 查的 AI 失敗（出錯、說沒查完、撞額度、反問、答案讀不懂、逾時、不見）：記沒查出來，它寫過的發現照存。不重派。
    /// Claude Code 自己回報出錯時原值接在原因前面。
    fn ai_failed(
        &mut self,
        now: Millis,
        c: &Checkup,
        finish: Option<&Finish>,
        mut nf: NotFound,
    ) -> Result<(), Flow> {
        if let Some(err) = finish.and_then(|f| f.ai_error.as_ref()) {
            let raw = serde_json::to_string(err).unwrap_or_default();
            nf.why = format!("Claude Code 出錯（{raw}）：{}", nf.why);
        }
        self.check_end(now, c, State::GaveUp, Err(nf))
    }

    /// 起工人時系統回錯：同一輪記沒查出來，不留在 `running`（不然下一輪會被當成工人不見了）。不重派。
    fn start_failed(&mut self, now: Millis, c: &Checkup) -> Result<bool, Flow> {
        let why = "起查的工人時系統回錯（原文在巡查紀錄）".to_string();
        self.check_end(now, c, State::GaveUp, Err(NotFound { why, did: None }))?;
        Ok(false)
    }

    /// 起 AI 前那兩關（額度與帳號、本機保護清單），條件同平常的 AI 格子；沒過就等。
    fn check_blocked(&mut self, now: Millis) -> bool {
        let gate = if self.config.quota_pause {
            self.gate_check(now)
        } else {
            None
        };
        gate.or_else(|| self.guard_check()).is_some()
    }

    /// 第 5 步：還沒整理就丟到另一條執行緒整理；整理好了才起工人。回有沒有起。
    fn start_check(
        &mut self,
        now: Millis,
        cfg: &Checkups,
        c: &Checkup,
        ran: u64,
        dir: &Path,
        busy: &mut usize,
    ) -> Result<bool, Flow> {
        let key = (c.job, c.run);
        let files = match self.gathering.remove(&key) {
            None => return self.start_gather(now, cfg, c, ran, dir),
            Some(Gathering::Busy(h)) if !h.is_finished() => {
                self.gathering.insert(key, Gathering::Busy(h));
                return Ok(false);
            }
            Some(Gathering::Busy(h)) => match h.join() {
                Ok(Ok(files)) => files,
                Ok(Err(why)) => {
                    let why = format!("紀錄整理不出來：{why}");
                    self.check_end(now, c, State::GaveUp, Err(NotFound { why, did: None }))?;
                    return Ok(false);
                }
                Err(_) => {
                    let why = "整理紀錄時當掉了".to_string();
                    self.check_end(now, c, State::GaveUp, Err(NotFound { why, did: None }))?;
                    return Ok(false);
                }
            },
            Some(Gathering::Ready(files)) => files,
        };
        let unit = self.names.check_unit(c.job);
        match self.start_unit(now, c.job, &unit, |me| {
            me.prepare_check(now, c, &files, dir)
        }) {
            UnitStart::Started => {
                *busy += 1;
                Ok(true)
            }
            UnitStart::Stopped(_) => Err(Flow::Closed),
            UnitStart::Unclear => self.start_failed(now, c),
            UnitStart::Busy(_) | UnitStart::NotYet => {
                self.gathering.insert(key, Gathering::Ready(files));
                Ok(false)
            }
        }
    }

    /// 清掉查原因的資料夾（上一次的派工單、結果、那一包），在另一條執行緒整理這次的紀錄。
    fn start_gather(
        &mut self,
        now: Millis,
        cfg: &Checkups,
        c: &Checkup,
        ran: u64,
        dir: &Path,
    ) -> Result<bool, Flow> {
        if let Err(e) = workspace::remove_tree(dir).and_then(|()| {
            std::fs::create_dir_all(dir).map_err(|e| format!("{} 建不起來：{e}", dir.display()))
        }) {
            self.error(format!("工作 {}：查原因的資料夾準備不好：{e}", c.job));
            return Ok(false);
        }
        let (db, runs, gather, job) = (
            cfg.db.clone(),
            self.config.run_root.clone(),
            cfg.gather,
            c.job,
        );
        let into = pack_dir(dir, c.run);
        let spawned = std::thread::Builder::new()
            .name(format!("checkup-j{job}"))
            .spawn(move || gather(&db, &runs, (job, ran), &into));
        match spawned {
            Ok(h) => {
                self.gathering.insert((c.job, c.run), Gathering::Busy(h));
            }
            Err(e) => {
                let why = format!("整理紀錄的執行緒開不起來：{e}");
                self.check_end(now, c, State::GaveUp, Err(NotFound { why, did: None }))?;
            }
        }
        Ok(false)
    }

    /// 起查的工人前的準備：寫派工單、先記 `running` 再回要起的指令（照收尾的順序：重開時看得到它可能起了）。
    fn prepare_check(
        &mut self,
        now: Millis,
        c: &Checkup,
        files: &[String],
        dir: &Path,
    ) -> Result<WorkerCommand, UnitStart> {
        let pack = pack_dir(dir, c.run);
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
            let order = checkup::order((c.job, c.run), pack.clone(), files, places, ai);
            write_order(dir, &order).map_err(|e| format!("派工單寫不進 {}：{e}", dir.display()))
        });
        if let Err(e) = ready {
            self.error(format!(
                "工作 {}：查原因的派工單組不出來，下一輪再試：{e}",
                c.job
            ));
            return Err(UnitStart::NotYet);
        }
        match self.handle.checkup(running(c, now)) {
            Ok(_) => {}
            Err(StoreError::Closed) => {
                return Err(UnitStart::Stopped(crate::engine::Dispatch::NotYet));
            }
            Err(e) => {
                self.error(format!("工作 {}：記不了正在查停下原因：{e}", c.job));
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

    /// 查到最後（查完、沒查出來、跳過）：寫那一列，真的寫到了才在巡查紀錄記一行。
    fn check_end(
        &mut self,
        now: Millis,
        c: &Checkup,
        state: State,
        got: Result<Found, NotFound>,
    ) -> Result<(), Flow> {
        let said = match &got {
            Ok(f) => {
                let word = Verdict::ALL
                    .iter()
                    .find(|(v, _)| *v == f.verdict)
                    .map_or("", |(_, w)| w);
                format!("判斷：{word}")
            }
            Err(nf) => nf.why.clone(),
        };
        let (verdict, found, advice, why) = match got {
            Ok(f) => (Some(f.verdict), Some(f.found), Some(f.advice), None),
            Err(nf) => (None, nf.did, None, Some(nf.why)),
        };
        let w = CheckupWrite {
            job: c.job,
            run: c.run,
            state,
            verdict,
            found,
            advice,
            why,
            now,
        };
        if self.put_check(w)? {
            let ran = c
                .ran
                .map_or_else(|| "找不到".to_string(), |r| format!("第 {r} 次"));
            let took = c.started_at.map_or_else(String::new, |s| {
                format!("，查了 {} 秒", now.saturating_sub(s) / 1_000)
            });
            self.current.checked.push(format!(
                "查停下原因：工作 {} 停在第 {} 次（整理{ran}）→ {}：{said}{took}",
                c.job,
                c.run,
                ended_word(state)
            ));
        }
        Ok(())
    }

    /// 寫那一列。寫入那支停了回 `Closed`（這一輪停）；其他錯記一筆、回沒寫到（下一輪照資料檔的再來一次）。
    fn put_check(&mut self, w: CheckupWrite) -> Result<bool, Flow> {
        let job = w.job;
        match self.handle.checkup(w) {
            Ok(wrote) => Ok(wrote),
            Err(StoreError::Closed) => Err(Flow::Closed),
            Err(e) => {
                self.error(format!("工作 {job}：查停下原因記不上：{e}"));
                Ok(false)
            }
        }
    }
}

/// 那一包放在查原因資料夾底下哪裡：每次停下各一個名字，上一次留下的整理執行緒還在寫也不會寫進這次的。
fn pack_dir(dir: &Path, run: u64) -> PathBuf {
    dir.join(format!("pack-r{run}"))
}

/// 巡查紀錄那一行：工作、停下編號、答案、做了什麼或為什麼等你、停下到判花多久。
fn acted_line(now: Millis, c: &Checkup, a: &Acted) -> String {
    let said = c.verdict.map_or("", |v| {
        Verdict::ALL
            .iter()
            .find(|(w, _)| *w == v)
            .map_or("", |(_, word)| word)
    });
    let did = match a.action {
        Action::Again => "程式自己重跑停下那一格".to_string(),
        Action::Moved => "工作已經不停在這次，不動".to_string(),
        Action::Wait | Action::Fix | Action::Before => {
            let why = a.why.as_deref().unwrap_or("");
            match &a.refused {
                Some(text) => format!("等你（送出去被拒：{text}）"),
                None => format!("等你（{why}）"),
            }
        }
    };
    format!(
        "照查到的答案動手：工作 {} 停在第 {} 次，判斷：{said} → {did}，停下到判 {} 秒",
        c.job,
        c.run,
        now.saturating_sub(c.at) / 1_000
    )
}

/// 巡查紀錄那行寫的結局。
fn ended_word(state: State) -> &'static str {
    match state {
        State::Done => "查完",
        State::GaveUp => "沒查出來",
        State::Skipped => "跳過",
        State::Todo | State::Running => "還在查",
    }
}

/// 記「在查」：開始查的時間由寫入那層填現在。
fn running(c: &Checkup, now: Millis) -> CheckupWrite {
    CheckupWrite {
        job: c.job,
        run: c.run,
        state: State::Running,
        verdict: None,
        found: None,
        advice: None,
        why: None,
        now,
    }
}
