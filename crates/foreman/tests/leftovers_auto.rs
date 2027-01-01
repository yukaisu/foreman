//! 剩事由巡查自己接手：開成小修、同時幾件、接幾層、開不成時怎麼辦、砍在開的前後。收進小事清單之後的在 `leftovers_list.rs`。
//!
//! 邊界：資料檔、巡查、`job show` 是真的；沒有工人（`NoHand`），開出來的工作停在第一格「在跑」，要它往下走時由測試直接送結果。
//! 用假 AI 從頭走到停下的在檔尾那幾支（`flow`）。指令登記與拿回來在 `leftovers_settle.rs`。
//! 保護不到：真的 AI 分得對不對、寫得出能不能自己做（`claude_real.rs`）。
#![allow(clippy::unwrap_used, clippy::expect_used)]

mod engine_common;
mod flow_common;
mod leftovers_common;
mod store_common;

use engine_common::Point;
use flow_common::{Answer, Flow, flow, full};
use foreman::store::said::{Gave, Said, SaidOption, SaidQuestion, StartCheck};
use foreman::store::{
    Act, Actor, Brief, By, JobId, LeftoverDone, LeftoverWrite, Move, NewJob, Opening, Project,
    Publish, SettleAct, SettleHow, Shelf, TakeBackAct,
};
use foreman_core::criteria;
use foreman_core::decide::{Event, Note, Status, Why};
use foreman_core::place::Place;
use leftovers_common::*;
use std::collections::BTreeMap;
use store_common::{drop_job, dump, mark_checked, move_to, passed, snapshot_of};

/// 「AI 做得了」的收進小事清單、不開工作；「時候沒到」的開成小修，帶著原本那件的專案、主線與為什麼。
/// 其他種類、拿回來的都不開。
#[test]
fn only_what_the_program_can_do_is_taken_with_its_story() {
    let mut t = t("story");
    let over = t.wrapped(&[]);
    let from = t.left(vec![
        item("示意圖", "you"),
        item("提示的顏色", "ai"),
        due("另一頁的提示\n也寫錯", over),
        item("舊文案", "drop"),
    ]);
    assert_eq!(t.ticks(4), [3]);
    let listed = t.reader().chores(t.now).unwrap();
    assert_eq!(listed.len(), 1);
    let chore = (listed[0].what.as_str(), listed[0].from.as_str());
    assert_eq!(chore, ("提示的顏色", "工作 2"));
    // 收進小事清單是程式記的做完、拿不回來：不列在「最近關掉的」。
    let closed = t.reader().leftovers_closed(0).unwrap();
    assert!(closed.iter().all(|l| l.id != 2), "{closed:?}");
    let row = t.row(3);
    let (title, project) = (row.title.as_str(), row.project.as_str());
    assert_eq!((title, project), ("另一頁的提示 也寫錯", "foreman"));
    assert_eq!(row.stream.as_deref(), Some("首頁"));
    assert_eq!(row.purpose.as_deref(), Some("另一頁的提示\n也寫錯"));
    let about = "工作 2「改存檔失敗的提示」做完後剩下的。為什麼要處理：會看錯。建議：照畫面改";
    let said = row.about.unwrap();
    assert!(said.contains(about), "{said}");
    assert!(matches!(row.job.status, Status::Running { step: 0, .. }));
    assert_eq!((row.place, row.started), (Place::ThisWeek, true));
    let want = [
        "還有 1 件剩下的事沒處理",
        "  2 在小事清單第 1 件：提示的顏色",
        "  3 變成工作：另一頁的提示 也寫錯（工作 3「另一頁的提示 也寫錯」）",
    ];
    t.shows(from, &want);

    // 開出來的那件放棄了、又拿回來：放回清單留給使用者，不會又被自動開走（寫入那一刻也自己查）。
    let seen = t.row(3).version;
    drop_job(&t.h, 3, "不做", Actor::Cli { seen }).unwrap();
    let act = TakeBackAct {
        item: 3,
        why: words("還是要改"),
        by: By::Cli,
    };
    t.h.take_back(act).unwrap();
    t.shows(from, &["  3 時候沒到", "拿回來了：還是要改"]);
    assert!(t.ticks(3).is_empty());
    let done = t.h.leftover(LeftoverWrite::Open { item: 3 }).unwrap();
    assert_eq!(done, LeftoverDone::NotNow);
}

/// 登記過、開成工作就算處理：是最後一件時，原本那件同一筆結束。
#[test]
fn opening_the_last_one_ends_the_job_it_came_from() {
    let mut t = t("last");
    let from = t.soon(&["提示"]);
    assert_eq!(t.ticks(1), [3]);
    assert_eq!(t.status(from), Status::Done);
}

/// 自動開的同時最多三件在跑；滿了不再開一批，什麼都不寫。停下等你、問了你一題、放棄、移到以後，都讓出名額。
#[test]
fn at_most_three_run_and_whatever_stops_frees_a_slot() {
    type Free = fn(&T, JobId);
    let ways: [(&str, Free); 4] = [
        ("wait", |t, job| t.written(job)),
        ("ask", |t, job| {
            let option = |key: &str| SaidOption {
                key: key.to_string(),
                text: key.to_string(),
                outcome: key.to_string(),
                recommended: key == "a",
                goes: None,
            };
            let question = SaidQuestion {
                text: "哪一個".to_string(),
                context: None,
                options: vec![option("a"), option("b")],
                default: "a".to_string(),
                due_hours: 168,
                undoable: false,
                needs_you: None,
                why: None,
                redo: None,
            };
            let gave = Gave {
                lines: vec![("asks".to_string(), serde_json::json!("要問你"))],
                questions: vec![question],
                ..Gave::default()
            };
            let asked = Event::Asked { run: 1, count: 1 };
            let act = Act::new(job, asked, Actor::Program);
            let said = Some(Said::Gave(gave));
            t.h.apply(Act { said, ..act }).unwrap();
            assert!(matches!(t.status(job), Status::Running { .. }));
        }),
        ("drop", |t, job| {
            let seen = t.row(job).version;
            drop_job(&t.h, job, "不做", Actor::Cli { seen }).unwrap();
        }),
        ("later", |t, job| {
            let seen = t.row(job).version;
            move_to(&t.h, job, Move::To(Shelf::Later), Actor::Cli { seen }).unwrap();
        }),
    ];
    let three = [("甲", "ai"), ("乙", "ai"), ("丙", "ai")];
    for (name, free) in ways {
        let mut t = t(&format!("slots-{name}"));
        // 同一個專案一次只有一批，所以分在四個專案。工作 1～4 是來源。
        let from = ["一", "二", "三", "四"].map(|p| t.wrapped_in(p, &three));
        assert_eq!(t.ticks(12).len(), 3, "{name}");
        // 名額滿了照樣收進清單，來源走得完。
        assert_eq!(from.map(|j| t.status(j)), [(); 4].map(|()| Status::Done));
        let waiting = |t: &T| t.reader().chores(t.now).unwrap().pop().unwrap();
        let last = waiting(&t);
        assert_eq!(
            last.status, "排隊中：自動建立的工作已有 3 件執行中",
            "{name}"
        );
        let before = dump(&t.db);
        assert!(t.ticks(3).is_empty(), "{name}");
        // 列出來之後才滿的：寫入那一刻自己再查一次。
        let project = last.project;
        let batch = LeftoverWrite::Batch { project };
        let done = t.h.leftover(batch).unwrap();
        assert_eq!(done, LeftoverDone::NotNow, "{name}");
        assert_eq!(dump(&t.db), before, "{name}：名額滿了還寫東西");

        free(&t, 6);
        assert_eq!(t.ticks(3), [8], "{name}");
        assert!(waiting(&t).status.starts_with("這一批，工作"), "{name}");
    }
}

/// 使用者或編輯器裡的 AI 登記成「變成哪件工作」的，不占程式的名額。
#[test]
fn jobs_people_registered_do_not_take_a_slot() {
    let mut t = t("people");
    t.wrapped(&[("甲", "you")]);
    let other = NewJob {
        snapshot: snapshot_of(WRAP, "做一件事"),
        given: BTreeMap::new(),
        opening: Opening::StartNow,
        ..store_common::new_job("別件")
    };
    let id = t.h.open_job(other).unwrap();
    let settle = SettleAct {
        item: 1,
        how: SettleHow::Job { id },
        said: None,
        by: By::Cli,
    };
    t.h.settle(settle).unwrap();
    for p in ["一", "二", "三", "四"] {
        t.wrapped_in(p, &[("甲", "ai"), ("乙", "ai"), ("丙", "ai")]);
    }
    assert_eq!(t.ticks(15), [7, 8, 9], "登記的那件還在跑，仍開得出三批");
}

/// 自動接著做兩層：第三層剩下的留給你看。人登記的不算一層。
#[test]
fn the_third_layer_is_left_to_you() {
    let mut t = t("layers");
    let list = || vec![item("甲", "ai"), item("乙", "ai"), item("丙", "ai")];
    t.left(list());
    assert_eq!(t.ticks(4), [2]);
    t.hand_over(2, list(), &[1, 2, 3], &[]);
    assert_eq!(t.ticks(4), [3], "第一批做完剩的還會湊成一批");
    t.hand_over(
        3,
        vec![item("再下一頁", "ai"), item("要你選", "you")],
        &[4, 5, 6],
        &[],
    );
    let note = "已經是自動接著做的第 2 層，交給你看";
    t.shows(3, &[note, "AI 做得了：再下一頁"]);
    assert!(t.ticks(3).is_empty(), "第二批剩的不再收進清單");

    // 寫入那一刻也自己查一次層數，不靠存的時候標過。
    let conn = rusqlite::Connection::open(&t.db).unwrap();
    let sql = "UPDATE leftovers SET yours = 0, note = NULL WHERE job_id = 3";
    assert_eq!(conn.execute(sql, []).unwrap(), 2);
    assert!(t.ticks(3).is_empty());
    t.shows(3, &[note]);
    assert!(t.reader().chores(t.now).unwrap().is_empty());

    // 人登記的那件：它剩下的從頭算。
    let by_hand = t.left(list());
    let how = SettleHow::Job { id: by_hand };
    let (said, by) = (None, By::Cli);
    let item = t.reader().leftovers(3).unwrap()[1].id;
    let act = SettleAct {
        item,
        how,
        said,
        by,
    };
    t.h.settle(act).unwrap();
    assert_eq!(t.ticks(4).len(), 1, "人接過手的不算自動接著做");
}

/// 小修流程沒發布：不開、寫明原因，十分鐘試一次；發布之後自己補開。重開程式馬上再試。
#[test]
fn an_unpublished_flow_waits_and_recovers() {
    for restart in [false, true] {
        let mut t = bare(&format!("unpublished-{restart}"));
        let from = t.soon(&["提示"]);
        assert!(t.ticks(2).is_empty());
        t.shows(
            from,
            &[
                "尚未自動建立：小修的步驟表（small-fix）尚未發布",
                "還有 1 件",
            ],
        );
        t.publish(SMALL);
        if restart {
            t.engine = engine(&t.dir, &t.h, None);
            assert_eq!(t.ticks(1), [3]);
        } else {
            assert!(t.tick_after(9 * MINUTE).opened.is_empty(), "還沒到十分鐘");
            assert_eq!(t.tick_after(MINUTE).opened, [3]);
            let row = &t.reader().leftovers(from).unwrap()[0];
            assert_eq!(row.note, None, "開成了，舊的原因要清掉");
        }
        assert_eq!(t.status(from), Status::Done);
    }
}

/// 專案還沒查過能不能跑：不開、寫明原因，也不擋後面別的專案的；查過就補開。
#[test]
fn a_project_not_checked_yet_waits() {
    let mut t = bare("unchecked");
    let open = "[[step]]\nid = \"open\"\nkind = \"program\"\naction = \"open-workspace\"\n";
    t.publish(&SMALL.replacen("[[step]]\n", &format!("{open}[[step]]\n"), 1));
    let checks = Some("scripts/check.sh".to_string());
    t.h.set_project(
        Project {
            checks,
            ..project()
        },
        By::Cli,
    )
    .unwrap();
    let from = t.soon(&["提示"]);
    let three = [("甲", "ai"), ("乙", "ai"), ("丙", "ai")];
    t.wrapped_in("別的專案", &three);
    mark_checked(&t.db, "別的專案");
    assert_eq!(t.ticks(5), [4]);
    t.shows(from, &["尚未自動建立：", "尚未檢查能否執行"]);
    mark_checked(&t.db, "foreman");
    assert_eq!(t.tick_after(10 * MINUTE).opened, [5]);
}

/// 原本那件移出本週：不開、寫明要怎樣才會開；放回來按開始就開。
#[test]
fn it_waits_until_the_job_is_back_this_week() {
    let mut t = t("shelf");
    let from = t.soon(&["提示"]);
    move_to(&t.h, from, Move::To(Shelf::Later), Actor::Program).unwrap();
    assert!(t.ticks(2).is_empty());
    t.shows(from, &["工作 2 放回本週、按開始之後才會開"]);
    move_to(&t.h, from, Move::To(Shelf::ThisWeek), Actor::Program).unwrap();
    assert!(t.ticks(2).is_empty(), "還沒按開始");
    move_to(&t.h, from, Move::Start, Actor::Program).unwrap();
    assert_eq!(t.ticks(1), [3]);
}

/// 砍在開的前後，重開都只有一件。
#[test]
fn a_kill_around_opening_still_opens_exactly_one() {
    for (point, before) in [(Point::BeforeLeftover, 0), (Point::AfterLeftover, 1)] {
        let mut t = t(&format!("kill-{point:?}"));
        let from = t.soon(&["提示"]);
        t.engine = engine(&t.dir, &t.h, Some((point, 1)));
        t.now += 1_000;
        let report = t.engine.tick(t.now);
        assert!(report.is_err() || !report.unwrap().errors.is_empty());
        let made = |t: &T| t.reader().leftovers(from).unwrap()[0].became_job.is_some();
        assert_eq!(made(&t), before == 1, "{point:?}");
        t.engine = engine(&t.dir, &t.h, None);
        assert_eq!(t.ticks(4).len(), 1 - before, "{point:?}");
        assert!(made(&t) && t.reader().job(4).unwrap().is_none());
        assert_eq!(t.status(from), Status::Done);
    }
}

// ---- 動手前再看一次、不等你按〔開始〕 ----

impl T {
    /// 開好一件自動開的小修，停在寫要改什麼；專案登記過、`auto_start` 是 `on`。
    fn opened(name: &str, on: bool) -> (T, JobId) {
        let mut t = bare(name);
        t.publish(&small_with_criteria());
        t.h.set_project(project(), By::Cli).unwrap();
        if on {
            auto_on(&t.db);
        }
        t.soon(&["提示"]);
        assert_eq!(t.ticks(1), [3]);
        (t, 3)
    }

    fn sql(&self, sql: &str) {
        let conn = rusqlite::Connection::open(&self.db).unwrap();
        assert_eq!(conn.execute(sql, []).unwrap(), 1, "{sql}");
    }

    fn auto_started(&self, job: JobId) -> bool {
        let all = self.reader().history(job).unwrap();
        (all.iter()).any(|h| h.note == Note::AutoStarted { step: 1 })
    }
}

/// 專案設了、AI 說能自己做：走到〔開始〕那一筆就過。其他每一種少一樣都停下等你。
#[test]
fn it_starts_by_itself_only_when_everything_agrees() {
    type Twist = fn(&T);
    let none: Twist = |_| {};
    let cases: [(&str, bool, Option<bool>, Twist, bool); 7] = [
        ("all", true, Some(true), none, true),
        ("project-off", false, Some(true), none, false),
        ("ai-says-no", true, Some(false), none, false),
        ("ai-silent", true, None, none, false),
        // 人登記成這件的，不算程式開的。
        (
            "by-hand",
            true,
            Some(true),
            |t| t.sql("UPDATE leftovers SET actor = 'cli', go = 1"),
            false,
        ),
        // 專案換過位置：設定跟著關掉。
        (
            "moved",
            true,
            Some(true),
            |t| {
                let path = "/work/other".to_string();
                t.h.set_project(Project { path, ..project() }, By::Cli)
                    .unwrap();
            },
            false,
        ),
        // 位置沒變、遠端換成別的 repo：小修改的是遠端那個，一樣關掉。
        (
            "other-remote",
            true,
            Some(true),
            |t| {
                let remote = Some("https://example.com/other.git".to_string());
                t.h.set_project(
                    Project {
                        remote,
                        ..project()
                    },
                    By::Cli,
                )
                .unwrap();
            },
            false,
        ),
    ];
    for (name, on, go, twist, passes) in cases {
        let (t, job) = T::opened(&format!("start-{name}"), on);
        twist(&t);
        t.checked(job, 1, go);
        assert_eq!(t.at_start(job), !passes, "{name}：{:?}", t.status(job));
        assert_eq!(t.auto_started(job), passes, "{name}");
        if passes {
            assert!(matches!(t.status(job), Status::Running { step: 2, .. }));
            t.shows(job, &["開始", "由程式過了：AI 看過說能自己做"]);
        }
        if go == Some(false) {
            for id in [2, job] {
                t.shows(id, &["AI 看過，說不該自己做：要使用者選"]);
            }
        }
    }
}

/// 不等你的只有〔開始〕：同一件做完之後第一次走到〔合併〕、改太多那關、一般關卡，都停下等你。
#[test]
fn no_other_gate_is_passed_for_you() {
    for ask in ["ask = \"merge\"", "ask = \"over_size\"", ""] {
        let mut t = bare(&format!("other-gate-{}", ask.len()));
        let gate = format!("[[step]]\nid = \"next\"\nkind = \"gate\"\ntitle = \"再看\"\n{ask}\n");
        let wrap = "[[step]]\nid = \"wrap-up\"";
        t.publish(&small_with_criteria().replacen(wrap, &format!("{gate}{wrap}"), 1));
        t.h.set_project(project(), By::Cli).unwrap();
        auto_on(&t.db);
        t.soon(&["提示"]);
        assert_eq!(t.ticks(1), [3]);
        t.checked(3, 1, Some(true));
        let Status::Running { step: 2, run, .. } = t.status(3) else {
            panic!("{ask}：該自己開工：{:?}", t.status(3));
        };
        t.give(3, run, &[]);
        let status = t.status(3);
        let why = Why::Gate;
        assert!(
            matches!(&status, Status::WaitingYou { step: 3, why: w, .. } if *w == why),
            "{ask}：{status:?}"
        );
    }
}

/// 停下等你之後：專案才設定、有人改了怎樣算做完、你按過〔修改方向〕，都不會自己過。
#[test]
fn once_it_waits_for_you_only_you_can_start_it() {
    let (t, job) = T::opened("start-later", false);
    t.checked(job, 1, Some(true));
    assert!(t.at_start(job));
    auto_on(&t.db);
    let seen = t.row(job).version;
    let edit = Event::SetCriteria {
        items: vec!["提示跟畫面一樣".to_string()],
        why: "漏寫".to_string(),
    };
    store_common::send(&t.h, job, edit, Actor::Cli { seen }).unwrap();
    assert!(t.at_start(job), "改條件不能讓它開工：{:?}", t.status(job));

    let Status::WaitingYou { run, .. } = t.status(job) else {
        panic!("{:?}", t.status(job));
    };
    let seen = t.row(job).version;
    let note = "改另一頁".to_string();
    store_common::send(&t.h, job, Event::Reject { run, note }, Actor::Web { seen }).unwrap();
    let Status::Running { step: 0, run, .. } = t.status(job) else {
        panic!("該回去重寫：{:?}", t.status(job));
    };
    t.checked(job, run, Some(true));
    assert!(t.at_start(job), "改過方向的要等你：{:?}", t.status(job));
    assert!(!t.auto_started(job));
}

/// 只有第一個 AI 格說的算：做完那格順手填了，不會改掉動手前的結論。
#[test]
fn a_later_step_cannot_change_the_check() {
    let (t, job) = T::opened("start-kept", true);
    t.checked(job, 1, Some(false));
    t.start(job);
    let Status::Running { run, .. } = t.status(job) else {
        panic!("{:?}", t.status(job));
    };
    let gave = Gave {
        leftovers: Some(Vec::new()),
        prevent: Some(Box::new(store_common::no_lesson())),
        start_check: Some(StartCheck {
            go: true,
            why: "做完了".to_string(),
            look_on: None,
        }),
        ..Gave::default()
    };
    let act = Act::new(job, passed(run, None), Actor::Program);
    let said = Some(Said::Gave(gave));
    t.h.apply(Act { said, ..act }).unwrap();
    assert_eq!(t.status(job), Status::Done);
    t.shows(2, &["AI 看過，說不該自己做：要使用者選"]);
}

/// 真的派工單、題目、收結果（AI 是測試的函式）：只有自動開的那件、第一個 AI 格被要求先看；
/// 設了的一路做到底，沒設的、AI 說不行的停在〔開始〕。使用者自己開的小修，設了也停。
#[test]
fn the_ai_is_asked_first_and_the_job_runs_or_waits() {
    const ASK: &str = "## 先看這件是不是真的能自己做";
    for (name, on, go) in [
        ("on", true, true),
        ("off", false, true),
        ("no", true, false),
    ] {
        let mut f: Flow = flow(&format!("auto-{name}"), move |o| {
            let mut form = full(o);
            if o.check_first {
                form["start_check"] = serde_json::json!({"go": go, "why": "看過了"});
            }
            if o.job == 2 && o.step_name == "handoff" {
                form["leftovers"] = serde_json::json!([{"what": "提示", "why": "寫錯", "kind": "later",
                    "kind_why": "等工作 1", "advice": "照畫面", "wait_job": 1}]);
            }
            Answer::passed(form)
        });
        let publish = Publish {
            snapshot: snapshot_of(SMALL, "做一件事"),
            trial: false,
            why: words("改版"),
        };
        f.h.publish_table(publish, By::Cli).unwrap();
        f.h.set_project(project(), By::Cli).unwrap();
        if on {
            auto_on(&f.db);
        }
        let read = |_: &str| Ok("做一件事".to_string());
        for id in [1, 2] {
            f.open(WRAP, &read, &[], Brief::default());
            f.until_it_stops(id);
        }
        f.tick_after(1_000);
        let end = f.until_it_stops(3);
        assert_eq!(end == Status::Done, on && go, "{name}：{end:?}");
        if end != Status::Done {
            f.until_gate(3, "start-ok");
        }
        // 每一格的題目：只有自動開的那件的 brief 有這一段。
        let steps: Vec<(String, bool)> = (f.sys.asked.borrow().iter())
            .map(|(s, _, text)| (s.clone(), text.contains(ASK)))
            .collect();
        let mut want = vec![
            ("handoff".to_string(), false),
            ("handoff".to_string(), false),
            ("brief".to_string(), true),
        ];
        want.extend((end == Status::Done).then(|| ("handoff".to_string(), false)));
        assert_eq!(steps, want, "{name}");
        assert!(
            f.asked("brief", 1)
                .contains("短句「你要的」（want）和「要改什麼」全文的第一句都先寫這個原因")
        );

        let mine = f.open(SMALL, &read, &[], Brief::default());
        f.until_gate(mine, "start-ok");
        let (_, _, text) = f.sys.asked.borrow().last().unwrap().clone();
        assert!(!text.contains(ASK), "使用者自己開的不用先看");
    }
}

/// 專案沒登記：不開小修、寫明原因；登記後補開。
#[test]
fn an_unregistered_project_never_opens_a_small_fix() {
    let mut t = t("no-project");
    let from = t.soon(&["提示"]);
    rusqlite::Connection::open(&t.db)
        .unwrap()
        .execute("DELETE FROM projects", [])
        .unwrap();
    assert!(t.ticks(2).is_empty());
    t.shows(from, &["尚未自動建立：專案 foreman 還沒登記"]);
    t.h.set_project(project(), By::Cli).unwrap();
    assert_eq!(t.tick_after(10 * MINUTE).opened, [3]);
}

/// 剩下的事寫了 `Fix #12`、開成會開 PR 的小修：標題插「工作單」，目標照原文。
#[test]
fn a_leftover_that_would_close_an_issue_opens_with_a_rewritten_title() {
    let mut t = bare("closing");
    let cells = ["open-workspace", "open-branch", "push-branch", "open-pr"]
        .map(|a| format!("[[step]]\nid = \"{a}\"\nkind = \"program\"\naction = \"{a}\"\n"))
        .concat();
    let handoff = "[[step]]\nid = \"handoff\"";
    t.publish(&SMALL.replacen(handoff, &format!("{cells}{handoff}"), 1));
    let shop = Project {
        remote: Some("https://github.com/o/shop.git".to_string()),
        checks: Some("scripts/check.sh".to_string()),
        ..project()
    };
    t.h.set_project(shop, By::Cli).unwrap();
    mark_checked(&t.db, "foreman");
    t.soon(&["Fix #12 登入頁的錯字"]);
    assert_eq!(t.ticks(1), [3]);
    let row = t.row(3);
    assert_eq!(row.title, "Fix 工作單 #12 登入頁的錯字");
    assert_eq!(row.purpose.as_deref(), Some("Fix #12 登入頁的錯字"));
}

/// 自動開的小修條件已經鎖了，換到〔開始〕那關改了名的新版、退回重寫又交了不同的條件：要停下等人，不能自己核准。
#[test]
fn a_renamed_start_gate_never_swaps_locked_criteria() {
    let (t, job) = T::opened("rt-renamed", true);
    t.checked(job, 1, Some(true));
    let gate = "id = \"start-ok\"";
    let new = small_with_criteria().replace(gate, "id = \"begin\"");
    t.publish(&new);
    let Status::Running { run, .. } = t.status(job) else {
        panic!()
    };
    t.h.apply(Act::new(
        job,
        Event::Failed {
            run,
            reason: "做不出來".into(),
        },
        Actor::Program,
    ))
    .unwrap();
    let seen = t.row(job).version;
    t.h.switch_table(foreman::store::SwitchAct {
        job,
        to: 2,
        how: foreman::store::SwitchHow::MoveBack { to: "brief".into() },
        why: words("重想"),
        seen,
        by: By::Cli,
    })
    .unwrap();
    let Status::Running { step: 0, run, .. } = t.status(job) else {
        panic!("{:?}", t.status(job))
    };
    let gave = Gave {
        texts: vec![("direction".to_string(), "改".to_string())],
        start_check: Some(StartCheck {
            go: true,
            why: "x".into(),
            look_on: None,
        }),
        ..Gave::default()
    };
    let report = criteria::Report {
        criteria: Some(vec!["放寬了".to_string()]),
        judged: None,
    };
    let act = Act::new(
        job,
        Event::Passed {
            run,
            facts: BTreeMap::new(),
            children: None,
            report,
        },
        Actor::Program,
    );
    t.h.apply(Act {
        said: Some(Said::Gave(gave)),
        ..act
    })
    .unwrap();
    let job = t.row(job).job;
    assert!(
        matches!(job.status, Status::WaitingYou { why: Why::Gate, .. }),
        "{:?}",
        job.status
    );
    assert_eq!(job.criteria.locked.unwrap().version, 1, "沒人核准就換了");
}
