//! 控制程式那頭認得出是誰連進指令通道（`inbox::serve`、`inbox::peer`）：用真的 systemd 起一個系統單位，
//! 學工作裡的 AI 在裡面下指令或自己連通道，看控制程式回不收、系統紀錄有那一行、工作沒動。
//!
//! 邊界：單位用 `systemd-run --user` 起，環境是使用者層 systemd 那份，本來就沒有測試用的「當成誰」開關，
//! 照真的認法：它在 `user@` 底下、不在你登入那一組，所以是工作裡的 AI。測試自己（開關是 person）下的照收，
//! 證明擋的是「誰連進來」，不是通道壞了。GitHub 上已經打開使用者層 systemd（ci.yml）。
#![allow(clippy::unwrap_used, clippy::expect_used)]

mod store_common;

use foreman::inbox::serve::sock_path;
use foreman::inbox::wire::{self, Ask, Request};
use foreman::store::read::Reader;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};
use store_common::{readable, temp_dir};

const BIN: &str = env!("CARGO_BIN_EXE_foreman");

/// 跑著的控制程式；測試中途紅了也一定收掉。
struct Daemon(Child);

impl Drop for Daemon {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

struct Site {
    dir: PathBuf,
    db: PathBuf,
    log: PathBuf,
}

impl Site {
    fn new(name: &str) -> Site {
        let dir = temp_dir(name);
        let db = dir.join("foreman.db");
        let log = dir.join("run.out");
        Site { dir, db, log }
    }

    /// 測試自己下的指令（「當成誰」開關照 cargo 預設，是你本人）。
    fn run(&self, args: &[&str]) -> (i32, String) {
        let o = Command::new(BIN)
            .args(args)
            .arg("--db")
            .arg(&self.db)
            .env("HOME", &self.dir)
            .env("XDG_DATA_HOME", &self.dir)
            .output()
            .unwrap();
        let both = [o.stdout, o.stderr].concat();
        (o.status.code().unwrap(), String::from_utf8(both).unwrap())
    }

    fn version(&self) -> i64 {
        readable(Reader::open(&self.db).unwrap().job(1).unwrap().unwrap())
            .row
            .version
    }

    fn daemon(&self) -> Daemon {
        std::fs::create_dir_all(self.dir.join("t")).unwrap();
        let child = Command::new(BIN)
            .args(["run", "--web-port", "0", "--every", "100", "--ledger"])
            .arg(self.dir.join("ledger"))
            .arg("--tables")
            .arg(self.dir.join("t"))
            .arg("--db")
            .arg(&self.db)
            .env("HOME", &self.dir)
            .env_remove("CLAUDE_CONFIG_DIR")
            .stdout(std::fs::File::create(&self.log).unwrap())
            .stderr(Stdio::null())
            .stdin(Stdio::null())
            .spawn()
            .unwrap();
        let d = Daemon(child);
        let start = Instant::now();
        while !self.said().contains("指令通道：") {
            assert!(
                start.elapsed() < Duration::from_secs(10),
                "控制程式 10 秒還沒開好通道"
            );
            std::thread::sleep(Duration::from_millis(50));
        }
        d
    }

    fn said(&self) -> String {
        std::fs::read_to_string(&self.log).unwrap_or_default()
    }

    /// 等系統紀錄出現含 `want` 的一行（控制程式先印、後回，指令那頭收到回覆時通常已經印好，保險再等一下）。
    fn wait_said(&self, want: &str) -> String {
        let start = Instant::now();
        loop {
            let said = self.said();
            if let Some(line) = said.lines().find(|l| l.contains(want)) {
                return line.to_string();
            }
            assert!(
                start.elapsed() < Duration::from_secs(10),
                "紀錄沒有「{want}」：\n{said}"
            );
            std::thread::sleep(Duration::from_millis(20));
        }
    }
}

/// 在一個新起的系統單位裡跑 `argv`（等它結束、接回輸出）；回（結束碼, 輸出）。
fn in_unit(argv: &[&str]) -> (i32, String) {
    let o = Command::new("systemd-run")
        .args(["--user", "--quiet", "--collect", "--wait", "--pipe"])
        .args(argv)
        .stdin(Stdio::null())
        .output()
        .unwrap();
    let both = [o.stdout, o.stderr].concat();
    (o.status.code().unwrap(), String::from_utf8(both).unwrap())
}

fn line_of(ask: Ask) -> String {
    let mut bytes = wire::line(&Request::new(ask)).unwrap();
    bytes.pop();
    String::from_utf8(bytes).unwrap()
}

fn demo() -> String {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../examples/tables/demo-gates.toml")
        .to_str()
        .unwrap()
        .to_string()
}

/// 開一件、按開始，停在第一個關卡（第 3 版）。
fn at_gate(s: &Site) {
    let table = demo();
    let new = [
        "job",
        "new",
        &table,
        "--project",
        "foreman",
        "--title",
        "t",
        "--given",
        "extra=false",
    ];
    let (code, said) = s.run(&new);
    assert_eq!(code, 0, "{said}");
    let (code, said) = s.run(&["job", "start", "1", "--seen", "1"]);
    assert_eq!(code, 0, "{said}");
    assert_eq!(s.version(), 3);
}

/// 工作裡的 AI 不經指令、自己連通道送核准與取配對碼：控制程式回不收、紀錄有那一行、工作沒動。
/// 拿掉 `serve_one` 裡認是誰那段這支紅。
#[test]
fn a_job_ai_connecting_to_the_channel_itself_is_refused() {
    let s = Site::new("inbox-who-raw");
    at_gate(&s);
    let _d = s.daemon();
    let sock = sock_path(&s.db);
    let sock = sock.to_str().unwrap();

    let approve = line_of(Ask::Approve {
        job: 1,
        run: 1,
        seen: 3,
    });
    let (code, said) = in_unit(&[BIN, "fake-ai", "raw-ask", sock, &approve]);
    assert_eq!(code, 0, "{said}");
    assert!(
        said.starts_with(
            r#"{"refused":"不收：這是工作裡的 AI 下的指令（它不在你登入那一組程式裡）。工作裡的 AI 下的寫入一律不收；核准、退回"#
        ),
        "{said}"
    );
    let line = s.wait_said("指令：核准 工作 1 → 不收：");
    assert!(
        line.starts_with("指令：核准 工作 1 → 不收：連進來的是工作裡的 AI（程式 "),
        "{line}"
    );
    assert!(line.ends_with("，它不在你登入那一組程式裡）"), "{line}");
    assert_eq!(s.version(), 3, "工作裡的 AI 自己連通道核准，工作卻動了");

    let (code, said) = in_unit(&[BIN, "fake-ai", "raw-ask", sock, &line_of(Ask::WebPair)]);
    assert_eq!(code, 0, "{said}");
    assert!(
        said.starts_with(r#"{"refused":"不收：這是工作裡的 AI"#),
        "{said}"
    );
    s.wait_said("指令：取配對碼 → 不收：連進來的是工作裡的 AI");
    assert!(
        !s.said().contains("指令：取配對碼 → 照做了"),
        "{}",
        s.said()
    );

    // 記「結論給你看過了」：記得下的話，等於自己把關卡打開。
    let seen = line_of(Ask::ConclusionSeen {
        job: 1,
        n: 1,
        said: "可以".to_string(),
    });
    let (code, said) = in_unit(&[BIN, "fake-ai", "raw-ask", sock, &seen]);
    assert_eq!(code, 0, "{said}");
    assert!(
        said.starts_with(r#"{"refused":"不收：這是工作裡的 AI"#),
        "{said}"
    );

    // 試跑結果（另一種要求，不經 `Ask`）：一樣不收、頁頂提醒沒開。拿掉 `serve_note` 開頭那道這段紅。
    let note = r#"{"upgrade_note":"換新版沒換成"}"#;
    let (code, said) = in_unit(&[BIN, "fake-ai", "raw-ask", sock, note]);
    assert_eq!(code, 0, "{said}");
    assert!(
        said.starts_with(r#"{"refused":"不收：這是工作裡的 AI"#),
        "{said}"
    );
    s.wait_said("指令：試跑結果 → 不收：連進來的是工作裡的 AI");
    assert!(
        !s.said().contains("換新版沒換成」提醒） → 照做了"),
        "{}",
        s.said()
    );

    // 你本人照收：擋的是「誰連進來」，不是通道壞了。
    let (code, said) = s.run(&["job", "approve", "1", "--seen", "3"]);
    assert_eq!(code, 0, "{said}");
    assert_eq!(s.version(), 4);
}

/// 系統單位裡下指令：先 `env -i` 清掉環境、再分叉兩次也一樣不收（管理組跟著程式走，拿不掉）；開工作也不收。
#[test]
fn a_job_ai_running_commands_in_a_unit_is_refused_even_after_clearing_its_env() {
    let s = Site::new("inbox-who-cli");
    at_gate(&s);
    let _d = s.daemon();
    let db = s.db.to_str().unwrap();
    // 子殼層加背景：兩次分叉；env -i：環境全清，連 HOME、PATH 都沒有。
    let script = r#"(env -i "$0" job approve 1 --seen 3 --db "$1"; echo "結束碼 $?") & wait"#;
    let (code, said) = in_unit(&["/bin/sh", "-c", script, BIN, db]);
    assert_eq!(code, 0, "{said}");
    assert!(said.contains("結束碼 2"), "{said}");
    assert!(
        said.contains("不收：這是工作裡的 AI 下的指令（它不在你登入那一組程式裡）。工作裡的 AI 下的寫入一律不收；核准、退回"),
        "{said}"
    );
    assert_eq!(s.version(), 3, "工作裡的 AI 下指令核准，工作卻動了");

    let table = demo();
    let (code, said) = in_unit(&[
        BIN,
        "job",
        "new",
        &table,
        "--project",
        "foreman",
        "--title",
        "u",
        "--given",
        "extra=false",
        "--db",
        db,
    ]);
    assert_eq!(code, 2, "{said}");
    assert!(said.contains("不收：這是工作裡的 AI 下的指令"), "{said}");
    assert!(
        Reader::open(&s.db).unwrap().job(2).unwrap().is_none(),
        "工作裡的 AI 開出了工作"
    );

    // 改版選做法：同一欄（核准那欄），指令那頭就擋下、沒送到控制程式。
    let (code, said) = in_unit(&[
        BIN, "upgrade", "pick", "1", "2", "a", "--seen", "1", "--db", db,
    ]);
    assert_eq!(code, 2, "{said}");
    assert!(said.contains("不收：這是工作裡的 AI 下的指令"), "{said}");
}

/// 控制程式開著時，編輯器裡的 AI 送來的登記一樣只能加、不能減「改到就等本人按合併」的檔；本人都可以。
/// 拿掉 `serve::to_store` 帶「是不是本人」那段這支紅（沒開的那條路見 `cli_project.rs`）。
#[test]
fn an_editor_ai_cannot_shorten_the_files_that_wait_for_you_through_the_channel() {
    let s = Site::new("inbox-who-only-you");
    let repo = s.dir.join("repo");
    std::fs::create_dir_all(&repo).unwrap();
    std::fs::write(repo.join("a.txt"), "a\n").unwrap();
    std::fs::write(repo.join("b.txt"), "b\n").unwrap();
    for args in [
        &["init", "-q", "-b", "main"][..],
        &["add", "-A"],
        &[
            "-c",
            "user.name=t",
            "-c",
            "user.email=t@t",
            "commit",
            "-q",
            "-m",
            "一",
        ],
    ] {
        let o = Command::new("git")
            .args(args)
            .current_dir(&repo)
            .output()
            .unwrap();
        assert!(o.status.success(), "{args:?}");
    }
    let set = |who: &str, more: &[&str]| {
        let o = Command::new(BIN)
            .args([
                "project", "set", "demo", "--local", "--branch", "main", "--path",
            ])
            .arg(&repo)
            .args(more)
            .arg("--db")
            .arg(&s.db)
            .env("HOME", &s.dir)
            .env("XDG_DATA_HOME", &s.dir)
            .env("FOREMAN_TEST_AS", who)
            .output()
            .unwrap();
        let both = [o.stdout, o.stderr].concat();
        (o.status.code().unwrap(), String::from_utf8(both).unwrap())
    };
    let now = || {
        let p = Reader::open(&s.db).unwrap().project("demo").unwrap();
        p.unwrap().only_you.map(|v| v.join(" "))
    };
    let (code, said) = set("person", &["--only-you", "a.txt"]);
    assert_eq!(code, 0, "{said}");
    let _d = s.daemon();
    let (code, said) = set("editor", &["--only-you", "a.txt,b.txt"]);
    assert_eq!((code, now().as_deref()), (0, Some("a.txt b.txt")), "{said}");
    for (more, gone) in [
        (&["--only-you", "b.txt"][..], "a.txt"),
        (&["--no-only-you"][..], "a.txt、b.txt"),
    ] {
        let (code, said) = set("editor", more);
        assert_eq!(code, 2, "{said}");
        let want = format!("不收：這樣登記之後，改到 {gone} 就不會等使用者按〔合併〕了。");
        assert!(said.contains(&want), "{said}");
        assert_eq!(now().as_deref(), Some("a.txt b.txt"), "不收卻寫了");
    }
    let (code, said) = set("person", &["--no-only-you"]);
    assert_eq!((code, now()), (0, None), "{said}");
}

/// 控制程式從連進來那支程式的環境認出它在哪段對話，只對那一段裡他打的：引別段對話的話不收，沒有對話編號的也不收。
/// 拿掉 `Peer` 帶對話編號那段這支紅。
#[test]
fn the_channel_knows_which_editor_talk_is_asking() {
    const HERE: &str = "11112222-aaaa-4444-5555-666677778888";
    const THERE: &str = "11112222-bbbb-4444-5555-666677778888";
    let s = Site::new("inbox-who-talk");
    at_gate(&s);
    let logs = s.dir.join(".claude/projects/-work-demo");
    std::fs::create_dir_all(&logs).unwrap();
    for (talk, text) in [
        (HERE, "庫存只要顯示有或沒有就好"),
        (THERE, "沒貨的要不要排後面我再想想"),
    ] {
        let line = serde_json::json!({
            "type": "user", "uuid": "u1", "origin": {"kind": "human"},
            "timestamp": "2026-12-29T13:00:00.000Z",
            "message": {"role": "user", "content": text},
        });
        std::fs::write(logs.join(format!("{talk}.jsonl")), format!("{line}\n")).unwrap();
    }
    let _d = s.daemon();
    let sort = |talk: Option<&str>, text: &str| {
        let file = s.dir.join("sorted.md");
        std::fs::write(&file, text).unwrap();
        let mut c = Command::new(BIN);
        c.args(["job", "said", "1", "--file"])
            .arg(&file)
            .arg("--db")
            .arg(&s.db)
            .env("HOME", &s.dir)
            .env("XDG_DATA_HOME", &s.dir)
            .env("FOREMAN_TEST_AS", "editor")
            .env_remove("CLAUDE_CODE_SESSION_ID");
        if let Some(talk) = talk {
            c.env("CLAUDE_CODE_SESSION_ID", talk);
        }
        let o = c.output().unwrap();
        let both = [o.stdout, o.stderr].concat();
        (o.status.code(), String::from_utf8(both).unwrap())
    };
    let theirs = "- 「沒貨的要不要排後面我再想想」→ 還在談：沒貨的要不要排後面\n";
    let (code, said) = sort(Some(HERE), theirs);
    assert_eq!(code, Some(1), "{said}");
    assert!(said.contains("不是使用者說過的話"), "{said}");
    let (code, said) = sort(None, theirs);
    assert_eq!(code, Some(1), "{said}");
    assert!(said.contains("不是在編輯器的對話裡下的"), "{said}");
    let (code, said) = sort(Some(THERE), theirs);
    assert_eq!(code, Some(0), "{said}");
}

/// 走通道代按時，設定資料夾照連進來那支程式的環境認（`peer::config_of`），不照控制程式自己的：
/// 有設 `CLAUDE_CONFIG_DIR` 照它；設成空字串或沒設，用那邊的 `HOME` 底下的 `.claude`；兩個都沒有回空的。
#[test]
fn the_config_folder_comes_from_the_caller() {
    use foreman::inbox::peer::config_of;
    use std::collections::HashMap;
    use std::ffi::OsString;
    let env = |pairs: &[(&str, &str)]| -> HashMap<String, OsString> {
        pairs
            .iter()
            .map(|(k, v)| (k.to_string(), OsString::from(v)))
            .collect()
    };
    type Env<'a> = &'a [(&'a str, &'a str)];
    let cases: [(Env, Option<&str>); 4] = [
        (
            &[("CLAUDE_CONFIG_DIR", "/his/claude"), ("HOME", "/home/his")],
            Some("/his/claude"),
        ),
        (
            &[("CLAUDE_CONFIG_DIR", ""), ("HOME", "/home/his")],
            Some("/home/his/.claude"),
        ),
        (&[("HOME", "/home/his")], Some("/home/his/.claude")),
        (&[], None),
    ];
    for (pairs, want) in cases {
        assert_eq!(config_of(&env(pairs)), want.map(PathBuf::from), "{pairs:?}");
    }
}
