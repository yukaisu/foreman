//! 看電腦放行：好幾件工作的重步驟（叫 AI、跑檢查）同時要起時，誰先起、隔多久起一件。巡查（`watch.rs` 的 `turn_check`）
//! 在起 AI 前的其他關卡（`gate.rs`）都過了之後才問，還沒輪到的跟那幾關一樣記成 `Blocked`，首頁寫得出在等什麼。
//!
//! 不設「同時最多幾件」，看的是離上一件開始多久：
//! - 不忙：叫 AI 與跑檢查各排各的，隔 `AI_GAP`、`CHECK_GAP` 放一件。跑檢查在等不會擋住叫 AI。
//! - 忙：兩種合起來，離上一件開始滿 `CROWDED_GAP` 才放一件。
//! - 別的工作手上都沒有重步驟：直接起，一直忙也不會整個停住。
//! - 標了優先的先（使用者在面板按〔標優先〕，`Reader::prioritized`），都標或都沒標的編號小的先（`before`）。
//!   忙的時候兩種一起照這個順序排：只有一個名額，各排各的話編號小的檢查會一直被編號大的 AI 插到前面。
//!   標了優先的照樣等間隔，只是下一次放行輪到它；已經起了的不讓位。
//!
//! 起了的不收回：只有下一步會等，電腦忽忙忽閒時不會起了又收。
//! 量不到（系統沒開、檔壞了）照不忙的走，寧可多起也不停住。
//! 只放記憶體：控制程式重開後接回來的舊工人不在裡面，所以重開後第一件會馬上起，同一時間最多多一件。
//!
//! 跑檢查另外還要這台沒人握著本機檢查的位置（`checks_queue.rs`，編輯器裡的 AI 跑 `checks.sh` 也拿同一把）：
//! 別人握著就不起，記在 `lock_waiting`、不放進 `waiting`（忙的時候 `waiting` 是叫 AI 與跑檢查一起排，放進去會讓編號比它大的
//! AI 步驟全部等它）。鎖空出來時，等鎖的裡面照同一個順序（`before`）先放。開發版沒有鎖檔（`Look::checks_lock` 是空的）整段跳過。
//!
//! 鎖空著之後再看號碼牌（`ticket.rs`，這台同時最多幾件重活，AI 下的編譯、測試也拿同一套）：空的不比排隊的人多
//! （一張都沒空也算）、或 CPU 擠到發牌程式不發新牌（`ticket::crowded`），就先讓，讓滿 `TICKET_YIELD` 就照起（起了之後 `checks.sh` 自己進隊伍排）。不讓的話一起來就在
//! 跑檢查那一步裡排隊，吃掉那一步的時限；一直讓的話人多時永遠起不來。開發版沒有牌資料夾（`Look::tickets` 是空的）也跳過。
//!
//! 五個數字與怎麼看要不要調寫在 README〈同時做幾件〉。tests/worker_queue.rs 守。

use super::gate::{Blocked, Why};
use crate::checks_queue::{self, Doing, Free, Idle, Rule, Seen};
use crate::load::{self, Load};
use crate::store::probe::PROBE_PROJECT;
use crate::store::{JobId, Millis};
use crate::ticket;
use foreman_core::table::{Body, RUN_CHECKS};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

/// 不忙時叫 AI 隔多久放一件。只是不要同一秒全起，也讓上一件先把帳號額度報回來；AI 剛起來幾乎不吃電腦。
/// 控制程式紀錄的「電腦擠」變長、有工作被記憶體看守程式停掉時加長（例如 30 秒）。
pub const AI_GAP: Millis = 5_000;
/// 不忙時跑檢查隔多久放一件。忙不忙看的是最近一分鐘的平均，太早看還看不到剛起的那套測試。
/// 電腦閒著、跑檢查平均卻要等超過 5 分鐘時縮短。
pub const CHECK_GAP: Millis = 60_000;
/// 忙的時候隔多久放一件。量過兩天，九成的忙不到 7 分鐘就過去；忙時每步都等滿它才起的話縮短。
pub const CROWDED_GAP: Millis = 600_000;
/// 記憶體剩不到這麼多（百分比）算忙。一件最多吃 15%（`service.rs` 的 `MemoryMax`），再留 15% 給記憶體看守程式出手的線。
/// 有工作被記憶體看守程式停掉時調高；記憶體明明夠、首頁卻常寫「記憶體不多」時調低。`MemoryMax` 改了要一起看。
pub const MEMORY_LOW: u64 = 30;
/// 排在前面的多久沒再來問就不算數：讀不回來的工作不會再來問，不能一直擋著後面。平常每輪（約一秒）都會問一次；
/// 測試環境最慢的一輪是 51.9 秒，不能更短。巡查一輪常態超過一分鐘時加長，不然編號小的會被插隊。
pub const ASK_OLD: Millis = 60_000;
/// 沒空牌、有人在排號碼牌或 CPU 太擠時，跑檢查最多讓多久就照起。太短會一起來就在那一步裡排很久（那一步限 30 分鐘）；太長時 foreman 的檢查
/// 一直排在 AI 下的編譯後面。首頁常寫「號碼牌都有人拿」、跑檢查卻很少真的排到牌時縮短。
pub const TICKET_YIELD: Millis = 600_000;

/// 正式讀的記憶體那個檔。
pub const MEMINFO: &str = "/proc/meminfo";

/// 從哪看電腦忙不忙：等硬碟、等處理器的資料夾（`load::DIR`），與記憶體那個檔。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Look {
    pub pressure: PathBuf,
    pub meminfo: PathBuf,
    /// 本機檢查的鎖檔（`checks_queue::lock_for`）；空的是不看（開發版）。
    pub checks_lock: Option<PathBuf>,
    /// 判握著位置的那條是不是卡住的幾個數；正式用 `Rule::default()`。
    pub checks_rule: Rule,
    /// 號碼牌資料夾（`ticket::DIR`）；空的是不看（開發版、測試沒給）。
    pub tickets: Option<PathBuf>,
}

/// 要排的兩種步驟。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Ai,
    /// 跑專案自己的檢查腳本：跑檢查、新專案第一次檢查。
    Check,
}

/// 這一格要不要排、排哪一種。其他背景動作（推分支、開 PR、合併、收尾）很輕、或是你按過的，不排。
/// 以後加很吃電腦的動作要在這裡列進去，沒有程式會提醒（`foreman-core` 的 `Action::background` 說明也寫了）。
pub fn kind_of(body: &Body) -> Option<Kind> {
    match body {
        Body::Ai { .. } | Body::Children { wake: Some(_), .. } => Some(Kind::Ai),
        Body::Program { action, .. } if matches!(action.as_str(), RUN_CHECKS | PROBE_PROJECT) => {
            Some(Kind::Check)
        }
        _ => None,
    }
}

/// 電腦現在忙不忙：忙的話回在等什麼（給人看的，不帶百分比：字每秒變，首頁就每秒重拿）；不忙、量不到是空的。
/// 記憶體不放進 `load::look`：那支管時限放寬，記憶體少不會讓程式變慢。
pub fn look(from: &Look) -> Option<String> {
    if let Load::Crowded(what) = load::look(&from.pressure) {
        return Some(what.split(' ').next().unwrap_or_default().to_string());
    }
    memory_low(&from.meminfo).then(|| "記憶體不多".to_string())
}

/// 能用的記憶體是不是不到 `MEMORY_LOW`；讀不到、看不懂當成夠。
fn memory_low(file: &Path) -> bool {
    let text = std::fs::read_to_string(file).unwrap_or_default();
    let kb = |name: &str| -> Option<u64> {
        let line = text.lines().find_map(|l| l.strip_prefix(name))?;
        line.split_whitespace().next()?.parse().ok()
    };
    match (kb("MemAvailable:"), kb("MemTotal:")) {
        (Some(free), Some(all)) => free.saturating_mul(100) < all.saturating_mul(MEMORY_LOW),
        _ => false,
    }
}

/// 誰手上有重步驟、誰在等。
#[derive(Debug, Default)]
pub struct Queue {
    /// 這支控制程式起的、還沒結束的重步驟：哪一種、幾點起、確定起了沒。
    running: BTreeMap<(JobId, u64), (Kind, Millis, bool)>,
    /// 在等的工作：哪一種、最近一次來問是幾點、標了優先沒。
    waiting: BTreeMap<JobId, (Kind, Millis, bool)>,
    /// 這一輪量到的忙不忙（綁這一輪的時間，一輪只量一次）。
    crowd: Option<(Millis, Option<String>)>,
    /// 在等本機檢查位置的跑檢查：最近一次來問是幾點、標了優先沒。
    lock_waiting: BTreeMap<JobId, (Millis, bool)>,
    /// 讓排號碼牌的人先的跑檢查：第一次讓是幾點。
    ticket_since: BTreeMap<JobId, Millis>,
    /// 握著位置的那條有沒有在跑。
    idle: Idle,
}

impl Queue {
    /// 這件的下一步現在能不能起；還不行回原因、記成在等。只在其他關卡都過了之後問，等額度的才不會占著隊伍。
    /// `first` 是這件標了優先沒；別件的看它們上一次來問時記的，所以剛取消的最慢下一輪才讓回去。
    ///
    /// 不看這件自己的紀錄：巡查一輪的開頭就列還沒結束的執行、接著才收結果，剛做完的那次要到下一輪結尾才清掉，
    /// 看了的話同一件的下一步會被自己剛做完的那步擋一輪。
    pub fn turn(
        &mut self,
        job: JobId,
        kind: Kind,
        first: bool,
        now: Millis,
        from: &Look,
    ) -> Option<Blocked> {
        if self.crowd.as_ref().is_none_or(|(at, _)| *at != now) {
            self.crowd = Some((now, look(from)));
        }
        let crowd = self.crowd.as_ref().and_then(|(_, what)| what.as_deref());
        let counts = |k: Kind| crowd.is_some() || k == kind;
        let ahead = (self.waiting.iter())
            .filter(|(j, (k, asked, theirs))| {
                before(job, first, **j, *theirs) && counts(*k) && !passed(now, *asked, ASK_OLD)
            })
            .count();
        let gap = match (crowd, kind) {
            (Some(_), _) => CROWDED_GAP,
            (None, Kind::Ai) => AI_GAP,
            (None, Kind::Check) => CHECK_GAP,
        };
        let last = (self.running.iter())
            .filter(|((j, _), (k, ..))| *j != job && counts(*k))
            .map(|(_, (_, at, _))| *at)
            .max();
        if ahead == 0 && last.is_none_or(|at| passed(now, at, gap)) {
            if kind == Kind::Check
                && let Some(lock) = &from.checks_lock
                && let Some(blocked) = self.local_checks(job, first, lock, from, now)
            {
                self.waiting.remove(&job);
                return Some(blocked);
            }
            self.waiting.remove(&job);
            self.lock_waiting.remove(&job);
            self.ticket_since.remove(&job);
            return None;
        }
        let blocked = blocked(crowd, kind, ahead);
        self.waiting.insert(job, (kind, now, first));
        Some(blocked)
    }

    /// 跑檢查輪到了，還要這台沒人握著本機檢查的位置：別人握著回原因、記成在等鎖；號碼牌沒空（見檔頭）回原因；
    /// 鎖空了但等鎖的裡面有排在前面的（`before`），讓它先。都沒有回空的。
    fn local_checks(
        &mut self,
        job: JobId,
        first: bool,
        lock: &Path,
        from: &Look,
        now: Millis,
    ) -> Option<Blocked> {
        let rule = &from.checks_rule;
        if checks_queue::try_free(lock) == Free::Held {
            self.lock_waiting.insert(job, (now, first));
            let seen = self.idle.look(lock, rule, now);
            return Some(local_checks(&seen, rule, now));
        }
        self.idle.forget();
        if let Some(dir) = &from.tickets {
            // 沒空牌（0 張空也算「不比排隊的多」）或 CPU 太擠（起了也拿不到牌，只會在那一步裡排）就讓；
            // 從第一次讓起算，滿 `TICKET_YIELD` 照起，不會一直起不來。
            let none_free = ticket::free(dir) <= ticket::waiting(dir).len()
                || ticket::crowded(dir, &from.pressure);
            let full = none_free && {
                let since = *self.ticket_since.entry(job).or_insert(now);
                !passed(now, since, TICKET_YIELD)
            };
            if full {
                self.lock_waiting.insert(job, (now, first));
                return Some(Blocked {
                    why: Why::LocalChecks,
                    until: None,
                    // 字不帶張數與人數：同一個原因的字每輪變，首頁就每輪重拿。
                    raw: "這台的號碼牌都有人拿，有空出來才起這件".to_string(),
                });
            }
        }
        let ahead = (self.lock_waiting.iter()).any(|(j, (asked, theirs))| {
            before(job, first, *j, *theirs) && !passed(now, *asked, ASK_OLD)
        });
        if ahead {
            self.lock_waiting.insert(job, (now, first));
            return Some(Blocked {
                why: Why::LocalChecks,
                until: None,
                raw: "這台的檢查剛空出來，等鎖的裡面排在前面的那件先跑".to_string(),
            });
        }
        None
    }

    /// 起了（`sure`），或叫系統起、它沒說清楚起了沒：記著，後面的照它算隔多久。沒說清楚的只記第一次：
    /// 一直起不來的那件每輪重試，時間跟著往後的話後面的永遠輪不到。頭一次確定起了才換成那一刻：回錯之後可能又排了很久。
    /// 確定之後不再動：借出記不上時每輪都會再叫一次。
    pub fn started(&mut self, job: JobId, run: u64, kind: Kind, now: Millis, sure: bool) {
        self.waiting.remove(&job);
        self.lock_waiting.remove(&job);
        self.ticket_since.remove(&job);
        let known = self.running.entry((job, run)).or_insert((kind, now, sure));
        if sure && !known.2 {
            *known = (kind, now, true);
        }
    }

    /// 不排了：被別的關卡擋下，或不用等電腦。
    pub fn leave(&mut self, job: JobId) {
        self.waiting.remove(&job);
        self.lock_waiting.remove(&job);
        self.ticket_since.remove(&job);
    }

    /// 每輪結尾：做的只留還沒結束的執行，等的只留還在等起工人的工作（放棄、暫停的就不占位置）。
    pub fn keep(&mut self, open: impl Fn(&(JobId, u64)) -> bool, waits: impl Fn(&JobId) -> bool) {
        self.running.retain(|run, _| open(run));
        self.waiting.retain(|job, _| waits(job));
        self.lock_waiting.retain(|job, _| waits(job));
        self.ticket_since.retain(|job, _| waits(job));
    }
}

/// `other` 排不排在 `me` 前面：標了優先的在沒標的前面，一樣的照編號；自己不算。等電腦、等本機檢查位置兩份隊伍共用。
/// 拿掉看優先的那段 tests/worker_queue.rs 的 `marked_first_goes_before_a_smaller_number` 會紅。
fn before(me: JobId, me_first: bool, other: JobId, other_first: bool) -> bool {
    other != me && ((other_first && !me_first) || (other_first == me_first && other < me))
}

/// 從 `at` 到現在滿 `gap` 了沒；時鐘往回調（`at` 在未來）當成滿了，不會一直等。
fn passed(now: Millis, at: Millis, gap: Millis) -> bool {
    now < at || now - at >= gap
}

/// 別人握著本機檢查位置時首頁那一句：只寫開始時間、不寫已跑幾分（同下面 `blocked`，字不能每輪變）。
fn local_checks(seen: &Seen, rule: &Rule, now: Millis) -> Blocked {
    let state = seen.state.as_ref();
    let what = match (state.and_then(|s| s.what.as_deref()), seen.pid) {
        (Some(what), _) => what.to_string(),
        (None, Some(pid)) => format!("程序 {pid}"),
        (None, None) => "看不出是哪一支".to_string(),
    };
    let since = (state.and_then(|s| s.since))
        .map(|at| {
            format!(
                "，{} 開始",
                crate::taipei::clock(now, at.saturating_mul(1000))
            )
        })
        .unwrap_or_default();
    let head = format!("這台有別的檢查在跑（{what}{since}）");
    let (why, raw) = match seen.doing {
        Doing::Stuck => {
            let minutes = rule.idle_after / 60_000;
            let raw = format!("{head}，它握著位置卻 {minutes} 分鐘沒在跑，可能卡住");
            (Why::LocalChecksStuck, raw)
        }
        Doing::Running | Doing::WaitingTests | Doing::WaitingBrowser | Doing::WaitingTicket => {
            (Why::LocalChecks, format!("{head}，跑完就換這件"))
        }
    };
    Blocked {
        why,
        until: None,
        raw,
    }
}

/// 首頁那一句。同一個原因的字不能每輪變（`Gate::publish` 字變了就通知網頁重拿）。手機寬度要放得下。
fn blocked(crowd: Option<&str>, kind: Kind, ahead: usize) -> Blocked {
    let (why, mut raw) = match (crowd, kind) {
        (Some(what), _) => {
            let minutes = CROWDED_GAP / 60_000;
            let raw = format!("電腦忙（{what}），閒下來就做，最久隔 {minutes} 分鐘放一件");
            (Why::Busy, raw)
        }
        (None, Kind::Ai) => {
            let seconds = AI_GAP / 1_000;
            let raw = format!("別件剛開始，隔 {seconds} 秒再做這件");
            (Why::Queued, raw)
        }
        (None, Kind::Check) => {
            let minutes = CHECK_GAP / 60_000;
            let raw = format!("別件剛開始跑檢查，隔 {minutes} 分鐘再跑這件");
            (Why::Queued, raw)
        }
    };
    if ahead > 0 {
        raw.push_str(&format!("；前面還有 {ahead} 件"));
    }
    Blocked {
        why,
        until: None,
        raw,
    }
}
