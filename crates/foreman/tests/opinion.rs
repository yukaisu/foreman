//! 討論交看法時的一句結論與題目：形狀不對請 AI 補（`gave::check`）、只在討論交看法的那一格查、
//! 面板只配同一次交的那份（`opinion::latest`）、寫結論那一格拿到每一版問過的題（`opinion::asked`）、題目段落與交件表格的數字對得上。
//! 保護不到：巡查真的把資料檔裡每一版都填進派工單（`topic_flow.rs` 走整條）；AI 會不會為了湊格式硬生題目。

#![allow(clippy::unwrap_used, clippy::expect_used)]

mod worker_common;

use foreman::store::opinion::{self, Opinion};
use foreman::store::said::TextRow;
use foreman::worker::claude::RESULT_SCHEMA;
use foreman::worker::gave;
use foreman::worker::message::{CriteriaSaid, FormSaid, Order, Outcome};
use foreman::worker::parts::{ASKED_HEAD, OPINION_TITLE};
use foreman::worker::run::prompt_text;
use foreman_core::said::{
    OPINION, OPINION_LINE_MAX, OPINION_OPTIONS_MAX, OPINION_OPTIONS_MIN, OPINION_QUESTIONS_MAX,
    TAKE,
};
use serde_json::{Value, json};
use worker_common::order;

fn question(text: &str, recommended: &[bool]) -> Value {
    let options: Vec<Value> = (recommended.iter().enumerate())
        .map(|(i, r)| json!({"key": format!("k{i}"), "text": format!("選項{i}"), "outcome": "會這樣", "recommended": r}))
        .collect();
    json!({"text": text, "options": options})
}

fn good() -> Value {
    json!({"conclusion": "只有打錯字那項值得做", "questions": [question("要不要做？", &[true, false])]})
}

/// 照這份 opinion 查一次，回少了什麼。`asks` 是派工單要不要。
fn short(opinion: Option<Value>, asks: bool) -> Vec<String> {
    let mut o: Order = order("討論", Vec::new());
    o.opinion = asks;
    let form = match opinion {
        Some(v) => json!({"opinion": v}),
        None => json!({}),
    };
    let (form, bad) = FormSaid::read(Some(&form));
    assert!(bad.is_empty(), "{bad:?}");
    let done = Outcome::Passed { children: None };
    let work = worker_common::temp_dir("opinion-check");
    gave::check(&o, &done, &form, &CriteriaSaid::default(), &work, &[]).short
}

#[test]
fn every_bad_shape_is_sent_back_and_a_good_one_passes() {
    assert!(short(Some(good()), true).is_empty());
    // 這次沒有要他決定的：0 題合格，不硬湊。
    assert!(short(Some(json!({"conclusion": "不用換", "questions": []})), true).is_empty());
    let long = "字".repeat(OPINION_LINE_MAX + 1);
    let four: Vec<Value> = (0..=OPINION_QUESTIONS_MAX)
        .map(|i| question(&format!("第{i}題？"), &[true, false]))
        .collect();
    let many = vec![true; 1]
        .into_iter()
        .chain(vec![false; OPINION_OPTIONS_MAX])
        .collect::<Vec<_>>();
    let cases = [
        ("沒交", None),
        (
            "沒有結論",
            Some(json!({"conclusion": " ", "questions": []})),
        ),
        (
            "結論太長",
            Some(json!({"conclusion": long, "questions": []})),
        ),
        (
            "結論換行",
            Some(json!({"conclusion": "第一行\n第二行", "questions": []})),
        ),
        (
            "題太多",
            Some(json!({"conclusion": "結論", "questions": four})),
        ),
        (
            "沒標建議",
            Some(json!({"conclusion": "結論", "questions": [question("要嗎？", &[false, false])]})),
        ),
        (
            "標兩個建議",
            Some(json!({"conclusion": "結論", "questions": [question("要嗎？", &[true, true])]})),
        ),
        (
            "選項太少",
            Some(json!({"conclusion": "結論", "questions": [question("要嗎？", &[true])]})),
        ),
        (
            "選項太多",
            Some(json!({"conclusion": "結論", "questions": [question("要嗎？", &many)]})),
        ),
        ("形狀不對", Some(json!({"conclusion": 3}))),
        (
            "題目換行",
            Some(
                json!({"conclusion": "結論", "questions": [question("要\n嗎？", &[true, false])]}),
            ),
        ),
        (
            "兩題同字",
            Some(
                json!({"conclusion": "結論", "questions": [question("要嗎？", &[true, false]), question(" 要嗎？", &[false, true])]}),
            ),
        ),
    ];
    for (name, v) in cases {
        let got = short(v, true);
        assert_eq!(got.len(), 1, "{name}：{got:?}");
        assert!(got[0].contains("opinion"), "{name}：{got:?}");
    }
    let mut blank = good();
    blank["questions"][0]["options"][1]["outcome"] = json!("");
    assert_eq!(short(Some(blank), true).len(), 1, "選了會怎樣沒寫");
    let mut wrapped = good();
    wrapped["questions"][0]["options"][0]["text"] = json!("要\n先做書名");
    assert_eq!(short(Some(wrapped), true).len(), 1, "選項換行");
}

/// 量測、寫文件、審查那些格子不交題目也照樣過；舊版控制程式寫的派工單沒有這欄，讀成不要。
#[test]
fn only_the_topic_take_step_is_checked_and_old_orders_read_as_no() {
    assert!(short(None, false).is_empty());
    let mut o: Order = order("討論", Vec::new());
    let mut raw = serde_json::to_value(&o).unwrap();
    assert!(
        raw.get("opinion").is_none() && raw.get("asked").is_none(),
        "沒要的不寫進派工單"
    );
    raw.as_object_mut().unwrap().remove("opinion");
    let back: Order = serde_json::from_value(raw).unwrap();
    assert!(!back.opinion && back.asked.is_empty());
    o.opinion = true;
    assert!(prompt_text(&o).contains(OPINION_TITLE));
    o.opinion = false;
    assert!(!prompt_text(&o).contains(OPINION_TITLE));
}

/// 照真的步驟表逐格問：只有討論交看法那一格要交題、只有討論寫結論那一格帶問過的題；量測、寫文件每一格都不要。
/// 拿掉 `asks_here`、`hands_asked` 裡「是討論」那個條件，這支紅。
#[test]
fn only_the_topic_table_asks_for_questions() {
    use foreman_core::table::{Body, parse};
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tables");
    let mut seen = Vec::new();
    for (file, topic) in [("topic.toml", true), ("report.toml", false)] {
        let table = parse(&std::fs::read_to_string(root.join(file)).unwrap()).unwrap();
        for step in &table.steps {
            let Body::Ai { gives, .. } = &step.body else {
                continue;
            };
            let take = gives.iter().any(|g| g == TAKE);
            let handoff = gives.iter().any(|g| g == foreman_core::said::HANDOFF);
            assert_eq!(
                opinion::asks_here(&table, gives),
                topic && take,
                "{file} {}",
                step.id
            );
            assert_eq!(
                opinion::hands_asked(&table, gives),
                topic && handoff,
                "{file} {}",
                step.id
            );
            seen.push((file, take, handoff));
        }
    }
    for file in ["topic.toml", "report.toml"] {
        assert!(
            seen.contains(&(file, true, false)),
            "{file} 要有交看法那一格"
        );
        assert!(
            seen.contains(&(file, false, true)),
            "{file} 要有寫結論那一格"
        );
    }
}

fn row(kind: &str, run: i64, body: &str) -> TextRow {
    TextRow {
        kind: kind.into(),
        run,
        body: body.into(),
        sha: String::new(),
        at: 0,
    }
}

/// 面板與接手只給跟最新一份全文同一次交的：那次沒交題（換版前開的討論），舊一版的題不配上新一版的全文。
#[test]
fn latest_only_pairs_with_the_same_run_as_the_take() {
    let body = good().to_string();
    let same = [row(TAKE, 2, "全文"), row(OPINION, 2, &body)];
    let want: Opinion = serde_json::from_value(good()).unwrap();
    assert_eq!(opinion::latest(&same), Some(want));
    let older = [row(TAKE, 3, "新全文"), row(OPINION, 2, &body)];
    assert_eq!(opinion::latest(&older), None);
    assert_eq!(opinion::latest(&[row(OPINION, 2, "壞的")]), None);
}

/// 同一題問了好幾版只留一份、照第一次問的先後；第 1 版問過、第 2 版沒再列的也在。
#[test]
fn asked_keeps_every_version_once_in_first_asked_order() {
    let v1 = json!({"conclusion": "一", "questions": [question("甲？", &[true, false]), question("乙？", &[false, true])]});
    let v2 = json!({"conclusion": "二", "questions": [question("乙？", &[true, false]), question("丙？", &[true, false])]});
    let all = opinion::asked(&[v1.to_string(), v2.to_string(), "壞的".to_string()]);
    let texts: Vec<&str> = all.iter().map(|q| q.text.as_str()).collect();
    assert_eq!(texts, ["甲？", "乙？", "丙？"]);
    assert!(all[1].options[0].recommended, "選項照最後一次問的");

    let mut o: Order = order("寫結論", Vec::new());
    o.asked = all;
    let text = prompt_text(&o);
    assert!(text.contains(&format!("## {ASKED_HEAD}")));
    assert!(text.contains("甲？") && text.contains("丙？"));
    assert!(text.contains("他沒回的不算同意"));
}

/// 寫結論的題目（步驟表那份）引用程式加的那段標題；交件表格的說明寫的數字跟程式查的同一份。
#[test]
fn conclude_prompt_and_schema_say_the_same_numbers() {
    let conclude = include_str!("../../../tables/prompts/conclude.md");
    assert!(conclude.contains(&format!("「{ASKED_HEAD}」")));
    let schema: Value = serde_json::from_str(RESULT_SCHEMA).unwrap();
    let op = &schema["properties"]["opinion"]["properties"];
    let said = |v: &Value| v["description"].as_str().unwrap().to_string();
    assert!(said(&op["conclusion"]).contains(&format!("{OPINION_LINE_MAX} 字")));
    assert!(said(&op["questions"]).contains(&format!("最多 {OPINION_QUESTIONS_MAX} 題")));
    let options = &op["questions"]["items"]["properties"]["options"];
    let (low, high) = (OPINION_OPTIONS_MIN, OPINION_OPTIONS_MAX);
    assert!(said(options).contains(&format!("{low}～{high} 個")));
    assert!(said(&options["items"]["properties"]["recommended"]).contains("剛好一個"));
}
