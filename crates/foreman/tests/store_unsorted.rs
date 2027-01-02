//! 他在〔對話〕說的、AI 讀過卻沒有人分過談定了沒的，不能沒講一聲就合進去（`store/sorted.rs` 的 `unsorted_read`）。
//! 審查的 AI 會分，走到這裡的多半是表裡沒有審查那格，或那格被條件跳過。
//!
//! 會合進去的路一條一例：按〔合併〕、停在合併那格重試（網頁與指令）、〔做到好〕、解完衝突照先前的同意、〔檢查過了就自己合〕。
//! 沒有合併那關的要真的派工才看得到，在 `github_flow.rs`。把哪一處的 `unsorted_read` 拿掉，那一例就會紅；
//! 解完衝突那例例外：同意之後又說了話，先前的同意本來就不算，它守的是整條路，不是那一處。
//! 跟還在談不同的是：他看過卡上列的那幾句，按了就合。
//!
//! 邊界：這裡的審查過了但沒有分（`Case::pass`），等於沒有人分；分了的在 `store_still_talking.rs`。
#![allow(clippy::unwrap_used, clippy::expect_used)]

mod store_common;
mod talking_common;
mod web_store;

use foreman::store::{Actor, GrantWhat, StoreError, ThroughStop};
use foreman_core::decide::Event;
use foreman_core::said::CASUAL;
use store_common::dump;
use talking_common::{Case, TABLE};

const SAID: &str = "沒貨的排在後面好不好";

/// 卡上列的：（哪一句, 是不是 AI 讀過的）與最後一句的編號。
fn listed(c: &Case) -> (Vec<(String, bool)>, Option<i64>) {
    let all = c.w.reader.to_look_at(c.id).unwrap();
    let last = all.last().map(|w| w.line.id);
    let words = all.into_iter().map(|w| (w.line.text, w.read)).collect();
    (words, last)
}

/// 停在合併那關，有一句讀過、沒人分過的。
fn at_gate(name: &str) -> Case {
    let c = Case::new(name);
    c.says(SAID);
    c.go("land");
    c.waits("merge");
    c
}

#[track_caller]
fn stale(c: &Case, seen: Option<i64>) {
    let before = dump(&c.w.db);
    let got = c.press_seen(seen);
    assert!(matches!(got, Err(StoreError::Stale { .. })), "{got:?}");
    assert_eq!(before, dump(&c.w.db), "不收卻寫了");
}

#[test]
fn he_has_to_have_seen_it_before_the_button_merges() {
    let c = at_gate("unsorted-gate");
    let (words, last) = listed(&c);
    assert_eq!(words, [(SAID.to_string(), true)]);
    // 沒帶看到哪一句的、帶一個不是他說的編號的都不收。
    stale(&c, None);
    stale(&c, Some(9_999));
    // 按的同時又多一句：只看過前面那句，一樣不收。
    c.says("字也順便放大一點點");
    stale(&c, last);
    let (_, last) = listed(&c);
    c.press_seen(last).unwrap();
    c.runs("land");
    assert_eq!(c.heads(), ["a1"]);
    assert!(listed(&c).0.is_empty(), "看過的不再列");
    // 他只是看過，沒說不用了：接手與〔對話〕都不寫成不用了。還沒讀到就按掉的才是。
    let waived = |c: &Case| -> Vec<bool> {
        let said = c.w.reader.all_said(&c.now().row).unwrap();
        said.iter().map(|s| s.settled).collect()
    };
    assert_eq!(waived(&c), [false, false]);
    c.w.you_said(c.id, "按鈕改成藍色的好了");
    c.w.exec("UPDATE chat SET settled_at = 1", []);
    assert_eq!(waived(&c), [false, false, true]);
}

/// 停在合併那格：網頁要看過；指令記不下看過哪一句，不收，寫得出有幾句。編輯器裡分好了就收。
#[test]
fn trying_the_merge_step_again_waits_too() {
    let c = Case::at("unsorted-step", "land");
    c.press().unwrap();
    c.event(|run, reason| Event::Broken { run, reason });
    // 一則兩小句算一句。
    c.says("沒貨的排在後面好不好。字也順便放大一點點");
    stale(&c, None);
    let before = dump(&c.w.db);
    let got = c.by_command();
    assert!(
        matches!(got, Err(StoreError::Unsorted { count: 1, .. })),
        "{got:?}"
    );
    assert_eq!(before, dump(&c.w.db));
    // 還有沒讀到的時先講那種：要 AI 照做的比較急。
    c.later();
    c.w.you_said(c.id, "按鈕改成藍色的好了");
    let got = c.by_command();
    assert!(
        matches!(got, Err(StoreError::WordsWaiting { count: 1, .. })),
        "{got:?}"
    );
    // 舊的沒分、新的沒讀到：照編號排，按一次收得完。
    let (words, last) = listed(&c);
    let read: Vec<bool> = words.iter().map(|(_, read)| *read).collect();
    assert_eq!(read, [true, false]);
    c.press_seen(last).unwrap();
    c.runs("land");

    let c = Case::at("unsorted-step-sorted", "land");
    c.press().unwrap();
    c.event(|run, reason| Event::Broken { run, reason });
    c.sort(CASUAL, None, None);
    c.by_command().unwrap();
    c.runs("land");
}

/// 〔做到好〕走到合併停下，原因排在別的後面；按〔合併〕看過就合。
#[test]
fn carrying_through_stops() {
    let c = Case::new("unsorted-through");
    c.tick(GrantWhat::Through);
    c.says(SAID);
    c.go("land");
    c.waits("merge");
    assert_eq!(c.why(), Some(ThroughStop::Unsorted));
    // 又說一句還沒讀到：那句本來會自己退回，擋住它的是沒人分的那句，卡上照舊寫這個。
    c.w.you_said(c.id, "謝謝");
    assert_eq!(c.why(), Some(ThroughStop::Unsorted));
    let (_, last) = listed(&c);
    c.press_seen(last).unwrap();
    c.runs("land");
}

/// 按過〔合併〕、碰到衝突，解的時候說的話沒人分：不照先前的同意合。
#[test]
fn the_earlier_consent_does_not_carry_over_a_conflict() {
    for says in [false, true] {
        let c = Case::at(&format!("unsorted-conflict-{says}"), "land");
        c.press().unwrap();
        c.event(|run, reason| Event::Conflicted { run, reason });
        c.runs("code");
        if says {
            c.says(SAID);
        }
        c.head.set("b2");
        c.from.set(Some("a1"));
        c.go("land");
        assert_eq!(c.step().1, !says);
    }
}

/// 〔檢查過了就自己合〕：勾著、檢查也過了，還有沒人分過的就停。
#[test]
fn agreeing_ahead_stops() {
    for says in [false, true] {
        let c = Case::at(&format!("unsorted-tick-{says}"), "land");
        c.press().unwrap();
        c.event(|run, reason| Event::Failed { run, reason });
        c.runs("ci");
        c.tick(GrantWhat::Merge);
        if says {
            c.says(SAID);
        }
        c.pass();
        assert_eq!(c.step().1, !says);
    }
}

/// 不該擋的：升級前說的、太短的、別件的、PR 已經合掉的。
#[test]
fn what_nobody_needs_to_sort_does_not_stop_it() {
    let mut c = Case::new("unsorted-never");
    c.says(SAID);
    c.w.exec("UPDATE chat SET must_sort = 0", []);
    c.says("謝謝");
    let other = c.w.open("b", "別件", TABLE, true);
    c.w.you_said(other, SAID);
    c.w.all_heard(other);
    c.go("land");
    assert!(listed(&c).0.is_empty());
    c.press().unwrap();
    c.runs("land");
    c.says(SAID);
    assert_eq!(c.w.reader.unsorted_at_merge(c.id).unwrap(), 1);
    c.w.exec("UPDATE prs SET state = 'merged'", []);
    assert_eq!(c.w.reader.unsorted_at_merge(c.id).unwrap(), 0);
    c.id = other;
    assert_eq!(listed(&c).0.len(), 1);
}

/// 〔送回去修〕只看還沒讀到的：只剩沒分的時照表退回等檢查那格，有沒讀到的才直接到寫程式那格。
#[test]
fn sending_it_back_only_looks_at_what_no_ai_has_read() {
    for unread in [false, true] {
        let c = Case::at(&format!("unsorted-back-{unread}"), "land");
        c.press().unwrap();
        c.event(|run, reason| Event::Broken { run, reason });
        c.says(SAID);
        if unread {
            c.w.you_said(c.id, "按鈕改成藍色的好了");
        }
        c.later();
        let (run, note) = (c.w.run(c.id), "修一下".to_string());
        let seen = c.now().row.version;
        c.w.event(c.id, Event::SendBack { run, note }, Actor::Web { seen });
        c.runs(if unread { "code" } else { "ci" });
    }
}

/// 〔做到好〕檢查還在跑時補一句、程式自己退回之後，AI 讀過卻沒有人分（表裡的審查過了但沒分）：照停，不因為退回過就合。
#[test]
fn words_sent_back_by_themselves_still_wait_when_no_one_sorts_them() {
    let c = Case::new("unsorted-auto");
    c.tick(GrantWhat::Through);
    c.go("ci");
    c.w.you_said(c.id, SAID);
    c.pass();
    c.runs("code");
    c.w.all_heard(c.id);
    c.go("land");
    c.waits("merge");
    assert_eq!(c.why(), Some(ThroughStop::Unsorted));
}
