//! 資料檔第 15 版一次加好的表與欄位：長相、收哪些值、哪些重複不收。這些表大多還沒有程式寫，
//! 後面寫它們的程式各自照這裡的長相做，所以先把長相釘住。
//!
//! 邊界：在記憶體裡開一份真的 SQLite、升到要的版本，用測試自己的連線直接下 SQL（繞過程式）。
//! 1. 第 14 版升到第 15 版多了哪些（表, 欄位, 型別, 可不可以空），跟 `ADDED` 剛好一樣：少一欄、多一欄、改型別都紅。
//! 2. 015 檔裡每個 `CHECK` 都拿一個錯值試過、被它擋下（漏試一個也紅）。
//! 3. 只收固定幾個字的欄位，收的字跟 `WORDS` 一樣；懂多少、懂到多深對回 `foreman_core::said`。
//! 4. 同一種、同一個對象的提醒同時只有一則開著；同一件在等的事同時只有一筆。
//! 5. README「資料檔」那張「哪張表誰寫」列的表，跟第 15 版新加的表一樣。
//! 6. 程式寫提醒那一支（`Handle::alert`）：原文空的不收；開著的同一則只換原文、開始的時間不動；收掉後再開是新的一則。
//!
//! 保護不到：欄位的意思；寫的程式有沒有先問 `said.rs`（文字種類、提醒從哪來這些會再長的字，資料檔刻意不擋）。
#![allow(clippy::unwrap_used, clippy::expect_used)]

mod store_common;

use foreman::store::schema::{MIGRATIONS, migrate};
use foreman::store::writer::Writer;
use foreman::store::{
    ALERT_ACCOUNT, ALERT_BACKUP, ALERT_CLAUDE_CHECK, ALERT_MODEL, ALERT_PUT_BACK, ALERT_STALL_FINE,
    ALERT_UPGRADE, AlertWrite, StoreError,
};
use foreman_core::said::{ALERT_KINDS, DEPTH, KNOW, LINE_NAMES, SPANS, TEXT_KINDS};
use rusqlite::Connection;
use std::collections::BTreeSet;

/// 第 15 版新加的欄位：（表, 欄位, 型別, 一定要有值）。
#[rustfmt::skip]
const ADDED: &[(&str, &str, &str, bool)] = &[
    ("jobs", "purpose", "TEXT", false),
    ("jobs", "about", "TEXT", false),
    ("jobs", "risk_why", "TEXT", false),
    ("jobs", "know", "TEXT", false),
    ("jobs", "depth", "TEXT", false),
    ("projects", "name", "TEXT", true),
    ("projects", "path", "TEXT", true),
    ("projects", "remote", "TEXT", false),
    ("projects", "branch", "TEXT", true),
    ("projects", "checks", "TEXT", false),
    ("projects", "updated_at", "INTEGER", true),
    ("texts", "job_id", "INTEGER", true),
    ("texts", "run", "INTEGER", true),
    ("texts", "kind", "TEXT", true),
    ("texts", "step", "TEXT", true),
    ("texts", "entry", "INTEGER", true),
    ("texts", "body", "TEXT", true),
    ("texts", "sha", "TEXT", true),
    ("texts", "at", "INTEGER", true),
    ("lines", "job_id", "INTEGER", true),
    ("lines", "run", "INTEGER", true),
    ("lines", "name", "TEXT", true),
    ("lines", "value", "TEXT", true),
    ("lines", "at", "INTEGER", true),
    ("mockups", "job_id", "INTEGER", true),
    ("mockups", "n", "INTEGER", true),
    ("mockups", "run", "INTEGER", true),
    ("mockups", "images", "TEXT", true),
    ("mockups", "sha", "TEXT", true),
    ("mockups", "at", "INTEGER", true),
    ("questions", "options", "TEXT", false),
    ("questions", "context", "TEXT", false),
    ("questions", "rediscuss_at", "INTEGER", false),
    ("questions", "answered_as", "TEXT", false),
    ("grants", "job_id", "INTEGER", true),
    ("grants", "what", "TEXT", true),
    ("grants", "given", "INTEGER", true),
    ("grants", "head", "TEXT", false),
    ("grants", "actor", "TEXT", true),
    ("grants", "at", "INTEGER", true),
    ("snoozes", "job_id", "INTEGER", false), // 一件一列的主鍵：SQLite 回報「可以空」，空的會自動給號、再被外鍵擋
    ("snoozes", "until", "INTEGER", false),
    ("snoozes", "on_news", "INTEGER", true),
    ("snoozes", "pressed_at", "INTEGER", true),
    ("seen", "job_id", "INTEGER", false),
    ("seen", "at", "INTEGER", true),
    ("prs", "job_id", "INTEGER", false),
    ("prs", "number", "INTEGER", true),
    ("prs", "url", "TEXT", true),
    ("prs", "head", "TEXT", true),
    ("prs", "state", "TEXT", true),
    ("prs", "approved_head", "TEXT", false),
    ("prs", "approved_at", "INTEGER", false),
    ("prs", "carried_head", "TEXT", false),
    ("prs", "updated_at", "INTEGER", true),
    ("checks", "job_id", "INTEGER", true),
    ("checks", "run", "INTEGER", true),
    ("checks", "place", "TEXT", true),
    ("checks", "total", "INTEGER", true),
    ("checks", "red", "TEXT", true),
    ("checks", "skipped", "TEXT", true),
    ("checks", "flaky", "TEXT", true),
    ("checks", "at", "INTEGER", true),
    ("outputs", "job_id", "INTEGER", false),
    ("outputs", "dir", "TEXT", true),
    ("outputs", "at", "INTEGER", true),
    ("accounts", "account", "TEXT", true),
    ("accounts", "stopped_at", "INTEGER", false),
    ("accounts", "stopped_until", "INTEGER", false),
    ("accounts", "stopped_raw", "TEXT", false),
    ("accounts", "read_at", "INTEGER", false),
    ("account_usage", "account", "TEXT", true),
    ("account_usage", "span", "TEXT", true),
    ("account_usage", "used", "INTEGER", true),
    ("account_usage", "resets_at", "INTEGER", false),
    ("alerts", "id", "INTEGER", false),
    ("alerts", "kind", "TEXT", true),
    ("alerts", "subject", "TEXT", true),
    ("alerts", "raw", "TEXT", true),
    ("alerts", "since", "INTEGER", true),
    ("alerts", "cleared_at", "INTEGER", false),
    ("reports", "id", "INTEGER", false),
    ("reports", "job_id", "INTEGER", false),
    ("reports", "title", "TEXT", true),
    ("reports", "gist", "TEXT", false),
    ("reports", "body", "TEXT", true),
    ("reports", "at", "INTEGER", true),
    ("reports", "seen_at", "INTEGER", false),
    ("chat", "id", "INTEGER", false),
    ("chat", "job_id", "INTEGER", true),
    ("chat", "who", "TEXT", true),
    ("chat", "text", "TEXT", true),
    ("chat", "at", "INTEGER", true),
    ("chat", "run", "INTEGER", false),
    ("chat", "delivered_at", "INTEGER", false),
    ("held", "id", "INTEGER", false),
    ("held", "job_id", "INTEGER", false),
    ("held", "slot", "TEXT", true),
    ("held", "press", "TEXT", true),
    ("held", "at", "INTEGER", true),
    ("held", "due_at", "INTEGER", true),
    ("held", "ended", "TEXT", false),
    ("held", "ended_at", "INTEGER", false),
    ("web_state", "id", "INTEGER", false),
    ("web_state", "buttons_open", "INTEGER", true),
    ("web_state", "buttons_at", "INTEGER", true),
    ("web_state", "seen_all_at", "INTEGER", false),
    ("pair_keys", "sha", "TEXT", true),
    ("pair_keys", "at", "INTEGER", true),
    ("pair_keys", "revoked_at", "INTEGER", false),
    ("press_days", "day", "TEXT", true),
    ("press_days", "total", "INTEGER", true),
    ("press_days", "stale", "INTEGER", true),
    ("upgrades", "skipped", "TEXT", false),
    ("upgrade_items", "kept_by_you", "INTEGER", true),
    ("runs", "doing", "TEXT", false),
];

/// 015 裡只收固定幾個字的欄位（0／1 的不列，`BAD` 試過）。
#[rustfmt::skip]
const WORDS: &[(&str, &str, &[&str])] = &[
    ("jobs", "know", KNOW),
    ("jobs", "depth", DEPTH),
    ("questions", "answered_as", &["chosen", "default"]),
    ("grants", "what", &["plan", "merge", "children_plan", "children_merge", "through"]),
    ("grants", "actor", &["web", "cli", "program"]),
    ("prs", "state", &["checking", "mergeable", "merged", "draft", "closed"]),
    ("checks", "place", &["local", "ci"]),
    ("chat", "who", &["you", "ai"]),
    ("held", "ended", &["sent", "undone", "replaced", "refused"]),
    ("runs", "result", &["passed", "failed", "broken", "children_done", "cancelled", "lost", "halted", "asked", "limited"]),
];

/// 一個 `CHECK` 一個錯值：樣本裡每張表都有一列合格的，改成這樣要被擋。
#[rustfmt::skip]
const BAD: &[(&str, &str)] = &[
    ("jobs", "purpose = '', version = version + 1"),
    ("jobs", "know = 'lots', version = version + 1"),
    ("jobs", "depth = 'all', version = version + 1"),
    ("projects", "name = ''"),
    ("projects", "path = 'work/p'"),
    ("projects", "branch = ''"),
    ("texts", "body = ''"),
    ("texts", "sha = 'abc'"),
    ("lines", "value = '不是 JSON'"),
    ("mockups", "n = 0"),
    ("mockups", "images = '不是 JSON'"),
    ("mockups", "sha = 'abc'"),
    ("questions", "options = '不是 JSON'"),
    ("questions", "answered_as = 'maybe'"),
    ("grants", "what = 'deploy', head = NULL"),
    ("grants", "given = 2"),
    ("grants", "actor = 'ai'"),
    ("grants", "head = NULL"), // 樣本那列是勾了合併：沒記是哪一版就不收
    ("snoozes", "on_news = 2"),
    ("snoozes", "on_news = 1"), // 有幾點、又說有新動靜再說
    ("prs", "number = 0"),
    ("prs", "url = 'http://example.com/1'"),
    ("prs", "state = 'open'"),
    ("prs", "approved_at = NULL"),
    ("checks", "place = 'laptop'"),
    ("checks", "total = -1"),
    ("checks", "red = '不是 JSON'"),
    ("checks", "skipped = '不是 JSON'"),
    ("checks", "flaky = '不是 JSON'"),
    ("outputs", "dir = 'out/2'"),
    ("accounts", "account = ''"),
    ("accounts", "stopped_at = NULL, stopped_raw = NULL"),
    ("accounts", "stopped_raw = NULL"),
    ("account_usage", "used = -1"),
    ("alerts", "kind = ''"),
    ("chat", "who = 'cat'"),
    ("chat", "text = ''"),
    ("chat", "who = 'ai', run = NULL, delivered_at = NULL"),
    ("chat", "run = NULL"),
    ("held", "slot = ''"),
    ("held", "press = '不是 JSON'"),
    ("held", "ended = 'lost'"),
    ("held", "ended_at = NULL"),
    ("web_state", "id = 2"),
    ("web_state", "buttons_open = 2"),
    ("pair_keys", "sha = 'abc'"),
    ("press_days", "total = -1, stale = -1"),
    ("press_days", "stale = total + 1"),
    ("upgrades", "skipped = '不是 JSON'"),
    ("upgrade_items", "kept_by_you = 2"),
    ("runs", "run = 0"),
    ("runs", "result = 'paused'"),
    ("runs", "returned = '不是 JSON'"),
    ("runs", "present = 2"),
];

/// 015 在清單裡第幾個（從 0 算）。
const AT: usize = 14;

/// 升到第 `n` 版的空資料檔（放在記憶體裡：這支只看結構與限制，不看檔）。
fn at_version(n: usize) -> Connection {
    let mut conn = Connection::open_in_memory().unwrap();
    migrate(&mut conn, &MIGRATIONS[..n]).unwrap();
    conn
}

/// 放進第 15 版的樣本（每張表至少一列，`store_migrations` 守），再升到最新。
fn with_sample() -> Connection {
    let mut conn = at_version(AT + 1);
    let sample = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/fixtures/db/v015.sql");
    conn.execute_batch(&std::fs::read_to_string(sample).unwrap())
        .unwrap();
    migrate(&mut conn, MIGRATIONS).unwrap();
    conn
}

type Column = (String, String, String, bool);

/// 每張表每一欄：（表, 欄位, 型別, 一定要有值）。
fn columns(conn: &Connection) -> BTreeSet<Column> {
    conn.prepare(
        "SELECT t.name, c.name, c.type, c.\"notnull\" FROM sqlite_schema t, pragma_table_xinfo(t.name) c \
         WHERE t.type = 'table' AND t.name NOT LIKE 'sqlite_%'",
    )
    .unwrap()
    .query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)))
    .unwrap()
    .collect::<Result<_, _>>()
    .unwrap()
}

#[test]
fn version_fifteen_adds_exactly_these_columns() {
    assert_eq!(MIGRATIONS[AT].0, "015_stage_four");
    let (before, after) = (columns(&at_version(AT)), columns(&at_version(AT + 1)));
    let gone: Vec<_> = before.difference(&after).collect();
    assert!(gone.is_empty(), "第 15 版少了或改了原本的欄位：{gone:?}");
    let added: BTreeSet<Column> = after.difference(&before).cloned().collect();
    let want: BTreeSet<Column> = ADDED
        .iter()
        .map(|(t, c, ty, must)| (t.to_string(), c.to_string(), ty.to_string(), *must))
        .collect();
    assert_eq!(want.len(), ADDED.len(), "ADDED 有重複的");
    let missing: Vec<_> = want.difference(&added).collect();
    let extra: Vec<_> = added.difference(&want).collect();
    assert!(
        missing.is_empty() && extra.is_empty(),
        "ADDED 有、資料檔沒有：{missing:?}\n資料檔有、ADDED 沒有：{extra:?}"
    );
    println!("第 15 版加的 {} 欄都對得上", ADDED.len());
}

#[test]
fn every_check_refuses_a_wrong_value() {
    let conn = with_sample();
    // 資料檔說是哪一條擋的：（表, 那一條的寫法）。
    let mut hit = BTreeSet::new();
    for (table, set) in BAD {
        let err = conn
            .execute(&format!("UPDATE {table} SET {set}"), [])
            .expect_err(&format!("{table}：{set} 寫進去了"))
            .to_string();
        let Some((_, rule)) = err.split_once("CHECK constraint failed: ") else {
            panic!("{table}：{set} 被擋下，但不是被 CHECK 擋的：{err}");
        };
        hit.insert((*table, rule.to_string()));
    }
    // 註解裡寫到的 CHECK 不算。
    let in_file: usize = MIGRATIONS[AT]
        .1
        .lines()
        .map(|l| l.split("--").next().unwrap().matches("CHECK (").count())
        .sum();
    assert_eq!(
        hit.len(),
        in_file,
        "015 有 {in_file} 個 CHECK，BAD 只試到 {}：{hit:#?}",
        hit.len()
    );
    println!("015 的 {in_file} 個 CHECK 都擋得下錯值");
}

#[test]
fn fixed_words_match_the_program() {
    let conn = with_sample();
    for (table, column, words) in WORDS {
        let sql: String = conn
            .query_row(
                "SELECT sql FROM sqlite_schema WHERE type = 'table' AND name = ?1",
                [table],
                |r| r.get(0),
            )
            .unwrap();
        let (_, rest) = sql
            .split_once(&format!("({column} IN ("))
            .unwrap_or_else(|| panic!("{table}.{column} 沒有限制收哪些字"));
        let (list, _) = rest.split_once(')').unwrap();
        let got: BTreeSet<&str> = list
            .split(',')
            .map(|w| w.trim().trim_matches('\''))
            .collect();
        let want: BTreeSet<&str> = words.iter().copied().collect();
        assert_eq!(got, want, "{table}.{column} 收的字");
    }
}

/// 會再長的字資料檔不擋：樣本裡用到的要在 `said.rs` 那份清單上。
#[test]
fn growing_words_in_the_sample_are_on_the_shared_lists() {
    let conn = with_sample();
    for (table, column, words) in [
        ("texts", "kind", TEXT_KINDS),
        ("lines", "name", LINE_NAMES),
        ("alerts", "kind", ALERT_KINDS),
        ("account_usage", "span", SPANS),
    ] {
        let used: Vec<String> = conn
            .prepare(&format!("SELECT {column} FROM {table}"))
            .unwrap()
            .query_map([], |r| r.get(0))
            .unwrap()
            .collect::<Result<_, _>>()
            .unwrap();
        assert!(!used.is_empty(), "樣本裡 {table} 一列都沒有");
        for word in used {
            assert!(
                words.contains(&word.as_str()),
                "{table}.{column} 的 {word} 不在清單上"
            );
        }
    }
}

#[test]
fn only_one_open_alert_and_one_waiting_press_per_subject() {
    let conn = with_sample();
    let alert = |kind: &str, subject: &str| {
        conn.execute(
            "INSERT INTO alerts (kind, subject, raw, since) VALUES (?1, ?2, '原文', 1)",
            [kind, subject],
        )
    };
    // 樣本裡 a@example.com 那則已經收掉，同一個帳號可以再開一則。
    alert("account", "a@example.com").unwrap();
    assert!(
        alert("account", "a@example.com").is_err(),
        "同一個帳號開了兩則"
    );
    alert("account", "b@example.com").unwrap();
    alert("upgrade", "a@example.com").unwrap();
    // 不分對象的那種，對象是空字串：也只能一則。
    alert("claude_check", "").unwrap();
    assert!(alert("claude_check", "").is_err(), "同一種提醒開了兩則");

    let press = |slot: &str| {
        conn.execute(
            "INSERT INTO held (job_id, slot, press, at, due_at) VALUES (2, ?1, '{}', 1, 2)",
            [slot],
        )
    };
    // 樣本裡 question:1 那筆已經送出，可以再等一筆。
    press("question:1").unwrap();
    assert!(press("question:1").is_err(), "同一題有兩筆在等");
    press("question:2").unwrap();
    conn.execute(
        "UPDATE held SET ended = 'replaced', ended_at = 2 WHERE slot = 'question:1' AND ended IS NULL",
        [],
    )
    .unwrap();
    press("question:1").unwrap();
}

#[test]
fn readme_says_who_writes_each_new_table() {
    let old: BTreeSet<String> = columns(&at_version(AT)).into_iter().map(|c| c.0).collect();
    let new: BTreeSet<String> = columns(&at_version(AT + 1))
        .into_iter()
        .map(|c| c.0)
        .filter(|t| !old.contains(t))
        .collect();
    let readme =
        std::fs::read_to_string(concat!(env!("CARGO_MANIFEST_DIR"), "/../../README.md")).unwrap();
    let (_, rest) = readme
        .split_once("| 表 | 放什麼 | 誰寫 |\n|---|---|---|\n")
        .expect("README「資料檔」沒有「哪張表誰寫」那張表");
    let listed: BTreeSet<String> = rest
        .lines()
        .take_while(|l| l.starts_with('|'))
        .flat_map(|l| {
            let cell = l.split('|').nth(1).unwrap();
            cell.split('、')
                .map(|t| t.trim().trim_matches('`').to_string())
                .collect::<Vec<_>>()
        })
        .collect();
    assert_eq!(listed, new, "README 那張表跟第 15 版新加的表對不上");
}

/// 程式寫提醒那一支：原文空的不收（頁頂不畫空的，開了等於擋住同一種之後的新開）；同一則開著只換原文、
/// 開始的時間不動（頁頂「幾分鐘前開始」不歸零）；收掉後再開是新的一則。拿掉空原文的檢查這支紅。
#[test]
fn program_alerts_refuse_blank_keep_since_and_reopen_as_new() {
    for kind in [
        ALERT_ACCOUNT,
        ALERT_CLAUDE_CHECK,
        ALERT_UPGRADE,
        ALERT_MODEL,
        ALERT_PUT_BACK,
        ALERT_BACKUP,
        ALERT_STALL_FINE,
    ] {
        assert!(ALERT_KINDS.contains(&kind), "{kind} 不在 said.rs 的清單上");
    }
    let dir = store_common::temp_dir("stage-four-alerts");
    let db = dir.join("foreman.db");
    let w = Writer::open(&db, store_common::ticking_clock()).unwrap();
    let h = w.handle();
    let set = |raw: &str| AlertWrite::Set {
        kind: ALERT_UPGRADE.to_string(),
        subject: String::new(),
        raw: raw.to_string(),
    };
    let clear = AlertWrite::Clear {
        kind: ALERT_UPGRADE.to_string(),
        subject: String::new(),
    };
    for blank in ["", "  "] {
        assert!(
            matches!(h.alert(set(blank)), Err(StoreError::Db(_))),
            "空原文「{blank}」要擋"
        );
    }
    assert_eq!(h.alert(set("甲")), Ok(true));
    assert_eq!(h.alert(set("甲")), Ok(false), "一樣的不算變");
    assert_eq!(h.alert(set("乙")), Ok(true));
    assert_eq!(h.alert(clear.clone()), Ok(true));
    assert_eq!(h.alert(clear), Ok(false), "沒開著的收不到");
    assert_eq!(h.alert(set("丙")), Ok(true));
    drop(h);
    drop(w);
    let conn = Connection::open(&db).unwrap();
    let rows: Vec<(String, i64, bool)> = conn
        .prepare("SELECT raw, since, cleared_at IS NULL FROM alerts ORDER BY id")
        .unwrap()
        .query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))
        .unwrap()
        .collect::<Result<_, _>>()
        .unwrap();
    let first_since = rows[0].1;
    assert_eq!(rows.len(), 2, "{rows:?}");
    assert_eq!(rows[0].0, "乙", "開著時只換原文");
    assert!(!rows[0].2, "收掉了");
    assert_eq!(rows[1].0, "丙");
    assert!(rows[1].2, "新開的那則開著");
    assert!(rows[1].1 > first_since, "新開的那則從新的時間算：{rows:?}");
    assert_eq!(
        first_since,
        store_common::tick(2),
        "開始的時間是第一次開「甲」那次寫入，換成「乙」時沒動"
    );
}

/// 第 18 版的收尾表：程式的六種狀態各寫一次讀得回來，跟 018 檔的 CHECK 收的字一樣；
/// 帶 PR 結局的那筆同一筆把 `prs.state` 改掉。
#[test]
fn tidy_states_match_the_eighteenth_migration() {
    use foreman::store::read::Reader;
    use foreman::store::{PrEnd, TidyState, TidyWrite};
    let (name, sql) = MIGRATIONS[17];
    assert_eq!(name, "018_tidies");
    let (_, rest) = sql
        .split_once("state IN (")
        .expect("018 沒有限制收尾狀態收哪些字");
    let (list, _) = rest.split_once(')').unwrap();
    let file: BTreeSet<&str> = list
        .split(',')
        .map(|w| w.trim().trim_matches('\''))
        .collect();
    let program: BTreeSet<&str> = TidyState::ALL.iter().map(|s| s.as_str()).collect();
    assert_eq!(file, program, "018 收的字跟 TidyState 對不上");

    let dir = store_common::temp_dir("stage-four-tidy");
    let db = dir.join("foreman.db");
    let w = Writer::open(&db, store_common::clock()).unwrap();
    let h = w.handle();
    let job = h.open_job(store_common::walk_job("收尾", true)).unwrap();
    for (i, s) in TidyState::ALL.into_iter().enumerate() {
        h.tidy(TidyWrite {
            job,
            state: s,
            detail: Some(format!("第 {i} 次")),
            now: i64::try_from(i).unwrap(),
            pr_state: None,
            next_at: None,
            kept: (s == TidyState::Todo).then(|| ("存好了".to_string(), 99)),
        })
        .unwrap();
        let got = Reader::open(&db).unwrap().tidy(job).unwrap().unwrap();
        assert_eq!(
            (got.state, got.detail, got.at),
            (s, Some(format!("第 {i} 次")), i64::try_from(i).unwrap())
        );
    }
    let conn = Connection::open(&db).unwrap();
    conn.execute(
        "INSERT INTO prs (job_id, number, url, head, state, updated_at) \
         VALUES (?1, 7, 'https://github.com/o/p/pull/7', 'abc', 'mergeable', 1)",
        [job],
    )
    .unwrap();
    h.tidy(TidyWrite {
        job,
        state: TidyState::Done,
        detail: None,
        now: 9,
        pr_state: Some(PrEnd::Closed),
        next_at: None,
        kept: None,
    })
    .unwrap();
    let pr: String = conn
        .query_row("SELECT state FROM prs WHERE job_id = ?1", [job], |r| {
            r.get(0)
        })
        .unwrap();
    assert_eq!(pr, "closed");
    let err = conn
        .execute("UPDATE tidies SET state = 'half' WHERE job_id = ?1", [job])
        .unwrap_err()
        .to_string();
    assert!(err.contains("CHECK constraint failed"), "{err}");
}

/// 第 62 版的收尾兩欄（存好的那句、幾點刪）：記 `todo` 一定帶著兩欄同一筆寫、重試那串歸零；沒帶的回 `TidyNotSaved`、什麼都不改。
/// 記其他狀態不動這兩欄；重新放棄（`apply.rs`）清空。
#[test]
fn a_saved_tidy_keeps_its_sentence_and_delete_time_together() {
    use foreman::store::read::Reader;
    use foreman::store::{StoreError, TidyState, TidyWrite};
    let dir = store_common::temp_dir("stage-four-tidy-kept");
    let db = dir.join("foreman.db");
    let w = Writer::open(&db, store_common::clock()).unwrap();
    let h = w.handle();
    let job = h.open_job(store_common::walk_job("收尾", true)).unwrap();
    let write = |state: TidyState, now: i64, kept: Option<(String, i64)>| {
        h.tidy(TidyWrite {
            job,
            state,
            detail: None,
            now,
            pr_state: None,
            next_at: (state == TidyState::Retry).then_some(now + 5),
            kept,
        })
    };
    let read = || Reader::open(&db).unwrap().tidy(job).unwrap().unwrap();
    write(TidyState::Retry, 1, None).unwrap();
    assert_eq!(read().tries, 1);
    let err = write(TidyState::Todo, 2, None).unwrap_err();
    assert!(
        matches!(err, StoreError::TidyNotSaved(j) if j == job),
        "{err:?}"
    );
    let t = read();
    assert_eq!(
        (t.state, t.at, t.tries),
        (TidyState::Retry, 1, 1),
        "沒帶兩欄的什麼都不改"
    );

    write(TidyState::Todo, 3, Some(("存好了".to_string(), 99))).unwrap();
    let t = read();
    assert_eq!(
        (
            t.state,
            t.saved.as_deref(),
            t.delete_at,
            t.tries,
            t.failing_since,
            t.next_at
        ),
        (TidyState::Todo, Some("存好了"), Some(99), 0, None, None)
    );
    for s in [
        TidyState::Running,
        TidyState::Retry,
        TidyState::Stuck,
        TidyState::Done,
    ] {
        write(s, 4, None).unwrap();
        let t = read();
        assert_eq!(
            (t.state, t.saved.as_deref(), t.delete_at),
            (s, Some("存好了"), Some(99)),
            "{s:?} 不動兩欄"
        );
    }
}
