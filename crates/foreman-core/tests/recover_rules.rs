//! 查停下原因的 AI 查完之後要不要自己重跑或退回去修（`recover::plan`、`recover::fix_to`）：判斷表一列一例。
//!
//! 邊界：表是寫在這裡的假表（`table::parse` 讀），狀態直接造；資料檔那層怎麼查出 `Seen`、照答案送事件在
//! `crates/foreman/tests/recover_flow.rs`。拿掉 `plan` 裡任一個等你的條件，下面至少一列紅。
#![allow(clippy::unwrap_used, clippy::expect_used)]

use foreman_core::decide::{Status, Why};
use foreman_core::recover::{self, Answer, Hold, NoFix, Plan, Seen, fix_to, plan};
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

/// 停下種類 × 答案 × 格子種類，什麼都沒擋時：「再跑一次」除了 AI 格子不過都重跑；「改得了」照 `fix_to`
/// （這張假表只有 AI 格子是做事的、沒寫退回處，退回原格；其他都沒寫退回處，等你），`fix_to` 每一列的例子在下面。
#[test]
fn stop_answer_and_cell() {
    let t = table();
    for (why_name, why) in [("不過", failed()), ("沒做完", broken())] {
        for cell in CELLS {
            let fixed = if cell == "ai" {
                Plan::Fix { to: 0 }
            } else {
                Plan::Wait(Hold::NoWayBack)
            };
            for (answer, want) in [
                (Answer::Fixable, fixed),
                (Answer::You, Plan::Wait(Hold::Asked)),
                (
                    Answer::Again,
                    if why_name == "不過" && cell == "ai" {
                        Plan::Wait(Hold::AiFailed)
                    } else if why_name == "不過" && cell == "merge" {
                        Plan::Wait(Hold::MergeFailed)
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
    type Set = fn(&mut Seen);
    let rows: [(&str, &str, Set, Option<Hold>); 6] = [
        (
            "不該動的檔變了",
            "prog",
            |s| s.tools_changed = true,
            Some(Hold::ToolsChanged),
        ),
        (
            "一個測試都沒跑到",
            "prog",
            |s| s.no_tests = true,
            Some(Hold::NoTests),
        ),
        (
            "這一格自動重跑過",
            "prog",
            |s| s.done_once = true,
            Some(Hold::DoneOnce),
        ),
        (
            "不在本週或沒按開始",
            "prog",
            |s| s.may_go = false,
            Some(Hold::NotThisWeek),
        ),
        (
            "合併那格沒按過這一版",
            "merge",
            |s| s.merge_pressed = false,
            Some(Hold::MergeNotPressed),
        ),
        (
            "別的格子不看合併按過沒",
            "prog",
            |s| s.merge_pressed = false,
            None,
        ),
    ];
    for (name, cell, set, hold) in rows {
        let mut seen = clear();
        set(&mut seen);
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
    let all = |n| Seen {
        tools_changed: n > 2,
        no_tests: n > 1,
        done_once: true,
        ..clear()
    };
    for answer in [Answer::Again, Answer::Fixable, Answer::You] {
        for (n, hold) in [
            (3, Hold::ToolsChanged),
            (2, Hold::NoTests),
            (1, Hold::DoneOnce),
        ] {
            assert_eq!(plan(&t, &s, answer, &all(n)), Plan::Wait(hold));
        }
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
        (Hold::MergeFailed, "merge_failed"),
        (Hold::NoWayBack, "no_way_back"),
        (Hold::NoReader, "no_reader"),
        (Hold::AlreadyMerged, "already_merged"),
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
    // 給人看的那句：每一種都有、互不相同、不是代號本身。
    let said: BTreeSet<&str> = Hold::ALL.iter().map(|h| h.said()).collect();
    assert_eq!(said.len(), Hold::ALL.len(), "兩種等你的原因印成同一句");
    for h in Hold::ALL {
        assert!(!h.said().is_ascii(), "{h:?} 要印中文，不是代號");
    }
}

/// 照正式的寫程式表排的假表：寫計畫 → 查用字 → 審計畫 → 寫程式 → 跑檢查 → 審程式 → 等 GitHub 檢查 → 合併關卡 → 合併 →
/// 交接，後面接幾格只為了演「等你」的：收尾、開子工作、沒寫退回處的審查、退回處之間沒有做事的 AI、範圍外與別種關卡。
fn real() -> Table {
    let ai = |id: &str, extra: &str| {
        format!("[[step]]\nid = \"{id}\"\nkind = \"ai\"\nprompt = \"a.md\"\n{extra}")
    };
    let prog = |id: &str, action: &str, extra: &str| {
        format!("[[step]]\nid = \"{id}\"\nkind = \"program\"\naction = \"{action}\"\n{extra}")
    };
    let back = |to: &str| format!("on_fail = {{ back_to = \"{to}\", max = 2 }}\n");
    let review =
        |to: Option<&str>| format!("gives = [\"review\"]\n{}", to.map_or(String::new(), back));
    let gate = |id: &str, ask: &str, to: &str| {
        format!(
            "[[step]]\nid = \"{id}\"\nkind = \"gate\"\ntitle = \"核准\"\nask = \"{ask}\"\nreject_to = \"{to}\"\n"
        )
    };
    let text = [
        "format = 4\nname = \"t\"\ntitle = \"示範\"\n".to_string(),
        ai("plan", ""),
        prog("words", "run-checks", &back("plan")),
        ai("plan-review", &review(Some("plan"))),
        ai("implement", &back("plan")),
        prog("checks", "run-checks", &back("implement")),
        ai("code-review", &review(Some("implement"))),
        prog("wait-ci", "wait-ci", &back("implement")),
        gate("approve-merge", "merge", "implement"),
        prog("merge", "merge", &back("wait-ci")),
        ai("handoff", ""),
        prog("cleanup", "run-checks", ""),
        "[[step]]\nid = \"kids\"\nkind = \"children\"\nfrom = \"plan\"\n".to_string(),
        ai("lone-review", &review(None)),
        prog("p2", "run-checks", &back("cleanup")),
        prog("q", "run-checks", &back("p2")),
        gate("other-gate", "approve_plan", "handoff"),
        prog("r", "run-checks", &back("other-gate")),
    ]
    .concat();
    parse(&text).unwrap_or_else(|p| panic!("測試裡的表寫錯：{p:#?}"))
}

fn idx(t: &Table, id: &str) -> usize {
    t.steps.iter().position(|s| s.id == id).unwrap()
}

/// `fix_to` 一列一例，對計畫上半那張「退到哪一格」表：結果是退到哪一格，或等你的哪一種原因。
/// 拿掉找合併關卡那段，合併那兩列紅；放寬成任何關卡或範圍外的也算，q、r 兩列紅；審查 AI 沒做完改成原格，審查沒做完那兩列紅；
/// 拿掉 `reviews()`，沒寫退回處的審查那列紅；把做事的 AI 沒做完改成照退回處，寫程式沒做完那列紅。
#[test]
fn fix_to_each_row() {
    let t = real();
    let rows: [(&str, &str, Why, Result<&str, NoFix>); 24] = [
        ("跑檢查不過", "checks", failed(), Ok("implement")),
        ("跑檢查沒做完", "checks", broken(), Ok("implement")),
        ("等 GitHub 檢查沒做完", "wait-ci", broken(), Ok("implement")),
        ("查計畫用字不過", "words", failed(), Ok("plan")),
        (
            "合併那格不過：借合併關卡的退回處",
            "merge",
            failed(),
            Ok("implement"),
        ),
        ("合併那格沒做完：同上", "merge", broken(), Ok("implement")),
        ("審計畫判不過", "plan-review", failed(), Ok("plan")),
        (
            "審計畫沒做完：照退回處",
            "plan-review",
            broken(),
            Ok("plan"),
        ),
        ("審程式判不過", "code-review", failed(), Ok("implement")),
        (
            "審程式沒做完：照退回處",
            "code-review",
            broken(),
            Ok("implement"),
        ),
        ("寫程式判不過：照退回處", "implement", failed(), Ok("plan")),
        ("寫程式沒做完：原格", "implement", broken(), Ok("implement")),
        (
            "交接沒寫退回處判不過：原格",
            "handoff",
            failed(),
            Ok("handoff"),
        ),
        ("寫計畫沒做完：原格", "plan", broken(), Ok("plan")),
        ("收尾沒寫退回處", "cleanup", broken(), Err(NoFix::NoWayBack)),
        ("開子工作那格", "kids", broken(), Err(NoFix::NoWayBack)),
        (
            "審查沒寫退回處判不過",
            "lone-review",
            failed(),
            Err(NoFix::NoWayBack),
        ),
        (
            "審查沒寫退回處沒做完",
            "lone-review",
            broken(),
            Err(NoFix::NoWayBack),
        ),
        (
            "退回處之間只有審查 AI",
            "p2",
            broken(),
            Err(NoFix::NoReader),
        ),
        ("範圍外的合併關卡不算", "q", broken(), Err(NoFix::NoReader)),
        ("別種關卡不算", "r", broken(), Err(NoFix::NoReader)),
        ("關卡", "approve-merge", broken(), Err(NoFix::NoWayBack)),
        ("停在關卡的原因", "checks", Why::Gate, Err(NoFix::NoWayBack)),
        (
            "停在缺資料",
            "checks",
            Why::MissingFact { fact: "m".into() },
            Err(NoFix::NoWayBack),
        ),
    ];
    for (name, cell, why, want) in rows {
        let got = fix_to(&t, idx(&t, cell), &why);
        assert_eq!(got, want.map(|id| idx(&t, id)), "{name}");
    }
    assert_eq!(
        fix_to(&t, 99, &broken()),
        Err(NoFix::NoWayBack),
        "表裡沒有那一格"
    );
}

/// 「改得了」在判斷表裡的先後：一律等你的幾種、不在本週排在 `fix_to` 前面；退得回去才回 `Fix`，退不回去對到各自的等你原因。
/// 把「改得了」挪回不在本週前面，第二列紅。
#[test]
fn fixable_in_plan() {
    let t = real();
    let code = Plan::Fix {
        to: idx(&t, "implement"),
    };
    let later = Seen {
        may_go: false,
        ..clear()
    };
    let once = Seen {
        done_once: true,
        ..clear()
    };
    // 合併那格改得了不看按過〔合併〕沒：退回去改不會合進去。
    let unpressed = Seen {
        merge_pressed: false,
        ..clear()
    };
    // 合併那格、PR 已經合進去了：退回去改也進不了這個 PR。
    let merged = Seen {
        merged: true,
        ..clear()
    };
    // 說明, 停在哪格, 怎麼停, 看到的, 該判成什麼。
    let cases: [(&str, &str, Why, Seen, Plan); 8] = [
        ("跑檢查沒做完", "checks", broken(), clear(), code),
        (
            "不在本週先等",
            "checks",
            broken(),
            later,
            Plan::Wait(Hold::NotThisWeek),
        ),
        (
            "同一格處理過",
            "checks",
            broken(),
            once,
            Plan::Wait(Hold::DoneOnce),
        ),
        (
            "收尾沒寫退回處",
            "cleanup",
            broken(),
            clear(),
            Plan::Wait(Hold::NoWayBack),
        ),
        (
            "退回處沒人讀",
            "p2",
            broken(),
            clear(),
            Plan::Wait(Hold::NoReader),
        ),
        ("合併那格沒按過合併", "merge", failed(), unpressed, code),
        (
            "合併那格 PR 已經合進去",
            "merge",
            failed(),
            merged,
            Plan::Wait(Hold::AlreadyMerged),
        ),
        // 審查 AI 判不過：重跑不收，改得了照退回處退。
        ("審查判不過", "code-review", failed(), clear(), code),
    ];
    for (name, id, why, seen, want) in cases {
        assert_eq!(
            plan(&t, &at(&t, id, why), Answer::Fixable, &seen),
            want,
            "{name}"
        );
    }
}

/// 查的 AI 會回的三種都在 `Answer::ALL`：少一種，`may_act` 就漏試那一種，該藏的停下會馬上吵使用者。
#[test]
fn answer_all_has_every_answer() {
    let all = BTreeSet::from(Answer::ALL.map(|a| format!("{a:?}")));
    let want = BTreeSet::from(["Again", "Fixable", "You"].map(String::from));
    assert_eq!(all, want);
    // 多一種答案時這裡編不過，逼人把它加進 `ALL`。
    for a in Answer::ALL {
        match a {
            Answer::Again | Answer::Fixable | Answer::You => {}
        }
    }
}

/// 還沒查完之前先不列給使用者的判法（`may_act`）：三種答案代進判斷表，有一種會讓程式自己動手才回真。
/// 一定等你的（不該動的檔變了、一個測試都沒跑到、這一格自動處理過、不在本週、不是停在出錯）回假；
/// 只有「再跑一次」或只有「改得了」會動手的，各自也算（拿掉任一種答案的試法，其中一列紅）。
#[test]
fn may_act_each_row() {
    let t = table();
    let rows: [(&str, Status, Seen, bool); 11] = [
        ("程式格子沒做完", at(&t, "prog", broken()), clear(), true),
        (
            "程式格子不過：只有再跑一次會動手",
            at(&t, "prog", failed()),
            clear(),
            true,
        ),
        (
            "AI 格子不過：只有改得了會動手",
            at(&t, "ai", failed()),
            clear(),
            true,
        ),
        (
            "合併那格不過、沒寫退回處：三種都等",
            at(&t, "merge", failed()),
            clear(),
            false,
        ),
        (
            "不該動的檔變了",
            at(&t, "prog", broken()),
            Seen {
                tools_changed: true,
                ..clear()
            },
            false,
        ),
        (
            "一個測試都沒跑到",
            at(&t, "prog", broken()),
            Seen {
                no_tests: true,
                ..clear()
            },
            false,
        ),
        (
            "這一格自動處理過一次",
            at(&t, "prog", broken()),
            Seen {
                done_once: true,
                ..clear()
            },
            false,
        ),
        (
            "不在本週或沒按過開始",
            at(&t, "prog", broken()),
            Seen {
                may_go: false,
                ..clear()
            },
            false,
        ),
        (
            "合併那格沒按過現在這一版",
            at(&t, "merge", broken()),
            Seen {
                merge_pressed: false,
                ..clear()
            },
            false,
        ),
        ("停在關卡", at(&t, "gate", Why::Gate), clear(), false),
        ("在跑", Status::Running { step: 0, run: 7 }, clear(), false),
    ];
    for (name, status, seen, want) in rows {
        assert_eq!(recover::may_act(&t, &status, &seen), want, "{name}");
    }
}

/// 合併那格：PR 還開著時「改得了」會自己退回去修，所以藏；PR 已經合進去、三種答案都等你，不藏。
/// 拿掉判斷表裡「PR 已經合進去」那道，第二列紅（查完判等你，卻藏到最晚才列）。
#[test]
fn may_act_at_merge_sees_merged() {
    let t = real();
    let s = at(&t, "merge", failed());
    assert!(recover::may_act(&t, &s, &clear()), "PR 還開著");
    let merged = Seen {
        merged: true,
        ..clear()
    };
    assert!(!recover::may_act(&t, &s, &merged), "PR 已經合進去");
}
