//! 他說過、還沒談定的事，在談定之前一律不能合併；談定之後也要他再按一次（`store/sorted.rs`）。
//!
//! 會合進去的路一條一例：按〔合併〕、停在合併那格重試（網頁與指令）、〔做到好〕、解完衝突照先前的同意、〔檢查過了就自己合〕、
//! 正在合的當下。沒有合併那關的步驟表要真的派工才看得到，在 `github_flow.rs`。
//! 後半是審查的 AI 分的（`from_review`）：交回結果那一筆就擋得到，對不上的略過。交得合不合規矩在 `worker_sort.rs`。
//! 把哪一處的 `still_talking` 拿掉，那一例就會紅；`just_settled` 拿掉，談定後那幾例會紅。
//!
//! 邊界：真的資料檔與寫入的執行緒，格子的結果由測試交。他說的話直接給（從對話紀錄認出來由 `typed_words` 驗）。
#![allow(clippy::unwrap_used, clippy::expect_used)]

mod store_common;
mod talking_common;
mod web_store;

use foreman::store::sorted::{AS_SAID, SortLine, SortWrite, Taken};
use foreman::store::{GrantWhat, ThroughStop};
use foreman::typed::Talk;
use foreman_core::decide::Event;
use foreman_core::said::{CASUAL, DEEP, DROPPED, KNOWN, SETTLED, TALKING};
use talking_common::{Case, PLAN, TABLE};

fn still() -> Option<ThroughStop> {
    Some(ThroughStop::StillTalking("沒貨的要不要排後面".to_string()))
}

fn settled() -> Option<ThroughStop> {
    Some(ThroughStop::JustSettled("沒貨的排後面".to_string()))
}

#[test]
fn the_merge_button_waits_until_it_is_settled() {
    for kind in [SETTLED, DROPPED] {
        let c = Case::at(&format!("talking-gate-{kind}"), "land");
        c.waits("merge");
        assert_eq!(c.talk().taken, Taken::default(), "還沒答應過，沒有東西收回");
        // 還沒照做的話同時在：先講沒談定的，按鈕帶的「這幾句不用了」也沒有收。
        c.w.you_said(c.id, "字再大一點");
        c.refused(Case::press);
        assert_eq!(c.w.reader.unsent_chat(c.id).unwrap().len(), 1);
        c.w.all_heard(c.id);
        c.sort(kind, Some(1), None);
        c.press().unwrap();
        c.runs("land");
        assert_eq!(c.heads(), ["a1"]);
    }
}

/// 停在合併那格：三種重試都不收，先前按過的〔合併〕也收回；談定後重試合不進去，按〔合併〕才合。
#[test]
fn trying_the_merge_step_again_waits_too() {
    let c = Case::at("talking-step", "land");
    c.press().unwrap();
    c.event(|run, reason| Event::Broken { run, reason });
    assert_eq!(c.heads(), ["a1"]);
    let taken = c.talk().taken;
    assert_eq!((taken.agreed, taken.halted), (true, false));
    c.refused(Case::press);
    c.refused(|c| c.retry(c.web()));
    c.refused(Case::by_command);
    c.settle();
    c.by_command().unwrap();
    c.runs("land");
    assert_eq!(c.heads(), Vec::<String>::new(), "合併那格會停在沒按過");
    c.event(|run, reason| Event::Broken { run, reason });
    c.press().unwrap();
    assert_eq!(c.heads(), ["a1"]);
}

/// 〔做到好〕：還在談停、剛談定也停；中間為了別的原因再改幾輪照停，按〔合併〕才合。
#[test]
fn carrying_through_stops_while_talking_and_right_after() {
    let c = Case::new("talking-through");
    c.tick(GrantWhat::Through);
    c.go("review");
    c.talk();
    c.settle();
    c.event(|run, reason| Event::Failed { run, reason });
    c.go("ci");
    c.event(|run, reason| Event::Failed { run, reason });
    c.go("ci");
    c.sort(TALKING, None, Some("字要多大"));
    c.go("land");
    c.waits("merge");
    let gist = "字要多大".to_string();
    assert_eq!(c.why(), Some(ThroughStop::StillTalking(gist)));
    // 又談定一件：兩件都還沒按過，都列。
    c.sort(DROPPED, Some(2), None);
    c.waits("merge");
    let both = "沒貨的排後面\n字要多大".to_string();
    assert_eq!(c.why(), Some(ThroughStop::JustSettled(both)));
    // 還有話沒照做時先講剛談定的。
    c.w.you_said(c.id, "謝謝");
    assert!(matches!(c.why(), Some(ThroughStop::JustSettled(_))));
    c.w.all_heard(c.id);
    c.press().unwrap();
    c.runs("land");
    // 按過之後就不算剛談定：碰到衝突、解完，照樣自己合。
    c.event(|run, reason| Event::Conflicted { run, reason });
    c.head.set("b2");
    c.from.set(Some("a1"));
    c.go("land");
    c.runs("land");
    assert_eq!(c.heads(), ["b2"]);
}

/// 寫計畫之前就談定、也存進筆記的不停：寫計畫的 AI 讀得到。其他三種（沒存、談定前存的、計畫的題目交出去才存）都停；
/// 沒有寫計畫那格的表也停。
#[test]
fn only_a_plan_written_after_the_saved_note_carries_what_was_settled() {
    for (name, before, after, late, goes) in [
        ("saved", false, true, false, true),
        ("none", false, false, false, false),
        ("old", true, false, false, false),
        ("late", false, false, true, false),
    ] {
        let c = Case::new(&format!("talking-plan-{name}"));
        c.tick(GrantWhat::Through);
        c.talk();
        if before {
            c.note();
        }
        c.settle();
        if after {
            c.note();
        }
        c.go("code");
        if late {
            c.note();
        }
        c.go("land");
        assert_eq!(c.step().1, goes, "{name}");
        assert_eq!(c.why(), if goes { None } else { settled() }, "{name}");
    }
    let c = Case::with("talking-no-plan", &TABLE.replace(PLAN, ""));
    c.tick(GrantWhat::Through);
    c.talk();
    c.settle();
    c.note();
    c.go("land");
    c.waits("merge");
    assert_eq!(c.why(), settled());
}

/// 按過〔合併〕、碰到衝突，解的時候說「我再想想」：解完不照先前的同意合，談定後也不會。
#[test]
fn the_earlier_consent_does_not_carry_over_a_conflict_once_he_wants_to_think() {
    for talks in [false, true] {
        let c = Case::at(&format!("talking-conflict-{talks}"), "land");
        c.press().unwrap();
        c.event(|run, reason| Event::Conflicted { run, reason });
        c.runs("code");
        c.head.set("b2");
        c.from.set(Some("a1"));
        if talks {
            assert!(c.talk().taken.agreed);
        }
        c.go("land");
        assert_eq!(c.step().1, !talks);
        if talks {
            c.settle();
            c.waits("merge");
            assert_eq!(c.heads(), Vec::<String>::new());
            c.press().unwrap();
        }
        assert!(c.heads().contains(&"b2".to_string()));
    }
}

/// 解衝突時說了「我再想想」、接著又勾〔檢查過了就自己合〕：收回過的同意又有了一份，解完還是停在合併那關。
#[test]
fn ticking_while_still_talking_does_not_carry_over_a_conflict() {
    let c = Case::at("talking-conflict-tick", "land");
    c.press().unwrap();
    c.event(|run, reason| Event::Conflicted { run, reason });
    c.talk();
    c.tick(GrantWhat::Merge);
    c.head.set("b2");
    c.from.set(Some("a1"));
    c.go("land");
    c.waits("merge");
}

/// 程式自己把主分支併進來推的那一版（`carried_head`）也算先前的同意，一起收回：漏了的話，談定後重試就合進去。
#[test]
fn the_version_the_program_carried_is_taken_back_too() {
    let c = Case::at("talking-carried", "land");
    c.press().unwrap();
    c.event(|run, reason| Event::Broken { run, reason });
    let sql = "UPDATE prs SET head = 'b2', carried_head = 'b2'";
    c.w.exec(sql, []);
    assert!(c.heads().contains(&"b2".to_string()));
    c.talk();
    c.settle();
    assert_eq!(c.heads(), Vec::<String>::new());
}

/// 〔檢查過了就自己合〕：還在談的時候勾的不會合，談定時一起收回；談定後才勾的照合，勾完內容又改的再收回。
#[test]
fn agreeing_ahead_never_merges_what_is_still_being_talked_about() {
    let c = Case::at("talking-tick", "land");
    c.press().unwrap();
    c.event(|run, reason| Event::Failed { run, reason });
    c.runs("ci");
    c.talk();
    c.tick(GrantWhat::Merge);
    c.pass();
    c.waits("merge");
    assert!(c.ticked());
    assert!(c.settle().taken.agreed);
    c.waits("merge");
    assert!(!c.ticked());

    for again in [false, true] {
        let c = Case::at(&format!("talking-tick-{again}"), "land");
        c.press().unwrap();
        c.event(|run, reason| Event::Failed { run, reason });
        c.talk();
        c.settle();
        c.tick(GrantWhat::Merge);
        if again {
            c.sort(SETTLED, Some(1), Some("沒貨的不列"));
        }
        assert_eq!(c.ticked(), !again);
        c.pass();
        assert_eq!(c.step().1, !again, "談定後才勾的照合，勾完又改的不合");
    }
}

/// 正在合的當場停下，三種同意各一次；談定後指令重試合不進去，按〔合併〕才合。
#[test]
fn a_running_merge_is_stopped_whichever_way_he_agreed() {
    for how in ["press", "tick", "through", "conflict"] {
        let c = Case::new(&format!("talking-halt-{how}"));
        match how {
            "through" => c.tick(GrantWhat::Through),
            "tick" => {
                c.go("land");
                c.press().unwrap();
                c.event(|run, reason| Event::Failed { run, reason });
                c.tick(GrantWhat::Merge);
            }
            _ => {
                c.go("land");
                c.press().unwrap();
            }
        }
        if how == "conflict" {
            c.event(|run, reason| Event::Conflicted { run, reason });
            c.head.set("b2");
            c.from.set(Some("a1"));
        }
        c.go("land");
        c.runs("land");
        assert!(c.heads().iter().any(|h| h == c.head.get()), "{how}");
        let taken = c.talk().taken;
        assert_eq!((taken.agreed, taken.halted), (true, true), "{how}");
        // 這句存進紀錄，談定後照樣印在卡上，所以講的是那時候。
        let then = "那時還有 1 件沒談定（沒貨的要不要排後面），所以停下；談定後再按";
        c.halted(then);
        c.refused(Case::by_command);
        c.settle();
        c.halted(then);
        c.by_command().unwrap();
        assert_eq!(c.heads(), Vec::<String>::new(), "{how}");
        c.event(|run, reason| Event::Broken { run, reason });
        c.press().unwrap();
        assert_eq!(c.heads(), [c.head.get()], "{how}");
    }
}

/// 談定、按了〔合併〕，等檢查時又改了談定的內容：他按的是改之前的，當場停下。
#[test]
fn changing_what_was_settled_stops_the_merge_he_just_pressed() {
    let c = Case::at("talking-again", "land");
    c.talk();
    c.settle();
    c.press().unwrap();
    assert!(c.sort(SETTLED, Some(1), Some("沒貨的不列")).taken.halted);
    c.halted("談定的內容剛改過");
    c.by_command().unwrap();
    assert_eq!(c.heads(), Vec::<String>::new());
}

/// 不該多擋的：一開始就說定的改內容、隨口的、PR 已經合掉的、別件的。
#[test]
fn what_was_never_open_or_is_already_merged_is_left_alone() {
    let c = Case::at("talking-never", "land");
    c.sort(SETTLED, None, Some("只顯示有沒有貨"));
    c.press().unwrap();
    assert_eq!(
        c.sort(SETTLED, Some(1), Some("改寫幾本")).taken,
        Taken::default()
    );
    c.sort(CASUAL, None, None);
    c.runs("land");
    assert_eq!(c.heads(), ["a1"]);
    c.w.exec("UPDATE prs SET state = 'merged'", []);
    assert_eq!(c.talk().taken, Taken::default());
    c.runs("land");
    assert!(c.w.reader.still_talking_at_merge(c.id).unwrap().is_none());
    c.event(|run, reason| Event::Broken { run, reason });
    c.retry(c.web()).unwrap();

    // 剛說定的不停〔做到好〕。
    let c = Case::new("talking-through-never");
    c.tick(GrantWhat::Through);
    c.go("ci");
    c.sort(SETTLED, None, Some("只顯示有沒有貨"));
    c.go("land");
    c.runs("land");

    let mut c = Case::at("talking-other", "land");
    c.talk();
    assert_eq!(c.why(), still());
    let other = c.w.open("b", "別件", TABLE, true);
    c.id = other;
    c.go("land");
    c.press().unwrap();
}

const THINK: &str = "沒貨的要不要排後面我再想想";
const GIST: &str = "沒貨的要不要排後面";

fn one(n: i64, kind: &str, gist: &str) -> (i64, String, String) {
    (n, kind.to_string(), gist.to_string())
}

/// 審查分成還在談的：過了，〔做到好〕走到合併停、按〔合併〕不收；不過的那次也存，修完再審照樣擋。
#[test]
fn a_review_that_finds_him_still_thinking_stops_the_merge() {
    for passes in [true, false] {
        let c = Case::new(&format!("talking-review-{passes}"));
        c.tick(GrantWhat::Through);
        c.says(THINK);
        c.go("review");
        c.review(passes, vec![c.row(&[THINK], TALKING, GIST)]);
        assert_eq!(c.sorted(), [one(1, TALKING, GIST)]);
        assert!(c.asked().is_empty(), "分過就不再列");
        c.go("land");
        c.waits("merge");
        assert_eq!(c.why(), still());
        c.refused(Case::press);
    }
}

/// 審完緊接著就是合併的表：分類跟結果同一筆，擋得到同一筆裡的自動過關；沒有合併那關的，走進合併那格當場叫停。
#[test]
fn what_the_review_sorts_counts_before_the_very_next_step() {
    let ci = "[[step]]\nid = \"ci\"\nkind = \"program\"\naction = \"fake-external\"\n\
        on_fail = { back_to = \"code\", max = 3 }\n\n";
    let gate = "[[step]]\nid = \"merge\"\nkind = \"gate\"\ntitle = \"合併\"\nask = \"merge\"\n\
        reject_to = \"code\"\n\n";
    let close = TABLE
        .replace(ci, "")
        .replace("back_to = \"ci\"", "back_to = \"code\"");
    for (table, thinks, stops_at) in [
        (close.clone(), true, "merge"),
        (close.clone(), false, "land"),
        (close.replace(gate, ""), true, "land"),
        (close.replace(gate, ""), false, "land"),
    ] {
        assert_ne!(table, TABLE);
        let has_gate = table.contains(gate);
        let c = Case::with(&format!("talking-next-{has_gate}-{thinks}"), &table);
        // 沒有等檢查那格，PR 直接放：沒有 PR 時〔做到好〕本來就會停。
        let url = "https://github.com/example/shop/pull/7";
        let pr = serde_json::json!({"job_id": c.id, "number": 7, "url": url, "head": "a1", "state": "mergeable", "updated_at": 1, "latest": 1});
        c.w.put("prs", pr);
        if has_gate {
            c.tick(GrantWhat::Through);
        }
        c.says(THINK);
        c.go("review");
        let kind = if thinks { TALKING } else { CASUAL };
        let gist = if thinks { GIST } else { "" };
        c.review(true, vec![c.row(&[THINK], kind, gist)]);
        assert_eq!(c.step(), (stops_at.to_string(), !thinks), "{:?}", c.why());
        if thinks && !has_gate {
            c.halted("那時還有 1 件沒談定（沒貨的要不要排後面），所以停下");
        }
    }
}

/// 審查拿他後來說的改成定了：〔對話〕補一句、只有五個字的短句、答的題都行，按〔合併〕合得進去；
/// 畫面代填的退回原因不是他的決定，根本不列。
#[test]
fn the_next_review_can_settle_it_with_what_he_said_later() {
    for (name, later, optional) in [
        ("chat", "沒貨的就一律排在最後面吧", false),
        ("short", "就排後面吧", true),
        ("why", "沒貨的一律排在後面", true),
        ("filled", AS_SAID, true),
    ] {
        let c = Case::new(&format!("talking-later-{name}"));
        // 說「再想想」之前的短句不列：拿來改會把更晚的話蓋掉。
        c.says("可以");
        c.says(THINK);
        c.go("review");
        assert_eq!(c.asked(), [(THINK.to_string(), false)]);
        c.review(true, vec![c.row(&[THINK], TALKING, GIST)]);
        c.go("land");
        let note = if matches!(name, "chat" | "short") {
            c.says(later);
            "改一下"
        } else {
            later
        };
        c.later();
        let (run, actor) = (c.w.run(c.id), c.web());
        let note = note.to_string();
        c.w.event(c.id, Event::Reject { run, note }, actor);
        c.go("review");
        let asked = c.asked();
        assert_eq!(
            asked.contains(&(later.to_string(), optional)),
            name != "filled",
            "{name}：{asked:?}"
        );
        if name == "filled" {
            continue;
        }
        let mut row = c.row(&[later], SETTLED, "沒貨的排後面");
        row.change = Some(1);
        c.review(true, vec![row]);
        assert_eq!(c.sorted(), [one(1, SETTLED, "沒貨的排後面")]);
        c.go("land");
        c.waits("merge");
        c.press().unwrap();
        c.runs("land");
    }
}

/// 同一輪先還在談、後面那句談定：兩列都記，〔做到好〕照樣停，他按〔合併〕才合。
#[test]
fn settled_in_the_same_review_still_waits_for_his_press() {
    let c = Case::new("talking-same-review");
    c.tick(GrantWhat::Through);
    c.says(THINK);
    c.says("就排後面吧");
    c.go("review");
    let mut then = c.row(&["就排後面吧"], SETTLED, "沒貨的排後面");
    then.from = Some(0);
    c.review(true, vec![c.row(&[THINK], TALKING, GIST), then]);
    assert_eq!(c.sorted(), [one(1, SETTLED, "沒貨的排後面")]);
    c.go("land");
    c.waits("merge");
    assert_eq!(c.why(), settled());
    c.press().unwrap();
    c.runs("land");
}

/// 同一條在一份裡改兩次、後一筆沒寫新的白話：留的是前一筆改完的，不是存之前那句（那會跟他最後說的相反）。
#[test]
fn a_second_change_keeps_the_words_of_the_first() {
    let (hide, yes) = ("沒貨的改成整個藏起來吧", "對就照這樣做沒有錯");
    for by_row in [false, true] {
        let c = Case::new(&format!("talking-twice-{by_row}"));
        if !by_row {
            c.talk();
        }
        for text in [THINK, hide, yes] {
            c.says(text);
        }
        c.go("review");
        let mut first = c.row(&[hide], TALKING, "沒貨的整個藏起來");
        let mut second = c.row(&[yes], SETTLED, "");
        let think = if by_row {
            (first.from, second.from) = (Some(0), Some(0));
            c.row(&[THINK], TALKING, GIST)
        } else {
            (first.change, second.change) = (Some(1), Some(1));
            c.row(&[THINK], CASUAL, "")
        };
        c.review(true, vec![think, first, second]);
        assert_eq!(c.sorted(), [one(1, SETTLED, "沒貨的整個藏起來")]);
    }
}

/// 一則訊息裡先說再想想、句尾就拍板：後半句太短也列得到，同一次就改成定了；拍板在前面的那句不列。
#[test]
fn a_short_decision_in_the_same_message_is_listed_after_the_doubt() {
    let c = Case::new("talking-one-message");
    c.says(&format!("可以。{THINK}。就排後面吧"));
    c.go("review");
    let (think, then) = (THINK.to_string(), "就排後面吧".to_string());
    assert_eq!(c.asked(), [(think, false), (then, true)]);
    let mut row = c.row(&["就排後面吧"], SETTLED, "沒貨的排後面");
    row.from = Some(0);
    c.review(true, vec![c.row(&[THINK], TALKING, GIST), row]);
    assert_eq!(c.sorted(), [one(1, SETTLED, "沒貨的排後面")]);
}

/// 先前按過〔合併〕、碰到衝突重審：審查分出還在談，那次同意收回，解完不會照它合。
#[test]
fn the_review_takes_back_an_earlier_consent() {
    let c = Case::at("talking-review-consent", "land");
    c.press().unwrap();
    c.event(|run, reason| Event::Conflicted { run, reason });
    c.says(THINK);
    c.go("review");
    assert_eq!(c.heads(), ["a1"]);
    c.review(true, vec![c.row(&[THINK], TALKING, GIST)]);
    assert_eq!(c.heads(), Vec::<String>::new());
    c.head.set("b2");
    c.from.set(Some("a1"));
    c.go("land");
    c.waits("merge");
}

/// 編輯器裡的 AI 在審查途中先分了同一句：以先存的為準，審查那筆、跟它引同一句的、指到它的都不存，其他筆照存；
/// 沒存到的句子還是沒分的，下一次再列。
#[test]
fn what_no_longer_matches_is_left_out_whole() {
    let (big, blue, both) = (
        "字可以再大一點喔",
        "按鈕改成藍色的好了",
        "標題也換掉吧拜託了",
    );
    let c = Case::new("talking-raced");
    for text in [THINK, big, blue, both, "就這樣吧"] {
        c.says(text);
    }
    c.go("review");
    let think = c.row(&[THINK, both], TALKING, GIST);
    let beside = c.row(&[both], SETTLED, "標題換掉");
    let mut after = c.row(&["就這樣吧"], SETTLED, "沒貨的排後面");
    after.from = Some(0);
    let rows = vec![
        think,
        beside,
        after,
        c.row(&[big], SETTLED, "字放大"),
        c.row(&[blue], CASUAL, ""),
    ];
    // 編輯器那邊先把第一句分走。
    let line = SortLine {
        line: 1,
        quote: THINK.to_string(),
        kind: DEEP.to_string(),
        on: None,
        gist: Some("講清楚排序".to_string()),
    };
    let write = SortWrite {
        job: c.id,
        lines: vec![line],
        talk: Talk::default(),
    };
    c.w.h.sort_said(write).unwrap();
    c.review(true, rows);
    assert_eq!(
        c.sorted(),
        [one(1, DEEP, "講清楚排序"), one(2, SETTLED, "字放大")]
    );
    assert_eq!(
        c.asked(),
        [(both.to_string(), false), ("就這樣吧".to_string(), true)]
    );
}

/// 存之前再核一次：要改的那條不在了、種類不准、拿更早的話改、字跟資料檔不一樣，都不存。
#[test]
fn a_change_is_checked_again_when_it_is_stored() {
    let early = "一開始想說照價格排序";
    let late = "後來想想照名稱排就好";
    for (name, was, on, text, kind) in [
        ("gone", TALKING, 8, late, SETTLED),
        ("level", KNOWN, 1, late, SETTLED),
        ("early", TALKING, 1, early, SETTLED),
        ("words", TALKING, 1, late, SETTLED),
        ("fine", TALKING, 1, late, SETTLED),
    ] {
        let c = Case::new(&format!("talking-again-{name}"));
        c.says(early);
        c.sort(was, None, Some(GIST));
        c.says(late);
        c.go("review");
        let mut row = c.row(&[text], kind, "照名稱排");
        row.change = Some(on);
        if name == "words" {
            row.words[0].text.push('了');
        }
        c.review(true, vec![row]);
        let want = match name {
            "fine" => one(1, SETTLED, "照名稱排"),
            _ => one(1, was, GIST),
        };
        assert_eq!(c.sorted(), [want], "{name}");
    }
}

/// 好幾句講同一件是同一條；隨口的沒有號。都算分過，不再列。
#[test]
fn several_sentences_make_one_entry() {
    let (a, b, c3) = (
        "沒貨的先不要排最前面",
        "也不要整個藏起來喔",
        "今天天氣真的很好耶",
    );
    let c = Case::new("talking-several");
    for text in [a, b, c3] {
        c.says(text);
    }
    c.go("review");
    let rows = vec![
        c.row(&[a, b], SETTLED, "沒貨的照列、不排最前"),
        c.row(&[c3], CASUAL, ""),
    ];
    c.review(true, rows);
    assert_eq!(c.sorted(), [one(1, SETTLED, "沒貨的照列、不排最前")]);
    assert!(c.asked().is_empty());
    c.go("land");
    c.press().unwrap();
    c.runs("land");
}

/// 哪些不請審查分：升級前說的、按過「不用了」的、斜線指令；接手那句只留後面交代的。
#[test]
fn what_nobody_needs_to_sort_is_not_listed() {
    let c = Case::new("talking-listed");
    c.says("這句是升級之前說的喔");
    c.w.exec("UPDATE chat SET must_sort = 0", []);
    c.says("這句他按過不用了的喔");
    c.w.exec("UPDATE chat SET settled_at = 1 WHERE must_sort = 1", []);
    c.says("/handoff");
    c.says("接手 C1024 沒貨的先排後面");
    c.says("謝謝");
    c.later();
    c.w.you_said(c.id, "還沒有人讀到的也要列出來");
    let want = [
        ("沒貨的先排後面", false),
        ("謝謝", true),
        ("還沒有人讀到的也要列出來", false),
    ];
    assert_eq!(c.asked(), want.map(|(t, o)| (t.to_string(), o)));
}

/// 〔做到好〕檢查還在跑時補一句：程式自己退回寫程式那格照做，〔做到好〕還開著；審的 AI 分成隨口就合、分成還在談就停。
/// 拿掉 `grant.rs` 的 `return_by_through`，兩例都停在合併、原因是說的話沒人讀到。
#[test]
fn words_said_while_carrying_through_go_back_and_the_review_decides() {
    for (kind, merges) in [(CASUAL, true), (TALKING, false)] {
        let c = Case::new(&format!("talking-auto-{kind}"));
        c.tick(GrantWhat::Through);
        c.go("ci");
        c.w.you_said(c.id, "標題改短一點");
        c.pass();
        c.runs("code");
        // 寫程式那格的派工單帶著那句，讀到了。
        c.w.all_heard(c.id);
        c.go("review");
        c.review(true, vec![c.row(&["標題改短一點"], kind, "標題要多短")]);
        c.go("land");
        if merges {
            c.runs("land");
        } else {
            c.waits("merge");
            let talking = ThroughStop::StillTalking("標題要多短".to_string());
            assert_eq!(c.why(), Some(talking));
        }
    }
}
