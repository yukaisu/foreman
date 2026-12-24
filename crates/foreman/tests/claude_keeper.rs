//! 控制程式開著時管 Claude Code 版本（`claude_keeper.rs` 的 `Keeper`）：什麼時候看版本、背景驗怎麼起與收、換版、退回、原因只印一次。
//!
//! 邊界：
//! - 假的：驗（`Fake`，不起工人，照測試指定的結果直接寫紀錄）、時間（`round` 收的兩個時間由測試給）。
//! - 真的：版本紀錄檔、鎖、驗過的那一份（複製到 `bin/`）、PATH 上那支（捷徑指到假扮的 `claude` 小腳本，換版是把捷徑換掉）、
//!   判斷表（`decide`）、背景驗的執行緒。
//!
//! 保護不到：真的跑每一項（tests/claude_check.rs）；控制程式真的開著時換版、Ctrl-C 收掉背景驗（tests/cli_run_claude.rs）；
//! 背景驗的工人與正式工人並存、被砍重開（tests/check_alongside.rs）。
#![allow(clippy::unwrap_used, clippy::expect_used)]

mod claude_fake;
mod worker_common;

use claude_fake::{fake_claude_version, seed_passed, take_lock_retrying};
use foreman::claude_keeper::{Keeper, Pinned, Turn, Verify, keep_two};
use foreman::claude_versions::{
    Detector, Failed, Paths, Unverified, ask_version, read_record, write_record,
};
use foreman::cmd_claude_check::{Verdict, check_print};
use foreman::exit;
use foreman::worker::watch::AiProgram;
use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use worker_common::temp_dir;

const NOW: i64 = 1_800_000_000_000;
const HOUR: i64 = 3_600_000;
const EVERY: Duration = Duration::from_secs(600);

/// 假的驗要回什麼。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Then {
    Pass,
    Fail,
    NotVerified,
    Busy,
    Panic,
    /// 讀不到版本號那種：回沒過、不寫紀錄。
    NoRecord,
}

#[derive(Debug)]
struct State {
    then: Then,
    /// 真的時卡住，直到放開或被叫停。
    hold: bool,
    /// 驗過哪些版本（照被叫的順序）。
    calls: Vec<String>,
}

/// 假的驗：讀候選的版本號，照 `then` 寫紀錄（跟真的驗寫的一樣），不起工人。
#[derive(Debug, Clone)]
struct Fake(Arc<Mutex<State>>);

impl Fake {
    fn new(then: Then) -> Fake {
        Fake(Arc::new(Mutex::new(State {
            then,
            hold: false,
            calls: Vec::new(),
        })))
    }

    fn set(&self, then: Then) {
        self.0.lock().unwrap().then = then;
    }

    fn hold(&self, on: bool) {
        self.0.lock().unwrap().hold = on;
    }

    fn calls(&self) -> Vec<String> {
        self.0.lock().unwrap().calls.clone()
    }
}

impl Verify for Fake {
    fn verify(&self, paths: &Paths, candidate: &Path, stop: &AtomicBool) -> Verdict {
        let real = candidate.canonicalize().unwrap();
        let version = ask_version(&real).unwrap();
        self.0.lock().unwrap().calls.push(version.clone());
        while self.0.lock().unwrap().hold {
            if stop.load(Ordering::SeqCst) {
                return Verdict::Interrupted;
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        let then = self.0.lock().unwrap().then;
        match then {
            Then::Pass => {
                let copy = seed_passed(paths, &real, &version, NOW);
                Verdict::Passed {
                    version,
                    copy,
                    report: paths.reports().join("seeded.txt"),
                }
            }
            Then::Fail => {
                record_fail(paths, &version);
                Verdict::Failed {
                    version: Some(version),
                    item: 6,
                    reason: "背景程式還在".to_string(),
                    report: None,
                }
            }
            Then::NotVerified => {
                let held = take_lock_retrying(paths);
                let (mut r, _) = read_record(paths).unwrap();
                r.not_verified(&version, NOW, false);
                write_record(&held, paths, &r).unwrap();
                Verdict::NotVerified {
                    version,
                    reason: "額度用完".to_string(),
                    report: None,
                }
            }
            Then::Busy => Verdict::Busy("另一個驗 Claude Code 的正在跑".to_string()),
            Then::Panic => panic!("假的驗當掉（測試故意的）"),
            Then::NoRecord => Verdict::Failed {
                version: None,
                item: 0,
                reason: "讀不到版本號".to_string(),
                report: None,
            },
        }
    }
}

/// 把 `version` 記成沒過第 6 項（跟人手動驗沒過寫的一樣）。
fn record_fail(paths: &Paths, version: &str) {
    let held = take_lock_retrying(paths);
    let (mut r, _) = read_record(paths).unwrap();
    r.fail(Failed {
        version: version.to_string(),
        at: NOW,
        item: 6,
        reason: "背景程式還在".to_string(),
        report: paths.reports().join("failed.txt"),
        check_print: check_print(),
    });
    write_record(&held, paths, &r).unwrap();
}

/// 一個控制程式開著的場地：PATH 上的 `claude` 是捷徑，指到 `v/<版本>/claude`。
struct Rig {
    dir: PathBuf,
    paths: Paths,
    link: PathBuf,
    slot: AiProgram,
    fake: Fake,
    keeper: Keeper<Fake>,
    t0: Instant,
    /// 照每輪交出的 `Turn::alert` 演一份資料檔裡的提醒：`Some(原文)` 開著、`None` 沒開。
    alert: Option<String>,
    /// 交出過幾次提醒（開或收）：同一則不該每輪重寫。
    alert_writes: usize,
}

/// `passed` 依序驗過（越後面越晚驗），正在用最後一個；PATH 上是 `on_path`。
fn rig(name: &str, passed: &[&str], on_path: &str, then: Then) -> Rig {
    rig_said(name, passed, on_path, then, BTreeSet::new())
}

fn rig_said(name: &str, passed: &[&str], on_path: &str, then: Then, said: BTreeSet<String>) -> Rig {
    let dir = temp_dir(&format!("keeper-{name}"));
    let paths = Paths::for_db(&dir.join("foreman.db"));
    let link = dir.join("path").join("claude");
    std::fs::create_dir_all(link.parent().unwrap()).unwrap();
    let mut using = None;
    for (i, v) in passed.iter().enumerate() {
        let program = program(&dir, v);
        let at = NOW - 10 * HOUR + i64::try_from(i).unwrap() * HOUR;
        seed_passed(&paths, &program, v, at);
        using = Some(*v);
    }
    let using = using.unwrap();
    point(&link, &program(&dir, on_path));
    let (record, _) = read_record(&paths).unwrap();
    let pinned_one = record.passed(using).unwrap().clone();
    // 開場 `pin` 讀過一次版本：交給 `Keeper` 的偵測器已經記得 PATH 上那支。
    let mut detector = Detector::default();
    detector.detect(&link);
    let slot = AiProgram::new(pinned_one.path.to_string_lossy().into_owned());
    let fake = Fake::new(then);
    let keeper = Keeper::new(
        paths.clone(),
        link.clone(),
        slot.clone(),
        Pinned {
            using: pinned_one,
            detector,
            said,
            // 開場判斷是「用驗過的」那種：收掉（真的 `pin` 照判斷結果算，tests/cli_run_claude.rs 守）。
            alert: Some(None),
        },
        EVERY,
        fake.clone(),
    );
    Rig {
        dir,
        paths,
        link,
        slot,
        fake,
        keeper,
        t0: Instant::now(),
        alert: None,
        alert_writes: 0,
    }
}

/// 假扮的 `claude`，版本號 `version`。
fn program(dir: &Path, version: &str) -> PathBuf {
    let p = dir.join("v").join(version);
    let file = p.join("claude");
    if !file.exists() {
        fake_claude_version(&p, "good", version);
    }
    file
}

/// 把捷徑換成指到 `target`（先建好再改名蓋過去，像安裝程式升版）。
fn point(link: &Path, target: &Path) {
    let tmp = link.with_extension("new");
    let _ = std::fs::remove_file(&tmp);
    std::os::unix::fs::symlink(target, &tmp).unwrap();
    std::fs::rename(&tmp, link).unwrap();
}

impl Rig {
    /// 開場後第 `secs` 秒巡一輪（判斷表的時間是 `NOW`）。
    fn at(&mut self, secs: u64) -> Turn {
        self.at_now(secs, NOW)
    }

    fn at_now(&mut self, secs: u64, now: i64) -> Turn {
        let turn = self.keeper.round(now, self.t0 + Duration::from_secs(secs));
        if let Some(open) = &turn.alert {
            self.alert.clone_from(open);
            self.alert_writes += 1;
        }
        turn
    }

    /// 同一個時間一直巡到背景驗收完，回每一輪印的行（含收完那一輪）。
    fn settle(&mut self, secs: u64) -> Vec<String> {
        let began = Instant::now();
        let mut lines = Vec::new();
        while self.keeper.verifying().is_some() {
            assert!(began.elapsed() < Duration::from_secs(10), "背景驗沒結束");
            let turn = self.at(secs);
            assert_eq!(turn.exit, None);
            lines.extend(turn.lines);
            std::thread::sleep(Duration::from_millis(5));
        }
        lines
    }

    /// 等假的驗被叫到 `n` 次（它先跑一次 `--version` 才記，機器忙時要一點時間）。
    /// 5 秒：平常幾毫秒；到 5 秒還沒被叫是背景驗根本沒起，讓測試紅、不要調大。
    fn wait_calls(&self, n: usize) {
        let began = Instant::now();
        while self.fake.calls().len() < n {
            assert!(began.elapsed() < Duration::from_secs(5), "假的驗沒被叫到");
            std::thread::sleep(Duration::from_millis(5));
        }
    }

    fn on_path(&self, version: &str) {
        point(&self.link, &program(&self.dir, version));
    }

    fn copy(&self, version: &str) -> PathBuf {
        self.paths.copy(version)
    }

    fn slot_is(&self, version: &str) -> bool {
        self.slot.get() == self.copy(version).to_string_lossy()
    }
}

fn has(lines: &[String], part: &str) -> usize {
    lines.iter().filter(|l| l.contains(part)).count()
}

// ---- 什麼時候看 ----

#[test]
fn looks_first_round_then_only_every_ten_minutes() {
    let mut r = rig("every", &["2.1.345"], "2.1.345", Then::Pass);
    assert_eq!(r.at(0), Turn::default(), "PATH 上就是正在用的：不印、不驗");
    assert_eq!(r.keeper.asked(), 1, "捷徑沒變：第一輪不再跑 --version");
    r.on_path("2.1.346");
    r.at(1);
    r.at(599);
    assert_eq!(r.keeper.verifying(), None, "沒到 10 分鐘不看");
    assert_eq!(r.keeper.asked(), 1);
    let turn = r.at(600);
    assert_eq!(r.keeper.verifying(), Some("2.1.346"), "到了才看");
    assert_eq!(r.keeper.asked(), 2);
    assert_eq!(has(&turn.lines, "新版在背景驗"), 1);
    // 等背景驗收完再結束：它還在往這支測試的資料夾寫，不等的話資料夾刪不乾淨。
    r.settle(600);
}

// ---- 背景驗 ----

#[test]
fn new_version_verified_in_background_then_switched_keeping_two() {
    let mut r = rig("switch", &["2.1.344", "2.1.345"], "2.1.346", Then::Pass);
    r.fake.hold(true);
    let first = r.at(0);
    assert_eq!(r.keeper.verifying(), Some("2.1.346"));
    assert_eq!(has(&first.lines, "Claude Code 有新版 2.1.346，還沒驗"), 1);
    // 驗的時候照常巡、到了時間照常看：同時只有一條。
    for s in [1, 600, 1200] {
        assert!(r.at(s).lines.is_empty(), "第 {s} 秒不重印");
    }
    r.wait_calls(1);
    r.at(1201);
    assert!(r.slot_is("2.1.345"), "驗完之前照舊用舊版");
    r.fake.hold(false);
    let lines = r.settle(1201);
    // 驗收完才數：收完之前多起的都數得到，不用先等一段時間。
    assert_eq!(r.fake.calls(), vec!["2.1.346"], "同時只有一條背景驗");
    assert_eq!(
        has(
            &lines,
            "換到 Claude Code 2.1.346：之後新派的工人用它；已經在跑的工人照舊用 2.1.345 做完"
        ),
        1,
        "{lines:?}"
    );
    assert!(r.slot_is("2.1.346"), "那一格換成新版那一份");
    assert_eq!(r.keeper.using().version, "2.1.346");
    assert_eq!(
        has(&lines, "刪掉不再用的 Claude Code 2.1.344"),
        1,
        "{lines:?}"
    );
    assert!(!r.copy("2.1.344").exists());
    assert!(r.copy("2.1.345").exists(), "上一個留著");
    assert!(r.at(1801).lines.is_empty(), "換完不再印");
}

#[test]
fn failed_version_is_not_used_and_said_once() {
    let mut r = rig("fail", &["2.1.345"], "2.1.346", Then::Fail);
    r.at(0);
    let lines = r.settle(0);
    assert_eq!(
        has(&lines, "Claude Code 2.1.346 沒過第 6 項"),
        1,
        "{lines:?}"
    );
    for s in [600, 1200, 1800] {
        assert!(r.at(s).lines.is_empty(), "第 {s} 秒不重印");
    }
    assert_eq!(r.fake.calls(), vec!["2.1.346"], "沒過不自動重驗");
    assert!(r.slot_is("2.1.345"));
}

#[test]
fn not_verified_waits_then_retries_when_due() {
    let mut r = rig("retry", &["2.1.345"], "2.1.346", Then::NotVerified);
    r.at(0);
    let lines = r.settle(0);
    assert_eq!(has(&lines, "2.1.346 上次沒驗成"), 1, "{lines:?}");
    assert!(r.at_now(600, NOW + HOUR / 2).lines.is_empty(), "不重印");
    assert_eq!(r.fake.calls().len(), 1, "沒到再試的時間不驗");
    r.at_now(1200, NOW + HOUR);
    assert_eq!(r.keeper.verifying(), Some("2.1.346"), "到了時間再驗");
    r.settle(1200);
    assert_eq!(r.fake.calls().len(), 2);
    assert!(r.slot_is("2.1.345"));
}

#[test]
fn gave_up_and_unreadable_version_are_said_once_without_verifying() {
    let mut r = rig("gaveup", &["2.1.345"], "2.1.346", Then::Pass);
    {
        let held = take_lock_retrying(&r.paths);
        let (mut rec, _) = read_record(&r.paths).unwrap();
        rec.unverified.insert(
            "2.1.346".to_string(),
            Unverified {
                tries: 5,
                next_at: NOW - HOUR,
                check_print: check_print(),
            },
        );
        write_record(&held, &r.paths, &rec).unwrap();
    }
    assert_eq!(has(&r.at(0).lines, "沒驗成 5 次，不再自動試"), 1);
    assert!(r.at(600).lines.is_empty());
    // PATH 上換成讀不到版本的一支。
    let bad = r.dir.join("v").join("bad");
    std::fs::create_dir_all(&bad).unwrap();
    worker_common::ready_script(&bad.join("claude"), "exit 3\n");
    point(&r.link, &bad.join("claude"));
    assert_eq!(has(&r.at(1200).lines, "讀不到 Claude Code 的版本"), 1);
    assert!(r.at(1800).lines.is_empty());
    assert!(r.fake.calls().is_empty(), "兩種都不驗");
    assert!(r.slot_is("2.1.345"));
}

#[test]
fn manually_verified_version_is_switched_to_at_next_look() {
    let mut r = rig("manual", &["2.1.345"], "2.1.345", Then::Pass);
    r.at(0);
    r.on_path("2.1.346");
    seed_passed(&r.paths, &program(&r.dir, "2.1.346"), "2.1.346", NOW);
    assert_eq!(
        has(&r.at(600).lines, "換到 Claude Code 2.1.346"),
        1,
        "人手動驗過：下一次看就換"
    );
    assert!(r.fake.calls().is_empty(), "不再驗一次");
    assert!(r.slot_is("2.1.346"));
}

#[test]
fn reasons_said_at_start_are_not_said_again() {
    let said = BTreeSet::from(["not-checked 2.1.346".to_string()]);
    let mut r = rig_said("said", &["2.1.345"], "2.1.346", Then::Fail, said);
    r.fake.hold(true);
    let turn = r.at(0);
    assert!(turn.lines.is_empty(), "開場印過：{:?}", turn.lines);
    assert_eq!(r.keeper.verifying(), Some("2.1.346"), "照樣在背景驗");
    r.fake.hold(false);
    r.settle(0);
}

#[test]
fn busy_is_not_recorded_and_waits_for_next_look() {
    let mut r = rig("busy", &["2.1.345"], "2.1.346", Then::Busy);
    r.at(0);
    let lines = r.settle(0);
    assert!(lines.is_empty(), "另一個在驗：不記也不印：{lines:?}");
    r.at(1);
    r.at(599);
    assert_eq!(r.fake.calls().len(), 1, "不會每一輪再起一條");
    r.fake.set(Then::Pass);
    r.at(600);
    assert_eq!(r.keeper.verifying(), Some("2.1.346"), "下一次看再起");
    let lines = r.settle(600);
    assert_eq!(has(&lines, "換到 Claude Code 2.1.346"), 1);
}

#[test]
fn crashed_verify_is_said_once_and_not_retried() {
    let mut r = rig("crash", &["2.1.345"], "2.1.346", Then::Panic);
    r.at(0);
    let lines = r.settle(0);
    assert_eq!(
        has(&lines, "背景驗 Claude Code 2.1.346 當掉了"),
        1,
        "{lines:?}"
    );
    for s in [600, 1200] {
        assert!(r.at(s).lines.is_empty());
    }
    assert_eq!(r.keeper.verifying(), None, "這次開著不再驗同一版");
    assert_eq!(r.fake.calls().len(), 1);
    assert!(r.slot_is("2.1.345"));
}

#[test]
fn finished_without_a_result_is_not_restarted_every_round() {
    let mut r = rig("norecord", &["2.1.345"], "2.1.346", Then::NoRecord);
    r.at(0);
    let lines = r.settle(0);
    assert_eq!(
        has(
            &lines,
            "背景驗 Claude Code 2.1.346 結束了，紀錄裡卻沒有結果"
        ),
        1,
        "{lines:?}"
    );
    for s in [0, 1, 600, 1200] {
        assert!(r.at(s).lines.is_empty(), "第 {s} 秒不重印");
    }
    assert_eq!(r.keeper.verifying(), None, "不再起");
    assert_eq!(r.fake.calls().len(), 1);
    assert!(r.slot_is("2.1.345"));
}

/// 沒有版本可刪、只有別套檢查留下的沒過要清：也要存回去，不然清了等於沒清。
#[test]
fn keep_two_saves_when_only_an_old_fail_was_cleared() {
    let r = rig("keep-two-old-fail", &["2.1.346"], "2.1.346", Then::Pass);
    record_fail(&r.paths, "2.1.300");
    {
        let held = take_lock_retrying(&r.paths);
        let (mut record, _) = read_record(&r.paths).unwrap();
        record.failed[0].check_print = "別套".to_string();
        write_record(&held, &r.paths, &record).unwrap();
    }
    keep_two(&r.paths, "2.1.346");
    assert!(read_record(&r.paths).unwrap().0.failed.is_empty());
}

#[test]
fn keep_two_leaves_everything_when_the_record_is_unreadable() {
    let r = rig(
        "keeptwo-bad",
        &["2.1.344", "2.1.345", "2.1.346"],
        "2.1.346",
        Then::Pass,
    );
    std::fs::write(r.paths.record(), "{ 寫壞了").unwrap();
    assert!(keep_two(&r.paths, "2.1.346").is_empty());
    for v in ["2.1.344", "2.1.345", "2.1.346"] {
        assert!(r.copy(v).exists(), "{v} 被刪了");
    }
    assert_eq!(
        std::fs::read_to_string(r.paths.record()).unwrap(),
        "{ 寫壞了"
    );
}

// ---- 正在用的那一份出狀況 ----

#[test]
fn copy_in_use_deleted_falls_back_or_stops() {
    let mut r = rig("gone", &["2.1.344", "2.1.345"], "2.1.345", Then::Pass);
    r.at(0);
    std::fs::remove_dir_all(r.copy("2.1.345").parent().unwrap()).unwrap();
    // 沒到 10 分鐘也馬上看。
    let turn = r.at(1);
    assert_eq!(turn.exit, None);
    assert_eq!(
        has(
            &turn.lines,
            "正在用的 Claude Code 2.1.345 那一份不見了：退回上一個驗過的 2.1.344"
        ),
        1,
        "{:?}",
        turn.lines
    );
    assert!(r.slot_is("2.1.344"));
    // 只剩一份也被刪：停。
    std::fs::remove_dir_all(r.copy("2.1.344").parent().unwrap()).unwrap();
    let turn = r.at(2);
    let (code, why) = turn.exit.unwrap();
    assert_eq!(code, exit::CLAUDE_UNTESTED);
    assert!(why.contains("2.1.344 那一份不見了"), "{why}");
}

#[test]
fn manual_reverify_failed_falls_back_or_stops() {
    let mut r = rig("refail", &["2.1.344", "2.1.345"], "2.1.345", Then::Pass);
    r.at(0);
    record_fail(&r.paths, "2.1.345");
    let turn = r.at(600);
    assert_eq!(
        has(
            &turn.lines,
            "正在用的 Claude Code 2.1.345 手動重驗沒過：退回上一個驗過的 2.1.344"
        ),
        1,
        "{:?}",
        turn.lines
    );
    assert!(r.slot_is("2.1.344"));
    let mut r = rig("refail-one", &["2.1.345"], "2.1.345", Then::Pass);
    r.at(0);
    record_fail(&r.paths, "2.1.345");
    let (code, why) = r.at(600).exit.unwrap();
    assert_eq!(code, exit::CLAUDE_UNTESTED);
    assert!(why.contains("手動重驗沒過"), "{why}");
    assert!(!why.contains("不見了"), "{why}");
}

/// 換版前新版拿自己那套檢查先驗正在用的那一版、沒過：還在跑的這一支照用它，不退回、不停。
/// `look` 改回不看是哪一套檢查判的，這支會紅。
#[test]
fn a_fail_from_another_check_does_not_touch_the_version_in_use() {
    let mut r = rig("other-check", &["2.1.345"], "2.1.345", Then::Pass);
    r.at(0);
    {
        let held = take_lock_retrying(&r.paths);
        let (mut rec, _) = read_record(&r.paths).unwrap();
        rec.failed.push(Failed {
            version: "2.1.345".to_string(),
            at: NOW,
            item: 6,
            reason: "新版的檢查沒過".to_string(),
            report: r.paths.reports().join("other.txt"),
            check_print: "別套".to_string(),
        });
        write_record(&held, &r.paths, &rec).unwrap();
    }
    assert_eq!(r.at(600), Turn::default(), "照用、不印");
    // 自己那筆驗過剛好也不在（有人手動重驗、沒驗成）：一樣照用。
    {
        let held = take_lock_retrying(&r.paths);
        let (mut rec, _) = read_record(&r.paths).unwrap();
        rec.not_verified("2.1.345", NOW, true);
        write_record(&held, &r.paths, &rec).unwrap();
    }
    assert_eq!(r.at(1200), Turn::default(), "照用、不印");
    assert!(r.slot_is("2.1.345"));
}

/// 正在用的那版手動重驗沒過、退回上一版：沒過的紀錄要留著，下一次看版本不在背景重驗它（剛好過了會換回有問題的那版）。
/// `prune` 連現在這套檢查寫的沒過一起清，這支會紅。
#[test]
fn a_failed_version_is_not_verified_again_after_falling_back() {
    let mut r = rig(
        "refail-keep",
        &["2.1.344", "2.1.345"],
        "2.1.345",
        Then::Pass,
    );
    r.at(0);
    record_fail(&r.paths, "2.1.345");
    r.at(600);
    assert!(r.slot_is("2.1.344"));
    r.at(1200);
    assert_eq!(r.keeper.verifying(), None);
    assert!(r.fake.calls().is_empty(), "不自動重驗");
    let (rec, _) = read_record(&r.paths).unwrap();
    assert!(rec.failed_now("2.1.345").is_some(), "{rec:?}");
}

#[test]
fn manual_reverify_not_verified_keeps_using_and_still_sees_new_versions() {
    let mut r = rig("renotver", &["2.1.345"], "2.1.345", Then::Pass);
    r.at(0);
    {
        let held = take_lock_retrying(&r.paths);
        let (mut rec, _) = read_record(&r.paths).unwrap();
        rec.not_verified("2.1.345", NOW, true);
        write_record(&held, &r.paths, &rec).unwrap();
    }
    let turn = r.at(600);
    assert_eq!(turn, Turn::default(), "繼續用、不印");
    r.on_path("2.1.346");
    r.at(1200);
    assert_eq!(r.keeper.verifying(), Some("2.1.346"), "照常看新版");
    let lines = r.settle(1200);
    assert_eq!(has(&lines, "換到 Claude Code 2.1.346"), 1, "{lines:?}");
}

#[test]
fn unreadable_record_keeps_using_without_verifying_or_stops_if_copy_gone() {
    let mut r = rig("badrec", &["2.1.345"], "2.1.346", Then::Pass);
    std::fs::write(r.paths.record(), "{ 寫壞了").unwrap();
    let turn = r.at(0);
    assert_eq!(turn.exit, None);
    assert_eq!(has(&turn.lines, "讀不懂"), 1, "{:?}", turn.lines);
    assert_eq!(
        has(&turn.lines, "當成空的"),
        0,
        "開著時不照那句做：{:?}",
        turn.lines
    );
    assert_eq!(has(&turn.lines, "先照舊用驗過的 2.1.345"), 1);
    assert_eq!(r.keeper.verifying(), None, "不在背景驗（會把紀錄整份蓋掉）");
    assert!(r.at(600).lines.is_empty(), "只印一次");
    assert!(r.slot_is("2.1.345"));
    std::fs::remove_dir_all(r.copy("2.1.345").parent().unwrap()).unwrap();
    let (code, why) = r.at(601).exit.unwrap();
    assert_eq!(code, exit::CLAUDE_UNTESTED);
    assert!(why.contains("2.1.345 那一份不見了"), "{why}");
}

#[test]
fn deleted_record_keeps_using_and_verifies_or_switches_to_manual_one() {
    let mut r = rig("norec", &["2.1.345"], "2.1.346", Then::Pass);
    r.fake.hold(true);
    std::fs::remove_file(r.paths.record()).unwrap();
    let turn = r.at(0);
    assert_eq!(turn.exit, None);
    assert_eq!(
        r.keeper.verifying(),
        Some("2.1.346"),
        "紀錄被刪：照常在背景驗新版"
    );
    r.fake.hold(false);
    r.settle(0);
    assert!(r.slot_is("2.1.346"));
    // 紀錄又被刪掉，只剩人手動驗過的更新一版：換過去。
    let mut r = rig("norec-manual", &["2.1.345"], "2.1.345", Then::Pass);
    r.at(0);
    std::fs::remove_file(r.paths.record()).unwrap();
    r.on_path("2.1.347");
    seed_passed(&r.paths, &program(&r.dir, "2.1.347"), "2.1.347", NOW);
    assert_eq!(has(&r.at(600).lines, "換到 Claude Code 2.1.347"), 1);
    assert!(r.fake.calls().is_empty());
}

// ---- 頁頂提醒 ----

/// 新版沒過：開一則，原文就是印的那行；之後每輪不重寫；換到驗過的新版就收。
#[test]
fn failed_version_opens_the_alert_once_and_a_verified_one_clears_it() {
    let mut r = rig("alert-fail", &["2.1.345"], "2.1.346", Then::Fail);
    r.at(0);
    let lines = r.settle(0);
    let raw = r.alert.clone().expect("沒過要開提醒");
    assert!(
        raw.starts_with("Claude Code 2.1.346 沒過第 6 項（背景程式還在）：先用驗過的 2.1.345"),
        "{raw}"
    );
    assert_eq!(has(&lines, &raw), 1, "原文就是印的那行：{lines:?}");
    let writes = r.alert_writes;
    for s in [600, 1200] {
        assert_eq!(r.at(s).alert, None, "第 {s} 秒同一則不重寫");
    }
    assert_eq!(r.alert_writes, writes);
    r.on_path("2.1.347");
    seed_passed(&r.paths, &program(&r.dir, "2.1.347"), "2.1.347", NOW);
    let turn = r.at(1800);
    assert_eq!(has(&turn.lines, "換到 Claude Code 2.1.347"), 1);
    assert_eq!(turn.alert, Some(None), "換到驗過的就收");
    assert_eq!(r.alert, None);
}

/// 提醒跟印不印分開算：同一個原因第二次出現時不再印，提醒照樣換回那個原因的原文。
/// 拿掉 `want` 改成跟 `once` 一起（印了才開），這支在最後一段紅。
#[test]
fn alert_follows_the_reason_even_when_the_line_is_not_printed_again() {
    let mut r = rig("alert-again", &["2.1.345"], "2.1.346", Then::Fail);
    r.at(0);
    r.settle(0);
    let first = r.alert.clone().unwrap();
    assert!(first.contains("2.1.346 沒過"), "{first}");
    r.on_path("2.1.347");
    r.at(600);
    r.settle(600);
    let second = r.alert.clone().unwrap();
    assert!(second.contains("2.1.347 沒過"), "{second}");
    r.on_path("2.1.346");
    let turn = r.at(1200);
    assert!(turn.lines.is_empty(), "印過了：{:?}", turn.lines);
    assert_eq!(
        r.alert.as_deref(),
        Some(first.as_str()),
        "提醒換回 2.1.346 那則"
    );
}

/// 還沒驗、等再試的不動提醒（原文的分鐘數一直變，收起也收不住）；沒驗成 5 次與讀不到版本開。
#[test]
fn waiting_leaves_the_alert_alone_but_gave_up_and_unreadable_open_it() {
    let mut r = rig("alert-wait", &["2.1.345"], "2.1.346", Then::NotVerified);
    r.at(0);
    r.settle(0);
    r.at_now(600, NOW + HOUR / 2);
    assert_eq!(
        (r.alert.clone(), r.alert_writes),
        (None, 0),
        "還沒驗、等再試都不寫"
    );
    {
        let held = take_lock_retrying(&r.paths);
        let (mut rec, _) = read_record(&r.paths).unwrap();
        rec.unverified.insert(
            "2.1.346".to_string(),
            Unverified {
                tries: 5,
                next_at: NOW - HOUR,
                check_print: check_print(),
            },
        );
        write_record(&held, &r.paths, &rec).unwrap();
    }
    r.at(1200);
    assert!(
        r.alert
            .as_deref()
            .unwrap()
            .contains("沒驗成 5 次，不再自動試")
    );
    let bad = r.dir.join("v").join("bad");
    std::fs::create_dir_all(&bad).unwrap();
    worker_common::ready_script(&bad.join("claude"), "exit 3\n");
    point(&r.link, &bad.join("claude"));
    r.at(1800);
    assert!(
        r.alert
            .as_deref()
            .unwrap()
            .contains("讀不到 Claude Code 的版本")
    );
}

/// 背景驗當掉、驗完卻沒結果、紀錄讀不懂：各開一則。
#[test]
fn crash_no_result_and_unreadable_record_open_the_alert() {
    let mut r = rig("alert-crash", &["2.1.345"], "2.1.346", Then::Panic);
    r.at(0);
    r.settle(0);
    assert!(
        r.alert
            .as_deref()
            .unwrap()
            .contains("背景驗 Claude Code 2.1.346 當掉了")
    );
    let mut r = rig("alert-norec", &["2.1.345"], "2.1.346", Then::NoRecord);
    r.at(0);
    r.settle(0);
    assert!(r.alert.as_deref().unwrap().contains("紀錄裡卻沒有結果"));
    let mut r = rig("alert-badrec", &["2.1.345"], "2.1.346", Then::Pass);
    std::fs::write(r.paths.record(), "{ 寫壞了").unwrap();
    r.at(0);
    assert!(
        r.alert
            .as_deref()
            .unwrap()
            .contains("先照舊用驗過的 2.1.345")
    );
}

/// 退回上一個：開一則；之後看到「用正在用的」（就是退回的那份）不收，換到別版才收。
#[test]
fn fallback_opens_the_alert_until_another_version_is_used() {
    let mut r = rig("alert-gone", &["2.1.344", "2.1.345"], "2.1.345", Then::Pass);
    r.at(0);
    std::fs::remove_dir_all(r.copy("2.1.345").parent().unwrap()).unwrap();
    r.at(1);
    let raw = r.alert.clone().unwrap();
    assert!(raw.contains("退回上一個驗過的 2.1.344"), "{raw}");
    r.on_path("2.1.344");
    r.at(600);
    assert_eq!(
        r.alert.as_deref(),
        Some(raw.as_str()),
        "用的還是退回的那份：不收"
    );
    r.on_path("2.1.347");
    seed_passed(&r.paths, &program(&r.dir, "2.1.347"), "2.1.347", NOW);
    r.at(1200);
    assert_eq!(r.alert, None, "換到別版才收");
}

// ---- 停 ----

#[test]
fn finish_stops_the_background_verify_without_recording() {
    let mut r = rig("finish", &["2.1.345"], "2.1.346", Then::Pass);
    r.fake.hold(true);
    r.at(0);
    assert_eq!(r.keeper.verifying(), Some("2.1.346"));
    let before = read_record(&r.paths).unwrap().0;
    let mut out = Vec::new();
    let Rig { keeper, paths, .. } = r;
    keeper.finish(&mut |l| out.push(l.to_string()));
    assert_eq!(has(&out, "等背景驗收掉驗的工人"), 1, "{out:?}");
    assert_eq!(read_record(&paths).unwrap().0, before, "紀錄沒寫");
}
