//! 記下的事（`store/notes.rs`）：記一句收哪些、劃掉與三天內拿回來的規則、記成開成哪件工作只收還在清單上的、兩份清單列哪些。
//!
//! 邊界：真的在暫存資料夾開資料檔、起寫入的執行緒，時鐘由測試撥。網頁怎麼送、回什麼在 `web_press_http.rs`。
#![allow(clippy::unwrap_used, clippy::expect_used)]

mod store_common;

use foreman::store::notes::{
    DROPPED_ON_WEB, NOTE_MAX, NoteDone, NoteRefusal, NoteRow, NoteWrite, OPENED_WHY, RESTORE_DAYS,
};
use foreman::store::read::Reader;
use foreman::store::writer::Writer;
use foreman::store::{By, Project};
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicI64, Ordering};
use store_common::{NOW, new_job, temp_dir};

const DAY: i64 = 86_400_000;

struct World {
    db: PathBuf,
    w: Writer,
    now: Arc<AtomicI64>,
}

impl World {
    /// 登記了 `demo` 一個專案。
    fn new(name: &str) -> World {
        let db = temp_dir(name).join("foreman.db");
        let now = Arc::new(AtomicI64::new(NOW));
        let at = Arc::clone(&now);
        let clock = Box::new(move || at.load(Ordering::SeqCst));
        let w = World {
            w: Writer::open(&db, clock).unwrap(),
            db,
            now,
        };
        let project = Project {
            name: "demo".to_string(),
            path: "/work/demo".to_string(),
            remote: None,
            branch: "main".to_string(),
            checks: None,
            ui_paths: None,
            lessons: None,
            pick: None,
            pr_title: None,
            keep_running: None,
            only_you: None,
            merge_behind: false,
        };
        w.w.handle().set_project(project, By::Cli).unwrap();
        w
    }

    fn later(&self, ms: i64) {
        self.now.fetch_add(ms, Ordering::SeqCst);
    }

    fn add(&self, text: &str, project: Option<&str>) -> NoteDone {
        let w = NoteWrite::Add {
            text: text.to_string(),
            project: project.map(str::to_string),
            by: By::Web,
        };
        self.w.handle().note(w).unwrap()
    }

    fn id(&self, text: &str) -> i64 {
        match self.add(text, Some("demo")) {
            NoteDone::Done(id) => id,
            other => panic!("記「{text}」該收，回了 {other:?}"),
        }
    }

    fn drop(&self, note: i64) -> NoteDone {
        let w = NoteWrite::Drop {
            note,
            why: DROPPED_ON_WEB.to_string(),
            by: By::Web,
        };
        self.w.handle().note(w).unwrap()
    }

    fn open_as(&self, note: i64, job: i64) -> NoteDone {
        let w = NoteWrite::Open {
            note,
            job,
            by: By::Cli,
        };
        self.w.handle().note(w).unwrap()
    }

    fn restore(&self, note: i64) -> NoteDone {
        let w = NoteWrite::Restore { note, by: By::Web };
        self.w.handle().note(w).unwrap()
    }

    fn open(&self) -> Vec<NoteRow> {
        Reader::open(&self.db).unwrap().notes().unwrap()
    }

    fn dropped(&self) -> Vec<i64> {
        let r = Reader::open(&self.db).unwrap();
        let now = self.now.load(Ordering::SeqCst);
        r.notes_dropped(now).unwrap().iter().map(|n| n.id).collect()
    }

    fn open_ids(&self) -> Vec<i64> {
        self.open().iter().map(|n| n.id).collect()
    }
}

#[test]
fn add_trims_and_refuses_empty_too_long_and_unknown_projects() {
    let w = World::new("notes-add");
    assert_eq!(w.add("", None), NoteDone::Refused(NoteRefusal::Empty));
    assert_eq!(
        w.add(" \n\t ", Some("demo")),
        NoteDone::Refused(NoteRefusal::Empty)
    );
    // 照字元算，不照位元組：中文一個字三個位元組，1,000 個字照樣收。
    assert!(matches!(
        w.add(&"字".repeat(NOTE_MAX), Some("demo")),
        NoteDone::Done(_)
    ));
    assert_eq!(
        w.add(&"字".repeat(NOTE_MAX + 1), Some("demo")),
        NoteDone::Refused(NoteRefusal::TooLong)
    );
    assert_eq!(
        w.add("一句", Some("nope")),
        NoteDone::Refused(NoteRefusal::NoProject)
    );
    assert!(matches!(
        w.add("  不分專案的一句 ", None),
        NoteDone::Done(_)
    ));
    let rows = w.open();
    assert_eq!(rows.len(), 2, "不收的都不該寫進去：{rows:?}");
    assert_eq!(
        (
            rows[0].text.as_str(),
            rows[0].project.as_deref(),
            rows[0].source.as_str()
        ),
        ("不分專案的一句", None, "mine")
    );
    assert_eq!(rows[1].project.as_deref(), Some("demo"));
}

#[test]
fn drop_only_takes_open_notes_and_records_who_and_why() {
    let w = World::new("notes-drop");
    let a = w.id("條碼門檻要重調");
    assert_eq!(w.drop(a), NoteDone::Done(a));
    assert_eq!(w.drop(a), NoteDone::Refused(NoteRefusal::NotOpen));
    assert_eq!(w.drop(a + 100), NoteDone::Refused(NoteRefusal::NoSuchNote));
    assert!(w.open().is_empty(), "劃掉的不該列在清單上");
    let conn = rusqlite::Connection::open(&w.db).unwrap();
    let (actor, by, why): (String, String, String) = conn
        .query_row(
            "SELECT actor, closed_by, closed_why FROM notes WHERE id = ?1",
            [a],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
        )
        .unwrap();
    assert_eq!(
        (actor.as_str(), by.as_str(), why.as_str()),
        ("web", "web", DROPPED_ON_WEB)
    );
}

#[test]
fn restore_works_within_three_days_and_puts_the_note_back_in_place() {
    let w = World::new("notes-restore");
    let old = w.id("先記的");
    w.later(1_000);
    let mid = w.id("中間記的");
    w.later(1_000);
    let new = w.id("後記的");
    assert_eq!(w.restore(mid), NoteDone::Refused(NoteRefusal::NotDropped));
    assert_eq!(
        w.restore(new + 100),
        NoteDone::Refused(NoteRefusal::NoSuchNote)
    );
    w.drop(mid);
    w.later(RESTORE_DAYS * DAY);
    assert_eq!(w.dropped(), vec![mid], "剛好三天還列在最近劃掉的");
    assert_eq!(w.restore(mid), NoteDone::Done(mid), "剛好三天還拿得回來");
    // 照記下的時間回原位，不是拿回來的時間。
    assert_eq!(w.open_ids(), vec![new, mid, old]);
    assert!(w.dropped().is_empty());
}

#[test]
fn restore_refuses_after_three_days_and_the_dropped_list_stops_there() {
    let w = World::new("notes-too-old");
    let a = w.id("很久以前劃掉的");
    let b = w.id("昨天劃掉的");
    w.drop(a);
    w.later(2 * DAY);
    w.drop(b);
    assert_eq!(w.dropped(), vec![b, a], "最近劃掉的在前");
    w.later(DAY + 1);
    assert_eq!(w.dropped(), vec![b], "超過三天的不列");
    assert_eq!(w.restore(a), NoteDone::Refused(NoteRefusal::TooOld));
    assert_eq!(w.restore(b), NoteDone::Done(b));
}

/// 只有還在清單上的能記成開成工作：劃掉的、開過的、沒有的都不收；工作不在也不收。都什麼都沒寫。
#[test]
fn open_only_takes_notes_still_on_the_list_and_a_job_that_exists() {
    let w = World::new("notes-open");
    let job = w.w.handle().open_job(new_job("藏書地圖")).unwrap();
    let a = w.id("藏書地圖在平板橫放時，圖例會蓋到櫃位");
    let b = w.id("店員版字級太小");
    let gone = w.id("條碼門檻要重調");
    assert_eq!(w.drop(gone), NoteDone::Done(gone));
    assert_eq!(
        w.open_as(a, job + 100),
        NoteDone::Refused(NoteRefusal::NoSuchJob)
    );
    assert_eq!(w.open_ids(), vec![b, a], "工作不在，那條不該動");
    assert_eq!(
        w.open_as(gone, job),
        NoteDone::Refused(NoteRefusal::NotOpen)
    );
    assert_eq!(
        w.open_as(a + 100, job),
        NoteDone::Refused(NoteRefusal::NoSuchNote)
    );
    assert_eq!(w.open_as(a, job), NoteDone::Done(a));
    // 開成別件的不收：同一條在兩個分頁各開一件，第二件不算。同一件重送（斷線重按）照做了、不重寫。
    let other = w.w.handle().open_job(new_job("另一件")).unwrap();
    assert_eq!(w.open_as(a, other), NoteDone::Refused(NoteRefusal::NotOpen));
    w.later(1_000);
    assert_eq!(w.open_as(a, job), NoteDone::Done(a));
    assert_eq!(w.open_ids(), vec![b], "開成的不該列在清單上");
    assert!(
        !w.dropped().contains(&a),
        "開成的不是劃掉，不該列在最近劃掉的"
    );
    // 開成的拿不回來：拿回來只收劃掉的。
    assert_eq!(w.restore(a), NoteDone::Refused(NoteRefusal::NotDropped));
    let conn = rusqlite::Connection::open(&w.db).unwrap();
    let row: (String, String, String, i64, i64) = conn
        .query_row(
            "SELECT state, closed_by, closed_why, job_id, closed_at FROM notes WHERE id = ?1",
            [a],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?)),
        )
        .unwrap();
    assert_eq!(
        (row.0.as_str(), row.1.as_str(), row.2.as_str(), row.3, row.4),
        ("opened", "cli", OPENED_WHY, job, NOW),
        "重送不該改寫開成的時間"
    );
}
