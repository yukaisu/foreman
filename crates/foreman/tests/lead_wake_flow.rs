//! 叫統籌工作的 AI 起來看，整條真的走：巡查、派工單、題目、收結果都是正式的，AI 換成測試的函式（`flow_common`）。
//! 查題目印了什麼、每次是不是新對話、系統回錯後照用同一張派工單、時限、途中說的不插話、擋下的紀錄收不收得掉。
//!
//! 邊界：寫入那邊的時間固定在 `NOW`，所以「隔多久再試」不在這裡，在 `lead_wake.rs`。
//! 保護不到：工人請 AI 補交（`said_texts.rs`）；真的 Claude Code 照不照題目答。
#![allow(clippy::unwrap_used, clippy::expect_used)]

mod flow_common;
mod store_common;

use flow_common::{Answer, Flow, brief, flow};
use foreman::cmd_job::text::{Steps, note};
use foreman::cmd_run::runs_dir;
use foreman::store::{
    Actor, By, CHANGE_KIND, JobId, MarkAct, Move, NewJob, Opening, Project, Publish, REASON_MAX,
    Rearrange, RearrangeAct, Shelf, Words,
};
use foreman::taipei::{date_clock, minute, month_day};
use foreman::worker::lead::{MEMO_MAX, NEXT_DAYS, NEXT_MIN, next_look, push, shorten};
use foreman::worker::message::{
    EditorTalk, LeadBrief, MayAdd, ORDER_FILE, Order, Outcome, SAY_DIR, run_dir,
};
use foreman_core::decide::{ChildSpec, Event, Note};
use foreman_core::table::Value;
use serde_json::json;
use std::cell::RefCell;
use std::rc::Rc;
use store_common::{NOW, bring_in_and_start, drop_job, move_to, new_job, send, snapshot_of};

const P: Actor = Actor::Program;
const LEAD: &str = r#"title = "統籌"
name = "lead-demo"
format = 15

[[step]]
id = "run"
kind = "children"
open = true
prompt = "wake.md"
timeout_min = 1
"#;
const GATE: &str = "title = \"等\"\nname = \"gate1\"\nformat = 1\n\n[[step]]\nid = \"look\"\nkind = \"gate\"\ntitle = \"看\"\n";

fn memo(body: &str) -> Answer {
    Answer::passed(json!({"texts": [{"kind": "handoff", "body": body}]}))
}

/// 一件統籌、底下 `n` 件；每次起 AI 的派工單都留在回的那份清單。
fn lead(name: &str, n: usize, body: &'static str) -> (Flow, JobId, Vec<JobId>, Orders) {
    let orders: Orders = Rc::default();
    let keep = orders.clone();
    let f = flow(name, move |o: &Order| {
        if o.lead.is_none() {
            let did = "加了「匯出」鈕，存成 \"a.csv\"。\n第二行";
            let given = Answer::passed(json!({}));
            return Answer { did, ..given };
        }
        keep.borrow_mut().push(o.clone());
        if body.is_empty() {
            Answer::passed(json!({}))
        } else {
            memo(body)
        }
    });
    let read = |_: &str| Ok("看一下底下的工作".to_string());
    let id = f.open(LEAD, &read, &[], brief("把匯出做齊", "只做表格檔", ""));
    let kid = |k: usize| {
        let job = NewJob {
            snapshot: snapshot_of(GATE, ""),
            given: Default::default(),
            ..new_job(&format!("第 {k} 件"))
        };
        f.h.open_job_under(job, Some(id)).unwrap()
    };
    let kids = (1..=n).map(kid).collect();
    (f, id, kids, orders)
}

type Orders = Rc<RefCell<Vec<Order>>>;

fn say(f: &Flow, job: JobId, text: &str) {
    let text = text.to_string();
    let now = NOW;
    f.h.mark(MarkAct::Say { job, text, now }).unwrap();
}

fn rounds(f: &mut Flow, n: usize) {
    for _ in 0..n {
        f.tick_after(1_000);
    }
}

fn end(f: &Flow, kid: JobId) {
    drop_job(&f.h, kid, "不用了", P).unwrap();
}

fn notes(f: &Flow, job: JobId) -> Vec<Note> {
    let all = f.reader().history(job).unwrap();
    all.into_iter().map(|h| h.note).collect()
}

/// 題目裡「## <標題>」那一段。
fn part(text: &str, title: &str) -> String {
    let head = format!("\n## {title}\n");
    let Some((_, rest)) = text.split_once(&head) else {
        panic!("題目沒有「{title}」那段：\n{text}");
    };
    rest.split("\n## ").next().unwrap().trim().to_string()
}

/// 累計滿了、一種都沒發布：寫明現在不能加，不列種類，也不提專案；題目教過改先後的，補一句照樣改得了。
#[test]
fn the_prompt_says_when_nothing_can_be_added() {
    let told = |left: usize, tables: &[&str], change: bool| {
        let may_add = Some(MayAdd {
            tables: tables.iter().map(|t| (*t).to_string()).collect(),
            left,
            projects: ["foreman", "argus", "findmybook"].map(String::from).into(),
            no_code: vec!["argus".to_string()],
            refused: None,
            change,
        });
        let mut text = String::new();
        let lead = LeadBrief {
            may_add,
            ..LeadBrief::default()
        };
        push(&mut text, &lead);
        part(&text, "可以加的工作")
    };
    let full = told(0, &["`topic`：討論"], false);
    assert!(
        full.starts_with("現在不能再加：") && !full.contains("`topic`"),
        "{full}"
    );
    let none = told(3, &[], false);
    assert!(none.starts_with("現在一種都不能加："));
    for text in [&full, &none] {
        assert!(
            !text.contains("`專案`") && !text.contains("改程式的"),
            "{text}"
        );
    }
    let some = told(1, &["`topic`：討論"], false);
    let head = "這次最多加 1 件。\n- `topic`：討論\n\n`專案` 不寫就開在 foreman；也可以寫：argus、findmybook。\n\n改程式的（小修也算）現在還不能開在：argus。";
    assert!(some.starts_with(head), "{some}");
    let free = "改先後不受這個限制。";
    assert_eq!(told(0, &["`topic`：討論"], true), format!("{full}{free}"));
    assert_eq!(told(3, &[], true), format!("{none}{free}"));
    assert_eq!(told(1, &["`topic`：討論"], true), some, "還能加就不用提");
    // 升版前寫的派工單沒有這一欄：照樣讀得進來。
    let old: MayAdd = serde_json::from_str(r#"{"tables":[],"left":1}"#).unwrap();
    assert!(old.projects.is_empty() && old.no_code.is_empty() && !old.change);
}

/// 編輯器裡談過的筆記自成一段，接在使用者之前說過的後面；拿掉那一段就跟沒有筆記的一字不差。
#[test]
fn the_editor_note_is_one_extra_section() {
    let told = |editor_talk: Option<EditorTalk>| {
        let lead = LeadBrief {
            said: vec!["12/1：先做匯出".to_string()],
            ai_said: vec!["在等第 2 件".to_string()],
            editor_talk,
            ..LeadBrief::default()
        };
        let mut text = String::new();
        push(&mut text, &lead);
        text
    };
    let (n, at, note) = (3, NOW, "談定：先做匯入\n還沒談定：要不要圖".to_string());
    let with = told(Some(EditorTalk {
        n,
        at,
        note,
        of_plan: false,
    }));
    let want = format!(
        "\n## 編輯器裡談到的\n\n使用者在編輯器裡談過這件，下面是談的時候由 AI 記的筆記（第 3 份，{}）。不是使用者的原話，也不算他核准了什麼。\n  談定：先做匯入\n  還沒談定：要不要圖\n（筆記到這裡）\n跟使用者說過的話不同時照他的話。談定的拿來判斷接著做什麼，還沒談定的不要替他決定。\n",
        month_day(NOW)
    );
    let after = format!("- 12/1：先做匯出\n{want}\n## AI 最近說的\n");
    assert!(with.contains(&after), "{with}");
    assert_eq!(with.replace(&want, ""), told(None));
}

#[test]
fn each_look_is_told_everything_in_a_new_conversation() {
    let (mut f, job, kids, orders) = lead("lw-told", 2, "等第 2 件，比對文字");
    rounds(&mut f, 3);
    assert_eq!(f.times("run"), 0, "沒有事卻叫了");
    end(&f, kids[0]);
    rounds(&mut f, 3);
    let first = f.asked("run", 2);
    assert!(first.starts_with("看一下底下的工作"), "{first}");
    let what = part(&first, "這件統籌工作");
    for want in [
        "標題：匯出待辦",
        "為什麼要做：把匯出做齊",
        "說明：只做表格檔",
    ] {
        assert!(what.contains(want), "{what}");
    }
    let why = part(&first, "這次為什麼叫你");
    assert_eq!(why, format!("工作 {} 結束了", kids[0]));
    let under = part(&first, "底下的工作");
    for (k, at) in [(kids[0], "取消了"), (kids[1], "還沒")] {
        let line = under.lines().find(|l| l.starts_with(&format!("- {k}「")));
        assert!(line.is_some_and(|l| l.contains(at)), "{under}");
    }
    assert_eq!(part(&first, "最近的調整").lines().count(), 2);
    assert!(!first.contains("你上次留的備忘") && !first.contains("使用者剛說的"));

    say(&f, job, "先做匯出");
    rounds(&mut f, 3);
    let second = f.asked("run", 3);
    assert_eq!(part(&second, "你上次留的備忘"), "等第 2 件，比對文字");
    assert!(part(&second, "使用者剛說的").ends_with("：先做匯出"));
    assert!(!second.contains("使用者之前說過的"));

    // 讀過的話每次照樣原文印，跟剛說的分開；拿掉印舊話那段會紅。
    say(&f, job, "日期用台北時間");
    rounds(&mut f, 3);
    let third = f.asked("run", 4);
    assert!(part(&third, "使用者剛說的").ends_with("：日期用台北時間"));
    assert!(part(&third, "使用者之前說過的").ends_with("：先做匯出"));
    assert_eq!(f.sys.heard.borrow().len(), 2, "每句只記一次讀到");

    let talks: Vec<_> = (orders.borrow().iter())
        .map(|o| o.conversation.clone().unwrap())
        .collect();
    assert_eq!(
        talks,
        ["wake-0-2", "wake-0-3", "wake-0-4"],
        "每次是新的一段"
    );
    rounds(&mut f, 5);
    assert_eq!(f.times("run"), 3, "看過了又叫");

    // `job show` 只列最近那段對話。
    let show = show_after(&f, job, &talks);
    assert!(show.contains("AI 對話 wake-0-4：s-2"), "{show}");
    assert!(show.contains("另外 2 段是更早叫起來看的，不列"), "{show}");
    assert!(!show.contains("AI 對話 wake-0-3"), "{show}");

    let steps = Steps::new(None);
    let said: Vec<String> = notes(&f, job).iter().map(|n| note(n, &steps)).collect();
    let woke = format!("叫 AI 起來看：工作 {} 結束了", kids[0]);
    assert!(said.contains(&woke), "{said:#?}");
    let done = "AI 看完了：照題目做完了\n  留給下次：等第 2 件，比對文字";
    assert!(said.iter().any(|s| s == done), "{said:#?}");
}

/// 按過開始、要等 `after` 的一件，停在關卡。
fn waiting(f: &Flow, lead: JobId, title: &str, after: &[JobId]) -> JobId {
    let job = NewJob {
        snapshot: snapshot_of(GATE, ""),
        given: Default::default(),
        after: after.to_vec(),
        opening: Opening::StartNow,
        ..new_job(title)
    };
    f.h.open_job_under(job, Some(lead)).unwrap()
}

/// 題目裡「底下的工作」那段講 `kid` 的那一行。
fn line_of(asked: &str, kid: JobId) -> String {
    let under = part(asked, "底下的工作");
    let line = under.lines().find(|l| l.starts_with(&format!("- {kid}「")));
    line.unwrap_or_else(|| panic!("沒有 {kid}：{under}"))
        .to_string()
}

/// 還沒開始的印在等誰、等的那件做到哪；已經開始的、沒有要等的不印。拿掉 `not_started` 那個判斷會紅。
#[test]
fn those_not_started_are_told_with_what_they_wait_for() {
    let (mut f, job, kids, _) = lead("lw-waits", 1, "沒有");
    let done = waiting(&f, job, "欄位", &[]);
    let begun = waiting(&f, job, "開始了的", &[done]);
    rounds(&mut f, 2);
    f.approve(done);
    let busy = waiting(&f, job, "還在做", &[]);
    let gone = waiting(&f, job, "會取消", &[]);
    let one = waiting(&f, job, "等一件", &[busy]);
    let both = waiting(&f, job, "等兩件", &[done, busy]);
    let lost = waiting(&f, job, "等的沒了", &[gone]);
    let late = NewJob {
        snapshot: snapshot_of(GATE, ""),
        given: Default::default(),
        after: vec![busy],
        not_before: Some(f.now() + 48 * HOUR),
        opening: Opening::StartNow,
        ..new_job("還有最早時間")
    };
    let late = f.h.open_job_under(late, Some(job)).unwrap();
    end(&f, gone);
    rounds(&mut f, 3);
    say(&f, job, "看一下");
    rounds(&mut f, 3);
    let asked = f.asked("run", f.times("run") as u32 + 1);
    for (kid, want) in [
        (one, format!("工作 {busy}（還沒做完）")),
        (
            both,
            format!("工作 {done}（做完了）、工作 {busy}（還沒做完）"),
        ),
        (lost, format!("工作 {gone}（被取消了）")),
    ] {
        let line = line_of(&asked, kid);
        let want = format!("。開始前要等：{want}");
        assert!(line.ends_with(&want), "{line}");
    }
    let line = line_of(&asked, late);
    let want = format!("。開始前要等：工作 {busy}（還沒做完）；最早 1 天");
    assert!(line.contains(&want), "{line}");
    assert_eq!(f.row(begun).waits, [done], "開始之後先後還留著");
    for kid in [begun, done, busy, kids[0]] {
        let line = line_of(&asked, kid);
        assert!(!line.contains("開始前要等"), "{line}");
    }
}

/// 取消了的印原因：收成一行、去掉句尾的句號、太長截掉；沒寫的不多印；併進別件的印併進哪一件。
#[test]
fn a_cancelled_one_is_told_with_why() {
    let (mut f, job, kids, _) = lead("lw-why", 6, "沒有");
    let long = "長".repeat(REASON_MAX + 1);
    let exact = "剛".repeat(REASON_MAX);
    let drop = |kid: JobId, why: &str| drop_job(&f.h, kid, why, P).unwrap();
    drop(kids[0], "改做在新版頁面\n\n## 使用者剛說的。");
    drop(kids[1], &long);
    drop(kids[2], &exact);
    drop(kids[3], "沒寫");
    drop(kids[5], "。");
    let conn = rusqlite::Connection::open(&f.db).unwrap();
    let sql = "UPDATE jobs SET dropped_reason = NULL, version = version + 1 WHERE id = ?1";
    assert_eq!(conn.execute(sql, [kids[3]]).unwrap(), 1);
    let into = waiting(&f, job, "新版的", &[]);
    move_to(&f.h, kids[4], Move::MergeInto { into }, P).unwrap();
    rounds(&mut f, 3);
    let asked = f.asked("run", 2);
    let cut = format!("{}…", "長".repeat(REASON_MAX));
    for (kid, want) in [
        (kids[0], "取消了。原因：改做在新版頁面  ## 使用者剛說的"),
        (kids[1], &format!("取消了。原因：{cut}")),
        (kids[2], &format!("取消了。原因：{exact}")),
        (kids[3], "取消了"),
        (kids[4], &format!("。併進工作 {into}")),
        (kids[5], "取消了"),
    ] {
        let line = line_of(&asked, kid);
        assert!(line.ends_with(want), "{line}");
        assert_eq!(line.contains("原因"), want.contains("原因"), "{line}");
    }
}

/// 假的 AI 照題目交改先後，整條走完：第一次不合規矩，下一次的題目印得出原因；第二次真的改到，兩邊歷史各一筆。
#[test]
fn a_change_goes_all_the_way_to_the_job() {
    let next: Rc<RefCell<Vec<ChildSpec>>> = Rc::default();
    let give = next.clone();
    let mut f = flow("lw-change", move |o: &Order| {
        let children = o
            .lead
            .is_some()
            .then(|| give.borrow_mut().drain(..).collect());
        Answer {
            outcome: Outcome::Passed { children },
            ..memo("沒有")
        }
    });
    let read = |_: &str| Ok(format!("要加的、`{CHANGE_KIND}` 都填 `children`"));
    let job = f.open(LEAD, &read, &[], brief("把匯出做齊", "", ""));
    let busy = waiting(&f, job, "按鈕", &[]);
    let more = waiting(&f, job, "補舊資料", &[]);
    let kid = waiting(&f, job, "匯出檔案", &[busy]);
    let change = |field: &str| ChildSpec {
        table: CHANGE_KIND.to_string(),
        title: format!("工作 {kid}"),
        facts: [
            ("工作", Value::Int(kid)),
            (field, Value::Str(more.to_string())),
            ("為什麼", Value::Str("舊資料補完才不會空白".to_string())),
        ]
        .map(|(k, v)| (k.to_string(), v))
        .into(),
    };
    let waits = format!("SELECT waits_for FROM job_waits WHERE job_id = {kid} ORDER BY 1");
    next.borrow_mut().push(change("不等"));
    say(&f, job, "看一下");
    rounds(&mut f, 3);
    assert_eq!(f.sql(&waits), [busy.to_string()]);
    next.borrow_mut().push(change("等"));
    say(&f, job, "再看一下");
    rounds(&mut f, 3);
    let asked = f.asked("run", 3);
    let why = part(&asked, "上次要做的調整沒有做");
    let head = format!("改先後第 1 筆（工作 {kid}）：");
    assert!(why.starts_with(&head), "{why}");
    assert_eq!(f.sql(&waits), [busy.to_string(), more.to_string()]);
    let how = format!("多等工作 {more}：舊資料補完才不會空白");
    let told = |id: JobId, want: String| {
        let all = notes(&f, id);
        let n = (all.iter()).filter(|n| note(n, &Steps::new(None)) == want);
        assert_eq!(n.count(), 1, "{want}：{all:#?}");
    };
    told(kid, format!("統籌工作的 AI 改了先後，{how}"));
    told(
        job,
        format!("AI 改了底下的工作 {kid}「匯出檔案」的先後，{how}"),
    );
}

/// 後來才收進來的：下次叫起來時，題目的「最近的調整」與「底下的工作」都有它。拿掉 `changes` 認 `ChildAttached` 那行會紅。
#[test]
fn one_put_under_it_later_shows_in_the_prompt() {
    let (mut f, job, kids, _) = lead("lw-in", 1, "看過了");
    let own = NewJob {
        snapshot: snapshot_of(GATE, ""),
        given: Default::default(),
        ..new_job("自己開的")
    };
    let later = f.h.open_job(own).unwrap();
    let act = RearrangeAct {
        job: later,
        how: Rearrange::Attach { under: job },
        why: Words::new("同一件事").unwrap(),
        seen: 1,
        by: By::Cli,
        editor: false,
    };
    f.h.rearrange(act).unwrap();
    end(&f, kids[0]);
    rounds(&mut f, 3);
    let asked = f.asked("run", 2);
    let line = format!("把工作 {later}「自己開的」收到底下：同一件事");
    let changes = part(&asked, "最近的調整");
    assert!(
        changes.lines().last().unwrap().ends_with(&line),
        "{changes}"
    );
    let under = part(&asked, "底下的工作");
    assert!(under.contains(&format!("- {later}「自己開的」")), "{under}");
}

/// 題目教過怎麼加（寫到 `children`）的：印可以加的種類，AI 交的真的開在底下；沒加成的，下一次印得出原因。
/// 題目沒教的（舊步驟表凍結的那份）：不印，交了也不開，判斷照收。
#[test]
fn only_a_prompt_that_teaches_it_may_add() {
    for (name, prompt, teaches) in [
        ("lw-add", "缺一塊就填 `children`", true),
        ("lw-add-old", "只看，不加減工作", false),
    ] {
        let mut f = flow(name, move |o: &Order| {
            let first = o.entry == 2;
            let facts = |v: &str| (v.to_string(), Value::Str("手機看得到".to_string()));
            let one = ChildSpec {
                table: if first { "lead" } else { "topic" }.to_string(),
                title: "手機看一次".to_string(),
                facts: ["目標", "為什麼"].map(facts).into(),
            };
            let children = o.lead.is_some().then(|| vec![one]);
            Answer {
                outcome: Outcome::Passed { children },
                ..memo("沒有")
            }
        });
        let topic = GATE.replace("gate1", "topic");
        let publish = Publish {
            snapshot: snapshot_of(&topic, ""),
            trial: false,
            why: Words::new("第一版").unwrap(),
        };
        f.h.publish_table(publish, By::Cli).unwrap();
        let read = |_: &str| Ok(prompt.to_string());
        let job = f.open(LEAD, &read, &[], brief("手機也看得到", "", ""));
        say(&f, job, "看一下");
        rounds(&mut f, 3);
        let asked = f.asked("run", 2);
        let titles = f.sql("SELECT title FROM jobs WHERE parent_job IS NOT NULL");
        assert!(titles.is_empty(), "{name}：{titles:?}");
        assert_eq!(asked.contains("可以加的工作"), teaches, "{asked}");
        say(&f, job, "再看一下");
        rounds(&mut f, 3);
        let asked = f.asked("run", 3);
        let titles = f.sql("SELECT title FROM jobs WHERE parent_job IS NOT NULL");
        let judged = |n: &Note| matches!(n, Note::WakeDone { .. });
        assert_eq!(notes(&f, job).iter().filter(|n| judged(n)).count(), 2);
        if teaches {
            assert_eq!(
                part(&asked, "可以加的工作"),
                "這次最多加 3 件。\n- `topic`：討論"
            );
            assert!(
                asked_with_argus(&mut f, job)
                    .ends_with("- `topic`：討論\n\n`專案` 不寫就開在 foreman；也可以寫：argus。")
            );
            let why = part(&asked, "上次要做的調整沒有做");
            assert!(why.starts_with("第 1 件的種類「lead」不能加"), "{why}");
            assert_eq!(titles, ["手機看一次"]);
        } else {
            assert!(!asked.contains("上次要做的調整沒有做"), "{asked}");
            assert!(titles.is_empty(), "舊題目也開了：{titles:?}");
        }
    }
}

/// 底下多一件別的專案（登記過的）的工作再叫一次，回題目「可以加的工作」那段。
fn asked_with_argus(f: &mut Flow, job: JobId) -> String {
    let argus = Project {
        name: "argus".to_string(),
        path: "/tmp/argus".into(),
        remote: None,
        branch: "main".to_string(),
        checks: None,
        pick: None,
        ui_paths: None,
        lessons: None,
        pr_title: None,
        keep_running: None,
        only_you: None,
        merge_behind: false,
    };
    f.h.set_project(argus, By::Cli).unwrap();
    let kid = NewJob {
        project: "argus".to_string(),
        snapshot: snapshot_of(GATE, ""),
        given: Default::default(),
        ..new_job("別的專案的")
    };
    f.h.open_job_under(kid, Some(job)).unwrap();
    say(f, job, "再看");
    rounds(f, 3);
    part(&f.asked("run", 4), "可以加的工作")
}

/// 記下這幾段對話（編號 `s-0` 起），回 `job show` 印的。
fn show_after(f: &Flow, job: JobId, talks: &[String]) -> String {
    std::fs::create_dir_all(runs_dir(&f.db)).unwrap();
    for (n, name) in talks.iter().enumerate() {
        let id = format!("s-{n}");
        foreman::worker::talks::remember(&runs_dir(&f.db), job, name, &id).unwrap();
    }
    let out = std::process::Command::new(env!("CARGO_BIN_EXE_foreman"))
        .args(["job", "show", &job.to_string(), "--db"])
        .arg(&f.db)
        .output()
        .unwrap();
    String::from_utf8(out.stdout).unwrap()
}

/// 兩格都開著的表：各叫各的新對話，不接回別格那段；退回前面那格再叫，`job show` 列的是真的最近那段。
#[test]
fn two_open_steps_never_share_a_conversation() {
    let talks: Rc<RefCell<Vec<String>>> = Rc::default();
    let keep = talks.clone();
    let mut f = flow("lw-two", move |o: &Order| {
        keep.borrow_mut().push(o.conversation.clone().unwrap());
        memo("沒有")
    });
    let open = |id: &str| {
        format!(
            "[[step]]\nid = \"{id}\"\nkind = \"children\"\nopen = true\nprompt = \"wake.md\"\n\n"
        )
    };
    let table = format!(
        "title = \"兩格\"\nname = \"two\"\nformat = 15\n\n{}{}[[step]]\nid = \"g\"\nkind = \"gate\"\ntitle = \"看\"\nreject_to = \"a\"\n",
        open("a"),
        open("b")
    );
    let read = |_: &str| Ok("看一下".to_string());
    let job = f.open(&table, &read, &[], brief("", "", ""));
    let by_you = |f: &Flow, event: fn(u64) -> Event| {
        let row = f.row(job);
        let run = row.job.status.run().unwrap();
        let seen = row.version;
        send(&f.h, job, event(run), Actor::Cli { seen }).unwrap();
    };
    say(&f, job, "一");
    rounds(&mut f, 3);
    by_you(&f, |run| Event::Approve { run });
    say(&f, job, "二");
    rounds(&mut f, 3);
    by_you(&f, |run| Event::Approve { run });
    rounds(&mut f, 1);
    by_you(&f, |run| Event::Reject {
        run,
        note: "再看".to_string(),
    });
    say(&f, job, "三");
    rounds(&mut f, 3);
    let talks = talks.borrow().clone();
    assert_eq!(talks.len(), 3, "{talks:?}");
    let each: std::collections::BTreeSet<_> = talks.iter().collect();
    assert_eq!(each.len(), 3, "對話撞名：{talks:?}");
    let show = show_after(&f, job, &talks);
    assert!(show.contains("：s-2，"), "列的不是最近那段：{show}");
    assert!(!show.contains("：s-1，"), "{show}");
}

/// 起工人時系統回錯、之後才起來：照用原本那張派工單，途中發生的留給下一次；不然印的跟記成看過的不是同一批。
#[test]
fn a_start_that_failed_reuses_the_same_order() {
    let (mut f, job, kids, _) = lead("lw-again", 2, "沒有");
    f.sys.refuse.set(1);
    end(&f, kids[0]);
    let mut errors = Vec::new();
    while f.sys.refuse.get() > 0 {
        errors.extend(f.tick_errors(100));
    }
    assert!(errors.iter().any(|e| e.contains("起不來")), "{errors:?}");
    let run = f.row(job).job.wake.run.unwrap();
    let file = run_dir(&f.root.join("runs"), job, run).join(ORDER_FILE);
    assert_eq!(f.times("run"), 0, "還沒起來");
    let before = std::fs::read(&file).unwrap();
    say(&f, job, "先做匯出");
    end(&f, kids[1]);
    while f.times("run") == 0 {
        f.tick_after(1_000);
    }
    assert_eq!(std::fs::read(&file).unwrap(), before, "派工單要一字不差");
    rounds(&mut f, 5);
    assert_eq!(f.times("run"), 2, "途中發生的剛好再叫一次");
    let next = f.asked("run", 3);
    assert!(part(&next, "使用者剛說的").ends_with("：先做匯出"));
    let why = part(&next, "這次為什麼叫你");
    assert!(why.contains("底下的工作全部結束了"), "{why}");
}

/// 做太久：照表上的時限收掉，算沒看成；統籌工作的狀態不變。途中說的不插進去。
#[test]
fn a_look_that_takes_too_long_is_stopped() {
    let (mut f, job, kids, _) = lead("lw-long", 2, "沒有");
    let status = f.status(job);
    f.sys.hang.set(true);
    end(&f, kids[0]);
    rounds(&mut f, 3);
    assert_eq!(f.sys.units.borrow().len(), 1);
    let run = f.row(job).job.wake.run.unwrap();
    say(&f, job, "先做匯出");
    rounds(&mut f, 3);
    let slipped = run_dir(&f.root.join("runs"), job, run).join(SAY_DIR);
    let slipped = std::fs::read_dir(slipped).map_or(0, Iterator::count);
    assert_eq!(slipped, 0, "途中說的留給下一次，不插話");
    f.sys.hang.set(false);
    rounds(&mut f, 70);
    let failed = notes(&f, job).into_iter().find_map(|n| match n {
        Note::WakeFailed { nth: 1, reason, .. } => Some(reason),
        _ => None,
    });
    let failed = failed.expect("沒有收掉");
    assert!(failed.contains("時限 1 分鐘"), "{failed}");
    assert!(f.sys.units.borrow().is_empty(), "那個工人要收掉");
    assert_eq!(f.status(job), status);
    // 途中說了一句，是新的事：不等間隔就再叫，兩件事都在。
    let next = f.asked("run", 3);
    let why = part(&next, "這次為什麼叫你");
    assert_eq!(why, format!("工作 {} 結束了、使用者說了話", kids[0]));
}

/// 你在編輯器開著這次那段對話時先等；這時移出本週，擋下的原因要跟著收掉（等子工作那次執行一直開著，不能算在等起工人）。
#[test]
fn what_held_it_back_is_cleared_when_it_stops() {
    let (mut f, job, kids, _) = lead("lw-held", 2, "沒有");
    foreman::worker::talks::remember(&f.root.join("runs"), job, "wake-0-2", "sess-1").unwrap();
    let dir = f.root.join("sessions");
    std::fs::create_dir_all(&dir).unwrap();
    let pid = std::process::id();
    let start = foreman::worker::editor::proc_start(pid).unwrap();
    let open = json!({"pid": pid, "sessionId": "sess-1", "procStart": start, "entrypoint": "claude-vscode"});
    std::fs::write(dir.join("1.json"), open.to_string()).unwrap();
    end(&f, kids[0]);
    rounds(&mut f, 3);
    let held = f.gate().blocked(job).map(|b| b.why.code());
    assert_eq!((held, f.times("run")), (Some("editor_open"), 0));
    move_to(&f.h, job, Move::To(Shelf::Later), P).unwrap();
    rounds(&mut f, 2);
    assert!(f.gate().blocked(job).is_none(), "擋下的原因一直留著");
    std::fs::remove_file(dir.join("1.json")).unwrap();
    bring_in_and_start(&f.h, job);
    rounds(&mut f, 3);
    assert_eq!(f.times("run"), 1);
}

#[test]
fn the_memo_is_required_and_kept_to_its_limit() {
    let (mut f, job, kids, _) = lead("lw-none", 1, "");
    end(&f, kids[0]);
    rounds(&mut f, 3);
    let last = notes(&f, job).pop().unwrap();
    assert!(
        matches!(&last, Note::WakeFailed { reason, .. } if reason == "沒有交判斷或備忘"),
        "{last:?}"
    );
    for (n, want) in [(MEMO_MAX, false), (MEMO_MAX + 1, true)] {
        let body: &'static str = "字".repeat(n).leak();
        let (mut f, job, kids, _) = lead(&format!("lw-memo-{n}"), 1, body);
        end(&f, kids[0]);
        rounds(&mut f, 3);
        let Some(Note::WakeDone { memo, cut, .. }) = notes(&f, job).pop() else {
            panic!("沒有看成");
        };
        assert_eq!((memo.chars().count(), cut), (MEMO_MAX, want));
    }
    // 寫「沒有」就是沒有：下次不印那段。
    let (mut f, job, kids, _) = lead("lw-memo-no", 1, "沒有");
    end(&f, kids[0]);
    rounds(&mut f, 3);
    say(&f, job, "再看一次");
    rounds(&mut f, 3);
    assert!(!f.asked("run", 3).contains("你上次留的備忘"));
}

const HOUR: i64 = 3_600_000;

/// 備忘第一行排的時間：題目印得出現在幾點與上次排的；那一行讀走，不出現在下次的備忘，也不占字數。
#[test]
fn next_look_is_read_from_the_memo_and_printed_back() {
    let at = date_clock(NOW + 24 * HOUR);
    let memo = "字".repeat(MEMO_MAX);
    let body: &'static str = format!("下次再看：{at}\n{memo}").leak();
    let (mut f, job, kids, orders) = lead("lw-next", 2, body);
    end(&f, kids[0]);
    rounds(&mut f, 3);
    let now = date_clock(orders.borrow()[0].lead.as_ref().unwrap().now);
    let first = part(&f.asked("run", 2), "現在");
    assert_eq!(first, format!("{now}（台北時間）"));
    let last = notes(&f, job).pop().unwrap();
    assert!(
        matches!(&last, Note::WakeDone { cut: false, memo: m, .. } if *m == memo),
        "{last:?}"
    );
    let month = foreman::taipei::day_clock(NOW + 24 * HOUR);
    let said = note(&last, &Steps::new(None));
    let want = format!("AI 看完了：照題目做完了\n  {month} 再看一次\n  留給下次：{memo}");
    assert_eq!(said, want);

    say(&f, job, "再看一次");
    rounds(&mut f, 3);
    let second = f.asked("run", 3);
    let line = format!("你上次排了 {at} 再看。這次要留著就重寫一次，沒寫就取消。");
    assert!(part(&second, "現在").ends_with(&line), "{second}");
    assert_eq!(part(&second, "你上次留的備忘"), memo);
}

/// 寫錯時判斷與其餘備忘照收，歷史寫原因。
#[test]
fn next_look_written_wrong_still_counts_as_seen() {
    let (mut f, job, kids, _) = lead("lw-next-bad", 2, "下次再看：明早九點\n沒有");
    end(&f, kids[0]);
    rounds(&mut f, 3);
    assert_eq!(f.row(job).job.wake.next_at, None);
    let said = note(&notes(&f, job).pop().unwrap(), &Steps::new(None));
    let tomorrow = date_clock(NOW + 24 * HOUR);
    let day = tomorrow.split(' ').next().unwrap();
    let want =
        format!("AI 看完了：照題目做完了\n  沒有排下次：「明早九點」讀不懂，要寫成 {day} 09:00");
    assert_eq!(said, want);
}

#[test]
fn next_look_reads_the_ways_an_ai_writes_it() {
    // 23:00:40；題目只印到分，照 23:00 加 10 分鐘寫的要排得成。
    let now = minute("2026-12-27 23:00").unwrap() + 40_000;
    let nine = minute("2026-12-28 09:00").unwrap();
    for (memo, rest) in [
        ("下次再看：2026-12-28 09:00", ""),
        ("下次再看:2026-12-28 09:00\n沒有", "沒有"),
        ("\n- 下次再看： 2026-12-28 09:00 \n\n沒有", "沒有"),
        ("**下次再看：** 2026-12-28 09:00\n比對文字", "比對文字"),
        ("**下次再看**：2026-12-28 09:00", ""),
        ("> `下次再看：2026-12-28 09:00`\r\n甲\n乙", "甲\n乙"),
        ("## 下次再看：2026-12-28 09:00（台北時間）", ""),
        ("下次再看：`2026-12-28 09:00`（台北時間）", ""),
    ] {
        assert_eq!(
            next_look(memo, now, None),
            (Some(nine), None, rest),
            "{memo:?}"
        );
    }
    for memo in ["", "沒有", "等 22 結束"] {
        assert_eq!(next_look(memo, now, None), (None, None, memo));
    }
    // 寫歪的：備忘原樣留著，原因寫明。
    for memo in [
        "等 22 結束\n- 下次再看：2026-12-28 09:00",
        "下次再看 2026-12-28 09:00",
        "1. 下次再看：2026-12-28 09:00\n甲",
        "備忘：下次再看：2026-12-28 09:00",
        "「下次再看：2026-12-28 09:00」",
    ] {
        let (at, bad, rest) = next_look(memo, now, None);
        assert_eq!((at, rest), (None, memo));
        assert!(
            bad.unwrap().contains("要寫在第一行最前面、後面接冒號"),
            "{memo:?}"
        );
    }
}

#[test]
fn next_look_keeps_to_ten_minutes_and_thirty_days() {
    let now = minute("2026-12-27 23:00").unwrap() + 40_000;
    let got = |time: &str| {
        let memo = format!("下次再看：{time}\n甲");
        let (at, bad, rest) = next_look(&memo, now, None);
        assert_eq!(rest, "甲", "其餘備忘照收");
        assert_eq!(at.is_none(), bad.is_some(), "沒排成一定有原因");
        at.map(date_clock).or(bad).unwrap()
    };
    for ok in ["2026-12-27 23:10", "2027-01-26 23:00"] {
        assert_eq!(got(ok), ok);
    }
    let long = "很".repeat(150);
    let unread = "讀不懂，要寫成 2026-12-28 09:00";
    for (time, why) in [
        ("2026-12-27 23:09", "不到 10 分鐘後"),
        ("2026-12-26 09:00", "不到 10 分鐘後"),
        ("2027-01-26 23:01", "超過 30 天後"),
        ("2027-02-30 09:00", unread),
        ("2026-12-28 24:00", unread),
        ("2026-12-28 9:00", unread),
        ("12/28 09:00", unread),
        ("明早九點", unread),
        ("", unread),
    ] {
        assert_eq!(got(time), format!("「{time}」{why}"));
    }
    assert_eq!(got(&long), format!("「{}」{unread}", "很".repeat(100)));
}

/// 上次排的快到時先被別的事叫起來：照題目重寫的要留得住；寫別的時間照樣看 10 分鐘。
#[test]
fn next_look_written_again_keeps_a_time_that_is_close() {
    let now = minute("2026-12-28 08:55").unwrap();
    let nine = minute("2026-12-28 09:00");
    let memo = "下次再看：2026-12-28 09:00";
    assert_eq!(next_look(memo, now, nine), (nine, None, ""));
    let (at, bad, _) = next_look("下次再看：2026-12-28 09:01", now, nine);
    assert!(at.is_none() && bad.is_some());
}

/// 同一件事走完整流程：剩 8 分鐘時你說了話，AI 照題目重寫，那個時間還在。
#[test]
fn next_look_rewritten_when_close_survives_the_whole_way() {
    let at = minute(&date_clock(NOW + HOUR / 4)).unwrap();
    let body: &'static str = format!("下次再看：{}\n沒有", date_clock(at)).leak();
    let (mut f, job, kids, _) = lead("lw-next-close", 2, body);
    end(&f, kids[0]);
    rounds(&mut f, 3);
    assert_eq!(f.row(job).job.wake.next_at, Some(at));
    f.tick_after(7 * 60_000);
    say(&f, job, "再看一次");
    rounds(&mut f, 3);
    assert_eq!(f.times("run"), 2);
    let wake = f.row(job).job.wake;
    assert_eq!((wake.run, wake.next_at), (None, Some(at)));
}

/// 題目檔寫的數字跟程式用的是同一組。
#[test]
fn next_look_limits_in_the_prompt_match_the_code() {
    let hours = foreman_core::decide::STUCK_HOURS;
    let text = include_str!("../../../tables/prompts/lead-wake.md");
    for want in [
        format!("最早 {NEXT_MIN} 分鐘後、最晚 {NEXT_DAYS} 天後"),
        format!("不受 {NEXT_MIN} 分鐘限制"),
        format!("超過 {hours} 小時"),
    ] {
        assert!(text.contains(&want), "題目檔沒有「{want}」");
    }
}

/// 升版前寫的派工單沒有「現在」：照樣讀得進來，題目不印那段。
#[test]
fn next_look_leaves_an_old_order_readable() {
    let (mut f, _, kids, orders) = lead("lw-next-old", 2, "沒有");
    end(&f, kids[0]);
    rounds(&mut f, 3);
    let mut old = serde_json::to_value(orders.borrow()[0].lead.as_ref().unwrap()).unwrap();
    assert!(old.as_object_mut().unwrap().remove("now").is_some());
    let old: LeadBrief = serde_json::from_value(old).unwrap();
    let mut text = String::new();
    push(&mut text, &old);
    assert!(!text.contains("## 現在"), "{text}");
    assert!(text.contains("## 這次為什麼叫你"), "{text}");
}

/// 底下很多件時，結束而且看過的只寫幾件；剛結束的照樣一件一行。
#[test]
fn a_long_list_folds_only_what_it_has_seen() {
    let (mut f, _, kids, _) = lead("lw-many", 61, "沒有");
    end(&f, kids[0]);
    rounds(&mut f, 3);
    assert_eq!(part(&f.asked("run", 2), "底下的工作").lines().count(), 61);
    end(&f, kids[1]);
    rounds(&mut f, 3);
    let under = part(&f.asked("run", 3), "底下的工作");
    assert!(!under.contains(&format!("- {}「", kids[0])), "{under}");
    assert!(under.contains(&format!("- {}「", kids[1])));
    assert!(under.ends_with("另外 1 件之前就結束、你看過了，不再列"));
}

/// 結束的那件最後說自己做了什麼，印成白話，不是存的那串 JSON。
#[test]
fn what_a_finished_one_did_reads_as_plain_words() {
    let (mut f, job, _, _) = lead("lw-did", 1, "沒有");
    let table = "title = \"做\"\nname = \"one\"\nformat = 1\n\n[[step]]\nid = \"make\"\nkind = \"ai\"\nprompt = \"p/a.md\"\n";
    let new = NewJob {
        snapshot: snapshot_of(table, "做"),
        given: Default::default(),
        ..new_job("會做完的")
    };
    let kid = f.h.open_job_under(new, Some(job)).unwrap();
    bring_in_and_start(&f.h, kid);
    rounds(&mut f, 6);
    let under = part(&f.asked("run", 2), "底下的工作");
    let want = "它最後說：加了「匯出」鈕，存成 \"a.csv\"。 第二行";
    assert!(under.ends_with(want), "{under}");
}

/// 說過的話超過 40,000 字：剛說的全文印，從最舊、讀過的那句起縮短，題目寫明縮了幾句。
#[test]
fn long_words_shorten_only_the_old_ones() {
    let (mut f, job, _, _) = lead("lw-words", 1, "沒有");
    let long = |c: &str| c.repeat(3_000);
    for _ in 0..10 {
        say(&f, job, &long("甲"));
    }
    rounds(&mut f, 3);
    let first = f.asked("run", 2);
    assert_eq!(first.matches("甲").count(), 30_000, "沒超過就全文");
    for _ in 0..5 {
        say(&f, job, &long("新"));
    }
    rounds(&mut f, 3);
    let next = f.asked("run", 3);
    assert_eq!(next.matches("新").count(), 15_000, "剛說的一律全文");
    // 每句前面有哪天說的「12/7：」，算在 200 字裡。
    assert_eq!(next.matches("甲").count(), 8 * 3_000 + 2 * (200 - 5));
    assert!(next.contains("2 句只印開頭、0 句沒印"), "{next}");
}

/// 叫醒跟一般 AI 步驟一樣排隊；開著卻沒寫提示詞的格子沒有東西要排。
#[test]
fn a_look_queues_like_any_ai_step() {
    use foreman::worker::queue::{Kind, kind_of};
    let kind = |text: &str| kind_of(&foreman_core::table::parse(text).unwrap().steps[0].body);
    assert!(matches!(kind(LEAD), Some(Kind::Ai)));
    let quiet = "title = \"統\"\nname = \"q\"\nformat = 15\n\n[[step]]\nid = \"run\"\nkind = \"children\"\nopen = true\n";
    assert!(kind(quiet).is_none());
}

/// 舊話太長：從最舊的起只印開頭，還是放不下才整句不印；剛好放得下一句都不動。
#[test]
fn old_words_are_cut_from_the_oldest() {
    let long = |c: &str| c.repeat(300);
    let all = vec![long("甲"), long("乙"), "短".to_string()];
    let same = shorten(all.clone(), 601);
    assert_eq!(same, (all.clone(), 0, 0));
    let (kept, cut, out) = shorten(all.clone(), 600);
    assert_eq!((cut, out), (1, 0));
    assert_eq!(kept[0], format!("{}……", "甲".repeat(200)));
    assert_eq!(kept[1..], all[1..]);
    let (kept, cut, out) = shorten(all.clone(), 203);
    assert_eq!((kept.len(), cut, out), (2, 1, 1), "最舊那句整句不印");
    assert_eq!(kept[1], "短");
    let (kept, cut, out) = shorten(all, 0);
    assert_eq!((kept.len(), cut, out), (0, 0, 3));
    // 使用者自己打的「……」不算截短的。
    let dots = vec!["再想想……".to_string(), long("乙")];
    let (kept, cut, out) = shorten(dots, 203);
    assert_eq!((kept.len(), cut, out), (1, 1, 1));
    let dots = vec!["甲……".to_string(), "乙……".to_string(), long("丙")];
    let (kept, cut, out) = shorten(dots, 210);
    assert_eq!((kept.len(), cut, out), (3, 1, 0));
    // 截了不會比較短的不截。
    let near = vec!["丁".repeat(202), "戊".repeat(203)];
    assert_eq!(shorten(near.clone(), 404).0[0], near[0]);
}
