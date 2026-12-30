//! 看結論那一關：這一版結論在編輯器裡給使用者看過，網頁按的才收；沒看過、舊的那版、指令下的都不收。
//! 記「給他看過了」不算核准：只多一列紀錄，工作的狀態、版本號、歷史都不變。先給的同意過不了這一關。
//! 還沒收掉之前，結論列的剩下的事不開工、首頁收尾三欄都沒有；放棄得掉，剩下的事同一筆記成不用做。
//!
//! 邊界：真的資料檔與寫入的執行緒，直接從寫入那層送；誰下的指令收不收在 `inbox_who.rs`、`readme_who.rs`，
//! 指令印的字與結束碼在 `cli_job.rs`。步驟表是這裡自帶的（格子跟 `tables/topic.toml` 一樣、多這一關），
//! 正式的表還沒有這一關。
//! 保護不到：AI 沒給他看就記（程式認不出來）。
#![allow(clippy::unwrap_used, clippy::expect_used)]

mod store_common;
mod web_store;

use foreman::store::said::{Gave, Said, SaidLeftover};
use foreman::store::{
    Act, Actor, By, Check, JobId, LeftoverRow, Move, Project, Readable, ReopenAct, Reopening,
    SAID_MAX, SeenWrite, SettleAct, SettleHow, Shelf, StoreError, TakeBackAct, Words,
};
use foreman_core::criteria::Report;
use foreman_core::decide::{Event, Refusal, Status};
use foreman_core::start::{Gate, gate};
use serde_json::json;
use std::collections::BTreeMap;
use store_common::{NOW, dump, mark_checked, new_job, readable, snapshot_of};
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
    give_list(w, id, kind, body, vec![left("通知倉庫", "you", "寄一封信")]);
}

fn give_list(w: &World, id: JobId, kind: &str, body: &str, list: Vec<SaidLeftover>) {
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
            leftovers: Some(list),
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

fn words(s: &str) -> Words {
    Words::new(s).unwrap()
}

fn item(what: &str, kind: &str) -> SaidLeftover {
    SaidLeftover {
        drop_as: (kind == "drop").then(|| "stale".to_string()),
        ..left(what, kind, "照畫面改")
    }
}

/// 登記好、查過的專案：另開一件要它。
fn registered(w: &World) {
    let project = Project {
        name: "foreman".to_string(),
        path: "/work/foreman".to_string(),
        remote: None,
        branch: "main".to_string(),
        checks: None,
        ui_paths: None,
        lessons: None,
        pr_title: None,
        keep_running: None,
        only_you: None,
        pick: None,
    };
    w.h.set_project(project, By::Cli).unwrap();
    mark_checked(&w.db, "foreman");
}

/// 開一件，結論列了 `list`、停在看結論。
fn listed(w: &mut World, key: &'static str, title: &str, list: Vec<SaidLeftover>) -> JobId {
    listed_on(w, key, title, snapshot_of(TABLE, "做一件事"), list)
}

fn listed_on(
    w: &mut World,
    key: &'static str,
    title: &str,
    snapshot: foreman_core::snapshot::Snapshot,
    list: Vec<SaidLeftover>,
) -> JobId {
    let id = w.open_with(key, title, TABLE, true, |j| j.snapshot = snapshot);
    give(w, id, "take", "先不要換");
    w.approve(id);
    give_list(w, id, "handoff", "先不換引擎。", list);
    id
}

fn reject(w: &World, id: JobId) {
    let (run, note) = (w.run(id), "漏了為什麼".to_string());
    w.event(id, Event::Reject { run, note }, web(w, id));
}

/// 看過、收掉。
fn accept(w: &World, id: JobId) {
    let n = w.reader.conclusion(id).unwrap().unwrap().n;
    see(w, id, n, "可以").unwrap();
    close(w, id, &sha(w, id)).unwrap();
}

/// 放進別件那一塊。
fn joins(what: &str, block: i64) -> SaidLeftover {
    SaidLeftover {
        join_block: Some(block),
        block_why: Some("要一起看".to_string()),
        ..item(what, "you")
    }
}

/// 首頁「收尾」三欄：每塊裡面有哪幾件事、最近劃掉的、剛做完的工作。順序不管。
#[derive(Debug, Clone, PartialEq, Eq, Default)]
struct Home {
    blocks: Vec<Vec<String>>,
    dropped: Vec<String>,
    done: Vec<String>,
}

fn home(w: &World) -> Home {
    let all = foreman::web::data::home(&w.reader, NOW).unwrap()["wrap_up"].take();
    let text = |v: &serde_json::Value| v.as_str().unwrap().to_string();
    let list = |key: &str, of: &dyn Fn(&serde_json::Value) -> String| {
        let mut out: Vec<String> = all[key].as_array().unwrap().iter().map(of).collect();
        out.sort();
        out
    };
    let blocks = all["blocks"].as_array().unwrap().iter();
    Home {
        blocks: blocks
            .map(|b| {
                let items = b["items"].as_array().unwrap().iter();
                items.map(|l| text(&l["what"])).collect()
            })
            .collect(),
        dropped: list("dropped", &|l| text(&l["what"])),
        done: list("done", &|d| text(&d["job"]["title"])),
    }
}

fn strings(all: &[&str]) -> Vec<String> {
    all.iter().map(|s| s.to_string()).collect()
}

/// 工作 `id` 列的那件「`what`」（重寫過的取最後一份）。
fn row(w: &World, id: JobId, what: &str) -> LeftoverRow {
    let all = w.reader.leftovers(id).unwrap();
    let found = all.into_iter().rev().find(|l| l.what == what);
    found.unwrap_or_else(|| panic!("工作 {id} 沒有「{what}」"))
}

fn drop_it(w: &World, id: JobId) {
    let reason = words("不做了");
    w.mv(id, Move::Drop { reason });
}

/// 停在這關、重寫中、移到「暫停」、放進別件那塊的：列的事不開工、三欄都沒有，等它的不開始；收掉之後都有了。
#[test]
fn what_it_listed_waits_until_it_is_closed() {
    let mut w = World::empty("conclusion_hidden");
    // 別件：一件還沒談完的塊、一件已經有結果的塊。
    let other = w.wrap(
        "other",
        "別件",
        vec![item("別件的", "you"), item("談完的", "you")],
    );
    let blocks = w.reader.blocks(None).unwrap();
    let block = |what: &str| blocks.iter().find(|b| b.name == what).unwrap().id;
    let settle = SettleAct {
        item: row(&w, other, "談完的").id,
        how: SettleHow::Dropped {
            why: words("不用")
        },
        said: None,
        by: By::Cli,
    };
    w.h.settle(settle).unwrap();
    let before = Home {
        blocks: vec![strings(&["別件的"])],
        dropped: strings(&["談完的"]),
        done: strings(&["別件"]),
    };
    assert_eq!(home(&w), before);

    let three = |n: usize| {
        let name = |what: &str| format!("{what}{n}");
        vec![
            item(&name("要你"), "you"),
            item(&name("AI 做"), "ai"),
            item(&name("過期"), "drop"),
        ]
    };
    let stays = listed(&mut w, "stays", "停著的", three(1));
    let again = listed(&mut w, "again", "重寫的", three(2));
    reject(&w, again);
    let paused = listed(&mut w, "paused", "暫停的", three(3));
    w.shelve(paused, Shelf::Paused);
    let list = vec![
        joins("併進去的", block("別件的")),
        joins("併進談完的", block("談完的")),
    ];
    let joined = listed(&mut w, "joined", "併塊的", list);
    let waiter = w.open_with("waiter", "等它的", TABLE, true, |j| {
        j.after = vec![stays]
    });
    let goes = |w: &World| {
        let all = w.reader.start_candidates().unwrap();
        let one = all.into_iter().find(|c| c.job == waiter).unwrap();
        gate(&one.waits, one.not_before, NOW)
    };
    assert_eq!(home(&w), before, "還沒收掉就列出來了");
    assert_eq!(w.reader.leftovers_to_open().unwrap(), Vec::<i64>::new());
    assert_eq!(goes(&w), Gate::Wait);
    // 指到那一塊的照舊全印。
    let one = w.reader.blocks(Some(block("別件的"))).unwrap().remove(0);
    assert_eq!(one.items.len(), 2);

    accept(&w, stays);
    give_list(&w, again, "handoff", "先不換：慢的是排序。", three(2));
    accept(&w, again);
    w.shelve(paused, Shelf::ThisWeek);
    w.mv(paused, Move::Start);
    accept(&w, paused);
    accept(&w, joined);
    let after = home(&w);
    let flat: Vec<&String> = after.blocks.iter().flatten().collect();
    for what in ["要你1", "AI 做1", "要你2", "AI 做2", "要你3", "AI 做3"] {
        assert_eq!(
            flat.iter().filter(|w| **w == what).count(),
            1,
            "{what}：{after:?}"
        );
    }
    assert!(
        after.blocks.contains(&strings(&["別件的", "併進去的"])),
        "{after:?}"
    );
    assert!(
        after.blocks.contains(&strings(&["談完的", "併進談完的"])),
        "{after:?}"
    );
    assert_eq!(
        after.dropped,
        strings(&["談完的", "過期1", "過期2", "過期3"])
    );
    assert_eq!(
        after.done,
        strings(&["併塊的", "停著的", "別件", "暫停的", "重寫的"])
    );
    assert_eq!(w.reader.leftovers_to_open().unwrap().len(), 3);
    assert_eq!(goes(&w), Gate::Go);
}

/// 結論放了 6 天才收掉：從收掉那天起照樣列；從沒看過就放棄的，AI 早先劃掉的不列，放棄時記成不用做的照列。
#[test]
fn a_late_close_still_shows_for_three_days() {
    let mut w = World::empty("conclusion_late");
    w.at(6 * 1440);
    let two = |a: &str, b: &str| vec![item(a, "you"), item(b, "drop")];
    let id = listed(&mut w, "a", "放很久的", two("要你", "過期"));
    let never = listed(&mut w, "b", "沒看就放棄的", two("沒人看", "早就過期"));
    w.wrap("c", "沒有這一關的", two("還沒談", "舊的過期"));
    w.at(60);
    accept(&w, id);
    drop_it(&w, never);
    let got = home(&w);
    assert_eq!(got.done, strings(&["放很久的"]), "{got:?}");
    assert_eq!(got.dropped, strings(&["沒人看", "過期"]));
    assert_eq!(got.blocks, [strings(&["要你"]), strings(&["還沒談"])]);
}

/// 還沒收掉就放棄：停在這關、重寫中、暫停中、併進別件都放得掉，剩下的事同一筆記成不用做、寫明原因，拿得回來。
/// 收掉之後還有剩下的事，照舊放棄不了。
#[test]
fn it_can_be_dropped_before_it_is_closed() {
    let mut w = World::empty("conclusion_dropped");
    w.publish_small_fix();
    registered(&w);
    let list = || vec![item("要你", "you"), item("過期", "drop")];
    let into = w.open("into", "併進的", TABLE, true);
    let stays = listed(&mut w, "stays", "停著的", list());
    let again = listed(&mut w, "again", "重寫的", list());
    reject(&w, again);
    let paused = listed(&mut w, "paused", "暫停的", list());
    w.shelve(paused, Shelf::Paused);
    let merged = listed(&mut w, "merged", "併掉的", list());
    let closed = listed(&mut w, "closed", "收掉的", list());
    accept(&w, closed);
    for id in [stays, again, paused] {
        drop_it(&w, id);
    }
    w.mv(merged, Move::MergeInto { into });
    for id in [stays, again, paused, merged] {
        assert_eq!(now(&w, id).row.job.status, Status::Cancelled, "工作 {id}");
        let how = |what: &str| (row(&w, id, what).state, row(&w, id, what).how);
        let want = (
            "dropped".to_string(),
            Some("結論還沒收掉就放棄了".to_string()),
        );
        assert_eq!(how("要你"), want, "工作 {id}");
        assert_eq!(
            how("過期").1.as_deref(),
            Some("看過現在的畫面"),
            "AI 劃掉的原因被改掉"
        );
    }
    let got = home(&w);
    assert_eq!(got.done, strings(&["收掉的"]), "沒收掉就放棄的不算剛做完");
    assert_eq!(
        got.dropped.iter().filter(|d| *d == "要你").count(),
        4,
        "{got:?}"
    );

    let back = |item: i64| {
        let why = words("還是要做");
        w.h.take_back(TakeBackAct {
            item,
            why,
            by: By::Web,
        })
    };
    assert!(back(row(&w, stays, "要你").id).unwrap().opened.is_some());

    let seen = now(&w, closed).row.version;
    let refused = store_common::drop_job(&w.h, closed, "不做了", Actor::Web { seen });
    let open = matches!(refused, Err(StoreError::LeftoversOpen { count: 1, .. }));
    assert!(open, "{refused:?}");
}

/// 停在這關就放棄、再按〔重新開啟〕：原本那幾件各只有一份，仍是「不用做」。
#[test]
fn reopening_a_dropped_one_does_not_double_what_it_listed() {
    let mut w = World::empty("conclusion_reopened");
    registered(&w);
    let list = vec![item("要你", "you"), item("過期", "drop")];
    w.publish(snapshot_of(TABLE, "做一件事"));
    let id = listed(&mut w, "a", "放棄又開的", list);
    drop_it(&w, id);
    let actor = web(&w, id);
    let done = w.h.reopen(ReopenAct { job: id, actor }).unwrap();
    let Reopening::Done(done) = done else {
        panic!("{done:?}");
    };
    let states = |job| -> Vec<(String, String)> {
        let all = w.reader.leftovers(job).unwrap().into_iter();
        all.map(|l| (l.what, l.state)).collect()
    };
    let pair = |what: &str| (what.to_string(), "dropped".to_string());
    assert_ne!(done.job, id);
    assert_eq!(states(id), [pair("要你"), pair("過期")]);
    assert_eq!(states(done.job), []);
}

/// 沒有這一關的表：交過清單、還沒走到收尾就放棄的，照舊算剛做完，劃掉的照舊列。
#[test]
fn tables_without_it_are_listed_as_before() {
    let mut w = World::empty("conclusion_without");
    let gate = "id = \"see\"\nkind = \"gate\"\ntitle = \"看結論\"\nask = \"conclusion\"\nreject_to = \"conclude\"";
    let plain = TABLE.replace(gate, "id = \"see\"\nkind = \"ai\"\nprompt = \"p/a.md\"");
    assert_ne!(plain, TABLE);
    let id = w.open("a", "舊流程的", &plain, true);
    give(&w, id, "take", "先不要換");
    w.approve(id);
    let list = vec![item("過期", "drop")];
    give_list(&w, id, "handoff", "先不換引擎。", list);
    let want = Home {
        blocks: vec![],
        dropped: strings(&["過期"]),
        done: strings(&["舊流程的"]),
    };
    assert_eq!(home(&w), want);
    drop_it(&w, id);
    assert_eq!(home(&w), want);
}

/// 一件的狀態、一件的步驟表讀不出來：首頁整包照樣出得來、別件的塊都在；因為「有人在做」劃掉的，
/// 那件放棄時放回還沒收掉的來源，讀不出來的那件不動、也不擋別件放棄。
#[test]
fn a_broken_job_does_not_take_the_page_down() {
    let mut w = World::empty("conclusion_broken");
    let busy = w.open("busy", "在做的", TABLE, true);
    let taken = |what: &str| SaidLeftover {
        drop_as: Some("taken".to_string()),
        by_job: Some(busy),
        ..item(what, "drop")
    };
    let own = |what: &str| vec![item(what, "you"), taken("有人在做的")];
    let good = listed(&mut w, "good", "好的", own("好的列的"));
    // 同內容的表只存一份、大家共用：壞的那件另發一份。
    let snapshot = snapshot_of(TABLE, "只給壞表用");
    let bad = listed_on(&mut w, "bad", "表壞了", snapshot, own("表壞的列的"));
    let lost = listed(
        &mut w,
        "lost",
        "狀態壞了",
        vec![item("狀態壞的列的", "you")],
    );
    w.open_with("shop", "別的專案", web_store::WRAP_FLOW, true, |j| {
        j.project = "shop".to_string();
    });
    let shop = w.ids["shop"];
    give_list(&w, shop, "handoff", "好了", vec![item("別的專案的", "you")]);
    let fp = now(&w, bad).row.fingerprint;
    w.exec(
        "UPDATE snapshots SET body = x'00' WHERE fingerprint = ?1",
        [fp],
    );
    let sql = "UPDATE jobs SET state = '{\"x\":1}', version = version + 1 WHERE id = ?1";
    w.exec(sql, [lost]);

    // 讀不出來的當成沒有這一關，照舊列。
    let blocks = |w: &World| -> Vec<String> { home(w).blocks.concat() };
    assert_eq!(
        blocks(&w),
        strings(&["表壞的列的", "狀態壞的列的", "別的專案的"])
    );
    assert_eq!(w.reader.blocks_to_join("shop").unwrap().len(), 1);

    drop_it(&w, busy);
    let state = |id| row(&w, id, "有人在做的").state;
    assert_eq!(
        (state(good).as_str(), state(bad).as_str()),
        ("open", "dropped")
    );
    assert!(
        !blocks(&w).contains(&"有人在做的".to_string()),
        "收掉之前先不列"
    );
    accept(&w, good);
    assert!(blocks(&w).contains(&"有人在做的".to_string()));
}
