//! `foreman job retry／give` 整支跑起來：停在不過、沒做完、缺資料時再試或補上，印什麼、結束碼是幾、資料檔裡變成什麼。
//!
//! 邊界：真的起編好的執行檔，表寫在這支測試自己的暫存資料夾。「不過」「沒做完」與移出本週由測試行程自己開
//! 寫入的那一支、以程式的身分送（之後由工人送）；「缺資料」只靠指令就走得到。
//! 起執行檔的小幫手照 `cli_job.rs` 抄一份（這個資料夾每支測試檔各自一份）。
//! 保護不到：工人真的交回不過再按再試（README 的示範手動跑一次）。
#![allow(clippy::unwrap_used, clippy::expect_used)]

mod store_common;

use foreman::store::read::Reader;
use foreman::store::writer::{Handle, Writer};
use foreman::store::{Actor, JobId, Move, Readable, Shelf};
use foreman_core::criteria::Report;
use foreman_core::decide::{Event, Status, Why};
use foreman_core::place::Place;
use foreman_core::table::Value;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::Mutex;
use store_common::{clock, move_to, readable, send, temp_dir, to_children};

struct Out {
    code: Option<i32>,
    out: String,
    err: String,
}

impl Out {
    fn first(&self) -> &str {
        self.out.lines().next().unwrap_or("")
    }
}

/// 起子行程與「測試自己開寫入那一支、用完放掉」不能同時發生（原因見 `cli_job.rs` 同名的那個）。
static FORK: Mutex<()> = Mutex::new(());

/// 拿著 `FORK` 開寫入那一支、做完放掉，這段時間別的測試起不了子行程。
fn with_writer<T>(db: &Path, f: impl FnOnce(&Handle) -> T) -> T {
    let _guard = FORK.lock().unwrap_or_else(|e| e.into_inner());
    let w = Writer::open(db, clock()).unwrap();
    f(&w.handle())
}

/// 起執行檔；`HOME` 與 `XDG_DATA_HOME` 都指到 `home`，碰不到使用者真的資料檔。
fn run_env(home: &Path, args: &[&str]) -> Out {
    let mut cmd = Command::new(env!("CARGO_BIN_EXE_foreman"));
    cmd.args(args)
        .env("HOME", home)
        .env("XDG_DATA_HOME", home)
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    let child = {
        let _guard = FORK.lock().unwrap_or_else(|e| e.into_inner());
        cmd.spawn().unwrap()
    };
    let o = child.wait_with_output().unwrap();
    Out {
        code: o.status.code(),
        out: String::from_utf8(o.stdout).unwrap(),
        err: String::from_utf8(o.stderr).unwrap(),
    }
}

/// 一格 AI 的表。
const ONE_AI: &str = r#"title = "一格 AI"
name = "one-ai"
format = 1

[[step]]
id = "write"
kind = "ai"
prompt = "p/a.md"
"#;

/// 兩格 AI，第 2 格不過退回第 1 格、最多退一次。
const BACK: &str = r#"title = "會退回的兩格"
name = "back"
format = 1

[[step]]
id = "draft"
kind = "ai"
prompt = "p/a.md"

[[step]]
id = "write"
kind = "ai"
prompt = "p/a.md"
on_fail = { back_to = "draft", max = 1 }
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

/// 一支測試的場地：暫存資料夾當 HOME，表寫在裡面，資料檔一律用 `--db` 指到 `db`。
struct Site {
    dir: PathBuf,
    db: PathBuf,
}

fn site(test: &str) -> Site {
    let dir = temp_dir(&format!("cli-job-fix-{test}"));
    std::fs::create_dir_all(dir.join("t/p")).unwrap();
    std::fs::write(dir.join("t/p/a.md"), "做一件事\n").unwrap();
    for (name, text) in [("one-ai", ONE_AI), ("back", BACK), ("needs", NEEDS)] {
        std::fs::write(dir.join(format!("t/{name}.toml")), text).unwrap();
    }
    let db = dir.join("data/foreman.db");
    Site { dir, db }
}

impl Site {
    fn run(&self, args: &[&str]) -> Out {
        let mut all: Vec<&str> = args.to_vec();
        all.extend(["--db", self.db.to_str().unwrap()]);
        run_env(&self.dir, &all)
    }

    /// 用指令開一件工作；`now` 是要不要帶 `--now`。回結束碼 0 的輸出。
    fn new_job(&self, table: &str, given: &[&str], now: bool) -> Out {
        let path = self.dir.join(format!("t/{table}.toml"));
        let mut args = vec![
            "job",
            "new",
            path.to_str().unwrap(),
            "--project",
            "foreman",
            "--title",
            "試",
        ];
        for g in given {
            args.extend(["--given", g]);
        }
        if now {
            args.push("--now");
        }
        let o = self.run(&args);
        assert_eq!(o.code, Some(0), "{}{}", o.out, o.err);
        o
    }

    fn read(&self, job: JobId) -> Readable {
        readable(Reader::open(&self.db).unwrap().job(job).unwrap().unwrap())
    }

    /// 以程式的身分送一件事（之後由工人送）。
    fn program(&self, job: JobId, event: Event) {
        with_writer(&self.db, |h| send(h, job, event, Actor::Program).unwrap());
    }

    /// 以程式的身分改去處（不比版本號）。
    fn shelve(&self, job: JobId, to: Shelf) {
        with_writer(&self.db, |h| {
            move_to(h, job, Move::To(to), Actor::Program).unwrap()
        });
    }

    /// 開一件一格 AI、直接開始，再讓那一格不過（`failed`）或沒做完，停下等你。
    fn stopped(&self, failed: bool) -> JobId {
        self.new_job("one-ai", &[], true);
        let event = if failed {
            Event::Failed {
                run: 1,
                reason: "少了測試".to_string(),
            }
        } else {
            Event::Broken {
                run: 1,
                reason: "做太久".to_string(),
            }
        };
        self.program(1, event);
        1
    }

    fn version(&self, job: JobId) -> String {
        self.read(job).row.version.to_string()
    }
}

/// 工作現在在第 `step` 格（從 0 算）跑的執行編號；不是在跑就失敗。
fn running(p: &Site, job: JobId, step: usize) -> u64 {
    match p.read(job).row.job.status {
        Status::Running { step: s, run } if s == step => run,
        other => panic!("工作 {job} 應該在第 {step} 格跑，拿到 {other:?}"),
    }
}

/// 歷史最後一筆：（誰做的, 發生什麼事）。
fn last_history(o: &Out) -> (String, String) {
    let line = o.out.lines().last().unwrap();
    let parts: Vec<&str> = line.split("  ").collect();
    (
        parts[parts.len() - 2].to_string(),
        parts.last().unwrap().to_string(),
    )
}

#[test]
fn retry_after_a_fail_reruns_the_step_with_a_new_run_number() {
    let p = site("retry-failed");
    let job = p.stopped(true);
    let seen = p.version(job);
    let o = p.run(&["job", "retry", "1", "--seen", &seen]);
    assert_eq!(o.code, Some(0), "{}{}", o.out, o.err);
    let next = seen.parse::<i64>().unwrap() + 1;
    let run = running(&p, job, 0);
    assert!(run > 1, "執行編號要換新：{run}");
    assert_eq!(
        o.first(),
        format!(
            "再試了：工作 1 從第 1 格 write 重做，現在第 1 格 write 正在做（執行編號 {run}）（第 {next} 版）"
        )
    );
    let o = p.run(&["job", "show", "1"]);
    assert!(
        o.out.contains("第 1 格 write 再試，從第 1 格 write 重做"),
        "{}",
        o.out
    );
    assert_eq!(
        last_history(&o),
        (
            "指令".to_string(),
            format!("第 1 格 write 開始做（第 2 次進這一格，執行編號 {run}）")
        )
    );
}

#[test]
fn retry_after_broken_reruns_at_once() {
    let p = site("retry-broken");
    let job = p.stopped(false);
    let seen = p.version(job);
    let o = p.run(&["job", "retry", "1", "--seen", &seen]);
    assert_eq!(o.code, Some(0), "{}{}", o.out, o.err);
    let run = running(&p, job, 0);
    assert!(run > 1, "執行編號要換新：{run}");
    assert!(
        o.first().starts_with(&format!(
            "再試了：工作 1 從第 1 格 write 重做，現在第 1 格 write 正在做（執行編號 {run}）"
        )),
        "{}",
        o.out
    );
}

#[test]
fn retry_after_a_fail_with_back_to_restarts_from_that_step() {
    let p = site("retry-back");
    p.new_job("back", &[], true);
    let passed = |run| Event::Passed {
        run,
        facts: Default::default(),
        children: None,
        report: Report::default(),
    };
    let failed = |run| Event::Failed {
        run,
        reason: "不合格".to_string(),
    };
    // 第 2 格第一次不過退回第 1 格（用掉唯一一次），第二次不過就停下等你。
    for e in [passed(1), failed(2), passed(3), failed(4)] {
        p.program(1, e);
    }
    let row = p.read(1).row;
    assert!(
        matches!(
            row.job.status,
            Status::WaitingYou {
                step: 1,
                why: Why::Failed { .. },
                ..
            }
        ),
        "{:?}",
        row.job.status
    );
    let o = p.run(&["job", "retry", "1", "--seen", &row.version.to_string()]);
    assert_eq!(o.code, Some(0), "{}{}", o.out, o.err);
    let run = running(&p, 1, 0);
    assert!(
        o.first().starts_with(&format!(
            "再試了：工作 1 從第 1 格 draft 重做，現在第 1 格 draft 正在做（執行編號 {run}）"
        )),
        "{}",
        o.out
    );
}

#[test]
fn retry_broken_outside_this_week_is_refused_and_says_start_first() {
    let p = site("retry-broken-later");
    let job = p.stopped(false);
    p.shelve(job, Shelf::Later);
    let before = p.read(job).row;
    let seen = before.version.to_string();
    let o = p.run(&["job", "retry", "1", "--seen", &seen]);
    assert_eq!(o.code, Some(1), "{}{}", o.out, o.err);
    assert!(
        o.first().starts_with(&format!(
            "沒有照做：工作 1 不在本週，再試會叫 AI 馬上重做；先 foreman job start 1 --seen {seen} --db "
        )),
        "{}",
        o.out
    );
    assert!(o.first().ends_with("，再照它印的版本號再試"), "{}", o.out);
    let after = p.read(job).row;
    assert_eq!(
        (after.version, after.job.status),
        (before.version, before.job.status)
    );
}

#[test]
fn retry_after_a_fail_outside_this_week_is_taken_but_does_not_move() {
    let p = site("retry-failed-later");
    let job = p.stopped(true);
    p.shelve(job, Shelf::Later);
    let seen = p.version(job);
    let o = p.run(&["job", "retry", "1", "--seen", &seen]);
    assert_eq!(o.code, Some(0), "{}{}", o.out, o.err);
    let next = seen.parse::<i64>().unwrap() + 1;
    assert!(
        o.first().starts_with(&format!(
            "再試了：工作 1 會從第 1 格 write 重做，但它不在本週，還不會往下走；要它動先 foreman job start 1 --seen {next} --db "
        )),
        "{}",
        o.out
    );
    let row = p.read(job).row;
    assert_eq!(row.job.status, Status::Ready { step: 0 });
    assert_eq!(row.place, Place::Later);
    // 照它印的開始，就真的重做。
    let o = p.run(&["job", "start", "1", "--seen", &next.to_string()]);
    assert_eq!(o.code, Some(0), "{}{}", o.out, o.err);
    let run = running(&p, job, 0);
    assert!(
        o.first()
            .contains(&format!("現在第 1 格 write 正在做（執行編號 {run}）")),
        "{}",
        o.out
    );
}

#[test]
fn retry_in_this_week_but_not_started_says_press_start() {
    let p = site("retry-not-started");
    let job = p.stopped(true);
    // 移出再移進本週：按過開始被清掉。
    p.shelve(job, Shelf::Later);
    p.shelve(job, Shelf::ThisWeek);
    let row = p.read(job).row;
    assert_eq!((row.place, row.started), (Place::ThisWeek, false));
    let seen = row.version.to_string();
    let o = p.run(&["job", "retry", "1", "--seen", &seen]);
    assert_eq!(o.code, Some(0), "{}{}", o.out, o.err);
    assert!(
        o.first().starts_with(
            "再試了：工作 1 會從第 1 格 write 重做，但它還沒按開始，還不會往下走；要它動先 foreman job start 1 --seen "
        ),
        "{}",
        o.out
    );

    // 沒做完的那種在本週但沒按開始也被拒，那句寫「還沒按開始」。
    let p = site("retry-broken-not-started");
    let job = p.stopped(false);
    p.shelve(job, Shelf::Later);
    p.shelve(job, Shelf::ThisWeek);
    let seen = p.version(job);
    let o = p.run(&["job", "retry", "1", "--seen", &seen]);
    assert_eq!(o.code, Some(1), "{}{}", o.out, o.err);
    assert!(
        o.first().starts_with(
            "沒有照做：工作 1 還沒按開始，再試會叫 AI 馬上重做；先 foreman job start 1 --seen "
        ),
        "{}",
        o.out
    );
}

#[test]
fn retry_children_step_broken_outside_this_week_is_refused_the_same_way() {
    let p = site("retry-children");
    std::fs::create_dir_all(p.db.parent().unwrap()).unwrap();
    let (job, run) = with_writer(&p.db, |h| {
        let (job, run, _) = to_children(h, &p.db, "大工作");
        send(
            h,
            job,
            Event::Broken {
                run,
                reason: "表找不到".to_string(),
            },
            Actor::Program,
        )
        .unwrap();
        move_to(h, job, Move::To(Shelf::Later), Actor::Program).unwrap();
        (job, run)
    });
    assert!(run > 0);
    let before = p.read(job).row;
    let seen = before.version.to_string();
    let o = p.run(&["job", "retry", &job.to_string(), "--seen", &seen]);
    assert_eq!(o.code, Some(1), "{}{}", o.out, o.err);
    assert!(
        o.first()
            .starts_with(&format!("沒有照做：工作 {job} 不在本週，再試會叫 AI 馬上重做；先 foreman job start {job} --seen {seen}")),
        "{}",
        o.out
    );
    assert_eq!(p.read(job).row.version, before.version);
}

#[test]
fn give_fills_the_missing_fact_and_moves_on() {
    let p = site("give");
    p.new_job("needs", &["flag=false"], true);
    let row = p.read(1).row;
    assert!(
        matches!(&row.job.status, Status::WaitingYou { step: 1, why: Why::MissingFact { fact }, .. } if fact == "size"),
        "{:?}",
        row.job.status
    );
    let seen = row.version.to_string();
    let o = p.run(&["job", "give", "1", "--seen", &seen, "size=5"]);
    assert_eq!(o.code, Some(0), "{}{}", o.out, o.err);
    let next = row.version + 1;
    let run = running(&p, 1, 1);
    assert_eq!(
        o.first(),
        format!(
            "補上了：工作 1 的 size 是 5，現在第 2 格 write 正在做（執行編號 {run}）（第 {next} 版）"
        )
    );
    let read = p.read(1);
    assert_eq!(read.row.job.facts.get("size"), Some(&Value::Int(5)));
    let o = p.run(&["job", "show", "1"]);
    assert!(o.out.contains("size = 5"), "{}", o.out);
    assert!(o.out.contains("第 2 格 write 補上資料 size"), "{}", o.out);
}

#[test]
fn give_with_a_wrong_name_or_type_writes_nothing() {
    let p = site("give-wrong");
    p.new_job("needs", &["flag=false"], true);
    let before = p.read(1).row;
    let seen = before.version.to_string();
    for (item, want) in [
        ("n=5", "沒有照做：補的資料不對：缺的是 size，補的是 n"),
        (
            "size=2.5",
            "沒有照做：補的資料不對：size 宣告成 int，補的是 string",
        ),
        (
            "size=",
            "沒有照做：補的資料不對：size 宣告成 int，補的是 string",
        ),
    ] {
        let o = p.run(&["job", "give", "1", "--seen", &seen, item]);
        assert_eq!(o.code, Some(1), "{item}：{}{}", o.out, o.err);
        assert_eq!(o.first(), want, "{item}");
    }
    let after = p.read(1).row;
    assert_eq!(
        (after.version, after.job.status),
        (before.version, before.job.status)
    );
}

#[test]
fn give_outside_this_week_is_taken_but_does_not_move() {
    let p = site("give-later");
    p.new_job("needs", &["flag=false"], true);
    p.shelve(1, Shelf::Later);
    let seen = p.version(1);
    let o = p.run(&["job", "give", "1", "--seen", &seen, "size=5"]);
    assert_eq!(o.code, Some(0), "{}{}", o.out, o.err);
    let next = seen.parse::<i64>().unwrap() + 1;
    assert!(
        o.first().starts_with(&format!(
            "補上了：工作 1 的 size 是 5，但它不在本週，還不會往下走；要它動先 foreman job start 1 --seen {next} --db "
        )),
        "{}",
        o.out
    );
    assert_eq!(p.read(1).row.job.status, Status::Ready { step: 1 });
}

#[test]
fn retry_and_give_where_they_do_not_apply_or_with_an_old_version_write_nothing() {
    let p = site("not-here");
    // 還沒開始、停在缺資料（不收再試）、停在關卡、做完了。
    p.new_job("one-ai", &[], false);
    let o = p.run(&["job", "retry", "1", "--seen", "1"]);
    assert_eq!(o.code, Some(1), "{}{}", o.out, o.err);
    assert_eq!(
        o.first(),
        "沒有照做：工作 1 現在還沒開始，不收再試（第 1 版）"
    );
    let o = p.run(&["job", "give", "1", "--seen", "1", "size=5"]);
    assert_eq!(o.code, Some(1), "{}{}", o.out, o.err);
    assert_eq!(
        o.first(),
        "沒有照做：工作 1 現在還沒開始，不收補資料（第 1 版）"
    );

    p.new_job("needs", &["flag=false"], true);
    let seen = p.version(2);
    let o = p.run(&["job", "retry", "2", "--seen", &seen]);
    assert_eq!(o.code, Some(1), "{}{}", o.out, o.err);
    assert_eq!(
        o.first(),
        format!(
            "沒有照做：工作 2 現在停在第 2 格 write 等你：缺資料 size，不收再試（第 {seen} 版）"
        )
    );

    // 他看過之後工作被改過：帶舊版本號，說看到的是舊的，什麼都沒寫。
    p.shelve(2, Shelf::Later);
    let before = p.read(2).row;
    for args in [
        vec!["job", "retry", "2", "--seen", &seen],
        vec!["job", "give", "2", "--seen", &seen, "size=5"],
    ] {
        let o = p.run(&args);
        assert_eq!(o.code, Some(1), "{}{}", o.out, o.err);
        assert!(o.first().contains("你看到的已經是舊的"), "{}", o.out);
    }
    let after = p.read(2).row;
    assert_eq!((after.version, after.job), (before.version, before.job));

    // 停在關卡上的（第 4 件，用 repo 裡的示範表）。
    let gates = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples/tables/demo-gates.toml");
    let o = p.run(&[
        "job",
        "new",
        gates.to_str().unwrap(),
        "--project",
        "foreman",
        "--title",
        "關卡",
        "--given",
        "extra=false",
        "--now",
    ]);
    assert_eq!(o.code, Some(0), "{}{}", o.out, o.err);
    for (args, what) in [
        (vec!["job", "retry", "3", "--seen", "1"], "再試"),
        (vec!["job", "give", "3", "--seen", "1", "size=5"], "補資料"),
    ] {
        let o = p.run(&args);
        assert_eq!(o.code, Some(1), "{}{}", o.out, o.err);
        assert_eq!(
            o.first(),
            format!(
                "沒有照做：工作 3 現在停在第 1 格 look「先看一下」等你：關卡，不收{what}（第 1 版）"
            )
        );
    }
    assert_eq!(p.read(3).row.version, 1);

    // 做完的。
    p.new_job("one-ai", &[], true);
    p.program(
        4,
        Event::Passed {
            run: 1,
            facts: Default::default(),
            children: None,
            report: Report::default(),
        },
    );
    let seen = p.version(4);
    let o = p.run(&["job", "retry", "4", "--seen", &seen]);
    assert_eq!(o.code, Some(1), "{}{}", o.out, o.err);
    assert_eq!(
        o.first(),
        format!("沒有照做：工作 4 現在走完了，不收再試（第 {seen} 版）")
    );
}

#[test]
fn someone_writing_blocks_retry_and_give_with_3() {
    let p = site("locked");
    let job = p.stopped(true);
    let seen = p.version(job);
    let _guard = FORK.lock().unwrap_or_else(|e| e.into_inner());
    let w = Writer::open(&p.db, clock()).unwrap();
    // 拿著鎖起子行程：這裡就是要它在有人寫時跑，不經 `run_env`（它也要拿 `FORK`）。
    for args in [
        vec!["job", "retry", "1", "--seen", &seen],
        vec!["job", "give", "1", "--seen", &seen, "size=5"],
    ] {
        let mut all = args.clone();
        all.extend(["--db", p.db.to_str().unwrap()]);
        let o = Command::new(env!("CARGO_BIN_EXE_foreman"))
            .args(&all)
            .env("HOME", &p.dir)
            .env("XDG_DATA_HOME", &p.dir)
            .output()
            .unwrap();
        assert_eq!(o.status.code(), Some(3), "{all:?}");
        let err = String::from_utf8(o.stderr).unwrap();
        assert!(err.starts_with("有人在寫這個資料檔"), "{err}");
    }
    drop(w);
}

#[test]
fn mistyped_retry_and_give_exit_2_with_the_usage() {
    let p = site("mistyped");
    for (args, want) in [
        (
            vec!["job", "give", "1", "--seen", "1"],
            "job give 工作編號後面要接 名字=值",
        ),
        (
            vec!["job", "give", "1", "--seen", "1", "size"],
            "job give 的資料要寫成 名字=值，收到「size」",
        ),
        (
            vec!["job", "give", "1", "--seen", "1", "=5"],
            "job give 的資料名字不能是空白，收到「=5」",
        ),
        (
            vec!["job", "give", "1", "--seen", "1", "size=5", "n=1"],
            "多給了參數：只要工作編號和一個 名字=值，收到 3 個",
        ),
        (vec!["job", "give"], "job give 後面要接工作編號和 名字=值"),
        (
            vec!["job", "give", "1", "size=5"],
            "job give 要給 --seen <你看到的版本號>（job show 印的「第幾版」）",
        ),
        (
            vec!["job", "retry", "1", "--seen", "1", "--note", "再一次"],
            "job retry 不收 --note",
        ),
        (
            vec!["job", "retry", "1", "2", "--seen", "1"],
            "多給了參數：只要一個，收到 2 個",
        ),
    ] {
        let o = p.run(&args);
        assert_eq!(o.code, Some(2), "{args:?}：{}{}", o.out, o.err);
        assert_eq!(o.err.lines().next(), Some(want), "{args:?}");
        assert!(o.err.contains("用法："), "{args:?}");
        assert!(!p.db.exists(), "打錯不該建資料檔");
    }
}

/// 值裡可以有 `=`、也可以是空字串（文字資料）；照第一個 `=` 切。
#[test]
fn give_a_string_with_an_equals_sign_or_empty() {
    let p = site("give-string");
    let table = r#"title = "缺文字"
name = "needs-text"
format = 1

[facts.flag]
type = "bool"
given = true

[facts.note]
type = "string"
set_by = "calc"

[[step]]
id = "calc"
kind = "program"
action = "fake-facts"
sets = ["note"]
when = [{ fact = "flag", op = "eq", value = true }]

[[step]]
id = "write"
kind = "ai"
prompt = "p/a.md"
when = [{ fact = "note", op = "eq", value = "a=b" }]
"#;
    std::fs::write(p.dir.join("t/needs-text.toml"), table).unwrap();
    p.new_job("needs-text", &["flag=false"], true);
    p.new_job("needs-text", &["flag=false"], true);
    let seen = p.version(1);
    let o = p.run(&["job", "give", "1", "--seen", &seen, "note=a=b"]);
    assert_eq!(o.code, Some(0), "{}{}", o.out, o.err);
    assert!(
        o.first()
            .starts_with("補上了：工作 1 的 note 是 \"a=b\"，現在第 2 格 write 正在做"),
        "{}",
        o.out
    );
    let o = p.run(&["job", "give", "2", "--seen", &seen, "note="]);
    assert_eq!(o.code, Some(0), "{}{}", o.out, o.err);
    assert!(
        o.first()
            .starts_with("補上了：工作 2 的 note 是 \"\"，現在"),
        "{}",
        o.out
    );
}

/// 補資料按在不過、沒做完、正在做的工作上，再試按在正在做的工作上：都不收、印現在的狀態，版本號不變。
#[test]
fn give_and_retry_on_steps_that_do_not_take_them_write_nothing() {
    let p = site("not-taken");
    p.stopped(true); // 工作 1：不過
    p.new_job("one-ai", &[], true);
    p.program(
        2,
        Event::Broken {
            run: 1,
            reason: "做太久".to_string(),
        },
    ); // 工作 2：沒做完
    p.new_job("one-ai", &[], true); // 工作 3：正在做
    let cases: [(JobId, &[&str], &str); 4] = [
        (1, &["size=5"], "補資料"),
        (2, &["size=5"], "補資料"),
        (3, &["size=5"], "補資料"),
        (3, &[], "再試"),
    ];
    for (job, extra, what) in cases {
        let before = p.read(job).row;
        let seen = before.version.to_string();
        let id = job.to_string();
        let sub = if extra.is_empty() { "retry" } else { "give" };
        let mut args = vec!["job", sub, &id, "--seen", &seen];
        args.extend_from_slice(extra);
        let o = p.run(&args);
        assert_eq!(o.code, Some(1), "{args:?}：{}{}", o.out, o.err);
        assert!(
            o.first().starts_with(&format!("沒有照做：工作 {job} 現在"))
                && o.first()
                    .ends_with(&format!("，不收{what}（第 {seen} 版）")),
            "{args:?}：{}",
            o.out
        );
        let after = p.read(job).row;
        assert_eq!((after.version, after.job), (before.version, before.job));
    }
}
