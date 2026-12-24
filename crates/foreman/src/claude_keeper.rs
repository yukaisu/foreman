//! 控制程式開著時管 Claude Code 的版本（`foreman run --ai claude`）：每隔一段時間（預設 10 分鐘）看 PATH 上那支換版了沒，
//! 新版沒驗過就在背景驗（另一條執行緒跑 `claude-check` 同一個函式），過了之後新派的工人改用新版；
//! 正在用的那一份被刪掉、或有人手動重驗它沒過時，退回上一個驗過的，沒有才停（結束碼 78）。
//! 換版只改 `worker::watch::AiProgram` 那一格，巡查本身不知道換版這件事。
//!
//! 該怎麼做全照 `claude_versions::decide`；這裡只管什麼時候看、背景驗怎麼起與收、哪些原因印過了：
//! - 什麼時候看：巡查每一輪開頭叫一次 `round`，到了 `every`、正在用的那份不見了、或背景驗剛結束才看。
//! - 背景驗同時最多一條；它拿著紀錄的鎖驗完整輪，跟人手動跑的 `claude-check` 互擋（後到的回「另一個在跑」）。
//! - 不用候選的原因，同一種、同一版只印一次（`said`），開場 `pin` 印過的也算：不然每 10 分鐘重印一次。
//! - 版本紀錄讀不懂、被刪掉、或有人手動重驗正在用的那版沒驗成時，正在用的那份檔還在就繼續用它（見 `look`）。
//! - 頁頂提醒（`Turn::alert`，呼叫的一方寫進資料檔）每次看版本照判斷結果算，跟印不印那行分開：印的只印一次，
//!   提醒要一直開著到原因解除（換到驗過的版本）。新版沒過、沒驗成、紀錄讀不懂、背景驗當掉或沒結果、退回上一個時開；
//!   用的是驗過的最新版時收；還沒驗、等再試（原文有分鐘數，一直換，收起也收不住）與停下（整支停了，頁頂已經是連不上）不動。
//!   沒給 7 天那道擋不驗的那種也不動：頁頂已經有起 AI 前那幾關的那則（`worker::gate`）。
//!
//! 刻意不處理：
//! - 開場在 PATH 找到的 `claude` 之後搬到別的位置（例如改用另一種安裝方式），開著時看不到，要重開控制程式。
//! - 看版本要跑 `--version` 時最多卡 `VERSION_TIMEOUT`（10 秒），那一輪巡查跟著晚；比巡查當成自己停過的 30 秒短。
//! - 驗到一半 PATH 又換版：驗完的那版不換，下一次看版本時驗最新的。
//! - 背景驗當掉（foreman 自己的程式出錯，不是 Claude Code 的問題），或驗完紀錄裡卻沒有這一版的結果（讀不到複製那份的版本號、
//!   過了卻寫不進紀錄）：這次開著期間不再驗同一版，重開控制程式才會再驗；同一版重驗多半一樣，每一輪再起一條會白用額度。

use crate::claude_versions::{self, Action, Detector, Passed, Paths, UNREADABLE_TAIL, Why};
use crate::cmd_claude_check::{Setup, Verdict, sweep_leftovers};
use crate::cmd_job;
use crate::cmd_table::say;
use crate::exit;
use crate::store::Millis;
use crate::worker::watch::AiProgram;
use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

/// 多久看一次版本（毫秒），也是 `--claude-every` 的上限：Claude Code 一兩天升一版，10 分鐘內發現夠快；
/// 看一次只比對捷徑指到的檔（沒變不跑 `--version`）。什麼時候改：升版後要更快換過去，或看一次的時間在總結行看得出來時。
pub const EVERY_MS: u64 = 600_000;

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

/// 開場 `pin` 交給 `Keeper` 的：挑到的那一份、讀過版本的 `Detector`（捷徑沒變就不再跑 `--version`）、印過的原因（`said_key`）、
/// 照開場的判斷算的頁頂提醒（意思同 `Turn::alert`；呼叫的一方拿到寫入權後寫）。
#[derive(Debug)]
pub struct Pinned {
    pub using: Passed,
    pub detector: Detector,
    pub said: BTreeSet<String>,
    pub alert: Option<Option<String>>,
}

/// 一輪 `round` 的結果：要印的行（呼叫的一方印，測試拿得到），與要停時的結束碼和原因（原因印到錯誤輸出）。
#[derive(Debug, Default, PartialEq, Eq)]
pub struct Turn {
    pub lines: Vec<String>,
    pub exit: Option<(u8, String)>,
    /// 升版檢查那則提醒（`store::ALERT_CLAUDE_CHECK`）：`Some(Some(原文))` 開著、`Some(None)` 收掉、`None` 不動。
    /// 跟上次交出去的一樣時是 `None`：同一則不每輪重寫。
    pub alert: Option<Option<String>>,
}

/// 控制程式開著時管 Claude Code 版本的那一塊（見檔頭）。
pub struct Keeper<V: Verify> {
    paths: Paths,
    /// PATH 上找到的 `claude`（多半是捷徑）。
    program: PathBuf,
    /// 換版用的那一格，跟看著工人的那一塊共用。
    slot: AiProgram,
    using: Passed,
    detector: Detector,
    every: Duration,
    /// 下一次看版本的時間；`None` 是下一輪馬上看。
    next_look: Option<Instant>,
    /// 在背景驗哪一版、那條執行緒。
    job: Option<(String, JoinHandle<Verdict>)>,
    /// 印過的「不換」原因（`said_key`）。
    said: BTreeSet<String>,
    /// 這次開著不再自動驗的版本：背景驗當掉的、驗完紀錄裡卻沒有它的結果的（見 `look`）。
    skip: BTreeSet<String>,
    /// 剛驗完（結果不是「另一個在跑」）的版本：只在收完後的下一次看版本用一次。
    done: Option<String>,
    /// 上次交出去的提醒（意思同 `Turn::alert`）；`None` 是還沒交過。
    shown: Option<Option<String>>,
    /// 退回上一個驗過的之後還沒換到別版：這段期間看到「用正在用的」不收退回那則提醒。
    fell_back: bool,
    /// 叫背景驗停：不用主程式的 `stop`，巡查也會因為 78 或寫入停了而結束，那時 `stop` 不是真的；`finish` 統一設。
    bg_stop: Arc<AtomicBool>,
    verify: V,
}

impl<V: Verify> Keeper<V> {
    /// `every` 是多久看一次版本；第一輪馬上看（開場遇到沒驗過的新版，巡查一開始就起背景驗）。
    pub fn new(
        paths: Paths,
        program: PathBuf,
        slot: AiProgram,
        pinned: Pinned,
        every: Duration,
        verify: V,
    ) -> Keeper<V> {
        Keeper {
            paths,
            program,
            slot,
            using: pinned.using,
            detector: pinned.detector,
            every,
            next_look: None,
            job: None,
            said: pinned.said,
            shown: pinned.alert,
            fell_back: false,
            skip: BTreeSet::new(),
            done: None,
            bg_stop: Arc::new(AtomicBool::new(false)),
            verify,
        }
    }

    /// 正在用的那一份。
    pub fn using(&self) -> &Passed {
        &self.using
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
        let gone = !self.using.path.is_file();
        let mut look = gone || self.next_look.is_none_or(|t| at >= t);
        if self.job.as_ref().is_some_and(|(_, h)| h.is_finished())
            && let Some((version, handle)) = self.job.take()
        {
            match handle.join() {
                // 有人在手動驗（拿著鎖）：不記也不印，等下一次看版本；不然那幾分鐘每一輪都會再起一條、馬上又回這個。
                Ok(Verdict::Busy(_)) => {
                    self.next_look = Some(at + self.every);
                    look = gone;
                }
                Ok(_) => {
                    self.done = Some(version);
                    look = true;
                }
                Err(_) => {
                    self.crash(version, &mut turn);
                    look = true;
                }
            }
        }
        if look {
            self.look(now, at, &mut turn);
        }
        turn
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

    /// 看一次版本，照判斷表做。
    fn look(&mut self, now: Millis, at: Instant, turn: &mut Turn) {
        self.next_look = Some(at + self.every);
        let done = self.done.take();
        let candidate = self.detector.detect(&self.program);
        let here = self.using.path.is_file();
        let v = self.using.version.clone();
        // 讀不懂時判斷表會把還在的那份當成不見了；自動驗又會把整份紀錄蓋掉。所以這段期間什麼都不換、不驗。
        let mut record = match claude_versions::read_record(&self.paths) {
            Ok((r, None)) => r,
            Ok((_, Some(why))) | Err(why) => {
                let why = why
                    .strip_suffix(UNREADABLE_TAIL)
                    .unwrap_or(&why)
                    .to_string();
                if here {
                    let line = format!(
                        "{why}：先照舊用驗過的 {v}；修好或刪掉紀錄之前不換版、也不在背景驗"
                    );
                    self.once(format!("record {why}"), line.clone(), turn);
                    self.want(Some(line), turn);
                } else {
                    turn.exit = Some((
                        exit::CLAUDE_UNTESTED,
                        format!(
                            "正在用的 Claude Code {v} 那一份不見了，版本紀錄又讀不到（{why}）：沒有驗過的版本可以用，不起 AI 格子"
                        ),
                    ));
                }
                return;
            }
        };
        // 正在用的那份檔還在、紀錄裡卻不算驗過（紀錄被刪掉、或有人手動重驗它沒驗成）：在記憶體裡補回來再判，
        // 不寫回檔。手動重驗沒過的不補：那一版不該再派，判斷表自然走退回或停。只看現在這套檢查判的沒過：
        // 換版前新版拿自己那套先驗、沒過，不影響還在跑的這一支。
        let manual_failed = record.failed_now(&v).is_some();
        if here && !manual_failed && record.passed(&v).is_none() {
            record.pass(self.using.clone());
        }
        let present = |p: &Path| p.is_file();
        let action = claude_versions::decide(&record, &candidate, now, Some(&v), &present);
        let cmd = check_cmd(&self.program);
        match action {
            Action::Use(p) if p.version == v => {
                self.using = p;
                if !self.fell_back {
                    self.want(None, turn);
                }
            }
            Action::Use(p) => {
                let line = format!(
                    "換到 Claude Code {}：之後新派的工人用它；已經在跑的工人照舊用 {v} 做完",
                    p.version
                );
                self.switch(p, line, turn);
                self.fell_back = false;
                self.want(None, turn);
            }
            Action::Fallback { gone, to } => {
                let what = if manual_failed {
                    "手動重驗沒過"
                } else {
                    "那一份不見了"
                };
                let line = format!(
                    "正在用的 Claude Code {gone} {what}：退回上一個驗過的 {}，之後新派的工人用它",
                    to.version
                );
                self.switch(to, line.clone(), turn);
                self.fell_back = true;
                self.want(Some(line), turn);
            }
            Action::Keep {
                why: Why::NotChecked { version },
                ..
            } => {
                // 當掉的那一版：當掉時印過了，不再起也不再印。
                if self.skip.contains(&version) {
                    return;
                }
                // 剛驗完、紀錄裡卻還是沒驗過（讀不到複製那份的版本號、過了卻寫不進紀錄）：再起只會一樣，
                // 而且每一輪都會再起一條、白用額度。這次開著不再驗，交給人。
                if done.as_deref() == Some(version.as_str()) {
                    let line = format!(
                        "背景驗 Claude Code {version} 結束了，紀錄裡卻沒有結果（原因看上面「驗 …」那幾行）：先用驗過的 {v}，這次開著不再驗這一版；要驗手動跑 {cmd}"
                    );
                    turn.lines.push(line.clone());
                    self.want(Some(line), turn);
                    self.skip.insert(version);
                    return;
                }
                if let Some(cannot) = self.verify.cannot() {
                    self.once(
                        format!("cannot {version}"),
                        format!(
                            "Claude Code 有新版 {version}，不在背景驗：{cannot}；設好那道擋、重開控制程式才會驗"
                        ),
                        turn,
                    );
                    return;
                }
                if self.job.is_none() {
                    self.start(version.clone(), turn);
                }
                let why = Why::NotChecked { version };
                self.once(said_key(&why), why_text(&why, &cmd, Some(&v)), turn);
            }
            Action::Keep { why, .. } => {
                let line = why_text(&why, &cmd, Some(&v));
                if let Some(open) = alert_for(&why, &line) {
                    self.want(open, turn);
                }
                self.once(said_key(&why), line, turn);
            }
            Action::Stop(Why::AllGone { gone }) => {
                let why = if manual_failed {
                    format!(
                        "正在用的 Claude Code {gone} 手動重驗沒過：沒有驗過的版本可以用，不起 AI 格子"
                    )
                } else {
                    why_text(&Why::AllGone { gone }, &cmd, None)
                };
                turn.exit = Some((exit::CLAUDE_UNTESTED, why));
            }
            // 正在用的那份在就一定有舊的，判斷表不會回這兩種；回了是程式錯，這一輪不動。
            other @ (Action::CheckNow { .. } | Action::Stop(_)) => turn.lines.push(format!(
                "看 Claude Code 版本時判斷表回了不該回的 {other:?}（程式錯，請回報）：先照舊用 {v}"
            )),
        }
    }

    /// 換到 `to`：改那一格、記成正在用的，只留正在用的與上一個驗過的。
    fn switch(&mut self, to: Passed, line: String, turn: &mut Turn) {
        self.slot.set(to.path.to_string_lossy().into_owned());
        self.using = to;
        turn.lines.push(line);
        turn.lines
            .extend(keep_two(&self.paths, &self.using.version));
    }

    /// 在另一條執行緒驗 PATH 上那支。起不了就下一次看版本再試。
    fn start(&mut self, version: String, turn: &mut Turn) {
        let (verify, paths, program, stop) = (
            self.verify.clone(),
            self.paths.clone(),
            self.program.clone(),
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

    /// 背景驗當掉了：記下這一版不再驗、印一次；拿得到鎖就收掉它留下的驗的工人（拿不到就留給下次開場）。
    fn crash(&mut self, version: String, turn: &mut Turn) {
        let line = format!(
            "背景驗 Claude Code {version} 當掉了（foreman 自己的程式出錯，請回報）：這次開著不再驗這一版；要驗手動跑 {}",
            check_cmd(&self.program)
        );
        turn.lines.push(line.clone());
        self.want(Some(line), turn);
        if let Ok(lock) = claude_versions::take_lock(&self.paths)
            && let Err(why) = sweep_leftovers(&lock, &self.paths)
        {
            turn.lines.push(why);
        }
        self.skip.insert(version);
    }

    /// 提醒要變成 `open`（`Some(原文)` 開、`None` 收）：跟上次交出去的不一樣才放進這一輪。
    fn want(&mut self, open: Option<String>, turn: &mut Turn) {
        if self.shown.as_ref() != Some(&open) {
            self.shown = Some(open.clone());
            turn.alert = Some(open);
        }
    }

    fn once(&mut self, key: String, line: String, turn: &mut Turn) {
        if self.said.insert(key) {
            turn.lines.push(line);
        }
    }
}

/// 「不換」或停下的原因對頁頂提醒的影響（意思同 `Turn::alert`）：沒過、沒驗成、讀不到版本開，原文就是印的那行；
/// 還沒驗、等再試不動（分鐘數一直變）；停下不動（整支停了）。開場 `pin` 也用這張表。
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

/// 人手動驗 `program` 的指令。
pub fn check_cmd(program: &Path) -> String {
    format!("foreman claude-check --candidate {}", program.display())
}

/// 不用 PATH 上那支（或停下）的原因，一句話。`using` 是先用的舊版（停下時是 `None`）。
pub fn why_text(why: &Why, cmd: &str, using: Option<&str>) -> String {
    let then = match using {
        Some(v) => format!("先用驗過的 {v}"),
        None => "沒有驗過的版本可以用，不起 AI 格子".to_string(),
    };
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
