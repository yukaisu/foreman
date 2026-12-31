//! 推分支、開 PR、等檢查、合併這一段，用固定種子的亂數把六件事混在一起走：中途被關掉、主分支往前走、別人往 PR 推提交、
//! 使用者從 PR 拿掉提交、送回去修、換新舊步驟表。每走一步檢查一次，不管怎麼混都要守住三句：
//! 1. 別人的檔不會不見（PR 上別人推的、主分支上別件先合的）；
//! 2. 使用者拿掉的提交不會被推回去、不會進主分支；選了不要的檔，合併後也不在主分支上；
//! 3. 不再出新狀況之後一定走到「已合併」；停下一定寫得出原因，照那句做不會連續幾次停在同一句。
//!
//! 邊界：直接叫取回與 GitHub 那四格的動作（同 `github_crash.rs`：假 GitHub、本機的假遠端，第 k 個小步驟回錯當成被關掉），
//! AI 那格是 `GitChanged.before` 加改一行。格子順序、退回到哪、資料檔記什麼是這裡照 `tables/code-change.toml` 與
//! `store/apply.rs` 的 `write_pr` 寫的，那兩處改了要跟著改。使用者照停下的字做，認的是原因裡的字（`obey`）：
//! 改了那些字也要同步改這裡，認不出來的一律當「重試」，多半會紅在「停在同一句」。
//!
//! 保護不到：
//! - 第一次推分支與第一次開 PR 那一段只有四分之一的組合會出狀況，其餘等 PR 開好才開始，那段才會出的錯比較可能漏；
//! - 還沒修的錯（下面的 `SKIPS`）；
//! - `tables/code-change.toml` 改了格子順序或退回到哪：這裡是照抄的，不會紅，要改表的人記得跟著改；
//! - 檢查變紅、金鑰、GitHub 斷線、動作做到一半時外面同時在變（外面的事只發生在兩步之間）。
//!
//! 抓不抓得到舊錯：2026-12-31 在另外複製的一份把三個修正各自退掉、測試檔用現在的，跑第 121 到 160 種。改了抽籤的順序、
//! 機率或範圍，照下面重做一次，三個裡至少要抓到兩個；路徑都從 `crates/foreman/src/` 算起，`github/` 是 `engine/program/github/`。
//! - #478 抓到（6 種紅，「使用者從 PR 拿掉的 … 又回到 PR 上」）。直接 revert 會撞到後來的改動，改五處：
//!   `github/push.rs` 叫 `taken_out` 的 `if` 前面加 `ctx.ws.take_in &&`；`github/merge.rs` 叫 `catch_up` 時別人的提交給 `None`；
//!   `github/wait_conflict.rs` 的 `theirs` 改成 `(ctx.ws.take_in && !known.is_empty()).then_some(at)`，`undo_half` 的 `taken` 固定是 `None`；
//!   `github/take_in.rs` 不問 `taken_out`，一律把 `REF_TAKEN` 記成 `at`。
//!   原本會紅的：`github_others` 的 `what_a_` 開頭兩支。
//! - #479 抓到（7 種紅，取回一直停在「AI 那份沒跟上」）。`git revert --no-commit e9cf0386`，測試檔換回現在的，`github/merge.rs` 的衝突
//!   用修正前的寫法，匯入另外留 `changed_paths_all`；`point_head` 裡的 `merging.is_some()` 換成 `false`，換完 `HEAD` 之後、
//!   `mark` 之前補「`to` 不是 `at` 就記 `REF_CARRIED`」（不補會連 #482 一起退掉）；`workspace/merge_tree.rs` 補一個回空清單的 `still_marked`，
//!   `github_crash.rs` 才編得過。原本會紅的：`github_crash` 的 `sent_back` 開頭那幾支。
//! - #482 抓到（2 種紅，第 121、160 種，合併一直停在「對不上，先不併主分支」）。`git revert --no-commit f5b7322c`，測試檔換回現在的，
//!   `github/merge.rs` 只有匯入清單衝突，兩邊的都留。
//!   原本會紅的：`github_crash` 的 `merging_main_in_again_after_main_moved_can_stop_anywhere`。
//!
//! 花多久（40 種）：
//! - 20 核的開發機，分 8 份（2026-12-31）：開跑前負載 23 時 37 秒、33 時 61 秒，68 時同時跑兩份各 105 秒；負載約 140 時有一次 547 秒。
//!   分 4 份、負載 11 時 13.5 秒（2026-12-28）。
//! - 模擬很忙（2026-12-31，綁兩顆核心、同樣兩顆上另放 10 個空轉的程式）：分 8 份 235 秒，分 4 份 374 秒。
//! - GitHub（4 核）：分 4 份時 150 與 192 秒。
//!
//! 要守的：不忙時 60 秒內、上面那種模擬很忙時 300 秒內。比模擬更忙時還是可能超過 300 秒被停掉，那時單獨重跑這一支。
#![allow(clippy::unwrap_used, clippy::expect_used)]

mod worker_common;
mod workspace_common;

use foreman::engine::program::github::push::REF_SQUASH_FROM;
use foreman::engine::program::message::{PrSaid, ProgramOrder, ProgramOutcome};
use foreman::worker::collect::{Collector, GitChanged};
use foreman::worker::message::CollectKind;
use foreman::workspace::read_ref;
use std::collections::HashSet;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::path::Path;
use std::process::Command;
use std::sync::{Mutex, MutexGuard, PoisonError};
use std::time::Instant;
use workspace_common::{Site, act_with, now_ms, sh_git, site};

/// 跑哪一批：從這個編號起、連續幾種。改了抽籤的順序或機率，結果會整批換掉，要照檔頭重新確認抓得到舊錯。
const FIRST: u64 = 121;
/// 不要再加：電腦很忙時這 40 種就要兩百多秒，`scripts/test-parallel.sh` 一個檔最多 300 秒。
const COUNT: u64 = 40;
/// 分成幾份同時跑。多半時間在等 git，不是在算，所以份數比 GitHub 機器的核心數（4）多。
const SHARES: u64 = 8;

/// 不再出新狀況之後最多再走幾步。
const SETTLE: usize = 60;
/// 照停下的字做，還是連續幾次停在同一句，才算卡死。
const STUCK: usize = 4;
/// 動作自己在時限前 60 秒停，這是另外留給它等的時間（毫秒）。
const PATIENCE: i64 = 12_000;

const BRANCH: &str = "foreman/1217-1";
const ONE: &str = "GITHUB_RANDOM_ONE";

/// 碰到還沒修的錯時改走哪條路。
#[derive(Clone, Copy, PartialEq, Eq)]
enum Instead {
    /// 不按〔送回去修〕。
    NotSentBack,
    /// 不按重試，把還沒收進來的從 PR 拿掉。
    TakenOut,
}

/// 還沒修的錯：碰到就不走那條路，改走別的。修好一個就拿掉那一列，那條路就會開始走，
/// 用到那種 `Instead` 的地方也可以一起拿掉。
struct Skip {
    instead: Instead,
    what: &'static str,
    why: &'static str,
    hit: fn(&Site) -> bool,
}

const SKIPS: &[Skip] = &[
    Skip {
        instead: Instead::NotSentBack,
        what: "推分支把提交壓成一個、還沒做完就送回去修",
        why: "AI 又改了內容，之後推分支每次都說「壓成一顆做到一半……內容卻不一樣」，或取回每次都說「AI 那份沒跟上」，重試沒有用。改成重來，或留著別人那段",
        // 看狀態、不看停在哪一步：重來時停在更前面的步驟，這個記號還在，一樣會卡住。
        hit: |s| read_ref(&s.control(1), REF_SQUASH_FROM).unwrap().is_some(),
    },
    Skip {
        instead: Instead::TakenOut,
        what: "使用者從 PR 拿掉提交之後又有人推，PR 跟控制程式那份分岔，照停下的字重試",
        why: "合併只寫「看過 PR 上的提交再按重試」、舊步驟表的等檢查只寫「先不往下」，都沒寫要先拿掉新推的那幾個，重試每次都停在同一句。改成從 PR 拿掉",
        // 只看狀態、不看字：#482 那個錯停下的是同一句，那時兩邊沒有分岔，不能一起跳過。
        hit: |s| {
            let pr = seen(&s.remote, &format!("refs/heads/{BRANCH}"));
            let ours = seen(&s.control(1), "HEAD");
            !ours.commits.contains(&pr.head) && !pr.commits.contains(&ours.head)
        },
    },
];
/// 每一列碰到幾次。
type Skipped = [u64; SKIPS.len()];

impl Skip {
    fn say(&self) -> String {
        format!("跳過還沒修的錯：{}。{}", self.what, self.why)
    }
}

/// 固定種子的亂數（splitmix64），跟 `crates/foreman-core/tests/decide_random.rs` 同一份。
struct Rng(u64);
impl Rng {
    fn next(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^ (z >> 31)
    }
    fn below(&mut self, n: u64) -> u64 {
        self.next() % n
    }
    fn chance(&mut self, pct: u64) -> bool {
        self.below(100) < pct
    }
}

/// 走到哪一格。順序與退回到哪照 `tables/code-change.toml`。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum At {
    Ai,
    Collect,
    Push,
    OpenPr,
    WaitCi,
    /// 合併那關：等使用者按〔合併〕或〔退回去修〕。
    Gate,
    Merge,
    Done,
}

impl At {
    fn name(self) -> &'static str {
        match self {
            At::Ai => "AI",
            At::Collect => "取回",
            At::Push => "推分支",
            At::OpenPr => "開 PR",
            At::WaitCi => "等檢查",
            At::Gate => "合併那關",
            At::Merge => "合併",
            At::Done => "結束",
        }
    }

    /// 過了走到哪。
    fn next(self) -> At {
        match self {
            At::Ai => At::Collect,
            At::Collect => At::Push,
            At::Push => At::OpenPr,
            At::OpenPr => At::WaitCi,
            At::WaitCi => At::Gate,
            At::Gate => At::Merge,
            At::Merge | At::Done => At::Done,
        }
    }

    /// 不過退到哪。
    fn back(self) -> At {
        match self {
            At::Merge => At::WaitCi,
            _ => At::Ai,
        }
    }
}

/// 數幾次的那幾件事，照這個順序印。
const COUNTED: [&str; 9] = [
    "中途被關掉",
    "主分支往前走",
    "別人推提交",
    "使用者拿掉提交",
    "送回去修",
    "換新舊步驟表",
    "從第一次推分支就開始出狀況的組合",
    "第一次推分支時被關掉",
    "第一次開 PR 時被關掉",
];
const CUT: usize = 0;
const MAIN: usize = 1;
const PUSHED: usize = 2;
const TAKEN: usize = 3;
const SENT_BACK: usize = 4;
const SWAPPED: usize = 5;
const EARLY: usize = 6;
const CUT_PUSH: usize = 7;
const CUT_OPEN: usize = 8;
type Tally = [u64; COUNTED.len()];

/// 別人推的一個提交。只有使用者自己做的事（拿掉、照停下的字貼指令放回去）會改這份紀錄，程式做的不改：改了檢查就跟著錯。
struct Other {
    commit: String,
    file: String,
    /// 推之前 PR 的分支在哪一版。
    before: String,
    /// 使用者拿掉了。
    out: bool,
    /// 使用者決定不要：AI 會把檔刪掉。合併前只看提交、不看檔；合併後檔不能在主分支上。
    unwanted: bool,
}

/// 一種組合。
struct Walk {
    id: u64,
    s: Site,
    rng: Rng,
    at: At,
    run: u64,
    entry: u64,
    /// 派工單的 `take_in`：真的是會收別人提交的新表。
    take_in: bool,
    /// 資料檔記的那一列 PR。
    pr: Option<PrSaid>,
    /// 使用者按〔合併〕時看到的那一版。
    pressed: Option<String>,
    /// 程式自己併主分支做出、記進資料檔的那一版。
    carried: Option<String>,
    /// 主分支進過的（提交, 檔）。
    main: Vec<(String, String)>,
    others: Vec<Other>,
    /// 上一步是合併那格被關掉。
    cut_at_merge: bool,
    /// 停下的字叫人回到合併那關再按〔退回去修〕。
    fix_at_gate: bool,
    /// 使用者選了不要，AI 正在拿掉；下次停在推分支就貼那行指令。
    dropping: bool,
    /// 上一次停下的字，與連續幾次停在同一句。
    said: (String, usize),
    log: Vec<String>,
    tally: Tally,
    skipped: Skipped,
    end: &'static str,
}

/// 一份 repo 在某一版的歷史與檔案。
struct Seen {
    head: String,
    commits: HashSet<String>,
    files: HashSet<String>,
}

fn seen(repo: &Path, rev: &str) -> Seen {
    let set = |args: &[&str]| -> HashSet<String> {
        sh_git(repo, args).lines().map(str::to_string).collect()
    };
    Seen {
        head: sh_git(repo, &["rev-parse", rev]).trim().to_string(),
        commits: set(&["rev-list", rev]),
        files: set(&["ls-tree", "-r", "--name-only", rev]),
    }
}

impl Walk {
    fn new(id: u64) -> Self {
        let s = site(&format!("ghr-{id}"));
        // 新版 git（2.56 實測）每次收到推送都丟一個整理程式到背景，走下一步時它還在動這份 repo。同 `site` 對使用者那份的做法，關掉。
        sh_git(&s.remote, &["config", "maintenance.auto", "false"]);
        sh_git(&s.remote, &["config", "gc.auto", "0"]);
        s.opened(1);
        let mut rng = Rng(id);
        let take_in = rng.chance(50);
        Walk {
            id,
            s,
            rng,
            at: At::Ai,
            run: 10,
            entry: 0,
            take_in,
            pr: None,
            pressed: None,
            carried: None,
            main: Vec::new(),
            others: Vec::new(),
            cut_at_merge: false,
            fix_at_gate: false,
            dropping: false,
            said: (String::new(), 0),
            log: Vec::new(),
            tally: Tally::default(),
            skipped: Skipped::default(),
            end: "",
        }
    }

    /// 四分之一從第一次推分支就開始出狀況。
    fn early(id: u64) -> bool {
        // 寫死 4、不用 `SHARES`：跟著改的話整批組合會換掉，要重驗抓不抓得到舊錯。
        (id / 4).is_multiple_of(4)
    }

    /// 從頭走到合併；`Err` 是哪裡沒守住。
    fn go(&mut self) -> Result<(), String> {
        if Self::early(self.id) {
            self.tally[EARLY] = 1;
        } else {
            while self.pr.is_none() {
                self.step(false)?;
            }
        }
        for _ in 0..18 + self.rng.below(13) {
            if self.at == At::Done {
                return Ok(());
            }
            self.events();
            self.check()?;
            self.step(true)?;
        }
        self.note("不再出新狀況".to_string());
        self.said = (String::new(), 0);
        let mut left = SETTLE;
        while self.at != At::Done {
            if left == 0 {
                return Err(format!(
                    "不再出新狀況之後走了 {SETTLE} 步還沒合併，停在{}；上次停下的字：{}",
                    self.at.name(),
                    self.said.0
                ));
            }
            left -= 1;
            self.step(false)?;
        }
        Ok(())
    }

    fn note(&mut self, text: String) {
        self.log.push(text);
    }

    // ───── 外面發生的事 ─────

    /// 兩步之間，外面可能發生的事。
    fn events(&mut self) {
        let (moves, same_line) = match self.at {
            At::Merge if self.cut_at_merge => (75, 15),
            At::Merge => (50, 25),
            At::WaitCi => (30, 60),
            _ => (10, 40),
        };
        self.cut_at_merge = false;
        let merged = self.merged();
        let (moves, same_line) = (self.rng.chance(moves), self.rng.chance(same_line));
        if moves && !merged {
            self.main_moves(same_line);
        }
        // 合掉之後再推、再拿掉，都跟這張 PR 無關了。
        let open = !merged && self.s.remote_branch(BRANCH).is_some();
        if self.rng.chance(12) && open {
            self.other_pushes();
        }
        if self.rng.chance(12) && open {
            let there: Vec<usize> = (0..self.others.len())
                .filter(|i| !self.others[*i].out)
                .collect();
            if !there.is_empty() {
                let pick = self.rng.below(there.len() as u64);
                self.take_out(there[usize::try_from(pick).unwrap()]);
            }
        }
        if self.rng.chance(6) {
            self.take_in = !self.take_in;
            self.tally[SWAPPED] += 1;
            let which = if self.take_in { "新" } else { "舊" };
            self.note(format!("換成{which}的步驟表"));
        }
    }

    fn merged(&self) -> bool {
        let hub = self.s.hub_state();
        hub.prs.first().is_some_and(|p| p.state == "MERGED")
    }

    fn main_moves(&mut self, same_line: bool) {
        let n = self.main.len() + 1;
        let file = format!("main-{n}.txt");
        let own = format!("主分支的第 {n} 個\n");
        let line = format!("pub fn a() {{ {}; }}\n", 9_000 + n);
        let mut files: Vec<(&str, Option<&[u8]>)> = vec![(&file, Some(own.as_bytes()))];
        if same_line {
            files.push(("src/lib.rs", Some(line.as_bytes())));
        }
        let commit = self.s.on_main(&n.to_string(), &files);
        self.tally[MAIN] += 1;
        let more = if same_line {
            "，也改到同一行"
        } else {
            ""
        };
        self.note(format!("主分支往前走（{file}{more}）"));
        self.main.push((commit, file));
    }

    fn other_pushes(&mut self) {
        let n = self.others.len() + 1;
        let file = format!("other-{n}.txt");
        let before = self.s.remote_branch(BRANCH).unwrap();
        let text = format!("別人的第 {n} 個\n");
        let commit = self.s.push_other_with(BRANCH, &file, &text, "別人推的");
        self.tally[PUSHED] += 1;
        self.note(format!("別人推了 {file}"));
        self.others.push(Other {
            commit,
            file,
            before,
            out: false,
            unwanted: false,
        });
    }

    /// 使用者把 PR 退到那個提交的前一版：疊在它上面的一起不見。
    fn take_out(&mut self, i: usize) {
        let to = self.others[i].before.clone();
        self.s.reset_remote(BRANCH, &to);
        let left = seen(&self.s.remote, &to).commits;
        let mut gone = Vec::new();
        for o in &mut self.others {
            if !o.out && !left.contains(&o.commit) {
                o.out = true;
                gone.push(o.file.clone());
            }
        }
        self.tally[TAKEN] += 1;
        self.note(format!("使用者從 PR 拿掉 {}", gone.join("、")));
    }

    // ───── 走一步 ─────

    /// 走一格。`wild`：還在出狀況的那段，動作可能做到一半被關掉、使用者不一定照停下的字做。每走一步檢查一次。
    fn step(&mut self, wild: bool) -> Result<(), String> {
        match self.at {
            At::Ai => self.ai()?,
            At::Gate => {
                let again = self.rng.chance(25) && wild;
                if again || self.fix_at_gate {
                    self.fix_at_gate = false;
                    self.tally[SENT_BACK] += 1;
                    self.note("停在合併那關，退回去修".to_string());
                    self.at = At::Ai;
                } else {
                    self.pressed = self.pr.as_ref().map(|p| p.head.clone());
                    self.note("使用者按〔合併〕".to_string());
                    self.at = At::Merge;
                }
            }
            _ => self.program(wild)?,
        }
        self.check()
    }

    /// 下一個 AI 開始前那一段（工人的 `before`），接著 AI 改。
    fn ai(&mut self) -> Result<(), String> {
        self.entry += 1;
        let mut o = worker_common::order("接著改", Vec::new());
        o.job = 1;
        o.entry = self.entry.try_into().unwrap();
        o.ai.cwd = Some(self.s.ai(1));
        o.collect = CollectKind::Git;
        o.control = Some(self.s.control(1));
        o.restore = self.rng.chance(50);
        let runs = self.s.dir.join("runs");
        std::fs::create_dir_all(&runs).unwrap();
        if let Err(e) = GitChanged.before(&o, &runs) {
            return Err(format!("AI 開始前換檔出錯：{}", self.plain(&e)));
        }
        let code = self.s.ai(1).join("src/lib.rs");
        let conflict = std::fs::read_to_string(&code).unwrap().contains("<<<<<<< ");
        // 第一次一定要改到東西才開得了 PR；之後有時看過覺得不用改。
        let change = self.rng.chance(80) || conflict || self.entry == 1;
        if change {
            std::fs::write(&code, format!("pub fn a() {{ {}; }}\n", self.entry)).unwrap();
        }
        let mut dropped = Vec::new();
        for o in self.others.iter().filter(|o| o.unwanted) {
            if std::fs::remove_file(self.s.ai(1).join(&o.file)).is_ok() {
                dropped.push(o.file.clone());
            }
        }
        let what = match (conflict, change) {
            (true, _) => "AI 解衝突",
            (false, true) => "AI 改",
            (false, false) => "AI 看過，沒改",
        };
        let files = dropped.join("、");
        self.note(match dropped.is_empty() {
            true => what.to_string(),
            false => format!("{what}，照使用者說的刪掉 {files}"),
        });
        self.at = At::Collect;
        Ok(())
    }

    fn order(&mut self) -> ProgramOrder {
        self.run += 1;
        let action = match self.at {
            At::Collect => "collect-changes",
            At::Push => "push-branch",
            At::OpenPr => "open-pr",
            At::WaitCi => "wait-ci",
            At::Merge => "merge",
            At::Ai | At::Gate | At::Done => unreachable!("{:?} 不是程式做的", self.at),
        };
        let mut o = if self.at == At::Collect {
            self.s.order(1, self.run, action)
        } else {
            // 同 `Reader::approved_heads`：按過的那一版；程式自己併的那一版要剛好是 PR 現在這版。
            let now = self.pr.as_ref().map(|p| p.head.as_str());
            let mut approved = Vec::new();
            if self.at == At::Merge {
                approved.extend(self.pressed.as_deref());
                approved.extend(self.carried.as_deref().filter(|c| Some(*c) == now));
            }
            self.s
                .gh_order(1, self.run, action, self.pr.clone(), &approved)
        };
        o.deadline = Some(now_ms() + 60_000 + PATIENCE);
        o.workspace.as_mut().unwrap().take_in = self.take_in;
        o
    }

    /// 程式做的一格。
    fn program(&mut self, wild: bool) -> Result<(), String> {
        let first_push = self.at == At::Push && self.s.remote_branch(BRANCH).is_none();
        let first_open = self.at == At::OpenPr && self.pr.is_none();
        let armed = self.rng.chance(match self.at {
            _ if first_push || first_open => 90,
            At::WaitCi => 80,
            At::Merge => 90,
            _ => 20,
        }) && wild;
        // 停在哪一步另開一支亂數：等檢查、合併裡面轉幾圈看時間，直接用主亂數的話，多轉一圈後面整串就不一樣。
        let mut dice = Rng(self.rng.next());
        let order = self.order();
        let mut cut: Option<String> = None;
        let got = act_with(&order, &mut |m| {
            let pct = match m.rsplit(':').next() {
                _ if first_push || first_open => 50,
                Some("viewed" | "keys" | "checked") => 5,
                _ => 35,
            };
            if armed && dice.chance(pct) {
                cut = Some(m.to_string());
                return Err("被關掉了".to_string());
            }
            Ok(())
        });
        let name = self.at.name();
        if let Some(m) = cut {
            if let Ok(o) = got {
                return Err(format!("{name}停在 {m} 該停下，卻做完了：{o:?}"));
            }
            self.tally[CUT] += 1;
            self.tally[CUT_PUSH] += u64::from(first_push);
            self.tally[CUT_OPEN] += u64::from(first_open);
            self.note(format!("{name} 做到 {m} 被關掉"));
            self.cut_at_merge = self.at == At::Merge;
            self.back_or_again();
            return Ok(());
        }
        match got {
            Ok(ProgramOutcome::Passed { pr, .. }) => {
                self.keep(pr);
                self.note(format!("{name} 過"));
                self.at = self.at.next();
                if self.at == At::Done {
                    if !self.merged() {
                        return Err(format!("{name}說過了，GitHub 上的 PR 卻沒有合併"));
                    }
                    self.end = "合併了";
                }
                Ok(())
            }
            Ok(ProgramOutcome::Failed { reason, pr }) => {
                self.keep(pr);
                let back = self.at.back();
                self.turned_back("不過", &reason, back)
            }
            Ok(ProgramOutcome::Conflict { reason, pr }) => {
                self.keep(pr);
                self.turned_back("跟主分支衝突", &reason, At::Ai)
            }
            Ok(ProgramOutcome::Broken { reason, .. }) | Err(reason) => self.stopped(&reason, wild),
        }
    }

    /// 收下交回的 PR，同 `store/apply.rs` 的 `write_pr`。
    fn keep(&mut self, pr: Option<PrSaid>) {
        let Some(pr) = pr else { return };
        if pr.carried {
            self.carried = Some(pr.head.clone());
        }
        let before = self.pr.take().and_then(|p| p.others);
        self.pr = Some(PrSaid {
            updated_at: Some(now_ms()),
            carried: false,
            others: pr.others.clone().or(before).or(Some(Vec::new())),
            ..pr
        });
    }

    fn turned_back(&mut self, how: &str, reason: &str, to: At) -> Result<(), String> {
        let (name, reason) = (self.at.name(), self.plain(reason));
        if reason.trim().is_empty() {
            return Err(format!("{name}{how}，卻沒寫原因"));
        }
        self.note(format!("{name} {how}：{reason}"));
        self.at = to;
        Ok(())
    }

    // ───── 停下之後使用者怎麼做 ─────

    fn stopped(&mut self, raw: &str, wild: bool) -> Result<(), String> {
        let (name, reason) = (self.at.name(), self.plain(raw));
        if reason.trim().is_empty() {
            return Err(format!("{name}停下，卻沒寫原因"));
        }
        self.note(format!("{name} 停下：{reason}"));
        if reason.contains("已經在 GitHub 上被合併") {
            if !self.merged() {
                return Err(format!("PR 還沒合併，{name}卻說合掉了：{reason}"));
            }
            self.at = At::Done;
            self.end = "早就在 GitHub 上合掉了，停下";
            return Ok(());
        }
        if wild && self.rng.chance(50) {
            self.back_or_again();
            return Ok(());
        }
        if self.said.0 == reason {
            self.said.1 += 1;
        } else {
            self.said = (reason.clone(), 1);
        }
        if !wild && self.said.1 >= STUCK {
            return Err(format!(
                "照停下的字做了，還是連續 {STUCK} 次停在同一句：{reason}"
            ));
        }
        self.obey(raw)
    }

    /// 照停下的字做。認的是原因裡的字：改了那些字要同步改這裡；認不出來的一律當「重試」。
    fn obey(&mut self, reason: &str) -> Result<(), String> {
        if reason.contains("從 PR 拿掉了，先不推回去") {
            // 還沒選過：一半不要、一半要留。送不回去修（跳過清單）就只能留。
            let drop_it = self.rng.chance(50) && !self.dropping;
            if drop_it && !self.skip(Instead::NotSentBack) {
                self.dropping = true;
                let had = seen(&self.s.control(1), "HEAD").commits;
                for o in &mut self.others {
                    o.unwanted |= o.out && had.contains(&o.commit);
                }
                self.note("使用者選不要那段".to_string());
                self.send_back();
                return Ok(());
            }
            self.dropping = false;
            return self.paste(reason.lines().last().unwrap());
        }
        let apart = [
            "分岔了",
            "有不是控制程式推的提交",
            "不要這幾個提交，就從 PR 拿掉",
        ];
        if apart.iter().any(|w| reason.contains(w)) {
            self.take_out_theirs();
            return Ok(());
        }
        let at = reason.find("按〔送回去修〕");
        if at.is_some_and(|i| !reason[..i].ends_with("不要")) {
            self.fix_at_gate =
                self.send_back() == Some(At::WaitCi) && reason.contains("〔退回去修〕");
            return Ok(());
        }
        if matches!(self.at, At::WaitCi | At::Merge) && self.skip(Instead::TakenOut) {
            self.take_out_theirs();
            return Ok(());
        }
        self.note("使用者按重試".to_string());
        Ok(())
    }

    /// 現在碰到的是不是還沒修的錯、要改走 `instead`；是就記一次。
    fn skip(&mut self, instead: Instead) -> bool {
        let hit = |k: &Skip| k.instead == instead && (k.hit)(&self.s);
        let Some(i) = SKIPS.iter().position(hit) else {
            return false;
        };
        self.skipped[i] += 1;
        self.note(SKIPS[i].say());
        true
    }

    /// 別人推的、還沒收進控制程式那份的，從 PR 拿掉。
    fn take_out_theirs(&mut self) {
        let ours = seen(&self.s.control(1), "HEAD").commits;
        match (self.others.iter()).position(|o| !o.out && !ours.contains(&o.commit)) {
            Some(i) => self.take_out(i),
            None => self.note("PR 上沒有還沒收進來的，使用者按重試".to_string()),
        }
    }

    /// 照貼停下的字最後那一行，把拿掉的放回 PR。
    fn paste(&mut self, line: &str) -> Result<(), String> {
        let o = Command::new("sh")
            .args(["-c", line])
            .env("GIT_CONFIG_GLOBAL", "/dev/null")
            .env("GIT_CONFIG_NOSYSTEM", "1")
            .output()
            .unwrap();
        if !o.status.success() {
            let why = self.plain(&String::from_utf8_lossy(&o.stderr));
            return Err(format!("照停下的字貼那行指令，沒成功：{why}"));
        }
        let there = seen(&self.s.remote, &format!("refs/heads/{BRANCH}")).commits;
        let mut back = Vec::new();
        for o in &mut self.others {
            if o.out && there.contains(&o.commit) {
                o.out = false;
                back.push(o.file.clone());
            }
        }
        self.note(format!("使用者貼那行指令，放回 {}", back.join("、")));
        Ok(())
    }

    /// 不看停下的字：送回去修，或換一個執行編號重來。
    fn back_or_again(&mut self) {
        let pct = if self.at == At::Merge { 15 } else { 50 };
        if self.rng.chance(pct) {
            self.send_back();
        } else {
            self.note("重來".to_string());
        }
    }

    /// 按〔送回去修〕；回走到哪，在跳過清單上就不按、改成重來。
    /// 合併那格按一次只退到等檢查，卡上有使用者說過的話時才直接交給 AI。
    fn send_back(&mut self) -> Option<At> {
        if self.skip(Instead::NotSentBack) {
            return None;
        }
        self.tally[SENT_BACK] += 1;
        self.at = match self.at {
            At::Merge if self.rng.chance(50) => At::WaitCi,
            _ => At::Ai,
        };
        self.note(format!("使用者按〔送回去修〕，到{}", self.at.name()));
        Some(self.at)
    }

    // ───── 每一步的檢查 ─────

    /// 三個地方：控制程式那份、PR 的分支、主分支。
    fn check(&self) -> Result<(), String> {
        // 控制程式那份還沒收進來時本來就沒有：歷史裡有那個提交，檔才一定要在。
        self.kept(&seen(&self.s.control(1), "HEAD"), "控制程式那份")?;
        if self.s.remote_branch(BRANCH).is_some() {
            let pr = seen(&self.s.remote, &format!("refs/heads/{BRANCH}"));
            for o in &self.others {
                let (commit, file) = (pr.commits.contains(&o.commit), pr.files.contains(&o.file));
                if o.out && (commit || file) {
                    return Err(format!("使用者從 PR 拿掉的 {} 又回到 PR 上", o.file));
                }
                if !o.out && !(commit && (file || o.unwanted)) {
                    return Err(format!("別人推的 {} 從 PR 消失", o.file));
                }
            }
            self.kept(&pr, "PR 的分支")?;
        }
        let main = seen(&self.s.remote, "refs/heads/main");
        if let Some((_, f)) = self.main.iter().find(|(_, f)| !main.files.contains(f)) {
            return Err(format!("主分支上別人的 {f} 不見了"));
        }
        let merged = self.merged();
        for o in &self.others {
            let there = main.files.contains(&o.file);
            if o.out && (there || main.commits.contains(&o.commit)) {
                return Err(format!("使用者從 PR 拿掉的 {} 進了主分支", o.file));
            }
            // 使用者選了不要、AI 已經刪掉的，提交會進歷史，檔不能跟著進去。
            if merged && o.unwanted && there {
                return Err(format!("使用者不要的 {} 進了主分支", o.file));
            }
            // PR 一合掉，還在的都要進主分支，不看合的是哪一版。
            if merged && !o.out && !o.unwanted && !there {
                return Err(format!("合併之後，別人推的 {} 不在主分支上", o.file));
            }
        }
        Ok(())
    }

    /// 歷史裡記著含有別人的提交，那個檔就要在。
    fn kept(&self, now: &Seen, place: &str) -> Result<(), String> {
        let others = (self.others.iter()).filter(|o| !o.unwanted);
        let all =
            (self.main.iter().map(|(c, f)| (c, f))).chain(others.map(|o| (&o.commit, &o.file)));
        for (commit, file) in all {
            if now.commits.contains(commit) && !now.files.contains(file) {
                return Err(format!("{place}記著含有那個提交，{file} 卻不見了"));
            }
        }
        Ok(())
    }

    /// 拿掉每次跑都不一樣的：暫存資料夾的位置、提交的編號。
    fn plain(&self, text: &str) -> String {
        let text = text.replace(self.s.dir.to_str().unwrap(), "…");
        let mut out = String::new();
        let mut hex = String::new();
        for c in text.chars().chain(['\0']) {
            if matches!(c, '0'..='9' | 'a'..='f') {
                hex.push(c);
                continue;
            }
            out.push_str(if hex.len() >= 7 { "某版" } else { &hex });
            hex.clear();
            out.push(c);
        }
        out.pop();
        out
    }
}

/// 每一份加起來的結果。
struct Whole {
    shares: u64,
    began: Option<Instant>,
    lines: Vec<(u64, String)>,
    tally: Tally,
    skipped: Skipped,
    /// 有一份中途出錯：總數不完整。
    broken: bool,
}

static WHOLE: Mutex<Whole> = Mutex::new(Whole {
    shares: 0,
    began: None,
    lines: Vec::new(),
    tally: [0; COUNTED.len()],
    skipped: [0; SKIPS.len()],
    broken: false,
});

fn whole() -> MutexGuard<'static, Whole> {
    WHOLE.lock().unwrap_or_else(PoisonError::into_inner)
}

/// 一份做完（或中途出錯）就把自己的結果加進總數；最後一份印。
#[derive(Default)]
struct Share {
    lines: Vec<(u64, String)>,
    tally: Tally,
    skipped: Skipped,
    finished: bool,
}

impl Drop for Share {
    fn drop(&mut self) {
        let mut all = whole();
        all.shares += 1;
        all.broken |= !self.finished;
        all.lines.append(&mut self.lines);
        for (sum, n) in all.tally.iter_mut().zip(self.tally) {
            *sum += n;
        }
        for (sum, n) in all.skipped.iter_mut().zip(self.skipped) {
            *sum += n;
        }
        if all.shares == SHARES {
            // 先換行：`--test-threads=1` 時，前面那行「test …」還沒換行。
            println!("\n{}", all.say());
        }
    }
}

impl Whole {
    fn say(&mut self) -> String {
        self.lines.sort();
        let mut out: Vec<String> = self.lines.iter().map(|(_, l)| l.clone()).collect();
        out.push(format!("共 {} 種。", self.lines.len()));
        for (name, n) in COUNTED.iter().zip(self.tally) {
            out.push(format!("{name}：{n}"));
        }
        for (k, n) in SKIPS.iter().zip(self.skipped) {
            out.push(format!("（{}。碰到 {n} 次）", k.say()));
        }
        if self.broken {
            out.push("有一份中途出錯，上面的總數不完整。".to_string());
        }
        let took = self.began.map_or(0, |t| t.elapsed().as_secs());
        out.push(format!("花 {took} 秒"));
        out.join("\n")
    }
}

/// 走編號除以 `SHARES` 餘 `n` 的那幾種。
fn share(n: u64) {
    let one = std::env::var(ONE)
        .ok()
        .map(|v| v.parse::<u64>().expect("GITHUB_RANDOM_ONE 要是一個編號"));
    let ids = match one {
        Some(id) => id..=id,
        None => FIRST..=FIRST + COUNT - 1,
    };
    whole().began.get_or_insert_with(Instant::now);
    let mut mine = Share::default();
    let mut red = Vec::new();
    for id in ids.filter(|id| id % SHARES == n) {
        let mut w = Walk::new(id);
        // 當掉也算這一種沒過：印得出是哪一種、走到哪，同一份後面的照走。
        let done = catch_unwind(AssertUnwindSafe(|| w.go())).unwrap_or_else(|e| {
            let text = e.downcast_ref::<String>().map(String::as_str);
            let text = text.or_else(|| e.downcast_ref::<&str>().copied());
            Err(format!("中途當掉：{}", w.plain(text.unwrap_or("沒有字"))))
        });
        for (sum, n) in mine.tally.iter_mut().zip(w.tally) {
            *sum += n;
        }
        for (sum, n) in mine.skipped.iter_mut().zip(w.skipped) {
            *sum += n;
        }
        let steps = w.log.join("\n  ");
        let early = if Walk::early(id) {
            "（從第一次推分支就開始出狀況）"
        } else {
            ""
        };
        match done {
            Ok(()) => {
                if one.is_some() {
                    println!("第 {id} 種{early}：\n  {steps}");
                }
                let line = format!("第 {id} 種：{}{early}", w.end);
                mine.lines.push((id, line));
                // 過了就先刪：四十種一起留著很占記憶體。刪不掉（別人那份的 git 還在背景整理）不算錯，`scratch` 收尾時會再刪一次。
                let _ = std::fs::remove_dir_all(&w.s.dir);
            }
            Err(why) => {
                mine.lines.push((id, format!("第 {id} 種：沒過{early}")));
                red.push(format!(
                    "第 {id} 種沒過{early}：{why}\n  {steps}\n只重跑這一種：{ONE}={id} cargo test --locked -p foreman --test all github_random:: -- --nocapture"
                ));
            }
        }
    }
    mine.finished = true;
    drop(mine);
    assert!(red.is_empty(), "{}", red.join("\n\n"));
    let all = whole();
    if one.is_none() && all.shares == SHARES && !all.broken {
        let never: Vec<&str> = (COUNTED.iter().zip(all.tally))
            .filter(|(_, n)| *n == 0)
            .map(|(name, _)| *name)
            .collect();
        assert!(
            never.is_empty(),
            "這一批一次都沒發生過：{}",
            never.join("、")
        );
    }
}

#[test]
fn mixed_up_events_lose_nothing_and_always_finish() {
    // 自己開，不拆成幾支測試：測試框架同時跑幾支照核心數，GitHub 的機器只有 4 顆，多半時間又都在等 git。
    std::thread::scope(|s| {
        for n in 0..SHARES {
            // 要取名：`scratch` 認得有名字的執行緒，它結束時才刪自己建的暫存資料夾。
            let named = std::thread::Builder::new().name(format!("github_random-{n}"));
            named.spawn_scoped(s, move || share(n)).unwrap();
        }
    });
}
