//! 看 AI 有沒有卡住的標準準不準（`store/stall.rs` 的 `talk`、`note_miss`）：同一種訊號滿 3 件不同的執行看完都說沒卡住，
//! 頁頂開一則提醒找使用者談要不要放寬；開著又多一件就同一則多列；按〔全部看過〕收掉後從 0 重新數。
//! 使用者親手把有人看的 AI 格子移出本週或放棄、做了 15 分鐘以上、沒被判過卡住，同一筆記一筆「可能漏抓」，列進那則提醒。
//!
//! 邊界：真的資料檔與寫入的執行緒、假的時鐘。看完的列直接走寫入（`StallWrite`），不起查的 AI、不經巡查；
//! 交給工人那一刻由測試把那筆要做的事標做完。
//! 保護不到：換回舊版（收尾也是放棄，但歷史沒有放棄那筆；要先發布兩版步驟表才換得了版，靠 `note_miss` 只認放棄那筆）；
//! 拿到編輯器改（要有寫程式那格、進過那格，這套假的演不出來；跟標成在等外面的事同一道擋，那種有演）；
//! 讀步驟表時資料檔本身出錯要往上回那道（讓同一筆交易裡只有那一句查詢出錯演不出來：把表改名，放棄在別處就先失敗了）。
#![allow(clippy::unwrap_used, clippy::expect_used)]

mod engine_common;
mod store_common;

use engine_common::{AI1, FakeClock, NO_CODE1, at, started};
use foreman::store::read::Reader;
use foreman::store::stall::{
    FINE_MAX, HOW, Key, Miss, Ring, StallWrite, State, TALK_MAX, talk_raw,
};
use foreman::store::writer::{Handle, Writer};
use foreman::store::{
    Actor, By, JobId, MarkAct, Millis, Move, Project, Read, Shelf, StoreError, WaitOn, WaitWrite,
    Words,
};
use foreman::worker::stall::Look;
use foreman_core::decide::Event;
use rusqlite::Connection;
use std::path::PathBuf;
use store_common::{move_to, send, snapshot_of, temp_dir};

const MIN: Millis = 60_000;

struct Bench {
    db: PathBuf,
    _writer: Writer,
    h: Handle,
    clock: FakeClock,
    t: Millis,
    /// 每列要不同的第幾回，照寫的順序發。
    mark: Millis,
}

fn bench(name: &str) -> Bench {
    let dir = temp_dir(&format!("stall-talk-{name}"));
    let db = dir.join("foreman.db");
    let clock = FakeClock::new(at(0));
    let writer = Writer::open(&db, clock.clock()).unwrap();
    let h = writer.handle();
    let p = Project {
        name: "foreman".to_string(),
        path: "/srv/repo".to_string(),
        remote: None,
        branch: "main".to_string(),
        checks: None,
        pick: None,
        ui_paths: None,
        lessons: None,
        pr_title: None,
        keep_running: None,
        only_you: None,
        merge_behind: false,
    };
    h.set_project(p, By::Program).unwrap();
    Bench {
        db,
        _writer: writer,
        h,
        clock,
        t: at(0),
        mark: 0,
    }
}

/// 頁頂那則（訊號種類, 原文, 開始時間, 收掉的時間），照開的先後。
type Alert = (String, String, Millis, Option<Millis>);

impl Bench {
    fn after(&mut self, gap: Millis) {
        self.t += gap;
        self.clock.set(self.t);
    }

    /// 開一件照 `table` 走、正在跑第一格的工作，標交給工人了（時刻是現在）。
    fn handed(&self, table: &str) -> JobId {
        let mut new = started(table, "在跑的那件");
        new.snapshot = snapshot_of(table, "做一件事");
        let job = self.h.open_job(new).unwrap();
        self.sql(&format!(
            "UPDATE effects SET done_at = {} WHERE job_id = {job} AND done_at IS NULL",
            self.t
        ));
        job
    }

    /// 開一件 AI 格子的工作，交給工人已經 `ago`。
    fn handed_ago(&self, ago: Millis) -> JobId {
        let job = self.handed(AI1);
        self.sql(&format!(
            "UPDATE effects SET done_at = {} WHERE job_id = {job}",
            self.t - ago
        ));
        job
    }

    /// 第 `run` 次執行的 `ring` 響一次、走到 `state`、判 `look`（時刻是現在）。
    fn looked(&mut self, job: JobId, run: u64, ring: Ring, state: State, look: Option<Look>) {
        self.mark += 1;
        let key = Key {
            job,
            run,
            ring,
            mark: self.mark,
        };
        let now = self.t;
        assert!(
            (self.h)
                .stall(StallWrite::Queue {
                    key,
                    now,
                    detail: None
                })
                .unwrap()
        );
        let set = |state| StallWrite::Set {
            key,
            state,
            look,
            found: None,
            advice: None,
            why: None,
            no_fault: false,
            now,
        };
        assert!(self.h.stall(set(State::Running)).unwrap());
        assert!(self.h.stall(set(state)).unwrap());
    }

    /// 一件新工作的第一次執行看完說沒卡住；回那件的編號。
    fn fine(&mut self, ring: Ring) -> JobId {
        let job = self.handed(AI1);
        self.looked(job, 1, ring, State::Done, Some(Look::Fine));
        job
    }

    fn version(&self, job: JobId) -> i64 {
        match Reader::open(&self.db).unwrap().job(job).unwrap().unwrap() {
            Read::Ok(r) => r.row.version,
            Read::Unreadable(u) => u.version,
        }
    }

    /// 你在網頁上把它移出本週。
    fn move_out(&self, job: JobId) {
        let seen = self.version(job);
        move_to(&self.h, job, Move::To(Shelf::Later), Actor::Web { seen }).unwrap();
    }

    /// 你在網頁上放棄它。
    fn drop_it(&self, job: JobId) {
        let seen = self.version(job);
        let reason = Words::new("不做了").unwrap();
        move_to(&self.h, job, Move::Drop { reason }, Actor::Web { seen }).unwrap();
    }

    fn seen_all(&mut self) {
        self.after(MIN);
        let now = self.t;
        self.h.mark(MarkAct::SeenAll { now }).unwrap();
        self.after(MIN);
    }

    fn alerts(&self) -> Vec<Alert> {
        let conn = Connection::open(&self.db).unwrap();
        let mut stmt = conn
            .prepare(
                "SELECT subject, raw, since, cleared_at FROM alerts WHERE kind = 'stall_fine' ORDER BY id",
            )
            .unwrap();
        stmt.query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)))
            .unwrap()
            .collect::<Result<_, _>>()
            .unwrap()
    }

    fn open_alerts(&self) -> Vec<Alert> {
        (self.alerts().into_iter())
            .filter(|a| a.3.is_none())
            .collect()
    }

    /// 可能漏抓的（工作, 執行, 怎麼停的, 做了多久, 多久沒動作）。
    fn misses(&self) -> Vec<(JobId, i64, String, Millis, Millis)> {
        let conn = Connection::open(&self.db).unwrap();
        let mut stmt = conn
            .prepare("SELECT job_id, run, how, worked_ms, quiet_ms FROM stall_misses ORDER BY at, job_id")
            .unwrap();
        stmt.query_map([], |r| {
            Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?))
        })
        .unwrap()
        .collect::<Result<_, _>>()
        .unwrap()
    }

    fn sql(&self, sql: &str) {
        Connection::open(&self.db)
            .unwrap()
            .execute_batch(sql)
            .unwrap();
    }
}

/// 原文裡的工作編號都在、順序照給的。
fn lists(raw: &str, jobs: &[JobId]) -> bool {
    let mut rest = raw;
    for job in jobs {
        let tag = format!("#{job}");
        match rest.find(&tag) {
            Some(i) => rest = &rest[i + tag.len()..],
            None => return false,
        }
    }
    true
}

/// 兩件看完說沒卡住不開；第 3 件開一則，`subject` 是訊號種類、原文有 3 件的編號、開始時間是第 3 件看完那一刻。
/// 拿掉滿 `FINE_MAX` 件的判斷會紅。
#[test]
fn third_fine_opens_one_alert() {
    let mut b = bench("third");
    let a = b.fine(Ring::Quiet);
    b.after(MIN);
    let c = b.fine(Ring::Quiet);
    assert!(b.alerts().is_empty(), "兩件就開了");
    b.after(MIN);
    let d = b.fine(Ring::Quiet);
    let got = b.alerts();
    assert_eq!(got.len(), 1, "{got:?}");
    let (subject, raw, since, cleared) = &got[0];
    assert_eq!(subject, "quiet");
    assert_eq!((*since, *cleared), (b.t, None));
    assert!(lists(raw, &[a, c, d]), "{raw}");
    assert!(
        raw.starts_with("「15 分鐘內無新動作」已觸發 3 件，皆判定未卡住"),
        "{raw}"
    );
    assert!(!raw.contains("遺漏"), "沒有漏抓卻寫了：{raw}");
    assert_eq!(FINE_MAX, 3);
}

/// 同一次執行看了 3 次都說沒卡住只算一件：不開。改成照列數算會紅。
#[test]
fn one_run_looked_thrice_counts_once() {
    let mut b = bench("one-run");
    let job = b.handed(AI1);
    for _ in 0..3 {
        b.after(MIN);
        b.looked(job, 1, Ring::Long, State::Done, Some(Look::Fine));
    }
    assert!(b.alerts().is_empty(), "{:?}", b.alerts());
}

/// 三種訊號各數各的：`quiet` 兩件加 `long` 一件不開。拿掉訊號種類的條件會紅。
#[test]
fn rings_are_counted_apart() {
    let mut b = bench("apart");
    b.fine(Ring::Quiet);
    b.fine(Ring::Quiet);
    b.fine(Ring::Long);
    assert!(b.alerts().is_empty(), "{:?}", b.alerts());
}

/// 只數看完、說沒卡住的：卡住了、看不出來，沒看成、不用看了、滿 3 次（就算判斷欄寫了沒卡住）都不算。
/// 拿掉判斷或狀態的條件會紅。
#[test]
fn only_done_and_fine_counts() {
    let mut b = bench("only-fine");
    for look in [Look::Stuck, Look::Unsure] {
        let job = b.handed(AI1);
        b.looked(job, 1, Ring::Quiet, State::Done, Some(look));
    }
    for state in [State::GaveUp, State::Skipped] {
        let job = b.handed(AI1);
        b.looked(job, 1, Ring::Quiet, state, Some(Look::Fine));
    }
    let capped = b.handed(AI1);
    b.sql(&format!(
        "INSERT INTO stall_checks (job_id, run, ring, mark, state, look, at, ended_at) \
         VALUES ({capped}, 1, 'quiet', 999, 'capped', 'fine', {t}, {t})",
        t = b.t
    ));
    b.fine(Ring::Quiet);
    b.fine(Ring::Quiet);
    assert!(b.alerts().is_empty(), "{:?}", b.alerts());
}

/// 開著又多一件：還是同一則、開始時間不變、原文 4 件。另一種同時滿 3 件是另一則。
#[test]
fn an_open_alert_grows_and_rings_get_their_own() {
    let mut b = bench("grows");
    let jobs: Vec<JobId> = (0..3).map(|_| b.fine(Ring::Quiet)).collect();
    let since = b.t;
    b.after(5 * MIN);
    let fourth = b.fine(Ring::Quiet);
    let got = b.open_alerts();
    assert_eq!(got.len(), 1, "{got:?}");
    assert_eq!(got[0].2, since, "開始時間歸零了");
    assert!(got[0].1.contains("已觸發 4 件"), "{}", got[0].1);
    assert!(
        lists(&got[0].1, &[jobs[0], jobs[1], jobs[2], fourth]),
        "{}",
        got[0].1
    );

    for _ in 0..3 {
        b.fine(Ring::Repeat);
    }
    let subjects: Vec<String> = b.open_alerts().into_iter().map(|a| a.0).collect();
    assert_eq!(subjects, ["quiet", "repeat"]);
}

/// 按〔全部看過〕收掉後再兩件不開；第 3 件開新的一則，只列收掉之後的 3 件。
#[test]
fn seen_all_starts_the_count_over() {
    let mut b = bench("seen-all");
    let old: Vec<JobId> = (0..3).map(|_| b.fine(Ring::Quiet)).collect();
    b.seen_all();
    assert!(b.open_alerts().is_empty(), "沒收掉");
    let new: Vec<JobId> = (0..2).map(|_| b.fine(Ring::Quiet)).collect();
    assert!(b.open_alerts().is_empty(), "收掉之前的也算進去了");
    let third = b.fine(Ring::Quiet);
    let got = b.open_alerts();
    assert_eq!(got.len(), 1, "{got:?}");
    let raw = &got[0].1;
    assert!(
        raw.contains("已觸發 3 件") && lists(raw, &[new[0], new[1], third]),
        "{raw}"
    );
    assert!(
        old.iter()
            .all(|j| !raw.contains(&format!("#{j}、")) && !raw.ends_with(&format!("#{j}"))),
        "{raw}"
    );
    assert_eq!(b.alerts().len(), 2, "收掉的那則要留著");
}

/// 原文（純函式）：三種訊號第一句（到「？」）都在 40 字內；最壞的假資料整則不超過 `TALK_MAX`；
/// 多了寫「等 N 件」；同一件的幾次併成一項，照最後一次排。
#[test]
fn talk_raw_fits() {
    let big: Vec<JobId> = (0..9).map(|i| 9_999_000 + i).collect();
    let misses: Vec<Miss> = (0..9)
        .map(|i| Miss {
            job: 8_888_000 + i,
            how: HOW[usize::try_from(i % 2).unwrap()].to_string(),
            worked_ms: 999 * MIN,
        })
        .collect();
    let many: Vec<JobId> = (0..999).collect();
    for ring in Ring::ALL {
        let raw = talk_raw(ring, &many, &[]);
        let head: String = raw.chars().take_while(|c| *c != '？').collect();
        assert!(
            head.chars().count() < 40,
            "{ring:?} 第一句（連問號）超過 40 字：{head}"
        );
        let raw = talk_raw(ring, &big, &misses);
        assert!(
            raw.chars().count() <= TALK_MAX,
            "{} 字：{raw}",
            raw.chars().count()
        );
        assert!(raw.contains("等 9 件"), "{raw}");
        assert!(!raw.contains('\n'), "{raw}");
    }
    assert!(talk_raw(Ring::Repeat, &big, &[]).starts_with("「相同動作重複 6 次」"));
    assert!(talk_raw(Ring::Long, &big, &[]).starts_with("「每執行滿 90 分鐘」"));
    let raw = talk_raw(Ring::Quiet, &[7, 7, 8], &[]);
    assert!(raw.contains("工作 #7（2 次）、#8。"), "{raw}");
    // 最新一件是很早也誤判過的 #1：照最後一次排，列最新幾項時 #1 不會被擠掉。
    let raw = talk_raw(Ring::Quiet, &[1, 2, 3, 4, 5, 6, 1], &[]);
    assert!(raw.contains("#6、#1（2 次）等 7 件"), "{raw}");
    let one = Miss {
        job: 80,
        how: "halted".to_string(),
        worked_ms: 47 * MIN + 30_000,
    };
    let raw = talk_raw(Ring::Quiet, &[75, 81, 88], &[one]);
    assert!(
        raw.contains("同一時段可能遺漏 1 件：#80（已執行 47 分鐘，已移出本週）"),
        "{raw}"
    );
}

/// 你把交給工人 20 分鐘的 AI 格子移出本週：記一筆，做了多久、多久沒動作對；之後滿 3 件開的提醒列出它；
/// 提醒開著時放棄另一件，當場多列、開始時間不變。拿掉 `note_miss` 會紅。
#[test]
fn a_hand_stop_is_noted_and_listed() {
    let mut b = bench("miss");
    let halted = b.handed_ago(20 * MIN);
    b.sql(&format!(
        "UPDATE runs SET last_output_at = {} WHERE job_id = {halted}",
        b.t - 4 * MIN
    ));
    b.move_out(halted);
    assert_eq!(
        b.misses(),
        [(halted, 1, "halted".to_string(), 20 * MIN, 4 * MIN)]
    );
    b.after(MIN);
    for _ in 0..3 {
        b.fine(Ring::Quiet);
    }
    let got = b.open_alerts();
    let since = got[0].2;
    assert!(
        got[0].1.contains(&format!(
            "可能遺漏 1 件：#{halted}（已執行 20 分鐘，已移出本週）"
        )),
        "{}",
        got[0].1
    );

    b.after(MIN);
    let dropped = b.handed_ago(30 * MIN);
    b.drop_it(dropped);
    let last = b.misses().pop().unwrap();
    assert_eq!(
        (last.0, last.3, last.4),
        (dropped, 30 * MIN, 30 * MIN),
        "沒有動作時從交給工人算"
    );
    let got = b.open_alerts();
    assert_eq!(got.len(), 1, "{got:?}");
    assert_eq!(got[0].2, since, "開始時間歸零了");
    assert!(got[0].1.contains(&format!("可能遺漏 2 件：#{halted}（已執行 20 分鐘，已移出本週）、#{dropped}（已執行 30 分鐘，已放棄）")), "{}", got[0].1);
}

/// 不記的：交給工人不滿 15 分鐘、那次判過卡住、併進別件、程式移出本週、標成在等外面的事、程式送的出錯、程式格子、
/// 紅隊練習、還沒交給工人。
#[test]
fn what_is_not_a_miss() {
    let mut b = bench("not-miss");
    let short = b.handed_ago(10 * MIN);
    b.drop_it(short);

    let stuck = b.handed_ago(20 * MIN);
    b.looked(stuck, 1, Ring::Quiet, State::Done, Some(Look::Stuck));
    b.drop_it(stuck);

    let merged = b.handed_ago(20 * MIN);
    let into = b.handed(AI1);
    let seen = b.version(merged);
    move_to(&b.h, merged, Move::MergeInto { into }, Actor::Web { seen }).unwrap();

    let halted = b.handed_ago(20 * MIN);
    move_to(&b.h, halted, Move::To(Shelf::Later), Actor::Program).unwrap();
    let waiting = b.handed_ago(20 * MIN);
    let seen = b.version(waiting);
    let on = WaitOn::Outside("廠商回信".to_string());
    b.h.wait(WaitWrite::Set {
        job: waiting,
        seen,
        on,
    })
    .unwrap();
    let broken = b.handed_ago(20 * MIN);
    let reason = "壞了".to_string();
    send(
        &b.h,
        broken,
        Event::Broken { run: 1, reason },
        Actor::Program,
    )
    .unwrap();

    for table in [
        NO_CODE1.to_string(),
        AI1.replace("format = 1\n", "format = 6\nredteam = true\n"),
    ] {
        let job = b.handed(&table);
        b.sql(&format!(
            "UPDATE effects SET done_at = {} WHERE job_id = {job}",
            b.t - 20 * MIN
        ));
        b.drop_it(job);
    }

    let unhanded = b.handed(AI1);
    b.sql(&format!(
        "UPDATE effects SET done_at = NULL WHERE job_id = {unhanded}"
    ));
    b.after(20 * MIN);
    b.drop_it(unhanded);

    assert!(b.misses().is_empty(), "{:?}", b.misses());
}

/// 你的畫面過期、放棄被退回：停掉沒寫成，也不記漏抓。只釘住這個結果：`write` 比對版本號先回、交易整筆退回，
/// 兩道都擋，單改 `note_miss` 弄不壞它。
#[test]
fn a_stale_drop_notes_nothing() {
    let b = bench("stale");
    let job = b.handed_ago(20 * MIN);
    let seen = b.version(job) - 1;
    let reason = Words::new("不做了").unwrap();
    let got = move_to(&b.h, job, Move::Drop { reason }, Actor::Web { seen });
    assert!(matches!(got, Err(StoreError::Stale { .. })), "{got:?}");
    assert!(b.misses().is_empty(), "{:?}", b.misses());
}

/// 步驟表讀不出來、正在跑的工作：照樣放得掉，只是不記。拿掉讀表失敗時回「不記」那道會紅（整筆放棄退回）。
#[test]
fn an_unreadable_table_still_drops() {
    let b = bench("unreadable");
    let job = b.handed_ago(20 * MIN);
    b.sql("UPDATE snapshots SET body = substr(body, 1, 5);");
    b.drop_it(job);
    let place: String = Connection::open(&b.db)
        .unwrap()
        .query_row("SELECT place FROM jobs WHERE id = ?1", [job], |r| r.get(0))
        .unwrap();
    assert_eq!(place, "dropped");
    assert!(b.misses().is_empty(), "{:?}", b.misses());
}

/// 收掉前記的漏抓，新的那則不列；收掉之後記的才列。
#[test]
fn misses_before_seen_all_are_not_listed_again() {
    let mut b = bench("miss-seen");
    let before = b.handed_ago(20 * MIN);
    b.drop_it(before);
    for _ in 0..3 {
        b.fine(Ring::Quiet);
    }
    assert!(
        b.open_alerts()[0].1.contains(&format!("#{before}（")),
        "{:?}",
        b.open_alerts()
    );
    b.seen_all();
    let after = b.handed_ago(20 * MIN);
    b.drop_it(after);
    assert!(b.open_alerts().is_empty(), "漏抓自己開了提醒");
    for _ in 0..3 {
        b.fine(Ring::Quiet);
    }
    let raw = &b.open_alerts()[0].1;
    assert!(
        raw.contains("可能遺漏 1 件") && raw.contains(&format!("#{after}（")),
        "{raw}"
    );
    assert!(!raw.contains(&format!("#{before}（")), "{raw}");
}

/// `HOW` 跟 `stall_misses.how` 的 CHECK 一樣，而且每個字都是 `runs.result` 收的。
#[test]
fn how_matches_both_checks() {
    let b = bench("how");
    let conn = Connection::open(&b.db).unwrap();
    let sql = |table: &str| -> String {
        conn.query_row(
            "SELECT sql FROM sqlite_master WHERE type = 'table' AND name = ?1",
            [table],
            |r| r.get(0),
        )
        .unwrap()
    };
    let words = |sql: &str, col: &str| -> Vec<String> {
        let start = sql
            .find(&format!("CHECK ({col} IN ("))
            .unwrap_or_else(|| panic!("{col}：{sql}"));
        let rest = &sql[start..];
        let open = rest.find("IN (").unwrap() + 4;
        let close = rest[open..].find(')').unwrap() + open;
        (rest[open..close].split(','))
            .map(|w| w.trim().trim_matches('\'').to_string())
            .collect()
    };
    assert_eq!(words(&sql("stall_misses"), "how"), HOW);
    let results = words(&sql("runs"), "result");
    for how in HOW {
        assert!(
            results.iter().any(|r| r == how),
            "{how} 不在 runs.result：{results:?}"
        );
    }
}
