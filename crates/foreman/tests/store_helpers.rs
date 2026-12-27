//! 派過的小幫手（`helpers` 表）的寫入與讀回。
//!
//! 1. 同一份重送、資料檔重開後再送：一個小幫手還是一列，開始用第一次的，補得上後來的結束，不加工作的版本號。
//! 2. 併（`merge`）：十萬筆併成每個小幫手一筆；併過再寫跟一筆一筆寫，讀出來一樣。
//! 3. 跟結果同一筆寫（`Act::chat`）：結果被拒時一起不留。
//!
//! 邊界：真的資料檔與寫入的執行緒，時間固定。`helpers.jsonl` 怎麼讀在 `watch_tick.rs`，怎麼印在 `job_text.rs`。
#![allow(clippy::unwrap_used, clippy::expect_used)]

mod store_common;

use foreman::store::chat::RunChat;
use foreman::store::helpers::{HelperEnd, HelperNote, LINE, REPLY, ROUND, RunPlace, merge};
use foreman::store::read::Reader;
use foreman::store::writer::Handle;
use foreman::store::{Act, Actor, JobId, Ledger, LedgerAct};
use foreman_core::decide::Event;
use store_common::{NOW, open_writer, readable, started_walk_job, temp_dir};

fn start(nth: i64, at: i64) -> HelperNote {
    HelperNote {
        nth,
        kind: "Explore".to_string(),
        what: format!("找 {nth}"),
        started_at: Some(at),
        end: None,
    }
}

fn end(nth: i64, at: i64, from: &str) -> HelperNote {
    let line = from == LINE;
    HelperNote {
        started_at: None,
        end: Some(HelperEnd {
            at,
            from: from.to_string(),
            status: (from != ROUND).then(|| "completed".to_string()),
            reported: line.then_some(false),
            tools: line.then_some(3),
            ms: line.then_some(4_200),
        }),
        ..start(nth, at)
    }
}

fn chat(helpers: Vec<HelperNote>) -> RunChat {
    RunChat {
        run: 1,
        helpers,
        ..RunChat::default()
    }
}

fn put(h: &Handle, job: JobId, helpers: Vec<HelperNote>) {
    let write = Ledger::Chat(chat(helpers));
    h.ledger(LedgerAct { job, run: 1, write }).unwrap();
}

#[test]
fn sending_again_keeps_one_row_and_adds_the_end() {
    let dir = temp_dir("helpers-again");
    let db = dir.join("foreman.db");
    let got = |job| {
        let rows = Reader::open(&db).unwrap().helpers(job).unwrap();
        let place = Some(RunPlace {
            step: 0,
            ended_at: None,
            result: None,
        });
        assert!(rows.iter().all(|r| r.run == 1 && r.place == place));
        rows.into_iter().map(|r| r.helper).collect::<Vec<_>>()
    };
    let version = |job| {
        readable(Reader::open(&db).unwrap().job(job).unwrap().unwrap())
            .row
            .version
    };
    let w = open_writer(&dir);
    let job = (w.handle().open_job(started_walk_job("小幫手", false))).unwrap();
    let before = version(job);
    put(&w.handle(), job, vec![start(1, NOW), start(2, NOW + 1)]);
    // 改過的開始不蓋掉第一次的。
    put(&w.handle(), job, vec![start(1, NOW + 99)]);
    assert_eq!(got(job), [start(1, NOW), start(2, NOW + 1)]);
    drop(w);

    // 控制程式重開，整份再送一次，這次多了結束。
    let w = open_writer(&dir);
    let whole = || {
        let lines = [start(1, NOW), start(2, NOW + 1), end(1, NOW + 5, LINE)];
        merge(lines.into_iter().chain([end(3, NOW + 7, REPLY)]))
    };
    let one = HelperNote {
        end: end(1, NOW + 5, LINE).end,
        ..start(1, NOW)
    };
    // 第三個開始那行壞了：只有結束也讀得出來。
    let want = [one, start(2, NOW + 1), end(3, NOW + 7, REPLY)];
    for _ in 0..2 {
        put(&w.handle(), job, whole());
        assert_eq!(got(job), want);
    }
    assert_eq!(version(job), before, "記小幫手不加版本號");
}

/// 先看到主 AI 收到回報、後來結束行才到：換成結束行那筆（有次數與時間）；反過來不換。
/// 三筆以內的每一種先後，併過再寫跟一筆一筆寫都一樣。
#[test]
fn merging_first_gives_the_same_rows_as_writing_one_by_one() {
    let from = |list: &[HelperNote]| {
        let m = merge(list.to_vec());
        assert_eq!(m.len(), 1);
        m[0].end.clone().unwrap().from
    };
    let (reply, line) = (end(1, 5, REPLY), end(1, 6, LINE));
    assert_eq!(from(&[reply.clone(), line.clone()]), LINE);
    assert_eq!(merge([line.clone(), reply, end(1, 9, LINE)]), [line]);

    let kinds: [&dyn Fn(i64, i64) -> HelperNote; 4] = [
        &start,
        &|n, at| end(n, at, LINE),
        &|n, at| end(n, at, REPLY),
        &|n, at| end(n, at, ROUND),
    ];
    let mut orders: Vec<Vec<usize>> = (0..4).map(|a| vec![a]).collect();
    for _ in 0..2 {
        let longer: Vec<Vec<usize>> = (orders.iter())
            .flat_map(|o| (0..4).map(move |k| [o.clone(), vec![k]].concat()))
            .collect();
        orders.extend(longer);
    }
    orders.sort();
    orders.dedup();
    assert_eq!(orders.len(), 4 + 16 + 64);
    let notes = |base: i64| -> Vec<HelperNote> {
        let of = |(i, o): (i64, &Vec<usize>)| -> Vec<HelperNote> {
            let line = |(at, k): (i64, &usize)| kinds[*k](base + i, NOW + at);
            (0..).zip(o).map(line).collect()
        };
        (1..).zip(&orders).flat_map(of).collect()
    };
    let dir = temp_dir("helpers-merge");
    let w = open_writer(&dir);
    let job = (w.handle().open_job(started_walk_job("併", false))).unwrap();
    put(&w.handle(), job, notes(0));
    put(&w.handle(), job, merge(notes(1_000)));
    let rows = (Reader::open(&dir.join("foreman.db")).unwrap())
        .helpers(job)
        .unwrap();
    let (one_by_one, merged) = rows.split_at(orders.len());
    for ((a, b), order) in one_by_one.iter().zip(merged).zip(&orders) {
        let b = HelperNote {
            nth: a.helper.nth,
            what: a.helper.what.clone(),
            ..b.helper.clone()
        };
        assert_eq!(a.helper, b, "{order:?}");
    }
    assert_eq!(merged.len(), orders.len());
}

#[test]
fn a_flooded_file_becomes_one_note_per_helper() {
    let notes = (0..100_000).map(|i| match i % 2 {
        0 => start(i % 6 + 1, NOW + i),
        _ => end(i % 6 + 1, NOW + i, REPLY),
    });
    let got: Vec<i64> = merge(notes).iter().map(|n| n.nth).collect();
    assert_eq!(got, [1, 2, 3, 4, 5, 6]);
}

#[test]
fn written_together_with_the_result_or_not_at_all() {
    let dir = temp_dir("helpers-result");
    let w = open_writer(&dir);
    let h = w.handle();
    let job = h.open_job(started_walk_job("跟結果", false)).unwrap();
    let r = Reader::open(&dir.join("foreman.db")).unwrap();
    let send = |run: u64| {
        let reason = "測試紅了".to_string();
        h.apply(Act {
            chat: Some(chat(vec![start(1, NOW)])),
            ..Act::new(job, Event::Failed { run, reason }, Actor::Program)
        })
    };
    assert!(send(9).is_err(), "編號不對的結果要被拒");
    assert!(r.helpers(job).unwrap().is_empty(), "結果被拒，小幫手不留");
    send(1).unwrap();
    let place = r.helpers(job).unwrap().remove(0).place.unwrap();
    assert_eq!(place.result.as_deref(), Some("failed"));
    assert_eq!(place.ended_at, Some(NOW));
}
