//! 看結論那一關：這一版結論在編輯器裡給使用者看過，網頁按的才收；沒看過、舊的那版、指令下的都不收。
//! 記「給他看過了」不算核准：只多一列紀錄，工作的狀態、版本號、歷史都不變。先給的同意過不了這一關。
//!
//! 邊界：真的資料檔與寫入的執行緒，直接從寫入那層送；誰下的指令收不收在 `inbox_who.rs`、`readme_who.rs`，
//! 指令印的字與結束碼在 `cli_job.rs`。步驟表是這裡自帶的（格子跟 `tables/topic.toml` 一樣、多這一關），
//! 正式的表還沒有這一關。
//! 保護不到：AI 沒給他看就記（程式認不出來）。
#![allow(clippy::unwrap_used, clippy::expect_used)]

mod store_common;
mod web_store;

use foreman::store::said::{Gave, Said};
use foreman::store::{Act, Actor, Check, JobId, Readable, SAID_MAX, SeenWrite, StoreError};
use foreman_core::criteria::Report;
use foreman_core::decide::{Event, Refusal, Status};
use serde_json::json;
use std::collections::BTreeMap;
use store_common::{dump, new_job, readable, snapshot_of};
use web_store::{World, left};

/// 想一想 → 看看法 → 寫結論 → 看結論 → 收尾。
const TABLE: &str = r#"format = 17
name = "topic-seen"
title = "討論一件事"
no_changes = true

[[step]]
id = "talk"
kind = "ai"
prompt = "p/a.md"
gives = ["take"]

[[step]]
id = "look"
kind = "gate"
title = "看 AI 的看法"
ask = "first_take"
reject_to = "talk"

[[step]]
id = "conclude"
kind = "ai"
prompt = "p/a.md"
gives = ["handoff", "leftovers"]

[[step]]
id = "see"
kind = "gate"
title = "看結論"
ask = "conclusion"
reject_to = "conclude"

[[step]]
id = "wrap-up"
kind = "gate"
title = "收尾"
ask = "wrap_up"
"#;

/// 開著的子工作格：統籌工作停在這裡。
const LEAD: &str = "format = 12\nname = \"lead\"\ntitle = \"統籌\"\n\n\
                    [[step]]\nid = \"run\"\nkind = \"children\"\nopen = true\n";

fn now(w: &World, id: JobId) -> Readable {
    readable(w.reader.job(id).unwrap().unwrap())
}

fn web(w: &World, id: JobId) -> Actor {
    let seen = now(w, id).row.version;
    Actor::Web { seen }
}

/// 現在停或跑在哪一格；做完的是「完」。
fn at(w: &World, id: JobId) -> String {
    let r = now(w, id);
    match r.row.job.status {
        Status::Running { step, .. } | Status::WaitingYou { step, .. } => {
            r.table.unwrap().steps[step].id.clone()
        }
        Status::Done => "完".to_string(),
        other => panic!("{other:?}"),
    }
}

/// 在跑的那格交回「過」，帶這份文字；寫結論那格另交剩下的事（一件，讓收尾停得住）。
fn give(w: &World, id: JobId, kind: &str, body: &str) {
    let run = w.run(id);
    let event = Event::Passed {
        run,
        facts: BTreeMap::new(),
        children: None,
        report: Report::default(),
    };
    let act = Act {
        said: Some(Said::Gave(Gave {
            texts: vec![(kind.to_string(), body.to_string())],
            leftovers: Some(vec![left("通知倉庫", "you", "寄一封信")]),
            ..Gave::default()
        })),
        ..Act::new(id, event, Actor::Program)
    };
    w.h.apply(act).unwrap();
}

/// 開一件走到「結論第 1 版寫好、停在看結論」。
fn at_gate(w: &mut World, key: &'static str) -> JobId {
    let id = w.open(key, "搜尋要不要換引擎", TABLE, true);
    to_gate(w, id);
    id
}

fn to_gate(w: &World, id: JobId) {
    give(w, id, "take", "先不要換");
    w.approve(id);
    give(w, id, "handoff", "先不換引擎。");
    assert_eq!(at(w, id), "see");
}

/// 面板上那份結論的指紋，跟按鈕送的一樣。
fn sha(w: &World, id: JobId) -> String {
    let shown = w.reader.texts_shown(&[id]).unwrap();
    let text = shown[&id].iter().find(|t| t.kind == "handoff").unwrap();
    text.sha.clone()
}

/// 網頁按〔收掉〕：帶他看到的那一份。
fn close(w: &World, id: JobId, sha: &str) -> Result<(), StoreError> {
    let act = Act {
        check: Some(Check::Texts(vec![("handoff".into(), Some(sha.into()))])),
        ..Act::new(id, Event::Approve { run: w.run(id) }, web(w, id))
    };
    w.h.apply(act).map(drop)
}

fn see(w: &World, id: JobId, n: i64, said: &str) -> Result<(), StoreError> {
    w.h.conclusion_seen(SeenWrite {
        job: id,
        n,
        said: said.to_string(),
    })
}

/// 記不下的原因。
fn why(done: Result<(), StoreError>) -> String {
    match done {
        Err(StoreError::ConclusionRefused { why, .. }) => why,
        other => panic!("{other:?}"),
    }
}

fn not_now(done: &Result<(), StoreError>) -> bool {
    matches!(done, Err(StoreError::Refused(Refusal::NotNow)))
}

#[test]
fn it_closes_only_after_this_version_was_shown() {
    let mut w = World::empty("conclusion_shown");
    let id = at_gate(&mut w, "a");
    let before = dump(&w.db);
    let done = close(&w, id, &sha(&w, id));
    assert!(not_now(&done), "還沒給他看過就收了：{done:?}");
    assert_eq!(dump(&w.db), before, "不收卻寫了");

    see(&w, id, 1, "可以").unwrap();
    assert_eq!(at(&w, id), "see", "記一筆不能讓工作往下走");
    close(&w, id, &sha(&w, id)).unwrap();
    assert_eq!(at(&w, id), "wrap-up");
}

/// 沒帶看到的是哪一份的核准，誰送的都不收，記過看過也一樣；不管是不是編輯器裡的 AI 代下的。
#[test]
fn an_approval_without_what_was_on_the_page_is_never_taken() {
    let mut w = World::empty("conclusion_cli");
    let id = at_gate(&mut w, "a");
    see(&w, id, 1, "可以").unwrap();
    let seen = now(&w, id).row.version;
    let nothing = Some(Check::Texts(vec![("handoff".into(), None)]));
    let other = Some(Check::Texts(vec![("direction".into(), None)]));
    for (actor, editor, check) in [
        (Actor::Cli { seen }, false, None),
        (Actor::Web { seen }, false, None),
        (Actor::Program, false, None),
        (Actor::Web { seen }, false, other),
        (Actor::Cli { seen }, true, None),
    ] {
        let act = Act {
            editor,
            check: check.clone(),
            ..Act::new(id, Event::Approve { run: w.run(id) }, actor)
        };
        let done = w.h.apply(act).map(drop);
        let refused = match &done {
            Err(StoreError::ConclusionOnWeb { job }) => *job == id,
            // 編輯器裡的 AI 更早就被擋。
            Err(StoreError::Inbox(_)) => editor,
            _ => false,
        };
        assert!(refused, "{actor:?} editor={editor} {check:?}：{done:?}");
        assert_eq!(at(&w, id), "see");
    }
    // 畫面上那時還沒有結論：跟現在的對不上。
    let act = Act {
        check: nothing,
        ..Act::new(id, Event::Approve { run: w.run(id) }, web(&w, id))
    };
    let done = w.h.apply(act);
    assert!(matches!(done, Err(StoreError::Stale { .. })), "{done:?}");
}

/// 退回重寫之後要再看一次：舊版的紀錄不算、舊畫面的按鈕不收、拿舊的版號記不下。
#[test]
fn a_rewritten_conclusion_has_to_be_shown_again() {
    let mut w = World::empty("conclusion_rewritten");
    let id = at_gate(&mut w, "a");
    see(&w, id, 1, "可以").unwrap();
    let old = sha(&w, id);
    let run = w.run(id);
    let note = "漏了為什麼".to_string();
    w.event(id, Event::Reject { run, note }, web(&w, id));
    assert_eq!(at(&w, id), "conclude");
    assert!(why(see(&w, id, 1, "可以")).contains("沒有停在看結論"));

    give(&w, id, "handoff", "先不換引擎：慢的是排序。");
    let shown = w.reader.conclusion(id).unwrap().unwrap();
    assert_eq!((shown.n, shown.seen), (2, None), "舊版的紀錄算到新版上了");
    let done = close(&w, id, &sha(&w, id));
    assert!(not_now(&done), "第 1 版的紀錄讓第 2 版過了：{done:?}");
    assert_eq!(
        why(see(&w, id, 1, "可以")),
        "現在是第 2 版，先再接手一次、把新的那版給他看。"
    );

    see(&w, id, 2, "這樣好").unwrap();
    let done = close(&w, id, &old);
    assert!(matches!(done, Err(StoreError::Stale { .. })), "{done:?}");
    close(&w, id, &sha(&w, id)).unwrap();
    assert_eq!(at(&w, id), "wrap-up");
}

/// 版號填得比現在大：說沒有那一版，不叫人去看不存在的「新的那版」。
#[test]
fn a_version_that_does_not_exist_yet_is_called_a_typo() {
    let mut w = World::empty("conclusion_too_new");
    let id = at_gate(&mut w, "a");
    assert_eq!(
        why(see(&w, id, 2, "可以")),
        "現在是第 1 版，沒有第 2 版：--n 填錯了，照 job show「結論第幾版」那行填。"
    );
    assert_eq!(w.reader.conclusion(id).unwrap().unwrap().seen, None);
}

/// 記一筆只多一列；同一版再記，只留最後那句。
#[test]
fn recording_changes_nothing_but_its_own_row() {
    let mut w = World::empty("conclusion_row");
    let id = at_gate(&mut w, "a");
    let rows = |w: &World| -> Vec<String> {
        let all = dump(&w.db);
        all.lines().map(str::to_string).collect()
    };
    let (before, version, history) = (rows(&w), now(&w, id).row.version, w.reader.history(id));
    see(&w, id, 1, " 可以 \n").unwrap();
    let seen = |w: &World| w.reader.conclusion(id).unwrap().unwrap().seen;
    assert_eq!(seen(&w).unwrap().0, "可以", "前後的空白要拿掉");
    let added: Vec<String> = (rows(&w).into_iter())
        .filter(|r| !before.contains(r))
        .collect();
    assert_eq!(added.len(), 1, "{added:?}");
    assert!(added[0].contains("可以"), "{added:?}");
    assert_eq!(rows(&w).len(), before.len() + 1, "有列不見了");
    assert_eq!(now(&w, id).row.version, version);
    assert_eq!(w.reader.history(id).unwrap(), history.unwrap());

    see(&w, id, 1, "好，收掉").unwrap();
    assert_eq!(seen(&w).unwrap().0, "好，收掉");
    assert_eq!(rows(&w).len(), before.len() + 1, "同一版多了一列");
}

/// 還不能給人看的（黑話沒查過）不算一版：面板上看到的是前一版，記的與收的都要是那一版。
#[test]
fn a_version_the_page_cannot_show_does_not_count() {
    let mut w = World::empty("conclusion_words");
    let id = at_gate(&mut w, "a");
    w.text(id, 90, "handoff", "還沒查過的");
    w.exec("UPDATE texts SET words = 'waiting' WHERE run = 90", []);
    see(&w, id, 1, "可以").unwrap();
    close(&w, id, &sha(&w, id)).unwrap();
}

/// 不收的：沒停在這一關、版號不對、那句空白或太長、沒有這件。什麼都不寫。
#[test]
fn what_cannot_be_recorded() {
    let mut w = World::empty("conclusion_refused");
    let id = at_gate(&mut w, "a");
    let talking = w.open("b", "還在談的", TABLE, true);
    let looking = w.open("c", "停在看看法的", TABLE, true);
    give(&w, looking, "take", "先不要換");
    assert_eq!(at(&w, looking), "look");
    let before = dump(&w.db);
    let long = "長".repeat(SAID_MAX + 1);
    for (job, n, said, want) in [
        (talking, 1, "可以", "沒有停在看結論"),
        (looking, 1, "可以", "沒有停在看結論"),
        (id, 0, "可以", "現在是第 1 版"),
        (id, 2, "可以", "現在是第 1 版"),
        (id, 1, " \n", "空白"),
        (id, 1, &long, "最多 500 個"),
    ] {
        let why = why(see(&w, job, n, said));
        assert!(why.contains(want), "工作 {job} 第 {n} 版：{why}");
    }
    let none = see(&w, 99, 1, "可以");
    assert!(matches!(none, Err(StoreError::NoSuchJob(99))), "{none:?}");
    assert_eq!(dump(&w.db), before, "不收卻寫了");
    see(&w, id, 1, &"長".repeat(SAID_MAX)).unwrap();
}

/// 〔做到好〕與統籌工作先給的同意，走到這一關照樣停；記過看過也不會自己收。
#[test]
fn earlier_agreements_do_not_pass_it() {
    let mut w = World::empty("conclusion_grants");
    let lead = w.open("lead", "門市庫存上線", LEAD, true);
    let kid = foreman::store::NewJob {
        snapshot: snapshot_of(TABLE, "做一件事"),
        given: BTreeMap::new(),
        opening: foreman::store::Opening::StartNow,
        ..new_job("底下的討論")
    };
    let kid = w.h.open_job_under(kid, Some(lead)).unwrap();
    let own = w.open("own", "自己勾的", TABLE, true);
    for (job, what) in [
        (lead, "children_plan"),
        (own, "through"),
        (own, "plan"),
        (kid, "through"),
    ] {
        w.put(
            "grants",
            json!({"job_id": job, "what": what, "given": 1, "actor": "web", "at": 1}),
        );
    }
    for id in [own, kid] {
        to_gate(&w, id);
        see(&w, id, 1, "可以").unwrap();
        // 隨便再寫一筆，讓它有機會照勾過關。
        w.you_said(id, "順便一提");
        assert_eq!(at(&w, id), "see", "工作 {id} 被先給的同意帶過去了");
    }
}
