//! 統籌工作用指令走一遍：開 `lead`、用 `job new --under` 在底下加、印的字與結束碼、誰能下、控制程式開著時一樣。
//!
//! 邊界：真的起編好的執行檔，步驟表用 repo 裡正式的 `tables/lead.toml`，底下的用自己寫的小表，資料檔在暫存資料夾。
//! 什麼時候不收、互相等怎麼查、兩邊一起寫在 `engine_lead.rs`，這裡只看一種不收的怎麼印。
//! 保護不到：從真的 AI 裡下（用開發版的「當成誰」開關代替，認人那段見 `who_asks.rs`）。
#![allow(clippy::unwrap_used, clippy::expect_used)]

mod store_common;

use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};
use store_common::{dump, temp_dir};

const LEAD: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../../tables/lead.toml");

const LOOK: &str = r#"title = "看一眼"
name = "look"
format = 1

[[step]]
id = "look"
kind = "gate"
title = "先看一下"
"#;

struct Site {
    dir: PathBuf,
    db: PathBuf,
}

/// 開好一件統籌工作（工作 1）的場地。名字取短：通道的路徑有上限。
fn site(name: &str) -> Site {
    let dir = temp_dir(&format!("cl-{name}"));
    std::fs::write(dir.join("look.toml"), LOOK).unwrap();
    let s = Site {
        db: dir.join("f.db"),
        dir,
    };
    s.ok(
        LEAD,
        "把基礎功能補齊",
        &["--now"],
        "開好了：工作 1「把基礎功能補齊」，在本週開始了，現在第 1 格 run 管著底下的工作（第 1 版）\n",
    );
    s
}

impl Site {
    fn command(&self, args: &[&str]) -> Command {
        let mut c = Command::new(env!("CARGO_BIN_EXE_foreman"));
        c.args(args)
            .arg("--db")
            .arg(&self.db)
            .env("HOME", &self.dir)
            .env("XDG_DATA_HOME", &self.dir)
            .env("FOREMAN_TEST_AS", "person");
        c
    }

    /// （結束碼, 標準輸出, 錯誤輸出）。
    fn run_as(&self, who: &str, args: &[&str]) -> (Option<i32>, String, String) {
        let o = (self.command(args).env("FOREMAN_TEST_AS", who))
            .output()
            .unwrap();
        let text = |b: Vec<u8>| String::from_utf8(b).unwrap();
        (o.status.code(), text(o.stdout), text(o.stderr))
    }

    fn new_as(
        &self,
        who: &str,
        table: &str,
        title: &str,
        more: &[&str],
    ) -> (Option<i32>, String, String) {
        let mut args = vec![
            "job",
            "new",
            table,
            "--project",
            "foreman",
            "--title",
            title,
        ];
        args.extend(more);
        self.run_as(who, &args)
    }

    fn look(&self) -> String {
        self.dir.join("look.toml").display().to_string()
    }

    fn ok(&self, table: &str, title: &str, more: &[&str], want: &str) {
        let got = self.new_as("person", table, title, more);
        assert_eq!(got, (Some(0), want.to_string(), String::new()));
    }

    /// 在工作 1 底下加三件：當場開始的、排在它後面的、還沒決定哪週做的。
    fn add_three(&self) {
        let look = self.look();
        self.ok(
            &look,
            "先做",
            &["--under", "1", "--now"],
            "開好了：工作 2「先做」，在工作 1 底下，在本週開始了，現在停在第 1 格 look「先看一下」等你：關卡（第 1 版）\n",
        );
        self.ok(
            &look,
            "後做",
            &["--under", "1", "--after", "2", "--now"],
            "開好了：工作 3「後做」，在工作 1 底下，移到本週、按過開始，要等的還沒好，好了會自己開始；開始前要等工作 2 做完（第 1 版）\n",
        );
        let db = self.db.display();
        self.ok(
            &look,
            "以後",
            &["--under", "1"],
            &format!("開好了：工作 4「以後」，在工作 1 底下，還沒決定哪週做、還沒開始（第 1 版）。要它動：foreman job start 4 --seen 1 --db {db}\n"),
        );
        let (code, out, _) = self.run_as("person", &["job", "show", "1"]);
        assert_eq!(code, Some(0));
        assert!(out.contains("（第 4 版）"), "加三件版本加三：{out}");
        for added in ["工作 2「先做」", "工作 3「後做」", "工作 4「以後」"] {
            assert!(out.contains(&format!("底下加了{added}")), "{out}");
        }
    }
}

struct Daemon(Child);

impl Drop for Daemon {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

#[test]
fn work_is_added_under_a_lead_from_the_command_line() {
    site("add").add_three();
}

/// 控制程式開著時交給它寫，印的一字不差。
#[test]
fn it_reads_the_same_while_the_daemon_runs() {
    let s = site("up");
    let out = s.dir.join("run.out");
    let mut cmd = s.command(&["run", "--web-port", "0", "--every", "100"]);
    cmd.arg("--ledger")
        .arg(s.dir.join("ledger"))
        .arg("--tables")
        .arg(&s.dir)
        .stdout(Stdio::from(std::fs::File::create(&out).unwrap()))
        .stderr(Stdio::null());
    let _daemon = Daemon(cmd.spawn().unwrap());
    let said = |what: &str| std::fs::read_to_string(&out).is_ok_and(|t| t.contains(what));
    let until = Instant::now() + Duration::from_secs(20);
    while !said("指令通道：") {
        assert!(Instant::now() < until, "控制程式沒開起來");
        std::thread::sleep(Duration::from_millis(50));
    }
    s.add_three();
    assert!(said("指令：開工作"), "沒有經過控制程式");
}

#[test]
fn what_cannot_be_added_says_why_and_writes_nothing() {
    let s = site("no");
    let look = s.look();
    let before = dump(&s.db);
    let new = |more: &[&str]| s.new_as("person", &look, "一", more);
    let (code, out, _) = new(&["--under", "9", "--now"]);
    assert_eq!(code, Some(1));
    assert_eq!(
        out,
        "沒有照做：不能加在工作 9 底下：沒有這件工作；這件沒有開\n"
    );
    let (code, out, _) = new(&["--under", "1", "--after", "1", "--now"]);
    assert_eq!(code, Some(1));
    assert!(out.contains("兩邊互相等、永遠不會開始"), "{out}");
    for (more, want) in [
        (&["--under", "1", "--under", "1"][..], "--under 給了兩次"),
        (
            &["--under", "0"],
            "--under 要接工作編號（正整數），收到「0」",
        ),
    ] {
        let (code, _, err) = new(more);
        assert_eq!(code, Some(2));
        assert!(err.contains(want), "{err}");
    }
    assert_eq!(dump(&s.db), before);
}

#[test]
fn an_ai_inside_a_job_cannot_add_but_the_one_in_the_editor_can() {
    let s = site("who");
    let look = s.look();
    let before = dump(&s.db);
    let add = |who: &str| s.new_as(who, &look, "一", &["--under", "1"]);
    let (code, out, err) = add("job");
    assert_eq!(code, Some(2), "{out}{err}");
    assert_eq!(dump(&s.db), before);
    let (code, out, err) = add("editor");
    assert_eq!(code, Some(0), "{out}{err}");
}

/// 正式的那份就是一格開著的子工作格。
#[test]
fn the_shipped_table_is_one_open_step() {
    let table = foreman_core::table::parse(&std::fs::read_to_string(Path::new(LEAD)).unwrap());
    let steps = table.unwrap().steps;
    assert_eq!(steps.len(), 1);
}
