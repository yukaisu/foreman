//! `foreman selfcheck` 整支跑起來：換新版之前拿資料檔的副本試改版與讀回，過了回 0、沒過回 1、
//! 參數或資料檔錯回 2、沒試成回 75；不管哪一種，原本的資料檔都沒被升級。
//!
//! 邊界：真的起編好的執行檔（正式版 `foreman` 與測試用的「下一版」`foreman-next`）、真的 SQLite；
//! 資料檔由測試行程用 `Writer` 造（第 18 版的檔用 `foreman-next job new` 造，這支測試不換改版檔清單）。
//! 一張情境表跑一個迴圈。只比結束碼、「過了／沒過／沒試成」開頭與關鍵字，不逐字比對整段輸出。
//! 拿掉「件數比對」：「改版把工作弄丟」那列會紅；拿掉「還沒結束的讀不回就不過」：「未結束的工作凍結內容被改壞」那列會紅。
//! 試跑結果交給開著的控制程式（新首頁頁頂「換新版沒換成」那行）：沒過開、過了收；控制程式沒開時用下一版試跑，
//! 原檔一個位元組都沒變（不經寫入那一支，不然下一版會把原檔升級）。
//! 保護不到：試跑之後才進來的工作（`cmd_selfcheck.rs` 檔頭寫的刻意不處理）；剛好砍在改版寫到一半（靠資料庫交易整筆退回）。
#![allow(clippy::unwrap_used, clippy::expect_used)]

mod store_common;

use foreman::store::read::Reader;
use foreman::store::schema::{MIGRATIONS, latest, version};
use foreman::store::writer::{self, Handle, Writer};
use foreman::store::{Actor, JobId};
use foreman_core::decide::Event;
use rusqlite::Connection;
use std::fs::OpenOptions;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::Mutex;
use store_common::{WALK, clock, passed, send, snapshot_of, started_walk_job, temp_dir, walk_job};

/// 起子行程與「測試自己開寫入那一支、用完放掉」排開：子行程剛分出來的那一瞬間會跟著拿著當時開著的鎖檔
/// （理由同 `cli_job.rs` 的 `FORK`）。
static FORK: Mutex<()> = Mutex::new(());

struct Out {
    code: Option<i32>,
    out: String,
    err: String,
}

impl Out {
    fn last(&self) -> &str {
        self.out.lines().last().unwrap_or("")
    }
    fn show(&self) -> String {
        format!(
            "結束碼 {:?}\n--- stdout\n{}--- stderr\n{}",
            self.code, self.out, self.err
        )
    }
}

/// 「下一版」執行檔：跟正式版放同一個 target 底下的 examples/。
fn next_bin() -> PathBuf {
    let bin = Path::new(env!("CARGO_BIN_EXE_foreman"))
        .parent()
        .unwrap()
        .join("examples/foreman-next");
    assert!(
        bin.exists(),
        "找不到 {}；先編：cargo build --locked -p foreman --example foreman-next",
        bin.display()
    );
    bin
}

/// 用哪支執行檔、帶哪種「下一版」模式。
#[derive(Clone, Copy)]
enum Bin {
    Foreman,
    Next(&'static str),
}

fn run(bin: Bin, home: &Path, args: &[&str]) -> Out {
    run_env(bin, home, args, &[])
}

/// 同 `run`，多帶幾個環境變數。
fn run_env(bin: Bin, home: &Path, args: &[&str], env: &[(&str, &str)]) -> Out {
    let mut cmd = match bin {
        Bin::Foreman => Command::new(env!("CARGO_BIN_EXE_foreman")),
        Bin::Next(mode) => {
            let mut c = Command::new(next_bin());
            c.env("FOREMAN_NEXT", mode);
            c
        }
    };
    cmd.args(args)
        .envs(env.iter().copied())
        .env("HOME", home)
        .env_remove("XDG_DATA_HOME")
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

fn with_writer<T>(db: &Path, f: impl FnOnce(&Handle) -> T) -> T {
    let _guard = FORK.lock().unwrap_or_else(|e| e.into_inner());
    let w = Writer::open(db, clock()).unwrap();
    f(&w.handle())
}

/// 造好的資料檔裡有哪幾件。
struct Made {
    running: JobId,
    done: JobId,
}

/// 最新結構的資料檔：一件在跑（第 0 格）、一件停在關卡、一件做完（用另一份凍結的表，可以單獨改壞）、一件還沒按開始。
fn make(db: &Path) -> Made {
    with_writer(db, |h| {
        let running = h.open_job(started_walk_job("在跑", false)).unwrap();
        let gate = h.open_job(started_walk_job("停在關卡", false)).unwrap();
        send(h, gate, passed(1, Some(vec![])), Actor::Program).unwrap();
        let mut done_job = started_walk_job("做完", false);
        done_job.snapshot = snapshot_of(WALK, "只有做完的那件用這一份");
        let done = h.open_job(done_job).unwrap();
        send(h, done, passed(1, Some(vec![])), Actor::Program).unwrap();
        send(h, done, Event::Approve { run: 2 }, Actor::Program).unwrap();
        send(h, done, passed(3, None), Actor::Program).unwrap();
        h.open_job(walk_job("還沒按開始", false)).unwrap();
        Made { running, done }
    })
}

/// 每件工作的（編號, 版本號）；不是 foreman 的檔（沒有 jobs 表）回空的。
fn versions(db: &Path) -> Vec<(i64, i64)> {
    let conn = Connection::open(db).unwrap();
    let Ok(mut stmt) = conn.prepare("SELECT id, version FROM jobs ORDER BY id") else {
        return Vec::new();
    };
    stmt.query_map([], |r| Ok((r.get(0)?, r.get(1)?)))
        .unwrap()
        .collect::<Result<_, _>>()
        .unwrap()
}

fn file_version(db: &Path) -> i64 {
    version(&Connection::open(db).unwrap()).unwrap()
}

/// 把某件工作用的凍結內容改壞（測試自己開可寫連線：`tests/` 不在只准一處寫的範圍）。
fn break_snapshot_of(db: &Path, job: JobId) {
    let conn = Connection::open(db).unwrap();
    conn.execute(
        "UPDATE snapshots SET body = X'00' WHERE fingerprint = (SELECT fingerprint FROM jobs WHERE id = ?1)",
        [job],
    )
    .unwrap();
}

fn copy_dir(db: &Path) -> PathBuf {
    writer::beside(db, ".selfcheck")
}

fn copy_left(db: &Path) -> bool {
    copy_dir(db).join("copy.db").exists()
}

/// 一列情境：名字、怎麼備資料檔（回參數）、用哪支、期望。
struct Case {
    name: &'static str,
    bin: Bin,
    code: i32,
    /// 輸出（stdout 加 stderr）要含的字。
    says: &'static [&'static str],
    /// 跑完有沒有留副本。
    copy_left: bool,
    /// 跑完原檔的結構版本（`None` 是不看，例如檔不在）。
    file_version_after: Option<i64>,
}

#[test]
fn selfcheck_cases() {
    let current = latest(MIGRATIONS);
    let next = current + 1;
    let root = temp_dir("selfcheck-cases");
    let mut failures = Vec::new();

    // 每列自己一個資料夾；`prep` 造資料檔、回要帶的參數與造好之後的版本號（比「原檔沒被動」用）。
    type Prep = Box<dyn Fn(&Path, &Path) -> Vec<String>>;
    let db_arg = |db: &Path| vec!["--db".to_string(), db.display().to_string()];
    let plain: Prep = Box::new(move |_, db| {
        make(db);
        db_arg(db)
    });
    let cases: Vec<(Case, Prep)> = vec![
        (
            Case {
                name: "最新結構、在跑／停在關卡／做完／沒按開始",
                bin: Bin::Foreman,
                code: 0,
                says: &["4 件工作都讀得回來", "還沒結束的 3 件", "過了："],
                copy_left: false,
                file_version_after: Some(current),
            },
            Box::new(move |_, db| {
                make(db);
                db_arg(db)
            }),
        ),
        (
            Case {
                name: "少一號的結構，用下一版試",
                bin: Bin::Next("table"),
                code: 0,
                says: &["第 17 版 → 第 18 版", "過了："],
                copy_left: false,
                file_version_after: Some(current),
            },
            plain,
        ),
        (
            Case {
                name: "改版檔壞掉",
                bin: Bin::Next("broken"),
                code: 1,
                says: &["失敗", "no_such_table", "沒過："],
                copy_left: true,
                file_version_after: Some(current),
            },
            Box::new(move |_, db| {
                make(db);
                db_arg(db)
            }),
        ),
        (
            Case {
                name: "改版把工作弄丟",
                bin: Bin::Next("drops"),
                code: 1,
                says: &["少了 1 件", "沒過："],
                copy_left: true,
                file_version_after: Some(current),
            },
            Box::new(move |_, db| {
                make(db);
                db_arg(db)
            }),
        ),
        (
            Case {
                name: "未結束的工作凍結內容被改壞",
                bin: Bin::Foreman,
                code: 1,
                says: &["工作 #1 這一版讀不回來", "沒過："],
                copy_left: true,
                file_version_after: Some(current),
            },
            Box::new(move |_, db| {
                let m = make(db);
                break_snapshot_of(db, m.running);
                db_arg(db)
            }),
        ),
        (
            Case {
                name: "只有做完的工作凍結內容被改壞",
                bin: Bin::Foreman,
                code: 0,
                says: &["另有 1 份已結束工作的步驟表", "不擋", "過了："],
                copy_left: false,
                file_version_after: Some(current),
            },
            Box::new(move |_, db| {
                let m = make(db);
                break_snapshot_of(db, m.done);
                db_arg(db)
            }),
        ),
        (
            Case {
                name: "還沒做完的要做的事那一筆被改壞",
                bin: Bin::Foreman,
                code: 1,
                says: &["（工作 #1）讀不懂", "沒過："],
                copy_left: true,
                file_version_after: Some(current),
            },
            Box::new(move |_, db| {
                let m = make(db);
                let conn = Connection::open(db).unwrap();
                let n = conn
                    .execute(
                        "UPDATE effects SET effect = '{\"kind\":\"壞掉\"}' WHERE job_id = ?1 AND done_at IS NULL",
                        [m.running],
                    )
                    .unwrap();
                assert!(n > 0, "造情境時沒有還沒做完的要做的事可以改壞");
                db_arg(db)
            }),
        ),
        (
            Case {
                name: "還沒結束的工作的歷史有一筆讀不回",
                bin: Bin::Foreman,
                code: 1,
                says: &["工作 #1 的歷史讀不完", "沒過："],
                copy_left: true,
                file_version_after: Some(current),
            },
            Box::new(move |_, db| {
                let m = make(db);
                let conn = Connection::open(db).unwrap();
                let n = conn
                    .execute(
                        "UPDATE history SET note = '{\"壞掉\":1}' WHERE job_id = ?1",
                        [m.running],
                    )
                    .unwrap();
                assert!(n > 0, "造情境時那件工作沒有歷史可以改壞");
                db_arg(db)
            }),
        ),
        (
            Case {
                name: "還沒結束的執行有一列讀不回",
                bin: Bin::Foreman,
                code: 1,
                says: &["執行紀錄讀不完", "沒過："],
                copy_left: true,
                file_version_after: Some(current),
            },
            Box::new(move |_, db| {
                let m = make(db);
                let conn = Connection::open(db).unwrap();
                let n = conn
                    .execute(
                        "UPDATE runs SET step = -1 WHERE job_id = ?1 AND ended_at IS NULL",
                        [m.running],
                    )
                    .unwrap();
                assert!(n > 0, "造情境時那件工作沒有還沒結束的執行可以改壞");
                db_arg(db)
            }),
        ),
        (
            Case {
                name: "資料檔已經是第 18 版，用正式版試",
                bin: Bin::Foreman,
                code: 1,
                says: &["只懂到第 17 版", "沒過："],
                copy_left: true,
                file_version_after: Some(next),
            },
            Box::new(move |home, db| {
                next_job_new(home, db);
                db_arg(db)
            }),
        ),
        (
            Case {
                name: "資料檔已經是第 18 版，壞的是第 19 號",
                bin: Bin::Next("broken"),
                code: 1,
                says: &["no_such_table", "沒過："],
                copy_left: true,
                file_version_after: Some(next),
            },
            Box::new(move |home, db| {
                next_job_new(home, db);
                db_arg(db)
            }),
        ),
        (
            Case {
                name: "資料檔不在",
                bin: Bin::Foreman,
                code: 2,
                says: &["資料檔不在"],
                copy_left: false,
                file_version_after: None,
            },
            Box::new(move |_, db| db_arg(db)),
        ),
        (
            Case {
                name: "參數打錯",
                bin: Bin::Foreman,
                code: 2,
                says: &["不認得的參數：--bd"],
                copy_left: false,
                file_version_after: None,
            },
            Box::new(move |_, db| vec!["--bd".to_string(), db.display().to_string()]),
        ),
        (
            Case {
                name: "空檔",
                bin: Bin::Foreman,
                code: 2,
                says: &["是空的"],
                copy_left: false,
                file_version_after: None,
            },
            Box::new(move |_, db| {
                std::fs::write(db, b"").unwrap();
                db_arg(db)
            }),
        ),
        (
            Case {
                name: "不是 foreman 的檔",
                bin: Bin::Foreman,
                code: 2,
                says: &["不是 foreman 的資料檔"],
                copy_left: false,
                file_version_after: None,
            },
            Box::new(move |_, db| {
                let conn = Connection::open(db).unwrap();
                conn.execute_batch("CREATE TABLE other (x INTEGER);")
                    .unwrap();
                db_arg(db)
            }),
        ),
    ];

    for (i, (case, prep)) in cases.iter().enumerate() {
        let dir = root.join(format!("c{i}"));
        std::fs::create_dir_all(&dir).unwrap();
        let db = dir.join("data/foreman.db");
        std::fs::create_dir_all(db.parent().unwrap()).unwrap();
        let args = prep(&dir, &db);
        let before = db.exists().then(|| versions(&db));
        let mut all = vec!["selfcheck"];
        all.extend(args.iter().map(String::as_str));
        let out = run(case.bin, &dir, &all);
        let text = format!("{}{}", out.out, out.err);
        let mut wrong = Vec::new();
        if out.code != Some(case.code) {
            wrong.push(format!("結束碼要 {}", case.code));
        }
        for want in case.says {
            if !text.contains(want) {
                wrong.push(format!("輸出沒有「{want}」"));
            }
        }
        let lead = match case.code {
            0 => Some("過了："),
            1 => Some("沒過："),
            _ => None,
        };
        if let Some(lead) = lead
            && !out.last().starts_with(lead)
        {
            wrong.push(format!("最後一行要以「{lead}」開頭"));
        }
        // 參數或資料檔錯時不建試跑的資料夾，旁邊不留東西。
        if case.code == 2 && copy_dir(&db).exists() {
            wrong.push("參數或資料檔錯，卻在旁邊建了試跑的資料夾".to_string());
        }
        if copy_left(&db) != case.copy_left {
            wrong.push(format!("留副本要是 {}", case.copy_left));
        }
        if let Some(v) = case.file_version_after
            && file_version(&db) != v
        {
            wrong.push(format!(
                "原檔結構版本要還是第 {v} 版，現在是 {}",
                file_version(&db)
            ));
        }
        if let Some(before) = before
            && db.exists()
            && versions(&db) != before
        {
            wrong.push("原檔有工作的版本號變了".to_string());
        }
        if !wrong.is_empty() {
            failures.push(format!(
                "【{}】{}\n{}",
                case.name,
                wrong.join("；"),
                out.show()
            ));
        }
    }
    assert!(failures.is_empty(), "\n{}", failures.join("\n\n"));

    // 「少一號的結構」那列之後，正式版照樣唯讀開得了原檔：原檔沒被升級。
    Reader::open(&root.join("c1/data/foreman.db")).unwrap();
}

/// 用「下一版」開一件工作，資料檔就是第 18 版。
fn next_job_new(home: &Path, db: &Path) {
    let table = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples/tables/demo-gates.toml");
    let out = run(
        Bin::Next("table"),
        home,
        &[
            "job",
            "new",
            table.to_str().unwrap(),
            "--db",
            db.to_str().unwrap(),
            "--project",
            "p",
            "--title",
            "第 18 版開的",
            "--given",
            "extra=true",
        ],
    );
    assert_eq!(out.code, Some(0), "下一版開不了工作：{}", out.show());
}

/// 控制程式（這裡由測試行程拿著寫入權）開著、而且有一筆寫入的交易還沒交時：試跑照樣過、用不到寫入權，
/// 跑完寫入的那一支照樣寫得進去。也守住「唯讀連線的 `VACUUM INTO` 在寫入方開著交易時成功」，升級 SQLite 不退步。
#[test]
fn selfcheck_while_the_writer_is_open() {
    let dir = temp_dir("selfcheck-writer-open");
    let db = dir.join("foreman.db");
    make(&db);
    let w = {
        let _guard = FORK.lock().unwrap_or_else(|e| e.into_inner());
        Writer::open(&db, clock()).unwrap()
    };
    let pending = Connection::open(&db).unwrap();
    pending
        .execute_batch(
            "BEGIN IMMEDIATE; UPDATE jobs SET version = version + 1, title = '還沒交' WHERE id = 1;",
        )
        .unwrap();
    let out = run(
        Bin::Foreman,
        &dir,
        &["selfcheck", "--db", db.to_str().unwrap()],
    );
    assert_eq!(out.code, Some(0), "{}", out.show());
    assert!(out.last().starts_with("過了："), "{}", out.show());
    pending.execute_batch("ROLLBACK;").unwrap();
    w.handle()
        .open_job(walk_job("試跑之後開的", false))
        .unwrap();
    drop(w);
}

/// 另一個試跑拿著 `selfcheck.lock`：回 75、上次留下的副本沒被刪。
#[test]
fn selfcheck_lock_taken() {
    let dir = temp_dir("selfcheck-lock");
    let db = dir.join("foreman.db");
    make(&db);
    let copies = copy_dir(&db);
    std::fs::create_dir_all(&copies).unwrap();
    std::fs::write(copies.join("copy.db"), b"left over").unwrap();
    let lock = OpenOptions::new()
        .create(true)
        .truncate(false)
        .write(true)
        .open(copies.join("selfcheck.lock"))
        .unwrap();
    lock.try_lock().unwrap();
    let out = run(
        Bin::Foreman,
        &dir,
        &["selfcheck", "--db", db.to_str().unwrap()],
    );
    assert_eq!(out.code, Some(75), "{}", out.show());
    assert!(out.last().starts_with("沒試成："), "{}", out.show());
    assert_eq!(std::fs::read(copies.join("copy.db")).unwrap(), b"left over");
    drop(lock);
}

/// 對副本開寫入那一支時拿不到副本的鎖（`copy.db.lock` 被別人拿著）：跟這一版好不好無關，回 75 不是 1。
#[test]
fn selfcheck_copy_lock_taken() {
    let dir = temp_dir("selfcheck-copy-lock");
    let db = dir.join("foreman.db");
    make(&db);
    let copies = copy_dir(&db);
    std::fs::create_dir_all(&copies).unwrap();
    let lock = OpenOptions::new()
        .create(true)
        .truncate(false)
        .write(true)
        .open(copies.join("copy.db.lock"))
        .unwrap();
    lock.try_lock().unwrap();
    let out = run(
        Bin::Foreman,
        &dir,
        &["selfcheck", "--db", db.to_str().unwrap()],
    );
    assert_eq!(out.code, Some(75), "{}", out.show());
    assert!(out.last().starts_with("沒試成："), "{}", out.show());
    assert!(out.out.contains("改版時副本寫不進去"), "{}", out.show());
    drop(lock);
}

/// 資料檔路徑不是 UTF-8：回 2，旁邊不建試跑的資料夾。
#[test]
fn selfcheck_non_utf8_path() {
    use std::os::unix::ffi::OsStrExt;
    let dir = temp_dir("selfcheck-non-utf8");
    let good = dir.join("foreman.db");
    make(&good);
    let name = std::ffi::OsStr::from_bytes(b"f\xff.db");
    let bad = dir.join(name);
    std::fs::rename(&good, &bad).unwrap();
    let mut cmd = Command::new(env!("CARGO_BIN_EXE_foreman"));
    cmd.arg("selfcheck")
        .arg("--db")
        .arg(&bad)
        .env("HOME", &dir)
        .env_remove("XDG_DATA_HOME");
    let o = {
        let _guard = FORK.lock().unwrap_or_else(|e| e.into_inner());
        cmd.output().unwrap()
    };
    assert_eq!(
        o.status.code(),
        Some(2),
        "{}",
        String::from_utf8_lossy(&o.stderr)
    );
    let mut side = bad.into_os_string();
    side.push(".selfcheck");
    assert!(
        !Path::new(&side).exists(),
        "路徑錯了卻在旁邊建了試跑的資料夾"
    );
}

/// 首頁那一包的 `upgrade_raw`（頁頂「換新版沒換成」那行的原文）。
fn upgrade_raw(db: &Path) -> Option<String> {
    let reader = Reader::open(db).unwrap();
    let home = foreman::web::data::home(&reader, store_common::NOW).unwrap();
    home["upgrade_raw"].as_str().map(str::to_string)
}

/// 控制程式開著（這裡由測試行程拿著寫入權、開著通道）：下一版試跑沒過 → 頁頂寫原因；正式版試跑過了 → 收掉。
/// 下一版的格式號、資料檔結構版本跟開著的這支不同，照樣收得到（試跑結果不帶號碼）。
#[test]
fn selfcheck_result_shows_on_the_running_daemons_page() {
    use foreman::inbox::serve::Inbox;
    use foreman::web::pair::Pairing;
    let dir = temp_dir("selfcheck-tells-daemon");
    let db = dir.join("foreman.db");
    make(&db);
    let w = {
        let _guard = FORK.lock().unwrap_or_else(|e| e.into_inner());
        Writer::open(&db, clock()).unwrap()
    };
    let inbox = Inbox::open(
        &db,
        &w,
        std::sync::Arc::new(Pairing::new(Err("測試".to_string()))),
    )
    .unwrap();
    assert_eq!(upgrade_raw(&db), None);
    // 工人起的 AI 下的試跑不送：頁頂是給人看的系統狀態。拿掉 `tell_daemon` 開頭那道守門這裡紅
    // （跑的是下一版範例程式：單獨跑這支檔前先 `cargo build --locked -p foreman --example foreman-next`）。
    let out = run_env(
        Bin::Next("broken"),
        &dir,
        &["selfcheck", "--db", db.to_str().unwrap()],
        &[("FOREMAN_JOB", "1")],
    );
    assert_eq!(out.code, Some(1), "{}", out.show());
    assert!(
        out.out
            .contains("有 FOREMAN_JOB（工人起的 AI）：不把結果交給控制程式"),
        "{}",
        out.show()
    );
    assert_eq!(upgrade_raw(&db), None, "工人起的 AI 試跑卻寫進了頁頂");
    let out = run(
        Bin::Next("broken"),
        &dir,
        &["selfcheck", "--db", db.to_str().unwrap()],
    );
    assert_eq!(out.code, Some(1), "{}", out.show());
    assert!(
        out.out
            .contains("已交給開著的控制程式：新首頁頁頂會寫「換新版沒換成」"),
        "{}",
        out.show()
    );
    let raw = upgrade_raw(&db).expect("頁頂要有換新版沒換成那行");
    assert!(
        raw.starts_with("試跑沒過：") && raw.ends_with("；舊版照跑"),
        "{raw}"
    );
    assert!(raw.contains("no_such_table"), "原因是第一項：{raw}");
    let out = run(
        Bin::Foreman,
        &dir,
        &["selfcheck", "--db", db.to_str().unwrap()],
    );
    assert_eq!(out.code, Some(0), "{}", out.show());
    assert!(out.out.contains("那行收掉了"), "{}", out.show());
    assert_eq!(upgrade_raw(&db), None, "過了就收掉");
    drop(inbox);
    drop(w);
}

/// 控制程式沒開：下一版（多一號改版檔）試跑沒過，只印一行說網頁不會顯示；原檔一個位元組都沒變、結構版本沒變。
/// 把 `inbox::door::send_note` 換成先開寫入那一支（`Door::open`）的話，下一版會把原檔升級，這支紅。
#[test]
fn selfcheck_without_a_daemon_leaves_the_file_byte_for_byte() {
    let dir = temp_dir("selfcheck-no-daemon");
    let db = dir.join("foreman.db");
    make(&db);
    let before = std::fs::read(&db).unwrap();
    let version_before = file_version(&db);
    let out = run(
        Bin::Next("broken"),
        &dir,
        &["selfcheck", "--db", db.to_str().unwrap()],
    );
    assert_eq!(out.code, Some(1), "{}", out.show());
    assert!(
        out.out.contains("控制程式沒開，網頁不會顯示這次結果"),
        "{}",
        out.show()
    );
    assert_eq!(std::fs::read(&db).unwrap(), before, "原檔被動過");
    assert_eq!(file_version(&db), version_before);
    let out = run(
        Bin::Next("table"),
        &dir,
        &["selfcheck", "--db", db.to_str().unwrap()],
    );
    assert_eq!(out.code, Some(0), "{}", out.show());
    assert_eq!(std::fs::read(&db).unwrap(), before, "過了也不動原檔");
}
