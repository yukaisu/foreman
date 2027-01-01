//! 換版的規則（`switch`）：兩版逐格比、一件工作相對新版的位置、換法做不做得到與換過去的狀態。
//!
//! 邊界：表是寫在這裡的小表，用 `snapshot::freeze` 凍結（提示詞、腳本內容由測試給）；工作由測試手送事件走到
//! 要的狀態，或直接組一份。沒有資料檔、沒有真的 AI 或對外動作（寫入端在 `foreman/tests/job_switch.rs`）。
//! 不能換的比完整的問題清單（種類＋格子名），不比句子；只有 `Display` 那支看句子裡有沒有格子名。
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::too_many_lines)]

use foreman_core::criteria::{Criteria, Locked, Report};
use foreman_core::decide::{
    ChildSpec, Event, Feedback, Job, Refusal, Status, Why, decide, new_job,
};
use foreman_core::snapshot::{Frozen, freeze};
use foreman_core::switch::{How, Mark, Position, SwitchProblem, diff, plan, position, undo};
use foreman_core::table::{FileError, Table, Value};
use std::collections::BTreeMap;

// ───────────── 小工具 ─────────────

/// 凍結一份表名 `name` 的表；提示詞、腳本的內容先看 `files`，沒列的給「<路徑> 的內容」。
fn frozen_named(name: &str, body: &str, files: &[(&str, &str)]) -> Frozen {
    let text = format!("format = 1\nname = \"{name}\"\ntitle = \"示範\"\n{body}");
    let read = |rel: &str| -> Result<String, FileError> {
        Ok(files
            .iter()
            .find(|(p, _)| *p == rel)
            .map_or(format!("{rel} 的內容"), |(_, c)| c.to_string()))
    };
    freeze(&text, &read)
        .unwrap_or_else(|p| panic!("測試裡的表寫錯：{p:#?}\n{text}"))
        .1
}
fn frozen(body: &str) -> Frozen {
    frozen_named("t", body, &[])
}
fn ai(id: &str) -> String {
    format!("[[step]]\nid = \"{id}\"\nkind = \"ai\"\nprompt = \"{id}.md\"\n")
}
fn ai_back(id: &str, to: &str, max: u32) -> String {
    format!(
        "{}on_fail = {{ back_to = \"{to}\", max = {max} }}\n",
        ai(id)
    )
}
fn gate(id: &str) -> String {
    format!("[[step]]\nid = \"{id}\"\nkind = \"gate\"\ntitle = \"看 {id}\"\n")
}
fn prog(id: &str, action: &str) -> String {
    format!("[[step]]\nid = \"{id}\"\nkind = \"program\"\naction = \"{action}\"\n")
}
fn ext(id: &str) -> String {
    prog(id, "fake-external")
}
fn kids(id: &str, from: &str) -> String {
    format!("[[step]]\nid = \"{id}\"\nkind = \"children\"\nfrom = \"{from}\"\n")
}
fn kid() -> ChildSpec {
    ChildSpec {
        table: "t".to_string(),
        title: "子".to_string(),
        facts: BTreeMap::new(),
    }
}
fn passed(run: u64) -> Event {
    Event::Passed {
        run,
        facts: BTreeMap::new(),
        children: None,
        report: Report::default(),
    }
}
fn run_of(job: &Job) -> u64 {
    job.status.run().expect("這個狀態要有編號")
}

/// 送一件事；能往下走就連走到要等外面（跟資料檔那層的連走一樣）。
fn send(t: &Table, job: &Job, event: Event) -> Job {
    let mut j = decide(t, job, &event)
        .unwrap_or_else(|r| panic!("{event:?} 被拒絕：{r:?}，狀態 {:?}", job.status))
        .job;
    while matches!(j.status, Status::Ready { .. }) {
        j = decide(t, &j, &Event::Next).unwrap().job;
    }
    j
}
fn started(t: &Table) -> Job {
    send(t, &new_job(t, BTreeMap::new()).unwrap(), Event::Start)
}
/// 往下推一步：在跑的送「過」、等你的核准、等子工作的送子工作都結束。
fn advance(t: &Table, job: &Job) -> Job {
    let run = run_of(job);
    match job.status {
        Status::Running { .. } => send(t, job, passed(run)),
        Status::WaitingYou { .. } => send(t, job, Event::Approve { run }),
        _ => send(t, job, Event::ChildrenDone { run, cancelled: 0 }),
    }
}
/// 一路往下推，直到停在名字是 `at` 的格子。
fn drive_to(t: &Table, mut job: Job, at: &str) -> Job {
    for _ in 0..50 {
        let step = match job.status {
            Status::Running { step, .. }
            | Status::WaitingYou { step, .. }
            | Status::WaitingChildren { step, .. } => step,
            ref other => panic!("走不到 {at}：停在 {other:?}"),
        };
        if t.steps[step].id == at {
            return job;
        }
        job = advance(t, &job);
    }
    panic!("走不到 {at}");
}
fn step_name(t: &Table, job: &Job) -> String {
    let s = match job.status {
        Status::Ready { step }
        | Status::Running { step, .. }
        | Status::WaitingYou { step, .. }
        | Status::WaitingChildren { step, .. }
        | Status::Halted { step } => step,
        ref other => panic!("沒有停的格子：{other:?}"),
    };
    t.steps[s].id.clone()
}
fn back(to: &str) -> How {
    How::MoveBack {
        to: to.to_string(),
        why: "新加的要補看".to_string(),
    }
}
fn refused(job: &Job, old: &Frozen, new: &Frozen, how: &How) -> Vec<SwitchProblem> {
    match plan(job, old, new, how) {
        Ok(p) => panic!("該不收卻收了：{:?}", p.job.status),
        Err(problems) => problems,
    }
}
fn s(x: &str) -> String {
    x.to_string()
}
/// 一路往下推到做完；走不完就失敗。
fn finish(t: &Table, mut job: Job) -> Job {
    for _ in 0..50 {
        if job.status == Status::Done {
            return job;
        }
        job = advance(t, &job);
    }
    panic!("走不完：{:?}", job.status);
}

// ───────────── 逐格比 ─────────────

#[test]
fn diff_marks_each_step_by_name_and_counts_file_content_as_a_change() {
    let old = frozen_named(
        "t",
        &format!("{}{}{}{}", gate("a"), ai("b"), gate("gone"), gate("c")),
        &[("b.md", "舊的說明")],
    );
    let new = frozen_named(
        "t",
        &format!(
            "{}{}{}[[step]]\nid = \"c\"\nkind = \"gate\"\ntitle = \"換了標題\"\n",
            gate("new"),
            ai("b"),
            gate("a")
        ),
        &[("b.md", "新的說明")],
    );
    let d = diff(&old, &new);
    assert_eq!(
        d.old,
        vec![
            (s("a"), Mark::Same),
            (s("b"), Mark::Changed),
            (s("gone"), Mark::Removed),
            (s("c"), Mark::Changed)
        ]
    );
    assert_eq!(
        d.new,
        vec![
            (s("new"), Mark::Added),
            (s("b"), Mark::Changed),
            (s("a"), Mark::Same),
            (s("c"), Mark::Changed)
        ]
    );
}

/// 中文名只給人看：只改 `label`（補上、改字、拿掉）不算格子改了，不然補一次中文名每件舊工作都要重判。
/// 同時改了別的欄位照樣算改了。
#[test]
fn diff_ignores_a_change_of_label_only() {
    let t4 = |body: &str| {
        let text = format!("format = 4\nname = \"t\"\ntitle = \"示範\"\n{body}");
        freeze(&text, &|rel: &str| Ok(format!("{rel} 的內容")))
            .unwrap_or_else(|p| panic!("測試裡的表寫錯：{p:#?}\n{text}"))
            .1
    };
    let old = t4(&format!("{}{}{}", ai("a"), ai("b"), gate("g")));
    let new = t4(&format!(
        "{}label = \"寫計畫\"\n{}[[step]]\nid = \"g\"\nkind = \"gate\"\ntitle = \"看 g\"\nlabel = \"等你看\"\n",
        ai("a"),
        ai_back("b", "a", 2),
    ));
    let d = diff(&old, &new);
    assert_eq!(
        d.old,
        vec![
            (s("a"), Mark::Same),
            (s("b"), Mark::Changed),
            (s("g"), Mark::Same)
        ],
        "只改中文名的 a、g 該是沒變；b 多了退回規則該是改了"
    );
    assert_eq!(
        diff(&new, &old).old[0],
        (s("a"), Mark::Same),
        "拿掉中文名也不算改了"
    );
}

/// 看板欄（`column`）也只給人看：補上、改掉都不算格子改了；要不要寫說明卡（`card`）會多一件要交的，算改了。
#[test]
fn diff_ignores_the_board_column_but_not_the_card() {
    let t16 = |a: &str, b: &str| {
        let text = format!(
            "format = 16\nname = \"t\"\ntitle = \"示範\"\n{}{a}\n{}{b}\n",
            ai("a"),
            ai("b")
        );
        freeze(&text, &|rel: &str| Ok(format!("{rel} 的內容")))
            .unwrap()
            .1
    };
    let old = t16("", "");
    let new = t16("column = \"goal\"", "card = \"ask\"");
    let want = vec![(s("a"), Mark::Same), (s("b"), Mark::Changed)];
    assert_eq!(diff(&old, &new).old, want);
}

// ───────────── 位置 ─────────────

#[test]
fn position_uses_new_order_even_when_steps_only_moved() {
    // 第 3 輪審查的原型：舊 g → sec → h 停在 g；新 sec → g → h，三格都沒改，sec 照新版接著走一次都沒進。
    let old = frozen(&format!("{}{}{}", gate("g"), gate("sec"), gate("h")));
    let new = frozen(&format!("{}{}{}", gate("sec"), gate("g"), gate("h")));
    let job = started(&old.table);
    let d = diff(&old, &new);
    assert!(d.new.iter().all(|(_, m)| *m == Mark::Same));
    let p = position(&job, &old.table, &new.table, &d);
    assert_eq!(
        p,
        Position {
            at: Some(s("g")),
            boundary: 1,
            at_changed: false,
            changed_before: vec![],
            skipped: vec![s("sec")],
            repeated: vec![],
            after: vec![],
        }
    );
    // 停在 sec（g 走過了），新版把 g 排到 sec 後面＝會再走一次。
    let job_at_sec = drive_to(&old.table, started(&old.table), "sec");
    let p = position(&job_at_sec, &old.table, &new.table, &d);
    assert_eq!(
        (p.boundary, p.skipped, p.repeated),
        (0, vec![], vec![s("g")])
    );
}

#[test]
fn position_lists_changes_on_both_sides_of_where_it_stopped() {
    // 舊 a → b → c → d 停在 c；新 a(改) → b → c(改) → x(新) → d：前面走過的改了、停的改了、後面多一格。
    let old = frozen(&format!(
        "{}{}{}{}",
        gate("a"),
        gate("b"),
        gate("c"),
        gate("d")
    ));
    let new = frozen(&format!(
        "[[step]]\nid = \"a\"\nkind = \"gate\"\ntitle = \"改了\"\n{}[[step]]\nid = \"c\"\nkind = \"gate\"\ntitle = \"改了\"\n{}{}",
        gate("b"),
        gate("x"),
        gate("d")
    ));
    let job = drive_to(&old.table, started(&old.table), "c");
    let p = position(&job, &old.table, &new.table, &diff(&old, &new));
    assert_eq!(p.at, Some(s("c")));
    assert!(p.at_changed);
    assert_eq!(p.changed_before, vec![s("a")]);
    assert_eq!(p.after, vec![s("x")]);
    assert!(p.straddles());
    // 停在 a：改動只在它自己與後面，不算橫跨。
    let at_a = started(&old.table);
    assert!(!position(&at_a, &old.table, &new.table, &diff(&old, &new)).straddles());
}

// ───────────── 換法：每條檢查一支不過、一支過 ─────────────

#[test]
fn other_table_same_version_and_finished_are_refused() {
    let body = format!("{}{}", gate("a"), gate("b"));
    let old = frozen(&body);
    let other = frozen_named("u", &body, &[]);
    let job = started(&old.table);
    assert_eq!(
        refused(&job, &old, &other, &How::MoveOn),
        vec![SwitchProblem::OtherTable {
            from: s("t"),
            to: s("u")
        }]
    );
    assert_eq!(
        refused(&job, &old, &old, &How::MoveOn),
        vec![SwitchProblem::SameVersion]
    );
    let done = finish(&old.table, job.clone());
    let newer = frozen(&format!("{}{}{}", gate("a"), gate("b"), gate("c")));
    assert_eq!(
        refused(&done, &old, &newer, &How::MoveOn),
        vec![SwitchProblem::Finished]
    );
    assert!(plan(&job, &old, &newer, &How::MoveOn).is_ok());
}

#[test]
fn running_job_is_refused_until_it_stops() {
    let old = frozen(&format!("{}{}", ai("a"), gate("b")));
    let new = frozen(&format!("{}{}{}", ai("a"), gate("x"), gate("b")));
    let job = started(&old.table);
    assert!(matches!(job.status, Status::Running { .. }));
    assert_eq!(
        refused(&job, &old, &new, &How::MoveOn),
        vec![SwitchProblem::Running { step: s("a") }]
    );
    let at_gate = send(&old.table, &job, passed(run_of(&job)));
    assert!(plan(&at_gate, &old, &new, &How::MoveOn).is_ok());
}

#[test]
fn move_on_needs_the_same_step_with_the_same_kind() {
    let old = frozen(&format!("{}{}", gate("a"), gate("g")));
    let job = drive_to(&old.table, started(&old.table), "g");
    let gone = frozen(&format!("{}{}", gate("a"), gate("h")));
    assert_eq!(
        refused(&job, &old, &gone, &How::MoveOn),
        vec![SwitchProblem::StepGone { step: s("g") }]
    );
    let kind = frozen(&format!("{}{}", gate("a"), ai("g")));
    assert_eq!(
        refused(&job, &old, &kind, &How::MoveOn),
        vec![SwitchProblem::KindChanged { step: s("g") }]
    );
    let fine = frozen(&format!(
        "{}[[step]]\nid = \"g\"\nkind = \"gate\"\ntitle = \"新標題\"\n",
        gate("a")
    ));
    let p = plan(&job, &old, &fine, &How::MoveOn).unwrap();
    assert!(matches!(
        p.job.status,
        Status::WaitingYou {
            step: 1,
            why: Why::Gate,
            ..
        }
    ));
}

#[test]
fn move_on_waiting_for_a_fact_needs_the_fact_in_the_new_version() {
    let facts = "[facts.n]\ntype = \"int\"\ngiven = true\n";
    let old = frozen(&format!(
        "{facts}{}when = [{{ fact = \"n\", op = \"gt\", value = 1 }}]\n",
        gate("a")
    ));
    let job = Job {
        status: Status::WaitingYou {
            step: 0,
            run: 1,
            why: Why::MissingFact { fact: s("n") },
        },
        facts: BTreeMap::new(),
        lists: BTreeMap::new(),
        entries: BTreeMap::new(),
        backs: BTreeMap::new(),
        feedback: vec![],
        last_run: 1,
        lost: BTreeMap::new(),
        stalled: BTreeMap::new(),
        criteria: Default::default(),
        conflicts: BTreeMap::new(),
        looked: String::new(),
        wake: Default::default(),
        plan_held: false,
    };
    let without = frozen(&gate("a"));
    assert_eq!(
        refused(&job, &old, &without, &How::MoveOn),
        vec![SwitchProblem::FactGone { fact: s("n") }]
    );
    let with = frozen(&format!(
        "{facts}{}when = [{{ fact = \"n\", op = \"gt\", value = 1 }}]\n{}",
        gate("a"),
        gate("b")
    ));
    assert!(plan(&job, &old, &with, &How::MoveOn).is_ok());
}

#[test]
fn fact_with_a_different_type_in_the_new_version_is_refused() {
    let old = frozen(&format!(
        "[facts.extra]\ntype = \"bool\"\ngiven = true\n{}",
        gate("a")
    ));
    let new = frozen(&format!(
        "[facts.extra]\ntype = \"int\"\ngiven = true\n{}{}",
        gate("a"),
        gate("b")
    ));
    let given = BTreeMap::from([(s("extra"), Value::Bool(true))]);
    let job = send(
        &old.table,
        &new_job(&old.table, given).unwrap(),
        Event::Start,
    );
    assert_eq!(
        refused(&job, &old, &new, &How::MoveOn),
        vec![SwitchProblem::FactType { fact: s("extra") }]
    );
}

#[test]
fn move_back_only_goes_to_an_existing_step_at_or_before_where_it_stopped() {
    let old = frozen(&format!("{}{}{}", gate("a"), gate("b"), gate("c")));
    let new = frozen(&format!(
        "{}{}{}{}",
        gate("a"),
        gate("m"),
        gate("b"),
        gate("c")
    ));
    let job = drive_to(&old.table, started(&old.table), "b");
    assert_eq!(
        refused(&job, &old, &new, &back("nope")),
        vec![SwitchProblem::NoSuchStep { step: s("nope") }]
    );
    assert_eq!(
        refused(&job, &old, &new, &back("c")),
        vec![SwitchProblem::NotBehind {
            step: s("c"),
            at: Some(s("b"))
        }]
    );
    for to in ["a", "m", "b"] {
        let p = plan(&job, &old, &new, &back(to)).unwrap();
        assert_eq!(step_name(&new.table, &p.job), to);
    }
    // 還沒開始的沒有可以退回的地方。
    let pending = new_job(&old.table, BTreeMap::new()).unwrap();
    assert_eq!(
        refused(&pending, &old, &new, &back("a")),
        vec![SwitchProblem::NotBehind {
            step: s("a"),
            at: None
        }]
    );
    // 照新版接著走只換表、狀態不動。
    let p = plan(&pending, &old, &new, &How::MoveOn).unwrap();
    assert_eq!(p.job.status, Status::Pending);
}

#[test]
fn waiting_after_cancelled_has_not_entered_any_step() {
    // 要等的工作被取消、停在第 0 格等你：還沒進過任何一格，換版後照樣停在第 0 格，也沒有可退回的地方
    // （當成停在舊第 0 格的話，會被搬到新第 1 格，或退回後直接開跑、繞過等你）。
    let old = frozen(&format!("{}{}", gate("a"), gate("b")));
    let new = frozen(&format!("{}{}{}", gate("n"), gate("a"), gate("b")));
    let t = &old.table;
    let pending = new_job(t, BTreeMap::new()).unwrap();
    let job = decide(t, &pending, &Event::AfterCancelled { count: 1 })
        .unwrap()
        .job;
    let waiting = Status::WaitingYou {
        step: 0,
        run: run_of(&job),
        why: Why::AfterCancelled {
            count: 1,
            was: None,
        },
    };
    assert_eq!(job.status, waiting);
    let p = plan(&job, &old, &new, &How::MoveOn).unwrap();
    assert_eq!(p.job.status, waiting);
    let run = run_of(&p.job);
    let ok = decide(&new.table, &p.job, &Event::Approve { run })
        .unwrap()
        .job;
    assert_eq!(ok.status, Status::Ready { step: 0 });
    assert_eq!(
        refused(&job, &old, &new, &back("n")),
        vec![SwitchProblem::NotBehind {
            step: s("n"),
            at: None
        }]
    );
}

#[test]
fn waiting_after_cancelled_halfway_stays_on_its_step() {
    // 做到一半放著等別件、那件被取消：停在 b。換版後 b 變第 2 格，照樣停在 b，核准後從 b 接，不從第 0 格重來。
    let old = frozen(&format!("{}{}", ai("a"), ai("b")));
    let new = frozen(&format!("{}{}{}", ai("a"), ai("n"), ai("b")));
    let t = &old.table;
    let job = started(t);
    let run = run_of(&job);
    let passed = Event::Passed {
        run,
        facts: BTreeMap::new(),
        children: None,
        report: Report::default(),
    };
    let ready = decide(t, &job, &passed).unwrap().job;
    assert_eq!(ready.status, Status::Ready { step: 1 });
    let job = decide(t, &ready, &Event::AfterCancelled { count: 1 })
        .unwrap()
        .job;
    let p = plan(&job, &old, &new, &How::MoveOn).unwrap();
    assert_eq!(step_name(&new.table, &p.job), "b");
    let run = run_of(&p.job);
    let ok = decide(&new.table, &p.job, &Event::Approve { run })
        .unwrap()
        .job;
    assert_eq!(ok.status, Status::Ready { step: 2 });
}

#[test]
fn move_back_when_the_stopped_step_was_removed_uses_the_next_surviving_step() {
    // 舊 a → r → c 停在 r；新 a → c → d：r 拿掉了，界線是 c（舊版排在 r 後面、新版也有的第一格）。
    let old = frozen(&format!("{}{}{}", gate("a"), gate("r"), gate("c")));
    let new = frozen(&format!("{}{}{}", gate("a"), gate("c"), gate("d")));
    let job = drive_to(&old.table, started(&old.table), "r");
    let p = plan(&job, &old, &new, &back("c")).unwrap();
    assert_eq!(step_name(&new.table, &p.job), "c");
    assert_eq!(
        refused(&job, &old, &new, &back("d")),
        vec![SwitchProblem::NotBehind {
            step: s("d"),
            at: Some(s("c"))
        }]
    );
    assert_eq!(
        refused(&job, &old, &new, &How::MoveOn),
        vec![SwitchProblem::StepGone { step: s("r") }]
    );
}

#[test]
fn waiting_for_children_can_move_on_but_not_back() {
    let old = frozen(&format!(
        "{}{}{}",
        prog("p", "fake-facts"),
        kids("k", "p"),
        gate("z")
    ));
    let new = frozen(&format!(
        "{}{}{}{}",
        prog("p", "fake-facts"),
        kids("k", "p"),
        gate("y"),
        gate("z")
    ));
    let job = started(&old.table);
    let job = send(
        &old.table,
        &job,
        Event::Passed {
            run: run_of(&job),
            facts: BTreeMap::new(),
            children: Some(vec![kid()]),
            report: Report::default(),
        },
    );
    assert!(matches!(
        job.status,
        Status::WaitingChildren { step: 1, .. }
    ));
    assert_eq!(
        refused(&job, &old, &new, &back("p")),
        vec![SwitchProblem::ChildrenOpen]
    );
    let p = plan(&job, &old, &new, &How::MoveOn).unwrap();
    // 子工作做完照新版往下：停在新加的 y。
    let after = send(
        &new.table,
        &p.job,
        Event::ChildrenDone {
            run: run_of(&p.job),
            cancelled: 0,
        },
    );
    assert_eq!(step_name(&new.table, &after), "y");
}

// ───────────── 對外動作不重做 ─────────────

#[test]
fn a_job_on_an_open_children_step_does_not_switch() {
    let table = |keys: &str, rest: &str| {
        let text = format!(
            "format = 12\nname = \"t\"\ntitle = \"示範\"\n{}[[step]]\nid = \"k\"\nkind = \"children\"\n{keys}{rest}",
            prog("p", "fake-facts")
        );
        let read = |rel: &str| -> Result<String, FileError> { Ok(rel.to_string()) };
        freeze(&text, &read).unwrap().1
    };
    let (open, listed) = ("open = true\n", "from = \"p\"\n");
    let stopped = |t: &Table, children: Option<Vec<ChildSpec>>| {
        let job = started(t);
        let passed = Event::Passed {
            run: run_of(&job),
            facts: BTreeMap::new(),
            children,
            report: Report::default(),
        };
        send(t, &job, passed)
    };
    let one = vec![SwitchProblem::OpenStep];
    // 停在開著的那格：往前、往後都不換，只說一句。
    let old = table(open, "");
    let job = stopped(&old.table, None);
    assert!(matches!(
        job.status,
        Status::WaitingChildren { open: true, .. }
    ));
    for new in [table(open, &gate("z")), table(listed, "")] {
        assert_eq!(refused(&job, &old, &new, &How::MoveOn), one);
        assert_eq!(refused(&job, &old, &new, &back("p")), one);
    }
    // 新版拿掉那格：不另外叫人改用退回，退回也不收。
    let gone = frozen(&prog("p", "fake-facts"));
    assert_eq!(refused(&job, &old, &gone, &How::MoveOn), one);
    // 停在照清單開的那格、新版把它改成開著的：照新版接著走會跟狀態對不上。
    let old = table(listed, "");
    let job = stopped(&old.table, Some(vec![kid()]));
    for how in [How::MoveOn, back("p")] {
        assert_eq!(refused(&job, &old, &table(open, ""), &how), one);
    }
}

#[test]
fn done_outside_action_moved_after_the_stop_is_refused_both_ways() {
    // 舊 x（假對外）→ g 停在 g；新 g → x：照新版接著走、退回 g 都會再做一次 x。
    let old = frozen(&format!("{}{}", ext("x"), gate("g")));
    let new = frozen(&format!("{}{}", gate("g"), ext("x")));
    let job = drive_to(&old.table, started(&old.table), "g");
    let redo = vec![SwitchProblem::RedoOutside {
        step: s("x"),
        action: s("fake-external"),
    }];
    assert_eq!(refused(&job, &old, &new, &How::MoveOn), redo);
    assert_eq!(refused(&job, &old, &new, &back("g")), redo);
}

#[test]
fn move_back_past_a_done_outside_action_is_refused_but_after_it_is_fine() {
    let old = frozen(&format!("{}{}{}", gate("g1"), ext("x"), gate("g2")));
    let new = frozen(&format!(
        "{}{}{}{}",
        gate("g1"),
        ext("x"),
        gate("m"),
        gate("g2")
    ));
    let job = drive_to(&old.table, started(&old.table), "g2");
    assert_eq!(
        refused(&job, &old, &new, &back("g1")),
        vec![SwitchProblem::RedoOutside {
            step: s("x"),
            action: s("fake-external")
        }]
    );
    assert!(plan(&job, &old, &new, &back("m")).is_ok());
    assert!(plan(&job, &old, &new, &How::MoveOn).is_ok());
}

#[test]
fn halted_on_the_outside_action_moves_on_with_the_same_entry_but_cannot_go_back_to_it() {
    let old = frozen(&format!("{}{}", gate("g"), ext("x")));
    let new = frozen(&format!("{}{}{}", gate("n"), gate("g"), ext("x")));
    let job = drive_to(&old.table, started(&old.table), "x");
    let halted = decide(&old.table, &job, &Event::Halt).unwrap().job;
    let p = plan(&halted, &old, &new, &How::MoveOn).unwrap();
    assert_eq!(p.job.status, Status::Halted { step: 2 });
    // 按開始＝同一次進格重做，鑰匙不變。
    let again = decide(&new.table, &p.job, &Event::Start).unwrap().job;
    assert_eq!(again.entries.get(&2), Some(&1));
    assert_eq!(
        refused(&halted, &old, &new, &back("x")),
        vec![SwitchProblem::RedoOutside {
            step: s("x"),
            action: s("fake-external")
        }]
    );
}

#[test]
fn failed_with_retry_going_back_over_a_done_outside_action_is_refused() {
    // 舊 x（假對外）→ b → s（不過退回 b）停在 s 不過；新 b → x → s：再試退回 b，接著會走 x 第二次。
    let old = frozen(&format!("{}{}{}", ext("x"), ai("b"), ai_back("s", "b", 1)));
    let new = frozen(&format!("{}{}{}", ai("b"), ext("x"), ai_back("s", "b", 1)));
    let mut job = drive_to(&old.table, started(&old.table), "s");
    for _ in 0..2 {
        let failed = Event::Failed {
            run: run_of(&job),
            reason: s("不過"),
        };
        job = drive_to(&old.table, send(&old.table, &job, failed), "s");
        if matches!(job.status, Status::WaitingYou { .. }) {
            break;
        }
    }
    assert!(matches!(
        job.status,
        Status::WaitingYou {
            why: Why::Failed { .. },
            ..
        }
    ));
    assert_eq!(
        refused(&job, &old, &new, &How::MoveOn),
        vec![SwitchProblem::RedoOutside {
            step: s("x"),
            action: s("fake-external")
        }]
    );
    // 舊版同名那格不是對外動作：不擋。
    let old_plain = frozen(&format!(
        "{}{}{}",
        prog("x", "fake-facts"),
        ai("b"),
        ai_back("s", "b", 1)
    ));
    assert!(plan(&job, &old_plain, &new, &How::MoveOn).is_ok());
}

// ───────────── 換完走得動（保險） ─────────────

#[test]
fn stuck_after_switching_is_refused() {
    // 停在開子工作那格「沒做完」；新版那格改成從一格新的 AI 拿清單，清單不在：再試會走不動。
    // 只有「換完走得動」擋得到：格子還在、種類一樣、沒有對外動作。
    let old = frozen(&format!("{}{}", prog("p", "fake-facts"), kids("k", "p")));
    let new = frozen(&format!(
        "{}{}{}",
        prog("p", "fake-facts"),
        ai("q"),
        kids("k", "q")
    ));
    let job = started(&old.table);
    let job = send(
        &old.table,
        &job,
        Event::Passed {
            run: run_of(&job),
            facts: BTreeMap::new(),
            children: Some(vec![kid()]),
            report: Report::default(),
        },
    );
    let job = send(
        &old.table,
        &job,
        Event::Broken {
            run: run_of(&job),
            reason: s("開不成"),
        },
    );
    let problems = refused(&job, &old, &new, &How::MoveOn);
    assert!(
        matches!(
            problems.as_slice(),
            [SwitchProblem::Stuck {
                refusal: Refusal::TableBroken { .. }
            }]
        ),
        "{problems:?}"
    );
}

// ───────────── 算法 ─────────────

#[test]
fn move_on_moves_every_step_keyed_record_by_name_and_drops_removed_steps() {
    let old = frozen(&format!("{}{}{}", ai("a"), gate("g"), ai("b")));
    let new = frozen(&format!("{}{}{}", gate("n"), gate("g"), ai("a")));
    let job = Job {
        status: Status::WaitingYou {
            step: 1,
            run: 5,
            why: Why::Gate,
        },
        facts: BTreeMap::new(),
        lists: BTreeMap::from([(0, vec![kid()]), (2, vec![kid()])]),
        entries: BTreeMap::from([(0, 2), (1, 1), (2, 1)]),
        backs: BTreeMap::from([(0, 1), (2, 3)]),
        feedback: vec![
            Feedback {
                from: 1,
                reason: s("留"),
                by_you: true,
            },
            Feedback {
                from: 2,
                reason: s("丟"),
                by_you: false,
            },
        ],
        last_run: 5,
        lost: BTreeMap::from([(0, 1)]),
        stalled: BTreeMap::from([(0, 2)]),
        criteria: Default::default(),
        conflicts: BTreeMap::from([(0, 2)]),
        looked: s("看過的"),
        wake: Default::default(),
        plan_held: false,
    };
    let p = plan(&job, &old, &new, &How::MoveOn).unwrap();
    assert_eq!(p.steps, BTreeMap::from([(0, 2), (1, 1)]));
    let j = p.job;
    assert_eq!(j.looked, "看過的", "換版不用再看一次同一份");
    assert_eq!(
        j.status,
        Status::WaitingYou {
            step: 1,
            run: 5,
            why: Why::Gate
        }
    );
    assert_eq!(j.entries, BTreeMap::from([(2, 2), (1, 1)]));
    assert_eq!(j.backs, BTreeMap::from([(2, 1)]));
    assert_eq!(j.lost, BTreeMap::from([(2, 1)]));
    assert_eq!(
        j.stalled,
        BTreeMap::from([(2, 2)]),
        "卡住自動重做過跟著格子走"
    );
    assert_eq!(
        j.conflicts,
        BTreeMap::from([(2, 2)]),
        "衝突退回次數跟著格子走"
    );
    assert_eq!(j.lists.keys().copied().collect::<Vec<_>>(), vec![2]);
    assert_eq!(
        j.feedback,
        vec![Feedback {
            from: 1,
            reason: s("留"),
            by_you: true
        }]
    );
    assert_eq!(j.last_run, 5);
    // 換完照新版走到做完：核准後 a 照新位置是最後一格。
    let done = finish(&new.table, send(&new.table, &j, Event::Approve { run: 5 }));
    assert_eq!(done.status, Status::Done);
}

#[test]
fn move_back_leaves_the_reason_and_restarts_back_counts_on_that_stretch() {
    let old = frozen(&format!(
        "{}{}{}",
        ai_back("a", "a", 3),
        gate("g"),
        gate("z")
    ));
    let new = frozen(&format!(
        "{}{}{}{}",
        ai_back("a", "a", 3),
        gate("m"),
        gate("g"),
        gate("z")
    ));
    let mut job = drive_to(&old.table, started(&old.table), "g");
    job.backs.insert(0, 2);
    let how = back("m");
    let p = plan(&job, &old, &new, &how).unwrap();
    assert_eq!(p.job.status, Status::Ready { step: 1 });
    assert_eq!(
        p.job.feedback,
        vec![Feedback {
            from: 2,
            reason: s("新加的要補看"),
            by_you: true
        }]
    );
    // 退到 m，a 在那段前面、次數留著。
    assert_eq!(p.job.backs, BTreeMap::from([(0, 2)]));
    let p = plan(&job, &old, &new, &back("a")).unwrap();
    assert!(p.job.backs.is_empty());
    // 退回後再進的格子算新的一次，從那格往後照新版走。
    let walked = send(&new.table, &p.job, Event::Next);
    assert_eq!(walked.entries.get(&0), Some(&2));
    assert_eq!(finish(&new.table, walked).status, Status::Done);
}

#[test]
fn problem_sentences_name_the_steps() {
    let p = SwitchProblem::RedoOutside {
        step: s("x"),
        action: s("fake-external"),
    };
    let text = p.to_string();
    assert!(text.contains("x") && text.contains("fake-external") && text.contains("舊版走完"));
    let p = SwitchProblem::NotBehind {
        step: s("mockup"),
        at: Some(s("look")),
    };
    assert!(p.to_string().contains("mockup") && p.to_string().contains("look"));
}

#[test]
fn locked_criteria_and_version_stay_the_same_after_switching() {
    // 完成條件沒有格子序號，換版（接著走或退回）都原樣帶過去，版號不變。
    let old = frozen(&format!("{}{}{}", ai("a"), gate("g"), gate("z")));
    let new = frozen(&format!(
        "{}{}{}{}",
        ai("a"),
        gate("m"),
        gate("g"),
        gate("z")
    ));
    let mut job = drive_to(&old.table, started(&old.table), "g");
    job.criteria = Criteria {
        locked: Some(Locked {
            version: 2,
            items: vec![s("甲"), s("乙")],
        }),
        draft: Some(vec![s("建議")]),
    };
    for how in [How::MoveOn, back("m"), back("a")] {
        let p = plan(&job, &old, &new, &how).unwrap();
        assert_eq!(p.job.criteria, job.criteria, "{how:?}");
    }
}

/// 換回（`undo`）照一張表：每列（舊版的工作、現在新版的工作）→ 換回後的進格次數、最後一個編號、
/// 新版才有的格子做過幾次。狀態一律是換之前那份；完成條件留現在的。
#[test]
fn undo_goes_back_without_lowering_numbers_and_maps_steps_by_name() {
    // 舊版 a、b、c；新版把 c 排到 b 前面、在最前面插 x。
    let old = frozen(&format!("{}{}{}", gate("a"), gate("b"), gate("c")));
    let new = frozen(&format!(
        "{}{}{}{}",
        ai("x"),
        gate("a"),
        gate("c"),
        gate("b")
    ));
    let job = |status: Status, entries: &[(usize, u32)], last_run: u64| Job {
        status,
        facts: BTreeMap::new(),
        lists: BTreeMap::new(),
        entries: entries.iter().copied().collect(),
        backs: BTreeMap::new(),
        feedback: Vec::new(),
        last_run,
        lost: BTreeMap::new(),
        stalled: BTreeMap::new(),
        criteria: Criteria::default(),
        conflicts: BTreeMap::new(),
        looked: String::new(),
        wake: Default::default(),
        plan_held: false,
    };
    let at_b = Status::WaitingYou {
        step: 1,
        run: 2,
        why: Why::Gate,
    };
    type Row = (
        &'static str,
        Vec<(usize, u32)>,
        u64,
        Vec<(usize, u32)>,
        u64,
        Vec<(usize, u32)>,
        Vec<(&'static str, u32)>,
    );
    let rows: Vec<Row> = vec![
        (
            "還沒動過",
            vec![(0, 1), (1, 1)],
            2,
            vec![(1, 1), (3, 1)],
            2,
            vec![(0, 1), (1, 1)],
            vec![],
        ),
        (
            "新版又走過 b、x：取大的，編號不往回",
            vec![(0, 1), (1, 1)],
            2,
            vec![(0, 2), (1, 1), (3, 3)],
            7,
            vec![(0, 1), (1, 3)],
            vec![("x", 2)],
        ),
        (
            "換之前比較多：留換之前的",
            vec![(0, 4), (1, 1)],
            9,
            vec![(1, 1), (3, 1)],
            3,
            vec![(0, 4), (1, 1)],
            vec![],
        ),
        (
            "順序換過的 c 照名字對回舊版第 2 格",
            vec![(0, 1), (1, 1)],
            2,
            vec![(1, 1), (2, 5), (3, 1)],
            8,
            vec![(0, 1), (1, 1), (2, 5)],
            vec![],
        ),
    ];
    for (name, before, before_run, now, now_run, want, want_new) in rows {
        let b = job(at_b.clone(), &before, before_run);
        let mut n = job(Status::Done, &now, now_run);
        n.criteria = Criteria {
            draft: Some(vec!["新的條件".to_string()]),
            locked: None,
        };
        n.looked = "看過的".to_string();
        let (got, only_new) = undo(&b, &n, &old.table, &new.table);
        assert_eq!(got.looked, n.looked, "{name}：看過的留現在的");
        assert_eq!(got.status, at_b, "{name}：狀態回到換之前");
        assert_eq!(
            got.entries,
            want.iter().copied().collect::<BTreeMap<_, _>>(),
            "{name}"
        );
        assert_eq!(got.last_run, before_run.max(now_run), "{name}");
        assert_eq!(got.criteria, n.criteria, "{name}：完成條件留現在的");
        let want_new: BTreeMap<String, u32> = want_new
            .iter()
            .map(|(k, v)| ((*k).to_string(), *v))
            .collect();
        assert_eq!(only_new, want_new, "{name}");
    }
}

/// 停在格式 8 那三種關卡時換新版：換得過去、還停在那一關；改到不能改的地方那關本來就不收核准，不算走不動。
/// 改太多行那關換完仍沒算核准過，之後照樣會問。
#[test]
fn format_8_gates_move_on_and_still_wait() {
    for ask in ["confirm_start", "over_size", "outside"] {
        let make = |title: &str| {
            let text = format!(
                "format = 8\nname = \"t\"\ntitle = \"{title}\"\n{}\
                 [[step]]\nid = \"g\"\nkind = \"gate\"\ntitle = \"關卡\"\nask = \"{ask}\"\n{}",
                ai("a"),
                ai("b")
            );
            freeze(&text, &|_| Ok("x".to_string())).unwrap().1
        };
        let (old, new) = (make("舊"), make("新"));
        let job = drive_to(&old.table, started(&old.table), "g");
        let moved = plan(&job, &old, &new, &How::MoveOn)
            .unwrap_or_else(|p| panic!("{ask} 換不過去：{p:?}"));
        assert_eq!(moved.job.status, job.status, "{ask}");
        assert_eq!(moved.job.entries, job.entries, "{ask}");
        if ask == "over_size" {
            assert_eq!(moved.job.entries.get(&1), None);
        }
    }
}
