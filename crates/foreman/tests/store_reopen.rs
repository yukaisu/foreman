//! 已結束的工作重新開啟（`store/reopen.rs`）：從沒開始過就放棄的接回原本那件；其他的照原本的另開一件、原本那件一個字都不改；
//! 不收的各說原因、什麼都不寫。接回時牽連到的（變成它的剩事、上面的統籌、互相等）同一筆處理。
//!
//! 邊界：資料檔、寫入的執行緒、巡查是真的；沒有工人，AI 交的結果由測試直接送。最後兩支照正式的改程式表走。
//! 網頁按 B90 收到什麼在 `web_press_table.rs`；歷史印的字在 `job_text.rs`。
#![allow(clippy::unwrap_used, clippy::expect_used)]

mod engine_common;
mod flow_common;
mod leftovers_common;
mod store_common;

use engine_common::{AI1, started, status};
use flow_common::{Answer, flow};
use foreman::store::read::Reader;
use foreman::store::said::SaidLeftover;
use foreman::store::writer::{Handle, Writer};
use foreman::store::{
    Actor, Brief, By, Changed, JobId, JobRow, Move, NewJob, Opening, Publish, Read, Rearrange,
    RearrangeAct, ReopenAct, Reopened, Reopening, SettleAct, SettleHow, Shelf, StoreError,
    TidyState, TidyWrite, Words,
};
use foreman::taipei::date;
use foreman::web::data;
use foreman::web::press;
use foreman_core::decide::{Event, Note, Refusal, Status, WakeSeen};
use foreman_core::place::Place;
use foreman_core::snapshot::{Snapshot, freeze};
use foreman_core::table::{FileError, Value};
use leftovers_common::{T, item, t};
use rusqlite::Connection;
use serde_json::json;
use std::path::{Path, PathBuf};
use store_common::{
    NOW, WALK, drop_job, dump, move_to, needs_fact_job, passed, readable, send, snapshot_of,
    started_walk_job, temp_dir, ticking_clock, walk_job,
};

const LEAD: &str = r#"title = "統籌"
name = "lead-demo"
format = 12

[[step]]
id = "run"
kind = "children"
open = true
"#;

/// `WALK` 的下一版：開工作時多要一項。
const WALK_MORE: &str = r#"title = "會走的示範"
name = "walk"
format = 1

[facts.ui]
type = "bool"
given = true

[facts.lines]
type = "int"
given = true

[[step]]
id = "plan"
kind = "ai"
prompt = "p/a.md"
when = [{ fact = "ui", op = "eq", value = true }, { fact = "lines", op = "gt", value = 0 }]
"#;

fn words(s: &str) -> Words {
    Words::new(s).unwrap()
}

struct World {
    db: PathBuf,
    writer: Writer,
}

impl World {
    fn new(name: &str) -> World {
        let db = temp_dir(&format!("reopen-{name}")).join("foreman.db");
        let writer = Writer::open(&db, ticking_clock()).unwrap();
        World { db, writer }
    }

    fn h(&self) -> Handle {
        self.writer.handle()
    }

    fn publish(&self, snapshot: Snapshot) {
        let publish = Publish {
            snapshot,
            trial: false,
            why: words("改版"),
        };
        self.h().publish_table(publish, By::Cli).unwrap();
    }

    fn row(&self, job: JobId) -> JobRow {
        row(&self.db, job)
    }

    fn drop_it(&self, job: JobId) {
        drop_job(&self.h(), job, "先不做", Actor::Program).unwrap();
    }

    /// 照現在的版本號送。
    fn reopen(&self, job: JobId) -> Reopening {
        let seen = version(&self.db, job);
        reopen(&self.h(), job, seen).unwrap()
    }

    fn done(&self, job: JobId) -> Reopened {
        match self.reopen(job) {
            Reopening::Done(d) => d,
            Reopening::Refused(why) => panic!("工作 {job} 該開得回來：{why}"),
        }
    }

    /// 開不回來、什麼都沒寫；原因裡有 `want`。按鈕列不列是 `listed`。
    fn refused(&self, job: JobId, listed: bool, want: &str) {
        let before = dump(&self.db);
        let Reopening::Refused(why) = self.reopen(job) else {
            panic!("工作 {job} 不該開得回來");
        };
        assert!(why.contains(want), "少了「{want}」：{why}");
        assert_eq!(dump(&self.db), before, "不收卻寫了東西");
        assert_eq!(self.listed(job), listed, "工作 {job} 的按鈕：{why}");
    }

    /// 網頁列不列〔重新開啟〕。
    fn listed(&self, job: JobId) -> bool {
        listed(&self.db, job)
    }

    fn sql(&self, sql: &str) {
        let conn = Connection::open(&self.db).unwrap();
        conn.execute_batch(sql).unwrap();
    }

    fn attach(&self, job: JobId, under: JobId, editor: bool) {
        let act = RearrangeAct {
            job,
            how: Rearrange::Attach { under },
            why: words("同一件事"),
            seen: self.row(job).version,
            by: By::Cli,
            editor,
        };
        self.h().rearrange(act).unwrap();
    }

    fn wait(&self, job: JobId, after: JobId) {
        let act = RearrangeAct {
            job,
            how: Rearrange::Wait {
                after: vec![after],
                not_after: Vec::new(),
            },
            why: words("先後排錯了"),
            seen: self.row(job).version,
            by: By::Cli,
            editor: false,
        };
        self.h().rearrange(act).unwrap();
    }
}

fn reopen(h: &Handle, job: JobId, seen: i64) -> Result<Reopening, StoreError> {
    let actor = Actor::Web { seen };
    h.reopen(ReopenAct { job, actor })
}

fn row(db: &Path, job: JobId) -> JobRow {
    readable(Reader::open(db).unwrap().job(job).unwrap().unwrap()).row
}

fn version(db: &Path, job: JobId) -> i64 {
    match Reader::open(db).unwrap().job(job).unwrap().unwrap() {
        Read::Ok(r) => r.row.version,
        Read::Unreadable(u) => u.version,
    }
}

fn listed(db: &Path, job: JobId) -> bool {
    let home = data::home(&Reader::open(db).unwrap(), NOW).unwrap();
    let jobs = home["jobs"].as_array().unwrap();
    let one = jobs.iter().find(|j| j["id"] == job).unwrap();
    one["buttons"]["B90"]["can"] == true
}

fn last_note(db: &Path, job: JobId) -> Note {
    let history = Reader::open(db).unwrap().history(job).unwrap();
    history.into_iter().last().unwrap().note
}

/// 這一件自己的每一欄與整段歷史。
fn itself(db: &Path, job: JobId) -> Vec<String> {
    let all = dump(db);
    let of = |table: &str| format!("{table}: [Integer({job}),");
    let mine = |l: &&str| {
        ["jobs", "history", "tidies"]
            .iter()
            .any(|t| l.starts_with(&of(t)))
    };
    all.lines().filter(mine).map(str::to_string).collect()
}

fn count(db: &Path) -> i64 {
    let conn = Connection::open(db).unwrap();
    conn.query_row("SELECT count(*) FROM jobs", [], |r| r.get(0))
        .unwrap()
}

/// 正式的步驟表（`tables/<name>.toml`）凍結好。
fn real(name: &str) -> Snapshot {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tables");
    let read = |path: &str| std::fs::read_to_string(dir.join(path)).map_err(|_| FileError::Missing);
    let text = read(&format!("{name}.toml")).unwrap();
    freeze(&text, &read).unwrap().0
}

fn code_change(risk: &str) -> NewJob {
    NewJob {
        snapshot: real("code-change"),
        given: [
            ("touches_ui".to_string(), Value::Bool(false)),
            ("risk".to_string(), Value::Str(risk.to_string())),
        ]
        .into(),
        brief: Brief {
            purpose: Some(words("查得到有沒有貨")),
            risk_why: Some(words("只改一行字")),
            ..Brief::default()
        },
        ..walk_job("搜尋結果加上庫存", true)
    }
}

/// 沒開始過就放棄的：同一件、回到放棄前的去處、等著開始；原因清掉、版本加一、歷史多一筆；之後按開始真的會動。
#[test]
fn one_that_never_began_comes_back_where_it_was() {
    let w = World::new("back");
    let h = w.h();
    let blocker = h.open_job(started_walk_job("別件", true)).unwrap();
    for (from, waits) in [
        (Place::Undecided, false),
        (Place::Later, false),
        (Place::ThisWeek, false),
        (Place::Paused, false),
        // 按過開始、還在等別件的：回來要再按一次。
        (Place::ThisWeek, true),
    ] {
        let what = format!("{from:?} {waits}");
        let new = NewJob {
            after: Vec::from_iter(waits.then_some(blocker)),
            opening: if waits {
                Opening::StartNow
            } else {
                Opening::Undecided
            },
            ..walk_job("搜尋結果加上庫存", true)
        };
        let job = h.open_job(new).unwrap();
        let shelf = match from {
            Place::Later => Some(Shelf::Later),
            Place::ThisWeek if !waits => Some(Shelf::ThisWeek),
            Place::Paused => Some(Shelf::Paused),
            _ => None,
        };
        if let Some(shelf) = shelf {
            move_to(&h, job, Move::To(shelf), Actor::Program).unwrap();
        }
        assert!(!w.listed(job), "{what}：還沒結束的沒有這顆");
        w.drop_it(job);
        assert!(w.listed(job), "{what}");
        let (seen, all) = (w.row(job).version, count(&w.db));
        let told = h.subscribe().unwrap();
        let done = w.done(job);
        assert_eq!((done.job, done.version), (job, seen + 1), "{what}");
        let version = seen + 1;
        assert_eq!(
            told.try_iter().collect::<Vec<_>>(),
            [Changed::Job { job, version }]
        );
        assert_eq!(count(&w.db), all, "{what}：沒有多一件");
        let now = w.row(job);
        assert_eq!(
            (now.job.status, now.place, now.started, now.dropped_reason),
            (Status::Pending, from, false, None),
            "{what}"
        );
        assert_eq!(now.version, seen + 1);
        let note = Note::Reopened {
            to: from,
            from: None,
            left: None,
        };
        assert_eq!(last_note(&w.db, job), note);
        if waits {
            continue;
        }
        if from != Place::ThisWeek {
            move_to(&h, job, Move::To(Shelf::ThisWeek), Actor::Program).unwrap();
        }
        move_to(&h, job, Move::Start, Actor::Program).unwrap();
        assert!(matches!(
            w.row(job).job.status,
            Status::Running { step: 0, .. }
        ));
    }
}

/// 開始過才放棄的、做完的：照原本的另開一件放在本週、還沒開始，用步驟表現在的版本；原本那件一個字都不改。
#[test]
fn one_that_began_is_opened_again_as_a_new_one() {
    let w = World::new("copy");
    let h = w.h();
    w.publish(snapshot_of(WALK, "舊的"));
    let full = |title: &str| NewJob {
        stream: Some(words("找書")),
        project: "shop".to_string(),
        snapshot: snapshot_of(WALK, "舊的"),
        brief: Brief {
            purpose: Some(words("查得到有沒有貨")),
            about: Some(words("客人常問")),
            risk_why: Some(words("只改一行字")),
            issue: Some(412),
            know: Some("some".to_string()),
            depth: Some("deep".to_string()),
            work_type: Some("fix".to_string()),
            came_from: None,
            sub: None,
            due: None,
        },
        ..started_walk_job(title, false)
    };
    let dropped = h.open_job(full("放棄的")).unwrap();
    w.drop_it(dropped);
    let done = h.open_job(full("做完的")).unwrap();
    send(&h, done, passed(1, Some(Vec::new())), Actor::Program).unwrap();
    send(&h, done, Event::Approve { run: 2 }, Actor::Program).unwrap();
    let run = w.row(done).job.status.run().unwrap();
    send(&h, done, passed(run, None), Actor::Program).unwrap();
    assert_eq!(w.row(done).job.status, Status::Done);
    let newest = snapshot_of(WALK, "新的");
    w.publish(newest.clone());

    for job in [dropped, done] {
        assert!(w.listed(job));
        let (old, before) = (w.row(job), itself(&w.db, job));
        let told = h.subscribe().unwrap();
        let opened = w.done(job);
        assert_eq!(opened.job, count(&w.db));
        let changed = Changed::Job {
            job: opened.job,
            version: 1,
        };
        assert_eq!(told.try_iter().collect::<Vec<_>>(), [changed]);
        assert_eq!(itself(&w.db, job), before, "原本那件不能動");
        let new = w.row(opened.job);
        assert_eq!(
            (new.version, &new.job.status, new.place, new.started),
            (1, &Status::Pending, Place::ThisWeek, false)
        );
        assert_eq!(new.fingerprint, newest.fingerprint, "用現在的版本");
        assert_eq!(new.job.facts, old.job.facts);
        let kept = |r: &JobRow| {
            let words = [
                &r.purpose,
                &r.about,
                &r.risk_why,
                &r.depth,
                &r.work_type,
                &r.stream,
            ]
            .map(Clone::clone);
            (r.title.clone(), r.project.clone(), words)
        };
        assert_eq!(kept(&new), kept(&old));
        assert_eq!(new.issue, None, "原本的單多半關了，不抄");
        let sql = "SELECT know, came_from FROM jobs WHERE id = ?1";
        let conn = Connection::open(&w.db).unwrap();
        let got: (String, i64) = conn
            .query_row(sql, [new.id], |r| Ok((r.get(0)?, r.get(1)?)))
            .unwrap();
        assert_eq!(got, ("some".to_string(), job));
        let note = Note::Reopened {
            to: Place::ThisWeek,
            from: Some(job),
            left: None,
        };
        assert_eq!(last_note(&w.db, new.id), note);
        move_to(&h, new.id, Move::Start, Actor::Program).unwrap();
        assert!(matches!(
            w.row(new.id).job.status,
            Status::Running { step: 0, .. }
        ));
        // 另開的那件開始了，再按就是真的要再一件。
        assert_ne!(w.done(job).job, new.id);
    }
}

/// 進過格子、但放棄時記的狀態看起來像沒開始的不接回（手改的資料）；放棄時沒記狀態的（關卡退回變取消）也不接回。
/// 只發過執行編號、一格都沒進過的照樣接回：等的那件被放棄而停下就會發一個。
#[test]
fn only_a_plain_drop_before_the_start_is_taken_up() {
    let w = World::new("began");
    let h = w.h();
    w.publish(snapshot_of(WALK, "做一件事"));
    for (change, back) in [
        ("json_set(state, '$.last_run', 1)", true),
        ("json_set(state, '$.entries', json('{\"0\":1}'))", false),
    ] {
        let job = h.open_job(walk_job("一件", true)).unwrap();
        w.drop_it(job);
        w.sql(&format!(
            "UPDATE jobs SET state = {change}, version = version + 1 WHERE id = {job}"
        ));
        assert_eq!(w.done(job).job == job, back, "{change}");
    }
    let job = h.open_job(walk_job("一件", true)).unwrap();
    w.drop_it(job);
    w.sql(&format!(
        "UPDATE history SET note = json_set(note, '$.was', json('{{\"kind\":\"ready\",\"step\":0}}')) \
         WHERE job_id = {job} AND kind = 'dropped'"
    ));
    assert_ne!(w.done(job).job, job, "放棄前不是等著開始");
}

/// 還沒結束的、帶舊版本號的：不收、什麼都不寫。兩種同時成立先說畫面過期。
#[test]
fn an_unfinished_or_stale_one_is_refused() {
    let w = World::new("not-now");
    let h = w.h();
    let job = h.open_job(started_walk_job("在做", true)).unwrap();
    let before = dump(&w.db);
    let not_now = StoreError::Refused(Refusal::NotNow);
    assert_eq!(reopen(&h, job, 1).unwrap_err(), not_now);
    let stale = |current| StoreError::Stale {
        job,
        current,
        seen: 9,
    };
    assert_eq!(reopen(&h, job, 9).unwrap_err(), stale(1));
    assert_eq!(dump(&w.db), before);
    w.drop_it(job);
    let before = dump(&w.db);
    assert_eq!(reopen(&h, job, 9).unwrap_err(), stale(2));
    assert_eq!(dump(&w.db), before);
}

/// 併進別件的、統籌工作（沒開始過的也算）、改版工作、讀不出來的：說原因、什麼都不寫、網頁不列按鈕。
#[test]
fn those_that_cannot_come_back_say_why() {
    let w = World::new("refused");
    let h = w.h();
    let into = h.open_job(walk_job("留下的", true)).unwrap();
    let merged = h.open_job(walk_job("併掉的", true)).unwrap();
    move_to(&h, merged, Move::MergeInto { into }, Actor::Program).unwrap();
    w.refused(merged, false, &format!("已併入 #{into}"));

    for opening in [Opening::Undecided, Opening::StartNow] {
        let new = NewJob {
            opening,
            ..started(LEAD, "首頁改版")
        };
        let lead = h.open_job(new).unwrap();
        w.drop_it(lead);
        w.refused(
            lead,
            false,
            "統籌工作結束後無法重新開啟，如需繼續請另建工作",
        );
    }

    let upgrade = h.open_job(walk_job("改版", true)).unwrap();
    w.sql(&format!(
        "INSERT INTO upgrades (job_id, table_name, to_version, at) VALUES ({upgrade}, 'walk', 2, 1)"
    ));
    w.drop_it(upgrade);
    w.refused(upgrade, false, "此為步驟表更新工作");

    let bad_state = h.open_job(walk_job("狀態壞了", true)).unwrap();
    w.drop_it(bad_state);
    w.sql(&format!(
        "UPDATE jobs SET state = '{{\"status\":{{\"kind\":\"cancelled\"}}}}', version = version + 1 WHERE id = {bad_state}"
    ));
    w.refused(bad_state, false, "讀不");

    let bad_table = h.open_job(started(AI1, "表壞了")).unwrap();
    w.drop_it(bad_table);
    let fingerprint = w.row(bad_table).fingerprint;
    w.sql(&format!(
        "UPDATE snapshots SET body = CAST('x' AS BLOB) WHERE fingerprint = '{fingerprint}'"
    ));
    w.refused(bad_table, false, "凍結");
}

/// 要另開時現在開不成的：步驟表沒有發布的版本、現在的版本多要一項、專案還沒查過。原因寫得出缺什麼。
#[test]
fn a_new_one_that_cannot_be_opened_now_says_what_is_missing() {
    let w = World::new("missing");
    let h = w.h();
    let job = h.open_job(started_walk_job("一件", true)).unwrap();
    w.drop_it(job);
    w.refused(job, true, "所用步驟表「walk」目前沒有已發布的版本");
    w.publish(snapshot_of(WALK_MORE, "做一件事"));
    w.refused(job, true, "需要 lines，原工作未提供");
    w.publish(snapshot_of(WALK, "做一件事"));

    // 登記了、還沒查過跑不跑得起來的專案開不了會碰程式碼的工作。
    h.publish_table(
        Publish {
            snapshot: real("code-change"),
            trial: false,
            why: words("第一版"),
        },
        By::Cli,
    )
    .unwrap();
    let new = NewJob {
        opening: Opening::StartNow,
        ..code_change("high")
    };
    let code = h.open_job(new).unwrap();
    w.drop_it(code);
    h.set_project(leftovers_common::project(), By::Cli).unwrap();
    w.refused(code, true, "foreman project");
}

/// 開工作時給的資料只抄表宣告「開工作時給」的：跑到一半算出來的不帶過去，帶了會開不成。
#[test]
fn only_what_was_given_at_the_start_is_carried_over() {
    let w = World::new("given");
    let h = w.h();
    let new = NewJob {
        opening: Opening::StartNow,
        ..needs_fact_job("缺資料")
    };
    w.publish(new.snapshot.clone());
    let job = h.open_job(new).unwrap();
    let run = w.row(job).job.status.run().unwrap();
    let give = Event::GiveFact {
        run,
        fact: "m".to_string(),
        value: Value::Int(3),
    };
    send(&h, job, give, Actor::Program).unwrap();
    assert_eq!(w.row(job).job.facts.len(), 2);
    w.drop_it(job);
    let opened = w.done(job).job;
    let facts = w.row(opened).job.facts;
    assert_eq!(facts, [("flag".to_string(), Value::Bool(false))].into());
}

/// 正式的改程式表、風險低（會跳過核准計畫）：有理由的照抄，沒理由的補一句，不然開不成；不會跳過的不補。
#[test]
fn a_low_risk_one_always_gets_a_reason() {
    let w = World::new("risk");
    let h = w.h();
    w.publish(real("code-change"));
    let why = |risk: &str, has: bool| {
        let new = NewJob {
            opening: Opening::StartNow,
            ..code_change(risk)
        };
        let job = h.open_job(new).unwrap();
        w.drop_it(job);
        if !has {
            w.sql(&format!(
                "UPDATE jobs SET risk_why = NULL, version = version + 1 WHERE id = {job}"
            ));
        }
        let new = w.row(w.done(job).job);
        assert_eq!(new.job.facts["risk"], Value::Str(risk.to_string()));
        (job, new.risk_why)
    };
    assert_eq!(why("low", true).1.as_deref(), Some("只改一行字"));
    let (job, filled) = why("low", false);
    let want = format!("重新開啟 #{job}，風險沿用原工作");
    assert_eq!(filled, Some(want));
    assert_eq!(why("high", false).1, None);
}

/// 兩個分頁同時按：接回的，第二下是畫面過期；另開的，兩下回同一件。都只多（或只改）一次。
#[test]
fn two_presses_at_once_open_only_one() {
    let w = World::new("twice");
    let h = w.h();
    w.publish(snapshot_of(WALK, "做一件事"));
    let both = |job: JobId| {
        let seen = w.row(job).version;
        let gate = std::sync::Barrier::new(2);
        std::thread::scope(|s| {
            let go = || {
                let h = w.h();
                gate.wait();
                reopen(&h, job, seen)
            };
            let other = s.spawn(go);
            [go(), other.join().unwrap()]
        })
    };
    let fresh = h.open_job(walk_job("沒開始", true)).unwrap();
    w.drop_it(fresh);
    let got = both(fresh);
    assert_eq!(got.iter().filter(|r| r.is_ok()).count(), 1, "{got:?}");
    let stale = |r: &Result<_, StoreError>| matches!(r, Err(StoreError::Stale { .. }));
    assert_eq!(got.iter().filter(|r| stale(r)).count(), 1, "{got:?}");

    let began = h.open_job(started_walk_job("開始過", true)).unwrap();
    w.drop_it(began);
    // 從它開出來的別種工作（剩下的事開的小修這類）不算「先前另開的」。
    let other = NewJob {
        brief: Brief {
            came_from: Some(began),
            ..Brief::default()
        },
        ..walk_job("別種", true)
    };
    let other = h.open_job(other).unwrap();
    let all = count(&w.db);
    let ids = both(began).map(|r| match r {
        Ok(Reopening::Done(d)) => d.job,
        other => panic!("{other:?}"),
    });
    assert_eq!(ids[0], ids[1]);
    assert_ne!(ids[0], other);
    assert_eq!(count(&w.db), all + 1, "只多一件");
    // 另開的那件放棄了，就再開一件新的。
    w.drop_it(ids[0]);
    assert_ne!(w.done(began).job, ids[0]);
}

/// 在統籌工作底下的：統籌還管著就留在底下，並讓統籌的 AI 之後還會被叫起來看它結束；統籌結束了就從底下拿掉。
#[test]
fn the_lead_above_keeps_it_only_while_still_managing() {
    let w = World::new("lead");
    let h = w.h();
    let lead = h.open_job(started(LEAD, "首頁改版")).unwrap();
    let kids = [false, true].map(|editor| {
        let kid = h.open_job(walk_job("首頁加搜尋", true)).unwrap();
        w.attach(kid, lead, editor);
        w.drop_it(kid);
        (kid, editor)
    });
    // 統籌的 AI 看過「都結束了」。
    let ended: Vec<JobId> = kids.iter().map(|(k, _)| *k).collect();
    let seen = serde_json::to_string(&WakeSeen {
        ended: ended.iter().copied().collect(),
        all_done: true,
        ..WakeSeen::default()
    })
    .unwrap();
    w.sql(&format!(
        "UPDATE jobs SET state = json_set(state, '$.wake', json_object('entry', 1, 'seen', json('{seen}'), \
           'fails', 0, 'why', json('[]'), 'tried', json('{seen}'))), version = version + 1 WHERE id = {lead}"
    ));
    let (kid, _) = kids[0];
    let above = w.row(lead).version;
    let done = w.done(kid);
    assert_eq!(done.wrote, [(kid, done.version), (lead, above + 1)]);
    assert_eq!(w.row(kid).parent, Some((lead, 0)));
    let seen = w.row(lead).job.wake.seen;
    assert_eq!(
        seen.ended,
        [kids[1].0].into(),
        "它又在做了，不能算看過它結束"
    );
    assert!(!seen.all_done);
    // 編輯器裡的 AI 收進來的，接回後照樣記著是它收的：統籌先前的勾不能代過計畫。
    w.done(kids[1].0);
    for (kid, editor) in kids {
        let history = Reader::open(&w.db).unwrap().history(lead).unwrap();
        let last = history.iter().rev().find_map(|h| match &h.note {
            Note::ChildAttached { job, by_editor, .. } if *job == kid => Some(*by_editor),
            _ => None,
        });
        assert_eq!(last, Some(editor));
        w.drop_it(kid);
    }

    let run = w.row(lead).job.status.run().unwrap();
    send(&h, lead, Event::Approve { run }, Actor::Program).unwrap();
    assert_eq!(w.row(lead).job.status, Status::Done);
    let before = itself(&w.db, lead);
    w.done(kid);
    assert_eq!(w.row(kid).parent, None);
    assert_eq!(w.row(kid).batch, None);
    let note = Note::Reopened {
        to: Place::Undecided,
        from: None,
        left: Some(lead),
    };
    assert_eq!(last_note(&w.db, kid), note);
    assert_eq!(itself(&w.db, lead), before, "結束了的統籌不動");
}

/// 放棄的期間，它要等的那件改成（隔著別件）在等它：接回來會兩邊互相等，不收並寫出是哪幾件。
#[test]
fn coming_back_into_a_circle_is_refused() {
    let w = World::new("circle");
    let h = w.h();
    let last = h.open_job(walk_job("最後", true)).unwrap();
    let after = |id| NewJob {
        after: vec![id],
        ..walk_job("排著", true)
    };
    let job = h.open_job(after(last)).unwrap();
    let middle = h.open_job(after(job)).unwrap();
    w.drop_it(job);
    w.wait(last, middle);
    w.refused(job, true, &format!("工作 {middle} 等待工作 {job} 完成"));
}

/// 開好一件「時候沒到」的剩事、變成一件等著的小修。`more` 是同一份清單的另一件（留著來源才不會結束）。
fn waiting_fix(t: &mut T, more: bool) -> (JobId, JobId, i64) {
    let later = SaidLeftover {
        look_on: Some(date(NOW + 5 * 24 * 60 * leftovers_common::MINUTE)),
        ..item("改店名", "later")
    };
    let rest = more.then(|| item("要你選", "you"));
    let from = t.left([later].into_iter().chain(rest).collect());
    let opened = t.ticks(2);
    assert_eq!(opened.len(), 1);
    assert_eq!(t.status(opened[0]), Status::Pending);
    let all = t.reader().leftovers(from).unwrap();
    let mine = all.iter().find(|l| l.what == "改店名").unwrap();
    (from, opened[0], mine.id)
}

/// 照網頁〔放棄〕按：還沒動工的，那件剩事一起記成不用做。
fn give_up(t: &T, job: JobId) {
    give_up_saying(t, job, "先不做");
}

fn give_up_saying(t: &T, job: JobId, why: &str) {
    let all = json!({
        "format": 4, "button": "B23", "action": "place_drop", "job": job, "version": t.row(job).version,
        "check": null, "input": {"reason": why},
    });
    let (reply, _) = press::once(&t.db, &t.h, &all, t.now);
    assert_eq!(reply["ok"], true, "{reply}");
}

/// 剩事現在的（狀態, 變成哪件, 誰收的）。
fn left_at(t: &T, item: i64) -> (String, Option<JobId>, Option<String>) {
    let conn = Connection::open(&t.db).unwrap();
    let sql = "SELECT state, became_job, actor FROM leftovers WHERE id = ?1";
    conn.query_row(sql, [item], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))
        .unwrap()
}

/// 從剩下的事變來的：放棄時那件剩事記成不用做、或被拿回清單上，接回來都改回指到它，不會變兩份。
#[test]
fn the_leftover_it_came_from_points_back_to_it() {
    let mut t = t("reopen-leftover");
    let theirs = |job| ("job".to_string(), Some(job), Some("program".to_string()));
    let settle = |t: &T, item, how| {
        let act = SettleAct {
            item,
            how,
            said: None,
            by: By::Cli,
        };
        t.h.settle(act).unwrap();
    };
    let again = |t: &T, job| match reopen(&t.h, job, t.row(job).version).unwrap() {
        Reopening::Done(d) => d,
        Reopening::Refused(why) => panic!("{why}"),
    };

    // 來源已經結束：只有那一列改回來。
    let (from, job, item) = waiting_fix(&mut t, false);
    assert_eq!(t.status(from), Status::Done);
    give_up(&t, job);
    assert_eq!(left_at(&t, item).0, "dropped");
    assert_eq!(again(&t, job).job, job);
    assert_eq!(left_at(&t, item), theirs(job));

    // 不是在網頁放棄的：那件剩事一直指著它，不用動。
    drop_job(&t.h, job, "先不做", Actor::Program).unwrap();
    assert_eq!(left_at(&t, item), theirs(job));
    assert_eq!(again(&t, job).wrote.len(), 1);
    assert_eq!(left_at(&t, item), theirs(job));

    // 又被拿回清單上（來源還沒結束）：改回來之後，剩下的處理完來源就結束。
    let (from, job, item) = waiting_fix(&mut t, true);
    give_up(&t, job);
    let why = words("還是要做");
    let back = foreman::store::TakeBackAct {
        item,
        why,
        by: By::Web,
    };
    t.h.take_back(back).unwrap();
    assert_eq!(left_at(&t, item).0, "open");
    let wrote = again(&t, job).wrote;
    assert_eq!(wrote[1].0, from, "清單少一件，來源那件要通知");
    assert_eq!(left_at(&t, item), theirs(job));
    let rest = t.reader().leftovers(from).unwrap();
    let rest = rest.iter().find(|l| l.id != item).unwrap().id;
    let how = "看過了".to_string();
    settle(&t, rest, SettleHow::Done { how: words(&how) });
    assert_eq!(t.status(from), Status::Done);
}

/// 那件剩事已經被別的處理掉了（交給別件、做完、另外記成不用做）：不收、什麼都不寫。
#[test]
fn a_leftover_already_dealt_with_keeps_it_closed() {
    let mut t = t("reopen-taken");
    for (how, want) in [
        (None, "已交由工作"),
        (
            Some(SettleHow::Done {
                how: words("順手改了"),
            }),
            "已標記為完成：順手改了",
        ),
        (
            Some(SettleHow::Dropped {
                why: words("店要收了"),
            }),
            "已標記為不處理：店要收了",
        ),
    ] {
        let (_, job, item) = waiting_fix(&mut t, true);
        // 用指令放棄的：剩事還在清單上等人處理。
        drop_job(&t.h, job, "先不做", Actor::Program).unwrap();
        let id = t.busy_in("foreman");
        let act = SettleAct {
            item,
            how: how.unwrap_or(SettleHow::Job { id }),
            said: None,
            by: By::Cli,
        };
        t.h.settle(act).unwrap();
        let before = dump(&t.db);
        let got = reopen(&t.h, job, t.row(job).version).unwrap();
        let Reopening::Refused(why) = got else {
            panic!("不該開得回來");
        };
        assert!(why.contains(want), "{why}");
        assert_eq!(dump(&t.db), before);
    }
    // 交給的那件也放棄了：等於又沒人做，接得回來。
    let (_, job, item) = waiting_fix(&mut t, true);
    drop_job(&t.h, job, "先不做", Actor::Program).unwrap();
    let id = t.busy_in("foreman");
    let act = SettleAct {
        item,
        how: SettleHow::Job { id },
        said: None,
        by: By::Cli,
    };
    t.h.settle(act).unwrap();
    drop_job(&t.h, id, "也不做", Actor::Program).unwrap();
    let got = reopen(&t.h, job, t.row(job).version).unwrap();
    assert!(matches!(got, Reopening::Done(_)), "{got:?}");
    assert_eq!(left_at(&t, item).1, Some(job));
}

/// 接回時收尾正好在跑：巡查把收尾標成跳過、叫停收尾工人，工作照樣等著；按開始之後真的叫得到 AI。
#[test]
fn coming_back_while_the_cleanup_is_running() {
    let mut f = flow("reopen-tidy", |_| Answer::passed(json!({})));
    let new = NewJob {
        snapshot: snapshot_of(AI1, "做一件事"),
        given: Default::default(),
        ..walk_job("匯出待辦", true)
    };
    let job = f.h.open_job(new).unwrap();
    drop_job(&f.h, job, "先不做", Actor::Program).unwrap();
    let running = TidyWrite {
        job,
        state: TidyState::Running,
        detail: None,
        now: f.now(),
        pr_state: None,
        next_at: None,
        kept: None,
    };
    f.h.tidy(running).unwrap();
    let unit = f.sql("SELECT job_id FROM tidies WHERE state = 'running'");
    assert_eq!(unit, [job.to_string()]);
    let got = reopen(&f.h, job, f.row(job).version).unwrap();
    assert!(matches!(got, Reopening::Done(_)), "{got:?}");
    f.tick_after(1_000);
    assert_eq!(f.sql("SELECT state FROM tidies"), ["skipped"]);
    assert_eq!(f.status(job), Status::Pending);
    store_common::bring_in_and_start(&f.h, job);
    assert_eq!(f.until_it_stops(job), Status::Done);
    assert_eq!(status(&f.db, job), Status::Done);
}

/// 照指令放棄：那件剩事還指著它。
fn give_up_by_command(t: &T, job: JobId) {
    drop_job(&t.h, job, "先不做", Actor::Program).unwrap();
}

fn done(t: &T, job: JobId) -> Reopened {
    match reopen(&t.h, job, t.row(job).version).unwrap() {
        Reopening::Done(d) => d,
        Reopening::Refused(why) => panic!("{why}"),
    }
}

/// 自動開的小修做到停在〔開始〕那一關（開始過了，重新開啟會另開一件）。
fn begun_fix(t: &mut T) -> (JobId, JobId, i64) {
    let (from, job, item) = waiting_fix(t, true);
    t.tick_after(6 * 24 * 60 * leftovers_common::MINUTE);
    t.written(job);
    (from, job, item)
}

/// 開始過才放棄的另開一件：那件剩事改指到新的那件，清單上沒有第二份；連按兩下、另開的又放棄再開，都只有一件在做。
#[test]
fn the_leftover_moves_to_the_one_opened_again() {
    let theirs = |job| ("job".to_string(), Some(job), Some("program".to_string()));
    for (i, drop_it) in [give_up, give_up_by_command].into_iter().enumerate() {
        let mut t = t(&format!("reopen-copy-{i}"));
        let (from, job, item) = begun_fix(&mut t);
        let list = t.reader().leftovers(from).unwrap().len();
        drop_it(&t, job);
        let got = done(&t, job);
        let copy = got.job;
        assert_ne!(copy, job);
        assert_eq!(left_at(&t, item), theirs(copy));
        assert_eq!(t.reader().leftovers(from).unwrap().len(), list);
        let told: Vec<JobId> = got.wrote.iter().map(|(job, _)| *job).collect();
        assert_eq!(told, [copy, from], "清單變了，來源那件要通知");
        assert_eq!(done(&t, job).job, copy, "再按一次還是那件");

        // 另開的還沒開始就放棄，原因跟原本那件不同：從原本那件照樣開得回來，剩事跟著走。
        give_up_saying(&t, copy, "改天再說");
        assert_eq!(left_at(&t, item).0, "dropped");
        let again = done(&t, job).job;
        assert!(again != job && again != copy);
        assert_eq!(left_at(&t, item), theirs(again));

        // 從另開的那件再開也一樣，還是記成程式收的（之後才會自己換日子）。
        give_up_saying(&t, again, "再等等");
        assert_eq!(done(&t, again).job, again);
        assert_eq!(left_at(&t, item), theirs(again));

        // 新的那件開始做了：同一件事不再多一件。
        move_to(&t.h, again, Move::Start, Actor::Program).unwrap();
        let before = dump(&t.db);
        let got = reopen(&t.h, job, t.row(job).version).unwrap();
        let want = format!("已交由工作 {again} 處理");
        assert!(
            matches!(&got, Reopening::Refused(why) if why.contains(&want)),
            "{got:?}"
        );
        assert_eq!(dump(&t.db), before);
    }
}

/// 以前另開時不改指，舊資料裡剩事還指著放棄的那件：從另開的那件再開，一樣改指到新的。
#[test]
fn a_leftover_left_on_the_dropped_one_moves_too() {
    let mut t = t("reopen-copy-old");
    let (_, job, item) = begun_fix(&mut t);
    give_up_by_command(&t, job);
    let copy = done(&t, job).job;
    let conn = Connection::open(&t.db).unwrap();
    let sql = "UPDATE leftovers SET became_job = ?1 WHERE id = ?2";
    assert_eq!(conn.execute(sql, [job, item]).unwrap(), 1);
    move_to(&t.h, copy, Move::Start, Actor::Program).unwrap();
    give_up(&t, copy);
    let again = done(&t, copy).job;
    assert_ne!(again, copy);
    assert_eq!(left_at(&t, item).1, Some(again));
}

/// 好幾件剩事都交給它的一次全部改指，誰收的照各自原本的；來源因此沒有剩的就結束。做完的重新開啟，剩事不動。
#[test]
fn every_leftover_it_was_doing_moves_and_keeps_who_settled_it() {
    let mut t = t("reopen-copy-many");
    let (from, job, item) = begun_fix(&mut t);
    let rest = t.reader().leftovers(from).unwrap();
    let mine = rest.iter().find(|l| l.id != item).unwrap().id;
    let act = SettleAct {
        item: mine,
        how: SettleHow::Job { id: job },
        said: None,
        by: By::Cli,
    };
    t.h.settle(act).unwrap();
    give_up_by_command(&t, job);
    let copy = done(&t, job).job;
    let at = |item| {
        let (_, job, who) = left_at(&t, item);
        (job, who.unwrap())
    };
    assert_eq!(at(item), (Some(copy), "program".to_string()));
    assert_eq!(at(mine), (Some(copy), "cli".to_string()));

    // 還有別件指著它，但它原本那件已經交給別件在做：不另開，不然同一件事兩份。
    let mut t = self::t("reopen-copy-elsewhere");
    let (from, job, item) = begun_fix(&mut t);
    let settle = |t: &T, item, id| {
        let act = SettleAct {
            item,
            how: SettleHow::Job { id },
            said: None,
            by: By::Cli,
        };
        t.h.settle(act).unwrap();
    };
    let rest = t.reader().leftovers(from).unwrap();
    settle(&t, rest.iter().find(|l| l.id != item).unwrap().id, job);
    give_up_by_command(&t, job);
    let other = t.busy_in("foreman");
    settle(&t, item, other);
    let before = dump(&t.db);
    let got = reopen(&t.h, job, t.row(job).version).unwrap();
    let want = format!("已交由工作 {other} 處理");
    assert!(
        matches!(&got, Reopening::Refused(why) if why.contains(&want)),
        "{got:?}"
    );
    assert_eq!(dump(&t.db), before);

    let mut t = self::t("reopen-copy-done");
    let (_, job, item) = begun_fix(&mut t);
    t.start(job);
    let run = t.status(job).run().unwrap();
    t.give(job, run, &[]);
    assert_eq!(t.status(job), Status::Done);
    let copy = done(&t, job).job;
    assert_ne!(copy, job);
    assert_eq!(left_at(&t, item).1, Some(job), "做過的那件事不再列出來");
    // 另開的那件開始過又放棄：再開一件，那件事還是算原本做完的那件。
    move_to(&t.h, copy, Move::Start, Actor::Program).unwrap();
    give_up(&t, copy);
    assert_ne!(done(&t, copy).job, copy);
    assert_eq!(left_at(&t, item).1, Some(job));
}
