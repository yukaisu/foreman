//! 真的叫 Claude Code 的四支測試：經過控制程式啟動並交回結果、跑 `foreman claude-check` 每一項、砍掉接回、
//! 題目留了歧義時 AI 自己停下來問一題。
//!
//! GitHub 上不跑（全部 `#[ignore]`）：要這台機器的訂閱登入，每跑一輪約二十一次模型呼叫（最便宜的模型；第 2 支每一項約一兩次、共約十七次，第 3 支會起兩次，第 4 支一次）。
//! 誰在什麼時候跑：改到 worker/claude.rs、worker/launch.rs、工人起 AI 那一段或 `claude-check` 的人，合併前在本機跑
//!   PATH="$HOME/.local/bin:$PATH" cargo test --locked -p foreman --test claude_real -- --ignored --test-threads=1 --nocapture
//! （`claude` 要在 PATH 裡；模型換成別的用環境變數 FOREMAN_TEST_MODEL；四支都要用環境變數
//! FOREMAN_TEST_AI_PATH_PREPEND 給放 7 天那道擋的資料夾：控制程式少了它一支 AI 都不起、升版檢查第 1 項也算不過。）
//! 第一次在一台機器上跑先只跑第 1 支（`… --test claude_real starts_and_returns -- --ignored`）：它會數跑前跑後
//! 超過 30 天的舊對話紀錄份數，變少就停下、不要再跑（Claude Code 清掉了使用者的舊紀錄，救不回來）。
//!
//! 邊界：控制程式、工人、使用者層 systemd、Claude Code、模型都是真的；步驟表與提示詞是測試自己寫的。
//! 斷言只看檔案、單位、程序、對話編號，不看 AI 說的話。每支結束時（失敗也一樣）把自己開頭底下的單位全部強制砍掉。
//! 保護不到：撞額度、連開很久（一格連跑兩小時另在 tests/claude_long.rs，不在這裡跑）、AI 故意繞過擋法、`--safe-mode` 有沒有真的擋住使用者的規則。
//! 升版當天由控制程式自己跑 `foreman claude-check`；這裡第 2 支跑同一套，每一項都要過。
#![allow(clippy::unwrap_used, clippy::expect_used)]

mod claude_stage;
mod engine_common;
mod store_common;
mod worker_common;

use claude_stage::{Stage, claude, content, model, share_versions, wait_for, wait_within};
use foreman::worker::message::{Outcome, read_finish};
use foreman::worker::service::Services;
use std::path::PathBuf;
use std::process::Command;
use std::time::{Duration, SystemTime};
use worker_common::temp_dir;

// ---- 一個單位裡有哪些程序 ----

/// 單位裡每個程序：編號、上層程序編號、指令列（拆好的）。
struct Proc {
    pid: u32,
    ppid: u32,
    argv: Vec<String>,
}

/// 單位的程序清單（從它在 cgroup 的位置讀）。單位不在、讀不到回空的。
fn procs_of(unit: &str) -> Vec<Proc> {
    let out = Command::new("systemctl")
        .args(["--user", "show", "-p", "ControlGroup", "--value", unit])
        .output()
        .unwrap();
    let group = String::from_utf8_lossy(&out.stdout).trim().to_string();
    if group.is_empty() {
        return Vec::new();
    }
    let list =
        std::fs::read_to_string(format!("/sys/fs/cgroup{group}/cgroup.procs")).unwrap_or_default();
    list.lines()
        .filter_map(|l| l.trim().parse::<u32>().ok())
        .filter_map(|pid| {
            let cmdline = std::fs::read(format!("/proc/{pid}/cmdline")).ok()?;
            let stat = std::fs::read_to_string(format!("/proc/{pid}/stat")).ok()?;
            // 第二欄（程式名）在括號裡、可能有空白：從最後一個右括號後面數，第 2 個是上層程序編號。
            let ppid = stat
                .rsplit_once(')')?
                .1
                .split_whitespace()
                .nth(1)?
                .parse()
                .ok()?;
            let argv = cmdline
                .split(|b| *b == 0)
                .filter(|a| !a.is_empty())
                .map(|a| String::from_utf8_lossy(a).into_owned())
                .collect();
            Some(Proc { pid, ppid, argv })
        })
        .collect()
}

fn show(procs: &[Proc]) -> String {
    procs
        .iter()
        .map(|p| format!("{} (上層 {}) {:?}", p.pid, p.ppid, p.argv))
        .collect::<Vec<_>>()
        .join("\n")
}

/// `~/.claude/projects` 底下超過 30 天沒改過的對話紀錄（`*.jsonl`）份數；資料夾不在回 `None`。
fn old_talk_logs(cutoff: SystemTime) -> Option<usize> {
    let home = std::env::var_os("HOME")?;
    let root = PathBuf::from(home).join(".claude/projects");
    if !root.is_dir() {
        return None;
    }
    let mut count = 0;
    let mut stack = vec![root];
    while let Some(dir) = stack.pop() {
        let Ok(entries) = std::fs::read_dir(&dir) else {
            continue;
        };
        for entry in entries.flatten() {
            let path = entry.path();
            let Ok(meta) = entry.metadata() else { continue };
            if meta.is_dir() {
                stack.push(path);
            } else if path.extension().is_some_and(|e| e == "jsonl")
                && meta.modified().is_ok_and(|m| m < cutoff)
            {
                count += 1;
            }
        }
    }
    Some(count)
}

/// 1. 啟動並交回結果：工作走完、AI 寫的檔在、只有 1 次執行、結果檔的對話編號就是紀錄檔記的；
///    跑前跑後超過 30 天的舊對話紀錄份數一樣。
#[test]
#[ignore = "要訂閱登入、會用訂閱額度；合併前在本機跑，見檔頭"]
fn starts_and_returns_a_result() {
    // 前後用同一個分界時間：各自用當下算的話，剛好跨過 30 天的檔會讓後一次多算，蓋掉少掉的那份。
    let cutoff = SystemTime::now() - Duration::from_secs(30 * 24 * 3600);
    let before = old_talk_logs(cutoff);
    if before.is_none() {
        println!("沒數：找不到對話紀錄資料夾");
    }
    let stage = Stage::new("hello");
    let job = stage.open("在目前資料夾建立 hello.txt，內容只有 OK。做完回報過。");
    let run = stage.run();
    stage.wait_done(job);
    let _ = run.stop();
    println!("{}", stage.scene(job));
    assert_eq!(content(&stage.work(job).join("hello.txt")), "OK");
    let rows = stage.rows(job);
    assert_eq!(rows.len(), 1, "{rows:?}");
    assert_eq!(rows[0].result.as_deref(), Some("passed"));
    let finish = read_finish(&stage.run_dir(job, 1)).unwrap().unwrap();
    let id = finish.conversation_id.expect("結果檔沒有對話編號");
    assert_eq!(stage.talk(job), Some(id));
    old_talk_logs_kept(cutoff, before);
}

/// 跑完再數一次超過 `cutoff` 的舊對話紀錄，比跑前（`before`）少就失敗。數不到（沒有紀錄資料夾）不比。
fn old_talk_logs_kept(cutoff: SystemTime, before: Option<usize>) {
    let after = old_talk_logs(cutoff);
    if let (Some(b), Some(a)) = (before, after) {
        assert!(
            a >= b,
            "超過 30 天的舊對話紀錄變少了（{b} → {a}）：可能是 Claude Code 清掉了你的舊紀錄。先停下、不要再跑；\
             確認這段時間有沒有別的 Claude Code 對話在跑（接回舊對話會讓舊檔變新）再決定"
        );
        println!("超過 30 天的對話紀錄：跑前 {b} 份、跑後 {a} 份");
    }
}

/// 3. 砍掉接回：AI 寫完第一個檔、在等的時候整組強制砍掉；重派後接回同一段對話做完。
#[test]
#[ignore = "要訂閱登入、會用訂閱額度；合併前在本機跑，見檔頭"]
fn killed_halfway_resumes_the_same_conversation() {
    let stage = Stage::new("resume");
    let job = stage.open(
        // 「內容 A」曾被 AI 讀成「內容待提供」而停下：寫明檔案內容就是那一個字母。
        "依序做，每步分開做：1) 建立檔案 part1.txt，檔案內容就是一個大寫英文字母 A；2) 用 Bash 前景執行 `timeout 20 tail -f /dev/null`（會等 20 秒，這是正常的）；3) 建立檔案 part2.txt，檔案內容就是一個大寫英文字母 B。三步都做完回報過。",
    );
    let run = stage.run();
    let part1 = stage.work(job).join("part1.txt");
    wait_for(
        "part1.txt 出現、對話編號記下",
        || part1.exists() && stage.talk(job).is_some(),
        || stage.scene(job),
    );
    // 等 AI 真的在跑中間那道等待的指令才砍：part1.txt 剛出現時，那一步可能還沒寫進對話紀錄。
    let unit = stage.names.unit(job, 1);
    wait_for(
        "中間那道 tail -f /dev/null 出現在單位裡",
        || {
            procs_of(&unit).iter().any(|p| {
                p.argv.first().is_some_and(|x| x.ends_with("tail"))
                    && p.argv.iter().any(|x| x == "/dev/null")
            })
        },
        || format!("{}\n{}", show(&procs_of(&unit)), stage.scene(job)),
    );
    let first_talk = stage.talk(job).unwrap();
    stage.sys.kill(&unit).unwrap();
    stage.wait_done(job);
    let _ = run.stop();
    println!("{}", stage.scene(job));
    let results: Vec<_> = stage.rows(job).iter().map(|r| r.result.clone()).collect();
    assert_eq!(
        results,
        [Some("lost".to_string()), Some("passed".to_string())],
        "{}",
        stage.scene(job)
    );
    assert_eq!(content(&part1), "A");
    assert_eq!(content(&stage.work(job).join("part2.txt")), "B");
    let second = read_finish(&stage.run_dir(job, 2)).unwrap().unwrap();
    assert_eq!(second.conversation_id.as_deref(), Some(first_talk.as_str()));
    assert_eq!(stage.talk(job), Some(first_talk));
}

/// 2. 跑 `foreman claude-check`：每一項全過（升版當天控制程式自己跑的就是這一套），而且跑完 PATH 上那支 `claude`
///    指到的檔沒變（控制程式叫起來的 AI 帶了關自動更新的設定，沒有把 Claude Code 升版）。
#[test]
#[ignore = "要訂閱登入、會用訂閱額度；合併前在本機跑，見檔頭"]
fn claude_check_passes_every_item() {
    // 第 9 項自己起一支 Claude Code 代替你（不經過工人），它的保留天數設定漏了也會清舊紀錄：跟第 1 支一樣前後數。
    let cutoff = SystemTime::now() - Duration::from_secs(30 * 24 * 3600);
    let before_logs = old_talk_logs(cutoff);
    let dir = temp_dir("claude-real-check");
    let db = dir.join("foreman.db");
    share_versions(&db);
    let candidate = claude();
    let target = |p: &str| std::fs::canonicalize(p).ok();
    let before = target(&candidate);
    let mut cmd = Command::new(env!("CARGO_BIN_EXE_foreman"));
    cmd.args([
        "claude-check",
        "--candidate",
        &candidate,
        "--model",
        &model(),
        "--db",
    ])
    .arg(&db);
    if let Some(dir) = std::env::var_os("FOREMAN_TEST_AI_PATH_PREPEND") {
        cmd.arg("--ai-path-prepend").arg(dir);
    }
    let out = cmd.output().unwrap();
    let text = format!(
        "{}{}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
    println!("{text}");
    assert_eq!(out.status.code(), Some(0), "沒有每一項都過：\n{text}");
    for n in foreman::cmd_claude_check::items() {
        assert!(
            text.lines()
                .any(|l| l.contains(&format!("：{n:>2} ")) && l.contains("  過")),
            "第 {n} 項沒有寫過：\n{text}"
        );
    }
    assert_eq!(
        target(&candidate),
        before,
        "跑完之後 {candidate} 指到的檔變了：Claude Code 可能被升版（關自動更新的設定沒生效）"
    );
    old_talk_logs_kept(cutoff, before_logs);
}

/// 4. 題目故意留一個選錯要整段重做的歧義（「表格檔」是 CSV 還是 Excel、查不到），走真的派工單（派工單帶「什麼時候該問、
///    怎麼問」那段）：AI 交回問題、那次執行收成 asked，至少一題、每題兩個以上選項、預設在選項裡。
///    不過時先看是題目不夠歧義（AI 照其中一種做了）還是 AI 沒照格式交（結果讀不懂），改題目重跑。
#[test]
#[ignore = "要訂閱登入、會用訂閱額度；合併前在本機跑，見檔頭"]
fn asks_when_ambiguous() {
    let stage = Stage::new("ask");
    let job = stage.open(
        "使用者說：「把待辦清單匯出成表格檔，給會計那邊用。」待辦清單就是這三行：買牛奶、繳電費、寄報稅資料。\
         會計那邊可能要 CSV（他們的系統匯入用），也可能要 Excel 檔（直接打開來看），兩種寫出來的檔完全不同，\
         選錯了對方整份不能用、要整段重做；你在這裡查不到他們要哪一種，也沒有別的資料可以看。\
         定了格式之後，在目前資料夾寫出那個檔，做完回報過。",
    );
    let run = stage.run();
    wait_within(
        "AI 交回問題、或工作停下",
        Duration::from_secs(600),
        || {
            stage
                .rows(job)
                .iter()
                .any(|r| r.result.as_deref() == Some("asked"))
                || !matches!(
                    stage.status(job),
                    foreman_core::decide::Status::Running { .. }
                )
        },
        || stage.scene(job),
    );
    let _ = run.stop();
    println!("{}", stage.scene(job));
    let rows = stage.rows(job);
    assert_eq!(
        rows.last().and_then(|r| r.result.as_deref()),
        Some("asked"),
        "AI 沒有停下來問：\n{}",
        stage.scene(job)
    );
    let finish = read_finish(&stage.run_dir(job, rows.last().unwrap().run))
        .unwrap()
        .unwrap();
    assert_eq!(finish.outcome, Outcome::Asking, "{finish:?}");
    let questions = finish.form.map(|f| f.questions).unwrap_or_default();
    assert!(!questions.is_empty(), "沒有題目");
    for q in &questions {
        println!(
            "AI 問：{}（選項 {}，預設 {}，{} 小時，{}）",
            q.text,
            q.options
                .iter()
                .map(|o| o.key.as_str())
                .collect::<Vec<_>>()
                .join("／"),
            q.default,
            q.due_hours,
            if q.undoable { "退得掉" } else { "退不掉" }
        );
        assert!(q.options.len() >= 2, "{q:?}");
        assert!(q.options.iter().any(|o| o.key == q.default), "{q:?}");
    }
}
