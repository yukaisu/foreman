//! 要不要你出手（`needs_you`）：七種狀態、六種停下原因各一件，逐件比停在哪一格、在等什麼、收哪幾種回應。
//!
//! 邊界：工作是用 `decide` 照一份假表真的走出來的（每送一件事就像資料檔那樣連走到要等外面），
//! 不是手捏的狀態；只有「缺的資料表裡沒宣告」那件是在走出來的工作上手改，因為照表走不出來。
//! 期望的格子序號照格子名字從表裡查，不抄數字。
//! 新增一種狀態或停下原因時，`names!` 產生的 match 先編譯不過；補了一列，名字就在清單裡，
//! 這裡沒有一件走到它就紅。
//! 格式 2 的表另有一份假表，六種關卡標的字（`ask`）與一格沒標的各停一次，比分到的類別與等不等你按開始。
//! 保護不到：讀資料檔、從何時開始等你、經資料檔真的送出收不收（`crates/foreman/tests/store_read_each.rs`）；
//! 回的類別跟畫面格式說明對不對得上（`crates/foreman/tests/needs_you_format.rs`）。
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::too_many_lines)]

use foreman_core::criteria::Locked;
use foreman_core::criteria::Report;
use foreman_core::decide::{ChildSpec, Event, Job, Status, Why, decide, new_job};
use foreman_core::needs_you::{
    Can, FailedHow, GateAsk, GateKind, OpenQuestion, Waiting, YouKind, YouNeed, gate_ask,
    gates_ahead, merge_ahead, needs_you, touches_ui, waiting_start,
};
use foreman_core::table::{ASKS, FactSource, FactType, Table, Value, parse};
use std::collections::{BTreeMap, BTreeSet};

/// 寫計畫（交子工作清單）→ 有 flag 才算 m → 要 m 大於 0 才做 → 關卡 → 開子工作 → 收尾。
const TABLE: &str = r#"format = 1
name = "t"
title = "示範"

[facts.touches_ui]
type = "bool"
given = true

[facts.flag]
type = "bool"
given = true

[facts.m]
type = "int"
set_by = "q"

[[step]]
id = "plan"
kind = "ai"
prompt = "plan.md"

[[step]]
id = "q"
kind = "program"
action = "fake-facts"
sets = ["m"]
when = [{ fact = "flag", op = "eq", value = true }]

[[step]]
id = "need"
kind = "ai"
prompt = "need.md"
when = [{ fact = "m", op = "gt", value = 0 }]

[[step]]
id = "ok"
kind = "gate"
title = "核准"
reject_to = "plan"

[[step]]
id = "kids"
kind = "children"
from = "plan"

[[step]]
id = "wrap"
kind = "ai"
prompt = "wrap.md"
"#;

macro_rules! names {
    ($f:ident, $all:ident, $ty:ty, { $($pat:pat => $name:literal,)+ }) => {
        fn $f(x: &$ty) -> &'static str {
            match x {
                $($pat => $name,)+
            }
        }
        const $all: &[&str] = &[$($name,)+];
    };
}
names!(status_name, STATUS_NAMES, Status, {
    Status::Pending => "等開始",
    Status::Ready { .. } => "該走下一格",
    Status::Running { .. } => "在跑",
    Status::WaitingYou { .. } => "等你",
    Status::WaitingChildren { .. } => "等子工作",
    Status::Halted { .. } => "被停掉",
    Status::Done => "做完",
    Status::Cancelled => "取消",
});
names!(why_name, WHY_NAMES, Why, {
    Why::Gate => "關卡",
    Why::WrapUp => "收尾",
    Why::Failed { .. } => "不過",
    Why::Broken { .. } => "沒做完",
    Why::MissingFact { .. } => "缺資料",
    Why::ChildCancelled { .. } => "子工作被取消",
    Why::AfterCancelled { .. } => "要等的被取消",
});

fn table() -> Table {
    parse(TABLE).unwrap_or_else(|p| panic!("測試裡的表寫錯：{p:#?}"))
}

fn at(t: &Table, id: &str) -> usize {
    t.steps.iter().position(|s| s.id == id).unwrap()
}

fn kid(title: &str) -> ChildSpec {
    ChildSpec {
        table: "code-change".to_string(),
        title: title.to_string(),
        facts: BTreeMap::new(),
    }
}

/// 送一件事，再像資料檔那樣連走到要等外面。
fn send(t: &Table, job: &Job, e: Event) -> Job {
    let mut j = decide(t, job, &e)
        .unwrap_or_else(|r| panic!("{e:?} 被拒：{r:?}"))
        .job;
    while matches!(j.status, Status::Ready { .. }) {
        j = decide(t, &j, &Event::Next).unwrap().job;
    }
    j
}

fn run(j: &Job) -> u64 {
    j.status.run().unwrap()
}

fn passed(run: u64, facts: &[(&str, Value)], children: Option<Vec<ChildSpec>>) -> Event {
    Event::Passed {
        run,
        facts: facts
            .iter()
            .map(|(k, v)| (k.to_string(), v.clone()))
            .collect(),
        children,
        report: Report::default(),
    }
}

/// 開一件工作；`flag` 決定第 1 格算不算 m。
fn opened(t: &Table, flag: bool) -> Job {
    let given = BTreeMap::from([
        ("touches_ui".to_string(), Value::Bool(true)),
        ("flag".to_string(), Value::Bool(flag)),
    ]);
    new_job(t, given).unwrap()
}

/// 開好、開始，停在第 0 格在跑。
fn running(t: &Table, flag: bool) -> Job {
    send(t, &opened(t, flag), Event::Start)
}

/// 計畫過了、m 算出 1、need 也過了，停在關卡。
fn at_gate(t: &Table) -> Job {
    let j = running(t, true);
    let j = send(t, &j, passed(run(&j), &[], Some(vec![kid("一")])));
    let j = send(t, &j, passed(run(&j), &[("m", Value::Int(1))], None));
    send(t, &j, passed(run(&j), &[], None))
}

struct Case {
    name: &'static str,
    job: Job,
    open: Vec<OpenQuestion>,
    want: Option<YouNeed>,
}

fn cases(t: &Table) -> Vec<Case> {
    let mut out = Vec::new();
    let mut case = |name, job: Job, open, want| {
        out.push(Case {
            name,
            job,
            open,
            want,
        })
    };

    let j = opened(t, true);
    case("等開始", j, vec![], None);

    let j = decide(t, &opened(t, true), &Event::Start).unwrap().job;
    case("該走下一格", j, vec![], None);

    let j = running(t, true);
    case("在跑、沒有題", j, vec![], None);

    let j = running(t, true);
    let r = run(&j);
    let open = vec![
        OpenQuestion { id: 7, run: r },
        OpenQuestion { id: 3, run: r },
    ];
    let want = YouNeed {
        step: at(t, "plan"),
        waiting: Waiting::Choose {
            questions: vec![7, 3],
        },
        can: vec![],
    };
    case("在跑、這次執行有題", j, open, Some(want));

    // 停在關卡後退回、再跑：上一次執行問的題還沒答，不算這次的。
    let g = at_gate(t);
    let j = send(
        t,
        &g,
        Event::Reject {
            run: run(&g),
            note: "重寫".to_string(),
        },
    );
    let old = vec![OpenQuestion { id: 9, run: 1 }];
    assert_ne!(run(&j), 1, "示範工作退回後編號應該換過");
    case("在跑、只有舊執行的題", j, old, None);

    let g = at_gate(t);
    assert!(!waiting_start(t, &g), "格式 1 的關卡不會是等你按開始");
    let want = YouNeed {
        step: at(t, "ok"),
        waiting: Waiting::GateUnknown,
        can: vec![Can::Approve, Can::Reject],
    };
    case("等你：關卡", g, vec![], Some(want));

    let j = running(t, true);
    let j = send(
        t,
        &j,
        Event::Failed {
            run: run(&j),
            reason: "測試沒過".to_string(),
        },
    );
    let want = YouNeed {
        step: at(t, "plan"),
        waiting: Waiting::Failed {
            how: FailedHow::NotPassed,
            raw: "測試沒過".to_string(),
        },
        can: vec![Can::Retry],
    };
    case("等你：不過", j, vec![], Some(want));

    let j = running(t, true);
    let j = send(
        t,
        &j,
        Event::Broken {
            run: run(&j),
            reason: "逾時".to_string(),
        },
    );
    let want = YouNeed {
        step: at(t, "plan"),
        waiting: Waiting::Failed {
            how: FailedHow::NotFinished,
            raw: "逾時".to_string(),
        },
        can: vec![Can::Retry],
    };
    case("等你：沒做完", j, vec![], Some(want));

    // flag 是 false：算 m 的格子被跳過，need 那格缺 m。
    let j = running(t, false);
    let j = send(t, &j, passed(run(&j), &[], Some(vec![kid("一")])));
    let want = YouNeed {
        step: at(t, "need"),
        waiting: Waiting::MissingFact {
            fact: "m".to_string(),
            ty: Some(FactType::Int),
        },
        can: vec![Can::GiveFact],
    };
    case("等你：缺資料", j.clone(), vec![], Some(want));

    // 照表走不出來，只有手改過的工作會這樣：缺的資料表裡沒宣告。照樣回補資料、型別 None，不試補資料。
    let mut j = j;
    let Status::WaitingYou { step, run: r, .. } = j.status else {
        unreachable!()
    };
    j.status = Status::WaitingYou {
        step,
        run: r,
        why: Why::MissingFact {
            fact: "nope".to_string(),
        },
    };
    let want = YouNeed {
        step: at(t, "need"),
        waiting: Waiting::MissingFact {
            fact: "nope".to_string(),
            ty: None,
        },
        can: vec![],
    };
    case("等你：缺的資料表裡沒宣告", j, vec![], Some(want));

    let g = at_gate(t);
    let j = send(t, &g, Event::Approve { run: run(&g) });
    case("等子工作", j.clone(), vec![], None);

    let k = send(
        t,
        &j,
        Event::ChildrenDone {
            run: run(&j),
            cancelled: 2,
        },
    );
    let want = YouNeed {
        step: at(t, "kids"),
        waiting: Waiting::ChildCancelled { count: 2 },
        can: vec![Can::Approve],
    };
    case("等你：子工作被取消", k, vec![], Some(want));

    let j = send(
        t,
        &j,
        Event::ChildrenDone {
            run: run(&j),
            cancelled: 0,
        },
    );
    let j = send(t, &j, passed(run(&j), &[], None));
    let done_run = j.last_run;
    // 做完的工作就算還有沒答的題（不會發生，但資料檔擋不住）也不等你。
    case(
        "做完",
        j,
        vec![OpenQuestion {
            id: 1,
            run: done_run,
        }],
        None,
    );

    // 開始前要等的有兩件被取消：停在第 0 格等你，核准＝現在開始；歸「其他」。
    let j = send(t, &opened(t, true), Event::AfterCancelled { count: 2 });
    let want = YouNeed {
        step: 0,
        waiting: Waiting::AfterCancelled { count: 2 },
        can: vec![Can::Approve],
    };
    case("等你：要等的被取消", j, vec![], Some(want));

    let j = send(t, &running(t, true), Event::Cancel);
    case("取消", j, vec![], None);

    // 做到一半被移出本週：畫面上是還沒開始，不是等你；停下前那次執行問的題也不算。
    let j = running(t, true);
    let r = run(&j);
    let j = send(t, &j, Event::Halt);
    case("被停掉", j, vec![OpenQuestion { id: 4, run: r }], None);

    // 停在收尾：剩下的事集中談，這件工作不算等你（這裡的表是格式 1，狀態直接擺）。
    let mut j = at_gate(t);
    if let Status::WaitingYou { why, .. } = &mut j.status {
        *why = Why::WrapUp;
    }
    case("停在收尾", j, vec![], None);

    out
}

#[test]
fn every_status_and_stop_reason_has_an_answer() {
    let t = table();
    let mut statuses = BTreeSet::new();
    let mut whys = BTreeSet::new();
    for c in cases(&t) {
        statuses.insert(status_name(&c.job.status));
        if let Status::WaitingYou { why, .. } = &c.job.status {
            whys.insert(why_name(why));
        }
        let got = needs_you(&t, &c.job, &c.open, false);
        assert_eq!(got, c.want, "「{}」答錯（狀態 {:?}）", c.name, c.job.status);
    }
    let missing: Vec<_> = STATUS_NAMES
        .iter()
        .filter(|n| !statuses.contains(*n))
        .collect();
    assert!(missing.is_empty(), "這幾種狀態沒有一件：{missing:?}");
    let missing: Vec<_> = WHY_NAMES.iter().filter(|n| !whys.contains(*n)).collect();
    assert!(missing.is_empty(), "這幾種停下原因沒有一件：{missing:?}");
}

/// 「收哪幾種」照 `decide` 試：說收的，真的送一定收；說不收的，真的送一定拒絕。
/// 送的值跟函式試的不一樣（退回寫原因、補資料補真的值），證明試的結果不看這些內容。
#[test]
fn can_matches_what_decide_accepts() {
    let t = table();
    for c in cases(&t) {
        let Some(need) = needs_you(&t, &c.job, &c.open, false) else {
            continue;
        };
        let r = run(&c.job);
        let tries = [
            (Can::Approve, Event::Approve { run: r }),
            (
                Can::Reject,
                Event::Reject {
                    run: r,
                    note: "不對，重寫".to_string(),
                },
            ),
            (Can::Retry, Event::Retry { run: r }),
            (
                Can::GiveFact,
                Event::GiveFact {
                    run: r,
                    fact: "m".to_string(),
                    value: Value::Int(5),
                },
            ),
        ];
        for (can, e) in tries {
            let accepted = decide(&t, &c.job, &e).is_ok();
            assert_eq!(
                need.can.contains(&can),
                accepted,
                "「{}」的 {can:?}：函式說 {}，decide {}",
                c.name,
                need.can.contains(&can),
                if accepted { "收" } else { "不收" }
            );
        }
    }
}

#[test]
fn kind_other_and_blocks_ai_follow_what_it_waits_for() {
    let need = |waiting| YouNeed {
        step: 0,
        waiting,
        can: vec![],
    };
    let rows = [
        (
            Waiting::Choose { questions: vec![1] },
            YouKind::Choose,
            None,
        ),
        (
            Waiting::MissingFact {
                fact: "m".to_string(),
                ty: Some(FactType::Int),
            },
            YouKind::MissingFact,
            None,
        ),
        (
            Waiting::ChildCancelled { count: 1 },
            YouKind::ChildCancelled,
            None,
        ),
        (
            Waiting::Failed {
                how: FailedHow::NotPassed,
                raw: String::new(),
            },
            YouKind::Failed,
            None,
        ),
        (Waiting::GateUnknown, YouKind::Other, Some("gate_unknown")),
        (
            Waiting::AfterCancelled { count: 1 },
            YouKind::Other,
            Some("after_cancelled"),
        ),
    ];
    for (waiting, kind, other) in rows {
        let n = need(waiting);
        assert_eq!(n.kind(), kind, "{:?}", n.waiting);
        assert_eq!(n.other(), other, "{:?}", n.waiting);
        assert!(n.blocks_ai(), "{:?} 應該擋 AI", n.waiting);
    }
    let done = need(Waiting::AllDone);
    assert_eq!((done.kind(), done.other()), (YouKind::AllDone, None));
    // 關卡標了種類：同名類別，只有合併不擋 AI。
    let gates = [
        (GateKind::ConfirmDirection, YouKind::ConfirmDirection, true),
        (GateKind::ApprovePlan, YouKind::ApprovePlan, true),
        (GateKind::Mockup, YouKind::Mockup, true),
        (GateKind::FirstTake, YouKind::FirstTake, true),
        (GateKind::Merge, YouKind::Merge, false),
        (GateKind::ConfirmStart, YouKind::ConfirmStart, true),
        (GateKind::OverSize, YouKind::Scope, true),
        (GateKind::Outside, YouKind::Scope, true),
        (GateKind::CiFiles, YouKind::CiFiles, true),
        (GateKind::Conclusion, YouKind::Conclusion, true),
    ];
    for (g, kind, blocks) in gates {
        let n = need(Waiting::Gate { kind: g });
        assert_eq!(n.kind(), kind, "{g:?}");
        assert_eq!(n.other(), None, "{g:?}");
        assert_eq!(n.blocks_ai(), blocks, "{g:?}");
    }
    assert_eq!(FailedHow::NotPassed.code(), "not_passed");
    assert_eq!(FailedHow::NotFinished.code(), "not_finished");
}

#[test]
fn touches_ui_reads_the_fact_by_its_name() {
    let t = table();
    let mut j = opened(&t, true);
    assert_eq!(touches_ui(&j), Some(true));
    j.facts.insert("touches_ui".to_string(), Value::Bool(false));
    assert_eq!(touches_ui(&j), Some(false));
    j.facts.remove("touches_ui");
    assert_eq!(touches_ui(&j), None, "表沒宣告這項資料時給 None");
}

/// 正式的改程式步驟表真的宣告了這裡讀的那項資料：名字各寫各的時，真的工作一直是「還不知道」，按鈕的字就挑錯。
#[test]
fn the_real_table_declares_what_touches_ui_reads() {
    let path = concat!(env!("CARGO_MANIFEST_DIR"), "/../../tables/code-change.toml");
    let t = parse(&std::fs::read_to_string(path).unwrap()).unwrap();
    let ty = t.facts.get("touches_ui").map(|f| f.ty);
    assert_eq!(ty, Some(FactType::Bool), "正式的表沒宣告 touches_ui");
    for on in [true, false] {
        let given = BTreeMap::from([
            ("touches_ui".to_string(), Value::Bool(on)),
            ("risk".to_string(), Value::Str("low".to_string())),
        ]);
        assert_eq!(touches_ui(&new_job(&t, given).unwrap()), Some(on));
    }
}

/// 格式 2：每種 `ask` 一關，加一關沒寫 `ask` 的；進度段與這裡無關，只標一格讓表像真的。
const TABLE2: &str = r#"format = 2
name = "t2"
title = "關卡分種類"

[[step]]
id = "dir"
kind = "gate"
title = "方向"
ask = "confirm_direction"
progress = "plan"

[[step]]
id = "plan"
kind = "ai"
prompt = "plan.md"

[[step]]
id = "approve"
kind = "gate"
title = "核准計畫"
ask = "approve_plan"
reject_to = "plan"

[[step]]
id = "mock"
kind = "gate"
title = "示意圖"
ask = "mockup"

[[step]]
id = "start"
kind = "gate"
title = "等你按開始"
ask = "start"

[[step]]
id = "first"
kind = "gate"
title = "初步看法"
ask = "first_take"

[[step]]
id = "plain"
kind = "gate"
title = "沒標種類"

[[step]]
id = "merge"
kind = "gate"
title = "合併"
ask = "merge"
"#;

/// 照格式 2 的表從頭走到底：跑的格子都過、關卡都核准，回每次停在關卡時的格子名與工作。
fn gate_stops(t: &Table) -> Vec<(String, Job)> {
    let mut j = send(t, &new_job(t, BTreeMap::new()).unwrap(), Event::Start);
    let mut out = Vec::new();
    loop {
        match &j.status {
            Status::WaitingYou {
                step,
                why: Why::Gate,
                ..
            } => {
                out.push((t.steps[*step].id.clone(), j.clone()));
                j = send(t, &j, Event::Approve { run: run(&j) });
            }
            Status::Running { .. } => j = send(t, &j, passed(run(&j), &[], None)),
            Status::Done => return out,
            other => panic!("走到意外的狀態 {other:?}"),
        }
    }
}

/// 一關期望的答案：格子名、等你類別與擋不擋 AI（`None` 是不等你）、等不等你按開始、`other`。
type Want = (
    &'static str,
    Option<(YouKind, bool)>,
    bool,
    Option<&'static str>,
);

#[test]
fn format_2_gates_split_by_what_they_ask() {
    let t = parse(TABLE2).unwrap_or_else(|p| panic!("測試裡的表寫錯：{p:#?}"));
    let want: [Want; 7] = [
        ("dir", Some((YouKind::ConfirmDirection, true)), false, None),
        ("approve", Some((YouKind::ApprovePlan, true)), false, None),
        ("mock", Some((YouKind::Mockup, true)), false, None),
        ("start", None, true, None),
        ("first", Some((YouKind::FirstTake, true)), false, None),
        (
            "plain",
            Some((YouKind::Other, true)),
            false,
            Some("gate_unknown"),
        ),
        ("merge", Some((YouKind::Merge, false)), false, None),
    ];
    let stops = gate_stops(&t);
    assert_eq!(
        stops.len(),
        7,
        "七關都該停一次：{:?}",
        stops.iter().map(|s| &s.0).collect::<Vec<_>>()
    );
    for ((id, job), (want_id, you, start, other)) in stops.iter().zip(want) {
        assert_eq!(id, want_id);
        let got = needs_you(&t, job, &[], false);
        assert_eq!(
            got.as_ref().map(|n| (n.kind(), n.blocks_ai())),
            you,
            "「{id}」分錯"
        );
        assert_eq!(
            got.as_ref()
                .and_then(foreman_core::needs_you::YouNeed::other),
            other,
            "「{id}」"
        );
        if let Some(n) = &got {
            assert_eq!(
                n.can,
                vec![Can::Approve, Can::Reject],
                "「{id}」收的回應不該變"
            );
        }
        assert_eq!(waiting_start(&t, job), start, "「{id}」等不等你按開始");
    }
}

/// 格式 8 的三種關卡都算等你；各收哪幾種回應：開始前那關兩種都收，改太多行只收核准，改到不能改的地方都不收。
#[test]
fn format_8_gates_wait_for_you_and_limit_what_they_take() {
    let want: [(&str, YouKind, &[Can]); 3] = [
        (
            "confirm_start",
            YouKind::ConfirmStart,
            &[Can::Approve, Can::Reject],
        ),
        ("over_size", YouKind::Scope, &[Can::Approve]),
        ("outside", YouKind::Scope, &[]),
    ];
    for (ask, kind, can) in want {
        let text = format!(
            "format = 8\nname = \"t\"\ntitle = \"示範\"\n\
             [[step]]\nid = \"g\"\nkind = \"gate\"\ntitle = \"關卡\"\nask = \"{ask}\"\n"
        );
        let t = parse(&text).unwrap();
        let j = send(&t, &new_job(&t, BTreeMap::new()).unwrap(), Event::Start);
        let n = needs_you(&t, &j, &[], false).unwrap_or_else(|| panic!("{ask} 沒算成等你"));
        assert_eq!((n.kind(), n.blocks_ai()), (kind, true), "{ask}");
        assert_eq!(n.can, can, "{ask}");
        assert!(!waiting_start(&t, &j), "{ask}");
    }
}

/// `ask` 准寫的每個字都有對應；漏寫一個會落到「沒標」。
#[test]
fn every_ask_word_has_a_meaning() {
    for w in ASKS {
        assert_ne!(gate_ask(Some(w)), GateAsk::Unknown, "「{w}」沒有對應");
    }
    assert_eq!(gate_ask(None), GateAsk::Unknown);
    assert_eq!(gate_ask(Some("start")), GateAsk::Start);
    assert_eq!(gate_ask(Some("wrap_up")), GateAsk::WrapUp);
}

/// 〔做到好〕的確認句要講後面還有哪幾關、那顆畫不畫看合併那關還在不在前面：兩份正式步驟表，從還沒開始到收尾各停法一列。
/// 關卡的條件已經知道不成立的（不改畫面、風險低）不講；還不知道的照講。
#[test]
fn what_is_still_ahead_follows_the_real_tables() {
    let read = |name: &str| {
        let path = format!("{}/../../tables/{name}.toml", env!("CARGO_MANIFEST_DIR"));
        parse(&std::fs::read_to_string(path).unwrap()).unwrap()
    };
    let (full, small) = (read("code-change"), read("small-fix"));
    let (dir, mock, plan) = ("confirm_direction", "mockup", "approve_plan");
    // 開工作時一定要給的先隨便給，再清掉：每列自己寫已經有哪些資料。
    let fresh = |t: &Table| {
        let given = |ty| match ty {
            FactType::Bool => Value::Bool(true),
            FactType::Int => Value::Int(0),
            FactType::String => Value::Str("high".to_string()),
        };
        let facts = t.facts.iter();
        let must = facts.filter(|(_, f)| f.source == FactSource::Given);
        let given = must.map(|(k, f)| (k.clone(), given(f.ty))).collect();
        let mut job = new_job(t, given).unwrap();
        job.facts.clear();
        job
    };
    // （表, 停在或在跑哪一格；空的是還沒開始, 已經有的資料, 後面還有哪幾關, 合併還在前面）
    type Row<'a> = (
        &'a Table,
        &'a str,
        &'a [(&'a str, Value)],
        &'a [&'a str],
        bool,
    );
    let no_ui: &[(&str, Value)] = &[("touches_ui", Value::Bool(false))];
    let low: &[(&str, Value)] = &[
        ("touches_ui", Value::Bool(true)),
        ("risk", Value::Str("low".to_string())),
    ];
    let high: &[(&str, Value)] = &[("risk", Value::Str("high".to_string()))];
    let (draw, no_draw): (&[_], &[_]) = (
        &[("needs_mockup", Value::Bool(true))],
        &[("needs_mockup", Value::Bool(false))],
    );
    let rows: &[Row] = &[
        (&full, "", &[], &[dir, mock, plan], true),
        (&full, "confirm-ok", &[], &[dir, mock, plan], true),
        (&full, "confirm-ok", no_ui, &[dir, plan], true),
        (&full, "confirm-ok", low, &[dir, mock], true),
        (&full, "mockup", &[], &[mock, plan], true),
        (&full, "approve-mockup", high, &[mock, plan], true),
        (&full, "approve-plan", &[], &[plan], true),
        (&full, "implement", &[], &[], true),
        (&full, "wait-ci", &[], &[], true),
        (&full, "approve-merge", &[], &[], false),
        (&full, "merge", &[], &[], false),
        (&full, "wrap-up", &[], &[], false),
        (&small, "", &[], &["confirm_start", mock], true),
        (&small, "start-ok", draw, &["confirm_start", mock], true),
        (&small, "start-ok", no_draw, &["confirm_start"], true),
        (&small, "mockup-ok", draw, &[mock], true),
        (&small, "over-size", &[], &[], true),
        (&small, "approve-merge", &[], &[], false),
    ];
    for (t, id, facts, want, merge) in rows {
        let mut job = fresh(t);
        for (k, v) in *facts {
            job.facts.insert(k.to_string(), v.clone());
        }
        // 只看停在哪一格與資料，狀態直接擺；停著、在跑、排著馬上要跑、被停掉四種講的關卡一樣。
        let step = if id.is_empty() { None } else { Some(at(t, id)) };
        let states = match step {
            None => vec![Status::Pending],
            Some(step) => vec![
                Status::WaitingYou {
                    step,
                    run: 1,
                    why: Why::Gate,
                },
                Status::Running { step, run: 1 },
                Status::Halted { step },
            ],
        };
        for status in states {
            job.status = status;
            assert_eq!(gates_ahead(t, &job), *want, "{} {id} {facts:?}", t.name);
            assert_eq!(merge_ahead(t, &job.status), *merge, "{} {id}", t.name);
        }
    }
    // 有兩個合併關的表：停在第一個就算到了，不往後看第二個。
    let mut twice = full.clone();
    twice
        .steps
        .push(full.steps[at(&full, "approve-merge")].clone());
    let step = at(&twice, "approve-merge");
    let why = Why::Gate;
    assert!(!merge_ahead(
        &twice,
        &Status::WaitingYou { step, run: 1, why }
    ));
    // 排著馬上要跑合併那關：還沒到，算在前面；做完、取消的兩樣都沒有。
    let step = at(&full, "approve-merge");
    assert!(merge_ahead(&full, &Status::Ready { step }));
    for status in [Status::Done, Status::Cancelled] {
        assert!(!merge_ahead(&full, &status));
        let mut job = fresh(&full);
        job.status = status;
        assert!(gates_ahead(&full, &job).is_empty());
    }
}

/// 核准過完成條件之後，後面那關換一個代號（做到好、風險低都不代過）：重寫中的計畫還沒交、看不出會不會變，先列；
/// 停在那一關時看真的變了沒。風險低平常會跳過，條件變了一樣列。
#[test]
fn a_changed_plan_is_told_apart_from_a_plain_approval() {
    let path = format!(
        "{}/../../tables/code-change.toml",
        env!("CARGO_MANIFEST_DIR")
    );
    let t = parse(&std::fs::read_to_string(path).unwrap()).unwrap();
    let step = |id: &str| t.steps.iter().position(|s| s.id == id).unwrap();
    let list = |s: &str| vec![s.to_string()];
    let gate = |id| Status::WaitingYou {
        step: step(id),
        run: 1,
        why: Why::Gate,
    };
    let writing = Status::Running {
        step: step("plan"),
        run: 1,
    };
    for risk in ["low", "high"] {
        let given = BTreeMap::from([
            ("touches_ui".to_string(), Value::Bool(false)),
            ("risk".to_string(), Value::Str(risk.to_string())),
        ]);
        let mut job = new_job(&t, given).unwrap();
        let version = 1;
        let mut ahead = |status: &Status, locked: bool, draft: Option<&str>| {
            job.status = status.clone();
            job.criteria.locked = locked.then(|| Locked {
                version,
                items: list("甲"),
            });
            job.criteria.draft = draft.map(list);
            gates_ahead(&t, &job)
        };
        let plain: &[&str] = if risk == "low" {
            &[]
        } else {
            &["approve_plan"]
        };
        let changed = ["approve_plan_changed"];
        assert_eq!(ahead(&writing, false, None), plain, "{risk} 第一次寫");
        assert_eq!(ahead(&writing, true, None), changed, "{risk} 正在重寫");
        let at = gate("approve-plan");
        assert_eq!(ahead(&at, true, Some("乙")), changed, "{risk} 變了");
        assert_eq!(ahead(&at, true, None), plain, "{risk} 沒變");
        let after = Status::Running {
            step: step("implement"),
            run: 1,
        };
        assert!(ahead(&after, true, None).is_empty(), "{risk} 已經過了");
    }
}

/// 只有停在開著的子工作格、而且底下全部結束才等你；照清單一次開完的會自己往下走，全部結束也不等你。
/// 收的剛好只有核准，跟真的送一樣；不擋 AI（所以晚點提醒選得了「有新動靜再說」）。
#[test]
fn all_done_waits_for_you_only_on_an_open_step() {
    let open = parse(
        "format = 12\nname = \"lead\"\ntitle = \"統籌\"\n\n[[step]]\nid = \"run\"\nkind = \"children\"\nopen = true\n",
    )
    .unwrap();
    let lead = send(
        &open,
        &new_job(&open, BTreeMap::new()).unwrap(),
        Event::Start,
    );
    assert_eq!(needs_you(&open, &lead, &[], false), None);
    let need = needs_you(&open, &lead, &[], true).unwrap();
    let want = YouNeed {
        step: 0,
        waiting: Waiting::AllDone,
        can: vec![Can::Approve],
    };
    assert_eq!(need, want);
    assert!(!need.blocks_ai());

    let t = table();
    let g = at_gate(&t);
    let listed = send(&t, &g, Event::Approve { run: run(&g) });
    assert!(matches!(listed.status, Status::WaitingChildren { .. }));
    for all_done in [false, true] {
        assert_eq!(needs_you(&t, &listed, &[], all_done), None, "{all_done}");
    }
    // 別的狀態不看這個。
    assert_eq!(needs_you(&t, &running(&t, true), &[], true), None);
}
