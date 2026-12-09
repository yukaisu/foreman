//! 讀工作時逐件讀到底：一件壞了只標那一件讀不出來，其他件照常；每件帶著算好的「要不要你出手」。
//!
//! 邊界：真的在暫存資料夾開資料檔、起寫入的執行緒；壞法是直接用 rusqlite 改資料檔（改 `jobs` 同一句加版本號）。
//! 狀態欄有 `json_valid` 檢查，「不是合法 JSON」造不出來，改用合法 JSON 但轉不回工作。
//! 壞的那件用自己的一份凍結（換一段提示詞），三件共用一份的話改一份三件一起壞，驗不到「其他件照常」。
//! 保護不到：回的類別跟畫面格式說明對不對得上（`needs_you_format.rs`）；函式本身每種狀態的答案（core 的 `needs_you.rs`）。
#![allow(clippy::unwrap_used, clippy::expect_used)]

mod store_common;

use foreman::store::read::Reader;
use foreman::store::writer::{Handle, Writer};
use foreman::store::{Actor, JobId, NewJob, Opening, Read, StoreError, Unreadable};
use foreman_core::decide::{Event, Status};
use foreman_core::needs_you::{Can, Waiting};
use foreman_core::table::Value;
use rusqlite::Connection;
use std::collections::BTreeSet;
use std::path::Path;
use std::time::Instant;
use store_common::{
    child, demo_snapshot, drop_job, needs_fact_job, new_job, open_writer, passed, readable, send,
    temp_dir, tick, ticking_clock, walk_job,
};

const P: Actor = Actor::Program;

/// 讀不出來不帶的 `jobs` 欄位，各附理由。
const LEFT_OUT: [(&str, &str); 4] = [
    ("state", "壞的就是它，要從它算的都不給"),
    ("status", "資料檔從 state 算的"),
    ("step", "資料檔從 state 算的"),
    ("run", "資料檔從 state 算的"),
];

/// 資料檔裡這件工作存的欄位（扣掉 `LEFT_OUT`），照原值轉成 JSON；`started` 存 0／1，轉成真假。
/// 跟讀不出來轉成的 JSON 比，期望值從資料檔另查，不從讀的那一邊來。
fn stored(conn: &Connection, id: JobId) -> serde_json::Value {
    use rusqlite::types::ValueRef;
    let mut stmt = conn.prepare("SELECT * FROM jobs WHERE id = ?1").unwrap();
    let names: Vec<String> = stmt.column_names().map(str::to_string).collect();
    stmt.query_row([id], |r| {
        let mut out = serde_json::Map::new();
        for (i, name) in names.iter().enumerate() {
            if LEFT_OUT.iter().any(|(n, _)| n == name) {
                continue;
            }
            let v = match r.get_ref(i)? {
                ValueRef::Null => serde_json::Value::Null,
                ValueRef::Integer(n) if name == "started" => serde_json::Value::Bool(n == 1),
                ValueRef::Integer(n) => n.into(),
                ValueRef::Text(t) => String::from_utf8_lossy(t).into_owned().into(),
                other => panic!("{name} 是沒想到的型別：{other:?}"),
            };
            out.insert(name.clone(), v);
        }
        Ok(serde_json::Value::Object(out))
    })
    .unwrap()
}

fn unreadable(read: Read) -> Unreadable {
    match read {
        Read::Unreadable(u) => *u,
        Read::Ok(r) => panic!("應該讀不出來，卻讀得出來：{:?}", r.row.job.status),
    }
}

/// 開工作的同一筆寫入裡就開始走（去處本週、算按過開始）。
fn start_now(job: NewJob) -> NewJob {
    NewJob {
        opening: Opening::StartNow,
        ..job
    }
}

/// 現在的版本號與執行編號。
fn now_of(reader: &Reader, id: JobId) -> (i64, u64) {
    let row = readable(reader.job(id).unwrap().unwrap()).row;
    (row.version, row.job.status.run().unwrap_or(0))
}

/// 開三件，第 2 件用自己的一份凍結；回第 2 件的指紋。
fn three_jobs(dir: &Path) -> String {
    let writer = open_writer(dir);
    let h = writer.handle();
    h.open_job(new_job("一")).unwrap();
    let own = demo_snapshot("壞的那件自己的提示詞");
    let fp = own.fingerprint.clone();
    h.open_job(NewJob {
        snapshot: own,
        ..new_job("二")
    })
    .unwrap();
    h.open_job(new_job("三")).unwrap();
    drop(writer);
    // 第 2 件每個時間、選填欄位都給不一樣的值：讀不出來時抄錯欄位（例如去處時間抄成建立時間）才看得出來。
    let conn = Connection::open(dir.join("foreman.db")).unwrap();
    conn.execute(
        "UPDATE jobs SET not_before = created_at + 1, waiting_since = created_at + 2, \
         place_since = created_at + 3, updated_at = created_at + 4, moved_from = '舊編號', \
         place = 'this_week', started = 1, parent_job = 1, parent_step = 0, parent_run = 7, \
         parent_index = 1, version = version + 1 WHERE id = 2",
        [],
    )
    .unwrap();
    fp
}

/// 一種壞法：叫什麼、改壞的那句 SQL、期望的錯誤種類。
type Breakage = (&'static str, String, fn(&StoreError) -> bool);

fn breakages(fp: &str) -> Vec<Breakage> {
    vec![
        (
            "狀態轉不回工作",
            r#"UPDATE jobs SET state = '{"x":1}', version = version + 1 WHERE id = 2"#.to_string(),
            |e| matches!(e, StoreError::BadState { job: 2, .. }),
        ),
        (
            "凍結內容被改",
            format!(
                "UPDATE snapshots SET body = CAST(replace(CAST(body AS TEXT), '壞的那件', '改過的') AS BLOB) \
                 WHERE fingerprint = '{fp}'"
            ),
            |e| matches!(e, StoreError::BadSnapshot(_)),
        ),
        (
            "凍結不見",
            format!("DELETE FROM snapshots WHERE fingerprint = '{fp}'"),
            |e| matches!(e, StoreError::NoSuchSnapshot(_)),
        ),
        (
            "父工作只有一欄",
            "UPDATE jobs SET parent_step = NULL, version = version + 1 WHERE id = 2".to_string(),
            |e| matches!(e, StoreError::BadState { job: 2, .. }),
        ),
        (
            // 資料檔的檢查擋著寫不進去（測試先關掉檢查）；程式換版少認一種去處時，舊資料會長這樣。
            "不認得的去處",
            // 按過開始只能在本週（資料檔的觸發器擋，關掉檢查也擋），所以同一句清掉。
            "UPDATE jobs SET place = 'someday', started = 0, version = version + 1 WHERE id = 2"
                .to_string(),
            |e| matches!(e, StoreError::BadState { job: 2, detail } if detail.contains("someday")),
        ),
    ]
}

#[test]
fn one_broken_job_does_not_spoil_the_rest() {
    for n in 0..breakages("").len() {
        let dir = temp_dir(&format!("read-each-{n}"));
        let db = dir.join("foreman.db");
        let fp = three_jobs(&dir);
        let (what, sql, want) = breakages(&fp).remove(n);
        let conn = Connection::open(&db).unwrap();
        conn.pragma_update(None, "foreign_keys", "OFF").unwrap();
        conn.pragma_update(None, "ignore_check_constraints", "ON")
            .unwrap();
        assert_eq!(
            conn.execute(&sql, []).unwrap(),
            1,
            "{what}：改壞那句沒改到一列"
        );
        let want_row = stored(&conn, 2);

        let reader = Reader::open(&db).unwrap();
        let all = reader.jobs().unwrap();
        assert_eq!(all.len(), 3, "{what}");
        let mut all = all.into_iter();
        assert_eq!(readable(all.next().unwrap()).row.title, "一", "{what}");
        let broken = all.next().unwrap();
        assert_eq!(readable(all.next().unwrap()).row.title, "三", "{what}");
        for u in [
            unreadable(broken),
            unreadable(reader.job(2).unwrap().unwrap()),
        ] {
            let got = serde_json::to_value(&u).unwrap();
            assert_eq!(got, want_row, "{what}：帶的欄位值要跟資料檔存的一樣");
            assert!(want(&u.error), "{what}：錯誤種類不對：{:?}", u.error);
            assert!(!u.error.to_string().is_empty(), "{what}：要帶錯誤原文");
            println!("{what}：{}", u.error);
        }
    }
}

#[test]
fn a_finished_job_does_not_read_back_its_table() {
    let dir = temp_dir("read-each-done");
    let db = dir.join("foreman.db");
    let fp = three_jobs(&dir);
    {
        let writer = open_writer(&dir);
        drop_job(&writer.handle(), 2, "不做了", P).unwrap();
    }
    let conn = Connection::open(&db).unwrap();
    let (_, sql, _) = breakages(&fp).remove(1);
    assert_eq!(conn.execute(&sql, []).unwrap(), 1);
    let r = readable(Reader::open(&db).unwrap().job(2).unwrap().unwrap());
    assert_eq!(r.row.job.status, Status::Cancelled);
    assert_eq!((r.table, r.you), (None, None));
    // 對照組：沒取消的那件同一種壞法要讀不出來，上面才算驗到東西。
    let dir = temp_dir("read-each-done-control");
    let db = dir.join("foreman.db");
    let fp = three_jobs(&dir);
    let conn = Connection::open(&db).unwrap();
    let (_, sql, _) = breakages(&fp).remove(1);
    conn.execute(&sql, []).unwrap();
    unreadable(Reader::open(&db).unwrap().job(2).unwrap().unwrap());
}

/// 一件缺資料的工作停住後，手改成缺一個表沒宣告的資料：讀單件、讀全部都讀不出來。
#[test]
fn missing_an_undeclared_fact_is_unreadable() {
    let dir = temp_dir("read-each-undeclared");
    let db = dir.join("foreman.db");
    {
        let writer = open_writer(&dir);
        let h = writer.handle();
        h.open_job(start_now(needs_fact_job("缺資料"))).unwrap();
    }
    let reader = Reader::open(&db).unwrap();
    let before = readable(reader.job(1).unwrap().unwrap());
    let you = before.you.expect("停在缺資料要等你");
    assert!(matches!(you.need.waiting, Waiting::MissingFact { .. }));
    let conn = Connection::open(&db).unwrap();
    let changed = conn
        .execute(
            "UPDATE jobs SET state = json_set(state, '$.status.why.fact', 'nope'), \
             version = version + 1 WHERE id = 1",
            [],
        )
        .unwrap();
    assert_eq!(changed, 1);
    let reader = Reader::open(&db).unwrap();
    for read in [
        reader.job(1).unwrap().unwrap(),
        reader.jobs().unwrap().remove(0),
    ] {
        let u = unreadable(read);
        assert!(
            matches!(&u.error, StoreError::BadState { job: 1, detail } if detail.contains("nope")),
            "{:?}",
            u.error
        );
    }
}

/// 手改過、資料檔擋不住的另外三種：停的格子超出步驟表、題目的執行編號是負的，都只標那一件讀不出來；
/// 資料庫本身壞了（少一張表）是後端壞了，整包回錯。
#[test]
fn hand_edits_mark_one_job_but_a_broken_file_fails_the_whole_read() {
    let dir = temp_dir("read-each-hand");
    let db = dir.join("foreman.db");
    {
        let writer = open_writer(&dir);
        let h = writer.handle();
        for title in [
            "停的格子超出表",
            "題目的執行編號是負的",
            "好的那件",
            "停的格子剛好等於格數",
        ] {
            h.open_job(start_now(needs_fact_job(title))).unwrap();
        }
        h.open_job(start_now(walk_job("在跑的格子等於格數", true)))
            .unwrap();
    }
    let conn = Connection::open(&db).unwrap();
    // 缺資料的示範表 2 格、會走的示範表 5 格：等於格數就已經超出（格子從 0 算）。
    for (id, step) in [(1, 99), (4, 2), (5, 5)] {
        let changed = conn
            .execute(
                "UPDATE jobs SET state = json_set(state, '$.status.step', ?1), \
                 version = version + 1 WHERE id = ?2",
                [step, id],
            )
            .unwrap();
        assert_eq!(changed, 1);
    }
    let kind: String = conn
        .query_row("SELECT status FROM jobs WHERE id = 5", [], |r| r.get(0))
        .unwrap();
    assert_eq!(kind, "running", "第 5 件要是在跑，才驗到等你以外的狀態");
    conn.execute(
        "INSERT INTO questions (job_id, run, question, default_answer, undoable, asked_at) \
         VALUES (2, -1, '選哪個', 'a', 1, 0)",
        [],
    )
    .unwrap();
    let reader = Reader::open(&db).unwrap();
    let all = reader.jobs().unwrap();
    assert_eq!(all.len(), 5);
    readable(all[2].clone());
    for (id, word) in [(1, "99"), (2, "-1"), (4, "第 2 格"), (5, "第 5 格")] {
        let i = usize::try_from(id - 1).unwrap();
        for read in [all[i].clone(), reader.job(id).unwrap().unwrap()] {
            let u = unreadable(read);
            assert!(
                matches!(&u.error, StoreError::BadState { job, detail } if *job == id && detail.contains(word)),
                "工作 {id}：{:?}",
                u.error
            );
        }
    }

    conn.execute("DROP TABLE questions", []).unwrap();
    let reader = Reader::open(&db).unwrap();
    assert!(
        matches!(reader.jobs(), Err(StoreError::Db(_))),
        "資料庫本身壞了要整包回錯，不是標成某一件讀不出來"
    );
    assert!(matches!(reader.job(3), Err(StoreError::Db(_))));
}

/// 讀不出來帶的欄位要跟 `jobs` 表一致：表多一欄沒跟上就紅。
#[test]
fn unreadable_carries_every_stored_column() {
    let dir = temp_dir("read-each-columns");
    let db = dir.join("foreman.db");
    three_jobs(&dir);
    let conn = Connection::open(&db).unwrap();
    let (_, sql, _) = breakages("").remove(0);
    conn.execute(&sql, []).unwrap();
    let mut stmt = conn
        .prepare("SELECT name FROM pragma_table_xinfo('jobs')")
        .unwrap();
    let columns: BTreeSet<String> = stmt
        .query_map([], |r| r.get(0))
        .unwrap()
        .collect::<Result<_, _>>()
        .unwrap();
    for (name, _) in LEFT_OUT {
        assert!(
            columns.contains(name),
            "排除清單的 {name} 已經不在 jobs 表，拿掉它"
        );
    }
    let want: BTreeSet<String> = columns
        .into_iter()
        .filter(|c| !LEFT_OUT.iter().any(|(n, _)| n == c))
        .collect();
    let u = unreadable(Reader::open(&db).unwrap().job(2).unwrap().unwrap());
    let json = serde_json::to_value(&u).unwrap();
    let got: BTreeSet<String> = json.as_object().unwrap().keys().cloned().collect();
    assert_eq!(got, want, "讀不出來帶的欄位跟 jobs 表對不上");
}

#[test]
fn since_comes_from_the_store() {
    let dir = temp_dir("read-each-since");
    let db = dir.join("foreman.db");
    let writer = Writer::open(&db, ticking_clock()).unwrap();
    let h = writer.handle();
    // 第 0、1 次寫入：開兩件，都在開的那一筆就開始走。第 2 次寫入：停在關卡那件計畫過了。
    let gate = h.open_job(start_now(walk_job("停在關卡", true))).unwrap();
    let choose = h.open_job(start_now(walk_job("在跑有題", true))).unwrap();
    let reader = Reader::open(&db).unwrap();
    let (_, r) = now_of(&reader, gate);
    send(&h, gate, passed(r, Some(vec![child("一")])), P).unwrap();
    let got = readable(reader.job(gate).unwrap().unwrap());
    let you = got.you.expect("停在關卡要等你");
    assert_eq!(you.need.waiting, Waiting::GateUnknown);
    assert_eq!(you.since, Some(tick(2)), "停下等你：轉進等你那次寫入的時間");

    // 在跑那件：這次執行兩題（被問的時間 50、20）、上一次執行一題（10）、答過一題（5）。
    let (_, r) = now_of(&reader, choose);
    let conn = Connection::open(&db).unwrap();
    for (run, asked, answer) in [
        (r, 50, None),
        (r, 20, None),
        (r - 1, 10, None),
        (r, 5, Some("好")),
    ] {
        conn.execute(
            "INSERT INTO questions (job_id, run, question, default_answer, undoable, asked_at, answer) \
             VALUES (?1, ?2, '選哪個', 'a', 1, ?3, ?4)",
            rusqlite::params![choose, run as i64, tick(0) + asked, answer],
        )
        .unwrap();
    }
    let got = readable(reader.job(choose).unwrap().unwrap());
    let you = got.you.expect("這次執行有沒答的題要等你");
    assert_eq!(
        you.need.waiting,
        Waiting::Choose {
            questions: vec![1, 2]
        }
    );
    assert_eq!(
        you.since,
        Some(tick(0) + 20),
        "選一個：這次執行最早那題被問的時間"
    );
}

/// 走到五種停下原因之一，回工作編號。
fn stopped(h: &Handle, reader: &Reader, why: &str) -> JobId {
    let start = |job| {
        let id = h.open_job(start_now(job)).unwrap();
        (id, now_of(reader, id).1)
    };
    match why {
        "關卡" | "子工作被取消" => {
            let (id, r) = start(walk_job(why, true));
            send(h, id, passed(r, Some(vec![child("一")])), P).unwrap();
            if why == "子工作被取消" {
                let (v, r) = now_of(reader, id);
                send(h, id, Event::Approve { run: r }, Actor::Cli { seen: v }).unwrap();
                let (_, r) = now_of(reader, id);
                send(
                    h,
                    id,
                    Event::ChildrenDone {
                        run: r,
                        cancelled: 1,
                    },
                    P,
                )
                .unwrap();
            }
            id
        }
        "不過" => {
            let (id, r) = start(walk_job(why, true));
            let e = Event::Failed {
                run: r,
                reason: "沒過".to_string(),
            };
            send(h, id, e, P).unwrap();
            id
        }
        "沒做完" => {
            let (id, r) = start(walk_job(why, true));
            let e = Event::Broken {
                run: r,
                reason: "逾時".to_string(),
            };
            send(h, id, e, P).unwrap();
            id
        }
        "缺資料" => start(needs_fact_job(why)).0,
        other => panic!("不認得 {other}"),
    }
}

/// 函式說收的，經資料檔真的送一定收；說不收的一定被拒絕。資料檔送事時還會連走，這裡連那段一起驗。
#[test]
fn can_matches_what_the_store_accepts() {
    let dir = temp_dir("read-each-can");
    let db = dir.join("foreman.db");
    let writer = open_writer(&dir);
    let h = writer.handle();
    h.open_job(new_job("佔位")).unwrap();
    let reader = Reader::open(&db).unwrap();
    for why in ["關卡", "不過", "沒做完", "缺資料", "子工作被取消"] {
        for can in Can::ALL {
            let id = stopped(&h, &reader, why);
            let r = readable(reader.job(id).unwrap().unwrap());
            let Status::WaitingYou { run, .. } = r.row.job.status else {
                panic!("{why}：沒停在等你：{:?}", r.row.job.status);
            };
            let said = r.you.expect("停下等你").need.can.contains(&can);
            let event = match can {
                Can::Approve => Event::Approve { run },
                Can::Reject => Event::Reject {
                    run,
                    note: "不對".to_string(),
                },
                Can::Retry => Event::Retry { run },
                Can::GiveFact => Event::GiveFact {
                    run,
                    fact: "m".to_string(),
                    value: Value::Int(3),
                },
            };
            let sent = send(
                &h,
                id,
                event,
                Actor::Cli {
                    seen: r.row.version,
                },
            );
            match (&sent, said) {
                (Ok(_), true) => {}
                (Err(StoreError::Refused(_)), false) => {}
                _ => panic!("{why} 的 {can:?}：函式說 {said}，資料檔回 {sent:?}"),
            }
        }
    }
}

/// 量讀全部的時間：1,000 件同一份表，每件各讀回一次凍結。
/// CI 不跑（`#[ignore]`）：時間看機器，放進 CI 只會偶爾誤紅。改讀取這段程式的人在發 PR 前手動跑一次
/// （`cargo test --locked -p foreman --test store_read_each -- --ignored --nocapture thousand_jobs_one_table`），
/// 毫秒數寫進 PR。刻意只印數字、不斷言：超過 200 毫秒由寫 PR 的人停下，另開線想快取。
#[test]
#[ignore]
fn thousand_jobs_one_table() {
    let dir = temp_dir("read-each-thousand");
    let db = dir.join("foreman.db");
    let writer = open_writer(&dir);
    let h = writer.handle();
    for i in 0..1_000 {
        h.open_job(new_job(&format!("第 {i} 件"))).unwrap();
    }
    let reader = Reader::open(&db).unwrap();
    let start = Instant::now();
    let all = reader.jobs().unwrap();
    let ms = start.elapsed().as_secs_f64() * 1_000.0;
    assert_eq!(all.len(), 1_000);
    all.into_iter().for_each(|r| drop(readable(r)));
    println!("讀全部 1,000 件（同一份表、每件讀回凍結）：{ms:.1} 毫秒");
}
