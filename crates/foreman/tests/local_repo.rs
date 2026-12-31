//! 合併後什麼時候去看你電腦上那份、提醒什麼時候開與收（`local_repo::LocalRepos`）。
//!
//! 邊界：資料檔是真的（專案、工作、合併過的 PR 都在裡面，提醒也真的寫進去），「看一次」換成照排好的回答；
//! 現在幾點與過了多久都用傳的，不真的等。最後一支起真的 `foreman run`，叫真的 git。
//! 拿掉會紅的：另一條執行緒做、兩分鐘內再看一次、一下就過去的第一次不提醒、三天前的不看、開始看的那一刻才算處理到哪、
//! 停下時等正在換的那次。
//! 保護不到：真的 GitHub 與登入；系統停服務時的 90 秒。每種原因怎麼判在 `tests/local_update.rs`。
#![allow(clippy::unwrap_used, clippy::expect_used)]

mod store_common;
mod worker_common;
mod workspace_common;

use foreman::local_repo::update::{Door, Why};
use foreman::local_repo::{FRESH, LATER, LIST, LocalRepos, Look, OLD, SOON, Seen};
use foreman::store::read::Reader;
use foreman::store::writer::Writer;
use foreman::store::{ALERT_LOCAL_REPO, AlertWrite, By, Millis, Project};
use rusqlite::{Connection, params};
use std::os::unix::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, mpsc};
use std::time::{Duration, Instant};
use store_common::{NOW, new_job, temp_dir, ticking_clock};
use worker_common::{Running, wait_until_or};
use workspace_common::{Site, sh_git, site};

const LIMIT: Duration = Duration::from_secs(20);
const SEC: Duration = Duration::from_secs(1);

/// 你改了沒提交、新版也改了的檔。
fn dirty(file: &str) -> Why {
    Why::Dirty(vec![file.to_string()])
}

type Got = Result<(String, bool), (Why, String)>;

fn moved() -> Got {
    Ok(("0123456789abcdef".to_string(), true))
}

fn had() -> Got {
    Ok(("0123456789abcdef".to_string(), false))
}

fn not(why: Why) -> Got {
    Err((why, "細節".to_string()))
}

fn project(name: &str) -> Project {
    Project {
        name: name.to_string(),
        path: format!("/you/{name}"),
        remote: Some(format!("https://github.com/you/{name}")),
        branch: "main".to_string(),
        checks: None,
        pick: None,
        ui_paths: None,
        lessons: None,
        pr_title: None,
        keep_running: None,
        only_you: None,
        merge_behind: false,
    }
}

/// 這個專案多一件工作，它的 PR 在 `at` 變成 `state`。
fn pr(w: &Writer, db: &Path, project: &str, state: &str, at: Millis) {
    let mut job = new_job("一件");
    job.project = project.to_string();
    let id = w.handle().open_job(job).unwrap();
    let sql = "INSERT INTO prs (job_id, number, url, head, state, updated_at) VALUES (?1, 1, 'https://github.com/you/x/pull/1', 'abc', ?2, ?3)";
    let c = Connection::open(db).unwrap();
    c.execute(sql, params![id, state, at]).unwrap();
}

/// 開著的提醒：（專案, 原文, 從什麼時候）。
fn open_alerts(db: &Path) -> Vec<(String, String, Millis)> {
    let c = Connection::open(db).unwrap();
    let sql = "SELECT subject, raw, since FROM alerts WHERE kind = 'local_repo' AND cleared_at IS NULL ORDER BY subject";
    let mut q = c.prepare(sql).unwrap();
    let rows = q
        .query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))
        .unwrap();
    rows.collect::<Result<_, _>>().unwrap()
}

struct Desk {
    w: Writer,
    db: PathBuf,
    repos: LocalRepos,
    looked: Arc<Mutex<Vec<String>>>,
    base: Instant,
}

/// 照排好的結果一次回一個，看了哪個專案記下來。
fn fake(results: Vec<Got>) -> (Look, Arc<Mutex<Vec<String>>>) {
    let looked = Arc::new(Mutex::new(Vec::new()));
    let (n, left) = (Arc::clone(&looked), Mutex::new(results.into_iter()));
    let look: Look = Arc::new(move |p, _| {
        n.lock().unwrap().push(p.name.clone());
        Seen {
            got: left.lock().unwrap().next().expect("多看了一次"),
            notes: Vec::new(),
        }
    });
    (look, looked)
}

impl Desk {
    /// 登記好 `demo`，還沒有合併過的。
    fn new(test: &str, results: Vec<Got>) -> Desk {
        let db = temp_dir(&format!("local-{test}")).join("foreman.db");
        let w = Writer::open(&db, ticking_clock()).unwrap();
        w.handle().set_project(project("demo"), By::Cli).unwrap();
        let (look, looked) = fake(results);
        Desk {
            repos: LocalRepos::with(&db, look),
            w,
            db,
            looked,
            base: Instant::now(),
        }
    }

    /// 重開控制程式：記憶體清空，資料檔還在。
    fn restart(&mut self, results: Vec<Got>) {
        let (look, looked) = fake(results);
        self.repos = LocalRepos::with(&self.db, look);
        self.looked = looked;
    }

    fn merged(&self, project: &str, at: Millis) {
        pr(&self.w, &self.db, project, "merged", at);
    }

    fn looked(&self) -> usize {
        self.looked.lock().unwrap().len()
    }

    /// 過了 `after`、現在是 `now`：叫一次，有起就等它回來、收下。回印的行。
    fn step(&mut self, now: Millis, after: Duration) -> Vec<String> {
        let (at, h) = (self.base + after, self.w.handle());
        let mut tell = |name: &str, open: Option<String>| {
            let (kind, subject) = (ALERT_LOCAL_REPO.to_string(), name.to_string());
            let w = match open {
                Some(raw) => AlertWrite::Set { kind, subject, raw },
                None => AlertWrite::Clear { kind, subject },
            };
            h.alert(w).map(drop).map_err(|e| e.to_string())
        };
        let mut lines = self.repos.patrol(now, at, &mut tell);
        let until = Instant::now() + LIMIT;
        while self.repos.busy() {
            assert!(Instant::now() < until, "等不到它看完");
            std::thread::sleep(Duration::from_millis(5));
            lines.extend(self.repos.patrol(now, at, &mut tell));
        }
        lines
    }
}

/// 合併過就看一次、更新好了印一行；同一次合併不再看，又合一件才再看。沒合併的、沒有遠端的不看。
#[test]
fn each_merge_is_followed_once() {
    let mut d = Desk::new("once", vec![moved(), had()]);
    pr(&d.w, &d.db, "demo", "mergeable", NOW - FRESH);
    let mut local = project("local");
    local.remote = None;
    d.w.handle().set_project(local, By::Cli).unwrap();
    d.merged("local", NOW - FRESH);
    d.merged("沒登記", NOW - FRESH);
    assert!(d.step(NOW, Duration::ZERO).is_empty());
    assert_eq!(d.looked(), 0);
    d.merged("demo", NOW - FRESH);
    assert!(d.step(NOW, LIST - SEC).is_empty(), "不到 10 秒又查資料檔");
    assert_eq!(
        d.step(NOW, LIST),
        ["demo 合併後更新好了：/you/demo 現在是 0123456"]
    );
    assert!(d.step(NOW, LATER * 3).is_empty());
    assert_eq!(d.looked(), 1, "同一次合併看了兩次");
    d.merged("demo", NOW - FRESH + 1);
    assert!(d.step(NOW, LATER * 4).is_empty(), "本來就有了不用說");
    assert_eq!((d.looked(), open_alerts(&d.db)), (2, vec![]));
}

/// 剛合併兩分鐘內看完都好：GitHub 可能還給舊的，1 分鐘後再看一次；過了兩分鐘看的才算數。
#[test]
fn a_fresh_merge_is_looked_at_again() {
    let mut d = Desk::new("fresh", vec![had(), moved()]);
    d.merged("demo", NOW);
    d.step(NOW + 10_000, Duration::ZERO);
    assert!(d.step(NOW + 69_000, SOON - SEC).is_empty());
    assert_eq!(d.looked(), 1);
    assert_eq!(d.step(NOW + FRESH, SOON + LIST).len(), 1);
    assert!(d.step(NOW + FRESH * 9, LATER * 9).is_empty());
    assert_eq!(d.looked(), 2);
}

/// 更新不了：馬上提醒，一個專案一則；同一個原因再合一件也不多一則、開始時間不變、不再印；10 分鐘看一次，換了檔名就換字，好了自己收掉。
#[test]
fn one_alert_per_project_until_it_is_updated() {
    let same = || not(dirty("a.txt"));
    let git = Err((dirty("a.txt"), "換了 git 的原話".to_string()));
    let results = vec![same(), same(), git, not(dirty("b.txt")), moved()];
    let mut d = Desk::new("alert", results);
    d.merged("demo", NOW - FRESH);
    let raw = dirty("a.txt").words(&project("demo"));
    assert_eq!(d.step(NOW, Duration::ZERO), [format!("{raw}（細節）")]);
    let first = open_alerts(&d.db);
    assert_eq!(
        (first.len(), &first[0].0, &first[0].1),
        (1, &"demo".into(), &raw)
    );
    d.merged("demo", NOW);
    assert!(d.step(NOW, LATER - SEC).is_empty());
    assert_eq!(d.looked(), 1, "不到 10 分鐘又看");
    assert!(d.step(NOW, LATER + LIST).is_empty(), "同一句又印一次");
    assert_eq!((d.looked(), open_alerts(&d.db)), (2, first.clone()));
    // 只換了細節：紀錄查得到，首頁那則不變。
    assert_eq!(
        d.step(NOW, LATER * 2 + LIST * 2),
        [format!("{raw}（換了 git 的原話）")]
    );
    assert_eq!(open_alerts(&d.db), first);
    // 換了檔：同一則換字。
    assert_eq!(d.step(NOW, LATER * 4).len(), 1);
    let now = open_alerts(&d.db);
    assert_eq!((now.len(), now[0].2), (1, first[0].2));
    assert_eq!(now[0].1, dirty("b.txt").words(&project("demo")));
    assert_eq!(d.step(NOW + FRESH, LATER * 6).len(), 1);
    assert_eq!(open_alerts(&d.db), []);
}

/// 一下就過去的原因：第一次只印，1 分鐘後再看還是不行才提醒；已經開著的提醒第一次不動它。
#[test]
fn a_passing_reason_waits_a_minute() {
    let results = vec![not(Why::GitBusy), not(Why::Running), not(Why::Fetch)];
    let mut d = Desk::new("passing", results);
    d.merged("demo", NOW - FRESH);
    assert_eq!(d.step(NOW, Duration::ZERO).len(), 1);
    assert_eq!(open_alerts(&d.db), [], "第一次就提醒了");
    d.step(NOW, SOON - SEC);
    assert_eq!(d.looked(), 1);
    d.step(NOW, SOON + LIST);
    let running = open_alerts(&d.db);
    assert_eq!(running[0].1, Why::Running.words(&project("demo")));
    d.step(NOW, SOON * 3);
    assert_eq!(d.looked(), 2, "提醒了之後每 10 分鐘才看");
    d.step(NOW, LATER * 2);
    assert_eq!(open_alerts(&d.db)[0].1, Why::Fetch.words(&project("demo")));

    d.restart(vec![not(Why::GitBusy), moved()]);
    let before = open_alerts(&d.db);
    d.step(NOW, Duration::ZERO);
    assert_eq!((d.looked(), open_alerts(&d.db)), (1, before));
    d.step(NOW, SOON);
    assert_eq!(open_alerts(&d.db), []);
}

/// 三天前合的不看，提醒還開著的照看；專案改成沒有遠端就收掉它的提醒。一次看一個，沒更新的不擋別的專案。
#[test]
fn old_merges_and_gone_projects() {
    let old = NOW - OLD - 1;
    let mut d = Desk::new("old", vec![not(dirty("a.txt")), not(dirty("a.txt"))]);
    d.w.handle().set_project(project("two"), By::Cli).unwrap();
    d.merged("demo", old);
    d.merged("two", NOW - OLD);
    d.step(NOW, Duration::ZERO);
    assert_eq!(*d.looked.lock().unwrap(), ["two"]);
    d.merged("demo", NOW - OLD);
    d.step(NOW, LIST);
    assert_eq!(*d.looked.lock().unwrap(), ["two", "demo"]);
    let mut gone = project("two");
    gone.remote = None;
    d.w.handle().set_project(gone, By::Cli).unwrap();
    d.restart(vec![moved()]);
    d.step(NOW + OLD, Duration::ZERO);
    assert_eq!((d.looked(), open_alerts(&d.db)), (1, vec![]));
}

/// 收掉提醒那次沒寫進資料檔：1 分鐘後再看一次、再收，不會一直寫著沒更新。
#[test]
fn a_clear_that_was_not_written_is_tried_again() {
    let mut d = Desk::new("unwritten", vec![moved(), had()]);
    d.merged("demo", NOW - FRESH);
    let mut told = 0;
    let mut run = |d: &mut Desk, after: Duration, ok: bool| {
        let (at, until) = (d.base + after, Instant::now() + LIMIT);
        let mut lines = Vec::new();
        loop {
            lines.extend(d.repos.patrol(NOW, at, &mut |_, open| {
                assert_eq!(open, None);
                told += 1;
                if ok { Ok(()) } else { Err("滿了".into()) }
            }));
            if !d.repos.busy() {
                return (lines, told);
            }
            assert!(Instant::now() < until);
            std::thread::sleep(Duration::from_millis(5));
        }
    };
    let (lines, told) = run(&mut d, Duration::ZERO, false);
    assert_eq!((lines[1].as_str(), told), ("滿了", 1));
    assert_eq!(run(&mut d, SOON, true), (vec![], 2));
    assert_eq!(run(&mut d, LATER, true), (vec![], 2));
}

/// 看的那條自己當掉：照出錯提醒，控制程式不跟著倒。
#[test]
fn a_crash_is_an_error() {
    let mut d = Desk::new("crash", Vec::new());
    d.merged("demo", NOW - FRESH);
    d.repos = LocalRepos::with(&d.db, Arc::new(|_, _| panic!("測試故意當掉")));
    d.step(NOW, Duration::ZERO);
    let raw = Why::GitFailed.words(&project("demo"));
    assert_eq!(open_alerts(&d.db)[0].1, raw);
}

/// 卡住不回：每一輪馬上回來、不起第二條。看的途中又合一件，看完會為它再看一次。
#[test]
fn a_stuck_look_does_not_hold_the_round() {
    let mut d = Desk::new("stuck", Vec::new());
    d.merged("demo", NOW - FRESH * 2);
    let (go, wait) = mpsc::channel::<()>();
    let (wait, count) = (Mutex::new(wait), Arc::clone(&d.looked));
    let look: Look = Arc::new(move |p, _| {
        count.lock().unwrap().push(p.name.clone());
        wait.lock().unwrap().recv().unwrap();
        Seen {
            got: had(),
            notes: Vec::new(),
        }
    });
    d.repos = LocalRepos::with(&d.db, look);
    let quiet = &mut |_: &str, _| Ok(());
    let began = Instant::now();
    for s in 0..3600 {
        let lines = d.repos.patrol(NOW, d.base + SEC * s, quiet);
        assert!(lines.is_empty() && d.repos.busy(), "第 {s} 秒");
    }
    assert!(began.elapsed() < LIMIT, "巡查等了 git");
    d.merged("demo", NOW - FRESH);
    go.send(()).unwrap();
    go.send(()).unwrap();
    assert!(d.step(NOW, SEC * 3600).is_empty());
    d.step(NOW, SEC * 3700);
    d.step(NOW, SEC * 9000);
    assert_eq!(d.looked(), 2);
}

/// 停下控制程式：正在換檔案的等它做完；還沒開始換的不等，而且之後開始不了。
#[test]
fn stopping_waits_only_for_files_being_changed() {
    let d = Desk::new("stop", Vec::new());
    d.merged("demo", NOW - FRESH);
    let quiet = &mut |_: &str, _| Ok(());
    let done = Arc::new(AtomicBool::new(false));
    let (inside, entered) = mpsc::channel::<()>();
    let flag = Arc::clone(&done);
    let look: Look = Arc::new(move |_, door: &Door| {
        assert!(door.enter());
        inside.send(()).unwrap();
        std::thread::sleep(Duration::from_millis(300));
        flag.store(true, Ordering::SeqCst);
        door.leave();
        Seen {
            got: moved(),
            notes: Vec::new(),
        }
    });
    let mut repos = LocalRepos::with(&d.db, look);
    repos.patrol(NOW, d.base, quiet);
    entered.recv_timeout(LIMIT).unwrap();
    repos.finish();
    assert!(done.load(Ordering::SeqCst), "檔案換到一半就停了");

    let (go, wait) = mpsc::channel::<()>();
    let (said, entered) = mpsc::channel::<bool>();
    let wait = Mutex::new(wait);
    let look: Look = Arc::new(move |_, door: &Door| {
        wait.lock().unwrap().recv().unwrap();
        said.send(door.enter()).unwrap();
        Seen {
            got: had(),
            notes: Vec::new(),
        }
    });
    let mut repos = LocalRepos::with(&d.db, look);
    repos.patrol(NOW, d.base, quiet);
    let began = Instant::now();
    repos.finish();
    assert!(began.elapsed() < LIMIT, "還在抓的也等了");
    go.send(()).unwrap();
    assert!(
        !entered.recv_timeout(LIMIT).unwrap(),
        "停下之後還開始換檔案"
    );
}

/// 開真的 `foreman run`，自成一組（終端機的 Ctrl-C 送給整組）。
fn start(s: &Site, db: &Path, log: &Path) -> Running {
    let tables = s.dir.join("tables");
    std::fs::create_dir_all(&tables).unwrap();
    let file = std::fs::File::create(log).unwrap();
    let mut c = Command::new(env!("CARGO_BIN_EXE_foreman"));
    c.args(["run", "--web-port", "0", "--every", "100", "--db"])
        .arg(db)
        .arg("--tables")
        .arg(tables)
        .process_group(0)
        .stdin(Stdio::null())
        .stderr(file.try_clone().unwrap())
        .stdout(file);
    Running(c.spawn().unwrap())
}

/// 場地登記好、有一件合併過的。
fn followed(s: &Site) -> (PathBuf, PathBuf) {
    let db = s.dir.join("foreman.db");
    let w = Writer::open(&db, Box::new(workspace_common::now_ms)).unwrap();
    w.handle().set_project(s.project(), By::Cli).unwrap();
    let at = workspace_common::now_ms() - FRESH;
    pr(&w, &db, "demo", "merged", at);
    (db, s.dir.join("run.log"))
}

/// 終端機按 Ctrl-C 時檔案正換到一半：git 不跟著停，換完才結束，不留半套。
#[test]
fn ctrl_c_does_not_cut_an_update_in_half() {
    let s = site("local-ctrl-c");
    let files: [(&str, Option<&[u8]>); 2] = [("a.txt", Some(b"a")), ("new.txt", Some(b"new\n"))];
    let tip = s.on_main("new", &files);
    let (db, log) = followed(&s);
    let began = s.dir.join("began");
    let slow = format!("touch '{}'; sleep 1; cat", began.display());
    sh_git(&s.user, &["config", "filter.slow.smudge", &slow]);
    std::fs::write(s.user.join(".git/info/attributes"), "*.txt filter=slow\n").unwrap();
    let said = || std::fs::read_to_string(&log).unwrap();
    let mut run = start(&s, &db, &log);
    let limit = Duration::from_secs(60);
    wait_until_or(limit, "開始換檔案", || began.exists(), said);
    let group = format!("-{}", run.0.id());
    let sent = Command::new("kill").args(["-INT", "--", &group]).status();
    assert!(sent.unwrap().success());
    assert!(run.0.wait().unwrap().success(), "{}", said());
    assert_eq!(sh_git(&s.user, &["rev-parse", "HEAD"]).trim(), tip);
    assert_eq!(sh_git(&s.user, &["status", "--porcelain"]), "");
}

/// 真的開控制程式：新版也改了你沒提交的檔，提醒開著、檔沒動；還原再開，自己更新、提醒收掉，旁邊沒提交的檔還在。
#[test]
fn the_real_program_updates_your_copy() {
    let s = site("local-run");
    let new: [(&str, Option<&[u8]>); 2] =
        [("new.txt", Some(b"new\n")), ("README.md", Some(b"new\n"))];
    let tip = s.on_main("new", &new);
    let (db, log) = followed(&s);
    let start = || start(&s, &db, &log);
    let said = || std::fs::read_to_string(&log).unwrap();
    let head = || sh_git(&s.user, &["rev-parse", "HEAD"]).trim().to_string();
    let limit = Duration::from_secs(60);
    let old = head();
    std::fs::write(s.user.join("README.md"), "我改的\n").unwrap();
    let run = start();
    wait_until_or(limit, "提醒開著", || !open_alerts(&db).is_empty(), said);
    assert_eq!(
        open_alerts(&db)[0].1,
        dirty("README.md").words(&s.project())
    );
    assert!(run.stop().success());
    assert_eq!(head(), old);
    let kept = std::fs::read_to_string(s.user.join("README.md")).unwrap();
    assert_eq!(kept, "我改的\n");

    sh_git(&s.user, &["checkout", "-q", "README.md"]);
    std::fs::write(s.user.join("run.sh"), "也是我改的\n").unwrap();
    let run = start();
    wait_until_or(limit, "提醒收掉", || open_alerts(&db).is_empty(), said);
    assert_eq!(head(), tip);
    let kept = std::fs::read_to_string(s.user.join("run.sh")).unwrap();
    assert_eq!(kept, "也是我改的\n");
    assert!(run.stop().success());
    assert!(said().contains("demo 合併後更新好了："), "{}", said());
}

/// 看哪些專案要更新時，登記的每一欄都讀得到，合併時間與提醒開著沒有也沒有錯位。
#[test]
fn merged_projects_carry_the_whole_registration() {
    let d = Desk::new("whole", vec![]);
    let full = Project {
        ui_paths: Some(vec!["web/".to_string()]),
        lessons: Some("/you/notes.md".to_string()),
        pr_title: Some("conventional".to_string()),
        keep_running: Some(vec!["bin/".to_string(), "hooks/".to_string()]),
        ..project("demo")
    };
    d.w.handle().set_project(full.clone(), By::Cli).unwrap();
    d.merged("demo", 1234);
    let read = || Reader::open(&d.db).unwrap().merged_projects().unwrap();
    assert_eq!(read(), [(full.clone(), 1234, false)]);
    let (kind, subject) = (ALERT_LOCAL_REPO.to_string(), "demo".to_string());
    let raw = "沒更新".to_string();
    let set = AlertWrite::Set { kind, subject, raw };
    d.w.handle().alert(set).unwrap();
    assert_eq!(read(), [(full, 1234, true)]);
}
