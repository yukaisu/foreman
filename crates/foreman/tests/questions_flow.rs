//! AI 做到一半問你：照一份步驟表真的走（資料檔、巡查、派工單、題目、收結果都是真的，AI 換成測試的函式）。
//!
//! 邊界：AI 沒收到答案時問兩題，收到答案就交「過」。答題直接走資料檔的題目寫入（網頁按鈕那段在
//! `web_press_table.rs`、`store_questions.rs`）；到期照預設由巡查自己處理。時間是測試撥的，不真的等。
//! 要停著等的題標要你動手（改得回來又不用你動手的，交出來就當場照建議答掉）。
//! 1. 同一次問兩題、各答各的：答一題不叫 AI；兩題都答完，接著做的那次派工單裡兩題的答案各對到自己的題。
//! 2. 等你答題的期間那一格不會被判做太久（格子時限 30 分鐘，等 2 小時才答），答完 AI 照常接著做。
//! 3. 升級前存下的舊題到期照預設：巡查自己答，AI 收到「使用者沒回，先照你的建議做，之後可能改選」。
//! 4. 改得回來又不用你動手的題：交出來當場照建議答，沒停下等你，AI 接回同一段對話、拿到「程式先照你的建議答了」。
//! 5. 一題當場答、一題要你動手：當場答的不叫 AI；你答完另一題，AI 拿到的兩題答案各寫各的答法。
//! 6. 同一格同一次進格一直問：前 3 次當場答，第 4 次停下等你。
//! 7. 移出本週再回來：沒答的題不再出現（AI 重新做那一格），已答的照樣帶給 AI。
//! 8. 關卡退回、同一格重新進格：上一次進格答過的題不帶給 AI（答案只跟著同一次進格）。
//! 9. 選項寫了選完去哪裡：存得住、網頁拿得到；沒寫的照舊。選了之後真的換地方不在這裡驗。
//!
//! 保護不到：真的 Claude Code 會不會問（`claude_real.rs` 的 `asks_when_ambiguous`，本機跑）。
#![allow(clippy::unwrap_used, clippy::expect_used)]

mod flow_common;
mod store_common;

use flow_common::{Answer, brief, flow};
use foreman::store::Actor;
use foreman::store::{AnswerHow, By, JobId, Move, QuestionWrite, Shelf};
use foreman::worker::message::Order;
use foreman_core::decide::Event;
use foreman_core::decide::{Status, Why};
use foreman_core::needs_you::Waiting;
use std::cell::Cell;
use std::path::Path;
use std::rc::Rc;
use store_common::{move_to, send};

const TABLE: &str = r#"format = 4
name = "q"
title = "問題"
[[step]]
id = "make"
kind = "ai"
prompt = "make.md"
timeout_min = 30
[[step]]
id = "ok"
kind = "gate"
title = "看一下"
"#;

const FORMAT_Q: &str = "待辦清單要匯出成哪種格式？";
const DONE_Q: &str = "已完成的項目要不要一起匯出？";
const HOUR: i64 = 3_600_000;

/// 問兩題；`needs_you` 照序標第一題、第二題要不要你動手。
fn questions_marked(needs_you: [bool; 2]) -> serde_json::Value {
    let options = |a: (&str, &str), b: (&str, &str)| {
        serde_json::json!([
            {"key": a.0, "text": a.1, "outcome": format!("做成 {}", a.1), "recommended": true},
            {"key": b.0, "text": b.1, "outcome": format!("做成 {}", b.1), "recommended": false},
        ])
    };
    serde_json::json!({
        "summary": {"asks": "匯出前要問兩件事"},
        "questions": [
            {"text": FORMAT_Q, "context": "你只說「表格檔」", "options": options(("csv", "CSV"), ("xlsx", "Excel")),
             "default": "csv", "due_hours": 12, "undoable": true, "needs_you": needs_you[0]},
            {"text": DONE_Q, "options": options(("all", "一起匯出"), ("open", "只匯出沒做完的")),
             "default": "all", "due_hours": 12, "undoable": true, "needs_you": needs_you[1]},
        ],
    })
}

/// 兩題都要你動手：停著等你答。
fn questions() -> serde_json::Value {
    questions_marked([true, true])
}

/// 某一格第 `n` 次叫 AI（從 0 數）收到的題目。
fn nth(f: &flow_common::Flow, step: &str, n: usize) -> String {
    (f.sys.asked.borrow().iter())
        .filter(|(s, _, _)| s == step)
        .nth(n)
        .map(|(_, _, t)| t.clone())
        .unwrap()
}

/// 沒收到答案就問兩題，收到答案就交「過」。
fn ai(order: &Order) -> Answer {
    if order.answers.is_empty() {
        Answer::asking(questions())
    } else {
        Answer::passed(serde_json::json!({}))
    }
}

fn open(f: &flow_common::Flow) -> JobId {
    let read = |rel: &str| Ok(format!("（{rel} 的內容）"));
    f.open(TABLE, &read, &[], brief("能匯出成表格檔", "", ""))
}

fn choose(f: &flow_common::Flow, job: JobId, question: i64, key: &str, text: &str) {
    f.h.question(QuestionWrite::Answer(foreman::store::Answer {
        job,
        question,
        key: key.to_string(),
        how: AnswerHow::Chosen(By::Web),
        text: Some(text.to_string()),
    }))
    .unwrap();
}

/// 現在等你的是不是「選一個」、題號是哪幾題。
fn choosing(db: &Path, job: JobId) -> Option<Vec<i64>> {
    let r = foreman::store::read::Reader::open(db).unwrap();
    let read = store_common::readable(r.job(job).unwrap().unwrap());
    match read.you.map(|y| y.need.waiting) {
        Some(Waiting::Choose { questions }) => Some(questions),
        _ => None,
    }
}

#[test]
fn two_questions_are_answered_separately_and_ai_resumes_once() {
    let mut f = flow("q-two", ai);
    let job = open(&f);
    f.tick_after(1_000);
    f.tick_after(1_000);
    assert_eq!(f.status(job), Status::Running { step: 0, run: 1 });
    assert_eq!(choosing(&f.db, job), Some(vec![1, 2]), "停在「選一個」");
    assert_eq!(f.times("make"), 1);
    choose(&f, job, 1, "xlsx", FORMAT_Q);
    f.tick_after(1_000);
    assert_eq!(f.times("make"), 1, "答一題不叫 AI");
    assert_eq!(choosing(&f.db, job), Some(vec![2]), "同一個位置換成第二題");
    choose(&f, job, 2, "all", DONE_Q);
    f.until_gate(job, "ok");
    assert_eq!(f.times("make"), 2, "兩題都答完才叫一次");
    let text = f.asked("make", 1);
    let second = (f.sys.asked.borrow().iter())
        .filter(|(s, _, _)| s == "make")
        .nth(1)
        .map(|(_, _, t)| t.clone())
        .unwrap();
    assert!(!text.contains("## 你問過的題"), "第一次沒有答案那段");
    for want in [
        "## 你問過的題，使用者的答案\n",
        &format!("- {FORMAT_Q} → Excel（使用者選的）\n  背景：你只說「表格檔」\n"),
        &format!("- {DONE_Q} → 一起匯出（使用者選的）\n"),
    ] {
        assert!(second.contains(want), "第二次少了「{want}」：\n{second}");
    }
    // 接回同一段對話：答完那次執行跟問題那次同一格、同一次進格。
    let runs = f.sql("SELECT run, step, entry, coalesce(result, '空') FROM runs ORDER BY run");
    assert_eq!(&runs[..2], ["1|0|1|asked", "2|0|1|passed"]);
}

#[test]
fn waiting_for_you_does_not_count_against_the_time_limit() {
    let mut f = flow("q-timeout", ai);
    let job = open(&f);
    f.tick_after(1_000);
    f.tick_after(1_000);
    // 格子時限 30 分鐘，等你 2 小時：不判做太久。
    f.tick_after(2 * HOUR);
    f.tick_after(1_000);
    assert_eq!(f.status(job), Status::Running { step: 0, run: 1 });
    assert!(choosing(&f.db, job).is_some());
    choose(&f, job, 1, "csv", FORMAT_Q);
    choose(&f, job, 2, "open", DONE_Q);
    f.until_gate(job, "ok");
    let broken = f.sql("SELECT count(*) FROM runs WHERE result = 'broken'");
    assert_eq!(broken, ["0"]);
}

#[test]
fn unanswered_questions_take_the_default_when_due() {
    let mut f = flow("q-default", ai);
    let job = open(&f);
    f.tick_after(1_000);
    f.tick_after(1_000);
    // 改成升級前存的樣子：不然標要你動手的題一直等、不會到期。
    store_common::questions_as_before(&f.db, job, 1);
    choose(&f, job, 1, "xlsx", FORMAT_Q);
    // 第二題沒回：期限 12 小時（寫入那邊的時間是開工作那刻），過了巡查照預設答。
    f.tick_after(13 * HOUR);
    f.until_gate(job, "ok");
    let second = (f.sys.asked.borrow().iter())
        .filter(|(s, _, _)| s == "make")
        .nth(1)
        .map(|(_, _, t)| t.clone())
        .unwrap();
    assert!(
        second.contains(&format!(
            "- {DONE_Q} → 一起匯出（使用者沒回，先照你的建議做，之後可能改選）\n"
        )),
        "{second}"
    );
    assert!(second.contains(&format!("- {FORMAT_Q} → Excel（使用者選的）\n")));
    let how = f.sql("SELECT id, answered_as, answered_by FROM questions ORDER BY id");
    assert_eq!(how, ["1|chosen|web", "2|default|program"]);
}

/// 改得回來又不用你動手的題：交出來同一筆就照建議答掉，沒停在「選一個」，AI 換下一次執行接回同一段對話。
#[test]
fn a_reversible_question_is_answered_at_once_and_the_ai_goes_on() {
    let mut f = flow("q-auto", |order: &Order| {
        if order.answers.is_empty() {
            let mut form = questions_marked([false, false]);
            form["questions"].as_array_mut().unwrap().truncate(1);
            Answer::asking(form)
        } else {
            Answer::passed(serde_json::json!({}))
        }
    });
    let job = open(&f);
    f.tick_after(1_000);
    f.tick_after(1_000);
    assert_eq!(choosing(&f.db, job), None, "沒停下等你");
    f.until_gate(job, "ok");
    assert_eq!(f.times("make"), 2);
    let second = nth(&f, "make", 1);
    let want = format!("- {FORMAT_Q} → CSV（程式先照你的建議答了，使用者之後可能改選）\n");
    assert!(second.contains(&want), "{second}");
    let runs = f.sql("SELECT run, step, entry, coalesce(result, '空') FROM runs ORDER BY run");
    assert_eq!(&runs[..2], ["1|0|1|asked", "2|0|1|passed"]);
    let how = f.sql(
        "SELECT answered_as, answered_by, auto_at IS NOT NULL, answered_at = asked_at FROM questions",
    );
    assert_eq!(how, ["default|program|1|1"], "交題目那一刻就答");
}

/// 同一次問兩題、一題當場答一題要你動手：當場答的先答掉、不叫 AI；你答完另一題，AI 拿到的答案兩題都有、各寫各的答法。
#[test]
fn one_question_answered_at_once_waits_with_the_one_for_you() {
    let mut f = flow("q-auto-one", |order: &Order| {
        if order.answers.is_empty() {
            Answer::asking(questions_marked([true, false]))
        } else {
            Answer::passed(serde_json::json!({}))
        }
    });
    let job = open(&f);
    f.tick_after(1_000);
    f.tick_after(1_000);
    assert_eq!(choosing(&f.db, job), Some(vec![1]), "只等要你動手的那題");
    f.tick_after(1_000);
    assert_eq!(f.times("make"), 1, "當場答掉那題不叫 AI");
    choose(&f, job, 1, "xlsx", FORMAT_Q);
    f.until_gate(job, "ok");
    assert_eq!(f.times("make"), 2);
    let second = nth(&f, "make", 1);
    for want in [
        format!("- {FORMAT_Q} → Excel（使用者選的）\n"),
        format!("- {DONE_Q} → 一起匯出（程式先照你的建議答了，使用者之後可能改選）\n"),
    ] {
        assert!(second.contains(&want), "少了「{want}」：\n{second}");
    }
    let how = f.sql("SELECT id, answered_as, answered_by FROM questions ORDER BY id");
    assert_eq!(how, ["1|chosen|web", "2|default|program"]);
}

/// 同一格同一次進格一直問（每次換一題）：前 3 次當場答、AI 接著做，第 4 次停下等你。
#[test]
fn the_fourth_round_of_questions_in_one_step_waits_for_you() {
    let calls = Rc::new(Cell::new(0));
    let seen = calls.clone();
    let mut f = flow("q-auto-rounds", move |_: &Order| {
        seen.set(seen.get() + 1);
        let mut form = questions_marked([false, false]);
        let q = &mut form["questions"][0];
        q["text"] = format!("第 {} 次：{FORMAT_Q}", seen.get()).into();
        form["questions"].as_array_mut().unwrap().truncate(1);
        Answer::asking(form)
    });
    let job = open(&f);
    for _ in 0..12 {
        f.tick_after(1_000);
    }
    assert_eq!(calls.get(), 4, "問了 4 次才停");
    assert_eq!(choosing(&f.db, job), Some(vec![4]));
    let answered = f.sql("SELECT count(*) FROM questions WHERE auto_at IS NOT NULL");
    assert_eq!(answered, ["3"]);
}

#[test]
fn leaving_the_week_drops_open_questions_and_keeps_answers() {
    let mut f = flow("q-halt", ai);
    let job = open(&f);
    f.tick_after(1_000);
    f.tick_after(1_000);
    choose(&f, job, 1, "xlsx", FORMAT_Q);
    move_to(
        &f.h,
        job,
        Move::To(Shelf::Later),
        foreman::store::Actor::Program,
    )
    .unwrap();
    assert!(matches!(f.status(job), Status::Halted { .. }));
    assert_eq!(choosing(&f.db, job), None);
    // 期限過了也不答（工作不在跑）。
    f.tick_after(13 * HOUR);
    let left = f.sql("SELECT coalesce(answer, '空') FROM questions ORDER BY id");
    assert_eq!(left, ["xlsx", "空"]);
    // 回本週按開始：同一格同一次進格重新做，已答的帶給 AI，沒答的那題不再出現。
    store_common::bring_in_and_start(&f.h, job);
    f.until_gate(job, "ok");
    let third = (f.sys.asked.borrow().iter())
        .filter(|(s, _, _)| s == "make")
        .nth(1)
        .map(|(_, _, t)| t.clone())
        .unwrap();
    assert!(third.contains(&format!("- {FORMAT_Q} → Excel（使用者選的）\n")));
    assert!(!third.contains(DONE_Q), "沒答的舊題不帶給 AI：\n{third}");
    assert!(matches!(
        f.status(job),
        Status::WaitingYou { why: Why::Gate, .. }
    ));
}

#[test]
fn a_rejected_step_starts_over_without_the_old_answers() {
    let table = TABLE.replace(
        "title = \"看一下\"",
        "title = \"看一下\"\nreject_to = \"make\"",
    );
    // 只在第一次叫的時候問，之後都交「過」：重新進格那次就算沒有答案也不再問。
    let calls = Rc::new(Cell::new(0));
    let seen = calls.clone();
    let mut f = flow("q-reject", move |_: &Order| {
        seen.set(seen.get() + 1);
        if seen.get() == 1 {
            Answer::asking(questions())
        } else {
            Answer::passed(serde_json::json!({}))
        }
    });
    let read = |rel: &str| Ok(format!("（{rel} 的內容）"));
    let job = f.open(&table, &read, &[], brief("能匯出成表格檔", "", ""));
    f.tick_after(1_000);
    f.tick_after(1_000);
    choose(&f, job, 1, "xlsx", FORMAT_Q);
    choose(&f, job, 2, "all", DONE_Q);
    f.until_gate(job, "ok");
    let Status::WaitingYou { run, .. } = f.status(job) else {
        panic!("該停在關卡：{:?}", f.status(job));
    };
    let seen = f.row(job).version;
    let reject = Event::Reject {
        run,
        note: "格式再想想".to_string(),
    };
    send(&f.h, job, reject, Actor::Cli { seen }).unwrap();
    f.until_gate(job, "ok");
    assert_eq!(calls.get(), 3, "第一次問、答完接著做、退回後重做");
    let again = f.asked("make", 2);
    assert!(
        !again.contains("## 你問過的題"),
        "重新進格帶了上一次進格的答案：\n{again}"
    );
}

/// 選項寫了選完去哪裡：照原樣存得住、網頁拿得到；同一次問的另一題沒寫，網頁拿到 null，照舊能答。
#[test]
fn where_an_option_goes_is_kept_and_reaches_the_page() {
    let goes = serde_json::json!({"to": "outside", "what": "定位器到貨"});
    let put = goes.clone();
    let mut f = flow("q-goes", move |o: &Order| {
        if !o.answers.is_empty() {
            return Answer::passed(serde_json::json!({}));
        }
        let mut form = questions();
        form["questions"][0]["options"][1]["goes"] = put.clone();
        Answer::asking(form)
    });
    let job = open(&f);
    f.tick_after(1_000);
    f.tick_after(1_000);
    let kept = f.sql("SELECT json_extract(options, '$[1].goes') FROM questions WHERE id = 1");
    assert_eq!(
        serde_json::from_str::<serde_json::Value>(&kept[0]).unwrap(),
        goes
    );
    // 沒寫的不多存一格：跟以前存的題目長得一樣。
    let bare = f.sql("SELECT count(*) FROM questions WHERE options LIKE '%goes%'");
    assert_eq!(bare, ["1"]);
    let home = foreman::web::data::home(&f.reader(), f.now()).unwrap();
    let asked = &home["jobs"][0]["you"]["detail"]["questions"];
    let at = |q: usize, o: usize| asked[q]["options"][o]["goes"].clone();
    assert_eq!(at(0, 1), goes);
    for (q, o) in [(0, 0), (1, 0), (1, 1)] {
        assert!(asked[q]["options"][o]["key"].is_string(), "{asked}");
        assert_eq!(at(q, o), serde_json::Value::Null);
    }
    choose(&f, job, 1, "csv", FORMAT_Q);
    choose(&f, job, 2, "all", DONE_Q);
    f.until_gate(job, "ok");
}
