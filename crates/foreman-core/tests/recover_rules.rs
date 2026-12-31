//! 查停下原因的 AI 查完之後要不要自己重跑（`recover::plan`）：判斷表一列一例。
//!
//! 邊界：表是寫在這裡的假表（`table::parse` 讀），狀態直接造；資料檔那層怎麼查出 `Seen`、照答案送事件在
//! `crates/foreman/tests/recover_flow.rs`。拿掉 `plan` 裡任一個等你的條件，下面至少一列紅。
#![allow(clippy::unwrap_used, clippy::expect_used)]

use foreman_core::decide::{Status, Why};
use foreman_core::recover::{Answer, Hold, Plan, Seen, plan};
use foreman_core::table::{Table, parse};
use std::collections::BTreeSet;

fn table() -> Table {
    let text = concat!(
        "format = 3\nname = \"t\"\ntitle = \"示範\"\n",
        "[[step]]\nid = \"ai\"\nkind = \"ai\"\nprompt = \"a.md\"\n",
        "[[step]]\nid = \"kids\"\nkind = \"children\"\nfrom = \"ai\"\n",
        "[[step]]\nid = \"prog\"\nkind = \"program\"\naction = \"run-checks\"\n",
        "[[step]]\nid = \"ci\"\nkind = \"program\"\naction = \"wait-ci\"\n",
        "[[step]]\nid = \"merge\"\nkind = \"program\"\naction = \"merge\"\n",
        "[[step]]\nid = \"gate\"\nkind = \"gate\"\ntitle = \"核准\"\n",
    );
    parse(text).unwrap_or_else(|p| panic!("測試裡的表寫錯：{p:#?}"))
}

fn at(t: &Table, id: &str, why: Why) -> Status {
    let step = t.steps.iter().position(|s| s.id == id).unwrap();
    Status::WaitingYou { step, run: 7, why }
}

fn failed() -> Why {
    Why::Failed { reason: "x".into() }
}

fn broken() -> Why {
    Why::Broken {
        reason: "x".into(),
        doubt: None,
    }
}

/// 什麼都沒擋的樣子：本週、按過開始、合併那格按過的就是現在這一版。
fn clear() -> Seen {
    Seen {
        may_go: true,
        merge_pressed: true,
        ..Seen::default()
    }
}

const CELLS: [&str; 4] = ["ai", "kids", "prog", "merge"];

/// 停下種類 × 答案 × 格子種類，什麼都沒擋時：只有「再跑一次」會動手，AI 格子不過除外。
#[test]
fn stop_answer_and_cell() {
    let t = table();
    for (why_name, why) in [("不過", failed()), ("沒做完", broken())] {
        for cell in CELLS {
            for (answer, want) in [
                (Answer::Fixable, Plan::Wait(Hold::FixLater)),
                (Answer::You, Plan::Wait(Hold::Asked)),
                (
                    Answer::Again,
                    if why_name == "不過" && cell == "ai" {
                        Plan::Wait(Hold::AiFailed)
                    } else {
                        Plan::Again
                    },
                ),
            ] {
                let got = plan(&t, &at(&t, cell, why.clone()), answer, &clear());
                assert_eq!(got, want, "{why_name} × {answer:?} × {cell}");
            }
        }
    }
}

/// 每一個等你的條件單獨成立時，「再跑一次」也等；一列一個條件，拿掉哪一個哪一列紅。
#[test]
fn each_hold_stops_again_on_its_own() {
    let t = table();
    let rows: [(&str, &str, Seen, Option<Hold>); 6] = [
        (
            "不該動的檔變了",
            "prog",
            Seen {
                tools_changed: true,
                ..clear()
            },
            Some(Hold::ToolsChanged),
        ),
        (
            "一個測試都沒跑到",
            "prog",
            Seen {
                no_tests: true,
                ..clear()
            },
            Some(Hold::NoTests),
        ),
        (
            "這一格自動重跑過",
            "prog",
            Seen {
                done_once: true,
                ..clear()
            },
            Some(Hold::DoneOnce),
        ),
        (
            "不在本週或沒按開始",
            "prog",
            Seen {
                may_go: false,
                ..clear()
            },
            Some(Hold::NotThisWeek),
        ),
        (
            "合併那格沒按過這一版",
            "merge",
            Seen {
                merge_pressed: false,
                ..clear()
            },
            Some(Hold::MergeNotPressed),
        ),
        (
            "別的格子不看合併按過沒",
            "prog",
            Seen {
                merge_pressed: false,
                ..clear()
            },
            None,
        ),
    ];
    for (name, cell, seen, hold) in rows {
        for why in [failed(), broken()] {
            let got = plan(&t, &at(&t, cell, why), Answer::Again, &seen);
            assert_eq!(got, hold.map_or(Plan::Again, Plan::Wait), "{name}");
        }
    }
}

/// 一律等你的兩種、自動重跑過，排在查到的答案前面：查到「要你決定」也記成這幾種原因。
#[test]
fn always_wait_comes_before_the_answer() {
    let t = table();
    let s = at(&t, "prog", broken());
    for answer in [Answer::Again, Answer::Fixable, Answer::You] {
        let tools = Seen {
            tools_changed: true,
            no_tests: true,
            done_once: true,
            ..clear()
        };
        assert_eq!(plan(&t, &s, answer, &tools), Plan::Wait(Hold::ToolsChanged));
        let tests = Seen {
            no_tests: true,
            done_once: true,
            ..clear()
        };
        assert_eq!(plan(&t, &s, answer, &tests), Plan::Wait(Hold::NoTests));
    }
}

/// 不是停在不過或沒做完、停在關卡：一律不動。
#[test]
fn not_a_stop_waits() {
    let t = table();
    let rows = [
        at(&t, "prog", Why::Gate),
        at(&t, "prog", Why::WrapUp),
        at(&t, "prog", Why::MissingFact { fact: "m".into() }),
        at(&t, "gate", broken()),
        Status::Running { step: 2, run: 7 },
        Status::WaitingYou {
            step: 99,
            run: 7,
            why: broken(),
        },
    ];
    for s in rows {
        assert_eq!(
            plan(&t, &s, Answer::Again, &clear()),
            Plan::Wait(Hold::NotAStop),
            "{s:?}"
        );
    }
}

/// 存進資料檔的代號：每一種都有、互不相同、讀得回來。改了代號等於改資料檔裡已經存的字。
#[test]
fn hold_codes_are_pinned() {
    let want = [
        (Hold::NotAStop, "not_a_stop"),
        (Hold::ToolsChanged, "tools_changed"),
        (Hold::NoTests, "no_tests"),
        (Hold::DoneOnce, "done_once"),
        (Hold::Asked, "asked"),
        (Hold::FixLater, "fix_later"),
        (Hold::NotThisWeek, "not_this_week"),
        (Hold::AiFailed, "ai_failed"),
        (Hold::MergeNotPressed, "merge_not_pressed"),
    ];
    assert_eq!(
        want.len(),
        Hold::ALL.len(),
        "多了一種等你的原因，補進這張表"
    );
    let codes: BTreeSet<&str> = Hold::ALL.iter().map(|h| h.code()).collect();
    assert_eq!(codes.len(), Hold::ALL.len(), "代號重複");
    for (hold, code) in want {
        assert_eq!(hold.code(), code);
        assert_eq!(Hold::parse(code), Some(hold));
    }
}
