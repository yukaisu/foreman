//! 審查的 AI 把使用者說過的話分類（`worker/sort.rs`）：漏了、指錯、拿更早的話改都看得出來；請它補一次，
//! 補過還漏就停在這一格，不算不過（算不過會退回去把沒錯的程式重做一輪）。
//!
//! 邊界：規矩那幾例直接叫函式；補一次那幾例是真的工人配假 AI。存進資料檔的在 `store_still_talking`。
#![allow(clippy::unwrap_used, clippy::expect_used)]

mod worker_common;

use foreman::store::sorted::{Reviewed, SortedItem, ToSort};
use foreman::worker::message::{FormSaid, Order, Outcome};
use foreman::worker::sort::{gaps, keep_last, rows, still_short};
use serde_json::{Value, json};
use worker_common::{fake_ai, order, prepared, run_worker, temp_dir};

/// 分好的：S2 還在談（第 10 分說的）、S3 已經懂、S4 定了。
/// 要分的：1 我再想想、2 字大一點、3〔可以不分〕謝謝、4〔可以不分〕就排後面吧、5 再想想（短、要分）。
fn asked() -> Order {
    let mut o = order("審", fake_ai());
    let item = |n, kind: &str, at| SortedItem {
        n,
        kind: kind.to_string(),
        gist: format!("第 {n} 條"),
        quote: "原話".to_string(),
        said_at: at,
    };
    o.sorted = vec![
        item(2, "talking", 10),
        item(3, "known", 5),
        item(4, "settled", 25),
    ];
    let word = |no, text: &str, at, optional| ToSort {
        no,
        src: format!("chat:{no}#1"),
        text: text.to_string(),
        at,
        optional,
    };
    o.to_sort = vec![
        word(1, "沒貨的要不要排後面我再想想", 20, false),
        word(2, "字可以再大一點", 30, false),
        word(3, "謝謝", 40, true),
        word(4, "就排後面吧", 50, true),
        word(5, "再想想", 50, false),
    ];
    o.code = Some("C1024".to_string());
    o
}

fn form(list: Value) -> FormSaid {
    let (form, bad) = FormSaid::read(Some(&json!({ "said_sorted": list })));
    assert!(bad.is_empty(), "審查的其他部分照收：{bad:?}");
    form
}

fn says(order: &Order, list: &Value) -> Vec<String> {
    let all = gaps(order, &form(list.clone()));
    all.into_iter().map(|g| g.say).collect()
}

/// 其他句都分好了，只看 `list` 這幾筆。
fn with_rest(list: &[Value]) -> Vec<Value> {
    let mut all = list.to_vec();
    let told = |n: u64| {
        let has =
            |r: &Value| (r["words"].as_array().unwrap().iter()).any(|w| w.as_u64() == Some(n));
        list.iter().any(has)
    };
    let rest: Vec<u64> = [1, 2, 5].into_iter().filter(|n| !told(*n)).collect();
    if !rest.is_empty() {
        all.push(json!({"words": rest, "kind": "casual"}));
    }
    all
}

#[test]
fn every_sentence_that_must_be_sorted_is_asked_for() {
    let o = asked();
    let all = json!([{"words": [1, 2, 5], "kind": "casual"}]);
    assert_eq!(says(&o, &all), Vec::<String>::new());
    let one = json!([{"words": [1], "kind": "talking", "gist": "沒貨的排哪"}]);
    assert_eq!(says(&o, &one), ["第 2 句沒分", "第 5 句沒分"]);
    let none = gaps(&o, &FormSaid::default());
    assert_eq!(none.len(), 3, "可以不分的不算漏");
    // 沒有要分的：交什麼都不管。
    let mut quiet = asked();
    quiet.to_sort.clear();
    assert!(says(&quiet, &json!([{"words": [9], "kind": "dropped"}])).is_empty());
}

#[test]
fn a_row_that_breaks_a_rule_is_named() {
    let o = asked();
    let gist = |n: usize| "字".repeat(n);
    let talk = json!({"words": [1], "kind": "talking", "gist": "沒貨的排哪"});
    // （這幾筆, 說哪裡不對；空的是沒問題）
    for (list, want) in [
        (
            vec![json!({"words": [9], "kind": "casual"})],
            "題目裡沒有這一句",
        ),
        (vec![json!({"words": [], "kind": "casual"})], "沒寫是第幾句"),
        (vec![json!({"words": [2], "kind": "settled"})], "要寫 gist"),
        (
            vec![json!({"words": [2], "kind": "settled", "gist": " "})],
            "gist 是空的",
        ),
        (
            vec![json!({"words": [2], "kind": "settled", "gist": gist(60)})],
            "",
        ),
        (
            vec![json!({"words": [2], "kind": "settled", "gist": gist(61)})],
            "現在 61 字",
        ),
        (
            vec![json!({"words": [2], "kind": "dropped", "gist": "字"})],
            "哪一條不要了",
        ),
        // 短句看不出他答應了什麼。
        (
            vec![json!({"words": [5], "kind": "settled", "gist": "排後面"})],
            "太短",
        ),
        (
            vec![json!({"words": [5], "kind": "talking", "gist": "排哪"})],
            "",
        ),
        // 改分好的：要引更晚的話。
        (
            vec![json!({"words": [1], "kind": "settled", "change": 2})],
            "",
        ),
        (
            vec![json!({"words": [4], "kind": "settled", "change": 2})],
            "",
        ),
        (
            vec![json!({"words": [1], "kind": "talking", "gist": "又要想", "change": 4})],
            "不比 S4",
        ),
        (
            vec![json!({"words": [1, 2], "kind": "talking", "gist": "又要想", "change": 4})],
            "不比 S4",
        ),
        (
            vec![json!({"words": [2], "kind": "settled", "change": 3})],
            "S3 是已經懂",
        ),
        (
            vec![json!({"words": [2], "kind": "dropped", "change": 3})],
            "",
        ),
        (
            vec![json!({"words": [2], "kind": "deep", "change": 2})],
            "不能改成要講透",
        ),
        (
            vec![json!({"words": [2], "kind": "casual", "change": 2})],
            "不能拿來改 S2",
        ),
        (
            vec![json!({"words": [2], "kind": "talking", "change": 2})],
            "本來就是還在談；要換內容就寫 gist",
        ),
        (
            vec![json!({"words": [2], "kind": "settled", "change": 8})],
            "S8",
        ),
        (
            vec![
                talk.clone(),
                json!({"words": [2], "kind": "settled", "change": 2, "change_row": 1}),
            ],
            "只能填一個",
        ),
        // 改這一份裡前面那筆還在談。
        (
            vec![
                talk.clone(),
                json!({"words": [4], "kind": "settled", "change_row": 1}),
            ],
            "",
        ),
        (
            vec![
                talk.clone(),
                json!({"words": [4], "kind": "known", "change_row": 1}),
            ],
            "只能填定了",
        ),
        (
            vec![json!({"words": [4], "kind": "settled", "change_row": 1})],
            "排在它前面",
        ),
        (
            vec![
                json!({"words": [1], "kind": "settled", "gist": "排後面"}),
                json!({"words": [4], "kind": "settled", "change_row": 1}),
            ],
            "要是開一條還在談",
        ),
        (
            vec![
                json!({"words": [3], "kind": "casual"}),
                json!({"words": [4], "kind": "settled", "change_row": 1}),
            ],
            "要是開一條還在談",
        ),
        (
            vec![
                json!({"words": [2], "kind": "talking", "gist": "字多大"}),
                json!({"words": [1], "kind": "settled", "change_row": 1}),
            ],
            "全部比它改的那一筆引的晚",
        ),
        // 他先說定、又說再想想：後一筆拿比較早的話改，會停在定了。
        (
            vec![
                json!({"words": [5], "kind": "talking", "gist": "又要想", "change": 2}),
                json!({"words": [2], "kind": "settled", "change": 2}),
            ],
            "全部比它改的那一筆引的晚",
        ),
    ] {
        let all = with_rest(&list);
        let got = says(&o, &json!(all));
        if want.is_empty() {
            assert!(got.is_empty(), "{list:?}：{got:?}");
        } else {
            assert!(got.len() == 1 && got[0].contains(want), "{list:?}：{got:?}");
        }
    }
}

fn kept(order: &Order, list: &[Value]) -> Vec<(Vec<String>, String, Option<String>)> {
    let one = |r: Reviewed| {
        let words = r.words.into_iter().map(|w| w.src).collect();
        (words, r.kind, r.gist)
    };
    let all = rows(order, &form(json!(list)));
    all.into_iter().map(one).collect()
}

#[test]
fn what_may_be_skipped_is_not_stored_and_does_not_shift_the_rows() {
    let o = asked();
    let thanks = json!({"words": [3], "kind": "casual"});
    let talk = json!({"words": [1], "kind": "talking", "gist": "沒貨的排哪"});
    let then = json!({"words": [4], "kind": "settled", "change_row": 2});
    let all = with_rest(&[thanks, talk, then]);
    let got = rows(&o, &form(json!(all)));
    let from: Vec<Option<usize>> = got.iter().map(|r| r.from).collect();
    assert_eq!(from, [None, Some(0), None], "照原來的位置算，謝謝那筆不存");
    // 可以不分的填還在談照收；沒寫白話就拿原話。
    let got = kept(&o, &with_rest(&[json!({"words": [4], "kind": "talking"})]));
    let gist = Some("就排後面吧".to_string());
    assert_eq!(
        got[0],
        (vec!["chat:4#1".to_string()], "talking".to_string(), gist)
    );
    // 一句講兩件事，兩筆都留；好幾句講同一件事是一筆。
    let two = |g: &str| json!({"words": [1, 2], "kind": "talking", "gist": g});
    let got = kept(&o, &with_rest(&[two("排哪"), two("字多大")]));
    assert_eq!((got.len(), got[0].0.len()), (3, 2));
    // 沒分齊的整份不留。
    assert!(kept(&o, &[json!({"words": [1], "kind": "casual"})]).is_empty());
}

#[test]
fn a_row_nobody_can_read_asks_for_the_whole_list_again() {
    let o = asked();
    let list = json!([{"words": [1, 2, 5], "kind": "casual"}, {"words": [1], "kind": "maybe"}]);
    let got = says(&o, &list);
    assert!(
        got.len() == 1 && got[0].contains("第 2 筆的 kind 不認得"),
        "{got:?}"
    );
    assert!(form(list).said_sorted.is_none(), "不能只丟那一筆");
}

#[test]
fn the_second_round_replaces_the_list_only_when_it_gives_one() {
    let good = json!([{"words": [1, 2, 5], "kind": "casual"}]);
    let part = json!([{"words": [1], "kind": "casual"}]);
    let bad = json!([{"words": [1], "kind": "maybe"}]);
    let read = |v: &Value| match v {
        Value::Null => FormSaid::default(),
        v => form(v.clone()),
    };
    let must = asked();
    let mut skip = asked();
    skip.to_sort.retain(|s| s.optional);
    // （題目, 上一輪, 這一輪, 這一輪是為分類補的, 留哪一輪的）
    for (o, before, now, fixing, first) in [
        (&must, &good, &Value::Null, false, true),
        (&must, &good, &json!([]), false, true),
        (&must, &good, &bad, true, true),
        (&must, &part, &good, true, false),
        (&must, &good, &part, true, false),
        (&must, &bad, &Value::Null, true, true),
        (&must, &bad, &json!([]), true, true),
        // 全部可以不分：為它補時交空的，是收回填錯的。
        (&skip, &bad, &json!([]), true, false),
        (&skip, &good, &json!([]), false, true),
    ] {
        let (mut old, mut new) = (read(before), read(now));
        let want = if first { old.clone() } else { new.clone() };
        keep_last(&mut new, &mut old, o, fixing);
        assert_eq!(new, want, "{before} 之後 {now}");
    }
}

#[test]
fn the_reason_names_the_sentences_and_both_ways_out() {
    let mut o = asked();
    let left = gaps(&o, &form(json!([{"words": [1, 5], "kind": "casual"}])));
    assert_eq!(
        still_short(&left, &o, true),
        "請 AI 補過一次，你說過的話還有 1 句沒分：「字可以再大一點」。按〔重試〕再審一次，\
         或在編輯器打「接手 C1024」自己分，分好再按〔重試〕"
    );
    let long = "很".repeat(41);
    for no in 6..=8 {
        let text = long.clone();
        let src = format!("chat:{no}#1");
        let (at, optional) = (60, false);
        o.to_sort.push(ToSort {
            no,
            src,
            text,
            at,
            optional,
        });
    }
    let why = still_short(&gaps(&o, &FormSaid::default()), &o, false);
    assert!(
        why.contains("還有 6 句沒分") && why.contains("」等。"),
        "{why}"
    );
    assert!(!why.contains(&long), "太長的截短");
}

/// 起一個工人：第一輪交 `first`，補的那一輪交 `second`；回結果、請它補了什麼、起了幾次 AI。
fn two_rounds(name: &str, first: &Value, second: &Value) -> (Outcome, Vec<String>, FormSaid) {
    rounds(name, &turn(first), &turn(second))
}

fn turn(list: &Value) -> String {
    format!("fake: form {}", json!({ "said_sorted": list }))
}

fn rounds(name: &str, first: &str, second: &str) -> (Outcome, Vec<String>, FormSaid) {
    rounds_of(asked(), name, first, second)
}

fn rounds_of(
    mut o: Order,
    name: &str,
    first: &str,
    second: &str,
) -> (Outcome, Vec<String>, FormSaid) {
    let at = temp_dir(&format!("{name}-turns")).join("turns.txt");
    std::fs::write(&at, format!("{first}\n---\n{second}\n")).unwrap();
    o.ai.argv
        .extend(["--turns".to_string(), at.display().to_string()]);
    let dir = prepared(name, &o);
    run_worker(&dir);
    let done = foreman::worker::message::read_finish(&dir)
        .unwrap()
        .unwrap();
    (done.outcome, done.again, done.form.unwrap_or_default())
}

#[test]
fn the_ai_is_asked_once_more_and_then_the_step_stops() {
    let good = json!([{"words": [1, 2, 5], "kind": "casual"}]);
    let part = json!([{"words": [1, 5], "kind": "casual"}]);
    let passed = |o: &Outcome| matches!(o, Outcome::Passed { .. });
    let (o, again, form) = two_rounds("sort-asked", &part, &good);
    assert!(passed(&o), "{o:?}");
    assert!(again.concat().contains("第 2 句沒分"), "{again:?}");
    assert_eq!(form.said_sorted.unwrap()[0].words, [1, 2, 5]);
    let (o, again, _) = two_rounds("sort-fine", &good, &part);
    assert!(
        passed(&o) && again.is_empty(),
        "分齊了不多問：{o:?} {again:?}"
    );
    // 第一輪別的欄讀不懂、又漏一句：補正只有這一輪，兩樣一起講。
    let turns = "fake: form {\"said_sorted\": [{\"words\": [1, 5], \"kind\": \"casual\"}], \
         \"texts\": [{\"kind\": \"nope\", \"body\": \"x\"}]}";
    let (o, again, _) = rounds("sort-unread", turns, &turn(&good));
    let again = again.concat();
    assert!(passed(&o), "{o:?}");
    assert!(
        again.contains("第 2 句沒分") && again.contains("讀不懂"),
        "{again}"
    );
    // 補過還漏：停在這一格。變成 `Failed` 的話，會照 `on_fail` 退回去重寫程式。
    let (o, ..) = two_rounds("sort-short", &part, &part);
    let Outcome::Broken { reason } = o else {
        panic!("{o:?}");
    };
    assert!(
        reason.starts_with("請 AI 補過一次，你說過的話還有 1 句沒分"),
        "{reason}"
    );
}

/// 要分的全部可以不分、AI 卻填錯：補正的題目要教它交空的清單才收得回。整欄拿掉會沿用填錯的那份。
#[test]
fn taking_it_all_back_is_an_empty_list() {
    const FIX: &str = "你交的 said_sorted";
    const BACK: &str = "said_sorted 交空的清單 []，不要整欄拿掉";
    let wrong = turn(&json!([{"words": [3], "kind": "maybe"}]));
    let empty = turn(&json!([]));
    // 假 AI 不留題目：前面夾一層，把每一輪收到的那行抄一份再照樣交給它。
    let asked_of = |mut o: Order, name: &str| {
        let kept = temp_dir(&format!("{name}-kept")).join("prompts.txt");
        let tee =
            r#"IFS= read -r l; printf '%s\n' "$l" >> "$0"; { printf '%s\n' "$l"; cat; } | "$@""#;
        let mut argv = ["/bin/sh", "-c", tee].map(String::from).to_vec();
        argv.push(kept.display().to_string());
        argv.append(&mut o.ai.argv);
        o.ai.argv = argv;
        let (outcome, _, form) = rounds_of(o, name, &wrong, &empty);
        (outcome, std::fs::read_to_string(kept).unwrap(), form)
    };
    let mut skip = asked();
    skip.to_sort.retain(|s| s.optional);
    let (outcome, prompts, form) = asked_of(skip, "sort-back");
    assert!(matches!(outcome, Outcome::Passed { .. }), "{outcome:?}");
    assert!(prompts.contains(FIX) && prompts.contains(BACK), "{prompts}");
    assert_eq!(form.said_sorted.map(|l| l.len()), Some(0));
    // 有一定要分的：交空的不算收回，不能這樣教。
    let (_, prompts, _) = asked_of(asked(), "sort-no-back");
    assert!(
        prompts.contains(FIX) && !prompts.contains(BACK),
        "{prompts}"
    );
}
