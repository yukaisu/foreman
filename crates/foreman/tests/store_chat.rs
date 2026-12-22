//! 對話（`chat` 表）的寫入：你在網頁說的一句、AI 讀到了、AI 說的話、在做什麼。
//!
//! 1. 你說一句（〔送出〕，不重試的那幾種）：存著、還沒送到，版本號不加（不然你一邊看一邊打字會一直畫面過期）；空白的不收。
//! 2. AI 格子失敗停下時帶話重試：那句跟重試同一筆交易，版本號只加一；重試被拒（編號不對）那句也不留。
//! 3. 記帳寫對話（`Ledger::Chat`）：AI 說的同一段重送只寫一次；讀到只填還沒送到、是這件的那幾句，第一次讀到算數；
//!    都不加版本號。
//! 4. 在做什麼（`runs.doing`）：只寫還沒結束的那一次執行；結束後送來的不寫。
//!
//! 邊界：真的資料檔與寫入的執行緒，時間固定。沒有工人與巡查（`chat_flow.rs` 走整條）。
#![allow(clippy::unwrap_used, clippy::expect_used)]

mod store_common;

use foreman::store::chat::{AiSaid, Heard, RunChat};
use foreman::store::read::Reader;
use foreman::store::writer::Handle;
use foreman::store::{Act, Actor, JobId, Ledger, LedgerAct, MarkAct, StoreError};
use foreman_core::decide::{Event, Status};
use rusqlite::Connection;
use std::path::{Path, PathBuf};
use store_common::{NOW, open_writer, readable, send, started_walk_job, temp_dir};

fn db(dir: &Path) -> PathBuf {
    dir.join("foreman.db")
}

fn version(dir: &Path, job: JobId) -> i64 {
    let r = Reader::open(&db(dir)).unwrap();
    readable(r.job(job).unwrap().unwrap()).row.version
}

fn status(dir: &Path, job: JobId) -> Status {
    let r = Reader::open(&db(dir)).unwrap();
    readable(r.job(job).unwrap().unwrap()).row.job.status
}

/// 這件你說的每一句：（字, 哪次執行讀到, 幾點讀到）。
fn yours(dir: &Path, job: JobId) -> Vec<(String, Option<i64>, Option<i64>)> {
    let c = Connection::open(db(dir)).unwrap();
    let mut st = c
        .prepare("SELECT text, run, delivered_at FROM chat WHERE job_id = ?1 AND who = 'you' ORDER BY id")
        .unwrap();
    st.query_map([job], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))
        .unwrap()
        .collect::<Result<_, _>>()
        .unwrap()
}

fn say(h: &Handle, job: JobId, text: &str) -> Result<Option<i64>, StoreError> {
    h.mark(MarkAct::Say {
        job,
        text: text.to_string(),
        now: NOW,
    })
}

fn chat(h: &Handle, job: JobId, c: RunChat) {
    h.ledger(LedgerAct {
        job,
        run: c.run,
        write: Ledger::Chat(c),
    })
    .unwrap();
}

#[test]
fn saying_a_line_keeps_it_unsent_without_bumping() {
    let dir = temp_dir("chat-say");
    let w = open_writer(&dir);
    let h = w.handle();
    let job = h.open_job(started_walk_job("插話", false)).unwrap();
    let before = version(&dir, job);
    let got = say(&h, job, "欄位順序照畫面上的").unwrap();
    assert_eq!(got, Some(before), "回的是現在的版本號");
    assert_eq!(version(&dir, job), before, "說一句不加版本號");
    assert_eq!(
        yours(&dir, job),
        vec![("欄位順序照畫面上的".to_string(), None, None)]
    );
    let r = Reader::open(&db(&dir)).unwrap();
    let unsent = r.unsent_chat(job).unwrap();
    assert_eq!(unsent.len(), 1);
    assert_eq!(unsent[0].text, "欄位順序照畫面上的");
    assert!(say(&h, job, "   ").is_err(), "空白的不收");
    assert_eq!(yours(&dir, job).len(), 1);
}

#[test]
fn retrying_with_a_line_writes_both_in_one_go() {
    let dir = temp_dir("chat-retry");
    let w = open_writer(&dir);
    let h = w.handle();
    let job = h.open_job(started_walk_job("失敗後帶話", false)).unwrap();
    let failed = Event::Failed {
        run: 1,
        reason: "測試紅了".to_string(),
    };
    send(&h, job, failed, Actor::Program).unwrap();
    let waiting = status(&dir, job);
    assert!(matches!(waiting, Status::WaitingYou { .. }), "{waiting:?}");
    let run = waiting.run().unwrap();
    let before = version(&dir, job);
    // 編號不對的重試被拒：那句也不留（同一筆交易）。
    let wrong = Act {
        you_said: Some("日期用台北時間".to_string()),
        ..Act::new(
            job,
            Event::Retry { run: run + 9 },
            Actor::Web { seen: before },
        )
    };
    assert!(h.apply(wrong).is_err());
    assert!(yours(&dir, job).is_empty(), "重試被拒，那句不留");
    assert_eq!(version(&dir, job), before);
    let act = Act {
        you_said: Some("日期用台北時間".to_string()),
        ..Act::new(job, Event::Retry { run }, Actor::Web { seen: before })
    };
    let applied = h.apply(act).unwrap();
    assert_eq!(applied.version, before + 1, "跟重試同一筆，只加一");
    assert_eq!(version(&dir, job), before + 1);
    assert!(
        matches!(status(&dir, job), Status::Running { .. }),
        "回到在做"
    );
    assert_eq!(
        yours(&dir, job),
        vec![("日期用台北時間".to_string(), None, None)]
    );
}

#[test]
fn ledger_chat_writes_once_and_first_heard_counts() {
    let dir = temp_dir("chat-ledger");
    let w = open_writer(&dir);
    let h = w.handle();
    let job = h.open_job(started_walk_job("讀到", false)).unwrap();
    let other = h.open_job(started_walk_job("別件", false)).unwrap();
    say(&h, job, "先別動結帳頁").unwrap();
    say(&h, other, "別件的話").unwrap();
    let r = Reader::open(&db(&dir)).unwrap();
    let mine = r.unsent_chat(job).unwrap()[0].id;
    let theirs = r.unsent_chat(other).unwrap()[0].id;
    let before = version(&dir, job);
    let said = |n: u64, text: &str| AiSaid {
        n,
        at: NOW + 1_000,
        text: text.to_string(),
    };
    let first = RunChat {
        run: 1,
        heard: vec![
            Heard {
                id: mine,
                at: NOW + 2_000,
            },
            // 別件的那句不會被這件的讀到填掉。
            Heard {
                id: theirs,
                at: NOW + 2_000,
            },
        ],
        said: vec![said(1, "收到，先不動結帳頁")],
        ..RunChat::default()
    };
    chat(&h, job, first.clone());
    // 巡查重開後重讀同一份：AI 說的同一段只寫一次，讀到的時間不被後來的蓋掉。
    let again = RunChat {
        heard: vec![Heard {
            id: mine,
            at: NOW + 9_000,
        }],
        said: vec![said(1, "收到，先不動結帳頁"), said(2, "改好了")],
        ..first
    };
    chat(&h, job, again);
    assert_eq!(
        yours(&dir, job),
        vec![("先別動結帳頁".to_string(), Some(1), Some(NOW + 2_000))]
    );
    assert_eq!(
        yours(&dir, other),
        vec![("別件的話".to_string(), None, None)],
        "別件的那句還是沒送到"
    );
    let rows = r.chat_of(job).unwrap();
    let ai: Vec<&str> = rows
        .iter()
        .filter(|c| c.who == "ai")
        .map(|c| c.text.as_str())
        .collect();
    assert_eq!(ai, vec!["收到，先不動結帳頁", "改好了"]);
    assert_eq!(version(&dir, job), before, "記帳不加版本號");
    assert!(r.unsent_chat(job).unwrap().is_empty());
}

#[test]
fn doing_is_written_only_on_the_open_run() {
    let dir = temp_dir("chat-doing");
    let w = open_writer(&dir);
    let h = w.handle();
    let job = h.open_job(started_walk_job("在做什麼", false)).unwrap();
    let doing = |run: u64, text: &str| RunChat {
        run,
        doing: Some(text.to_string()),
        ..RunChat::default()
    };
    let read = |run: i64| -> Option<String> {
        let c = Connection::open(db(&dir)).unwrap();
        c.query_row(
            "SELECT doing FROM runs WHERE job_id = ?1 AND run = ?2",
            [job, run],
            |r| r.get(0),
        )
        .unwrap()
    };
    let before = version(&dir, job);
    chat(&h, job, doing(1, "先讀 export.py"));
    assert_eq!(read(1).as_deref(), Some("先讀 export.py"));
    chat(&h, job, doing(1, "改匯出指令"));
    assert_eq!(read(1).as_deref(), Some("改匯出指令"));
    assert_eq!(version(&dir, job), before, "在做什麼不加版本號");
    let failed = Event::Failed {
        run: 1,
        reason: "測試紅了".to_string(),
    };
    send(&h, job, failed, Actor::Program).unwrap();
    chat(&h, job, doing(1, "結束後才到的"));
    assert_eq!(read(1).as_deref(), Some("改匯出指令"), "結束的那次不再改");
}
