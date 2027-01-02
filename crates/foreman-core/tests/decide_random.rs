//! 照表走的判斷（`decide`）在一長串亂序、重複、過期的事件下，規則都守得住，而且最後一定停得下來。
//!
//! 邊界：三份表：repo 裡兩份範例（讀真的檔），加一份寫在這裡、四種格子與每種欄位都有的表。
//! 事件全由這裡的固定種子亂數產生（自己寫的，不加套件），每次跑的是同一批；沒有真的 AI 或子工作。
//! 下面的轉移表是對答案用的，照計畫手寫，程式裡沒有第二份。
//! 保護不到：每一條規則的細節對不對（`decide_scenarios.rs` 逐條驗）；這裡只驗不管怎麼亂送都成立的事。
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::too_many_lines)]

use foreman_core::criteria::Report;
use foreman_core::decide::{
    ChildSpec, Effect, Event, Job, Note, Recover, Refusal, Status, Why, decide, new_job,
};
use foreman_core::table::{Body, FileError, Table, Value, parse, parse_with_files};
use std::collections::BTreeMap;
use std::path::PathBuf;
use std::time::Instant;

const SERIES: u64 = 10_000;
const FINAL_LIMIT: usize = 5_000;

/// 固定種子的亂數（splitmix64）。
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

/// 允許的轉移：（舊狀態種類, 能變成哪些種類）。照計畫設計第 5 節手寫。
const ALLOWED: [(&str, &[&str]); 8] = [
    ("等開始", &["該走下一格", "等你", "取消"]),
    (
        "該走下一格",
        &["該走下一格", "在跑", "等你", "等子工作", "做完", "取消"],
    ),
    ("在跑", &["該走下一格", "等你", "做完", "取消", "被停掉"]),
    ("等你", &["該走下一格", "在跑", "等子工作", "做完", "取消"]),
    ("等子工作", &["該走下一格", "等你", "做完", "取消"]),
    // 做到一半放著等別件、那件被取消：停下等你；核准從那一格接。
    ("被停掉", &["在跑", "取消", "等你"]),
    ("做完", &[]),
    ("取消", &[]),
];

fn kind(s: &Status) -> &'static str {
    match s {
        Status::Pending => "等開始",
        Status::Ready { .. } => "該走下一格",
        Status::Running { .. } => "在跑",
        Status::WaitingYou { .. } => "等你",
        Status::WaitingChildren { .. } => "等子工作",
        Status::Halted { .. } => "被停掉",
        Status::Done => "做完",
        Status::Cancelled => "取消",
    }
}

const WHYS: [&str; 7] = [
    "關卡",
    "不過",
    "沒做完",
    "缺資料",
    "子工作被取消",
    "要等的被取消",
    "收尾",
];
fn why_index(w: &Why) -> usize {
    match w {
        Why::Gate => 0,
        Why::Failed { .. } => 1,
        Why::Broken { .. } => 2,
        Why::MissingFact { .. } => 3,
        Why::ChildCancelled { .. } => 4,
        Why::AfterCancelled { .. } => 5,
        Why::WrapUp => 6,
    }
}

/// 四種格子、每種欄位都有的表（格式 8：改太多行那關核准過就不再停；最後是合併，寫了跟主分支衝突時退回哪裡，再交剩下的事、停在收尾）。q 帶條件、會被跳過，又算 m 與 n；x 的條件用 m、y 的條件用 n，
/// 所以 q 被跳過時 x、y 停下等你補值。y 放在關卡後面：亂送的階段補過 m 之後，最後只送該來的事時
/// 還走得到一次「缺資料」停下（兩份範例裡算資料的格子都沒帶條件，走不到這種停下）。
const FULL: &str = r#"
format = 8
name = "full"
title = "四種格子與每種欄位"
[facts.flag]
type = "bool"
given = true
[facts.size]
type = "int"
given = true
[facts.m]
type = "int"
set_by = "q"
[facts.n]
type = "int"
set_by = "q"

[[step]]
id = "a"
kind = "ai"
prompt = "a.md"
conversation = "writer"
model = "opus"
timeout_min = 5

[[step]]
id = "q"
kind = "program"
action = "fake-facts"
script = "q.sh"
sets = ["m", "n"]
timeout_min = 3
when = [{ fact = "flag", op = "eq", value = true }]
on_fail = { back_to = "a", max = 2 }

[[step]]
id = "x"
kind = "ai"
prompt = "x.md"
when = [{ fact = "m", op = "gt", value = 0 }]

[[step]]
id = "g"
kind = "gate"
title = "核准"
reject_to = "a"

[[step]]
id = "y"
kind = "ai"
prompt = "y.md"
when = [{ fact = "n", op = "ne", value = 0 }]

[[step]]
id = "l"
kind = "ai"
prompt = "l.md"
on_fail = { back_to = "l", max = 1 }

[[step]]
id = "c"
kind = "children"
from = "l"

[[step]]
id = "r"
kind = "ai"
prompt = "r.md"
when = [{ fact = "size", op = "ge", value = 10 }]
on_fail = { back_to = "x", max = 3 }

[[step]]
id = "v"
kind = "gate"
title = "改太多行"
ask = "over_size"

[[step]]
id = "h"
kind = "gate"
title = "合併"

[[step]]
id = "z"
kind = "program"
action = "merge"
on_conflict = { back_to = "l", max = 2 }

[[step]]
id = "o"
kind = "ai"
prompt = "o.md"
gives = ["leftovers"]

[[step]]
id = "w"
kind = "gate"
title = "收尾"
ask = "wrap_up"
"#;

fn tables() -> Vec<Table> {
    let dir = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../examples/tables");
    let example = |name: &str| {
        let text = std::fs::read_to_string(dir.join(name)).unwrap();
        parse_with_files(&text, &|rel| {
            std::fs::read_to_string(dir.join(rel)).map_err(|_| FileError::Missing)
        })
        .unwrap()
    };
    vec![
        example("code-change.toml"),
        example("umbrella.toml"),
        example("open-children.toml"),
        parse(FULL).unwrap(),
    ]
}

fn given(t: &Table, rng: &mut Rng) -> BTreeMap<String, Value> {
    let pick = |name: &str, rng: &mut Rng| match name {
        "touches_ui" | "flag" => Value::Bool(rng.chance(50)),
        "risk" => Value::Str(["low", "high"][rng.below(2) as usize].to_string()),
        "size" => Value::Int(rng.below(20) as i64),
        other => panic!("沒準備 {other} 的值"),
    };
    t.facts
        .iter()
        .filter(|(_, f)| f.source == foreman_core::table::FactSource::Given)
        .map(|(n, _)| (n.clone(), pick(n, rng)))
        .collect()
}

fn kids(rng: &mut Rng) -> Vec<ChildSpec> {
    (0..rng.below(3))
        .map(|i| ChildSpec {
            table: "code-change".into(),
            title: format!("子工作 {i}"),
            facts: BTreeMap::new(),
        })
        .collect()
}

/// 在跑的那一格交回的結果：大多對得上表，少數故意對不上。
fn passed(t: &Table, step: usize, run: u64, rng: &mut Rng) -> Event {
    let s = &t.steps[step];
    let mut facts = BTreeMap::new();
    if let Body::Program { sets, .. } = &s.body {
        for n in sets {
            facts.insert(n.clone(), Value::Int(rng.below(100) as i64 - 10));
        }
    }
    let feeds = t
        .steps
        .iter()
        .any(|o| matches!(&o.body, Body::Children { from: Some(from), .. } if *from == s.id));
    let mut children = feeds.then(|| kids(rng));
    if rng.chance(8) {
        match rng.below(3) {
            0 => {
                facts.insert("zz".into(), Value::Int(1));
            }
            1 => {
                children = if children.is_some() {
                    None
                } else {
                    Some(vec![])
                }
            }
            _ => {
                let first = facts.keys().next().cloned();
                if let Some(k) = first {
                    facts.insert(k, Value::Bool(true));
                } else {
                    facts.insert("m".into(), Value::Int(1));
                }
            }
        }
    }
    Event::Passed {
        run,
        facts,
        children,
        report: Report::default(),
    }
}

/// 該來的事：照現在的狀態送它等的那種。`you` 為假時不替你出手（等你就回 `None`）。
fn due(t: &Table, job: &Job, rng: &mut Rng, you: bool) -> Option<Event> {
    let reason = || "示範".to_string();
    Some(match &job.status {
        // 等開始時偶爾是要等的工作被取消（巡查送的）。
        Status::Pending if rng.chance(10) => Event::AfterCancelled {
            count: 1 + rng.below(2) as u32,
        },
        Status::Pending | Status::Halted { .. } => Event::Start,
        Status::Ready { .. } => Event::Next,
        Status::Running { step, run } => match rng.below(10) {
            0..=5 => passed(t, *step, *run, rng),
            6 => Event::Failed {
                run: *run,
                reason: reason(),
            },
            // 衝突只有等檢查、合併那類格子會回報；送給別的格子也要守得住（照沒做完停下）。
            7 => Event::Conflicted {
                run: *run,
                reason: reason(),
            },
            _ => Event::Broken {
                run: *run,
                reason: reason(),
            },
        },
        // 開著的格子只有核准才往下：你不出手就停在這裡，「子工作都結束了」「沒做完」都要被拒。
        Status::WaitingChildren { open: true, .. } if !you => return None,
        Status::WaitingChildren {
            run, open: true, ..
        } => match rng.below(10) {
            0..=6 => Event::Approve { run: *run },
            7 | 8 => Event::ChildrenDone {
                run: *run,
                cancelled: 0,
            },
            _ => Event::Broken {
                run: *run,
                reason: reason(),
            },
        },
        Status::WaitingChildren { run, .. } => match rng.below(10) {
            0..=6 => Event::ChildrenDone {
                run: *run,
                cancelled: 0,
            },
            7 | 8 => Event::ChildrenDone {
                run: *run,
                cancelled: 1 + rng.below(2) as u32,
            },
            _ => Event::Broken {
                run: *run,
                reason: reason(),
            },
        },
        Status::WaitingYou { .. } if !you => return None,
        Status::WaitingYou { run, why, .. } => {
            let run = *run;
            match why {
                Why::Gate if rng.chance(30) => Event::Reject {
                    run,
                    note: reason(),
                },
                Why::Gate
                | Why::WrapUp
                | Why::ChildCancelled { .. }
                | Why::AfterCancelled { .. } => Event::Approve { run },
                // 程式照查到的答案重跑或退回去修：AI 格子不過時重跑、沒人讀得到建議時退回會被拒絕，拒絕也要工作不動。
                Why::Failed { .. } | Why::Broken { .. } if rng.chance(30) => Event::Recover {
                    run,
                    how: if rng.chance(50) {
                        Recover::Again
                    } else {
                        Recover::Fix { note: reason() }
                    },
                },
                Why::Failed { .. } | Why::Broken { .. } => Event::Retry { run },
                Why::MissingFact { fact } => Event::GiveFact {
                    run,
                    fact: fact.clone(),
                    value: if rng.chance(10) {
                        Value::Bool(true)
                    } else {
                        Value::Int(rng.below(3) as i64)
                    },
                },
            }
        }
        Status::Done | Status::Cancelled => return None,
    })
}

/// 帶一個跟現在不同的編號的回報或回答。
fn off_run(job: &Job, rng: &mut Rng) -> Event {
    let run = match job.status.run() {
        Some(r) if r > 1 && rng.chance(50) => r - 1,
        Some(r) => r + 1 + rng.below(2),
        None => job.last_run + 1 + rng.below(2),
    };
    match rng.below(5) {
        3 => Event::Conflicted {
            run,
            reason: "遲到".into(),
        },
        0 => Event::Passed {
            run,
            facts: BTreeMap::new(),
            children: None,
            report: Report::default(),
        },
        1 => Event::Failed {
            run,
            reason: "遲到".into(),
        },
        2 => Event::Broken {
            run,
            reason: "遲到".into(),
        },
        _ => Event::Approve { run },
    }
}

/// 不管狀態亂按的核准、退回、再試、跳過（帶現在的編號，沒有就帶 0），加上不管狀態亂送的「要等的被取消」（件數可能是 0）
/// 與交還（在編輯器改完程式，取回過沒有亂帶）。
fn random_you(job: &Job, rng: &mut Rng) -> Event {
    let run = job.status.run().unwrap_or(0);
    match rng.below(6) {
        5 => Event::HandBack {
            collected: rng.chance(50),
        },
        4 => Event::SkipAfterMerge { run },
        3 => Event::AfterCancelled {
            count: rng.below(3) as u32,
        },
        0 => Event::Approve { run },
        1 => Event::Reject {
            run,
            note: "亂按".into(),
        },
        _ => Event::Retry { run },
    }
}

/// 要做的事裡某一種（run、open、stop）的（格子, 編號）。
fn of(effects: &[Effect], want: &str) -> Vec<(usize, u64)> {
    let pick = |e: &Effect| match (want, e) {
        ("run", Effect::Run { step, run, .. })
        | ("open", Effect::OpenChildren { step, run, .. })
        | ("stop", Effect::Stop { step, run }) => Some((*step, *run)),
        _ => None,
    };
    effects.iter().filter_map(pick).collect()
}

#[derive(Default)]
struct Stats {
    events: u64,
    accepted: u64,
    refused: u64,
    ends: [u64; 3],
    whys: [u64; 7],
    halts: u64,
    lost: u64,
    asked: u64,
    /// 收下交還幾次。
    handed: u64,
    /// 走進開著的子工作格幾次。
    opens: u64,
    /// 收下改選幾次。
    redos: u64,
    /// 走過合併之後送「改選回到合併之前」幾次（一定被拒）。
    past_merge: u64,
}

/// 一串事件：先亂送，再只送該來的事直到停下。每次收下都驗不變量；失敗時印種子與整串事件。
fn series(seed: u64, t: &Table, stats: &mut Stats) {
    let mut rng = Rng(seed);
    let mut job = new_job(t, given(t, &mut rng)).unwrap();
    let mut sent: Vec<Event> = Vec::new();
    let mut cancel_ok = false;
    let allow_cancel = seed.is_multiple_of(4);
    // 每 50 串有一串一開工作就收到「要等的被取消」、不亂送：只有剛開好的工作收得到它，
    // 不這樣的話幾乎不會停在這個原因上，最後的統計數不到。
    let held = seed.is_multiple_of(50);
    let len = if held {
        0
    } else {
        40 + rng.below(161) as usize
    };

    let mut send = |ev: Event, job: &mut Job, sent: &mut Vec<Event>, cancel_ok: &mut bool| {
        sent.push(ev.clone());
        stats.events += 1;
        let bail = |msg: String| -> ! {
            panic!("種子 {seed}、表 {}：{msg}\n整串事件：{sent:#?}", t.name);
        };
        let stale = matches!((ev.run(), job.status.run()), (Some(got), cur) if Some(got) != cur);
        // 合併那格走過了：改選不准回到它（含）之前，不論工作停在哪（`decide` 的 `redo`）。
        let one_way = foreman_core::switch::passed_one_way(job, t)
            .and_then(|name| t.steps.iter().position(|s| s.id == name));
        let back_past = match (&ev, one_way) {
            (Event::Redo { to, .. }, Some(m)) => *to <= m,
            _ => false,
        };
        if back_past {
            stats.past_merge += 1;
        }
        let d = match decide(t, job, &ev) {
            Err(r) => {
                stats.refused += 1;
                // 查表合格的表、照規則開的工作，只會因為這四種被拒絕。
                match (&r, job.status.run()) {
                    (Refusal::StaleRun { current, got }, Some(cur))
                        if *current == cur && Some(*got) == ev.run() => {}
                    (Refusal::NotNow | Refusal::Finished | Refusal::WrongFact { .. }, _) => {}
                    _ => bail(format!("{ev:?} 被拒絕的原因不對：{r:?}")),
                }
                return;
            }
            Ok(_) if stale => bail(format!("編號對不上的 {ev:?} 被收下了")),
            Ok(_) if back_past => bail(format!("合併走過了還收下 {ev:?}")),
            Ok(d) => d,
        };
        stats.accepted += 1;
        // 問了題：狀態、編號都不動、不發要做的事，只記一筆歷史（等你答完才由資料檔那層送「答完」換編號）。
        if matches!(ev, Event::Asked { .. }) {
            if d.job != *job || !d.effects.is_empty() || d.notes.len() != 1 {
                bail(format!(
                    "問了題卻動了工作或發了事：{:?} {:?}",
                    d.effects, d.notes
                ));
            }
            stats.asked += 1;
            return;
        }
        let (old, new) = (&job.status, &d.job.status);
        let allowed = ALLOWED.iter().find(|(k, _)| *k == kind(old)).unwrap().1;
        // 只為「工人不見了」「撞額度」「題答完」「看到卡住」開的例外：重派是在跑 → 在跑。別的事把在跑變成在跑照樣紅。
        let lost = matches!(ev, Event::Lost { .. } | Event::QuotaHit { .. });
        let answered = matches!(ev, Event::Answered { .. });
        let stalled = matches!(ev, Event::Stalled { .. });
        // 改選：回到的那一格接著派，在跑的叫停（下面 `want_stop`）。
        let redo = matches!(ev, Event::Redo { .. });
        if redo {
            stats.redos += 1;
        }
        let rerun =
            (lost || answered || stalled || redo) && kind(old) == "在跑" && kind(new) == "在跑";
        // 交還：被停掉的工作也可能直接回到取回那格（該走下一格），其他照表。
        let handed = matches!(ev, Event::HandBack { .. });
        let handed_on = handed && kind(old) == "被停掉" && kind(new) == "該走下一格";
        if !allowed.contains(&kind(new)) && !rerun && !handed_on {
            bail(format!(
                "{} → {} 不在允許的轉移裡（{ev:?}）",
                kind(old),
                kind(new)
            ));
        }
        // 收下的交還只去兩個地方：寫程式那格（標 keeps_changes，同一次進格接著做）或緊接在它後面的取回那格。
        if handed {
            stats.handed += 1;
            let code = |i: usize| {
                matches!(
                    t.steps.get(i).map(|s| &s.body),
                    Some(Body::Ai {
                        keeps_changes: true,
                        ..
                    })
                )
            };
            let ok = match new {
                Status::Running { step, .. } => code(*step),
                Status::Ready { step } => step.checked_sub(1).is_some_and(code),
                _ => false,
            };
            if !ok {
                bail(format!("交還去了不該去的地方：{old:?} → {new:?}"));
            }
        }
        // 變成帶編號的狀態，一定剛好發一個新編號、而且就是新狀態的那個；其他時候編號不動。
        let fresh = if new.run().is_some() {
            job.last_run + 1
        } else {
            job.last_run
        };
        if d.job.last_run != fresh || new.run().is_some_and(|r| r != d.job.last_run) {
            bail(format!(
                "編號沒照規則發：舊 {} 新 {}，狀態 {new:?}",
                job.last_run, d.job.last_run
            ));
        }
        for (i, s) in t.steps.iter().enumerate() {
            if let Body::Ai {
                on_fail: Some(b), ..
            }
            | Body::Program {
                on_fail: Some(b), ..
            } = &s.body
                && d.job.backs.get(&i).copied().unwrap_or(0) > b.max
            {
                bail(format!(
                    "{} 退回 {:?} 次，超過 max {}",
                    s.id,
                    d.job.backs.get(&i),
                    b.max
                ));
            }
            let conflicts = d.job.conflicts.get(&i).copied().unwrap_or(0);
            match &s.body {
                Body::Program {
                    on_conflict: Some(b),
                    ..
                } if conflicts > b.max => bail(format!(
                    "{} 衝突退回 {conflicts} 次，超過 max {}",
                    s.id, b.max
                )),
                Body::Program {
                    on_conflict: None, ..
                }
                | Body::Ai { .. }
                | Body::Gate { .. }
                | Body::Children { .. }
                    if conflicts > 0 =>
                {
                    bail(format!("{} 沒寫 on_conflict 卻記了衝突退回", s.id));
                }
                _ => {}
            }
        }
        // 開著的格子只有核准與取消離得開。
        if matches!(old, Status::WaitingChildren { open: true, .. })
            && !matches!(
                ev,
                Event::Approve { .. } | Event::Cancel | Event::SetCriteria { .. }
            )
        {
            bail(format!("開著的格子收下了 {ev:?}"));
        }
        // 新狀態是在跑就剛好一件對得上的 Run，是照清單等子工作就剛好一件 OpenChildren（開著的沒有）；
        // 從在跑或等子工作變成「沒做完」、取消或被停掉，剛好一件帶舊編號的 Stop。其他時候三種都沒有。
        // 例外：工人不見了停下時不叫停（送這件事的一方已經確認工人停了）。
        let at = |s: &Status, want: &str| match (want, s) {
            ("run", Status::Running { step, run })
            | (
                "open",
                Status::WaitingChildren {
                    step,
                    run,
                    open: false,
                },
            )
            | ("stop", Status::Running { step, run } | Status::WaitingChildren { step, run, .. }) =>
            {
                vec![(*step, *run)]
            }
            _ => vec![],
        };
        let halted = matches!(new, Status::Cancelled | Status::Halted { .. })
            || matches!(
                new,
                Status::WaitingYou {
                    why: Why::Broken { .. },
                    ..
                }
            );
        // 具名的例外：看到卡住換新編號接著跑時也叫停舊的（工人還活著），其他在跑 → 在跑照舊不准叫停。
        let stalled_rerun = stalled && rerun;
        let want_stop = if (halted && !lost) || stalled_rerun || (redo && kind(old) == "在跑") {
            at(old, "stop")
        } else {
            vec![]
        };
        if of(&d.effects, "run") != at(new, "run") || of(&d.effects, "open") != at(new, "open") {
            bail(format!("新狀態 {new:?}，要做的事卻是 {:?}", d.effects));
        }
        let got_stop = of(&d.effects, "stop");
        if got_stop != want_stop {
            bail(format!("{old:?} → {new:?}，叫停的卻是 {got_stop:?}"));
        }
        // 開了工作、去處換了、按了開始、放棄、改標題、改主線、換目標、底下加了、拿出工作是資料檔那層記的，`decide` 永遠不發。
        if let Some(n) = d.notes.iter().find(|n| {
            matches!(
                n,
                Note::Moved { .. }
                    | Note::Opened
                    | Note::StartPressed
                    | Note::Dropped { .. }
                    | Note::Reopened { .. }
                    | Note::RepickedLater { .. }
                    | Note::Retitled { .. }
                    | Note::StreamChanged { .. }
                    | Note::TypeChanged { .. }
                    | Note::BriefChanged { .. }
                    | Note::DigestJoined { .. }
                    | Note::ChildAdded { .. }
                    | Note::AddRefused { .. }
                    | Note::Attached { .. }
                    | Note::ChildAttached { .. }
                    | Note::Detached { .. }
                    | Note::ChildDetached { .. }
                    | Note::WaitsChanged { .. }
                    | Note::ChildWaitsChanged { .. }
                    | Note::WaitSet { .. }
                    | Note::WaitOver { .. }
                    | Note::ChildPlanPassed { .. }
                    | Note::PlanLookSet { .. }
                    | Note::PlanLookCleared { .. }
                    | Note::QuestionAnswered { .. }
            )
        }) {
            bail(format!("decide 發了資料檔那層才記的歷史 {n:?}"));
        }
        if matches!(new, Status::Halted { .. }) {
            stats.halts += 1;
        }
        if matches!(new, Status::WaitingChildren { open: true, .. }) {
            stats.opens += 1;
        }
        if lost {
            stats.lost += 1;
        }
        if matches!(ev, Event::Cancel)
            || d.notes
                .iter()
                .any(|n| matches!(n, Note::Rejected { to: None, .. }))
        {
            *cancel_ok = true;
        }
        *job = d.job;
    };

    if held {
        let count = 1 + rng.below(2) as u32;
        send(
            Event::AfterCancelled { count },
            &mut job,
            &mut sent,
            &mut cancel_ok,
        );
    }
    for _ in 0..len {
        // 在跑時偶爾被移出本週（停下）；被停掉之後該來的事是開始，亂送的取消也照樣會到。
        if matches!(job.status, Status::Running { .. }) && rng.chance(5) {
            send(Event::Halt, &mut job, &mut sent, &mut cancel_ok);
            continue;
        }
        // 在跑時偶爾工人不見了；連續幾次就會走到停下等你。
        if let Status::Running { run, .. } = job.status
            && rng.chance(8)
        {
            send(Event::Lost { run }, &mut job, &mut sent, &mut cancel_ok);
            continue;
        }
        // 在跑時偶爾撞額度；不計次，不會因此停下。
        if let Status::Running { run, .. } = job.status
            && rng.chance(12)
        {
            send(Event::QuotaHit { run }, &mut job, &mut sent, &mut cancel_ok);
            continue;
        }
        // 在跑時偶爾被另一個 AI 判卡住；同一次進格第二次會停下等你，程式格子不收。
        if let Status::Running { run, .. } = job.status
            && rng.chance(12)
        {
            let found = "x".to_string();
            send(
                Event::Stalled { run, found },
                &mut job,
                &mut sent,
                &mut cancel_ok,
            );
            continue;
        }
        // 在跑時偶爾 AI 問了題，接著答完（中間可能插進別的事，舊編號的答完照樣要被拒）。
        if let Status::Running { run, .. } = job.status
            && rng.chance(12)
        {
            send(
                Event::Asked { run, count: 1 },
                &mut job,
                &mut sent,
                &mut cancel_ok,
            );
            if rng.chance(2) {
                send(Event::Answered { run }, &mut job, &mut sent, &mut cancel_ok);
            }
            continue;
        }
        // 偶爾改選一題，回到隨便一格（多半被拒：在後面的格子、走過合併、狀態不收）。
        if rng.chance(10) {
            let to = rng.below(t.steps.len() as u64 + 1) as usize;
            let note = "改選".to_string();
            send(
                Event::Redo { to, note },
                &mut job,
                &mut sent,
                &mut cancel_ok,
            );
            continue;
        }
        let pick = rng.below(100);
        let ev = match pick {
            0..=59 => due(t, &job, &mut rng, true),
            60..=69 if !sent.is_empty() => {
                Some(sent[rng.below(sent.len() as u64) as usize].clone())
            }
            70..=79 => Some(off_run(&job, &mut rng)),
            80..=94 => Some(random_you(&job, &mut rng)),
            _ if allow_cancel && rng.chance(30) => Some(Event::Cancel),
            _ => due(t, &job, &mut rng, true),
        };
        let ev = ev.unwrap_or(Event::Next);
        send(ev, &mut job, &mut sent, &mut cancel_ok);
    }
    // 你不出手，只送該來的事：一定要停在做完、等你或取消。
    let mut steps = 0;
    while let Some(ev) = due(t, &job, &mut rng, false) {
        steps += 1;
        if steps > FINAL_LIMIT {
            panic!(
                "種子 {seed}、表 {}：只送該來的事 {FINAL_LIMIT} 件還停不下來，停在 {:?}",
                t.name, job.status
            );
        }
        send(ev, &mut job, &mut sent, &mut cancel_ok);
    }
    match &job.status {
        Status::Done => stats.ends[0] += 1,
        Status::WaitingYou { why, .. } => {
            stats.ends[1] += 1;
            stats.whys[why_index(why)] += 1;
        }
        Status::Cancelled => {
            assert!(
                cancel_ok,
                "種子 {seed}、表 {}：沒收過取消卻停在取消\n{sent:#?}",
                t.name
            );
            stats.ends[2] += 1;
        }
        // 開著的子工作格：你沒核准就停在這裡。
        Status::WaitingChildren { open: true, .. } => {}
        other => panic!("種子 {seed}：停在 {other:?}"),
    }
}

#[test]
fn ten_thousand_shuffled_series_keep_the_rules_and_stop() {
    let started = Instant::now();
    let tables = tables();
    let mut stats = Stats::default();
    for seed in 1..=SERIES {
        // 除以 4：表有四份，直接取餘數會跟「每 4 串才送取消」對齊，變成只有同一份表收得到取消。
        let t = &tables[(seed / 4 % tables.len() as u64) as usize];
        series(seed, t, &mut stats);
    }
    let secs = started.elapsed().as_secs_f64();
    println!(
        "跑了 {SERIES} 串（種子 1 到 {SERIES}）、共 {} 件事：收下 {}、拒絕 {}，耗時 {secs:.1} 秒",
        stats.events, stats.accepted, stats.refused
    );
    println!(
        "最後停在：做完 {} 串、等你 {} 串、取消 {} 串；卡在中間 0 串；中途停下 {} 次、工人不見 {} 次、交還 {} 次",
        stats.ends[0], stats.ends[1], stats.ends[2], stats.halts, stats.lost, stats.handed
    );
    let whys: Vec<String> = WHYS
        .iter()
        .zip(stats.whys)
        .map(|(n, c)| format!("{n} {c}"))
        .collect();
    println!("停下等你的原因：{}", whys.join("、"));
    // 擋「產生器壞了、其實什麼都沒測到」。
    assert!(stats.refused > 0 && stats.accepted > 0, "收下或拒絕是 0");
    assert!(stats.halts > 0, "一次都沒停下過");
    assert!(stats.lost > 0, "一次都沒送過工人不見");
    assert!(stats.opens > 0, "一次都沒走進開著的子工作格");
    assert!(stats.asked > 0, "一次都沒收下過問了題");
    assert!(stats.handed > 0, "一次都沒收下過交還");
    assert!(stats.redos > 0, "一次都沒收下過改選");
    assert!(stats.past_merge > 0, "一次都沒在合併走過後送過改選");
    assert!(
        stats.ends.iter().all(|n| *n > 0),
        "三種結局有一種沒出現：{:?}",
        stats.ends
    );
    assert!(
        stats.whys.iter().all(|n| *n > 0),
        "七種停下原因有一種沒出現：{:?}",
        stats.whys
    );
}
