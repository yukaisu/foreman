//! 假 AI 的起落紀錄與兩種新演法：同一件工作同時兩個在跑會記 `clash`、不同工作或前一個死了不會；
//! `ignore-term` 收到 SIGTERM 不死、強制砍才死；`background` 開的背景程式不會拖住讀它輸出的一方；
//! 紀錄檔位置寫在題目裡（`fake: record <檔>`）也記得到，寫錯（相對路徑、兩次、跟 `--record` 一起給）結束碼 2。
//!
//! 邊界：直接起 `foreman fake-ai`（不經工人），自己設 `FOREMAN_JOB`、`FOREMAN_RUN`、送題目行；
//! 程序、檔、鎖、訊號、時間都是真的。
//! 保護不到：經工人與系統起的假 AI（tests/worker_systemd.rs）。
#![allow(clippy::unwrap_used, clippy::expect_used)]

mod worker_common;

use foreman::worker::fake_ai::{RecordEntry, RecordEvent, read_record};
use foreman::worker::line::prompt_line;
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, Command, Stdio};
use std::time::{Duration, Instant};
use worker_common::{temp_dir, wait_until};

/// 一個在跑的假 AI。輸入握在這裡不關（關了它會當成工人叫它走）；測試結束時沒死的砍掉。
struct Fake {
    child: Child,
    stdin: Option<ChildStdin>,
}

impl Fake {
    fn start(record: &Path, job: i64, run: u64, prompt: &str) -> Fake {
        Fake::spawn(&["--record".as_ref(), record.as_os_str()], job, run, prompt)
    }

    /// 起假 AI，指令列參數照給（`fake-ai` 後面那些）。
    fn spawn(args: &[&std::ffi::OsStr], job: i64, run: u64, prompt: &str) -> Fake {
        let mut child = Command::new(env!("CARGO_BIN_EXE_foreman"))
            .arg("fake-ai")
            .args(args)
            .env("FOREMAN_JOB", job.to_string())
            .env("FOREMAN_RUN", run.to_string())
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .unwrap();
        let mut stdin = child.stdin.take().unwrap();
        writeln!(stdin, "{}", prompt_line(&format!("審查\n{prompt}"))).unwrap();
        Fake {
            child,
            stdin: Some(stdin),
        }
    }

    fn pid(&self) -> u32 {
        self.child.id()
    }

    /// 強制砍並收掉（鎖在程序真的結束才放）。
    fn kill(&mut self) {
        self.child.kill().unwrap();
        self.child.wait().unwrap();
    }
}

impl Drop for Fake {
    fn drop(&mut self) {
        if let Ok(None) = self.child.try_wait() {
            let _ = self.child.kill();
            let _ = self.child.wait();
        }
    }
}

fn record_file(name: &str) -> PathBuf {
    temp_dir(&format!("fake-ai-{name}")).join("紀錄.txt")
}

fn entries(record: &Path) -> Vec<RecordEntry> {
    read_record(record).unwrap()
}

fn has(record: &Path, event: RecordEvent, pid: u32) -> bool {
    entries(record)
        .iter()
        .any(|e| e.event == event && e.pid == pid)
}

/// 等到這個假 AI 記下 `start`（鎖已經掛上）。
fn wait_started(record: &Path, fake: &Fake) {
    wait_until(Duration::from_secs(5), "假 AI 記下 start", || {
        has(record, RecordEvent::Start, fake.pid())
    });
}

fn has_any(record: &Path, event: RecordEvent) -> bool {
    entries(record).iter().any(|e| e.event == event)
}

fn clashes(record: &Path) -> usize {
    entries(record)
        .iter()
        .filter(|e| e.event == RecordEvent::Clash)
        .count()
}

#[test]
fn same_job_twice_is_a_clash() {
    let record = record_file("same");
    let first = Fake::start(&record, 7, 2, "fake: work 30000");
    wait_started(&record, &first);
    let second = Fake::start(&record, 7, 3, "fake: work 30000");
    wait_started(&record, &second);
    let rows = entries(&record);
    let clash: Vec<&RecordEntry> = rows
        .iter()
        .filter(|e| e.event == RecordEvent::Clash)
        .collect();
    assert_eq!(clash.len(), 1, "{rows:?}");
    // 撞到的是後起的那個，工作與執行編號照環境變數記。
    assert_eq!(
        (clash[0].pid, clash[0].job, clash[0].run),
        (second.pid(), 7, 3)
    );
}

#[test]
fn different_jobs_do_not_clash() {
    let record = record_file("different");
    let first = Fake::start(&record, 7, 2, "fake: work 30000");
    wait_started(&record, &first);
    let second = Fake::start(&record, 8, 1, "fake: work 30000");
    wait_started(&record, &second);
    assert_eq!(clashes(&record), 0, "{:?}", entries(&record));
}

#[test]
fn after_a_kill_the_next_one_does_not_clash() {
    let record = record_file("killed");
    let mut first = Fake::start(&record, 7, 2, "fake: work 30000");
    wait_started(&record, &first);
    first.kill();
    let second = Fake::start(&record, 7, 3, "fake: work 30000");
    wait_started(&record, &second);
    assert_eq!(clashes(&record), 0, "{:?}", entries(&record));
}

#[test]
fn background_program_left_alive_does_not_hold_the_lock() {
    let record = record_file("background-lock");
    let mut first = Fake::start(&record, 7, 2, "fake: background 60000\nfake: work 30000");
    wait_until(Duration::from_secs(5), "記下 background", || {
        has_any(&record, RecordEvent::Background)
    });
    let bg = entries(&record)
        .into_iter()
        .find(|e| e.event == RecordEvent::Background)
        .unwrap();
    first.kill();
    assert!(
        Path::new(&format!("/proc/{}", bg.pid)).exists(),
        "背景程式應該還活著"
    );
    // 鎖檔不讓子程序繼承：假 AI 死了，背景程式還活著也不握著鎖。
    let second = Fake::start(&record, 7, 3, "fake: work 30000");
    wait_started(&record, &second);
    assert_eq!(clashes(&record), 0, "{:?}", entries(&record));
    let _ = Command::new("kill")
        .args(["-KILL", &bg.pid.to_string()])
        .status();
}

#[test]
fn ignore_term_survives_sigterm_and_dies_on_kill() {
    let record = record_file("ignore-term");
    let mut fake = Fake::start(&record, 7, 2, "fake: ignore-term\nfake: work 30000");
    // 記下 start 時已經換成「不理」的那一份（掛鎖與 start 都在換成之後才做），程序編號不變。
    wait_started(&record, &fake);
    let ok = Command::new("kill")
        .args(["-TERM", &fake.pid().to_string()])
        .status()
        .unwrap()
        .success();
    assert!(ok);
    std::thread::sleep(Duration::from_millis(500));
    assert!(
        fake.child.try_wait().unwrap().is_none(),
        "收到 SIGTERM 0.5 秒後應該還活著"
    );
    fake.child.kill().unwrap();
    let status = fake.child.wait().unwrap();
    assert_eq!(
        std::os::unix::process::ExitStatusExt::signal(&status),
        Some(9)
    );
    let next = Fake::start(&record, 7, 3, "fake: work 30000");
    wait_started(&record, &next);
    assert_eq!(clashes(&record), 0, "{:?}", entries(&record));
}

#[test]
fn ignore_term_still_plays_the_rest_of_the_script() {
    let record = record_file("ignore-term-plays");
    let mut fake = Fake::start(
        &record,
        7,
        2,
        "fake: ignore-term\nfake: result failed 換了之後照演\nfake: exit 4",
    );
    let mut out = String::new();
    // 交了結果後等輸入被關：關掉、讀到結尾。
    let mut stdout = fake.child.stdout.take().unwrap();
    wait_started(&record, &fake);
    drop(fake.stdin.take());
    stdout.read_to_string(&mut out).unwrap();
    assert!(out.contains("換了之後照演"), "{out}");
    assert_eq!(fake.child.wait().unwrap().code(), Some(4));
    assert!(has(&record, RecordEvent::End, fake.pid()));
}

#[test]
fn background_program_does_not_hold_the_output() {
    let record = record_file("background");
    let mut fake = Fake::start(&record, 7, 2, "fake: background 60000\nfake: result passed");
    wait_until(Duration::from_secs(5), "記下 background", || {
        has_any(&record, RecordEvent::Background)
    });
    let bg = entries(&record)
        .into_iter()
        .find(|e| e.event == RecordEvent::Background)
        .unwrap();
    assert_ne!(bg.pid, fake.pid());
    let comm = std::fs::read_to_string(format!("/proc/{}/comm", bg.pid)).unwrap();
    assert_eq!(comm.trim(), "sleep");
    // 關掉輸入、讀輸出到結尾、等它結束：背景程式還活著也要 2 秒內完成。
    let started = Instant::now();
    drop(fake.stdin.take());
    let mut out = String::new();
    fake.child
        .stdout
        .take()
        .unwrap()
        .read_to_string(&mut out)
        .unwrap();
    assert_eq!(fake.child.wait().unwrap().code(), Some(0));
    assert!(
        started.elapsed() < Duration::from_secs(2),
        "{:?}",
        started.elapsed()
    );
    assert!(has(&record, RecordEvent::End, fake.pid()));
    // 背景程式不歸假 AI 收，這裡自己砍掉。
    let _ = Command::new("kill")
        .args(["-KILL", &bg.pid.to_string()])
        .status();
}

/// 起假 AI、送題目、關輸入、等它結束，回（結束碼, 錯誤輸出）。
fn run_once(args: &[&str], env: &[(&str, &str)], prompt: &str) -> (Option<i32>, String) {
    let mut cmd = Command::new(env!("CARGO_BIN_EXE_foreman"));
    cmd.arg("fake-ai")
        .args(args)
        .env_remove("FOREMAN_JOB")
        .env_remove("FOREMAN_RUN")
        .envs(env.iter().copied())
        .stdin(Stdio::piped())
        .stdout(Stdio::null())
        .stderr(Stdio::piped());
    let mut child = cmd.spawn().unwrap();
    let mut stdin = child.stdin.take().unwrap();
    let _ = writeln!(stdin, "{}", prompt_line(prompt));
    drop(stdin);
    let out = child.wait_with_output().unwrap();
    (
        out.status.code(),
        String::from_utf8_lossy(&out.stderr).into_owned(),
    )
}

#[test]
fn record_in_prompt_writes_start_and_end() {
    let record = record_file("prompt-record");
    let prompt = format!("fake: record {}\nfake: result passed", record.display());
    let mut fake = Fake::spawn(&[], 7, 2, &prompt);
    wait_started(&record, &fake);
    drop(fake.stdin.take());
    assert_eq!(fake.child.wait().unwrap().code(), Some(0));
    let rows = entries(&record);
    let events: Vec<(RecordEvent, i64, u64, u32)> = rows
        .iter()
        .map(|e| (e.event, e.job, e.run, e.pid))
        .collect();
    let pid = fake.pid();
    assert_eq!(
        events,
        [
            (RecordEvent::Start, 7, 2, pid),
            (RecordEvent::End, 7, 2, pid)
        ],
        "{rows:?}"
    );
}

#[test]
fn record_in_prompt_survives_becoming_term_ignored() {
    let record = record_file("prompt-record-ignore-term");
    let prompt = format!(
        "fake: ignore-term\nfake: record {}\nfake: work 30000",
        record.display()
    );
    let mut fake = Fake::spawn(&[], 7, 2, &prompt);
    // 換成「不理」那一份之後才開紀錄檔：記得到代表紀錄檔位置跟著劇本傳過去了。
    wait_started(&record, &fake);
    fake.kill();
    assert_eq!(clashes(&record), 0, "{:?}", entries(&record));
}

#[test]
fn record_in_prompt_mistakes_exit_2() {
    let record = record_file("prompt-record-bad");
    let abs = record.to_str().unwrap();
    let env = [("FOREMAN_JOB", "7"), ("FOREMAN_RUN", "2")];
    // 相對路徑、空的：會落進每次執行自己的資料夾，散成很多份。
    for line in ["fake: record 紀錄.txt", "fake: record"] {
        let (code, err) = run_once(&[], &env, line);
        assert_eq!(code, Some(2), "{line}：{err}");
        assert!(err.contains(line) && err.contains("絕對路徑"), "{err}");
    }
    let twice = format!("fake: record {abs}\nfake: record {abs}");
    let (code, err) = run_once(&[], &env, &twice);
    assert_eq!(code, Some(2), "{err}");
    assert!(err.contains("寫了兩次") && err.contains(abs), "{err}");
    // 指令列與題目都給：不默默挑一個；配「不理客氣結束」也一樣在換之前就擋。
    for extra in ["", "\nfake: ignore-term"] {
        let prompt = format!("fake: record {abs}{extra}");
        let (code, err) = run_once(&["--record", abs], &env, &prompt);
        assert_eq!(code, Some(2), "{prompt}：{err}");
        assert!(err.contains("只能給一個"), "{err}");
    }
    assert!(entries(&record).is_empty(), "寫錯時不該記任何一行");
}

#[test]
fn bad_arguments_or_missing_job_exit_2() {
    let run = |args: &[&str], env: &[(&str, &str)]| run_once(args, env, "fake: result passed");
    let record = record_file("bad");
    let record = record.to_str().unwrap();
    let (code, err) = run(&["--不認得"], &[]);
    assert_eq!(code, Some(2), "{err}");
    let (code, err) = run(&["--record"], &[]);
    assert_eq!(code, Some(2), "{err}");
    // 要記紀錄卻沒有工作編號：不默默照預設記。
    let (code, err) = run(&["--record", record], &[("FOREMAN_RUN", "1")]);
    assert_eq!(code, Some(2));
    assert!(err.contains("FOREMAN_JOB"), "{err}");
    let (code, err) = run(
        &["--record", record],
        &[("FOREMAN_JOB", "七"), ("FOREMAN_RUN", "1")],
    );
    assert_eq!(code, Some(2));
    assert!(err.contains("FOREMAN_JOB"), "{err}");
    // 不帶 --record 照舊能跑（工人那幾支測試就是這樣用的）。
    assert_eq!(run(&[], &[]).0, Some(0));
    // 紀錄的檔讀不懂的行：寫明第幾行。
    let broken = Path::new(record).with_file_name("壞的.txt");
    std::fs::write(&broken, "1\tstart\t7\t2\t9\n壞掉的一行\n").unwrap();
    let why = read_record(&broken).unwrap_err();
    assert!(why.contains("第 2 行"), "{why}");
}
