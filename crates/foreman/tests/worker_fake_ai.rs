//! 假 AI 的起落紀錄與兩種新演法：同一件工作同時兩個在跑會記 `clash`、不同工作或前一個死了不會；
//! `ignore-term` 收到 SIGTERM 不死、強制砍才死；`background` 開的背景程式不會拖住讀它輸出的一方；
//! 紀錄檔位置寫在題目裡（`fake: record <檔>`）也記得到，寫錯（相對路徑、兩次、跟 `--record` 一起給）結束碼 2。
//! `--session-id`、`--resume` 讀完題目後先印「對話開了」；`fake: sh` 在目前資料夾跑完才交結果；`fake: result asking`
//! 交題目，題目帶回答案那段時改交過。`fake: turns` 每起一次拿下一段、用完停在最後一段、同時起的不拿到同一段。
//!
//! 邊界：直接起 `foreman fake-ai`（不經工人），自己設 `FOREMAN_JOB`、`FOREMAN_RUN`、送題目行；
//! 程序、檔、鎖、訊號、時間都是真的。
//! 保護不到：經工人與系統起的假 AI（tests/worker_systemd.rs）。
#![allow(clippy::unwrap_used, clippy::expect_used)]

mod worker_common;

use foreman::worker::fake_ai::{RecordEntry, RecordEvent, read_record};
use foreman::worker::line::{Line, classify, prompt_line};
use std::io::{BufRead, Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, Command, Stdio};
use std::time::{Duration, Instant};
use worker_common::{temp_dir, wait_until};

/// 題目那一行帶的 uuid（工人照 `message::prompt_uuid` 算，這裡寫死一個同長相的）。
const PROMPT_ID: &str = "00000000-0000-4001-8000-000000000002";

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
        writeln!(
            stdin,
            "{}",
            prompt_line(&format!("審查\n{prompt}"), PROMPT_ID)
        )
        .unwrap();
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
    // 固定等：證明「收到 SIGTERM 不會死」，等的是不該發生的事，沒有訊號可以等到。
    // 500 毫秒遠大於一般程式收到 SIGTERM 到結束的時間（幾毫秒）。機器慢時只會看得比較鬆，不會冤枉變紅。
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
    let _ = writeln!(stdin, "{}", prompt_line(prompt, PROMPT_ID));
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

/// 不帶紀錄跑一次假 AI：在 `cwd` 起、送題目、關輸入、讀到結尾。回（結束碼, 輸出的每一行, 錯誤輸出）。
fn play(cwd: &Path, args: &[&str], prompt: &str) -> (Option<i32>, Vec<String>, String) {
    let mut child = Command::new(env!("CARGO_BIN_EXE_foreman"))
        .arg("fake-ai")
        .args(args)
        .current_dir(cwd)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    let mut stdin = child.stdin.take().unwrap();
    let _ = writeln!(stdin, "{}", prompt_line(prompt, PROMPT_ID));
    drop(stdin);
    let out = child.wait_with_output().unwrap();
    (
        out.status.code(),
        String::from_utf8_lossy(&out.stdout)
            .lines()
            .map(str::to_string)
            .collect(),
        String::from_utf8_lossy(&out.stderr).into_owned(),
    )
}

#[test]
fn session_flags_print_conversation_opened_first() {
    let cwd = temp_dir("fake-ai-session");
    for flag in ["--session-id", "--resume"] {
        let (code, lines, err) = play(&cwd, &[flag, "X-1"], "fake: result passed");
        assert_eq!(code, Some(0), "{err}");
        assert_eq!(
            classify(&lines[0]),
            Line::Session("X-1".to_string()),
            "{flag}：{lines:?}"
        );
        assert!(matches!(classify(&lines[1]), Line::Result(..)), "{lines:?}");
    }
    // 都沒給：不印對話開了，第一行就是結果。
    let (_, lines, _) = play(&cwd, &[], "fake: result passed");
    assert_eq!(lines.len(), 1, "{lines:?}");
    assert!(matches!(classify(&lines[0]), Line::Result(..)), "{lines:?}");
    // 少值：結束碼 2。
    let (code, _, err) = play(&cwd, &["--session-id"], "fake: result passed");
    assert_eq!(code, Some(2), "{err}");
    // 換成不理客氣結束的那一份也只印一次。
    let (code, lines, err) = play(
        &cwd,
        &["--session-id", "X-2"],
        "fake: ignore-term\nfake: result passed",
    );
    assert_eq!(code, Some(0), "{err}");
    let sessions = lines
        .iter()
        .filter(|l| matches!(classify(l), Line::Session(_)))
        .count();
    assert_eq!(sessions, 1, "{lines:?}");
}

/// 一個不送題目就起的假 AI：輸出由另一條執行緒一行一行讀進通道，測試可以「等一下看有沒有新的一行」。
struct Live {
    child: Child,
    stdin: Option<ChildStdin>,
    lines: std::sync::mpsc::Receiver<String>,
}

impl Live {
    fn start(cwd: &Path, args: &[&str]) -> Live {
        let mut child = Command::new(env!("CARGO_BIN_EXE_foreman"))
            .arg("fake-ai")
            .args(args)
            .current_dir(cwd)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .unwrap();
        let stdin = child.stdin.take();
        let stdout = child.stdout.take().unwrap();
        let (tx, lines) = std::sync::mpsc::channel();
        std::thread::spawn(move || {
            for line in std::io::BufReader::new(stdout).lines() {
                let Ok(line) = line else { return };
                if tx.send(line).is_err() {
                    return;
                }
            }
        });
        Live {
            child,
            stdin,
            lines,
        }
    }

    fn send_prompt(&mut self, prompt: &str) {
        let stdin = self.stdin.as_mut().unwrap();
        writeln!(stdin, "{}", prompt_line(prompt, PROMPT_ID)).unwrap();
        stdin.flush().unwrap();
    }

    /// 等下一行，最多 `limit`；沒有回 `None`。
    fn next(&self, limit: Duration) -> Option<String> {
        self.lines.recv_timeout(limit).ok()
    }
}

impl Drop for Live {
    fn drop(&mut self) {
        drop(self.stdin.take());
        if let Ok(None) = self.child.try_wait() {
            let _ = self.child.kill();
        }
        let _ = self.child.wait();
    }
}

/// 學 Claude Code 收到第一句話才開對話：題目沒送進去之前不印「對話開了」。
/// 改成一起來就印（讀題目之前）這列會紅。
#[test]
fn conversation_opened_only_after_the_prompt_arrives() {
    let cwd = temp_dir("fake-ai-session-late");
    let mut live = Live::start(&cwd, &["--session-id", "X-3"]);
    // 固定等：證明題目送進去前不印，等的是不該發生的事，沒有訊號可以等到。
    // 300 毫秒夠假 AI 起來、寫錯時印出那一行。機器慢時只會看得比較鬆，不會冤枉變紅。
    assert_eq!(live.next(Duration::from_millis(300)), None);
    live.send_prompt("fake: result passed");
    let first = live.next(Duration::from_secs(5)).unwrap();
    assert_eq!(classify(&first), Line::Session("X-3".to_string()));
}

#[test]
fn sh_runs_in_the_current_folder_before_the_result() {
    let cwd = temp_dir("fake-ai-sh");
    // 第二行失敗了照樣往下。輸入不關、讀到結果行的那一刻兩個檔都已經在（假 AI 跑完指令才印結果）：
    // 把跑指令挪到印結果行之後這列會紅。
    let mut live = Live::start(&cwd, &[]);
    live.send_prompt(
        "fake: sh sleep 0.2; echo 一 > a.txt\nfake: sh false\nfake: sh echo 二 >> a.txt\nfake: result failed 照交",
    );
    let first = live.next(Duration::from_secs(5)).unwrap();
    assert!(
        matches!(classify(&first), Line::Result(..)),
        "指令的輸出不該進 AI 的輸出：{first}"
    );
    assert_eq!(
        std::fs::read_to_string(cwd.join("a.txt")).unwrap(),
        "一\n二\n"
    );
    drop(live.stdin.take());
    assert_eq!(live.child.wait().unwrap().code(), Some(0));
    // `sh` 後面沒有指令：讀不懂、結束碼 2。
    let (code, _, err) = play(&cwd, &[], "fake: sh");
    assert_eq!(code, Some(2), "{err}");
}

/// `fake: form`：內容照樣印進結果行（合不合格由讀的一方判，學得了 AI 交錯）；不是 JSON 就結束碼 2。
#[test]
fn form_is_printed_as_given() {
    let cwd = temp_dir("fake-ai-form");
    let good = r#"{"texts":[{"kind":"plan","body":"甲"}]}"#;
    let (code, lines, err) = play(&cwd, &[], &format!("fake: form {good}"));
    assert_eq!(code, Some(0), "{err}");
    let Line::Result(_, _, _, form) = classify(&lines[0]) else {
        panic!("{lines:?}");
    };
    assert_eq!(form.texts[0].body, "甲");
    let (code, lines, err) = play(
        &cwd,
        &[],
        r#"fake: form {"texts":[{"kind":"poem","body":"甲"}]}"#,
    );
    assert_eq!(code, Some(0), "{err}");
    assert!(
        matches!(classify(&lines[0]), Line::BadResult(_)),
        "{lines:?}"
    );
    let (code, _, err) = play(&cwd, &[], "fake: form 不是 JSON");
    assert_eq!(code, Some(2), "{err}");
}

/// `fake: result asking`：交「停下來問你」帶 `fake: form` 寫的題目；題目裡已經有「你問過的題，使用者的答案」那段時
/// 改交過（答完接回時不再問，不然問不完）。
#[test]
fn asking_until_the_answers_come_back() {
    use foreman::worker::message::Outcome;
    let cwd = temp_dir("fake-ai-asking");
    let form = r#"{"questions":[{"text":"匯出成哪一種？","options":[{"key":"csv","text":"表格檔","outcome":"Excel 打得開","recommended":true},{"key":"json","text":"程式讀的格式","outcome":"要寫程式才看得懂","recommended":false}],"default":"csv","due_hours":24,"undoable":true}]}"#;
    let ask = format!("fake: result asking\nfake: form {form}");
    let (code, lines, err) = play(&cwd, &[], &ask);
    assert_eq!(code, Some(0), "{err}");
    let Line::Result(outcome, _, _, said) = classify(&lines[0]) else {
        panic!("{lines:?}")
    };
    assert_eq!(outcome, Outcome::Asking);
    assert_eq!(said.questions.len(), 1);
    assert_eq!(said.questions[0].default, "csv");
    let answered = format!(
        "{ask}\n{}\n匯出成哪一種？ → 表格檔（使用者選的）",
        foreman::worker::parts::ANSWERS_TITLE
    );
    let (_, lines, err) = play(&cwd, &[], &answered);
    assert!(
        matches!(
            classify(&lines[0]),
            Line::Result(Outcome::Passed { .. }, ..)
        ),
        "{lines:?}{err}"
    );
}

/// `hear`：題目先回報讀到；做事期間讀到的一句回報讀到、接進 `did`；交了結果後再讀到一句，回報讀到並再交一筆。
#[test]
fn hear_reports_each_line_and_answers_late_ones_with_another_result() {
    let mut fake = Fake::spawn(
        &[],
        7,
        2,
        "fake: hear\nfake: work 800\nfake: say 先讀 export.py",
    );
    let mut stdin = fake.stdin.take().unwrap();
    let mut out = std::io::BufReader::new(fake.child.stdout.take().unwrap());
    let mut next = || {
        let mut line = String::new();
        out.read_line(&mut line).unwrap();
        classify(&line)
    };
    assert_eq!(next(), Line::Heard(PROMPT_ID.to_string()));
    assert_eq!(
        next(),
        Line::Said {
            text: "先讀 export.py".to_string(),
            doing: None,
            calls: Vec::new(),
        }
    );
    let a = "00000000-0000-4000-8000-000000000005";
    writeln!(stdin, "{}", prompt_line("欄位照畫面", a)).unwrap();
    assert_eq!(next(), Line::Heard(a.to_string()));
    let Line::Result(_, Some(said), ..) = next() else {
        panic!("沒交結果");
    };
    assert_eq!(said.did, "欄位照畫面");
    let b = "00000000-0000-4000-8000-000000000006";
    writeln!(stdin, "{}", prompt_line("再改一次", b)).unwrap();
    assert_eq!(next(), Line::Heard(b.to_string()));
    let Line::Result(_, Some(said), ..) = next() else {
        panic!("讀到交結果後的話沒再交一筆");
    };
    assert_eq!(said.did, "再改一次");
    drop(stdin);
    assert_eq!(fake.child.wait().unwrap().code(), Some(0));
}

/// `ignore-term` 要求送完題目就不再寫，跟 `hear` 不能一起用：算錯、結束碼 2。
#[test]
fn hear_with_ignore_term_is_refused() {
    let (code, err) = run_once(&[], &[], "fake: hear\nfake: ignore-term");
    assert_eq!(code, Some(2), "{err}");
    assert!(err.contains("ignore-term"), "{err}");
}

/// `fake: turns`：每起一次拿下一段，段裡的蓋過外面同名的、外面其他照演；用完一直演最後一段；
/// 同時起的幾個拿到的段各不相同（計數鎖住再加一）。相對路徑、段裡又寫 turns 是結束碼 2。
#[test]
fn turns_take_the_next_part_each_time_and_stay_on_the_last() {
    let cwd = temp_dir("fake-ai-turns");
    let turns = cwd.join("plan.turns");
    std::fs::write(
        &turns,
        "fake: result failed 第一段\n---\nfake: say 第二段\n---\nfake: say 第三段\n",
    )
    .unwrap();
    let prompt = format!("寫計畫。\nfake: say 外面\nfake: turns {}", turns.display());
    let said = |lines: &[String]| -> Vec<String> {
        lines
            .iter()
            .filter_map(|l| match classify(l) {
                Line::Said { text, .. } => Some(text),
                _ => None,
            })
            .collect()
    };
    let (code, lines, err) = play(&cwd, &[], &prompt);
    assert_eq!(code, Some(0), "{err}");
    assert_eq!(
        said(&lines),
        vec!["外面".to_string()],
        "第一段沒寫 say，外面那句照說"
    );
    assert!(lines.iter().any(|l| l.contains("第一段")), "{lines:?}");
    for want in ["第二段", "第三段", "第三段"] {
        let (code, lines, err) = play(&cwd, &[], &prompt);
        assert_eq!(code, Some(0), "{err}");
        assert_eq!(
            said(&lines),
            vec![want.to_string()],
            "段裡的 say 蓋過外面的"
        );
    }
    // 同時起八個：拿到的段號各不相同（計數從 4 走到 12）。
    std::fs::write(
        cwd.join("many.turns"),
        (0..12)
            .map(|i| format!("fake: say {i}"))
            .collect::<Vec<_>>()
            .join("\n---\n"),
    )
    .unwrap();
    let many = format!("fake: turns {}", cwd.join("many.turns").display());
    std::fs::write(cwd.join("many.turns.n"), "4\n").unwrap();
    let got: Vec<String> = std::thread::scope(|s| {
        #[expect(
            clippy::needless_collect,
            reason = "先全部開起來再一起等；拿掉 collect 會變成一條做完才開下一條"
        )]
        let hands: Vec<_> = (0..8)
            .map(|_| s.spawn(|| said(&play(&cwd, &[], &many).1)))
            .collect();
        hands.into_iter().flat_map(|h| h.join().unwrap()).collect()
    });
    let mut sorted = got.clone();
    sorted.sort_by_key(|t| t.parse::<u32>().unwrap());
    assert_eq!(
        sorted,
        (4..12).map(|i| i.to_string()).collect::<Vec<_>>(),
        "{got:?}"
    );
    let (code, _, err) = play(&cwd, &[], "fake: turns plan.turns");
    assert_eq!(code, Some(2), "相對路徑：{err}");
    std::fs::write(cwd.join("nested.turns"), "fake: turns /x\n").unwrap();
    let nested = format!("fake: turns {}", cwd.join("nested.turns").display());
    let (code, _, err) = play(&cwd, &[], &nested);
    assert_eq!(code, Some(2), "段裡又寫 turns：{err}");
}

/// 題目請它交代談定的事、劇本沒寫 `settled`：還沒交代的、這次分成定了的全部交代成一行只管這件「假 AI 代填」，
/// 這次改成不是定了的不交代；寫 `"settled":null` 演沒交；題目沒請它交代就不填。
#[test]
fn settle_at_end_the_fake_fills_what_is_asked_unless_told_not_to() {
    use foreman::worker::parts::{SETTLE_LEFT, SETTLE_TITLE};
    let cwd = temp_dir("fake-ai-settle");
    let sorted = r#""said_sorted":[{"words":[1],"kind":"settled","gist":"甲"},{"words":[2],"kind":"casual"},{"words":[3],"kind":"talking","gist":"乙","change":5}]"#;
    let asked = format!(
        "{SETTLE_TITLE}：放進 settled。\n  {SETTLE_LEFT}\n    - S4：丙（12/20 說的：「丙」）\n    - S5：丁（12/20 說的：「丁」）\n  兩種寫法：\n"
    );
    let form_of = |prompt: &str| {
        let (code, lines, err) = play(&cwd, &[], prompt);
        assert_eq!(code, Some(0), "{err}");
        let Line::Result(_, _, _, form) = classify(&lines[0]) else {
            panic!("{lines:?}");
        };
        form
    };
    let form = form_of(&format!("fake: form {{{sorted}}}\n{asked}"));
    let settled = form.settled.expect("沒代填");
    assert_eq!(settled.len(), 1);
    assert_eq!(
        (settled[0].said.as_slice(), settled[0].rows.as_slice()),
        (&[4][..], &[1][..])
    );
    assert_eq!(settled[0].only_here.as_deref(), Some("假 AI 代填"));
    let form = form_of(&format!(
        "fake: form {{{sorted},\"settled\":null}}\n{asked}"
    ));
    assert_eq!(form.settled, None, "寫了 null 要演沒交");
    let form = form_of(&format!("fake: form {{{sorted}}}"));
    assert_eq!(form.settled, None, "題目沒請它交代");
}

/// `fake: did`：一行一次，照順序印一行工具呼叫、一行它的結果，編號配得起來；不是 JSON 物件就結束碼 2。
#[test]
fn did_prints_a_call_and_its_result() {
    use foreman::worker::helpers::ToolBack;
    use foreman::worker::line::Call;
    let cwd = temp_dir("fake-ai-did");
    let prompt = "fake: say 先看紀錄\n\
                  fake: did {\"tool\":\"Bash\",\"input\":{\"command\":\"cat a.log\"},\"result\":\"還在跑\"}\n\
                  fake: did {\"tool\":\"Read\",\"input\":{\"file_path\":\"b\"},\"result\":[{\"type\":\"text\",\"text\":\"b 的內容\"}]}";
    let (code, lines, err) = play(&cwd, &[], prompt);
    assert_eq!(code, Some(0), "{err}");
    let got: Vec<Line> = lines.iter().map(|l| classify(l)).collect();
    let call = |id: &str, tool: &str, input: serde_json::Value| Line::Said {
        text: String::new(),
        doing: None,
        calls: vec![Call {
            id: id.to_string(),
            tool: tool.to_string(),
            input,
        }],
    };
    let back = |id: &str, content: serde_json::Value| {
        Line::ToolDone(vec![ToolBack {
            id: id.to_string(),
            is_error: false,
            status: None,
            content,
        }])
    };
    // 說的話在前，兩次呼叫照順序、各接著自己的結果，最後是結果行。
    assert_eq!(
        got[0],
        Line::Said {
            text: "先看紀錄".to_string(),
            doing: None,
            calls: Vec::new()
        }
    );
    assert_eq!(
        got[1],
        call(
            "did-0",
            "Bash",
            serde_json::json!({ "command": "cat a.log" })
        )
    );
    assert_eq!(got[2], back("did-0", serde_json::json!("還在跑")));
    assert_eq!(
        got[3],
        call("did-1", "Read", serde_json::json!({ "file_path": "b" }))
    );
    assert_eq!(
        got[4],
        back(
            "did-1",
            serde_json::json!([{ "type": "text", "text": "b 的內容" }])
        )
    );
    assert!(matches!(got[5], Line::Result(..)), "{got:?}");
    for bad in ["fake: did", "fake: did [1]", "fake: did {不是"] {
        let (code, _, err) = play(&cwd, &[], bad);
        assert_eq!(code, Some(2), "{bad}：{err}");
    }
}
