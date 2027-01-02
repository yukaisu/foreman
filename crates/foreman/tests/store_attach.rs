//! 已經開著的工作收到統籌工作底下（`store/attach.rs`）：收進去之後什麼都沒變、只是在它底下；收不進去的各說原因、什麼都不寫；
//! 兩邊各記一筆、少一筆就整個不算；之後跟一開始就加在底下的一樣（統籌結束不了、跟著放棄）。
//!
//! 邊界：真的在暫存資料夾開資料檔、起寫入的執行緒；停下、連帶放棄跑真的巡查。
//! 收進勾著〔子工作計畫審查通過後直接執行〕的在 `store_lead_grant.rs`（`attach_` 開頭）；先前同意的合併在 `store_agreed.rs`；
//! 叫統籌的 AI 起來看在 `lead_wake.rs`；指令印的字、誰能下、控制程式開著時一樣在 `cli_job_lead.rs`。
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
    Actor, By, Changed, JobId, Move, NewJob, OpenChildren, Opened, Opening, Rearrange,
    RearrangeAct, Shelf, StoreError, Words,
};
use foreman_core::decide::{Event, Note, Status, Why};
use rusqlite::Connection;
use std::path::PathBuf;
use store_common::{
    drop_job, dump, move_to, new_child, passed, readable, send, temp_dir, ticking_clock,
    to_children,
};

const LEAD: &str = r#"title = "統籌"
name = "lead-demo"
format = 12

[[step]]
id = "run"
kind = "children"
open = true
"#;

const GATE: &str = r#"title = "看"
name = "look-demo"
format = 1

[[step]]
id = "look"
kind = "gate"
title = "看"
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

    fn open(&self, table: &str, title: &str) -> JobId {
        self.writer
            .handle()
            .open_job(started(table, title))
            .unwrap()
    }

    fn after(&self, title: &str, after: &[JobId]) -> JobId {
        let new = NewJob {
            after: after.to_vec(),
            ..started(AI1, title)
        };
        self.writer.handle().open_job(new).unwrap()
    }

    fn drop_it(&self, job: JobId) {
        drop_job(&self.writer.handle(), job, "不做了", Actor::Program).unwrap();
    }

    fn sql(&self, sql: &str) {
        Connection::open(&self.db)
            .unwrap()
            .execute_batch(sql)
            .unwrap();
    }

    fn count(&self, sql: &str) -> i64 {
        let conn = Connection::open(&self.db).unwrap();
        conn.query_row(sql, [], |r| r.get(0)).unwrap()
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

    fn change(&self, job: JobId, how: Rearrange, seen: i64) -> Result<i64, StoreError> {
        let act = RearrangeAct {
            job,
            how,
            why: Words::new("同一件事").unwrap(),
            seen,
            by: By::Cli,
            editor: false,
        };
        self.writer.handle().rearrange(act).map(|a| a.version)
    }

    fn attach(&self, job: JobId, under: JobId) -> Result<i64, StoreError> {
        self.change(job, Rearrange::Attach { under }, self.version(job))
    }

    /// 收不進去、什麼都沒寫；印的整句是 `want`。
    fn refused(&self, job: JobId, under: JobId, want: &str) {
        let before = dump(&self.db);
        let got = self.attach(job, under).unwrap_err();
        assert_eq!(
            got.to_string(),
            format!("工作 {job} 收不進去：{want}；什麼都沒改")
        );
        assert_eq!(dump(&self.db), before, "被拒卻寫了東西");
    }

    /// 那件自己的樣子：狀態、去處、按過開始沒、執行、授權、在等誰、誰在等它，不含版本號與掛在誰底下。
    fn itself(&self, job: JobId) -> String {
        let sql = "SELECT json_array(state, place, place_since, started, waiting_since, not_before, \
             (SELECT json_group_array(json_array(run, step, started_at, ended_at)) FROM runs WHERE job_id = j.id), \
             (SELECT json_group_array(json_array(what, given, head, actor, at)) FROM grants WHERE job_id = j.id), \
             (SELECT json_group_array(json_array(job_id, waits_for)) FROM job_waits WHERE j.id IN (job_id, waits_for))) \
             FROM jobs j WHERE id = ?1";
        let conn = Connection::open(&self.db).unwrap();
        conn.query_row(sql, [job], |r| r.get(0)).unwrap()
    }

    /// 掛在哪件的哪一格、哪一次執行、第幾件。
    fn seat(&self, job: JobId) -> [Option<i64>; 4] {
        let sql =
            "SELECT parent_job, parent_step, parent_run, parent_index FROM jobs WHERE id = ?1";
        let conn = Connection::open(&self.db).unwrap();
        conn.query_row(sql, [job], |r| {
            Ok([r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?])
        })
        .unwrap()
    }

    fn last_note(&self, job: JobId) -> Note {
        let history = Reader::open(&self.db).unwrap().history(job).unwrap();
        history.into_iter().last().unwrap().note
    }

    fn run_of(&self, job: JobId) -> u64 {
        status(&self.db, job).run().unwrap()
    }

    fn approve(&self, lead: JobId) -> Result<(), StoreError> {
        let run = self.run_of(lead);
        let h = self.writer.handle();
        send(&h, lead, Event::Approve { run }, Actor::Program).map(|_| ())
    }
}

/// 先開的收進後開的，在跑、停在關卡、排著隊、要等的被放棄而停下、暫停各一件。`write` 多寫一欄、少寫一欄都會紅。
#[test]
fn what_was_already_open_goes_under_a_later_lead_unchanged() {
    let w = World::new("at-in");
    let h = w.writer.handle();
    let (running, stopped) = (w.open(AI1, "在跑"), w.open(GATE, "停著"));
    let queued = w.after("排著", &[running]);
    let gone = w.open(AI1, "會放棄的");
    let lost = w.after("要等的被放棄", &[gone]);
    w.drop_it(gone);
    let paused = w.open(AI1, "暫停");
    move_to(&h, paused, Move::To(Shelf::Paused), Actor::Program).unwrap();
    w.tick(0..2);
    let why = match status(&w.db, lost) {
        Status::WaitingYou { why, .. } => why,
        other => panic!("應該停下：{other:?}"),
    };
    assert_eq!(
        why,
        Why::AfterCancelled {
            count: 1,
            was: None
        }
    );
    w.sql(&format!(
        "INSERT INTO grants (job_id, what, given, actor, at) VALUES ({running}, 'through', 1, 'web', 1)"
    ));
    let lead = w.open(LEAD, "首頁改版");
    let run = i64::try_from(w.run_of(lead)).unwrap();
    let changes = h.subscribe().unwrap();
    for (index, job) in (0..).zip([running, stopped, queued, lost, paused]) {
        assert!(job < lead);
        let (before, seen, above) = (w.itself(job), w.version(job), w.version(lead));
        assert_eq!(w.attach(job, lead).unwrap(), seen + 1);
        let told: Vec<Changed> = changes.try_iter().collect();
        let changed = |job, version| Changed::Job { job, version };
        assert_eq!(told, [changed(job, seen + 1), changed(lead, above + 1)]);
        assert_eq!(w.itself(job), before);
        assert_eq!(w.seat(job), [Some(lead), Some(0), Some(run), Some(index)]);
    }
    let why = "同一件事".to_string();
    let own = Note::Attached {
        to: lead,
        title: "首頁改版".to_string(),
        why: why.clone(),
    };
    assert_eq!(w.last_note(paused), own);
    let theirs = Note::ChildAttached {
        job: paused,
        title: "暫停".to_string(),
        why,
        by_editor: false,
    };
    assert_eq!(w.last_note(lead), theirs);
}

/// 不比版本號、兩邊不在同一筆交易會紅。
#[test]
fn both_are_written_or_neither() {
    let w = World::new("at-atomic");
    let job = w.open(AI1, "先開的");
    let lead = w.open(LEAD, "首頁改版");
    let before = dump(&w.db);
    let got = w.change(job, Rearrange::Attach { under: lead }, w.version(job) + 1);
    assert!(matches!(got, Err(StoreError::Stale { .. })), "{got:?}");
    assert_eq!(dump(&w.db), before);
    w.sql(&format!(
        "CREATE TRIGGER no_note BEFORE INSERT ON history WHEN NEW.job_id = {lead} \
         BEGIN SELECT RAISE(ABORT, '寫不進去'); END"
    ));
    let before = dump(&w.db);
    let got = w.attach(job, lead);
    assert!(matches!(got, Err(StoreError::Db(_))), "{got:?}");
    assert_eq!(dump(&w.db), before, "統籌工作記不進去，這件也不能動");
}

/// 拿出來再收回去，位置不跟留在底下的撞。`lead_seat` 不從最大的加一會紅。
#[test]
fn one_taken_out_goes_back_in() {
    let w = World::new("at-back");
    let (a, b) = (w.open(AI1, "一"), w.open(AI1, "二"));
    let lead = w.open(LEAD, "首頁改版");
    w.attach(a, lead).unwrap();
    w.attach(b, lead).unwrap();
    w.change(a, Rearrange::Detach, w.version(a)).unwrap();
    assert_eq!(w.seat(a), [None; 4]);
    w.attach(a, lead).unwrap();
    assert_eq!((w.seat(b)[3], w.seat(a)[3]), (Some(1), Some(2)));
}

/// 收進來之後跟一開始就加在底下的一樣：沒結束就核准不了、按過的晚點提醒取消、統籌放棄它跟著放棄。
#[test]
fn it_counts_as_one_of_the_leads_own() {
    let w = World::new("at-own");
    let (a, b) = (w.open(AI1, "一"), w.open(AI1, "二"));
    let lead = w.open(LEAD, "首頁改版");
    w.sql(&format!(
        "INSERT INTO snoozes (job_id, until, on_news, pressed_at) VALUES ({lead}, 9, 0, 2)"
    ));
    w.attach(a, lead).unwrap();
    assert_eq!(w.count("SELECT count(*) FROM snoozes"), 0);
    assert!(w.approve(lead).is_err(), "底下還有在跑的");
    let done = passed(w.run_of(a), None);
    send(&w.writer.handle(), a, done, Actor::Program).unwrap();
    w.attach(b, lead).unwrap();
    w.drop_it(lead);
    w.tick(0..3);
    assert_eq!(status(&w.db, a), Status::Done);
    assert_eq!(status(&w.db, b), Status::Cancelled);
}

/// 一列拿掉一道檢查會紅。
#[test]
fn what_cannot_go_in_says_why() {
    let w = World::new("at-no");
    let h = w.writer.handle();
    let (job, ended) = (w.open(AI1, "一"), w.open(AI1, "結束的"));
    let lead = w.open(LEAD, "首頁改版");
    let other = w.open(LEAD, "另一件統籌");
    w.drop_it(ended);
    w.refused(job, job, "不能收到自己底下");
    w.refused(ended, lead, "它已經結束了");

    let kid = w.open(AI1, "在底下的");
    w.attach(kid, other).unwrap();
    let first = format!("它已經在工作 {other} 底下，先拿出來（foreman job detach {kid}）");
    w.refused(kid, lead, &first);
    w.refused(kid, other, &format!("它本來就在工作 {other} 底下"));

    let (parent, run, effect) = to_children(&h, &w.db, "照清單開的");
    let children = vec![new_child("一")];
    let opened = h.open_children(OpenChildren {
        effect,
        parent,
        run,
        children,
    });
    let Ok(Opened::Opened(listed)) = opened else {
        panic!("{opened:?}");
    };
    let whole = format!("它是照清單一次開好的，工作 {parent} 要等整批做完，不能搬走");
    w.refused(listed[0], lead, &whole);

    // 上面那件走過了、放棄了（巡查還沒跑到）。
    let past = w.open(LEAD, "走過的統籌");
    let left = w.open(AI1, "留下的");
    w.attach(left, past).unwrap();
    w.sql(&format!(
        "UPDATE jobs SET parent_run = parent_run + 1, version = version + 1 WHERE id = {left}"
    ));
    let gone = format!("它上面的工作 {past} 已經走過管著它的那一格，不能再搬");
    w.refused(left, lead, &gone);
    w.drop_it(past);
    let gone = format!("它上面的工作 {past} 已經放棄了，它會跟著放棄");
    w.refused(left, lead, &gone);

    let upgrade = w.open(AI1, "改版");
    w.sql(&format!(
        "INSERT INTO upgrades (job_id, table_name, to_version, at, skipped) VALUES ({upgrade}, 'x', 1, 2, '[]')"
    ));
    w.refused(upgrade, lead, "此為步驟表更新工作，順序由系統安排");

    // 統籌不收統籌，還沒開始的也擋。
    let idle = h
        .open_job(NewJob {
            opening: Opening::Undecided,
            ..started(LEAD, "還沒開始的統籌")
        })
        .unwrap();
    for lead_too in [other, idle] {
        let own = "它自己是統籌工作，不能再收到別的統籌底下；要合併兩件，把它底下的一件件搬過去";
        w.refused(lead_too, lead, own);
    }

    // 統籌那邊不能加：寫明是哪一件，不說「這件沒有開」。
    w.refused(job, 999, "沒有工作 999");
    let cannot = |id: JobId, why: &str| {
        w.refused(job, id, &format!("工作 {id} 現在不能加底下的工作，{why}"));
    };
    cannot(ended, "它已經結束了");
    cannot(parent, "它底下的工作是照清單一次開好的，不能再加");
    cannot(
        idle,
        "它還沒開始；只有統籌工作（用 lead 這種步驟表開的）開始之後才加得了",
    );
    cannot(
        kid,
        "它現在沒停在能加工作的那一格（步驟表裡寫 open = true 的）",
    );
    w.attach(job, lead).unwrap();
}

/// 收進來會互相等的三種：它等統籌、它等的那件等統籌、統籌就在它底下。拿掉 `way_to` 那段會紅。
#[test]
fn what_would_wait_for_its_own_lead_stays_out() {
    let w = World::new("at-ring");
    let h = w.writer.handle();
    let lead = w.open(LEAD, "首頁改版");
    let near = w.after("等統籌", &[lead]);
    let far = w.after("隔一件", &[near]);
    let ring =
        |way: &str| format!("會造成互相等待而無法結束：{way}，工作 {lead} 需等待子工作全部結束");
    let one = format!("工作 {near} 等待工作 {lead} 完成");
    w.refused(near, lead, &ring(&one));
    let two = format!("工作 {far} 等待工作 {near} 完成 → {one}");
    w.refused(far, lead, &ring(&two));

    // 統籌是大工作照清單開出來的（直接掛上去）。
    let (top, run, _) = to_children(&h, &w.db, "大工作");
    w.sql(&format!(
        "UPDATE jobs SET parent_job = {top}, parent_step = 0, parent_run = {run}, parent_index = 0, \
         version = version + 1 WHERE id = {lead}"
    ));
    let under = format!("工作 {top} 等待子工作 {lead} 結束");
    w.refused(top, lead, &ring(&under));
}
