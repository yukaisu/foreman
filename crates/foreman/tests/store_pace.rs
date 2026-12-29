//! 等到條件的工作准不准由程式自己開始（`store/pace.rs`）：兩個開關、7 天用量、一份讀數放一件。
//!
//! 邊界：真的資料檔與寫入的執行緒，時間用假的時鐘推；讀數由測試直接寫，怎麼讀來的在 `pace_watch.rs`。
#![allow(clippy::unwrap_used, clippy::expect_used)]

mod engine_common;
mod store_common;

use engine_common::{AI1, FakeClock, started};
use foreman::store::read::Reader;
use foreman::store::writer::Writer;
use foreman::store::{
    Actor, IGNORE_PACE, JobId, Millis, PaceHeld, PaceWrite, START_WHEN_MET, StoreError,
};
use foreman_core::decide::Event;
use std::path::PathBuf;
use store_common::{send, temp_dir};

const T0: Millis = 1_798_434_000_000;
const HOUR: Millis = 3_600_000;

struct T {
    db: PathBuf,
    clock: FakeClock,
    w: Writer,
}

fn t(name: &str) -> T {
    let db = temp_dir(name).join("foreman.db");
    let clock = FakeClock::new(T0);
    let w = Writer::open(&db, clock.clock()).unwrap();
    T { db, clock, w }
}

impl T {
    fn put(&self, w: PaceWrite) -> bool {
        self.w.handle().pace(w).unwrap()
    }

    fn read(&self, account: &str, used: f64, expected: Option<f64>, read_at: Millis) -> bool {
        self.put(PaceWrite::Read {
            account: account.to_string(),
            used,
            expected,
            read_at,
        })
    }

    fn miss(&self) {
        self.put(PaceWrite::Missed {
            why: "壞了".to_string(),
        });
    }

    fn may(&self) -> Result<(), PaceHeld> {
        let now = self.clock.now();
        Reader::open(&self.db).unwrap().may_start(now).unwrap()
    }

    /// 開一件按過開始、那天已經到了的，讓程式開始它；回收不收。
    fn go(&self) -> bool {
        let now = self.clock.now();
        self.clock.set(now - 1);
        let mut new = started(AI1, "那天再做");
        new.not_before = Some(now);
        let job: JobId = self.w.handle().open_job(new).unwrap();
        self.clock.set(now);
        match send(&self.w.handle(), job, Event::Start, Actor::Program) {
            Ok(_) => true,
            Err(StoreError::Refused(_)) => false,
            Err(e) => panic!("{e}"),
        }
    }
}

/// 每條規則一例，照順序疊上去：前一條擋著時不看後面的。讀的那支怎麼說，寫入那筆就怎麼收。
#[test]
fn each_rule_holds_on_its_own() {
    let t = t("pace_rules");
    let check = |want: Result<(), PaceHeld>, what: &str| {
        assert_eq!(t.may(), want, "{what}");
        assert_eq!(t.go(), want.is_ok(), "{what}");
    };
    t.miss();
    check(Err(PaceHeld::PaceUnknown), "一次都沒讀到");
    t.read("a", 50.1, Some(50.0), T0);
    check(Err(PaceHeld::Pace), "超過一點點");
    t.read("a", 50.0, Some(50.0), T0 + 1);
    check(Ok(()), "剛好相等");
    check(Err(PaceHeld::Turn), "同一份讀數第二件");
    t.read("a", 90.0, None, T0 + 2);
    check(Ok(()), "剛重算、還沒有該用幾 %");
    t.read("a", 10.0, Some(50.0), T0 + 3);
    t.miss();
    check(Err(PaceHeld::PaceUnknown), "這次讀不到，不看上一次的數字");
    t.read("a", 10.0, Some(50.0), T0 + 3);
    t.clock.set(T0 + 3 + HOUR);
    assert_eq!(t.may(), Ok(()), "剛好一小時");
    t.clock.set(T0 + 4 + HOUR);
    check(Err(PaceHeld::PaceUnknown), "超過一小時的當讀不到");
    t.put(PaceWrite::IgnorePace(true));
    check(Ok(()), "不管每天額度");
    check(Ok(()), "不管每天額度時不限一件");
    t.put(PaceWrite::StartWhenMet(false));
    check(Err(PaceHeld::Switch), "關掉自己開始，比不管額度優先");
}

/// 放了一件之後，同一份讀數不再放：中間讀失敗、重開、換帳號再換回來都一樣；更新的一份才放下一件。
#[test]
fn one_reading_lets_one_go() {
    let mut t = t("pace_turn");
    t.read("a", 10.0, Some(50.0), T0);
    assert!(t.go());
    assert!(!t.go());
    t.miss();
    t.read("a", 10.0, Some(50.0), T0);
    assert_eq!(t.may(), Err(PaceHeld::Turn), "讀失敗之後");
    drop(t.w);
    t.w = Writer::open(&t.db, t.clock.clock()).unwrap();
    assert_eq!(t.may(), Err(PaceHeld::Turn), "重開之後");
    t.read("b", 10.0, Some(50.0), T0 - 1);
    assert!(!t.go(), "換到讀得比較早的帳號");
    t.read("a", 10.0, Some(50.0), T0);
    assert!(!t.go(), "換回來");
    t.read("a", 10.0, Some(50.0), T0 + 1);
    assert!(t.go(), "新的一份");
}

/// 開關與讀數重開還在；同一份讀數再寫一次不算有變。
#[test]
fn switches_and_the_reading_are_kept() {
    let mut t = t("pace_kept");
    let on = |t: &T| {
        let r = Reader::open(&t.db).unwrap();
        [START_WHEN_MET, IGNORE_PACE].map(|name| r.switch_on(name).unwrap())
    };
    assert_eq!(on(&t), [true, false], "預設");
    assert!(t.put(PaceWrite::StartWhenMet(false)));
    assert!(!t.put(PaceWrite::StartWhenMet(false)), "本來就關著");
    assert!(t.put(PaceWrite::IgnorePace(true)));
    assert!(t.read("a", 30.0, Some(41.6), T0));
    assert!(!t.read("a", 30.0, Some(41.6), T0), "同一份");
    drop(t.w);
    t.w = Writer::open(&t.db, t.clock.clock()).unwrap();
    assert_eq!(on(&t), [false, true]);
    assert!(t.read("b", 5.0, None, T0 + 1), "換帳號");
    t.miss();
    let p = Reader::open(&t.db).unwrap().pace().unwrap().unwrap();
    assert_eq!(
        (p.account.as_str(), p.used, p.read_at, p.why.as_deref()),
        ("b", Some(5.0), T0 + 1, Some("壞了")),
        "讀不到時留著上一次的數字"
    );
}

/// 讀數的時間在未來：差 5 分鐘以內照收，再多當成讀不到、不自己開始；之後讀到正常的一份馬上好。
/// 以前就記下未來時間的，換版後也會自己好。
#[test]
fn a_reading_from_the_future_is_not_used() {
    const AHEAD: Millis = 5 * 60_000;
    let t = t("pace_future");
    t.read("a", 10.0, Some(50.0), T0 + AHEAD);
    assert_eq!(t.may(), Ok(()));
    t.read("a", 10.0, Some(50.0), T0 + AHEAD + 1);
    assert_eq!(t.may(), Err(PaceHeld::PaceUnknown));
    assert!(!t.go());
    t.clock.set(T0 + 1);
    t.read("a", 10.0, Some(50.0), T0 + 1);
    assert!(t.go(), "正常的一份");
    assert!(!t.go(), "一份還是只放一件");

    let conn = rusqlite::Connection::open(&t.db).unwrap();
    let sql = "UPDATE switches SET at = ?1 WHERE name = 'pace_turn'";
    assert_eq!(conn.execute(sql, [T0 + 30 * 24 * HOUR]).unwrap(), 1);
    assert!(t.go(), "記過未來的時間，就一直等不到下一份");
}
