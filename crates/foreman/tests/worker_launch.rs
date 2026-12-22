//! 工人經「怎麼啟動 AI」那一塊起 AI：第一次帶新的對話編號、AI 印了「對話開了」才記、下一次接回同一個；
//! AI 在派工單的 `ai.cwd` 做事、環境照派工單拿掉與加上；被中斷過的題目多一段話；
//! AI 交了結果卻不結束，等滿上限工人自己砍、照交的結果寫；沒交結果被別人砍的照舊不寫。
//!
//! 邊界：AI 是一小段 `/bin/sh`（把收到的對話參數、`pwd`、環境、題目那一行寫進這次的執行資料夾，再照劇本印行）；
//! 工人程式、檔、訊號、時間都是真的；派工單是測試手寫的（控制程式怎麼填見 tests/watch_tick.rs）。
//! 保護不到：真的 Claude Code 的參數與輸出（tests/worker_claude.rs、tests/claude_real.rs）；經系統起時的環境（tests/worker_systemd.rs）；
//! 預設的等待上限是 60 秒這個數字（這裡用派工單調短，不真等 60 秒）；還沒到上限前不砍（tests/worker_run.rs 第 8 列）；
//! 收回 AI 的改動（tests/worker_collect.rs）。
#![allow(clippy::unwrap_used, clippy::expect_used)]

mod worker_common;

use foreman::worker::line::parse_prompt_line;
use foreman::worker::message::{
    Finish, ORDER_FILE, Order, Outcome, RESULT_FILE, STDERR_FILE, read_finish, write_order,
};
use foreman::worker::talks::{read_talks, talks_path};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::Duration;
use worker_common::{
    order, run_worker, sh, sigterm, start_worker, start_worker_env, temp_dir, wait_file, wait_until,
};

const PASSED: &str = r#"{"type":"result","outcome":{"kind":"passed"}}"#;
const NAME: &str = "寫程式";
const INTERRUPTED: &str = "這一格上一次做到一半被中斷了。先看哪些已經做完，只補還沒做完的。";

/// 當 AI 的一段 sh：先把收到的東西寫進執行資料夾 `probe`，再照 `body` 演。
/// 工人把對話參數接在指令最後，`sh -c` 收成 `$0`（`--session-id`／`--resume`）與 `$1`（編號）。
fn ai(probe: &Path, body: &str) -> Vec<String> {
    let p = probe.display();
    sh(&format!(
        r#"P='{p}'; echo "$0 $1" > "$P/args"; pwd > "$P/pwd"; env > "$P/env"; IFS= read -r line; printf '%s\n' "$line" > "$P/prompt"; {body}"#
    ))
}

/// 印「對話開了」，編號照工人給的。
const SESSION: &str = r#"printf '{"type":"session","id":"%s"}\n' "$1";"#;

fn pass() -> String {
    format!("echo '{PASSED}'; cat > /dev/null")
}

/// 第 7 件工作、執行編號 `run` 的派工單，放進 `root` 底下的執行資料夾；AI 由 `body` 演。
fn prepare(root: &Path, run: u64, conversation: Option<&str>, body: &str) -> (PathBuf, Order) {
    let dir = root.join(format!("j7-r{run}"));
    std::fs::create_dir_all(&dir).unwrap();
    let mut o = order("請寫", ai(&dir, body));
    o.run = run;
    o.conversation = conversation.map(str::to_string);
    write_order(&dir, &o).unwrap();
    (dir, o)
}

fn write(dir: &Path, o: &Order) {
    write_order(dir, o).unwrap();
}

/// AI 收到的對話參數（`--session-id <編號>` 拆成兩個）。
fn args(dir: &Path) -> (String, String) {
    let text = std::fs::read_to_string(dir.join("args")).unwrap();
    let (flag, id) = text.trim().split_once(' ').unwrap();
    (flag.to_string(), id.to_string())
}

fn finish(dir: &Path) -> Finish {
    read_finish(dir).unwrap().unwrap()
}

fn talks(root: &Path) -> BTreeMap<String, String> {
    read_talks(root, 7).unwrap()
}

/// UUID 的形狀：8-4-4-4-12 小寫十六進位、第 4 版。
fn is_uuid(id: &str) -> bool {
    let parts: Vec<&str> = id.split('-').collect();
    parts.iter().map(|p| p.len()).collect::<Vec<_>>() == [8, 4, 4, 4, 12]
        && id
            .chars()
            .all(|c| c == '-' || c.is_ascii_digit() || ('a'..='f').contains(&c))
        && parts[2].starts_with('4')
        && parts[3].starts_with(['8', '9', 'a', 'b'])
}

/// 1、2：第一次開新對話，AI 印了對話開了才記進紀錄檔；同一件工作下一次執行接回同一個。
#[test]
fn first_run_opens_and_next_run_resumes_the_same_talk() {
    let root = temp_dir("launch-resume");
    let body = format!("{SESSION} {}", pass());
    let (first, _) = prepare(&root, 2, Some(NAME), &body);
    let ran = run_worker(&first);
    assert_eq!(ran.code, Some(0), "{}", ran.stderr);
    let (flag, id) = args(&first);
    assert_eq!(flag, "--session-id");
    assert!(is_uuid(&id), "{id}");
    assert_eq!(talks(&root).get(NAME), Some(&id));
    assert_eq!(finish(&first).conversation_id.as_deref(), Some(id.as_str()));
    assert!(
        ran.stderr.contains(&format!("執行編號 2、對話 {id}")),
        "{}",
        ran.stderr
    );

    let before = std::fs::read(talks_path(&root, 7)).unwrap();
    let (second, _) = prepare(&root, 3, Some(NAME), &body);
    let ran = run_worker(&second);
    assert_eq!(ran.code, Some(0), "{}", ran.stderr);
    assert_eq!(args(&second), ("--resume".to_string(), id.clone()));
    assert_eq!(std::fs::read(talks_path(&root, 7)).unwrap(), before);
    assert_eq!(finish(&second).conversation_id, Some(id));
}

/// 3：AI 還沒印對話開了就被整組砍掉：紀錄檔沒記，下一次開另一個新對話。
/// 把「印了才記」改成「起之前就記」這列會紅（下一次會去接一段沒開成的對話）。
#[test]
fn killed_before_opening_the_talk_records_nothing() {
    let root = temp_dir("launch-killed-early");
    let (first, _) = prepare(&root, 2, Some(NAME), r#"echo $$ > "$P/pid"; exec sleep 30"#);
    let worker = start_worker(&first);
    wait_file(&first.join("pid"));
    worker.kill_group();
    assert!(!first.join(RESULT_FILE).exists());
    assert_eq!(talks(&root).get(NAME), None);
    let (_, first_id) = args(&first);

    let (second, _) = prepare(&root, 3, Some(NAME), &format!("{SESSION} {}", pass()));
    run_worker(&second);
    let (flag, id) = args(&second);
    assert_eq!(flag, "--session-id");
    assert_ne!(id, first_id);
}

/// 4：AI 印了對話開了之後才被砍：紀錄檔有，下一次接回。
#[test]
fn killed_after_opening_the_talk_resumes_next_time() {
    let root = temp_dir("launch-killed-late");
    let (first, _) = prepare(
        &root,
        2,
        Some(NAME),
        &format!(r#"{SESSION} echo $$ > "$P/pid"; exec sleep 30"#),
    );
    let worker = start_worker(&first);
    wait_file(&first.join("pid"));
    wait_until(Duration::from_secs(5), "紀錄檔記下對話", || {
        read_talks(&root, 7).is_ok_and(|t| t.contains_key(NAME))
    });
    worker.kill_group();
    let (_, id) = args(&first);
    assert_eq!(talks(&root).get(NAME), Some(&id));

    let (second, _) = prepare(&root, 3, Some(NAME), &format!("{SESSION} {}", pass()));
    run_worker(&second);
    assert_eq!(args(&second), ("--resume".to_string(), id));
}

/// 5：派工單沒有對話名字：不產生紀錄檔，每次都開新的，結果檔照樣有這次的對話編號。
#[test]
fn no_conversation_name_means_new_talk_every_time() {
    let root = temp_dir("launch-no-name");
    let body = format!("{SESSION} {}", pass());
    let (first, _) = prepare(&root, 2, None, &body);
    let (second, _) = prepare(&root, 3, None, &body);
    run_worker(&first);
    run_worker(&second);
    assert!(!talks_path(&root, 7).exists());
    let (f1, id1) = args(&first);
    let (f2, id2) = args(&second);
    assert_eq!((f1.as_str(), f2.as_str()), ("--session-id", "--session-id"));
    assert_ne!(id1, id2);
    assert_eq!(finish(&second).conversation_id, Some(id2));
}

/// 6：紀錄檔是亂寫的：不起 AI，交「沒做完：對話紀錄讀不懂」。當成沒記過默默開新對話的話這列紅。
#[test]
fn unreadable_talks_file_stops_before_starting_ai() {
    let root = temp_dir("launch-junk-talks");
    std::fs::write(talks_path(&root, 7), "亂寫").unwrap();
    let (dir, _) = prepare(&root, 2, Some(NAME), &pass());
    let ran = run_worker(&dir);
    assert_eq!(ran.code, Some(0), "{}", ran.stderr);
    match finish(&dir).outcome {
        Outcome::Broken { reason } => assert!(reason.contains("對話紀錄讀不懂"), "{reason}"),
        other => panic!("{other:?}"),
    }
    assert!(!dir.join("args").exists(), "AI 不該被起");
}

/// 7：AI 在派工單的 `ai.cwd` 做事（不是執行資料夾），同一件工作第二次看得到第一次寫的檔；錯誤輸出照舊在執行資料夾。
/// 改回在執行資料夾做這列會紅。
#[test]
fn ai_works_in_the_job_folder() {
    let root = temp_dir("launch-cwd");
    let work = root.join("work").join("j7");
    std::fs::create_dir_all(&work).unwrap();
    let (first, mut o1) = prepare(
        &root,
        2,
        Some(NAME),
        &format!("echo 第一次 > 留下的.txt; echo 錯誤 >&2; {}", pass()),
    );
    o1.ai.cwd = Some(work.clone());
    write(&first, &o1);
    run_worker(&first);
    assert_eq!(wait_file(&first.join("pwd")).trim(), work.to_str().unwrap());
    assert!(
        std::fs::read_to_string(first.join(STDERR_FILE))
            .unwrap()
            .contains("錯誤")
    );

    let (second, mut o2) = prepare(
        &root,
        3,
        Some(NAME),
        &format!(r#"cat 留下的.txt > "$P/seen"; {}"#, pass()),
    );
    o2.ai.cwd = Some(work.clone());
    write(&second, &o2);
    run_worker(&second);
    assert_eq!(wait_file(&second.join("seen")), "第一次\n");
}

/// 8：環境：派工單要拿掉的沒了、要加的有了；同名時加的蓋過拿掉的；工人自己設的工作編號蓋不掉。
/// `spawn_ai` 不套 `env_remove` 這列會紅。
#[test]
fn ai_env_follows_the_order() {
    let root = temp_dir("launch-env");
    let (dir, mut o) = prepare(&root, 2, None, &pass());
    o.ai.env_remove = vec!["FOREMAN_T_GONE".to_string(), "FOREMAN_T_BOTH".to_string()];
    o.ai.env = BTreeMap::from([
        ("FOREMAN_T_NEW".to_string(), "2".to_string()),
        ("FOREMAN_T_BOTH".to_string(), "3".to_string()),
        ("FOREMAN_JOB".to_string(), "999".to_string()),
    ]);
    write(&dir, &o);
    let ran = start_worker_env(&dir, &[("FOREMAN_T_GONE", "1"), ("FOREMAN_T_BOTH", "1")]).wait();
    assert_eq!(ran.code, Some(0), "{}", ran.stderr);
    let env = std::fs::read_to_string(dir.join("env")).unwrap();
    let lines: Vec<&str> = env.lines().collect();
    let cases = [
        ("FOREMAN_T_GONE", None),
        ("FOREMAN_T_NEW", Some("2")),
        ("FOREMAN_T_BOTH", Some("3")),
        ("FOREMAN_JOB", Some("7")),
    ];
    for (name, want) in cases {
        let got = lines
            .iter()
            .find_map(|l| l.strip_prefix(&format!("{name}=")));
        assert_eq!(got, want, "{name}");
    }
}

/// 9：上一次被中斷：題目最後多一段話，接在退回原因後面；沒被中斷沒有。
#[test]
fn interrupted_adds_a_paragraph_after_feedback() {
    let root = temp_dir("launch-interrupted");
    for (run, interrupted) in [(2, true), (3, false)] {
        let (dir, mut o) = prepare(&root, run, None, &pass());
        o.feedback = vec!["少了測試".to_string()];
        o.interrupted = interrupted;
        write(&dir, &o);
        run_worker(&dir);
        let text =
            parse_prompt_line(&std::fs::read_to_string(dir.join("prompt")).unwrap()).unwrap();
        if interrupted {
            assert_eq!(
                text,
                format!("請寫\n\n上次被退回的原因：\n- 少了測試\n\n\n{INTERRUPTED}\n")
            );
        } else {
            assert!(!text.contains(INTERRUPTED), "{text}");
        }
    }
}

/// 交了結果之後不理輸入被關、一直不結束的 AI。
fn lingering(root: &Path, line: &str, wait_ms: u64) -> (PathBuf, worker_common::Ran) {
    let (dir, mut o) = prepare(
        root,
        2,
        None,
        &format!(r#"echo '{line}'; echo $$ > "$P/pid"; exec sleep 30"#),
    );
    o.wait_after_result_ms = Some(wait_ms);
    write(&dir, &o);
    let ran = run_worker(&dir);
    (dir, ran)
}

/// 10：交了「過」之後賴著不走：等滿上限工人把它砍了、照交的結果寫、5 秒內結束。
/// 被砍判定拿掉「不是工人自己砍的」這列會紅（沒有結果檔）。
#[test]
fn ai_lingering_after_result_is_killed_and_result_kept() {
    let root = temp_dir("launch-linger");
    let (dir, ran) = lingering(&root, PASSED, 300);
    assert_eq!(ran.code, Some(0), "{}", ran.stderr);
    assert!(ran.took < Duration::from_secs(5), "花了 {:?}", ran.took);
    assert_eq!(finish(&dir).outcome, Outcome::Passed { children: None });
    assert!(
        ran.stderr
            .contains("AI 交了結果 0.3 秒還沒結束、工人把它砍了"),
        "{}",
        ran.stderr
    );
    let pid = std::fs::read_to_string(dir.join("pid")).unwrap();
    assert!(
        !Path::new(&format!("/proc/{}", pid.trim())).exists(),
        "AI 還在"
    );
}

/// 11：交的是讀不懂的結果行也算交了：砍掉後是「沒做完：AI 交的結果讀不懂」。
#[test]
fn lingering_after_unreadable_result_is_killed_too() {
    let root = temp_dir("launch-linger-bad");
    let (dir, ran) = lingering(&root, r#"{"type":"result"}"#, 300);
    assert_eq!(ran.code, Some(0), "{}", ran.stderr);
    match finish(&dir).outcome {
        Outcome::Broken { reason } => assert!(reason.contains("AI 交的結果讀不懂"), "{reason}"),
        other => panic!("{other:?}"),
    }
}

/// 12：沒交結果、一直在做事的不砍；之後被別人砍掉照舊不寫結果。
/// 等待上限拿掉「已經收到結果行」這個條件，這列會紅（1 秒時工人已經結束）。
#[test]
fn working_ai_without_result_is_not_killed() {
    let root = temp_dir("launch-no-result");
    let (dir, mut o) = prepare(
        &root,
        2,
        None,
        &format!(r#"{SESSION} echo $$ > "$P/pid"; exec sleep 30"#),
    );
    o.wait_after_result_ms = Some(100);
    write(&dir, &o);
    let mut worker = start_worker(&dir);
    let pid = wait_file(&dir.join("pid"));
    // 固定等：證明沒交結果不會被砍，等的是不該發生的事，沒有訊號可以等到。
    // 1 秒是交結果後等待上限（wait_after_result_ms 100）的 10 倍，寫錯時早就砍了。
    // 機器慢時只會看得比較鬆，不會冤枉變紅。
    std::thread::sleep(Duration::from_secs(1));
    assert!(!worker.exited(), "沒交結果的 AI 被砍了");
    sigterm(&pid);
    let ran = worker.wait();
    assert_eq!(ran.code, Some(3), "{}", ran.stderr);
    assert!(!dir.join(RESULT_FILE).exists());
    // 沒寫結果的那行摘要也帶對話編號（接不回時從紀錄查得到用的是哪一段）。
    let (_, id) = args(&dir);
    assert!(
        ran.stderr
            .contains(&format!("執行編號 2、對話 {id}、沒寫結果")),
        "{}",
        ran.stderr
    );
}

/// 13：派工單寫了不認得的 AI 種類：整份讀不懂，交「沒做完：派工單讀不懂」。
#[test]
fn unknown_ai_kind_is_broken() {
    let root = temp_dir("launch-kind");
    let (dir, _) = prepare(&root, 2, None, &pass());
    let text = std::fs::read_to_string(dir.join(ORDER_FILE)).unwrap();
    assert!(text.contains(r#""kind":"fake""#), "{text}");
    std::fs::write(
        dir.join(ORDER_FILE),
        text.replace(r#""kind":"fake""#, r#""kind":"robot""#),
    )
    .unwrap();
    run_worker(&dir);
    match finish(&dir).outcome {
        Outcome::Broken { reason } => assert!(reason.contains("派工單讀不懂"), "{reason}"),
        other => panic!("{other:?}"),
    }
    assert!(!dir.join("args").exists(), "AI 不該被起");
}

/// 14：派工單的指令是空的：AI 起不來，交「沒做完：AI 起不來：指令是空的」。
#[test]
fn empty_ai_command_is_broken() {
    let root = temp_dir("launch-empty");
    let (dir, mut o) = prepare(&root, 2, Some(NAME), &pass());
    o.ai.argv.clear();
    write(&dir, &o);
    run_worker(&dir);
    match finish(&dir).outcome {
        Outcome::Broken { reason } => assert!(reason.contains("指令是空的"), "{reason}"),
        other => panic!("{other:?}"),
    }
    assert!(!talks_path(&root, 7).exists());
}

/// 15：在執行資料夾裡手動跑 `foreman worker .`：紀錄檔照樣放在上層，不是執行資料夾裡。
#[test]
fn relative_dot_dir_still_keeps_talks_one_level_up() {
    let root = temp_dir("launch-dot");
    let (dir, _) = prepare(&root, 2, Some(NAME), &format!("{SESSION} {}", pass()));
    let out = Command::new(env!("CARGO_BIN_EXE_foreman"))
        .args(["worker", "."])
        .env_remove("FOREMAN_JOB")
        .env_remove("FOREMAN_RUN")
        .current_dir(&dir)
        .stdin(Stdio::null())
        .output()
        .unwrap();
    assert_eq!(
        out.status.code(),
        Some(0),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    assert!(talks_path(&root, 7).exists(), "紀錄檔該在上層");
    assert!(!dir.join("j7-talks.json").exists(), "不該寫進執行資料夾");
}

/// 16：AI 不讀題目就交結果、賴著不走，題目又大過管道容量：等待上限照樣生效。
/// 改回在等 AI 的同一條執行緒寫題目，工人卡在寫題目、這列逾時。
#[test]
fn huge_unread_prompt_does_not_block_the_wait_limit() {
    let root = temp_dir("launch-huge");
    let dir = root.join("j7-r2");
    std::fs::create_dir_all(&dir).unwrap();
    // 這支 AI 不讀輸入：直接交結果、記下程序編號、一直睡。
    let mut o = order(
        &"字".repeat(2_000_000),
        sh(&format!(
            r#"echo '{PASSED}'; echo $$ > '{}/pid'; exec sleep 30"#,
            dir.display()
        )),
    );
    o.wait_after_result_ms = Some(300);
    write_order(&dir, &o).unwrap();
    let ran = run_worker(&dir);
    assert_eq!(ran.code, Some(0), "{}", ran.stderr);
    assert!(ran.took < Duration::from_secs(5), "花了 {:?}", ran.took);
    assert_eq!(finish(&dir).outcome, Outcome::Passed { children: None });
}

/// 17：AI 報的對話編號跟給的不一樣：照 AI 報的記、印一行；之後再報的不算。
/// 改成記給的編號、或拿掉「只記第一次」，這列會紅。
#[test]
fn reported_talk_id_wins_and_only_the_first_counts() {
    let root = temp_dir("launch-other-id");
    let (dir, _) = prepare(
        &root,
        2,
        Some(NAME),
        &format!(
            r#"printf '{{"type":"session","id":"AAA"}}\n'; printf '{{"type":"session","id":"BBB"}}\n'; {}"#,
            pass()
        ),
    );
    let ran = run_worker(&dir);
    assert_eq!(ran.code, Some(0), "{}", ran.stderr);
    let (_, given) = args(&dir);
    assert_eq!(talks(&root).get(NAME).map(String::as_str), Some("AAA"));
    assert_eq!(finish(&dir).conversation_id.as_deref(), Some("AAA"));
    assert!(
        ran.stderr
            .contains(&format!("AI 報的對話編號 AAA 跟給的 {given} 不一樣")),
        "{}",
        ran.stderr
    );
}
