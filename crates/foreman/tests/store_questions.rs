//! AI 做到一半問你的題：資料檔那層怎麼寫題、答題、再討論、到期。
//!
//! 邊界：真的資料檔與寫入的執行緒；時間是測試自己撥的時鐘（不真的等期限、不真的等 10 秒）。
//! 題目由「問了題」那件事（程式送、帶 AI 交的題目）寫進去；答題、再討論、到期走 `QuestionWrite`，
//! 等 10 秒的〔選項〕走 `HeldWrite`，跟網頁、巡查叫的是同一支。題目交進去後改成升級前存的樣子（`questions_as_before`），
//! 守住「升級前就存著、還沒答的舊題照舊規則走完」；不用動手的題交出來當場答掉那條路在 `store_picks.rs`。
//! 1. 問了題：題目各一列（期限夾在 12 小時到 7 天）、「在問什麼」那句、那次執行收成 asked、工作照樣在跑。
//! 2. 答一題不叫 AI；兩題都答完，同一筆換編號叫 AI；每答一題版本號加一、歷史記一筆是誰選了什麼。
//! 3. 入口：從一般入口送「答完」、人送「問了題」、asked 之後同編號再交結果，都拒絕，什麼都沒動。
//! 4. 答題的驗：選項外的 key、題目原文換了、答過的再答、別件的題，都拒絕。
//! 5. 到期：退得掉的照預設答剛好一次；退不掉的一直等；按了〔再討論〕的不答，關掉再討論後照答。
//! 6. 晚點提醒：退不掉的題到期時，期限前按的晚點提醒清掉一次；期限後再按的不清。
//! 7. 等 10 秒的〔選項〕還開著時到期不照預設；〔復原〕之後 1 分鐘內也不照預設，1 分鐘後照預設；
//!    〔復原〕指名哪一筆時，已經被再按一次換掉的舊那筆不收、也不動換上來的新那筆。
//! 8. 移出本週、放棄之後到期不答；回本週按開始，舊題不再算這次的、答不了。
//! 9. 等 10 秒的〔選項〕到時送出：答一次；題目原文換了就不送、標 refused、頁頂提醒；
//!    答案寫了、叫 AI 那步才失敗時整段退回，答案不留。
//! 10. 回本週後新的那次執行再問：只等這次的題，上一次沒答的不算；件數對不上的「問了題」不收；
//!     已收尾的執行只在工作還在跑同一編號時擋，等子工作時照 `decide` 收。
//! 11. 答案寫成「風險是低」也改不了工作的資料。
#![allow(clippy::unwrap_used, clippy::expect_used)]

mod store_common;

use foreman::engine::Report;
use foreman::store::read::Reader;
use foreman::store::said::{Gave, Said, SaidOption, SaidQuestion};
use foreman::store::writer::{Handle, Writer};
use foreman::store::{
    Act, Actor, Answer, AnswerHow, By, HeldWrite, JobId, MarkAct, Millis, Move, NewJob,
    QuestionDone, QuestionWrite, Read, Shelf, StoreError,
};
use foreman::web::press::held;
use foreman_core::decide::{Effect, Event, Note, Refusal, Status, Why};
use foreman_core::table::Value;
use rusqlite::Connection;
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicI64, Ordering};
use store_common::{
    NOW, drop_job, move_to, passed, questions_as_before, send, snapshot_of, started_walk_job,
    temp_dir, to_children,
};

const HOUR: Millis = 3_600_000;

struct T {
    db: PathBuf,
    _w: Writer,
    h: Handle,
    at: Arc<AtomicI64>,
}

impl T {
    fn set(&self, now: Millis) {
        self.at.store(now, Ordering::SeqCst);
    }
}

fn open(name: &str) -> T {
    let db = temp_dir(name).join("foreman.db");
    let at = Arc::new(AtomicI64::new(NOW));
    let read = at.clone();
    let w = Writer::open(&db, Box::new(move || read.load(Ordering::SeqCst))).unwrap();
    let h = w.handle();
    T { db, _w: w, h, at }
}

fn option(key: &str, text: &str) -> SaidOption {
    SaidOption {
        key: key.to_string(),
        text: text.to_string(),
        outcome: format!("選了做 {text}"),
        recommended: key == "csv",
        goes: None,
    }
}

fn ask(text: &str, due_hours: u32, undoable: bool) -> SaidQuestion {
    SaidQuestion {
        text: text.to_string(),
        context: Some("你只說「表格檔」".to_string()),
        options: vec![option("csv", "CSV"), option("xlsx", "Excel")],
        default: "csv".to_string(),
        due_hours,
        undoable,
        // 這個檔測的是升級前存下、還沒答的舊題那條路（退得掉的到期照預設）：交題目時先標要動手讓它停著，
        // 交完再把那幾列改回舊樣子。不用動手的題現在交出來就當場答掉，那條路在 store_picks.rs。
        needs_you: Some(true),
        why: None,
        redo: None,
    }
}

const FIRST: &str = "待辦清單要匯出成哪種格式？";
const SECOND: &str = "已完成的項目要不要一起匯出？";

/// 開一件在跑的工作，讓它第 1 次執行問 `questions`；回工作編號。
fn asked(t: &T, questions: Vec<SaidQuestion>) -> JobId {
    let job = t.h.open_job(started_walk_job("匯出待辦", true)).unwrap();
    ask_in(t, job, questions);
    job
}

/// 讓 `job` 第 1 次執行問 `questions`，存成升級前的舊樣子（`questions_as_before`）。
fn ask_in(t: &T, job: JobId, questions: Vec<SaidQuestion>) {
    let count = u32::try_from(questions.len()).unwrap();
    let said = Said::Gave(Gave {
        lines: vec![
            ("asks".to_string(), serde_json::json!("匯出前要問兩件事")),
            ("did".to_string(), serde_json::json!("讀了需求")),
        ],
        questions,
        ..Gave::default()
    });
    t.h.apply(Act {
        said: Some(said),
        ..Act::new(job, Event::Asked { run: 1, count }, Actor::Program)
    })
    .unwrap();
    questions_as_before(&t.db, job, 1);
}

/// AI 把題目與答案都寫成「風險是低」：答案只存成文字，工作的資料一項都不變。
#[test]
fn an_answer_cannot_change_the_risk() {
    let t = open("questions-risk");
    let table = "format = 3\nname = \"t\"\ntitle = \"t\"\n[facts.risk]\ntype = \"string\"\ngiven = true\n\
                 [[step]]\nid = \"a\"\nkind = \"ai\"\nprompt = \"p/a.md\"\n";
    let high = BTreeMap::from([("risk".to_string(), Value::Str("high".to_string()))]);
    let new = NewJob {
        snapshot: snapshot_of(table, "做一件事"),
        given: high.clone(),
        ..started_walk_job("匯出待辦", true)
    };
    let job = t.h.open_job(new).unwrap();
    let low = SaidQuestion {
        options: vec![option("risk=low", "risk=low"), option("low", "low")],
        default: "risk=low".to_string(),
        ..ask("risk=low", 24, true)
    };
    ask_in(&t, job, vec![low]);
    choose(&t, job, 1, "risk=low", "risk=low").unwrap();
    assert_eq!(answers(&t.db)[0].1.as_deref(), Some("risk=low"));
    let Read::Ok(r) = Reader::open(&t.db).unwrap().job(job).unwrap().unwrap() else {
        panic!("讀不出來");
    };
    assert_eq!(r.row.job.facts, high);
}

fn two(t: &T) -> JobId {
    asked(t, vec![ask(FIRST, 24, true), ask(SECOND, 24, true)])
}

fn status(db: &Path, job: JobId) -> Status {
    match Reader::open(db).unwrap().job(job).unwrap().unwrap() {
        Read::Ok(r) => r.row.job.status,
        Read::Unreadable(u) => panic!("讀不出來：{}", u.error),
    }
}

fn version(db: &Path, job: JobId) -> i64 {
    match Reader::open(db).unwrap().job(job).unwrap().unwrap() {
        Read::Ok(r) => r.row.version,
        Read::Unreadable(u) => u.version,
    }
}

fn notes(db: &Path, job: JobId) -> Vec<Note> {
    let h = Reader::open(db).unwrap().history(job).unwrap();
    h.into_iter().map(|r| r.note).collect()
}

/// 每題的（題號, 答案, 怎麼答的, 誰）。
type AnswerRow = (i64, Option<String>, Option<String>, Option<String>);

fn answers(db: &Path) -> Vec<AnswerRow> {
    let c = Connection::open(db).unwrap();
    let mut s = c
        .prepare("SELECT id, answer, answered_as, answered_by FROM questions ORDER BY id")
        .unwrap();
    s.query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)))
        .unwrap()
        .map(Result::unwrap)
        .collect()
}

fn run_effects(db: &Path, job: JobId) -> usize {
    let c = Connection::open(db).unwrap();
    c.query_row(
        "SELECT count(*) FROM effects WHERE job_id = ?1 AND json_extract(effect, '$.kind') = 'run'",
        [job],
        |r| r.get::<_, i64>(0),
    )
    .unwrap() as usize
}

fn choose(
    t: &T,
    job: JobId,
    question: i64,
    key: &str,
    text: &str,
) -> Result<QuestionDone, StoreError> {
    t.h.question(QuestionWrite::Answer(Answer {
        job,
        question,
        key: key.to_string(),
        how: AnswerHow::Chosen(By::Web),
        text: Some(text.to_string()),
    }))
}

fn due(t: &T, job: JobId, question: i64) -> QuestionDone {
    let now = t.at.load(Ordering::SeqCst);
    t.h.question(QuestionWrite::Due { job, question, now })
        .unwrap()
}

fn listed_due(t: &T, now: Millis) -> Vec<(JobId, i64)> {
    Reader::open(&t.db).unwrap().questions_due(now).unwrap()
}

fn default_notes(db: &Path, job: JobId) -> usize {
    notes(db, job)
        .iter()
        .filter(|n| matches!(n, Note::QuestionAnswered { how, .. } if how == "default"))
        .count()
}

#[test]
fn asking_writes_each_question_and_keeps_the_job_running() {
    let t = open("q-asked");
    let job = asked(&t, vec![ask(FIRST, 1, true), ask(SECOND, 100_000, false)]);
    assert_eq!(status(&t.db, job), Status::Running { step: 0, run: 1 });
    let c = Connection::open(&t.db).unwrap();
    let rows: Vec<(String, Millis, bool, Option<String>)> = c
        .prepare("SELECT question, due_at, undoable, context FROM questions WHERE job_id = ?1 ORDER BY id")
        .unwrap()
        .query_map([job], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)))
        .unwrap()
        .map(Result::unwrap)
        .collect();
    assert_eq!(
        rows,
        vec![
            // AI 寫 1 小時：記成 12 小時後。
            (
                FIRST.to_string(),
                NOW + 12 * HOUR,
                true,
                Some("你只說「表格檔」".to_string())
            ),
            // 寫超大：記成 7 天後。
            (
                SECOND.to_string(),
                NOW + 168 * HOUR,
                false,
                Some("你只說「表格檔」".to_string())
            ),
        ]
    );
    let result: String = c
        .query_row(
            "SELECT result FROM runs WHERE job_id = ?1 AND run = 1",
            [job],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(result, "asked", "交題目那一刻那次執行就收尾");
    let lines: Vec<String> = c
        .prepare("SELECT name FROM lines WHERE job_id = ?1 ORDER BY name")
        .unwrap()
        .query_map([job], |r| r.get(0))
        .unwrap()
        .map(Result::unwrap)
        .collect();
    assert_eq!(lines, ["asks", "did"], "只寫在問什麼、做了什麼兩句");
    assert!(notes(&t.db, job).contains(&Note::Asked {
        step: 0,
        run: 1,
        count: 2
    }));
}

#[test]
fn ai_is_called_again_only_after_every_question_is_answered() {
    let t = open("q-all");
    let job = two(&t);
    let before = version(&t.db, job);
    let runs = run_effects(&t.db, job);
    let done = choose(&t, job, 1, "xlsx", FIRST).unwrap();
    assert!(matches!(done, QuestionDone::Answered(_)));
    assert_eq!(version(&t.db, job), before + 1, "每答一題版本號加一");
    assert_eq!(
        status(&t.db, job),
        Status::Running { step: 0, run: 1 },
        "答一題不叫 AI"
    );
    assert_eq!(run_effects(&t.db, job), runs, "答一題不發 Run");
    choose(&t, job, 2, "csv", SECOND).unwrap();
    assert_eq!(version(&t.db, job), before + 2);
    assert_eq!(status(&t.db, job), Status::Running { step: 0, run: 2 });
    assert_eq!(run_effects(&t.db, job), runs + 1, "全答完剛好發一個 Run");
    let tail: Vec<Note> = notes(&t.db, job).into_iter().rev().take(3).rev().collect();
    assert_eq!(
        tail,
        vec![
            Note::QuestionAnswered {
                question: 2,
                text: SECOND.to_string(),
                key: "csv".to_string(),
                picked: "CSV".to_string(),
                how: "chosen".to_string(),
                was: None,
            },
            Note::Answered { step: 0, run: 1 },
            Note::Entered {
                step: 0,
                run: 2,
                entry: 1
            },
        ]
    );
    assert_eq!(
        answers(&t.db),
        vec![
            (
                1,
                Some("xlsx".into()),
                Some("chosen".into()),
                Some("web".into())
            ),
            (
                2,
                Some("csv".into()),
                Some("chosen".into()),
                Some("web".into())
            ),
        ]
    );
    // 答過的再答一次：拒絕。
    let again = choose(&t, job, 2, "xlsx", SECOND).unwrap_err();
    assert_eq!(again, StoreError::Refused(Refusal::NotNow));
    // 答完接著做的那次執行，結果照樣收得下來。
    send(&t.h, job, passed(2, Some(Vec::new())), Actor::Program).unwrap();
}

#[test]
fn only_the_answer_write_may_send_answered_and_only_program_may_send_asked() {
    let t = open("q-doors");
    let job = two(&t);
    let runs = run_effects(&t.db, job);
    for actor in [
        Actor::Program,
        Actor::Web { seen: 2 },
        Actor::Cli { seen: 2 },
    ] {
        let got = send(&t.h, job, Event::Answered { run: 1 }, actor).unwrap_err();
        assert_eq!(
            got,
            StoreError::Refused(Refusal::NotNow),
            "{actor:?} 送答完"
        );
    }
    assert_eq!(status(&t.db, job), Status::Running { step: 0, run: 1 });
    assert_eq!(run_effects(&t.db, job), runs, "沒答題就叫起了 AI");
    assert_eq!(answers(&t.db).iter().filter(|a| a.1.is_some()).count(), 0);
    // 人送問了題：拒絕。
    let other = t.h.open_job(started_walk_job("另一件", true)).unwrap();
    let got = send(
        &t.h,
        other,
        Event::Asked { run: 1, count: 1 },
        Actor::Web { seen: 1 },
    );
    assert_eq!(got.unwrap_err(), StoreError::Refused(Refusal::NotNow));
    // 程式送、卻沒帶題目：拒絕（不然那一格停著等，卻沒有題可答）。
    let got = send(
        &t.h,
        other,
        Event::Asked { run: 1, count: 1 },
        Actor::Program,
    );
    assert_eq!(got.unwrap_err(), StoreError::Refused(Refusal::NotNow));
    // 件數跟帶的題目數對不上（說兩題、只帶一題）：拒絕，一題都不寫。
    let questions_before = answers(&t.db).len();
    let got = t.h.apply(Act {
        said: Some(Said::Gave(Gave {
            questions: vec![ask(FIRST, 24, true)],
            ..Gave::default()
        })),
        ..Act::new(other, Event::Asked { run: 1, count: 2 }, Actor::Program)
    });
    assert_eq!(got.unwrap_err(), StoreError::Refused(Refusal::NotNow));
    assert_eq!(answers(&t.db).len(), questions_before, "件數不對還寫了題");
    assert_eq!(status(&t.db, other), Status::Running { step: 0, run: 1 });
    // asked 之後同一個編號再交結果：拒絕，狀態不變。
    let got = send(&t.h, job, passed(1, Some(Vec::new())), Actor::Program).unwrap_err();
    assert_eq!(got, StoreError::Refused(Refusal::NotNow));
    let got = send(&t.h, job, Event::Lost { run: 1 }, Actor::Program).unwrap_err();
    assert_eq!(got, StoreError::Refused(Refusal::NotNow));
    assert_eq!(status(&t.db, job), Status::Running { step: 0, run: 1 });
}

/// 已收尾的執行只在「工作還在跑同一個編號」時擋；等子工作時指到同一編號的「沒做完」照 `decide` 收。
/// 正常走不會有「等子工作、那一列卻已收尾」，這裡手改資料檔造出來（檔頭說的升級前舊工作、手改過的資料檔）。
#[test]
fn an_ended_run_is_only_refused_while_the_job_still_runs_it() {
    let t = open("q-ended-kids");
    let (job, run, _) = to_children(&t.h, &t.db, "大工作");
    let c = Connection::open(&t.db).unwrap();
    c.execute(
        "UPDATE runs SET ended_at = 1 WHERE job_id = ?1 AND run = ?2",
        rusqlite::params![job, i64::try_from(run).unwrap()],
    )
    .unwrap();
    let broken = Event::Broken {
        run,
        reason: "子工作開不成".to_string(),
    };
    send(&t.h, job, broken, Actor::Program).unwrap();
    assert!(
        matches!(
            status(&t.db, job),
            Status::WaitingYou {
                why: Why::Broken { .. },
                ..
            }
        ),
        "{:?}",
        status(&t.db, job)
    );
}

#[test]
fn an_answer_must_match_the_question() {
    let t = open("q-match");
    let job = two(&t);
    let other = two(&t);
    let no = StoreError::Refused(Refusal::NotNow);
    assert_eq!(choose(&t, job, 1, "pdf", FIRST).unwrap_err(), no, "選項外");
    assert_eq!(
        choose(&t, job, 1, "csv", "改過的題目").unwrap_err(),
        no,
        "按的時候看到的題目跟現在的不一樣"
    );
    assert_eq!(
        choose(&t, other, 1, "csv", FIRST).unwrap_err(),
        no,
        "別件的題"
    );
    assert_eq!(answers(&t.db).iter().filter(|a| a.1.is_some()).count(), 0);
}

#[test]
fn due_answers_undoable_once_and_leaves_the_others() {
    let t = open("q-due");
    let job = asked(&t, vec![ask(FIRST, 24, true), ask(SECOND, 24, false)]);
    // 還沒到期：不列、送了也不答。
    assert!(listed_due(&t, NOW + 23 * HOUR).is_empty());
    t.set(NOW + 23 * HOUR);
    assert_eq!(due(&t, job, 1), QuestionDone::Nothing);
    // 到期：只列退得掉的那題，照預設答。
    let at = NOW + 24 * HOUR;
    assert_eq!(listed_due(&t, at), vec![(job, 1)]);
    t.set(at);
    assert!(matches!(due(&t, job, 1), QuestionDone::Answered(_)));
    assert_eq!(due(&t, job, 1), QuestionDone::Nothing, "再送一次不再答");
    assert_eq!(default_notes(&t.db, job), 1, "照預設剛好一筆");
    assert_eq!(
        answers(&t.db)[0],
        (
            1,
            Some("csv".into()),
            Some("default".into()),
            Some("program".into())
        )
    );
    assert!(notes(&t.db, job).contains(&Note::QuestionAnswered {
        question: 1,
        text: FIRST.to_string(),
        key: "csv".to_string(),
        picked: "CSV".to_string(),
        how: "default".to_string(),
        was: None,
    }));
    // 退不掉的過了期限很久還在等，AI 沒被叫起。
    t.set(NOW + 1_000 * HOUR);
    assert!(listed_due(&t, NOW + 1_000 * HOUR).is_empty());
    assert_eq!(due(&t, job, 2), QuestionDone::Nothing);
    assert_eq!(answers(&t.db)[1].1, None);
    assert_eq!(status(&t.db, job), Status::Running { step: 0, run: 1 });
}

#[test]
fn rediscuss_stops_the_default_until_turned_off() {
    let t = open("q-rediscuss");
    let job = two(&t);
    t.h.question(QuestionWrite::Rediscuss {
        job,
        question: 1,
        on: true,
    })
    .unwrap();
    let before = version(&t.db, job);
    let at = NOW + 48 * HOUR;
    t.set(at);
    assert_eq!(listed_due(&t, at), vec![(job, 2)], "再討論的那題不列");
    assert_eq!(due(&t, job, 1), QuestionDone::Nothing);
    assert_eq!(answers(&t.db)[0].1, None, "按了再討論，過期也沒被答");
    assert_eq!(version(&t.db, job), before, "再討論不動版本號");
    // 同一次問的另一題到期照預設答，但這題還在等，AI 不被叫起。
    due(&t, job, 2);
    assert_eq!(status(&t.db, job), Status::Running { step: 0, run: 1 });
    // 選項照樣能按。
    choose(&t, job, 1, "xlsx", FIRST).unwrap();
    assert_eq!(status(&t.db, job), Status::Running { step: 0, run: 2 });

    // 關掉再討論之後照常到期。
    let job = two(&t);
    for on in [true, false] {
        t.h.question(QuestionWrite::Rediscuss {
            job,
            question: 3,
            on,
        })
        .unwrap();
    }
    t.set(at + 48 * HOUR);
    assert!(matches!(due(&t, job, 3), QuestionDone::Answered(_)));
}

#[test]
fn an_overdue_question_that_cannot_be_undone_brings_the_card_back_once() {
    let t = open("q-snooze");
    let job = asked(&t, vec![ask(FIRST, 12, false)]);
    let snooze = |now: Millis| {
        t.h.mark(MarkAct::Snooze {
            job,
            until: Some(now + 1_000 * HOUR),
            now,
        })
        .unwrap();
    };
    let snoozed = || {
        let c = Connection::open(&t.db).unwrap();
        c.query_row(
            "SELECT count(*) FROM snoozes WHERE job_id = ?1",
            [job],
            |r| r.get::<_, i64>(0),
        )
        .unwrap()
            == 1
    };
    snooze(NOW + HOUR);
    let at = NOW + 13 * HOUR;
    assert_eq!(listed_due(&t, at), vec![(job, 1)]);
    t.set(at);
    assert!(matches!(due(&t, job, 1), QuestionDone::Kept { .. }));
    assert!(!snoozed(), "期限前按的晚點提醒，到期清掉");
    assert_eq!(answers(&t.db)[0].1, None, "退不掉的不照預設答");
    // 到期後再按一次：不再被清。
    snooze(at + HOUR);
    t.set(at + 2 * HOUR);
    assert!(listed_due(&t, at + 2 * HOUR).is_empty());
    assert_eq!(due(&t, job, 1), QuestionDone::Nothing);
    assert!(snoozed(), "到期後才按的晚點提醒不清");
}

fn press(job: JobId, question: i64, key: &str, text: &str) -> String {
    serde_json::json!({
        "format": 4, "button": "B12", "action": "question_answer", "job": job, "version": 2,
        "check": {"question": question, "text": text}, "input": {"key": key},
    })
    .to_string()
}

fn hold(t: &T, job: JobId, question: i64, key: &str, text: &str, at: Millis) {
    t.h.held(HeldWrite::Hold {
        job,
        seen: version(&t.db, job),
        slot: held::question_slot(question),
        press: press(job, question, key, text),
        now: at,
        due_at: at + held::WAIT_MS,
        into: None,
    })
    .unwrap();
}

fn fire(t: &T, now: Millis) -> Report {
    t.set(now);
    let mut report = Report::default();
    let reader = Reader::open(&t.db).unwrap();
    held::fire_due(&reader, &t.h, now, &mut report).unwrap();
    report
}

#[test]
fn a_pending_or_just_undone_choice_holds_off_the_default() {
    let t = open("q-held");
    let job = asked(&t, vec![ask(FIRST, 12, true)]);
    let at = NOW + 12 * HOUR;
    // 期限前一秒按了選項：到期那一刻還在等 10 秒，不照預設。
    hold(&t, job, 1, "xlsx", FIRST, at - 1_000);
    assert!(listed_due(&t, at).is_empty());
    t.set(at);
    assert_eq!(due(&t, job, 1), QuestionDone::Nothing);
    // 按〔復原〕：1 分鐘內不照預設，給你改選。
    t.h.held(HeldWrite::Undo {
        job,
        slot: held::question_slot(1),
        now: at,
        held: None,
    })
    .unwrap();
    t.set(at + 59_000);
    assert!(listed_due(&t, at + 59_000).is_empty());
    assert_eq!(due(&t, job, 1), QuestionDone::Nothing);
    assert_eq!(answers(&t.db)[0].1, None);
    // 1 分鐘後照預設。
    let later = at + 61_000;
    assert_eq!(listed_due(&t, later), vec![(job, 1)]);
    t.set(later);
    assert!(matches!(due(&t, job, 1), QuestionDone::Answered(_)));
    assert_eq!(answers(&t.db)[0].2, Some("default".to_string()));
}

#[test]
fn undo_by_id_only_takes_back_that_one() {
    let t = open("q-undo-id");
    let job = two(&t);
    hold(&t, job, 1, "xlsx", FIRST, NOW);
    // 同一題 10 秒內再按（舊分頁）：第一筆收成 replaced，第二筆在等。
    hold(&t, job, 1, "csv", FIRST, NOW + 1_000);
    let undo = |id| {
        t.h.held(HeldWrite::Undo {
            job,
            slot: held::question_slot(1),
            now: NOW + 2_000,
            held: Some(id),
        })
    };
    assert_eq!(
        undo(1).unwrap_err(),
        StoreError::Refused(Refusal::NotNow),
        "被換掉的那筆收不回"
    );
    let c = Connection::open(&t.db).unwrap();
    let open: Option<String> = c
        .query_row("SELECT ended FROM held WHERE id = 2", [], |r| r.get(0))
        .unwrap();
    assert_eq!(open, None, "換上來的那筆照舊在等");
    assert!(undo(2).is_ok());
    let report = fire(&t, NOW + 1_000 + held::WAIT_MS);
    assert!(report.fired.is_empty(), "收回的不送：{report:?}");
    assert_eq!(answers(&t.db)[0].1, None);
}

#[test]
fn halted_or_dropped_jobs_drop_their_questions() {
    let t = open("q-halt");
    let job = two(&t);
    move_to(&t.h, job, Move::To(Shelf::Later), Actor::Program).unwrap();
    let at = NOW + 48 * HOUR;
    assert!(listed_due(&t, at).is_empty(), "移出本週後沒有要到期的題");
    t.set(at);
    assert_eq!(due(&t, job, 1), QuestionDone::Nothing);
    let no = StoreError::Refused(Refusal::NotNow);
    assert_eq!(choose(&t, job, 1, "csv", FIRST).unwrap_err(), no);
    // 回本週按開始：同一格換新編號、AI 重新做，舊題不再算這次的。
    move_to(&t.h, job, Move::To(Shelf::ThisWeek), Actor::Program).unwrap();
    move_to(&t.h, job, Move::Start, Actor::Program).unwrap();
    assert!(matches!(status(&t.db, job), Status::Running { run: 2, .. }));
    assert_eq!(choose(&t, job, 2, "csv", SECOND).unwrap_err(), no);
    assert!(listed_due(&t, at).is_empty());

    let gone = two(&t);
    drop_job(&t.h, gone, "不做了", Actor::Program).unwrap();
    assert!(listed_due(&t, at).is_empty(), "放棄後沒有要到期的題");
    assert_eq!(due(&t, gone, 3), QuestionDone::Nothing);
    assert_eq!(answers(&t.db).iter().filter(|a| a.1.is_some()).count(), 0);
    // 舊題的編號跟新的對不上，派工單那邊也不會拿到它們。
    let effects = Reader::open(&t.db).unwrap().open_effects().unwrap();
    assert!(
        effects
            .iter()
            .any(|e| e.job == job && matches!(e.effect, Ok(Effect::Run { run: 2, .. })))
    );
}

/// 回本週後新的那次執行又問一題：答完就叫 AI，上一次執行留下沒答的題不算進「還剩幾題」。
#[test]
fn a_new_run_only_waits_for_its_own_questions() {
    let t = open("q-rerun");
    let job = two(&t);
    choose(&t, job, 1, "xlsx", FIRST).unwrap();
    move_to(&t.h, job, Move::To(Shelf::Later), Actor::Program).unwrap();
    move_to(&t.h, job, Move::To(Shelf::ThisWeek), Actor::Program).unwrap();
    move_to(&t.h, job, Move::Start, Actor::Program).unwrap();
    assert_eq!(status(&t.db, job), Status::Running { step: 0, run: 2 });
    const THIRD: &str = "匯出的檔名要不要加日期？";
    t.h.apply(Act {
        said: Some(Said::Gave(Gave {
            questions: vec![ask(THIRD, 24, true)],
            ..Gave::default()
        })),
        ..Act::new(job, Event::Asked { run: 2, count: 1 }, Actor::Program)
    })
    .unwrap();
    questions_as_before(&t.db, job, 2);
    let runs = run_effects(&t.db, job);
    choose(&t, job, 3, "csv", THIRD).unwrap();
    assert_eq!(answers(&t.db)[1].1, None, "上一次執行的第二題照舊沒答");
    assert_eq!(status(&t.db, job), Status::Running { step: 0, run: 3 });
    assert_eq!(run_effects(&t.db, job), runs + 1, "答完這次的題就叫 AI");
}

#[test]
fn a_held_choice_answers_once_and_refuses_a_changed_question() {
    let t = open("q-fire");
    let job = two(&t);
    hold(&t, job, 1, "xlsx", FIRST, NOW);
    let report = fire(&t, NOW + held::WAIT_MS);
    assert_eq!(report.fired.len(), 1, "{report:?}");
    assert_eq!(answers(&t.db)[0].1.as_deref(), Some("xlsx"));
    assert_eq!(answers(&t.db)[0].3.as_deref(), Some("web"));
    let report = fire(&t, NOW + 2 * held::WAIT_MS);
    assert!(report.fired.is_empty(), "同一筆不送第二次");
    // 第二題：按的時候看到的原文跟資料檔的不一樣（舊分頁）→ 不送、標 refused、頁頂一則。
    hold(
        &t,
        job,
        2,
        "csv",
        "舊分頁看到的題目",
        NOW + 3 * held::WAIT_MS,
    );
    let report = fire(&t, NOW + 4 * held::WAIT_MS);
    assert!(report.fired[0].contains("沒送出"), "{report:?}");
    assert_eq!(answers(&t.db)[1].1, None);
    let c = Connection::open(&t.db).unwrap();
    let raw: String = c
        .query_row(
            "SELECT raw FROM alerts WHERE kind = 'held_refused' AND cleared_at IS NULL",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert!(raw.starts_with("〔選項〕沒送出"), "{raw}");
    let ended: String = c
        .query_row("SELECT ended FROM held WHERE id = 2", [], |r| r.get(0))
        .unwrap();
    assert_eq!(ended, "refused");
    assert!(matches!(
        t.h.held(HeldWrite::Undo {
            job,
            slot: held::question_slot(2),
            now: NOW + 5 * held::WAIT_MS,
            held: None,
        }),
        Err(StoreError::Refused(_))
    ));
}

/// 到時送出的〔選項〕在答案寫進去之後、叫 AI 那步才失敗（凍結的步驟表讀不回來）：整段退回，
/// 答案不留、那筆標 refused、頁頂寫的是真正的原因；題目照舊等你答。
#[test]
fn a_held_choice_that_cannot_resume_the_ai_leaves_no_answer() {
    let t = open("q-fire-broken");
    let job = asked(&t, vec![ask(FIRST, 24, true)]);
    hold(&t, job, 1, "xlsx", FIRST, NOW);
    let runs = run_effects(&t.db, job);
    let c = Connection::open(&t.db).unwrap();
    c.execute(
        "UPDATE snapshots SET body = x'00' WHERE fingerprint = \
         (SELECT fingerprint FROM jobs WHERE id = ?1)",
        [job],
    )
    .unwrap();
    let report = fire(&t, NOW + held::WAIT_MS);
    assert!(report.fired[0].contains("沒送出"), "{report:?}");
    assert_eq!(answers(&t.db)[0].1, None, "沒叫起 AI 卻留下答案");
    let ended: String = c
        .query_row("SELECT ended FROM held WHERE id = 1", [], |r| r.get(0))
        .unwrap();
    assert_eq!(ended, "refused");
    let raw: String = c
        .query_row(
            "SELECT raw FROM alerts WHERE kind = 'held_refused' AND cleared_at IS NULL",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert!(!raw.contains("已經答了"), "原因寫錯：{raw}");
    assert_eq!(run_effects(&t.db, job), runs, "沒有新的執行");
}
