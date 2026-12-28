//! 從統籌工作底下拿出來（`store/rearrange.rs`）：拿出來之後什麼都沒變、只是不在誰底下；拿不出來的各說原因、什麼都不寫；
//! 兩邊各記一筆、少一筆就整個不算。
//! 還沒開始的改要等誰（`wait_` 開頭）：多等的做完才開始、不等了就自己開始、要等的被放棄而停下的改得回去排隊；
//! 互相等的不收；等過的被放棄之後，編輯器裡的 AI 不能改成什麼都不用等。
//!
//! 邊界：真的在暫存資料夾開資料檔、起寫入的執行緒；連帶放棄、會不會自己開始那幾段跑真的巡查。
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
    Actor, By, Changed, JobId, NewJob, OpenChildren, Opened, Opening, Rearrange, RearrangeAct,
    StoreError, Words,
};
use foreman_core::decide::{Event, Note, Status, Why};
use rusqlite::Connection;
use std::path::PathBuf;
use store_common::{
    drop_job, dump, new_child, passed, readable, send, temp_dir, ticking_clock, to_children,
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
            editor: false,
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

/// 排在 `after` 後面、按過開始的一件。
fn queued(title: &str, after: &[JobId]) -> NewJob {
    NewJob {
        after: after.to_vec(),
        ..started(AI1, title)
    }
}

/// 誰下的。
#[derive(Clone, Copy, PartialEq, Debug)]
enum Who {
    You,
    Editor,
}
use Who::{Editor, You};

impl World {
    fn open(&self, new: NewJob) -> JobId {
        self.writer.handle().open_job(new).unwrap()
    }

    /// 正在跑的一件。
    fn running(&self) -> JobId {
        self.open(started(AI1, "在跑"))
    }

    fn finish(&self, job: JobId) {
        let run = status(&self.db, job).run().unwrap();
        send(
            &self.writer.handle(),
            job,
            passed(run, None),
            Actor::Program,
        )
        .unwrap();
        assert_eq!(status(&self.db, job), Status::Done);
    }

    fn give_up(&self, job: JobId) {
        drop_job(&self.writer.handle(), job, "不做了", Actor::Program).unwrap();
    }

    fn wait_seen(
        &self,
        who: Who,
        job: JobId,
        (after, not_after): (&[JobId], &[JobId]),
        seen: i64,
    ) -> Result<i64, StoreError> {
        let act = RearrangeAct {
            job,
            how: Rearrange::Wait {
                after: after.to_vec(),
                not_after: not_after.to_vec(),
            },
            why: Words::new("重排").unwrap(),
            seen,
            by: By::Cli,
            editor: who == Editor,
        };
        self.writer.handle().rearrange(act).map(|a| a.version)
    }

    fn wait(
        &self,
        who: Who,
        job: JobId,
        after: &[JobId],
        not_after: &[JobId],
    ) -> Result<i64, StoreError> {
        self.wait_seen(who, job, (after, not_after), self.version(job))
    }

    /// 不收、什麼都沒寫；回原因。
    fn wait_refused(&self, who: Who, job: JobId, after: &[JobId], not_after: &[JobId]) -> String {
        let before = dump(&self.db);
        let got = self.wait(who, job, after, not_after);
        assert_eq!(dump(&self.db), before, "被拒卻寫了東西");
        match got {
            Err(StoreError::RearrangeRefused { job: j, why, .. }) => {
                assert_eq!(j, job);
                why
            }
            other => panic!("應該不收：{other:?}"),
        }
    }

    fn waits(&self, job: JobId) -> Vec<JobId> {
        let conn = Connection::open(&self.db).unwrap();
        let sql = "SELECT waits_for FROM job_waits WHERE job_id = ?1 ORDER BY 1";
        let mut rows = conn.prepare(sql).unwrap();
        let rows = rows.query_map([job], |r| r.get(0)).unwrap();
        rows.collect::<Result<_, _>>().unwrap()
    }

    fn runs_now(&self, job: JobId) -> bool {
        matches!(status(&self.db, job), Status::Running { .. })
    }
}

/// 拿掉寫 `job_waits` 的任一句會紅。
#[test]
fn wait_for_one_more_or_one_less() {
    let w = World::new("wt-more");
    let (a, b) = (w.running(), w.running());
    let job = w.open(queued("換圖示", &[a]));
    w.wait(Editor, job, &[b], &[]).unwrap();
    w.finish(a);
    w.tick(0..3);
    assert_eq!(status(&w.db, job), Status::Pending, "多等的還沒做完");
    w.finish(b);
    w.tick(3..5);
    assert!(w.runs_now(job));

    let c = w.running();
    let free = w.open(queued("不等了", &[c]));
    let unpressed = w.open(NewJob {
        opening: Opening::Undecided,
        ..queued("沒按開始", &[c])
    });
    let later = w.open(NewJob {
        not_before: Some(at(1_000_000_000)),
        ..queued("時間沒到", &[c])
    });
    for job in [free, unpressed, later] {
        w.wait(Editor, job, &[], &[c]).unwrap();
        assert_eq!(w.waits(job), [0; 0]);
    }
    w.tick(5..8);
    assert!(w.runs_now(free));
    assert_eq!(status(&w.db, unpressed), Status::Pending);
    assert_eq!(status(&w.db, later), Status::Pending);
}

/// 等別件、那件被放棄、已經停下等你的一件，與被放棄的那件。
fn stopped(w: &World) -> (JobId, JobId) {
    let gone = w.running();
    let job = w.open(queued("換圖示", &[gone]));
    w.give_up(gone);
    w.tick(0..2);
    let why = match status(&w.db, job) {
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
    (job, gone)
}

/// 不寫回還沒開始會紅。
#[test]
fn wait_for_another_puts_a_stopped_one_back_in_line() {
    let w = World::new("wt-back");
    let (job, gone) = stopped(&w);
    let next = w.running();
    w.wait(Editor, job, &[next], &[gone]).unwrap();
    assert_eq!(status(&w.db, job), Status::Pending);
    let since: Option<i64> = Connection::open(&w.db)
        .unwrap()
        .query_row("SELECT waiting_since FROM jobs WHERE id = ?1", [job], |r| {
            r.get(0)
        })
        .unwrap();
    assert_eq!(since, None, "不再等你了");
    w.tick(2..5);
    assert_eq!(status(&w.db, job), Status::Pending, "等的那件還沒做完");
    w.finish(next);
    w.tick(5..7);
    assert!(w.runs_now(job));
}

/// 等過的那件被放棄之後，什麼都不用等等於核准，只有本人下得了。拿掉那道檢查、只看現在的狀態、
/// 不看現在等的、不查歷史，各有一種會紅。
#[test]
fn wait_for_nothing_after_a_drop_is_only_yours() {
    for way in ["全拿掉", "只留做完的", "分兩次", "搶在停下之前"] {
        for who in [Editor, You] {
            let w = World::new("wt-skip");
            let (job, gone) = if way == "搶在停下之前" {
                let gone = w.running();
                let job = w.open(queued("換圖示", &[gone]));
                w.give_up(gone);
                (job, gone)
            } else {
                stopped(&w)
            };
            let other = w.running();
            let (after, not_after) = match way {
                "只留做完的" => {
                    w.finish(other);
                    (vec![other], vec![gone])
                }
                "分兩次" => {
                    w.wait(who, job, &[other], &[gone]).unwrap();
                    (vec![], vec![other])
                }
                _ => (vec![], vec![gone]),
            };
            if who == Editor {
                let why = w.wait_refused(who, job, &after, &not_after);
                assert!(why.contains("至少要留一件還沒做完的"), "{way}：{why}");
            } else {
                w.wait(who, job, &after, &not_after).unwrap();
            }
            w.tick(2..6);
            assert_eq!(w.runs_now(job), who == You, "{way} {who:?}");
        }
    }
}

/// 一列拿掉一道檢查會紅。
#[test]
fn wait_says_why_it_cannot() {
    let w = World::new("wt-no");
    let (a, b, gone, ended) = (w.running(), w.running(), w.running(), w.running());
    let job = w.open(queued("換圖示", &[a]));
    let losing = w.open(queued("等的會不見", &[a, gone]));
    w.give_up(gone);
    w.finish(ended);
    let upgrade = w.open(queued("改版", &[a]));
    Connection::open(&w.db)
        .unwrap()
        .execute(
            "INSERT INTO upgrades (job_id, table_name, to_version, at) VALUES (?1, 'x', 2, 1)",
            [upgrade],
        )
        .unwrap();
    let no = |job, after: &[JobId], not_after: &[JobId], want: &str| {
        let why = w.wait_refused(You, job, after, not_after);
        assert!(why.contains(want), "要有「{want}」：{why}");
    };
    no(b, &[a], &[], "已經開始做了");
    no(ended, &[a], &[], "已經結束了");
    no(gone, &[a], &[], "已經結束了");
    no(upgrade, &[b], &[], "步驟表改版的工作");
    no(job, &[b], &[b], "又要等又要不等");
    no(job, &[job], &[], "不能等自己");
    no(job, &[gone], &[], &format!("工作 {gone} 已經放棄了"));
    no(job, &[a], &[], &format!("本來就在等工作 {a}"));
    no(job, &[], &[b], &format!("本來就沒在等工作 {b}"));
    no(losing, &[b], &[], &format!("加上 --not-after {gone}"));
    // 一個對、一個不對：整個不收。
    no(job, &[b], &[ended], "本來就沒在等");
    let before = dump(&w.db);
    let got = w.wait(You, job, &[b, 99], &[]);
    assert!(matches!(got, Err(StoreError::NoSuchJob(99))), "{got:?}");
    assert_eq!(dump(&w.db), before);
}

/// 不去掉重複的會紅（資料檔不收兩筆一樣的）。
#[test]
fn wait_takes_the_same_one_twice_as_once() {
    let w = World::new("wt-twice");
    let (a, b) = (w.running(), w.running());
    let job = w.open(queued("換圖示", &[a]));
    w.wait(You, job, &[b, b], &[a, a]).unwrap();
    assert_eq!(w.waits(job), [b]);
    let note = Note::WaitsChanged {
        added: vec![b],
        removed: vec![a],
        gone: vec![],
        why: "重排".to_string(),
        by_ai: false,
    };
    assert_eq!(w.last_note(job), note);
}

/// 拿掉 `way_to` 會紅；最後一種只查新加的也會紅。
#[test]
fn wait_in_a_circle_is_refused_and_names_everyone_on_it() {
    let w = World::new("wt-circle");
    let h = w.writer.handle();
    let a = w.running();
    let done = |from, to| format!("工作 {from} 要等工作 {to} 做完");
    let under = |from, to| format!("工作 {from} 要等底下的工作 {to} 結束");
    let circle = |job, after: &[JobId], not_after: &[JobId], hops: &[String]| {
        let want = format!("會互相等，永遠不會開始：{}", hops.join(" → "));
        assert_eq!(w.wait_refused(You, job, after, not_after), want);
    };
    let one = w.open(queued("一", &[a]));
    let two = w.open(queued("二", &[one]));
    let three = w.open(queued("三", &[two]));
    circle(one, &[two], &[], &[done(one, two), done(two, one)]);
    let around = [done(one, three), done(three, two), done(two, one)];
    circle(one, &[three], &[a], &around);
    // 自己上面那件統籌工作。
    let lead = w.open(started(LEAD, "統籌"));
    let kid = h
        .open_job_under(queued("底下的", &[a]), Some(lead))
        .unwrap();
    circle(kid, &[lead], &[], &[done(kid, lead), under(lead, kid)]);
    // 另一件統籌，它底下有一件在等這件。
    let other = w.open(started(LEAD, "另一件統籌"));
    let inner = h
        .open_job_under(queued("裡面的", &[one]), Some(other))
        .unwrap();
    let through = [done(one, other), under(other, inner), done(inner, one)];
    circle(one, &[other], &[], &through);
    // 停下的時候不算在等，別人排到它後面；它再改回去時原本等的也要查。
    let gone = w.running();
    let last = w.open(queued("後", &[a]));
    let held = w.open(queued("先", &[gone, last]));
    w.give_up(gone);
    w.tick(0..2);
    w.wait(You, last, &[held], &[]).unwrap();
    circle(held, &[], &[gone], &[done(held, last), done(last, held)]);
}

#[test]
fn wait_lets_through_what_is_not_a_circle() {
    let w = World::new("wt-fine");
    let a = w.running();
    // 兩條路通到同一件。
    let left = w.open(queued("左", &[a]));
    let right = w.open(queued("右", &[a]));
    let top = w.open(queued("上", &[left]));
    w.wait(You, top, &[right], &[]).unwrap();
    // 已經在跑的那件以前等過我：不再等誰了。
    let job = w.open(queued("換圖示", &[a]));
    let past = w.open(queued("跑起來的", &[]));
    Connection::open(&w.db)
        .unwrap()
        .execute(
            "INSERT INTO job_waits (job_id, waits_for) VALUES (?1, ?2)",
            [past, job],
        )
        .unwrap();
    assert!(w.runs_now(past));
    w.wait(You, job, &[past], &[]).unwrap();
    // 等一件已經做完的，等於不用等。
    let ended = w.running();
    w.finish(ended);
    w.wait(You, right, &[ended], &[a]).unwrap();
    w.tick(0..2);
    assert!(w.runs_now(right));
}

/// 在統籌工作底下的兩邊各記一筆、各一則通知；不在誰底下、或上面那件已經不管它的只記自己。
#[test]
fn wait_is_noted_on_both_sides() {
    let w = World::new("wt-notes");
    let h = w.writer.handle();
    let (a, b) = (w.running(), w.running());
    let lead = w.open(started(LEAD, "統籌"));
    let kid = h
        .open_job_under(queued("換圖示", &[a]), Some(lead))
        .unwrap();
    let above = w.version(lead);
    let changes = h.subscribe().unwrap();
    w.wait(You, kid, &[b], &[a]).unwrap();
    let changed = |job, version| Changed::Job { job, version };
    let told: Vec<Changed> = changes.try_iter().collect();
    assert_eq!(told, [changed(kid, 2), changed(lead, above + 1)]);
    let (added, removed, why) = (vec![b], vec![a], "重排".to_string());
    let theirs = Note::ChildWaitsChanged {
        job: kid,
        title: "換圖示".to_string(),
        added,
        removed,
        why,
        by_ai: false,
    };
    assert_eq!(w.last_note(lead), theirs);

    let alone = w.open(queued("一般的", &[a]));
    w.wait(You, alone, &[b], &[]).unwrap();
    let told: Vec<Changed> = changes.try_iter().collect();
    assert_eq!(told.last(), Some(&changed(alone, 2)));
    assert_eq!(w.version(lead), above + 1);
    // 上面那件是照清單一次開好的那種：不記（直接改它存的狀態）。
    let open = |on: &str| {
        let sql = "UPDATE jobs SET version = version + 1, \
             state = json_set(state, '$.status.open', json(?2)) WHERE id = ?1";
        let conn = Connection::open(&w.db).unwrap();
        conn.execute(sql, rusqlite::params![lead, on]).unwrap();
    };
    open("false");
    let above = w.version(lead);
    w.wait(You, kid, &[a], &[]).unwrap();
    assert_eq!(w.version(lead), above);
    open("true");
    let above = w.version(lead);
    // 上面那件停在同一格、卻是另一次執行（正常走不到，直接改）。
    Connection::open(&w.db)
        .unwrap()
        .execute(
            "UPDATE jobs SET parent_run = parent_run + 1, version = version + 1 WHERE id = ?1",
            [kid],
        )
        .unwrap();
    w.wait(You, kid, &[], &[a]).unwrap();
    assert_eq!(w.version(lead), above);
}

/// 寫 `job_waits` 不在同一筆交易、或不比版本號會紅。
#[test]
fn wait_is_written_whole_or_not_at_all() {
    let w = World::new("wt-atomic");
    let (a, b) = (w.running(), w.running());
    let lead = w.open(started(LEAD, "統籌"));
    let kid = (w.writer.handle())
        .open_job_under(queued("換圖示", &[a]), Some(lead))
        .unwrap();
    let before = dump(&w.db);
    let got = w.wait_seen(You, kid, (&[b], &[a]), 9);
    assert!(matches!(got, Err(StoreError::Stale { .. })), "{got:?}");
    assert_eq!(dump(&w.db), before);
    let sql = format!(
        "CREATE TRIGGER no_note BEFORE INSERT ON history WHEN NEW.job_id = {lead} \
         BEGIN SELECT RAISE(ABORT, '寫不進去'); END"
    );
    Connection::open(&w.db).unwrap().execute(&sql, []).unwrap();
    let before = dump(&w.db);
    let got = w.wait(You, kid, &[b], &[a]);
    assert!(matches!(got, Err(StoreError::Db(_))), "{got:?}");
    assert_eq!(dump(&w.db), before, "統籌工作記不進去，這件與等誰也不能動");
}
