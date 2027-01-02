//! 有哪些主線、哪個專案屬於哪條：登記、撞名不收、登記時補上舊工作，與一件新工作照名單該掛哪條。
//!
//! 邊界：真的在暫存資料夾開資料檔，用 `Handle` 登記與開工作；主線與專案的名字都是編的。
//! 保護不到：每一條開工作的路有沒有接上（`mainline_ways.rs`）、指令印的字（`cli_job.rs`、`cli_project.rs`）。
#![allow(clippy::unwrap_used, clippy::expect_used)]

mod store_common;

use foreman::store::read::Reader;
use foreman::store::{Actor, Changed, MainlineDone, MainlineSet, NewJob, StoreError, Words};
use foreman_core::decide::Note;
use store_common::{drop_job, dump, new_job, open_writer, temp_dir};

fn w(s: &str) -> Words {
    Words::new(s).unwrap()
}

fn line(name: &str, projects: &[&str], olds: &[(&str, &str)]) -> MainlineSet {
    MainlineSet {
        name: w(name),
        projects: projects.iter().map(|p| w(p)).collect(),
        olds: olds.iter().map(|(c, l)| (w(c), w(l))).collect(),
    }
}

/// 開一件，回它存的主線；不收回原因那句。
fn opened(
    h: &foreman::store::writer::Handle,
    db: &std::path::Path,
    project: &str,
    stream: Option<&str>,
) -> Result<Option<String>, String> {
    let new = NewJob {
        project: project.to_string(),
        stream: stream.map(w),
        ..new_job("試")
    };
    match h.open_job(new) {
        Ok(id) => {
            let conn = rusqlite::Connection::open(db).unwrap();
            let sql = "SELECT stream FROM jobs WHERE id = ?1";
            Ok(conn.query_row(sql, [id], |r| r.get(0)).unwrap())
        }
        Err(e @ StoreError::NoMainline { .. }) => Err(e.to_string()),
        Err(e) => panic!("{e:?}"),
    }
}

#[test]
fn a_new_job_gets_the_line_the_list_says() {
    let dir = temp_dir("mainline-settle");
    let db = dir.join("foreman.db");
    let writer = open_writer(&dir);
    let h = writer.handle();
    // 一條都沒登記過：給什麼收什麼。
    assert_eq!(opened(&h, &db, "書店", None), Ok(None));
    assert_eq!(
        opened(&h, &db, "書店", Some("隨便")),
        Ok(Some("隨便".into()))
    );

    h.set_mainline(line(
        "書店主線",
        &["書店"],
        &[("P1", "舊書店主線"), ("P2", "書店主線")],
    ))
    .unwrap();
    h.set_mainline(line("工具主線", &[], &[])).unwrap();
    let book = || Ok(Some("書店主線".to_string()));
    let no = |why: &str| Err(why.to_string());
    let cases = [
        ("書店", None, book()),
        ("書店", Some("工具主線"), Ok(Some("工具主線".to_string()))),
        ("別的", Some("書店主線"), book()),
        ("別的", Some("舊書店主線"), book()),
        ("別的", Some("P1"), book()),
        ("書店", Some("書點主線"), no("找不到名為「書點主線」的主線")),
        ("別的", None, no("專案「別的」尚未對應主線")),
        ("不分專案", None, no("無法判斷「不分專案」所屬的主線")),
    ];
    for (project, stream, want) in cases {
        let before = dump(&db);
        let got = opened(&h, &db, project, stream);
        assert_eq!(got, want, "{project} {stream:?}");
        if want.is_err() {
            assert_eq!(dump(&db), before, "{project} {stream:?} 不收卻寫了東西");
        }
    }
}

#[test]
fn registering_adds_moves_and_refuses_clashes() {
    let dir = temp_dir("mainline-set");
    let db = dir.join("foreman.db");
    let writer = open_writer(&dir);
    let h = writer.handle();
    h.open_job(new_job("試")).unwrap();
    let elsewhere = NewJob {
        project: "別的".to_string(),
        ..new_job("別的專案")
    };
    h.open_job(elsewhere).unwrap();
    let first = line(
        "甲線",
        &["foreman", "打錯"],
        &[("P1", "舊甲"), ("P2", "甲線")],
    );
    let done = h.set_mainline(first.clone()).unwrap();
    let MainlineDone {
        new,
        moved,
        unheard,
        filled,
        skipped,
    } = done;
    assert_eq!(
        (new, moved, unheard),
        (true, vec![], vec!["打錯".to_string()])
    );
    // 專案屬於這條、主線空白的那件同一筆補上；別的專案那件不動。
    assert_eq!(filled.iter().map(|f| f.job).collect::<Vec<_>>(), [1]);
    assert_eq!(skipped, []);
    // 同一份再登記一次是沒變。
    let before = dump(&db);
    assert!(!h.set_mainline(first).unwrap().new);
    assert_eq!(dump(&db), before);
    let done = h.set_mainline(line("乙線", &["foreman"], &[])).unwrap();
    assert_eq!(done.moved, [("foreman".to_string(), "甲線".to_string())]);

    let clashes = [
        line("舊甲", &[], &[]),
        line("P1", &[], &[]),
        line("乙線", &[], &[("P1", "舊乙")]),
        line("乙線", &[], &[("P9", "舊甲")]),
        line("乙線", &[], &[("P9", "甲線")]),
        line("乙線", &[], &[("甲線", "舊乙")]),
        line("甲線", &[], &[("P9", "甲線")]),
        line("甲線", &[], &[("P1", "改個字")]),
        line("丙線", &[], &[("P9", "P9")]),
        line("丙線", &["不分專案"], &[]),
        // 前面的合、後面的撞：整筆不收，丙線也不留下。
        line("丙線", &["別的"], &[("P8", "舊丙"), ("P1", "舊丁")]),
    ];
    let before = dump(&db);
    for act in clashes {
        let got = h.set_mainline(act.clone());
        assert!(
            matches!(got, Err(StoreError::MainlineRefused(_))),
            "{act:?} {got:?}"
        );
        assert_eq!(dump(&db), before, "{act:?} 不收卻寫了東西");
    }

    let reader = Reader::open(&db).unwrap();
    let (rows, off) = reader.mainlines().unwrap();
    let names: Vec<&str> = rows.iter().map(|r| r.line.name.as_str()).collect();
    assert_eq!(names, ["甲線", "乙線"]);
    assert_eq!(rows[0].projects, ["打錯"]);
    assert_eq!(rows[1].projects, ["foreman"]);
    assert_eq!(
        off.iter()
            .map(|o| (o.job, o.said.clone()))
            .collect::<Vec<_>>(),
        [(2, None)]
    );
    assert_eq!(reader.mainline_of(1).unwrap().unwrap().name, "甲線");
    assert_eq!(reader.mainline_of(2).unwrap(), None);
    let id = h.open_job(new_job("新的")).unwrap();
    assert_eq!(reader.mainline_of(id).unwrap().unwrap().name, "乙線");
    // 登記之前開的、寫著舊名字的，現在算登記它的那條；名單外的不算。
    let conn = rusqlite::Connection::open(&db).unwrap();
    for (said, want) in [("舊甲", Some("甲線")), ("沒聽過", None)] {
        let sql = "UPDATE jobs SET stream = ?1, version = version + 1 WHERE id = ?2";
        conn.execute(sql, (said, id)).unwrap();
        let got = reader.mainline_of(id).unwrap().map(|m| m.name);
        assert_eq!(got.as_deref(), want, "{said}");
    }
}

/// 登記的那一刻補上舊工作：專案屬於這條、主線空白的，與寫著這條舊名字、舊代號的，不管做完沒有。
/// 寫著不認得的字、已經是這條、「不分專案」的不動；存的狀態讀不出來的跳過並列出、其他照補。
/// 每件多一筆記成程式改的歷史、版本號加一；同一道再下一次是 0 件、什麼都沒寫。
#[test]
fn registering_fills_blank_and_old_named_jobs_once() {
    let dir = temp_dir("mainline-fill");
    let db = dir.join("foreman.db");
    let writer = open_writer(&dir);
    let h = writer.handle();
    let open = |project: &str, stream: Option<&str>| {
        let new = NewJob {
            project: project.to_string(),
            stream: stream.map(w),
            ..new_job("舊的")
        };
        h.open_job(new).unwrap()
    };
    let blank = open("書店", None);
    let old_label = open("書店", Some("舊書店主線"));
    let old_code = open("別的", Some("P1"));
    let unknown = open("書店", Some("沒聽過"));
    let no_project = open("不分專案", None);
    let already = open("書店", Some("書店主線"));
    let dropped = open("書店", None);
    drop_job(&h, dropped, "不要了", Actor::Program).unwrap();
    let broken = open("書店", None);
    let conn = rusqlite::Connection::open(&db).unwrap();
    let sql = "UPDATE jobs SET state = '{\"x\":1}', version = version + 1 WHERE id = ?1";
    conn.execute(sql, [broken]).unwrap();
    let state = |job| {
        let sql = "SELECT stream, version FROM jobs WHERE id = ?1";
        let got: (Option<String>, i64) = conn
            .query_row(sql, [job], |r| Ok((r.get(0)?, r.get(1)?)))
            .unwrap();
        got
    };
    let before: Vec<_> = (1..=broken).map(state).collect();

    let act = line(
        "書店主線",
        &["書店"],
        &[("P1", "舊書店主線"), ("P2", "書店主線")],
    );
    let rx = h.subscribe().unwrap();
    let done = h.set_mainline(act.clone()).unwrap();
    // 補上的每一件發一則「資料變了」，開著的畫面才知道版本號變了。
    let told: Vec<Changed> = (rx.try_iter())
        .filter(|c| matches!(c, Changed::Job { .. }))
        .collect();
    let want: Vec<Changed> = (done.filled.iter())
        .map(|f| Changed::Job {
            job: f.job,
            version: f.version,
        })
        .collect();
    assert_eq!(told, want);
    let filled: Vec<_> = done.filled.iter().map(|f| f.job).collect();
    assert_eq!(filled, [blank, old_label, old_code, dropped]);
    assert_eq!(
        done.skipped.iter().map(|s| s.0).collect::<Vec<_>>(),
        [broken]
    );
    let reader = Reader::open(&db).unwrap();
    for (i, job) in (1..=broken).enumerate() {
        let (was, version) = before[i].clone();
        let now = state(job);
        if filled.contains(&job) {
            assert_eq!(now, (Some("書店主線".to_string()), version + 1), "{job}");
            let f = done.filled.iter().find(|f| f.job == job).unwrap();
            assert_eq!(f.version, version + 1, "{job} 回的版本號");
            let last = reader.history(job).unwrap().pop().unwrap();
            let note = Note::StreamChanged {
                from: was,
                to: Some("書店主線".to_string()),
                why: None,
                editor: false,
            };
            assert_eq!((last.note, last.actor.as_str()), (note, "program"), "{job}");
        } else {
            assert_eq!(now, (was, version), "{job} 不該動");
        }
    }
    assert_eq!(state(unknown).0.as_deref(), Some("沒聽過"));
    assert_eq!(state(no_project).0, None);
    assert_eq!(state(already).1, before[already as usize - 1].1);

    // 同一道再下一次：沒有要補的，壞掉的那件照樣列出，什麼都沒寫。
    let snap = dump(&db);
    let again = h.set_mainline(act).unwrap();
    assert_eq!(again.filled, []);
    assert_eq!(
        again.skipped.iter().map(|s| s.0).collect::<Vec<_>>(),
        [broken]
    );
    assert_eq!(dump(&db), snap);
}

/// 補舊的時遇到存的狀態壞掉以外的錯（這裡用觸發器擋下其中一件的寫入）：整筆不收，主線沒登記、其他件也沒補。
#[test]
fn a_failure_while_filling_keeps_nothing() {
    let dir = temp_dir("mainline-fill-fail");
    let db = dir.join("foreman.db");
    let writer = open_writer(&dir);
    let h = writer.handle();
    h.open_job(new_job("先開的")).unwrap();
    let stuck = h.open_job(new_job("寫不進去")).unwrap();
    let conn = rusqlite::Connection::open(&db).unwrap();
    let sql = format!(
        "CREATE TRIGGER stuck BEFORE UPDATE OF stream ON jobs WHEN NEW.id = {stuck} \
         BEGIN SELECT RAISE(ABORT, '寫不進去'); END"
    );
    conn.execute(&sql, []).unwrap();
    let before = dump(&db);
    let got = h.set_mainline(line("甲線", &["foreman"], &[]));
    assert!(matches!(got, Err(StoreError::Db(_))), "{got:?}");
    assert_eq!(dump(&db), before);
}
