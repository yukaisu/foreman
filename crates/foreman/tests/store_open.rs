//! 開一件工作：存進資料檔、關掉重開讀得回來；被拒絕時什麼都沒寫、也沒發通知；
//! 同一份凍結只存一份；寫成功剛好發一則通知；資料檔自己擋得住不合的寫入。
//!
//! 邊界：真的在暫存資料夾開資料檔，時間是固定值。錯誤比種類，不比句子。
//! 保護不到：工作往下走之後的寫入（還沒有）；`after` 指到已經結束的工作刻意不擋，這裡也不驗。
#![allow(clippy::unwrap_used, clippy::expect_used)]

mod store_common;

use foreman::store::read::Reader;
use foreman::store::schema::{self, MIGRATIONS, latest};
use foreman::store::writer::Writer;
use foreman::store::{
    By, Changed, ITEM_OUTCOMES, NewJob, Opening, PUBLISH_ROLES, Read, SWITCH_HOWS, StoreError,
    VERDICTS, Words,
};
use foreman_core::decide::{Note, Status};
use foreman_core::snapshot::{Frozen, Snapshot, fingerprint, freeze};
use foreman_core::table::FileError;
use rusqlite::{Connection, OpenFlags};
use std::path::Path;
use std::time::Duration;
use store_common::{NOW, clock, demo_snapshot, given, new_job, open_writer, readable, temp_dir};

fn demo_frozen(prompt: &str) -> Frozen {
    let prompt = prompt.to_string();
    let read = move |p: &str| {
        if p == "p/a.md" {
            Ok(prompt.clone())
        } else {
            Err(FileError::Missing)
        }
    };
    freeze(store_common::DEMO, &read).unwrap().1
}

/// 取回排在開分支前面的表（只查新表的規則 `check_new` 加上去之前凍結的樣子）：先照合格的順序凍結，
/// 再把凍結內容裡兩格對調、重算指紋，跟當時存進資料檔的一樣讀得回來（`thaw` 不查新規則）。
fn frozen_before_the_collect_rule() -> Snapshot {
    const TABLE: &str = r#"title = "先開分支再取回"
name = "old-collect"
format = 4

[[step]]
id = "branch"
kind = "program"
action = "open-branch"

[[step]]
id = "collect"
kind = "program"
action = "collect-changes"
"#;
    let (fresh, _) = freeze(TABLE, &|_: &str| Err(FileError::Missing)).unwrap();
    let from = r#"{"action":"open-branch","id":"branch","kind":"program"},{"action":"collect-changes","id":"collect","kind":"program"}"#;
    let to = r#"{"action":"collect-changes","id":"collect","kind":"program"},{"action":"open-branch","id":"branch","kind":"program"}"#;
    assert!(
        fresh.body.contains(from),
        "凍結內容的長相變了：{}",
        fresh.body
    );
    let body = fresh.body.replacen(from, to, 1);
    Snapshot {
        fingerprint: fingerprint(body.as_bytes()),
        body,
    }
}

/// （哪種情況, 那次的要求, 錯誤種類對不對）
type Refused = (&'static str, NewJob, fn(&StoreError) -> bool);

/// 用一份資料檔裡還沒有的凍結：失敗時要是留下了凍結那一列，前後比對看得出來。
fn unsaved() -> NewJob {
    NewJob {
        snapshot: demo_snapshot("沒存過的提示詞"),
        ..new_job("x")
    }
}

fn read_only(db: &Path) -> Connection {
    Connection::open_with_flags(db, OpenFlags::SQLITE_OPEN_READ_ONLY).unwrap()
}

/// 四張表的每一列，寫成一段字；拿來比「有沒有被動過」。
fn dump(db: &Path) -> String {
    let conn = read_only(db);
    let mut out = String::new();
    for table in ["snapshots", "jobs", "job_waits", "questions"] {
        let mut stmt = conn
            .prepare(&format!("SELECT * FROM {table} ORDER BY 1"))
            .unwrap();
        let n = stmt.column_count();
        let mut rows = stmt.query([]).unwrap();
        while let Some(row) = rows.next().unwrap() {
            let cells: Vec<String> = (0..n)
                .map(|i| format!("{:?}", row.get_ref(i).unwrap()))
                .collect();
            out.push_str(&format!("{table}: {}\n", cells.join(" | ")));
        }
    }
    out
}

#[test]
fn a_job_survives_closing_everything() {
    let dir = temp_dir("open-survives");
    let db = dir.join("foreman.db");
    let writer = open_writer(&dir);
    let handle = writer.handle();
    let first = handle.open_job(new_job("第一件")).unwrap();
    let second = handle.open_job(new_job("第二件")).unwrap();
    let id = handle
        .open_job(NewJob {
            title: "示範：改一段程式".to_string(),
            after: vec![second, first, first],
            not_before: Some(NOW + 60_000),
            moved_from: Words::new("C123"),
            ..new_job("")
        })
        .unwrap();
    assert_eq!((first, second, id), (1, 2, 3));
    drop(handle);
    drop(writer);

    let reader = Reader::open(&db).unwrap();
    let row = readable(reader.job(id).unwrap().unwrap()).row;
    assert_eq!(row.version, 1);
    assert_eq!(row.project, "foreman");
    assert_eq!(row.title, "示範：改一段程式");
    assert_eq!(row.job.status, Status::Pending);
    assert_eq!(row.job.facts, given(120, true));
    assert_eq!(row.waits, vec![1, 2], "要等的去掉重複、照編號排");
    assert_eq!(row.not_before, Some(NOW + 60_000));
    assert_eq!(row.moved_from.as_deref(), Some("C123"));
    assert_eq!((row.created_at, row.updated_at), (NOW, NOW));
    assert_eq!((row.parent, row.waiting_since), (None, None));
    assert_eq!(row.fingerprint, demo_snapshot("做一件事").fingerprint);
    assert_eq!(
        reader.frozen(&row.fingerprint).unwrap(),
        demo_frozen("做一件事")
    );
    let all = reader.jobs().unwrap();
    assert_eq!(all.len(), 3);
    all.into_iter().for_each(|r| drop(readable(r)));
    assert_eq!(reader.job(99).unwrap(), None);

    // 算出來的欄位跟著狀態走：Status 的寫法一變，這裡會變成空的。
    let (status, step, run): (String, Option<i64>, Option<i64>) = read_only(&db)
        .query_row("SELECT status, step, run FROM jobs WHERE id = 3", [], |r| {
            Ok((r.get(0)?, r.get(1)?, r.get(2)?))
        })
        .unwrap();
    assert_eq!((status.as_str(), step, run), ("pending", None, None));
}

#[test]
fn a_refused_job_writes_nothing_and_notifies_nobody() {
    let dir = temp_dir("open-refused");
    let db = dir.join("foreman.db");
    let writer = open_writer(&dir);
    let handle = writer.handle();
    handle.open_job(new_job("已經有的一件")).unwrap();
    let changes = handle.subscribe().unwrap();
    let before = dump(&db);

    let mut tampered = demo_snapshot("做一件事");
    tampered.body = tampered.body.replace("做一件事", "做別的事");
    let cases: Vec<Refused> = vec![
        (
            "帶的資料跟表宣告的不合",
            NewJob {
                given: given(1, true).into_iter().take(1).collect(),
                ..unsaved()
            },
            |e| matches!(e, StoreError::BadGiven(_)),
        ),
        (
            "要等的工作不存在",
            NewJob {
                after: vec![1, 7],
                ..unsaved()
            },
            |e| matches!(e, StoreError::NoSuchJob(7)),
        ),
        (
            "凍結的內容跟指紋對不上",
            NewJob {
                snapshot: tampered,
                ..new_job("x")
            },
            |e| matches!(e, StoreError::BadSnapshot(_)),
        ),
        (
            "表讀得回來，但過不了只查新表的規則（取回在開分支前面）",
            NewJob {
                snapshot: frozen_before_the_collect_rule(),
                ..new_job("x")
            },
            |e| matches!(e, StoreError::OldTable(p) if p.iter().any(|p| p.field == "action")),
        ),
        (
            "專案是空的",
            NewJob {
                project: "  ".to_string(),
                ..unsaved()
            },
            |e| matches!(e, StoreError::EmptyProject),
        ),
    ];
    for (what, new, expected) in cases {
        let err = handle.open_job(new).unwrap_err();
        assert!(expected(&err), "{what}：拿到 {err:?}");
        assert_eq!(dump(&db), before, "{what}：資料檔被動了");
    }
    // 通知走同一條佇列：上面都處理完了才會處理這一件，所以收得到的第一則一定是它。
    let ok = handle.open_job(new_job("之後這件")).unwrap();
    let first = changes.recv_timeout(Duration::from_secs(5)).unwrap();
    assert_eq!(
        first,
        Changed::Job {
            job: ok,
            version: 1
        },
        "被拒絕的也發了通知"
    );
}

#[test]
fn one_snapshot_row_and_one_notice_per_success() {
    let dir = temp_dir("open-dedup");
    let db = dir.join("foreman.db");
    let writer = open_writer(&dir);
    let handle = writer.handle();
    let changes = handle.subscribe().unwrap();
    let reader = Reader::open(&db).unwrap();
    for title in ["甲", "乙"] {
        let id = handle.open_job(new_job(title)).unwrap();
        let notice = changes.recv_timeout(Duration::from_secs(5)).unwrap();
        assert_eq!(
            notice,
            Changed::Job {
                job: id,
                version: 1
            }
        );
        let read = reader.job(id).unwrap();
        readable(read.unwrap_or_else(|| panic!("收到通知時讀不到 {id}")));
    }
    assert!(changes.try_recv().is_err(), "多發了通知");
    let other = handle
        .open_job(NewJob {
            snapshot: demo_snapshot("另一份提示詞"),
            ..new_job("丙")
        })
        .unwrap();
    changes.recv_timeout(Duration::from_secs(5)).unwrap();
    let count: i64 = read_only(&db)
        .query_row("SELECT count(*) FROM snapshots", [], |r| r.get(0))
        .unwrap();
    assert_eq!(count, 2, "同一份凍結開兩件，只該存一列");
    assert_eq!(
        reader
            .frozen(
                &readable(reader.job(other).unwrap().unwrap())
                    .row
                    .fingerprint
            )
            .unwrap(),
        demo_frozen("另一份提示詞")
    );

    // 寫入的那一支關掉之後，送要求回 Closed。
    drop(writer);
    assert_eq!(handle.open_job(new_job("丁")), Err(StoreError::Closed));
}

#[test]
fn the_file_itself_refuses_bad_rows() {
    let dir = temp_dir("open-constraints");
    let db = dir.join("foreman.db");
    let writer = open_writer(&dir);
    writer.handle().open_job(new_job("一")).unwrap();
    writer.handle().open_job(new_job("二")).unwrap();
    drop(writer);
    let conn = Connection::open(&db).unwrap();
    conn.pragma_update(None, "foreign_keys", "ON").unwrap();
    let fp = demo_snapshot("做一件事").fingerprint;
    let insert_job = |version: &str, project: &str, state: &str| {
        conn.execute(
            &format!(
                "INSERT INTO jobs (version, project, title, fingerprint, state, created_at, updated_at) \
                 VALUES ({version}, '{project}', 't', '{fp}', '{state}', 0, 0)"
            ),
            [],
        )
    };
    let ok_state = r#"{"status":{"kind":"pending"}}"#;
    let bad = [
        (
            "要等的對象是自己",
            conn.execute("INSERT INTO job_waits VALUES (1, 1)", []),
        ),
        (
            "要等的對象不存在",
            conn.execute("INSERT INTO job_waits VALUES (9, 1)", []),
        ),
        ("版本號型別不對", insert_job("'x'", "p", ok_state)),
        ("版本號小於 1", insert_job("0", "p", ok_state)),
        ("專案是空的", insert_job("1", "", ok_state)),
        ("state 不是 JSON", insert_job("1", "p", "not json")),
        (
            "算出來的欄位不能寫",
            // 同一句把版本號加一：擋下它的只剩「算出來的欄位」這個原因，不會被版本號的檢查蓋掉。
            conn.execute(
                "UPDATE jobs SET status = 'done', version = version + 1 WHERE id = 1",
                [],
            ),
        ),
    ];
    for (what, result) in bad {
        assert!(result.is_err(), "{what}：資料檔應該擋下來");
    }
    assert!(
        insert_job("1", "p", ok_state).is_ok(),
        "對照組寫不進去，上面沒驗到東西"
    );
}

#[test]
fn a_reader_does_not_open_a_missing_or_old_file() {
    let dir = temp_dir("open-reader");
    let db = dir.join("foreman.db");
    assert!(matches!(Reader::open(&db), Err(StoreError::Io(_))));
    assert!(!db.exists(), "唯讀開不該建檔");
    drop(Connection::open(&db).unwrap());
    assert!(matches!(
        Reader::open(&db),
        Err(StoreError::NotCurrent { file: 0, program }) if program == latest(MIGRATIONS)
    ));
    drop(Writer::open(&db, clock()).unwrap());
    assert!(Reader::open(&db).is_ok());
}

#[test]
fn a_notice_arrives_only_after_the_job_is_readable() {
    // 開工作放另一條執行緒，這裡一收到通知就讀：通知要是排在提交前，讀得到之前就會收到。
    let dir = temp_dir("open-notice-order");
    let writer = open_writer(&dir);
    let handle = writer.handle();
    let changes = handle.subscribe().unwrap();
    let reader = Reader::open(&dir.join("foreman.db")).unwrap();
    let total = 200;
    let opener = std::thread::spawn(move || {
        for i in 0..total {
            handle.open_job(new_job(&format!("第 {i} 件"))).unwrap();
        }
    });
    for _ in 0..total {
        let notice = changes.recv_timeout(Duration::from_secs(5)).unwrap();
        let Changed::Job { job: id, .. } = notice else {
            panic!("開工作發了別種通知：{notice:?}");
        };
        let read = reader.job(id).unwrap();
        readable(read.unwrap_or_else(|| panic!("收到通知時讀不到 {id}")));
    }
    opener.join().unwrap();
}

#[test]
fn a_half_written_parent_is_unreadable_not_no_parent() {
    let dir = temp_dir("open-parent");
    let db = dir.join("foreman.db");
    drop({
        let writer = open_writer(&dir);
        writer.handle().open_job(new_job("一")).unwrap();
        writer.handle().open_job(new_job("二")).unwrap();
        writer
    });
    let conn = Connection::open(&db).unwrap();
    // 子工作批次兩欄的壞法資料檔自己擋（008 的觸發器與 CHECK）；程式換版少認一種時舊資料會長這樣，先關掉。
    conn.execute("DROP TRIGGER jobs_child_rules_update", [])
        .unwrap();
    conn.pragma_update(None, "ignore_check_constraints", "ON")
        .unwrap();
    for (set, what) in [
        ("parent_job = 1, parent_step = NULL", "只有一邊有值"),
        ("parent_job = 1, parent_step = -1", "格子序號是負的"),
        (
            "parent_job = 1, parent_step = 0, parent_run = 3, parent_index = NULL",
            "批次只有一邊有值",
        ),
        (
            "parent_job = 1, parent_step = 0, parent_run = -1, parent_index = 0",
            "批次的執行編號是負的",
        ),
        (
            "parent_job = NULL, parent_step = NULL, parent_run = 3, parent_index = 0",
            "有批次卻沒有父工作",
        ),
    ] {
        // 改工作那一列要同一句把版本號加一，不然資料檔自己就擋了。
        conn.execute(
            &format!("UPDATE jobs SET {set}, version = version + 1 WHERE id = 2"),
            [],
        )
        .unwrap();
        let reader = Reader::open(&db).unwrap();
        // 只壞這一件：讀全部照樣成功，第 1 件讀得出來。
        let all = reader.jobs().unwrap();
        for read in [reader.job(2).unwrap().unwrap(), all[1].clone()] {
            let Read::Unreadable(u) = read else {
                panic!("{what}：應該讀不出來，不是當成沒有父工作：{read:?}");
            };
            assert!(
                matches!(u.error, StoreError::BadState { job: 2, .. }),
                "{what}：{:?}",
                u.error
            );
        }
        readable(all[0].clone());
    }
    conn.execute(
        "UPDATE jobs SET parent_job = 1, parent_step = 0, parent_run = 3, parent_index = 0, \
         version = version + 1 WHERE id = 2",
        [],
    )
    .unwrap();
    let row = readable(Reader::open(&db).unwrap().job(2).unwrap().unwrap()).row;
    assert_eq!(row.parent, Some((1, 0)), "對照組讀不回來，上面沒驗到東西");
    assert_eq!(row.batch, Some((3, 0)), "對照組的批次讀不回來");
}

/// 路徑打錯指到別支程式的 SQLite 檔：寫入那一支不開、不設 WAL、不升級，讀的那一支也不讀，檔原封不動。
/// 別支程式剛好也有一張 `jobs` 表、或結構版本很大，一樣認得出來。空檔照常建成 foreman 的檔。
/// 錯誤只比種類（資料檔出錯）；句子由指令那層的測試看。
#[test]
fn another_programs_sqlite_file_is_refused_and_left_untouched() {
    let dir = temp_dir("open-foreign");
    let cases = [
        ("notes-0", "CREATE TABLE notes (body TEXT);", 0),
        ("notes-2", "CREATE TABLE notes (body TEXT);", 2),
        ("notes-99", "CREATE TABLE notes (body TEXT);", 99),
        (
            "jobs-0",
            "CREATE TABLE jobs (id INTEGER PRIMARY KEY, queue TEXT);",
            0,
        ),
        (
            "jobs-2",
            "CREATE TABLE jobs (id INTEGER PRIMARY KEY, queue TEXT);",
            2,
        ),
        ("view-0", "CREATE VIEW v AS SELECT 1;", 0),
    ];
    for (name, sql, uv) in cases {
        let db = dir.join(format!("{name}.db"));
        let conn = Connection::open(&db).unwrap();
        conn.execute_batch(&format!("{sql} PRAGMA user_version = {uv};"))
            .unwrap();
        drop(conn);
        let err = Writer::open(&db, clock()).err();
        assert!(matches!(err, Some(StoreError::Db(_))), "{name}：{err:?}");
        let err = Reader::open(&db).err();
        assert!(matches!(err, Some(StoreError::Db(_))), "{name}：{err:?}");
        let conn = Connection::open_with_flags(&db, OpenFlags::SQLITE_OPEN_READ_ONLY).unwrap();
        let mode: String = conn
            .query_row("PRAGMA journal_mode", [], |r| r.get(0))
            .unwrap();
        let got: i64 = conn
            .query_row("PRAGMA user_version", [], |r| r.get(0))
            .unwrap();
        assert_eq!((mode.as_str(), got), ("delete", uv), "{name}：檔被動了");
    }

    let empty = dir.join("empty.db");
    std::fs::write(&empty, b"").unwrap();
    drop(Writer::open(&empty, clock()).unwrap());
    let conn = Connection::open(&empty).unwrap();
    let uv: i64 = conn
        .query_row("PRAGMA user_version", [], |r| r.get(0))
        .unwrap();
    assert_eq!(uv, latest(MIGRATIONS));
}

/// 寫入那一支第一次建檔的同時，另一條執行緒一直用讀的那一支開：剛建好的檔不能被認成別人的檔
/// （讀到還沒建好時回別的錯可以，就是不能說「不是 foreman 的資料檔」）。認檔的數字分開讀時，每個檔約 7% 被誤認，200 個檔幾乎每次都紅。
#[test]
fn a_file_being_created_is_never_taken_for_another_programs() {
    let dir = temp_dir("open-race");
    let mut wrong = 0;
    for i in 0..200 {
        let db = dir.join(format!("{i}.db"));
        let stop = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
        let reader = {
            let (db, stop) = (db.clone(), stop.clone());
            std::thread::spawn(move || {
                let mut wrong = 0;
                while !stop.load(std::sync::atomic::Ordering::SeqCst) {
                    // 跟「不是 foreman 的檔」那個錯整個比，措辭改了也跟著。
                    if db.exists()
                        && let Err(e) = Reader::open(&db)
                        && e == schema::foreign_error(&db)
                    {
                        wrong += 1;
                    }
                }
                wrong
            })
        };
        drop(Writer::open(&db, clock()).unwrap());
        stop.store(true, std::sync::atomic::Ordering::SeqCst);
        wrong += reader.join().unwrap();
    }
    assert_eq!(wrong, 0, "剛建好的檔被說成不是 foreman 的");
}

/// 每件新開的工作，歷史第一筆都是「開了」，記成開的人（三種來源各試一遍）；
/// 沒開始、開了就開始、開了就開始但要等另一件還沒做完的，三種開法都一樣，而且「開了」只有一筆、都是第 1 版。
/// 拿掉 `write_job` 補「開了」的那一行、或改回寫死某一種來源，這裡就紅。
#[test]
fn the_history_of_opening_starts_with_opened_by_whoever_opened_it() {
    let dir = temp_dir("open-by");
    let db = dir.join("foreman.db");
    let writer = open_writer(&dir);
    let handle = writer.handle();
    // 一件還沒做完的工作，給「要等它」那種開法用。
    let blocker = handle.open_job(new_job("還沒做完的")).unwrap();
    let mut opened = Vec::new();
    for by in By::ALL {
        for (how, opening, after) in [
            ("先不開始", Opening::Undecided, vec![]),
            ("開了就開始", Opening::StartNow, vec![]),
            ("開了就開始但要等", Opening::StartNow, vec![blocker]),
        ] {
            let id = handle
                .open_job(NewJob {
                    opening,
                    after,
                    by,
                    ..new_job(how)
                })
                .unwrap();
            opened.push((by, how, id));
        }
    }
    drop(handle);
    drop(writer);

    let reader = Reader::open(&db).unwrap();
    for (by, how, id) in opened {
        let history = reader.history(id).unwrap();
        let first = history.first().expect("一筆歷史都沒有");
        assert_eq!(
            (first.version, first.actor.as_str(), &first.note),
            (1, by.as_str(), &Note::Opened),
            "{by:?}「{how}」開的工作，第一筆要是開了"
        );
        assert_eq!(
            history.iter().filter(|h| h.note == Note::Opened).count(),
            1,
            "{by:?}「{how}」：開了只能有一筆"
        );
        for h in &history {
            assert_eq!(
                h.actor,
                by.as_str(),
                "{by:?}「{how}」開的工作第 {} 筆",
                h.seq
            );
        }
    }
}

/// 資料檔裡每個 `actor IN (…)` 限制收的那幾個字，跟程式的 `By::ALL` 一樣；`table_publishes.role` 的限制跟
/// `PUBLISH_ROLES` 一樣、`job_switches.how` 的限制跟 `SWITCH_HOWS` 一樣、`upgrade_items` 的 `verdict`、`outcome`
/// 跟 `VERDICTS`、`ITEM_OUTCOMES` 一樣：任一邊多一個就紅。讀的是升級到最新的資料檔裡各表現在的定義，
/// 之後哪一號改了那張表、或新表也記「是誰」，照樣比得到。
#[test]
fn the_files_actor_check_matches_the_programs_list() {
    let dir = temp_dir("open-actor-check");
    drop(open_writer(&dir));
    let conn = read_only(&dir.join("foreman.db"));
    let tables: Vec<(String, String)> = conn
        .prepare("SELECT name, sql FROM sqlite_schema WHERE type = 'table' AND sql IS NOT NULL")
        .unwrap()
        .query_map([], |r| Ok((r.get(0)?, r.get(1)?)))
        .unwrap()
        .collect::<Result<_, _>>()
        .unwrap();
    // 「<欄位> IN (」後面那串字，排好。
    let words = |sql: &str, column: &str| -> Option<Vec<String>> {
        let (_, rest) = sql.split_once(&format!("{column} IN ("))?;
        let (list, _) = rest.split_once(')').unwrap();
        let mut out: Vec<String> = list
            .split(',')
            .map(|w| w.trim().trim_matches('\'').to_string())
            .collect();
        out.sort();
        Some(out)
    };
    let mut in_program: Vec<String> = By::ALL.iter().map(|b| b.as_str().to_string()).collect();
    in_program.sort();
    let with_actor: Vec<&str> = tables
        .iter()
        .filter_map(|(name, sql)| {
            let in_file = words(sql, "actor")?;
            assert_eq!(in_file, in_program, "{name} 的 actor 限制");
            Some(name.as_str())
        })
        .collect();
    assert_eq!(
        with_actor,
        [
            "history",
            "table_publishes",
            "job_switches",
            "leftovers",
            "grants",
            "results_seen",
            "prevent_items",
            "notes"
        ]
    );
    let roles_sql = &tables
        .iter()
        .find(|(n, _)| n == "table_publishes")
        .unwrap()
        .1;
    let mut roles: Vec<String> = PUBLISH_ROLES.iter().map(ToString::to_string).collect();
    roles.sort();
    assert_eq!(words(roles_sql, "role").unwrap(), roles);
    let switches_sql = &tables.iter().find(|(n, _)| n == "job_switches").unwrap().1;
    let mut hows: Vec<String> = SWITCH_HOWS.iter().map(ToString::to_string).collect();
    hows.sort();
    assert_eq!(words(switches_sql, "how").unwrap(), hows);
    let items_sql = &tables.iter().find(|(n, _)| n == "upgrade_items").unwrap().1;
    let sorted = |list: &[&str]| {
        let mut v: Vec<String> = list.iter().map(ToString::to_string).collect();
        v.sort();
        v
    };
    assert_eq!(words(items_sql, "verdict").unwrap(), sorted(&VERDICTS));
    assert_eq!(words(items_sql, "outcome").unwrap(), sorted(&ITEM_OUTCOMES));
}
