//! 每天自動備份什麼時候做、什麼時候再試、頁頂寫什麼（`backup_daily::Daily`）。
//!
//! 邊界：直接叫 `Daily::round`，提醒寫不進去的那兩支叫 `patrol`；現在幾點與過了多久都用傳的，不真的等。「試一次」多半換成假的（照排好的結果回、或卡住不回）；
//! 最後一支用真的資料檔與真的備份。真的在另一條執行緒跑，等它回來最多 `LIMIT`。
//! 拿掉會紅的：另一條執行緒做（卡住那支等不到 `round` 回來）、一天一份、30 分鐘才再試、一樣的提醒不重交、
//! 沒寫進資料檔的提醒 1 分鐘後再交、原因裡拿掉這一次的資料夾名字。
//! 保護不到：真的硬碟卡住；整支程式接起來在 `tests/cli_backup.rs`。
#![allow(clippy::unwrap_used, clippy::expect_used)]

mod store_common;

use foreman::backup::{Failed, KEEP_DAILY, Kind, WAIT, newest};
use foreman::backup_daily::{Daily, Got, NOT_SET, RETRY, TELL_AGAIN, Tried, Try, Turn};
use foreman::store::Millis;
use foreman::store::writer::Writer;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, mpsc};
use std::time::{Duration, Instant};
use store_common::{NOW, clock, new_job, temp_dir};

const LIMIT: Duration = Duration::from_secs(20);
const DAY: Millis = 86_400_000;
const TO: &str = "/disk/backups";

fn tried(got: Result<Got, Failed>, newest: Option<Millis>) -> Tried {
    Tried {
        got,
        newest,
        notes: Vec::new(),
    }
}

fn made() -> Tried {
    let dir = PathBuf::from("/disk/backups/x-daily");
    tried(
        Ok(Got::Made {
            dir,
            jobs: 3,
            missing: None,
        }),
        Some(NOW),
    )
}

fn no_disk() -> Failed {
    Failed::NotMade("放備份的 /disk/backups 的上一層不在：那顆硬碟可能沒接上".into())
}

/// 照排好的結果一次回一個；叫了幾次數得出來。
struct Fake {
    daily: Daily,
    calls: Arc<AtomicUsize>,
    base: Instant,
}

impl Fake {
    fn new(results: Vec<Tried>) -> Fake {
        let calls = Arc::new(AtomicUsize::new(0));
        let (n, left) = (Arc::clone(&calls), Mutex::new(results.into_iter()));
        let once: Try = Arc::new(move |_| {
            n.fetch_add(1, Ordering::SeqCst);
            left.lock().unwrap().next().expect("多試了一次")
        });
        Fake {
            daily: Daily::with(Some((PathBuf::from(TO), once))),
            calls,
            base: Instant::now(),
        }
    }

    fn calls(&self) -> usize {
        self.calls.load(Ordering::SeqCst)
    }

    /// 過了 `after`、現在是 `now` 時：起一次、等它回來、收下。沒起的話回空的。
    fn step(&mut self, now: Millis, after: Duration) -> Turn {
        let at = self.base + after;
        let mut turn = self.daily.round(now, at);
        let until = Instant::now() + LIMIT;
        while self.daily.busy() {
            assert_eq!(turn, Turn::default(), "還沒做完就有話說");
            assert!(Instant::now() < until, "等不到它做完");
            std::thread::sleep(Duration::from_millis(5));
            turn = self.daily.round(now, at);
        }
        turn
    }
}

fn raised(turn: &Turn) -> &str {
    turn.alert.as_ref().unwrap().as_deref().unwrap()
}

/// 一天只做一次、過了半夜（台北時間）再做；今天的本來就有了就不說話，只把上一支留下的提醒收掉。
#[test]
fn once_a_day_and_again_after_midnight() {
    let had = tried(Ok(Got::Had { missing: None }), Some(NOW));
    let mut f = Fake::new(vec![had, made()]);
    // `NOW` 是台北早上 8 點。
    let turn = f.step(NOW, Duration::ZERO);
    assert_eq!((turn.lines.len(), turn.alert), (0, Some(None)));
    let same_day = NOW + 16 * 3_600_000 - 1;
    assert_eq!(f.step(same_day, RETRY * 30), Turn::default());
    assert_eq!(f.calls(), 1, "同一天做了兩次");
    let turn = f.step(same_day + 1, RETRY * 31);
    assert_eq!(
        turn.lines,
        ["每天的備份做好了：/disk/backups/x-daily（3 件工作）"]
    );
    assert_eq!(
        (f.calls(), turn.alert),
        (2, None),
        "提醒本來就收著，不用再收"
    );
}

/// 沒做成：亮提醒，30 分鐘內不試；到了再試，同一個原因不重說；修好就收掉。過了半夜也不提早試。
#[test]
fn a_failure_is_tried_again_after_half_an_hour() {
    let fail = || tried(Err(no_disk()), None);
    let mut f = Fake::new(vec![made(), fail(), fail(), made()]);
    f.step(NOW, Duration::ZERO);
    let turn = f.step(NOW + DAY, Duration::ZERO);
    let want = "今天的備份沒做成：放備份的 /disk/backups 的上一層不在：那顆硬碟可能沒接上。工作照做，每 30 分鐘自己再試；\
                上一份好的是 12/9 08:00。先看上面寫的位置：那顆硬碟有沒有接好、滿了沒有；都正常就請編輯器裡的 AI 查。";
    assert_eq!(raised(&turn), want);
    assert_eq!(turn.lines, [want]);
    let early = RETRY - Duration::from_secs(1);
    assert_eq!(f.step(NOW + 2 * DAY, early), Turn::default());
    assert_eq!(f.calls(), 2, "不到 30 分鐘就再試");
    assert_eq!(
        f.step(NOW + DAY, RETRY),
        Turn::default(),
        "同一個原因又說一次"
    );
    assert_eq!(f.calls(), 3);
    let turn = f.step(NOW + DAY, RETRY * 2);
    assert_eq!((turn.lines.len(), turn.alert), (1, Some(None)));
}

/// 從 `from` 起每秒叫一次 `patrol`、叫 `secs` 次，寫進資料檔的結果都是 `wrote`：回第幾秒交了什麼，與印的行。
fn each_second(
    daily: &mut Daily,
    from: Instant,
    secs: u64,
    wrote: Result<(), String>,
) -> (Vec<(u64, Option<String>)>, Vec<String>) {
    let (mut given, mut lines) = (Vec::new(), Vec::new());
    for s in 0..secs {
        let mut put = |open| {
            given.push((s, open));
            wrote.clone()
        };
        lines.extend(daily.patrol(NOW, from + Duration::from_secs(s), &mut put));
    }
    (given, lines)
}

/// 提醒沒寫進資料檔：1 分鐘後再交，寫進去就不再交；那句話與寫不進去的原因都只印一次。
#[test]
fn an_alert_that_was_not_written_is_given_again() {
    let mut daily = Daily::with(None);
    let (base, again) = (Instant::now(), TELL_AGAIN.as_secs());
    let full = Err("寫不進去：滿了".to_string());
    let (given, lines) = each_second(&mut daily, base, again * 2 + 1, full);
    let open = Some(NOT_SET.to_string());
    let want = [0, again, again * 2].map(|s| (s, open.clone()));
    assert_eq!(given, want);
    assert_eq!(lines, [NOT_SET, "寫不進去：滿了"], "同一句又印一次");
    // 原因換了就印新的。
    let other = Err("寫不進去：別的".to_string());
    let (_, lines) = each_second(&mut daily, base + TELL_AGAIN * 3, 1, other);
    assert_eq!(lines, ["寫不進去：別的"]);
    let (given, lines) = each_second(&mut daily, base + TELL_AGAIN * 4, again * 3, Ok(()));
    assert_eq!((given, lines.len()), (vec![(0, open)], 0));
}

/// 做成之後「收掉提醒」那次沒寫進去：今天不再備份，還是 1 分鐘後就再收一次，不會一直寫著沒做成。
#[test]
fn a_clear_that_was_not_written_is_given_again() {
    let mut f = Fake::new(vec![tried(Err(no_disk()), None), made()]);
    let mut wrote: Vec<Option<String>> = Vec::new();
    // 做到提醒交出去為止。
    let mut give = |f: &mut Fake, after: Duration, ok: bool| {
        let (at, until) = (f.base + after, Instant::now() + LIMIT);
        let n = wrote.len();
        while wrote.len() == n {
            assert!(Instant::now() < until, "提醒沒交");
            f.daily.patrol(NOW, at, &mut |open| {
                wrote.push(open);
                if ok { Ok(()) } else { Err("滿了".into()) }
            });
            std::thread::sleep(Duration::from_millis(5));
        }
        wrote.last().unwrap().clone()
    };
    assert!(give(&mut f, Duration::ZERO, true).is_some());
    assert_eq!(give(&mut f, RETRY, false), None);
    assert_eq!(give(&mut f, RETRY + TELL_AGAIN, true), None);
    let after = f.base + RETRY + TELL_AGAIN;
    let (given, _) = each_second(&mut f.daily, after, 300, Ok(()));
    assert_eq!((given, f.calls()), (Vec::new(), 2));
}

/// 卡住不回：每一輪馬上回來，滿 10 分鐘說一次、不起第二條；之後回來了照結果處理。
#[test]
fn a_stuck_disk_does_not_hold_the_round() {
    let (go, wait) = mpsc::channel::<()>();
    let (wait, calls) = (Mutex::new(wait), Arc::new(AtomicUsize::new(0)));
    let n = Arc::clone(&calls);
    let once: Try = Arc::new(move |_| {
        n.fetch_add(1, Ordering::SeqCst);
        wait.lock().unwrap().recv().unwrap();
        made()
    });
    let mut daily = Daily::with(Some((PathBuf::from(TO), once)));
    let base = Instant::now();
    daily.round(NOW, base);
    while calls.load(Ordering::SeqCst) == 0 {
        assert!(base.elapsed() < LIMIT, "沒起");
        std::thread::sleep(Duration::from_millis(5));
    }
    for s in 0..WAIT.as_secs() {
        let turn = daily.round(NOW, base + Duration::from_secs(s));
        assert_eq!(turn, Turn::default(), "第 {s} 秒");
    }
    assert!(base.elapsed() < LIMIT, "巡查等了硬碟");
    let turn = daily.round(NOW, base + WAIT);
    let said = raised(&turn);
    assert!(said.starts_with("今天的備份跑了超過 10 分鐘還沒好，放備份的硬碟可能沒回應（/disk/backups）。工作照做，硬碟有回應就會自己做完，一直沒有就要重新開機。先看"), "{said}");
    assert_eq!(daily.round(NOW + DAY, base + WAIT * 9), Turn::default());
    assert_eq!(calls.load(Ordering::SeqCst), 1, "卡著又起了一條");
    go.send(()).unwrap();
    let until = Instant::now() + LIMIT;
    loop {
        let turn = daily.round(NOW, base + WAIT * 9);
        if turn != Turn::default() {
            assert_eq!(turn.alert, Some(None));
            break;
        }
        assert!(Instant::now() < until, "回來了沒收");
        std::thread::sleep(Duration::from_millis(5));
    }
}

/// 那條執行緒自己當掉：照沒做成，控制程式不跟著倒。
#[test]
fn a_crash_counts_as_not_made() {
    let once: Try = Arc::new(|_| panic!("測試故意當掉"));
    let mut f = Fake::new(Vec::new());
    f.daily = Daily::with(Some((PathBuf::from(TO), once)));
    let turn = f.step(NOW, Duration::ZERO);
    assert!(raised(&turn).starts_with("今天的備份沒做成：做到一半程式自己出錯。工作照做"));
}

/// 做成了、但有沒留到的：亮提醒、今天不再試；重開讀今天那份照樣亮；隔天同樣原因不重交；都留到了才收。
#[test]
fn what_was_not_kept_stays_up_until_it_is() {
    let missing = |what: &str| Some(what.to_string());
    let dir = PathBuf::from("/disk/backups/x-daily");
    let done = |missing| {
        let dir = dir.clone();
        tried(
            Ok(Got::Made {
                dir,
                jobs: 3,
                missing,
            }),
            Some(NOW),
        )
    };
    let mut f = Fake::new(vec![
        done(missing("少了一")),
        done(missing("少了一")),
        done(None),
    ]);
    let turn = f.step(NOW, Duration::ZERO);
    assert_eq!((raised(&turn), turn.lines.len()), ("少了一", 2));
    assert_eq!(f.step(NOW, RETRY * 2), Turn::default());
    assert_eq!(f.calls(), 1, "備份是好的，又試了一次");
    assert_eq!(
        f.step(NOW + DAY, Duration::ZERO).alert,
        None,
        "同一句又交一次"
    );
    assert_eq!(f.step(NOW + 2 * DAY, Duration::ZERO).alert, Some(None));

    // 真的一份：專案沒登記的那件沒留到。
    let dir = temp_dir("backup-daily-missing").canonicalize().unwrap();
    let (db, to) = (dir.join("foreman.db"), dir.join("backups"));
    let w = Writer::open(&db, clock()).unwrap();
    w.handle().open_job(new_job("一")).unwrap();
    drop(w);
    std::fs::create_dir_all(dir.join("foreman.db-repos/j1")).unwrap();
    let said = [NOW, NOW + 60_000].map(|now| {
        let mut f = Fake::new(Vec::new());
        f.daily = Daily::new(&db, Some(&to), None);
        raised(&f.step(now, Duration::ZERO)).to_string()
    });
    assert!(
        said[0].contains("沒留到：第 1 件（專案沒登記）。"),
        "{}",
        said[0]
    );
    assert_eq!(said[0], said[1], "重開之後不一樣");
    assert_eq!(std::fs::read_dir(&to).unwrap().count(), 1);
}

/// 沒設定放哪：說一次，不起執行緒。
#[test]
fn no_place_is_said_once() {
    let mut daily = Daily::new(Path::new("/x/foreman.db"), None, None);
    let turn = daily.round(NOW, Instant::now());
    assert_eq!((turn.lines.len(), raised(&turn)), (1, NOT_SET));
    assert_eq!(daily.round(NOW + DAY, Instant::now()), Turn::default());
}

/// 真的做一份：重開不再多做；硬碟不在時兩次的字一樣；資料檔被刪、壞掉時寫的是先不要關。
#[test]
fn the_real_one_on_a_real_file() {
    let dir = temp_dir("backup-daily").canonicalize().unwrap();
    let (db, disk) = (dir.join("foreman.db"), dir.join("disk"));
    let to = disk.join("backups");
    std::fs::create_dir(&disk).unwrap();
    let w = Writer::open(&db, clock()).unwrap();
    w.handle().open_job(new_job("一")).unwrap();
    drop(w);
    let start = || {
        let mut f = Fake::new(Vec::new());
        f.daily = Daily::new(&db, Some(&to), None);
        f
    };
    let mut f = start();
    let turn = f.step(NOW, Duration::ZERO);
    assert!(
        turn.lines[0].ends_with("20261209-080000-daily（1 件工作）"),
        "{turn:?}"
    );
    assert_eq!(newest(&to, &db, Some(Kind::Daily)), Some(NOW));
    let mut f = start();
    let turn = f.step(NOW + 60_000, Duration::ZERO);
    assert_eq!(
        (turn.lines.len(), turn.alert),
        (0, Some(None)),
        "重開又做了一份"
    );
    assert_eq!(std::fs::read_dir(&to).unwrap().count(), 1);

    let away = dir.join("拔掉");
    std::fs::rename(&disk, &away).unwrap();
    let turn = f.step(NOW + DAY, Duration::ZERO);
    let said = raised(&turn).to_string();
    assert!(
        said.contains("上一層不在") && said.contains("上一份好的是 12/9 08:00"),
        "{said}"
    );
    std::fs::rename(&away, &disk).unwrap();

    // 不能寫：原因裡本來有這一次的資料夾名字（帶時間），隔 30 分鐘再試，寫出來要一樣，才不會又交一次。
    let mode = |m| std::fs::set_permissions(&to, std::fs::Permissions::from_mode(m)).unwrap();
    mode(0o500);
    let turn = f.step(NOW + DAY, RETRY);
    assert!(raised(&turn).contains("Permission denied"), "{turn:?}");
    let later = NOW + DAY + 30 * 60_000;
    assert_eq!(f.step(later, RETRY * 2), Turn::default());
    mode(0o700);

    // 資料檔壞掉（蓋掉歷史那張表的第一頁）、被刪掉。
    let good = std::fs::read(&db).unwrap();
    let page: i64 = rusqlite::Connection::open(&db)
        .unwrap()
        .query_row(
            "SELECT rootpage FROM sqlite_master WHERE name = 'history'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    let page = usize::try_from(page).unwrap();
    let mut bad = good.clone();
    bad[(page - 1) * 4096..page * 4096].fill(0xA5);
    std::fs::write(&db, bad).unwrap();
    let mut after = RETRY * 3;
    for (what, why) in [("壞掉", "malformed"), ("被刪", "資料檔不在")] {
        if what == "被刪" {
            std::fs::remove_file(&db).unwrap();
        }
        let turn = f.step(NOW + DAY, after);
        let said = raised(&turn);
        assert!(said.contains(why), "{what}：{said}");
        assert!(said.contains("。先不要關控制程式、也不要換新版，請編輯器裡的 AI 照 README〈備份與還原〉處理。上一份好的是 12/9 08:00。"), "{what}：{said}");
        assert!(!said.contains("工作照做"), "{what}：{said}");
        after += RETRY;
    }
    // 換回來之後自己好。
    std::fs::write(&db, good).unwrap();
    let turn = f.step(NOW + DAY, after);
    assert_eq!(turn.alert, Some(None), "{turn:?}");
    assert!(std::fs::read_dir(&to).unwrap().count() <= KEEP_DAILY);
}
