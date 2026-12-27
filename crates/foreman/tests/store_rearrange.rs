//! 從統籌工作底下拿出來（`store/rearrange.rs`）：拿出來之後什麼都沒變、只是不在誰底下；拿不出來的各說原因、什麼都不寫；
//! 兩邊各記一筆、少一筆就整個不算。
//!
//! 邊界：真的在暫存資料夾開資料檔、起寫入的執行緒；連帶放棄那段跑真的巡查。
//! 先前同意的合併還算不算在 `store_agreed.rs`；指令印的字、誰能下、控制程式開著時一樣在 `cli_job_lead.rs`。
#![allow(clippy::unwrap_used, clippy::expect_used)]

mod engine_common;
mod store_common;

use engine_common::{
    AI1, Crash, DyingOutside, DyingStore, at, log_path, started, status, tables_dir,
};
use foreman::engine::outside::AppendLog;
use foreman::engine::{Engine, NoHand};
use foreman::store::read::Reader;
use foreman::store::writer::Writer;
use foreman::store::{
    Actor, By, Changed, JobId, OpenChildren, Opened, Rearrange, RearrangeAct, StoreError, Words,
};
use foreman_core::decide::{Event, Note, Status};
use rusqlite::Connection;
use std::path::PathBuf;
use store_common::{
    drop_job, dump, new_child, readable, send, temp_dir, ticking_clock, to_children,
};

const LEAD: &str = r#"title = "統籌"
name = "lead-demo"
format = 12

[[step]]
id = "run"
kind = "children"
open = true
"#;

struct World {
    db: PathBuf,
    writer: Writer,
}

impl World {
    fn new(name: &str) -> World {
        let db = temp_dir(name).join("foreman.db");
        std::fs::create_dir_all(tables_dir(&db)).unwrap();
        let writer = Writer::open(&db, ticking_clock()).unwrap();
        World { db, writer }
    }

    /// 開一件統籌工作，底下一件正在跑的。
    fn pair(&self) -> (JobId, JobId) {
        let h = self.writer.handle();
        let lead = h.open_job(started(LEAD, "統籌")).unwrap();
        (lead, self.under(lead, "底下的"))
    }

    fn under(&self, lead: JobId, title: &str) -> JobId {
        let h = self.writer.handle();
        h.open_job_under(started(AI1, title), Some(lead)).unwrap()
    }

    fn tick(&self, rounds: std::ops::Range<i64>) {
        let crash = Crash::armed(None);
        let store = DyingStore {
            inner: self.writer.handle(),
            crash: crash.clone(),
        };
        let outside = DyingOutside {
            inner: AppendLog::new(log_path(&self.db)),
            crash,
        };
        let reader = Reader::open(&self.db).unwrap();
        let mut e = Engine::new(store, reader, NoHand, outside, tables_dir(&self.db));
        for round in rounds {
            let r = e.tick(at(round)).unwrap();
            assert!(r.errors.is_empty(), "{:?}", r.errors);
        }
    }

    fn version(&self, job: JobId) -> i64 {
        let read = Reader::open(&self.db).unwrap().job(job).unwrap().unwrap();
        readable(read).row.version
    }

    fn detach_seen(&self, job: JobId, seen: i64) -> Result<i64, StoreError> {
        let act = RearrangeAct {
            job,
            how: Rearrange::Detach,
            why: Words::new("無關").unwrap(),
            seen,
            by: By::Cli,
        };
        self.writer.handle().rearrange(act).map(|a| a.version)
    }

    fn detach(&self, job: JobId) -> Result<i64, StoreError> {
        self.detach_seen(job, self.version(job))
    }

    /// 拿不出來、什麼都沒寫；原因裡有 `want`。
    fn refused(&self, job: JobId, want: &str) {
        let before = dump(&self.db);
        match self.detach(job) {
            Err(StoreError::RearrangeRefused { job: j, why, .. }) => {
                assert_eq!(j, job);
                assert!(why.contains(want), "原因要有「{want}」：{why}");
            }
            other => panic!("應該不收（{want}）：{other:?}"),
        }
        assert_eq!(dump(&self.db), before, "被拒卻寫了東西");
    }

    fn approve(&self, lead: JobId) -> Result<(), StoreError> {
        let run = status(&self.db, lead).run().unwrap();
        let h = self.writer.handle();
        send(&h, lead, Event::Approve { run }, Actor::Program).map(|_| ())
    }

    /// 那件自己的樣子：狀態、去處、按過開始沒、執行、授權，不含版本號與掛在誰底下。
    fn itself(&self, job: JobId) -> String {
        let sql = "SELECT json_array(state, place, place_since, started, waiting_since, \
             (SELECT json_group_array(json_array(run, step, started_at, ended_at)) FROM runs WHERE job_id = j.id), \
             (SELECT json_group_array(json_array(what, given, head, actor, at)) FROM grants WHERE job_id = j.id)) \
             FROM jobs j WHERE id = ?1";
        let conn = Connection::open(&self.db).unwrap();
        conn.query_row(sql, [job], |r| r.get(0)).unwrap()
    }

    fn last_note(&self, job: JobId) -> Note {
        let history = Reader::open(&self.db).unwrap().history(job).unwrap();
        history.into_iter().last().unwrap().note
    }
}

/// 拿掉 `write` 裡清四欄那段會紅。
#[test]
fn taking_one_out_changes_nothing_else_about_it() {
    let w = World::new("re-out");
    let (lead, job) = w.pair();
    let conn = Connection::open(&w.db).unwrap();
    let grant =
        "INSERT INTO grants (job_id, what, given, actor, at) VALUES (?1, 'through', 1, 'web', 1)";
    conn.execute(grant, [job]).unwrap();
    let (before, seen, above) = (w.itself(job), w.version(job), w.version(lead));
    let changes = w.writer.handle().subscribe().unwrap();
    assert_eq!(w.detach(job).unwrap(), seen + 1);
    let told: Vec<Changed> = changes.try_iter().collect();
    let changed = |job, version| Changed::Job { job, version };
    assert_eq!(told, [changed(job, seen + 1), changed(lead, above + 1)]);
    assert_eq!(w.itself(job), before);
    let parents: i64 = conn
        .query_row(
            "SELECT count(*) FROM jobs WHERE id = ?1 AND parent_job IS NULL AND parent_step IS NULL \
             AND parent_run IS NULL AND parent_index IS NULL",
            [job],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(parents, 1, "四欄都要空");
    let why = "無關".to_string();
    let own = Note::Detached {
        from: lead,
        title: "統籌".to_string(),
        why: why.clone(),
    };
    assert_eq!(w.last_note(job), own);
    let theirs = Note::ChildDetached {
        job,
        title: "底下的".to_string(),
        why,
    };
    assert_eq!(w.last_note(lead), theirs);
    w.refused(job, "不在哪件工作底下");
}

/// 拿出來的不跟著放棄，留在底下的照舊跟著。兩種先後都試；拿掉清四欄那段會紅。
#[test]
fn dropping_the_lead_leaves_it_alone() {
    let w = World::new("re-drop");
    let (lead, out) = w.pair();
    let stays = w.under(lead, "留著的");
    w.detach(out).unwrap();
    let h = w.writer.handle();
    drop_job(&h, lead, "不做了", Actor::Program).unwrap();
    // 先放棄的話就拿不出來了：巡查還沒跑到也一樣。
    w.refused(stays, "已經放棄了");
    w.tick(0..4);
    assert!(matches!(status(&w.db, out), Status::Running { .. }));
    assert_eq!(status(&w.db, stays), Status::Cancelled);
}

/// 底下只剩它時，拿出來就核准得了。拿掉清四欄那段會紅。
#[test]
fn an_emptied_lead_can_be_approved() {
    let w = World::new("re-empty");
    let (lead, job) = w.pair();
    assert!(w.approve(lead).is_err(), "底下還有在跑的");
    w.detach(job).unwrap();
    w.tick(0..3);
    assert!(
        matches!(status(&w.db, lead), Status::WaitingChildren { .. }),
        "不會自己結束"
    );
    w.approve(lead).unwrap();
    assert_eq!(status(&w.db, lead), Status::Done);
}

/// 一列拿掉一道檢查會紅。
#[test]
fn what_cannot_be_taken_out_says_why() {
    let w = World::new("re-no");
    let h = w.writer.handle();
    let (lead, ended) = w.pair();
    w.refused(lead, "不在哪件工作底下");
    drop_job(&h, ended, "不要了", Actor::Program).unwrap();
    w.refused(ended, "已經結束了");
    let (parent, run, effect) = to_children(&h, &w.db, "照清單開的");
    let children = vec![new_child("一")];
    let opened = h
        .open_children(OpenChildren {
            effect,
            parent,
            run,
            children,
        })
        .unwrap();
    let Opened::Opened(kids) = opened else {
        panic!("{opened:?}");
    };
    w.refused(kids[0], "照清單一次開好的");
    // 上面那件停在同一格、卻是另一次執行（正常走不到，直接改）。
    let odd = w.under(lead, "上一批的");
    Connection::open(&w.db)
        .unwrap()
        .execute(
            "UPDATE jobs SET parent_run = parent_run + 1, version = version + 1 WHERE id = ?1",
            [odd],
        )
        .unwrap();
    w.refused(odd, "已經走過管著它的那一格");
}

/// 不比版本號會紅。
#[test]
fn a_stale_version_is_refused() {
    let w = World::new("re-stale");
    let (_, job) = w.pair();
    let before = dump(&w.db);
    let seen = w.version(job) + 1;
    let got = w.detach_seen(job, seen);
    assert!(matches!(got, Err(StoreError::Stale { .. })), "{got:?}");
    assert_eq!(dump(&w.db), before);
}

/// 兩邊不在同一筆交易會紅。
#[test]
fn both_are_written_or_neither() {
    let w = World::new("re-atomic");
    let (lead, job) = w.pair();
    let sql = format!(
        "CREATE TRIGGER no_note BEFORE INSERT ON history WHEN NEW.job_id = {lead} \
         BEGIN SELECT RAISE(ABORT, '寫不進去'); END"
    );
    Connection::open(&w.db).unwrap().execute(&sql, []).unwrap();
    let before = dump(&w.db);
    let got = w.detach(job);
    assert!(matches!(got, Err(StoreError::Db(_))), "{got:?}");
    assert_eq!(dump(&w.db), before, "統籌工作記不進去，這件也不能動");
}
