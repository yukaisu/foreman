//! 控制程式（`foreman run`）開著時，`job` 的寫入指令從資料檔旁邊的通道交給它寫：印的字、結束碼、歷史「誰做的」
//! 跟控制程式沒開時一樣；各種出錯的情況回對的結束碼。只讀的 `job list`、`job show` 也從通道問哪件在等什麼：
//! 一支由測試行程扮控制程式（真的通道、自己交清單）、一支起真的控制程式、一支比標籤字跟網頁一不一樣。
//!
//! 邊界：真的起編好的執行檔（`foreman run --every 100` 與 `foreman job …`），表寫在這支測試自己的暫存資料夾，
//! `HOME`、`XDG_DATA_HOME` 指到那裡。要假的對方時，測試自己拿寫入權、自己在通道位置開連接口（假通道），
//! 或直接對真的控制程式的通道送一行。
//! 有 AI 格子的劇本（比對、邊跑邊放棄）會真的經過使用者層 systemd 起工人與假 AI，結束時（失敗也一樣）
//! 把自己開頭底下的單位全部強制砍掉。要能用 `systemctl --user`（GitHub 上由 CI 那步打開）。
//! 把控制程式填「指令」那一步（`serve::to_store`）換成「程式」，比對那一條要紅（歷史「誰做的」對不上）。
//!
//! 保護不到：送出後真的等滿 10 秒沒回（測試用「收了就斷」走同一條路，不等 10 秒）；控制程式在寫入當下被砍
//! （結束碼 4 的句子由假通道驗）；控制程式收了問等什麼卻不回時，指令 2 秒就放手、照原本印。
#![allow(clippy::unwrap_used, clippy::expect_used)]

mod job_code;
mod store_common;

use foreman::cmd_run::runs_dir;
use foreman::inbox::serve::{Inbox, sock_path};
use foreman::inbox::wire::{self, Ask, RESTART, Reply, Request};
use foreman::store::read::Reader;
use foreman::store::schema::{MIGRATIONS, migrate};
use foreman::store::writer::{Handle, Writer, lock_path};
use foreman::store::{
    AccountWrite, Actor, Applied, Edit, HistoryRow, JobId, Ledger, LedgerAct, Move, Readable,
    Shelf, StopAccount, Words,
};
use foreman::web::pair::Pairing;
use foreman::worker::gate::{Blocked, Gate, Why};
use foreman::worker::name::Names;
use foreman::worker::service::{Services, Systemd};
use foreman_core::decide::{Event, Note, Status};
use std::collections::{BTreeMap, BTreeSet};
use std::io::{BufRead, BufReader, Read as _, Write as _};
use std::os::unix::fs::PermissionsExt;
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::Arc;
use std::time::{Duration, Instant};
use store_common::{clock, readable, send, temp_dir, wait_lock_released};

#[derive(Debug, PartialEq, Eq)]
struct Out {
    code: Option<i32>,
    out: String,
    err: String,
}

fn spawn(mut cmd: Command) -> Child {
    cmd.spawn().unwrap()
}

/// 放掉寫入權。
fn release(w: Writer) {
    drop(w);
}

const GATES: &str = r#"title = "三個關卡"
name = "gates"
format = 1

[facts.extra]
type = "bool"
given = true

[[step]]
id = "look"
kind = "gate"
title = "先看一下"

[[step]]
id = "extra-check"
kind = "gate"
title = "多看一次"
when = [{ fact = "extra", op = "eq", value = true }]

[[step]]
id = "final"
kind = "gate"
title = "最後確認"
reject_to = "look"
"#;

const ONE_AI: &str = r#"title = "一格 AI"
name = "one-ai"
format = 1

[[step]]
id = "write"
kind = "ai"
prompt = "p/a.md"
"#;

/// AI 做很久：邊跑邊放棄用。
const SLOW_AI: &str = r#"title = "做很久的 AI"
name = "slow-ai"
format = 1

[[step]]
id = "write"
kind = "ai"
prompt = "p/slow.md"
"#;

/// 缺資料：`flag = false` 時算 size 的程式格子被跳過，下一格要看 size → 停下等你補。
const NEEDS: &str = r#"title = "缺資料"
name = "needs"
format = 1

[facts.flag]
type = "bool"
given = true

[facts.size]
type = "int"
set_by = "calc"

[[step]]
id = "calc"
kind = "program"
action = "fake-facts"
sets = ["size"]
when = [{ fact = "flag", op = "eq", value = true }]

[[step]]
id = "write"
kind = "ai"
prompt = "p/a.md"
when = [{ fact = "size", op = "gt", value = 0 }]
"#;

/// 三格程式：巡查自己做完，不經過 systemd。
const PROG: &str = r#"title = "三格程式"
name = "prog"
format = 1

[[step]]
id = "a"
kind = "program"
action = "fake-external"

[[step]]
id = "b"
kind = "program"
action = "fake-external"
"#;

/// 一支測試的場地：暫存資料夾當 HOME，表在 `t/`，資料檔一律用 `--db` 指到 `db`。
/// 結束時把這個資料檔的工人（名字從它的執行資料夾算）全部強制砍掉。
struct Site {
    dir: PathBuf,
    db: PathBuf,
}

/// 名字取短：連接口的路徑有上限（107 個位元組）。
fn site(name: &str) -> Site {
    let dir = temp_dir(&format!("ci-{name}"));
    std::fs::create_dir_all(dir.join("t/p")).unwrap();
    std::fs::write(dir.join("t/p/a.md"), "做一件事\n").unwrap();
    std::fs::write(dir.join("t/p/slow.md"), "fake: work 60000\n").unwrap();
    for (name, text) in [
        ("gates", GATES),
        ("one-ai", ONE_AI),
        ("slow-ai", SLOW_AI),
        ("needs", NEEDS),
        ("prog", PROG),
    ] {
        std::fs::write(dir.join(format!("t/{name}.toml")), text).unwrap();
    }
    let db = dir.join("f.db");
    Site { dir, db }
}

impl Site {
    fn command(&self, args: &[&str]) -> Command {
        let mut cmd = Command::new(env!("CARGO_BIN_EXE_foreman"));
        cmd.args(args)
            .arg("--db")
            .arg(&self.db)
            .env("HOME", &self.dir)
            .env("XDG_DATA_HOME", &self.dir)
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        cmd
    }

    fn run(&self, args: &[&str]) -> Out {
        let o = spawn(self.command(args)).wait_with_output().unwrap();
        Out {
            code: o.status.code(),
            out: String::from_utf8(o.stdout).unwrap(),
            err: String::from_utf8(o.stderr).unwrap(),
        }
    }

    /// 印出來的字裡，這個場地的資料夾換成 `<場地>`：兩個場地才比得起來。
    fn run_plain(&self, args: &[&str]) -> Out {
        let o = self.run(args);
        let here = self.dir.to_str().unwrap();
        // 開著的控制程式會編 `C1`，沒開的印數字：編號以外要一樣，所以先換回數字再比。
        let plain = |text: &str| match self.db.exists() {
            true => job_code::with_ids(&text.replace(here, "<場地>"), &self.db),
            false => text.replace(here, "<場地>"),
        };
        Out {
            code: o.code,
            out: plain(&o.out),
            err: plain(&o.err),
        }
    }

    fn table(&self, name: &str) -> String {
        self.dir
            .join(format!("t/{name}.toml"))
            .to_str()
            .unwrap()
            .to_string()
    }

    /// 用指令開一件工作，要結束碼 0。
    fn new_job(&self, table: &str, extra: &[&str]) -> Out {
        let t = self.table(table);
        let mut args = vec!["job", "new", &t, "--project", "foreman", "--title", "試"];
        args.extend(extra);
        let o = self.run(&args);
        assert_eq!(o.code, Some(0), "{o:?}");
        o
    }

    fn read(&self, job: JobId) -> Readable {
        readable(Reader::open(&self.db).unwrap().job(job).unwrap().unwrap())
    }

    fn history(&self, job: JobId) -> Vec<HistoryRow> {
        Reader::open(&self.db).unwrap().history(job).unwrap()
    }

    fn with_writer<T>(&self, f: impl FnOnce(&Handle) -> T) -> T {
        let w = Writer::open(&self.db, clock()).unwrap();
        let got = f(&w.handle());
        release(w);
        got
    }

    /// 起控制程式，等到它印出通道那一行。
    fn daemon(&self) -> Daemon {
        let out = self.dir.join("run.out");
        let mut cmd = Command::new(env!("CARGO_BIN_EXE_foreman"));
        cmd.args(["run", "--web-port", "0", "--every", "100", "--ledger"])
            .arg(self.dir.join("ledger"))
            .arg("--tables")
            .arg(self.dir.join("t"))
            .arg("--db")
            .arg(&self.db)
            .env("HOME", &self.dir)
            .env("XDG_DATA_HOME", &self.dir)
            // 工作一結束就開的補答會搶走下一個編號，這裡比的是指令印的每一個字。
            .env("FOREMAN_TEST_NO_ASK", "1")
            .stdout(Stdio::from(std::fs::File::create(&out).unwrap()))
            .stderr(Stdio::from(
                std::fs::File::create(self.dir.join("run.err")).unwrap(),
            ));
        let d = Daemon {
            child: spawn(cmd),
            out,
        };
        wait_until(
            Duration::from_secs(10),
            "控制程式印出通道那一行",
            || d.text().contains("指令通道："),
        );
        d
    }

    fn sock(&self) -> PathBuf {
        sock_path(&self.db)
    }
}

impl Drop for Site {
    fn drop(&mut self) {
        let sys = Systemd::default();
        if let Ok(names) = Names::new(&runs_dir(&self.db))
            && let Ok(units) = sys.alive(&names.all_prefix())
        {
            for unit in units {
                let _ = sys.kill(&unit);
            }
        }
    }
}

/// 起好的控制程式；測試中途失敗也一定收掉。
struct Daemon {
    child: Child,
    out: PathBuf,
}

impl Daemon {
    fn text(&self) -> String {
        std::fs::read_to_string(&self.out).unwrap_or_default()
    }

    /// 「指令：」開頭的行。
    fn said(&self) -> Vec<String> {
        said_in(&self.text())
    }

    /// 客氣地請它停，回結束碼與它從頭到尾印的「指令：」那幾行。
    /// 控制程式停之前會等每個連線都處理完，所以這時數到的就是最後的數目：
    /// 多印一行一定看得到，不用先等一段時間再數。
    fn stop_and_said(self) -> (Option<i32>, Vec<String>) {
        let out = self.out.clone();
        let code = self.stop();
        (code, said_in(&std::fs::read_to_string(out).unwrap()))
    }

    /// 客氣地請它停，等它結束，回結束碼。
    fn stop(self) -> Option<i32> {
        let ok = Command::new("kill")
            .args(["-TERM", &self.child.id().to_string()])
            .status()
            .unwrap();
        assert!(ok.success());
        self.wait()
    }

    /// 等它自己結束，回結束碼。
    fn wait(mut self) -> Option<i32> {
        let until = Instant::now() + Duration::from_secs(10);
        while Instant::now() < until {
            if let Some(s) = self.child.try_wait().unwrap() {
                return s.code();
            }
            std::thread::sleep(Duration::from_millis(50));
        }
        panic!("控制程式收到 SIGTERM 10 秒還沒停");
    }

    /// 強制砍掉（SIGKILL）。
    fn kill(mut self) {
        self.child.kill().unwrap();
        self.child.wait().unwrap();
    }
}

impl Drop for Daemon {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

fn said_in(text: &str) -> Vec<String> {
    text.lines()
        .filter(|l| l.starts_with("指令："))
        .map(str::to_string)
        .collect()
}

fn wait_until(limit: Duration, what: &str, mut check: impl FnMut() -> bool) {
    let until = Instant::now() + limit;
    while Instant::now() < until {
        if check() {
            return;
        }
        std::thread::sleep(Duration::from_millis(50));
    }
    panic!("等不到：{what}");
}

/// 直接對通道送一行、讀回一行（沒有回覆是空字串）。
fn send_line(sock: &Path, line: &[u8]) -> String {
    let mut s = UnixStream::connect(sock).unwrap();
    s.set_read_timeout(Some(Duration::from_secs(10))).unwrap();
    s.write_all(line).unwrap();
    let mut back = String::new();
    BufReader::new(&s).read_line(&mut back).unwrap();
    back
}

fn send_ask(sock: &Path, ask: Ask) -> String {
    send_line(sock, &wire::line(&Request::new(ask)).unwrap())
}

/// 同一串指令，控制程式開著與沒開各跑一次：每一行印的字與結束碼一樣，歷史一樣（「誰做的」都是指令）。
#[test]
fn the_same_commands_print_the_same_with_the_control_program_running() {
    let plain = site("same-a");
    let inbox = site("same-b");
    let mut printed = Vec::new();
    for s in [&plain, &inbox] {
        // 起控制程式之前先造好：工作 1 停在缺資料，工作 2 停在不過。
        let mut outs = vec![
            s.new_job("needs", &["--given", "flag=false", "--now"]),
            s.new_job("one-ai", &["--now"]),
        ];
        s.with_writer(|h| {
            let failed = Event::Failed {
                run: 1,
                reason: "少了測試".to_string(),
            };
            send(h, 2, failed, Actor::Program).unwrap();
        });
        let daemon = std::ptr::eq(s, &inbox).then(|| s.daemon());
        let gates = s.table("gates");
        let steps: Vec<Vec<&str>> = vec![
            vec!["job", "give", "1", "--seen", "1", "size=5"],
            vec!["job", "retry", "2", "--seen", "2"],
            vec![
                "job",
                "new",
                &gates,
                "--project",
                "p",
                "--title",
                "關卡",
                "--given",
                "extra=false",
            ],
            vec!["job", "start", "3", "--seen", "1"],
            vec!["job", "approve", "3", "--seen", "3"],
            vec!["job", "reject", "3", "--seen", "4", "--note", "再看"],
            // 帶舊版本號：指令自己先比，被擋。
            vec!["job", "approve", "3", "--seen", "1"],
            vec![
                "job",
                "new",
                &gates,
                "--project",
                "p",
                "--title",
                "馬上",
                "--given",
                "extra=true",
                "--now",
            ],
            vec!["job", "drop", "4", "--seen", "1", "--reason", "不要了"],
            // 不在關卡上（已經放棄）就核准：送出去、被照表擋下。
            vec!["job", "approve", "4", "--seen", "2"],
        ];
        for step in &steps {
            outs.push(s.run_plain(step));
        }
        if let Some(d) = daemon {
            // 開始那件不在本週，一個指令送兩個要求；舊版本號那個沒送。
            let (code, said) = d.stop_and_said();
            assert_eq!(code, Some(0));
            assert_eq!(said.len(), 10, "{said:#?}");
            assert!(
                said.iter()
                    .any(|l| l.starts_with("指令：核准 工作 3 → 照做了")),
                "{said:#?}"
            );
        }
        printed.push(outs);
    }
    assert_eq!(printed[0], printed[1]);
    let codes: Vec<Option<i32>> = printed[1].iter().map(|o| o.code).collect();
    assert_eq!(
        codes,
        [0, 0, 0, 0, 0, 0, 0, 0, 1, 0, 0, 1].map(Some),
        "{:#?}",
        printed[1]
    );
    // 歷史：控制程式那邊之後可能還有巡查自己寫的（AI 做完），只比到指令寫完為止。
    for job in 1..=4 {
        let a = plain.history(job);
        let b = inbox.history(job);
        let strip = |rows: &[HistoryRow]| -> Vec<(i64, String, String)> {
            rows.iter()
                .map(|r| (r.version, r.actor.clone(), format!("{:?}", r.note)))
                .collect()
        };
        assert!(b.len() >= a.len(), "工作 {job}：{b:#?}");
        assert_eq!(strip(&a), strip(&b[..a.len()]), "工作 {job} 的歷史對不上");
        assert_eq!(
            b[a.len() - 1].actor,
            "cli",
            "工作 {job}：最後一個指令寫的要記成指令"
        );
    }
}

/// 控制程式開著時，發布步驟表、取消試用、用表名開工作都從通道交給它寫，印的跟自己寫時一樣。
#[test]
fn table_commands_go_through_the_inbox_and_print_the_same() {
    let plain = site("tbl-a");
    let inbox = site("tbl-b");
    let mut printed = Vec::new();
    for s in [&plain, &inbox] {
        // 格式 2 的下一版：第一關標上「方向確認」。
        let next = s.dir.join("t/next/gates.toml");
        std::fs::create_dir_all(next.parent().unwrap()).unwrap();
        let v2 = GATES.replace("format = 1", "format = 2").replace(
            "title = \"先看一下\"",
            "title = \"先看一下\"\nask = \"confirm_direction\"",
        );
        std::fs::write(&next, v2).unwrap();
        let (gates, next) = (s.table("gates"), next.to_str().unwrap().to_string());
        // 控制程式要資料檔已經在才起得來：第一版在起它之前發布。
        let mut outs = vec![s.run_plain(&["table", "publish", &gates, "--why", "第一版"])];
        let daemon = std::ptr::eq(s, &inbox).then(|| s.daemon());
        let new_by_name = |extra: &'static str| -> Vec<String> {
            let mut v: Vec<String> = ["job", "new", "gates", "--project", "p", "--title", "名"]
                .map(str::to_string)
                .to_vec();
            v.extend(["--given".to_string(), "extra=false".to_string()]);
            if !extra.is_empty() {
                v.push(extra.to_string());
            }
            v
        };
        let steps: Vec<Vec<String>> = vec![
            new_by_name(""),
            ["table", "publish", &next, "--why", "標種類", "--trial"]
                .map(str::to_string)
                .to_vec(),
            new_by_name("--trial"),
            ["table", "list"].map(str::to_string).to_vec(),
            ["table", "drop-trial", "gates", "--why", "不試了"]
                .map(str::to_string)
                .to_vec(),
            // 沒有試用版可取消：規則不收。
            ["table", "drop-trial", "gates", "--why", "再取消"]
                .map(str::to_string)
                .to_vec(),
            ["job", "show", "2"].map(str::to_string).to_vec(),
        ];
        for step in &steps {
            let args: Vec<&str> = step.iter().map(String::as_str).collect();
            outs.push(s.run_plain(&args));
        }
        if let Some(d) = daemon {
            // 起控制程式之後寫的五個要求（開兩件、發布試用版、取消試用兩次中一次不收）都經過通道；list、show 只讀。
            wait_until(
                Duration::from_secs(5),
                "控制程式印完每個要求",
                || d.said().len() == 5,
            );
            let said = d.said();
            for want in [
                "指令：發布步驟表 → 照做了（gates 表第 2 版）",
                "指令：取消試用 → 照做了（gates 取消試用表第 2 版）",
                "指令：取消試用 → 沒照做：gates 沒有試用版",
            ] {
                assert!(said.iter().any(|l| l == want), "少了「{want}」：{said:#?}");
            }
            assert_eq!(d.stop(), Some(0));
        }
        printed.push(outs);
    }
    assert_eq!(printed[0], printed[1]);
    let codes: Vec<Option<i32>> = printed[1].iter().map(|o| o.code).collect();
    assert_eq!(
        codes,
        [0, 0, 0, 0, 0, 0, 1, 0].map(Some),
        "{:#?}",
        printed[1]
    );
    assert!(
        printed[1][3].out.contains("用 gates 表第 2 版（試用版）"),
        "{:#?}",
        printed[1][3]
    );
    assert!(
        printed[1][7]
            .out
            .contains("步驟表 gates 表第 2 版（現行是第 1 版）"),
        "{:#?}",
        printed[1][7]
    );
}

/// 控制程式開著時，`job switch`、`job switch-back` 從通道交給它寫，印的跟自己寫時一樣；不收的換法也一樣說原因。
#[test]
fn switch_commands_go_through_the_inbox_and_print_the_same() {
    let plain = site("sw-a");
    let inbox = site("sw-b");
    let mut printed = Vec::new();
    for s in [&plain, &inbox] {
        // 下一版：look 後面插一關 mockup。
        let next = s.dir.join("t/next/gates.toml");
        std::fs::create_dir_all(next.parent().unwrap()).unwrap();
        let v2 = GATES.replace(
            "[[step]]\nid = \"extra-check\"",
            "[[step]]\nid = \"mockup\"\nkind = \"gate\"\ntitle = \"看示意圖\"\n\n[[step]]\nid = \"extra-check\"",
        );
        assert_ne!(v2, GATES);
        std::fs::write(&next, v2).unwrap();
        let (gates, next) = (s.table("gates"), next.to_str().unwrap().to_string());
        let mut outs = vec![s.run_plain(&["table", "publish", &gates, "--why", "第一版"])];
        let daemon = std::ptr::eq(s, &inbox).then(|| s.daemon());
        let steps = [
            "job new gates --project p --title 名 --given extra=true --now",
            "table publish <下一版> --why 加一關",
            "job switch 1 --seen 1 --to 2 --why 照新版",
            "job switch-back 1 --seen 2 --why 換錯了",
            // 退到後面：不收。
            "job switch 1 --seen 3 --to 2 --back-to mockup --why 往後",
            "job show 1",
        ];
        for step in steps {
            // 暫存資料夾的路徑可能有空白，所以先切再換成真的路徑。
            let args: Vec<&str> = step
                .split(' ')
                .map(|a| if a == "<下一版>" { next.as_str() } else { a })
                .collect();
            outs.push(s.run_plain(&args));
        }
        if let Some(d) = daemon {
            // 開工作、發布、換版、換回、不收的換版五個要求都經過通道；show 只讀。
            wait_until(
                Duration::from_secs(5),
                "控制程式印完每個要求",
                || d.said().len() == 5,
            );
            let said = d.said();
            for want in [
                "指令：換版 工作 1 → 照做了（第 2 版）",
                "指令：換回 工作 1 → 照做了（第 3 版）",
                "指令：換版 工作 1 → 沒照做：工作 1 換不了：mockup 在它停的位置（新版的 look）後面，退回只能往前；資料檔沒有改",
            ] {
                assert!(said.iter().any(|l| l == want), "少了「{want}」：{said:#?}");
            }
            assert_eq!(d.stop(), Some(0));
        }
        printed.push(outs);
    }
    assert_eq!(printed[0], printed[1]);
    let codes: Vec<Option<i32>> = printed[1].iter().map(|o| o.code).collect();
    assert_eq!(codes, [0, 0, 0, 0, 0, 1, 0].map(Some), "{:#?}", printed[1]);
    assert!(
        printed[1][3]
            .out
            .starts_with("換好了：工作 1 換到 gates 表第 2 版"),
        "{:#?}",
        printed[1][3]
    );
    assert!(
        printed[1][4]
            .out
            .starts_with("換回去了：工作 1 回到 gates 表第 1 版"),
        "{:#?}",
        printed[1][4]
    );
    assert!(
        printed[1][5].out.contains("退回只能往前；資料檔沒有改")
            || printed[1][5].err.contains("退回只能往前；資料檔沒有改"),
        "{:#?}",
        printed[1][5]
    );
}

/// 有 AI 在做的工作被 `job drop`：工作放棄、那次執行收尾成取消、工人單位被收掉、之後沒有多出新的執行。
#[test]
fn dropping_a_job_while_its_ai_runs_stops_the_worker() {
    let s = site("drop");
    s.new_job("gates", &["--given", "extra=false"]);
    let d = s.daemon();
    s.new_job("slow-ai", &["--now"]);
    let runs = |s: &Site| Reader::open(&s.db).unwrap().runs(2).unwrap();
    wait_until(Duration::from_secs(15), "工人借出", || {
        runs(&s).first().is_some_and(|r| r.present == Some(true))
    });
    let unit = runs(&s)[0].worker.clone().unwrap();
    let seen = s.read(2).row.version.to_string();
    let o = s.run(&["job", "drop", "2", "--seen", &seen, "--reason", "不要了"]);
    assert_eq!(o.code, Some(0), "{o:?}");
    assert_eq!(s.read(2).row.job.status, Status::Cancelled);
    let sys = Systemd::default();
    let prefix = Names::new(&runs_dir(&s.db)).unwrap().all_prefix();
    wait_until(
        Duration::from_secs(30),
        "那次執行收尾成取消、工人收掉",
        || {
            let ended = runs(&s)[0].result.as_deref() == Some("cancelled");
            let alive = sys.alive(&prefix).unwrap();
            ended && !alive.contains(&unit)
        },
    );
    // 拿另一件工作當計時：它走完代表放棄之後巡查又巡過好幾輪，要多派早就派了。
    s.new_job("prog", &["--now"]);
    wait_until(
        Duration::from_secs(10),
        "放棄之後開的那件走完",
        || s.read(3).row.job.status == Status::Done,
    );
    assert_eq!(runs(&s).len(), 1, "放棄之後不能再派：{:#?}", runs(&s));
    assert_eq!(d.stop(), Some(0));
}

/// 同時 20 支 `job new --now` 送進去：都開好、都走完，沒有一支回 3；控制程式每個要求印一行。
#[test]
fn twenty_commands_at_once_all_get_in() {
    let s = site("twenty");
    s.new_job("gates", &["--given", "extra=false"]);
    let d = s.daemon();
    let t = s.table("prog");
    let children: Vec<Child> = (0..20)
        .map(|_| {
            spawn(s.command(&[
                "job",
                "new",
                &t,
                "--project",
                "p",
                "--title",
                "並行",
                "--now",
            ]))
        })
        .collect();
    for c in children {
        let o = c.wait_with_output().unwrap();
        assert_eq!(o.status.code(), Some(0), "{o:?}");
    }
    wait_until(Duration::from_secs(20), "20 件都走完", || {
        (2..=21).all(|j| s.read(j).row.job.status == Status::Done)
    });
    assert_eq!(d.said().len(), 20, "{:#?}", d.said());
    assert_eq!(d.stop(), Some(0));
}

/// 被 `kill -9` 留下的舊連接口（含開到一半的 `.sock.new`）：沒有控制程式時指令直接寫；再起控制程式開得起來。
/// 別支普通指令拿著寫入權時：照舊回 3、印原本那句。
#[test]
fn leftovers_from_a_killed_control_program_do_not_block() {
    let s = site("left");
    s.new_job("gates", &["--given", "extra=false"]);
    s.daemon().kill();
    // 被砍那一刻它若正在開子程序，鎖與舊連接口會多掛幾毫秒：指令拿不到寫入權又連得上，回 4。
    wait_lock_released(&s.db);
    assert!(s.sock().exists(), "被強制砍掉的會留下連接口");
    let mut half = s.sock().into_os_string();
    half.push(".new");
    drop(UnixListener::bind(&half).unwrap());
    let o = s.run(&["job", "start", "1", "--seen", "1"]);
    assert_eq!(o.code, Some(0), "沒有控制程式時要直接寫：{o:?}");
    // 別支拿著寫入權、連接口是死的：確定沒送出，回 3。
    let w = Writer::open(&s.db, clock()).unwrap();
    let o = s.run(&["job", "approve", "1", "--seen", "3"]);
    release(w);
    assert_eq!(o.code, Some(3), "{o:?}");
    assert!(o.err.starts_with("有人在寫這個資料檔，這次沒寫"), "{o:?}");
    let d = s.daemon();
    let o = s.run(&["job", "approve", "1", "--seen", "3"]);
    assert_eq!(o.code, Some(0), "{o:?}");
    assert!(!PathBuf::from(&half).exists(), "開好之後不留暫存名");
    assert_eq!(d.said().len(), 1, "{:#?}", d.said());
    assert_eq!(d.stop(), Some(0));
}

/// 假通道：測試自己拿著寫入權、在通道位置開連接口，收一個要求後照 `answer` 做。
fn fake_inbox(s: &Site, answer: Option<&'static str>, args: &[&str]) -> Out {
    let w = Writer::open(&s.db, clock()).unwrap();
    let _ = std::fs::remove_file(s.sock());
    let listener = UnixListener::bind(s.sock()).unwrap();
    let serve = std::thread::spawn(move || {
        let (stream, _) = listener.accept().unwrap();
        let mut line = String::new();
        BufReader::new(&stream).read_line(&mut line).unwrap();
        if let Some(a) = answer {
            (&stream).write_all(a.as_bytes()).unwrap();
        }
        line
    });
    let o = s.run(args);
    let got = serve.join().unwrap();
    assert!(
        got.starts_with(&format!(r#"{{"format":{},"#, wire::FORMAT)),
        "{got}"
    );
    release(w);
    let _ = std::fs::remove_file(s.sock());
    o
}

/// 指令那一側：收了就斷、回讀不懂的 → 4；回「不收」→ 2、印原因。
#[test]
fn the_command_side_tells_no_reply_from_refused() {
    let s = site("fake");
    s.new_job("gates", &["--given", "extra=false", "--now"]);
    let approve = ["job", "approve", "1", "--seen", "1"];
    for answer in [None, Some("這不是 JSON\n")] {
        let o = fake_inbox(&s, answer, &approve);
        assert_eq!(o.code, Some(4), "{answer:?}：{o:?}");
        let first = o.err.lines().next().unwrap_or("");
        assert!(
            first.starts_with(
                "送給控制程式了，但它沒有回覆就斷了，不知道這次寫進去沒有；先 foreman job show 1"
            ),
            "{o:?}"
        );
    }
    let gates = s.table("gates");
    let new = [
        "job",
        "new",
        &gates,
        "--project",
        "p",
        "--title",
        "t",
        "--given",
        "extra=true",
    ];
    let o = fake_inbox(&s, None, &new);
    assert_eq!(o.code, Some(4), "{o:?}");
    assert!(
        o.err.contains("先 foreman job list"),
        "開工作要叫人先找：{o:?}"
    );
    let o = fake_inbox(&s, Some("{\"refused\":\"不收的原因\"}\n"), &approve);
    assert_eq!(o.code, Some(2), "{o:?}");
    assert_eq!(o.err.trim(), "出錯：控制程式不收這個要求：不收的原因");
    assert_eq!(s.read(1).row.version, 1, "假通道沒寫，資料檔不能動");
}

/// 資料檔是舊版結構、有人拿著寫入權（舊版控制程式開著）：讀寫的指令都回 2 叫人重啟它，不是 3。
#[test]
fn an_old_file_held_by_someone_says_restart_not_wait() {
    let s = site("old");
    let mut conn = rusqlite::Connection::open(&s.db).unwrap();
    migrate(&mut conn, &MIGRATIONS[..MIGRATIONS.len() - 1]).unwrap();
    drop(conn);
    let lock = std::fs::File::create(lock_path(&s.db)).unwrap();
    lock.try_lock().unwrap();
    for args in [
        &["job", "approve", "1", "--seen", "1"][..],
        &["job", "show", "1"][..],
    ] {
        let o = s.run(args);
        assert_eq!(o.code, Some(2), "{args:?}：{o:?}");
        assert!(o.err.contains("控制程式開著的話，先用新版重啟它"), "{o:?}");
    }
}

/// 控制程式那一側：版本不同、讀不懂、太大回「不收」、照常跑、每個印一行；空連線不回不印；
/// 沒有指令的改標題、改去處、併進直接送一筆也寫得進去、記成指令；連接口只給本人；停下後連接口不在。
#[test]
fn the_control_program_side_refuses_bad_lines_and_keeps_going() {
    let s = site("serve");
    s.new_job("gates", &["--given", "extra=false"]);
    s.new_job("gates", &["--given", "extra=false"]);
    let d = s.daemon();
    let sock = s.sock();
    let mode = std::fs::metadata(&sock).unwrap().permissions().mode();
    assert_eq!(mode & 0o777, 0o600, "連接口只給本人");
    let schema = wire::schema();
    let restart = format!("{{\"refused\":\"{RESTART}\"}}\n");
    let other_format = format!(
        r#"{{"format":{},"schema":{schema},"ask":{{"teleport":{{}}}}}}"#,
        wire::FORMAT + 1
    );
    let other_schema = format!(
        r#"{{"format":{},"schema":{},"ask":{{"retry":{{"job":1,"run":1,"seen":1}}}}}}"#,
        wire::FORMAT,
        schema + 1
    );
    for line in [other_format, other_schema] {
        assert_eq!(send_line(&sock, format!("{line}\n").as_bytes()), restart);
    }
    let back = send_line(&sock, "不是 JSON\n".as_bytes());
    assert!(back.starts_with(r#"{"refused":"讀不懂這個要求"#), "{back}");
    let big = vec![b'x'; wire::LIMIT + 10];
    let back = send_line(&sock, &big);
    assert_eq!(back, "{\"refused\":\"要求超過 16 MiB\"}\n");
    // 連上就斷：不回、不印。
    drop(UnixStream::connect(&sock).unwrap());

    let words = |w: &str| Words::new(w).unwrap();
    let ok = |back: String| -> Applied {
        match serde_json::from_str::<Reply<Applied>>(&back).unwrap() {
            Reply::Ok(a) => a,
            other => panic!("{other:?}"),
        }
    };
    let title = Ask::Edit {
        job: 2,
        edit: Edit::Title(words("新標題")),
        why: None,
        seen: 1,
    };
    assert_eq!(ok(send_ask(&sock, title)).version, 2);
    let later = Ask::Move {
        job: 2,
        mv: Move::To(Shelf::Later),
        seen: 2,
    };
    assert_eq!(ok(send_ask(&sock, later)).version, 3);
    let merge = Ask::Move {
        job: 2,
        mv: Move::MergeInto { into: 1 },
        seen: 3,
    };
    assert_eq!(ok(send_ask(&sock, merge)).version, 4);
    let row = s.read(2).row;
    assert_eq!((row.title.as_str(), row.merged_into), ("新標題", Some(1)));
    let actors: Vec<String> = s.history(2).into_iter().skip(1).map(|h| h.actor).collect();
    assert!(
        !actors.is_empty() && actors.iter().all(|a| a == "cli"),
        "通道送的一律記成指令：{actors:?}"
    );
    let (code, said) = d.stop_and_said();
    assert_eq!(code, Some(0), "壞的要求不能讓控制程式停");
    assert_eq!(said.len(), 7, "每個要求一行、空連線不印：{said:#?}");
    assert_eq!(
        said.iter().filter(|l| l.contains("→ 不收：")).count(),
        4,
        "{said:#?}"
    );
    assert!(!sock.exists(), "停下後連接口不在");
}

/// 資料檔路徑長到連接口放不下：控制程式不啟動、結束碼 2、說明換短一點的路徑。
#[test]
fn a_path_too_long_for_the_socket_stops_the_control_program() {
    let s = site("long");
    let deep = s.dir.join("a".repeat(90));
    std::fs::create_dir_all(&deep).unwrap();
    let long = Site {
        dir: s.dir.clone(),
        db: deep.join("f.db"),
    };
    long.new_job("gates", &["--given", "extra=false"]);
    let mut cmd = Command::new(env!("CARGO_BIN_EXE_foreman"));
    cmd.args(["run", "--web-port", "0", "--ledger"])
        .arg(s.dir.join("ledger"))
        .arg("--tables")
        .arg(s.dir.join("t"))
        .arg("--db")
        .arg(&long.db)
        .env("HOME", &s.dir)
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    let o = spawn(cmd).wait_with_output().unwrap();
    let err = String::from_utf8(o.stderr).unwrap();
    assert_eq!(o.status.code(), Some(2), "{err}");
    assert!(err.contains("指令通道的路徑太長"), "{err}");
    let mut out = String::new();
    o.stdout.as_slice().read_to_string(&mut out).unwrap();
    assert!(out.is_empty(), "沒開好通道就不印開場：{out}");
}

/// 控制程式那一側：送了半行就斷、送了半行就停著不動（5 秒後逾時），都不寫、不回，各印一行，控制程式照常跑。
#[test]
fn half_a_line_is_not_written_and_is_reported() {
    let s = site("half");
    s.new_job("gates", &["--given", "extra=false"]);
    let d = s.daemon();
    let half = br#"{"format":1,"schema":"#;
    let mut gone = UnixStream::connect(s.sock()).unwrap();
    gone.write_all(half).unwrap();
    drop(gone);
    let mut stuck = UnixStream::connect(s.sock()).unwrap();
    stuck.write_all(half).unwrap();
    wait_until(Duration::from_secs(10), "兩行都印出來", || {
        d.said().len() == 2
    });
    let said = d.said();
    assert!(
        said.contains(&"指令：讀到一半就斷了，沒照做".to_string()),
        "{said:#?}"
    );
    assert!(
        said.contains(&"指令：讀到一半逾時，沒照做".to_string()),
        "{said:#?}"
    );
    let mut back = String::new();
    stuck.read_to_string(&mut back).unwrap();
    assert_eq!(back, "", "逾時的不回");
    assert_eq!(s.read(1).row.version, 1);
    assert_eq!(d.stop(), Some(0));
}

/// 停下的當下還有連線在讀（送了半行、不關）：控制程式等它逾時、印出那一行才停；
/// 等的這段時間新連上來的指令馬上連不上（確定沒送）。一直慢慢送字的連線也撐不過 5 秒的總時限。
#[test]
fn stopping_waits_for_connections_in_flight_but_not_forever() {
    let s = site("stop");
    s.new_job("gates", &["--given", "extra=false"]);
    let d = s.daemon();
    let mut slow = UnixStream::connect(s.sock()).unwrap();
    slow.write_all(b"{").unwrap();
    let sock = s.sock();
    // 每 300 毫秒送一個字、不送換行：每次讀的上限碰不到，只有總時限擋得住。
    let drip = std::thread::spawn(move || {
        for _ in 0..40 {
            std::thread::sleep(Duration::from_millis(300));
            if slow.write_all(b" ").is_err() {
                break;
            }
        }
    });
    // 收件口照連上的先後收：後面這個要求有了回覆，前面那個連線一定已經收下、在讀了。
    let back = send_line(&sock, b"x\n");
    assert!(back.starts_with(r#"{"refused":"#), "{back}");
    let began = Instant::now();
    let ok = Command::new("kill")
        .args(["-TERM", &d.child.id().to_string()])
        .status()
        .unwrap();
    assert!(ok.success());
    // 等到連不上，再看前面那個連線是不是還在等：還沒印「逾時」，就是收件口先關、沒有等它。
    wait_until(
        Duration::from_secs(10),
        "停的時候收件口關掉",
        || UnixStream::connect(&sock).is_err(),
    );
    let said = d.said();
    assert!(
        !said.iter().any(|l| l.contains("逾時")),
        "停的時候收件口要先關，新連線不能白等：{said:#?}"
    );
    assert_eq!(d.wait(), Some(0));
    let took = began.elapsed();
    assert!(took < Duration::from_secs(8), "停了 {took:?}：總時限沒擋住");
    drip.join().unwrap();
    let out = std::fs::read_to_string(s.dir.join("run.out")).unwrap();
    assert!(
        out.contains("指令：讀到一半逾時，沒照做"),
        "停下前要等那個連線結束、印出那一行：{said:#?}\n{out}"
    );
}

/// 凍結 repo 裡真的改版用的表。
fn upgrade_snapshot() -> foreman_core::snapshot::Snapshot {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tables");
    let text = std::fs::read_to_string(dir.join("upgrade.toml")).unwrap();
    let read = |path: &str| {
        std::fs::read_to_string(dir.join(path)).map_err(|_| foreman_core::table::FileError::Missing)
    };
    foreman_core::snapshot::freeze(&text, &read).unwrap().0
}

/// 一件停在 final 的舊工作判拿不準（a 退回補看示意圖、b 照舊版做完），改版工作停在先看那關。回（改版工作, 舊工作）。
/// 走到先看那關之前的幾格由測試自己拿寫入權直接送（不經 AI）。
fn upgrade_at_look(s: &Site) -> (JobId, JobId) {
    use foreman::store::{
        By, CheckResult, ItemVerdict, NewItem, NewJob, Opening, Publish, UpgradeOpening,
        UpgradeWrite,
    };
    let v2 = GATES.replace(
        "[[step]]\nid = \"extra-check\"",
        "[[step]]\nid = \"mockup\"\nkind = \"gate\"\ntitle = \"看示意圖\"\n\n[[step]]\nid = \"extra-check\"",
    );
    let snap = |text: &str| {
        let read = |_: &str| Err(foreman_core::table::FileError::Missing);
        foreman_core::snapshot::freeze(text, &read).unwrap().0
    };
    s.with_writer(|h| {
        let publish = |snapshot| {
            h.publish_table(
                Publish {
                    snapshot,
                    trial: false,
                    why: Words::new("加一關").unwrap(),
                },
                By::Cli,
            )
            .unwrap()
        };
        publish(upgrade_snapshot());
        publish(snap(GATES));
        let job = h
            .open_job(NewJob {
                stream: None,
                project: "p".to_string(),
                title: "舊工作".to_string(),
                snapshot: snap(GATES),
                given: [("extra".to_string(), foreman_core::table::Value::Bool(false))].into(),
                after: Vec::new(),
                not_before: None,
                moved_from: None,
                by: By::Cli,
                opening: Opening::StartNow,
                brief: Default::default(),
            })
            .unwrap();
        let run = |j: JobId| -> u64 {
            readable(Reader::open(&s.db).unwrap().job(j).unwrap().unwrap())
                .row
                .job
                .status
                .run()
                .unwrap()
        };
        send(h, job, Event::Approve { run: run(job) }, Actor::Program).unwrap();
        let UpgradeOpening::Opened { job: up, .. } = publish(snap(&v2)).upgrade else {
            panic!("沒開改版工作");
        };
        let row = readable(Reader::open(&s.db).unwrap().job(job).unwrap().unwrap()).row;
        // 改版表第一格 wait：一般改版一進就過。
        let pass_wait = Event::Passed {
            run: run(up),
            facts: Default::default(),
            children: None,
            report: Default::default(),
        };
        send(h, up, pass_wait, Actor::Program).unwrap();
        h.upgrade(UpgradeWrite::List {
            job: up,
            run: run(up),
            items: vec![NewItem {
                target: job,
                from_version: 1,
                from_fp: row.fingerprint,
                listed: row.job,
                cell: Some("final".to_string()),
                running: false,
                problem: None,
            }],
            skipped: Vec::new(),
            summary: None,
            judge: 1,
        })
        .unwrap();
        let passed = Event::Passed {
            run: run(up),
            facts: Default::default(),
            children: None,
            report: Default::default(),
        };
        send(h, up, passed, Actor::Program).unwrap();
        let choices = r#"[{"key":"a","verdict":"move_back","back_to":"mockup","text":"退回去補看示意圖"},{"key":"b","verdict":"keep_old","text":"照舊版做完"}]"#;
        h.upgrade(UpgradeWrite::Check {
            job: up,
            run: run(up),
            entry: 1,
            failed: Vec::new(),
            verdicts: vec![ItemVerdict {
                target: job,
                verdict: "unsure",
                back_to: None,
                reason: "不確定".to_string(),
                choices: Some(choices.to_string()),
                problem: None,
            }],
            summary: None,
            result: CheckResult::Pass { stop: true },
        })
        .unwrap();
        (up, job)
    })
}

/// 改版那關，指令照「誰下的」收：編輯器裡的 AI 選做法、核准都收，核別的工作不收；工作裡的 AI 什麼都不收。
/// 控制程式開著（它問系統連進來的是誰）與關著（指令自己寫）一樣。
#[test]
fn the_editor_ai_can_only_press_the_upgrade_look_whether_or_not_the_control_program_runs() {
    for open in [true, false] {
        let s = site(if open { "up-as-on" } else { "up-as-off" });
        let (up, job) = upgrade_at_look(&s);
        let d = open.then(|| s.daemon());
        let label = if open { "開著" } else { "關著" };
        let run = |who: &str, args: &[&str]| {
            let mut cmd = s.command(args);
            cmd.env("FOREMAN_TEST_AS", who);
            let o = spawn(cmd).wait_with_output().unwrap();
            Out {
                code: o.status.code(),
                out: String::from_utf8(o.stdout).unwrap(),
                err: String::from_utf8(o.stderr).unwrap(),
            }
        };
        let (up_s, job_s) = (up.to_string(), job.to_string());
        let seen = s.read(up).row.version.to_string();
        let job_seen = s.read(job).row.version.to_string();
        let pick = ["upgrade", "pick", &up_s, &job_s, "a", "--seen", &seen];
        let approve = ["job", "approve", &up_s, "--seen", &seen];
        let reject = ["job", "reject", &up_s, "--seen", &seen, "--note", "重判"];
        let plain = ["job", "approve", &job_s, "--seen", &job_seen];
        let plain_no = [
            "job", "reject", &job_s, "--seen", &job_seen, "--note", "重做",
        ];
        let state = || {
            let reader = Reader::open(&s.db).unwrap();
            let picked: Vec<_> = (reader.upgrade_items(up).unwrap().into_iter())
                .map(|i| i.picked)
                .collect();
            let rows = [up, job].map(|j| (s.read(j).row.version, s.history(j).len()));
            (rows, picked)
        };
        let before = state();
        let refused: [(&str, &[&str], &str); 6] = [
            ("job", &pick, ""),
            ("job", &approve, ""),
            ("job", &reject, ""),
            ("editor", &plain, "核准這類只收你本人"),
            ("editor", &plain_no, "核准這類只收你本人"),
            ("editor", &approve, "還有 1 件拿不準的沒選做法"),
        ];
        for (who, args, why) in refused {
            let o = run(who, args);
            assert_eq!(o.code, Some(2), "{label} {who} {args:?}：{o:?}");
            assert!(
                o.err.starts_with("不收：") && o.err.contains(why),
                "{label} {who} {args:?}：{o:?}"
            );
            assert_eq!(state(), before, "{label} {who} {args:?} 不收就什麼都不寫");
        }
        for args in [&pick[..], &approve[..]] {
            let o = run("editor", args);
            assert_eq!(o.code, Some(0), "{label} {args:?}：{o:?}");
        }
        let notes: Vec<Note> = s.history(up).into_iter().map(|h| h.note).collect();
        let at = notes
            .iter()
            .position(|n| matches!(n, Note::ByEditor { .. }));
        let at = at.unwrap_or_else(|| panic!("{label} 歷史沒記誰代按：{notes:?}"));
        assert!(
            matches!(&notes[at + 1..at + 3],
                [Note::EditorPicked { picks, .. }, Note::Approved { .. }]
                    if picks.len() == 1 && picks[0].job == job && picks[0].choice == "a"),
            "{label}：{notes:?}"
        );
        if let Some(d) = d {
            assert_eq!(d.stop(), Some(0));
        }
    }
}

/// 控制程式開著時，`upgrade pick`、`upgrade undo` 從通道交給它寫：選了核准後照選的換，換錯的換得回去。
#[test]
fn upgrade_pick_and_undo_go_through_the_inbox() {
    let s = site("up-pick");
    let (up, job) = upgrade_at_look(&s);
    let d = s.daemon();
    let seen = s.read(up).row.version.to_string();
    let (up_s, job_s) = (up.to_string(), job.to_string());
    let o = s.run(&["upgrade", "pick", &up_s, &job_s, "a", "--seen", &seen]);
    assert_eq!(o.code, Some(0), "{o:?}");
    assert!(
        o.out
            .starts_with(&format!("選好了：工作 {job} 選 a）退回去補看示意圖")),
        "{o:?}"
    );
    let o = s.run(&["job", "approve", &up_s, "--seen", &seen]);
    assert_eq!(o.code, Some(0), "{o:?}");
    wait_until(Duration::from_secs(10), "改版工作照選的換", || {
        matches!(
            s.read(job).row.job.status,
            Status::WaitingYou { step: 1, .. }
        )
    });
    let seen = s.read(job).row.version.to_string();
    let o = s.run(&[
        "upgrade",
        "undo",
        &up_s,
        &job_s,
        "--seen",
        &seen,
        "--why",
        "不用補看",
    ]);
    assert_eq!(o.code, Some(0), "{o:?}");
    assert!(
        o.out
            .starts_with(&format!("換回去了：工作 {job} 回到 gates 表第 1 版")),
        "{o:?}"
    );
    assert!(matches!(
        s.read(job).row.job.status,
        Status::WaitingYou { step: 2, .. }
    ));
    let said = d.said();
    for want in [
        format!("指令：改版選做法 工作 {up} → 照做了"),
        format!("指令：改版換回 工作 {job} → 照做了"),
    ] {
        assert!(
            said.iter().any(|l| l.starts_with(&want)),
            "少了「{want}」：{said:#?}"
        );
    }
    assert_eq!(d.stop(), Some(0));
}

/// 遠到測試跑完之前一定不會過的時間：指令用真的時鐘判租約、停用到期了沒。
const FAR: i64 = 4_000_000_000_000;

fn waits(why: Why, raw: &str) -> Blocked {
    Blocked {
        why,
        until: None,
        raw: raw.to_string(),
    }
}

/// 這件在 `job list` 的那一行。
fn row(list: &Out, job: JobId) -> &str {
    let head = format!("{job}  ");
    (list.out.lines())
        .find(|l| l.trim_start().starts_with(&head))
        .unwrap()
}

/// 控制程式擋下的工作，`job list`、`job show` 寫標籤與那一句；已經交給工人的照舊寫「正在做」，清單舊了也一樣。
/// 控制程式沒開、舊版不認得這個問法時照舊印。控制程式由測試行程扮：拿寫入權、開通道、自己交清單。
#[test]
fn list_and_show_say_what_a_job_is_waiting_for() {
    let s = site("waiting");
    for table in ["one-ai", "one-ai", "one-ai", "one-ai", "prog"] {
        s.new_job(table, &["--now"]);
    }
    let gate = Gate::new(true);
    gate.publish(BTreeMap::from([
        (1, waits(Why::Busy, "電腦忙（等處理器），閒下來就做")),
        (2, waits(Why::Quota, "帳號 main 的額度用完了")),
        (3, waits(Why::Queued, "別件剛開始，隔 30 秒再做這件")),
        (4, waits(Why::Busy, "上一輪的舊清單")),
        // 程式格子沒有工人也算在跑，排隊中的要另外認。
        (5, waits(Why::Queued, "別件剛開始跑檢查")),
    ]));
    let w = Writer::open(&s.db, clock()).unwrap();
    let lend = Ledger::Lend {
        worker: "foreman-test.service".to_string(),
        lease_until: FAR,
        proc: None,
    };
    let lent = LedgerAct {
        job: 4,
        run: 1,
        write: lend,
    };
    assert!(w.handle().ledger(lent).unwrap());
    let pairing = Arc::new(Pairing::new(Err("測試".to_string())));
    let inbox = Inbox::open(&s.db, &w, pairing, gate).unwrap();

    let list = s.run(&["job", "list"]);
    assert_eq!(list.code, Some(0), "{list:?}");
    let expected = [
        (
            1,
            "第 1 格 write 等電腦（執行編號 1）：電腦忙（等處理器），閒下來就做",
        ),
        (
            2,
            "第 1 格 write 等額度（執行編號 1）：帳號 main 的額度用完了",
        ),
        (
            3,
            "第 1 格 write 等前一件（執行編號 1）：別件剛開始，隔 30 秒再做這件",
        ),
        (4, "第 1 格 write 正在做（執行編號 1）"),
        (5, "第 1 格 a 等前一件（執行編號 1）：別件剛開始跑檢查"),
    ];
    for (job, status) in expected {
        let line = row(&list, job);
        assert!(line.contains(&format!(" · {status} · ")), "{line}");
        let show = s.run(&["job", "show", &job.to_string()]);
        assert_eq!(show.code, Some(0), "{show:?}");
        let first = format!("工作 {job}「試」：本週，{status}（第 1 版）");
        assert_eq!(show.out.lines().next(), Some(first.as_str()));
    }

    let as_before = |when: &str| {
        let list = s.run(&["job", "list"]);
        assert_eq!(list.code, Some(0), "{when}：{list:?}");
        assert!(!list.out.contains("等"), "{when}：{list:?}");
        assert!(
            row(&list, 1).contains("第 1 格 write 正在做"),
            "{when}：{list:?}"
        );
    };
    drop(inbox);
    as_before("通道沒開");

    let old = UnixListener::bind(s.sock()).unwrap();
    let answer = std::thread::spawn(move || {
        let (mut stream, _) = old.accept().unwrap();
        let mut line = String::new();
        BufReader::new(&stream).read_line(&mut line).unwrap();
        let back = Reply::<()>::Refused("讀不懂這個要求".to_string());
        stream.write_all(&wire::line(&back).unwrap()).unwrap();
        line
    });
    as_before("舊版控制程式");
    // 只問正在做、還沒交給工人的那幾件。
    assert_eq!(answer.join().unwrap(), "{\"waiting\":[1,2,3,5]}\n");
}

/// 統籌工作底下那件在等電腦時，清單寫的跟單獨查那件一樣；那句字寫死再比，不只比兩邊一樣。
#[test]
fn show_says_what_one_under_a_lead_is_waiting_for() {
    let s = site("waiting-lead");
    let lead = concat!(env!("CARGO_MANIFEST_DIR"), "/../../tables/lead.toml");
    let args = [
        "job",
        "new",
        lead,
        "--project",
        "foreman",
        "--title",
        "統籌",
        "--now",
    ];
    let o = s.run(&args);
    assert_eq!(o.code, Some(0), "{o:?}");
    s.new_job("one-ai", &["--under", "1", "--now"]);
    s.new_job("one-ai", &["--under", "1", "--now"]);
    let gate = Gate::new(true);
    gate.publish(BTreeMap::from([(
        2,
        waits(Why::Busy, "電腦忙（等處理器），閒下來就做"),
    )]));
    let w = Writer::open(&s.db, clock()).unwrap();
    let pairing = Arc::new(Pairing::new(Err("測試".to_string())));
    let _inbox = Inbox::open(&s.db, &w, pairing, gate).unwrap();

    let show = s.run(&["job", "show", "1"]);
    assert_eq!(show.code, Some(0), "{show:?}");
    for (job, status) in [
        (
            2,
            "第 1 格 write 等電腦（執行編號 1）：電腦忙（等處理器），閒下來就做",
        ),
        (3, "第 1 格 write 正在做（執行編號 1）"),
    ] {
        let line = format!("{job:>4}  {status} · 試");
        assert!(show.out.lines().any(|l| l == line), "{show:?}");
        let alone = s.run(&["job", "show", &job.to_string()]);
        let first = format!("工作 {job}「試」：本週，{status}（第 1 版）");
        assert_eq!(alone.out.lines().next(), Some(first.as_str()));
    }
}

/// 真的起控制程式：帳號停著時，指令寫得出它在等額度（`foreman run` 交給通道的是巡查寫的那一份）。
#[test]
fn a_real_control_program_tells_the_command_why_the_ai_waits() {
    let s = site("waiting-real");
    s.new_job("one-ai", &["--now"]);
    s.with_writer(|h| {
        h.account(AccountWrite::Seen {
            account: "main".to_string(),
            at: 1,
            usage: Vec::new(),
            stop: Some(StopAccount {
                until: Some(FAR),
                raw: "{}".to_string(),
                alert: "帳號 main 停著".to_string(),
            }),
        })
        .unwrap();
    });
    let d = s.daemon();
    wait_until(Duration::from_secs(20), "job list 寫出等額度", || {
        let list = s.run(&["job", "list"]);
        list.out.contains("第 1 格 write 等額度（執行編號 1）：")
    });
    let (code, said) = d.stop_and_said();
    assert_eq!(code, Some(0));
    // 問等什麼不印紀錄：不然每次 `job list` 都多一行。
    assert_eq!(said, Vec::<String>::new());
}

/// 指令與網頁認得的原因要一樣多，而且分法相同：網頁上寫成同一個標籤的，指令也是同一個。
/// 字不比：網頁的介面用字另外定（`web/tests/wording.json`），指令照舊。
#[test]
fn the_labels_tell_apart_the_same_reasons_as_the_web_page() {
    let js = std::fs::read_to_string(concat!(env!("CARGO_MANIFEST_DIR"), "/../../web/js/text.js"))
        .unwrap();
    let block = js.split_once("BLOCKED_LABEL = {\n").unwrap().1;
    let web: BTreeMap<&str, &str> = (block.split_once("};").unwrap().0.lines())
        .map(|l| l.trim().trim_end_matches("',").split_once(": '").unwrap())
        .collect();
    let all = [
        Why::Quota,
        Why::QuotaUnknown,
        Why::QuotaNear,
        Why::Busy,
        Why::Queued,
        Why::LocalChecks,
        Why::LocalChecksStuck,
        Why::NoAgeGate,
        Why::ClaudeUnverified,
        Why::EditorOpen,
        Why::BadGuard,
        Why::BadHandbook,
        Why::BadHandbookPart,
    ];
    let codes: BTreeSet<&str> = all.iter().map(|w| w.code()).collect();
    assert_eq!(codes, web.keys().copied().collect());
    for a in &all {
        for b in &all {
            let (ours, theirs) = (a.label() == b.label(), web[a.code()] == web[b.code()]);
            assert_eq!(ours, theirs, "{} 與 {}", a.code(), b.code());
        }
    }
}

/// 拿掉小事清單的一件：控制程式開著時也收，誰拿的照連進來的是誰記；工作裡的 AI 下的不收。
#[test]
fn taking_a_chore_off_records_who_did_it_through_the_inbox() {
    let s = site("small-drop");
    s.with_writer(|_| ());
    let conn = rusqlite::Connection::open(&s.db).unwrap();
    for what in ["甲", "乙", "丙"] {
        let sql = "INSERT INTO chores (project, what, why, advice, at, since, state) VALUES ('demo', ?1, 'x', 'y', 1, 1, 'open')";
        conn.execute(sql, [what]).unwrap();
    }
    let daemon = s.daemon();
    let run = |who: &str, chore: &str| {
        let mut cmd = s.command(&["small", "drop", chore, "--why", "不用做"]);
        let out = cmd.env("FOREMAN_TEST_AS", who).output().unwrap();
        out.status.code()
    };
    assert_eq!(run("job", "1"), Some(2));
    assert_eq!(run("editor", "1"), Some(0));
    assert_eq!(run("person", "2"), Some(0));
    assert_eq!(run("person", "2"), Some(1), "拿掉過的不收");
    let sql = "SELECT id || ' ' || state || ' ' || coalesce(how, '-') FROM chores ORDER BY id";
    let mut stmt = conn.prepare(sql).unwrap();
    let rows = stmt.query_map([], |r| r.get(0)).unwrap();
    let now: Vec<String> = rows.collect::<Result<_, _>>().unwrap();
    let want = [
        "1 dropped 編輯器裡的 AI 拿掉：不用做",
        "2 dropped 你用指令拿掉：不用做",
        "3 open -",
    ];
    assert_eq!(now, want);
    drop(daemon);
}

/// 控制程式開著時改主線：原因照收，是不是編輯器裡的 AI 下的照連進來的是誰記，不信送來的。
#[test]
fn changing_the_mainline_through_the_inbox_records_who_did_it() {
    let s = site("edit-stream");
    s.with_writer(|_| ());
    s.new_job("gates", &["--given", "extra=false", "--stream", "甲線"]);
    let daemon = s.daemon();
    for (who, to, seen) in [("editor", "乙線", "1"), ("person", "丙線", "2")] {
        let mut cmd = s.command(&[
            "job",
            "edit",
            "1",
            "--stream",
            to,
            "--seen",
            seen,
            "--why",
            "選錯了",
        ]);
        let out = cmd.env("FOREMAN_TEST_AS", who).output().unwrap();
        assert_eq!(out.status.code(), Some(0), "{who}：{out:?}");
    }
    drop(daemon);
    let notes: Vec<Note> = s.history(1).into_iter().map(|h| h.note).collect();
    let changed = |from: &str, to: &str, editor: bool| Note::StreamChanged {
        from: Some(from.to_string()),
        to: Some(to.to_string()),
        why: Some("選錯了".to_string()),
        editor,
    };
    assert!(notes.contains(&changed("甲線", "乙線", true)), "{notes:?}");
    assert!(notes.contains(&changed("乙線", "丙線", false)), "{notes:?}");
}
