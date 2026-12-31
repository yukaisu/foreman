//! 改版工作的規則（`upgrade`）：AI 交的答案檔每件過不過、第二次還不過改成拿不準、給 AI 的題目檔寫了什麼。
//!
//! 邊界：表是寫在這裡的小表，用 `snapshot::freeze` 凍結；工作由測試送事件走到要的位置。沒有資料檔、
//! 沒有巡查（照表走、被砍重來、在關卡退回後重算在 `foreman/tests/job_upgrade.rs`）。
//! 1. 答案檔不合格的每一種各一支：漏判、多判、同一件兩筆、理由空、退到後面、新版沒有的格子、會再做一次的
//!    對外動作、`move_back` 沒寫格子、拿不準的做法全做不到、不是 JSON、多了欄位、沒交。
//! 2. 拿不準的做法只留做得到的。
//! 3. 收尾：有件第一次不過就整批退回、原因逐件寫；之前不過過的再不過改成拿不準、記下原因，不卡住整批。
//! 4. 題目檔：每組舊版的發布原因、逐格差異與改了的提示詞全文、每件停在哪與做得到的換法、答案檔格式。
//! 5. 拿不準一定有「照舊做完」可選：AI 沒列就補（代號撞名換一個）；判了兩次都做不到的做法＝做得到的換法加照舊。
//! 6. 使用者自己沒看過、換完寫的系統通知（`notice`）：標題的件數、全文逐件分組、讀不出來的原文、換回那行只在有換過去的時候寫。
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::too_many_lines)]

use foreman_core::decide::{Event, Job, Status, decide, new_job};
use foreman_core::snapshot::{Frozen, freeze};
use foreman_core::table::{FileError, Table};
use foreman_core::upgrade::{
    ANSWER_FORMAT, Checked, Choice, Ended, Group, KEEP_OLD_TEXT, Listed, Looked, NoticeItem,
    NoticeOf, NoticeSkip, Question, Settled, Verdict, Way, check, choice, input, notice,
    picked_words, settle, ways,
};
use std::collections::BTreeMap;

/// 舊版：look、send（對外動作，只能做一次）、final。新版在 look 後面加 mockup，final 的提示詞改了。
const OLD: &str = r#"
[[step]]
id = "look"
kind = "gate"
title = "先看"

[[step]]
id = "send"
kind = "program"
action = "fake-external"

[[step]]
id = "final"
kind = "ai"
prompt = "final.md"
"#;

const NEW: &str = r#"
[[step]]
id = "look"
kind = "gate"
title = "先看"

[[step]]
id = "mockup"
kind = "gate"
title = "看示意圖"

[[step]]
id = "send"
kind = "program"
action = "fake-external"

[[step]]
id = "final"
kind = "ai"
prompt = "final.md"
"#;

fn frozen(body: &str, final_prompt: &str) -> Frozen {
    let text = format!("format = 1\nname = \"t\"\ntitle = \"示範\"\n{body}");
    let read = |_: &str| -> Result<String, FileError> { Ok(final_prompt.to_string()) };
    freeze(&text, &read).unwrap().1
}

fn send(t: &Table, job: &Job, event: Event) -> Job {
    let mut j = decide(t, job, &event).unwrap().job;
    while matches!(j.status, Status::Ready { .. }) {
        j = decide(t, &j, &Event::Next).unwrap().job;
    }
    j
}

struct Case {
    old: Frozen,
    new: Frozen,
    /// 停在 look（還沒做過 send）。
    at_look: Job,
    /// send 做過了、停在 final（AI 格，交回不過等你）。
    at_final: Job,
}

fn case() -> Case {
    let old = frozen(OLD, "寫最後的說明");
    let new = frozen(NEW, "寫最後的說明，附上示意圖");
    let t = &old.table;
    let at_look = send(t, &new_job(t, BTreeMap::new()).unwrap(), Event::Start);
    let run = at_look.status.run().unwrap();
    let mut j = send(t, &at_look, Event::Approve { run });
    // send 是程式格子：交過，接著到 final（AI）；final 交不過，停下等你。
    let run = j.status.run().unwrap();
    j = send(
        t,
        &j,
        Event::Passed {
            run,
            facts: BTreeMap::new(),
            children: None,
            report: Default::default(),
        },
    );
    let run = j.status.run().unwrap();
    let at_final = send(
        t,
        &j,
        Event::Failed {
            run,
            reason: "說明不夠".to_string(),
        },
    );
    assert!(matches!(
        at_final.status,
        Status::WaitingYou { step: 2, .. }
    ));
    Case {
        old,
        new,
        at_look,
        at_final,
    }
}

fn listed(c: &Case) -> Vec<Listed<'_>> {
    vec![
        Listed {
            job: 1,
            state: &c.at_look,
            old: &c.old,
            new: &c.new,
        },
        Listed {
            job: 2,
            state: &c.at_final,
            old: &c.old,
            new: &c.new,
        },
    ]
}

fn run_check(items: serde_json::Value) -> Checked {
    let c = case();
    let text = serde_json::json!({"summary": "加了一關", "items": items}).to_string();
    check(&listed(&c), Some(&text))
}

/// 每件的結果：過了寫判斷代號，不過寫原因。
fn results(c: &Checked) -> Vec<Result<&'static str, String>> {
    c.items
        .iter()
        .map(|(_, r)| r.as_ref().map(|j| j.verdict.as_str()).map_err(Clone::clone))
        .collect()
}

fn item(job: i64, verdict: &str, back_to: Option<&str>) -> serde_json::Value {
    let mut v = serde_json::json!({"job": job, "verdict": verdict, "reason": "理由"});
    if let Some(b) = back_to {
        v["back_to"] = serde_json::json!(b);
    }
    v
}

/// 第 `n` 件的不過原因；過了就紅。
fn why(c: &Checked, n: usize) -> String {
    match &c.items[n].1 {
        Err(w) => w.clone(),
        Ok(j) => panic!("第 {n} 件該不過卻過了：{j:?}"),
    }
}

#[test]
fn a_good_answer_passes_every_item() {
    let c = run_check(serde_json::json!([
        item(1, "move_on", None),
        item(2, "keep_old", None)
    ]));
    assert_eq!(results(&c), [Ok("move_on"), Ok("keep_old")]);
    assert_eq!(c.summary.as_deref(), Some("加了一關"));
}

#[test]
fn each_kind_of_bad_item_fails_only_that_item() {
    let good2 = item(2, "keep_old", None);
    let cases: Vec<(&str, serde_json::Value, &str)> = vec![
        ("漏判", serde_json::json!([good2.clone()]), "漏判"),
        (
            "同一件兩筆",
            serde_json::json!([
                item(1, "move_on", None),
                item(1, "keep_old", None),
                good2.clone()
            ]),
            "判了 2 次",
        ),
        (
            "理由空",
            serde_json::json!([{"job": 1, "verdict": "move_on", "reason": "  "}, good2.clone()]),
            "沒寫理由",
        ),
        (
            "退到後面",
            serde_json::json!([item(1, "move_back", Some("final")), good2.clone()]),
            "final",
        ),
        (
            "新版沒有的格子",
            serde_json::json!([item(1, "move_back", Some("nope")), good2.clone()]),
            "nope",
        ),
        (
            "move_back 沒寫格子",
            serde_json::json!([item(1, "move_back", None), good2.clone()]),
            "沒寫退回新版哪一格",
        ),
        (
            "拿不準的做法全做不到",
            serde_json::json!([{"job": 1, "verdict": "unsure", "reason": "不確定",
                "choices": [{"key": "a", "verdict": "move_back", "back_to": "nope", "text": "退回"}]},
                good2.clone()]),
            "拿不準的做法沒有一個做得到",
        ),
        (
            "move_on 帶 back_to",
            serde_json::json!([item(1, "move_on", Some("look")), good2.clone()]),
            "只有「換到新版、退回重做」要寫退回哪一格",
        ),
        (
            "keep_old 帶 choices",
            serde_json::json!([{"job": 1, "verdict": "keep_old", "reason": "r",
                "choices": [{"key": "a", "verdict": "move_on", "text": "接著走"}]}, good2.clone()]),
            "只有「拿不準」要列可選的做法",
        ),
        (
            "做法的 move_on 帶 back_to",
            serde_json::json!([{"job": 1, "verdict": "unsure", "reason": "不確定",
                "choices": [{"key": "a", "verdict": "move_on", "back_to": "look", "text": "接著走"}]},
                good2.clone()]),
            "只有「換到新版、退回重做」要寫退回哪一格",
        ),
        (
            "做法 key 重複",
            serde_json::json!([{"job": 1, "verdict": "unsure", "reason": "不確定",
                "choices": [{"key": "a", "verdict": "move_on", "text": "接著走"},
                            {"key": "a", "verdict": "keep_old", "text": "照舊"}]}, good2.clone()]),
            "代號 a 重複",
        ),
        (
            "做法說明空",
            serde_json::json!([{"job": 1, "verdict": "unsure", "reason": "不確定",
                "choices": [{"key": "a", "verdict": "move_on", "text": " "}]}, good2.clone()]),
            "要寫代號與說明",
        ),
        (
            "做法太多",
            serde_json::json!([{"job": 1, "verdict": "unsure", "reason": "不確定",
                "choices": (["a", "b", "c", "d"].map(|k| serde_json::json!({"key": k, "verdict": "keep_old", "text": "照舊"})))},
                good2.clone()]),
            "最多 3 個",
        ),
        (
            "拿不準沒列做法",
            serde_json::json!([{"job": 1, "verdict": "unsure", "reason": "不確定"}, good2]),
            "沒列做法",
        ),
    ];
    for (name, items, want) in cases {
        let c = run_check(items);
        let w = why(&c, 0);
        assert!(w.contains(want), "{name}：原因是「{w}」");
        assert_eq!(results(&c)[1], Ok("keep_old"), "{name}：別件不受影響");
    }
}

#[test]
fn moving_on_that_cannot_happen_is_refused_even_as_a_choice() {
    // 第 2 件停在 final：新版把 final 換成關卡（種類變了），照新版接著走做不到。
    let c = case();
    let new = frozen(
        &NEW.replace(
            "kind = \"ai\"\nprompt = \"final.md\"",
            "kind = \"gate\"\ntitle = \"最後\"",
        ),
        "",
    );
    let l = [Listed {
        job: 2,
        state: &c.at_final,
        old: &c.old,
        new: &new,
    }];
    let text = serde_json::json!({"items": [item(2, "move_on", None)]}).to_string();
    let w = why(&check(&l, Some(&text)), 0);
    assert!(w.contains("「換到新版接著走」做不到"), "{w}");
    let text = serde_json::json!({"items": [{"job": 2, "verdict": "unsure", "reason": "不確定", "choices": [
        {"key": "a", "verdict": "move_on", "text": "接著走"},
        {"key": "b", "verdict": "unsure", "text": "再想想"},
        {"key": "c", "verdict": "keep_old", "text": "照舊"}]}]})
    .to_string();
    let checked = check(&l, Some(&text));
    let keys: Vec<&str> = checked.items[0]
        .1
        .as_ref()
        .unwrap()
        .choices
        .iter()
        .map(|x| x.key.as_str())
        .collect();
    assert_eq!(keys, ["c"], "做不到的 move_on 與 unsure 做法都拿掉");
}

#[test]
fn moving_back_over_a_done_outside_action_is_refused() {
    // 第 2 件做過 send：退回 look 或 mockup 都會再做一次 send。
    for to in ["look", "mockup"] {
        let c = run_check(serde_json::json!([
            item(1, "move_on", None),
            item(2, "move_back", Some(to))
        ]));
        let w = why(&c, 1);
        assert!(
            w.contains("「換到新版、退回重做」做不到") && w.contains("send"),
            "退回 {to}：{w}"
        );
    }
}

#[test]
fn a_broken_or_missing_answer_fails_every_item() {
    let c = case();
    let l = listed(&c);
    let cases = [
        (None, "沒交答案檔"),
        (Some("不是 JSON".to_string()), "讀不懂"),
        (
            Some(r#"{"items": [], "extra": 1}"#.to_string()),
            "讀不懂",
        ),
        (
            Some(r#"{"items": [{"job": 1, "verdict": "maybe", "reason": "x"}]}"#.to_string()),
            "讀不懂",
        ),
        (
            Some(
                serde_json::json!({"items": [item(1, "move_on", None), item(2, "keep_old", None), item(9, "keep_old", None)]})
                    .to_string(),
            ),
            "沒列出的工作 9",
        ),
    ];
    for (text, want) in cases {
        let checked = check(&l, text.as_deref());
        for n in 0..2 {
            let w = why(&checked, n);
            assert!(w.contains(want), "{text:?}：第 {n} 件的原因是「{w}」");
        }
        assert_eq!(checked.summary, None);
        if let Settled::Pass { items, .. } = settle(checked, &BTreeMap::from([(1, 1), (2, 1)]), &l)
        {
            assert!(!items[0].1.reason.contains("expected"), "{:?}", items[0].1);
        }
    }
}

/// 整份讀不懂兩次：報告的原因一字不差是給人看的那句，JSON 程式庫的英文原話不論哪一種都不帶進去。
#[test]
fn an_unreadable_answer_twice_is_reported_without_the_parser_wording() {
    let c = case();
    let l = listed(&c);
    for text in ["不是 JSON", r#"{"items": [{"job": 1, "reason": "x"}]}"#] {
        let twice = BTreeMap::from([(1, 1), (2, 1)]);
        let Settled::Pass { items, .. } = settle(check(&l, Some(text)), &twice, &l) else {
            panic!("{text}：第二次不過要改成拿不準，不是再退回");
        };
        assert_eq!(items.len(), 2, "{text}");
        for (job, judged, _) in &items {
            assert_eq!(
                judged.reason, "判了兩次都做不到，改成拿不準：答案檔讀不懂",
                "{text}：工作 {job}"
            );
        }
    }
}

#[test]
fn unsure_keeps_only_the_choices_that_can_happen() {
    let c = run_check(serde_json::json!([
        {"job": 1, "verdict": "unsure", "reason": "不確定", "choices": [
            {"key": "a", "verdict": "move_back", "back_to": "nope", "text": "退回不存在的格子"},
            {"key": "b", "verdict": "move_on", "text": "接著走"},
            {"key": "c", "verdict": "keep_old", "text": "照舊"}]},
        item(2, "keep_old", None)
    ]));
    let judged = c.items[0].1.as_ref().unwrap();
    assert_eq!(judged.verdict, Verdict::Unsure);
    let keys: Vec<&str> = judged.choices.iter().map(|x| x.key.as_str()).collect();
    assert_eq!(keys, ["b", "c"]);
}

#[test]
fn settling_sends_first_mistakes_back_and_turns_second_ones_into_unsure() {
    let bad = serde_json::json!([
        item(1, "move_back", Some("nope")),
        item(2, "move_back", Some("look"))
    ]);
    // 兩件都第一次不過：整批退回，原因逐件寫。
    match settle(run_check(bad.clone()), &BTreeMap::new(), &[]) {
        Settled::Fail { reason } => {
            assert!(
                reason.contains("工作 1：") && reason.contains("工作 2："),
                "{reason}"
            );
        }
        other => panic!("{other:?}"),
    }
    // 第 1 件之前不過過、第 2 件第一次：還是整批退回，原因只寫第 2 件。
    match settle(run_check(bad.clone()), &BTreeMap::from([(1, 1)]), &[]) {
        Settled::Fail { reason } => {
            assert!(
                !reason.contains("工作 1：") && reason.contains("工作 2："),
                "{reason}"
            );
        }
        other => panic!("{other:?}"),
    }
    // 兩件都不過過：都改成拿不準、記原因，整批過。
    match settle(run_check(bad), &BTreeMap::from([(1, 1), (2, 3)]), &[]) {
        Settled::Pass { items, summary } => {
            assert_eq!(summary.as_deref(), Some("加了一關"));
            for (job, judged, problem) in &items {
                assert_eq!(judged.verdict, Verdict::Unsure, "工作 {job}");
                assert!(judged.reason.contains("判了兩次都做不到"));
                assert!(problem.is_some());
            }
        }
        other => panic!("{other:?}"),
    }
    // 過了的不受之前不過的次數影響。
    let good = serde_json::json!([item(1, "move_on", None), item(2, "keep_old", None)]);
    match settle(run_check(good), &BTreeMap::from([(1, 5)]), &[]) {
        Settled::Pass { items, .. } => {
            assert_eq!(items[0].1.verdict, Verdict::MoveOn);
            assert_eq!(items[0].2, None);
        }
        other => panic!("{other:?}"),
    }
}

#[test]
fn ways_lists_moving_on_and_every_step_it_can_go_back_to() {
    let c = case();
    let look = ways(&c.at_look, &c.old, &c.new);
    assert!(look.contains(&Way::MoveOn), "{look:?}");
    assert!(
        !look.contains(&Way::MoveBack("final".to_string())),
        "{look:?}"
    );
    assert!(!look.contains(&Way::MoveBack("nope".to_string())));
    let fin = ways(&c.at_final, &c.old, &c.new);
    for to in ["look", "mockup", "send"] {
        assert!(
            !fin.contains(&Way::MoveBack(to.to_string())),
            "退回 {to} 會再做 send：{fin:?}"
        );
    }
}

#[test]
fn the_question_file_has_reasons_full_changes_positions_ways_and_the_format() {
    let c = case();
    let whys = [(2, "加一關看示意圖".to_string())];
    let groups = [Group {
        version: 1,
        old: &c.old,
        whys: &whys,
    }];
    let questions = [
        Question {
            job: 1,
            title: "還在看",
            version: 1,
            state: &c.at_look,
            earlier: None,
        },
        Question {
            job: 2,
            title: "快做完的",
            version: 1,
            state: &c.at_final,
            earlier: Some(
                "改版工作 9 判 move_on：改動都在它後面；之後它動過了（往前走、被退回或補了資料），沒換",
            ),
        },
    ];
    let text = input("t", 2, &c.new, &groups, &questions);
    for want in [
        "# 改版：t 表換到第 2 版",
        "## 第 1 版 → 第 2 版",
        "- 第 2 版：加一關看示意圖",
        "- look：沒改",
        "- mockup：新加",
        "- final：改了",
        "寫最後的說明，附上示意圖",
        "#### 工作 1「還在看」",
        "- 現在：停在 look 等人：關卡",
        "- 做得到的換法：keep_old、move_on、move_back 到 look\n",
        "- 做得到的換法：keep_old、move_on、move_back 到 final\n",
        "#### 工作 2「快做完的」",
        "- 現在：停在 final 等人：不過：說明不夠",
        "- 走過的格子：look（1 次）、send（1 次）、final（1 次）",
        ANSWER_FORMAT,
    ] {
        assert!(text.contains(want), "題目檔沒有「{want}」：\n{text}");
    }
    // 舊版那份提示詞也印出來（改了的格子印舊、新全文）。
    assert!(text.contains("寫最後的說明\n"), "{text}");
    // 補判的那件多一行上一輪，緊接在做得到的換法前面；沒有上一輪的那件不印。
    assert!(
        text.contains(
            "- 上一輪：改版工作 9 判 move_on：改動都在它後面；之後它動過了（往前走、被退回或補了資料），沒換\
             （只當參考，照它現在停的位置重判）\n- 做得到的換法：keep_old、move_on、move_back 到 final\n"
        ),
        "{text}"
    );
    assert_eq!(text.matches("- 上一輪：").count(), 1, "{text}");
}

#[test]
fn verdict_words_match_the_answer_file() {
    for v in Verdict::ALL {
        assert_eq!(Verdict::parse(v.as_str()), Some(v));
        assert_eq!(
            serde_json::to_value(v).unwrap(),
            serde_json::json!(v.as_str())
        );
    }
    assert_eq!(Verdict::parse("maybe"), None);
}

/// 做法的（代號, 判斷, 退回哪格）。
fn keys(choices: &[Choice]) -> Vec<(String, Verdict, Option<String>)> {
    choices
        .iter()
        .map(|c| (c.key.clone(), c.verdict, c.back_to.clone()))
        .collect()
}

#[test]
fn unsure_always_offers_keeping_the_old_version() {
    // AI 只列了換的做法：程式補 old；代號 old 已經被用掉就換 old2。
    for (taken, want) in [("a", "old"), ("old", "old2")] {
        let c = run_check(serde_json::json!([
            {"job": 1, "verdict": "unsure", "reason": "不確定", "choices": [
                {"key": taken, "verdict": "move_on", "text": "接著走"},
                {"key": "z", "verdict": "move_back", "back_to": "look", "text": "退回看"}]},
            item(2, "keep_old", None)
        ]));
        let judged = c.items[0].1.as_ref().unwrap();
        let got = keys(&judged.choices);
        assert_eq!(got.len(), 3, "{got:?}");
        assert_eq!(
            got[2],
            (want.to_string(), Verdict::KeepOld, None),
            "代號 {taken} 被用掉時"
        );
        assert_eq!(judged.choices[2].text, KEEP_OLD_TEXT);
    }
    // 列了照舊就不補。
    let c = run_check(serde_json::json!([
        {"job": 1, "verdict": "unsure", "reason": "不確定", "choices": [
            {"key": "a", "verdict": "move_on", "text": "接著走"},
            {"key": "b", "verdict": "keep_old", "text": "照舊"}]},
        item(2, "keep_old", None)
    ]));
    assert_eq!(c.items[0].1.as_ref().unwrap().choices.len(), 2);
}

#[test]
fn an_item_turned_unsure_by_the_program_offers_every_way_plus_keeping_old() {
    let c = case();
    let l = listed(&c);
    let bad = serde_json::json!({"items": [item(1, "move_back", Some("nope")), item(2, "move_back", Some("nope"))]})
        .to_string();
    let Settled::Pass { items, .. } =
        settle(check(&l, Some(&bad)), &BTreeMap::from([(1, 1), (2, 1)]), &l)
    else {
        panic!("第二次不過要改成拿不準");
    };
    for (n, (job, judged, _)) in items.iter().enumerate() {
        let state = if n == 0 { &c.at_look } else { &c.at_final };
        let mut want: Vec<(String, Verdict, Option<String>)> = ways(state, &c.old, &c.new)
            .into_iter()
            .zip(1..)
            .map(|(w, k): (Way, u32)| match w {
                Way::MoveOn => (k.to_string(), Verdict::MoveOn, None),
                Way::MoveBack(to) => (k.to_string(), Verdict::MoveBack, Some(to)),
            })
            .collect();
        assert!(!want.is_empty(), "工作 {job} 至少有一個換法做得到");
        want.push(("old".to_string(), Verdict::KeepOld, None));
        assert_eq!(keys(&judged.choices), want, "工作 {job}");
    }
    // 存成 JSON 之後照代號找得回來；沒有這個代號、讀不懂都是沒有。
    let text = serde_json::to_string(&items[0].1.choices).unwrap();
    assert_eq!(
        choice(Some(&text), "old").unwrap().verdict,
        Verdict::KeepOld
    );
    assert_eq!(choice(Some(&text), "x"), None);
    assert_eq!(choice(Some("不是 JSON"), "old"), None);
    assert_eq!(choice(None, "old"), None);
}

fn ended(job: i64, ended: Ended, old: &str, new: Option<&str>, reason: &str) -> NoticeItem {
    NoticeItem {
        job,
        title: format!("工作{job}"),
        ended,
        old_cell: Some(old.to_string()),
        new_cell: new.map(str::to_string),
        reason: Some(reason.to_string()),
        picked_by_editor: false,
    }
}

#[test]
fn the_notice_counts_groups_and_tells_how_to_switch_back() {
    let items = [
        ended(
            418,
            Ended::Applied,
            "實作",
            Some("實作"),
            "格子沒變，直接接著做",
        ),
        ended(
            422,
            Ended::Applied,
            "寫計畫",
            Some("先跑檢查"),
            "退回這格重做。",
        ),
        ended(430, Ended::Kept, "合併", None, "照舊版做完比較快"),
        ended(431, Ended::KeptByYou, "審程式", None, ""),
        ended(432, Ended::Running { again: true }, "實作", None, ""),
    ];
    let skipped = [NoticeSkip {
        job: 423,
        title: "每週備份檢查".to_string(),
        raw: "凍結的步驟表讀不回來：指紋對不上".to_string(),
    }];
    let n = notice(&NoticeOf {
        table: "code-change",
        short: "改一段程式",
        to: 6,
        summary: Some("審查計畫前先跑一次檢查。"),
        upgrade: 41,
        items: &items,
        skipped: &skipped,
        looked: Looked::No,
    });
    assert_eq!(
        n.title,
        "步驟表「改一段程式」第 6 版換好了：2 件換過去、3 件照舊版、1 件讀不出來、跳過"
    );
    assert_eq!(
        n.gist,
        "審查計畫前先跑一次檢查。這次 AI 判完直接換、沒停下等你；換錯了，還沒做完也還沒合併的可以換回。"
    );
    for want in [
        "步驟表「改一段程式」（code-change）換到第 6 版\n改了什麼：審查計畫前先跑一次檢查。（AI 寫）",
        "換到新版的 2 件\n- #418 工作418：舊版「實作」→ 新版「實作」。格子沒變，直接接著做。\n- #422 工作422：舊版「寫計畫」→ 新版「先跑檢查」。退回這格重做。",
        "照舊版做完的 1 件\n- #430 工作430：停在「合併」。照舊版做完比較快。",
        "你在核准前留在舊版的 1 件\n- #431 工作431：停在「審程式」。",
        "列出時 AI 正在做、沒判的 1 件\n- #432 工作432：停在「實作」。等它停下再判一輪。",
        "這次沒換、讀不出來的 1 件\n- #423 每週備份檢查：存的狀態讀不回來（原文：凍結的步驟表讀不回來：指紋對不上）。照舊不動，修好後下次改版再判。",
    ] {
        assert!(n.body.contains(want), "沒有「{want}」：\n{}", n.body);
    }
    assert!(n.body.ends_with(
        "換錯了要換回舊版：在終端機打 foreman upgrade show 41（41 是這次改版工作的編號），\
         換過去、還沒做完也還沒合併的每件後面都印著換回那一行指令，照抄就好。"
    ));

    // 沒換任何一件：標題不說「換好了」，不教怎麼換回；沒有 AI 寫的一句就不寫那行。
    let n = notice(&NoticeOf {
        table: "code-change",
        short: "改一段程式",
        to: 7,
        summary: None,
        upgrade: 42,
        items: &[],
        skipped: &skipped,
        looked: Looked::No,
    });
    assert_eq!(
        n.title,
        "步驟表「改一段程式」第 7 版看過了，沒有換的：1 件讀不出來、跳過"
    );
    assert!(!n.body.contains("改了什麼"), "{}", n.body);
    assert!(!n.body.contains("foreman upgrade show"), "{}", n.body);
}

/// 編輯器裡的 AI 替使用者看過的那次：開頭與重點句說是誰看的；留在舊版的是它選的，就多教一句怎麼換過去。
#[test]
fn the_notice_of_an_upgrade_the_editor_ai_looked_at_says_so() {
    let item = |ended, by_editor| NoticeItem {
        job: 12,
        title: "補測試".to_string(),
        ended,
        old_cell: Some("實作".to_string()),
        new_cell: (ended == Ended::Applied).then(|| "實作".to_string()),
        reason: Some(picked_words("照舊版做完", by_editor)),
        picked_by_editor: by_editor,
    };
    let of = |item: NoticeItem, looked| {
        notice(&NoticeOf {
            table: "small-fix",
            short: "小修",
            to: 5,
            summary: None,
            upgrade: 13,
            items: &[item],
            skipped: &[],
            looked,
        })
    };
    let (stopped, straight) = (
        "這次停下過，由編輯器裡的 AI 替你看過才換，換完寫這則通知。",
        "這次沒有 AI 拿不準的，判完直接換，換完寫這則通知。",
    );
    let other = "不同意留在舊版、那件也還沒做完的：一樣打 foreman upgrade show 13，照抄那件後面的指令換過去。";

    // 一件都沒換過去，那件是代選照舊版的。
    let n = of(item(Ended::Kept, true), Looked::Editor);
    assert_eq!(
        n.gist,
        "編輯器裡的 AI 替你看過，這次沒有換過去的；詳情看全文。"
    );
    assert!(
        n.body.contains(stopped) && !n.body.contains(straight),
        "{}",
        n.body
    );
    assert!(
        n.body
            .contains("AI 拿不準，編輯器裡的 AI 替你選了「照舊版做完」"),
        "{}",
        n.body
    );
    assert!(n.body.trim_end().ends_with(other), "{}", n.body);

    // 有換過去的；沒有代選留在舊版的就不教那句。
    let n = of(item(Ended::Applied, true), Looked::Editor);
    assert_eq!(
        n.gist,
        "編輯器裡的 AI 替你看過才換；換錯了，還沒做完也還沒合併的可以換回。"
    );
    assert!(!n.body.contains("不同意留在舊版"), "{}", n.body);

    // 沒停下過的；留在舊版的不是代選的，也不教那句。
    let n = of(item(Ended::Kept, false), Looked::No);
    assert_eq!(n.gist, "這次沒停下等你，也沒有換過去的；詳情看全文。");
    assert!(
        n.body.contains(straight) && !n.body.contains(stopped),
        "{}",
        n.body
    );
    assert!(!n.body.contains("不同意留在舊版"), "{}", n.body);

    // 使用者自己退回過的，一件都沒換過去。
    let n = of(item(Ended::Kept, false), Looked::You);
    assert_eq!(n.gist, "你退回後 AI 重判，這次沒有換過去的；詳情看全文。");
}
