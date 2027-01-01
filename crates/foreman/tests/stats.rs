//! 一件工作的數字怎麼算（`stats::count`）：餵手寫的歷史與執行結果，不開資料檔。
//! 保護不到：控制程式真的寫出來的歷史長不長這樣（正式資料檔的三件在做這個指令時人工對過）；
//! 分週、分類、印字在 `cli_stats.rs`。
#![allow(clippy::unwrap_used, clippy::expect_used)]

use foreman::engine::program::github::NOT_PRESSED;
use foreman::stats::{Counted, StepIs, Times, count, steps_of};
use foreman::store::HistoryRow;
use foreman::store::said::REPLIED;
use foreman_core::decide::{Note, Skip, Why};
use foreman_core::table::{Body, Table};
use std::collections::BTreeMap;

/// 這幾支用的步驟表：序號就是下面的常數。
const PLAN: usize = 0;
const GATE: usize = 1;
const CODE: usize = 2;
const CHECKS: usize = 3;
const REVIEW: usize = 4;
const MERGE: usize = 5;
const WRAP: usize = 6;

fn step(id: &str, ai: bool) -> StepIs {
    StepIs {
        id: id.to_string(),
        name: id.to_string(),
        ai,
        merge: id == "merge",
    }
}

fn table() -> Vec<StepIs> {
    vec![
        step("plan", true),
        step("ok", false),
        step("code", true),
        step("checks", false),
        step("review", true),
        step("merge", false),
        step("wrap", false),
    ]
}

/// 一次寫入：誰寫的、寫了哪幾筆。版本號與時間照順序給（第 k 次寫入是第 k 版、第 k 秒）。
type Write = (&'static str, Vec<Note>);

fn history(writes: &[Write]) -> Vec<HistoryRow> {
    let mut out = Vec::new();
    for (k, (actor, notes)) in (1..).zip(writes) {
        for note in notes {
            out.push(HistoryRow {
                seq: i64::try_from(out.len()).unwrap() + 1,
                at: k * 1_000,
                version: k,
                actor: actor.to_string(),
                note: note.clone(),
            });
        }
    }
    out
}

fn counted_with(writes: &[Write], results: &[(u64, &str)]) -> Counted {
    let results = results.iter().map(|(r, s)| (*r, s.to_string())).collect();
    let tables = BTreeMap::from([
        ("now".to_string(), table()),
        // 舊版：少了開頭那格，同名的格子序號不同。
        ("old".to_string(), table()[1..].to_vec()),
    ]);
    count(&history(writes), &results, "now", &tables).unwrap()
}

fn counted(writes: &[Write]) -> Counted {
    counted_with(writes, &[])
}

fn entered(step: usize, run: u64, entry: u32) -> Note {
    Note::Entered { step, run, entry }
}

fn stopped(step: usize, why: Why) -> Note {
    Note::Stopped { step, run: 99, why }
}

fn broken(step: usize) -> Note {
    let reason = "逾時".to_string();
    stopped(
        step,
        Why::Broken {
            reason,
            doubt: None,
        },
    )
}

fn retried(step: usize) -> Note {
    Note::Retried { step, to: step }
}

fn rejected(step: usize, note: &str) -> Note {
    Note::Rejected {
        step,
        to: Some(PLAN),
        note: note.to_string(),
    }
}

fn back(step: usize, to: usize) -> Note {
    Note::WentBack {
        step,
        to,
        nth: 1,
        max: 3,
        reason: "不過".to_string(),
    }
}

fn switched(from: &str, to: &str, how: &str) -> Note {
    Note::TableSwitched {
        from: from.to_string(),
        to: to.to_string(),
        how: how.to_string(),
        step: None,
        why: "換版".to_string(),
    }
}

fn granted(on: bool) -> Note {
    Note::Granted {
        what: "through".to_string(),
        on,
        label: None,
    }
}

fn answered(how: &str) -> Note {
    Note::QuestionAnswered {
        question: 1,
        text: "選哪個".to_string(),
        key: "a".to_string(),
        picked: "甲".to_string(),
        how: how.to_string(),
        was: None,
    }
}

/// （核准這類, 其他, 分不出）。
fn presses(c: &Counted) -> (u32, u32, u32) {
    (c.gates, c.others, c.unsure)
}

/// （重做, 總數, 接著做）。
fn ai(c: &Counted) -> (u32, u32, u32) {
    (c.ai_all().again, c.ai_all().all, c.went_on)
}

/// （你救的, 從指令救的）。
fn rescued(c: &Counted) -> (u32, u32) {
    (c.rescued_by_you, c.rescued_by_cli)
}

#[test]
fn one_press_that_writes_many_rows_counts_once() {
    let locked = Note::CriteriaLocked {
        step: GATE,
        version: 1,
        items: vec!["看得到".to_string()],
        approved: true,
    };
    let skipped = Note::Skipped {
        step: CHECKS,
        why: Skip::ApprovedBefore,
    };
    let c = counted(&[
        ("program", vec![stopped(GATE, Why::Gate)]),
        (
            "web",
            vec![
                Note::Approved { step: GATE },
                locked,
                skipped,
                entered(CODE, 1, 1),
            ],
        ),
    ]);
    assert_eq!(presses(&c), (1, 0, 0));
    assert_eq!(rescued(&c), (0, 0), "停在排好的關卡不算要人救");
    assert_eq!(c.pressed_at, [2_000]);
}

#[test]
fn gates_the_program_passed_do_not_count() {
    let c = counted(&[
        ("program", vec![stopped(WRAP, Why::WrapUp)]),
        (
            "program",
            vec![
                Note::WrapUpPassed { step: WRAP },
                Note::Approved { step: WRAP },
                Note::Finished,
            ],
        ),
    ]);
    assert_eq!((presses(&c), rescued(&c)), ((0, 0, 0), (0, 0)));
}

#[test]
fn from_the_command_line_only_what_you_alone_may_do_is_yours() {
    let c = counted(&[
        ("program", vec![stopped(GATE, Why::Gate)]),
        ("cli", vec![Note::Approved { step: GATE }]),
        ("program", vec![stopped(GATE, Why::Gate)]),
        ("cli", vec![rejected(GATE, "方向不對")]),
    ]);
    assert_eq!(presses(&c), (2, 0, 0), "核准、關卡上的退回只收你本人");
    // 編輯器裡的 AI 也下得了的：開始、重試、沒做完時的退回。
    let c = counted(&[
        ("cli", vec![Note::Opened, Note::StartPressed]),
        ("program", vec![broken(CHECKS)]),
        ("cli", vec![retried(CHECKS), entered(CHECKS, 2, 1)]),
        ("program", vec![broken(CHECKS)]),
        ("cli", vec![rejected(CHECKS, "改一下")]),
    ]);
    assert_eq!(presses(&c), (0, 0, 3));
    assert_eq!(rescued(&c), (0, 2), "不管誰按，都是程式自己走不下去");
}

#[test]
fn opening_a_job_without_starting_it_is_not_a_press() {
    let c = counted(&[("web", vec![Note::Opened])]);
    assert_eq!((presses(&c), c.started), ((0, 0, 0), None));
    let c = counted(&[("web", vec![Note::Opened, Note::StartPressed])]);
    assert_eq!((presses(&c), c.started), ((0, 1, 0), Some(1_000)));
}

#[test]
fn what_you_wanted_to_change_is_not_a_press() {
    let c = counted(&[
        (
            "web",
            vec![Note::Retitled {
                from: "甲".to_string(),
                to: "乙".to_string(),
            }],
        ),
        ("web", vec![granted(false)]),
        ("web", vec![Note::Cancelled]),
    ]);
    assert_eq!(presses(&c), (0, 0, 0));
}

/// 拿到編輯器改、交還、不改了：是你自己想改，跟排到哪週一樣不算要你按；停在不過時交還，那一停就結束了：
/// 交還那次寫入沒帶進格的話，下一筆會讓工作往前的按（這裡寫成重試）也不算把卡住的救出來。
#[test]
fn handing_code_to_the_editor_and_back_is_not_a_press() {
    let failed = || Why::Failed {
        reason: "不過".to_string(),
    };
    let taken = || Note::TakenToEditor { step: REVIEW };
    let handed = || Note::HandedBack {
        step: REVIEW,
        note: "按鈕字改短".to_string(),
    };
    let c = counted(&[
        ("program", vec![stopped(REVIEW, failed())]),
        ("web", vec![taken()]),
        ("web", vec![handed()]),
        ("web", vec![taken()]),
        ("web", vec![Note::EditorDropped { step: CHECKS }]),
    ]);
    assert_eq!((presses(&c), rescued(&c)), ((0, 0, 0), (0, 0)));
    let c = counted(&[
        ("program", vec![stopped(REVIEW, failed())]),
        ("web", vec![taken()]),
        ("web", vec![handed()]),
        ("web", vec![retried(CHECKS)]),
    ]);
    assert_eq!(rescued(&c), (0, 0), "交還就離開了不過那一停");
}

#[test]
fn answers_count_only_when_someone_chose() {
    let c = counted(&[
        ("web", vec![answered("chosen")]),
        ("program", vec![answered("default")]),
        ("web", vec![answered("default")]),
    ]);
    assert_eq!(presses(&c), (0, 1, 0));
}

#[test]
fn getting_a_stuck_job_moving_is_a_rescue() {
    let whys = [
        Why::Failed {
            reason: "不過".to_string(),
        },
        Why::Broken {
            reason: "逾時".to_string(),
            doubt: None,
        },
        Why::MissingFact {
            fact: "ui".to_string(),
        },
        Why::ChildCancelled { count: 1 },
        Why::AfterCancelled {
            count: 1,
            was: None,
        },
    ];
    for why in whys {
        let c = counted(&[
            ("program", vec![stopped(CHECKS, why.clone())]),
            ("web", vec![retried(CHECKS), entered(CHECKS, 2, 1)]),
        ]);
        assert_eq!((presses(&c), rescued(&c)), ((0, 1, 0), (1, 0)), "{why:?}");
    }
    let c = counted(&[
        ("program", vec![stopped(WRAP, Why::WrapUp)]),
        ("web", vec![Note::Approved { step: WRAP }]),
    ]);
    assert_eq!(rescued(&c), (0, 0), "收尾本來就要等剩下的事");
}

/// 要等的被取消而停下時改等別件，是從指令救了一次；沒停下時改先後，跟改標題一樣不算。
#[test]
fn changing_what_it_waits_for_is_a_rescue_only_when_it_was_stuck() {
    let waits = || Note::WaitsChanged {
        added: vec![23],
        removed: vec![21],
        gone: vec![],
        why: "改等 23".to_string(),
        by_ai: false,
    };
    let on_lead = Note::ChildWaitsChanged {
        job: 22,
        title: "換圖示".to_string(),
        added: vec![23],
        removed: vec![21],
        why: "改等 23".to_string(),
        by_ai: false,
    };
    let held = stopped(
        0,
        Why::AfterCancelled {
            count: 1,
            was: None,
        },
    );
    let c = counted(&[("program", vec![held]), ("cli", vec![waits()])]);
    assert_eq!((presses(&c), rescued(&c)), ((0, 0, 1), (0, 1)));
    // 已經回去排隊，再改不算。
    let held = stopped(
        0,
        Why::AfterCancelled {
            count: 1,
            was: None,
        },
    );
    let c = counted(&[
        ("program", vec![held]),
        ("cli", vec![waits()]),
        ("cli", vec![waits()]),
    ]);
    assert_eq!((presses(&c), rescued(&c)), ((0, 0, 1), (0, 1)));
    let c = counted(&[("cli", vec![waits()]), ("cli", vec![on_lead])]);
    assert_eq!((presses(&c), rescued(&c)), ((0, 0, 0), (0, 0)));
    // 統籌工作的 AI 改的由程式寫：停下的那件排回去了，也不算誰按了一次。
    let held = stopped(
        0,
        Why::AfterCancelled {
            count: 1,
            was: None,
        },
    );
    let c = counted(&[("program", vec![held]), ("program", vec![waits()])]);
    assert_eq!((presses(&c), rescued(&c)), ((0, 0, 0), (0, 0)));
}

#[test]
fn agreeing_ahead_while_stuck_rescues_nothing_until_the_retry() {
    let c = counted(&[
        ("program", vec![broken(CHECKS)]),
        ("web", vec![granted(true)]),
        ("web", vec![retried(CHECKS), entered(CHECKS, 2, 1)]),
    ]);
    assert_eq!((presses(&c), rescued(&c)), ((1, 1, 0), (1, 0)));
}

#[test]
fn a_given_fact_ends_the_stop() {
    let given = Note::FactGiven {
        step: CHECKS,
        fact: "ui".to_string(),
    };
    let missing = Why::MissingFact {
        fact: "ui".to_string(),
    };
    let c = counted(&[
        ("program", vec![stopped(CHECKS, missing)]),
        ("web", vec![given]),
        ("web", vec![Note::Started]),
    ]);
    assert_eq!(rescued(&c), (1, 0));
}

#[test]
fn switching_the_table_rescues_only_when_the_job_leaves_the_stop() {
    // 程式自己換表讓停住的工作往前：不是人救的。
    let c = counted(&[
        ("program", vec![broken(1)]),
        (
            "program",
            vec![switched("old", "now", "move_back"), entered(CODE, 2, 1)],
        ),
    ]);
    assert_eq!(rescued(&c), (0, 0));
    let c = counted(&[
        ("program", vec![broken(1)]),
        (
            "cli",
            vec![switched("old", "now", "move_back"), entered(CODE, 2, 1)],
        ),
    ]);
    assert_eq!((presses(&c), rescued(&c)), ((0, 1, 0), (1, 0)));
    // 換過去又換回，還停在原地：換回之後按重試才是那一次救。連換兩次再連著換回也一樣。
    let c = counted(&[
        ("program", vec![broken(1)]),
        ("cli", vec![switched("old", "now", "move_on")]),
        ("cli", vec![switched("now", "old", "undo")]),
        ("web", vec![retried(1)]),
        ("cli", vec![switched("old", "now", "move_on")]),
    ]);
    assert_eq!((presses(&c), rescued(&c)), ((0, 4, 0), (1, 0)));
    // 退回重做後換回：原本停著，還原成停著。
    let c = counted(&[
        ("program", vec![broken(1)]),
        (
            "program",
            vec![switched("old", "now", "move_back"), entered(CODE, 2, 1)],
        ),
        (
            "program",
            vec![switched("now", "old", "move_back"), entered(1, 3, 2)],
        ),
        ("cli", vec![switched("old", "now", "undo")]),
        ("cli", vec![switched("now", "old", "undo")]),
        ("web", vec![retried(1)]),
        ("cli", vec![switched("old", "now", "move_on")]),
    ]);
    assert_eq!(rescued(&c), (1, 0));
}

#[test]
fn skipping_a_step_that_cannot_finish_is_a_press_and_a_rescue() {
    let skipped = Note::Skipped {
        step: WRAP,
        why: Skip::ByYou,
    };
    let c = counted(&[
        ("program", vec![broken(WRAP)]),
        ("web", vec![skipped, Note::Finished]),
    ]);
    assert_eq!((presses(&c), rescued(&c)), ((0, 1, 0), (1, 0)));
}

#[test]
fn switching_back_to_a_gate_or_while_out_of_this_week_leaves_the_stop() {
    let c = counted(&[
        ("program", vec![broken(1)]),
        (
            "cli",
            vec![
                switched("old", "now", "move_back"),
                stopped(GATE, Why::Gate),
            ],
        ),
    ]);
    assert_eq!(rescued(&c), (1, 0));
    // 不在本週時換：進格要等按〔開始〕那次寫入，還是接著做；再下一次退回就是重做。
    let c = counted(&[
        ("program", vec![entered(1, 1, 1)]),
        ("program", vec![broken(1)]),
        ("cli", vec![switched("old", "now", "move_back")]),
        ("web", vec![Note::StartPressed, entered(CODE, 2, 2)]),
        ("program", vec![back(REVIEW, CODE), entered(CODE, 3, 3)]),
    ]);
    assert_eq!((ai(&c), rescued(&c)), ((1, 2, 1), (1, 0)));
}

#[test]
fn being_sent_back_at_the_gate_after_a_switch_is_a_redo() {
    let c = counted(&[
        ("program", vec![entered(PLAN, 1, 1)]),
        ("program", vec![broken(CODE)]),
        (
            "cli",
            vec![
                switched("now", "now", "move_back"),
                stopped(GATE, Why::Gate),
            ],
        ),
        ("web", vec![rejected(GATE, "方向不對"), entered(PLAN, 2, 2)]),
    ]);
    assert_eq!((ai(&c), rescued(&c)), ((1, 2, 0), (1, 0)));
}

#[test]
fn undoing_a_switch_takes_back_what_it_changed() {
    let away = || switched("now", "now", "move_back");
    let undo = || ("cli", vec![switched("now", "now", "undo")]);
    let stuck = || {
        [
            ("program", vec![entered(CODE, 1, 1)]),
            ("program", vec![broken(CODE)]),
        ]
    };
    // 換過去停在關卡、或不在本週還沒進格，再換回：還是停著，按重試那次才是救。
    for switch in [vec![away(), stopped(GATE, Why::Gate)], vec![away()]] {
        let mut writes = stuck().to_vec();
        writes.extend([("cli", switch), undo()]);
        assert_eq!(rescued(&counted(&writes)), (0, 0));
        // 換回之後重做的是真的重做，不是換表引起的。
        writes.push(("web", vec![retried(CODE), entered(CODE, 2, 2)]));
        let c = counted(&writes);
        assert_eq!((ai(&c), rescued(&c)), ((1, 2, 0), (1, 0)));
    }
    // 只換回後面那次，前面那次退回還算數。
    let mut writes = stuck().to_vec();
    writes.extend([
        ("cli", vec![away()]),
        ("cli", vec![switched("now", "now", "move_on")]),
        undo(),
        ("web", vec![Note::StartPressed, entered(CODE, 2, 2)]),
    ]);
    let c = counted(&writes);
    assert_eq!((ai(&c), rescued(&c)), ((0, 1, 1), (1, 0)));
}

#[test]
fn undoing_twice_keeps_the_rescue_the_first_undo_made() {
    let on = || ("program", vec![switched("now", "now", "move_on")]);
    let undo = |run| {
        let undone = switched("now", "now", "undo");
        ("cli", vec![undone, Note::Started, entered(CODE, run, 1)])
    };
    let c = counted(&[
        ("program", vec![Note::Halted { step: CODE, run: 1 }]),
        on(),
        on(),
        ("web", vec![Note::StartPressed, entered(CODE, 2, 1)]),
        ("program", vec![broken(CODE)]),
        undo(3),
        undo(4),
    ]);
    assert_eq!((ai(&c), rescued(&c)), ((0, 1, 2), (1, 0)));
}

#[test]
fn undoing_a_switch_keeps_a_rescue_made_by_a_retry() {
    let c = counted(&[
        ("program", vec![broken(CODE)]),
        ("program", vec![switched("now", "now", "move_on")]),
        ("web", vec![retried(CODE), entered(CODE, 2, 1)]),
        ("cli", vec![switched("now", "now", "undo")]),
    ]);
    assert_eq!(rescued(&c), (1, 0));
}

#[test]
fn undoing_out_of_this_week_goes_on_when_started_again() {
    let c = counted(&[
        ("program", vec![entered(PLAN, 1, 1)]),
        ("program", vec![switched("now", "now", "move_on")]),
        ("web", vec![Note::StartPressed, entered(CODE, 2, 1)]),
        ("program", vec![entered(REVIEW, 3, 1)]),
        ("cli", vec![switched("now", "now", "undo")]),
        ("web", vec![Note::StartPressed, entered(CODE, 4, 2)]),
    ]);
    assert_eq!((ai(&c), rescued(&c)), ((0, 3, 1), (0, 0)));
}

#[test]
fn a_fact_asked_right_after_a_switch_still_goes_on() {
    let fact = || "ui".to_string();
    let c = counted(&[
        ("program", vec![entered(CODE, 1, 1)]),
        ("program", vec![broken(CODE)]),
        (
            "cli",
            vec![
                switched("now", "now", "move_back"),
                stopped(CODE, Why::MissingFact { fact: fact() }),
            ],
        ),
        (
            "web",
            vec![
                Note::FactGiven {
                    step: CODE,
                    fact: fact(),
                },
                entered(CODE, 2, 2),
            ],
        ),
    ]);
    assert_eq!((ai(&c), rescued(&c)), ((0, 1, 1), (1, 0)));
}

#[test]
fn a_switch_that_only_reaches_another_dead_end_rescues_nothing() {
    let missing = Why::MissingFact {
        fact: "ui".to_string(),
    };
    let c = counted(&[
        ("program", vec![broken(CODE)]),
        (
            "cli",
            vec![
                switched("now", "now", "move_back"),
                stopped(CHECKS, missing),
            ],
        ),
    ]);
    assert_eq!(rescued(&c), (0, 0));
}

#[test]
fn starting_or_switching_while_the_merge_waits_is_not_agreeing_to_it() {
    let reason = format!("{NOT_PRESSED}：先不合");
    for (actor, note) in [
        ("web", Note::StartPressed),
        ("cli", switched("now", "now", "move_on")),
    ] {
        let why = Why::Broken {
            reason: reason.clone(),
            doubt: None,
        };
        let c = counted(&[("program", vec![stopped(MERGE, why)]), (actor, vec![note])]);
        assert_eq!((presses(&c), rescued(&c)), ((0, 1, 0), (0, 0)));
    }
}

#[test]
fn merging_is_an_agreement_even_when_recorded_as_a_retry() {
    let reason = format!("{NOT_PRESSED}：先不合");
    let not_pressed = |step| {
        let reason = reason.clone();
        stopped(
            step,
            Why::Broken {
                reason,
                doubt: None,
            },
        )
    };
    let c = counted(&[
        ("program", vec![not_pressed(MERGE)]),
        ("web", vec![retried(MERGE), entered(MERGE, 2, 1)]),
    ]);
    assert_eq!((presses(&c), rescued(&c)), ((1, 0, 0), (0, 0)));
    // 別格剛好寫了一樣的字、合併那格停在別的原因：照停下要人救算。
    for stop in [not_pressed(CHECKS), broken(MERGE)] {
        let c = counted(&[
            ("program", vec![stop]),
            ("web", vec![retried(MERGE), entered(MERGE, 2, 1)]),
        ]);
        assert_eq!((presses(&c), rescued(&c)), ((0, 1, 0), (1, 0)));
    }
}

#[test]
fn a_review_sent_back_once_is_two_of_four() {
    let c = counted_with(
        &[
            ("program", vec![entered(CODE, 1, 1)]),
            ("program", vec![entered(CHECKS, 2, 1)]),
            ("program", vec![entered(REVIEW, 3, 1)]),
            ("program", vec![back(REVIEW, CODE), entered(CODE, 4, 2)]),
            // 程式的格子重做不算 AI 的。
            ("program", vec![entered(CHECKS, 5, 2)]),
            ("program", vec![entered(REVIEW, 6, 2)]),
        ],
        &[(1, "passed"), (3, "failed"), (4, "passed"), (6, "passed")],
    );
    assert_eq!(ai(&c), (2, 4, 0));
    let each = Times { again: 1, all: 2 };
    let each = [("code".to_string(), each), ("review".to_string(), each)];
    assert_eq!(c.ai, each);
}

#[test]
fn doing_the_same_entry_again_is_a_redo_only_when_the_last_try_was_wrong() {
    let again = |result: &str| {
        let c = counted_with(
            &[
                ("program", vec![entered(CODE, 1, 1)]),
                ("web", vec![entered(CODE, 2, 1)]),
            ],
            &[(1, result)],
        );
        ai(&c)
    };
    for result in ["failed", "broken"] {
        assert_eq!(again(result), (1, 2, 0), "{result}");
    }
    for result in ["lost", "limited", "asked", "halted"] {
        assert_eq!(again(result), (0, 1, 1), "{result}");
    }
}

#[test]
fn steps_are_read_from_the_table_of_that_time() {
    // 舊版的第 1 格是 code、新版的第 1 格是關卡；同名才是同一格。
    let c = counted_with(
        &[
            ("program", vec![entered(1, 1, 1)]),
            (
                "cli",
                vec![switched("old", "now", "move_back"), entered(CODE, 2, 2)],
            ),
            ("program", vec![entered(CHECKS, 3, 1)]),
            ("program", vec![back(CHECKS, CODE), entered(CODE, 4, 3)]),
        ],
        &[(1, "passed"), (2, "passed"), (4, "passed")],
    );
    assert_eq!(ai(&c), (1, 2, 1), "換表那次進格是接著做，之後的退回是重做");
    assert_eq!(c.ai.len(), 1);
    // 換表那次第一次走到的格子就是第一次做，不是接著做。
    let c = counted(&[(
        "cli",
        vec![switched("old", "now", "move_back"), entered(PLAN, 1, 1)],
    )]);
    assert_eq!(ai(&c), (0, 1, 0));
}

#[test]
fn a_reply_in_a_discussion_is_not_an_approval() {
    let c = counted(&[
        ("program", vec![stopped(GATE, Why::Gate)]),
        ("web", vec![rejected(GATE, REPLIED), entered(PLAN, 2, 2)]),
    ]);
    assert_eq!(presses(&c), (0, 1, 0));
}

#[test]
fn from_the_first_start_to_the_first_merge() {
    let passed = |step| Note::Passed { step, run: 1 };
    let c = counted(&[
        ("program", vec![Note::Opened]),
        ("web", vec![Note::StartPressed]),
        ("program", vec![Note::Started]),
        ("program", vec![passed(CODE)]),
        ("program", vec![passed(MERGE)]),
        ("web", vec![Note::Finished]),
    ]);
    assert_eq!(
        (c.started, c.merged, c.finished),
        (Some(2_000), Some(5_000), Some(6_000))
    );
    let c = counted(&[("program", vec![Note::Started, Note::Finished])]);
    assert_eq!(c.merged, Some(1_000), "沒有合併那格的「過」，用走完的時間");
}

#[test]
fn what_cannot_be_read_is_an_error_not_a_zero() {
    let none = BTreeMap::new();
    assert!(
        count(
            &[],
            &none,
            "now",
            &BTreeMap::from([("now".into(), table())])
        )
        .is_err()
    );
    let one = history(&[("web", vec![Note::Started])]);
    assert!(count(&one, &none, "now", &BTreeMap::new()).is_err());
}

#[test]
fn child_jobs_add_into_the_parent() {
    let mut top = counted(&[
        ("web", vec![Note::Started, entered(CODE, 1, 1)]),
        (
            "program",
            vec![Note::Passed {
                step: MERGE,
                run: 2,
            }],
        ),
    ]);
    let child = counted(&[
        ("program", vec![Note::Started, entered(REVIEW, 1, 1)]),
        ("program", vec![broken(CODE)]),
        ("web", vec![retried(CODE), entered(CODE, 2, 2)]),
    ]);
    let when = (top.started, top.merged);
    top.add(&child);
    assert_eq!((presses(&top), rescued(&top)), ((0, 2, 0), (1, 0)));
    assert_eq!(ai(&top), (1, 3, 0));
    assert_eq!((top.started, top.merged), when);
}

/// 正式的步驟表：合併那格只有改程式的有，AI 格子認得出來。
#[test]
fn real_tables_say_which_step_merges() {
    let real = |name: &str| -> Table {
        let path = format!("{}/../../tables/{name}.toml", env!("CARGO_MANIFEST_DIR"));
        let text = std::fs::read_to_string(path).unwrap();
        foreman_core::table::parse(&text).unwrap()
    };
    for (name, merges) in [
        ("code-change", 1),
        ("small-fix", 1),
        ("topic", 0),
        ("report", 0),
    ] {
        let table = real(name);
        let steps = steps_of(&table);
        assert_eq!(steps.iter().filter(|s| s.merge).count(), merges, "{name}");
        let is_ai = |b: &Body| matches!(b, Body::Ai { .. });
        let ai = table.steps.iter().filter(|s| is_ai(&s.body)).count();
        assert!(
            ai > 0 && steps.iter().filter(|s| s.ai).count() == ai,
            "{name}"
        );
    }
}

fn wait_set() -> Note {
    Note::WaitSet {
        on: "notice".to_string(),
        what: Some("設備到貨".to_string()),
        until: None,
        job: None,
        picked: None,
    }
}

fn wait_over() -> Note {
    Note::WaitOver {
        why: "you".to_string(),
        job: None,
    }
}

/// 停在關卡時設過等待：還停在同一關，回來後的核准照算核准；停在〔合併〕時按〔不再等待〕不是同意合併。
#[test]
fn waiting_at_a_gate_does_not_leave_it() {
    let approved = Note::Approved { step: GATE };
    let c = counted(&[
        ("program", vec![stopped(GATE, Why::Gate)]),
        ("web", vec![wait_set()]),
        ("web", vec![wait_over()]),
        ("web", vec![approved]),
    ]);
    assert_eq!(presses(&c), (1, 2, 0));
    let reason = format!("{NOT_PRESSED}：先不合");
    let c = counted(&[
        (
            "program",
            vec![stopped(
                MERGE,
                Why::Broken {
                    reason,
                    doubt: None,
                },
            )],
        ),
        ("web", vec![wait_set()]),
        ("web", vec![wait_over()]),
    ]);
    assert_eq!(presses(&c), (0, 2, 0));
}

/// 重新開啟不算按；跟著放回去的等待也不算。
#[test]
fn a_wait_put_back_on_reopening_is_not_another_press() {
    let reopened = || Note::Reopened {
        to: foreman_core::place::Place::Paused,
        from: None,
        left: None,
    };
    for more in [vec![], vec![wait_set()], vec![wait_over()]] {
        let c = counted(&[("web", [vec![reopened()], more].concat())]);
        assert_eq!(presses(&c), (0, 0, 0));
    }
}
