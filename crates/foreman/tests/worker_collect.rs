//! 工人取回 AI 的改動：AI 做完一格後，執行資料夾有一張清單（`changes.json`）列新增、改過、刪掉的檔，
//! 新增與改過的各複製一份到 `changes/`；比的是這一格這次進格開始前記下的底，同一次進格被砍重派也沿用；
//! 捷徑、特殊檔、太大的檔只記不複製，`.git` 不收；收不回來時結果改成沒做完；收回的期間照常回報。
//!
//! 邊界：AI 是一小段 `/bin/sh`（在 AI 的資料夾裡改檔、在執行資料夾留記號，再交結果）；派工單是測試手寫的；
//! 工人程式、檔、訊號、時間都是真的。指紋由這裡自己用 `sha2` 現算，不抄常數。
//! 保護不到：控制程式怎麼填派工單、重建資料檔後把舊的底搬開（tests/watch_tick.rs 第 41、45 列）；
//! 經系統起、用 `foreman run` 真的跑一件工作（tests/run_restart.rs 劇本三）。
#![allow(clippy::unwrap_used, clippy::expect_used)]

mod worker_common;

use foreman::worker::collect::{CHANGES_DIR, CHANGES_FILE, base_dir};
use foreman::worker::message::{
    BEAT_FILE, CollectKind, Finish, Order, Outcome, RESULT_FILE, read_beat, read_finish,
    write_order,
};
use serde_json::Value;
use sha2::{Digest, Sha256};
use std::collections::BTreeSet;
use std::ffi::OsString;
use std::io::Read;
use std::os::unix::ffi::OsStringExt;
use std::path::{Path, PathBuf};
use std::time::Duration;
use worker_common::{
    Ran, order, run_worker, run_worker_within, sh, sigterm, start_worker, temp_dir, wait_file,
};

/// 資料夾外面那兩個檔的內容：複製出來的檔裡不該出現。
const OUTSIDE: &str = "外面的內容-不該被收進來";

/// 只複製多大以內的檔：這裡自己寫數字，不抄被測程式的常數（改上限時要同步改這裡，那是刻意的）。
const LIMIT: u64 = 50 * 1024 * 1024;

const PASSED: &str = r#"{"type":"result","outcome":{"kind":"passed"}}"#;

/// 一支測試的三個資料夾：AI 的（`work/j7`）、放執行資料夾的上層（`runs`）、兩者的上層（放資料夾外面的檔）。
struct Case {
    top: PathBuf,
    work: PathBuf,
    runs: PathBuf,
}

fn case(name: &str) -> Case {
    let top = temp_dir(&format!("collect-{name}"));
    let work = top.join("work").join("j7");
    let runs = top.join("runs");
    std::fs::create_dir_all(&work).unwrap();
    std::fs::create_dir_all(&runs).unwrap();
    Case { top, work, runs }
}

impl Case {
    fn dir(&self, run: u64) -> PathBuf {
        self.runs.join(format!("j7-r{run}"))
    }

    /// 執行編號 `run`、第 `entry` 次進第 1 格的派工單（要取回），AI 由 `body` 演；先在執行資料夾留 `started` 記號。
    fn order(&self, run: u64, entry: u32, body: &str) -> (PathBuf, Order) {
        let dir = self.dir(run);
        std::fs::create_dir_all(&dir).unwrap();
        let p = dir.display();
        let mut o = order(
            "請改檔",
            sh(&format!(
                r#"P='{p}'; touch "$P/started"; IFS= read -r line; {body}"#
            )),
        );
        o.run = run;
        o.entry = entry;
        o.ai.cwd = Some(self.work.clone());
        o.collect = CollectKind::Copy;
        write_order(&dir, &o).unwrap();
        (dir, o)
    }

    /// 放一個檔進 AI 的資料夾（上層資料夾沒有會建）。
    fn put(&self, path: &str, text: &str) {
        let path = self.work.join(path);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, text).unwrap();
    }

    fn base_file(&self, entry: u32) -> PathBuf {
        base_dir(&self.runs, 7).join(format!("n審查-e{entry}.json"))
    }
}

/// AI 照 `body` 改完檔，交「過」。
fn pass(body: &str) -> String {
    format!("{body}; echo '{PASSED}'; cat > /dev/null")
}

/// 跑工人，要它正常結束（結束碼 0）。
fn run_ok(dir: &Path) -> Ran {
    let ran = run_worker(dir);
    assert_eq!(ran.code, Some(0), "{}", ran.stderr);
    ran
}

fn finish(dir: &Path) -> Finish {
    read_finish(dir).unwrap().unwrap()
}

fn broken_reason(dir: &Path) -> String {
    match finish(dir).outcome {
        Outcome::Broken { reason } => reason,
        other => panic!("應該是沒做完，卻是 {other:?}"),
    }
}

fn changes(dir: &Path) -> Value {
    serde_json::from_slice(&std::fs::read(dir.join(CHANGES_FILE)).unwrap()).unwrap()
}

/// 清單裡每一筆的（路徑, 種類的改變）。
fn listed(list: &Value) -> Vec<(String, String)> {
    list["files"]
        .as_array()
        .unwrap()
        .iter()
        .map(|f| {
            (
                f["path"].as_str().unwrap().to_string(),
                f["change"].as_str().unwrap().to_string(),
            )
        })
        .collect()
}

/// 清單裡路徑是 `path` 的那一筆。
fn row<'a>(list: &'a Value, path: &str) -> &'a Value {
    list["files"]
        .as_array()
        .unwrap()
        .iter()
        .find(|f| f["path"] == path)
        .unwrap_or_else(|| panic!("清單沒有 {path}：{list}"))
}

fn sha(path: &Path) -> String {
    let mut file = std::fs::File::open(path).unwrap();
    let mut hasher = Sha256::new();
    let mut buf = vec![0u8; 1 << 16];
    loop {
        let n = file.read(&mut buf).unwrap();
        if n == 0 {
            break;
        }
        hasher.update(&buf[..n]);
    }
    hasher
        .finalize()
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect()
}

/// `dir` 底下所有東西（遞迴，不跟捷徑）；資料夾不在回空的。
fn walk(dir: &Path) -> Vec<PathBuf> {
    let mut out = Vec::new();
    let Ok(entries) = std::fs::read_dir(dir) else {
        return out;
    };
    for e in entries {
        let path = e.unwrap().path();
        if std::fs::symlink_metadata(&path).unwrap().is_dir() {
            out.extend(walk(&path));
        }
        out.push(path);
    }
    out
}

/// 1：新增、改過、刪掉、沒動各一個：清單只列前三個、種類對；複製出來的內容與指紋跟清單一致；摘要有幾筆。
#[test]
fn lists_added_modified_deleted_and_copies_them() {
    let c = case("four");
    c.put("keep.txt", "不動");
    c.put("change.txt", "舊的");
    c.put("gone.txt", "要刪");
    let (dir, _) = c.order(
        2,
        1,
        &pass("echo 新的 > change.txt; rm gone.txt; mkdir -p d1/d2; echo 嗨 > d1/d2/new.txt"),
    );
    let ran = run_ok(&dir);
    assert!(matches!(finish(&dir).outcome, Outcome::Passed { .. }));
    let list = changes(&dir);
    assert_eq!(
        listed(&list),
        [
            ("change.txt".into(), "modified".into()),
            ("d1/d2/new.txt".into(), "added".into()),
            ("gone.txt".into(), "deleted".into()),
        ]
    );
    assert_eq!(list["format"], 1);
    assert_eq!(list["job"], 7);
    assert_eq!(list["run"], 2);
    assert_eq!(list["step"], 1);
    assert_eq!(list["entry"], 1);
    assert_eq!(list["scanned"], 3);
    let out = dir.join(CHANGES_DIR);
    for path in ["change.txt", "d1/d2/new.txt"] {
        let r = row(&list, path);
        assert_eq!(r["kind"], "file");
        assert_eq!(r["copied"], true);
        let copied = out.join(path);
        assert_eq!(
            std::fs::read(&copied).unwrap(),
            std::fs::read(c.work.join(path)).unwrap()
        );
        assert_eq!(r["sha256"], sha(&copied));
        assert_eq!(r["size"], std::fs::metadata(&copied).unwrap().len());
    }
    assert_eq!(row(&list, "gone.txt").as_object().unwrap().len(), 2);
    assert!(!out.join("keep.txt").exists());
    assert!(
        ran.stderr
            .contains("清單 3 筆（新增 1、改過 1、刪掉 1，掃了 3 個檔）"),
        "{}",
        ran.stderr
    );
}

/// 2：同一格被砍後重派（同一次進格、另一個執行資料夾）：第二次的清單包含被砍那次寫的檔；底在兩次之間沒變。
/// 把「底已經有就沿用」改成每次重拍，這一列會紅。
#[test]
fn redispatch_keeps_the_base_and_lists_what_the_killed_run_wrote() {
    let c = case("redispatch");
    c.put("old.txt", "本來就有");
    let (first, _) = c.order(2, 1, r#"echo a > a.txt; echo $$ > "$P/pid"; exec sleep 30"#);
    let worker = start_worker(&first);
    wait_file(&first.join("pid"));
    worker.kill_group();
    assert!(!first.join(RESULT_FILE).exists());
    assert!(!first.join(CHANGES_FILE).exists());
    let base = std::fs::read(c.base_file(1)).unwrap();

    let (second, _) = c.order(3, 1, &pass("echo b > b.txt"));
    run_ok(&second);
    assert_eq!(
        listed(&changes(&second)),
        [
            ("a.txt".into(), "added".into()),
            ("b.txt".into(), "added".into()),
        ]
    );
    assert_eq!(std::fs::read(c.base_file(1)).unwrap(), base);
}

/// 3：被退回後再進同一格（進格換成 2）：另記一份底，清單不含上一輪寫的檔。
#[test]
fn next_entry_starts_from_a_new_base() {
    let c = case("entry");
    let (first, _) = c.order(2, 1, &pass("echo a > a.txt"));
    run_ok(&first);
    let (second, _) = c.order(3, 2, &pass("echo b > b.txt"));
    run_ok(&second);
    assert!(c.base_file(1).exists());
    assert!(c.base_file(2).exists());
    assert_eq!(
        listed(&changes(&second)),
        [("b.txt".into(), "added".into())]
    );
}

/// 4：捷徑指到資料夾外面（檔與資料夾各一個）：只記指到哪，外面的內容沒被複製進來。改成跟進去這一列會紅。
#[test]
fn symlinks_are_listed_not_followed() {
    let c = case("symlink");
    let far = c.top.join("far.txt");
    let outside = c.top.join("outside");
    std::fs::write(&far, OUTSIDE).unwrap();
    std::fs::create_dir_all(&outside).unwrap();
    std::fs::write(outside.join("inner.txt"), OUTSIDE).unwrap();
    let (dir, _) = c.order(
        2,
        1,
        &pass(&format!(
            "ln -s '{}' to-file; ln -s '{}' to-dir",
            far.display(),
            outside.display()
        )),
    );
    run_ok(&dir);
    let list = changes(&dir);
    for (path, target) in [("to-dir", &outside), ("to-file", &far)] {
        let r = row(&list, path);
        assert_eq!(r["change"], "added");
        assert_eq!(r["kind"], "symlink");
        assert_eq!(r["target"], target.display().to_string());
        assert_eq!(r["copied"], false);
        assert_eq!(r["not_copied"], "symlink");
    }
    assert_eq!(listed(&list).len(), 2);
    for path in walk(&dir.join(CHANGES_DIR)) {
        let meta = std::fs::symlink_metadata(&path).unwrap();
        assert!(!meta.is_symlink(), "{}", path.display());
        if meta.is_file() {
            let text = std::fs::read(&path).unwrap();
            assert!(
                !String::from_utf8_lossy(&text).contains(OUTSIDE),
                "{}",
                path.display()
            );
        }
    }
}

/// 5：管道只記一筆、不去讀，工人不會卡住。
#[test]
fn fifo_is_listed_and_does_not_block() {
    let c = case("fifo");
    let (dir, _) = c.order(2, 1, &pass("mkfifo pipe"));
    run_ok(&dir);
    let list = changes(&dir);
    let r = row(&list, "pipe");
    assert_eq!(r["kind"], "other");
    assert_eq!(r["copied"], false);
    assert_eq!(r["not_copied"], "special");
}

/// 6：改動收不回來（清單寫不進去）：AI 交過或不過，結果都是沒做完，原因留著 AI 原本說的。
/// 把「先收回再寫結果」對調，這一列會紅。
#[test]
fn uncollectable_changes_turn_the_result_broken() {
    let c = case("uncollectable");
    let block = |dir: &Path| {
        // 清單的位置先放一個裡面有東西的資料夾：改名蓋不過去，用 root 跑也擋得住。
        std::fs::create_dir_all(dir.join(CHANGES_FILE).join("x")).unwrap();
    };
    std::fs::create_dir_all(c.dir(2)).unwrap();
    block(&c.dir(2));
    let (dir, _) = c.order(2, 1, &pass("echo a > a.txt"));
    run_ok(&dir);
    let reason = broken_reason(&dir);
    assert!(reason.contains("AI 說過了，但改動取不回來"), "{reason}");

    std::fs::create_dir_all(c.dir(3)).unwrap();
    block(&c.dir(3));
    let failed = r#"{"type":"result","outcome":{"kind":"failed","reason":"少了測試"}}"#;
    let (dir, _) = c.order(
        3,
        1,
        &format!("echo b > b.txt; echo '{failed}'; cat > /dev/null"),
    );
    run_ok(&dir);
    let reason = broken_reason(&dir);
    assert!(reason.contains("少了測試"), "{reason}");
    assert!(reason.contains("改動取不回來"), "{reason}");

    // AI 沒交結果就結束、又收不回來：兩個原因都在，摘要也看得出是收回失敗。
    std::fs::create_dir_all(c.dir(4)).unwrap();
    block(&c.dir(4));
    let (dir, _) = c.order(4, 1, "echo c > c.txt");
    let ran = run_ok(&dir);
    let reason = broken_reason(&dir);
    assert!(reason.contains("AI 沒交結果就結束"), "{reason}");
    assert!(reason.contains("改動也取不回來"), "{reason}");
    assert!(ran.stderr.contains("改動收不回來"), "{}", ran.stderr);
}

/// 7：開始前的底記不下來（放底的位置被一般檔佔住）、或已經有的底讀不懂：AI 沒被起、結果是沒做完。
#[test]
fn base_that_cannot_be_kept_stops_before_the_ai() {
    let c = case("base-blocked");
    std::fs::write(base_dir(&c.runs, 7), "不是資料夾").unwrap();
    let (dir, _) = c.order(2, 1, &pass("echo a > a.txt"));
    run_ok(&dir);
    let reason = broken_reason(&dir);
    assert!(reason.contains("開始前的樣子記不下來"), "{reason}");
    assert!(!dir.join("started").exists());

    let c = case("base-bad");
    std::fs::create_dir_all(base_dir(&c.runs, 7)).unwrap();
    std::fs::write(c.base_file(1), "{壞掉的").unwrap();
    let (dir, _) = c.order(2, 1, &pass("echo a > a.txt"));
    run_ok(&dir);
    let reason = broken_reason(&dir);
    assert!(reason.contains("開始前的樣子記不下來"), "{reason}");
    assert!(
        reason.contains(&c.base_file(1).display().to_string()),
        "{reason}"
    );
    assert!(!dir.join("started").exists());

    // 底裡非 UTF-8 檔名的原始位元組（`path_hex`）讀不懂：一樣不起。
    let c = case("base-bad-hex");
    std::fs::create_dir_all(base_dir(&c.runs, 7)).unwrap();
    std::fs::write(
        c.base_file(1),
        r#"{"format":1,"files":[{"path":"x","path_hex":"+f","kind":"other"}]}"#,
    )
    .unwrap();
    let (dir, _) = c.order(2, 1, &pass("echo a > a.txt"));
    run_ok(&dir);
    let reason = broken_reason(&dir);
    assert!(reason.contains("path_hex"), "{reason}");
    assert!(!dir.join("started").exists());
}

/// 8：超過上限的檔有大小與指紋、沒被複製；剛好等於上限的照樣複製。
#[test]
fn files_over_the_limit_are_fingerprinted_not_copied() {
    let c = case("big");
    let (dir, _) = c.order(
        2,
        1,
        &pass(&format!(
            "truncate -s {} big; truncate -s {LIMIT} edge",
            LIMIT + 1
        )),
    );
    run_ok(&dir);
    let list = changes(&dir);
    let big = row(&list, "big");
    assert_eq!(big["copied"], false);
    assert_eq!(big["not_copied"], "too_big");
    assert_eq!(big["size"], LIMIT + 1);
    assert_eq!(big["sha256"], sha(&c.work.join("big")));
    assert!(!dir.join(CHANGES_DIR).join("big").exists());
    let edge = row(&list, "edge");
    assert_eq!(edge["copied"], true);
    assert_eq!(
        std::fs::metadata(dir.join(CHANGES_DIR).join("edge"))
            .unwrap()
            .len(),
        LIMIT
    );
    // 複製出來的 `edge` 是真的 50 MiB（不是稀疏檔）：過了就刪，不在暫存資料夾越堆越多；沒過才留著查。
    std::fs::remove_dir_all(&c.top).unwrap();
}

/// 9：`.git`（任何一層）不收、記在 `skipped`；`.gitignore`、`.claude` 照收。
#[test]
fn git_dirs_are_skipped() {
    let c = case("git");
    let (dir, _) = c.order(
        2,
        1,
        &pass(
            "mkdir -p .git sub/.git .claude; echo a > .git/config; echo b > sub/.git/x; \
             echo c > .gitignore; echo d > .claude/settings.json",
        ),
    );
    run_ok(&dir);
    let list = changes(&dir);
    assert_eq!(
        listed(&list),
        [
            (".claude/settings.json".into(), "added".into()),
            (".gitignore".into(), "added".into()),
        ]
    );
    assert_eq!(list["skipped"], serde_json::json!([".git", "sub/.git"]));
    let out = dir.join(CHANGES_DIR);
    assert!(!out.join(".git").exists());
    assert!(!out.join("sub").exists());
    assert!(out.join(".claude/settings.json").exists());
}

/// 10：檔名不是 UTF-8 的檔照樣收：清單有 `path_hex`，複製出來的用原本的檔名。
#[test]
fn non_utf8_names_are_collected() {
    let c = case("non-utf8");
    let (dir, _) = c.order(2, 1, &pass(r#"printf x > "$(printf 'a\377.txt')""#));
    run_ok(&dir);
    let list = changes(&dir);
    let files = list["files"].as_array().unwrap();
    assert_eq!(files.len(), 1);
    assert_eq!(files[0]["path_hex"], "61ff2e747874");
    assert_eq!(files[0]["path"], "a\u{fffd}.txt");
    let name = OsString::from_vec(b"a\xff.txt".to_vec());
    assert_eq!(
        std::fs::read(dir.join(CHANGES_DIR).join(&name)).unwrap(),
        b"x"
    );
}

/// 11：派工單沒寫要取回：沒有清單、複製、底，摘要沒有清單那段（跟改前一樣）。
/// 寫了要取回卻沒寫 AI 的資料夾、或 AI 的資料夾包住執行資料夾：AI 沒起、結果是沒做完。
#[test]
fn collect_only_when_asked_and_with_a_safe_ai_dir() {
    let c = case("off");
    let (dir, mut o) = c.order(2, 1, &pass("echo a > a.txt"));
    o.collect = CollectKind::Off;
    write_order(&dir, &o).unwrap();
    let ran = run_ok(&dir);
    assert!(matches!(finish(&dir).outcome, Outcome::Passed { .. }));
    assert!(!dir.join(CHANGES_FILE).exists());
    assert!(!dir.join(CHANGES_DIR).exists());
    assert!(!base_dir(&c.runs, 7).exists());
    assert!(!ran.stderr.contains("清單"), "{}", ran.stderr);

    let c = case("no-cwd");
    let (dir, mut o) = c.order(2, 1, &pass("echo a > a.txt"));
    o.ai.cwd = None;
    write_order(&dir, &o).unwrap();
    run_ok(&dir);
    assert!(broken_reason(&dir).contains("沒寫 AI 的資料夾"));
    assert!(!dir.join("started").exists());

    let c = case("cwd-wraps");
    let (dir, mut o) = c.order(2, 1, &pass("echo a > a.txt"));
    o.ai.cwd = Some(c.top.clone());
    write_order(&dir, &o).unwrap();
    run_ok(&dir);
    assert!(broken_reason(&dir).contains("互相包住"));
    assert!(!dir.join("started").exists());

    // 反過來：AI 的資料夾就是執行資料夾（在放執行資料夾的上層裡面）。
    let c = case("cwd-inside");
    let (dir, mut o) = c.order(2, 1, &pass("echo a > a.txt"));
    o.ai.cwd = Some(dir.clone());
    write_order(&dir, &o).unwrap();
    run_ok(&dir);
    assert!(broken_reason(&dir).contains("互相包住"));
    assert!(!dir.join("started").exists());
}

/// 12：收回的期間工人照常回報：AI 結束後（`ai_alive` 是假的）還看得到好幾次不同的回報。
/// 64 MiB 的稀疏檔超過上限、只算指紋（沒開最佳化的建置本機約 0.6 秒）。把「停回報」移到收回之前，這一列會紅。
/// 寫回報偶爾會被磁碟拖住，0.6 秒裡看到的次數就不夠；不夠時換 8 倍大的檔（收得久一點）重來一次，還是不夠才紅。
/// 代價：回報間隔整個變慢時這列抓不到，那個間隔由 tests/worker_run.rs 9e、9f 兩列守。
#[test]
fn beats_keep_coming_while_collecting() {
    let mut after_ai = beats_after_ai("64M");
    if after_ai.len() < 3 {
        after_ai = beats_after_ai("512M");
    }
    assert!(
        after_ai.len() >= 3,
        "AI 結束後只看到 {} 次回報：{after_ai:?}",
        after_ai.len()
    );
}

/// AI 留下一個 `size` 大的稀疏檔就結束；回 AI 結束後看到的每一個不同的回報次數。
fn beats_after_ai(size: &str) -> BTreeSet<u64> {
    let c = case("beats");
    let (dir, mut o) = c.order(2, 1, &pass(&format!("truncate -s {size} huge")));
    o.beat_every_ms = 10;
    write_order(&dir, &o).unwrap();
    let mut worker = start_worker(&dir);
    let mut after_ai = BTreeSet::new();
    while !worker.exited() {
        if let Ok(Some(beat)) = read_beat(&dir)
            && !beat.ai_alive
        {
            after_ai.insert(beat.seq);
        }
        std::thread::sleep(Duration::from_millis(2));
    }
    let ran = worker.wait();
    assert_eq!(ran.code, Some(0), "{}", ran.stderr);
    assert_eq!(row(&changes(&dir), "huge")["not_copied"], "too_big");
    assert!(dir.join(BEAT_FILE).exists());
    after_ai
}

/// 13：AI 被別人砍掉（沒交結果）：沒有結果檔、也沒有清單。交了結果賴著不走被工人砍：照樣有清單。
#[test]
fn killed_ai_is_not_collected_but_lingering_ai_is() {
    let c = case("killed");
    let (dir, _) = c.order(
        2,
        1,
        r#"echo a > a.txt; echo $$ > "$P/aipid"; exec sleep 30"#,
    );
    let worker = start_worker(&dir);
    sigterm(&wait_file(&dir.join("aipid")));
    let ran = worker.wait();
    assert_eq!(ran.code, Some(3), "{}", ran.stderr);
    assert!(!dir.join(RESULT_FILE).exists());
    assert!(!dir.join(CHANGES_FILE).exists());

    let c = case("lingering");
    let (dir, mut o) = c.order(
        3,
        1,
        &format!("echo late > late.txt; echo '{PASSED}'; exec sleep 30"),
    );
    o.wait_after_result_ms = Some(200);
    write_order(&dir, &o).unwrap();
    run_ok(&dir);
    assert!(matches!(finish(&dir).outcome, Outcome::Passed { .. }));
    assert_eq!(
        listed(&changes(&dir)),
        [("late.txt".into(), "added".into())]
    );
}

/// 14：同一個執行資料夾裡上一個工人留下的 `changes/`（沒有結果檔）先清掉，不混進這次的。
#[test]
fn leftover_copies_are_cleared() {
    let c = case("leftover");
    let left = c.dir(2).join(CHANGES_DIR).join("舊檔");
    std::fs::create_dir_all(left.parent().unwrap()).unwrap();
    std::fs::write(&left, "上一個工人留的").unwrap();
    let (dir, _) = c.order(2, 1, &pass("echo n > new.txt"));
    run_ok(&dir);
    assert!(!left.exists());
    assert!(dir.join(CHANGES_DIR).join("new.txt").exists());
}

/// 15：底裡本來就有的東西 AI 沒動，清單不列：大小一樣的檔、超過上限的檔、捷徑、管道、檔名不是 UTF-8 的檔。
/// 種類或內容變了才列：大小不變只改內容、一般檔換成捷徑、捷徑改指別處，都是 `modified`。
/// 「大小一樣就當沒動」「大檔不比指紋」「捷徑、特殊檔沒動也列」「讀底時不看 `path_hex`」各自改壞，這一列會紅。
#[test]
fn unchanged_things_are_not_listed_and_kind_changes_are_modified() {
    let c = case("unchanged");
    c.put("same-size.txt", "v1");
    c.put("keep.txt", "不動");
    c.put("to-link.txt", "會換成捷徑");
    let setup = format!(
        "truncate -s {} big; ln -s keep.txt keep-link; ln -s keep.txt retarget; mkfifo pipe; \
         printf x > \"$(printf 'b\\377.txt')\"",
        LIMIT + 1
    );
    let ok = std::process::Command::new("/bin/sh")
        .args(["-c", &setup])
        .current_dir(&c.work)
        .status()
        .unwrap()
        .success();
    assert!(ok, "放不好底");
    let (dir, _) = c.order(
        2,
        1,
        &pass("printf v2 > same-size.txt; rm to-link.txt; ln -s keep.txt to-link.txt; rm retarget; ln -s same-size.txt retarget"),
    );
    run_ok(&dir);
    let list = changes(&dir);
    assert_eq!(
        listed(&list),
        [
            ("retarget".into(), "modified".into()),
            ("same-size.txt".into(), "modified".into()),
            ("to-link.txt".into(), "modified".into()),
        ]
    );
    assert_eq!(row(&list, "retarget")["target"], "same-size.txt");
    assert_eq!(row(&list, "to-link.txt")["kind"], "symlink");
    assert_eq!(
        std::fs::read(dir.join(CHANGES_DIR).join("same-size.txt")).unwrap(),
        b"v2"
    );
    assert_eq!(list["scanned"], 8);
}

/// 檔很多時開始前的樣子會超過巡查讀檔的上限：它是工人自己讀的，照樣取得回來。
#[test]
fn a_very_long_list_of_files_is_still_collected() {
    let c = case("many");
    for i in 0..100_000 {
        std::fs::write(c.work.join(format!("{i:0>70}")), "").unwrap();
    }
    let (dir, _) = c.order(2, 1, &pass("echo a > a.txt"));
    // 十萬個檔要看兩遍：平常幾秒，電腦忙時量到 61 秒。閒的時候也要三十秒以上時是程式變慢，不再放寬。
    let ran = run_worker_within(&dir, Duration::from_secs(120));
    assert_eq!(ran.code, Some(0), "{}", ran.stderr);
    let base = std::fs::metadata(c.base_file(1)).unwrap().len();
    assert!(
        base > foreman::read_file::RUN_FILE_MAX,
        "底只有 {base}，試不到"
    );
    assert!(
        matches!(finish(&dir).outcome, Outcome::Passed { .. }),
        "{:?}",
        finish(&dir).outcome
    );
}
