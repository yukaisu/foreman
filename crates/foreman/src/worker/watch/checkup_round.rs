//! 出錯停下時派查原因的 AI（`Watcher::checkup_round`，巡查每輪在收尾之後叫）。查的 AI 本身在 `worker/checkup.rs`，
//! 排進「要查」在 `store/apply.rs` 的 `write`（跟停下同一筆）。
//!
//! 每筆還沒查完的（`todo`、`running`）照順序看：
//! 1. 工作已經不停在這次（按了重試、放棄、送回去修），或只差使用者按〔合併〕→ `skipped`，查的工人還活著就請它收。
//! 2. `running`：結果檔讀得到 → 收成 `done` 或 `gave_up`；查的工人活著、超過 `limit` → 請它收、`gave_up`；
//!    工人不在又沒結果 → `gave_up`。
//! 3. `todo`，查的工人活著（重開前起的）：派工單是這一次的、還沒交結果 → 當成 `running`；派工單是這一次的、
//!    結果已經交了（上一次試的工人還沒退出）或是上一次停下留下的 → 請它收，等它不在才派。
//! 4. `todo`：停下滿 `wait` 還沒查成 → `gave_up`；還沒到 `next_at` → 等；找不到真的跑過的那次 → `gave_up`；
//!    這件還有別的工人活著、兩種查的 AI 合起來已經有 `store/checkup.rs` 的 `MOST` 支在看、過不了起 AI 前那兩關（額度與帳號、本機保護清單）→ 等。
//! 5. 派：在另一條執行緒整理紀錄（整理要叫 `journalctl`，同步做會讓巡查停住），整理好才先記 `running`、再起工人。
//!
//! 6. 查完、還沒判做什麼的（`action` 空的）：照答案動手（`store/checkup.rs` 的 `act`），判、送、記同一筆；
//!    暫時寫不進去的下一輪再判。
//!
//! 查的 AI 怎麼失敗，工作都不會往下走、不會多送通知：這裡只寫 `checkups` 那一列。查完之後只有第 6 步會動工作。
//! 再派只認三種暫時的失敗：連不上 AI 伺服器、撞額度（`checkup::temporary`）、起工人時系統回錯。停下還沒滿 `wait`
//! 就改回 `todo`、隔 `retry` 再派；滿了記 `gave_up`、算外面的原因。其他失敗分不出下次會不會一樣，直接 `gave_up`，
//! 每一種放手都記是誰的原因（`Fault`），頁頂提醒只算查的這一套自己的。

use super::{Flow, UnitStart, Watcher, Who, ms};
use crate::engine::program::github::needs_merge_press;
use crate::engine::program::workspace::tidy;
use crate::store::checkup::{
    self as checkup_store, Acted, Action, Checkup, CheckupWrite, Fault, State, To, held_said,
};
use crate::store::{JobId, Millis, Read, StoreError};
use crate::worker::checkup::{self, Found, NotFound, Verdict};
use crate::worker::message::{Finish, Launch, RESULT_FILE, read_finish, read_order, write_order};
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
    /// 停下多久還沒查成就放手（還沒派出去、或暫時的失敗一直沒好）。
    pub wait: Duration,
    /// 暫時的失敗（連不上、撞額度、起工人回錯）隔多久再派。
    pub retry: Duration,
    pub gather: Gather,
}

impl Checkups {
    /// 正式的數字：照 `store/checkup.rs` 的 `LIMIT`、`WAIT`（為什麼是這幾個數字寫在那裡；`job show` 與網頁算「最晚幾點有結果」也用那份）。
    /// 同時幾支見同一檔的 `MOST`（兩種查的 AI 合起來數）。
    /// 再派隔 5 分鐘：跟放棄後的收尾連不上時一樣（`tidy::RETRY_AFTER`），30 分鐘內最多派 6 次；連不上時 AI 沒對話就交結果，
    /// 幾乎不花額度，撞額度時帳號停著、起 AI 前那關擋住不會真的派出去。
    /// 什麼時候放寬：巡查紀錄常看到斷線、撞額度的那幾件派滿 30 分鐘才查成、或一直放手，才拉長間隔或 30 分鐘；
    /// 縮短間隔前先看斷線多半多久恢復，比 5 分鐘短很多才縮。
    pub fn new(db: PathBuf) -> Checkups {
        Checkups {
            db,
            limit: checkup_store::LIMIT,
            wait: checkup_store::WAIT,
            retry: tidy::RETRY_AFTER,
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
            self.nobody_checks(now)?;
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
        let mut checking = BTreeSet::new();
        for c in open {
            if self.checkup_one(now, &cfg, &c, alive)? {
                checking.insert(self.names.check_unit(c.job));
            }
        }
        self.act_round(now)?;
        Ok(checking)
    }

    /// 這次控制程式不派人查（不是用 `--ai claude` 開的）：還沒查的每一列當場記成沒查出來（外面的原因），
    /// 不讓它們一直掛著「另一個 AI 在查」。停下後先不列給你（`store/checkup.rs` 的 `hidden_until`）靠這一步收掉，
    /// 不然那幾件要藏到最晚才列出來，其實沒有人會來查。列不出來只記一筆，下一輪再來。
    fn nobody_checks(&mut self, now: Millis) -> Result<(), Flow> {
        let open = match self.reader.open_checkups() {
            Ok(c) => c,
            Err(e) => {
                self.error(format!("列不出要查停下原因的工作：{e}"));
                return Ok(());
            }
        };
        for c in open {
            // 工作已經不停在這次（按了重試、放棄）照正常模式記略過；讀不到的這一輪不動。
            let (to, why) = match self.still_here(&c) {
                Here::Yes => (
                    To::GaveUp(Fault::Outside),
                    "這次控制程式沒開查原因（不是用 --ai claude 開的），沒有人會來查".to_string(),
                ),
                Here::No(why) => (To::Skipped, why),
                Here::Unknown => continue,
            };
            self.check_end(now, &c, to, Err(NotFound { why, did: None }))?;
        }
        Ok(())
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
                self.check_end(now, c, To::Skipped, gave_up(why))?;
                return Ok(false);
            }
            Here::Unknown => return Ok(up && c.state == State::Running),
        }
        // 第 2 步。
        if c.state == State::Running {
            return self.watch_check(now, cfg, c, up, &dir);
        }
        // 第 3 步。拿掉這段 tests/checkup_flow.rs 重開那幾列紅。
        // 派工單是這一次的、結果已經在：上一次試的工人交完結果還沒退出（再派時同一件同時最多一個查的工人），
        // 請它收、等它不在。不判這個會把它當成還在查、一直讀到同一份結果；拿掉 `spent` 那支紅。
        if up {
            let ours = matches!(read_order(&dir), Ok(Some(o)) if o.job == c.job && o.run == c.run);
            let spent = ours && dir.join(RESULT_FILE).exists();
            if ours && !spent {
                self.put_check(write_of(c, To::Adopted, now))?;
                return Ok(true);
            }
            self.wind_down(now, &unit);
            if !spent || now.saturating_sub(c.at) < ms(cfg.wait) {
                return Ok(false);
            }
        }
        // 第 4 步。
        if now.saturating_sub(c.at) >= ms(cfg.wait) {
            self.gathering.remove(&(c.job, c.run));
            let min = cfg.wait.as_secs() / 60;
            let why = match &c.why {
                Some(last) => format!("停下滿 {min} 分鐘還沒查成；上一次：{last}"),
                None => format!("停下 {min} 分鐘還沒派出去"),
            };
            self.check_end(now, c, To::GaveUp(Fault::Outside), gave_up(why))?;
            return Ok(false);
        }
        // 暫時的失敗之後還沒到再派的時間。拿掉這段 tests/checkup_flow.rs 數再派間隔那支紅。
        if c.next_at.is_some_and(|t| now < t) {
            return Ok(false);
        }
        let Some(ran) = c.ran else {
            let why = "找不到真的跑過的那次".to_string();
            self.check_end(now, c, To::GaveUp(Fault::Outside), gave_up(why))?;
            return Ok(false);
        };
        let prefix = self.names.job_prefix(c.job);
        let others = alive.iter().any(|u| u.starts_with(&prefix) && *u != unit);
        // 空位兩種查的 AI 一起數（`lookers_full`）。拿掉 tests/checkup_flow.rs 同時 2 件、tests/stall_flow.rs 看卡住占位那兩支紅。
        if others || self.lookers_full() || self.check_blocked(now) {
            return Ok(false);
        }
        // 第 5 步。
        self.start_check(now, cfg, c, ran, &dir)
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
                    Ok(found) => self.check_end(now, c, To::Done, Ok(found))?,
                    Err(nf) => self.ai_failed(now, cfg, c, Some(&finish), nf, Fault::Own)?,
                }
                return Ok(false);
            }
            Ok(None) => {}
            Err(e) => {
                let why = format!("查的 AI 交的結果讀不懂：{e}");
                let nf = NotFound { why, did: None };
                self.ai_failed(now, cfg, c, None, nf, Fault::Own)?;
                return Ok(false);
            }
        }
        // 工人沒交結果就不在：AI 自己壞掉時工人照樣會交結果，走到這裡是工人被外面砍掉（重開機、記憶體不夠）。
        if !up {
            let why = "查的工人沒交結果就不在了".to_string();
            let nf = NotFound { why, did: None };
            self.ai_failed(now, cfg, c, None, nf, Fault::Outside)?;
            return Ok(false);
        }
        if now.saturating_sub(c.started_at.unwrap_or(c.at)) >= ms(cfg.limit) {
            self.wind_down(now, &self.names.check_unit(c.job));
            let why = format!("查超過 {} 分鐘", cfg.limit.as_secs() / 60);
            let nf = NotFound { why, did: None };
            self.ai_failed(now, cfg, c, None, nf, Fault::Own)?;
            return Ok(false);
        }
        Ok(true)
    }

    /// 查的 AI 失敗（出錯、說沒查完、撞額度、反問、答案讀不懂、逾時、不見）。連不上、撞額度（`checkup::temporary`）
    /// 隔 `retry` 再派（`check_later`）；其他記沒查出來、算 `fault` 的原因，它寫過的發現照存。
    /// Claude Code 自己回報出錯時原值接在原因前面。
    fn ai_failed(
        &mut self,
        now: Millis,
        cfg: &Checkups,
        c: &Checkup,
        finish: Option<&Finish>,
        mut nf: NotFound,
        fault: Fault,
    ) -> Result<(), Flow> {
        if let Some(err) = finish.and_then(checkup::temporary) {
            return self.check_later(now, cfg, c, err, nf.did);
        }
        if let Some(err) = finish.and_then(|f| f.ai_error.as_ref()) {
            let raw = serde_json::to_string(err).unwrap_or_default();
            nf.why = format!("Claude Code 出錯（{raw}）：{}", nf.why);
        }
        self.check_end(now, c, To::GaveUp(fault), Err(nf))
    }

    /// 起工人時系統回錯：同一輪改回等著、隔 `retry` 再派（多半是系統那一刻忙），不留在 `running`
    /// （不然下一輪會被當成工人不見了）。
    fn start_failed(&mut self, now: Millis, cfg: &Checkups, c: &Checkup) -> Result<bool, Flow> {
        let err = "起查的工人時系統回錯（原文在巡查紀錄）".to_string();
        // `c` 是記在查之前讀的：巡查紀錄那行的派了幾次照剛記的這次算。
        let sent = Checkup {
            tries: c.tries + 1,
            ..c.clone()
        };
        self.check_later(now, cfg, &sent, err, None)?;
        Ok(false)
    }

    /// 暫時的失敗：停下還沒滿 `wait` → 改回等著、`retry` 之後再派，原因寫這次的錯；滿了 → 記沒查出來、算外面的原因，
    /// 原因帶這次的錯。拿掉 30 分鐘那段 tests/checkup_flow.rs 的上限那支紅。
    fn check_later(
        &mut self,
        now: Millis,
        cfg: &Checkups,
        c: &Checkup,
        err: String,
        did: Option<String>,
    ) -> Result<(), Flow> {
        if now.saturating_sub(c.at) >= ms(cfg.wait) {
            let min = cfg.wait.as_secs() / 60;
            let why = format!("停下滿 {min} 分鐘還沒查成；上一次：{err}");
            return self.check_end(
                now,
                c,
                To::GaveUp(Fault::Outside),
                Err(NotFound { why, did }),
            );
        }
        let next_at = now + ms(cfg.retry);
        let nf = NotFound {
            why: err,
            did: None,
        };
        self.check_end(now, c, To::Later { next_at }, Err(nf))
    }

    /// 起 AI 前那兩關（額度與帳號、本機保護清單），條件同平常的 AI 格子；沒過就等。看有沒有卡住那支也用。
    pub(super) fn check_blocked(&mut self, now: Millis) -> bool {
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
                    let nf = NotFound { why, did: None };
                    self.check_end(now, c, To::GaveUp(Fault::Own), Err(nf))?;
                    return Ok(false);
                }
                Err(_) => {
                    let why = "整理紀錄時當掉了".to_string();
                    let nf = NotFound { why, did: None };
                    self.check_end(now, c, To::GaveUp(Fault::Own), Err(nf))?;
                    return Ok(false);
                }
            },
            Some(Gathering::Ready(files)) => files,
        };
        let unit = self.names.check_unit(c.job);
        match self.start_unit(now, (c.job, Who::Job), &unit, |me| {
            me.prepare_check(now, c, &files, dir)
        }) {
            UnitStart::Started => Ok(true),
            UnitStart::Stopped(_) => Err(Flow::Closed),
            UnitStart::Unclear => self.start_failed(now, cfg, c),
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
            // 開不起執行緒是這台電腦那一刻資源不夠，不是查的這一套壞了。
            Err(e) => {
                let why = format!("整理紀錄的執行緒開不起來：{e}");
                let nf = NotFound { why, did: None };
                self.check_end(now, c, To::GaveUp(Fault::Outside), Err(nf))?;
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
            let mut order = checkup::order((c.job, c.run), pack.clone(), files, places, ai);
            // 撞額度照平常 AI 格子：工人當場收掉 AI、交撞額度，`take_quota` 停帳號，起 AI 前那關擋到額度恢復，
            // 這一列隔 `retry` 再派。`order` 本身關著（考試直接用它）。拿掉這行 tests/checkup_flow.rs 撞額度那支紅。
            order.quota_pause = self.config.quota_pause;
            write_order(dir, &order).map_err(|e| format!("派工單寫不進 {}：{e}", dir.display()))
        });
        if let Err(e) = ready {
            self.error(format!(
                "工作 {}：查原因的派工單組不出來，下一輪再試：{e}",
                c.job
            ));
            return Err(UnitStart::NotYet);
        }
        match self.handle.checkup(write_of(c, To::Sent, now)) {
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

    /// 查到最後（查完、沒查出來、跳過）或改回等著再派：寫那一列，真的寫到了才在巡查紀錄記一行（派了幾次、是誰的原因）。
    fn check_end(
        &mut self,
        now: Millis,
        c: &Checkup,
        to: To,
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
            to,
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
            // 只有真的在查的那列才印查了幾秒：等著再派的那列，開始查的時間是上一次派出去的。
            let took = (c.started_at.filter(|_| c.state == State::Running))
                .map_or_else(String::new, |s| {
                    format!("，查了 {} 秒", now.saturating_sub(s) / 1_000)
                });
            let whose = match to {
                To::GaveUp(Fault::Own) => "，算查的這一套自己的",
                To::GaveUp(Fault::Outside) => "，算外面的原因",
                _ => "",
            };
            self.current.checked.push(format!(
                "查停下原因：工作 {} 停在第 {} 次（整理{ran}）→ {}：{said}{took}（派了 {} 次{whose}）",
                c.job,
                c.run,
                ended_word(to),
                c.tries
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
    let did = match (&a.refused, a.action) {
        (Some(text), _) => format!("等你（送出去被拒：{text}）"),
        (None, Action::Again) => "程式自己重跑停下那一格".to_string(),
        (None, Action::Fix) => "程式帶著查到的原因退回去給 AI 改".to_string(),
        (None, Action::Moved) => "工作已經不停在這次，不動".to_string(),
        (None, Action::Wait | Action::Before) => {
            format!("等你（{}）", held_said(a.why.as_deref()))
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
fn ended_word(to: To) -> &'static str {
    match to {
        To::Done => "查完",
        To::GaveUp(_) => "沒查出來",
        To::Skipped => "跳過",
        To::Later { .. } => "等一下再派",
        To::Sent | To::Adopted => "還在查",
    }
}

/// 記「在查」（派出去、或認回重開前起的）：開始查的時間由寫入那層填現在。
fn write_of(c: &Checkup, to: To, now: Millis) -> CheckupWrite {
    CheckupWrite {
        job: c.job,
        run: c.run,
        to,
        verdict: None,
        found: None,
        advice: None,
        why: None,
        now,
    }
}
