//! AI 問的題哪些一直等你、不到期照預設答（`store::picks::held_why`），與寫進資料檔之後到期照不照答。
//!
//! 邊界：判斷那支是純函式，直接餵步驟表與題目；寫入與到期走真的資料檔與寫入的執行緒，時鐘由測試撥。
//! 1. 判斷的五點各一正一反，照先後：退不掉、要你動手（沒答當成要）、討論的表、合併之後、寫交接或結論；讀不到表一律等。
//! 2. 四張正式步驟表每個 AI 格子判出來的原因。
//! 3. 寫進資料檔：存 AI 答的要不要動手、原因；有原因的存成一直等，期限過了多久都不答；沒原因的照舊到期照預設答。
//! 4. 讀不到這次執行時照收題目、存成認不出、一直等。
//! 5. 升級前存的題（新兩欄空的）照舊到期照預設答。
//! 6. 原因的字與資料檔的 CHECK 一字不差；結果表格裡題目的每一欄，給 AI 的交題目說明都寫到。
//! 7. 交題目當下（`picks::go_on`）：只差一個選擇的題當場照建議答、換下一次執行；一題答一題等時一起帶給 AI；
//!    同一格同一次進格最多 3 次、退回重進重新數；你選過的同一題照你的字答（沿用）、對不上或帶去向就等；
//!    程式答的不選帶去向的選項；同一題只有最新而且答了的那筆能改選、派工單只列它，還沒答的新一列不蓋掉舊的；
//!    輪數只數同一格（別格的不算）。
//!
//! 保護不到：真的 Claude Code 有沒有照表格填 `needs_you`（`claude_real.rs` 的 `asks_when_ambiguous`，本機跑）；
//! 卡片上存 0 之後換成「一直等你」那句（`web/js/rows.js`、`views.js`）沒有測試守：網頁假資料的題都是退得掉。
#![allow(clippy::unwrap_used, clippy::expect_used)]

mod store_common;
mod web_store;

use foreman::store::picks::{Held, held_why};
use foreman::store::said::{Gave, Goes, Said, SaidOption, SaidQuestion};
use foreman::store::writer::{Handle, Writer};
use foreman::store::{
    Act, Actor, Answer, AnswerHow, By, JobId, Millis, NewJob, QuestionDone, QuestionWrite,
    StoreError,
};
use foreman::worker::claude::RESULT_SCHEMA;
use foreman::worker::parts::ASKING;
use foreman_core::decide::{Event, Note, Refusal, Status};
use foreman_core::said::HANDOFF;
use foreman_core::table::{Body, MERGE, Step, Table, parse};
use rusqlite::Connection;
use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicI64, Ordering};
use store_common::{NOW, snapshot_of, started_walk_job, temp_dir};
use web_store::World;

const HOUR: Millis = 3_600_000;

fn question(undoable: bool, needs_you: Option<bool>) -> SaidQuestion {
    let option = |key: &str| SaidOption {
        key: key.to_string(),
        text: format!("選 {key}"),
        outcome: format!("做 {key}"),
        recommended: key == "a",
        goes: None,
    };
    SaidQuestion {
        text: format!("退得掉 {undoable}、要動手 {needs_you:?}"),
        context: None,
        options: vec![option("a"), option("b")],
        default: "a".to_string(),
        due_hours: 24,
        undoable,
        needs_you,
        why: None,
        redo: None,
    }
}

/// 只差一個選擇、退得掉：程式沒別的理由擋就到期照預設。
fn plain() -> SaidQuestion {
    question(true, Some(false))
}

fn ai(id: &str, gives: &[&str]) -> Step {
    Step {
        id: id.to_string(),
        when: Vec::new(),
        progress: None,
        label: None,
        column: None,
        body: Body::Ai {
            prompt: "p/a.md".to_string(),
            conversation: id.to_string(),
            model: None,
            timeout_min: None,
            on_fail: None,
            gives_criteria: false,
            checks_criteria: false,
            gives: gives.iter().map(|g| (*g).to_string()).collect(),
            reads: Vec::new(),
            keeps_changes: false,
            helpers: 0,
            fresh_after: None,
            card: None,
        },
    }
}

fn program(id: &str, action: &str) -> Step {
    Step {
        id: id.to_string(),
        when: Vec::new(),
        progress: None,
        label: None,
        column: None,
        body: Body::Program {
            action: action.to_string(),
            script: None,
            sets: Vec::new(),
            timeout_min: None,
            on_fail: None,
            pick: Vec::new(),
            reads: Vec::new(),
            on_conflict: None,
        },
    }
}

fn table(work_type: Option<&str>, steps: Vec<Step>) -> Table {
    Table {
        format: 17,
        name: "t".to_string(),
        title: "t".to_string(),
        facts: BTreeMap::new(),
        style: None,
        redteam: false,
        no_changes: false,
        work_type: work_type.map(str::to_string),
        steps,
    }
}

/// 一列判斷：說明、表與第幾格、題目、該判出的原因。
type Case<'a> = (
    &'a str,
    Option<(&'a Table, usize)>,
    SaidQuestion,
    Option<Held>,
);

#[test]
fn each_reason_in_order() {
    let t = table(None, vec![ai("do", &["plan"])]);
    let topic = table(Some("topic"), vec![ai("talk", &["take"])]);
    let feature = table(Some("feature"), vec![ai("talk", &["take"])]);
    let merged = table(
        None,
        vec![
            ai("implement", &["pr"]),
            program("merge", MERGE),
            ai("after", &[]),
        ],
    );
    let closing = table(None, vec![ai("do", &["take"]), ai("conclude", &[HANDOFF])]);
    let both = table(
        None,
        vec![program("merge", MERGE), ai("handoff", &[HANDOFF])],
    );
    // (說明, 表與第幾格, 題目, 該判出的原因)
    let cases: [Case; 16] = [
        (
            "1. 退不掉：答了不用動手也等",
            Some((&t, 0)),
            question(false, Some(false)),
            Some(Held::Undoable),
        ),
        ("1. 反：退得掉、不用動手", Some((&t, 0)), plain(), None),
        (
            "2. 要你動手",
            Some((&t, 0)),
            question(true, Some(true)),
            Some(Held::NeedsYou),
        ),
        (
            "2. 沒答要不要動手當成要",
            Some((&t, 0)),
            question(true, None),
            Some(Held::Unmarked),
        ),
        (
            "先後：退不掉排在要動手前面",
            Some((&t, 0)),
            question(false, Some(true)),
            Some(Held::Undoable),
        ),
        ("3. 討論的表", Some((&topic, 0)), plain(), Some(Held::Topic)),
        ("3. 反：別種表", Some((&feature, 0)), plain(), None),
        (
            "4. 合併之後",
            Some((&merged, 2)),
            plain(),
            Some(Held::AfterMerge),
        ),
        ("4. 反：合併之前", Some((&merged, 0)), plain(), None),
        (
            "5. 寫交接或結論",
            Some((&closing, 1)),
            plain(),
            Some(Held::Closing),
        ),
        ("5. 反：交別的文字", Some((&closing, 0)), plain(), None),
        (
            "先後：合併之後的交接算合併之後",
            Some((&both, 1)),
            plain(),
            Some(Held::AfterMerge),
        ),
        ("讀不到表：一律等", None, plain(), Some(Held::Unknown)),
        (
            "格子號超出表：一律等",
            Some((&t, 9)),
            plain(),
            Some(Held::Unknown),
        ),
        (
            "讀不到表時要動手照判",
            None,
            question(true, Some(true)),
            Some(Held::NeedsYou),
        ),
        (
            "讀不到表時退不掉照判",
            None,
            question(false, None),
            Some(Held::Undoable),
        ),
    ];
    for (what, at, q, want) in &cases {
        assert_eq!(held_why(*at, q), *want, "{what}");
    }
}

fn real(name: &str) -> Table {
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join(format!("../../tables/{name}.toml"));
    let text = std::fs::read_to_string(&path).unwrap();
    parse(&text).unwrap_or_else(|p| panic!("{name} 讀不懂：{p:?}"))
}

/// 每個 AI 格子的 id → 判出來的原因（只差一個選擇、退得掉的題）。
fn ai_steps(t: &Table) -> Vec<(String, Option<Held>)> {
    (t.steps.iter().enumerate())
        .filter(|(_, s)| matches!(s.body, Body::Ai { .. }))
        .map(|(i, s)| (s.id.clone(), held_why(Some((t, i)), &plain())))
        .collect()
}

#[test]
fn shipped_tables() {
    // 改程式與小修：合併之前的格子照 AI 標的；交接在合併之後，一律等。
    for name in ["code-change", "small-fix"] {
        let got = ai_steps(&real(name));
        let (last, before) = got.split_last().unwrap();
        assert_eq!(
            last,
            &("handoff".to_string(), Some(Held::AfterMerge)),
            "{name}"
        );
        assert!(
            before.iter().all(|(_, h)| h.is_none()),
            "{name} 合併前的格子應該照 AI 標的：{before:?}"
        );
    }
    // 討論：每一格都等。
    let topic = ai_steps(&real("topic"));
    assert!(!topic.is_empty());
    assert!(
        topic.iter().all(|(_, h)| *h == Some(Held::Topic)),
        "{topic:?}"
    );
    // 量測與寫文件：照交代做的那格照 AI 標的，寫結論那格等。
    assert_eq!(
        ai_steps(&real("report")),
        vec![
            ("do".to_string(), None),
            ("conclude".to_string(), Some(Held::Closing)),
        ]
    );
}

struct T {
    db: PathBuf,
    _w: Writer,
    h: Handle,
    at: Arc<AtomicI64>,
}

fn open(name: &str) -> T {
    let db = temp_dir(name).join("foreman.db");
    let at = Arc::new(AtomicI64::new(NOW));
    let read = at.clone();
    let w = Writer::open(&db, Box::new(move || read.load(Ordering::SeqCst))).unwrap();
    let h = w.handle();
    T { db, _w: w, h, at }
}

fn ask_in(t: &T, job: JobId, questions: Vec<SaidQuestion>) {
    let count = u32::try_from(questions.len()).unwrap();
    let said = Said::Gave(Gave {
        questions,
        ..Gave::default()
    });
    t.h.apply(Act {
        said: Some(said),
        ..Act::new(job, Event::Asked { run: 1, count }, Actor::Program)
    })
    .unwrap();
}

type Row = (bool, Option<bool>, Option<String>);

fn rows(db: &Path, job: JobId) -> Vec<Row> {
    Connection::open(db)
        .unwrap()
        .prepare(
            "SELECT undoable, needs_you, held_why FROM questions WHERE job_id = ?1 ORDER BY id",
        )
        .unwrap()
        .query_map([job], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))
        .unwrap()
        .map(Result::unwrap)
        .collect()
}

fn due(t: &T, job: JobId, question: i64, now: Millis) -> QuestionDone {
    t.at.store(now, Ordering::SeqCst);
    t.h.question(QuestionWrite::Due { job, question, now })
        .unwrap()
}

fn held(h: Held) -> Option<String> {
    Some(h.as_str().to_string())
}

/// 改 `write_asked` 存 `undoable` 那一行（拿掉 `&& held.is_none()`）這支會紅。
#[test]
fn a_question_needing_you_is_never_answered_for_you() {
    let t = open("picks-hands");
    let job = t.h.open_job(started_walk_job("匯出待辦", true)).unwrap();
    ask_in(
        &t,
        job,
        vec![
            plain(),
            question(true, Some(true)),
            question(true, None),
            question(false, Some(false)),
        ],
    );
    assert_eq!(
        rows(&t.db, job),
        vec![
            (true, Some(false), None),
            (false, Some(true), held(Held::NeedsYou)),
            (false, None, held(Held::Unmarked)),
            (false, Some(false), held(Held::Undoable)),
        ]
    );
    // 只差一個選擇的那題交出來就照預設答掉（`go_on`）；期限過了很久，其他照樣一直等。
    let late = NOW + 1_000 * HOUR;
    for q in 2..=4 {
        assert!(
            !matches!(due(&t, job, q, late), QuestionDone::Answered(_)),
            "第 {q} 題不該替你答"
        );
    }
    let answered: Vec<Option<String>> = Connection::open(&t.db)
        .unwrap()
        .prepare("SELECT answer FROM questions WHERE job_id = ?1 ORDER BY id")
        .unwrap()
        .query_map([job], |r| r.get(0))
        .unwrap()
        .map(Result::unwrap)
        .collect();
    assert_eq!(answered, [Some("a".to_string()), None, None, None]);
}

#[test]
fn a_topic_table_always_waits() {
    let t = open("picks-topic");
    let toml = "format = 16\nname = \"talk\"\ntitle = \"談一件事\"\nwork_type = \"topic\"\n\
                [[step]]\nid = \"talk\"\nkind = \"ai\"\nprompt = \"p/a.md\"\n";
    let new = NewJob {
        snapshot: snapshot_of(toml, "談一件事"),
        given: BTreeMap::new(),
        ..started_walk_job("選哪一套", true)
    };
    let job = t.h.open_job(new).unwrap();
    ask_in(&t, job, vec![plain()]);
    assert_eq!(
        rows(&t.db, job),
        vec![(false, Some(false), held(Held::Topic))]
    );
}

#[test]
fn no_run_row_keeps_the_question_and_waits() {
    let t = open("picks-no-run");
    let job = t.h.open_job(started_walk_job("匯出待辦", true)).unwrap();
    // 升級補列之前就開始的工作沒有那一列。
    Connection::open(&t.db)
        .unwrap()
        .execute("DELETE FROM runs WHERE job_id = ?1", [job])
        .unwrap();
    ask_in(&t, job, vec![plain()]);
    assert_eq!(
        rows(&t.db, job),
        vec![(false, Some(false), held(Held::Unknown))]
    );
}

#[test]
fn questions_saved_before_the_upgrade_still_default() {
    let t = open("picks-old");
    let job = t.h.open_job(started_walk_job("匯出待辦", true)).unwrap();
    // 先存成一直等、還沒答，再改成升級前的樣子（現在只差一個選擇的題交出來就答掉了）。
    ask_in(&t, job, vec![question(false, Some(false))]);
    // 升級前存的題：新兩欄都是空的，只看原本的 undoable。
    Connection::open(&t.db)
        .unwrap()
        .execute(
            "UPDATE questions SET needs_you = NULL, held_why = NULL, undoable = 1 WHERE job_id = ?1",
            [job],
        )
        .unwrap();
    assert!(matches!(
        due(&t, job, 1, NOW + 24 * HOUR),
        QuestionDone::Answered(_)
    ));
}

#[test]
fn reason_words_match_the_database_check() {
    let sql = include_str!("../migrations/075_question_held.sql");
    let line = sql
        .lines()
        .find(|l| l.contains("ADD COLUMN held_why"))
        .expect("改版檔要加 held_why");
    let inside = line
        .split_once("IN (")
        .unwrap()
        .1
        .split_once(')')
        .unwrap()
        .0;
    let in_check: BTreeSet<&str> = inside
        .split(',')
        .map(|w| w.trim().trim_matches('\''))
        .collect();
    let in_code: BTreeSet<&str> = Held::ALL.iter().map(|h| h.as_str()).collect();
    assert_eq!(in_check, in_code);
    assert_eq!(in_code.len(), Held::ALL.len(), "原因的字有重複");
    // 資料檔真的收得下每個字、收不下別的字。
    let t = open("picks-words");
    let job = t.h.open_job(started_walk_job("匯出待辦", true)).unwrap();
    ask_in(&t, job, vec![plain()]);
    let c = Connection::open(&t.db).unwrap();
    for h in Held::ALL {
        c.execute("UPDATE questions SET held_why = ?1", [h.as_str()])
            .unwrap_or_else(|e| panic!("{h:?}：{e}"));
    }
    assert!(
        c.execute("UPDATE questions SET held_why = 'later'", [])
            .is_err()
    );
    assert!(c.execute("UPDATE questions SET needs_you = 2", []).is_err());
}

#[test]
fn the_asking_prompt_covers_every_question_field() {
    let schema: serde_json::Value = serde_json::from_str(RESULT_SCHEMA).unwrap();
    let item = &schema["properties"]["questions"]["items"];
    let fields: Vec<&String> = item["properties"].as_object().unwrap().keys().collect();
    assert!(fields.iter().any(|f| *f == "needs_you"));
    for f in &fields {
        assert!(ASKING.contains(&format!("`{f}`")), "交題目說明沒寫到 {f}");
    }
    let required = item["required"].as_array().unwrap();
    assert!(
        required.iter().any(|v| v == "needs_you"),
        "要不要動手要列成必填"
    );
    assert!(ASKING.contains("跑指令"), "要舉要他動手的例子");
    // 改得回來又不用他動手的題程式馬上答：不再說交了題目就停下、不回照預設做。
    assert!(ASKING.contains("馬上照"));
    for old in ["交了題目這一格就停下等他", "不回就照預設做", "到期照預設做"]
    {
        assert!(!ASKING.contains(old), "交題目說明還寫著「{old}」");
        assert!(!RESULT_SCHEMA.contains(old), "結果表格還寫著「{old}」");
    }
    assert!(!RESULT_SCHEMA.contains("不回就照 default 做"));
}

/// 改選時工作怎麼走（`picks::where_to`）：每種狀態、每種停下原因各走一次，照表由上往下第一個對到的算。
/// 表：寫計畫（0）、寫程式（1）、合併（2）、合併後（3）；題是寫程式那格第 5 次執行問的。
#[test]
fn where_to_covers_every_status_and_why() {
    use foreman::store::picks::{
        CHILDREN, Can, DROPPED, Ended, GONE, Keep, MERGING, Now, OTHER, RESUME, STUCK, where_to,
    };
    use foreman_core::decide::{Status as S, Why, new_job};
    use foreman_core::place::Place;
    let t = table(
        None,
        vec![
            ai("plan", &[]),
            ai("code", &[]),
            program("merge", MERGE),
            ai("after", &[]),
        ],
    );
    let gone = 10_000;
    // 說明、狀態、進過合併那格、去處、按過開始、PR 已合併、現在這次執行還有幾題沒答、問那題的格子、該得到的。
    type Row<'a> = (&'a str, S, bool, Place, bool, bool, i64, usize, Can);
    let broken = || Why::Broken {
        reason: "逾時".to_string(),
        doubt: None,
    };
    let rows: Vec<Row> = vec![
        (
            "PR 已合併",
            S::Running { step: 1, run: 6 },
            false,
            Place::ThisWeek,
            true,
            true,
            0,
            1,
            Can::Elsewhere(Ended::Merged),
        ),
        // 沒走過合併那格的做完（量測、報告這類）。
        (
            "做完",
            S::Done,
            false,
            Place::Done,
            true,
            false,
            0,
            1,
            Can::Elsewhere(Ended::Done),
        ),
        (
            "做完、合併過",
            S::Done,
            true,
            Place::Done,
            true,
            true,
            0,
            1,
            Can::Elsewhere(Ended::Merged),
        ),
        (
            "放棄、合併過",
            S::Cancelled,
            true,
            Place::Dropped,
            true,
            true,
            0,
            1,
            Can::Elsewhere(Ended::Merged),
        ),
        (
            "取消",
            S::Cancelled,
            false,
            Place::Dropped,
            true,
            false,
            0,
            1,
            Can::Not(DROPPED),
        ),
        (
            "放棄",
            S::Ready { step: 1 },
            false,
            Place::Dropped,
            true,
            false,
            0,
            1,
            Can::Not(DROPPED),
        ),
        (
            "正在合併",
            S::Running { step: 2, run: 6 },
            true,
            Place::ThisWeek,
            true,
            false,
            0,
            1,
            Can::Not(MERGING),
        ),
        // 合併那格跑到一半 PR 已經合併：照樣是正在合併，不當成已合併另開一件。
        (
            "正在合併、PR 已合併",
            S::Running { step: 2, run: 6 },
            true,
            Place::ThisWeek,
            true,
            true,
            0,
            1,
            Can::Not(MERGING),
        ),
        (
            "走過合併",
            S::Ready { step: 3 },
            true,
            Place::ThisWeek,
            true,
            false,
            0,
            1,
            Can::Elsewhere(Ended::Merged),
        ),
        (
            "收尾",
            S::WaitingYou {
                step: 1,
                run: 6,
                why: Why::WrapUp,
            },
            false,
            Place::ThisWeek,
            true,
            false,
            0,
            1,
            Can::Elsewhere(Ended::Wrapped),
        ),
        (
            "還沒開始",
            S::Pending,
            false,
            Place::ThisWeek,
            true,
            false,
            0,
            1,
            Can::Not(RESUME),
        ),
        (
            "被停掉",
            S::Halted { step: 1 },
            false,
            Place::ThisWeek,
            true,
            false,
            0,
            1,
            Can::Not(RESUME),
        ),
        (
            "不在本週",
            S::Ready { step: 1 },
            false,
            Place::Later,
            true,
            false,
            0,
            1,
            Can::Not(RESUME),
        ),
        (
            "暫停",
            S::Ready { step: 1 },
            false,
            Place::Paused,
            true,
            false,
            0,
            1,
            Can::Not(RESUME),
        ),
        (
            "沒按開始",
            S::Ready { step: 1 },
            false,
            Place::ThisWeek,
            false,
            false,
            0,
            1,
            Can::Not(RESUME),
        ),
        (
            "等子工作",
            S::WaitingChildren {
                step: 1,
                run: 6,
                open: false,
            },
            false,
            Place::ThisWeek,
            true,
            false,
            0,
            1,
            Can::Not(CHILDREN),
        ),
        (
            "缺資料",
            S::WaitingYou {
                step: 1,
                run: 6,
                why: Why::MissingFact {
                    fact: "ui".to_string(),
                },
            },
            false,
            Place::ThisWeek,
            true,
            false,
            0,
            1,
            Can::Not(STUCK),
        ),
        (
            "子工作被取消",
            S::WaitingYou {
                step: 1,
                run: 6,
                why: Why::ChildCancelled { count: 1 },
            },
            false,
            Place::ThisWeek,
            true,
            false,
            0,
            1,
            Can::Not(STUCK),
        ),
        (
            "要等的被取消",
            S::WaitingYou {
                step: 1,
                run: 6,
                why: Why::AfterCancelled {
                    count: 1,
                    was: None,
                },
            },
            false,
            Place::ThisWeek,
            true,
            false,
            0,
            1,
            Can::Not(STUCK),
        ),
        (
            "步驟換過",
            S::Running { step: 1, run: 6 },
            false,
            Place::ThisWeek,
            true,
            false,
            0,
            gone,
            Can::Not(GONE),
        ),
        (
            "同一次執行還有題沒答",
            S::Running { step: 1, run: 5 },
            false,
            Place::ThisWeek,
            true,
            false,
            1,
            1,
            Can::Keep(Keep::SameRun),
        ),
        (
            "被退回計畫",
            S::Ready { step: 0 },
            false,
            Place::ThisWeek,
            true,
            false,
            0,
            1,
            Can::Keep(Keep::NotYet),
        ),
        (
            "計畫關卡",
            S::WaitingYou {
                step: 0,
                run: 6,
                why: Why::Gate,
            },
            false,
            Place::ThisWeek,
            true,
            false,
            0,
            1,
            Can::Keep(Keep::NotYet),
        ),
        // 實作第 5 次執行問的照預設答掉、第 6 次又問了一題在等你：回去的話第 6 次那題就再也答不了。
        (
            "後一次執行在等你答",
            S::Running { step: 1, run: 6 },
            false,
            Place::ThisWeek,
            true,
            false,
            1,
            1,
            Can::Not(OTHER),
        ),
        (
            "在跑",
            S::Running { step: 1, run: 6 },
            false,
            Place::ThisWeek,
            true,
            false,
            0,
            1,
            Can::Redo(1),
        ),
        (
            "該走下一格",
            S::Ready { step: 2 },
            false,
            Place::ThisWeek,
            true,
            false,
            0,
            1,
            Can::Redo(1),
        ),
        (
            "停在關卡",
            S::WaitingYou {
                step: 3,
                run: 6,
                why: Why::Gate,
            },
            false,
            Place::ThisWeek,
            true,
            false,
            0,
            1,
            Can::Redo(1),
        ),
        (
            "合併那格沒做完",
            S::WaitingYou {
                step: 2,
                run: 6,
                why: broken(),
            },
            true,
            Place::ThisWeek,
            true,
            false,
            0,
            1,
            Can::Redo(1),
        ),
        (
            "合併那格不過",
            S::WaitingYou {
                step: 2,
                run: 6,
                why: Why::Failed {
                    reason: "紅".to_string(),
                },
            },
            true,
            Place::ThisWeek,
            true,
            false,
            0,
            1,
            Can::Redo(1),
        ),
    ];
    let mut statuses = BTreeSet::new();
    let mut whys = BTreeSet::new();
    for (what, status, entered, place, started, merged, left_now, q_step, want) in rows {
        let mut job = new_job(&t, BTreeMap::new()).unwrap();
        statuses.insert(
            format!("{status:?}")
                .split([' ', '{'])
                .next()
                .unwrap()
                .to_string(),
        );
        if let S::WaitingYou { why, .. } = &status {
            whys.insert(
                format!("{why:?}")
                    .split([' ', '{'])
                    .next()
                    .unwrap()
                    .to_string(),
            );
        }
        job.entries = BTreeMap::from([(0, 1), (1, 1)]);
        if entered {
            job.entries.insert(2, 1);
        }
        job.status = status;
        let now = Now {
            table: &t,
            job: &job,
            place,
            started,
            merged,
            left_now,
            fixed: None,
            no_copy: None,
        };
        assert_eq!(where_to(&now, q_step, 5), want, "{what}");
    }
    assert_eq!(statuses.len(), 8, "八種狀態要各走一次：{statuses:?}");
    assert_eq!(whys.len(), 7, "七種停下原因要各走一次：{whys:?}");
}

// ── 交題目當下照建議答（`picks::go_on`、`apply.rs` 的 `write_asked`）────────────────────────────

/// 寫程式（在這裡問）→ 核准（退回寫程式）→ 收尾。
const AUTO: &str = r#"format = 5
name = "auto"
title = "當場答走一遍"

[[step]]
id = "code"
kind = "ai"
prompt = "p/a.md"

[[step]]
id = "ok"
kind = "gate"
title = "核准"
reject_to = "code"

[[step]]
id = "wrap"
kind = "ai"
prompt = "p/a.md"
"#;

fn opt(key: &str, text: &str, goes: Option<Goes>) -> SaidOption {
    SaidOption {
        key: key.to_string(),
        text: text.to_string(),
        outcome: format!("做 {text}"),
        recommended: key == "a",
        goes,
    }
}

/// 退得掉、不用你動手、建議 a：沒別的理由擋就當場照 a 答。
fn undoable(text: &str) -> SaidQuestion {
    SaidQuestion {
        text: text.to_string(),
        context: None,
        options: vec![opt("a", "選 a", None), opt("b", "選 b", None)],
        default: "a".to_string(),
        due_hours: 24,
        undoable: true,
        needs_you: Some(false),
        why: None,
        redo: None,
    }
}

/// 要你動手的同一題：一直等你。
fn needs_you(text: &str) -> SaidQuestion {
    SaidQuestion {
        needs_you: Some(true),
        ..undoable(text)
    }
}

fn status_of(w: &World, id: JobId) -> Status {
    store_common::readable(w.reader.job(id).unwrap().unwrap())
        .row
        .job
        .status
}

/// 在跑的那次執行交題目，回這次寫的題目編號。
fn ask_now(w: &World, id: JobId, questions: Vec<SaidQuestion>) -> Vec<i64> {
    let count = u32::try_from(questions.len()).unwrap();
    let run = w.run(id);
    w.h.apply(Act {
        said: Some(Said::Gave(Gave {
            questions,
            ..Gave::default()
        })),
        ..Act::new(id, Event::Asked { run, count }, Actor::Program)
    })
    .unwrap();
    let sql = "SELECT id FROM questions WHERE job_id = ?1 AND run = ?2 ORDER BY id";
    let mut q = w.sql.prepare(sql).unwrap();
    q.query_map((id, i64::try_from(run).unwrap()), |r| r.get(0))
        .unwrap()
        .map(Result::unwrap)
        .collect()
}

fn pick(w: &World, id: JobId, question: i64, key: &str) {
    let text: String = (w.sql)
        .query_row(
            "SELECT question FROM questions WHERE id = ?1",
            [question],
            |r| r.get(0),
        )
        .unwrap();
    w.h.question(QuestionWrite::Answer(Answer {
        job: id,
        question,
        key: key.to_string(),
        how: AnswerHow::Chosen(By::Web),
        text: Some(text),
    }))
    .unwrap();
}

/// 一題在資料檔的樣子：答案、answered_as、answered_by、undoable、auto_at 有沒有值、kept_from。
type AutoRow = (
    Option<String>,
    Option<String>,
    Option<String>,
    bool,
    bool,
    Option<i64>,
);

fn auto_row(w: &World, q: i64) -> AutoRow {
    let sql = "SELECT answer, answered_as, answered_by, undoable, auto_at IS NOT NULL, kept_from FROM questions WHERE id = ?1";
    (w.sql)
        .query_row(sql, [q], |r| {
            Ok((
                r.get(0)?,
                r.get(1)?,
                r.get(2)?,
                r.get(3)?,
                r.get(4)?,
                r.get(5)?,
            ))
        })
        .unwrap()
}

fn s(v: &str) -> Option<String> {
    Some(v.to_string())
}

fn auto_answered(key: &str) -> AutoRow {
    (s(key), s("default"), s("program"), true, true, None)
}

fn kept_as(key: &str, from: i64) -> AutoRow {
    (s(key), s("chosen"), s("program"), true, true, Some(from))
}

/// 停下等你的：`held_why` 沒原因的（`go_on` 判的）也存 `undoable = 0`、沒答。
fn waiting(w: &World, q: i64) -> bool {
    auto_row(w, q) == (None, None, None, false, false, None)
}

fn hows(w: &World, id: JobId) -> Vec<String> {
    (w.reader.history(id).unwrap().into_iter())
        .filter_map(|h| match h.note {
            Note::QuestionAnswered { how, .. } => Some(how),
            _ => None,
        })
        .collect()
}

/// 單題改得回來、不用你動手：交出來的同一筆就答掉，同一格換下一次執行，沒有題在等你。
#[test]
fn a_plain_question_is_answered_when_asked() {
    let mut w = World::empty("auto_plain");
    let id = w.open("當場答", "搜尋結果標出暢銷榜的書", AUTO, true);
    let run = w.run(id);
    let q = ask_now(&w, id, vec![undoable("「暢銷」照哪一個榜算？")])[0];
    assert_eq!(auto_row(&w, q), auto_answered("a"));
    assert!(matches!(status_of(&w, id), Status::Running { step: 0, run: r } if r > run));
    let open: i64 = (w.sql)
        .query_row(
            "SELECT count(*) FROM questions WHERE job_id = ?1 AND answer IS NULL",
            [id],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(open, 0);
    assert_eq!(hows(&w, id), ["auto"]);
}

/// 一題當場答、一題等你：先答的不叫 AI；另一題答完才叫，兩題的答案一起帶。
/// 拿掉 `write_asked`「先全寫完再答」（邊寫邊答）這支會紅：第一題就把 AI 叫起來。
#[test]
fn one_answered_one_waiting_reach_the_ai_together() {
    let mut w = World::empty("auto_mixed");
    let id = w.open("一答一等", "搜尋結果標出暢銷榜的書", AUTO, true);
    let run = w.run(id);
    let qs = ask_now(
        &w,
        id,
        vec![undoable("照哪個榜"), needs_you("後台帳號給哪個")],
    );
    assert_eq!(auto_row(&w, qs[0]), auto_answered("a"));
    assert_eq!(auto_row(&w, qs[1]).0, None);
    assert!(matches!(status_of(&w, id), Status::Running { run: r, .. } if r == run));
    pick(&w, id, qs[1], "b");
    assert!(matches!(status_of(&w, id), Status::Running { run: r, .. } if r > run));
    let answered: Vec<String> = (w.reader.answered_in(id, 0, 1).unwrap().into_iter())
        .map(|a| a.how)
        .collect();
    assert_eq!(answered, ["auto", "chosen"]);
}

/// 同一格同一次進格最多當場答 3 次交題目：第 3 次一次交兩題都答、第 4 次起都等；退回重進這一格重新數。
#[test]
fn at_most_three_rounds_per_entry() {
    let mut w = World::empty("auto_rounds");
    let id = w.open("問太多次", "搜尋結果標出暢銷榜的書", AUTO, true);
    for text in ["一", "二"] {
        let q = ask_now(&w, id, vec![undoable(text)])[0];
        assert_eq!(auto_row(&w, q), auto_answered("a"), "{text}");
    }
    let third = ask_now(&w, id, vec![undoable("三"), undoable("四")]);
    for q in &third {
        assert_eq!(auto_row(&w, *q), auto_answered("a"));
    }
    let fourth = ask_now(&w, id, vec![undoable("五")])[0];
    assert!(waiting(&w, fourth));
    pick(&w, id, fourth, "a");
    let fifth = ask_now(&w, id, vec![undoable("六")])[0];
    assert!(waiting(&w, fifth), "同一次進格還是停");
    pick(&w, id, fifth, "a");
    // 交過 → 核准那關退回 → 第 2 次進寫程式那格：重新數。
    w.pass(
        id,
        foreman_core::criteria::Report::default(),
        serde_json::json!({}),
    );
    let run = w.run(id);
    let seen = store_common::readable(w.reader.job(id).unwrap().unwrap())
        .row
        .version;
    w.event(
        id,
        Event::Reject {
            run,
            note: "再改".to_string(),
        },
        Actor::Web { seen },
    );
    if matches!(status_of(&w, id), Status::Ready { .. }) {
        w.event(id, Event::Next, Actor::Program);
    }
    let again = ask_now(&w, id, vec![undoable("七")])[0];
    assert_eq!(auto_row(&w, again), auto_answered("a"));
}

/// 輪數只數同一格：寫程式那格第 1 次進格當場答滿 3 次，走到收尾那格（也是第 1 次進格）問的照樣當場答
/// （拿掉 `go_on` 數輪數那句的 `r.step = ?2` 會紅：別格的會算進來）。
#[test]
fn rounds_in_another_step_do_not_count() {
    let mut w = World::empty("auto_rounds_step");
    let id = w.open("別格不算", "搜尋結果標出暢銷榜的書", AUTO, true);
    for text in ["一", "二", "三"] {
        let q = ask_now(&w, id, vec![undoable(text)])[0];
        assert_eq!(auto_row(&w, q), auto_answered("a"), "{text}");
    }
    w.pass(
        id,
        foreman_core::criteria::Report::default(),
        serde_json::json!({}),
    );
    let run = w.run(id);
    let seen = store_common::readable(w.reader.job(id).unwrap().unwrap())
        .row
        .version;
    w.event(id, Event::Approve { run }, Actor::Web { seen });
    if matches!(status_of(&w, id), Status::Ready { .. }) {
        w.event(id, Event::Next, Actor::Program);
    }
    assert!(
        matches!(status_of(&w, id), Status::Running { step: 2, .. }),
        "{:?}",
        status_of(&w, id)
    );
    let q = ask_now(&w, id, vec![undoable("收尾的題")])[0];
    assert_eq!(auto_row(&w, q), auto_answered("a"));
}

/// 你選過的同一題再問：照你上次選的字答（key 不同照字），記成沿用；一直重問也受 3 次上限管；
/// 上次是沿用的那列也算你的選擇。拿掉 `go_on` 先判輪數（排到沿用後面）第 4 次那題會紅。
#[test]
fn a_question_you_answered_keeps_your_answer() {
    let mut w = World::empty("auto_kept");
    let id = w.open("沿用", "搜尋結果標出暢銷榜的書", AUTO, true);
    let text = "「暢銷」照哪一個榜算？";
    let first = ask_now(&w, id, vec![needs_you(text)])[0];
    pick(&w, id, first, "b");
    // 選項的 key 換了、字一樣：照字。
    let renamed = SaidQuestion {
        options: vec![opt("x", "選 a", None), opt("y", "選 b", None)],
        default: "x".to_string(),
        ..undoable(text)
    };
    let mut from = first;
    let mut kept = Vec::new();
    for _ in 0..3 {
        let q = ask_now(&w, id, vec![renamed.clone()])[0];
        assert_eq!(auto_row(&w, q), kept_as("y", from));
        from = q;
        kept.push(q);
    }
    // 派工單：同一題只列最新一筆、寫成沿用（第 4 次還沒問之前看：最新那筆停著等你時，這題等你答完才算數）。
    let picks = w.reader.picks_for_order(id, 2, 1).unwrap();
    assert_eq!(picks.len(), 1, "{picks:?}");
    assert!(picks[0].kept && picks[0].picked == "選 b", "{picks:?}");
    let fourth = ask_now(&w, id, vec![renamed])[0];
    assert!(waiting(&w, fourth), "一直重問同一題第 4 次也停");
    assert_eq!(hows(&w, id), ["chosen", "kept", "kept", "kept"]);
    // 沿用不是你又說了一次：接手看的「你說過的話」只有你親手選的那句。
    let said = w
        .reader
        .all_said(&store_common::readable(w.reader.job(id).unwrap().unwrap()).row)
        .unwrap();
    let lines = said.iter().filter(|s| s.text.contains("暢銷")).count();
    assert_eq!(lines, 1, "{said:?}");
}

/// 你上次選的對不上時等你：這次的選項裡找不到同樣的字、上次選的帶去向、這次同字的帶去向；要你動手的題問過也等。
#[test]
fn a_question_you_answered_waits_when_it_does_not_match() {
    let mut w = World::empty("auto_kept_not");
    let pause = || Some(Goes::Pause);
    let cases: [(&'static str, SaidQuestion, bool); 4] = [
        (
            "找不到同樣的字",
            SaidQuestion {
                options: vec![opt("a", "選 c", None), opt("b", "選 d", None)],
                ..undoable("題")
            },
            false,
        ),
        ("上次選的帶去向", undoable("題"), true),
        (
            "這次同字的帶去向",
            SaidQuestion {
                options: vec![opt("a", "選 a", None), opt("b", "選 b", pause())],
                ..undoable("題")
            },
            false,
        ),
        ("要你動手", needs_you("題"), false),
    ];
    for (what, again, old_goes) in cases {
        let id = w.open(what, what, AUTO, true);
        let first = ask_now(&w, id, vec![needs_you("題")])[0];
        pick(&w, id, first, "b");
        if old_goes {
            let options =
                serde_json::to_string(&[opt("a", "選 a", None), opt("b", "選 b", pause())])
                    .unwrap();
            w.exec(
                "UPDATE questions SET options = ?1 WHERE id = ?2",
                (options, first),
            );
        }
        let run = w.run(id);
        let q = ask_now(&w, id, vec![again])[0];
        assert_eq!(auto_row(&w, q).0, None, "{what}");
        assert!(!auto_row(&w, q).3, "{what}：存成一直等");
        assert!(
            matches!(status_of(&w, id), Status::Running { run: r, .. } if r == run),
            "{what}：不替你暫停"
        );
    }
}

/// 程式答的不選帶去向的選項：`answer` 不收、什麼都沒寫，`write_asked` 把那題改成等你、交題目照收；
/// 從一般入口送「當場答」的兩種也不收。拿掉 `record_answer` 的去向那道、或 `answer` 開頭擋程式答的那道，這支會紅（工作會被暫停）。
#[test]
fn program_answers_never_move_the_job() {
    let mut w = World::empty("auto_goes");
    let id = w.open("去向", "搜尋結果標出暢銷榜的書", AUTO, true);
    let run = w.run(id);
    // 正常會被 `SaidQuestion::trouble` 擋下的寫法：直接塞進來試最後一道。
    let bad = SaidQuestion {
        options: vec![opt("a", "選 a", Some(Goes::Pause)), opt("b", "選 b", None)],
        ..undoable("先停著嗎")
    };
    let q = ask_now(&w, id, vec![bad])[0];
    assert!(waiting(&w, q));
    assert!(matches!(status_of(&w, id), Status::Running { run: r, .. } if r == run));
    for how in [AnswerHow::Auto, AnswerHow::Kept { from: q }] {
        let got = w.h.question(QuestionWrite::Answer(Answer {
            job: id,
            question: q,
            key: "b".to_string(),
            how,
            text: None,
        }));
        assert!(
            matches!(got, Err(StoreError::Refused(Refusal::NotNow))),
            "{how:?}：{got:?}"
        );
    }
    assert!(waiting(&w, q));
}

/// AI 又問同一題、這次停著等你（還沒答）：較新的那列還沒答，不蓋掉舊的，派工單照舊列舊的那個答案
/// （拿掉 `picks::NEWER_ANSWERED` 的 `n.answer IS NOT NULL` 會紅：那列要是永遠不答，舊答案就從派工單消失、也改不了）。
#[test]
fn an_unanswered_newer_copy_does_not_hide_the_old_answer() {
    let mut w = World::empty("auto_newer_open");
    let id = w.open("新的一列還沒答", "搜尋結果標出暢銷榜的書", AUTO, true);
    let old = ask_now(&w, id, vec![undoable("照哪個榜")])[0];
    let new = ask_now(&w, id, vec![needs_you("照哪個榜")])[0];
    assert_eq!(auto_row(&w, old), auto_answered("a"));
    assert!(waiting(&w, new));
    let picks = w.reader.picks_for_order(id, 2, 1).unwrap();
    assert_eq!(picks.len(), 1, "{picks:?}");
    assert_eq!(picks[0].picked, "選 a");
}

/// AI 又問一次、都照建議答的同一題：改選只收最新那筆，派工單也只列它。
#[test]
fn only_the_latest_copy_of_a_question_can_be_repicked() {
    let mut w = World::empty("auto_latest");
    let id = w.open("同一題兩筆", "搜尋結果標出暢銷榜的書", AUTO, true);
    let old = ask_now(&w, id, vec![undoable("照哪個榜")])[0];
    let new = ask_now(&w, id, vec![undoable("照哪個榜")])[0];
    assert_eq!(
        auto_row(&w, new),
        auto_answered("a"),
        "照建議答過的不算你選的，不沿用"
    );
    let repick = |q: i64| {
        w.h.question(QuestionWrite::Repick {
            job: id,
            question: q,
            key: "b".to_string(),
            now_key: "a".to_string(),
        })
    };
    assert!(matches!(
        repick(old),
        Err(StoreError::Refused(Refusal::NotNow))
    ));
    assert_eq!(auto_row(&w, old), auto_answered("a"), "較舊那筆沒動");
    repick(new).unwrap();
    let picks = w.reader.picks_for_order(id, 2, 1).unwrap();
    assert_eq!(picks.len(), 1, "{picks:?}");
    assert_eq!(picks[0].picked, "選 b");
    assert_eq!(picks[0].was.as_deref(), Some("選 a"));
}

/// 另開過、照這件另開會被擋（`picks::where_to` 的 `fixed`、`no_copy`）：只在已經合併、收尾、做完時才看。
#[test]
fn where_to_fixed_and_no_copy() {
    use foreman::store::picks::{Can, DROPPED, Ended, Fixed, MERGING, Now, where_to};
    use foreman_core::decide::{Status as S, new_job};
    use foreman_core::place::Place;
    let t = table(
        None,
        vec![
            ai("plan", &[]),
            ai("code", &[]),
            program("merge", MERGE),
            ai("after", &[]),
        ],
    );
    let going = Fixed {
        job: 752,
        code: Some("C752".to_string()),
        now_key: "week".to_string(),
        now: "全通路週榜".to_string(),
        done: false,
    };
    let finished = Fixed {
        done: true,
        ..going.clone()
    };
    let no = "統籌工作變更選項不會另建工作，如需繼續請另建工作";
    // 說明、狀態、去處、PR 已合併、另開過的那件、另開會被擋、該得到的。
    type Row<'a> = (
        &'a str,
        S,
        Place,
        bool,
        Option<&'a Fixed>,
        Option<&'static str>,
        Can,
    );
    let rows: Vec<Row> = vec![
        (
            "已合併、另開那件還在做",
            S::Done,
            Place::Done,
            true,
            Some(&going),
            None,
            Can::Fixed(going.clone()),
        ),
        (
            "已合併、另開那件做完",
            S::Done,
            Place::Done,
            true,
            Some(&finished),
            None,
            Can::Elsewhere(Ended::Merged),
        ),
        (
            "已合併、統籌工作",
            S::Done,
            Place::Done,
            true,
            None,
            Some(no),
            Can::Not(no),
        ),
        (
            "放棄沒合併、查得到另開",
            S::Cancelled,
            Place::Dropped,
            false,
            Some(&going),
            None,
            Can::Not(DROPPED),
        ),
        (
            "正在合併、查得到另開",
            S::Running { step: 2, run: 6 },
            Place::ThisWeek,
            true,
            Some(&going),
            Some(no),
            Can::Not(MERGING),
        ),
        (
            "還在做、會被擋",
            S::Running { step: 1, run: 6 },
            Place::ThisWeek,
            false,
            None,
            Some(no),
            Can::Redo(1),
        ),
    ];
    for (what, status, place, merged, fixed, no_copy, want) in rows {
        let mut job = new_job(&t, BTreeMap::new()).unwrap();
        job.entries = BTreeMap::from([(0, 1), (1, 1), (2, 1)]);
        job.status = status;
        let now = Now {
            table: &t,
            job: &job,
            place,
            started: true,
            merged,
            left_now: 0,
            fixed,
            no_copy,
        };
        assert_eq!(where_to(&now, 1, 5), want, "{what}");
    }
}
