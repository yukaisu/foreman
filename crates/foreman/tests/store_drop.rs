//! 放棄與併進：狀態取消、去處放棄、原因（併進另外記被併進哪件）同一次寫入；外面送不了取消；
//! 讀不回步驟表的工作也放得掉；不該出現的組合資料檔自己擋。
//!
//! 邊界：真的在暫存資料夾開資料檔、起寫入的執行緒；工人與你都由測試扮演（直接送事、直接移動）。
//! 1. 停在等開始、在跑、等你、被停掉的各放棄一次：四樣一起變、版本號加一、歷史放棄接取消同一個版本號；
//!    在跑的多一筆叫停、那一次執行收尾成取消，之後的舊回報被拒絕；人帶舊版本號回畫面過期。
//! 2. 併進：原因是「併進：那件現在的標題」、記被併進哪件；做完的、狀態讀不出來的也收；
//!    自己、已放棄、不存在的拒絕；帶舊版本號時先回畫面過期。
//! 3. 寫歷史、寫要做的事那一步失敗：整份資料檔跟之前一樣。
//! 4. 外面直接送取消被拒絕、什麼都沒寫。
//! 5. 凍結的表壞了、不見了的放得掉，放完讀得出來；存的狀態壞了的放不掉、什麼都沒寫。
//! 6. 不該出現的組合直接新增、修改資料檔都被擋；程式與資料檔對「空白」的認定逐字一樣。
//! 7. 畫面格式的三條去處規矩：放棄一筆寫完、去處寫做完只有週回顧、去處不存兩份。
//!
//! 保護不到：〔復原〕（之後網頁後端那段）；放棄父工作時它的子工作（開子工作那塊還沒做）。
#![allow(clippy::unwrap_used, clippy::expect_used)]

mod store_common;

use foreman::store::read::Reader;
use foreman::store::writer::{Handle, Writer};
use foreman::store::{
    Act, Actor, Applied, BLANK, JobId, Move, NewJob, Read, Shelf, StoreError, Words,
};
use foreman_core::decide::{Effect, Event, Note, Refusal, Status, Why};
use foreman_core::place::Place;
use rusqlite::Connection;
use std::path::PathBuf;
use store_common::{
    WALK, drop_job, dump, move_to, passed, readable, send, snapshot_of, started_walk_job, temp_dir,
    ticking_clock, walk_job,
};

const P: Actor = Actor::Program;

fn setup(name: &str) -> (PathBuf, Writer) {
    let dir = temp_dir(name);
    let db = dir.join("foreman.db");
    let writer = Writer::open(&db, ticking_clock()).unwrap();
    (db, writer)
}

fn version_of(conn: &Connection, job: JobId) -> i64 {
    conn.query_row("SELECT version FROM jobs WHERE id = ?1", [job], |r| {
        r.get(0)
    })
    .unwrap()
}

fn effects_of(conn: &Connection, job: JobId) -> Vec<Effect> {
    conn.prepare("SELECT effect FROM effects WHERE job_id = ?1 ORDER BY id")
        .unwrap()
        .query_map([job], |r| r.get::<_, String>(0))
        .unwrap()
        .map(|t| serde_json::from_str(&t.unwrap()).unwrap())
        .collect()
}

fn merge(h: &Handle, job: JobId, into: JobId, actor: Actor) -> Result<Applied, StoreError> {
    move_to(h, job, Move::MergeInto { into }, actor)
}

/// 停在關卡的一件：開出來就在跑，回報過後停在第 1 格等你，版本號 2。
fn at_gate(h: &Handle, title: &str) -> JobId {
    let job = h.open_job(started_walk_job(title, true)).unwrap();
    send(h, job, passed(1, Some(Vec::new())), P).unwrap();
    job
}

/// 走到做完的一件（不截圖那格）。
fn done(h: &Handle, title: &str) -> JobId {
    let job = h.open_job(started_walk_job(title, false)).unwrap();
    send(h, job, passed(1, Some(Vec::new())), P).unwrap();
    send(h, job, Event::Approve { run: 2 }, Actor::Web { seen: 2 }).unwrap();
    send(h, job, passed(3, None), P).unwrap();
    job
}

#[test]
fn t1_dropping_writes_state_place_and_reason_together() {
    let (db, writer) = setup("drop-each");
    let h = writer.handle();
    let conn = Connection::open(&db).unwrap();
    let pending = h.open_job(walk_job("等開始", true)).unwrap();
    let running = h.open_job(started_walk_job("在跑", true)).unwrap();
    let gate = at_gate(&h, "等你");
    let halted = h.open_job(started_walk_job("被停掉", true)).unwrap();
    move_to(&h, halted, Move::To(Shelf::Later), P).unwrap();

    let cases = [
        (pending, Place::Undecided, Status::Pending),
        (
            running,
            Place::ThisWeek,
            Status::Running { step: 0, run: 1 },
        ),
        (
            gate,
            Place::ThisWeek,
            Status::WaitingYou {
                step: 1,
                run: 2,
                why: Why::Gate,
            },
        ),
        (halted, Place::Later, Status::Halted { step: 0 }),
    ];
    for (job, from, was) in cases {
        let seen = version_of(&conn, job);
        // 人帶舊版本號：畫面過期，什麼都沒寫。
        let before = dump(&db);
        let stale = drop_job(&h, job, "不做了", Actor::Web { seen: seen - 1 }).unwrap_err();
        assert!(matches!(stale, StoreError::Stale { .. }), "{stale:?}");
        assert_eq!(dump(&db), before, "{job}：帶舊版本號卻寫了東西");

        let effects_before = effects_of(&conn, job).len();
        let got = drop_job(&h, job, "  不做了\t", Actor::Web { seen }).unwrap();
        // 回給呼叫的一方與讀回來的四樣一起變（格式規矩：放棄在同一筆寫入裡做完）。
        assert_eq!(
            (got.version, &got.job.status, got.place, got.started),
            (seen + 1, &Status::Cancelled, Place::Dropped, false),
            "{job}"
        );
        let reader = Reader::open(&db).unwrap();
        let row = readable(reader.job(job).unwrap().unwrap()).row;
        assert_eq!(
            (
                row.version,
                &row.job.status,
                row.place,
                row.dropped_reason.as_deref(),
                row.merged_into
            ),
            (
                seen + 1,
                &Status::Cancelled,
                Place::Dropped,
                Some("不做了"),
                None
            ),
            "{job}：前後空白要拿掉"
        );
        let history = reader.history(job).unwrap();
        let tail: Vec<(i64, &Note)> = history[history.len() - 2..]
            .iter()
            .map(|h| (h.version, &h.note))
            .collect();
        let dropped = Note::Dropped {
            reason: "不做了".into(),
            merged_into: None,
            from,
            was: was.clone(),
        };
        assert_eq!(
            tail,
            vec![(seen + 1, &dropped), (seen + 1, &Note::Cancelled)],
            "{job}"
        );
        assert!(
            history[..history.len() - 2]
                .iter()
                .all(|h| h.version <= seen),
            "{job}：這次寫的歷史要都帶同一個版本號"
        );
        let new_effects = &effects_of(&conn, job)[effects_before..];
        if job == running {
            assert_eq!(new_effects, [Effect::Stop { step: 0, run: 1 }]);
            // 那一次執行在同一筆寫入收尾成取消。
            let runs = reader.runs(job).unwrap();
            let last = runs.last().unwrap();
            assert_eq!(
                (last.run, last.result.as_deref(), last.ended_at.is_some()),
                (1, Some("cancelled"), true)
            );
        } else {
            assert!(
                new_effects.is_empty(),
                "{job}：沒在跑卻叫停 {new_effects:?}"
            );
        }
    }
    // 放棄之後才到的舊回報被拒絕。
    let late = send(&h, running, passed(1, Some(Vec::new())), P).unwrap_err();
    assert_eq!(late, StoreError::Refused(Refusal::Finished));
    // 放棄過的不能再放棄。
    let again = drop_job(&h, pending, "再一次", P).unwrap_err();
    assert_eq!(again, StoreError::Refused(Refusal::Finished));
}

#[test]
fn t2_merging_records_the_target_and_its_title() {
    let (db, writer) = setup("drop-merge");
    let h = writer.handle();
    let conn = Connection::open(&db).unwrap();
    // 標題前後的空白不進原因。
    let target = h
        .open_job(started_walk_job(" 找書搜尋改版\u{3000}", true))
        .unwrap();
    let finished = done(&h, "做完那件");
    let dup = h.open_job(walk_job("重複一", true)).unwrap();
    let dup2 = h.open_job(walk_job("重複二", true)).unwrap();
    let dropped = h.open_job(walk_job("已放棄", true)).unwrap();
    drop_job(&h, dropped, "不做了", P).unwrap();

    let got = merge(&h, dup, target, Actor::Web { seen: 1 }).unwrap();
    assert_eq!(
        (got.job.status, got.place),
        (Status::Cancelled, Place::Dropped)
    );
    // 做完的也收：重複的工作常常是被做完的那件做掉了。
    merge(&h, dup2, finished, Actor::Cli { seen: 1 }).unwrap();
    let reader = Reader::open(&db).unwrap();
    for (job, into, reason) in [
        (dup, target, "併進：找書搜尋改版"),
        (dup2, finished, "併進：做完那件"),
    ] {
        let row = readable(reader.job(job).unwrap().unwrap()).row;
        assert_eq!(
            (row.dropped_reason.as_deref(), row.merged_into),
            (Some(reason), Some(into))
        );
        let history = reader.history(job).unwrap();
        assert!(matches!(
            &history[history.len() - 2].note,
            Note::Dropped { merged_into: Some(i), reason: r, .. } if *i == into && r == reason
        ));
    }

    // 不行的對象：自己、已放棄的回 BadMergeTarget，不存在的回 NoSuchJob；都什麼都沒寫。
    let victim = h.open_job(walk_job("還在", true)).unwrap();
    let seen = Actor::Web {
        seen: version_of(&conn, victim),
    };
    let before = dump(&db);
    // 版本號舊了先回畫面過期，不管對象行不行（重新整理後他才看得到真正的狀況）。
    let old = Actor::Web {
        seen: version_of(&conn, victim) - 1,
    };
    for into in [victim, dropped, 999] {
        let err = merge(&h, victim, into, old).unwrap_err();
        assert!(
            matches!(err, StoreError::Stale { .. }),
            "併進 {into}：{err:?}"
        );
    }
    for into in [victim, dropped] {
        let err = merge(&h, victim, into, seen).unwrap_err();
        assert!(
            matches!(&err, StoreError::BadMergeTarget { into: i, .. } if *i == into),
            "併進 {into}：{err:?}"
        );
        println!("{err}");
    }
    assert_eq!(
        merge(&h, victim, 999, seen),
        Err(StoreError::NoSuchJob(999))
    );
    assert_eq!(dump(&db), before, "被拒絕的併進寫了東西");

    // 對象狀態讀不出來也併得進去：只讀它的標題與去處，不改它。
    let broken = h.open_job(walk_job("狀態壞了", true)).unwrap();
    conn.execute(
        "UPDATE jobs SET state = '{\"x\":1}', version = version + 1 WHERE id = ?1",
        [broken],
    )
    .unwrap();
    merge(&h, victim, broken, seen).unwrap();
    let row = readable(Reader::open(&db).unwrap().job(victim).unwrap().unwrap()).row;
    assert_eq!(row.merged_into, Some(broken));
}

#[test]
fn t3_a_failure_halfway_leaves_the_file_untouched() {
    let (db, writer) = setup("drop-halfway");
    let h = writer.handle();
    let running = h.open_job(started_walk_job("在跑", true)).unwrap();
    let target = h.open_job(walk_job("對象", true)).unwrap();
    let conn = Connection::open(&db).unwrap();
    for table in ["history", "effects"] {
        conn.execute_batch(&format!(
            "CREATE TRIGGER test_fail BEFORE INSERT ON {table} \
             BEGIN SELECT RAISE(ABORT, '測試故意讓這步失敗'); END;"
        ))
        .unwrap();
        let before = dump(&db);
        let dropped = drop_job(&h, running, "不做了", Actor::Web { seen: 1 });
        assert!(
            matches!(dropped, Err(StoreError::Db(_))),
            "{table}：{dropped:?}"
        );
        assert_eq!(dump(&db), before, "寫 {table} 失敗，放棄卻留下了東西");
        let merged = merge(&h, running, target, Actor::Web { seen: 1 });
        assert!(
            matches!(merged, Err(StoreError::Db(_))),
            "{table}：{merged:?}"
        );
        assert_eq!(dump(&db), before, "寫 {table} 失敗，併進卻留下了東西");
        conn.execute_batch("DROP TRIGGER test_fail;").unwrap();
    }
    // 拿掉之後照常放得掉（確認上面是被那一步擋下，不是別的原因）。
    drop_job(&h, running, "不做了", Actor::Web { seen: 1 }).unwrap();
}

#[test]
fn t4_cancel_from_outside_is_refused() {
    let (db, writer) = setup("drop-no-cancel");
    let h = writer.handle();
    let job = h.open_job(started_walk_job("在跑", true)).unwrap();
    let rx = h.subscribe().unwrap();
    let before = dump(&db);
    for actor in [Actor::Web { seen: 1 }, Actor::Cli { seen: 1 }, P] {
        let got = h.apply(Act::new(job, Event::Cancel, actor));
        assert_eq!(got, Err(StoreError::Refused(Refusal::NotNow)), "{actor:?}");
    }
    assert_eq!(dump(&db), before, "直接送取消卻寫了東西");
    assert!(rx.try_recv().is_err(), "直接送取消卻發了通知");
}

#[test]
fn t5_a_job_whose_table_cannot_be_read_can_still_be_dropped() {
    let (db, writer) = setup("drop-broken");
    let h = writer.handle();
    let open = |title: &str, prompt: &str| {
        h.open_job(NewJob {
            snapshot: snapshot_of(WALK, prompt),
            ..started_walk_job(title, true)
        })
        .unwrap()
    };
    let bad_body = open("表壞了", "只給壞表用");
    let no_body = open("表不見了", "只給不見的表用");
    let bad_state = h.open_job(started_walk_job("狀態壞了", true)).unwrap();
    let conn = Connection::open(&db).unwrap();
    let fp = |job: JobId| -> String {
        conn.query_row("SELECT fingerprint FROM jobs WHERE id = ?1", [job], |r| {
            r.get(0)
        })
        .unwrap()
    };
    conn.execute(
        "UPDATE snapshots SET body = x'00' WHERE fingerprint = ?1",
        [fp(bad_body)],
    )
    .unwrap();
    conn.pragma_update(None, "foreign_keys", "OFF").unwrap();
    conn.execute(
        "DELETE FROM snapshots WHERE fingerprint = ?1",
        [fp(no_body)],
    )
    .unwrap();
    conn.execute(
        "UPDATE jobs SET state = '{\"x\":1}', version = version + 1 WHERE id = ?1",
        [bad_state],
    )
    .unwrap();

    let reader = Reader::open(&db).unwrap();
    for job in [bad_body, no_body] {
        assert!(
            matches!(reader.job(job).unwrap(), Some(Read::Unreadable(_))),
            "{job}：放棄前應該讀不出來"
        );
        let got = drop_job(&h, job, "表壞了，不做了", Actor::Web { seen: 1 }).unwrap();
        assert_eq!(got.place, Place::Dropped);
        // 做完、取消的不讀回表，放掉之後讀得出來，不再卡在「讀不出來」。
        let row = readable(reader.job(job).unwrap().unwrap()).row;
        assert_eq!(
            (row.job.status, row.dropped_reason.as_deref()),
            (Status::Cancelled, Some("表壞了，不做了"))
        );
        assert!(effects_of(&conn, job).contains(&Effect::Stop { step: 0, run: 1 }));
    }

    let before = dump(&db);
    let err = drop_job(&h, bad_state, "不做了", Actor::Web { seen: 2 }).unwrap_err();
    assert!(matches!(err, StoreError::BadState { .. }), "{err:?}");
    assert_eq!(dump(&db), before, "狀態壞了的放棄卻寫了東西");
}

/// 一列不該出現的組合：拿哪一件當底、三欄各寫成什麼（SQL 寫法，`NULL` 也算；不改的寫欄位名）。
struct Bad {
    name: &'static str,
    from: JobId,
    reason: &'static str,
    merged: &'static str,
    stream: &'static str,
}

/// 工作 1 還沒決定、工作 2 放棄了（原因「不做了」）。
fn bad_rows() -> Vec<Bad> {
    let keep = |name, from, reason, merged, stream| Bad {
        name,
        from,
        reason,
        merged,
        stream,
    };
    vec![
        keep("有原因卻沒放棄", 1, "'x'", "merged_into", "stream"),
        // 這列由第 1 條擋：第 2 條（有被併進哪件卻沒放棄）被第 1、3 條包含，是備援。
        keep("有被併進哪件、有原因卻沒放棄", 1, "'x'", "2", "stream"),
        keep("有被併進哪件卻沒原因", 2, "NULL", "1", "stream"),
        keep("原因是空字串", 2, "''", "merged_into", "stream"),
        keep("原因只有 tab", 2, "char(9)", "merged_into", "stream"),
        keep(
            "原因只有全形空白",
            2,
            "char(12288)",
            "merged_into",
            "stream",
        ),
        keep("主線是空字串", 1, "dropped_reason", "merged_into", "''"),
        keep(
            "主線只有 tab",
            1,
            "dropped_reason",
            "merged_into",
            "char(9)",
        ),
        keep(
            "主線只有全形空白",
            1,
            "dropped_reason",
            "merged_into",
            "char(12288)",
        ),
        keep("併進自己", 2, "dropped_reason", "{self}", "stream"),
    ]
}

fn is_constraint(e: &rusqlite::Error) -> bool {
    let code = e.sqlite_error().map(|e| e.extended_code);
    matches!(
        code,
        Some(rusqlite::ffi::SQLITE_CONSTRAINT_TRIGGER | rusqlite::ffi::SQLITE_CONSTRAINT_CHECK)
    )
}

/// 開兩件：1 還沒決定、2 放棄了。回資料檔位置（寫入的執行緒已經關掉，測試自己直接寫）。
fn two_jobs(name: &str) -> PathBuf {
    let (db, writer) = setup(name);
    {
        let h = writer.handle();
        h.open_job(walk_job("還沒決定", true)).unwrap();
        let two = h.open_job(walk_job("放棄了", true)).unwrap();
        drop_job(&h, two, "不做了", P).unwrap();
    }
    drop(writer);
    db
}

#[test]
fn t6_the_file_refuses_bad_combinations() {
    let db = two_jobs("drop-bad-rows");
    let conn = Connection::open(&db).unwrap();
    let columns =
        "project, title, fingerprint, state, created_at, updated_at, place, place_since, started";
    for bad in bad_rows() {
        let self_id = |s: &str, id: i64| s.replace("{self}", &id.to_string());
        let update = format!(
            "UPDATE jobs SET dropped_reason = {}, merged_into = {}, stream = {}, version = version + 1 \
             WHERE id = {}",
            bad.reason,
            self_id(bad.merged, bad.from),
            bad.stream,
            bad.from
        );
        let insert = format!(
            "INSERT INTO jobs (id, version, {columns}, dropped_reason, merged_into, stream) \
             SELECT 100, 1, {columns}, {}, {}, {} FROM jobs WHERE id = {}",
            bad.reason,
            self_id(bad.merged, 100),
            bad.stream,
            bad.from
        );
        for sql in [update, insert] {
            let err = conn.execute(&sql, []).unwrap_err();
            assert!(is_constraint(&err), "{}：{sql} → {err}", bad.name);
        }
        println!("{} → 被擋", bad.name);
    }
    // 對照組：前後有空白但有字的照收。
    for sql in [
        "UPDATE jobs SET dropped_reason = ' 找書 ', version = version + 1 WHERE id = 2",
        "UPDATE jobs SET stream = ' 找書 ', version = version + 1 WHERE id = 1",
    ] {
        assert_eq!(conn.execute(sql, []).unwrap(), 1, "{sql}");
    }
}

/// 程式的 `BLANK`（`Words::new`）與資料檔 CHECK 對「空白」的認定逐字一樣：哪邊多一個字都紅。
#[test]
fn t6_program_and_file_agree_on_blank() {
    let db = two_jobs("drop-blank");
    let conn = Connection::open(&db).unwrap();
    let mut candidates: Vec<char> = (0..=0x3000)
        .filter_map(char::from_u32)
        .filter(|c| c.is_whitespace())
        .collect();
    candidates.extend(['\u{200b}', '\u{a0}', 'a']);
    let mut blanks = Vec::new();
    for c in candidates {
        let s = c.to_string();
        let program = Words::new(&s).is_none();
        let file = conn
            .execute(
                "UPDATE jobs SET dropped_reason = ?1, version = version + 1 WHERE id = 2",
                [&s],
            )
            .is_err();
        assert_eq!(
            program, file,
            "U+{:04X}：程式當空白 {program}、資料檔拒絕 {file}",
            c as u32
        );
        if program {
            blanks.push(c);
        }
    }
    let mut want = BLANK.to_vec();
    want.sort_unstable();
    assert_eq!(blanks, want, "候選字沒涵蓋 BLANK 的每一個字");
}

#[test]
fn t7_place_rules_from_the_format() {
    let (db, writer) = setup("drop-format");
    let h = writer.handle();
    let conn = Connection::open(&db).unwrap();
    // (b) 去處寫做完只有週回顧：人能移的去處每一種都不是做完；走到做完的還在本週。
    let all = |s: Shelf| match s {
        Shelf::Undecided | Shelf::Later | Shelf::ThisWeek | Shelf::Paused => s,
    };
    let job = h.open_job(walk_job("移來移去", true)).unwrap();
    for shelf in [
        Shelf::Later,
        Shelf::ThisWeek,
        Shelf::Paused,
        Shelf::Undecided,
    ]
    .map(all)
    {
        let got = move_to(&h, job, Move::To(shelf), P).unwrap();
        assert_ne!(got.place, Place::Done, "{shelf:?}");
        assert_eq!(got.place, shelf.place());
    }
    let finished = done(&h, "做完");
    let row = readable(Reader::open(&db).unwrap().job(finished).unwrap().unwrap()).row;
    assert_eq!((row.job.status, row.place), (Status::Done, Place::ThisWeek));

    // (c) 去處不存兩份：放棄後狀態那份 JSON 裡沒有去處。
    drop_job(&h, job, "不做了", P).unwrap();
    let state: String = conn
        .query_row("SELECT state FROM jobs WHERE id = ?1", [job], |r| r.get(0))
        .unwrap();
    let value: serde_json::Value = serde_json::from_str(&state).unwrap();
    assert!(value.get("place").is_none(), "state 裡多了 place：{state}");
    // (a) 放棄一筆寫完由 t1～t3 守。
}

/// 收尾那一列（狀態, 時間）；沒有回 `None`。
fn tidy_of(conn: &Connection, job: JobId) -> Option<(String, Option<String>)> {
    use rusqlite::OptionalExtension;
    conn.query_row(
        "SELECT state, detail FROM tidies WHERE job_id = ?1",
        [job],
        |r| Ok((r.get(0)?, r.get(1)?)),
    )
    .optional()
    .unwrap()
}

/// 只有一個關卡、沒寫退回哪裡的表：關卡退回＝取消這件工作。
const GATE_ONLY: &str = r#"title = "只有關卡"
name = "gate-only"
format = 1

[[step]]
id = "ok"
kind = "gate"
title = "核准"
"#;

#[test]
fn t8_every_kind_of_drop_queues_the_cleanup_in_the_same_write() {
    let (db, writer) = setup("drop-tidy-queue");
    let h = writer.handle();
    // 1. 網頁放棄。
    let dropped = h.open_job(started_walk_job("網頁放棄", true)).unwrap();
    drop_job(&h, dropped, "不做了", Actor::Web { seen: 1 }).unwrap();
    // 2. 併進別件。
    let target = h.open_job(walk_job("被併進的", true)).unwrap();
    let merged = h.open_job(started_walk_job("併進的", true)).unwrap();
    merge(&h, merged, target, Actor::Web { seen: 1 }).unwrap();
    // 3. 關卡退回變取消。
    let mut gated = walk_job("關卡退回", true);
    gated.snapshot = snapshot_of(GATE_ONLY, "做一件事");
    gated.given.clear();
    gated.opening = foreman::store::Opening::StartNow;
    let gated = h.open_job(gated).unwrap();
    let r = Reader::open(&db).unwrap();
    let v = readable(r.job(gated).unwrap().unwrap()).row;
    let Status::WaitingYou { run, .. } = v.job.status else {
        panic!("該停在關卡：{:?}", v.job.status);
    };
    send(
        &h,
        gated,
        Event::Reject {
            run,
            note: "不要了".into(),
        },
        Actor::Web { seen: v.version },
    )
    .unwrap();
    // 4. 上層放棄時子工作跟著取消（巡查以程式的身分放棄，`engine/mod.rs` 的 `drop_children`）。
    let kid = h.open_job(started_walk_job("子工作", true)).unwrap();
    drop_job(&h, kid, "跟著父工作 9 放棄", P).unwrap();

    let conn = Connection::open(&db).unwrap();
    for (name, job) in [
        ("放棄", dropped),
        ("併進", merged),
        ("關卡退回", gated),
        ("子工作", kid),
    ] {
        assert_eq!(
            tidy_of(&conn, job),
            Some(("todo".to_string(), None)),
            "{name}：放棄那一筆要同一筆排進收尾"
        );
    }
    assert_eq!(tidy_of(&conn, target), None, "被併進的那件沒放棄");

    // 已經收完的放棄工作：改標題、改主線（去處不變）不再排一次。
    conn.execute(
        "UPDATE tidies SET state = 'done', detail = '收完了' WHERE job_id = ?1",
        [dropped],
    )
    .unwrap();
    let seen = version_of(&conn, dropped);
    h.edit_job(foreman::store::EditAct {
        job: dropped,
        edit: foreman::store::Edit::Title(Words::new("新標題").unwrap()),
        actor: Actor::Cli { seen },
    })
    .unwrap();
    let seen = version_of(&conn, dropped);
    h.edit_job(foreman::store::EditAct {
        job: dropped,
        edit: foreman::store::Edit::Stream(Some(Words::new("主線").unwrap())),
        actor: Actor::Cli { seen },
    })
    .unwrap();
    assert_eq!(
        tidy_of(&conn, dropped),
        Some(("done".to_string(), Some("收完了".to_string()))),
        "去處不變的寫入不排進收尾"
    );
}

#[test]
fn t9_a_refused_drop_queues_nothing() {
    let (db, writer) = setup("drop-tidy-stale");
    let h = writer.handle();
    let job = h.open_job(started_walk_job("舊畫面", true)).unwrap();
    let before = dump(&db);
    // 版本號對不上：歷史與收尾都不寫。
    let err = drop_job(&h, job, "不做了", Actor::Web { seen: 99 }).unwrap_err();
    assert!(matches!(err, StoreError::Stale { .. }), "{err:?}");
    assert_eq!(dump(&db), before);
    let conn = Connection::open(&db).unwrap();
    assert_eq!(tidy_of(&conn, job), None);
}
