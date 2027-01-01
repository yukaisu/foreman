//! 按了就會合進去的那一下，你在〔對話〕說過、還沒有 AI 照做的話要先看過（`store/apply.rs` 的 `words_left`）。
//!
//! 1. 停在合併那關：核准沒帶你看到的是哪一句、看完又多一句、編號不是這件裡你說的，都不收、什麼都沒寫；帶對了就合，
//!    那幾句之後不再給任何 AI。
//! 2. 停在合併那格沒做完（或不過、會原地重跑的）：重試一樣要帶；指令帶不了，回 `WordsWaiting`。
//! 3. 不會合進去的不擋：PR 已經合掉、沒有 PR、合併那格不過而重試會先回到等檢查。
//! 4. 〔做到好〕開著、正在合時說一句再按〔停止〕：之後一樣要帶。
//! 5. 說了不用的，工人晚到的「讀到」不會改它。
//! 6. 停在合併那格按〔送回修正〕：有話時直接到寫程式那格、〔做到好〕關掉；沒有話時照舊先回等檢查（`returned_at_gate` 拿掉會紅）。
//!
//! 會合進去是哪幾種由 `github::merges_next` 判，把 `words_left` 裡查剩幾句的那段拿掉，1、2、4 會紅；`merges_next` 永遠回真，3 會紅。
//! 邊界：真的資料檔與寫入的執行緒，直接送寫入那層；格子的結果由測試交。網頁那個入口在 `web_press_table.rs`。
#![allow(clippy::unwrap_used, clippy::expect_used)]

mod store_common;
mod web_store;

use foreman::store::chat::{Heard, RunChat};
use foreman::store::{
    Act, Actor, Check, GrantAct, GrantWhat, JobId, Ledger, PrSaid, Readable, StoreError,
};
use foreman_core::criteria::Report;
use foreman_core::decide::{Event, Status, Why};
use rusqlite::Connection;
use std::collections::BTreeMap;
use store_common::{dump, readable};
use web_store::World;

/// 寫程式 → 等檢查 → 合併那關 → 合併 → 交接。
const TABLE: &str = r#"format = 5
name = "words"
title = "合併前看你說過的話"

[[step]]
id = "workspace"
kind = "program"
action = "open-workspace"

[[step]]
id = "branch"
kind = "program"
action = "open-branch"

[[step]]
id = "code"
kind = "ai"
prompt = "p/a.md"
gives = ["pr"]

[[step]]
id = "ci"
kind = "program"
action = "fake-external"
on_fail = { back_to = "code", max = 3 }

[[step]]
id = "ok"
kind = "gate"
title = "合併"
ask = "merge"
reject_to = "code"

[[step]]
id = "land"
kind = "program"
action = "merge"
on_fail = { back_to = "ci", max = 1 }

[[step]]
id = "handoff"
kind = "ai"
prompt = "p/a.md"
gives = ["handoff"]
"#;

const HEAD: &str = "a1b2c3";

fn now(w: &World, id: JobId) -> Readable {
    readable(w.reader.job(id).unwrap().unwrap())
}

/// 停在哪一格、是不是停著等你。
fn at(w: &World, id: JobId) -> (String, bool) {
    let r = now(w, id);
    let (step, waits) = match r.row.job.status {
        Status::Running { step, .. } => (step, false),
        Status::WaitingYou { step, .. } => (step, true),
        other => panic!("沒停在哪一格：{other:?}"),
    };
    (r.table.unwrap().steps[step].id.clone(), waits)
}

fn is_at(w: &World, id: JobId, step: &str, waits: bool) {
    assert_eq!(at(w, id), (step.to_string(), waits));
}

fn pass(w: &World, id: JobId) {
    let run = w.run(id);
    let event = Event::Passed {
        run,
        facts: BTreeMap::new(),
        children: None,
        report: Report::default(),
    };
    let pr = (at(w, id).0 == "ci").then(|| PrSaid {
        number: 7,
        url: "https://github.com/example/shop/pull/7".to_string(),
        head: HEAD.to_string(),
        state: "mergeable".to_string(),
        updated_at: None,
        carried: false,
        others: None,
        latest: true,
        local_only: false,
        resolved: None,
        only_you: None,
    });
    w.h.apply(Act {
        pr,
        ..Act::new(id, event, Actor::Program)
    })
    .unwrap();
}

/// 開一件走到停在合併那關。
fn at_merge_gate(w: &mut World, key: &'static str, table: &str) -> JobId {
    let id = w.open(key, "首頁加匯出", table, true);
    while !at(w, id).1 {
        pass(w, id);
    }
    is_at(w, id, "ok", true);
    id
}

/// 停在合併那格沒做完。
fn stuck_in_merge(w: &mut World, key: &'static str) -> JobId {
    let id = at_merge_gate(w, key, TABLE);
    approve(w, id, None).unwrap();
    is_at(w, id, "land", false);
    broken(w, id, "GitHub 一直回錯");
    id
}

fn broken(w: &World, id: JobId, reason: &str) {
    let run = w.run(id);
    let reason = reason.to_string();
    w.event(id, Event::Broken { run, reason }, Actor::Program);
    is_at(w, id, "land", true);
}

/// 網頁按〔合併〕：帶看到的那一版；`said` 是看到的最後一句。
fn approve(w: &World, id: JobId, said: Option<i64>) -> Result<(), StoreError> {
    let r = now(w, id);
    let run = w.run(id);
    let actor = Actor::Web {
        seen: r.row.version,
    };
    let check = Check::Pr {
        number: 7,
        head: Some(HEAD.to_string()),
        approve: true,
    };
    let act = Act {
        check: Some(check),
        words_seen: said,
        ..Act::new(id, Event::Approve { run }, actor)
    };
    w.h.apply(act).map(|_| ())
}

fn retry(w: &World, id: JobId, actor: Option<Actor>, said: Option<i64>) -> Result<(), StoreError> {
    let r = now(w, id);
    let run = w.run(id);
    let web = Actor::Web {
        seen: r.row.version,
    };
    let act = Act {
        words_seen: said,
        ..Act::new(id, Event::Retry { run }, actor.unwrap_or(web))
    };
    w.h.apply(act).map(|_| ())
}

/// 說一句，回它的編號。
fn say(w: &World, id: JobId, text: &str) -> i64 {
    w.you_said(id, text);
    let c = Connection::open(&w.db).unwrap();
    c.query_row("SELECT max(id) FROM chat", [], |r| r.get(0))
        .unwrap()
}

/// 還會交給 AI 的那幾句。
fn left(w: &World, id: JobId) -> Vec<String> {
    let all = w.reader.unsent_chat(id).unwrap();
    all.into_iter().map(|l| l.text).collect()
}

/// 不收、回畫面過期、資料檔一個字沒變。
fn refused(w: &World, what: &str, press: impl FnOnce() -> Result<(), StoreError>) {
    let before = dump(&w.db);
    let got = press();
    assert!(
        matches!(got, Err(StoreError::Stale { .. })),
        "{what}：{got:?}"
    );
    assert_eq!(before, dump(&w.db), "{what}：資料檔變了");
}

#[test]
fn waiting_words_must_be_seen_before_the_merge_gate_lets_it_through() {
    let mut w = World::empty("words-gate");
    let id = at_merge_gate(&mut w, "a", TABLE);
    let first = say(&w, id, "先別合，還要加匯出");
    refused(&w, "沒帶看到哪一句", || approve(&w, id, None));
    let second = say(&w, id, "欄位也要");
    refused(&w, "看完又多一句", || approve(&w, id, Some(first)));
    assert_eq!(left(&w, id).len(), 2, "不收的那次也不能把看過的收掉");
    approve(&w, id, Some(second)).unwrap();
    is_at(&w, id, "land", false);
    assert!(left(&w, id).is_empty(), "說了不用的不再給任何 AI");
    let settled = w.reader.one_read(|s| s.chat(id)).unwrap();
    assert!(settled.iter().all(|c| c.settled_at.is_some()));
    assert!(settled.iter().all(|c| c.delivered_at.is_none()));
}

/// 給一個不是這件裡你說的編號，不能把沒看過的也收掉。
#[test]
fn waiting_words_only_take_a_number_of_your_own_line_in_this_job() {
    let mut w = World::empty("words-number");
    let id = at_merge_gate(&mut w, "a", TABLE);
    let other = at_merge_gate(&mut w, "b", TABLE);
    let mine = say(&w, id, "先別合");
    let theirs = say(&w, other, "別件的一句");
    w.put(
        "chat",
        serde_json::json!({"job_id": id, "who": "ai", "text": "好", "at": 1, "run": 1, "seq": 1}),
    );
    let ai = theirs + 1;
    for (what, n) in [("別件的", theirs), ("AI 的", ai), ("沒有這句", 9_999)] {
        refused(&w, what, || approve(&w, id, Some(n)));
    }
    approve(&w, id, Some(mine)).unwrap();
    assert_eq!(left(&w, other).len(), 1, "別件的那句不動");
}

#[test]
fn waiting_words_also_hold_the_retry_inside_the_merge_step() {
    let mut w = World::empty("words-step");
    let id = stuck_in_merge(&mut w, "a");
    let first = say(&w, id, "先別合，還要加匯出");
    refused(&w, "沒帶看到哪一句", || retry(&w, id, None, None));
    let second = say(&w, id, "欄位也要");
    refused(&w, "看完又多一句", || {
        retry(&w, id, None, Some(first))
    });
    retry(&w, id, None, Some(second)).unwrap();
    is_at(&w, id, "land", false);
    assert!(left(&w, id).is_empty());
}

/// 不過、那格沒寫退回到哪：重試原地重跑，一樣會合進去。
#[test]
fn waiting_words_hold_a_failed_merge_that_would_run_again_in_place() {
    let table = TABLE.replace("on_fail = { back_to = \"ci\", max = 1 }\n", "");
    let mut w = World::empty("words-in-place");
    let id = at_merge_gate(&mut w, "a", &table);
    approve(&w, id, None).unwrap();
    let (run, reason) = (w.run(id), "PR 被關掉了".to_string());
    w.event(id, Event::Failed { run, reason }, Actor::Program);
    is_at(&w, id, "land", true);
    let line = say(&w, id, "先別合");
    refused(&w, "沒帶看到哪一句", || retry(&w, id, None, None));
    retry(&w, id, None, Some(line)).unwrap();
    is_at(&w, id, "land", false);
}

#[test]
fn waiting_words_send_the_command_line_to_the_web() {
    let mut w = World::empty("words-cli");
    let id = stuck_in_merge(&mut w, "a");
    say(&w, id, "先別合");
    say(&w, id, "還要加匯出");
    let before = dump(&w.db);
    let seen = now(&w, id).row.version;
    let got = retry(&w, id, Some(Actor::Cli { seen }), None).unwrap_err();
    assert!(
        matches!(got, StoreError::WordsWaiting { count: 2, .. }),
        "{got:?}"
    );
    assert!(got.to_string().contains("請到新首頁"), "{got}");
    assert_eq!(before, dump(&w.db));
    // 停在合併那關的照舊先說合併只在網頁收。
    let gate = at_merge_gate(&mut w, "b", TABLE);
    say(&w, gate, "先別合");
    let (run, seen) = (w.run(gate), now(&w, gate).row.version);
    let act = Act::new(gate, Event::Approve { run }, Actor::Cli { seen });
    let got = w.h.apply(act).unwrap_err();
    assert!(matches!(got, StoreError::MergeOnWeb { .. }), "{got:?}");
}

/// 知道 PR 已經合掉的不擋，那句留給交接。
#[test]
fn waiting_words_do_not_hold_what_is_already_merged() {
    let mut w = World::empty("words-merged");
    let gate = at_merge_gate(&mut w, "gate", TABLE);
    let step = stuck_in_merge(&mut w, "step");
    w.exec("UPDATE prs SET state = 'merged'", []);
    say(&w, gate, "還要加匯出");
    say(&w, step, "還要加匯出");
    approve(&w, gate, None).unwrap();
    retry(&w, step, None, None).unwrap();
    for id in [gate, step] {
        is_at(&w, id, "land", false);
        assert_eq!(left(&w, id), ["還要加匯出"], "那句還要給交接的 AI");
    }
}

/// 沒有 PR 就沒有東西會合進去，指令也照收。
#[test]
fn waiting_words_do_not_hold_a_merge_gate_without_a_pr() {
    let mut w = World::empty("words-no-pr");
    let id = at_merge_gate(&mut w, "a", TABLE);
    w.exec("DELETE FROM prs", []);
    say(&w, id, "還要加匯出");
    let (run, seen) = (w.run(id), now(&w, id).row.version);
    let act = Act::new(id, Event::Approve { run }, Actor::Cli { seen });
    w.h.apply(act).unwrap();
    is_at(&w, id, "land", false);
    assert_eq!(left(&w, id).len(), 1);
}

/// 合併那格不過、退回次數用完停下：重試會先回到等檢查，之後再過合併那關，在那裡才看。
#[test]
fn waiting_words_do_not_hold_a_retry_that_goes_back_before_the_merge_gate() {
    let mut w = World::empty("words-back");
    let id = at_merge_gate(&mut w, "a", TABLE);
    for _ in 0..2 {
        if !at(&w, id).1 {
            pass(&w, id);
        }
        approve(&w, id, None).unwrap();
        let (run, reason) = (w.run(id), "主分支動過".to_string());
        w.event(id, Event::Failed { run, reason }, Actor::Program);
    }
    let status = now(&w, id).row.job.status;
    let why = matches!(
        &status,
        Status::WaitingYou {
            why: Why::Failed { .. },
            ..
        }
    );
    assert!(why, "要停在不過：{status:?}");
    is_at(&w, id, "land", true);
    let line = say(&w, id, "先別合");
    retry(&w, id, None, None).unwrap();
    is_at(&w, id, "ci", false);
    pass(&w, id);
    is_at(&w, id, "ok", true);
    refused(&w, "到了合併那關才看", || approve(&w, id, None));
    approve(&w, id, Some(line)).unwrap();
}

/// 〔做到好〕開著、正在合時說一句，按〔停止〕停下：之後的重試一樣要帶。
#[test]
fn waiting_words_said_while_merging_are_held_after_stop() {
    let mut w = World::empty("words-halt");
    let id = w.open("a", "首頁加匯出", TABLE, true);
    let through = |on: bool| {
        let seen = now(&w, id).row.version;
        w.h.grant(GrantAct {
            job: id,
            what: GrantWhat::Through,
            on,
            head: None,
            actor: Actor::Web { seen },
            check: None,
        })
        .unwrap();
    };
    through(true);
    while !at(&w, id).1 {
        pass(&w, id);
    }
    approve(&w, id, None).unwrap();
    is_at(&w, id, "land", false);
    let line = say(&w, id, "先別合");
    through(false);
    is_at(&w, id, "land", true);
    refused(&w, "停下之後沒帶", || retry(&w, id, None, None));
    retry(&w, id, None, Some(line)).unwrap();
    is_at(&w, id, "land", false);
}

/// 工人讀到的回報晚到（你已經說不用了）：不改那句，畫面才不會寫成 AI 讀過。
#[test]
fn waiting_words_you_dropped_stay_dropped_when_a_late_report_comes() {
    let mut w = World::empty("words-late");
    let id = at_merge_gate(&mut w, "a", TABLE);
    let line = say(&w, id, "先別合");
    approve(&w, id, Some(line)).unwrap();
    let run = w.run(id);
    let heard = RunChat {
        run,
        heard: vec![Heard { id: line, at: 5 }],
        ..RunChat::default()
    };
    w.ledger(id, Ledger::Chat(heard));
    let all = w.reader.one_read(|s| s.chat(id)).unwrap();
    assert_eq!(all[0].delivered_at, None);
    assert!(all[0].settled_at.is_some());
}

/// 網頁按〔送回修正〕。
fn send_back(w: &World, id: JobId) {
    let r = now(w, id);
    let event = Event::SendBack {
        run: w.run(id),
        note: "照我在對話說的改".to_string(),
    };
    let actor = Actor::Web {
        seen: r.row.version,
    };
    w.h.apply(Act::new(id, event, actor)).unwrap();
}

fn through(w: &World, id: JobId) -> bool {
    let sides = w
        .reader
        .one_read(|s| s.sides(&[id], store_common::NOW))
        .unwrap();
    let on = |g: &foreman::store::snap::GrantRow| g.what == "through" && g.given;
    sides[&id].grants.iter().any(on)
}

fn turn_through_on(w: &World, id: JobId) {
    let seen = now(w, id).row.version;
    w.h.grant(GrantAct {
        job: id,
        what: GrantWhat::Through,
        on: true,
        head: None,
        actor: Actor::Web { seen },
        check: None,
    })
    .unwrap();
}

/// 〔做到好〕開著，走到合併那格沒做完停下。
fn stuck_with_through(w: &mut World) -> JobId {
    let id = w.open("a", "首頁加匯出", TABLE, true);
    turn_through_on(w, id);
    while !at(w, id).1 {
        pass(w, id);
    }
    approve(w, id, None).unwrap();
    broken(w, id, "GitHub 一直回錯");
    assert!(through(w, id));
    id
}

/// 停在合併那格、有話還沒人照做：〔送回修正〕直接到寫程式那格，那幾句還在（派工單會帶），你寫的那句也帶著，〔做到好〕關掉。
#[test]
fn waiting_words_sent_back_from_the_merge_step_go_straight_to_the_writer() {
    let mut w = World::empty("words-back-to-code");
    let id = stuck_with_through(&mut w);
    is_at(&w, id, "land", true);
    say(&w, id, "先別合，還要加匯出");
    send_back(&w, id);
    is_at(&w, id, "code", false);
    assert_eq!(left(&w, id), ["先別合，還要加匯出"]);
    let job = now(&w, id).row.job;
    assert!(
        format!("{:?}", job.feedback).contains("照我在對話說的改"),
        "{:?}",
        job.feedback
    );
    assert!(!through(&w, id), "他說了話就不是單純卡住：做到好要關掉");
}

/// 沒有話時照舊：先回等檢查，〔做到好〕不關。
#[test]
fn without_waiting_words_sending_back_goes_to_the_checks_as_before() {
    let mut w = World::empty("words-back-to-ci");
    let id = stuck_with_through(&mut w);
    send_back(&w, id);
    is_at(&w, id, "ci", false);
    assert!(through(&w, id));
}

/// 合併那格「工人不見」的次數跟著歸零，跟平常的〔送回修正〕一樣。
#[test]
fn waiting_words_sent_back_also_reset_the_lost_count_of_the_merge_step() {
    let mut w = World::empty("words-lost");
    let id = at_merge_gate(&mut w, "a", TABLE);
    approve(&w, id, None).unwrap();
    let run = w.run(id);
    w.event(id, Event::Lost { run }, Actor::Program);
    broken(&w, id, "GitHub 一直回錯");
    // 沒做完停下時照規則會歸零：手動放一次，看的是這一下有沒有清。
    w.exec(
        "UPDATE jobs SET state = json_set(state, '$.lost', json('{\"5\": 1}')), version = version + 1 WHERE id = ?1",
        [id],
    );
    assert_eq!(now(&w, id).row.job.lost.len(), 1);
    say(&w, id, "先別合");
    send_back(&w, id);
    assert!(now(&w, id).row.job.lost.is_empty());
}
