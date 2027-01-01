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
                talk,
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

/// 最後一格要交代的：S4 還沒交代（第 25 分說的，最後一列是第 7 列）；主線有「庫存」（第 100 分定的），以前有過「舊主題」。
fn settling() -> Order {
    let mut o = asked();
    let topic = |t: &str| foreman::store::topic_key(t);
    o.brief = Some(
        serde_json::from_value(json!({
            "title": "搜尋結果加上庫存",
            "settle": {
                "line": "店內找書",
                "left": [{"n": 4, "gist": "第 4 條", "quote": "原話", "at": 25, "seq": 7}],
                "topics": [{"topic": "庫存", "key": topic("庫存"), "at": 100, "shown": "只顯示有或沒有（12/20，C9）"}],
                "past": [topic("舊主題")],
            }
        }))
        .unwrap(),
    );
    o
}

fn settle_says(order: &Order, sorted: &[Value], settled: Value) -> Vec<String> {
    let all = json!({ "said_sorted": with_rest(sorted), "settled": settled });
    let (form, bad) = FormSaid::read(Some(&all));
    assert!(bad.is_empty(), "{bad:?}");
    foreman::worker::settle::gaps(order, &form)
}

/// 還沒交代的、這次分成定了的，每條都要交代、只能一次；沒有要交代的不用交。
#[test]
fn settle_at_end_each_settled_one_is_told_exactly_once() {
    let o = settling();
    let new = [json!({"words": [2], "kind": "settled", "gist": "字大一點"})];
    let here =
        |said: Value, rows: Value| json!({"said": said, "rows": rows, "only_here": "只有這次"});
    assert_eq!(
        settle_says(&o, &new, Value::Null),
        ["沒交 settled：S4、said_sorted 第 1 筆 要交代"]
    );
    assert_eq!(
        settle_says(&o, &new, json!([here(json!([4]), json!([]))])),
        ["said_sorted 第 1 筆 沒交代"]
    );
    assert!(settle_says(&o, &new, json!([here(json!([4]), json!([1]))])).is_empty());
    assert_eq!(
        settle_says(
            &o,
            &new,
            json!([here(json!([4]), json!([1])), here(json!([4]), json!([]))])
        ),
        ["settled 第 2 行：S4 在第 1 行交代過了，一條只交代一次"]
    );
    // 同一行重複引同一條（兩次 S4，或 S4 加改 S4 的那一筆）照收：存的時候會去重，指回同一行看不懂。
    assert!(settle_says(&o, &new, json!([here(json!([4, 4]), json!([1]))])).is_empty());
    let change = [json!({"words": [2], "kind": "settled", "change": 4, "gist": "字大一點"})];
    assert!(settle_says(&o, &change, json!([here(json!([4]), json!([1]))])).is_empty());
    // 沒有還沒交代的、這次也沒分出定了的：不交不算漏。
    let mut none = asked();
    none.brief = serde_json::from_value(json!({"title": "t", "settle": {}})).unwrap();
    assert!(settle_says(&none, &[], Value::Null).is_empty());
}

/// 這次改成不是定了的不用交代、引了不收；已經有去處的（不在要交代那幾條裡）也不收。
#[test]
fn settle_at_end_what_is_no_longer_settled_is_not_cited() {
    let o = settling();
    let back = [json!({"words": [2], "kind": "talking", "change": 4, "gist": "字再想想"})];
    assert!(settle_says(&o, &back, Value::Null).is_empty());
    let cite = |n: i64| json!([{"said": [n], "only_here": "只有這次"}]);
    assert_eq!(
        settle_says(&o, &back, cite(4)),
        ["settled 第 1 行：S4 這次改成還在談，不用交代，從這一行拿掉"]
    );
    let told = settle_says(&o, &[], cite(2));
    assert!(told[0].contains("S2 不在要交代的那幾條裡"), "{told:?}");
}

/// 同主題、換掉、早晚跟 store 同一支判；同一份兩行同主題不收。
#[test]
fn settle_at_end_topics_are_judged_like_the_store() {
    let o = settling();
    let main = |topic: &str, replace: bool| json!([{"said": [4], "topic": topic, "body": "只顯示有或沒有", "replace": replace}]);
    let said = settle_says(&o, &[], main("庫存", false));
    assert!(
        said[0].contains("主線已經有「庫存」") && said[0].contains("replace: true"),
        "{said:?}"
    );
    let said = settle_says(&o, &[], main("庫存", true));
    assert!(
        said[0].contains("比這幾條晚說"),
        "S4 第 25 分說的，不能換掉第 100 分的：{said:?}"
    );
    let said = settle_says(&o, &[], main("新的", true));
    assert!(said[0].contains("沒有「新的」這個主題"), "{said:?}");
    assert!(
        settle_says(&o, &[], main("舊主題", true)).is_empty(),
        "以前有過就能寫換掉"
    );
    assert!(settle_says(&o, &[], main("新的", false)).is_empty());
    let new = [json!({"words": [2], "kind": "settled", "gist": "字大一點"})];
    let twice = json!([
        {"said": [4], "topic": "甲", "body": "一"},
        {"rows": [1], "topic": "甲 ", "body": "二"},
    ]);
    assert_eq!(
        settle_says(&o, &new, twice),
        ["settled 第 2 行：跟第 1 行是同一個主題，寫成同一行"]
    );
}

/// 分類有錯（漏分一句）時，不靠分類也查得出的錯先一起講：補正只有一輪，等分類補好再講就沒機會了。
#[test]
fn settle_at_end_shape_errors_come_with_a_sort_error() {
    let o = settling();
    let short = [json!({"words": [1, 2], "kind": "casual"})];
    let all = json!({"said_sorted": short, "settled": [
        {"said": [4], "topic": "甲", "body": "一"},
        {"said": [9], "topic": "甲 ", "body": "二"},
        {"only_here": "x"},
    ]});
    let (form, bad) = FormSaid::read(Some(&all));
    assert!(bad.is_empty(), "{bad:?}");
    assert!(
        !foreman::worker::sort::gaps(&o, &form).is_empty(),
        "分類沒錯，測不到"
    );
    assert_eq!(
        foreman::worker::settle::gaps(&o, &form),
        [
            "settled 第 2 行：跟第 1 行是同一個主題，寫成同一行",
            "settled 第 3 行：要寫交代的是哪幾條（said 寫 S 編號，這次新分的寫 rows）",
        ],
        "S9 不在要交代的那幾條裡要靠分類判，這時先不講"
    );
    // 分類沒錯時兩種一起講，照行號排：停下時只列前幾處，不因哪一道先查而換掉。
    let said = settle_says(
        &o,
        &[],
        json!([{"said": [9], "only_here": "x"}, {"only_here": "y"}, {"said": [4], "only_here": "z"}]),
    );
    assert!(
        said[0].starts_with("settled 第 1 行：S9 不在要交代的那幾條裡"),
        "{said:?}"
    );
    assert!(
        said[1].starts_with("settled 第 2 行：要寫交代的是哪幾條"),
        "{said:?}"
    );
    assert_eq!(said.len(), 2, "{said:?}");
}

/// 引到不會存成一條的筆（全是〔可以不分〕的）要拿掉；用 change_row 串起來的兩筆算同一條，只能引一次。
#[test]
fn settle_at_end_skipped_rows_and_chains() {
    let o = settling();
    let skipped = [json!({"words": [3], "kind": "settled", "gist": "謝謝"})];
    let said = settle_says(
        &o,
        &skipped,
        json!([{"said": [4], "rows": [1], "only_here": "x"}]),
    );
    assert!(said[0].contains("第 1 筆沒有存成一條"), "{said:?}");
    assert!(settle_says(&o, &skipped, json!([{"said": [4], "only_here": "x"}])).is_empty());
    let chain = [
        json!({"words": [1], "kind": "talking", "gist": "沒貨的排哪"}),
        json!({"words": [4], "kind": "settled", "change_row": 1}),
    ];
    let twice =
        json!([{"said": [4], "rows": [1], "only_here": "x"}, {"rows": [2], "only_here": "y"}]);
    assert_eq!(
        settle_says(&o, &chain, twice),
        ["settled 第 2 行：said_sorted 第 1 筆 在第 1 行交代過了，一條只交代一次"]
    );
    assert!(
        settle_says(
            &o,
            &chain,
            json!([{"said": [4], "rows": [2], "only_here": "x"}])
        )
        .is_empty()
    );
}

/// 補正那一輪重交了分類、沒重交去處：舊的去處不沿用（rows 可能已經指到別筆）；兩樣都沒重交才沿用。
#[test]
fn settle_at_end_a_new_sort_needs_a_new_settled() {
    let o = settling();
    let read = |v: Value| FormSaid::read(Some(&v)).0;
    let sorted = with_rest(&[]);
    let first =
        || read(json!({"said_sorted": sorted, "settled": [{"said": [4], "only_here": "x"}]}));
    let mut again = read(json!({"said_sorted": sorted}));
    keep_last(&mut again, &mut first(), &o, true);
    assert_eq!(again.settled, None);
    assert!(foreman::worker::settle::gaps(&o, &again)[0].contains("沒交 settled"));
    let mut quiet = read(json!({}));
    keep_last(&mut quiet, &mut first(), &o, false);
    assert_eq!(quiet.settled, first().settled);
    let mut both =
        read(json!({"said_sorted": sorted, "settled": [{"said": [4], "only_here": "y"}]}));
    keep_last(&mut both, &mut first(), &o, true);
    assert_eq!(both.settled.unwrap()[0].only_here.as_deref(), Some("y"));
}

/// 換成存檔用的：引的筆換成存的那份的位置（前面丟掉的筆不算），S 帶派工單記的最後一列。
#[test]
fn settle_at_end_rows_follow_the_stored_places() {
    let o = settling();
    let list = [
        json!({"words": [3], "kind": "casual"}),
        json!({"words": [2], "kind": "settled", "gist": "字大一點"}),
    ];
    let all = json!({"said_sorted": with_rest(&list), "settled": [{"said": [4], "rows": [2], "only_here": "x"}]});
    let form = FormSaid::read(Some(&all)).0;
    let (_, place) = foreman::worker::sort::placed(&o, &form);
    let gave = foreman::worker::settle::gave(&o, &form, &place);
    assert_eq!(gave.len(), 1);
    assert_eq!(gave[0].said, [(4, 7)]);
    assert_eq!(gave[0].rows, [0], "第 1 筆當沒交，第 2 筆存成第 0 筆");
}

/// 真的工人配假 AI：沒交代就請它補一次，補好照收；補過還沒交停在這一格（不算不過），說得出是哪一條。
#[test]
fn settle_at_end_the_ai_is_asked_once_more_and_then_the_step_stops() {
    let sorted = with_rest(&[]);
    let turn = |settled: Value| {
        let form = json!({"said_sorted": sorted, "settled": settled});
        format!("fake: form {form}")
    };
    let good = turn(json!([{"said": [4], "only_here": "只有這次"}]));
    let silent = turn(Value::Null);
    let (o, again, form) = rounds_of(settling(), "settle-asked", &silent, &good);
    assert!(matches!(o, Outcome::Passed { .. }), "{o:?}");
    assert!(
        again.concat().contains("沒交 settled：S4 要交代"),
        "{again:?}"
    );
    assert_eq!(form.settled.map(|l| l.len()), Some(1));
    let (o, again, _) = rounds_of(settling(), "settle-fine", &good, &silent);
    assert!(
        matches!(o, Outcome::Passed { .. }) && again.is_empty(),
        "交代齊了不多問：{o:?} {again:?}"
    );
    let (o, ..) = rounds_of(settling(), "settle-short", &silent, &silent);
    let Outcome::Broken { reason } = o else {
        panic!("{o:?}");
    };
    assert!(
        reason
            .starts_with("請 AI 補過一次，談定的事交代得還是不對（1 處）：沒交 settled：S4 要交代"),
        "{reason}"
    );
}
