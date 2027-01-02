//! `foreman job new／start／approve／reject／drop／show／list` 整支跑起來：印什麼、結束碼是幾、資料檔裡變成什麼。
//!
//! 邊界：真的起編好的執行檔，表用 repo 裡的 `examples/tables/demo-gates.toml`。每次起執行檔都把
//! `HOME`、`XDG_DATA_HOME` 指到這支測試自己的暫存資料夾，碰不到使用者真的資料檔。
//! 「有人在寫」那支由測試行程自己開寫入的那一支掛著鎖，執行檔是另一個行程。
//! 舊結構的資料檔用 `tests/fixtures/db/v001.sql` 造。
//! 保護不到：「幾分鐘前」這類時間字（執行檔用真的時鐘，這裡只看得到「剛剛」；邊界在 `job_text.rs`）；
//! 兩筆寫入中間第二筆失敗的那句話（要讓資料檔在兩筆之間壞掉才碰得到）。
#![allow(clippy::unwrap_used, clippy::expect_used)]

mod store_common;
mod web_store;

use foreman::store::read::Reader;
use foreman::store::schema::{MIGRATIONS, latest, migrate, version};
use foreman::store::writer::{Handle, Writer};
use foreman::store::{Actor, Edit, EditAct, Move, MoveAct, Shelf, Words};
use foreman_core::place::Place;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use store_common::{clock, readable, temp_dir};

struct Out {
    code: Option<i32>,
    out: String,
    err: String,
}

impl Out {
    fn first(&self) -> &str {
        self.out.lines().next().unwrap_or("")
    }
    fn first_err(&self) -> &str {
        self.err.lines().next().unwrap_or("")
    }
}

/// 開寫入那一支、做完放掉。
fn with_writer<T>(db: &Path, f: impl FnOnce(&Handle) -> T) -> T {
    let w = Writer::open(db, clock()).unwrap();
    f(&w.handle())
}

/// 起執行檔；`HOME` 指到 `home`、`XDG_DATA_HOME` 照 `xdg` 設（`None` 是不設）。
fn run_env(home: &Path, xdg: Option<&str>, args: &[&str]) -> Out {
    run_as(home, xdg, args, None)
}

/// 同 `run_env`，`who` 給了就照它設開發版的「當成誰」開關（`person`、`editor`、`job`）。
fn run_as(home: &Path, xdg: Option<&str>, args: &[&str], who: Option<&str>) -> Out {
    let mut cmd = Command::new(env!("CARGO_BIN_EXE_foreman"));
    cmd.args(args).env("HOME", home).env_remove("XDG_DATA_HOME");
    if let Some(who) = who {
        cmd.env("FOREMAN_TEST_AS", who);
    }
    if let Some(x) = xdg {
        cmd.env("XDG_DATA_HOME", x);
    }
    cmd.stdout(Stdio::piped()).stderr(Stdio::piped());
    let o = cmd.spawn().unwrap().wait_with_output().unwrap();
    Out {
        code: o.status.code(),
        out: String::from_utf8(o.stdout).unwrap(),
        err: String::from_utf8(o.stderr).unwrap(),
    }
}

/// 一支測試的場地：暫存資料夾當 HOME 與 XDG_DATA_HOME，資料檔一律用 `--db` 指到 `db`。
struct Site {
    dir: PathBuf,
    db: PathBuf,
}

fn site(test: &str) -> Site {
    let dir = temp_dir(&format!("cli-job-{test}"));
    let db = dir.join("data/foreman.db");
    Site { dir, db }
}

impl Site {
    fn run(&self, args: &[&str]) -> Out {
        let mut all: Vec<&str> = args.to_vec();
        all.extend(["--db", self.db.to_str().unwrap()]);
        run_env(&self.dir, Some(self.dir.to_str().unwrap()), &all)
    }

    fn run_by(&self, who: &str, args: &[&str]) -> Out {
        let mut all: Vec<&str> = args.to_vec();
        all.extend(["--db", self.db.to_str().unwrap()]);
        run_as(&self.dir, Some(self.dir.to_str().unwrap()), &all, Some(who))
    }

    fn new_demo(&self, title: &str, extra: bool) -> Out {
        let given = format!("extra={extra}");
        self.run(&[
            "job",
            "new",
            demo().to_str().unwrap(),
            "--project",
            "foreman",
            "--title",
            title,
            "--given",
            &given,
        ])
    }
}

fn demo() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples/tables/demo-gates.toml")
}

#[test]
fn new_then_show_lists_who_opened_it_and_prints_the_start_command() {
    let p = site("new-show");
    let o = p.new_demo("試走一件", false);
    assert_eq!(o.code, Some(0), "{}{}", o.out, o.err);
    assert!(
        o.first()
            .starts_with("開好了：工作 1「試走一件」，還沒決定哪週做、還沒開始（第 1 版）"),
        "{}",
        o.out
    );
    let o = p.run(&["job", "show", "1"]);
    assert_eq!(o.code, Some(0), "{}{}", o.out, o.err);
    assert_eq!(
        o.first(),
        "工作 1「試走一件」：還沒決定哪週做，還沒開始（第 1 版）"
    );
    assert!(
        o.out.contains("開工作時給的資料：extra = false"),
        "{}",
        o.out
    );
    assert!(!o.out.contains("歷史：還沒有"), "{}", o.out);
    assert!(
        o.out
            .contains("歷史（誰按的：指令／網頁／程式）：\n   1  剛剛  指令  開了\n"),
        "沒開始的工作歷史第一筆就是開了：{}",
        o.out
    );
    assert!(
        o.out.contains("foreman job start 1 --seen 1 --db "),
        "沒按過開始要印照抄的指令，而且帶 --db：{}",
        o.out
    );
}

#[test]
fn start_moves_to_this_week_and_stops_at_the_first_gate_all_by_the_cli() {
    for extra in [false, true] {
        let p = site(&format!("start-{extra}"));
        assert_eq!(p.new_demo("試走一件", extra).code, Some(0));
        let o = p.run(&["job", "start", "1", "--seen", "1"]);
        assert_eq!(o.code, Some(0), "{}{}", o.out, o.err);
        assert_eq!(
            o.first(),
            "開始了：工作 1 移到本週，現在停在第 1 格 look「先看一下」等你：關卡（第 3 版）"
        );

        let o = p.run(&["job", "show", "1"]);
        assert_eq!(o.code, Some(0), "{}{}", o.out, o.err);
        assert_eq!(
            o.first(),
            "工作 1「試走一件」：本週，停在第 1 格 look「先看一下」等你：關卡（第 3 版）"
        );
        assert!(o.out.contains(&format!("extra = {extra}")), "{}", o.out);
        let history: Vec<&str> = o
            .out
            .lines()
            .skip_while(|l| !l.starts_with("歷史"))
            .skip(1)
            .collect();
        let notes: Vec<&str> = history
            .iter()
            .map(|l| l.split("  ").last().unwrap())
            .collect();
        assert_eq!(
            notes,
            [
                "開了",
                "移到本週",
                "按了開始",
                "開始走",
                "第 1 格 look 停下等你：關卡"
            ],
            "{}",
            o.out
        );
        assert!(
            history.iter().all(|l| l.contains("  指令  ")),
            "每筆的「誰」都要是指令：{}",
            o.out
        );
        assert!(!o.out.contains("要它動"), "已經開始了不該再叫人按開始");

        // 資料檔裡也是：本週、按過開始、歷史都記成 cli。
        let r = Reader::open(&p.db).unwrap();
        let row = readable(r.job(1).unwrap().unwrap()).row;
        assert_eq!(
            (row.place, row.started, row.version),
            (Place::ThisWeek, true, 3)
        );
        let actors: Vec<String> = r.history(1).unwrap().into_iter().map(|h| h.actor).collect();
        assert_eq!(actors, ["cli"; 5]);
    }
}

#[test]
fn start_twice_says_already_started() {
    let p = site("twice");
    p.new_demo("t", false);
    assert_eq!(p.run(&["job", "start", "1", "--seen", "1"]).code, Some(0));
    let o = p.run(&["job", "start", "1", "--seen", "3"]);
    assert_eq!(o.code, Some(1), "{}{}", o.out, o.err);
    assert_eq!(o.first(), "沒有照做：工作 1 已經開始了（第 3 版）");
}

#[test]
fn start_already_in_this_week_only_presses_start() {
    let p = site("in-week");
    p.new_demo("t", false);
    with_writer(&p.db, |h| {
        let mv = Move::To(Shelf::ThisWeek);
        let act = MoveAct {
            job: 1,
            mv,
            actor: Actor::Cli { seen: 1 },
            grasp: None,
        };
        h.move_job(act).unwrap();
    });
    let o = p.run(&["job", "start", "1", "--seen", "2"]);
    assert_eq!(o.code, Some(0), "{}{}", o.out, o.err);
    assert_eq!(
        o.first(),
        "開始了：工作 1 現在停在第 1 格 look「先看一下」等你：關卡（第 3 版）"
    );
}

#[test]
fn start_with_an_old_version_is_stale_and_writes_nothing() {
    let p = site("stale");
    p.new_demo("t", false);
    // 在他看過第 1 版之後，工作被別的地方改了。
    with_writer(&p.db, |h| {
        let act = MoveAct {
            job: 1,
            mv: Move::To(Shelf::Later),
            actor: Actor::Program,
            grasp: None,
        };
        assert_eq!(h.move_job(act).unwrap().version, 2);
    });
    let o = p.run(&["job", "start", "1", "--seen", "1"]);
    assert_eq!(o.code, Some(1), "{}{}", o.out, o.err);
    assert!(
        o.first().starts_with(
            "沒有照做：工作 1 現在是第 2 版，你帶的是第 1 版，你看到的已經是舊的；先 foreman job show 1 --db "
        ),
        "{}",
        o.out
    );
    let row = readable(Reader::open(&p.db).unwrap().job(1).unwrap().unwrap()).row;
    assert_eq!(
        (row.version, row.place, row.started),
        (2, Place::Later, false)
    );
}

#[test]
fn someone_writing_blocks_new_and_start_with_3_but_show_still_reads() {
    let p = site("locked");
    p.new_demo("t", false);
    // 這支刻意拿著鎖起子行程，不走 with_writer（它做完就放）；放掉之後只用唯讀的連線查。
    let w = Writer::open(&p.db, clock()).unwrap();
    let o = p.new_demo("u", false);
    assert_eq!(o.code, Some(3), "{}{}", o.out, o.err);
    assert!(
        o.first_err()
            .starts_with("有人在寫這個資料檔，這次沒寫；等它結束再試"),
        "{}",
        o.err
    );
    for args in [
        &["job", "start", "1", "--seen", "1"][..],
        &["job", "drop", "1", "--seen", "1", "--reason", "不做了"],
    ] {
        let o = p.run(args);
        assert_eq!(o.code, Some(3), "{args:?}：{}{}", o.out, o.err);
        assert!(o.first_err().starts_with("有人在寫這個資料檔"), "{}", o.err);
    }
    let o = p.run(&["job", "show", "1"]);
    assert_eq!(o.code, Some(0), "{}{}", o.out, o.err);
    drop(w);
    let row = readable(Reader::open(&p.db).unwrap().job(1).unwrap().unwrap()).row;
    assert_eq!(row.version, 1, "被擋下的 start、drop 不能寫進去");
    assert!(Reader::open(&p.db).unwrap().job(2).unwrap().is_none());
}

#[test]
fn missing_db_show_and_start_say_job_missing_and_create_nothing() {
    let p = site("no-db");
    for args in [
        &["job", "show", "1"][..],
        &["job", "start", "1", "--seen", "1"],
        &["job", "drop", "1", "--seen", "1", "--reason", "不做了"],
    ] {
        let o = p.run(args);
        assert_eq!(o.code, Some(1), "{args:?}：{}{}", o.out, o.err);
        assert_eq!(o.first(), "沒有照做：工作 1 不存在（資料檔還沒建）");
    }
    assert!(!p.db.exists(), "讀的指令不該建資料檔");
    p.new_demo("t", false);
    let o = p.run(&["job", "show", "2"]);
    assert_eq!((o.code, o.first()), (Some(1), "沒有照做：工作 2 不存在"));
}

/// 改既有工作、不先讀的四個指令：`--db` 打錯路徑不建出空檔，說路徑可能打錯、結束碼 2。
/// 會開新資料檔的三個（`job new`、`table publish`、`project set`）照舊建。拿掉 `Door::open_existing` 的檢查這支紅。
#[test]
fn mistyped_db_is_not_created_by_switch_and_upgrade_but_new_still_creates_it() {
    let p = site("typo-db");
    for args in [
        &[
            "job", "switch", "1", "--seen", "1", "--to", "2", "--why", "換",
        ][..],
        &["job", "switch-back", "1", "--seen", "1", "--why", "換回"],
        &["upgrade", "pick", "1", "2", "a", "--seen", "1"],
        &["upgrade", "undo", "1", "2", "--seen", "1", "--why", "換回"],
    ] {
        let o = p.run(args);
        assert_eq!(o.code, Some(2), "{args:?}：{}{}", o.out, o.err);
        assert_eq!(
            o.first_err(),
            format!(
                "出錯：資料檔不在：{}；路徑打錯了嗎？第一次用先 foreman job new",
                p.db.display()
            ),
            "{args:?}"
        );
        assert!(!p.db.exists(), "{args:?} 建出了空的資料檔");
        assert!(!p.db.parent().unwrap().exists(), "{args:?} 建出了資料夾");
    }
    let o = p.run(&[
        "table",
        "publish",
        demo().to_str().unwrap(),
        "--why",
        "第一版",
    ]);
    assert_eq!(o.code, Some(0), "{}{}", o.out, o.err);
    assert!(p.db.exists(), "table publish 要建資料檔");

    let q = site("typo-db-new");
    assert_eq!(q.new_demo("t", false).code, Some(0));
    assert!(q.db.exists(), "job new 要建資料檔");

    let r = site("typo-db-project");
    let repo = r.dir.join("repo");
    std::fs::create_dir_all(&repo).unwrap();
    for args in [
        &["init", "-q", "-b", "main"][..],
        &[
            "-c",
            "user.name=t",
            "-c",
            "user.email=t@t",
            "commit",
            "-q",
            "--allow-empty",
            "-m",
            "空",
        ],
    ] {
        let git = Command::new("git")
            .args(args)
            .current_dir(&repo)
            .status()
            .unwrap();
        assert!(git.success(), "git {args:?}");
    }
    let o = r.run(&[
        "project",
        "set",
        "demo",
        "--path",
        repo.to_str().unwrap(),
        "--local",
        "--branch",
        "main",
    ]);
    assert_eq!(o.code, Some(0), "{}{}", o.out, o.err);
    assert!(r.db.exists(), "project set 要建資料檔");
}

#[test]
fn show_upgrades_an_old_structure_db_then_reads_it() {
    let p = site("old");
    std::fs::create_dir_all(p.db.parent().unwrap()).unwrap();
    {
        let mut conn = rusqlite::Connection::open(&p.db).unwrap();
        migrate(&mut conn, &MIGRATIONS[..1]).unwrap();
        let sample = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/db/v001.sql");
        conn.execute_batch(&std::fs::read_to_string(sample).unwrap())
            .unwrap();
        assert_eq!(version(&conn).unwrap(), 1);
    }
    let o = p.run(&["job", "show", "1"]);
    assert_eq!(o.code, Some(0), "{}{}", o.out, o.err);
    assert!(o.first().starts_with("工作 1「等開始」："), "{}", o.out);
    let conn = rusqlite::Connection::open(&p.db).unwrap();
    assert_eq!(version(&conn).unwrap(), latest(MIGRATIONS));
}

#[test]
fn without_db_flag_the_db_goes_under_xdg_data_home_else_home() {
    let table = demo();
    let new = [
        "job",
        "new",
        table.to_str().unwrap(),
        "--project",
        "p",
        "--title",
        "t",
    ];
    let new: Vec<&str> = new.into_iter().chain(["--given", "extra=false"]).collect();

    let dir = temp_dir("cli-job-xdg");
    let xdg = dir.join("xdg");
    let o = run_env(&dir, Some(xdg.to_str().unwrap()), &new);
    assert_eq!(o.code, Some(0), "{}{}", o.out, o.err);
    assert!(xdg.join("foreman/foreman.db").exists());
    assert!(
        o.out.ends_with("foreman job start 1 --seen 1\n"),
        "沒給 --db 就不帶：{}",
        o.out
    );
    assert!(!dir.join(".local").exists());

    // 空的、不是絕對路徑的 XDG_DATA_HOME 當沒設，改用 HOME。
    for xdg in [Some(""), Some("relative/x"), None] {
        let dir = temp_dir(&format!(
            "cli-job-home-{}",
            xdg.map_or("unset", |x| if x.is_empty() { "empty" } else { "rel" })
        ));
        let o = run_env(&dir, xdg, &new);
        assert_eq!(o.code, Some(0), "{xdg:?}：{}{}", o.out, o.err);
        assert!(
            dir.join(".local/share/foreman/foreman.db").exists(),
            "{xdg:?}"
        );
        let o = run_env(&dir, xdg, &["job", "show", "1"]);
        assert_eq!(o.code, Some(0), "{xdg:?}：{}{}", o.out, o.err);
    }
}

#[test]
fn wrong_given_blank_project_and_bad_table_are_refused_with_1() {
    let p = site("refused");
    let table = demo();
    let t = table.to_str().unwrap();
    let base = ["job", "new", t, "--project", "p", "--title", "t"];
    let cases: [(&[&str], &str); 4] = [
        (&[], "沒有照做：開工作時給的資料不對"),
        (
            &["--given", "extra=false", "--given", "more=1"],
            "沒有照做：開工作時給的資料不對",
        ),
        (
            &["--given", "extra=maybe"],
            "沒有照做：開工作時給的資料不對",
        ),
        (&["--given", "extra=1"], "沒有照做：開工作時給的資料不對"),
    ];
    for (extra, want) in cases {
        let args: Vec<&str> = base.iter().copied().chain(extra.iter().copied()).collect();
        let o = p.run(&args);
        assert_eq!(o.code, Some(1), "{extra:?}：{}{}", o.out, o.err);
        assert!(o.first().starts_with(want), "{extra:?}：{}", o.out);
    }
    let o = p.run(&[
        "job",
        "new",
        t,
        "--project",
        " ",
        "--title",
        "t",
        "--given",
        "extra=true",
    ]);
    assert_eq!((o.code, o.first()), (Some(1), "沒有照做：專案不能是空的"));

    let bad = p.dir.join("bad.toml");
    std::fs::write(&bad, "format = 1\nname = \"bad\"\ntitle = \"x\"\n").unwrap();
    let o = p.run(&[
        "job",
        "new",
        bad.to_str().unwrap(),
        "--project",
        "p",
        "--title",
        "t",
    ]);
    assert_eq!(o.code, Some(1), "{}{}", o.out, o.err);
    assert!(o.first().starts_with("不合格，"), "{}", o.out);

    let o = p.run(&[
        "job",
        "new",
        "/no/such/table.toml",
        "--project",
        "p",
        "--title",
        "t",
    ]);
    assert_eq!(o.code, Some(2), "{}{}", o.out, o.err);
    assert!(
        o.first_err().starts_with("讀不到 /no/such/table.toml"),
        "{}",
        o.err
    );
    assert!(
        Reader::open(&p.db)
            .map(|r| r.jobs().unwrap().is_empty())
            .unwrap_or(true),
        "被拒絕的都不能開出工作"
    );
}

#[test]
fn mistyped_commands_exit_2_with_a_reason_and_the_usage() {
    let p = site("typo");
    let t = demo();
    let t = t.to_str().unwrap();
    let grasp = |more: &[&'static str]| -> Vec<&str> {
        [&["job", "new", t, "--project", "p", "--title", "t"], more].concat()
    };
    let (wrong_depth, wrong_know) = (
        grasp(&["--depth", "all", "--now"]),
        grasp(&["--know", "deep", "--now"]),
    );
    let (depth_later, know_later) = (grasp(&["--depth", "deep"]), grasp(&["--know", "none"]));
    let needs_now = "--know、--depth 要跟 --now 一起給：";
    let cases: [(&[&str], &str); 37] = [
        (
            &wrong_depth,
            "--depth 要寫 skip（不需了解）、gist（了解重點）、edit（能自行修改）、deep（完整掌握）其中一個，收到「all」",
        ),
        (
            &wrong_know,
            "--know 要寫 none（不熟悉）、some（略有了解）、full（熟悉）其中一個，收到「deep」",
        ),
        (&depth_later, needs_now),
        (&know_later, needs_now),
        (
            &["job", "start", "1", "--seen=1"],
            "--seen=1：旗標跟值之間用空白隔開，寫成 --seen 1",
        ),
        (
            &["job", "show", "1", "--db=/tmp/a b.db"],
            "--db=/tmp/a b.db：旗標跟值之間用空白隔開，寫成 --db '/tmp/a b.db'",
        ),
        (
            &["job", "start", "1", "--seen="],
            "--seen=：旗標跟值之間用空白隔開，寫成 --seen ''",
        ),
        (&["job", "show", "1", "--seen", "5"], "job show 不收 --seen"),
        (
            &["job", "start", "1", "--seen", "1", "--given", "a=1"],
            "job start 不收 --given",
        ),
        (&["job"], "job 後面要接一個指令"),
        (
            &["job", "drop", "1", "--seen", "1"],
            "job drop 要給 --reason",
        ),
        (
            &["job", "drop", "1", "--reason", "重複"],
            "job drop 要給 --seen",
        ),
        (
            &["job", "drop", "--seen", "1", "--reason", "重複"],
            "job drop 後面要接工作編號",
        ),
        (
            &["job", "start", "1", "--seen", "1", "--stream", "找書"],
            "job start 不收 --stream",
        ),
        (&["job", "lsit"], "job 底下沒有「lsit」這個指令"),
        (&["job", "list", "1"], "job list 不收參數，收到「1」"),
        (&["job", "show"], "job show 後面要接工作編號"),
        (
            &["job", "show", "x"],
            "工作編號要是 C1004 這種或正整數，收到「x」",
        ),
        (&["job", "show", "1", "2"], "多給了參數"),
        (&["job", "start", "1"], "job start 要給 --seen"),
        (
            &["job", "start", "1", "--seen", "x"],
            "--seen 要是正整數，收到「x」",
        ),
        (&["job", "new", t, "--title", "t"], "job new 要給 --project"),
        (&["job", "new", t, "--project", "p"], "job new 要給 --title"),
        (
            &[
                "job",
                "new",
                t,
                "--project",
                "p",
                "--title",
                "t",
                "--given",
                "x",
            ],
            "--given 要寫成 名字=值",
        ),
        (&["job", "show", "1", "--color", "red"], "不認得 --color"),
        (&["job", "approve", "1"], "job approve 要給 --seen"),
        (
            &["job", "approve", "1", "--seen", "3", "--note", "x"],
            "job approve 不收 --note",
        ),
        (
            &["job", "reject", "1", "--seen", "3"],
            "job reject 要給 --note",
        ),
        (
            &["job", "reject", "1", "--seen", "3", "--note", "  "],
            "job reject 要給 --note",
        ),
        (
            &["job", "reject", "1", "--seen", "3", "--note", "\u{3000}\n"],
            "job reject 要給 --note",
        ),
        (
            &["job", "reject", "--seen", "3"],
            "job reject 後面要接工作編號",
        ),
        (
            &["job", "new", t, "--project", "p", "--title", "t", "--now=1"],
            "--now 不接值，只寫 --now",
        ),
        (
            &[
                "job",
                "new",
                t,
                "--project",
                "p",
                "--title",
                "t",
                "--now",
                "--now",
            ],
            "--now 給了兩次",
        ),
        (
            &["job", "start", "1", "--seen", "1", "--now"],
            "job start 不收 --now",
        ),
        (&["job", "show", "1", "--now"], "job show 不收 --now"),
        (
            &[
                "job",
                "new",
                t,
                "--project",
                "p",
                "--title",
                "t",
                "--moved-from",
                "--now",
            ],
            "--moved-from 後面要接一個值，收到的 --now 是旗標",
        ),
        (
            &[
                "job",
                "new",
                t,
                "--project",
                "p",
                "--title",
                "t",
                "--moved-from",
            ],
            "--moved-from 後面要接一個值，收到的 --db 是旗標",
        ),
    ];
    for (args, want) in cases {
        let o = p.run(args);
        assert_eq!(o.code, Some(2), "{args:?}：{}{}", o.out, o.err);
        assert!(o.first_err().starts_with(want), "{args:?}：{}", o.err);
        assert!(o.err.contains("用法："), "{args:?} 要接著印用法");
    }
    // 旗標可以放在前面，給兩次算打錯。
    let o = p.run(&["job", "--seen", "1", "--seen", "2", "start", "1"]);
    assert_eq!((o.code, o.first_err()), (Some(2), "--seen 給了兩次"));
}

/// README「用指令操作工作」一節實際跑的每個 `job …` 指令，用法說明裡都要有（兩份各寫一次，這裡比對）。
#[test]
fn usage_lists_every_job_command_the_readme_lists() {
    let readme =
        std::fs::read_to_string(Path::new(env!("CARGO_MANIFEST_DIR")).join("../../README.md"))
            .unwrap();
    let section: String = readme
        .split("\n## ")
        .find(|s| s.starts_with("用指令操作工作"))
        .expect("README 要有「用指令操作工作」一節")
        .to_string();
    // README 的指令是 `cargo run … -- job new …` 的寫法。
    let mut commands: Vec<&str> = section
        .split("-- job ")
        .skip(1)
        .filter_map(|rest| rest.split_whitespace().next())
        .collect();
    commands.sort_unstable();
    commands.dedup();
    assert_eq!(
        commands,
        [
            "approve", "drop", "give", "list", "new", "reject", "retry", "show", "start"
        ],
        "README 列的指令"
    );
    let usage = run_env(Path::new("/nonexistent"), None, &["job"]).err;
    for c in commands {
        assert!(
            usage.contains(&format!("foreman job {c} ")),
            "用法裡沒有 job {c}：{usage}"
        );
    }
}

/// `--db` 打錯指到別支程式的 SQLite 檔：結構版本是幾、有沒有同名的 jobs 表都一樣，四個指令都回 2、說不是 foreman 的檔，檔與旁邊都沒被動。
#[test]
fn a_db_that_is_not_foremans_is_left_untouched() {
    for (table, uv) in [
        ("notes", 0),
        ("notes", 1),
        ("notes", 4),
        ("notes", 99),
        ("jobs", 0),
    ] {
        let p = site(&format!("foreign-{table}-{uv}"));
        let dir = p.db.parent().unwrap();
        std::fs::create_dir_all(dir).unwrap();
        let shape = |db: &Path| {
            let conn = rusqlite::Connection::open(db).unwrap();
            let mut stmt = conn
                .prepare("SELECT name FROM sqlite_master ORDER BY name")
                .unwrap();
            let names: Vec<String> = stmt
                .query_map([], |r| r.get(0))
                .unwrap()
                .map(Result::unwrap)
                .collect();
            let mode: String = conn
                .query_row("PRAGMA journal_mode", [], |r| r.get(0))
                .unwrap();
            (names, mode, version(&conn).unwrap())
        };
        rusqlite::Connection::open(&p.db)
            .unwrap()
            .execute_batch(&format!(
                "CREATE TABLE {table} (body TEXT); INSERT INTO {table} VALUES ('別人的'); \
                 PRAGMA user_version = {uv};"
            ))
            .unwrap();
        let before = shape(&p.db);
        assert_eq!(before, (vec![table.to_string()], "delete".to_string(), uv));

        let runs = [
            p.run(&["job", "show", "1"]),
            p.run(&["job", "start", "1", "--seen", "1"]),
            p.run(&["job", "drop", "1", "--seen", "1", "--reason", "不做了"]),
            p.new_demo("t", false),
        ];
        for o in &runs {
            assert_eq!(o.code, Some(2), "{table} uv={uv}：{}{}", o.out, o.err);
            assert!(
                o.first_err().contains("不是 foreman 的資料檔"),
                "{table} uv={uv}：{}",
                o.err
            );
        }
        assert_eq!(shape(&p.db), before, "{table} uv={uv}：別人的檔被動了");
        let mut beside: Vec<String> = std::fs::read_dir(dir)
            .unwrap()
            .map(|e| e.unwrap().file_name().into_string().unwrap())
            // 寫入那一支在認檔之前就建鎖檔（鎖要在開資料庫之前拿），刻意留著，見 Writer::open 的說明。
            .filter(|n| !n.ends_with(".lock"))
            .collect();
        beside.sort();
        assert_eq!(
            beside,
            ["foreman.db"],
            "{table} uv={uv}：旁邊多了檔（改成 WAL 才會有）"
        );
    }
}

/// 存壞的工作（狀態讀不回來）：show 印存著的欄位與原因、start 照實說原因，都回 1、什麼都不寫。
#[test]
fn a_job_whose_state_cannot_be_read_is_shown_with_the_reason() {
    let p = site("unreadable");
    let o = p.run(&[
        "job",
        "new",
        demo().to_str().unwrap(),
        "--project",
        "foreman",
        "--title",
        "壞掉的",
        "--given",
        "extra=false",
        "--moved-from",
        "old-42",
    ]);
    assert_eq!(o.code, Some(0), "{}{}", o.out, o.err);
    // 繞過程式直接改壞；資料檔要求改 jobs 一定把版本號加一。
    rusqlite::Connection::open(&p.db)
        .unwrap()
        .execute_batch(r#"UPDATE jobs SET state = '{"x":1}', version = version + 1 WHERE id = 1;"#)
        .unwrap();
    let o = p.run(&["job", "show", "1"]);
    assert_eq!(o.code, Some(1), "{}{}", o.out, o.err);
    assert_eq!(
        o.first(),
        "工作 1「壞掉的」：還沒決定哪週做，讀不出來（第 2 版）"
    );
    assert!(o.out.contains("原因：工作 1 存的狀態讀不回來"), "{}", o.out);
    assert!(o.out.contains("\n從舊線 old-42 搬來\n"), "{}", o.out);
    assert!(
        o.out
            .contains("歷史（誰按的：指令／網頁／程式）：\n   1  剛剛  指令  開了\n"),
        "讀不出來的工作照樣印出歷史：{}",
        o.out
    );
    let o = p.run(&["job", "start", "1", "--seen", "2"]);
    assert_eq!(o.code, Some(1), "{}{}", o.out, o.err);
    assert!(
        o.first().starts_with("沒有照做：工作 1 存的狀態讀不回來"),
        "{}",
        o.out
    );
    let conn = rusqlite::Connection::open(&p.db).unwrap();
    let v: i64 = conn
        .query_row("SELECT version FROM jobs WHERE id = 1", [], |r| r.get(0))
        .unwrap();
    assert_eq!(v, 2, "被拒絕的 start 不能寫進去");
}

/// 取消了的工作：讀的那一層不帶回步驟表，show 自己補讀，歷史照樣印格子名。
#[test]
fn a_cancelled_job_still_shows_step_names() {
    let p = site("cancelled");
    p.new_demo("t", false);
    assert_eq!(p.run(&["job", "start", "1", "--seen", "1"]).code, Some(0));
    with_writer(&p.db, |h| {
        let act = MoveAct {
            job: 1,
            mv: Move::Drop {
                reason: Words::new("不做了").unwrap(),
            },
            actor: Actor::Cli { seen: 3 },
            grasp: None,
        };
        h.move_job(act).unwrap();
    });
    let o = p.run(&["job", "show", "1"]);
    assert_eq!(o.code, Some(0), "{}{}", o.out, o.err);
    assert!(
        o.first()
            .starts_with("工作 1「t」：放棄（原因：不做了），取消了"),
        "{}",
        o.out
    );
    assert!(o.out.contains("步驟表 demo-gates"), "{}", o.out);
    assert!(o.out.contains("第 1 格 look 停下等你：關卡"), "{}", o.out);

    // 凍結的內容壞了（被截斷）：只印裡面那層原因，不再接「凍結的步驟表讀不回來」那層。
    rusqlite::Connection::open(&p.db)
        .unwrap()
        .execute_batch("UPDATE snapshots SET body = substr(body, 1, 5);")
        .unwrap();
    let o = p.run(&["job", "show", "1"]);
    assert_eq!(o.code, Some(0), "{}{}", o.out, o.err);
    assert!(
        o.out
            .contains("（步驟表讀不回來，格子只印序號：凍結的內容不完整（被截斷或壞掉））"),
        "{}",
        o.out
    );
    assert!(!o.out.contains("凍結的步驟表讀不回來"), "{}", o.out);

    // 凍結的內容不見了：其他欄照印，格子只印序號，並寫原因。
    rusqlite::Connection::open(&p.db)
        .unwrap()
        .execute_batch("PRAGMA foreign_keys = OFF; DELETE FROM snapshots;")
        .unwrap();
    let o = p.run(&["job", "show", "1"]);
    assert_eq!(o.code, Some(0), "{}{}", o.out, o.err);
    assert!(
        o.out.contains("（步驟表讀不回來，格子只印序號："),
        "{}",
        o.out
    );
    assert!(o.out.contains("第 1 格 停下等你：關卡"), "{}", o.out);

    // 資料檔本身出錯（查不了凍結的內容）不當成讀不回來：照常回報、結束碼 2。
    rusqlite::Connection::open(&p.db)
        .unwrap()
        .execute_batch("ALTER TABLE snapshots RENAME COLUMN body TO b2;")
        .unwrap();
    let o = p.run(&["job", "show", "1"]);
    assert_eq!(o.code, Some(2), "{}{}", o.out, o.err);
    assert!(o.first_err().starts_with("出錯："), "{}", o.err);
}

/// 開工作帶主線：show 第二行印主線，沒給印「沒有主線」；主線空白回 2、什麼都不建。
#[test]
fn new_with_a_stream_shows_it_and_a_blank_stream_creates_nothing() {
    let p = site("stream");
    let blank = p.run(&[
        "job",
        "new",
        demo().to_str().unwrap(),
        "--project",
        "foreman",
        "--title",
        "t",
        "--stream",
        "\u{3000}",
    ]);
    assert_eq!(blank.code, Some(2), "{}{}", blank.out, blank.err);
    assert_eq!(blank.first_err(), "主線名不能是空白");
    assert!(!p.db.exists(), "主線空白卻建了資料檔");

    let o = p.run(&[
        "job",
        "new",
        demo().to_str().unwrap(),
        "--project",
        "findmybook",
        "--title",
        "搜尋結果加上庫存",
        "--stream",
        " 找書 ",
        "--given",
        "extra=false",
    ]);
    assert_eq!(o.code, Some(0), "{}{}", o.out, o.err);
    let o = p.run(&["job", "show", "1"]);
    assert!(
        o.out
            .contains("專案 findmybook · 主線 找書 · 步驟表 demo-gates"),
        "{}",
        o.out
    );
    p.new_demo("沒主線", false);
    let o = p.run(&["job", "show", "2"]);
    assert!(
        o.out.contains("專案 foreman · 沒有主線 · 步驟表"),
        "{}",
        o.out
    );
}

/// 開工作帶截止日：show 印得出那行；日期不存在回 1、整件不開。
#[test]
fn new_with_a_due_shows_it_and_a_bad_day_opens_nothing() {
    let p = site("due");
    let open = |due: &str| {
        p.run(&[
            "job",
            "new",
            demo().to_str().unwrap(),
            "--project",
            "foreman",
            "--title",
            "換新電腦",
            "--given",
            "extra=false",
            "--due",
            due,
        ])
    };
    let o = open("2099-01-08");
    assert_eq!(o.code, Some(0), "{}{}", o.out, o.err);
    let o = p.run(&["job", "show", "1"]);
    assert!(o.out.contains("截止日：2099-01-08（"), "{}", o.out);
    assert!(o.out.contains(" 開工作時填的）"), "{}", o.out);

    let bad = open("2099-02-30");
    assert_eq!(bad.code, Some(1), "{}{}", bad.out, bad.err);
    let said = format!("{}{}", bad.out, bad.err);
    assert!(said.contains("2099-02-30 這天不存在"), "{said}");
    let o = p.run(&["job", "show", "2"]);
    assert_ne!(o.code, Some(0), "日期不對卻開了第 2 件：{}", o.out);
}

/// `job drop`：成功印原因、show 第一行看得到；舊版本號、已放棄回 1，原因空白回 2，都什麼都不寫。
#[test]
fn drop_needs_a_reason_and_the_seen_version() {
    let p = site("drop");
    p.new_demo("t", false);
    p.new_demo("u", false);
    let version = |job: i64| {
        readable(Reader::open(&p.db).unwrap().job(job).unwrap().unwrap())
            .row
            .version
    };

    let o = p.run(&["job", "drop", "1", "--seen", "1", "--reason", "  重複\t"]);
    assert_eq!(o.code, Some(0), "{}{}", o.out, o.err);
    assert_eq!(o.first(), "放棄了工作 1（第 2 版）：重複");
    let o = p.run(&["job", "show", "1"]);
    assert_eq!(o.code, Some(0), "{}{}", o.out, o.err);
    assert_eq!(
        o.first(),
        "工作 1「t」：放棄（原因：重複），取消了（第 2 版）"
    );
    assert!(
        o.out.contains("放棄了：重複"),
        "歷史要有放棄那筆：{}",
        o.out
    );
    assert!(
        !o.out.contains("還沒按開始"),
        "放棄了的不該叫人開始：{}",
        o.out
    );

    // 已經放棄的再放棄一次。
    let o = p.run(&["job", "drop", "1", "--seen", "2", "--reason", "再一次"]);
    assert_eq!(o.code, Some(1), "{}{}", o.out, o.err);
    assert!(o.first().starts_with("沒有照做："), "{}", o.out);
    assert_eq!(version(1), 2);

    // 帶舊版本號：畫面過期，叫他先 show。
    let o = p.run(&["job", "drop", "2", "--seen", "5", "--reason", "重複"]);
    assert_eq!(o.code, Some(1), "{}{}", o.out, o.err);
    assert!(
        o.first()
            .starts_with("沒有照做：工作 2 現在是第 1 版，你帶的是第 5 版"),
        "{}",
        o.out
    );
    // 原因空白：不開資料檔就擋。
    let o = p.run(&["job", "drop", "2", "--seen", "1", "--reason", " \u{3000}"]);
    assert_eq!(o.code, Some(2), "{}{}", o.out, o.err);
    assert_eq!(o.first_err(), "放棄原因不能是空白");
    assert_eq!(version(2), 1, "被拒絕的 drop 不能寫進去");

    let o = p.run(&["job", "drop", "9", "--seen", "1", "--reason", "重複"]);
    assert_eq!((o.code, o.first()), (Some(1), "沒有照做：工作 9 不存在"));
}

/// `job retry --send-back`：空白不開資料檔就擋（2）；不是停在程式格子沒做完的不收（1），什麼都沒寫。
/// 收的那條（停在跑檢查那格、退回實作、AI 收到那句話）在 `run_checks.rs`。
#[test]
fn retry_send_back_needs_words_and_a_program_step_that_did_not_finish() {
    let p = site("send-back");
    p.new_demo("t", false);
    let o = p.run(&["job", "start", "1", "--seen", "1"]);
    assert_eq!(o.code, Some(0), "{}{}", o.out, o.err);
    let version = || {
        readable(Reader::open(&p.db).unwrap().job(1).unwrap().unwrap())
            .row
            .version
    };
    let v = version().to_string();

    let o = p.run(&[
        "job",
        "retry",
        "1",
        "--seen",
        &v,
        "--send-back",
        " \u{3000}",
    ]);
    assert_eq!(o.code, Some(2), "{}{}", o.out, o.err);
    assert_eq!(
        o.first_err(),
        "job retry 的 --send-back 要接一句給 AI 的話，不能是空白"
    );

    // 停在關卡等你：不是程式格子沒做完。
    let o = p.run(&["job", "retry", "1", "--seen", &v, "--send-back", "修一下"]);
    assert_eq!(o.code, Some(1), "{}{}", o.out, o.err);
    assert!(
        o.first().starts_with("沒有照做：工作 1 現在")
            && o.first().contains("不是停在程式格子沒做完，不收送回去修"),
        "{}",
        o.out
    );
    assert_eq!(version().to_string(), v, "不收的送回去修不能寫進去");
}

/// 步驟表存壞的工作：start 先擋下，drop 照樣放得掉，放完 show 讀得出來。
#[test]
fn a_job_whose_table_is_broken_can_still_be_dropped() {
    let p = site("drop-broken");
    p.new_demo("壞表", false);
    rusqlite::Connection::open(&p.db)
        .unwrap()
        .execute_batch("UPDATE snapshots SET body = substr(body, 1, 5);")
        .unwrap();
    let o = p.run(&["job", "start", "1", "--seen", "1"]);
    assert_eq!(o.code, Some(1), "{}{}", o.out, o.err);
    let o = p.run(&["job", "drop", "1", "--seen", "1", "--reason", "表壞了"]);
    assert_eq!(o.code, Some(0), "{}{}", o.out, o.err);
    assert_eq!(o.first(), "放棄了工作 1（第 2 版）：表壞了");
    let o = p.run(&["job", "show", "1"]);
    assert_eq!(o.code, Some(0), "{}{}", o.out, o.err);
    assert!(
        o.first()
            .starts_with("工作 1「壞表」：放棄（原因：表壞了），取消了"),
        "{}",
        o.out
    );
}

/// 被併進的工作：show 第二行指到那件，印那件現在的標題；讀不出來的那件也印原因、主線、併進。
#[test]
fn a_merged_job_points_at_the_job_it_went_into() {
    let p = site("merged");
    p.new_demo("被併進的", false);
    p.new_demo("留下的", false);
    with_writer(&p.db, |h| {
        let act = EditAct::new(
            1,
            Edit::Stream(Some(Words::new("找書").unwrap())),
            Actor::Cli { seen: 1 },
        );
        h.edit_job(act).unwrap();
        let act = MoveAct {
            job: 1,
            mv: Move::MergeInto { into: 2 },
            actor: Actor::Cli { seen: 2 },
            grasp: None,
        };
        h.move_job(act).unwrap();
    });
    let o = p.run(&["job", "show", "1"]);
    assert_eq!(o.code, Some(0), "{}{}", o.out, o.err);
    assert_eq!(
        o.first(),
        "工作 1「被併進的」：放棄（原因：併進：留下的），取消了（第 3 版）"
    );
    assert_eq!(
        o.out.lines().nth(1),
        Some("併進 → 工作 2「留下的」"),
        "{}",
        o.out
    );

    // 那件改了標題：印它現在的標題。
    with_writer(&p.db, |h| {
        let act = EditAct::new(
            2,
            Edit::Title(Words::new("找書搜尋改版").unwrap()),
            Actor::Cli { seen: 1 },
        );
        h.edit_job(act).unwrap();
    });
    let o = p.run(&["job", "show", "1"]);
    assert_eq!(
        o.out.lines().nth(1),
        Some("併進 → 工作 2「找書搜尋改版」"),
        "{}",
        o.out
    );

    // 被併進的這件狀態存壞了：走讀不出來那條，原因、併進、主線照印。
    rusqlite::Connection::open(&p.db)
        .unwrap()
        .execute_batch(
            r#"UPDATE jobs SET state = '{"status":{"kind":"cancelled"},"x":1}', version = version + 1 WHERE id = 1;"#,
        )
        .unwrap();
    let o = p.run(&["job", "show", "1"]);
    assert_eq!(o.code, Some(1), "{}{}", o.out, o.err);
    assert_eq!(
        o.first(),
        "工作 1「被併進的」：放棄（原因：併進：留下的），讀不出來（第 4 版）"
    );
    assert_eq!(
        o.out.lines().nth(1),
        Some("併進 → 工作 2「找書搜尋改版」"),
        "{}",
        o.out
    );
    assert!(
        o.out.contains("專案 foreman · 主線 找書 · 開於"),
        "{}",
        o.out
    );

    // 被併進的那件自己也存壞了：照樣印它的標題。
    rusqlite::Connection::open(&p.db)
        .unwrap()
        .execute_batch(r#"UPDATE jobs SET state = '{"x":1}', version = version + 1 WHERE id = 2;"#)
        .unwrap();
    let o = p.run(&["job", "show", "1"]);
    assert_eq!(
        o.out.lines().nth(1),
        Some("併進 → 工作 2「找書搜尋改版」"),
        "{}",
        o.out
    );
}

/// 歷史裡每一筆的「發生什麼事」與「誰」。
fn history_of(o: &Out) -> Vec<(String, String)> {
    o.out
        .lines()
        .skip_while(|l| !l.starts_with("歷史"))
        .skip(1)
        .map(|l| {
            let parts: Vec<&str> = l.split("  ").collect();
            let who = parts[parts.len() - 2].to_string();
            (parts.last().unwrap().to_string(), who)
        })
        .collect()
}

/// README 的示範：開、開始、核准（中間那格被跳過）、退回到第 1 格、再核准兩次走完。全程只用指令。
#[test]
fn the_demo_job_walks_to_done_by_approve_and_reject_alone() {
    let p = site("walk");
    p.new_demo("試走一件", false);
    assert_eq!(p.run(&["job", "start", "1", "--seen", "1"]).code, Some(0));
    let steps: [(&[&str], &str); 4] = [
        (
            &["job", "approve", "1", "--seen", "3"],
            "核准了：工作 1 現在停在第 3 格 final「最後確認」等你：關卡（第 4 版）",
        ),
        (
            &["job", "reject", "1", "--seen", "4", "--note", "  標題打錯 "],
            "退回了：工作 1 退回到第 1 格 look，現在停在第 1 格 look「先看一下」等你：關卡（第 5 版）",
        ),
        (
            &["job", "approve", "1", "--seen", "5"],
            "核准了：工作 1 現在停在第 3 格 final「最後確認」等你：關卡（第 6 版）",
        ),
        (
            &["job", "approve", "1", "--seen", "6"],
            "核准了：工作 1 走完了（第 7 版）",
        ),
    ];
    for (args, want) in steps {
        let o = p.run(args);
        assert_eq!(o.code, Some(0), "{args:?}：{}{}", o.out, o.err);
        assert_eq!(o.first(), want, "{args:?}");
    }
    let o = p.run(&["job", "show", "1"]);
    assert_eq!(o.code, Some(0), "{}{}", o.out, o.err);
    assert_eq!(o.first(), "工作 1「試走一件」：本週，走完了（第 7 版）");
    let history = history_of(&o);
    let notes: Vec<&str> = history.iter().map(|(n, _)| n.as_str()).collect();
    assert_eq!(
        notes,
        [
            "開了",
            "移到本週",
            "按了開始",
            "開始走",
            "第 1 格 look 停下等你：關卡",
            "第 1 格 look 核准了",
            "第 2 格 extra-check 跳過：條件不成立（extra）",
            "第 3 格 final 停下等你：關卡",
            "第 3 格 final 退回第 1 格 look：標題打錯",
            "第 1 格 look 停下等你：關卡",
            "第 1 格 look 核准了",
            "第 2 格 extra-check 跳過：條件不成立（extra）",
            "第 3 格 final 停下等你：關卡",
            "第 3 格 final 核准了",
            "走完了",
        ],
        "{}",
        o.out
    );
    assert!(
        history.iter().all(|(_, who)| who == "指令"),
        "每筆的「誰」都要是指令：{}",
        o.out
    );

    // 走完了：再開始、再核准都不收，版本號不變。
    let o = p.run(&["job", "start", "1", "--seen", "7"]);
    assert_eq!(o.code, Some(1), "{}{}", o.out, o.err);
    assert_eq!(o.first(), "沒有照做：工作 1 已經走完了（第 7 版）");
    let o = p.run(&["job", "approve", "1", "--seen", "7"]);
    assert_eq!(o.code, Some(1), "{}{}", o.out, o.err);
    assert_eq!(
        o.first(),
        "沒有照做：工作 1 現在走完了，不收核准（第 7 版）"
    );
    let row = readable(Reader::open(&p.db).unwrap().job(1).unwrap().unwrap()).row;
    assert_eq!(row.version, 7);
}

#[test]
fn with_extra_the_first_approve_stops_at_the_middle_gate() {
    let p = site("extra");
    p.new_demo("t", true);
    assert_eq!(p.run(&["job", "start", "1", "--seen", "1"]).code, Some(0));
    let o = p.run(&["job", "approve", "1", "--seen", "3"]);
    assert_eq!(o.code, Some(0), "{}{}", o.out, o.err);
    assert_eq!(
        o.first(),
        "核准了：工作 1 現在停在第 2 格 extra-check「多看一次」等你：關卡（第 4 版）"
    );
}

/// 不在關卡上、版本號是舊的：回 1、說原因，什麼都不寫。
#[test]
fn approve_and_reject_off_a_gate_or_with_an_old_version_write_nothing() {
    let p = site("gate-refused");
    p.new_demo("t", false);
    let o = p.run(&["job", "approve", "1", "--seen", "1"]);
    assert_eq!(o.code, Some(1), "{}{}", o.out, o.err);
    assert_eq!(
        o.first(),
        "沒有照做：工作 1 現在還沒開始，不收核准（第 1 版）"
    );
    let o = p.run(&["job", "reject", "1", "--seen", "1", "--note", "x"]);
    assert_eq!(o.code, Some(1), "{}{}", o.out, o.err);
    assert_eq!(
        o.first(),
        "沒有照做：工作 1 現在還沒開始，不收退回（第 1 版）"
    );

    assert_eq!(p.run(&["job", "start", "1", "--seen", "1"]).code, Some(0));
    let o = p.run(&["job", "approve", "1", "--seen", "2"]);
    assert_eq!(o.code, Some(1), "{}{}", o.out, o.err);
    assert!(
        o.first()
            .starts_with("沒有照做：工作 1 現在是第 3 版，你帶的是第 2 版，你看到的已經是舊的"),
        "{}",
        o.out
    );
    let r = Reader::open(&p.db).unwrap();
    assert_eq!(readable(r.job(1).unwrap().unwrap()).row.version, 3);
    assert_eq!(r.history(1).unwrap().len(), 5, "被拒絕的不能寫進歷史");
}

/// 關卡沒寫退回到哪：退回就取消整件，去處變放棄，之後開始也不收。
#[test]
fn reject_at_a_gate_without_reject_to_cancels_the_job() {
    let p = site("reject-cancel");
    let table = p.dir.join("one-gate.toml");
    std::fs::write(
        &table,
        "format = 1\nname = \"one-gate\"\ntitle = \"一個關卡\"\n\n\
         [[step]]\nid = \"look\"\nkind = \"gate\"\ntitle = \"看一下\"\n",
    )
    .unwrap();
    let o = p.run(&[
        "job",
        "new",
        table.to_str().unwrap(),
        "--project",
        "foreman",
        "--title",
        "t",
    ]);
    assert_eq!(o.code, Some(0), "{}{}", o.out, o.err);
    assert_eq!(p.run(&["job", "start", "1", "--seen", "1"]).code, Some(0));
    let o = p.run(&["job", "reject", "1", "--seen", "3", "--note", "不要了"]);
    assert_eq!(o.code, Some(0), "{}{}", o.out, o.err);
    assert_eq!(
        o.first(),
        "退回了：第 1 格 look 沒寫退到哪，工作 1 已取消（第 4 版）"
    );
    let o = p.run(&["job", "show", "1"]);
    assert!(
        o.first().starts_with("工作 1「t」：放棄，取消了"),
        "{}",
        o.out
    );
    assert!(
        o.out.contains("第 1 格 look 退回，取消這件工作：不要了"),
        "{}",
        o.out
    );
    let o = p.run(&["job", "start", "1", "--seen", "4"]);
    assert_eq!(o.code, Some(1), "{}{}", o.out, o.err);
    assert_eq!(o.first(), "沒有照做：工作 1 已經取消了（第 4 版）");
}

#[test]
fn someone_writing_blocks_approve_and_reject_with_3() {
    let p = site("locked-gate");
    p.new_demo("t", false);
    assert_eq!(p.run(&["job", "start", "1", "--seen", "1"]).code, Some(0));
    // 跟上面「有人在寫」那支一樣，刻意拿著鎖起子行程。
    let w = Writer::open(&p.db, clock()).unwrap();
    for args in [
        &["job", "approve", "1", "--seen", "3"][..],
        &["job", "reject", "1", "--seen", "3", "--note", "x"],
    ] {
        let o = p.run(args);
        assert_eq!(o.code, Some(3), "{args:?}：{}{}", o.out, o.err);
        assert!(o.first_err().starts_with("有人在寫這個資料檔"), "{}", o.err);
    }
    drop(w);
    let row = readable(Reader::open(&p.db).unwrap().job(1).unwrap().unwrap()).row;
    assert_eq!(row.version, 3, "被擋下的不能寫進去");
}

#[test]
fn list_with_no_db_or_no_jobs_says_so_and_exits_0() {
    let p = site("list-empty");
    let o = p.run(&["job", "list"]);
    assert_eq!(
        (o.code, o.out.as_str()),
        (Some(0), "還沒有工作\n"),
        "{}",
        o.err
    );
    assert!(!p.db.exists(), "讀的指令不該建資料檔");
    // 資料檔在、裡面沒有工作（寫入那一支建好的空檔）。
    std::fs::create_dir_all(p.db.parent().unwrap()).unwrap();
    with_writer(&p.db, |_| ());
    let o = p.run(&["job", "list"]);
    assert_eq!(
        (o.code, o.out.as_str()),
        (Some(0), "還沒有工作\n"),
        "{}",
        o.err
    );
}

/// 三件不同狀態的各一行，照編號排；一件讀不出來的照樣一行寫原因，其他件照常，結束碼還是 0。
#[test]
fn list_shows_every_job_one_line_each_even_an_unreadable_one() {
    let p = site("list");
    p.new_demo("還沒開始的", false);
    p.new_demo("停在關卡的", false);
    p.new_demo("走完的", false);
    assert_eq!(p.run(&["job", "start", "2", "--seen", "1"]).code, Some(0));
    assert_eq!(p.run(&["job", "start", "3", "--seen", "1"]).code, Some(0));
    assert_eq!(p.run(&["job", "approve", "3", "--seen", "3"]).code, Some(0));
    assert_eq!(p.run(&["job", "approve", "3", "--seen", "4"]).code, Some(0));
    let o = p.run(&["job", "list"]);
    assert_eq!(o.code, Some(0), "{}{}", o.out, o.err);
    assert_eq!(
        o.out.lines().collect::<Vec<_>>(),
        [
            "   1  還沒決定哪週做 · 還沒開始 · foreman · 還沒開始的 · 第 1 版 · 剛剛",
            "   2  本週 · 停在第 1 格 look「先看一下」等你：關卡 · foreman · 停在關卡的 · 第 3 版 · 剛剛",
            "   3  本週 · 走完了 · foreman · 走完的 · 第 5 版 · 剛剛",
        ]
    );

    // 第 2 件存壞：那件寫原因，其他件照常。
    rusqlite::Connection::open(&p.db)
        .unwrap()
        .execute_batch(r#"UPDATE jobs SET state = '{"x":1}', version = version + 1 WHERE id = 2;"#)
        .unwrap();
    let o = p.run(&["job", "list"]);
    assert_eq!(o.code, Some(0), "{}{}", o.out, o.err);
    let lines: Vec<&str> = o.out.lines().collect();
    assert_eq!(lines.len(), 3, "{}", o.out);
    assert!(
        lines[1].starts_with("   2  本週 · 讀不出來：工作 2 存的狀態讀不回來"),
        "{}",
        o.out
    );
    assert!(
        lines[1].ends_with(" · foreman · 停在關卡的 · 第 4 版 · 剛剛"),
        "{}",
        o.out
    );
    assert!(
        lines[0].starts_with("   1  還沒決定哪週做 · 還沒開始"),
        "{}",
        o.out
    );
    assert!(lines[2].starts_with("   3  本週 · 走完了"), "{}", o.out);
}

/// 標題裡有換行：列表裡那件還是一行（換行換成空格）。
#[test]
fn list_keeps_a_title_with_newlines_on_one_line() {
    let p = site("list-newline");
    let o = p.run(&[
        "job",
        "new",
        demo().to_str().unwrap(),
        "--project",
        "foreman",
        "--title",
        "兩行\r\n標題",
        "--given",
        "extra=false",
    ]);
    assert_eq!(o.code, Some(0), "{}{}", o.out, o.err);
    let o = p.run(&["job", "list"]);
    assert_eq!(o.code, Some(0), "{}{}", o.out, o.err);
    assert_eq!(
        o.out,
        "   1  還沒決定哪週做 · 還沒開始 · foreman · 兩行  標題 · 第 1 版 · 剛剛\n"
    );
}

/// 讀不出來的原因裡有換行（存的狀態裡帶換行的字）：那件還是一行。
#[test]
fn list_keeps_an_unreadable_reason_with_newlines_on_one_line() {
    let p = site("list-newline-reason");
    p.new_demo("t", false);
    rusqlite::Connection::open(&p.db)
        .unwrap()
        .execute_batch(
            r#"UPDATE jobs SET state = '{"status":{"kind":"zz\nyy"}}', version = version + 1 WHERE id = 1;"#,
        )
        .unwrap();
    let o = p.run(&["job", "list"]);
    assert_eq!(o.code, Some(0), "{}{}", o.out, o.err);
    assert_eq!(o.out.lines().count(), 1, "{}", o.out);
    assert!(o.out.contains("zz yy"), "{}", o.out);
}

#[test]
fn list_still_reads_while_someone_is_writing() {
    let p = site("list-locked");
    p.new_demo("t", false);
    let w = Writer::open(&p.db, clock()).unwrap();
    let o = p.run(&["job", "list"]);
    assert_eq!(o.code, Some(0), "{}{}", o.out, o.err);
    assert!(o.first().starts_with("   1  還沒決定哪週做"), "{}", o.out);
    drop(w);
}

/// `job new --now`：一個指令開好就在本週開始，同一次寫入所以是第 1 版；資料檔裡去處本週、按過開始，
/// 歷史每一筆都記成指令開的。跟 `--stream`、`--moved-from` 一起給也照收。
#[test]
fn new_now_opens_in_this_week_already_started_by_the_cli() {
    let p = site("new-now");
    let o = p.run(&[
        "job",
        "new",
        demo().to_str().unwrap(),
        "--project",
        "foreman",
        "--title",
        "試走一件",
        "--given",
        "extra=false",
        "--now",
        "--stream",
        "示範",
        "--moved-from",
        "old-42",
    ]);
    assert_eq!(o.code, Some(0), "{}{}", o.out, o.err);
    assert_eq!(
        o.first(),
        "開好了：工作 1「試走一件」，在本週開始了，現在停在第 1 格 look「先看一下」等你：關卡（第 1 版）"
    );
    let reader = Reader::open(&p.db).unwrap();
    let row = readable(reader.job(1).unwrap().unwrap()).row;
    assert_eq!(
        (row.place, row.started, row.version),
        (Place::ThisWeek, true, 1)
    );
    assert_eq!(row.stream.as_deref(), Some("示範"));
    let history = reader.history(1).unwrap();
    assert!(!history.is_empty(), "開始走要寫進歷史");
    assert!(
        history.iter().all(|h| h.actor == "cli"),
        "{:?}",
        history.iter().map(|h| &h.actor).collect::<Vec<_>>()
    );
    drop(reader);

    let o = p.run(&["job", "show", "1"]);
    assert_eq!(
        o.first(),
        "工作 1「試走一件」：本週，停在第 1 格 look「先看一下」等你：關卡（第 1 版）"
    );
    assert!(o.out.contains("  指令  開始走"), "{}", o.out);
    assert!(!o.out.contains("還沒按開始"), "{}", o.out);
    // 版本號照開好那句的第 1 版帶，核准得動。
    let o = p.run(&["job", "approve", "1", "--seen", "1"]);
    assert_eq!(o.code, Some(0), "{}{}", o.out, o.err);
}

/// 第一格交出去做的表帶 `--now`：同一次寫入就開出第 1 次執行，開好那句印正在做。
/// 範例表的第一格是在背景做的開資料夾（跟 AI 格子同一條路）。
#[test]
fn new_now_on_a_table_that_starts_with_a_handed_out_step_says_it_is_running() {
    let p = site("new-now-ai");
    let table =
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples/tables/code-change.toml");
    let o = p.run(&[
        "job",
        "new",
        table.to_str().unwrap(),
        "--project",
        "foreman",
        "--title",
        "AI 先做",
        "--given",
        "touches_ui=false",
        "--given",
        "risk=low",
        "--risk-why",
        "只改一句話",
        "--now",
    ]);
    assert_eq!(o.code, Some(0), "{}{}", o.out, o.err);
    assert_eq!(
        o.first(),
        "開好了：工作 1「AI 先做」，在本週開始了，現在第 1 格 open-workspace 正在做（執行編號 1）（第 1 版）"
    );
}

/// `--now` 而給的資料不對：跟不帶 `--now` 一樣整件不開、結束碼 1，資料檔裡一件都沒有。
#[test]
fn new_now_with_wrong_given_opens_nothing() {
    let p = site("new-now-bad-given");
    let o = p.run(&[
        "job",
        "new",
        demo().to_str().unwrap(),
        "--project",
        "foreman",
        "--title",
        "t",
        "--now",
    ]);
    assert_eq!(o.code, Some(1), "{}{}", o.out, o.err);
    assert!(
        o.first().starts_with("沒有照做：開工作時給的資料不對"),
        "{}",
        o.out
    );
    assert!(Reader::open(&p.db).unwrap().jobs().unwrap().is_empty());
}

/// `--moved-from`：前後空白拿掉後存，`job show` 印「從舊線 … 搬來」；沒給就沒有那行；開好那句跟沒給一樣。
/// 空字串與只有空白回 2、說原因，資料檔沒建，建了之後也不多一件。
#[test]
fn new_with_moved_from_shows_it_and_a_blank_one_creates_nothing() {
    let p = site("moved-from");
    let new = |moved: &str| {
        p.run(&[
            "job",
            "new",
            demo().to_str().unwrap(),
            "--project",
            "foreman",
            "--title",
            "搬來的",
            "--given",
            "extra=false",
            "--moved-from",
            moved,
        ])
    };
    for blank in ["", " ", "\u{3000}\n"] {
        let o = new(blank);
        assert_eq!(o.code, Some(2), "{blank:?}：{}{}", o.out, o.err);
        assert_eq!(o.first_err(), "舊線代號不能是空白", "{blank:?}");
        assert!(!o.err.contains("用法："), "空白不是打錯指令，不印用法");
        assert!(!p.db.exists(), "{blank:?} 空白卻建了資料檔");
    }

    let o = new(" old-42 ");
    assert_eq!(o.code, Some(0), "{}{}", o.out, o.err);
    assert!(
        o.first()
            .starts_with("開好了：工作 1「搬來的」，還沒決定哪週做、還沒開始（第 1 版）"),
        "只帶 --moved-from 開好那句不變：{}",
        o.out
    );
    let row = readable(Reader::open(&p.db).unwrap().job(1).unwrap().unwrap()).row;
    assert_eq!(row.moved_from.as_deref(), Some("old-42"));
    let o = p.run(&["job", "show", "1"]);
    assert!(
        o.out
            .contains("步驟表 demo-gates · 開於 剛剛\n從舊線 old-42 搬來\n"),
        "{}",
        o.out
    );

    assert_eq!(new("\t").code, Some(2));
    assert_eq!(
        Reader::open(&p.db).unwrap().jobs().unwrap().len(),
        1,
        "空白多開了一件"
    );

    p.new_demo("沒搬", false);
    let o = p.run(&["job", "show", "2"]);
    assert!(!o.out.contains("搬來"), "{}", o.out);
}

impl Site {
    /// 開一件 demo 表的工作，後面再接 `extra` 這些參數。
    fn new_with(&self, title: &str, extra: &[&str]) -> Out {
        let demo = demo();
        let mut args = vec![
            "job",
            "new",
            demo.to_str().unwrap(),
            "--project",
            "foreman",
            "--title",
            title,
            "--given",
            "extra=false",
        ];
        args.extend_from_slice(extra);
        self.run(&args)
    }

    fn job_count(&self) -> usize {
        Reader::open(&self.db).unwrap().jobs().unwrap().len()
    }

    /// 測試行程自己巡一輪（沒有 hand，AI 那筆不交出去）。
    fn tick(&self) -> foreman::engine::Report {
        use foreman::engine::outside::AppendLog;
        use foreman::engine::{Engine, NoHand};
        with_writer(&self.db, |h| {
            let mut e = Engine::new(
                h.clone(),
                Reader::open(&self.db).unwrap(),
                NoHand,
                AppendLog::new(self.dir.join("outside.log")),
                self.dir.join("tables"),
            );
            e.tick(foreman::cmd_job::now()).unwrap()
        })
    }
}

#[test]
fn new_with_after_and_not_before_presses_start_and_waits() {
    let p = site("new-after");
    assert_eq!(p.new_demo("先做", false).code, Some(0));
    // 同一個編號給兩次只算一次。
    let o = p.new_with(
        "等第一件",
        &["--after", "1", "--after", "1", "--not-before", "+2h"],
    );
    assert_eq!(o.code, Some(0), "{}{}", o.out, o.err);
    assert!(
        o.first().starts_with(
            "開好了：工作 2「等第一件」，還沒決定哪週做、還沒開始；開始前要等工作 1 做完、最早 2 小時後（第 1 版）。要它動："
        ),
        "{}",
        o.out
    );
    let row = readable(Reader::open(&p.db).unwrap().job(2).unwrap().unwrap()).row;
    assert_eq!(row.waits.len(), 1, "重複的編號只記一次");

    let o = p.run(&["job", "show", "2"]);
    assert!(
        o.out
            .contains("開始前要等：工作 1（還沒做完）；最早 1 小時 59 分後"),
        "{}",
        o.out
    );

    let o = p.run(&["job", "start", "2", "--seen", "1"]);
    assert_eq!(o.code, Some(0), "{}{}", o.out, o.err);
    assert_eq!(
        o.first(),
        "按過開始了：工作 2 移到本週，要等的還沒好，好了會自己開始（第 3 版）"
    );
    let o = p.run(&["job", "show", "2"]);
    assert_eq!(
        o.first(),
        "工作 2「等第一件」：本週，按過開始、在等（第 3 版）"
    );
    let o = p.run(&["job", "list"]);
    assert!(o.out.contains("按過開始、在等"), "{}", o.out);

    // 巡一輪：工作 1 沒做完、時間也沒到，還在等。
    assert!(p.tick().started.is_empty());
    let o = p.run(&["job", "start", "2", "--seen", "3"]);
    assert_eq!(o.code, Some(1));
    assert_eq!(
        o.first(),
        "沒有照做：工作 2 已經按過開始，在等要等的（第 3 版）"
    );
}

#[test]
fn every_not_before_form_opens_and_bad_ones_open_nothing() {
    let p = site("new-not-before");
    for (n, form) in ["+30m", "+1d", "2026-12-10T09:00+08:00"].iter().enumerate() {
        let o = p.new_with("排時間", &["--not-before", form]);
        assert_eq!(o.code, Some(0), "{form}：{}{}", o.out, o.err);
        assert!(o.first().contains("；開始前最早"), "{form}：{}", o.out);
        assert_eq!(p.job_count(), n + 1);
    }
    let row = readable(Reader::open(&p.db).unwrap().job(3).unwrap().unwrap()).row;
    assert_eq!(
        row.not_before,
        Some(1_796_864_400_000),
        "台灣 9 點是 UTC 1 點"
    );

    for (form, why) in [
        ("2026-12-10T09:00", "沒寫時差"),
        ("2026-02-30T09:00+08:00", "沒有這一天"),
        ("tomorrow", "日期和時間之間要用 T 隔開"),
        ("+2w", "單位只收 m、h、d"),
        ("++5h", "數字要是正整數"),
        ("2026-12-10T09:00+8:00", "時差寫成 +HH:MM"),
        ("2026-12-10T9:00+08:00", "時間寫成 HH:MM 或 HH:MM:SS"),
    ] {
        let o = p.new_with("排錯", &["--not-before", form]);
        assert_eq!(o.code, Some(2), "{form}：{}{}", o.out, o.err);
        assert!(o.err.contains(why), "{form}：{}", o.err);
    }
    let o = p.new_with("等錯", &["--after", "x"]);
    assert_eq!(o.code, Some(2), "{}{}", o.out, o.err);
    let o = p.new_with("等沒有的", &["--after", "9"]);
    assert_eq!(o.code, Some(1), "{}{}", o.out, o.err);
    assert_eq!(p.job_count(), 3, "寫錯的一件都沒開");
}

#[test]
fn new_now_with_after_says_it_is_waiting() {
    let p = site("new-now-after");
    assert_eq!(p.new_demo("先做", false).code, Some(0));
    let o = p.new_with("一開就等", &["--now", "--after", "1"]);
    assert_eq!(o.code, Some(0), "{}{}", o.out, o.err);
    assert_eq!(
        o.first(),
        "開好了：工作 2「一開就等」，移到本週、按過開始，要等的還沒好，好了會自己開始；開始前要等工作 1 做完（第 1 版）"
    );
}

#[test]
fn a_cancelled_wait_holds_and_approve_starts_from_the_first_step() {
    let p = site("after-cancelled");
    assert_eq!(p.new_demo("會被放棄", false).code, Some(0));
    assert_eq!(p.new_with("等它", &["--after", "1"]).code, Some(0));
    let o = p.run(&["job", "drop", "1", "--seen", "1", "--reason", "不做了"]);
    assert_eq!(o.code, Some(0), "{}{}", o.out, o.err);

    let o = p.run(&["job", "start", "2", "--seen", "1"]);
    assert_eq!(o.code, Some(0), "{}{}", o.out, o.err);
    assert_eq!(
        o.first(),
        "按過開始了：工作 2 移到本週，要等的工作有 1 件被取消，下一輪會停下等你（第 3 版）"
    );

    assert_eq!(p.tick().held, vec![2]);
    let o = p.run(&["job", "show", "2"]);
    assert_eq!(
        o.first(),
        "工作 2「等它」：本週，停在第 1 格 look「先看一下」等你：要等的工作有 1 件被取消（第 4 版）"
    );
    assert!(
        o.out.contains("開始前要等：工作 1（被取消了）"),
        "{}",
        o.out
    );

    let o = p.run(&["job", "approve", "2", "--seen", "4"]);
    assert_eq!(o.code, Some(0), "{}{}", o.out, o.err);
    let o = p.run(&["job", "show", "2"]);
    assert!(
        o.first()
            .starts_with("工作 2「等它」：本週，停在第 1 格 look「先看一下」等你：關卡"),
        "核准後從第 1 格走，停在第 1 格的關卡：{}",
        o.out
    );
}

/// 升級前開的工作沒有「開了」那筆：歷史是空的照舊印「歷史：還沒有」。
#[test]
fn a_job_opened_before_the_upgrade_still_says_no_history() {
    let p = site("old-no-history");
    let o = p.new_demo("舊的", false);
    assert_eq!(o.code, Some(0), "{}{}", o.out, o.err);
    rusqlite::Connection::open(&p.db)
        .unwrap()
        .execute("DELETE FROM history WHERE job_id = 1", [])
        .unwrap();
    let o = p.run(&["job", "show", "1"]);
    assert_eq!(o.code, Some(0), "{}{}", o.out, o.err);
    assert!(o.out.contains("歷史：還沒有"), "{}", o.out);
}

const TALK_TO_IT: &str = "要跟這個 AI 說話：新首頁那件的〔對話〕（輸入框會寫送出後怎樣）";

/// 任何狀態都不給在終端機接回對話的指令：那樣開的對話不經過控制程式，擋法管不到。
/// `talk` 是「要跟這個 AI 說話」該印幾次，`again` 是重試指令該印幾次。
fn talks_say(out: &str, state: &str, talk: usize, again: usize) {
    for gone in ["--resume", "要接著談", "談完打", "&& claude"] {
        assert!(!out.contains(gone), "{state}：還印著「{gone}」：{out}");
    }
    assert_eq!(out.matches(TALK_TO_IT).count(), talk, "{state}：{out}");
    assert_eq!(out.matches("要它再做一次").count(), again, "{state}：{out}");
}

/// 換過帳號的那次執行：「開始做」那行接上開始時的帳號與換成哪個、幾點，最後「最近一次記到的帳號」是換成的那個；
/// 沒有紀錄檔、紀錄檔被換成管道：輸出跟沒換過一字不差、不卡住。壞掉的行略過、其他照印。
#[test]
fn show_prints_account_switch() {
    use foreman::store::{Ledger, LedgerAct};
    let p = site("show-switch");
    let table =
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples/tables/code-change.toml");
    let table = table.to_str().unwrap();
    let mut args = vec!["job", "new", table, "--project", "foreman", "--title", "換"];
    args.extend(["--given", "touches_ui=false", "--given", "risk=low"]);
    args.extend(["--risk-why", "只改一句話", "--now"]);
    let o = p.run(&args);
    assert_eq!(o.code, Some(0), "{}{}", o.out, o.err);
    let runs = p.dir.join("data/foreman.db-runs");
    let run = foreman::worker::message::run_dir(&runs, 1, 1);
    std::fs::create_dir_all(&run).unwrap();
    std::fs::write(
        runs.join("j1-talks.json"),
        r#"{"format":1,"talks":{"main":"x1"}}"#,
    )
    .unwrap();
    let file = run.join("account-switches.jsonl");
    let show = || {
        let o = p.run(&["job", "show", "1"]);
        assert_eq!(o.code, Some(0), "{}{}", o.out, o.err);
        o.out
    };
    // 2020-01-01 起第 n 天的 12:05（台北）：不是今天，時間會帶日期。
    let line = |n: i64, account: &str| {
        let at = 1_577_851_500_000 + n * 86_400_000;
        format!("{{\"at\":{at},\"account\":\"{account}\"}}\n")
    };

    // 開始時沒讀到帳號，後來換過。
    std::fs::write(&file, line(0, "b@example.com")).unwrap();
    let out = show();
    let want = "，開始時沒讀到帳號，1/1 12:05 換成 b@example.com\n";
    assert!(out.contains(want), "{out}");
    assert!(
        out.contains("AI 對話 main：x1，最近一次記到的帳號 b@example.com\n"),
        "{out}"
    );

    with_writer(&p.db, |h| {
        let account = "a@example.com".to_string();
        let write = Ledger::Account { account };
        h.ledger(LedgerAct {
            job: 1,
            run: 1,
            write,
        })
        .unwrap()
    });
    std::fs::remove_file(&file).unwrap();
    let plain = show();
    assert!(
        !plain.contains("換成") && !plain.contains("開始時"),
        "{plain}"
    );
    assert!(
        plain.contains("最近一次記到的帳號 a@example.com\n"),
        "{plain}"
    );

    // 讀不懂的、時間大到算不出幾點的、帳號長得不像話的、還沒寫完的最後一行：都略過。控制字元不會跑到畫面上。
    let mut text = line(0, "b@example.com") + "壞掉的一行\n";
    text += &format!("{{\"at\":{},\"account\":\"huge\"}}\n", i64::MAX);
    text += &line(1, &"x".repeat(5000));
    text += &line(1, "\\u200b");
    text += &line(1, "c\\u001b[2Jc@example.com");
    // 不是文字的一行，最後半行切在字中間。
    let mut bytes = b"\xff\xfe\n".to_vec();
    bytes.extend(text.into_bytes());
    bytes.extend(line(2, "half").trim_end().bytes().chain([0xe5]));
    std::fs::write(&file, bytes).unwrap();
    let out = show();
    let want = "，開始時帳號 a@example.com，1/1 12:05 換成 b@example.com、1/2 12:05 換成 c [2Jc@example.com\n";
    assert!(out.contains(want), "{out}");

    // 換 7 次只印最近 5 次。
    let all: String = (0..7).map(|n| line(n, &format!("u{n}@x"))).collect();
    std::fs::write(&file, all).unwrap();
    let out = show();
    let want = "，開始時帳號 a@example.com，更早還換過 2 次，1/3 12:05 換成 u2@x、";
    assert!(out.contains(want), "{out}");
    assert!(out.contains("、1/7 12:05 換成 u6@x\n"), "{out}");

    std::fs::remove_file(&file).unwrap();
    let made = std::process::Command::new("mkfifo").arg(&file).status();
    assert!(made.unwrap().success());
    assert_eq!(show(), plain);
}

/// 工作細節最後印 AI 用過的對話與帳號；沒做完時給重試指令（帶目前的版本號），還沒收掉的指去網頁〔對話〕；
/// 沒有對話不印；對話紀錄讀不懂印一行原因、結束碼照舊。
#[test]
fn show_lists_talks_with_account_and_never_a_terminal_command() {
    use foreman::store::{Ledger, LedgerAct};
    use foreman_core::decide::Event;
    let p = site("show-talks");
    let table =
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples/tables/code-change.toml");
    let o = p.run(&[
        "job",
        "new",
        table.to_str().unwrap(),
        "--project",
        "foreman",
        "--title",
        "有對話",
        "--given",
        "touches_ui=false",
        "--given",
        "risk=low",
        "--risk-why",
        "只改一句話",
        "--now",
    ]);
    assert_eq!(o.code, Some(0), "{}{}", o.out, o.err);
    // 沒有對話紀錄：不印。
    let o = p.run(&["job", "show", "1"]);
    assert_eq!(o.code, Some(0), "{}{}", o.out, o.err);
    assert!(!o.out.contains("AI 對話"), "{}", o.out);

    let id = "3f2a9c1e-0000-4000-8000-000000000001";
    let runs = p.dir.join("data/foreman.db-runs");
    std::fs::create_dir_all(&runs).unwrap();
    std::fs::write(
        runs.join("j1-talks.json"),
        format!(r#"{{"format":1,"talks":{{"main":"{id}"}}}}"#),
    )
    .unwrap();
    with_writer(&p.db, |h| {
        h.ledger(LedgerAct {
            job: 1,
            run: 1,
            write: Ledger::Account {
                account: "you@example.com".to_string(),
            },
        })
        .unwrap()
    });
    let o = p.run(&["job", "show", "1"]);
    assert_eq!(o.code, Some(0), "{}{}", o.out, o.err);
    assert!(
        o.out.contains(&format!(
            "AI 對話 main：{id}，最近一次記到的帳號 you@example.com"
        )),
        "{}",
        o.out
    );
    talks_say(&o.out, "還在跑", 1, 0);

    let version = with_writer(&p.db, |h| {
        store_common::send(
            h,
            1,
            Event::Broken {
                run: 1,
                reason: "做太久".to_string(),
            },
            Actor::Program,
        )
        .unwrap()
        .version
    });
    let o = p.run(&["job", "show", "1"]);
    assert_eq!(o.code, Some(0), "{}{}", o.out, o.err);
    let folder = p.dir.join("data/foreman.db-work/j1");
    talks_say(&o.out, "沒做完、資料夾不在", 1, 1);
    let again = format!(
        "要它再做一次，跑 foreman job retry 1 --seen {version} --db {}",
        p.db.to_str().unwrap()
    );
    assert_eq!(o.out.matches(&again).count(), 1, "{}", o.out);

    // 一件工作有兩段對話。
    let other = "3f2a9c1e-0000-4000-8000-000000000002";
    std::fs::write(
        runs.join("j1-talks.json"),
        format!(r#"{{"format":1,"talks":{{"main":"{id}","review":"{other}"}}}}"#),
    )
    .unwrap();
    std::fs::create_dir_all(&folder).unwrap();
    let o = p.run(&["job", "show", "1"]);
    talks_say(&o.out, "沒做完、兩段對話", 1, 1);
    assert_eq!(o.out.matches(&again).count(), 1, "{}", o.out);
    for (name, talk) in [("main", id), ("review", other)] {
        let line = format!("AI 對話 {name}：{talk}，最近一次記到的帳號 you@example.com");
        assert!(o.out.lines().any(|l| l == line), "{}", o.out);
    }
    // README 抄的那句要跟真輸出一字不差。
    let readme =
        std::fs::read_to_string(Path::new(env!("CARGO_MANIFEST_DIR")).join("../../README.md"))
            .unwrap();
    assert!(readme.contains(TALK_TO_IT), "README 少了：{TALK_TO_IT}");

    // 最後一次執行沒有帳號（程式格的執行不讀帳號）：照樣印之前記到的那個。
    let db = rusqlite::Connection::open(&p.db).unwrap();
    db.execute(
        "INSERT INTO runs (job_id, run, step, entry, started_at, ended_at, result) \
         VALUES (1, 2, 1, 1, 2, 3, 'passed')",
        [],
    )
    .unwrap();
    let o = p.run(&["job", "show", "1"]);
    assert!(
        o.out.contains("最近一次記到的帳號 you@example.com"),
        "最後一次沒帳號：{}",
        o.out
    );

    // 只靠「還有沒結束的執行」擋：狀態是等你，執行那一列卻還開著。
    db.execute(
        "UPDATE runs SET ended_at = NULL WHERE job_id = 1 AND run = 1",
        [],
    )
    .unwrap();
    let o = p.run(&["job", "show", "1"]);
    // 執行還開著：不能叫人重試。
    talks_say(&o.out, "等你、執行還開著", 1, 0);
    // 沒有開著的執行，狀態是正在做：一樣沒有東西可以重試。
    let o = p.run(&[
        "job",
        "new",
        table.to_str().unwrap(),
        "--project",
        "foreman",
        "--title",
        "跑著",
        "--given",
        "touches_ui=false",
        "--given",
        "risk=low",
        "--risk-why",
        "只改一句話",
        "--now",
    ]);
    assert_eq!(o.code, Some(0), "{}{}", o.out, o.err);
    // 對話編號有空白與單引號：照抄前加引號，貼進終端機不會被拆開。
    std::fs::write(
        runs.join("j2-talks.json"),
        r#"{"format":1,"talks":{"main":"x y'z"}}"#,
    )
    .unwrap();
    db.execute("UPDATE runs SET ended_at = 1 WHERE job_id = 2", [])
        .unwrap();
    let o = p.run(&["job", "show", "2"]);
    talks_say(&o.out, "正在做", 1, 0);
    assert!(
        o.out.contains(r"AI 對話 main：'x y'\''z'，還沒記到帳號"),
        "{}",
        o.out
    );

    // 放棄（或做完）的工作：網頁不能送、也沒有東西可以重試，資料夾在不在都只印編號與帳號。
    db.execute("UPDATE runs SET ended_at = 3 WHERE job_id = 1", [])
        .unwrap();
    let seen = version.to_string();
    let o = p.run(&["job", "drop", "1", "--seen", &seen, "--reason", "不做了"]);
    assert_eq!(o.code, Some(0), "{}{}", o.out, o.err);
    let o = p.run(&["job", "show", "1"]);
    talks_say(&o.out, "放棄", 0, 0);
    std::fs::remove_dir_all(&folder).unwrap();
    let o = p.run(&["job", "show", "1"]);
    talks_say(&o.out, "放棄、資料夾不在", 0, 0);

    std::fs::write(runs.join("j1-talks.json"), "不是 JSON").unwrap();
    let o = p.run(&["job", "show", "1"]);
    assert_eq!(o.code, Some(0), "{}{}", o.out, o.err);
    assert!(o.out.contains("AI 對話紀錄讀不懂"), "{}", o.out);
}

/// 停在合併那格、缺的只是你按〔合併〕：不叫人跑重試（跑了還是停在同一個地方），叫人到網頁按。
/// 同一格停下的原因是別的（PR 被關掉）：照樣給重試。工作資料夾在、收掉了印的一樣。
#[test]
fn show_points_to_the_merge_button_instead_of_a_retry_that_would_stop_again() {
    let w = web_store::World::full("cli-job-merge");
    let runs = foreman::cmd_run::runs_dir(&w.db);
    std::fs::create_dir_all(&runs).unwrap();
    let p = Site {
        dir: w.dir.clone(),
        db: w.db.clone(),
    };
    for (key, press) in [("merge_unpressed", true), ("merge_other", false)] {
        let id = w.ids[key];
        std::fs::write(
            runs.join(format!("j{id}-talks.json")),
            r#"{"format":1,"talks":{"main":"id-main"}}"#,
        )
        .unwrap();
        let folder = foreman::cmd_run::work_dir(&w.db).join(format!("j{id}"));
        for there in [true, false] {
            if there {
                std::fs::create_dir_all(&folder).unwrap();
            } else {
                std::fs::remove_dir_all(&folder).unwrap();
            }
            let o = p.run(&["job", "show", &id.to_string()]);
            assert_eq!(o.code, Some(0), "{}{}", o.out, o.err);
            assert!(o.out.contains("AI 對話 main"), "{}", o.out);
            assert_eq!(
                o.out.contains(&format!("job retry {id} ")),
                !press,
                "{key}，資料夾在：{there}\n{}",
                o.out
            );
            assert_eq!(
                o.out.contains("要它往下走：到新首頁這件的面板按〔合併〕"),
                press,
                "{key}，資料夾在：{there}\n{}",
                o.out
            );
        }
    }
}

/// 重試會直接合進去、你說過的話還沒有 AI 照做：指令重試不收，`job show` 也不叫人跑它；送回去修直接到寫程式那格。
#[test]
fn show_points_to_the_web_when_waiting_words_hold_the_merge() {
    let w = web_store::World::full("cli-job-words");
    let runs = foreman::cmd_run::runs_dir(&w.db);
    std::fs::create_dir_all(&runs).unwrap();
    let p = Site {
        dir: w.dir.clone(),
        db: w.db.clone(),
    };
    let id = w.ids["merge_other"];
    let talks = r#"{"format":1,"talks":{"main":"id-main"}}"#;
    std::fs::write(runs.join(format!("j{id}-talks.json")), talks).unwrap();
    w.exec("UPDATE prs SET state = 'mergeable' WHERE job_id = ?1", [id]);
    w.you_said(id, "先別合，還要加匯出");
    let o = p.run(&["job", "show", &id.to_string()]);
    assert_eq!(o.code, Some(0), "{}{}", o.out, o.err);
    assert!(!o.out.contains(&format!("job retry {id} ")), "{}", o.out);
    let want = "要它往下走：你在〔對話〕說的話還有 1 句沒有 AI 照做，到新首頁這件的面板看過再按";
    assert!(o.out.contains(want), "{}", o.out);
    let seen = store_common::readable(w.reader.job(id).unwrap().unwrap())
        .row
        .version;
    // AI 讀過、沒有人分過的也一樣不叫人跑它：跑了不收。
    w.all_heard(id);
    let o = p.run(&["job", "show", &id.to_string()]);
    assert!(!o.out.contains(&format!("job retry {id} ")), "{}", o.out);
    let want = "要它往下走：你在〔對話〕說的話有 1 句沒有人看過談定了沒";
    assert!(o.out.contains(want), "{}", o.out);
    let unheard = "UPDATE chat SET run = NULL, delivered_at = NULL WHERE job_id = ?1";
    w.exec(unheard, [id]);
    // 放掉寫入權，指令才寫得進去。
    drop(w);
    let o = p.run(&["job", "retry", &id.to_string(), "--seen", &seen.to_string()]);
    assert_eq!(o.code, Some(1), "{}{}", o.out, o.err);
    assert!(
        o.out.contains("沒有照做：你在〔對話〕說的話還有 1 句"),
        "{}",
        o.out
    );
    // 送回去修照收，印的是真的退到的那格（寫程式），不是表上合併那格寫的等檢查。
    let (n, seen) = (id.to_string(), seen.to_string());
    let o = p.run(&["job", "retry", &n, "--seen", &seen, "--send-back", "照改"]);
    assert_eq!(o.code, Some(0), "{}{}", o.out, o.err);
    assert!(o.out.contains("退到第 1 格 code，"), "{}", o.out);
}

/// 沒做完又被暫停的（資料夾還在）：`job retry` 不收，`job show` 不叫人跑它，只叫人先按開始。
#[test]
fn show_does_not_offer_a_retry_that_would_be_refused() {
    use foreman_core::decide::Event;
    let p = site("show-paused");
    let table =
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples/tables/code-change.toml");
    let o = p.run(&[
        "job",
        "new",
        table.to_str().unwrap(),
        "--project",
        "foreman",
        "--title",
        "暫停",
        "--given",
        "touches_ui=false",
        "--given",
        "risk=low",
        "--risk-why",
        "只改一句話",
        "--now",
    ]);
    assert_eq!(o.code, Some(0), "{}{}", o.out, o.err);
    let runs = p.dir.join("data/foreman.db-runs");
    std::fs::create_dir_all(&runs).unwrap();
    std::fs::write(
        runs.join("j1-talks.json"),
        r#"{"format":1,"talks":{"main":"id-main"}}"#,
    )
    .unwrap();
    with_writer(&p.db, |h| {
        store_common::send(
            h,
            1,
            Event::Broken {
                run: 1,
                reason: "做太久".to_string(),
            },
            Actor::Program,
        )
        .unwrap()
    });
    std::fs::create_dir_all(p.dir.join("data/foreman.db-work/j1")).unwrap();
    let o = p.run(&["job", "show", "1"]);
    talks_say(&o.out, "沒做完", 1, 1);
    rusqlite::Connection::open(&p.db)
        .unwrap()
        .execute(
            "UPDATE jobs SET place = 'paused', started = 0, version = version + 1 WHERE id = 1",
            [],
        )
        .unwrap();
    let o = p.run(&["job", "show", "1"]);
    assert!(o.out.contains("還沒按開始。要它動"), "{}", o.out);
    talks_say(&o.out, "暫停", 1, 0);
}

/// 交計畫、風險低時跳過核准的表。
const PLANNED: &str = r#"title = "有計畫"
name = "planned"
format = 4

[facts.risk]
type = "string"
given = true

[[step]]
id = "plan"
kind = "ai"
prompt = "a.md"
gives = ["plan"]

[[step]]
id = "approve-plan"
kind = "gate"
title = "核准計畫"
when = [{ fact = "risk", op = "ne", value = "low" }]
"#;

/// 開工作時就算得出會跳過核准計畫的，沒寫理由開不了（一件都沒進資料檔）；寫了就開。不會跳過的不用寫。
#[test]
fn new_that_would_skip_plan_approval_needs_a_reason() {
    let p = site("new-risk-why");
    std::fs::write(p.dir.join("a.md"), "寫計畫").unwrap();
    let table = p.dir.join("planned.toml");
    std::fs::write(&table, PLANNED).unwrap();
    let new = |risk: &str, extra: &[&str]| {
        let given = format!("risk={risk}");
        let mut args = vec!["job", "new", table.to_str().unwrap()];
        args.extend([
            "--project",
            "demo",
            "--title",
            "匯出待辦",
            "--given",
            &given,
        ]);
        args.extend(extra);
        p.run(&args)
    };
    let o = new("low", &[]);
    assert_eq!(o.code, Some(1), "{}{}", o.out, o.err);
    assert_eq!(
        o.first(),
        "沒有照做：這件會跳過核准計畫（risk 是 low），要用 --risk-why 寫理由才開得了"
    );
    let o = p.run(&["job", "list"]);
    assert!(!o.out.contains("匯出待辦"), "沒開成的不該在：{}", o.out);

    let o = new("high", &[]);
    assert_eq!(o.code, Some(0), "不會跳過的不用理由：{}{}", o.out, o.err);
    let o = new("low", &["--risk-why", "只加一個新指令"]);
    assert_eq!(o.code, Some(0), "{}{}", o.out, o.err);
}

/// 懂多少、要懂到多深：帶 `--now` 就存得住，只給一個也行，沒給是空的。
#[test]
fn new_now_keeps_how_deep_you_want_to_understand() {
    let p = site("new-grasp");
    let demo = demo();
    let base = ["job", "new", demo.to_str().unwrap(), "--project", "demo"];
    let more = ["--title", "匯出", "--given", "extra=false", "--now"];
    for (flags, want) in [
        (&["--know", "none", "--depth", "deep"][..], "none|deep"),
        (&["--depth", "deep"][..], "-|deep"),
        (&["--know", "full"][..], "full|-"),
        (&[][..], "-|-"),
    ] {
        let o = p.run(&[&base[..], &more, flags].concat());
        assert_eq!(o.code, Some(0), "{flags:?}：{}{}", o.out, o.err);
        let sql = "SELECT coalesce(know, '-') || '|' || coalesce(depth, '-') FROM jobs ORDER BY id DESC LIMIT 1";
        let db = rusqlite::Connection::open(&p.db).unwrap();
        let got: String = db.query_row(sql, [], |r| r.get(0)).unwrap();
        assert_eq!(got, want, "{flags:?}");
    }
}

/// 工作類型：給了用給的，沒給用步驟表寫的，開好那句印得出是哪種；表沒寫又沒給就不開、講要加什麼。
/// 以前格式的表不擋；字打錯先擋。
#[test]
fn new_keeps_which_kind_of_work_it_is() {
    let p = site("new-type");
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tables");
    let table = |name: &str| root.join(format!("{name}.toml")).display().to_string();
    let new = |table: &str, flags: &[&str]| {
        let base = [
            "job",
            "new",
            table,
            "--project",
            "demo",
            "--title",
            "量一次",
        ];
        p.run(&[&base[..], flags].concat())
    };
    let kind = || -> String {
        let sql = "SELECT coalesce(work_type, '-') FROM jobs ORDER BY id DESC LIMIT 1";
        let db = rusqlite::Connection::open(&p.db).unwrap();
        db.query_row(sql, [], |r| r.get(0)).unwrap()
    };
    let (report, topic) = (table("report"), table("topic"));
    let o = new(&report, &["--now"]);
    assert_eq!(o.code, Some(2), "{}{}", o.out, o.err);
    assert_eq!(
        o.err.trim(),
        "沒有開：看不出這件是哪一種工作，加 --type measure（量測與實驗）或 --type document（文件與視覺產出）"
    );
    assert!(!p.db.exists(), "沒開成不該建資料檔");
    // 自己寫的表可能是任何一種：五種都列。
    let own = p.db.with_file_name("own.toml");
    let text = "format = 16\nname = \"own\"\ntitle = \"x\"\n\n[[step]]\nid = \"g\"\nkind = \"gate\"\ntitle = \"看\"\n";
    std::fs::create_dir_all(own.parent().unwrap()).unwrap();
    std::fs::write(&own, text).unwrap();
    let o = new(&own.display().to_string(), &[]);
    assert_eq!(o.code, Some(2), "{}{}", o.out, o.err);
    for code in ["feature", "fix", "topic", "measure", "document"] {
        assert!(o.err.contains(&format!("--type {code}（")), "{}", o.err);
    }
    let o = new(&topic, &["--type", "bug"]);
    assert_eq!(o.code, Some(2));
    assert!(
        o.err.contains("--type 要寫 feature（功能開發）"),
        "{}",
        o.err
    );

    let demo = demo();
    for (table, flags, want, said) in [
        (
            &report,
            &["--type", "measure", "--now"][..],
            "measure",
            "，量測與實驗",
        ),
        (
            &report,
            &["--type", "document"][..],
            "document",
            "，文件與視覺產出",
        ),
        (&topic, &[][..], "topic", "，討論與選型"),
        (&topic, &["--type", "fix"][..], "fix", "，修正錯誤"),
        (&topic, &["--type", "feature"][..], "feature", "，功能開發"),
        (
            &demo.display().to_string(),
            &["--given", "extra=false"][..],
            "-",
            "",
        ),
    ] {
        let o = new(table, flags);
        assert_eq!(o.code, Some(0), "{flags:?}：{}{}", o.out, o.err);
        assert_eq!(kind(), want, "{flags:?}");
        assert!(o.out.contains(&format!("「量一次」{said}")), "{}", o.out);
    }
    // 沒給時看標題：印的跟存的是同一種。
    let small = table("small-fix");
    for (title, want, said) in [
        ("docs(x): 說明", "document", "文件與視覺產出"),
        ("算錯", "fix", "修正錯誤"),
    ] {
        let o = p.run(&["job", "new", &small, "--project", "demo", "--title", title]);
        assert_eq!(o.code, Some(0), "{}{}", o.out, o.err);
        assert_eq!(kind(), want);
        assert!(o.out.contains(&format!("「{title}」，{said}")), "{}", o.out);
    }
}

/// 目標、說明、理由存得住、`job show` 看得到；沒給的不印，給空白打錯、什麼都不建。
#[test]
fn new_keeps_purpose_about_and_risk_reason() {
    let p = site("new-brief");
    let demo = demo();
    let base = [
        "job",
        "new",
        demo.to_str().unwrap(),
        "--project",
        "demo",
        "--title",
        "匯出",
    ];
    let given = ["--given", "extra=false"];
    for flag in ["--purpose", "--about", "--risk-why"] {
        let o = p.run(&[&base[..], &given, &[flag, "　"]].concat());
        assert_eq!(o.code, Some(2), "{flag} 給空白：{}{}", o.out, o.err);
        assert!(o.err.contains(flag), "要說是哪個：{}", o.err);
        assert!(!p.db.exists(), "{flag} 給空白時不該建資料檔");
    }
    let brief = [
        "--purpose",
        " 待辦清單能匯出成表格檔 ",
        "--about",
        "每週要貼進週報",
        "--risk-why",
        "只加一個新指令",
    ];
    let o = p.run(&[&base[..], &given, &brief].concat());
    assert_eq!(o.code, Some(0), "{}{}", o.out, o.err);
    let o = p.run(&["job", "show", "1"]);
    for want in [
        "目標：待辦清單能匯出成表格檔\n",
        "說明：每週要貼進週報\n",
        "風險的理由：只加一個新指令\n",
    ] {
        assert!(o.out.contains(want), "少了「{want}」：{}", o.out);
    }
    // 你改過風險之後，那份理由寫成當時標高的理由，不會讀成改低的理由。
    let note = r#"{"kind":"risk_set","from":"high","to":"low"}"#;
    rusqlite::Connection::open(&p.db)
        .unwrap()
        .execute(
            "INSERT INTO history (job_id, seq, at, version, actor, note) SELECT 1, max(seq) + 1, max(at), max(version), 'web', ?1 FROM history WHERE job_id = 1",
            [note],
        )
        .unwrap();
    let o = p.run(&["job", "show", "1"]);
    let want = "\n開工作時標高的理由：只加一個新指令\n";
    assert!(o.out.contains(want), "少了「{want}」：{}", o.out);
    let o = p.run(&[&base[..], &given].concat());
    assert_eq!(o.code, Some(0), "{}{}", o.out, o.err);
    let o = p.run(&["job", "show", "2"]);
    assert!(!o.out.contains("目標："), "沒給的不印：{}", o.out);
}

/// 誰下的指令收不收（`who`）：工作裡的 AI 下的寫入一律不收；編輯器裡的 AI 開得了工作、按得了開始，
/// 核准、放棄、換版不收；你本人照收。不收的什麼都沒寫。拿掉 `Door::gate` 這支紅。
#[test]
fn who_runs_a_command_decides_whether_it_is_taken() {
    let p = site("who");
    let table = demo();
    let new = [
        "job",
        "new",
        table.to_str().unwrap(),
        "--project",
        "foreman",
        "--title",
        "t",
        "--given",
        "extra=false",
    ];
    let o = p.run_by("job", &new);
    assert_eq!(o.code, Some(2), "{}{}", o.out, o.err);
    assert_eq!(
        o.first_err(),
        "不收：這是工作裡的 AI 下的指令（測試指定）。工作裡的 AI 下的寫入一律不收；核准、退回、換步驟表、取配對碼只收你本人在自己的終端機下，或在新首頁按。"
    );
    assert!(!p.db.exists(), "工作裡的 AI 被擋，卻建出了資料檔");

    let o = p.run_by("editor", &new);
    assert_eq!(o.code, Some(0), "{}{}", o.out, o.err);
    let o = p.run_by("editor", &["job", "start", "1", "--seen", "1"]);
    assert_eq!(o.code, Some(0), "{}{}", o.out, o.err);
    let version = || {
        readable(Reader::open(&p.db).unwrap().job(1).unwrap().unwrap())
            .row
            .version
    };
    assert_eq!(version(), 3);
    for (who, args) in [
        ("editor", &["job", "approve", "1", "--seen", "3"][..]),
        (
            "editor",
            &["job", "reject", "1", "--seen", "3", "--note", "不對"],
        ),
        (
            "editor",
            &["job", "drop", "1", "--seen", "3", "--reason", "重複"],
        ),
        (
            "editor",
            &[
                "job", "switch", "1", "--seen", "3", "--to", "1", "--why", "換",
            ],
        ),
        (
            "editor",
            &["job", "switch-back", "1", "--seen", "3", "--why", "換回"],
        ),
        ("job", &["job", "approve", "1", "--seen", "3"]),
        (
            "job",
            &["job", "drop", "1", "--seen", "3", "--reason", "重複"],
        ),
    ] {
        let o = p.run_by(who, args);
        assert_eq!(o.code, Some(2), "{who} {args:?}：{}{}", o.out, o.err);
        let want = if who == "editor" {
            "不收：這是編輯器裡的 AI 下的指令（測試指定）。核准這類只收你本人：請使用者在自己的終端機下，或在新首頁按。"
        } else {
            "不收：這是工作裡的 AI 下的指令（測試指定）。"
        };
        assert!(o.first_err().starts_with(want), "{who} {args:?}：{}", o.err);
        assert_eq!(version(), 3, "{who} {args:?} 被擋卻寫了");
    }
    let o = p.run_by("person", &["job", "approve", "1", "--seen", "3"]);
    assert_eq!(o.code, Some(0), "{}{}", o.out, o.err);
    assert_eq!(version(), 4);
}

/// 歷史裡插進 AI 被擋下的動作：照時間、沒有序號；同一時間歷史先印；比最後一筆歷史晚的（正在跑的那一格）印在結尾；
/// 一次執行超過 20 筆的只寫還有幾筆與全部在哪個檔。這裡的歷史都記在固定的 `NOW`。
#[test]
fn show_puts_denied_actions_into_the_history_by_time() {
    use foreman::store::chat::RunChat;
    use foreman::store::denials::Denied;
    use foreman::store::{Ledger, LedgerAct};
    use store_common::{NOW, started_walk_job};
    let p = site("show-denied");
    std::fs::create_dir_all(p.db.parent().unwrap()).unwrap();
    with_writer(&p.db, |h| {
        let job = h.open_job(started_walk_job("擋下", false)).unwrap();
        let d = |n: u64, at: i64| Denied {
            n,
            at,
            tool: "Bash".to_string(),
            what: format!("動作{n}"),
            layer: "list".to_string(),
            rule: Some("demo-merge".to_string()),
            ..Denied::default()
        };
        let mut denied = vec![d(1, NOW - 1), d(2, NOW)];
        denied.extend((3..=22).map(|n| d(n, NOW + 1)));
        let write = Ledger::Chat(RunChat {
            run: 1,
            denied,
            ..RunChat::default()
        });
        h.ledger(LedgerAct { job, run: 1, write }).unwrap();
    });
    let o = p.run(&["job", "show", "1"]);
    assert_eq!(o.code, Some(0), "{}{}", o.out, o.err);
    let lines: Vec<&str> = o
        .out
        .lines()
        .skip_while(|l| !l.starts_with("歷史（"))
        .collect();
    assert!(
        lines[0].contains("「擋下」是 AI 的動作沒被執行"),
        "{}",
        o.out
    );
    assert!(lines[1].starts_with("      ") && lines[1].contains("  擋下  第 1 格"));
    assert!(lines[1].ends_with("嘗試執行指令：動作1"), "{}", o.out);
    assert_eq!(lines[2].trim(), "由系統清單拒絕（規則 demo-merge）");
    assert!(
        lines[3].trim_start().starts_with("1  "),
        "同一時間歷史先印：{}",
        o.out
    );
    let at = |what: &str| lines.iter().position(|l| l.ends_with(what)).unwrap();
    let last_history = lines
        .iter()
        .rposition(|l| l.get(..4).is_some_and(|n| n.trim().parse::<u32>().is_ok()))
        .unwrap();
    assert!(
        at("動作2") > last_history && at("動作3") > at("動作2"),
        "{}",
        o.out
    );
    assert!(!o.out.contains("動作21"), "{}", o.out);
    assert!(
        o.out.contains("執行編號 1 另外還擋了 2 筆，全部在 ") && o.out.contains("j1-r1/asks.jsonl"),
        "{}",
        o.out
    );
}

/// `job show` 印的歷史那一段，每一行的「多久以前」換成「某時」（這裡的紀錄都記在固定的 `NOW` 前後）。
fn whole_history(p: &Site) -> String {
    let o = p.run(&["job", "show", "1"]);
    assert_eq!(o.code, Some(0), "{}{}", o.out, o.err);
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap();
    let now = i64::try_from(now.as_millis()).unwrap();
    let ago = foreman::cmd_job::text::ago(now, store_common::NOW);
    (o.out.lines().skip_while(|l| !l.starts_with("歷史（")))
        .take_while(|l| l.starts_with("歷史（") || l.starts_with("  "))
        .map(|l| l.replacen(&ago, "某時", 1) + "\n")
        .collect()
}

/// 派過小幫手的工作整段比對：照時間、第幾個、做什麼、怎麼結束；小幫手被擋的寫得出是它。
/// 執行資料夾整個刪掉再印一次，一字不差。沒派過的（有擋下）跟還沒有這一段之前一字不差。
#[test]
fn show_puts_helpers_into_the_history() {
    use foreman::store::chat::RunChat;
    use foreman::store::denials::Denied;
    use foreman::store::helpers::{HelperEnd, HelperNote};
    use foreman::store::{Act, Actor, Ledger, LedgerAct};
    use foreman_core::decide::Event;
    use store_common::{NOW, started_walk_job};
    let denied = |agent: Option<&str>| Denied {
        n: 1,
        at: NOW + 3,
        tool: "Bash".to_string(),
        what: "gh pr merge 4".to_string(),
        layer: "list".to_string(),
        rule: Some("git-remote-write".to_string()),
        why: Some("合併由控制程式做".to_string()),
        agent: agent.map(str::to_string),
        ..Denied::default()
    };
    let make = |p: &Site, chat: RunChat| {
        std::fs::create_dir_all(p.db.parent().unwrap()).unwrap();
        with_writer(&p.db, |h| {
            let job = h.open_job(started_walk_job("小幫手", false)).unwrap();
            let write = Ledger::Chat(RunChat { run: 1, ..chat });
            h.ledger(LedgerAct { job, run: 1, write }).unwrap();
            let reason = "AI 出錯".to_string();
            let event = Event::Broken { run: 1, reason };
            h.apply(Act::new(job, event, Actor::Program)).unwrap();
        });
    };
    let helper = |nth: i64, what: &str, end: Option<(&str, Option<bool>, Option<i64>, i64)>| {
        let end = end.map(|(status, reported, tools, ms)| HelperEnd {
            at: NOW + 9,
            from: "line".to_string(),
            status: Some(status.to_string()),
            reported,
            tools,
            ms: Some(ms),
        });
        HelperNote {
            nth,
            kind: "Explore".to_string(),
            what: what.to_string(),
            started_at: Some(NOW + nth),
            end,
        }
    };
    let p = site("show-helpers");
    let helpers = vec![
        helper(
            1,
            "找誰用到匯出指令",
            Some(("completed", Some(true), Some(14), 192_000)),
        ),
        helper(
            2,
            "挑計畫的毛病",
            Some(("completed", Some(false), Some(6), 65_000)),
        ),
        helper(
            3,
            "讀一遍挑看不懂的地方",
            Some(("failed", None, None, 8_000)),
        ),
        helper(4, "查舊的做法", None),
    ];
    make(
        &p,
        RunChat {
            helpers,
            denied: vec![denied(Some("a1"))],
            ..RunChat::default()
        },
    );
    let folder = foreman::cmd_run::runs_dir(&p.db).join("j1-r1");
    std::fs::create_dir_all(&folder).unwrap();
    std::fs::write(folder.join("helpers.jsonl"), "").unwrap();
    let got = whole_history(&p);
    let steps = "第 1 格 plan（執行編號 1）";
    let tail: String = [
        (
            "小幫手",
            "第 1 個：找誰用到匯出指令",
            "做完了；花 3 分 12 秒、用了 14 次工具",
        ),
        (
            "小幫手",
            "第 2 個：挑計畫的毛病",
            "做完了但沒交回報，AI 拿不到它查到的東西；花 1 分 5 秒、用了 6 次工具",
        ),
        (
            "小幫手",
            "第 3 個：讀一遍挑看不懂的地方",
            "沒做完：它自己出錯；花 8 秒",
        ),
        (
            "擋下",
            "小幫手嘗試執行指令：gh pr merge 4",
            "由系統清單拒絕：合併由控制程式做（規則 git-remote-write）",
        ),
        ("小幫手", "第 4 個：查舊的做法", "沒做完：跟著 AI 一起停了"),
    ]
    .iter()
    .map(|(who, a, b)| format!("      某時  {who}  {steps}{a}\n                      {b}\n"))
    .collect();
    let head = "歷史（誰按的：指令／網頁／程式；「擋下」是 AI 的動作沒被執行；「小幫手」是 AI 另外叫來幫忙的 AI）：\n";
    assert!(
        got.starts_with(head) && got.ends_with(&tail),
        "{got}\n要的結尾：\n{tail}"
    );
    std::fs::remove_dir_all(foreman::cmd_run::runs_dir(&p.db)).unwrap();
    assert_eq!(whole_history(&p), got);

    let p = site("show-no-helpers");
    make(
        &p,
        RunChat {
            denied: vec![denied(None)],
            ..RunChat::default()
        },
    );
    // 這一段是加小幫手之前的程式印的原文，不要照新的輸出改。
    let before = "\
歷史（誰按的：指令／網頁／程式；「擋下」是 AI 的動作沒被執行）：
   1  某時  程式  開了
   2  某時  程式  開始走
   3  某時  程式  第 1 格 plan 開始做（第 1 次進這一格，執行編號 1），模型沒寫
   4  某時  程式  第 1 格 plan 停下等你：沒做完：AI 出錯
      某時  擋下  第 1 格 plan（執行編號 1）嘗試執行指令：gh pr merge 4
                      由系統清單拒絕：合併由控制程式做（規則 git-remote-write）
";
    assert_eq!(whole_history(&p), before);
}

/// 另一個 AI 看過有沒有卡住的工作整段比對：開頭那句多一種說明、照決定派它去看的時刻插進歷史、第二行起縮排；
/// 這次執行還在跑、還沒派出去的過了最晚時間照實寫。不用看了的那列不印；沒有任何一列的跟加這一段之前一字不差。
#[test]
fn show_puts_stall_looks_into_the_history() {
    use foreman::store::stall::{Key, Ring, StallWrite, State};
    use foreman::worker::stall::Look;
    use store_common::{NOW, started_walk_job};
    let key = |mark: i64| Key {
        job: 1,
        run: 1,
        ring: Ring::Quiet,
        mark,
    };
    let set = |key, state, now| StallWrite::Set {
        key,
        state,
        look: (state == State::Done).then_some(Look::Stuck),
        found: (state == State::Done).then(|| "最後是 flock\n之後沒輸出\u{1b}[2J".to_string()),
        advice: (state == State::Done).then(|| "停掉重做".to_string()),
        why: None,
        no_fault: false,
        now,
    };
    let make = |p: &Site, looks: bool| {
        std::fs::create_dir_all(p.db.parent().unwrap()).unwrap();
        with_writer(&p.db, |h| {
            h.open_job(started_walk_job("看卡住", false)).unwrap();
            if !looks {
                return;
            }
            // 看完一次（花 2 分 13 秒）、一段不用看了、一段還沒派出去。
            let seen = key(NOW - 900_000);
            assert!(
                h.stall(StallWrite::Queue {
                    detail: None,
                    key: seen,
                    now: NOW + 1
                })
                .unwrap()
            );
            assert!(h.stall(set(seen, State::Running, NOW + 2)).unwrap());
            assert!(h.stall(set(seen, State::Done, NOW + 133_002)).unwrap());
            let skipped = key(NOW - 800_000);
            assert!(
                h.stall(StallWrite::Queue {
                    detail: None,
                    key: skipped,
                    now: NOW + 3
                })
                .unwrap()
            );
            assert!(h.stall(set(skipped, State::Skipped, NOW + 4)).unwrap());
            let waiting = key(NOW - 700_000);
            assert!(
                h.stall(StallWrite::Queue {
                    detail: None,
                    key: waiting,
                    now: NOW + 5
                })
                .unwrap()
            );
        });
    };
    let p = site("show-stalls");
    make(&p, true);
    let place = "第 1 格 plan（執行編號 1）另一個 AI 看有沒有卡住";
    let want = format!(
        "\
歷史（誰按的：指令／網頁／程式；「看卡住」是另一個 AI 看這一步有沒有卡住）：
   1  某時  程式  開了
   2  某時  程式  開始走
   3  某時  程式  第 1 格 plan 開始做（第 1 次進這一格，執行編號 1）
      某時  看卡住  {place}：15 分 0 秒沒有新動作
                      看完（花 2 分 13 秒），判斷：卡住了（這是它的看法）
                      查到：最後是 flock
                        之後沒輸出 [2J
                      建議：停掉重做
      某時  看卡住  {place}：11 分 40 秒沒有新動作
                      還沒派出去，已經過了預計時間，還沒有結果
"
    );
    assert_eq!(whole_history(&p), want);

    let p = site("show-no-stalls");
    make(&p, false);
    // 這一段是加看卡住之前的程式印的原文，不要照新的輸出改。
    let before = "\
歷史（誰按的：指令／網頁／程式）：
   1  某時  程式  開了
   2  某時  程式  開始走
   3  某時  程式  第 1 格 plan 開始做（第 1 次進這一格，執行編號 1）
";
    assert_eq!(whole_history(&p), before);
}

/// 按過重試的工作：每次執行的看卡住都印，各接在自己那次執行；只有現在在跑那次還沒派出去的才說過了預計時間，
/// 舊的那次停了就不再等它。拿掉每次執行各讀一次（只讀最後一次）、舊的也接最晚時間都紅。
#[test]
fn show_puts_stall_looks_of_every_run() {
    use foreman::store::stall::{Key, Ring, StallWrite};
    use foreman::store::{Act, Actor};
    use foreman_core::decide::Event;
    use store_common::{NOW, started_walk_job};
    let p = site("show-stalls-retried");
    std::fs::create_dir_all(p.db.parent().unwrap()).unwrap();
    with_writer(&p.db, |h| {
        let job = h.open_job(started_walk_job("看卡住重試", false)).unwrap();
        let queue = |run, mark, now| {
            let key = Key {
                job,
                run,
                ring: Ring::Quiet,
                mark,
            };
            assert!(
                h.stall(StallWrite::Queue {
                    detail: None,
                    key,
                    now
                })
                .unwrap()
            );
        };
        queue(1, NOW - 900_000, NOW + 1);
        let reason = "AI 出錯".to_string();
        h.apply(Act::new(
            job,
            Event::Broken { run: 1, reason },
            Actor::Program,
        ))
        .unwrap();
        h.apply(Act::new(job, Event::Retry { run: 2 }, Actor::Program))
            .unwrap();
        queue(3, NOW - 600_000, NOW + 5);
    });
    let old = "第 1 格 plan（執行編號 1）另一個 AI 看有沒有卡住";
    let new = "第 1 格 plan（執行編號 3）另一個 AI 看有沒有卡住";
    let got = whole_history(&p);
    let old_lines = format!(
        "      某時  看卡住  {old}：15 分 0 秒沒有新動作\n                      還沒派出去\n"
    );
    let new_lines = format!(
        "      某時  看卡住  {new}：10 分 0 秒沒有新動作\n                      還沒派出去，已經過了預計時間，還沒有結果\n"
    );
    assert!(
        got.contains(&old_lines) && got.ends_with(&new_lines),
        "{got}\n要有：\n{old_lines}\n結尾要是：\n{new_lines}"
    );
}

/// 上面的統籌工作勾著〔子工作計畫審查通過後直接執行〕：拿掉標記不說「照舊停下等使用者核准」；沒勾時照說。
#[test]
fn taking_the_mark_off_under_a_ticked_lead_does_not_promise_a_stop() {
    for ticked in [true, false] {
        let p = site(&format!("hold-plan-lead-{ticked}"));
        std::fs::write(p.dir.join("a.md"), "交 `look_first`。").unwrap();
        let lead = p.dir.join("lead.toml");
        let text = "format = 12\nname = \"lead\"\ntitle = \"統籌\"\n\n[[step]]\nid = \"run\"\nkind = \"children\"\nopen = true\n";
        std::fs::write(&lead, text).unwrap();
        let table = p.dir.join("planned.toml");
        let gate = "[[step]]\nid = \"approve-plan\"";
        let review =
            "[[step]]\nid = \"review\"\nkind = \"ai\"\nprompt = \"a.md\"\ngives = [\"review\"]\n\n";
        let text = (PLANNED.replace(gate, &format!("{review}{gate}"))).replace(
            "title = \"核准計畫\"\n",
            "title = \"核准計畫\"\nask = \"approve_plan\"\n",
        );
        std::fs::write(&table, text).unwrap();
        let ok = |args: &[&str]| {
            let o = p.run(args);
            assert_eq!(o.code, Some(0), "{}{}", o.out, o.err);
            o
        };
        let to = ["--project", "demo", "--title", "一件", "--now"];
        ok(&[&["job", "new", lead.to_str().unwrap()], &to[..]].concat());
        let under = ["--under", "1", "--given", "risk=high"];
        ok(&[&["job", "new", table.to_str().unwrap()], &to[..], &under].concat());
        if ticked {
            let sql = "INSERT INTO grants VALUES (1, 'children_plan', 1, NULL, 'web', 1)";
            let conn = rusqlite::Connection::open(&p.db).unwrap();
            conn.execute(sql, []).unwrap();
        }
        let seen = || {
            let read = Reader::open(&p.db).unwrap().job(2).unwrap().unwrap();
            readable(read).row.version.to_string()
        };
        ok(&["job", "hold-plan", "2", "--seen", &seen(), "--why", "先看"]);
        let o = ok(&["job", "hold-plan", "2", "--seen", &seen(), "--off"]);
        let stops = o.first().contains("計畫照舊停下等使用者核准");
        assert_eq!(stops, !ticked, "{}", o.out);

        // 走到核准計畫、還沒審過、那一關的條件也不成立（直接改狀態）：拿掉也過不了，勾沒勾都要說會停。
        let conn = rusqlite::Connection::open(&p.db).unwrap();
        ok(&["job", "hold-plan", "2", "--seen", &seen(), "--why", "先看"]);
        let gate = "UPDATE jobs SET state = json_set(state, '$.facts.risk', 'low', '$.status', \
             json('{\"kind\":\"waiting_you\",\"step\":2,\"run\":1,\"why\":{\"kind\":\"gate\"}}')), version = version + 1 WHERE id = 2";
        conn.execute(gate, []).unwrap();
        let o = ok(&["job", "hold-plan", "2", "--seen", &seen(), "--off"]);
        let line = o.first();
        assert!(line.contains("；計畫照舊停下等使用者核准"), "{line}");
    }
}

/// `job hold-plan` 從指令走一遍：沒寫原因、兩個都給、舊版本號不收；編輯器裡的 AI 標得上、拿不掉，工作裡的 AI 兩樣都不收；
/// `job show` 印誰標的、為什麼，風險改高的不再接當初標低的理由；使用者本人拿得掉。
#[test]
fn hold_plan_marks_shows_and_only_the_user_takes_it_off() {
    let p = site("hold-plan");
    std::fs::write(p.dir.join("a.md"), "寫計畫").unwrap();
    let table = p.dir.join("planned.toml");
    let text = PLANNED.replace(
        "title = \"核准計畫\"\n",
        "title = \"核准計畫\"\nask = \"approve_plan\"\n",
    );
    std::fs::write(&table, text).unwrap();
    let mut new = vec!["job", "new", table.to_str().unwrap(), "--project", "demo"];
    new.extend(["--title", "匯出待辦", "--given", "risk=low"]);
    new.extend(["--risk-why", "只加一個新指令"]);
    let o = p.run(&new);
    assert_eq!(o.code, Some(0), "{}{}", o.out, o.err);
    let version = || {
        readable(Reader::open(&p.db).unwrap().job(1).unwrap().unwrap())
            .row
            .version
    };
    let seen = version().to_string();
    let base = ["job", "hold-plan", "1", "--seen", &seen];
    let with = |more: &[&'static str]| [&base[..], more].concat();
    for (who, args, code, says) in [
        ("person", with(&[]), 2, "給一個就好"),
        ("person", with(&["--why", "先看", "--off"]), 2, "給一個就好"),
        ("person", with(&["--why", " "]), 2, "--why 不能是空的"),
        ("person", with(&["--off"]), 1, "它沒有標"),
        ("job", with(&["--why", "先看"]), 2, "工作裡的 AI 下的指令"),
    ] {
        let o = p.run_by(who, &args);
        assert_eq!(o.code, Some(code), "{who} {args:?}：{}{}", o.out, o.err);
        let all = format!("{}{}", o.out, o.err);
        assert!(all.contains(says), "{who} {args:?}：{all}");
        assert_eq!(version().to_string(), seen, "{who} {args:?} 不收卻寫了");
    }

    let o = p.run_by("editor", &with(&["--why", "會用到正式帳號"]));
    assert_eq!(o.code, Some(0), "{}{}", o.out, o.err);
    let marked = version();
    assert_eq!(
        o.first(),
        format!("標好了：工作 1「匯出待辦」的計畫要使用者本人看過才開始做（第 {marked} 版）")
    );
    let show = p.run(&["job", "show", "1"]).out;
    for want in [
        "要使用者本人看計畫：編輯器裡的 AI 標了：會用到正式帳號\n",
        "風險：標了要使用者本人看，改成高\n",
    ] {
        assert!(show.contains(want), "少了「{want}」：{show}");
    }
    assert!(!show.contains("只加一個新指令"), "{show}");

    let seen = marked.to_string();
    let off = ["job", "hold-plan", "1", "--off", "--seen", &seen];
    for who in ["editor", "job"] {
        let o = p.run_by(who, &off);
        assert_eq!(o.code, Some(2), "{who}：{}{}", o.out, o.err);
        assert!(o.first_err().starts_with("不收："), "{who}：{}", o.err);
        assert_eq!(version(), marked, "{who} 拿不掉卻寫了");
    }
    let o = p.run_by("person", &off);
    assert_eq!(o.code, Some(0), "{}{}", o.out, o.err);
    assert!(
        o.first().starts_with("拿掉了：工作 1「匯出待辦」"),
        "{}",
        o.out
    );
    assert!(
        o.first().contains("；風險還是高，計畫照舊停下等使用者核准"),
        "{}",
        o.out
    );
    let show = p.run(&["job", "show", "1"]).out;
    assert!(!show.contains("要使用者本人看計畫："), "{show}");
    let left = "風險：標過要使用者本人看而改成高，標記拿掉了，風險沒有改回低\n";
    assert!(show.contains(left), "{show}");
}

/// `job conclusion-seen` 從指令走一遍：少給一樣、空白、太長、舊的版號各說原因；工作裡的 AI 不收，編輯器裡的 AI 收；
/// `job show` 印第幾版、看過沒有、AI 記的那句；停在這一關時核准指令連使用者本人下的也不收。
#[test]
fn conclusion_seen_is_recorded_shown_and_never_approves_by_command() {
    let mut w = web_store::World::empty("cli-job-conclusion");
    let id = w.open("a", "搜尋要不要換引擎", web_store::SEE_FLOW, true);
    w.pass(id, Default::default(), serde_json::json!({}));
    w.text(id, 1, "handoff", "先不換引擎。");
    w.text(id, 2, "handoff", "先不換引擎：慢的是排序。");
    let p = Site {
        dir: w.dir.clone(),
        db: w.db.clone(),
    };
    drop(w);
    let version = || {
        let r = readable(Reader::open(&p.db).unwrap().job(id).unwrap().unwrap());
        (r.row.version, r.row.job.status)
    };
    let before = version();
    let job = id.to_string();
    let show = || p.run(&["job", "show", &job]).out;
    assert!(
        show().contains("\n結論第 2 版，還沒給使用者看過\n"),
        "{}",
        show()
    );

    let base = ["job", "conclusion-seen", &job];
    let long = "長".repeat(501);
    let bad: [(&str, &[&str], i32, &str); 8] = [
        ("editor", &["--said", "可以"], 2, "要給 --n"),
        ("editor", &["--n", "2"], 2, "要給 --said"),
        ("editor", &["--n", "二", "--said", "可以"], 2, "正整數"),
        ("editor", &["--n", "2", "--said", " "], 1, "空白"),
        ("editor", &["--n", "2", "--said", &long], 1, "最多 500 個"),
        (
            "editor",
            &["--n", "1", "--said", "可以"],
            1,
            "沒有照做：現在是第 2 版，先再接手一次、把新的那版給他看。\n",
        ),
        (
            "job",
            &["--n", "2", "--said", "可以"],
            2,
            "工作裡的 AI 下的指令",
        ),
        (
            "editor",
            &["--n", "2", "--said", "可以", "--off"],
            2,
            "--off",
        ),
    ];
    for (who, more, code, says) in bad {
        let o = p.run_by(who, &[&base[..], more].concat());
        let all = format!("{}{}", o.out, o.err);
        assert_eq!(o.code, Some(code), "{who} {more:?}：{all}");
        assert!(all.contains(says), "{who} {more:?}：{all}");
    }
    assert!(show().contains("還沒給使用者看過"), "不收卻記了");

    let good = [&base[..], &["--n", "2", "--said", "可以"]].concat();
    let o = p.run_by("editor", &good);
    assert_eq!(o.code, Some(0), "{}{}", o.out, o.err);
    let first = o.first().to_string();
    assert!(
        first.starts_with("記好了：工作 ")
            && first.ends_with(
                " 的結論第 2 版給使用者看過了。這不算接受結論，請他到面板按〔接受結論〕。"
            ),
        "{first}"
    );
    let line = show();
    let line = (line.lines()).find(|l| l.starts_with("結論第")).unwrap();
    assert!(
        line.starts_with("結論第 2 版給使用者看過（") && line.ends_with("，AI 記的：可以）"),
        "{line}"
    );

    let seen = before.0.to_string();
    for (who, code, says) in [
        (
            "person",
            1,
            "沒有照做：看結論這一關只在網頁按〔接受結論〕才收。",
        ),
        ("editor", 2, "編輯器裡的 AI 下的指令"),
        ("job", 2, "工作裡的 AI 下的指令"),
    ] {
        let o = p.run_by(who, &["job", "approve", &job, "--seen", &seen]);
        let all = format!("{}{}", o.out, o.err);
        assert_eq!(o.code, Some(code), "{who}：{all}");
        assert!(all.contains(says), "{who}：{all}");
    }
    assert_eq!(version(), before, "工作不該有任何變動");
}

/// 計畫已經過了才標：指令與 `job show` 都講明正在做的不受影響、退回重寫才停。
#[test]
fn hold_plan_after_the_plan_passed_says_so() {
    use foreman::store::Act;
    let p = site("hold-plan-late");
    std::fs::write(p.dir.join("a.md"), "寫計畫").unwrap();
    let table = p.dir.join("planned.toml");
    let text = PLANNED.replace(
        "title = \"核准計畫\"\n",
        "title = \"核准計畫\"\nask = \"approve_plan\"\n",
    ) + "\n[[step]]\nid = \"code\"\nkind = \"ai\"\nprompt = \"a.md\"\n";
    std::fs::write(&table, text).unwrap();
    let mut new = vec!["job", "new", table.to_str().unwrap(), "--project", "demo"];
    new.extend(["--title", "匯出待辦", "--given", "risk=low", "--now"]);
    new.extend(["--risk-why", "只加一個新指令"]);
    let o = p.run(&new);
    assert_eq!(o.code, Some(0), "{}{}", o.out, o.err);
    let row = || readable(Reader::open(&p.db).unwrap().job(1).unwrap().unwrap()).row;
    let run = row().job.status.run().unwrap();
    with_writer(&p.db, |h| {
        let done = store_common::passed(run, None);
        h.apply(Act::new(1, done, foreman::store::Actor::Program))
            .unwrap();
    });
    let seen = row().version.to_string();
    let o = p.run(&["job", "hold-plan", "1", "--seen", &seen, "--why", "先看"]);
    let late = "這份計畫已經過了，正在做的不受影響；退回重寫時才會停下給使用者看";
    assert_eq!(o.code, Some(0), "{}{}", o.out, o.err);
    assert!(o.first().contains(late), "{}", o.out);
    let show = p.run(&["job", "show", "1"]).out;
    assert!(show.contains(late), "{show}");
    let seen = row().version.to_string();
    let o = p.run(&["job", "hold-plan", "1", "--seen", &seen, "--off"]);
    assert!(!o.first().contains("照舊停下"), "{}", o.out);
}

/// 拿掉標記之後，勾著〔計畫審查通過後直接執行〕的計畫審過就會往下做，不能說「照舊停下」；沒勾的才說。
#[test]
fn taking_the_mark_off_with_the_plan_ticked_does_not_promise_a_stop() {
    let text = PLANNED
        .replace(
            "title = \"核准計畫\"\n",
            "title = \"核准計畫\"\nask = \"approve_plan\"\n",
        )
        .replace(
            "[[step]]\nid = \"approve-plan\"",
            "[[step]]\nid = \"review\"\nkind = \"ai\"\nprompt = \"a.md\"\ngives = [\"review\"]\n\n[[step]]\nid = \"approve-plan\"",
        );
    for tick in [true, false] {
        let p = site(&format!("hold-off-tick-{tick}"));
        std::fs::write(p.dir.join("a.md"), "寫計畫").unwrap();
        let table = p.dir.join("planned.toml");
        std::fs::write(&table, &text).unwrap();
        let mut new = vec!["job", "new", table.to_str().unwrap(), "--project", "demo"];
        new.extend(["--title", "匯出待辦", "--given", "risk=high", "--now"]);
        let o = p.run(&new);
        assert_eq!(o.code, Some(0), "{}{}", o.out, o.err);
        if tick {
            let sql = "INSERT INTO grants VALUES (1, 'plan', 1, NULL, 'web', 1)";
            let db = rusqlite::Connection::open(&p.db).unwrap();
            db.execute(sql, []).unwrap();
        }
        for more in [&["--why", "先看"][..], &["--off"]] {
            let row = readable(Reader::open(&p.db).unwrap().job(1).unwrap().unwrap()).row;
            let seen = row.version.to_string();
            let o = p.run(&[&["job", "hold-plan", "1", "--seen", &seen], more].concat());
            assert_eq!(o.code, Some(0), "{}{}", o.out, o.err);
            if more == ["--off"] {
                assert_eq!(o.first().contains("照舊停下"), !tick, "{}", o.out);
            }
        }
    }
}

/// 主線從登記到開工作每一句印的字：照專案帶的、明寫的、舊名字、看不出來的。
#[test]
fn a_new_job_says_which_mainline_it_took() {
    let p = site("mainline");
    let db = p.db.display().to_string();
    let run = |args: &[&str], code: i32| {
        let o = p.run(args);
        assert_eq!(o.code, Some(code), "{args:?}：{}{}", o.out, o.err);
        o.out
    };
    let set = |args: &[&str]| run(&[&["mainline", "set"], args].concat(), 0);
    let table = demo();
    let new = |project: &str, more: &[&str], code: i32| {
        let mut args = vec!["job", "new", table.to_str().unwrap(), "--title", "試"];
        args.extend(["--given", "extra=false", "--project", project]);
        run(&[&args, more].concat(), code)
    };

    assert_eq!(
        run(&["mainline", "list"], 0),
        format!(
            "還沒登記過主線，開工作時不查。登記：foreman mainline set <名字> --project <專案> --db {db}\n"
        )
    );
    let out = new("書店", &[], 0);
    assert!(!out.contains("主線"), "一條都沒登記過就不提：{out}");

    assert_eq!(
        set(&["書店線", "--project", "書店", "--old", "P1=舊書店線"]),
        // 登記之前開的那件主線空白，同一筆補上。
        "登記好了，新的一條：書店線，書店 沒寫主線的新工作都掛這條\n補上主線 1 件：1\n"
    );
    assert_eq!(set(&["工具線"]), "登記好了，新的一條：工具線\n");
    // 同一個寫兩次，只印一次。
    let twice = ["--project", "打錯", "--project", "書店"].repeat(2);
    assert_eq!(
        set(&[&["工具線"][..], &twice].concat()),
        "登記好了：工具線，打錯、書店 沒寫主線的新工作都掛這條\n書店 從「書店線」改過來\n\
         還沒有這個專案：打錯。照樣登記了，檢查有沒有打錯\n"
    );
    set(&["書店線", "--project", "書店"]);

    let head = "開好了：工作";
    for (n, more, want) in [
        (2, &[][..], "書店線（照專案帶的）"),
        (3, &["--stream", "工具線"], "工具線"),
        (4, &["--stream", "舊書店線"], "書店線"),
    ] {
        let out = new("書店", more, 0);
        let want = format!("{head} {n}「試」，主線 {want}，還沒決定哪週做");
        assert!(out.starts_with(&want), "{out}");
    }

    let all = "\n      現有：書店線、工具線";
    let again = "加 --stream <主線> 再下一次，並告訴使用者選了哪條。";
    let before = store_common::dump(&p.db);
    let none = format!("沒有開：無法判斷「不分專案」所屬的主線。{again}{all}\n");
    assert_eq!(new("不分專案", &[], 1), none);
    let wrong = format!("沒有開：找不到名為「書點線」的主線。{again}{all}\n");
    assert_eq!(new("書店", &["--stream", "書點線"], 1), wrong);
    let unknown = format!(
        "沒有開：專案「新店」尚未對應主線。{again}{all}\n      \
         這個專案以後都掛同一條的話，先 foreman mainline set <主線> --project '新店' --db {db}\n"
    );
    assert_eq!(new("新店", &[], 1), unknown);
    assert_eq!(store_common::dump(&p.db), before, "說沒有開，資料檔卻變了");

    let sql = "UPDATE jobs SET stream = '舊書店線', version = version + 1 WHERE id = 3";
    let conn = rusqlite::Connection::open(&p.db).unwrap();
    assert_eq!(conn.execute(sql, []).unwrap(), 1);
    // 第 1 件登記時補上了；繞過程式弄成空白，看「沒寫主線」那行。
    let sql = "UPDATE jobs SET stream = NULL, version = version + 1 WHERE id = 1";
    assert_eq!(conn.execute(sql, []).unwrap(), 1);
    assert_eq!(
        run(&["mainline", "list"], 0),
        "書店線　專案：書店　舊看板：P1 舊書店線　2 件\n工具線　專案：打錯　舊看板：沒有　0 件\n\
         沒寫主線的工作：1\n寫的主線不在上面的工作：3（舊書店線）\n"
    );
}

/// 登記主線：參數寫錯的、撞名的、工作裡的 AI 下的都不收，什麼都沒寫。編輯器裡的 AI 能登記。
#[test]
fn a_mainline_is_not_registered_by_mistake_or_by_a_job() {
    let p = site("mainline-no");
    let set = |who: &str, args: &[&str]| p.run_by(who, &[&["mainline", "set"], args].concat());
    let o = set("editor", &["書店線", "--old", "P1=舊書店線"]);
    assert_eq!(o.code, Some(0), "{}{}", o.out, o.err);
    let before = store_common::dump(&p.db);
    for (args, why) in [
        (&["工具線", "--old", "P2"][..], "--old 要寫成"),
        (&["工具線", "--old", "=舊的"], "--old 的代號 不能是空白"),
        (&["  "], "主線的名字 不能是空白"),
        (&["兩\n行"], "主線的名字 只能寫成一行"),
        (&["工具線", "--project"], "--project 後面要接內容"),
        (&["工具線", "--stream", "x"], "mainline 不收 --stream"),
        (
            &["工具線", "多的"],
            "mainline 只收 list、settled <主線> 與 set",
        ),
        (&[], "mainline 只收 list、settled <主線> 與 set"),
    ] {
        let o = set("person", args);
        assert_eq!(o.code, Some(2), "{args:?}：{}", o.out);
        assert!(o.first_err().contains(why), "{args:?}：{}", o.err);
    }
    let o = set("person", &["舊書店線"]);
    assert_eq!(
        (o.code, o.first()),
        (
            Some(1),
            "沒有照做：「舊書店線」已經登記成「書店線」的舊名字或舊代號"
        )
    );
    let o = set("job", &["工具線"]);
    assert_ne!(o.code, Some(0), "工作裡的 AI 登記得了：{}", o.out);
    assert_eq!(store_common::dump(&p.db), before, "不收卻寫了");
}

/// 登記子專案之後，開好那句與 `job show` 第二行多子專案那格，分得出怎麼分到的；指揮線兩處都不印。
/// 分不出來而那個專案要自己選、挑的不在名單上、指揮線挑了、專案沒登記子專案卻挑了，都不開、資料檔沒變。
#[test]
fn a_new_job_says_which_subproject_it_took() {
    let p = site("subproject");
    let db = p.db.display().to_string();
    let start = |n: i32| format!("。要它動：foreman job start {n} --seen 1 --db {db}");
    let table = demo();
    let new = |project: &str, title: &str, more: &[&str], code: i32| {
        let mut args = vec!["job", "new", table.to_str().unwrap(), "--title", title];
        args.extend(["--given", "extra=false", "--project", project]);
        let o = p.run(&[&args, more].concat());
        assert_eq!(o.code, Some(code), "{title} {more:?}：{}{}", o.out, o.err);
        o.out
    };
    let show = |job: &str| {
        let o = p.run(&["job", "show", job]);
        assert_eq!(o.code, Some(0), "{}{}", o.out, o.err);
        o.out.lines().nth(1).unwrap_or("").to_string()
    };

    // 還沒登記子專案：開好那句與 job show 跟沒有這功能時一樣。
    let out = new("shop", "改首頁", &[], 0);
    assert_eq!(
        out.lines().next().unwrap(),
        format!(
            "開好了：工作 1「改首頁」，還沒決定哪週做、還沒開始（第 1 版）{}",
            start(1)
        )
    );
    assert!(!show("1").contains("子專案"), "{}", show("1"));
    let lone = |project: &str| format!("沒有開：「{project}」未登記子專案，拿掉 --sub 再下一次\n");
    assert_eq!(new("shop", "改首頁", &["--sub", "admin"], 1), lone("shop"));
    // 空白的（含全形空白）在碰資料檔之前就擋。
    let before = store_common::dump(&p.db);
    for blank in ["", "　", "  "] {
        let mut args = vec!["job", "new", table.to_str().unwrap(), "--title", "改首頁"];
        args.extend([
            "--given",
            "extra=false",
            "--project",
            "shop",
            "--sub",
            blank,
        ]);
        let o = p.run(&args);
        assert_eq!(
            (o.code, o.err.trim()),
            (Some(2), "子專案（--sub）不能是空白"),
            "{blank:?}：{}",
            o.out
        );
    }
    assert_eq!(store_common::dump(&p.db), before, "空白的 --sub 寫了資料檔");

    let set = |args: &[&str]| {
        let o = p.run(&[&["subproject", "set"], args].concat());
        assert_eq!(o.code, Some(0), "{args:?}：{}{}", o.out, o.err);
    };
    set(&["shop", "admin", "--scope", "admin-*"]);
    set(&["shop", "main", "--rest"]);
    set(&["shop", "prep", "--project", "tools"]);

    let head = |n: i32, title: &str, sub: &str| {
        format!(
            "開好了：工作 {n}「{title}」，{sub}，還沒決定哪週做、還沒開始（第 1 版）{}",
            start(n)
        )
    };
    for (n, project, title, more, sub) in [
        (
            2,
            "shop",
            "feat(admin-login): 改登入",
            &[][..],
            "子專案 admin（照標題分的）",
        ),
        (3, "shop", "改首頁", &[], "子專案 main（其他都算這個）"),
        (
            4,
            "shop",
            "改首頁",
            &["--sub", " admin "],
            "子專案 admin（你選的）",
        ),
        (5, "tools", "換工具", &[], "子專案 shop／prep（照專案分的）"),
    ] {
        let out = new(project, title, more, 0);
        let first = out.lines().next().unwrap();
        assert_eq!(first, head(n, title, sub), "{out}");
    }
    assert!(show("1").contains(" · 子專案 main · "), "{}", show("1"));
    assert!(show("2").contains(" · 子專案 admin · "), "{}", show("2"));
    assert!(
        show("5").contains(" · 子專案 shop／prep · "),
        "{}",
        show("5")
    );
    // 只有挑的存起來；照標題、照專案、其他都算這個的不存，分法改了跟著變。
    let conn = rusqlite::Connection::open(&p.db).unwrap();
    let stored = |id: i64| -> Option<String> {
        let sql = "SELECT sub FROM jobs WHERE id = ?1";
        conn.query_row(sql, [id], |r| r.get(0)).unwrap()
    };
    let all_stored: Vec<Option<String>> = (1..=5).map(stored).collect();
    assert_eq!(
        all_stored,
        [None, None, None, Some("admin".to_string()), None]
    );
    set(&["shop", "prep", "--scope", "admin-*"]);
    assert!(show("2").contains(" · 子專案 prep · "), "{}", show("2"));
    // 別的專案沒登記子專案：開好那句照舊。
    let out = new("other", "改首頁", &[], 0);
    assert_eq!(
        out.lines().next().unwrap(),
        format!(
            "開好了：工作 6「改首頁」，還沒決定哪週做、還沒開始（第 1 版）{}",
            start(6)
        )
    );

    let before = store_common::dump(&p.db);
    set(&["shop", "main", "--rest-ask"]);
    let after_set = store_common::dump(&p.db);
    assert_ne!(before, after_set);
    let all = "\n      現有：admin、main、prep\n";
    let none = format!(
        "沒有開：「shop」這件分不出是哪個子專案。加 --sub <子專案> 再下一次，並告訴使用者選了哪個。{all}"
    );
    assert_eq!(new("shop", "改首頁", &[], 1), none);
    let wrong = format!(
        "沒有開：「shop」沒有名為「nope」的子專案。改 --sub <子專案> 再下一次，並告訴使用者選了哪個。{all}"
    );
    assert_eq!(new("shop", "改首頁", &["--sub", "nope"], 1), wrong);
    // 整個算 shop 的專案，名單看 shop 的。
    assert_eq!(new("tools", "換工具", &["--sub", "nope"], 1), wrong);
    assert_eq!(
        new("other", "改首頁", &["--sub", "admin"], 1),
        lone("other")
    );

    let lead = p.dir.join("lead.toml");
    let text = "format = 12\nname = \"lead\"\ntitle = \"統籌\"\n\n[[step]]\nid = \"run\"\nkind = \"children\"\nopen = true\n";
    std::fs::write(&lead, text).unwrap();
    let lead_new = |more: &[&str], code: i32| {
        let args = [
            "job",
            "new",
            lead.to_str().unwrap(),
            "--project",
            "shop",
            "--title",
            "統籌",
        ];
        let o = p.run(&[&args[..], more].concat());
        assert_eq!(o.code, Some(code), "{more:?}：{}{}", o.out, o.err);
        o.out
    };
    assert_eq!(
        lead_new(&["--sub", "admin"], 1),
        "沒有開：指揮線沒有子專案，拿掉 --sub 再下一次\n"
    );
    assert_eq!(
        store_common::dump(&p.db),
        after_set,
        "說沒有開，資料檔卻變了"
    );
    // 指揮線不問要不要自己選，開好那句與 job show 都不印子專案。
    let out = lead_new(&[], 0);
    assert!(out.starts_with("開好了：工作 7「統籌」"), "{out}");
    assert!(!out.lines().next().unwrap().contains("子專案"), "{out}");
    assert!(!show("7").contains("子專案"), "{}", show("7"));
}
