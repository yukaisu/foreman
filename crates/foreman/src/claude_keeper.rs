//! 控制程式開著時管 Claude Code 的版本（`foreman run --ai claude`）：每隔一段時間（預設 10 分鐘）看 PATH 上那支換版了沒，
//! 新版沒驗過就在背景驗（另一條執行緒跑 `claude-check` 同一個函式），過了之後新派的工人改用新版；
//! 正在用的那一份被刪掉、或有人手動重驗它沒過時，退回上一個驗過的。
//! 一個能用的都沒有時不停控制程式，只停 AI：把 `worker::watch::AiProgram` 那一格清空（起 AI 前那一關就擋下），
//! 印一句 `AI 沒在跑：<原因>`、頁頂同一句，每分鐘再看；有了就填上、印 `AI 可以跑了：…`，不用重開。
//! 換版只改那一格，巡查本身不知道換版這件事。
//!
//! 該怎麼做全照 `claude_versions::decide`；這裡只管什麼時候看、背景驗怎麼起與收、哪些原因印過了：
//! - 什麼時候看：巡查每一輪開頭叫一次 `round`，到了 `every`（手上沒有版本時最多 `LOST_EVERY`）、正在用的那份不見了、或背景驗剛結束才看。
//!   每次看都重新在 PATH 上找 `claude`：開場時沒裝、之後才裝的也接得上。
//! - 背景驗同時最多一條；它拿著紀錄的鎖驗完整輪，跟人手動跑的 `claude-check` 互擋（後到的回「另一個在跑」）。
//! - 不用候選的原因，同一種、同一版只印一次（`said`），開場 `pin` 印過的也算：不然每 10 分鐘重印一次。
//! - 「AI 沒在跑」那句不走 `said`，跟上次交出去的提醒不同就印：停、好、又停在同一句時第二次也要印，
//!   換版腳本（`scripts/stage.sh`）靠紀錄裡最後一句認 AI 在不在跑。
//! - 版本紀錄讀不懂、被刪掉、或有人手動重驗正在用的那版沒驗成時，正在用的那份檔還在就繼續用它（見 `look_using`）。
//! - 頁頂提醒（`Turn::alert`，呼叫的一方寫進資料檔）每次看版本照判斷結果算，跟印不印那行分開：印的只印一次，
//!   提醒要一直開著到原因解除（換到驗過的版本）。手上有版本時：新版沒過、沒驗成、紀錄讀不懂、背景驗當掉或沒結果、退回上一個時開；
//!   用的是驗過的最新版時收；還沒驗、等再試（原文有分鐘數，一直換，收起也收不住）不動。
//!   手上沒有版本時：每一種原因（`Idle`）都開，句子裡不放會一直變的數字；接上就收。
//!   沒給 7 天那道擋時不開「AI 沒在跑」那則：頁頂已經有起 AI 前那幾關的那則（`worker::gate`）。
//!
//! 刻意不處理：
//! - 看版本要跑 `--version` 時最多卡 `VERSION_TIMEOUT`（10 秒），那一輪巡查跟著晚；比巡查當成自己停過的 30 秒短。
//! - 驗到一半 PATH 又換版：驗完的那版不換，下一次看版本時驗最新的。
//! - 背景驗當掉（foreman 自己的程式出錯，不是 Claude Code 的問題），或驗完紀錄裡卻沒有這一版的結果（讀不到複製那份的版本號、
//!   過了卻寫不進紀錄）：這次開著期間不再驗同一版，重開控制程式才會再驗；同一版重驗多半一樣，每一輪再起一條會白用額度。

use crate::claude_versions::{
    self, Action, Candidate, Detector, Failed, Passed, Paths, UNREADABLE_TAIL, Why,
};
use crate::cmd_claude_check::{Setup, Verdict, sweep_leftovers};
use crate::cmd_job::{self, shell_word};
use crate::cmd_run::find_claude;
use crate::cmd_table::say;
use crate::store::Millis;
use crate::taipei;
use crate::worker::watch::AiProgram;
use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

/// 多久看一次版本（毫秒），也是 `--claude-every` 的上限：Claude Code 一兩天升一版，10 分鐘內發現夠快；
/// 看一次只比對捷徑指到的檔（沒變不跑 `--version`）。什麼時候改：升版後要更快換過去，或看一次的時間在總結行看得出來時。
pub const EVERY_MS: u64 = 600_000;

/// 手上沒有能用的版本時最多隔多久看一次：AI 都停著，修好之後要快點接上。看一次只讀一個小檔、看幾個檔在不在。
/// 換成 `every` 的話 tests/claude_keeper.rs 的 `manual_pass_connects_within_a_minute` 會紅。
pub const LOST_EVERY: Duration = Duration::from_secs(60);

/// 「AI 沒在跑」那句的開頭。換版腳本（`scripts/stage.sh`）認這幾個字，兩邊由 tests/stage_script.rs 比對。
pub const IDLE_HEAD: &str = "AI 沒在跑：";
/// 接上驗過的版本那句的開頭；換版腳本也認。
pub const READY_HEAD: &str = "AI 可以跑了：";

/// 跑一輪驗。正式的是 `Real`；測試傳假的（直接寫紀錄），不起工人。
pub trait Verify: Clone + Send + 'static {
    fn verify(&self, paths: &Paths, candidate: &Path, stop: &AtomicBool) -> Verdict;
    /// 驗不了的原因（驗了一定不過）；有原因就不在背景驗。
    fn cannot(&self) -> Option<&'static str> {
        None
    }
}

/// 正式的驗：跟 `claude-check` 同一個函式，算控制程式自己驗的（沒驗成的次數接著數）；每一行直接印。
#[derive(Debug, Clone)]
pub struct Real {
    pub setup: Setup,
}

impl Verify for Real {
    fn verify(&self, paths: &Paths, candidate: &Path, stop: &AtomicBool) -> Verdict {
        crate::cmd_claude_check::verify(paths, candidate, &self.setup, stop, false, &mut |l| say(l))
    }

    /// 沒給 7 天那道擋：第 1 項一定不過，驗了還會把新版記成沒過（之後設好擋也不會自動重驗），所以不驗。
    fn cannot(&self) -> Option<&'static str> {
        self.setup
            .prepend
            .is_none()
            .then_some(crate::cmd_claude_check::NO_PREPEND)
    }
}

/// 開場 `pin` 交給 `Keeper` 的。
#[derive(Debug)]
pub struct Pinned {
    /// 挑到的那一份；沒有驗過、能用的是空的。
    pub using: Option<Passed>,
    /// 讀過版本的（捷徑沒變就不再跑 `--version`）。
    pub detector: Detector,
    /// 印過的原因（`said_key`）。
    pub said: BTreeSet<String>,
    /// 照開場的判斷算的頁頂提醒（意思同 `Turn::alert`；呼叫的一方拿到寫入權後寫）。
    pub alert: Option<Option<String>>,
    /// 開場拿不到驗的鎖時的原因（`Elsewhere`、`Lock`），意思同 `Keeper::held`。
    pub held: Option<Idle>,
}

/// 一輪 `round` 的結果：要印的行（呼叫的一方印，測試拿得到）與頁頂提醒。
#[derive(Debug, Default, PartialEq, Eq)]
pub struct Turn {
    pub lines: Vec<String>,
    /// 升版檢查那則提醒（`store::ALERT_CLAUDE_CHECK`）：`Some(Some(原文))` 開著、`Some(None)` 收掉、`None` 不動。
    /// 跟上次交出去的一樣時是 `None`：同一則不每輪重寫。
    pub alert: Option<Option<String>>,
}

/// 手上沒有能用的版本、AI 沒在跑的原因。每一種的字在 `idle_text`。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Idle {
    /// 正在背景驗。
    Checking { version: String },
    /// 有人在手動驗（拿著鎖）。
    Elsewhere,
    /// 沒驗成，到 `next_at` 自己再試。
    Waiting { version: String, next_at: Millis },
    /// 驗了沒過。
    Failed(Failed),
    /// 試了 `tries` 次都沒驗成。
    GaveUp { version: String, tries: u32 },
    /// 找不到 Claude Code，或問不出它是哪一版。
    NoProgram(String),
    /// 版本紀錄讀不到（權限、磁碟）。
    Record(String),
    /// 驗之前要占住的那個檔開不了（權限、磁碟）。
    Lock(String),
    /// 背景驗當掉。
    Crashed { version: String },
    /// 驗完紀錄裡卻沒有結果。
    NoResult { version: String },
}

impl From<Why> for Idle {
    fn from(why: Why) -> Idle {
        match why {
            Why::NotChecked { version } => Idle::Checking { version },
            Why::Waiting { version, next_at } => Idle::Waiting { version, next_at },
            Why::Failed(f) => Idle::Failed(f),
            Why::GaveUp { version, tries } => Idle::GaveUp { version, tries },
            Why::Unreadable(w) => Idle::NoProgram(w),
            // 只有手上有版本時才會回這個，那時走 `lose`、不會到這裡；照字面寫出來。
            Why::AllGone { gone } => Idle::NoProgram(format!("驗過的 {gone} 那一份不見了")),
        }
    }
}

/// 這次開著不再自動驗某一版的原因。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Skip {
    Crashed,
    NoResult,
}

impl Skip {
    fn idle(self, version: String) -> Idle {
        match self {
            Skip::Crashed => Idle::Crashed { version },
            Skip::NoResult => Idle::NoResult { version },
        }
    }

    /// 手上有版本時印的那一行：`using` 是先用的那版。
    fn line(self, version: &str, using: &str, cmd: &str) -> String {
        match self {
            Skip::Crashed => format!(
                "背景驗 Claude Code {version} 當掉了（foreman 自己的程式出錯，請回報）：先用驗過的 {using}，這次開著不再驗這一版；要驗手動跑 {cmd}"
            ),
            Skip::NoResult => format!(
                "背景驗 Claude Code {version} 結束了，紀錄裡卻沒有結果（原因看上面「驗 …」那幾行）：先用驗過的 {using}，這次開著不再驗這一版；要驗手動跑 {cmd}"
            ),
        }
    }
}

/// 在哪裡找 `claude`、人手動驗的指令要帶的那幾樣。
#[derive(Debug, Clone)]
pub struct Whereabouts {
    /// 找 `claude` 的 PATH（控制程式自己的）。
    pub path_env: String,
    /// 這支 foreman 的完整路徑：另一支的檢查指紋可能不同，用它驗了不算數。開場記下的，換版後再問系統會多「(deleted)」。
    pub exe: PathBuf,
    /// 資料檔的完整路徑。
    pub db: PathBuf,
    /// 放 7 天那道擋的資料夾。
    pub prepend: Option<String>,
}

impl Whereabouts {
    fn cmd(&self, program: &Path) -> String {
        check_cmd(&self.exe, program, &self.db, self.prepend.as_deref())
    }
}

/// 控制程式開著時管 Claude Code 版本的那一塊（見檔頭）。
pub struct Keeper<V: Verify> {
    paths: Paths,
    at: Whereabouts,
    /// 換版用的那一格，跟看著工人的那一塊共用。
    slot: AiProgram,
    /// 正在用的；空的＝沒有能用的，`slot` 也是空的。
    using: Option<Passed>,
    detector: Detector,
    every: Duration,
    /// 下一次看版本的時間；`None` 是下一輪馬上看。
    next_look: Option<Instant>,
    /// 在背景驗哪一版、那條執行緒。
    job: Option<(String, JoinHandle<Verdict>)>,
    /// 上一次背景驗拿不到鎖的原因（`Elsewhere`、`Lock`）。再起的那一條結束之前句子照舊寫這個，不換成「正在驗」：
    /// 不然每分鐘兩句來回寫。
    held: Option<Idle>,
    /// 印過的「不換」原因（`said_key`）。
    said: BTreeSet<String>,
    /// 這次開著不再自動驗的版本與原因。
    skip: BTreeMap<String, Skip>,
    /// 剛驗完（結果不是「拿不到鎖」）的版本：只在收完後的下一次看版本用一次。
    done: Option<String>,
    /// 上次交出去的提醒（意思同 `Turn::alert`）；`None` 是還沒交過。
    shown: Option<Option<String>>,
    /// 退回上一個驗過的之後還沒換到別版：這段期間看到「用正在用的」不收退回那則提醒。
    fell_back: bool,
    /// 叫背景驗停：不用主程式的 `stop`，巡查也會因為寫入停了而結束，那時 `stop` 不是真的；`finish` 統一設。
    bg_stop: Arc<AtomicBool>,
    verify: V,
}

/// 這一次看版本看到的。
struct Seen {
    candidate: Candidate,
    /// PATH 上那支；找不到是空的（那時 `candidate` 一定是讀不到，用不到路徑）。
    program: PathBuf,
    /// 人手動驗它的指令。
    cmd: String,
    /// 剛驗完的版本（`Keeper::done`）。
    done: Option<String>,
}

impl<V: Verify> Keeper<V> {
    /// `every` 是多久看一次版本；第一輪馬上看（開場遇到沒驗過的新版、或一份驗過的都沒有，巡查一開始就起背景驗）。
    pub fn new(
        paths: Paths,
        at: Whereabouts,
        slot: AiProgram,
        pinned: Pinned,
        every: Duration,
        verify: V,
    ) -> Keeper<V> {
        Keeper {
            paths,
            at,
            slot,
            using: pinned.using,
            detector: pinned.detector,
            every,
            next_look: None,
            job: None,
            held: pinned.held,
            said: pinned.said,
            shown: pinned.alert,
            fell_back: false,
            skip: BTreeMap::new(),
            done: None,
            bg_stop: Arc::new(AtomicBool::new(false)),
            verify,
        }
    }

    /// 正在用的那一份；沒有能用的是空的。
    pub fn using(&self) -> Option<&Passed> {
        self.using.as_ref()
    }

    /// 在背景驗哪一版（執行緒結束了、還沒在 `round` 收的也算）。
    pub fn verifying(&self) -> Option<&str> {
        self.job.as_ref().map(|(v, _)| v.as_str())
    }

    /// 跑過幾次 `--version`。
    pub fn asked(&self) -> u32 {
        self.detector.asked
    }

    /// 巡查每一輪開頭叫一次。`now` 給判斷表算再試的時間，`at` 算多久看一次。
    pub fn round(&mut self, now: Millis, at: Instant) -> Turn {
        let mut turn = Turn::default();
        let gone = self.using.as_ref().is_some_and(|p| !p.path.is_file());
        let mut look = gone || self.next_look.is_none_or(|t| at >= t);
        if self.job.as_ref().is_some_and(|(_, h)| h.is_finished())
            && let Some((version, handle)) = self.job.take()
        {
            // 拿不到鎖：不記也不算剛驗完，等下一次看版本；不然每一輪都會再起一條、馬上又回這個。
            let held = match handle.join() {
                Ok(Verdict::Busy(_)) => Some(Idle::Elsewhere),
                Ok(Verdict::NoLock(why)) => Some(Idle::Lock(why)),
                Ok(_) => {
                    self.done = Some(version);
                    None
                }
                Err(_) => {
                    self.crash(version, &mut turn);
                    None
                }
            };
            look = held.is_none() || gone;
            self.held = held;
            if let Some(why) = self.held.clone().filter(|_| !look) {
                self.next_look = Some(at + self.gap());
                if self.using.is_none() {
                    self.idle(&why, "", &mut turn);
                }
            }
        }
        if look {
            self.look(now, at, &mut turn);
        }
        turn
    }

    /// 現在該隔多久看一次。
    fn gap(&self) -> Duration {
        match self.using {
            Some(_) => self.every,
            None => self.every.min(LOST_EVERY),
        }
    }

    /// 控制程式要停時叫（巡查結束後、丟掉巡查之前）：有背景驗在跑就叫它停、等它收掉驗的工人、不記結果。
    pub fn finish(mut self, out: &mut dyn FnMut(&str)) {
        let Some((_, handle)) = self.job.take() else {
            return;
        };
        if !handle.is_finished() {
            out("等背景驗收掉驗的工人（最多約半分鐘），再按一次 Ctrl-C 馬上停");
        }
        self.bg_stop.store(true, Ordering::SeqCst);
        let _ = handle.join();
    }

    /// 看一次版本，照判斷表做。手上有沒有版本變了就照新的樣子同一輪再判一次；最多兩次，不一直繞。
    fn look(&mut self, now: Millis, at: Instant, turn: &mut Turn) {
        let (candidate, program) = match find_claude(&self.at.path_env) {
            Ok(p) => (self.detector.detect(&p), p),
            Err(why) => (Candidate::Unreadable(why), PathBuf::from("claude")),
        };
        let seen = Seen {
            cmd: self.at.cmd(&program),
            candidate,
            program,
            done: self.done.take(),
        };
        for _ in 0..2 {
            let again = match self.using.clone() {
                Some(using) => self.look_using(&using, &seen, now, turn),
                None => self.look_idle(&seen, now, turn),
            };
            if !again {
                break;
            }
        }
        self.next_look = Some(at + self.gap());
    }

    /// 手上有版本 `using` 時看一次。回真：手上的沒了（`lose`），要照「手上沒有」再判一次。
    fn look_using(&mut self, using: &Passed, seen: &Seen, now: Millis, turn: &mut Turn) -> bool {
        let here = using.path.is_file();
        let v = using.version.clone();
        // 讀不懂時判斷表會把還在的那份當成不見了；自動驗又會把整份紀錄蓋掉。所以這段期間什麼都不換、不驗。
        let mut record = match claude_versions::read_record(&self.paths) {
            Ok((r, None)) => r,
            Ok((_, Some(_))) | Err(_) if !here => {
                self.lose("那一份不見了", turn);
                return true;
            }
            Ok((_, Some(why))) | Err(why) => {
                let why = why
                    .strip_suffix(UNREADABLE_TAIL)
                    .unwrap_or(&why)
                    .to_string();
                let line =
                    format!("{why}：先照舊用驗過的 {v}；修好或刪掉紀錄之前不換版、也不在背景驗");
                self.once(format!("record {why}"), line.clone(), turn);
                self.want(Some(line), turn);
                return false;
            }
        };
        // 正在用的那份檔還在、紀錄裡卻不算驗過（紀錄被刪掉、或有人手動重驗它沒驗成）：在記憶體裡補回來再判，
        // 不寫回檔。手動重驗沒過的不補：那一版不該再派，判斷表自然走退回或沒有能用的。只看現在這套檢查判的沒過：
        // 換版前新版拿自己那套先驗、沒過，不影響還在跑的這一支。
        let manual_failed = record.failed_now(&v).is_some();
        if here && !manual_failed && record.passed(&v).is_none() {
            record.pass(using.clone());
        }
        let what = if manual_failed {
            "手動重驗沒過"
        } else {
            "那一份不見了"
        };
        let present = |p: &Path| p.is_file();
        let action = claude_versions::decide(&record, &seen.candidate, now, Some(&v), &present);
        match action {
            Action::Use(p) if p.version == v => {
                self.using = Some(p);
                if !self.fell_back {
                    self.want(None, turn);
                }
            }
            Action::Use(p) => {
                turn.lines.push(format!(
                    "換到 Claude Code {}：之後新派的工人用它；已經在跑的工人照舊用 {v} 做完",
                    p.version
                ));
                self.switch(p, turn);
                self.fell_back = false;
                self.want(None, turn);
            }
            Action::Fallback { gone, to } => {
                let line = format!(
                    "正在用的 Claude Code {gone} {what}：退回上一個驗過的 {}，之後新派的工人用它",
                    to.version
                );
                turn.lines.push(line.clone());
                self.switch(to, turn);
                self.fell_back = true;
                self.want(Some(line), turn);
            }
            Action::Keep {
                why: Why::NotChecked { version },
                ..
            } => self.check_newer(version, &v, seen, turn),
            Action::Keep { why, .. } => {
                let line = why_text(&why, &seen.cmd, &v);
                if let Some(open) = alert_for(&why, &line) {
                    self.want(open, turn);
                }
                self.once(said_key(&why), line, turn);
            }
            Action::Stop(Why::AllGone { .. }) => {
                self.lose(what, turn);
                return true;
            }
            // 正在用的那份在就一定有舊的，判斷表不會回這兩種；回了是程式錯，這一輪不動。
            other @ (Action::CheckNow { .. } | Action::Stop(_)) => turn.lines.push(format!(
                "看 Claude Code 版本時判斷表回了不該回的 {other:?}（程式錯，請回報）：先照舊用 {v}"
            )),
        }
        false
    }

    /// 手上有 `v`，PATH 上是還沒驗的 `version`：在背景驗。
    fn check_newer(&mut self, version: String, v: &str, seen: &Seen, turn: &mut Turn) {
        // 當掉、沒結果的那一版：那時印過了，不再起也不再印。提醒沒開著（剛接上版本時收掉的）才補開。
        if let Some(skip) = self.skip.get(&version) {
            if !matches!(self.shown, Some(Some(_))) {
                let line = skip.line(&version, v, &seen.cmd);
                self.want(Some(line), turn);
            }
            return;
        }
        // 剛驗完、紀錄裡卻還是沒驗過（讀不到複製那份的版本號、過了卻寫不進紀錄）：再起只會一樣，
        // 而且每一輪都會再起一條、白用額度。這次開著不再驗，交給人。
        if seen.done.as_deref() == Some(version.as_str()) {
            let line = Skip::NoResult.line(&version, v, &seen.cmd);
            turn.lines.push(line.clone());
            self.want(Some(line), turn);
            self.skip.insert(version, Skip::NoResult);
            return;
        }
        if let Some(cannot) = self.verify.cannot() {
            self.once(
                cannot_key(&version),
                format!(
                    "Claude Code 有新版 {version}，不在背景驗：{cannot}；設好那道擋、重開控制程式才會驗"
                ),
                turn,
            );
            return;
        }
        if self.job.is_none() {
            self.start(version.clone(), &seen.program, turn);
        }
        let why = Why::NotChecked { version };
        self.once(said_key(&why), why_text(&why, &seen.cmd, v), turn);
    }

    /// 手上沒有版本時看一次。回真：接上了，要照「手上有」再判一次（同一輪就處理沒驗過或沒過的新版）。
    fn look_idle(&mut self, seen: &Seen, now: Millis, turn: &mut Turn) -> bool {
        // 讀不懂（檔在、內容壞）當成空的重驗，跟開場一樣：手上已經沒有要保護的那一份了。讀不到就不驗，等人修。
        let record = match claude_versions::read_record(&self.paths) {
            Ok((r, _)) => r,
            Err(why) => {
                self.idle(&Idle::Record(why), &seen.cmd, turn);
                return false;
            }
        };
        let present = |p: &Path| p.is_file();
        let why = match claude_versions::decide(&record, &seen.candidate, now, None, &present) {
            Action::Use(p) | Action::Keep { using: p, .. } | Action::Fallback { to: p, .. } => {
                // 沒給 7 天那道擋時還是一支都不起，不說可以跑。
                if self.verify.cannot().is_none() {
                    turn.lines.push(format!(
                        "{READY_HEAD}用 Claude Code {}，驗過的那一份：{}",
                        p.version,
                        p.path.display()
                    ));
                }
                self.switch(p, turn);
                self.fell_back = false;
                self.want(None, turn);
                return true;
            }
            Action::CheckNow { version } => match self.start_idle(version, seen, turn) {
                Some(idle) => idle,
                None => return false,
            },
            Action::Stop(why) => Idle::from(why),
        };
        // 還在驗的那一條可能會過（驗到一半 PATH 換成別版時）：先說在驗。
        let why = match &self.job {
            Some((version, _)) => self.held.clone().unwrap_or_else(|| Idle::Checking {
                version: version.clone(),
            }),
            None => why,
        };
        self.idle(&why, &seen.cmd, turn);
        false
    }

    /// 手上沒有版本、PATH 上的 `version` 該驗：起背景驗。回不起的原因或「正在驗」；沒給 7 天那道擋時不驗、回空的。
    fn start_idle(&mut self, version: String, seen: &Seen, turn: &mut Turn) -> Option<Idle> {
        if let Some(cannot) = self.verify.cannot() {
            self.once(
                cannot_key(&version),
                format!("還沒有驗過的 Claude Code，{version} 先不驗：{cannot}"),
                turn,
            );
            self.want(None, turn);
            return None;
        }
        if seen.done.as_deref() == Some(version.as_str()) {
            self.skip.insert(version.clone(), Skip::NoResult);
        }
        if let Some(skip) = self.skip.get(&version) {
            return Some(skip.idle(version));
        }
        if self.job.is_none() {
            self.start(version.clone(), &seen.program, turn);
        }
        Some(Idle::Checking { version })
    }

    /// 手上的那一份不能用了、也沒有上一個：清空那一格，之後的 AI 步驟先等。已經在跑的工人不動。
    fn lose(&mut self, what: &str, turn: &mut Turn) {
        self.slot.clear();
        self.fell_back = false;
        // 手上有版本那段時間拿不到鎖的原因早就過時：不清的話自己正在驗，句子卻說別人在驗、或叫人去修沒壞的檔。
        self.held = None;
        if let Some(was) = self.using.take() {
            turn.lines.push(format!(
                "正在用的 Claude Code {} {what}，也沒有別的驗過的版本；已經在跑的工人照舊用它做完",
                was.version
            ));
        }
    }

    /// 交出「AI 沒在跑」那句：提醒換成它，跟上次交的不同才印（沒給 7 天那道擋時只收掉舊的提醒，見檔頭）。
    fn idle(&mut self, why: &Idle, cmd: &str, turn: &mut Turn) {
        if self.verify.cannot().is_some() {
            self.want(None, turn);
            return;
        }
        let line = idle_text(why, cmd);
        if self.want(Some(line.clone()), turn) {
            turn.lines.push(line);
        }
    }

    /// 換到 `to`：改那一格、記成正在用的，只留正在用的與上一個驗過的。
    fn switch(&mut self, to: Passed, turn: &mut Turn) {
        self.slot.set(to.path.to_string_lossy().into_owned());
        turn.lines.extend(keep_two(&self.paths, &to.version));
        self.using = Some(to);
    }

    /// 在另一條執行緒驗 PATH 上那支。起不了就下一次看版本再試。
    fn start(&mut self, version: String, program: &Path, turn: &mut Turn) {
        let (verify, paths, program, stop) = (
            self.verify.clone(),
            self.paths.clone(),
            program.to_path_buf(),
            Arc::clone(&self.bg_stop),
        );
        let spawned = std::thread::Builder::new()
            .name("claude-check".to_string())
            .spawn(move || verify.verify(&paths, &program, &stop));
        match spawned {
            Ok(h) => self.job = Some((version, h)),
            Err(e) => turn.lines.push(format!(
                "起不了背景驗 Claude Code {version} 的執行緒：{e}；下一次看版本再試"
            )),
        }
    }

    /// 背景驗當掉了：記下這一版不再驗、印一次（手上沒有版本時由接著的 `look_idle` 印）；拿得到鎖就收掉它留下的
    /// 驗的工人（拿不到就留給下次開場）。
    fn crash(&mut self, version: String, turn: &mut Turn) {
        if let Some(v) = self.using.as_ref().map(|p| p.version.clone()) {
            let program =
                find_claude(&self.at.path_env).unwrap_or_else(|_| PathBuf::from("claude"));
            let line = Skip::Crashed.line(&version, &v, &self.at.cmd(&program));
            turn.lines.push(line.clone());
            self.want(Some(line), turn);
        }
        if let Ok(lock) = claude_versions::take_lock(&self.paths)
            && let Err(why) = sweep_leftovers(&lock, &self.paths)
        {
            turn.lines.push(why);
        }
        self.skip.insert(version, Skip::Crashed);
    }

    /// 提醒要變成 `open`（`Some(原文)` 開、`None` 收）：跟上次交出去的不一樣才放進這一輪、回真。
    fn want(&mut self, open: Option<String>, turn: &mut Turn) -> bool {
        let new = self.shown.as_ref() != Some(&open);
        if new {
            self.shown = Some(open.clone());
            turn.alert = Some(open);
        }
        new
    }

    fn once(&mut self, key: String, line: String, turn: &mut Turn) {
        if self.said.insert(key) {
            turn.lines.push(line);
        }
    }
}

/// 「不換」的原因對頁頂提醒的影響（意思同 `Turn::alert`）：沒過、沒驗成、讀不到版本開，原文就是印的那行；
/// 還沒驗、等再試不動（分鐘數一直變）。開場 `pin` 也用這張表。只管手上有版本時；沒有的看 `idle_text`。
pub fn alert_for(why: &Why, line: &str) -> Option<Option<String>> {
    match why {
        Why::Failed(_) | Why::GaveUp { .. } | Why::Unreadable(_) => Some(Some(line.to_string())),
        Why::NotChecked { .. } | Why::Waiting { .. } | Why::AllGone { .. } => None,
    }
}

/// 「不換」原因印過沒的鑰匙：種類＋版本（`Waiting` 的分鐘數會變，不拿整句當鑰匙）。
pub fn said_key(why: &Why) -> String {
    match why {
        Why::NotChecked { version } => format!("not-checked {version}"),
        Why::Waiting { version, .. } => format!("waiting {version}"),
        Why::Failed(f) => format!("failed {}", f.version),
        Why::GaveUp { version, .. } => format!("gave-up {version}"),
        Why::Unreadable(w) => format!("unreadable {w}"),
        Why::AllGone { gone } => format!("all-gone {gone}"),
    }
}

/// 沒給 7 天那道擋、`version` 不驗那行印過沒的鑰匙；開場 `pin` 印過的也用它。
pub fn cannot_key(version: &str) -> String {
    format!("cannot {version}")
}

/// 人手動驗 `program` 的指令，照貼就能跑：四樣都帶、完整路徑。`prepend` 沒給時留一格寫明要填什麼：
/// 少了它一定判沒過，不帶又不說，人看不出少了什麼。
pub fn check_cmd(exe: &Path, program: &Path, db: &Path, prepend: Option<&str>) -> String {
    let word = |p: &Path| shell_word(&p.to_string_lossy());
    format!(
        "{} claude-check --candidate {} --db {} --ai-path-prepend {}",
        word(exe),
        word(program),
        word(db),
        prepend.map_or_else(|| "<放 7 天那道擋的資料夾>".to_string(), shell_word)
    )
}

/// 先用舊版 `using`、不用 PATH 上那支的原因，一句話。
pub fn why_text(why: &Why, cmd: &str, using: &str) -> String {
    let then = format!("先用驗過的 {using}");
    match why {
        Why::NotChecked { version } => {
            format!("Claude Code 有新版 {version}，還沒驗：{then}，新版在背景驗（約 3 分鐘）")
        }
        Why::Waiting { version, next_at } => format!(
            "Claude Code {version} 上次沒驗成，約 {} 分鐘後才再試：{then}；要現在試跑 {cmd}",
            (next_at - cmd_job::now()).max(0) / 60_000
        ),
        Why::Failed(f) => format!(
            "Claude Code {} 沒過第 {} 項（{}）：{then}；報告在 {}",
            f.version,
            f.item,
            f.reason,
            f.report.display()
        ),
        Why::GaveUp { version, tries } => {
            format!("Claude Code {version} 沒驗成 {tries} 次，不再自動試：{then}；要再試跑 {cmd}")
        }
        Why::Unreadable(w) => format!("讀不到 Claude Code 的版本（{w}）：{then}"),
        Why::AllGone { gone } => format!("正在用的 Claude Code {gone} 那一份不見了：{then}"),
    }
}

/// 手上沒有能用的版本時哪裡不對，前半句（`idle_text` 接著寫之後會怎樣；`service install` 只用這半）。
pub fn idle_what(why: &Idle) -> String {
    let text = match why {
        Idle::Checking { version } => format!("正在驗 Claude Code {version}（約 3 分半）"),
        Idle::Elsewhere => "另一個驗 Claude Code 正在跑，等它跑完".to_string(),
        Idle::Waiting { version, .. } => {
            format!("Claude Code {version} 沒驗成（斷線、額度用完這類）")
        }
        // 第 0 項：還沒跑到任何一項就沒過。
        Idle::Failed(f) if f.item == 0 => {
            format!("Claude Code {} 沒過（原因：{}）", f.version, f.reason)
        }
        Idle::Failed(f) => format!(
            "Claude Code {} 沒過第 {} 項（原因：{}）",
            f.version, f.item, f.reason
        ),
        Idle::GaveUp { version, tries } => {
            format!("Claude Code {version} 試了 {tries} 次都沒驗成")
        }
        Idle::NoProgram(w) => format!("沒有能用的 Claude Code（{w}）"),
        Idle::Record(w) => format!("記「哪些版本驗過」的檔讀不到（{w}）"),
        Idle::Lock(w) => format!("驗 Claude Code 之前要先占住的檔開不了（{w}）"),
        Idle::Crashed { version } => {
            format!("驗 Claude Code {version} 到一半 foreman 自己出錯（請回報）")
        }
        Idle::NoResult { version } => {
            format!("Claude Code {version} 驗完卻沒留下結果（原因看控制程式紀錄裡「驗 …」那幾行）")
        }
    };
    // 原因可能有好幾行（檔案清單、系統回的錯）：壓成一行，換版腳本一行一行認。
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// 「AI 沒在跑」整句：印的與頁頂提醒同一句。`cmd` 是人手動驗的指令（`check_cmd`），一律放最後、後面接註解，
/// 網頁在句尾加的「（幾分鐘前開始）」一起複製到也照樣能跑。不放會一直變的數字：等再試的寫幾點，不寫剩幾分鐘。
pub fn idle_text(why: &Idle, cmd: &str) -> String {
    let what = idle_what(why);
    let run = |lead: &str| format!("{lead}，在終端機貼：{cmd} # 約 3 分半");
    let rest = match why {
        Idle::Checking { .. } => "，過了自己接著跑".to_string(),
        Idle::Elsewhere => "，最多再一分鐘就接上".to_string(),
        Idle::Waiting { next_at, .. } => format!(
            "，{} 自己再試。{}",
            taipei::day_clock(*next_at),
            run("要現在試")
        ),
        Idle::Failed(_) => format!(
            "。同一版不會自己再試；裝了別的版本會自己驗，過了就接著跑。{}",
            run("要重驗這一版")
        ),
        Idle::GaveUp { .. } => format!(
            "，不再自己試；裝了別的版本會自己驗，過了就接著跑。{}",
            run("要再試這一版")
        ),
        Idle::NoProgram(_) => "。裝好之後最多一分鐘就自己接著驗，過了接著跑，不用重開".to_string(),
        Idle::Record(_) | Idle::Lock(_) => "。修好之後最多一分鐘就自己接著做，不用重開".to_string(),
        Idle::Crashed { .. } | Idle::NoResult { .. } => format!(
            "。不自己再驗這一版，重開 foreman 會再驗一次。{}",
            run("要現在驗")
        ),
    };
    format!("{IDLE_HEAD}{what}{rest}")
}

/// 只留正在用的與上一個驗過的（上一個照 `claude_versions::latest_other` 挑），回要印的行。
/// 開場與換版都叫它。拿不到鎖（有人正在驗）就這次不刪；紀錄讀不懂也不刪（當成空的會把上一個也刪掉）。
pub fn keep_two(paths: &Paths, current: &str) -> Vec<String> {
    let Some(lock) = lock_briefly(paths) else {
        return Vec::new();
    };
    let Ok((mut record, None)) = claude_versions::read_record(paths) else {
        return Vec::new();
    };
    let present = |p: &Path| p.is_file();
    let previous =
        claude_versions::latest_other(&record, &[current], &present).map(|p| p.version.clone());
    let before = record.clone();
    let removed = claude_versions::prune(&lock, paths, &mut record, current, previous.as_deref());
    if record == before && removed.is_empty() {
        return Vec::new();
    }
    let mut lines: Vec<String> = removed
        .into_iter()
        .map(|(version, err)| {
            err.unwrap_or_else(|| {
                format!("刪掉不再用的 Claude Code {version}（只留正在用的與上一個驗過的）")
            })
        })
        .collect();
    if let Err(why) = claude_versions::write_record(&lock, paths, &record) {
        lines.push(why);
    }
    lines
}

/// 拿紀錄的鎖，拿不到隔 20 毫秒再試、最多 5 次：別人可能剛好要放（例如清理做到最後），
/// 順手再試幾下。開場選版本會拿著鎖列工人、跑一次 `--version`，多半很快、最久十幾秒；真的在驗要幾分鐘。
/// 等不到就這次不刪舊的、下次換版再刪，不會出事，所以不為它等久：換版那一輪巡查最多晚 0.1 秒。
/// 什麼時候改：舊版一直刪不掉、磁碟因此變滿時。
fn lock_briefly(paths: &Paths) -> Option<claude_versions::Held> {
    for _ in 0..5 {
        match claude_versions::take_lock(paths) {
            Ok(l) => return Some(l),
            Err(claude_versions::LockError::Busy(_)) => {
                std::thread::sleep(Duration::from_millis(20));
            }
            Err(claude_versions::LockError::Io(_)) => return None,
        }
    }
    None
}
