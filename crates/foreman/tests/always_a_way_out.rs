//! 每一種停下都走得出去：`tables/*.toml` 每一份表的每一格，用它碰得到的每一種停法停下，再真的按畫面上的按鈕，
//! 找得到一條路離開那一格、做完或放棄才算過。走不出去的一次列完，寫出是哪張表、哪一格、怎麼停的、按了哪幾顆。
//!
//! 怎麼做：停下的狀態由 `decide` 從開工作一路算到那一格，再放進暫存資料檔裡新開的一件工作；按鈕走 `press::once`
//! （網頁送出後的同一支），真的寫進去。AI 與 GitHub 不真的跑，PR、計畫、示意圖這些附帶的東西直接塞。
//!
//! 刻意這樣，改之前先讀：
//! - 「走得出去」＝連按最多 `PRESSES` 顆之內換到別格、往下走、做完或放棄。〔重試〕後同一格又用同樣的方式停下不算，
//!   只移到「暫停」也不算。換到別格之後會不會又停下，由那一格自己的那幾種查。
//! - 要查哪些由表算出來。停下的原因、狀態、關卡種類、格子種類多一種時，`stops_by`、`stops_in`、`ask_word`、`stops_of`
//!   編不過；`ask` 多一個字、有一種停法沒有任何一格停到時，`every_kind_of_stop_is_covered` 會紅。
//! - 只有一關不找出路：改版的「先看 AI 怎麼判」。它的按鈕在首頁另一張改版報告上，由 `web_upgrade.rs` 查。
//!
//! 保護不到：
//! - 有些按鈕看「沒做完」的原因開頭那幾個字決定給不給，現在三種（`NOT_PRESSED`、`NOT_MERGED`、`MERGE_UNSEEN`）都查。
//!   在程式別處再多認一種開頭時，這支不會自己發現：要在 `Stop` 加一種，寫進 `stops_of` 與 `stopped`。
//! - 只查有沒有路，不查這種卡該有哪幾顆（`web_press_table.rs`），也不查網頁有沒有畫出來（`scripts/web-check.mjs`）。
//! - 合併之前大多有〔放棄〕，按一顆就算走得出去：只剩放棄這一條路好不好，這裡不管。
//! - 沒查的情況：〔對話〕裡有話還沒人照做、〔做到好〕開著、收在「以後」、存的狀態或步驟表讀不出來。
#![allow(clippy::unwrap_used, clippy::expect_used)]

mod store_common;
mod web_store;

use foreman::engine::Report as Round;
use foreman::engine::program::github::{MERGE, MERGED, NOT_PRESSED};
use foreman::engine::program::workspace::CLEANUP;
use foreman::store::{
    By, JobId, Move, NewJob, Read, SettleAct, SettleHow, Shelf, UPGRADE_LOOK, Words,
};
use foreman::web::data;
use foreman::web::press::{self, held, table as buttons};
use foreman_core::actions;
use foreman_core::criteria::{Check, Judged, Report, Verdict};
use foreman_core::decide::{
    ChildSpec, Event, Job, MAX_LOST, MERGE_UNSEEN, MergeDoubt, NOT_MERGED, Status, Why, decide,
    merge_doubt, new_job,
};
use foreman_core::needs_you::{GateAsk, GateKind, ask_at, gate_ask};
use foreman_core::place::Place;
use foreman_core::snapshot::{Snapshot, freeze};
use foreman_core::table::{
    ASKS, Body, CI_FILES, CONCLUSION, Cond, FactSource, FactType, FileError, Op, Table,
    Value as Fact, WRAP_UP,
};
use serde_json::{Value, json};
use std::cell::RefCell;
use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use store_common::{NOW, readable, snapshot_of};
use web_store::World;

/// 連按最多幾顆：收在「暫停」的要先拉回本週、按開始，才看得到那張卡；
/// 缺資料的關卡補完資料，還要再按一顆過那一關。
const PRESSES: usize = 4;
/// `prs.state` 的五個字（`migrations/015_stage_four.sql` 的 CHECK；寫錯字存不進去）。
const PR_STATES: [&str; 5] = ["checking", "mergeable", "merged", "draft", "closed"];
/// 剩下的事不是按鈕收的（首頁「收尾」那區），用這個名字記。
const SETTLE: &str = "收尾那區";

/// 列舉與 `ALL` 由同一份清單產生：加一種就一定會被比對到。
macro_rules! stops {
    ($($name:ident => $say:literal,)+) => {
        #[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
        enum Stop { $($name,)+ }
        impl Stop {
            const ALL: &[Stop] = &[$(Stop::$name,)+];
            fn say(self) -> &'static str {
                match self { $(Stop::$name => $say,)+ }
            }
        }
    };
}

stops! {
    Failed => "不過，而且沒得退了",
    CantTell => "逐條判完成條件時有看不出來的",
    Broken => "沒做完（逾時或出錯）",
    Lost => "工人一直不見",
    Conflict => "跟主分支衝突，退回次數用完",
    NotPressed => "沒有你按〔合併〕的紀錄",
    NotMerged => "GitHub 上其實還沒合併",
    MergeUnseen => "問不到 GitHub 合併了沒",
    Asked => "AI 問你一題",
    Gate => "停在關卡等你",
    WrapUp => "停在收尾",
    MissingFact => "缺一項資料",
    ChildCancelled => "有子工作被取消",
    AfterCancelled => "開始前要等的工作被取消",
    Halted => "做到一半被移出本週",
}

/// 停下的原因可能是哪幾種停法。`Why` 多一種時這裡編不過：想清楚它怎麼造，加進 `Stop`。
fn stops_by(why: &Why) -> &'static [Stop] {
    match why {
        Why::Gate => &[Stop::Gate],
        Why::WrapUp => &[Stop::WrapUp],
        Why::Failed { .. } => &[Stop::Failed, Stop::CantTell],
        Why::Broken { .. } => &[
            Stop::Broken,
            Stop::Lost,
            Stop::Conflict,
            Stop::NotPressed,
            Stop::NotMerged,
            Stop::MergeUnseen,
        ],
        Why::MissingFact { .. } => &[Stop::MissingFact],
        Why::ChildCancelled { .. } => &[Stop::ChildCancelled],
        Why::AfterCancelled { .. } => &[Stop::AfterCancelled],
    }
}

/// 這個狀態可能是哪幾種停法；空的是沒停下。`Status` 多一種時這裡編不過。
fn stops_in(status: &Status) -> &'static [Stop] {
    match status {
        Status::WaitingYou { why, .. } => stops_by(why),
        // 狀態照樣是在跑，另外有沒答的題才算停下。
        Status::Running { .. } => &[Stop::Asked],
        Status::Halted { .. } => &[Stop::Halted],
        Status::Pending
        | Status::Ready { .. }
        | Status::WaitingChildren { .. }
        | Status::Done
        | Status::Cancelled => &[],
    }
}

/// 清資料夾那格「其實沒合併」的兩種。`MergeDoubt` 多一種時這裡編不過。
fn doubted(doubt: MergeDoubt) -> Stop {
    match doubt {
        MergeDoubt::NotMerged => Stop::NotMerged,
        MergeDoubt::Unseen => Stop::MergeUnseen,
    }
}

/// 關卡種類在步驟表裡的字。`GateKind`、`GateAsk` 多一種時這裡編不過；沒標、不認得的是 `None`。
fn ask_word(ask: GateAsk) -> Option<&'static str> {
    Some(match ask {
        GateAsk::Unknown => return None,
        GateAsk::Start => "start",
        GateAsk::WrapUp => WRAP_UP,
        GateAsk::Kind(kind) => match kind {
            GateKind::ConfirmDirection => "confirm_direction",
            GateKind::ApprovePlan => "approve_plan",
            GateKind::Mockup => "mockup",
            GateKind::FirstTake => "first_take",
            GateKind::Merge => "merge",
            GateKind::ConfirmStart => "confirm_start",
            GateKind::OverSize => "over_size",
            GateKind::Outside => "outside",
            GateKind::CiFiles => CI_FILES,
            GateKind::Conclusion => CONCLUSION,
        },
    })
}

/// 第 `at` 格碰得到哪幾種停法。`Body` 多一種時這裡編不過。
fn stops_of(table: &Table, at: usize) -> Vec<Stop> {
    let step = &table.steps[at];
    let mut out = match &step.body {
        Body::Ai {
            checks_criteria, ..
        } => {
            let mut out = vec![
                Stop::Failed,
                Stop::Broken,
                Stop::Lost,
                Stop::Asked,
                Stop::Halted,
            ];
            // 也交剩事的那格判出沒達到照樣過。
            if *checks_criteria && !step.gives_leftovers() {
                out.push(Stop::CantTell);
            }
            out
        }
        Body::Program { action, .. } => {
            let mut out = vec![Stop::Failed, Stop::Broken, Stop::Lost, Stop::Halted];
            if actions::find(action).unwrap().conflicts {
                out.push(Stop::Conflict);
            }
            if action == MERGE {
                out.push(Stop::NotPressed);
            }
            if action == CLEANUP {
                out.extend([Stop::NotMerged, Stop::MergeUnseen]);
            }
            out
        }
        Body::Gate { ask, .. } if ask.as_deref() == Some(WRAP_UP) => vec![Stop::WrapUp],
        Body::Gate { .. } => vec![Stop::Gate],
        // 開著的子工作格不收「沒做完」、底下有放棄的也不停：它停在那裡等你核准，出路就是核准
        // （`engine_lead.rs` 查）。
        Body::Children { open: true, .. } => vec![],
        Body::Children { .. } => vec![Stop::Broken, Stop::ChildCancelled],
    };
    if !step.when.is_empty() {
        out.push(Stop::MissingFact);
    }
    if at == 0 {
        out.push(Stop::AfterCancelled);
    }
    out
}

/// 一份表與凍結好的內容。
struct Flow {
    table: Table,
    snapshot: Snapshot,
}

fn tables_dir() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tables")
}

/// `tables/` 底下每一份正式的表，照檔名排。
fn real() -> Vec<Flow> {
    let dir = tables_dir();
    let mut files: Vec<PathBuf> = std::fs::read_dir(&dir)
        .unwrap()
        .map(|f| f.unwrap().path())
        .filter(|p| p.extension().is_some_and(|e| e == "toml"))
        .collect();
    files.sort();
    assert!(!files.is_empty(), "tables/ 底下一份表都沒有");
    let read = |path: &str| std::fs::read_to_string(dir.join(path)).map_err(|_| FileError::Missing);
    files
        .iter()
        .map(|p| {
            let text = std::fs::read_to_string(p).unwrap();
            let (snapshot, frozen) =
                freeze(&text, &read).unwrap_or_else(|e| panic!("{} 凍結不了：{e:?}", p.display()));
            Flow {
                table: frozen.table,
                snapshot,
            }
        })
        .collect()
}

/// 正式的表現在沒有的幾種：開子工作的格子、等你按開始的關卡、沒標問什麼的關卡。正式的表有了也照留。
const SMALL: &str = r#"format = 4
name = "small"
title = "正式的表沒有的幾種"

[[step]]
id = "list"
kind = "ai"
prompt = "p/a.md"

[[step]]
id = "kids"
kind = "children"
from = "list"

[[step]]
id = "start"
kind = "gate"
title = "等你按開始"
ask = "start"

[[step]]
id = "unmarked"
kind = "gate"
title = "沒標問什麼"

[[step]]
id = "end"
kind = "ai"
prompt = "p/a.md"
"#;

/// 看結論那一關，也還沒有正式的表；`SMALL` 的格式太舊寫不了它，另放一份。
const SEE: &str = r#"format = 17
name = "see-conclusion"
title = "收掉前看結論"

[[step]]
id = "conclude"
kind = "ai"
prompt = "p/a.md"
gives = ["handoff"]

[[step]]
id = "see"
kind = "gate"
title = "看結論"
ask = "conclusion"
reject_to = "conclude"

[[step]]
id = "end"
kind = "ai"
prompt = "p/a.md"
"#;

fn flows() -> Vec<Flow> {
    let mut all = real();
    all.extend([SMALL, SEE].map(|text| {
        let snapshot = snapshot_of(text, "做一件事");
        let table =
            foreman_core::snapshot::thaw(&snapshot.fingerprint, snapshot.body.as_bytes()).unwrap();
        Flow {
            table: table.table,
            snapshot,
        }
    }));
    all
}

fn holds(c: &Cond, v: &Fact) -> bool {
    match (c.op, v, &c.value) {
        (Op::Eq, a, b) => a == b,
        (Op::Ne, a, b) => a != b,
        (Op::Gt, Fact::Int(a), Fact::Int(b)) => a > b,
        (Op::Ge, Fact::Int(a), Fact::Int(b)) => a >= b,
        (Op::Lt, Fact::Int(a), Fact::Int(b)) => a < b,
        (Op::Le, Fact::Int(a), Fact::Int(b)) => a <= b,
        (op, a, b) => panic!("條件比不了：{a:?} {op:?} {b:?}"),
    }
}

/// 走到第 `at` 格要的資料：那一格的條件都成立，其他格子用的盡量不成立（少停幾關）。
fn facts_for(table: &Table, at: usize) -> BTreeMap<String, Fact> {
    let step = &table.steps[at];
    let mut out = BTreeMap::new();
    for (name, fact) in &table.facts {
        let uses = |i: usize| table.steps[i].when.iter().filter(|c| c.fact == *name);
        let conds: Vec<&Cond> = (0..table.steps.len()).flat_map(uses).collect();
        // 這一格要用的字不能是空的（〔補資料〕不收空白）；這一格沒用到的給空的，`ci_files` 那關才不會停。
        let word = if uses(at).next().is_some() {
            "high"
        } else {
            ""
        };
        let mut tries = match fact.ty {
            FactType::Bool => vec![Fact::Bool(false), Fact::Bool(true)],
            FactType::Int => vec![Fact::Int(0)],
            FactType::String => vec![Fact::Str(word.to_string())],
        };
        for c in &conds {
            match &c.value {
                Fact::Int(n) => tries.extend([n - 1, *n, n + 1].map(Fact::Int)),
                Fact::Str(_) => tries.push(c.value.clone()),
                Fact::Bool(_) => {}
            }
        }
        let value = tries
            .into_iter()
            .filter(|v| uses(at).all(|c| holds(c, v)))
            .min_by_key(|v| conds.iter().filter(|c| holds(c, v)).count());
        let value = value.unwrap_or_else(|| {
            panic!(
                "{} 的 {}：找不到讓條件成立的 {name}",
                table.name, table.steps[at].id
            )
        });
        out.insert(name.clone(), value);
    }
    if gate_ask(ask_at(table, at)) == GateAsk::Kind(GateKind::CiFiles) {
        assert!(step.when.is_empty(), "{} 帶了條件", step.id);
        out.insert(CI_FILES.to_string(), Fact::Str("ab".to_string()));
    }
    out
}

/// 開一件還沒開始的工作，`facts` 裡只拿開工作時要給的。
fn opened(table: &Table, facts: &BTreeMap<String, Fact>) -> Job {
    let mut given = facts.clone();
    given.retain(|name, _| table.facts[name].source == FactSource::Given);
    new_job(table, given).unwrap()
}

fn sent(table: &Table, job: &Job, event: Event) -> Job {
    decide(table, job, &event)
        .unwrap_or_else(|e| panic!("{} 在 {:?} 不收 {event:?}：{e}", table.name, job.status))
        .job
}

/// 完成條件逐條判的結果；`last` 是最後一條。
fn judged(job: &Job, last: Verdict) -> Option<Judged> {
    let locked = job.criteria.locked.as_ref()?;
    let mut checks: Vec<Check> = locked
        .items
        .iter()
        .map(|_| Check {
            verdict: Verdict::Met,
            evidence: "照著操作一次，看到了".to_string(),
            by_checks: None,
        })
        .collect();
    checks.last_mut().unwrap().verdict = last;
    Some(Judged {
        version: locked.version,
        checks,
    })
}

/// 在跑的那一格交回「過」，該交的都交；逐條判的那格最後一條交 `last`。
fn passes(table: &Table, job: &Job, facts: &BTreeMap<String, Fact>, last: Verdict) -> Event {
    let Status::Running { step, run } = job.status else {
        panic!("{:?} 不是在跑", job.status);
    };
    let step = &table.steps[step];
    let mut event = (BTreeMap::new(), Report::default());
    match &step.body {
        Body::Program { sets, .. } => {
            let one = |name: &String| (name.clone(), facts[name].clone());
            event.0 = sets.iter().map(one).collect();
        }
        Body::Ai {
            gives_criteria,
            checks_criteria,
            ..
        } => {
            event.1 = Report {
                criteria: gives_criteria
                    .then(|| vec!["匯出的檔打得開".to_string(), "中文不會亂碼".to_string()]),
                judged: checks_criteria.then(|| judged(job, last)).flatten(),
            }
        }
        Body::Gate { .. } | Body::Children { .. } => panic!("{} 不會在跑", step.id),
    }
    let feeds = |s: &foreman_core::table::Step| matches!(&s.body, Body::Children { from: Some(from), .. } if *from == step.id);
    let child = ChildSpec {
        table: "code-change".to_string(),
        title: "子工作".to_string(),
        facts: BTreeMap::new(),
    };
    Event::Passed {
        run,
        facts: event.0,
        children: table.steps.iter().any(feeds).then(|| vec![child]),
        report: event.1,
    }
}

/// 從開工作一路「過」「核准」走到正要判斷第 `at` 格。
fn walk_to(table: &Table, at: usize) -> Job {
    let facts = facts_for(table, at);
    let mut job = sent(table, &opened(table, &facts), Event::Start);
    // 每一格最多兩件事（輪到、做完或核准）；照條件跳過的只有一件。
    for _ in 0..=table.steps.len() * 2 {
        let event = match &job.status {
            Status::Ready { step } if *step == at => {
                // 這一格的資料要是前面的格子真的交得出來的那份：沒被算到（算它的格子被跳過）的補上。
                for c in &table.steps[at].when {
                    job.facts.insert(c.fact.clone(), facts[&c.fact].clone());
                }
                return job;
            }
            Status::Ready { .. } => Event::Next,
            Status::Running { .. } => passes(table, &job, &facts, Verdict::Met),
            Status::WaitingYou {
                run,
                why: Why::Gate | Why::WrapUp,
                ..
            } => Event::Approve { run: *run },
            Status::WaitingChildren {
                run, open: true, ..
            } => Event::Approve { run: *run },
            Status::WaitingChildren { run, .. } => Event::ChildrenDone {
                run: *run,
                cancelled: 0,
            },
            other => panic!(
                "{} 走不到 {}：停在 {other:?}",
                table.name, table.steps[at].id
            ),
        };
        job = sent(table, &job, event);
    }
    panic!("{} 走不到 {}", table.name, table.steps[at].id);
}

/// 在跑（或等子工作）的那一格用 `stop` 停下。次數先設到上限，一次就停。
fn stopped(table: &Table, job: &Job, stop: Stop) -> Job {
    let (at, run) = match job.status {
        Status::Running { step, run } | Status::WaitingChildren { step, run, .. } => (step, run),
        _ => panic!("{:?} 不是在跑", job.status),
    };
    let mut job = job.clone();
    let broken = |reason: &str| Event::Broken {
        run,
        reason: format!("{reason}。停在這裡是測試造的"),
    };
    let event = match stop {
        Stop::Failed => {
            if let Body::Ai {
                on_fail: Some(b), ..
            }
            | Body::Program {
                on_fail: Some(b), ..
            } = &table.steps[at].body
            {
                job.backs.insert(at, b.max);
            }
            Event::Failed {
                run,
                reason: "有一項沒過".to_string(),
            }
        }
        Stop::CantTell => passes(table, &job, &BTreeMap::new(), Verdict::CantTell),
        Stop::Broken => broken("逾時：這一格跑了 60 分鐘沒交回"),
        Stop::NotPressed => broken(NOT_PRESSED),
        Stop::NotMerged => broken(NOT_MERGED),
        Stop::MergeUnseen => broken(MERGE_UNSEEN),
        Stop::Lost => {
            job.lost.insert(at, MAX_LOST);
            Event::Lost { run }
        }
        Stop::Conflict => {
            if let Body::Program {
                on_conflict: Some(b),
                ..
            } = &table.steps[at].body
            {
                job.conflicts.insert(at, b.max);
            }
            Event::Conflicted {
                run,
                reason: "兩邊都改了同一行".to_string(),
            }
        }
        Stop::Asked => Event::Asked { run, count: 1 },
        Stop::ChildCancelled => Event::ChildrenDone { run, cancelled: 1 },
        Stop::Halted => Event::Halt,
        Stop::Gate | Stop::WrapUp | Stop::MissingFact | Stop::AfterCancelled => {
            panic!("{stop:?} 不是在跑的時候停下的")
        }
    };
    sent(table, &job, event)
}

/// 停下的一種情形。
#[derive(Clone)]
struct Case {
    at: usize,
    stop: Stop,
    job: Job,
}

/// 這份表的每一格 × 碰得到的每一種停法。造出來的真的停在那一格、是那一種，不是就 panic。
fn cases(table: &Table) -> Vec<Case> {
    let mut out = Vec::new();
    for at in 0..table.steps.len() {
        let stops = stops_of(table, at);
        let open = matches!(table.steps[at].body, Body::Children { open: true, .. });
        assert!(
            open || !stops.is_empty(),
            "{} 沒有任何停法",
            table.steps[at].id
        );
        let ready = walk_to(table, at);
        for stop in stops {
            let jobs = match stop {
                Stop::AfterCancelled => {
                    let new = opened(table, &ready.facts);
                    vec![sent(table, &new, Event::AfterCancelled { count: 1 })]
                }
                Stop::MissingFact => {
                    let names: BTreeSet<&String> =
                        table.steps[at].when.iter().map(|c| &c.fact).collect();
                    let without = |name: &String| {
                        let mut job = ready.clone();
                        job.facts.remove(name);
                        sent(table, &job, Event::Next)
                    };
                    names.into_iter().map(without).collect()
                }
                Stop::Gate | Stop::WrapUp => vec![sent(table, &ready, Event::Next)],
                _ => vec![stopped(table, &sent(table, &ready, Event::Next), stop)],
            };
            for job in jobs {
                let what = format!("{} 的 {}，{}", table.name, table.steps[at].id, stop.say());
                assert_eq!(step_of(&job.status), Some(at), "{what}：{:?}", job.status);
                assert!(
                    stops_in(&job.status).contains(&stop),
                    "{what}：{:?}",
                    job.status
                );
                let doubt = merge_doubt(&job.status).map(doubted);
                let wants = matches!(stop, Stop::NotMerged | Stop::MergeUnseen).then_some(stop);
                assert_eq!(doubt, wants, "{what}：{:?}", job.status);
                out.push(Case { at, stop, job });
            }
        }
    }
    out
}

fn step_of(status: &Status) -> Option<usize> {
    match status {
        Status::Ready { step }
        | Status::Running { step, .. }
        | Status::WaitingYou { step, .. }
        | Status::WaitingChildren { step, .. }
        | Status::Halted { step } => Some(*step),
        Status::Pending | Status::Done | Status::Cancelled => None,
    }
}

/// 改版「先看 AI 怎麼判」那一關：首頁把停在那裡的那件藏起來，按鈕在改版報告上（檔頭）。
fn looks_at_upgrade(table: &Table, at: usize) -> bool {
    table.name == "upgrade" && table.steps[at].id == UPGRADE_LOOK
}

/// 一件工作現在的樣子：狀態、去處、按過開始沒，與它是哪一種停法。
#[derive(Clone)]
struct Look {
    stop: Stop,
    job: Job,
    place: Place,
    started: bool,
}

/// 按完之後。
enum After {
    Out,
    /// 還在同一格：換了樣子的接著找，看過的由呼叫的一方濾掉。
    Still(Box<Look>),
}

/// 一份表自己的資料檔，在上面一件一件開工作、按按鈕。
struct Bench<'a> {
    flow: &'a Flow,
    w: World,
    /// 按鈕的中文名，見 `names`。
    names: BTreeMap<(String, String), String>,
    /// 走得出去過的按鈕。
    lucky: RefCell<BTreeSet<&'static str>>,
}

impl<'a> Bench<'a> {
    fn new(flow: &'a Flow, test: &str) -> Bench<'a> {
        let w = World::empty(&format!("{test}-{}", flow.table.name));
        w.at(0);
        // 這些是用完就丟的資料，不用等硬碟寫完。
        w.sql.pragma_update(None, "synchronous", "OFF").unwrap();
        Bench {
            flow,
            w,
            names: names(),
            lucky: RefCell::default(),
        }
    }

    fn table(&self) -> &Table {
        &self.flow.table
    }

    /// 新開一件工作，直接寫成 `look` 那個樣子，附帶的資料也補上。
    fn plant(&self, look: &Look, pr: Option<&str>) -> JobId {
        let table = self.table();
        // 開工作時一律給會停的值（給 low 要附理由）；狀態馬上被算好的那份蓋掉。
        let given = table
            .facts
            .iter()
            .filter(|(_, f)| f.source == FactSource::Given);
        let given = given.map(|(name, f)| {
            let value = match f.ty {
                FactType::Bool => Fact::Bool(true),
                FactType::Int => Fact::Int(1),
                FactType::String => Fact::Str("high".to_string()),
            };
            (name.clone(), value)
        });
        let job = self
            .w
            .h
            .open_job(NewJob {
                snapshot: self.flow.snapshot.clone(),
                given: given.collect(),
                ..store_common::new_job("停在一格的工作")
            })
            .unwrap();
        let tx = self.w.sql.unchecked_transaction().unwrap();
        let state = serde_json::to_string(&look.job).unwrap();
        self.w.exec(
            "UPDATE jobs SET state = ?1, place = ?2, started = ?3, waiting_since = ?4, version = version + 1 WHERE id = ?5",
            rusqlite::params![state, look.place.as_str(), look.started, NOW, job],
        );
        self.fill(look, job, pr);
        tx.commit().unwrap();
        job
    }

    /// 按鈕會拿來比、來判斷的附帶資料：文字、示意圖、PR、沒答的題、沒處理的剩事。
    fn fill(&self, look: &Look, job: JobId, pr: Option<&str>) {
        for kind in ["direction", "plan", "review", "take", CI_FILES] {
            self.w.text(job, 1, kind, "給你看的那一份");
        }
        let sha = "0".repeat(64);
        self.w.put(
            "mockups",
            json!({"job_id": job, "n": 1, "run": 1, "images": "[]", "sha": sha, "at": NOW}),
        );
        if let Some(state) = pr {
            let url = format!("https://github.com/example/shop/pull/{job}");
            self.w.put("prs", json!({"job_id": job, "number": job, "url": url, "head": "a1b2c3", "state": state, "updated_at": NOW}));
        }
        if look.stop == Stop::Asked {
            let options = json!([
                {"key": "a", "text": "先做這個", "outcome": "比較快", "recommended": true},
                {"key": "b", "text": "先做那個", "outcome": "比較完整", "recommended": false},
            ]);
            let run = look.job.status.run().unwrap();
            self.w.question(job, run, "先做哪個？", options, None);
        }
        // 交接交過清單之後：放一件還沒處理的，工作就不能直接結束。
        let at = step_of(&look.job.status).unwrap();
        let steps = &self.table().steps;
        if steps[..at].iter().any(|s| s.gives_leftovers()) {
            self.w.put(
                "leftover_lists",
                json!({"job_id": job, "run": 1, "at": NOW}),
            );
            self.w.put("leftovers", json!({"job_id": job, "run": 1, "n": 1, "what": "說明頁的截圖要重拍", "why": "畫面換了",
                "kind": "you", "kind_why": "要你決定", "advice": "照新畫面重拍", "state": "open", "at": NOW}));
        }
    }

    fn now(&self, job: JobId) -> (Job, Place, bool) {
        let r = readable(self.w.reader.job(job).unwrap().unwrap());
        (r.row.job, r.row.place, r.row.started)
    }

    /// 這個樣子畫面上能按的每一列。
    fn pressable(&self, job: JobId) -> Vec<&'static buttons::Row> {
        let (read, side) = data::for_press(&self.w.reader, job, NOW).unwrap().unwrap();
        let seen = data::seen(&read, &side, NOW);
        buttons::ROWS
            .iter()
            .filter(|r| r.shows(&seen) && r.judge(&seen).is_ok())
            .collect()
    }

    /// 按這一列，照整包給的比對值送；〔選項〕把 10 秒撥過去。做不了回原因。
    fn press(&self, job: JobId, row: &buttons::Row) -> Result<(), String> {
        let (read, side) = data::for_press(&self.w.reader, job, NOW).unwrap().unwrap();
        let seen = data::seen(&read, &side, NOW);
        let Read::Ok(now) = &read else {
            panic!("工作 {job} 讀不出來");
        };
        let check = row.check_now(&seen).unwrap_or(Value::Null);
        let all = json!({
            "format": 4, "button": row.button, "action": row.action, "job": job, "version": now.row.version,
            "input": self.input(row, job, &check), "check": check,
        });
        let (reply, _) = press::once(&self.w.db, &self.w.h, &all, NOW);
        if reply["ok"] != json!(true) {
            return Err(press::reply::gist(&reply));
        }
        if row.action == "question_answer" {
            let mut round = Round::default();
            let due = NOW + held::WAIT_MS;
            held::fire_due(&self.w.reader, &self.w.h, due, &mut round).unwrap();
            assert!(round.errors.is_empty(), "{:?}", round.errors);
        }
        Ok(())
    }

    /// 這一列要填的字。
    fn input(&self, row: &buttons::Row, job: JobId, check: &Value) -> Value {
        let one = |field: &str| match field {
            "text" | "reason" => json!("改一下：先別動結帳頁"),
            "know" => json!("some"),
            "depth" => json!("gist"),
            "into" => json!(job - 1),
            "title" => json!("一起管的"),
            "kind" => json!("outside"),
            "what" => json!("設備到貨"),
            "type" => json!("document"),
            "job" => Value::Null,
            "until" => json!(NOW + 3_600_000),
            "on_news" => json!(false),
            "on" => json!(true),
            "items" => json!(["改過的第一條", "改過的第二條"]),
            "key" => json!("a"),
            "held" => json!(0),
            // 補讓那一格條件成立的值：補完要真的走進那一格，不是跳過它。
            "value" => {
                let at = step_of(&self.now(job).0.status).unwrap();
                match &facts_for(self.table(), at)[check["fact"].as_str().unwrap()] {
                    Fact::Bool(b) => json!(b),
                    Fact::Int(n) => json!(n),
                    Fact::Str(s) => json!(s),
                }
            }
            other => panic!("按鈕多了一個要填的欄 {other}：在這裡給它一個值"),
        };
        row.input
            .iter()
            .map(|f| (f.to_string(), one(f)))
            .collect::<serde_json::Map<_, _>>()
            .into()
    }

    /// 收尾那關沒有自己的按鈕：把剩下的事收掉，工作要自己做完。
    fn settle(&self, job: JobId) {
        let sql = "SELECT id FROM leftovers WHERE job_id = ?1 AND state = 'open'";
        let mut stmt = self.w.sql.prepare(sql).unwrap();
        let items: Vec<i64> = stmt
            .query_map([job], |r| r.get(0))
            .unwrap()
            .collect::<Result<_, _>>()
            .unwrap();
        for item in items {
            let how = SettleHow::Done {
                how: Words::new("重拍了").unwrap(),
            };
            let act = SettleAct {
                item,
                how,
                said: None,
                by: By::Web,
            };
            self.w.h.settle(act).unwrap();
        }
    }

    /// 按完的樣子跟按之前比：離開這一格了沒。
    fn after(&self, before: &Look, job: JobId) -> After {
        let (now, place, started) = self.now(job);
        let Some(at) = step_of(&now.status) else {
            return After::Out;
        };
        if Some(at) != step_of(&before.job.status) {
            return After::Out;
        }
        let mut stop = before.stop;
        let mut now = now;
        if matches!(
            now.status,
            Status::Running { .. } | Status::WaitingChildren { .. }
        ) {
            match before.stop {
                // 這幾種不是在跑的時候壞掉的，又在跑就是走出來了。
                Stop::Asked | Stop::MissingFact | Stop::Halted | Stop::AfterCancelled => {
                    // 答完題會換編號；還是同一個編號就是題還沒答。
                    if now.status.run() != before.job.status.run() {
                        return After::Out;
                    }
                }
                // 重做一次又用同樣的方式停下。
                _ => now = stopped(self.table(), &now, before.stop),
            }
        }
        let could = stops_in(&now.status);
        if !could.contains(&stop) {
            // 換了一種停法（補完資料變成等你核准、在問你題時移到「暫停」變成被停掉）。
            let [only] = could else {
                panic!("{:?} 看不出是哪一種停法", now.status);
            };
            stop = *only;
        }
        if stop == Stop::Gate && looks_at_upgrade(self.table(), at) {
            return After::Out;
        }
        After::Still(Box::new(Look {
            stop,
            job: now,
            place,
            started,
        }))
    }

    /// 找一條出路：`allowed` 准的按鈕連按最多 `PRESSES` 顆。找到回 `None`，找不到回按了哪幾顆。
    fn stuck(
        &self,
        first: Look,
        pr: Option<&str>,
        allowed: &dyn Fn(&str) -> bool,
    ) -> Option<Vec<String>> {
        let key = |l: &Look| (l.stop, l.place.as_str(), l.started);
        let mut seen = BTreeSet::from([key(&first)]);
        let mut todo = VecDeque::from([(first, 0)]);
        let mut tried: Vec<String> = Vec::new();
        while let Some((look, depth)) = todo.pop_front() {
            if depth == PRESSES {
                continue;
            }
            let mut planted = Some(self.plant(&look, pr));
            let rows = self.pressable(planted.unwrap());
            let mut ways: Vec<Option<&'static buttons::Row>> = Vec::new();
            if look.stop == Stop::WrapUp && allowed(SETTLE) {
                ways.push(None);
            }
            ways.extend(rows.into_iter().filter(|r| allowed(r.button)).map(Some));
            // 之前走得出去的那幾顆先試，少開很多件工作；走不走得出去跟先後無關。
            ways.sort_by_key(|w| w.is_some_and(|r| !self.lucky.borrow().contains(r.button)));
            for way in ways {
                // 一顆用一件全新的工作按，前一顆按的不影響這一顆。
                let job = planted.take().unwrap_or_else(|| self.plant(&look, pr));
                let (name, pressed) = match way {
                    None => {
                        self.settle(job);
                        (SETTLE.to_string(), Ok(()))
                    }
                    Some(row) => (self.name(row), self.press(job, row)),
                };
                if let Err(why) = pressed {
                    note(&mut tried, format!("{name} 按了不收：{why}"));
                    continue;
                }
                match self.after(&look, job) {
                    After::Out => {
                        self.lucky.borrow_mut().extend(way.map(|r| r.button));
                        return None;
                    }
                    After::Still(next) => {
                        note(&mut tried, name);
                        if seen.insert(key(&next)) {
                            todo.push_back((*next, depth + 1));
                        }
                    }
                }
            }
        }
        Some(tried)
    }

    fn name(&self, row: &buttons::Row) -> String {
        let key = (row.button.to_string(), row.action.to_string());
        let name = (self.names.get(&key)).map_or(row.action, String::as_str);
        format!("〔{name}〕({})", row.button)
    }

    /// 走不出去時怎麼說。
    fn say(&self, case: &Case, pr: Option<&str>, place: Place, tried: &[String]) -> String {
        let step = &self.table().steps[case.at];
        let shelf = match place {
            Place::Paused => "移到「暫停」",
            _ => "在本週",
        };
        let pr = pr.map_or(String::new(), |s| format!("，PR 是 {s}"));
        let tried = if tried.is_empty() {
            "一顆能按的都沒有".to_string()
        } else {
            format!(
                "能按的是 {}，都離不開這一格，也結束不了這件",
                tried.join("、")
            )
        };
        format!(
            "{} 的 {}（{}），{}，工作{shelf}{pr}：\n  {tried}",
            self.table().name,
            step.id,
            step.shown_name(),
            case.stop.say(),
        )
    }

    /// 這一種停法在本週、移到「暫停」各找一次；走不出去的一種一句。回（查了幾種, 走不出去的）。
    fn check(&self, case: &Case, allowed: &dyn Fn(&str) -> bool) -> (usize, Vec<String>) {
        let mut out = Vec::new();
        let mut n = 0;
        for pr in prs(self.table(), case.at) {
            let look = Look {
                stop: case.stop,
                job: case.job.clone(),
                place: Place::ThisWeek,
                // 被停掉的一定還沒再按開始（`003_place.sql` 的觸發器）。
                started: case.stop != Stop::Halted,
            };
            let job = self.plant(&look, pr);
            let to = Move::To(Shelf::Paused);
            self.w.mv(job, to);
            let After::Still(paused) = self.after(&look, job) else {
                panic!("移到「暫停」就離開那一格了：{:?}", self.now(job).0.status);
            };
            for look in [look, *paused] {
                n += 1;
                let place = look.place;
                if let Some(tried) = self.stuck(look, pr, allowed) {
                    out.push(self.say(case, pr, place, &tried));
                }
            }
        }
        (n, out)
    }
}

/// 同一句只記一次，照先後。
fn note(tried: &mut Vec<String>, one: String) {
    if !tried.contains(&one) {
        tried.push(one);
    }
}

/// 停在第 `at` 格時 PR 會是什麼：有合併那格的表，合併那關與合併那格五種都查，之前的一律還在檢查、之後的一律已合併。
fn prs(table: &Table, at: usize) -> Vec<Option<&'static str>> {
    let merges =
        |i: usize| matches!(&table.steps[i].body, Body::Program { action, .. } if action == MERGE);
    let Some(merge) = (0..table.steps.len()).find(|i| merges(*i)) else {
        return vec![None];
    };
    let gate = gate_ask(ask_at(table, at)) == GateAsk::Kind(GateKind::Merge);
    if gate || at == merge {
        PR_STATES.map(Some).to_vec()
    } else if at > merge {
        vec![Some(MERGED)]
    } else {
        vec![Some("checking")]
    }
}

/// （按鈕, 動作）→ 中文名：格式說明〈每顆按鈕的動作〉一列長「| B21 重試 | `job_retry` | …」。
/// 同一顆開著、關著叫不同名字的（〔做到好〕〔停〕）兩個都寫。
fn names() -> BTreeMap<(String, String), String> {
    let text = include_str!("../../../web/format/README.md");
    let row = |line: &str| {
        let mut cells = line.strip_prefix("| ")?.split(" | ");
        let (button, name) = cells.next()?.split_once(' ')?;
        let action = cells.next()?.strip_prefix('`')?.strip_suffix('`')?;
        Some(((button.to_string(), action.to_string()), name.to_string()))
    };
    let mut out: BTreeMap<_, String> = BTreeMap::new();
    for (key, name) in text.lines().filter_map(row) {
        let one = out.entry(key).or_default();
        if !one.is_empty() {
            one.push('／');
        }
        one.push_str(&name);
    }
    out
}

/// 每一種停下都有一條路走得出去。一份表一個工作，最多 4 條執行緒，各用自己的資料檔。
#[test]
fn every_stop_has_a_way_out() {
    let mut flows = flows();
    // 大的先做，四條才會差不多時間做完。暫存資料夾要在測試自己的執行緒建。
    flows.sort_by_key(|f| f.table.steps.len());
    let todo: Vec<Bench> = flows.iter().map(|f| Bench::new(f, "way-out")).collect();
    let todo = Mutex::new(todo);
    let found = Mutex::new((0, Vec::new()));
    let work = || {
        while let Some(bench) = { todo.lock().unwrap().pop() } {
            let table = bench.table();
            for case in cases(table) {
                if case.stop == Stop::Gate && looks_at_upgrade(table, case.at) {
                    continue;
                }
                let (n, stuck) = bench.check(&case, &|_| true);
                let mut found = found.lock().unwrap();
                found.0 += n;
                found.1.extend(stuck);
            }
        }
    };
    std::thread::scope(|s| {
        for _ in 0..4 {
            s.spawn(work);
        }
    });
    let (n, stuck) = found.into_inner().unwrap();
    println!("查了 {n} 種停下的情形");
    assert!(
        stuck.is_empty(),
        "走不出去的有 {} 種（共查 {n} 種）：\n{}",
        stuck.len(),
        stuck.join("\n")
    );
}

/// 要查的沒有漏：每一種停法、步驟表 `ask` 每一個字都真的停到過。
#[test]
fn every_kind_of_stop_is_covered() {
    let mut stops = BTreeSet::new();
    let mut asks = BTreeSet::new();
    let mut looks = 0;
    let flows = flows();
    for flow in &flows {
        let table = &flow.table;
        for case in cases(table) {
            stops.insert(case.stop);
            if !matches!(case.stop, Stop::Gate | Stop::WrapUp) {
                continue;
            }
            looks += usize::from(looks_at_upgrade(table, case.at));
            let ask = ask_at(table, case.at);
            assert_eq!(
                ask_word(gate_ask(ask)),
                ask,
                "{} 的 {}：關卡種類對不回步驟表寫的字",
                table.name,
                table.steps[case.at].id
            );
            asks.insert(ask.unwrap_or(""));
        }
    }
    let missing: Vec<_> = Stop::ALL.iter().filter(|s| !stops.contains(s)).collect();
    assert!(missing.is_empty(), "沒有任何一格停到過：{missing:?}");
    // 空字串是沒標問什麼的關卡。
    let missing: Vec<_> = (ASKS.iter().chain([&""]))
        .filter(|a| !asks.contains(*a))
        .collect();
    assert!(
        missing.is_empty(),
        "沒有任何一格停到這幾種關卡：{missing:?}"
    );
    assert_eq!(
        looks, 1,
        "改版表裡找不到「先看 AI 怎麼判」那一關：不找出路的例外過期了，拿掉或改名"
    );
}

/// 這支真的抓得到走不出去：只准按〔重試〕時，沒做完的那格重試後又停在一樣的地方。
#[test]
fn retry_alone_is_not_a_way_out() {
    let flows = real();
    let flow = flows.iter().find(|f| f.table.name == "small-fix").unwrap();
    let bench = Bench::new(flow, "retry-alone");
    let at = (flow.table.steps.iter())
        .position(|s| s.id == "code-review")
        .unwrap();
    let find = |stop| {
        let all = cases(&flow.table);
        all.into_iter().find(|c| c.at == at && c.stop == stop)
    };
    let retry = |button: &str| button == "B21";
    let (n, stuck) = bench.check(&find(Stop::Broken).unwrap(), &retry);
    assert_eq!((n, stuck.len()), (2, 2), "{stuck:?}");
    for word in ["small-fix", "code-review", Stop::Broken.say(), "〔重試〕"] {
        assert!(stuck[0].contains(word), "少了「{word}」：{}", stuck[0]);
    }
    assert!(stuck[1].contains("暫停"), "{}", stuck[1]);
    // 不過的那種，重試會退回實作：在本週走得出去，收在「暫停」時看不到〔重試〕。
    let (_, stuck) = bench.check(&find(Stop::Failed).unwrap(), &retry);
    assert_eq!(stuck.len(), 1, "{stuck:?}");
    assert!(stuck[0].contains("暫停"), "{}", stuck[0]);
}
