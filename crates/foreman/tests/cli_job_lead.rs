//! 統籌工作用指令走一遍：開 `lead`、用 `job new --under` 在底下加、印的字與結束碼、誰能下、控制程式開著時一樣；
//! `job attach` 收進來（`attach_`）、`job detach` 拿出來、`job wait` 改要等誰（`wait_`）各印什麼、誰能下；`job show` 列出底下有哪幾件、各停在哪（`show_`），核准不收時講出為什麼（`approve_`）。
//!
//! 邊界：真的起編好的執行檔，步驟表用 repo 裡正式的 `tables/lead.toml`，底下的用自己寫的小表，資料檔在暫存資料夾。
//! 什麼時候不收、互相等怎麼查、兩邊一起寫在 `engine_lead.rs`，這裡只看不收的怎麼印。
//! 移出本週沒有指令，直接用寫入的那層移；停在收尾、存壞的直接改暫存的資料檔。
//! 底下那件在等電腦或額度時怎麼印，要有人扮控制程式，在 `cli_job_inbox.rs`。
//! 保護不到：從真的 AI 裡下（用開發版的「當成誰」開關代替，認人那段見 `who_asks.rs`）。
#![allow(clippy::unwrap_used, clippy::expect_used)]

mod job_code;
mod store_common;

use foreman::store::writer::Writer;
use foreman::store::{Actor, JobId, Move, OpenChildren, Opened, Shelf};
use rusqlite::Connection;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};
use store_common::{clock, dump, move_to, new_child, open_writer, temp_dir, to_children};

const LEAD: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../../tables/lead.toml");

const LOOK: &str = r#"title = "看一眼"
name = "look"
format = 1

[[step]]
id = "look"
kind = "gate"
title = "先看一下"
"#;

/// 開著的格子後面一關，退回會再進開著的格子。
const AGAIN: &str = r#"title = "再來一批"
name = "again"
format = 12

[[step]]
id = "run"
kind = "children"
open = true

[[step]]
id = "look"
kind = "gate"
title = "看整體結果"
reject_to = "run"
"#;

/// 交接後停在收尾。
const WRAP: &str = r#"title = "收尾"
name = "wrap"
format = 7

[[step]]
id = "handoff"
kind = "ai"
prompt = "p/a.md"
gives = ["leftovers"]

[[step]]
id = "wrap-up"
kind = "gate"
title = "收尾"
ask = "wrap_up"
"#;

const AT_GATE: &str = "停在第 1 格 look「先看一下」等你：關卡";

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

    /// （結束碼, 標準輸出, 錯誤輸出）。控制程式開著時印的 `C1` 換回內部的數字，開著關著比同一句。
    fn run_as(&self, who: &str, args: &[&str]) -> (Option<i32>, String, String) {
        let o = (self.command(args).env("FOREMAN_TEST_AS", who))
            .output()
            .unwrap();
        let text = |b: Vec<u8>| {
            let text = String::from_utf8(b).unwrap();
            match self.db.exists() {
                true => job_code::with_ids(&text, &self.db),
                false => text,
            }
        };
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

    /// 在工作 `lead` 底下加一件，不看印什麼。
    fn under(&self, lead: JobId, table: &str, title: &str, more: &[&str]) {
        let lead = lead.to_string();
        let mut args = vec!["--under", &lead];
        args.extend(more);
        let (code, out, err) = self.new_as("person", table, title, &args);
        assert_eq!(code, Some(0), "{out}{err}");
    }

    fn table(&self, name: &str, text: &str) -> String {
        let path = self.dir.join(format!("{name}.toml"));
        std::fs::write(&path, text).unwrap();
        path.display().to_string()
    }

    /// `job show`，要結束碼 0。
    fn show(&self, job: JobId) -> String {
        let (code, out, err) = self.run_as("person", &["job", "show", &job.to_string()]);
        assert_eq!((code, err.as_str()), (Some(0), ""), "{out}");
        out
    }

    /// `job show` 裡「底下的工作」那行起的 `1 + kids` 行。
    fn family(&self, lead: JobId, kids: usize) -> Vec<String> {
        let out = self.show(lead);
        let lines = out.lines().skip_while(|l| !l.starts_with("底下的工作（"));
        lines.take(1 + kids).map(str::to_string).collect()
    }

    /// 單獨查這件，第一行「去處，」與「（第 N 版）」中間那段。
    fn alone(&self, job: JobId) -> String {
        let out = self.show(job);
        // 標題有換行時第一行會被切開，所以從整份找。
        let (_, rest) = out.split_once("」：").unwrap();
        let (_, rest) = rest.split_once('，').unwrap();
        rest.split_once("（第 ").unwrap().0.to_string()
    }

    fn shelve(&self, job: JobId, to: Shelf) {
        let w = Writer::open(&self.db, clock()).unwrap();
        move_to(&w.handle(), job, Move::To(to), Actor::Program).unwrap();
    }

    fn drop_it(&self, job: JobId, seen: &str) {
        let job = job.to_string();
        let args = ["job", "drop", &job, "--seen", seen, "--reason", "不做了"];
        let (code, out, err) = self.run_as("person", &args);
        assert_eq!(code, Some(0), "{out}{err}");
    }

    fn approve(&self, job: JobId, seen: &str) -> (Option<i32>, String) {
        let args = ["job", "approve", &job.to_string(), "--seen", seen];
        let (code, out, err) = self.run_as("person", &args);
        assert_eq!(err, "");
        (code, out)
    }

    /// 核准不收：印這一句、結束碼 1、資料檔不變。
    fn approve_refused(&self, seen: &str, want: &str) {
        let before = dump(&self.db);
        assert_eq!(self.approve(1, seen), (Some(1), format!("{want}\n")));
        assert_eq!(dump(&self.db), before);
    }

    /// 直接改工作存著的狀態。
    fn store_state(&self, job: JobId, sql: &str) {
        let conn = Connection::open(&self.db).unwrap();
        let sql = format!("UPDATE jobs SET state = {sql}, version = version + 1 WHERE id = ?1");
        assert_eq!(conn.execute(&sql, [job]).unwrap(), 1);
    }

    /// 直接改成停在收尾（交了清單的收尾要真的 AI 走過才到得了）。
    fn to_wrap_up(&self, job: JobId) {
        self.store_state(
            job,
            r#"json_set(state, '$.status',
             json('{"kind":"waiting_you","step":1,"run":2,"why":{"kind":"wrap_up"}}'))"#,
        );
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

impl Site {
    fn detach(&self, who: &str, job: &str, seen: &str) -> (Option<i32>, String, String) {
        let why = "這件跟這批無關";
        self.run_as(who, &["job", "detach", job, "--seen", seen, "--why", why])
    }

    /// 工作、歷史、要等誰三張表。控制程式開著時巡查會寫別張（備份提醒那類），整份比會紅。
    fn jobs_and_history(&self) -> Vec<String> {
        let conn = Connection::open(&self.db).unwrap();
        let sql = "SELECT json_array(id, version, state, parent_job) FROM jobs \
                   UNION ALL SELECT json_array(job_id, seq, note) FROM history \
                   UNION ALL SELECT json_array('等', job_id, waits_for) FROM job_waits ORDER BY 1";
        let mut rows = conn.prepare(sql).unwrap();
        let rows = rows.query_map([], |r| r.get(0)).unwrap();
        rows.collect::<Result<_, _>>().unwrap()
    }

    /// `add_three` 之後：工作裡的 AI 不收，本人拿出工作 2，編輯器裡的 AI 拿出工作 4，再拿一次不收。
    fn take_one_out(&self) {
        let before = self.jobs_and_history();
        let (code, out, err) = self.detach("job", "2", "1");
        assert_eq!((code, out.as_str()), (Some(2), ""));
        assert!(err.contains("不收：這是工作裡的 AI 下的指令"), "{err}");
        assert_eq!(self.jobs_and_history(), before);
        let ok = |out: &str| (Some(0), out.to_string(), String::new());
        assert_eq!(
            self.detach("person", "2", "1"),
            ok(
                "拿出來了：工作 2「先做」不在工作 1 底下了，接著自己走，現在停在第 1 格 look「先看一下」等你：關卡（第 2 版）\n"
            )
        );
        assert_eq!(
            self.detach("editor", "4", "1"),
            ok("拿出來了：工作 4「以後」不在工作 1 底下了，接著自己走，現在還沒開始（第 2 版）\n")
        );
        let lead = self.show(1);
        assert!(lead.contains("底下的工作（1 件"), "{lead}");
        let theirs = "底下的工作 2「先做」拿出去了：這件跟這批無關";
        assert!(lead.contains(theirs), "{lead}");
        let own = self.show(2);
        let note = "從工作 1「把基礎功能補齊」底下拿出來：這件跟這批無關";
        assert!(own.contains(note), "{own}");
        assert!(!own.contains("\n在工作 1"), "{own}");
        let again = "沒有照做：工作 2 拿不出來：它不在哪件工作底下；什麼都沒改\n";
        let refused = (Some(1), again.to_string(), String::new());
        assert_eq!(self.detach("person", "2", "2"), refused);
    }
}

impl Site {
    /// `job wait`，看到的版本照 `job show` 現在印的。
    fn wait(&self, who: &str, job: JobId, more: &[&str]) -> (Option<i32>, String, String) {
        let out = self.show(job);
        let (_, rest) = out.split_once("（第 ").unwrap();
        let seen = rest.split_once(' ').unwrap().0;
        let job = job.to_string();
        let mut args = vec!["job", "wait", &job, "--seen", seen];
        args.extend(["--why", "先做才有資料"]);
        args.extend(more);
        self.run_as(who, &args)
    }

    fn wait_ok(&self, who: &str, job: JobId, more: &[&str], want: &str) {
        let got = self.wait(who, job, more);
        assert_eq!(got, (Some(0), format!("改好了：{want}\n"), String::new()));
    }

    /// 不收：印這一句、結束碼 1、什麼都沒寫。
    fn wait_no(&self, who: &str, job: JobId, more: &[&str], why: &str) {
        let before = self.jobs_and_history();
        let want = format!("沒有照做：工作 {job} 的先後不能這樣改：{why}；什麼都沒改\n");
        assert_eq!(self.wait(who, job, more), (Some(1), want, String::new()));
        assert_eq!(self.jobs_and_history(), before);
    }

    /// `add_three` 之後：工作 3 本來等 2，改等 5；5 被放棄之後，編輯器裡的 AI 不能改成什麼都不等，本人可以。
    /// `patrolled`：有控制程式在巡查，5 放棄之後 3 會停下。
    fn change_the_order(&self, patrolled: bool) {
        self.under(1, &self.look(), "再一件", &["--now"]);
        let before = self.jobs_and_history();
        let (code, out, err) = self.wait("job", 3, &["--after", "5"]);
        assert_eq!((code, out.as_str()), (Some(2), ""));
        assert!(err.contains("不收：這是工作裡的 AI 下的指令"), "{err}");
        assert_eq!(self.jobs_and_history(), before);

        self.wait_ok(
            "editor",
            3,
            &["--after", "5", "--not-after", "2"],
            "工作 3「後做」開始前要等：工作 5（還沒做完）（第 2 版）",
        );
        let changed = "改了先後，多等工作 5、不等工作 2：先做才有資料";
        let own = self.show(3);
        assert!(own.contains(&format!("指令  {changed}")), "{own}");
        let lead = self.show(1);
        assert!(
            lead.contains(&format!("底下的工作 3「後做」{changed}")),
            "{lead}"
        );

        let db = self.db.display();
        let start = |v| {
            format!(
                "，但它不在本週，還不會往下走；要它動先 foreman job start 4 --seen {v} --db {db}"
            )
        };
        let now = "工作 4「以後」開始前要等：工作 3（還沒做完）（第 2 版）";
        self.wait_ok(
            "person",
            4,
            &["--after", "3"],
            &format!("{now}{}", start(2)),
        );
        self.wait_no(
            "person",
            3,
            &["--after", "4"],
            "會互相等，永遠不會開始：工作 3 要等工作 4 做完 → 工作 4 要等工作 3 做完",
        );
        // 沒等過被放棄的，編輯器裡的 AI 全拿掉照收。
        let now = "工作 4「以後」開始前不用等別件（第 3 版）";
        self.wait_ok(
            "editor",
            4,
            &["--not-after", "3"],
            &format!("{now}{}", start(3)),
        );

        self.drop_it(5, "1");
        if patrolled {
            let until = Instant::now() + Duration::from_secs(20);
            while !self.show(3).contains("停下等你：要等的工作有 1 件被取消") {
                assert!(Instant::now() < until, "{}", self.show(3));
                std::thread::sleep(Duration::from_millis(50));
            }
            let how = format!(
                "\n改等別件：foreman job wait 3 --seen 3 --after <編號> --not-after 5 --why \"理由\" --db {db}\n"
            );
            assert!(self.show(3).contains(&how), "{}", self.show(3));
            // 5 結束了，統籌那件會叫一次 AI（假的，交不出備忘）：等它看完，不然下面比前後兩份時中間會多出叫醒的紀錄。
            while !self.show(1).contains("這次沒看成（第 1 次）") {
                assert!(Instant::now() < until, "{}", self.show(1));
                std::thread::sleep(Duration::from_millis(50));
            }
        }
        self.wait_no(
            "editor",
            3,
            &["--not-after", "5"],
            "等過的工作被放棄了，至少要留一件還沒做完的；要讓它現在就開始，請使用者本人來下",
        );
        let (code, out, err) = self.wait("person", 3, &["--not-after", "5"]);
        assert_eq!((code, err.as_str()), (Some(0), ""), "{out}");
        assert!(
            out.starts_with("改好了：工作 3「後做」開始前不用等別件（第 "),
            "{out}"
        );
    }
}

impl Site {
    fn attach(
        &self,
        who: &str,
        job: &str,
        under: &str,
        seen: &str,
    ) -> (Option<i32>, String, String) {
        let why = "跟首頁改版是同一件事";
        let args = [
            "job", "attach", job, "--under", under, "--seen", seen, "--why", why,
        ];
        self.run_as(who, &args)
    }

    /// 工作 1 是統籌；2、3 先開好，4 是後開的另一件統籌，把 2、3 收到 4 底下，3 由編輯器裡的 AI 收。
    fn put_two_in(&self) {
        let look = self.look();
        for (title, more) in [("先看", &["--now"][..]), ("以後", &[])] {
            assert_eq!(self.new_as("person", &look, title, more).0, Some(0));
        }
        assert_eq!(
            self.new_as("person", LEAD, "首頁改版", &["--now"]).0,
            Some(0)
        );
        let before = self.jobs_and_history();
        let (code, out, err) = self.attach("job", "2", "4", "1");
        assert_eq!((code, out.as_str()), (Some(2), ""));
        assert!(err.contains("不收：這是工作裡的 AI 下的指令"), "{err}");
        assert_eq!(self.jobs_and_history(), before);

        let ok = |out: &str| (Some(0), out.to_string(), String::new());
        let two = "收進去了：工作 2「先看」在工作 4「首頁改版」底下了，照樣接著做，現在停在第 1 格 look「先看一下」等你：關卡（第 2 版）\n";
        assert_eq!(self.attach("person", "2", "4", "1"), ok(two));
        let three = "收進去了：工作 3「以後」在工作 4「首頁改版」底下了，照樣接著做，現在還沒開始（第 2 版）\n";
        assert_eq!(self.attach("editor", "3", "4", "1"), ok(three));

        let own = self.show(2);
        let note = "指令  收到工作 4「首頁改版」底下：跟首頁改版是同一件事";
        assert!(own.contains(note), "{own}");
        assert!(own.contains("\n在工作 4「首頁改版」底下"), "{own}");
        let lead = self.show(4);
        assert!(lead.contains("底下的工作（2 件"), "{lead}");
        for theirs in [
            "指令  把工作 2「先看」收到底下：跟首頁改版是同一件事",
            "指令  編輯器裡的 AI 把工作 3「以後」收到底下：跟首頁改版是同一件事",
        ] {
            assert!(lead.contains(theirs), "{lead}");
        }

        let before = self.jobs_and_history();
        let no = |why: &str| {
            let out = format!("沒有照做：工作 2 收不進去：{why}；什麼都沒改\n");
            (Some(1), out, String::new())
        };
        let first = "它已經在工作 4 底下，先拿出來（foreman job detach 2）";
        assert_eq!(self.attach("person", "2", "1", "2"), no(first));
        assert_eq!(self.jobs_and_history(), before);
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

/// 登記過主線：沒寫的跟著統籌那件，印的講得出是跟著誰；統籌那件沒有主線才看專案。
#[test]
fn one_under_a_lead_says_whose_mainline_it_took() {
    let s = site("line");
    let set = |args: &[&str]| {
        let (code, out, err) = s.run_as("person", &[&["mainline", "set"], args].concat());
        assert_eq!(code, Some(0), "{out}{err}");
    };
    set(&["書店線", "--old", "P1=舊書店線"]);
    set(&["工具線", "--project", "foreman"]);
    // 登記時統籌那件（專案 foreman、主線空白）被補上了；繞過程式弄回空白，看「統籌那件沒有主線才看專案」。
    let sql = "UPDATE jobs SET stream = NULL, version = version + 1 WHERE id = 1";
    Connection::open(&s.db).unwrap().execute(sql, []).unwrap();
    let look = s.look();
    let new = |more: &[&str]| {
        let args = [&["--under", "1"], more].concat();
        let (code, out, err) = s.new_as("person", &look, "一件", &args);
        assert_eq!(code, Some(0), "{out}{err}");
        out
    };
    let out = new(&[]);
    let by_project = "在工作 1 底下，主線 工具線（照專案帶的），";
    assert!(out.contains(by_project), "{out}");
    let conn = Connection::open(&s.db).unwrap();
    // 統籌那件寫的是舊名字也一樣是跟著它。
    for said in ["書店線", "舊書店線"] {
        let sql = "UPDATE jobs SET stream = ?1, version = version + 1 WHERE id = 1";
        assert_eq!(conn.execute(sql, [said]).unwrap(), 1);
        let out = new(&[]);
        assert!(
            out.contains("，主線 書店線（跟著統籌那件），"),
            "{said}：{out}"
        );
    }
    let out = new(&["--stream", "工具線"]);
    assert!(out.contains("，主線 工具線，"), "{out}");
}

/// 控制程式開著時交給它寫，印的一字不差；認人、不收的也一樣。
#[test]
fn it_reads_the_same_while_the_daemon_runs() {
    let s = site("up");
    let _daemon = daemon(&s);
    s.add_three();
    s.take_one_out();
    let said = std::fs::read_to_string(s.dir.join("run.out")).unwrap();
    for what in ["指令：開工作", "指令：從統籌底下拿出來"] {
        assert!(said.contains(what), "沒有經過控制程式：{said}");
    }
}

#[test]
fn one_is_taken_out_from_the_command_line() {
    let s = site("out");
    s.add_three();
    s.take_one_out();
}

#[test]
fn attach_puts_open_ones_under_a_lead() {
    site("in").put_two_in();
}

/// 認出編輯器裡的 AI 的那一欄，自己寫與交給控制程式寫各帶一次；少帶一頭，這支或上面那支會紅。
#[test]
fn attach_reads_the_same_while_the_daemon_runs() {
    let s = site("in-up");
    let _daemon = daemon(&s);
    s.put_two_in();
    let said = std::fs::read_to_string(s.dir.join("run.out")).unwrap();
    assert!(
        said.contains("指令：收到統籌底下"),
        "沒有經過控制程式：{said}"
    );
}

#[test]
fn attach_wants_a_lead_and_a_reason() {
    let s = site("in-args");
    for (more, want) in [
        (&["--why", "x"][..], "job attach 要給 --under"),
        (
            &["--under", "0", "--why", "x"],
            "--under 要接工作編號（C1004 這種或正整數），收到「0」",
        ),
        (&["--under", "1"], "job attach 要給 --why"),
    ] {
        let mut args = vec!["job", "attach", "1", "--seen", "1"];
        args.extend(more);
        let (code, _, err) = s.run_as("person", &args);
        assert_eq!(code, Some(2), "{err}");
        assert!(err.contains(want), "{err}");
    }
}

#[test]
fn wait_changes_the_order_from_the_command_line() {
    let s = site("wt");
    s.add_three();
    s.change_the_order(false);
}

/// 認出編輯器裡的 AI 的那一欄，自己寫與交給控制程式寫各帶一次；少帶一頭，這支或上面那支會紅。
#[test]
fn wait_reads_the_same_while_the_daemon_runs() {
    let s = site("wt-up");
    let _daemon = daemon(&s);
    s.add_three();
    s.change_the_order(true);
    let said = std::fs::read_to_string(s.dir.join("run.out")).unwrap();
    assert!(said.contains("指令：改要等誰"), "沒有經過控制程式：{said}");
}

/// 停下時教人怎麼改；步驟表改版的工作先後改不了，不教。
#[test]
fn wait_is_suggested_only_where_it_works() {
    let s = site("wt-hint");
    let upgrade = LOOK.replace("name = \"look\"", "name = \"upgrade\"");
    let tables = [(s.look(), true), (s.table("upgrade", &upgrade), false)];
    for (job, (table, told)) in (2..).zip(tables) {
        s.under(1, &table, "排著", &["--now"]);
        s.store_state(
            job,
            r#"json_set(state, '$.status',
             json('{"kind":"waiting_you","step":0,"run":2,"why":{"kind":"after_cancelled","count":1}}'))"#,
        );
        // 有要等的才會印那一段。
        let conn = Connection::open(&s.db).unwrap();
        let sql = "INSERT INTO job_waits (job_id, waits_for) VALUES (?1, 1)";
        conn.execute(sql, [job]).unwrap();
        let out = s.show(job);
        assert!(out.contains("要等的工作有 1 件被取消"), "{out}");
        assert_eq!(out.contains("\n改等別件："), told, "{out}");
    }
}

#[test]
fn wait_wants_a_change_and_a_reason() {
    let s = site("wt-args");
    let args = |more: &[&str]| {
        let mut all = vec!["job", "wait", "1", "--seen", "1"];
        all.extend(more);
        let (code, _, err) = s.run_as("person", &all);
        assert_eq!(code, Some(2), "{err}");
        err
    };
    for (more, want) in [
        (&["--why", "x"][..], "job wait 至少要給一個 --after"),
        (&["--after", "2"], "job wait 要給 --why"),
        (&["--after", "2", "--why", " "], "job wait 要給 --why"),
        (
            &["--not-after", "0", "--why", "x"],
            "--not-after 要接工作編號（C1004 這種或正整數），收到「0」",
        ),
    ] {
        let err = args(more);
        assert!(err.contains(want), "{err}");
    }
}

/// 在這個場地起控制程式，等指令通道開好。
fn daemon(s: &Site) -> Daemon {
    let out = s.dir.join("run.out");
    let mut cmd = s.command(&["run", "--web-port", "0", "--every", "100"]);
    cmd.arg("--ledger")
        .arg(s.dir.join("ledger"))
        .arg("--tables")
        .arg(&s.dir)
        // 放棄的那件會在背景開補答、自己往下走；這裡要比「什麼都沒寫」，也要比開著關著一樣。
        .env("FOREMAN_TEST_NO_ASK", "1")
        .stdout(Stdio::from(std::fs::File::create(&out).unwrap()))
        .stderr(Stdio::null());
    let daemon = Daemon(cmd.spawn().unwrap());
    let said = |what: &str| std::fs::read_to_string(&out).is_ok_and(|t| t.contains(what));
    let until = Instant::now() + Duration::from_secs(20);
    while !said("指令通道：") {
        assert!(Instant::now() < until, "控制程式沒開起來");
        std::thread::sleep(Duration::from_millis(50));
    }
    daemon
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
            "--under 要接工作編號（C1004 這種或正整數），收到「0」",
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

#[test]
fn show_says_how_to_add_when_nothing_is_under_it() {
    let s = site("s-none");
    let want = format!(
        "\n底下還沒有工作。要加：foreman job new <步驟表> --project <專案> --title \"<標題>\" --under 1 --now --db {}\n",
        s.db.display()
    );
    let out = s.show(1);
    assert!(out.contains(&want), "{out}");
}

/// 結束的也列、不算在「還沒結束」裡；標題有換行仍是一行；每件跟單獨查那件寫的一樣。
#[test]
fn show_lists_everything_under_it() {
    let s = site("s-all");
    let look = s.look();
    s.under(1, &look, "先做", &["--now"]);
    s.under(1, &look, "後\n做", &["--after", "2", "--now"]);
    s.under(1, &look, "不做的", &["--now"]);
    s.drop_it(4, "1");
    assert_eq!(
        s.family(1, 3),
        [
            "底下的工作（3 件，還沒結束 2 件）：".to_string(),
            format!("   2  {AT_GATE} · 先做"),
            "   3  按過開始、在等 · 後 做".to_string(),
            "   4  取消了 · 不做的".to_string(),
        ]
    );
    for (job, at) in [(2, AT_GATE), (3, "按過開始、在等"), (4, "取消了")] {
        assert_eq!(s.alone(job), at);
    }
}

/// 只剩收尾的算結束：列得出來，不算沒結束，也不擋核准。
#[test]
fn show_counts_one_with_only_leftovers_as_finished() {
    let s = site("s-wrap");
    std::fs::create_dir_all(s.dir.join("p")).unwrap();
    std::fs::write(s.dir.join("p/a.md"), "交接\n").unwrap();
    s.under(1, &s.table("wrap", WRAP), "收尾中", &["--now"]);
    s.to_wrap_up(2);
    let at = s.alone(2);
    assert!(at.starts_with("程式已合併，"), "{at}");
    assert_eq!(
        s.family(1, 1),
        [
            "底下的工作（1 件，還沒結束 0 件）：".to_string(),
            format!("   2  {at} · 收尾中"),
        ]
    );
    let (code, out) = s.approve(1, "2");
    assert_eq!(code, Some(0), "{out}");
}

/// 一件讀不出來不連累別件，結束碼照舊 0。
#[test]
fn show_still_lists_the_rest_when_one_cannot_be_read() {
    let s = site("s-bad");
    let look = s.look();
    s.under(1, &look, "存壞的", &["--now"]);
    s.under(1, &look, "好的", &["--now"]);
    s.store_state(2, "'{}'");
    let got = s.family(1, 2);
    assert!(got[0].starts_with("底下的工作（2 件，"), "{got:?}");
    assert!(got[1].starts_with("   2  讀不出來："), "{got:?}");
    assert!(got[1].ends_with(" · 存壞的"), "{got:?}");
    assert_eq!(got[2], format!("   3  {AT_GATE} · 好的"));
}

/// 被擱著的前面寫放在哪，本週的不寫。
#[test]
fn show_says_where_one_not_in_this_week_is() {
    let s = site("s-place");
    let look = s.look();
    s.under(1, &look, "本週的", &["--now"]);
    s.under(1, &look, "以後的", &["--now"]);
    s.under(1, &look, "暫停的", &["--now"]);
    s.under(1, &look, "沒決定的", &[]);
    s.shelve(3, Shelf::Later);
    s.shelve(4, Shelf::Paused);
    assert_eq!(
        s.family(1, 4),
        [
            "底下的工作（4 件，還沒結束 4 件）：".to_string(),
            format!("   2  {AT_GATE} · 本週的"),
            format!("   3  以後，{AT_GATE} · 以後的"),
            format!("   4  暫停，{AT_GATE} · 暫停的"),
            "   5  還沒決定哪週做，還沒開始 · 沒決定的".to_string(),
        ]
    );
}

/// 退回後再進開著的格子是新的一批，上一批不列。
#[test]
fn show_lists_only_the_current_batch() {
    let s = site("s-again");
    let (code, out, _) = s.new_as("person", &s.table("again", AGAIN), "兩批", &["--now"]);
    assert_eq!(code, Some(0), "{out}");
    s.under(2, &s.look(), "第一批", &["--now"]);
    assert_eq!(s.family(2, 1).len(), 2);
    s.drop_it(3, "1");
    let (code, out) = s.approve(2, "2");
    assert_eq!(code, Some(0), "{out}");
    assert!(!s.show(2).contains("底下的工作（"), "離開那一格就不列");
    let args = ["job", "reject", "2", "--seen", "3", "--note", "再來"];
    let (code, out, err) = s.run_as("person", &args);
    assert_eq!(code, Some(0), "{out}{err}");
    let out = s.show(2);
    assert!(out.contains("\n底下還沒有工作。要加："), "{out}");
}

/// 底下那件多一行寫在誰底下；統籌工作自己沒有。
#[test]
fn show_says_which_job_it_is_under() {
    let s = site("s-up");
    s.under(1, &s.look(), "底下的", &["--now"]);
    let out = s.show(2);
    assert_eq!(
        out.lines().nth(2),
        Some("在工作 1「把基礎功能補齊」底下"),
        "{out}"
    );
    assert!(!s.show(1).contains("\n在工作 "));
    // 上面那件的標題有換行，仍是一行。
    s.under(1, LEAD, "底下的\n統籌", &["--now"]);
    s.under(3, &s.look(), "再下一層", &["--now"]);
    let out = s.show(4);
    assert_eq!(
        out.lines().nth(2),
        Some("在工作 3「底下的 統籌」底下"),
        "{out}"
    );
}

/// 照清單一次開完的：底下每件也寫在誰底下，上面那件照舊不列。
#[test]
fn show_says_it_for_a_listed_batch_too_but_does_not_list_it() {
    let dir = temp_dir("cl-s-batch");
    let w = open_writer(&dir);
    let db = dir.join("foreman.db");
    let (parent, run, effect) = to_children(&w.handle(), &db, "大工作");
    let children = vec![new_child("子一"), new_child("子二")];
    let opened = (w.handle())
        .open_children(OpenChildren {
            effect,
            parent,
            run,
            children,
        })
        .unwrap();
    drop(w);
    let s = Site { dir, db };
    let Opened::Opened(kids) = opened else {
        panic!("{opened:?}");
    };
    assert_eq!(kids.len(), 2);
    for kid in kids {
        let out = s.show(kid);
        let want = format!("\n在工作 {parent}「大工作」底下\n");
        assert!(out.contains(&want), "{out}");
    }
    let out = s.show(parent);
    assert!(
        !out.contains("底下的工作（") && !out.contains("底下還沒有工作"),
        "{out}"
    );
}

/// 有沒結束的寫出是哪幾件；它自己又不在本週時，仍先講這個。退回照舊。
#[test]
fn approve_says_which_ones_are_not_finished() {
    let s = site("a-left");
    let look = s.look();
    for title in ["一", "二", "三"] {
        s.under(1, &look, title, &["--now"]);
    }
    s.drop_it(3, "1");
    let want = |v: i64| {
        format!("沒有照做：工作 1 底下還有 2 件沒結束（2、4），都結束才能核准（第 {v} 版）")
    };
    s.approve_refused("4", &want(4));
    let args = ["job", "reject", "1", "--seen", "4", "--note", "不好"];
    let (code, out, _) = s.run_as("person", &args);
    assert_eq!(code, Some(1));
    assert_eq!(
        out,
        "沒有照做：工作 1 現在第 1 格 run 管著底下的工作，不收退回（第 4 版）\n"
    );
    s.shelve(1, Shelf::Later);
    s.approve_refused("5", &want(5));
    // README 抄的那句要跟真輸出一樣（編號不比）。
    let readme = concat!(env!("CARGO_MANIFEST_DIR"), "/../../README.md");
    let readme = std::fs::read_to_string(readme).unwrap();
    for part in ["件沒結束（", "），都結束才能核准（第 "] {
        assert!(want(4).contains(part) && readme.contains(part), "{part}");
    }
}

/// 都結束了、但它自己沒在走：寫先按開始，照印的做完就收。
#[test]
fn approve_says_to_start_it_first() {
    let s = site("a-start");
    let db = s.db.display().to_string();
    let want = |why: &str, v: i64| {
        format!(
            "沒有照做：工作 1 {why}，不收核准；先 foreman job start 1 --seen {v} --db {db}，再照它印的版本號核准"
        )
    };
    s.shelve(1, Shelf::Later);
    s.approve_refused("2", &want("不在本週", 2));
    s.shelve(1, Shelf::ThisWeek);
    s.approve_refused("3", &want("還沒按開始", 3));
    let (code, out, _) = s.run_as("person", &["job", "start", "1", "--seen", "3"]);
    assert_eq!(code, Some(0), "{out}");
    assert!(out.contains("（第 4 版）"), "{out}");
    let (code, out) = s.approve(1, "4");
    assert_eq!(code, Some(0), "{out}");
}
