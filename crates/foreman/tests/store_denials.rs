//! 被擋下的動作（`denials` 表）的寫入與讀回。
//!
//! 1. 記帳寫（`Ledger::Chat`）：同一行重送只有一列、第一次寫的算數；不加工作的版本號；讀得出是第幾格。
//! 2. 跟結果同一筆寫（`Act::chat`）：結果被拒時一起不留。
//! 3. 最近幾筆（新首頁的面板）：照執行與行數、新的在前，總數是這件全部的。
//!
//! 邊界：真的資料檔與寫入的執行緒，時間固定。從 `asks.jsonl` 挑哪幾筆在 `guard_judge.rs`、巡查怎麼讀在 `watch_tick.rs`。
#![allow(clippy::unwrap_used, clippy::expect_used)]

mod store_common;

use foreman::store::chat::RunChat;
use foreman::store::denials::Denied;
use foreman::store::read::Reader;
use foreman::store::{Act, Actor, Ledger, LedgerAct};
use foreman_core::decide::Event;
use store_common::{NOW, open_writer, readable, started_walk_job, temp_dir};

fn denied(n: u64, what: &str) -> Denied {
    Denied {
        n,
        at: NOW,
        tool: "Bash".to_string(),
        what: what.to_string(),
        layer: "claude_code".to_string(),
        by: Some("auto_mode".to_string()),
        rule: None,
        why: Some("看起來會改到別的地方".to_string()),
        agent: Some("h1".to_string()),
    }
}

fn chat(list: Vec<Denied>) -> RunChat {
    RunChat {
        run: 1,
        denied: list,
        ..RunChat::default()
    }
}

#[test]
fn the_same_line_is_kept_once_and_the_version_stays() {
    let dir = temp_dir("denials-once");
    let w = open_writer(&dir);
    let h = w.handle();
    let job = h.open_job(started_walk_job("擋下", false)).unwrap();
    let r = Reader::open(&dir.join("foreman.db")).unwrap();
    let version = || readable(r.job(job).unwrap().unwrap()).row.version;
    let before = version();
    for list in [
        vec![denied(2, "git push")],
        // 控制程式重開後整份重送，同一行內容不一樣也不蓋掉第一次的。
        vec![denied(2, "改過的"), denied(5, "gh pr merge 4")],
    ] {
        let write = Ledger::Chat(chat(list));
        h.ledger(LedgerAct { job, run: 1, write }).unwrap();
    }
    let rows = r.denials(job).unwrap();
    let got: Vec<&Denied> = rows.iter().map(|d| &d.denied).collect();
    assert_eq!(got, [&denied(2, "git push"), &denied(5, "gh pr merge 4")]);
    assert!(rows.iter().all(|d| (d.run, d.step) == (1, Some(0))));
    assert_eq!(version(), before, "記擋下不加版本號");
}

#[test]
fn written_together_with_the_result_or_not_at_all() {
    let dir = temp_dir("denials-result");
    let w = open_writer(&dir);
    let h = w.handle();
    let job = h.open_job(started_walk_job("跟結果", false)).unwrap();
    let r = Reader::open(&dir.join("foreman.db")).unwrap();
    let send = |run: u64| {
        let reason = "測試紅了".to_string();
        h.apply(Act {
            chat: Some(chat(vec![denied(1, "git push")])),
            ..Act::new(job, Event::Failed { run, reason }, Actor::Program)
        })
    };
    assert!(send(9).is_err(), "編號不對的結果要被拒");
    assert!(r.denials(job).unwrap().is_empty(), "結果被拒，擋下不留");
    send(1).unwrap();
    assert_eq!(r.denials(job).unwrap().len(), 1);
}

/// 兩次執行共 7 筆取 5：新的在前、總數 7、不含別件。`at` 故意跟先後相反（它是 AI 改得到的檔裡寫的，不能拿來排）。
#[test]
fn the_recent_ones_come_newest_first_with_the_full_count() {
    let dir = temp_dir("denials-recent");
    let w = open_writer(&dir);
    let h = w.handle();
    let job = h.open_job(started_walk_job("被擋很多次", false)).unwrap();
    let other = h.open_job(started_walk_job("別件", false)).unwrap();
    let quiet = h.open_job(started_walk_job("沒被擋過", false)).unwrap();
    // 記帳只收還在跑的那次執行，第 2 次的直接塞。
    let sql = rusqlite::Connection::open(dir.join("foreman.db")).unwrap();
    let put = |job: i64, run: i64, n: i64, at: i64| {
        sql.execute(
            "INSERT INTO denials (job_id, run, n, at, tool, what, layer) VALUES (?1, ?2, ?3, ?4, 'Bash', 'x', 'list')",
            [job, run, n, at],
        )
        .unwrap();
    };
    for (i, (run, n)) in [(1, 2), (1, 4), (1, 9), (1, 10), (2, 1), (2, 3), (2, 12)]
        .into_iter()
        .enumerate()
    {
        put(job, run, n, NOW - i as i64);
    }
    put(other, 3, 1, NOW);
    let r = Reader::open(&dir.join("foreman.db")).unwrap();
    let (total, rows) = r.denials_recent(job, 5).unwrap();
    let got: Vec<(u64, u64)> = rows.iter().map(|d| (d.run, d.denied.n)).collect();
    assert_eq!(got, [(2, 12), (2, 3), (2, 1), (1, 10), (1, 9)]);
    assert_eq!(total, 7);
    assert_eq!(r.denials_recent(quiet, 5).unwrap(), (0, vec![]));
}
