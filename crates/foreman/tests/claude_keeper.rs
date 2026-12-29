//! 控制程式開著時管 Claude Code 版本（`claude_keeper.rs` 的 `Keeper`）：什麼時候看版本、背景驗怎麼起與收、換版、退回、原因只印一次；
//! 手上一個能用的都沒有時只停 AI（那一格清空、印「AI 沒在跑」、開頁頂提醒），有了自己接上。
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
#[path = "claude_stage/idle.rs"]
mod claude_idle;
mod worker_common;

use claude_fake::{fake_claude_version, seed_passed, take_lock_retrying};
use foreman::claude_keeper::{
    IDLE_HEAD, Idle, Keeper, Pinned, READY_HEAD, Turn, Verify, Whereabouts, check_cmd, idle_text,
    keep_two,
};
use foreman::claude_versions::{
    Detector, Failed, Paths, Unverified, ask_version, read_record, write_record,
};
use foreman::cmd_claude_check::{Verdict, check_print};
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
    /// 鎖檔開不了。
    NoLock,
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
            Then::NoLock => Verdict::NoLock("開不了 /x/lock：Permission denied".to_string()),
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

/// `passed` 依序驗過（越後面越晚驗），正在用最後一個，空的就是手上沒有版本；PATH 上是 `on_path`。
fn rig(name: &str, passed: &[&str], on_path: &str, then: Then) -> Rig {
    rig_said(name, passed, on_path, then, BTreeSet::new())
}

fn rig_said(name: &str, passed: &[&str], on_path: &str, then: Then, said: BTreeSet<String>) -> Rig {
    rig_held(name, passed, on_path, then, said, None)
}

/// `held` 是開場拿不到驗的鎖的原因。
fn rig_held(
    name: &str,
    passed: &[&str],
    on_path: &str,
    then: Then,
    said: BTreeSet<String>,
    held: Option<Idle>,
) -> Rig {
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
    point(&link, &program(&dir, on_path));
    let (record, _) = read_record(&paths).unwrap();
    let pinned_one = using.map(|v| record.passed(v).unwrap().clone());
    // 開場 `pin` 讀過一次版本：交給 `Keeper` 的偵測器已經記得 PATH 上那支。
    let mut detector = Detector::default();
    detector.detect(&link);
    let slot = AiProgram::new((pinned_one.as_ref()).map(|p| p.path.to_string_lossy().into_owned()));
    let fake = Fake::new(then);
    let keeper = Keeper::new(
        paths.clone(),
        whereabouts(&dir),
        slot.clone(),
        Pinned {
            using: pinned_one,
            detector,
            said,
            // 開場判斷是「用驗過的」那種：收掉（真的 `pin` 照判斷結果算，tests/cli_run_claude.rs 守）。
            alert: Some(None),
            held,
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

/// 在 `<dir>/path` 底下找 `claude`；指令要帶的那幾樣。
fn whereabouts(dir: &Path) -> Whereabouts {
    Whereabouts {
        path_env: dir.join("path").to_string_lossy().into_owned(),
        exe: PathBuf::from("/opt/foreman"),
        db: dir.join("foreman.db"),
        prepend: Some("/opt/guard".to_string()),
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

    /// 現在開著的提醒是不是「AI 沒在跑」、含 `part`，而且那一格是空的。
    fn idle_is(&self, part: &str) {
        let raw = self.alert.clone().unwrap_or_default();
        assert!(raw.starts_with(IDLE_HEAD) && raw.contains(part), "{raw}");
        assert_eq!(self.slot.get(), None, "{part}：那一格要是空的");
        assert!(self.keeper.using().is_none());
    }

    /// 刪掉驗過的那一份。
    fn delete(&self, version: &str) {
        std::fs::remove_dir_all(self.copy(version).parent().unwrap()).unwrap();
    }

    /// 把 `version` 記成沒驗成 `tries` 次、`next_at` 再試。
    fn unverified(&self, version: &str, tries: u32, next_at: i64) {
        let held = take_lock_retrying(&self.paths);
        let (mut rec, _) = read_record(&self.paths).unwrap();
        rec.unverified.insert(
            version.to_string(),
            Unverified {
                tries,
                next_at,
                check_print: check_print(),
            },
        );
        write_record(&held, &self.paths, &rec).unwrap();
    }

    fn copy(&self, version: &str) -> PathBuf {
        self.paths.copy(version)
    }

    fn slot_is(&self, version: &str) -> bool {
        self.slot.get() == Some(self.copy(version).to_string_lossy().into_owned())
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
    assert_eq!(r.keeper.using().unwrap().version, "2.1.346");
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
fn copy_in_use_deleted_falls_back_or_holds_the_ai() {
    let mut r = rig("gone", &["2.1.344", "2.1.345"], "2.1.345", Then::Pass);
    r.at(0);
    std::fs::remove_dir_all(r.copy("2.1.345").parent().unwrap()).unwrap();
    // 沒到 10 分鐘也馬上看。
    let turn = r.at(1);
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
    // 只剩一份也被刪：那一格清空，先說是哪一份不見了，再說 AI 沒在跑；同一輪就在背景驗 PATH 上那支。
    r.delete("2.1.344");
    r.fake.hold(true);
    let turn = r.at(2);
    let gone = "正在用的 Claude Code 2.1.344 那一份不見了，也沒有別的驗過的版本";
    let at = |part: &str| turn.lines.iter().position(|l| l.contains(part));
    assert!(
        at(gone).unwrap() < at(IDLE_HEAD).unwrap(),
        "{:?}",
        turn.lines
    );
    r.idle_is("正在驗 Claude Code 2.1.345（約 3 分半）");
    r.fake.hold(false);
    let lines = r.settle(2);
    assert_eq!(has(&lines, READY_HEAD), 1, "{lines:?}");
    assert!(r.slot_is("2.1.345"));
    assert_eq!(r.alert, None, "接上就收");
}

/// 開場拿不到鎖、手上有版本照跑，很久以後最後一份才被刪：寫自己正在驗，不寫那時候的原因。
/// `lose` 不清 `held` 會紅。
#[test]
fn an_old_lock_problem_is_not_the_reason_later() {
    for (name, held) in [
        ("old-busy", Idle::Elsewhere),
        ("old-lock", Idle::Lock("開不了 /x/lock".to_string())),
    ] {
        let mut r = rig_held(
            name,
            &["2.1.345"],
            "2.1.345",
            Then::Pass,
            BTreeSet::new(),
            Some(held),
        );
        r.at(0);
        r.delete("2.1.345");
        r.fake.hold(true);
        r.at(7200);
        r.idle_is("正在驗 Claude Code 2.1.345（約 3 分半）");
        r.fake.hold(false);
        r.settle(7200);
        assert!(r.slot_is("2.1.345"));
    }
}

/// PATH 上那版驗到當掉、手上沒有版本；人手動驗過舊的一版接上：頁頂換成「先用驗過的」那則，不再驗當掉的那版。
/// `check_newer` 拿掉補開提醒那段會紅。
#[test]
fn connecting_to_an_older_one_still_tells_that_the_newer_crashed() {
    let mut r = rig("crash-then-older", &[], "2.1.346", Then::Panic);
    r.at(0);
    r.settle(0);
    r.idle_is("驗 Claude Code 2.1.346 到一半 foreman 自己出錯");
    seed_passed(&r.paths, &program(&r.dir, "2.1.345"), "2.1.345", NOW);
    let turn = r.at(60);
    assert_eq!(has(&turn.lines, READY_HEAD), 1, "{:?}", turn.lines);
    assert!(r.slot_is("2.1.345"));
    let raw = r.alert.clone().expect("提醒要開著");
    assert!(
        raw.contains("2.1.346 當掉了") && raw.contains("先用驗過的 2.1.345"),
        "{raw}"
    );
    assert_eq!(r.fake.calls().len(), 1);
}

/// 原因有好幾行也只印一行：換版腳本一行一行認，斷成兩行就認不到後半。
#[test]
fn a_reason_with_line_breaks_stays_on_one_line() {
    let line = idle_text(&Idle::Lock("第一行\n  第二行".to_string()), "x");
    assert!(line.contains("（第一行 第二行）"), "{line}");
    assert!(!line.contains('\n'), "{line}");
}

#[test]
fn manual_reverify_failed_falls_back_or_holds_the_ai() {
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
    let turn = r.at(600);
    assert_eq!(
        has(&turn.lines, "2.1.345 手動重驗沒過，也沒有別的驗過的版本"),
        1
    );
    assert_eq!(has(&turn.lines, "不見了"), 0, "{:?}", turn.lines);
    r.idle_is("Claude Code 2.1.345 沒過第 6 項（原因：背景程式還在）");
    assert!(r.fake.calls().is_empty(), "沒過的不自動重驗");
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
fn unreadable_record_keeps_using_without_verifying_until_the_copy_is_gone() {
    let mut r = rig("badrec", &["2.1.345"], "2.1.346", Then::Pass);
    std::fs::write(r.paths.record(), "{ 寫壞了").unwrap();
    let turn = r.at(0);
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
    // 那一份也不見了：沒有要保護的了，內容壞掉的紀錄當成空的、在背景重驗，跟開場一樣。
    r.delete("2.1.345");
    assert_eq!(has(&r.at(601).lines, "2.1.345 那一份不見了"), 1);
    r.idle_is("正在驗 Claude Code 2.1.346");
    r.settle(601);
    assert!(r.slot_is("2.1.346"));
}

#[test]
fn deleted_record_keeps_using_and_verifies_or_switches_to_manual_one() {
    let mut r = rig("norec", &["2.1.345"], "2.1.346", Then::Pass);
    r.fake.hold(true);
    std::fs::remove_file(r.paths.record()).unwrap();
    r.at(0);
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

// ---- 手上一個能用的都沒有 ----

/// 一份驗過的都沒有：第一輪就在背景驗、說正在驗；過了自己接上、收掉提醒，之後照舊十分鐘看一次。
#[test]
fn nothing_verified_checks_in_background_then_connects() {
    let mut r = rig("idle-pass", &[], "2.1.346", Then::Pass);
    r.fake.hold(true);
    let turn = r.at(0);
    r.idle_is("正在驗 Claude Code 2.1.346（約 3 分半），過了自己接著跑");
    assert_eq!(
        turn.lines,
        vec![r.alert.clone().unwrap()],
        "印的跟提醒同一句"
    );
    for s in [60, 120, 180] {
        assert_eq!(r.at(s), Turn::default(), "第 {s} 秒同一句不重印、不重寫");
    }
    r.wait_calls(1);
    r.fake.hold(false);
    let lines = r.settle(181);
    let ready = format!(
        "{READY_HEAD}用 Claude Code 2.1.346，驗過的那一份：{}",
        r.copy("2.1.346").display()
    );
    assert!(lines.contains(&ready), "{lines:?}");
    assert!(r.slot_is("2.1.346"));
    assert_eq!(r.alert, None);
    assert_eq!(r.fake.calls().len(), 1);
    // 接上之後不再每分鐘看。
    r.on_path("2.1.347");
    r.at(400);
    assert_eq!(r.keeper.verifying(), None, "沒到 10 分鐘");
}

/// 驗了沒過、沒驗成、試完五次：各自寫原因、不自己亂驗；沒驗成的到時間自己再試。
#[test]
fn each_verdict_is_told_with_the_command() {
    let mut r = rig("idle-fail", &[], "2.1.346", Then::Fail);
    r.at(0);
    r.settle(0);
    r.idle_is("沒過第 6 項（原因：背景程式還在）。同一版不會自己再試");
    r.idle_is(" claude-check --candidate ");
    for s in [60, 120, 600] {
        assert_eq!(r.at(s), Turn::default());
    }
    assert_eq!(r.fake.calls().len(), 1, "沒過不自動重驗");

    let mut r = rig("idle-wait", &[], "2.1.346", Then::NotVerified);
    r.at(0);
    r.settle(0);
    r.idle_is("沒驗成（斷線、額度用完這類）");
    let writes = r.alert_writes;
    for i in 1..=30 {
        r.at_now(60 * i, NOW + i64::try_from(i).unwrap() * 60_000);
    }
    assert_eq!(r.alert_writes, writes, "等 30 分鐘同一則不重寫");
    r.fake.set(Then::Pass);
    r.at_now(3600, NOW + HOUR);
    assert_eq!(r.keeper.verifying(), Some("2.1.346"), "到了時間自己再試");
    r.settle(3600);
    assert!(r.slot_is("2.1.346"));

    let mut r = rig("idle-gaveup", &[], "2.1.346", Then::Pass);
    r.unverified("2.1.346", 5, NOW - HOUR);
    r.at(0);
    r.idle_is("試了 5 次都沒驗成，不再自己試");
    assert!(r.fake.calls().is_empty());
}

/// 有人在終端機手動驗好：一分鐘內接上，不用重開。`LOST_EVERY` 換成平常的十分鐘會紅。
#[test]
fn manual_pass_connects_within_a_minute() {
    let mut r = rig("idle-manual", &[], "2.1.346", Then::Fail);
    r.at(0);
    r.settle(0);
    seed_passed(&r.paths, &program(&r.dir, "2.1.346"), "2.1.346", NOW);
    r.at(59);
    r.idle_is("沒過第 6 項");
    let turn = r.at(61);
    assert_eq!(has(&turn.lines, READY_HEAD), 1, "{:?}", turn.lines);
    assert_eq!(turn.alert, Some(None));
    assert!(r.slot_is("2.1.346"));
}

/// 手動驗好的是舊版、電腦上已經是更新的：接上舊版，同一輪就在背景驗新的；新的沒過就改開「先用驗過的」那則。
#[test]
fn an_older_manual_pass_connects_and_checks_the_newer_one_at_once() {
    let mut r = rig("idle-older", &[], "2.1.346", Then::NotVerified);
    r.at(0);
    r.settle(0);
    seed_passed(&r.paths, &program(&r.dir, "2.1.345"), "2.1.345", NOW);
    r.on_path("2.1.347");
    r.fake.set(Then::Fail);
    let turn = r.at(60);
    assert_eq!(has(&turn.lines, READY_HEAD), 1, "{:?}", turn.lines);
    assert!(r.slot_is("2.1.345"));
    assert_eq!(r.keeper.verifying(), Some("2.1.347"), "同一輪就起");
    assert_eq!(r.alert, None, "AI 沒在跑那則收掉");
    r.settle(60);
    let raw = r.alert.clone().unwrap();
    assert!(
        raw.contains("2.1.347 沒過第 6 項") && raw.contains("先用驗過的 2.1.345"),
        "{raw}"
    );
    assert!(r.slot_is("2.1.345"));
}

/// 找不到 `claude`、問不出版本：寫明要裝好；裝好之後一分鐘內接著驗、接上。
#[test]
fn a_claude_installed_later_is_found() {
    let mut r = rig("idle-none", &[], "2.1.346", Then::Pass);
    std::fs::remove_file(&r.link).unwrap();
    r.at(0);
    r.idle_is("沒有能用的 Claude Code（找不到 claude");
    let bad = r.dir.join("v").join("bad");
    std::fs::create_dir_all(&bad).unwrap();
    worker_common::ready_script(&bad.join("claude"), "exit 3\n");
    point(&r.link, &bad.join("claude"));
    r.at(60);
    r.idle_is("--version 結束碼 3");
    assert!(r.fake.calls().is_empty());
    r.on_path("2.1.346");
    r.at(120);
    r.idle_is("正在驗");
    r.settle(120);
    assert!(r.slot_is("2.1.346"));
}

/// 手上有驗過的、`claude` 卻找不到了：照用舊的。
#[test]
fn a_missing_claude_does_not_stop_the_verified_copy() {
    let mut r = rig("none-old", &["2.1.345"], "2.1.345", Then::Pass);
    std::fs::remove_file(&r.link).unwrap();
    r.at(0);
    assert!(r.slot_is("2.1.345"));
    assert!(r.alert.clone().unwrap().contains("先用驗過的 2.1.345"));
}

/// 版本紀錄讀不到（權限、磁碟；這裡放成資料夾）：不驗、寫是哪個檔；修好一分鐘內接著驗。
#[test]
fn an_unreadable_record_holds_until_fixed() {
    let mut r = rig("idle-record", &[], "2.1.346", Then::Pass);
    let _ = std::fs::remove_file(r.paths.record());
    std::fs::create_dir_all(r.paths.record()).unwrap();
    r.at(0);
    r.idle_is(&r.paths.record().display().to_string());
    assert!(r.fake.calls().is_empty() && r.keeper.verifying().is_none());
    std::fs::remove_dir_all(r.paths.record()).unwrap();
    r.at(60);
    r.settle(60);
    assert!(r.slot_is("2.1.346"));
}

/// 別人在驗、鎖檔開不了：連續幾分鐘句子不變、提醒只寫一次（不跟「正在驗」來回換）；好了照樣接上。
#[test]
fn a_held_lock_is_told_once_and_retried_every_minute() {
    for (then, part) in [
        (Then::Busy, "另一個驗 Claude Code 正在跑，等它跑完"),
        (Then::NoLock, "要先占住的檔開不了（開不了 /x/lock"),
    ] {
        let mut r = rig(&format!("idle-{then:?}"), &[], "2.1.346", then);
        r.at(0);
        r.settle(0);
        r.idle_is(part);
        let writes = r.alert_writes;
        for s in [60, 120, 180] {
            r.at(s);
            let lines = r.settle(s);
            assert!(lines.is_empty(), "{then:?} 第 {s} 秒：{lines:?}");
        }
        assert_eq!(r.alert_writes, writes, "{then:?}");
        assert_eq!(r.fake.calls().len(), 4, "{then:?}：每分鐘試一次");
        r.fake.set(Then::Pass);
        r.at(240);
        r.settle(240);
        assert!(r.slot_is("2.1.346"), "{then:?}");
    }
}

/// 手上有驗過的時鎖檔開不了：照用，不當成驗過沒結果，下次看版本照樣再試。
#[test]
fn an_unopenable_lock_does_not_blacklist_the_new_version() {
    let mut r = rig("lock-old", &["2.1.345"], "2.1.346", Then::NoLock);
    r.at(0);
    r.settle(0);
    assert!(r.slot_is("2.1.345"));
    r.fake.set(Then::Pass);
    r.at(600);
    assert_eq!(r.keeper.verifying(), Some("2.1.346"));
    r.settle(600);
    assert!(r.slot_is("2.1.346"));
}

/// 背景驗當掉、驗完沒結果：說原因、不再驗這一版。先當掉、之後最後一份才被刪的，也說得出是當掉。
#[test]
fn crash_and_no_result_are_told_and_not_retried() {
    for (then, part) in [
        (Then::Panic, "到一半 foreman 自己出錯"),
        (Then::NoRecord, "驗完卻沒留下結果"),
    ] {
        let mut r = rig(&format!("idle-{then:?}"), &[], "2.1.346", then);
        r.at(0);
        r.settle(0);
        r.idle_is(part);
        for s in [60, 120] {
            assert_eq!(r.at(s), Turn::default(), "{then:?}");
        }
        assert_eq!(r.fake.calls().len(), 1, "{then:?}");
    }
    let mut r = rig("crash-then-gone", &["2.1.345"], "2.1.346", Then::Panic);
    r.at(0);
    r.settle(0);
    r.delete("2.1.345");
    r.at(1);
    r.idle_is("驗 Claude Code 2.1.346 到一半 foreman 自己出錯");
    assert_eq!(r.fake.calls().len(), 1);
}

/// 停、好、又停在同一句：第二次照樣印，換版腳本才不會把停著的當成在跑。
#[test]
fn the_same_reason_is_printed_again_after_recovering() {
    let mut r = rig("idle-again", &[], "2.1.346", Then::Fail);
    r.at(0);
    r.settle(0);
    let first = r.alert.clone().unwrap();
    let good = seed_passed(&r.paths, &program(&r.dir, "2.1.346"), "2.1.346", NOW);
    r.at(60);
    assert!(r.slot_is("2.1.346"));
    record_fail(&r.paths, "2.1.346");
    std::fs::remove_dir_all(good.parent().unwrap()).unwrap();
    let turn = r.at(61);
    assert_eq!(has(&turn.lines, &first), 1, "{:?}", turn.lines);
    r.idle_is("沒過第 6 項");
}

/// 印給人貼的指令：拆回參數，`claude-check` 讀得懂、四樣都在；路徑有空白時有引號。沒給那道擋時看得出少了什麼。
#[test]
fn the_command_can_be_pasted() {
    let (exe, program, db) = (
        Path::new("/opt/my tools/foreman"),
        Path::new("/home/u/.local/bin/claude"),
        Path::new("/data dir/foreman.db"),
    );
    let cmd = check_cmd(exe, program, db, Some("/opt/guard dir"));
    let version = "2.1.346".to_string();
    let line = idle_text(&Idle::GaveUp { version, tries: 5 }, &cmd);
    // 網頁在句尾加的字一起複製到也只是註解。
    let pasted = format!(
        "{}（3 分鐘前開始）",
        line.split("在終端機貼：").nth(1).unwrap()
    );
    let out = std::process::Command::new("sh")
        .args(["-c", &format!("set -- {pasted}\nprintf '%s\\n' \"$@\"")])
        .output()
        .unwrap();
    let text = String::from_utf8(out.stdout).unwrap();
    let words: Vec<&str> = text.lines().collect();
    assert_eq!(words[..2], [exe.to_str().unwrap(), "claude-check"], "{cmd}");
    let args: Vec<std::ffi::OsString> = words[2..].iter().map(Into::into).collect();
    let opts = foreman::cmd_claude_check::parse(&args).unwrap();
    assert_eq!(opts.candidate, program);
    assert_eq!(opts.db.as_deref(), Some(db));
    assert_eq!(opts.prepend.as_deref(), Some(Path::new("/opt/guard dir")));
    assert!(check_cmd(exe, program, db, None).contains("--ai-path-prepend <放 7 天那道擋"));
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

/// 真的叫 Claude Code 的測試等重驗時：只有「正在驗」那兩種繼續等，其他每一種原因都馬上失敗；後來好了的不算。
#[test]
fn the_real_tests_wait_only_while_it_is_being_checked() {
    let version = "9.9.9".to_string();
    let x = "x".to_string();
    let said = |why: &Idle| format!("網頁：http://x/\n{}\n巡查開始：\n", idle_text(why, "x"));
    for why in [
        Idle::Checking {
            version: version.clone(),
        },
        Idle::Elsewhere,
    ] {
        assert_eq!(claude_idle::gave_up(&said(&why)), None, "{why:?}");
    }
    let next_at = 1;
    for why in [
        Idle::Waiting {
            version: version.clone(),
            next_at,
        },
        Idle::GaveUp {
            version: version.clone(),
            tries: 5,
        },
        Idle::NoProgram(x.clone()),
        Idle::Record(x.clone()),
        Idle::Lock(x),
        Idle::Crashed {
            version: version.clone(),
        },
        Idle::NoResult { version },
    ] {
        let mut all = said(&why);
        assert_eq!(
            claude_idle::gave_up(&all),
            Some(idle_text(&why, "x").as_str())
        );
        all.push_str(READY_HEAD);
        assert_eq!(claude_idle::gave_up(&all), None, "後來好了");
    }
    assert_eq!(claude_idle::gave_up("巡查開始：\n"), None);
}
