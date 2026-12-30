//! 有哪些主線、哪個專案屬於哪條：登記、撞名不收，與一件新工作照名單該掛哪條。
//!
//! 邊界：真的在暫存資料夾開資料檔，用 `Handle` 登記與開工作；主線與專案的名字都是編的。
//! 保護不到：每一條開工作的路有沒有接上（`mainline_ways.rs`）、指令印的字（`cli_job.rs`、`cli_project.rs`）。
#![allow(clippy::unwrap_used, clippy::expect_used)]

mod store_common;

use foreman::store::read::Reader;
use foreman::store::{MainlineDone, MainlineSet, NewJob, StoreError, Words};
use store_common::{dump, new_job, open_writer, temp_dir};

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
        ("書店", Some("書點主線"), no("沒有叫「書點主線」的主線")),
        ("別的", None, no("專案「別的」還沒對到主線")),
        ("不分專案", None, no("「不分專案」看不出屬於哪條主線")),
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
    let first = line(
        "甲線",
        &["foreman", "打錯"],
        &[("P1", "舊甲"), ("P2", "甲線")],
    );
    let done = h.set_mainline(first.clone()).unwrap();
    let want = MainlineDone {
        new: true,
        moved: vec![],
        unheard: vec!["打錯".to_string()],
    };
    assert_eq!(done, want);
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
        [(1, None)]
    );
    assert_eq!(reader.mainline_of(1).unwrap(), None);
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
