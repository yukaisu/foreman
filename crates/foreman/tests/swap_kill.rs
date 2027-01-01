//! 換新版加上亂砍：真的 `foreman run` 被強制砍、工人被整組強制砍，中間換 3 次新版（1 次帶資料檔改版），
//! 另有 1 個試跑沒過的新版不換上去。查每件工作結束時不是做完、照表停在關卡、照安排沒動，
//! 就是被砍造成的停下（不超過該做完件數的 1%）；同一件對外的事最多做一次；同一件工作沒有同時兩個 AI、
//! 兩個工人；工人沒被砍過的 AI 格子，換新版前後都不重做；每次換新版都接回還在跑的工人。
//!
//! 兩支：`swap_and_kill_small`（100 件，平常就會跑）與 `swap_and_kill_thousand`（1,000 件，`#[ignore]`）。
//! 千件版不在 GitHub 上跑：本機要幾分鐘，GitHub 的機器跑不跑得動沒量過；要換掉巡查、工人、資料檔
//! 的寫法，或一個大階段做完時，在本機手動跑一次：
//! `cargo build --locked -p foreman --example foreman-next` 之後
//! `cargo test --locked -p foreman --test swap_kill -- --ignored --nocapture thousand`。
//!
//! 邊界：真的起編好的執行檔、真的 SIGKILL、真的使用者層 systemd、真的工人與假 AI；砍法、起控制程式、
//! 數砍了幾次都用 tests/kill_common（跟 tests/run_and_worker_kill.rs 同一份）。工作由測試自己用 `Writer`
//! 開（開完放掉寫入權）。每件 5 格，三種表：一般（程式→AI→程式→AI→程式）、表裡有關卡（第 4 格是關卡）、
//! 會開子工作（第 1 格交 2 件一般的子工作清單、第 2 格開出去）。另有等別件做完才開始、沒按開始、
//! 中途暫停（第一個 AI 格在跑時從指令通道送「移到暫停」）三種；千件版再挑 3 件對同一格連砍 4 次。
//!
//! 換新版一次：等可砍的工人至少 5 個 → 新版對資料檔跑 `selfcheck`（要「過了」）→ 舊的送 SIGTERM 等它停
//! （做完這一輪才停，跟 `systemctl restart` 一樣）→ 新版先複製到旁邊再改名蓋過去 → 起新版，要印
//! 「接回工人」、不能印「對不上收掉」。三次依序換上：正式版的複本、帶改版的 `foreman-next`、它的複本。
//! 試跑沒過那次用 `FOREMAN_NEXT=broken` 的 `foreman-next`：`selfcheck` 要回 1、資料檔版本沒變、舊的還活著。
//! 帶改版那次換完，測試行程自己也換成同一份改版檔清單再重開 `Reader`；改版檔清單整個行程共用，
//! 兩支測試開頭拿同一把鎖、先設回正式版那份。
//!
//! 亂數這部分不宣稱「拿掉任何一個判斷一定紅」（理由同 tests/worker_kill.rs 檔頭）。明說會紅的兩種：
//! `foreman_core::decide::MAX_LOST` 改成 0（工人被砍一次就停下等你：兩種規模都在一分鐘內紅，實測紅在「要暫停的工作還沒送就停了」：
//! 暫停的目標第一個 AI 格做很久，最常被隨機砍到）、`worker/watch.rs` 重開後的
//! 核對改成一律對不上（換新版沒接回，縮小版就紅）。
//!
//! 亂數種子印在第一行，`FOREMAN_SWAP_KILL_SEED=<種子>` 重放同一組工作長度、開始時間、動作順序與間隔
//! （真的砍在哪一刻每次還是不同）。結束時（失敗也一樣）把自己名字開頭的單位全部強制砍掉；
//! 被 Ctrl-C 中斷時不會跑到這一步，收法見 README〈控制程式怎麼看著工人〉。
//!
//! 一輪多久：結果表印客氣停下那幾支的「一輪最長」，另外數每支當場印的「慢：」那行（一輪 1 秒以上才印）。
//! 客氣停下的那幾支一輪最長到 1 秒以上的，輸出裡一定要有「慢：」那行。設了 `FOREMAN_SWAP_KILL_MAX_TICK_MS=<毫秒>` 時，
//! 「一輪最長」與每行「慢：」的毫秒數都要小於它，不然算失敗；沒設不擋（機器被別的工作佔滿時才不會誤報）。
//! 模擬系統服務變慢：PATH 前面放 `tests/fixtures/slow-systemd`（每次系統指令多等 `FOREMAN_SLOW_SYSTEMD` 秒，預設 0.03）。
//! 模擬別的程式塞磁碟：設 `FOREMAN_SWAP_KILL_SLOW_DISK=<最少>-<最多>`（毫秒），測試用 `cc` 把
//! `tests/fixtures/slow-disk/slowsync.c` 編好、起 `foreman run` 時用 `LD_PRELOAD` 載入：控制程式每次等磁碟多睡這麼久，
//! 只在每 `SLOW_DISK_PERIOD` 秒的前 `SLOW_DISK_BURST` 秒（工人不帶，同一台機器上別的程式也不受影響）。
//! 跑完沒看到它留下的記號檔就算失敗（沒真的拖慢，量到的數字不算數）。結束時另印寫入日誌還有幾頁沒搬回主檔。
//!
//! 保護不到：控制程式裝成常駐服務時的換新版（這裡直接起 `foreman run`）；真的 Claude Code；
//! 剛好砍在資料檔改版寫到一半（在 `migrate_kill.rs`）；控制程式被強制砍在一輪中間時，那一輪不會印「慢：」，
//! 越長的輪越容易漏，靠客氣停下那幾支的最長值與系統服務變慢時的驗收補。
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::too_many_lines)]

mod kill_common;
mod store_common;
mod worker_common;

#[path = "next_version/steps.rs"]
mod next_steps;

use foreman::cmd_job;
use foreman::engine::outside::AppendLog;
use foreman::inbox::door::Door;
use foreman::store::read::Reader;
use foreman::store::schema::{MIGRATIONS, set_steps, version};
use foreman::store::writer::Writer;
use foreman::store::{
    Actor, JobId, JobRow, Millis, Move, MoveAct, NewJob, Opening, Read, Shelf, StoreError,
};
use foreman::worker::fake_ai::{RecordEvent, read_record};
use foreman::worker::service::STOP_GRACE;
use foreman_core::decide::{MAX_LOST, Status, Why};
use foreman_core::place::Place;
use kill_common::{
    PICK_LIMIT, SLICE, Stage, Tally, candidates, check_doubled, kill_run,
    kill_run_then_worker_where, kill_unit, kill_worker_where,
};
use rusqlite::Connection;
use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};
use std::sync::Mutex;
use std::time::{Duration, Instant};
use worker_common::Rng;

/// 改版檔清單整個行程共用：兩支測試一起跑（`--include-ignored`）時一支跑完才換下一支。
static STEPS_LOCK: Mutex<()> = Mutex::new(());

/// 一般：程式 → AI → 程式 → AI → 程式。做完流水帳 3 把鑰匙、AI 兩格。
const MIX5: &str = r#"title = "五格一般"
name = "mix5"
format = 1

[[step]]
id = "a"
kind = "program"
action = "fake-external"

[[step]]
id = "b"
kind = "ai"
prompt = "p/b.md"

[[step]]
id = "c"
kind = "program"
action = "fake-external"

[[step]]
id = "d"
kind = "ai"
prompt = "p/d.md"

[[step]]
id = "e"
kind = "program"
action = "fake-external"
"#;

/// 表裡有關卡：程式 → AI → 程式 → 關卡 → 程式。照表停在第 4 格（編號 3），流水帳 2 把。
const GATE5: &str = r#"title = "五格有關卡"
name = "gate5"
format = 1

[[step]]
id = "a"
kind = "program"
action = "fake-external"

[[step]]
id = "b"
kind = "ai"
prompt = "p/b.md"

[[step]]
id = "c"
kind = "program"
action = "fake-external"

[[step]]
id = "d"
kind = "gate"
title = "核准"
reject_to = "c"

[[step]]
id = "e"
kind = "program"
action = "fake-external"
"#;

/// 會開子工作：交清單（`fake-facts`，2 件 `mix5`）→ 開子工作 → AI → 程式 → 程式。做完流水帳 2 把。
const BIG5: &str = r#"title = "五格開子工作"
name = "big5"
format = 1

[[step]]
id = "a"
kind = "program"
action = "fake-facts"
script = "big.json"

[[step]]
id = "b"
kind = "children"
from = "a"

[[step]]
id = "c"
kind = "ai"
prompt = "p/c.md"

[[step]]
id = "d"
kind = "program"
action = "fake-external"

[[step]]
id = "e"
kind = "program"
action = "fake-external"
"#;

/// 子工作的 AI 格做多久（毫秒）：子工作的題目在表資料夾裡，每件一樣。
const CHILD_WORK_MS: u64 = 2_000;
/// 中途暫停、連砍目標的第一個 AI 格做多久（毫秒）：它們不會做完（被暫停、被砍到停下），
/// 只要比整串動作長，什麼時候輪到它們的動作都還在跑。
const LONG_WORK_MS: u64 = 600_000;
/// 隨機砍工人時，同一件最多砍幾次：跟 `MAX_LOST`（連續不見幾次還重派）同值，所以隨機砍砍不出
/// 「被砍造成的停下」，那一欄只會是連砍目標。刻意寫死、不引用 `MAX_LOST`：隨機砍的上限不跟著它變，
/// 把 `MAX_LOST` 改小時隨機砍照樣砍到 3 次、照樣砍得出停下（實測紅法見檔頭）；引用的話上限跟著變小，
/// 改成 0 時一個工人都挑不到，紅成「沒有工人可砍」。
const RANDOM_KILL_CAP: u32 = 3;
/// 換新版前至少要有幾個可砍的工人：確保換的當下有工人可接回。
const MIN_WORKERS_AT_SWAP: usize = 5;
/// 換新版幾次（依序：正式版的複本、帶改版的下一版、下一版的複本）。
const SWAPS: usize = 3;
/// 模擬磁碟慢時，每這麼多秒裡有 `SLOW_DISK_BURST` 秒慢。照 PR #94 實測別人塞磁碟是一陣 5～25 秒挑的；
/// 實際量到別人塞磁碟的樣子變了（例如一直慢、不是一陣一陣）再改。
const SLOW_DISK_PERIOD: u32 = 30;
const SLOW_DISK_BURST: u32 = 10;
/// 中途暫停最多等多久等到它的第一個 AI 格在跑、送得進去。暫停的目標一開好就開始、第一個 AI 格做 10 分鐘，
/// 正常幾秒內就送得進去；60 秒是給控制程式剛好被砍、換新版時多等幾輪的餘裕。機器慢到常常等超過才放開。
const PAUSE_LIMIT: Duration = Duration::from_secs(60);
/// 起新版之後最多等多久等它印「接回工人」：重開後第一輪就核對，`--every 100` 時 10 秒綽綽有餘。
/// 等不到不在這裡失敗（記成沒接回，最後斷言）；巡一輪常常超過幾秒時才放開。
const ADOPT_LIMIT: Duration = Duration::from_secs(10);

/// 每種規模的參數。
struct Scale {
    /// 印在結果表與暫存資料夾名字上。
    name: &'static str,
    /// 一般 `mix5`（含中途暫停、連砍目標以外的）、等別件、會開子工作、表裡有關卡、沒按開始、中途暫停。
    mix: usize,
    after: usize,
    big: usize,
    gate: usize,
    undecided: usize,
    paused: usize,
    /// 對同一格連砍 4 次的目標件數（另外算，不在 `mix` 裡）。
    chains: usize,
    /// 砍控制程式、隨機砍工人各幾次（後者含「砍控制程式再趁停著砍工人」那幾組）。
    run_kills: u32,
    worker_kills: u32,
    down_pairs: usize,
    /// 每格 AI 做多久、開始時間分散在多長一段、兩次動作間隔、控制程式被砍後停多久（毫秒）。
    work_ms: (u64, u64),
    spread_ms: u64,
    gap_ms: (u64, u64),
    down_ms: (u64, u64),
    /// 動作做完之後，等每件工作結束最多多久。
    end_limit: Duration,
}

/// 縮小版：改到有關的程式時，合併前就跑。動作 30 個左右，本機約 45 秒。
/// 數量是千件版的十分之一；不連砍（被砍造成的停下要是 0 件），所以隨機砍工人避開已經砍過 3 次的工作。
/// 等工作結束 2 分鐘，跟 tests/run_and_worker_kill.rs 一樣。
const SMALL: Scale = Scale {
    name: "縮小版",
    mix: 60,
    after: 10,
    big: 10,
    gate: 10,
    undecided: 5,
    paused: 5,
    chains: 0,
    run_kills: 10,
    worker_kills: 10,
    down_pairs: 2,
    work_ms: (2_000, 6_000),
    spread_ms: 30_000,
    gap_ms: (200, 900),
    down_ms: (0, 800),
    end_limit: Duration::from_secs(120),
};

/// 千件版：手動跑（理由見檔頭）。1,000 件、砍合計 100 次以上。開始時間拉到 4 分鐘，同時活著的工人維持在
/// 幾十個（1,000 件 × 2 格 × 平均 4 秒 ÷ 240 秒 ≈ 35）；動作 150 個左右，跑完時工作還沒全部開始，
/// 最後幾件照樣有工人可砍。
const THOUSAND: Scale = Scale {
    name: "千件版",
    mix: 597,
    after: 100,
    big: 100,
    gate: 100,
    undecided: 50,
    paused: 50,
    chains: 3,
    run_kills: 50,
    worker_kills: 50,
    down_pairs: 5,
    work_ms: (2_000, 6_000),
    spread_ms: 240_000,
    gap_ms: (200, 900),
    down_ms: (0, 800),
    end_limit: Duration::from_secs(300),
};

/// 每件工作是哪一種。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Kind {
    Mix,
    After,
    Big,
    Child,
    Gate,
    Undecided,
    Paused,
    Chain,
}

impl Kind {
    /// 哪幾格是 AI（從 0 起）。
    fn ai_steps(self) -> &'static [usize] {
        match self {
            Kind::Gate => &[1],
            Kind::Big => &[2],
            _ => &[1, 3],
        }
    }

    /// 做完時流水帳該有幾把鑰匙。
    fn keys_when_done(self) -> usize {
        match self {
            Kind::Big => 2,
            _ => 3,
        }
    }
}

/// 一種動作。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Act {
    Run,
    Worker,
    /// 砍控制程式，趁它停著砍一個工人，之後才排重起。
    RunThenWorker,
    /// 對這件的同一格連砍 4 次。
    Chain(JobId),
    /// 在這件的第一個 AI 格在跑時送「移到暫停」。
    Pause(JobId),
    /// 第幾次換新版（0 起）。
    Swap(usize),
    /// 試跑沒過的新版：不換。
    BadCheck,
}

/// 中途暫停送成的那一刻：版本號與執行次數。
#[derive(Clone, Copy, Debug)]
struct PausedAt {
    version: i64,
    runs: usize,
}

/// 結束時每件歸哪一類。
#[derive(Clone, Debug, PartialEq, Eq)]
enum End {
    Done,
    /// 表裡安排的停下。
    Gate,
    /// 照安排沒動（沒按開始、暫停中）。
    Still,
    /// 被砍造成的停下。
    Lost,
    /// 被「被砍造成的停下」拖住（等它的、它的父工作）。
    Dragged,
    /// 卡在中間：其他一律算這個，原因寫在字串。
    Stuck(String),
}

fn seed() -> u64 {
    std::env::var("FOREMAN_SWAP_KILL_SEED")
        .ok()
        .and_then(|s| s.parse().ok())
        .unwrap_or_else(|| {
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_secs()
        })
}

/// 正式版執行檔。
fn release_bin() -> PathBuf {
    PathBuf::from(env!("CARGO_BIN_EXE_foreman"))
}

/// 「下一版」執行檔：跟正式版放同一個 target 底下的 examples/。
fn next_bin() -> PathBuf {
    let bin = release_bin()
        .parent()
        .unwrap()
        .join("examples/foreman-next");
    assert!(
        bin.exists(),
        "找不到 {}；先編：cargo build --locked -p foreman --example foreman-next",
        bin.display()
    );
    bin
}

/// 一格 AI 的題目：做多久、起落紀錄寫哪。
fn prompt(ms: u64, record: &Path) -> String {
    format!("fake: work {ms}\nfake: record {}", record.display())
}

/// 子工作的表與題目放進表資料夾（控制程式開子工作時從這裡凍結）。
fn write_child_table(stage: &Stage) {
    let dir = stage.dir.join("tables");
    std::fs::create_dir_all(dir.join("p")).unwrap();
    std::fs::write(dir.join("mix5.toml"), MIX5).unwrap();
    let text = prompt(CHILD_WORK_MS, &stage.record);
    std::fs::write(dir.join("p/b.md"), &text).unwrap();
    std::fs::write(dir.join("p/d.md"), &text).unwrap();
}

/// 一件工作：走 `table`、題目檔 `files`、幾點後才開始 `at`；沒按開始的開成「還沒決定」。
fn new_job(table: &str, files: &[(&str, String)], kind: Kind, at: Option<i64>) -> NewJob {
    let files: Vec<(&str, &str)> = files.iter().map(|(p, t)| (*p, t.as_str())).collect();
    let mut new = worker_common::job(table, &files, "換新版加上亂砍", at);
    if kind == Kind::Undecided {
        new.opening = Opening::Undecided;
    }
    new
}

/// 開全部工作，回（工作, 哪一種）。開完放掉寫入權。開始時間由另一串亂數在前段裡挑，不跟題目長短搶。
fn open_all(stage: &Stage, scale: &Scale, rng: &mut Rng) -> Vec<(JobId, Kind)> {
    let writer = Writer::open(&stage.db, cmd_job::clock()).unwrap();
    let h = writer.handle();
    // 這裡驗的是換版砍不壞，不是額度：不管每天額度，等到條件的才會自己開始。
    h.pace(foreman::store::PaceWrite::IgnorePace(true)).unwrap();
    let rec = &stage.record;
    let mut at_rng = Rng((rng.0 ^ 0x5bd1_e995).max(1));
    let mut at = || Some(cmd_job::now() + i64::try_from(at_rng.below(scale.spread_ms)).unwrap());
    let work = |rng: &mut Rng| prompt(rng.between(scale.work_ms.0, scale.work_ms.1), rec);
    let long = prompt(LONG_WORK_MS, rec);
    let mut jobs: Vec<(JobId, Kind)> = Vec::new();
    // 連砍目標與中途暫停：馬上開始，第一個 AI 格做很久。
    for (n, kind) in [(scale.chains, Kind::Chain), (scale.paused, Kind::Paused)] {
        for _ in 0..n {
            let files = [("p/b.md", long.clone()), ("p/d.md", work(rng))];
            jobs.push((h.open_job(new_job(MIX5, &files, kind, None)).unwrap(), kind));
        }
    }
    let mut mixes = Vec::new();
    for _ in 0..scale.mix {
        let files = [("p/b.md", work(rng)), ("p/d.md", work(rng))];
        let id = h.open_job(new_job(MIX5, &files, Kind::Mix, at())).unwrap();
        mixes.push(id);
        jobs.push((id, Kind::Mix));
    }
    for _ in 0..scale.after {
        let files = [("p/b.md", work(rng)), ("p/d.md", work(rng))];
        let mut new = new_job(MIX5, &files, Kind::After, at());
        new.after = vec![mixes[rng.below(mixes.len() as u64) as usize]];
        jobs.push((h.open_job(new).unwrap(), Kind::After));
    }
    let kids = serde_json::json!({ "children": [
        { "table": "mix5", "title": "子一", "facts": {} },
        { "table": "mix5", "title": "子二", "facts": {} },
    ]})
    .to_string();
    for _ in 0..scale.big {
        let files = [("big.json", kids.clone()), ("p/c.md", work(rng))];
        jobs.push((
            h.open_job(new_job(BIG5, &files, Kind::Big, at())).unwrap(),
            Kind::Big,
        ));
    }
    for _ in 0..scale.gate {
        let files = [("p/b.md", work(rng))];
        jobs.push((
            h.open_job(new_job(GATE5, &files, Kind::Gate, at()))
                .unwrap(),
            Kind::Gate,
        ));
    }
    for _ in 0..scale.undecided {
        let files = [("p/b.md", work(rng)), ("p/d.md", work(rng))];
        let new = new_job(MIX5, &files, Kind::Undecided, None);
        jobs.push((h.open_job(new).unwrap(), Kind::Undecided));
    }
    jobs
}

fn rng_between(rng: &mut Rng, (lo, hi): (u64, u64)) -> u64 {
    rng.between(lo, hi)
}

/// 動作串：砍控制程式、隨機砍工人（其中 `down_pairs` 組是「砍控制程式、趁停著砍工人」）、連砍、中途暫停、
/// 3 次換新版、1 次試跑沒過，洗牌成一串；換新版照洗出來的先後編成第 0、1、2 次。
fn plan(scale: &Scale, jobs: &[(JobId, Kind)], rng: &mut Rng) -> Vec<Act> {
    let pick = |k: Kind| {
        jobs.iter()
            .filter(move |(_, kind)| *kind == k)
            .map(|(j, _)| *j)
    };
    let singles = |n: u32| n as usize - scale.down_pairs;
    let mut acts: Vec<Act> = std::iter::repeat_n(Act::Run, singles(scale.run_kills))
        .chain(std::iter::repeat_n(
            Act::Worker,
            singles(scale.worker_kills),
        ))
        .chain(std::iter::repeat_n(Act::RunThenWorker, scale.down_pairs))
        .chain(pick(Kind::Chain).map(Act::Chain))
        .chain(pick(Kind::Paused).map(Act::Pause))
        .chain(std::iter::repeat_n(Act::Swap(0), SWAPS))
        .chain(std::iter::once(Act::BadCheck))
        .collect();
    for i in (1..acts.len()).rev() {
        let j = rng.below(i as u64 + 1) as usize;
        acts.swap(i, j);
    }
    let mut nth = 0;
    for act in &mut acts {
        if let Act::Swap(_) = act {
            *act = Act::Swap(nth);
            nth += 1;
        }
    }
    acts
}

/// 跑一支執行檔的 `selfcheck`。
fn selfcheck(bin: &Path, db: &Path, mode: Option<&str>) -> Output {
    let mut cmd = Command::new(bin);
    if let Some(m) = mode {
        cmd.env("FOREMAN_NEXT", m);
    }
    cmd.args(["selfcheck", "--db"])
        .arg(db)
        .stdin(Stdio::null())
        .output()
        .unwrap()
}

fn file_version(db: &Path) -> i64 {
    version(&Connection::open(db).unwrap()).unwrap()
}

/// 換新版一次（設計見檔頭）。新起的那一支印了「接回工人」回 `None`；沒印回 `Some(經過)`，最後斷言時印出來。
fn swap(stage: &mut Stage, nth: usize) -> Option<String> {
    while stage.current.is_none() {
        stage.nap(SLICE);
    }
    let began = Instant::now();
    while candidates(stage).len() < MIN_WORKERS_AT_SWAP {
        assert!(
            began.elapsed() < PICK_LIMIT,
            "{PICK_LIMIT:?} 都湊不到 {MIN_WORKERS_AT_SWAP} 個可砍的工人來換新版（參數讓工作太早做完）"
        );
        stage.nap(SLICE);
    }
    let candidate = if nth == 0 { release_bin() } else { next_bin() };
    let out = selfcheck(&candidate, &stage.db, None);
    let said = String::from_utf8_lossy(&out.stdout);
    assert!(
        out.status.code() == Some(0) && said.contains("過了"),
        "第 {} 次換新版的試跑沒過：{:?}\n{said}{}",
        nth + 1,
        out.status,
        String::from_utf8_lossy(&out.stderr)
    );
    let stopped = stage.stop_run();
    assert_eq!(
        stopped.code(),
        Some(0),
        "第 {} 支 foreman run 收到 SIGTERM 沒有正常結束：\n{}",
        stage.started,
        stage.output(stage.started)
    );
    // 先在旁邊放好再改名蓋過去：換掉的是整個檔，還在跑的工人用的是舊檔。
    let new = stage.bin.with_extension("new");
    worker_common::exec_file::copy(&candidate, &new);
    std::fs::rename(&new, &stage.bin).unwrap();
    let since = cmd_job::now();
    stage.start_run();
    let n = stage.started;
    let began = Instant::now();
    while !stage.output(n).contains("接回工人") && began.elapsed() < ADOPT_LIMIT {
        std::thread::sleep(Duration::from_millis(50));
    }
    let missed = (!stage.output(n).contains("接回工人")).then(|| not_adopted(stage, nth, n, since));
    if nth == 1 {
        // 帶改版的新版開過資料檔就升級了：測試行程換成同一份清單再重開讀的一方，不然讀不了。
        set_steps(next_steps::steps_for(None).expect("下一版的改版檔清單"));
        stage.reader = Reader::open(&stage.db).unwrap();
    }
    missed
}

/// 換新版沒接回時的經過：新那支起了多久、還活著沒、它印的全部，以及從起它那一刻起、這支測試的工人在系統紀錄裡的每一行。
/// 分得出是「起來後卡住、一輪都沒巡」（控制程式停擺，要查）還是「第一輪跑太久」（只是晚幾秒）。
fn not_adopted(stage: &mut Stage, nth: usize, n: usize, since: Millis) -> String {
    let alive = match stage.current.as_mut().map(|r| r.0.try_wait()) {
        Some(Ok(None)) => "還活著".to_string(),
        Some(Ok(Some(status))) => format!("已經結束（{status}）"),
        Some(Err(e)) => format!("問不到（{e}）"),
        None => "不在測試手上".to_string(),
    };
    // 系統紀錄只取這支測試的工人（名字開頭相同）；從起新版前 1 秒算，最多留最後 200 行。
    let journal = Command::new("journalctl")
        .args(["--user", "--no-pager", "-o", "short-precise", "--since"])
        .arg(format!("@{}", since / 1000 - 1))
        .arg(format!("--user-unit={}*", stage.names.all_prefix()))
        .env("LC_ALL", "C")
        .stdin(Stdio::null())
        .output()
        .map_or_else(
            |e| format!("叫不起 journalctl：{e}"),
            |o| {
                let text = String::from_utf8_lossy(&o.stdout);
                let lines: Vec<&str> = text.lines().collect();
                let tail = lines[lines.len().saturating_sub(200)..].join("\n");
                format!(
                    "（{} 行，印最後 {} 行；journalctl {}{}）\n{tail}",
                    lines.len(),
                    lines.len().min(200),
                    o.status,
                    String::from_utf8_lossy(&o.stderr).trim()
                )
            },
        );
    format!(
        "第 {} 次換新版（第 {n} 支 foreman run）：起了 {:?} 還沒印「接回工人」，{alive}；系統名單上這支測試的工人 {} 個\n\
         它印的全部：\n{}\n系統紀錄：{journal}",
        nth + 1,
        stage.up_since.elapsed(),
        stage.alive().len(),
        stage.output(n)
    )
}

/// 試跑沒過的新版：`selfcheck` 回 1、資料檔版本沒變、舊的控制程式還活著（不換）。
fn bad_check(stage: &mut Stage) {
    while stage.current.is_none() {
        stage.nap(SLICE);
    }
    let before = file_version(&stage.db);
    let out = selfcheck(&next_bin(), &stage.db, Some("broken"));
    assert_eq!(
        out.status.code(),
        Some(1),
        "改版檔寫壞的新版試跑該回 1：\n{}{}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
    assert_eq!(
        file_version(&stage.db),
        before,
        "試跑沒過卻動了資料檔的版本"
    );
    let running = stage.current.as_mut().unwrap();
    assert!(
        running.0.try_wait().unwrap().is_none(),
        "試跑沒過之後舊的控制程式不在了"
    );
}

/// 讀一件工作；讀不出來讓測試失敗。
fn row(stage: &Stage, job: JobId) -> JobRow {
    match stage.reader.job(job).unwrap() {
        Some(Read::Ok(r)) => r.row,
        other => panic!("工作 {job} 讀不出來：{other:?}"),
    }
}

/// 中途暫停：等這件的第一個 AI 格在跑、控制程式活著，從指令通道送「移到暫停」。
/// 開門時剛好拿到寫入權（控制程式剛停）就當場放掉、不送；沒等到回覆就看去處，已經是暫停就算送成了。
/// 已經暫停的再送一次會被擋，所以每次送之前先看去處。
fn pause(stage: &mut Stage, job: JobId) -> PausedAt {
    let began = Instant::now();
    loop {
        assert!(
            began.elapsed() < PAUSE_LIMIT,
            "{PAUSE_LIMIT:?} 都暫停不了工作 {job}：{}",
            stage.status_line(job)
        );
        while stage.current.is_none() {
            stage.nap(SLICE);
        }
        let r = row(stage, job);
        if r.place == Place::Paused {
            return PausedAt {
                version: r.version,
                runs: stage.reader.runs(job).unwrap().len(),
            };
        }
        // 第一個 AI 格做很久，還沒送就停了是別處壞了（例如重開後一直認不回工人、連續不見 4 次），當場說清楚。
        assert!(
            !matches!(
                r.job.status,
                Status::WaitingYou { .. } | Status::Done | Status::Cancelled
            ),
            "要暫停的工作 {job} 還沒送就停了：{:?}",
            r.job.status
        );
        if !matches!(r.job.status, Status::Running { step: 1, .. }) {
            stage.nap(SLICE);
            continue;
        }
        let door = match Door::open(&stage.db, cmd_job::clock()) {
            Ok(Door::Own(w)) => {
                drop(w);
                stage.nap(SLICE);
                continue;
            }
            Ok(door) => door,
            Err(e) => panic!("開不了指令通道：{e}"),
        };
        let act = MoveAct {
            job,
            mv: Move::To(Shelf::Paused),
            actor: Actor::Cli { seen: r.version },
            grasp: None,
        };
        match door.move_job(act) {
            Ok(applied) => {
                return PausedAt {
                    version: applied.version,
                    runs: stage.reader.runs(job).unwrap().len(),
                };
            }
            // 回覆沒收到：下一圈先看去處。拿不到寫入權也沒連上（控制程式剛被砍）、版本號舊了：下一圈重送。
            Err(
                StoreError::NoReply { .. } | StoreError::Locked { .. } | StoreError::Stale { .. },
            ) => stage.nap(SLICE),
            Err(e) => panic!("暫停工作 {job} 被擋：{e}"),
        }
    }
}

/// 對這件的同一格連砍 4 次：每次等它新起的工人（執行編號比上次砍的大）出現就砍。
fn chain(stage: &mut Stage, tally: &mut Tally, job: JobId) {
    let mut last = 0;
    for _ in 0..=MAX_LOST {
        let began = Instant::now();
        loop {
            assert!(
                began.elapsed() < PICK_LIMIT,
                "{PICK_LIMIT:?} 都等不到連砍目標 {job} 的新工人：{}",
                stage.status_line(job)
            );
            let found = candidates(stage)
                .into_iter()
                .find(|(j, run, _)| *j == job && *run > last);
            if let Some(pick) = found
                && kill_unit(stage, tally, &pick)
            {
                last = pick.1;
                break;
            }
            stage.nap(SLICE);
        }
    }
}

/// 結束時把每件分類（設計見檔頭）。`paused` 是中途暫停送成那一刻的數字，`opened` 是沒按開始的開的時候的版本號。
fn classify(
    stage: &Stage,
    kinds: &BTreeMap<JobId, Kind>,
    paused: &BTreeMap<JobId, PausedAt>,
    opened: &BTreeMap<JobId, i64>,
) -> BTreeMap<JobId, (Kind, End)> {
    let mut rows = BTreeMap::new();
    for read in stage.reader.jobs().unwrap() {
        match read {
            Read::Ok(r) => {
                rows.insert(r.row.id, r.row);
            }
            Read::Unreadable(u) => panic!("有工作讀不出來：{u:?}"),
        }
    }
    let mut ends: BTreeMap<JobId, (Kind, End)> = BTreeMap::new();
    for (id, r) in &rows {
        let kind = match (kinds.get(id), r.parent) {
            (Some(k), _) => *k,
            (None, Some(_)) => Kind::Child,
            (None, None) => panic!("工作 {id} 不是這支測試開的"),
        };
        let runs = stage.reader.runs(*id).unwrap().len();
        // 沒按開始、暫停的先分：它們被跑到做完也是壞了，不能被「做完」那一臂吃掉。
        let end = match (&r.job.status, kind) {
            (
                Status::WaitingYou {
                    step: 3,
                    why: Why::Gate,
                    ..
                },
                Kind::Gate,
            ) => End::Gate,
            (_, Kind::Undecided) => {
                if r.place == Place::Undecided && Some(&r.version) == opened.get(id) && runs == 0 {
                    End::Still
                } else {
                    End::Stuck(format!(
                        "沒按開始卻動了：去處 {:?}、版本號 {}（開的時候 {:?}）、執行 {runs} 次",
                        r.place,
                        r.version,
                        opened.get(id)
                    ))
                }
            }
            (_, Kind::Paused) => match paused.get(id) {
                Some(p) if r.place == Place::Paused && r.version == p.version && runs == p.runs => {
                    End::Still
                }
                p => End::Stuck(format!(
                    "暫停後動了：去處 {:?}、版本號 {}、執行 {runs} 次（暫停那一刻 {p:?}）",
                    r.place, r.version
                )),
            },
            (Status::Done, _) => End::Done,
            (
                Status::WaitingYou {
                    why: Why::Broken { .. },
                    ..
                },
                _,
            ) if r.job.lost.values().any(|n| *n > MAX_LOST) => End::Lost,
            (other, _) => End::Stuck(format!("{other:?}")),
        };
        ends.insert(*id, (kind, end));
    }
    // 被拖住的：等的那件、或自己的子工作是被砍造成的停下（或也被拖住）。一直傳到不再多為止。
    loop {
        let blocked: BTreeSet<JobId> = ends
            .iter()
            .filter(|(_, (_, e))| matches!(e, End::Lost | End::Dragged))
            .map(|(j, _)| *j)
            .collect();
        let mut more = false;
        for (id, r) in &rows {
            let (_, end) = ends.get_mut(id).unwrap();
            if !matches!(end, End::Stuck(_)) {
                continue;
            }
            let waits_on = r.waits.iter().any(|w| blocked.contains(w));
            let child_stuck = matches!(r.job.status, Status::WaitingChildren { .. })
                && rows
                    .values()
                    .any(|c| c.parent.map(|(p, _)| p) == Some(*id) && blocked.contains(&c.id));
            if waits_on || child_stuck {
                *end = End::Dragged;
                more = true;
            }
        }
        if !more {
            return ends;
        }
    }
}

/// 一支測試整串跑完：開工作、照動作串砍與換新版、等到每件結束，先印結果表再斷言。
fn drive(scale: &Scale) {
    let _one_at_a_time = STEPS_LOCK
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    set_steps(MIGRATIONS);
    let seed = seed();
    println!(
        "換新版加上亂砍・{}（亂數種子 {seed}；FOREMAN_SWAP_KILL_SEED={seed} 重放）",
        scale.name
    );
    let began = Instant::now();
    let mut stage = Stage::new(if scale.chains == 0 {
        "swap-small"
    } else {
        "swap-thousand"
    });
    stage.no_asking();
    // 控制程式從資料夾裡換得掉的那一份起；一開始是正式版的複本。
    std::fs::create_dir_all(stage.dir.join("bin")).unwrap();
    stage.bin = stage.dir.join("bin/foreman");
    worker_common::exec_file::copy(&release_bin(), &stage.bin);
    let slow_mark = slow_disk(&mut stage);
    write_child_table(&stage);
    let mut rng = Rng(seed.max(1));
    // 挑哪個工人另一串亂數：名單長短每次不同，不讓它打亂工作長度、順序與間隔。
    let mut pick_rng = Rng((seed ^ 0x9e37_79b9_7f4a_7c15).max(1));
    let jobs = open_all(&stage, scale, &mut rng);
    let kinds: BTreeMap<JobId, Kind> = jobs.iter().copied().collect();
    let opened: BTreeMap<JobId, i64> = jobs
        .iter()
        .filter(|(_, k)| *k == Kind::Undecided)
        .map(|(j, _)| (*j, row(&stage, *j).version))
        .collect();
    // 子工作編號接在後面：同時兩個工人的檢查連它們一起看。
    let total = jobs.len() + 2 * scale.big;
    let ids: Vec<JobId> = (1..=i64::try_from(total).unwrap()).collect();
    let chains: BTreeSet<JobId> = jobs
        .iter()
        .filter(|(_, k)| *k == Kind::Chain)
        .map(|(j, _)| *j)
        .collect();
    let acts = plan(scale, &jobs, &mut rng);
    let mut tally = Tally::default();
    let mut paused: BTreeMap<JobId, PausedAt> = BTreeMap::new();
    let mut adopted = Vec::new();
    stage.start_run();
    for act in acts {
        check_doubled(&stage, &ids, &mut tally);
        // 隨機砍工人避開連砍目標與已經砍過 `RANDOM_KILL_CAP` 次的工作：被砍造成的停下只該出現在連砍目標上。
        let mut times: BTreeMap<JobId, u32> = BTreeMap::new();
        for (j, _) in &tally.touched {
            *times.entry(*j).or_default() += 1;
        }
        let allow = |j: JobId| {
            !chains.contains(&j) && times.get(&j).copied().unwrap_or(0) < RANDOM_KILL_CAP
        };
        match act {
            Act::Run => {
                let wait = Duration::from_millis(rng_between(&mut rng, scale.gap_ms));
                let down = Duration::from_millis(rng_between(&mut rng, scale.down_ms));
                kill_run(&mut stage, &mut tally, wait, down);
            }
            Act::Worker => kill_worker_where(&mut stage, &ids, &mut tally, &mut pick_rng, allow),
            Act::RunThenWorker => {
                let wait = Duration::from_millis(rng_between(&mut rng, scale.gap_ms));
                let down = Duration::from_millis(rng_between(&mut rng, scale.down_ms));
                kill_run_then_worker_where(
                    &mut stage,
                    &ids,
                    &mut tally,
                    &mut pick_rng,
                    (wait, down),
                    allow,
                );
            }
            Act::Chain(job) => chain(&mut stage, &mut tally, job),
            Act::Pause(job) => {
                let at = pause(&mut stage, job);
                paused.insert(job, at);
            }
            Act::Swap(nth) => adopted.push(swap(&mut stage, nth)),
            Act::BadCheck => bad_check(&mut stage),
        }
        let gap = Duration::from_millis(rng_between(&mut rng, scale.gap_ms));
        stage.nap(gap);
    }
    let acted = began.elapsed();
    // 最後一次不砍：控制程式還停著就等它重起，之後一直跑到每件都結束。
    while stage.current.is_none() {
        stage.nap(SLICE);
    }
    let ending = Instant::now();
    let mut ends = classify(&stage, &kinds, &paused, &opened);
    while ends.values().any(|(_, e)| matches!(e, End::Stuck(_)))
        && ending.elapsed() < scale.end_limit
    {
        let gone = stage.current.as_mut().unwrap().0.try_wait().unwrap();
        assert!(
            gone.is_none(),
            "最後一支 foreman run 自己結束了（{gone:?}）：\n{}",
            stage.output(stage.started)
        );
        check_doubled(&stage, &ids, &mut tally);
        stage.nap(Duration::from_secs(1));
        ends = classify(&stage, &kinds, &paused, &opened);
    }
    // 被砍的工人系統 1 秒內收完；最慢是正在收的要等系統的寬限，多 5 秒給系統與巡查的延遲。
    let draining = Instant::now();
    while !stage.alive().is_empty() && draining.elapsed() < STOP_GRACE + Duration::from_secs(5) {
        stage.nap(Duration::from_millis(200));
    }
    let left = stage.alive();
    let open_effects = stage.reader.open_effects().unwrap();
    let last = stage.started;
    let status = stage.stop_run();

    // 先印表，失敗時看得到數字。
    let mut mismatched = Vec::new();
    let mut longest: Vec<u64> = Vec::new();
    // 一輪最長到 1 秒以上、輸出裡卻沒有「慢：」那行的（第幾支, 最長）。
    let mut slow_unprinted: Vec<(usize, u64)> = Vec::new();
    // 每行「慢：」的（第幾支, 毫秒）。
    let mut slow: Vec<(usize, u64)> = Vec::new();
    for n in 1..=last {
        let out = stage.output(n);
        if out.contains("對不上收掉") {
            mismatched.push(format!("第 {n} 支：\n{out}"));
        }
        let mine: Vec<u64> = out.lines().filter_map(longest_ms).collect();
        let printed: Vec<u64> = out.lines().filter_map(slow_ms).collect();
        if printed.is_empty()
            && let Some(m) = mine.iter().copied().find(|m| *m >= 1_000)
        {
            slow_unprinted.push((n, m));
        }
        slow.extend(printed.into_iter().map(|ms| (n, ms)));
        longest.extend(mine);
    }
    let max_tick: Option<u64> = std::env::var("FOREMAN_SWAP_KILL_MAX_TICK_MS")
        .ok()
        .map(|v| {
            v.parse()
                .expect("FOREMAN_SWAP_KILL_MAX_TICK_MS 要是整數（毫秒）")
        });
    let records = read_record(&stage.record).unwrap();
    let clashes: Vec<_> = records
        .iter()
        .filter(|e| e.event == RecordEvent::Clash)
        .collect();
    let mut starts: BTreeMap<(JobId, u64), usize> = BTreeMap::new();
    for e in records.iter().filter(|e| e.event == RecordEvent::Start) {
        *starts.entry((e.job, e.run)).or_default() += 1;
    }
    let started_twice: Vec<_> = starts.iter().filter(|(_, n)| **n > 1).collect();
    let keys = AppendLog::new(stage.ledger()).keys().unwrap();
    let mut key_count: BTreeMap<&str, usize> = BTreeMap::new();
    let mut job_keys: BTreeMap<JobId, usize> = BTreeMap::new();
    for k in &keys {
        *key_count.entry(k.as_str()).or_default() += 1;
        let job: JobId = k.split(':').next().unwrap().parse().unwrap();
        *job_keys.entry(job).or_default() += 1;
    }
    let doubled_keys: Vec<_> = key_count.iter().filter(|(_, n)| **n > 1).collect();
    let touched_jobs: BTreeSet<JobId> = tally.touched.iter().map(|(j, _)| *j).collect();
    let (mut untouched_lost, mut redone, mut wrong_keys) = (Vec::new(), Vec::new(), Vec::new());
    for (job, (kind, end)) in &ends {
        let runs = stage.reader.runs(*job).unwrap();
        for run in &runs {
            if run.result.as_deref() == Some("lost") && !tally.touched.contains(&(*job, run.run)) {
                untouched_lost.push(format!("工作 {job} 執行 {}", run.run));
            }
        }
        if !touched_jobs.contains(job) {
            for step in kind.ai_steps() {
                let n = runs.iter().filter(|r| r.step == *step).count();
                if n > 1 {
                    redone.push(format!("工作 {job}（{kind:?}）第 {step} 格執行了 {n} 次"));
                }
            }
        }
        let have = job_keys.get(job).copied().unwrap_or(0);
        let want = match end {
            End::Done => Some(kind.keys_when_done()),
            End::Gate => Some(2),
            End::Still if *kind == Kind::Undecided => Some(0),
            _ => None,
        };
        if want.is_some_and(|w| w != have) {
            wrong_keys.push(format!(
                "工作 {job}（{kind:?}，{end:?}）流水帳 {have} 把、該是 {want:?}"
            ));
        }
    }
    let count = |k: Kind| jobs.iter().filter(|(_, kind)| *kind == k).count();
    let children = ends.values().filter(|(k, _)| *k == Kind::Child).count();
    let should_finish: Vec<&(Kind, End)> = ends
        .values()
        .filter(|(k, _)| {
            matches!(
                k,
                Kind::Mix | Kind::After | Kind::Big | Kind::Child | Kind::Chain
            )
        })
        .collect();
    let done = should_finish
        .iter()
        .filter(|(_, e)| *e == End::Done)
        .count();
    // 被砍造成的停下與被拖住的數全部工作（關卡、暫停那幾種被砍停下也算進來），分母才只算該做完的。
    let of = |want: &End| ends.values().filter(|(_, e)| e == want).count();
    let (lost, dragged) = (of(&End::Lost), of(&End::Dragged));
    let stuck: Vec<String> = ends
        .iter()
        .filter_map(|(j, (k, e))| match e {
            End::Stuck(why) => Some(format!("工作 {j}（{k:?}）：{why}")),
            _ => None,
        })
        .collect();
    let gates = ends.values().filter(|(_, e)| *e == End::Gate).count();
    let still_undecided = ends
        .values()
        .filter(|(k, e)| *k == Kind::Undecided && *e == End::Still)
        .count();
    let still_paused = ends
        .values()
        .filter(|(k, e)| *k == Kind::Paused && *e == End::Still)
        .count();
    let chains_lost = chains
        .iter()
        .filter(|j| matches!(ends.get(j), Some((_, End::Lost))))
        .count();
    let chain_kills = u32::try_from(chains.len()).unwrap() * (MAX_LOST + 1);
    let kills = tally.run_kills + tally.worker_kills;
    let mut lines = vec![
        format!(
            "  開了 {} 件（另開出子工作 {children} 件）：一般 {}、等別件做完才開始 {}、會開子工作 {}、表裡有關卡 {}、沒按開始 {}、中途暫停 {}",
            jobs.len(),
            count(Kind::Mix) + count(Kind::Chain),
            count(Kind::After),
            count(Kind::Big),
            count(Kind::Gate),
            count(Kind::Undecided),
            count(Kind::Paused)
        ),
        format!(
            "  砍控制程式 {} 次、砍工人 {} 次（其中 {chain_kills} 次是故意對 {} 件的同一格連砍 {} 次；控制程式停著時砍到 {} 次），合計 {kills} 次",
            tally.run_kills,
            tally.worker_kills,
            chains.len(),
            MAX_LOST + 1,
            tally.worker_kills_while_down
        ),
        format!(
            "  換新版 {} 次（1 次帶資料檔改版），重開後印「接回工人」{} 次、「對不上收掉」{} 次；另有 1 個試跑沒過的新版，沒換上去",
            adopted.len(),
            adopted.iter().filter(|a| a.is_none()).count(),
            mismatched.len()
        ),
        format!(
            "  該做完的 {}：做完 {done}、被砍造成的停下 {lost}（被它們拖住 {dragged}；上限 1%）、卡在中間 {}",
            should_finish.len(),
            stuck.len()
        ),
        format!("  表裡安排的停下：{gates} 件停在關卡等你"),
        format!("  沒按開始 {still_undecided} 件、暫停 {still_paused} 件：從頭到尾沒有自己動"),
        format!(
            "  同一件對外的事做兩次 {}；同時兩個 AI {}；同時兩個工人 {}；沒被砍卻重做的格子 {}；沒被砍卻被當成不見的執行 {}",
            doubled_keys.len(),
            clashes.len() + started_twice.len(),
            tally.doubled.len(),
            redone.len(),
            untouched_lost.len()
        ),
        format!(
            "  巡一輪最長 {} 毫秒（取自客氣停下的 {} 支控制程式）；超過 1 秒的 {} 輪（{last} 支都算）；動作串 {} 秒、共 {} 秒；起了 {last} 支 foreman run",
            longest.iter().max().copied().unwrap_or(0),
            longest.len(),
            slow.len(),
            acted.as_secs(),
            began.elapsed().as_secs()
        ),
        format!(
            "  寫入日誌還沒搬回主檔的 {} 頁（超過 1,000 頁代表搬日誌那條搬不動）",
            unmoved_pages(&stage.db)
        ),
    ];
    if !stuck.is_empty() {
        lines.push(format!("  卡在中間的：\n{}", stuck.join("\n")));
    }
    if !slow.is_empty() {
        let each: Vec<String> = slow
            .iter()
            .map(|(n, ms)| format!("第 {n} 支 {ms} 毫秒"))
            .collect();
        lines.push(format!("  超過 1 秒的輪：{}", each.join("、")));
    }
    for line in &lines {
        println!("{line}");
    }

    assert_eq!(status.code(), Some(0), "最後一支收到 SIGTERM 沒有正常結束");
    assert!(stuck.is_empty(), "有卡在中間的工作：\n{}", stuck.join("\n"));
    assert_eq!(gates, scale.gate, "表裡有關卡的沒有全部停在關卡");
    assert_eq!(still_undecided, scale.undecided, "沒按開始的有自己動了");
    assert_eq!(still_paused, scale.paused, "暫停的有自己動了");
    assert!(
        (lost + dragged) * 100 <= should_finish.len(),
        "被砍造成的停下（含被拖住的）{} 件，超過該做完的 {} 件的 1%",
        lost + dragged,
        should_finish.len()
    );
    assert_eq!(
        chains_lost,
        chains.len(),
        "連砍 {} 次的目標沒有全部停下等你",
        MAX_LOST + 1
    );
    assert_eq!(
        lost + dragged,
        chains.len(),
        "被砍造成的停下只該是連砍目標（隨機砍避開了砍過 3 次的工作）"
    );
    assert!(
        doubled_keys.is_empty(),
        "同一件對外的事做了兩次：{doubled_keys:?}"
    );
    assert!(
        wrong_keys.is_empty(),
        "流水帳件數不對：\n{}",
        wrong_keys.join("\n")
    );
    assert!(clashes.is_empty(), "同一件工作同時跑了兩個 AI：{clashes:?}");
    assert!(
        started_twice.is_empty(),
        "同一次執行啟動了兩次以上假 AI：{started_twice:?}"
    );
    assert!(
        tally.doubled.is_empty(),
        "同一件工作同時有兩個工人：\n{}",
        tally.doubled.join("\n")
    );
    assert!(
        untouched_lost.is_empty(),
        "沒被砍的執行被當成工人不見了：{untouched_lost:?}"
    );
    assert!(
        redone.is_empty(),
        "工人沒被砍卻重做了：\n{}",
        redone.join("\n")
    );
    assert_eq!(tally.run_kills, scale.run_kills);
    assert_eq!(tally.worker_kills, scale.worker_kills + chain_kills);
    assert!(
        tally.worker_kills_while_down >= u32::try_from(scale.down_pairs).unwrap(),
        "控制程式停著時只砍到 {} 個工人（至少要 {}）",
        tally.worker_kills_while_down,
        scale.down_pairs
    );
    assert_eq!(adopted.len(), SWAPS);
    let missed: Vec<&String> = adopted.iter().flatten().collect();
    assert!(
        missed.is_empty(),
        "有換新版沒接回工人：\n{}",
        missed
            .iter()
            .map(|m| m.as_str())
            .collect::<Vec<_>>()
            .join("\n\n")
    );
    assert!(
        mismatched.is_empty(),
        "重開後把自己的工人認成對不上：\n{}",
        mismatched.join("\n")
    );
    assert_eq!(
        file_version(&stage.db),
        next_steps::next_version(),
        "帶改版的那次換新版沒把資料檔升上去"
    );
    assert!(left.is_empty(), "結束時還有這支測試的工人活著：{left:?}");
    assert!(
        open_effects.is_empty(),
        "結束時還有沒標做完的要做的事：{open_effects:?}"
    );
    assert!(
        slow_unprinted.is_empty(),
        "一輪最長到 1 秒以上、卻沒印「慢：」那行的（第幾支, 最長毫秒）：{slow_unprinted:?}"
    );
    if let Some(max) = max_tick {
        let over: Vec<u64> = longest.iter().copied().filter(|m| *m >= max).collect();
        assert!(
            over.is_empty(),
            "客氣停下的控制程式一輪最長 {over:?} 毫秒，不小於 {max}"
        );
        let over: Vec<&(usize, u64)> = slow.iter().filter(|(_, ms)| *ms >= max).collect();
        assert!(
            over.is_empty(),
            "「慢：」那行（第幾支, 毫秒）{over:?} 不小於 {max}"
        );
    }
    if let Some(mark) = slow_mark {
        assert!(
            mark.exists(),
            "設了 FOREMAN_SWAP_KILL_SLOW_DISK，卻沒看到拖慢的小程式留下的記號：控制程式沒被拖慢，量到的不算數"
        );
    }
}

/// 設了 `FOREMAN_SWAP_KILL_SLOW_DISK=<最少>-<最多>` 就編好拖慢等磁碟的小程式、讓之後起的 `foreman run` 載入，
/// 回它第一次真的拖慢時會建的記號檔。沒設回 `None`。
fn slow_disk(stage: &mut Stage) -> Option<PathBuf> {
    let range = std::env::var("FOREMAN_SWAP_KILL_SLOW_DISK").ok()?;
    let (lo, hi) = range
        .split_once('-')
        .and_then(|(a, b)| Some((a.parse::<u32>().ok()?, b.parse::<u32>().ok()?)))
        .filter(|(a, b)| a <= b)
        .expect("FOREMAN_SWAP_KILL_SLOW_DISK 要寫成 <最少>-<最多>（毫秒），例如 100-300");
    let source = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/slow-disk/slowsync.c");
    let lib = stage.dir.join("slowsync.so");
    let out = Command::new("cc")
        .args(["-shared", "-fPIC", "-O2", "-o"])
        .arg(&lib)
        .arg(&source)
        .arg("-ldl")
        .output()
        .expect("找不到 cc，編不了拖慢等磁碟的小程式");
    assert!(
        out.status.success(),
        "編不了 {}：{}",
        source.display(),
        String::from_utf8_lossy(&out.stderr)
    );
    let mark = stage.dir.join("slowsync.mark");
    stage.run_env.extend([
        ("LD_PRELOAD".to_string(), lib.into_os_string()),
        ("SLOWSYNC_MIN".to_string(), lo.to_string().into()),
        ("SLOWSYNC_MAX".to_string(), hi.to_string().into()),
        (
            "SLOWSYNC_PERIOD".to_string(),
            SLOW_DISK_PERIOD.to_string().into(),
        ),
        (
            "SLOWSYNC_BURST".to_string(),
            SLOW_DISK_BURST.to_string().into(),
        ),
        ("SLOWSYNC_MARK".to_string(), mark.clone().into_os_string()),
    ]);
    println!(
        "  磁碟慢：每 {SLOW_DISK_PERIOD} 秒裡有 {SLOW_DISK_BURST} 秒，控制程式每次等磁碟多等 {lo}～{hi} 毫秒"
    );
    Some(mark)
}

/// 寫入日誌裡還沒搬回主檔的頁數（讀不到回 -1）。
fn unmoved_pages(db: &Path) -> i64 {
    Connection::open(db)
        .and_then(|c| {
            c.query_row("PRAGMA wal_checkpoint(NOOP)", [], |r| {
                Ok(r.get::<_, i64>(1)? - r.get::<_, i64>(2)?)
            })
        })
        .unwrap_or(-1)
}

/// 總結行「…一輪最長 N 毫秒…」裡的 N。
fn longest_ms(line: &str) -> Option<u64> {
    let rest = line.split("一輪最長 ").nth(1)?;
    rest.split(' ').next()?.parse().ok()
}

/// 「慢：第 N 輪花了 X 毫秒：…」裡的 X。
fn slow_ms(line: &str) -> Option<u64> {
    let rest = line.strip_prefix("慢：")?.split("花了 ").nth(1)?;
    rest.split(' ').next()?.parse().ok()
}

#[test]
fn swap_and_kill_small() {
    drive(&SMALL);
}

#[test]
#[ignore = "千件版要幾分鐘，GitHub 上不跑；手動跑法見檔頭"]
fn swap_and_kill_thousand() {
    drive(&THOUSAND);
}

/// 模擬系統服務變慢的兩份小腳本內容一樣、都能執行（改一份忘了另一份時紅）。
#[test]
fn slow_systemd_copies_match() {
    use std::os::unix::fs::PermissionsExt;
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/slow-systemd");
    let read = |name: &str| std::fs::read(dir.join(name)).unwrap();
    assert_eq!(read("systemctl"), read("systemd-run"), "兩份腳本內容不一樣");
    for name in ["systemctl", "systemd-run"] {
        let mode = std::fs::metadata(dir.join(name))
            .unwrap()
            .permissions()
            .mode();
        assert_eq!(mode & 0o111, 0o111, "{name} 不能執行");
    }
}
