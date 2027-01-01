//! 工作的截止日（`store/due.rs`）與整包裡「後面幾件在等它」（`store/snap.rs` 的 `BEHIND`）。
//!
//! 邊界：真的在暫存資料夾開資料檔、起寫入的執行緒，時間用假的時鐘（台北 2026-12-28 13:00）。
//! 做完、放棄都走正式流程；等待那兩張表有幾種情況正式流程造不出來（已經在跑的等待者、AI 問題目時選了等另一件），
//! 直接寫那一列，去處與狀態一律走正式流程，不直接改 `jobs`：只看去處的錯寫法會被做完那件抓到。
#![allow(clippy::unwrap_used, clippy::expect_used)]

mod engine_common;
mod store_common;

use engine_common::{AI1, FakeClock, started};
use foreman::store::read::Reader;
use foreman::store::writer::Writer;
use foreman::store::{
    Actor, DueAct, DueSet, JobId, Millis, Move, Opening, Shelf, StoreError, WaitOn, WaitWrite,
    Words,
};
use foreman_core::decide::Refusal;
use rusqlite::Connection;
use std::path::PathBuf;
use store_common::{drop_job, move_to, passed, readable, send, temp_dir};

/// 台北 2026-12-28 13:00。
const T0: Millis = 1_798_434_000_000;

struct T {
    db: PathBuf,
    clock: FakeClock,
    w: Writer,
}

impl T {
    fn new(name: &str) -> T {
        let db = temp_dir(name).join("foreman.db");
        let clock = FakeClock::new(T0);
        let w = Writer::open(&db, clock.clock()).unwrap();
        T { db, clock, w }
    }

    /// 開好直接開始跑（一格 AI）。
    fn running(&self, title: &str) -> JobId {
        self.w.handle().open_job(started(AI1, title)).unwrap()
    }

    /// 還沒決定要不要做、要等 `after` 的。
    fn undecided(&self, title: &str, after: &[JobId]) -> JobId {
        let mut new = started(AI1, title);
        new.opening = Opening::Undecided;
        new.after = after.to_vec();
        self.w.handle().open_job(new).unwrap()
    }

    /// 放本週、按過開始、要等 `after` 的：`after` 沒結束前一直是還沒開始。
    fn pending_this_week(&self, title: &str, after: &[JobId]) -> JobId {
        let mut new = started(AI1, title);
        new.after = after.to_vec();
        self.w.handle().open_job(new).unwrap()
    }

    /// 用正式流程做完：AI 交了、這格過。
    fn finish(&self, job: JobId) {
        let run = self.row(job).job.status.run().unwrap();
        send(&self.w.handle(), job, passed(run, None), Actor::Program).unwrap();
    }

    fn row(&self, job: JobId) -> foreman::store::JobRow {
        let read = Reader::open(&self.db).unwrap().job(job).unwrap().unwrap();
        readable(read).row
    }

    fn set(&self, job: JobId, due: Option<&str>) -> Result<DueSet, StoreError> {
        let seen = self.row(job).version;
        self.set_seen(job, due, seen)
    }

    fn set_seen(&self, job: JobId, due: Option<&str>, seen: i64) -> Result<DueSet, StoreError> {
        self.w.handle().set_due(DueAct {
            job,
            due: due.map(str::to_string),
            why: Words::new("1/8 Mac 要到手").unwrap(),
            seen,
            editor: false,
        })
    }

    fn conn(&self) -> Connection {
        Connection::open(&self.db).unwrap()
    }

    /// 那件的（版本號, 最後有動靜）。
    fn stamp(&self, job: JobId) -> (i64, Millis) {
        let sql = "SELECT version, updated_at FROM jobs WHERE id = ?1";
        self.conn()
            .query_row(sql, [job], |r| Ok((r.get(0)?, r.get(1)?)))
            .unwrap()
    }

    fn rows(&self) -> i64 {
        let sql = "SELECT count(*) FROM dues";
        self.conn().query_row(sql, [], |r| r.get(0)).unwrap()
    }

    fn due(&self, job: JobId) -> Option<String> {
        self.side(job).due
    }

    fn behind(&self, job: JobId) -> u32 {
        self.side(job).behind
    }

    fn side(&self, job: JobId) -> foreman::store::snap::Side {
        let reader = Reader::open(&self.db).unwrap();
        let mut all = reader.one_read(|s| s.sides(&[job], T0)).unwrap();
        all.remove(&job).unwrap()
    }

    /// 開工作時寫的「要等誰」那一列：正式流程只在開工作時寫，之後狀態怎麼走都留著。
    fn job_wait(&self, waiter: JobId, on: JobId) {
        let sql = "INSERT INTO job_waits (job_id, waits_for) VALUES (?1, ?2)";
        self.conn().execute(sql, [waiter, on]).unwrap();
    }

    /// 面板或 AI 的題目選的「等另一件」那一列。
    fn panel_wait(&self, waiter: JobId, on: JobId) {
        let sql = "INSERT INTO waits (job_id, kind, on_job, set_by, at) VALUES (?1, 'job', ?2, 'you', ?3)";
        self.conn()
            .execute(sql, rusqlite::params![waiter, on, T0])
            .unwrap();
    }
}

fn refused_why(e: StoreError) -> String {
    match e {
        StoreError::DueRefused { why, .. } => why,
        other => panic!("應該是 DueRefused，收到 {other:?}"),
    }
}

/// 填、改、拿掉：最新那列算數，回原本是哪天；版本號與最後有動靜都不變。
/// 改成走 `checked`（跟改目標一樣加版本號）時，版本號那句會紅。
#[test]
fn set_change_clear_and_the_job_itself_does_not_move() {
    let t = T::new("due-set");
    let job = t.running("趕 1/8");
    let before = t.stamp(job);
    t.clock.set(T0 + 60_000);
    let set = t.set(job, Some("2027-01-08")).unwrap();
    assert_eq!(set.was, None);
    assert_eq!(set.version, before.0);
    assert_eq!(t.due(job).as_deref(), Some("2027-01-08"));
    let set = t.set(job, Some("2026-12-28")).unwrap();
    assert_eq!(set.was.as_deref(), Some("2027-01-08"), "今天也收");
    let set = t.set(job, None).unwrap();
    assert_eq!(set.was.as_deref(), Some("2026-12-28"));
    assert_eq!(t.due(job), None, "拿掉之後沒有截止日");
    assert_eq!(t.rows(), 3, "每改一次一列");
    assert_eq!(
        t.stamp(job),
        before,
        "改截止日不加版本號、不換最後有動靜的時間"
    );
    let reader = Reader::open(&t.db).unwrap();
    assert_eq!(reader.due_of(job).unwrap(), None);
    t.set(job, Some("2027-01-08")).unwrap();
    let row = Reader::open(&t.db).unwrap().due_of(job).unwrap().unwrap();
    assert_eq!(
        (row.due.as_str(), row.why.as_deref(), row.editor),
        ("2027-01-08", Some("1/8 Mac 要到手"), false)
    );
}

/// 擋：不存在的、做完的、放棄的、版本號對不上、沒有那一天、昨天、寫法不對、跟現在一樣；擋下後一列都沒多。
#[test]
fn refusals_write_nothing() {
    let t = T::new("due-refuse");
    let job = t.running("趕 1/8");
    t.set(job, Some("2027-01-08")).unwrap();
    let done = t.running("做完的");
    t.finish(done);
    let dropped = t.running("放棄的");
    drop_job(&t.w.handle(), dropped, "不做了", Actor::Program).unwrap();
    let rows = t.rows();
    assert!(matches!(
        t.set_seen(999, Some("2027-01-08"), 1),
        Err(StoreError::NoSuchJob(999))
    ));
    for finished in [done, dropped] {
        assert_eq!(
            t.set(finished, Some("2027-01-08")),
            Err(StoreError::Refused(Refusal::Finished))
        );
    }
    let seen = t.row(job).version;
    assert!(matches!(
        t.set_seen(job, Some("2027-01-09"), seen - 1),
        Err(StoreError::Stale { .. })
    ));
    let cases = [
        (Some("2027-02-30"), "2027-02-30 這天不存在"),
        (Some("2026-12-27"), "2026-12-27 已經過了，年份打錯了嗎"),
        (
            Some("2027-1-8"),
            "看不懂「2027-1-8」，日期寫成 2027-01-08 這樣",
        ),
        (Some("明天"), "看不懂「明天」，日期寫成 2027-01-08 這樣"),
        (Some("2027-01-08"), "截止日本來就是 2027-01-08"),
    ];
    for (due, want) in cases {
        assert_eq!(refused_why(t.set(job, due).unwrap_err()), want);
    }
    let bare = t.running("沒填過");
    assert_eq!(
        refused_why(t.set(bare, None).unwrap_err()),
        "本來就沒有截止日"
    );
    assert_eq!(t.rows(), rows, "擋下的一列都沒寫");
}

/// 過了半夜（台北）昨天就不收：比的是台北日期，不是世界標準時間。
#[test]
fn yesterday_is_taipei_yesterday() {
    let t = T::new("due-midnight");
    let job = t.running("趕");
    // 台北 12-28 23:59，世界標準時間還是 12-28 15:59。
    t.clock.set(T0 + 10 * 3_600_000 + 59 * 60_000);
    t.set(job, Some("2026-12-28")).unwrap();
    // 台北 12-29 00:01，世界標準時間還是 12-28 16:01：12-28 已經過了。
    t.clock.set(T0 + 11 * 3_600_000 + 60_000);
    let why = refused_why(t.set(job, Some("2026-12-28")).unwrap_err());
    assert!(why.contains("已經過了"), "{why}");
}

/// 開工作時就填：開出來直接有；日期不對整件不開。
#[test]
fn open_with_a_due() {
    let t = T::new("due-open");
    let mut new = started(AI1, "開就有");
    new.brief.due = Some("2027-01-08".to_string());
    let job = t.w.handle().open_job(new).unwrap();
    assert_eq!(t.due(job).as_deref(), Some("2027-01-08"));
    let row = Reader::open(&t.db).unwrap().due_of(job).unwrap().unwrap();
    assert_eq!(
        (row.why, row.editor),
        (None, false),
        "開工作時填的：原因空著、記本人"
    );
    let count = || -> i64 {
        t.conn()
            .query_row("SELECT count(*) FROM jobs", [], |r| r.get(0))
            .unwrap()
    };
    let jobs = count();
    for bad in ["2027-02-30", "2026-12-01"] {
        let mut new = started(AI1, "日期不對");
        new.brief.due = Some(bad.to_string());
        let e = t.w.handle().open_job(new).unwrap_err();
        assert!(
            matches!(&e, StoreError::BadGiven(why) if why.starts_with(bad)),
            "{e:?}"
        );
    }
    assert_eq!(count(), jobs, "日期不對整件不開");
    assert_eq!(t.rows(), 1);
}

/// 後面幾件：兩種等法都算、同一件兩種都設算一；做完（去處還在本週）、放棄、開工作寫的要等誰但已經開始跑、
/// 還沒決定、以後再做、條件已經到了的都不算；面板設的等另一件，等待者在跑也算。
/// 拿掉 `BEHIND` 任何一條件都有一句會紅。
#[test]
fn behind_counts_only_jobs_really_waiting() {
    let t = T::new("due-behind");
    let target = t.running("被等的");
    assert_eq!(t.behind(target), 0);

    // 要算的：開工作時寫的要等誰、還沒開始（本週、按過開始）。
    let a = t.pending_this_week("等它 A", &[target]);
    assert_eq!(t.behind(target), 1);
    // 同一件再用面板設一次：只算一次（拿掉 UNION 的去重會變 2）。
    t.panel_wait(a, target);
    assert_eq!(t.behind(target), 1, "同一件兩種都設只算一次");
    // 面板設的等另一件（走正式流程，會被移到暫停）：暫停的照樣算。
    let b = t.running("等它 B");
    let seen = t.row(b).version;
    t.w.handle()
        .wait(WaitWrite::Set {
            job: b,
            seen,
            on: WaitOn::Job(target),
        })
        .unwrap();
    assert_eq!(t.behind(target), 2, "面板設的等另一件、暫停的也算");
    // 面板設的、等待者狀態在跑（AI 問題目時選了等另一件）：算。
    let c = t.running("等它 C");
    t.panel_wait(c, target);
    assert_eq!(t.behind(target), 3, "面板設的等另一件，等待者在跑也算");

    // 不算的：
    // 開工作時寫的要等誰、等待者已經開始跑。
    let d = t.running("已經在跑");
    t.job_wait(d, target);
    // 用正式流程做完的：去處還在本週，只看去處的寫法會算進去。
    let e = t.running("做完的");
    t.finish(e);
    assert_eq!(t.row(e).place, foreman_core::place::Place::ThisWeek);
    t.panel_wait(e, target);
    let e2 = t.running("做完的 2");
    t.finish(e2);
    t.job_wait(e2, target);
    // 放棄的。
    let f = t.running("放棄的");
    drop_job(&t.w.handle(), f, "不做了", Actor::Program).unwrap();
    t.panel_wait(f, target);
    // 還沒決定要不要做的（開工作時寫的要等誰），與以後再做的（面板設的等另一件）。
    t.undecided("還沒決定", &[target]);
    let g = t.undecided("以後再做", &[]);
    move_to(&t.w.handle(), g, Move::To(Shelf::Later), Actor::Program).unwrap();
    t.panel_wait(g, target);
    // 條件已經到了（`met_at` 有值）。
    let h = t.running("條件到了");
    t.panel_wait(h, target);
    t.conn()
        .execute("UPDATE waits SET met_at = ?2 WHERE job_id = ?1", [h, T0])
        .unwrap();
    assert_eq!(t.behind(target), 3, "不該算的一件都沒算進去");
    assert_eq!(t.behind(a), 0, "沒人等的是 0");
}

/// 整包用的 `Side` 拿到截止日與後面幾件；卡片 JSON 照它給，在 `web_data.rs` 驗。
#[test]
fn card_carries_due_and_behind() {
    let t = T::new("due-card");
    let target = t.running("被等的");
    t.pending_this_week("等它", &[target]);
    t.set(target, Some("2027-01-08")).unwrap();
    let side = t.side(target);
    assert_eq!((side.due.as_deref(), side.behind), (Some("2027-01-08"), 1));
}
