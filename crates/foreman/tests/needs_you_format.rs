//! 要不要你出手（`foreman_core::needs_you`）回的答案，跟畫面格式說明（`web/format/README.md`）對得上。
//!
//! 對照表「現在拿得出嗎」以「有」開頭的每一列，不是在這裡的造法表（`MADE`）裡，就是在附理由的
//! 「不歸這支函式管」清單（`NOT_MINE`）裡，兩邊都沒有就紅：說明多一列寫「有」、程式沒跟上，這裡先知道。
//! 造法表每一列照那列的條件走出一件（或幾件）工作，比 `you.kind`、`other`、擋 AI 三格；
//! 每件帶自己走的表：關卡標種類那六列用格式 2 的假表，其他用格式 1 的。
//! 另比等不等你按開始（畫面 `approved_waiting_start`）：只有「關卡標等你按開始」那列是 true。
//! `YouKind::ALL` 的代號與順序要等於說明 `you.kind` 那張表扣掉只用來排位置的 `revision`。
//!
//! 邊界：工作用 `decide` 照一份假表真的走出來，不經資料檔；`you` 只組函式負責的三格。
//! 保護不到：讀不回來那一列（由讀資料檔那層產生，`store_read_each.rs` 驗）；看去處的那幾列與
//! 去處、`state` 兩格（函式不看去處，組畫面那層的事），都列在 `NOT_MINE`。
#![allow(clippy::unwrap_used, clippy::expect_used)]

mod web_common;

use foreman_core::criteria::Report;
use foreman_core::decide::{ChildSpec, Event, Job, Status, decide, new_job};
use foreman_core::needs_you::{OpenQuestion, YouKind, needs_you, waiting_start};
use foreman_core::table::{Table, Value, parse};
use serde_json::{Value as Json, json};
use std::collections::BTreeMap;
use web_common::{blocks_matches, cell_matches, doc, mapping_rows, table};

/// 對照表寫「有」、但不歸這支函式管的列，各附理由。
const NOT_MINE: [(&str, &str); 10] = [
    (
        "`waiting_you`＋`failed`／`broken`，另一個 AI 還在查、查完可能由程式自己處理、還沒過最晚",
        "要讀查原因那一列與時間，是讀資料檔那層判的（`store/checkup.rs` 的 `hidden_until`，`checkup_hide.rs` 驗）",
    ),
    (
        "放著等（`card.wait` 有值，任何還沒結束的狀態）",
        "看的是有沒有 `waits` 那一列，函式只看狀態；web_waits.rs 驗",
    ),
    (
        "讀不回來：`BadSnapshot`、`NoSuchSnapshot`、`BadState`",
        "由讀資料檔那層產生（函式拿不到讀不回來的工作），store_read_each.rs 驗",
    ),
    ("`cancelled`", "看的是去處，函式不看去處"),
    ("不在本週（任何狀態）", "看的是去處，函式不看去處"),
    (
        "本週、這次進本週後沒按過開始（任何狀態；做到一半被移出本週的 `halted` 一定在這列或上一列）",
        "看的是去處與按過開始沒，函式不看這兩樣",
    ),
    (
        "任一種等你＋晚點提醒",
        "晚點提醒不在工作狀態裡，組畫面資料那層看，web_fixtures_store.rs 驗",
    ),
    (
        "`running`，被額度、叫 AI 前的檢查或排隊擋住（`ai.blocked` 有值）",
        "看的是起 AI 前那幾關（帳號停了沒、7 天那道擋），組畫面資料那層看，web_data.rs 驗",
    ),
    (
        "`running`，做事的 AI 已經不在",
        "看的是工人在不在，組畫面資料那層看，web_fixtures_store.rs 驗",
    ),
    (
        "`waiting_children`，統籌工作底下至少一件、全部結束了",
        "全部結束了沒由讀資料檔那層算好才給函式，lead_done.rs 與 web_fixtures_store.rs 驗",
    ),
];

/// 寫計畫（交子工作清單）→ 有 flag 才算 m → 要 m 大於 0 才做 → 關卡 → 開子工作 → 收尾。
const TABLE: &str = r#"format = 1
name = "t"
title = "示範"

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
"#;

/// 關卡標了十一種 `ask`，一關一種；照順序核准走得到每一關（最後那關不收核准）。
const TABLE2: &str = r#"format = 17
name = "t2"
title = "關卡分種類"

[facts.ci_files]
type = "string"
given = true

[[step]]
id = "confirm-direction"
kind = "gate"
title = "方向"
ask = "confirm_direction"

[[step]]
id = "approve-plan"
kind = "gate"
title = "核准計畫"
ask = "approve_plan"

[[step]]
id = "mockup"
kind = "gate"
title = "示意圖"
ask = "mockup"

[[step]]
id = "start"
kind = "gate"
title = "等你按開始"
ask = "start"

[[step]]
id = "first-take"
kind = "gate"
title = "初步看法"
ask = "first_take"

[[step]]
id = "conclude"
kind = "ai"
prompt = "conclude.md"
gives = ["handoff"]

[[step]]
id = "see"
kind = "gate"
title = "看結論"
ask = "conclusion"
reject_to = "conclude"

[[step]]
id = "merge"
kind = "gate"
title = "合併"
ask = "merge"

[[step]]
id = "confirm-start"
kind = "gate"
title = "開始"
ask = "confirm_start"

[[step]]
id = "over-size"
kind = "gate"
title = "改超過 150 行"
ask = "over_size"

[[step]]
id = "ci-ok"
kind = "gate"
title = "推上去前看一眼"
ask = "ci_files"

[[step]]
id = "outside"
kind = "gate"
title = "改到小修不能改的地方"
ask = "outside"
"#;

/// 格式 7：交剩下的事，再停在收尾關卡。
const TABLE7: &str = r#"format = 7
name = "t7"
title = "收尾"

[[step]]
id = "handoff"
kind = "ai"
prompt = "handoff.md"
gives = ["leftovers"]

[[step]]
id = "wrap-up"
kind = "gate"
title = "收尾"
ask = "wrap_up"
"#;

/// 送一件事，再像資料檔那樣連走到要等外面。
fn send(t: &Table, job: &Job, e: Event) -> Job {
    let mut j = decide(t, job, &e).unwrap().job;
    while matches!(j.status, Status::Ready { .. }) {
        j = decide(t, &j, &Event::Next).unwrap().job;
    }
    j
}

fn run(j: &Job) -> u64 {
    j.status.run().unwrap()
}

fn passed(run: u64, facts: &[(&str, Value)], kids: bool) -> Event {
    let kid = ChildSpec {
        table: "code-change".to_string(),
        title: "一".to_string(),
        facts: BTreeMap::new(),
    };
    Event::Passed {
        run,
        facts: facts
            .iter()
            .map(|(k, v)| (k.to_string(), v.clone()))
            .collect(),
        children: kids.then(|| vec![kid]),
        report: Report::default(),
    }
}

fn running(t: &Table, flag: bool) -> Job {
    let given = BTreeMap::from([("flag".to_string(), Value::Bool(flag))]);
    send(t, &new_job(t, given).unwrap(), Event::Start)
}

fn at_gate(t: &Table) -> Job {
    let j = running(t, true);
    let j = send(t, &j, passed(run(&j), &[], true));
    let j = send(t, &j, passed(run(&j), &[("m", Value::Int(1))], false));
    send(t, &j, passed(run(&j), &[], false))
}

fn waiting_children(t: &Table) -> Job {
    let g = at_gate(t);
    send(t, &g, Event::Approve { run: run(&g) })
}

/// 一件工作、它走的表、還沒答的題。
type Made<'a> = (&'a Table, Job, Vec<OpenQuestion>);

/// 一關一種的那張表停在格子名 `id` 那關的工作（前面的關卡都核准，寫結論那格交完）。
fn at_gate2(t2: &Table, id: &str) -> Job {
    let given = BTreeMap::from([("ci_files".to_string(), Value::Str("ab".to_string()))]);
    let mut j = send(t2, &new_job(t2, given).unwrap(), Event::Start);
    loop {
        if matches!(j.status, Status::Running { .. }) {
            j = send(t2, &j, passed(run(&j), &[], false));
        }
        let Status::WaitingYou { step, .. } = j.status else {
            panic!("一關一種的那張表走到不是關卡的地方：{:?}", j.status);
        };
        if t2.steps[step].id == id {
            return j;
        }
        j = send(t2, &j, Event::Approve { run: run(&j) });
    }
}

/// 格式 7 的表停在收尾的工作。
fn at_wrap_up(t7: &Table) -> Job {
    let j = send(t7, &new_job(t7, BTreeMap::new()).unwrap(), Event::Start);
    send(t7, &j, passed(run(&j), &[], false))
}

/// 對照表「foreman 內部」那格 → 照那個條件走出來的工作（可以好幾件，每件都要對得上那一列）。
fn made<'a>(t: &'a Table, t2: &'a Table, t7: &'a Table) -> Vec<(&'static str, Vec<Made<'a>>)> {
    let gate = |id: &str| vec![(t2, at_gate2(t2, id), Vec::new())];
    let mut out: Vec<(&'static str, Vec<Made<'a>>)> = made1(t)
        .into_iter()
        .map(|(name, jobs)| (name, jobs.into_iter().map(|(j, o)| (t, j, o)).collect()))
        .collect();
    out.extend([
        (
            "`waiting_you`＋`gate`，關卡標核准計畫",
            gate("approve-plan"),
        ),
        ("`waiting_you`＋`gate`，關卡標看示意圖", gate("mockup")),
        (
            "`waiting_you`＋`gate`，關卡標看 AI 的回覆",
            gate("first-take"),
        ),
        ("`waiting_you`＋`gate`，關卡標看結論", gate("see")),
        ("`waiting_you`＋`gate`，關卡標合併", gate("merge")),
        (
            "`waiting_you`＋`gate`，關卡標等你按開始（`approved_waiting_start` 是 true）",
            gate("start"),
        ),
        (
            "`waiting_you`＋`gate`，關卡標方向確認",
            gate("confirm-direction"),
        ),
        (
            "`waiting_you`＋`gate`，關卡標小修等你按開始",
            gate("confirm-start"),
        ),
        ("`waiting_you`＋`gate`，關卡標改太多行", gate("over-size")),
        (
            "`waiting_you`＋`gate`，關卡標改到小修不能改的地方",
            gate("outside"),
        ),
        (
            "`waiting_you`＋`gate`，關卡標推上去前看 `.github/` 的改動",
            gate("ci-ok"),
        ),
        (
            "`waiting_you`＋`wrap_up`，關卡標收尾",
            vec![(t7, at_wrap_up(t7), Vec::new())],
        ),
    ]);
    out
}

/// 格式 1 的表走出來的一件工作與還沒答的題。
type Made1 = (Job, Vec<OpenQuestion>);

/// 只用格式 1 的表造得出的那幾列。
fn made1(t: &Table) -> Vec<(&'static str, Vec<Made1>)> {
    let none = Vec::new;
    let choose = {
        let j = running(t, true);
        let open = vec![OpenQuestion {
            id: 1,
            run: run(&j),
        }];
        (j, open)
    };
    let stopped = |e: fn(u64) -> Event| {
        let j = running(t, true);
        let r = run(&j);
        (send(t, &j, e(r)), none())
    };
    let ready = decide(
        t,
        &new_job(t, BTreeMap::from([("flag".to_string(), Value::Bool(true))])).unwrap(),
        &Event::Start,
    )
    .unwrap()
    .job;
    let done = {
        let j = waiting_children(t);
        let e = Event::ChildrenDone {
            run: run(&j),
            cancelled: 0,
        };
        send(t, &j, e)
    };
    assert_eq!(done.status, Status::Done, "示範表開完子工作就該做完");
    let missing = {
        let j = running(t, false);
        send(t, &j, passed(run(&j), &[], true))
    };
    let kids_cancelled = {
        let j = waiting_children(t);
        send(
            t,
            &j,
            Event::ChildrenDone {
                run: run(&j),
                cancelled: 1,
            },
        )
    };
    let after_cancelled = send(
        t,
        &new_job(t, BTreeMap::from([("flag".to_string(), Value::Bool(true))])).unwrap(),
        Event::AfterCancelled { count: 1 },
    );
    let pending = new_job(t, BTreeMap::from([("flag".to_string(), Value::Bool(true))])).unwrap();
    vec![
        (
            "`running`＋這次執行有沒答的題（題目記的執行編號等於狀態裡現在的編號）；AI 已經結束也算這列，它是問完在等你",
            vec![choose],
        ),
        (
            "`waiting_you`＋`gate`，關卡沒標種類",
            vec![(at_gate(t), none())],
        ),
        (
            "`waiting_you`＋`failed`",
            vec![stopped(|run| Event::Failed {
                run,
                reason: "沒過".to_string(),
            })],
        ),
        (
            "`waiting_you`＋`broken`",
            vec![stopped(|run| Event::Broken {
                run,
                reason: "逾時".to_string(),
            })],
        ),
        ("`waiting_you`＋`missing_fact`", vec![(missing, none())]),
        (
            "`waiting_you`＋`child_cancelled`",
            vec![(kids_cancelled, none())],
        ),
        (
            "`waiting_you`＋`after_cancelled`（開始前要等的工作被取消）",
            vec![(after_cancelled, none())],
        ),
        (
            "`pending`，按過開始、還沒輪到（要等的還沒結束、時間還沒到，或已經可以走但還沒被推下一步）",
            vec![(pending, none())],
        ),
        (
            "`ready`、`running`（AI 在）",
            vec![(ready, none()), (running(t, true), none())],
        ),
        ("`waiting_children`", vec![(waiting_children(t), none())]),
        ("`done`，週回顧還沒收工", vec![(done, none())]),
    ]
}

/// 函式負責的那三格組成畫面的 `you`；不等你是 null。
fn you(t: &Table, job: &Job, open: &[OpenQuestion]) -> Json {
    match needs_you(t, job, open, false) {
        None => Json::Null,
        Some(n) => json!({
            "kind": n.kind().code(),
            "other": n.other(),
            "blocks_ai": n.blocks_ai(),
        }),
    }
}

#[test]
fn every_available_mapping_row_is_answered_like_the_doc() {
    let t = parse(TABLE).unwrap_or_else(|p| panic!("測試裡的表寫錯：{p:#?}"));
    let t2 = parse(TABLE2).unwrap_or_else(|p| panic!("測試裡的表寫錯：{p:#?}"));
    let t7 = parse(TABLE7).unwrap_or_else(|p| panic!("測試裡的表寫錯：{p:#?}"));
    let made = made(&t, &t2, &t7);
    let rows: Vec<Vec<String>> = mapping_rows(&doc())
        .into_iter()
        .filter(|r| r[6].starts_with('有'))
        .collect();
    let mut checked = 0;
    for row in &rows {
        let name = row[0].as_str();
        if NOT_MINE.iter().any(|(n, _)| *n == name) {
            continue;
        }
        let Some((_, jobs)) = made.iter().find(|(n, _)| *n == name) else {
            panic!(
                "對照表「{name}」寫了現在拿得出，這裡沒有造法也不在 NOT_MINE：補一筆造法，或加進 NOT_MINE 寫理由"
            );
        };
        for (t, job, open) in jobs {
            let y = you(t, job, open);
            let get = |k: &str| y.get(k);
            assert!(
                cell_matches(&row[3], get("kind"))
                    && cell_matches(&row[4], get("other"))
                    && blocks_matches(&row[5], get("blocks_ai")),
                "對照表「{name}」說 you.kind={} other={} 擋 AI={}，函式給 {y}（狀態 {:?}）",
                row[3],
                row[4],
                row[5],
                job.status
            );
            assert_eq!(
                waiting_start(t, job),
                name.contains("`approved_waiting_start` 是 true"),
                "對照表「{name}」的等不等你按開始不對（狀態 {:?}）",
                job.status
            );
            checked += 1;
        }
    }
    assert!(checked >= made.len(), "一件都沒比到，上面沒驗到東西");
    // 造法表與排除清單裡的每一列，說明裡都要還寫著「有」：說明改了，這裡跟著收。
    for name in made
        .iter()
        .map(|(n, _)| *n)
        .chain(NOT_MINE.iter().map(|(n, _)| *n))
    {
        assert!(
            rows.iter().any(|r| r[0] == name),
            "「{name}」在對照表裡找不到、或不再寫現在拿得出，把它從這支測試拿掉"
        );
    }
}

#[test]
fn you_kind_codes_follow_the_doc_order() {
    let doc = doc();
    let kinds = table(&doc, "| 代號 | 類別 | 擋住 AI |");
    let want: Vec<String> = kinds
        .rows
        .iter()
        .map(|r| r[0].trim_matches('`').to_string())
        .filter(|c| c != "revision")
        .collect();
    let got: Vec<String> = YouKind::ALL.iter().map(|k| k.code().to_string()).collect();
    assert_eq!(
        got, want,
        "YouKind::ALL 的代號與順序要跟說明 you.kind 那張表一樣"
    );
}
