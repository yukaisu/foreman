//! Claude Code 版本紀錄與判斷表（`claude_versions.rs`）：拿到一個候選版本時用哪一份、要不要驗、要不要停。
//!
//! 邊界：判斷表是純函式，「複製的那份在不在」由測試傳；紀錄檔、鎖、複製、`--version` 用真的檔與假的 `claude` 小腳本。
//! 保護不到：真的 Claude Code 的 `--version` 長什麼樣（tests/claude_real.rs 跑）；控制程式怎麼照判斷表做（tests/cli_run_claude.rs）。
#![allow(clippy::unwrap_used, clippy::expect_used)]

mod claude_fake;
mod worker_common;

use foreman::claude_versions::{
    Action, Candidate, Detector, Failed, LockError, Passed, Paths, RETRY_HOURS, Record, Staged,
    Why, ask_version, decide, discard, latest_other, looks_like_key, parse_version, promote, prune,
    read_record, stage, stamp, take_lock, write_record,
};
use foreman::cmd_claude_check::{TITLES, check_parts, check_print, print_of};
use foreman::worker::claude::{FIXED, HELLO, RESULT_SCHEMA};
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use worker_common::{ready_script, temp_dir};

const NOW: i64 = 1_800_000_000_000;
const HOUR: i64 = 3_600_000;

fn passed(version: &str, at: i64) -> Passed {
    Passed {
        version: version.to_string(),
        source: PathBuf::from(format!("/v/{version}")),
        path: PathBuf::from(format!("/copy/bin/{version}/claude")),
        checked_at: at,
        report: PathBuf::from(format!("/r/{version}.txt")),
        check_print: check_print(),
    }
}

fn failed(version: &str) -> Failed {
    Failed {
        version: version.to_string(),
        at: NOW - HOUR,
        item: 6,
        reason: "背景程式還在".to_string(),
        report: PathBuf::from("/r/x.txt"),
        check_print: check_print(),
    }
}

fn cand(version: &str) -> Candidate {
    Candidate::Version {
        version: version.to_string(),
        real: PathBuf::from(format!("/v/{version}")),
    }
}

/// 全部複製的那份都在。
fn all(_: &Path) -> bool {
    true
}

/// 驗過一個舊版 2.1.345 的紀錄。
fn with_old() -> Record {
    let mut r = Record::empty();
    r.pass(passed("2.1.345", NOW - 10 * HOUR));
    r
}

// ---- 判斷表每一列 ----

#[test]
fn candidate_passed_and_present_is_used() {
    let mut r = with_old();
    r.pass(passed("2.1.346", NOW - HOUR));
    assert_eq!(
        decide(&r, &cand("2.1.346"), NOW, None, &all),
        Action::Use(passed("2.1.346", NOW - HOUR))
    );
    // 巡查中（正在用舊的）、人手動驗過了新的：換過去。
    assert_eq!(
        decide(&r, &cand("2.1.346"), NOW, Some("2.1.345"), &all),
        Action::Use(passed("2.1.346", NOW - HOUR))
    );
}

#[test]
fn candidate_passed_but_copy_missing_counts_as_not_checked() {
    let mut r = with_old();
    r.pass(passed("2.1.346", NOW - HOUR));
    let present = |p: &Path| !p.to_string_lossy().contains("2.1.346");
    assert_eq!(
        decide(&r, &cand("2.1.346"), NOW, None, &present),
        Action::Keep {
            using: passed("2.1.345", NOW - 10 * HOUR),
            why: Why::NotChecked {
                version: "2.1.346".to_string()
            }
        }
    );
    // 紀錄檔那邊也拿掉。
    assert_eq!(r.forget_missing(&present), vec!["2.1.346".to_string()]);
    assert!(r.passed("2.1.346").is_none());
    // 一個舊的都沒有：先不起 AI、在背景驗。
    let mut lone = Record::empty();
    lone.pass(passed("2.1.346", NOW - HOUR));
    assert_eq!(
        decide(&lone, &cand("2.1.346"), NOW, None, &|_| false),
        Action::CheckNow {
            version: "2.1.346".to_string()
        }
    );
}

#[test]
fn not_checked_with_old_keeps_old_without_old_checks_now() {
    assert_eq!(
        decide(&with_old(), &cand("2.1.346"), NOW, None, &all),
        Action::Keep {
            using: passed("2.1.345", NOW - 10 * HOUR),
            why: Why::NotChecked {
                version: "2.1.346".to_string()
            }
        }
    );
    assert_eq!(
        decide(&Record::empty(), &cand("2.1.346"), NOW, None, &all),
        Action::CheckNow {
            version: "2.1.346".to_string()
        }
    );
}

#[test]
fn old_is_the_latest_checked_other_present_version() {
    let mut r = Record::empty();
    r.pass(passed("2.1.340", NOW - 30 * HOUR));
    r.pass(passed("2.1.345", NOW - 10 * HOUR));
    r.pass(passed("2.1.344", NOW - 20 * HOUR));
    let Action::Keep { using, .. } = decide(&r, &cand("2.1.346"), NOW, None, &all) else {
        panic!("應該用舊的")
    };
    assert_eq!(using.version, "2.1.345");
    // 最晚驗的那份不在：挑次晚的。
    let present = |p: &Path| !p.to_string_lossy().contains("2.1.345");
    let Action::Keep { using, .. } = decide(&r, &cand("2.1.346"), NOW, None, &present) else {
        panic!("應該用舊的")
    };
    assert_eq!(using.version, "2.1.344");
}

#[test]
fn unverified_try_1_to_4_retries_when_due() {
    for tries in 1..=4u32 {
        let mut r = with_old();
        for _ in 0..tries {
            r.not_verified("2.1.346", NOW - 100 * HOUR, false);
        }
        assert_eq!(r.unverified["2.1.346"].tries, tries);
        // 時間到了：再驗。
        assert_eq!(
            decide(&r, &cand("2.1.346"), NOW, None, &all),
            Action::Keep {
                using: passed("2.1.345", NOW - 10 * HOUR),
                why: Why::NotChecked {
                    version: "2.1.346".to_string()
                }
            },
            "第 {tries} 次沒驗成、時間到了"
        );
        r.passed.clear();
        assert_eq!(
            decide(&r, &cand("2.1.346"), NOW, None, &all),
            Action::CheckNow {
                version: "2.1.346".to_string()
            },
            "第 {tries} 次沒驗成、時間到了、沒有舊的"
        );
    }
}

#[test]
fn unverified_waits_for_its_next_time() {
    let mut r = with_old();
    r.not_verified("2.1.346", NOW, false);
    let next = NOW + RETRY_HOURS[0] * HOUR;
    assert_eq!(r.unverified["2.1.346"].next_at, next);
    let waiting = Why::Waiting {
        version: "2.1.346".to_string(),
        next_at: next,
    };
    assert_eq!(
        decide(&r, &cand("2.1.346"), next - 1, None, &all),
        Action::Keep {
            using: passed("2.1.345", NOW - 10 * HOUR),
            why: waiting.clone()
        }
    );
    // 沒有舊的：AI 停著（不驗）。
    let mut lone = Record::empty();
    lone.not_verified("2.1.346", NOW, false);
    assert_eq!(
        decide(&lone, &cand("2.1.346"), next - 1, None, &all),
        Action::Stop(waiting)
    );
    // 剛好到時間：再驗。
    assert_eq!(
        decide(&lone, &cand("2.1.346"), next, None, &all),
        Action::CheckNow {
            version: "2.1.346".to_string()
        }
    );
}

#[test]
fn retry_gaps_follow_the_table() {
    let mut r = Record::empty();
    for (i, gap) in RETRY_HOURS.iter().enumerate() {
        r.not_verified("2.1.346", NOW, false);
        assert_eq!(
            r.unverified["2.1.346"].next_at,
            NOW + gap * HOUR,
            "第 {} 次",
            i + 1
        );
    }
    // 人手動跑的從第 1 次重算。
    r.not_verified("2.1.346", NOW, true);
    assert_eq!(r.unverified["2.1.346"].tries, 1);
}

#[test]
fn broken_try_counts_do_not_panic() {
    let mut r = Record::empty();
    r.unverified.insert(
        "2.1.346".to_string(),
        foreman::claude_versions::Unverified {
            tries: u32::MAX,
            next_at: 0,
            check_print: check_print(),
        },
    );
    r.not_verified("2.1.346", NOW, false);
    assert_eq!(r.unverified["2.1.346"].tries, u32::MAX);
    r.unverified.get_mut("2.1.346").unwrap().tries = 0;
    r.not_verified("2.1.346", NOW, false);
    assert_eq!(r.unverified["2.1.346"].tries, 1);
}

#[test]
fn unverified_after_all_retries_gives_up() {
    let mut r = with_old();
    // 最後一次記在現在：下次時間在未來，照樣判成停、不是等。
    for _ in 0..=RETRY_HOURS.len() {
        r.not_verified("2.1.346", NOW, false);
    }
    assert!(r.unverified["2.1.346"].next_at > NOW);
    let gave_up = Why::GaveUp {
        version: "2.1.346".to_string(),
        tries: RETRY_HOURS.len() as u32 + 1,
    };
    assert_eq!(
        decide(&r, &cand("2.1.346"), NOW, None, &all),
        Action::Keep {
            using: passed("2.1.345", NOW - 10 * HOUR),
            why: gave_up.clone()
        }
    );
    r.passed.clear();
    assert_eq!(
        decide(&r, &cand("2.1.346"), NOW, None, &all),
        Action::Stop(gave_up)
    );
}

#[test]
fn failed_keeps_old_or_stops_and_never_rechecks() {
    let mut r = with_old();
    r.fail(failed("2.1.346"));
    assert_eq!(
        decide(&r, &cand("2.1.346"), NOW + 1000 * HOUR, None, &all),
        Action::Keep {
            using: passed("2.1.345", NOW - 10 * HOUR),
            why: Why::Failed(failed("2.1.346"))
        }
    );
    let mut lone = Record::empty();
    lone.fail(failed("2.1.346"));
    assert_eq!(
        decide(&lone, &cand("2.1.346"), NOW, None, &all),
        Action::Stop(Why::Failed(failed("2.1.346")))
    );
}

#[test]
fn unreadable_version_keeps_old_or_stops() {
    let c = Candidate::Unreadable("--version 卡住".to_string());
    assert_eq!(
        decide(&with_old(), &c, NOW, None, &all),
        Action::Keep {
            using: passed("2.1.345", NOW - 10 * HOUR),
            why: Why::Unreadable("--version 卡住".to_string())
        }
    );
    assert_eq!(
        decide(&Record::empty(), &c, NOW, None, &all),
        Action::Stop(Why::Unreadable("--version 卡住".to_string()))
    );
}

#[test]
fn in_use_copy_gone_falls_back_or_stops() {
    let mut r = with_old();
    r.pass(passed("2.1.346", NOW - HOUR));
    let present = |p: &Path| !p.to_string_lossy().contains("2.1.346");
    // 候選是新的 2.1.347（還沒驗）、正在用的 2.1.346 那份不見：先退回 2.1.345。
    assert_eq!(
        decide(&r, &cand("2.1.347"), NOW, Some("2.1.346"), &present),
        Action::Fallback {
            gone: "2.1.346".to_string(),
            to: passed("2.1.345", NOW - 10 * HOUR)
        }
    );
    assert_eq!(
        decide(&r, &cand("2.1.347"), NOW, Some("2.1.346"), &|_| false),
        Action::Stop(Why::AllGone {
            gone: "2.1.346".to_string()
        })
    );
    // 候選驗過、那份在：直接用候選（不必先退回）。
    let mut both = r.clone();
    both.pass(passed("2.1.347", NOW));
    assert_eq!(
        decide(&both, &cand("2.1.347"), NOW, Some("2.1.346"), &present),
        Action::Use(passed("2.1.347", NOW))
    );
    // 讀不到候選的版本、正在用的那份不見：一樣退回。
    assert_eq!(
        decide(
            &r,
            &Candidate::Unreadable("卡住".to_string()),
            NOW,
            Some("2.1.346"),
            &present
        ),
        Action::Fallback {
            gone: "2.1.346".to_string(),
            to: passed("2.1.345", NOW - 10 * HOUR)
        }
    );
    // 正在用的那份在：照常。
    assert_eq!(
        decide(&r, &cand("2.1.347"), NOW, Some("2.1.346"), &all),
        Action::Keep {
            using: passed("2.1.346", NOW - HOUR),
            why: Why::NotChecked {
                version: "2.1.347".to_string()
            }
        }
    );
}

#[test]
fn pass_and_fail_replace_earlier_entries_of_that_version() {
    let mut r = Record::empty();
    r.not_verified("2.1.346", NOW, false);
    r.fail(failed("2.1.346"));
    assert!(r.unverified.is_empty());
    r.pass(passed("2.1.346", NOW));
    assert!(r.failed.is_empty());
    assert_eq!(r.passed.len(), 1);
    r.not_verified("2.1.346", NOW, false);
    assert!(r.passed.is_empty(), "沒驗成時驗過那筆也要拿掉");
    r.pass(passed("2.1.346", NOW));
    r.pass(passed("2.1.346", NOW + 1));
    assert_eq!(r.passed.len(), 1);
    r.fail(failed("2.1.346"));
    assert!(r.passed.is_empty(), "沒過時驗過那筆也要拿掉");
}

// ---- 兩套檢查各記各的 ----

/// 別套檢查（換版時還在跑的舊版那一套）的指紋。
const OTHER: &str = "別套";

/// 別套檢查驗過 `version` 的那一筆。
fn passed_by_other(version: &str, at: i64) -> Passed {
    Passed {
        check_print: OTHER.to_string(),
        ..passed(version, at)
    }
}

/// 換版前新版拿自己那套先驗同一版：驗過、沒過、沒驗成三種結果，都不動還在跑的舊版靠的那一筆。
#[test]
fn writing_a_result_leaves_the_other_checks_pass_alone() {
    let other = passed_by_other("2.1.346", NOW - HOUR);
    type Write = fn(&mut Record);
    let writes: [(&str, Write); 3] = [
        ("驗過", |r| r.pass(passed("2.1.346", NOW))),
        ("沒過", |r| r.fail(failed("2.1.346"))),
        ("沒驗成", |r| r.not_verified("2.1.346", NOW, true)),
    ];
    for (what, write) in writes {
        let mut r = Record::empty();
        r.passed.push(other.clone());
        // 別套判的沒過也留著：拿掉的話，舊版會把它判沒過的那一版自動再驗一次。
        let mut other_fail = failed("2.1.346");
        other_fail.check_print = OTHER.to_string();
        r.failed.push(other_fail.clone());
        write(&mut r);
        assert!(r.passed.contains(&other), "{what}：舊版那筆不見了");
        assert!(r.failed.contains(&other_fail), "{what}：舊版判的沒過不見了");
        write(&mut r);
        assert_eq!(
            r.passed.len() + r.failed.len() + r.unverified.len(),
            3,
            "{what}：自己那筆只留最後一次"
        );
    }
}

/// 別套檢查（或沒有指紋的舊紀錄）留下的「沒過」「沒驗成、等再試」不算數：沒有能用的就馬上驗，不停在那裡等。
/// 12-23 真的發生：換了檢查的新版一起來就停，因為舊檢查留下「約 54 分鐘後才再試」。
#[test]
fn results_from_another_check_do_not_block_a_new_one() {
    let check_now = Action::CheckNow {
        version: "2.1.346".to_string(),
    };
    for print in [OTHER, ""] {
        let mut r = Record::empty();
        r.not_verified("2.1.346", NOW, false);
        assert!(matches!(
            decide(&r, &cand("2.1.346"), NOW, None, &all),
            Action::Stop(Why::Waiting { .. })
        ));
        r.unverified.get_mut("2.1.346").unwrap().check_print = print.to_string();
        assert_eq!(
            decide(&r, &cand("2.1.346"), NOW, None, &all),
            check_now,
            "沒驗成，指紋 {print:?}"
        );
        // 接著沒驗成：次數從 1 數，不接著別套的。
        r.unverified.get_mut("2.1.346").unwrap().tries = 4;
        r.not_verified("2.1.346", NOW, false);
        assert_eq!(r.unverified_now("2.1.346").unwrap().tries, 1);

        let mut r = Record::empty();
        r.fail(failed("2.1.346"));
        assert!(matches!(
            decide(&r, &cand("2.1.346"), NOW, None, &all),
            Action::Stop(Why::Failed(_))
        ));
        r.failed[0].check_print = print.to_string();
        assert_eq!(
            decide(&r, &cand("2.1.346"), NOW, None, &all),
            check_now,
            "沒過，指紋 {print:?}"
        );
    }
}

/// 兩套檢查都驗過的同一版，那一份不見了只回報一次。
#[test]
fn a_version_passed_by_two_checks_is_reported_missing_once() {
    let mut r = Record::empty();
    r.passed.push(passed_by_other("2.1.346", NOW - HOUR));
    r.pass(passed("2.1.346", NOW));
    assert_eq!(r.forget_missing(&|_| false), ["2.1.346"]);
    assert!(r.passed.is_empty());
}

// ---- 紀錄檔、鎖 ----

#[test]
fn record_round_trips_and_missing_is_empty() {
    let dir = temp_dir("cv-record");
    let paths = Paths::for_db(&dir.join("foreman.db"));
    assert_eq!(paths.root, dir.join("foreman.db-claude"));
    assert_eq!(read_record(&paths).unwrap(), (Record::empty(), None));
    let mut r = with_old();
    r.fail(failed("2.1.346"));
    r.not_verified("2.1.347", NOW, false);
    let held = take_lock(&paths).unwrap();
    write_record(&held, &paths, &r).unwrap();
    assert_eq!(read_record(&paths).unwrap(), (r, None));
    // 改名寫入：資料夾裡沒有留下暫存檔。
    let names: Vec<String> = std::fs::read_dir(&paths.root)
        .unwrap()
        .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
        .collect::<std::collections::BTreeSet<_>>()
        .into_iter()
        .collect();
    assert_eq!(names, vec!["lock".to_string(), "versions.json".to_string()]);
}

#[test]
fn unreadable_record_counts_as_empty_with_a_note() {
    let dir = temp_dir("cv-bad");
    let paths = Paths::for_db(&dir.join("foreman.db"));
    std::fs::create_dir_all(&paths.root).unwrap();
    let bad_passed = |v: &str| {
        format!(
            r#"{{"format":1,"passed":[{{"version":"{v}","source":"/x","path":"/y","checked_at":1,"report":"/z"}}]}}"#
        )
    };
    for text in [
        "不是 JSON".to_string(),
        r#"{"format":99,"passed":[]}"#.to_string(),
        bad_passed(".."),
        bad_passed(""),
        bad_passed("2.1/3"),
        r#"{"format":1,"unverified":{"../x":{"tries":1,"next_at":1}}}"#.to_string(),
        r#"{"format":1,"failed":[{"version":"../x","at":1,"item":2,"reason":"r","report":"/z"}]}"#
            .to_string(),
        // 版本號合格、但驗過的那一份指到別的檔：不信。
        r#"{"format":1,"passed":[{"version":"2.1.346","source":"/x","path":"/usr/bin/claude","checked_at":1,"report":"/z"}]}"#
            .to_string(),
        r#"{"format":1,"passed":[{"version":"2.1.346","source":"/x","path":"/r/bin/2.1.347/claude","checked_at":1,"report":"/z"}]}"#
            .to_string(),
    ] {
        std::fs::write(paths.record(), &text).unwrap();
        let (r, note) = read_record(&paths).unwrap();
        assert_eq!(r, Record::empty());
        assert!(note.unwrap().contains("全部重驗"), "{text}");
    }
    // 路徑只比最後三層：資料檔用別的寫法（相對、絕對）叫時，同一份紀錄照樣讀得懂。
    let moved = r#"{"format":1,"passed":[{"version":"2.1.346","source":"/x","path":"rel/foreman.db-claude/bin/2.1.346/claude","checked_at":1,"report":"/z"}]}"#;
    std::fs::write(paths.record(), moved).unwrap();
    let (r, note) = read_record(&paths).unwrap();
    assert_eq!((r.passed.len(), note), (1, None));
}

#[test]
fn second_lock_is_busy_even_in_the_same_program() {
    let dir = temp_dir("cv-lock");
    let paths = Paths::for_db(&dir.join("foreman.db"));
    let held = take_lock(&paths).unwrap();
    assert_eq!(
        take_lock(&paths).unwrap_err(),
        LockError::Busy(paths.lock())
    );
    drop(held);
    // 放掉之後馬上拿得回來。
    let _again = take_lock(&paths).unwrap();
}

/// 放掉鎖的那一刻，同一支程式正在起別的子程序也不影響：下一個人馬上拿得到，不必重試。
/// 四條執行緒一直起子程序，讓「剛分出來、手上還有鎖檔」的瞬間一直存在；放鎖改回只靠關檔，這支會紅。
/// 等四條都起來才開始拿，拿滿 0.3 秒：只拿固定次數的話一眨眼就拿完，核數少的機器上執行緒還沒起子程序，壞了也不紅。
#[test]
fn released_lock_is_free_even_while_children_are_starting() {
    let dir = temp_dir("cv-lock-fork");
    let paths = Paths::for_db(&dir.join("foreman.db"));
    let stop = std::sync::atomic::AtomicBool::new(false);
    let ready = std::sync::Barrier::new(5);
    let relaxed = std::sync::atomic::Ordering::Relaxed;
    let (busy, all) = std::thread::scope(|s| {
        for _ in 0..4 {
            s.spawn(|| {
                ready.wait();
                while !stop.load(relaxed) {
                    std::process::Command::new("/bin/true").status().unwrap();
                }
            });
        }
        ready.wait();
        let start = std::time::Instant::now();
        let (mut busy, mut all) = (0, 0);
        while start.elapsed().as_millis() < 300 {
            busy += usize::from(take_lock(&paths).is_err());
            all += 1;
        }
        stop.store(true, relaxed);
        (busy, all)
    });
    assert_eq!(busy, 0, "{all} 次裡有 {busy} 次拿不到剛放掉的鎖");
}

// ---- 複製與保留 ----

fn script(dir: &Path, name: &str, body: &str) -> PathBuf {
    std::fs::create_dir_all(dir).unwrap();
    let file = dir.join(name);
    ready_script(&file, &format!("{body}\n"));
    file
}

#[test]
fn stage_copies_promote_renames_discard_removes() {
    let dir = temp_dir("cv-stage");
    let paths = Paths::for_db(&dir.join("foreman.db"));
    let real = script(&dir.join("versions"), "2.1.346", "echo hi");
    // 上次驗到一半被砍留下的暫存名資料夾：開始驗時清掉。
    let leftover = paths.bin().join(".staging-1");
    std::fs::create_dir_all(&leftover).unwrap();
    let held = take_lock(&paths).unwrap();
    let staged = stage(&held, &paths, &Record::empty(), "2.1.346", &real).unwrap();
    assert!(!leftover.exists());
    let Staged::Fresh { dir: tmp, file } = &staged else {
        panic!("應該複製")
    };
    assert_eq!(*tmp, paths.staging());
    assert_eq!(std::fs::read(file).unwrap(), std::fs::read(&real).unwrap());
    assert_eq!(
        std::fs::metadata(file).unwrap().permissions().mode() & 0o777,
        0o755
    );
    // 是真的複製：原檔被就地改寫，複製的那份不變。
    std::fs::write(&real, "#!/bin/sh\necho changed\n").unwrap();
    assert!(std::fs::read_to_string(file).unwrap().contains("echo hi"));
    let copy = promote(&held, &paths, &staged, "2.1.346").unwrap();
    assert_eq!(copy, paths.copy("2.1.346"));
    assert!(copy.is_file() && !tmp.exists());
    // 驗過、那份在：下次直接拿那份驗，不複製；丟掉它不會刪驗過的那份。
    let mut r = Record::empty();
    r.pass(Passed {
        path: copy.clone(),
        ..passed("2.1.346", NOW)
    });
    let again = stage(&held, &paths, &r, "2.1.346", &real).unwrap();
    assert_eq!(again, Staged::Existing(copy.clone()));
    discard(&again);
    assert!(copy.is_file());
    // 新複製的沒過：丟掉自己的暫存名資料夾。
    let other = script(&dir.join("versions"), "2.1.347", "echo x");
    let fresh = stage(&held, &paths, &r, "2.1.347", &other).unwrap();
    discard(&fresh);
    assert!(!paths.staging().exists());
    // 驗過、但那份檔不見：重新複製。
    std::fs::remove_dir_all(paths.bin().join("2.1.346")).unwrap();
    let recopied = stage(&held, &paths, &r, "2.1.346", &real).unwrap();
    assert!(matches!(recopied, Staged::Fresh { .. }));
    // 目標名字已經有殘留：先刪再改名。
    std::fs::create_dir_all(paths.bin().join("2.1.346")).unwrap();
    std::fs::write(paths.bin().join("2.1.346").join("junk"), "x").unwrap();
    promote(&held, &paths, &recopied, "2.1.346").unwrap();
    assert!(!paths.bin().join("2.1.346").join("junk").exists());
    assert!(paths.copy("2.1.346").is_file());
}

#[test]
fn prune_keeps_current_and_previous() {
    let dir = temp_dir("cv-prune");
    let paths = Paths::for_db(&dir.join("foreman.db"));
    let mut r = Record::empty();
    for (v, at) in [("2.1.340", 1), ("2.1.345", 2), ("2.1.346", 3)] {
        std::fs::create_dir_all(paths.bin().join(v)).unwrap();
        std::fs::write(paths.copy(v), "x").unwrap();
        r.pass(Passed {
            path: paths.copy(v),
            ..passed(v, at)
        });
    }
    // 之前驗過、後來手動重驗沒過的：已不在驗過清單裡，資料夾還在。暫存名資料夾不碰。
    std::fs::create_dir_all(paths.bin().join("2.1.341")).unwrap();
    std::fs::create_dir_all(paths.staging()).unwrap();
    let outside = dir.join("outside");
    std::fs::create_dir_all(&outside).unwrap();
    let held = take_lock(&paths).unwrap();
    let removed = prune(&held, &paths, &mut r, "2.1.346", Some("2.1.345"));
    assert_eq!(
        removed,
        vec![("2.1.340".to_string(), None), ("2.1.341".to_string(), None)]
    );
    assert!(!paths.bin().join("2.1.340").exists());
    assert!(!paths.bin().join("2.1.341").exists());
    assert!(paths.staging().exists() && outside.exists());
    assert!(paths.copy("2.1.345").is_file() && paths.copy("2.1.346").is_file());
    let left: Vec<&str> = r.passed.iter().map(|p| p.version.as_str()).collect();
    assert_eq!(left, ["2.1.345", "2.1.346"]);
    // 沒有上一個：只留正在用的。
    let removed = prune(&held, &paths, &mut r, "2.1.346", None);
    assert_eq!(removed, vec![("2.1.345".to_string(), None)]);
    assert!(paths.copy("2.1.346").is_file());
}

/// 不留的版本：別套檢查寫的沒過、沒驗成清掉，現在這套寫的留著（清掉會被當成沒驗過、自動重驗）；要留的版本都不動。
/// 兩套檢查都驗過的同一版只回報刪一次。
#[test]
fn prune_clears_results_of_other_checks_only() {
    let dir = temp_dir("cv-prune-other");
    let paths = Paths::for_db(&dir.join("foreman.db"));
    let mut r = Record::empty();
    r.pass(passed("2.1.346", NOW));
    r.passed.push(passed_by_other("2.1.340", NOW - HOUR));
    r.pass(passed("2.1.340", NOW - HOUR));
    for v in ["2.1.341", "2.1.342", "2.1.346"] {
        r.failed.push(Failed {
            check_print: OTHER.to_string(),
            ..failed(v)
        });
    }
    r.fail(failed("2.1.342"));
    for (v, print) in [("2.1.343", OTHER), ("2.1.344", ""), ("2.1.345", "現在")] {
        r.not_verified(v, NOW, true);
        if print != "現在" {
            r.unverified.get_mut(v).unwrap().check_print = print.to_string();
        }
    }
    let held = take_lock(&paths).unwrap();
    let removed = prune(&held, &paths, &mut r, "2.1.346", None);
    assert_eq!(removed, vec![("2.1.340".to_string(), None)]);
    let failed: Vec<(&str, bool)> = (r.failed.iter())
        .map(|f| (f.version.as_str(), f.check_print == OTHER))
        .collect();
    assert_eq!(failed, [("2.1.346", true), ("2.1.342", false)]);
    let unverified: Vec<&String> = r.unverified.keys().collect();
    assert_eq!(unverified, ["2.1.345"]);
}

// ---- 發現新版 ----

#[test]
fn version_text_is_parsed_strictly() {
    assert_eq!(
        parse_version("2.1.346 (Claude Code)\n").as_deref(),
        Some("2.1.346")
    );
    assert_eq!(
        parse_version("2.2.0-beta.1").as_deref(),
        Some("2.2.0-beta.1")
    );
    for bad in ["", "Claude Code 2.1.346", "../x", "1..2", "2.1/3", "  \n"] {
        assert_eq!(parse_version(bad), None, "{bad:?}");
    }
}

#[test]
fn detect_skips_version_when_the_link_target_is_unchanged() {
    let dir = temp_dir("cv-detect");
    let versions = dir.join("versions");
    let a = script(&versions, "2.1.345", "echo '2.1.345 (Claude Code)'");
    let b = script(&versions, "2.1.346", "echo '2.1.346 (Claude Code)'");
    let link = dir.join("bin").join("claude");
    std::fs::create_dir_all(link.parent().unwrap()).unwrap();
    std::os::unix::fs::symlink(&a, &link).unwrap();
    let mut d = Detector::default();
    assert_eq!(
        d.detect(&link),
        Candidate::Version {
            version: "2.1.345".to_string(),
            real: a.canonicalize().unwrap()
        }
    );
    assert_eq!(d.asked, 1);
    // 捷徑沒變、檔也沒變：不跑 --version。
    assert!(matches!(d.detect(&link), Candidate::Version { version, .. } if version == "2.1.345"));
    assert_eq!(d.asked, 1);
    // 同一個路徑被原地覆寫（大小變了）：要重讀。
    ready_script(&a, "echo '2.1.399 (Claude Code)'  \n");
    assert!(matches!(d.detect(&link), Candidate::Version { version, .. } if version == "2.1.399"));
    assert_eq!(d.asked, 2);
    // 升版：捷徑換目標，才跑。
    std::fs::remove_file(&link).unwrap();
    std::os::unix::fs::symlink(&b, &link).unwrap();
    assert!(matches!(d.detect(&link), Candidate::Version { version, .. } if version == "2.1.346"));
    assert_eq!(d.asked, 3);
}

#[test]
fn ask_version_rejects_failures_garbage_and_hangs() {
    let dir = temp_dir("cv-ask");
    let ok = script(
        &dir,
        "ok",
        r#"[ "$DISABLE_AUTOUPDATER" = 1 ] && echo '2.1.346 (Claude Code)'"#,
    );
    assert_eq!(ask_version(&ok).unwrap(), "2.1.346", "要帶關自動更新");
    let code = script(&dir, "code", "echo '2.1.346'; exit 3");
    assert!(ask_version(&code).unwrap_err().contains("結束碼 3"));
    let garbage = script(&dir, "garbage", "echo 'hello'");
    let e = ask_version(&garbage).unwrap_err();
    assert!(e.contains("不是版本號"), "{e}");
    let hang = script(&dir, "hang", "exec sleep 30");
    let began = std::time::Instant::now();
    assert!(ask_version(&hang).unwrap_err().contains("沒結束"));
    assert!(began.elapsed() < std::time::Duration::from_secs(20));
    // 印完版本就結束、但留下的程序還握著輸出：時限內收不完算讀不到，不跟著等。
    let held = script(&dir, "held", "echo 2.1.9; sleep 25 &");
    let began = std::time::Instant::now();
    assert!(ask_version(&held).unwrap_err().contains("輸出沒收完"));
    assert!(began.elapsed() < std::time::Duration::from_secs(15));
    // 讀不到不記：下次照樣再跑。
    let mut d = Detector::default();
    assert!(matches!(d.detect(&garbage), Candidate::Unreadable(_)));
    assert!(matches!(d.detect(&garbage), Candidate::Unreadable(_)));
    assert_eq!(d.asked, 2);
    assert!(matches!(
        d.detect(&dir.join("nope")),
        Candidate::Unreadable(_)
    ));
}

// ---- 其他 ----

#[test]
fn key_names() {
    for k in [
        "ANTHROPIC_API_KEY",
        "ANTHROPIC_BASE_URL",
        "GH_TOKEN",
        "my_secret",
        "OPENAI_API_KEY",
        // 只免 foreman 自己帶的那幾個名字，不是「ANTHROPIC_DEFAULT_ 開頭」都放。
        "ANTHROPIC_DEFAULT_SONNET_MODEL",
        "ANTHROPIC_MODEL",
    ] {
        assert!(looks_like_key(k), "{k}");
    }
    for k in [
        "PATH",
        "HOME",
        "DISABLE_AUTOUPDATER",
        "FOREMAN_JOB",
        "ANTHROPIC_DEFAULT_OPUS_MODEL",
        "anthropic_default_opus_model",
    ] {
        assert!(!looks_like_key(k), "{k}");
    }
}

/// 模型對照清單只放指定模型的變數，金鑰不准進來：它的名字會免掉「ANTHROPIC_ 開頭」那條金鑰檢查。
#[test]
fn model_env_holds_only_model_names() {
    use foreman::worker::claude::MODEL_ENV;
    for (name, value) in MODEL_ENV {
        let middle = name
            .strip_prefix("ANTHROPIC_DEFAULT_")
            .and_then(|rest| rest.strip_suffix("_MODEL"));
        assert!(middle.is_some_and(|m| !m.is_empty()), "{name}");
        assert!(
            middle.is_some_and(|m| m.bytes().all(|b| b.is_ascii_uppercase())),
            "{name}"
        );
        for word in ["API_KEY", "TOKEN", "SECRET"] {
            assert!(!name.contains(word), "{name}");
        }
        assert!(value.starts_with("claude-"), "{name}={value}");
    }
}

/// 模型對照算進指紋：換了模型等於換了行為，舊的驗過紀錄作廢。
#[test]
fn model_env_is_in_the_print() {
    use foreman::worker::claude::MODEL_ENV;
    let parts = foreman::cmd_claude_check::check_parts();
    for (name, value) in MODEL_ENV {
        let at = parts.iter().position(|p| *p == name).expect(name);
        assert_eq!(parts[at + 1], value, "{name}");
    }
}

#[test]
fn stamps_are_utc() {
    assert_eq!(stamp(0), "19700101T000000Z");
    // 2026-12-14 07:30:05 UTC
    assert_eq!(stamp(1_797_233_405_000), "20261214T073005Z");
    let paths = Paths::for_db(Path::new("/d/foreman.db"));
    assert_eq!(
        paths.report("2.1.346", 1_797_233_405_000),
        PathBuf::from("/d/foreman.db-claude/reports/2.1.346-20261214T073005Z.txt")
    );
}

/// 用別套檢查驗過的紀錄（舊紀錄沒有指紋，讀成空字串；或指紋跟現在的不一樣）不算驗過：開場要先驗、
/// 不拿它當「上一個驗過的」退回；指紋相同的照常用。舊紀錄讀得懂、不刪，重驗同一版時拿已經複製好的那一份驗。
#[test]
fn passes_from_another_check_do_not_count() {
    let now = check_print();
    for (what, print) in [
        ("舊紀錄沒有指紋", String::new()),
        ("指紋不同", format!("{now}x")),
    ] {
        let mut r = Record::empty();
        r.pass(Passed {
            check_print: print,
            ..passed("2.1.346", NOW - HOUR)
        });
        assert!(r.passed("2.1.346").is_none(), "{what}");
        assert!(r.passed_any("2.1.346").is_some(), "{what}");
        assert_eq!(
            decide(&r, &cand("2.1.346"), NOW, None, &all),
            Action::CheckNow {
                version: "2.1.346".to_string()
            },
            "{what}"
        );
        // 正在用的是舊檢查驗過的、候選是新的：不留著舊的用，也沒有別的可退。
        assert!(
            matches!(
                decide(&r, &cand("2.1.347"), NOW, Some("2.1.346"), &all),
                Action::Stop(Why::AllGone { .. })
            ),
            "{what}"
        );
    }
    // 舊檢查驗過的 V0、沒驗過的候選 V1、開場：不留著 V0 用（不是 Keep），要先驗 V1；
    // V0 也不算「上一個驗過的」。拿掉 `latest_other` 比指紋這段會紅。
    let mut r = Record::empty();
    r.pass(Passed {
        check_print: String::new(),
        ..passed("2.1.345", NOW - HOUR)
    });
    assert_eq!(
        decide(&r, &cand("2.1.346"), NOW, None, &all),
        Action::CheckNow {
            version: "2.1.346".to_string()
        }
    );
    assert!(latest_other(&r, &[], &all).is_none());

    let mut r = Record::empty();
    r.pass(passed("2.1.346", NOW - HOUR));
    assert!(r.passed("2.1.346").is_some());
    assert!(matches!(
        decide(&r, &cand("2.1.346"), NOW, None, &all),
        Action::Use(_)
    ));
}

/// 舊程式寫的紀錄（`passed` 每筆沒有 `check_print`）讀得懂、讀成空指紋。
#[test]
fn old_record_without_print_is_readable() {
    let dir = temp_dir("cv-old-print");
    let paths = Paths::for_db(&dir.join("foreman.db"));
    std::fs::create_dir_all(paths.record().parent().unwrap()).unwrap();
    let copy = paths.copy("2.1.346");
    std::fs::write(
        paths.record(),
        format!(
            r#"{{"format":1,"passed":[{{"version":"2.1.346","source":"/v","path":"{}","checked_at":1,"report":"/r"}}]}}"#,
            copy.display()
        ),
    )
    .unwrap();
    let (r, note) = read_record(&paths).unwrap();
    assert_eq!(note, None);
    assert_eq!(r.passed.len(), 1);
    assert_eq!(r.passed[0].check_print, "");
    assert!(r.passed("2.1.346").is_none());
}

/// 指紋從正本當場算：表格、每份題目、每項名字、工人起 AI 的固定參數每一項與註冊那一行都算進去，任一段多一個字指紋就變。
/// 拿掉固定參數或註冊行（改參數不會讓舊的驗過紀錄作廢）這支紅。
#[test]
fn check_print_covers_schema_prompts_and_titles() {
    let parts = check_parts();
    assert_eq!(check_print(), print_of(&parts));
    assert_eq!(parts[0], RESULT_SCHEMA);
    for t in TITLES {
        assert!(parts.contains(&t), "{t}");
    }
    for f in FIXED {
        assert!(parts.contains(f), "固定參數 {f} 沒算進指紋");
    }
    assert!(parts.contains(&HELLO), "註冊那一行沒算進指紋");
    assert!(
        parts.contains(&foreman::guard::model::sample()),
        "給模型判斷的規則沒算進指紋"
    );
    assert!(
        parts.contains(&include_str!("../src/claude_check/4-sleeper.sh")),
        "第 4 項跑的那一段沒算進指紋"
    );
    let a = check_print();
    assert_eq!(a.len(), 64);
    for i in 0..parts.len() {
        let mut changed: Vec<String> = parts.iter().map(|p| (*p).to_string()).collect();
        changed[i].push('。');
        let changed: Vec<&str> = changed.iter().map(String::as_str).collect();
        assert_ne!(print_of(&changed), a, "第 {i} 段改了指紋沒變");
    }
    // 切法不同、接起來一樣：指紋不同。
    assert_ne!(print_of(&["ab", "c"]), print_of(&["a", "bc"]));
}

/// 資料檔給相對路徑時，驗 Claude Code 用的資料夾仍是完整路徑：驗的工人與 AI 都在別的資料夾跑。
#[test]
fn paths_are_absolute_even_for_a_relative_db() {
    let root = foreman::claude_versions::Paths::for_db(std::path::Path::new("f.db")).root;
    assert_eq!(root, std::env::current_dir().unwrap().join("f.db-claude"));
}
