//! 主線與改標題、改主線：開工作時記主線；改標題、改主線跟其他寫入走同一個比版本號的寫入，改過留一筆歷史。
//!
//! 邊界：真的在暫存資料夾開資料檔、起寫入的執行緒；人由測試扮演（直接送改動）。
//! 1. 開工作帶主線前後的空白拿掉後存進去、不帶是沒有；資料檔自己擋空白的主線（守 007 的 CHECK 還在）。
//! 2. 改標題、改主線（無→有、有→別的、有→無）：版本號剛好加一、讀回新值、歷史最後一筆記改前改後、
//!    去處與狀態沒動、發一則「資料變了」；只改標題時主線原樣、只改主線時標題原樣。
//! 3. 改成跟現在一樣的不收、什麼都沒寫（拿掉 `plan_edit` 的相同比對會紅）。
//! 4. 人帶舊版本號回畫面過期、什麼都沒寫。
//! 5. 放棄了、走完的改得了；凍結的表壞了的改得了；存的狀態壞了的回狀態讀不回來、帶舊版本號先回畫面過期（跟放棄同一個先後），
//!    什麼都沒寫；不存在的回沒有這件。
//! 6. 放棄過的改標題，原因與被併進哪件原樣留著。
//! 7. 登記過主線之後不能改成空的、沒登記的名字；舊名字存成現在那條；原因與編輯器記進歷史。
//!
//! 保護不到：標題欄本身的空白（資料檔沒有這條檢查，程式靠 `Words` 擋）；網頁怎麼接這兩個寫入。
#![allow(clippy::unwrap_used, clippy::expect_used)]

mod store_common;

use foreman::store::read::Reader;
use foreman::store::writer::{Handle, Writer};
use foreman::store::{
    Actor, Applied, Changed, Edit, EditAct, JobId, MainlineSet, Move, NewJob, Read, StoreError,
    Words,
};
use foreman_core::decide::{Event, Note, Refusal, Status};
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

fn words(s: &str) -> Words {
    Words::new(s).unwrap()
}

fn edit(h: &Handle, job: JobId, edit: Edit, seen: i64) -> Result<Applied, StoreError> {
    h.edit_job(EditAct::new(job, edit, Actor::Web { seen }))
}

fn version_of(conn: &Connection, job: JobId) -> i64 {
    conn.query_row("SELECT version FROM jobs WHERE id = ?1", [job], |r| {
        r.get(0)
    })
    .unwrap()
}

fn with_stream(title: &str, stream: &str) -> NewJob {
    NewJob {
        stream: Some(words(stream)),
        ..walk_job(title, true)
    }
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
fn t1_a_new_job_keeps_its_stream() {
    let (db, writer) = setup("edit-new");
    let h = writer.handle();
    let with = h.open_job(with_stream("有主線", " 找書\u{3000}")).unwrap();
    let without = h.open_job(walk_job("沒主線", true)).unwrap();
    let reader = Reader::open(&db).unwrap();
    let stream = |job| readable(reader.job(job).unwrap().unwrap()).row.stream;
    assert_eq!(stream(with).as_deref(), Some("找書"));
    assert_eq!(stream(without), None);

    // 繞過程式直接寫空白的主線：資料檔自己擋。
    let conn = Connection::open(&db).unwrap();
    for blank in ["", "\t", "\u{3000}"] {
        let err = conn.execute(
            "UPDATE jobs SET stream = ?1, version = version + 1 WHERE id = ?2",
            rusqlite::params![blank, without],
        );
        assert!(err.is_err(), "主線「{blank:?}」應該被資料檔擋下");
    }
}

#[test]
fn t2_retitle_and_restream_bump_version_and_leave_a_note() {
    let (db, writer) = setup("edit-each");
    let h = writer.handle();
    let job = h.open_job(with_stream("搜尋結果加上庫存", "找書")).unwrap();
    let rx = h.subscribe().unwrap();
    let reader = Reader::open(&db).unwrap();
    let row = || readable(reader.job(job).unwrap().unwrap()).row;
    let before = row();

    // 只改標題：主線原樣（守 UPDATE 裡「要不要改主線」沒寫反）。
    let got = edit(&h, job, Edit::Title(words("搜尋結果顯示庫存")), 1).unwrap();
    assert_eq!(got.version, 2);
    let now = row();
    assert_eq!(
        (now.title.as_str(), now.stream.as_deref()),
        ("搜尋結果顯示庫存", Some("找書"))
    );

    // 只改主線：標題原樣。三種改法各一次。
    let cases: [(Option<&str>, Option<&str>, Option<&str>); 3] = [
        (Some("找書"), Some("vfa"), Some("vfa")),
        (Some("vfa"), None, None),
        (None, Some("找書"), Some("找書")),
    ];
    let mut version = 2;
    for (from, to, want) in cases {
        let got = edit(&h, job, Edit::Stream(to.map(words)), version).unwrap();
        assert_eq!(got.version, version + 1, "{from:?} → {to:?}");
        version += 1;
        let now = row();
        assert_eq!(now.stream.as_deref(), want);
        assert_eq!(now.title, "搜尋結果顯示庫存", "改主線卻動了標題");
        let last = reader.history(job).unwrap().pop().unwrap();
        assert_eq!(
            (last.note, last.version),
            (
                Note::StreamChanged {
                    from: from.map(str::to_string),
                    to: to.map(str::to_string),
                    why: None,
                    editor: false,
                },
                version
            )
        );
    }

    // 改標題那一筆也在歷史裡，帶它那一版。
    let history = reader.history(job).unwrap();
    let retitled = history
        .iter()
        .find(|h| matches!(h.note, Note::Retitled { .. }))
        .unwrap();
    assert_eq!(
        (&retitled.note, retitled.version),
        (
            &Note::Retitled {
                from: "搜尋結果加上庫存".into(),
                to: "搜尋結果顯示庫存".into(),
            },
            2
        )
    );
    // 去處、狀態、按過開始都沒動。
    let after = row();
    assert_eq!(
        (after.place, &after.job, after.started),
        (before.place, &before.job, before.started)
    );
    // 每次成功各一則通知。
    let got: Vec<Changed> = rx.try_iter().collect();
    let want: Vec<Changed> = (2..=5)
        .map(|version| Changed::Job { job, version })
        .collect();
    assert_eq!(got, want);
}

#[test]
fn t3_editing_to_the_same_value_is_refused_and_writes_nothing() {
    let (db, writer) = setup("edit-same");
    let h = writer.handle();
    let with = h.open_job(with_stream("一樣", "找書")).unwrap();
    let without = h.open_job(walk_job("沒主線", true)).unwrap();
    let before = dump(&db);
    for (job, e) in [
        (with, Edit::Title(words("一樣"))),
        // 前後空白拿掉後一樣，也算一樣。
        (with, Edit::Stream(Some(words(" 找書 ")))),
        (without, Edit::Stream(None)),
    ] {
        let err = edit(&h, job, e.clone(), 1).unwrap_err();
        assert_eq!(err, StoreError::Refused(Refusal::NotNow), "{e:?}");
    }
    assert_eq!(dump(&db), before, "改成一樣的卻寫了東西");
}

#[test]
fn t4_a_stale_version_is_refused_and_writes_nothing() {
    let (db, writer) = setup("edit-stale");
    let h = writer.handle();
    let job = h.open_job(walk_job("舊的", true)).unwrap();
    edit(&h, job, Edit::Title(words("新的")), 1).unwrap();
    let before = dump(&db);
    for e in [
        Edit::Title(words("再新的")),
        Edit::Stream(Some(words("找書"))),
    ] {
        let err = edit(&h, job, e, 1).unwrap_err();
        assert!(matches!(err, StoreError::Stale { .. }), "{err:?}");
    }
    assert_eq!(dump(&db), before, "帶舊版本號卻寫了東西");
}

#[test]
fn t5_finished_dropped_and_broken_table_jobs_can_be_edited_bad_state_cannot() {
    let (db, writer) = setup("edit-finished");
    let h = writer.handle();
    let conn = Connection::open(&db).unwrap();
    let dropped = h.open_job(walk_job("放棄了", true)).unwrap();
    drop_job(&h, dropped, "不做了", P).unwrap();
    let finished = done(&h, "做完了");
    let bad_body = h
        .open_job(NewJob {
            snapshot: snapshot_of(WALK, "只給壞表用"),
            ..walk_job("表壞了", true)
        })
        .unwrap();
    let bad_state = h.open_job(walk_job("狀態壞了", true)).unwrap();
    let fp: String = conn
        .query_row(
            "SELECT fingerprint FROM jobs WHERE id = ?1",
            [bad_body],
            |r| r.get(0),
        )
        .unwrap();
    conn.execute(
        "UPDATE snapshots SET body = x'00' WHERE fingerprint = ?1",
        [fp],
    )
    .unwrap();
    conn.execute(
        "UPDATE jobs SET state = '{\"x\":1}', version = version + 1 WHERE id = ?1",
        [bad_state],
    )
    .unwrap();

    let reader = Reader::open(&db).unwrap();
    for job in [dropped, finished, bad_body] {
        let seen = version_of(&conn, job);
        let got = edit(&h, job, Edit::Title(words("回顧時改的")), seen).unwrap();
        assert_eq!(got.version, seen + 1, "{job}");
        let title = match reader.job(job).unwrap().unwrap() {
            Read::Ok(r) => r.row.title,
            Read::Unreadable(u) => u.title,
        };
        assert_eq!(title, "回顧時改的", "{job}");
    }
    // 做完的留在本週等週回顧收工；改標題不動它。
    let row = readable(reader.job(finished).unwrap().unwrap()).row;
    assert_eq!((row.job.status, row.place), (Status::Done, Place::ThisWeek));

    let before = dump(&db);
    let err = edit(&h, bad_state, Edit::Stream(Some(words("找書"))), 2).unwrap_err();
    assert!(matches!(err, StoreError::BadState { .. }), "{err:?}");
    // 帶舊版本號：跟放棄一樣先回畫面過期（他重新整理後才看得到壞掉的原因）。
    let err = edit(&h, bad_state, Edit::Title(words("新的")), 1).unwrap_err();
    assert!(matches!(err, StoreError::Stale { .. }), "{err:?}");
    let err = drop_job(&h, bad_state, "不做了", Actor::Web { seen: 1 }).unwrap_err();
    assert!(
        matches!(err, StoreError::Stale { .. }),
        "放棄的先後變了：{err:?}"
    );
    assert_eq!(dump(&db), before, "狀態壞了的卻寫了東西");

    let err = edit(&h, 999, Edit::Title(words("沒有")), 1).unwrap_err();
    assert_eq!(err, StoreError::NoSuchJob(999));
}

#[test]
fn t6_retitling_a_dropped_job_keeps_its_reason_and_merge_target() {
    let (db, writer) = setup("edit-keeps");
    let h = writer.handle();
    let into = h.open_job(walk_job("留下的那件", true)).unwrap();
    let merged = h.open_job(walk_job("被併進的", true)).unwrap();
    move_to(&h, merged, Move::MergeInto { into }, P).unwrap();
    let conn = Connection::open(&db).unwrap();
    let seen = version_of(&conn, merged);
    edit(&h, merged, Edit::Title(words("改了標題")), seen).unwrap();
    edit(&h, merged, Edit::Stream(Some(words("找書"))), seen + 1).unwrap();
    let reader = Reader::open(&db).unwrap();
    let row = readable(reader.job(merged).unwrap().unwrap()).row;
    assert_eq!(
        (row.dropped_reason.as_deref(), row.merged_into, row.place),
        (Some("併進：留下的那件"), Some(into), Place::Dropped)
    );
}

/// 改類型：蓋得掉原本的；一樣的、不認得的、結束了的、統籌工作都不收，什麼都沒寫。
#[test]
fn the_type_can_be_changed_until_it_ends_and_never_on_a_lead() {
    let (db, writer) = setup("edit-type");
    let h = writer.handle();
    let job = h.open_job(walk_job("改類型", true)).unwrap();
    let reader = Reader::open(&db).unwrap();
    let to = |t: &str| Edit::Type(t.to_string());
    for (seen, from, now) in [(1, None, "topic"), (2, Some("topic"), "fix")] {
        edit(&h, job, to(now), seen).unwrap();
        let row = readable(reader.job(job).unwrap().unwrap()).row;
        assert_eq!(row.work_type.as_deref(), Some(now));
        let last = reader.history(job).unwrap().pop().unwrap().note;
        let from = from.map(str::to_string);
        let to = now.to_string();
        assert_eq!(last, Note::TypeChanged { from, to });
    }
    let lead = "format = 12\nname = \"lead\"\ntitle = \"統籌\"\n\n[[step]]\nid = \"run\"\n\
                kind = \"children\"\nopen = true\n";
    let lead = h
        .open_job(NewJob {
            snapshot: snapshot_of(lead, "統籌"),
            given: Default::default(),
            ..walk_job("統籌", true)
        })
        .unwrap();
    let ended = done(&h, "做完了");
    let conn = Connection::open(&db).unwrap();
    let before = dump(&db);
    for (job, t, want) in [
        (job, "fix", StoreError::Refused(Refusal::NotNow)),
        (lead, "fix", StoreError::Refused(Refusal::NotNow)),
        (ended, "fix", StoreError::Refused(Refusal::Finished)),
        (
            job,
            "bug",
            StoreError::BadGiven("工作類型「bug」不認得".to_string()),
        ),
    ] {
        let seen = version_of(&conn, job);
        assert_eq!(edit(&h, job, to(t), seen).unwrap_err(), want);
    }
    assert_eq!(dump(&db), before);
}

/// 登記過主線之後改主線：改成空的、沒登記過的名字不收，主線與版本號不變（專案有沒有對到主線都一樣）；
/// 舊名字存成現在那條；原因與是不是編輯器下的記進歷史。一條都沒登記時改成空的照收。
/// 拿掉 `plan_edit` 叫的 `mainline::edited`，前兩樣會被收下。
#[test]
fn after_registering_a_mainline_it_cannot_become_blank_or_unknown() {
    let (db, writer) = setup("edit-stream-registered");
    let h = writer.handle();
    // 一條都沒登記：改成空的照收。
    let free = h.open_job(with_stream("沒登記時", "隨便")).unwrap();
    edit(&h, free, Edit::Stream(None), 1).unwrap();

    let line = |name: &str, projects: &[&str], olds: &[(&str, &str)]| MainlineSet {
        name: words(name),
        projects: projects.iter().map(|p| words(p)).collect(),
        olds: olds.iter().map(|(c, l)| (words(c), words(l))).collect(),
    };
    h.set_mainline(line("工具線", &["foreman"], &[("P7", "舊工具線")]))
        .unwrap();
    h.set_mainline(line("書店線", &[], &[])).unwrap();
    let mapped = h.open_job(walk_job("專案有對到", true)).unwrap();
    let unmapped = h
        .open_job(NewJob {
            project: "別的".to_string(),
            ..with_stream("專案沒對到", "書店線")
        })
        .unwrap();
    let conn = Connection::open(&db).unwrap();
    for job in [mapped, unmapped] {
        for to in [None, Some(words("沒登記的"))] {
            let before = dump(&db);
            let seen = version_of(&conn, job);
            let got = edit(&h, job, Edit::Stream(to.clone()), seen);
            assert!(
                matches!(got, Err(StoreError::NoMainline { .. })),
                "{job} {to:?} {got:?}"
            );
            assert_eq!(dump(&db), before, "{job} {to:?} 不收卻寫了東西");
        }
    }

    // 舊名字存成現在那條；原因與編輯器記進歷史。
    let seen = version_of(&conn, unmapped);
    let act = EditAct {
        why: Some(words("選錯了")),
        editor: true,
        ..EditAct::new(
            unmapped,
            Edit::Stream(Some(words("P7"))),
            Actor::Cli { seen },
        )
    };
    h.edit_job(act).unwrap();
    let reader = Reader::open(&db).unwrap();
    let row = readable(reader.job(unmapped).unwrap().unwrap()).row;
    assert_eq!(
        (row.stream.as_deref(), row.version),
        (Some("工具線"), seen + 1)
    );
    let last = reader.history(unmapped).unwrap().pop().unwrap();
    let want = Note::StreamChanged {
        from: Some("書店線".to_string()),
        to: Some("工具線".to_string()),
        why: Some("選錯了".to_string()),
        editor: true,
    };
    assert_eq!((last.note, last.actor.as_str()), (want, "cli"));
    // 改成現在那條的舊名字等於沒改，照樣不收。
    let got = edit(
        &h,
        unmapped,
        Edit::Stream(Some(words("舊工具線"))),
        seen + 1,
    );
    assert!(
        matches!(got, Err(StoreError::Refused(Refusal::NotNow))),
        "{got:?}"
    );
}
