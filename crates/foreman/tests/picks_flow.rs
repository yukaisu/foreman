//! 照建議做掉的題事後改選：照一份步驟表真的走（資料檔、巡查、派工單、題目、收結果都是真的，AI 換成測試的函式）。
//!
//! 邊界：AI 在指定那一格第一次進格時問一題（退得掉、不用你動手），其他時候都交「過」；那題交出來就當場照建議答掉，
//! 改選直接走資料檔的寫入（網頁按鈕那段在第 3 片）。到期照建議那條路在 `store_questions.rs` 與 `questions_flow.rs` 第 3 支。時間是測試撥的，不真的等。
//! 1. 實作那格問的、停在合併那關改選：回到實作重做（派工單帶退回那句），審程式再走一次，之後每一格的派工單都列著改過的答案；
//!    走完又停在合併那關。
//! 2. 寫計畫那格問的、停在合併那關改選：計畫重寫、重審；要你核准的停在核准，風險低的不停、一路走回合併那關。
//!
//! 保護不到：推上去、開 PR 那幾格在跑時被叫停再走一次（開 PR 遇到已開的那張照用，`github_actions.rs` 的
//! `open_pr_reuses_the_one_already_open_and_replaces_its_body`）；真的 AI 讀了照不照做。
#![allow(clippy::unwrap_used, clippy::expect_used)]

mod flow_common;
mod store_common;

use flow_common::{Answer, Flow, brief, flow};
use foreman::store::{JobId, QuestionWrite};
use foreman::worker::message::Order;
use foreman_core::table::Value;
use std::cell::Cell;
use std::rc::Rc;

const TABLE: &str = r#"format = 4
name = "picks"
title = "改選"

[facts.risk]
type = "string"
given = true

[[step]]
id = "plan"
kind = "ai"
prompt = "plan.md"

[[step]]
id = "plan-review"
kind = "ai"
prompt = "review.md"

[[step]]
id = "approve-plan"
kind = "gate"
title = "核准計畫"
when = [{ fact = "risk", op = "ne", value = "low" }]
reject_to = "plan"

[[step]]
id = "implement"
kind = "ai"
prompt = "implement.md"

[[step]]
id = "code-review"
kind = "ai"
prompt = "review.md"

[[step]]
id = "approve-merge"
kind = "gate"
title = "合併"
reject_to = "implement"
"#;

const Q: &str = "「暢銷」照哪一個榜算？";
const HOUR: i64 = 3_600_000;

/// 在 `at` 那一格第一次被叫時問一題（建議 store、退得掉、12 小時到期），其他時候都交「過」。
fn ai(at: &'static str) -> impl FnMut(&Order) -> Answer {
    let asked = Rc::new(Cell::new(false));
    move |order: &Order| {
        if order.step_name == at && !asked.get() {
            asked.set(true);
            Answer::asking(serde_json::json!({
                "summary": {"asks": "榜單要先問"},
                "questions": [{
                    "text": Q,
                    "options": [
                        {"key": "store", "text": "這家門市近 30 天賣最多的", "outcome": "接門市的數字", "recommended": true},
                        {"key": "all", "text": "全通路週榜", "outcome": "接全通路的週榜", "recommended": false},
                    ],
                    "default": "store", "due_hours": 12, "undoable": true, "needs_you": false,
                    "why": "店員每天看的就是這個數字", "redo": "抓榜單那段",
                }],
            }))
        } else {
            Answer::passed(serde_json::json!({}))
        }
    }
}

fn open(f: &Flow, risk: &str) -> JobId {
    let read = |rel: &str| Ok(format!("（{rel} 的內容）"));
    let given = [("risk", Value::Str(risk.to_string()))];
    f.open(
        TABLE,
        &read,
        &given,
        brief("搜尋結果標出暢銷榜的書", "", ""),
    )
}

/// 問了之後巡查走兩下：題目交出來已經當場照建議答掉，這裡只讓 AI 接著做完後面幾格（撥過期限也不會再答一次）。
fn let_it_default(f: &mut Flow) {
    f.tick_after(1_000);
    f.tick_after(13 * HOUR);
}

fn repick(f: &Flow, job: JobId) {
    let id: i64 = f.sql("SELECT id FROM questions")[0].parse().unwrap();
    f.h.question(QuestionWrite::Repick {
        job,
        question: id,
        key: "all".to_string(),
        now_key: "store".to_string(),
    })
    .unwrap();
}

/// 第 `n` 次（從 1 起）叫 `step` 那一格時的題目。
fn prompt(f: &Flow, step: &str, n: usize) -> String {
    (f.sys.asked.borrow().iter())
        .filter(|(s, _, _)| s == step)
        .nth(n - 1)
        .map(|(_, _, t)| t.clone())
        .unwrap_or_else(|| panic!("{step} 沒有第 {n} 次"))
}

const PICKED: &str =
    "- 「暢銷」照哪一個榜算？ → 全通路週榜（使用者改選的，原本是「這家門市近 30 天賣最多的」）\n";
const DEFAULTED: &str =
    "- 「暢銷」照哪一個榜算？ → 這家門市近 30 天賣最多的（照建議，使用者還沒改）\n";

#[test]
fn a_question_from_the_implement_step_goes_back_there_and_reviews_again() {
    let mut f = flow("picks-implement", ai("implement"));
    let job = open(&f, "high");
    f.until_gate(job, "approve-plan");
    f.approve(job);
    let_it_default(&mut f);
    f.until_gate(job, "approve-merge");
    assert_eq!(f.times("implement"), 2, "問一次、答完接著做一次");
    assert!(prompt(&f, "code-review", 1).contains(DEFAULTED));

    repick(&f, job);
    f.until_gate(job, "approve-merge");
    assert_eq!(f.times("implement"), 3);
    assert_eq!(f.times("code-review"), 2, "改選之後審程式再走一次");
    let again = prompt(&f, "implement", 3);
    assert!(again.contains("照這個重做抓榜單那段"), "{again}");
    assert!(again.contains(PICKED), "{again}");
    assert!(prompt(&f, "code-review", 2).contains(PICKED));
    assert_eq!(f.times("plan"), 1, "計畫不重寫");
}

#[test]
fn a_question_from_the_plan_step_rewrites_and_reviews_the_plan() {
    for (risk, gate) in [("high", true), ("low", false)] {
        let mut f = flow(&format!("picks-plan-{risk}"), ai("plan"));
        let job = open(&f, risk);
        let_it_default(&mut f);
        if gate {
            f.until_gate(job, "approve-plan");
            f.approve(job);
        }
        f.until_gate(job, "approve-merge");
        assert_eq!(f.times("plan"), 2, "{risk}");

        repick(&f, job);
        if gate {
            f.until_gate(job, "approve-plan");
            assert!(prompt(&f, "plan-review", 2).contains(PICKED));
            f.approve(job);
        }
        f.until_gate(job, "approve-merge");
        assert_eq!(f.times("plan"), 3, "{risk}：計畫重寫");
        assert_eq!(f.times("plan-review"), 2, "{risk}：計畫重審");
        assert_eq!(f.times("code-review"), 2, "{risk}");
        assert!(prompt(&f, "plan", 3).contains(PICKED), "{risk}");
    }
}
