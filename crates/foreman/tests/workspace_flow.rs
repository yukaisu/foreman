//! 照一份小表整條走：開資料夾 → 計畫 → 開分支 → 實作 → 取回 → 審查 → 關卡 → 交接 → 收尾。
//! 寫計畫的 AI 讀得到程式碼；計畫階段、審查、交接多留的檔不進工作分支；實作說不過再進一次時前面改的還在；
//! 審查退回實作時，審查留下的檔在實作開始前被還原掉；使用者的 repo 從頭到尾沒被動。
//! 審查、交接開始前工人放的「這次的改動」（`foreman-from-user/changes.txt`）列出實作新加與改過的檔，
//! 實作那格開始時它已經被刪掉，也不會進工作分支（拿掉 `run.rs` 的 `clear_looks`，實作第 3 次看得到它、這支會紅）。
//! 收尾在刪完 AI 那份、刪完控制程式那份之後各被砍一次，重派照樣刪乾淨，不會把這件工作的東西當成舊工作的搬到旁邊
//! （巡查派收尾時不叫 `prepare_work`，拿掉那個判斷這支會紅：執行資料夾多出 `.old-`）。
//! 開分支之前另有一支：換到別格就從主分支開始，同一格再進來留著上一版（`restore_for` 開分支之前那段）。
//! 另一支：資料檔重建、編號從頭算時，新工作不會接到舊工作的程式碼、控制程式那份與對話。
//!
//! 邊界：正式的巡查（`Engine` 裡的 `Watcher<Systemd>`）、真的使用者層 systemd、真的工人（`foreman worker`）、
//! 真的背景程式（`foreman program`）、真的假 AI（`foreman fake-ai`）。收尾頭兩次在測試行程裡跑到某個小步驟就停、
//! 不真的起背景程式（學被砍），巡查看到它不在就重派；第三次照正式的起。每一格 AI 做什麼由測試決定：起工人前把派工單裡的題目
//! 換成這一格這一次的劇本（`fake: sh …` 改檔、`fake: result …`、`fake: files …`），其餘照正式的走。
//! 巡查由測試一輪一輪叫，用真的時間；使用者的 repo 與遠端是暫存資料夾裡造的（tests/workspace_common）。
//! 要能用 `systemctl --user`：本機登入就有；GitHub 上由 CI 的「打開使用者層 systemd」那步打開。
//! `watch.rs` 的還原（`restore_for`）改成一律還原，「實作說不過再進一次」那段會紅（第一段被還原掉）；一律不還原，
//! 「審查退回實作」那段會紅（實作看得到審查的筆記）。每一格派工單帶不帶還原也逐格比。
//! `restore_for` 第二條（標了的都已取回）只對新表開不出來的舊順序工作有差，這裡守不到（見它的註解）。
//!
//! 拿到編輯器改另有兩支：審過後拿去改、交還、取回不過退回實作，改的還在（拿掉 `restore_for` 開頭「交還後還沒取回不還原」會紅）；
//! 審不過退回實作、工人還沒起就暫停再開始，審查留的檔照樣被還原（拿掉「進格記號不在的 AI 列不算」會紅）。
//!
//! 保護不到：三個動作被砍在中間（tests/workspace_crash.rs）；真的 Claude Code（之後走到合併那條線用練習 repo 驗）。
#![allow(clippy::unwrap_used, clippy::expect_used)]

mod store_common;
mod workspace_common;

use foreman::cmd_job;
use foreman::engine::Engine;
use foreman::engine::outside::AppendLog;
use foreman::engine::program::message as program_message;
use foreman::engine::program::workspace::cleanup;
use foreman::store::read::Reader;
use foreman::store::writer::{Handle, Writer};
use foreman::store::{Actor, By, JobId, LoanDone, LoanWrite, Move, NewJob, Opening, Read, Shelf};
use foreman::worker::message::{Order, read_order, run_dir, write_order};
use foreman::worker::name::Names;
use foreman::worker::service::{ServiceError, Services, Started, Systemd, WorkerCommand};
use foreman::worker::watch::{Config, Watcher};
use foreman_core::decide::{Event, Status, Why};
use foreman_core::snapshot::freeze;
use foreman_core::table::FileError;
use std::cell::RefCell;
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::time::{Duration, Instant};
use store_common::{move_to, send};
use workspace_common::{Site, fingerprint, site};

const TABLE: &str = r#"title = "小表"
name = "ws-flow"
format = 4

[facts.changed_lines]
type = "int"
set_by = "collect"

[[step]]
id = "open-workspace"
kind = "program"
action = "open-workspace"

[[step]]
id = "plan"
kind = "ai"
prompt = "p/a.md"

[[step]]
id = "open-branch"
kind = "program"
action = "open-branch"

[[step]]
id = "implement"
kind = "ai"
prompt = "p/a.md"
keeps_changes = true
on_fail = { back_to = "implement", max = 1 }

[[step]]
id = "collect"
kind = "program"
action = "collect-changes"
sets = ["changed_lines"]
on_fail = { back_to = "implement", max = 2 }

[[step]]
id = "review"
kind = "ai"
prompt = "p/a.md"
on_fail = { back_to = "implement", max = 1 }

[[step]]
id = "approve"
kind = "gate"
title = "核准合併"

[[step]]
id = "handoff"
kind = "ai"
prompt = "p/a.md"

[[step]]
id = "cleanup"
kind = "program"
action = "cleanup"
"#;

/// 開分支之前那一段：畫圖（要看過）→ 寫計畫 → 審計畫（不過退回寫計畫）→ 核准計畫。
const BEFORE_BRANCH: &str = r#"title = "開分支之前"
name = "ws-before-branch"
format = 4

[[step]]
id = "open-workspace"
kind = "program"
action = "open-workspace"

[[step]]
id = "draw"
kind = "ai"
prompt = "p/a.md"

[[step]]
id = "look"
kind = "gate"
title = "看圖"
reject_to = "draw"

[[step]]
id = "plan"
kind = "ai"
prompt = "p/a.md"

[[step]]
id = "plan-review"
kind = "ai"
prompt = "p/a.md"
on_fail = { back_to = "plan", max = 1 }

[[step]]
id = "ok"
kind = "gate"
title = "核准計畫"
"#;

/// 收尾頭兩次各停在哪個小步驟之後（學被砍）。
const CLEANUP_CRASHES: [&str; 2] = ["cleanup:ai", "cleanup:control"];

/// （格子名, 第幾次進格）→ 那一次的劇本（`fake:` 開頭的幾行）。
type Scripts = Rc<RefCell<BTreeMap<(String, u32), String>>>;

/// 起工人前把派工單的題目換成這一格這一次的劇本，其餘交給真的 systemd。程式格子的派工單不動。
#[derive(Clone)]
struct Scripted {
    inner: Systemd,
    scripts: Scripts,
    /// 每次起的 AI 格子：（格子名, 第幾次進格, 派工單）。
    orders: Rc<RefCell<Vec<(String, u32, Order)>>>,
    /// 這幾格第一次起時不真的起工人（學它還沒動手就死掉），巡查會重派。
    dead_once: Rc<RefCell<Vec<(String, u32)>>>,
    /// 收尾已經學被砍過幾次。
    cleanup_crashed: Rc<RefCell<usize>>,
}

impl Services for Scripted {
    fn start(&self, unit: &str, cmd: &WorkerCommand) -> Result<Started, ServiceError> {
        let dir = PathBuf::from(cmd.argv.last().unwrap());
        if let Ok(Some(mut order)) = read_order(&dir) {
            let key = (order.step_name.clone(), order.entry);
            let script = self.scripts.borrow().get(&key).cloned();
            let script = script.unwrap_or_else(|| panic!("劇本沒寫 {key:?}"));
            order.prompt = format!("{}\n{script}\n", order.prompt);
            write_order(&dir, &order).unwrap();
            self.orders.borrow_mut().push((key.0.clone(), key.1, order));
            let mut dead = self.dead_once.borrow_mut();
            if let Some(i) = dead.iter().position(|k| *k == key) {
                dead.remove(i);
                return Ok(Started::Started);
            }
        }
        // 收尾：頭兩次在這裡跑到 `CLEANUP_CRASHES` 那一步就停，不真的起（巡查問系統時它不在、也沒有結果，算被砍掉重派）。
        if let Ok(Some(order)) = program_message::read_order(&dir)
            && order.action == "cleanup"
        {
            let n = *self.cleanup_crashed.borrow();
            if let Some(stop) = CLEANUP_CRASHES.get(n) {
                let ran = cleanup::run(&order, &mut |m| {
                    if m == *stop {
                        Err(format!("學被砍在 {m}"))
                    } else {
                        Ok(())
                    }
                });
                assert!(ran.is_err(), "收尾該停在 {stop}：{ran:?}");
                *self.cleanup_crashed.borrow_mut() += 1;
                return Ok(Started::Started);
            }
        }
        self.inner.start(unit, cmd)
    }
    fn stop(&self, unit: &str) -> Result<(), ServiceError> {
        self.inner.stop(unit)
    }
    fn kill(&self, unit: &str) -> Result<(), ServiceError> {
        self.inner.kill(unit)
    }
    fn alive(&self, prefix: &str) -> Result<Vec<String>, ServiceError> {
        self.inner.alive(prefix)
    }
    fn procs(
        &self,
        prefix: &str,
    ) -> Result<BTreeMap<String, foreman::store::ProcId>, ServiceError> {
        self.inner.procs(prefix)
    }
}

struct Rig {
    site: Site,
    db: PathBuf,
    runs: PathBuf,
    names: Names,
    sys: Scripted,
    h: Handle,
    engine: Engine<Handle, Watcher<Scripted>, AppendLog>,
    _writer: Writer,
}

impl Rig {
    fn new(name: &str) -> Rig {
        let site = site(name);
        let db = site.dir.join("db");
        let runs = foreman::cmd_run::runs_dir(&db);
        std::fs::create_dir_all(&runs).unwrap();
        std::fs::create_dir_all(site.dir.join("tables")).unwrap();
        let names = Names::new(&runs).unwrap();
        println!("{name}：這支測試的工人名字開頭 {}", names.all_prefix());
        let exe = env!("CARGO_BIN_EXE_foreman");
        // 放 AI 那份的上層跟場地算的同一個（`<資料檔名>-work`），兩份資料夾都在場地裡。
        let mut config = Config::new(
            runs.clone(),
            site.places.work.clone(),
            vec![exe.into(), "worker".into()],
            vec![exe.to_string(), "fake-ai".to_string()],
        );
        config.beat_every = Duration::from_millis(200);
        let writer = Writer::open(&db, cmd_job::clock()).unwrap();
        let h = writer.handle();
        h.set_project(site.project(), By::Program).unwrap();
        store_common::mark_checked(&db, "demo");
        let sys = Scripted {
            inner: Systemd::default(),
            scripts: Rc::default(),
            orders: Rc::default(),
            dead_once: Rc::default(),
            cleanup_crashed: Rc::default(),
        };
        let watcher =
            Watcher::new(h.clone(), Reader::open(&db).unwrap(), sys.clone(), config).unwrap();
        let engine = Engine::new(
            h.clone(),
            Reader::open(&db).unwrap(),
            watcher,
            AppendLog::new(site.dir.join("outside.log")),
            site.dir.join("tables"),
        );
        Rig {
            site,
            db,
            runs,
            names,
            sys,
            h,
            engine,
            _writer: writer,
        }
    }

    fn script(&self, step: &str, entry: u32, lines: &[&str]) {
        self.sys
            .scripts
            .borrow_mut()
            .insert((step.to_string(), entry), lines.join("\n"));
    }

    fn open(&self) -> JobId {
        self.open_table(TABLE)
    }

    fn open_table(&self, table: &str) -> JobId {
        let read = |path: &str| match path {
            "p/a.md" => Ok("照下面做。\n".to_string()),
            _ => Err(FileError::Missing),
        };
        let new = NewJob {
            stream: None,
            project: "demo".to_string(),
            title: "示範工作".to_string(),
            snapshot: freeze(table, &read).unwrap().0,
            given: BTreeMap::new(),
            after: Vec::new(),
            not_before: None,
            moved_from: None,
            by: By::Program,
            opening: Opening::StartNow,
            brief: Default::default(),
        };
        self.h.open_job(new).unwrap()
    }

    fn status(&self, job: JobId) -> Status {
        match Reader::open(&self.db).unwrap().job(job).unwrap() {
            Some(Read::Ok(r)) => r.row.job.status,
            other => panic!("工作 {job} 讀不出來：{other:?}"),
        }
    }

    /// 一輪一輪巡到停下等你或做完。
    fn until_it_stops(&mut self, job: JobId) -> Status {
        let began = Instant::now();
        loop {
            let s = self.status(job);
            if !matches!(s, Status::Running { .. }) {
                return s;
            }
            assert!(
                began.elapsed() < Duration::from_secs(90),
                "90 秒還沒停：{s:?}\n巡查最近的錯：{:?}",
                self.engine.hand().last().errors
            );
            let report = self.engine.tick(cmd_job::now()).unwrap();
            assert!(report.errors.is_empty(), "{:?}", report.errors);
            std::thread::sleep(Duration::from_millis(100));
        }
    }

    fn approve(&self, job: JobId) {
        self.answer(job, |run| Event::Approve { run });
    }

    fn answer(&self, job: JobId, event: impl Fn(u64) -> Event) {
        let Status::WaitingYou { run, .. } = self.status(job) else {
            panic!("沒在等你：{:?}", self.status(job));
        };
        let seen = match Reader::open(&self.db).unwrap().job(job).unwrap() {
            Some(Read::Ok(r)) => r.row.version,
            other => panic!("{other:?}"),
        };
        send(&self.h, job, event(run), Actor::Cli { seen }).unwrap();
    }

    /// 每次起 AI 格子的（格子名, 第幾次進格），照順序。
    fn asked(&self) -> Vec<(String, u32)> {
        (self.sys.orders.borrow().iter())
            .map(|(s, e, _)| (s.clone(), *e))
            .collect()
    }
}

impl Drop for Rig {
    fn drop(&mut self) {
        if let Ok(units) = self.sys.inner.alive(&self.names.all_prefix()) {
            for unit in units {
                let _ = self.sys.inner.kill(&unit);
            }
        }
    }
}

/// 資料夾底下的名字；不在是空的。
fn names_in(dir: &Path) -> Vec<String> {
    std::fs::read_dir(dir)
        .map(|d| {
            d.map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
                .collect()
        })
        .unwrap_or_default()
}

/// AI 交的改檔清單（`fake: files`）。
fn files(list: &[(&str, &str)]) -> String {
    let rows: Vec<String> = list
        .iter()
        .map(|(p, c)| format!(r#"{{"path":"{p}","change":"{c}"}}"#))
        .collect();
    format!(
        r#"fake: files {{"did":"照題目做了","files":[{}]}}"#,
        rows.join(",")
    )
}

/// 在 AI 那份看某個檔在不在，結果記到測試看得到的地方（AI 那份之外的絕對路徑）。
fn note_if(file: &str, record: &Path) -> String {
    format!(
        "fake: sh if [ -e {file} ]; then echo 有; else echo 沒有; fi >> {}",
        record.display()
    )
}

#[test]
fn the_whole_small_table_keeps_only_the_implementation() {
    let mut rig = Rig::new("flow");
    let user_before = fingerprint(&rig.site.user);
    let seen = rig.site.dir.join("seen.txt");
    // 這次的改動：審查、交接把工人放的檔抄一份出來；實作記它在不在。
    let looks = rig.site.dir.join("looks");
    std::fs::create_dir_all(&looks).unwrap();
    let copy_changes = |name: &str| {
        format!(
            "fake: sh cp foreman-from-user/changes.txt {}",
            looks.join(name).display()
        )
    };
    let changes_seen = looks.join("seen.txt");
    // 計畫：讀得到程式碼，留一份草稿。
    rig.script(
        "plan",
        1,
        &[
            &note_if("src/lib.rs", &seen),
            "fake: sh echo 草稿 > draft.md",
            &files(&[("draft.md", "added")]),
        ],
    );
    // 實作第 1 次：改到一半說不過（on_fail 退回自己，第 2 次進格）。計畫的草稿要已經不在。
    rig.script(
        "implement",
        1,
        &[
            &note_if("draft.md", &seen),
            "fake: sh echo 第一段 > code.txt",
            "fake: result failed 測試沒過",
        ],
    );
    // 實作第 2 次：前面改的還在，接著寫完；另外改一個原本就有的檔。
    rig.script(
        "implement",
        2,
        &[
            &note_if("code.txt", &seen),
            "fake: sh echo 第二段 >> code.txt",
            "fake: sh echo '// 改過' >> src/lib.rs",
            &files(&[("code.txt", "modified"), ("src/lib.rs", "modified")]),
        ],
    );
    // 審查第 1 次：留一個筆記檔、退回實作。
    rig.script(
        "review",
        1,
        &[
            &copy_changes("review-1.txt"),
            "fake: sh echo 筆記 > review-note.md",
            &files(&[("review-note.md", "added")]),
            "fake: result failed 要改一處",
        ],
    );
    // 實作第 3 次：審查的筆記要已經被還原掉，取回過的還在。
    rig.script(
        "implement",
        3,
        &[
            &note_if("review-note.md", &seen),
            &note_if("code.txt", &seen),
            &note_if("foreman-from-user/changes.txt", &changes_seen),
            "fake: sh echo 第三段 >> code.txt",
            &files(&[("code.txt", "modified")]),
        ],
    );
    rig.script(
        "review",
        2,
        &[
            &copy_changes("review-2.txt"),
            "fake: sh echo 筆記二 > review-note.md",
            &files(&[("review-note.md", "added")]),
        ],
    );
    // 交接：審查的筆記被還原掉；自己多留一個檔，收尾照樣走完。
    rig.script(
        "handoff",
        1,
        &[
            &note_if("review-note.md", &seen),
            &copy_changes("handoff-1.txt"),
            "fake: sh echo 交接 > handoff-extra.md",
            &files(&[("handoff-extra.md", "added")]),
        ],
    );
    let job = rig.open();
    let stopped = rig.until_it_stops(job);
    assert!(
        matches!(stopped, Status::WaitingYou { why: Why::Gate, .. }),
        "該停在核准合併：{stopped:?}"
    );
    // 工作分支（收尾後控制程式那份就不在了，先看）：只有實作的改動，兩次取回兩顆提交。
    let branch = rig.site.branch_files(job);
    assert_eq!(branch["code.txt"].1, "第一段\n第二段\n第三段\n");
    for left in ["draft.md", "review-note.md", "handoff-extra.md"] {
        assert!(!branch.contains_key(left), "{left} 不該進工作分支");
    }
    assert_eq!(rig.site.commits(job), 2);
    assert!(
        !branch.keys().any(|k| k.starts_with("foreman-from-user")),
        "foreman-from-user/ 不該進工作分支：{:?}",
        branch.keys()
    );
    // 推上去了，收尾才刪得掉（推分支那一步還沒有程式，這裡手推）。
    rig.site.push(job);
    let runs_before = names_in(&rig.runs);
    rig.approve(job);
    assert_eq!(rig.until_it_stops(job), Status::Done);
    assert_eq!(*rig.sys.cleanup_crashed.borrow(), 2, "收尾兩次學被砍");
    let prefix = format!("j{job}");
    for dir in [&rig.site.places.work, &rig.site.places.repos] {
        let left: Vec<String> = (names_in(dir).into_iter())
            .filter(|n| n.starts_with(&prefix))
            .collect();
        assert!(left.is_empty(), "{} 還留著：{left:?}", dir.display());
    }
    let moved: Vec<String> = (names_in(&rig.runs).into_iter())
        .filter(|n| n.contains(".old-") && !runs_before.contains(n))
        .collect();
    assert!(
        moved.is_empty(),
        "收尾重派時把這件工作的東西當舊的搬開：{moved:?}"
    );

    let to = |s: &str, e: u32| (s.to_string(), e);
    assert_eq!(
        rig.asked(),
        [
            to("plan", 1),
            to("implement", 1),
            to("implement", 2),
            to("review", 1),
            to("implement", 3),
            to("review", 2),
            to("handoff", 1),
        ]
    );
    // 看到的依序是：計畫讀到程式碼、實作 1 沒看到草稿、實作 2 看到第一段、實作 3 沒看到筆記但看到程式、交接沒看到筆記。
    let seen_text = std::fs::read_to_string(&seen).unwrap();
    assert_eq!(
        seen_text.lines().collect::<Vec<_>>(),
        ["有", "沒有", "有", "沒有", "有", "沒有"],
        "AI 每次看到的"
    );
    // 這次的改動：審查第 1 次看得到實作新加的 code.txt（不在開工那一顆的 git 裡）與改過的 src/lib.rs；
    // 審查第 2 次、交接看到的多了第三段；實作第 3 次開始時檔已經被刪掉。
    let looked = |name: &str| std::fs::read_to_string(looks.join(name)).unwrap();
    for name in ["review-1.txt", "review-2.txt", "handoff-1.txt"] {
        let text = looked(name);
        assert!(
            text.starts_with("從跟主分支（main）分岔的那一顆 "),
            "{name}：{text}"
        );
        for want in [" code.txt ", " src/lib.rs ", "+第二段", "+// 改過"] {
            assert!(text.contains(want), "{name} 少了「{want}」：\n{text}");
        }
        for not in ["review-note.md", "draft.md", "foreman-from-user"] {
            assert!(!text.contains(not), "{name} 混進 {not}：\n{text}");
        }
    }
    assert!(!looked("review-1.txt").contains("+第三段"));
    assert!(looked("review-2.txt").contains("+第三段"));
    assert_eq!(
        looked("review-2.txt"),
        looked("handoff-1.txt"),
        "交接跟最後一次審查看到同一份"
    );
    assert_eq!(
        std::fs::read_to_string(&changes_seen).unwrap(),
        "沒有\n",
        "實作第 3 次開始時改動檔該被刪掉"
    );
    // 派工單：審查、交接帶「這次的改動」（沒開 PR 那行不寫）；計畫、實作不帶。
    let carried: Vec<(String, u32, bool)> = (rig.sys.orders.borrow().iter())
        .map(|(s, e, o)| {
            let c = o.brief.as_ref().and_then(|b| b.changes.as_ref());
            assert!(
                c.is_none_or(|c| c.main == "main" && c.pr.is_none()),
                "{c:?}"
            );
            (s.clone(), *e, c.is_some())
        })
        .collect();
    let row = |s: &str, e: u32, b: bool| (s.to_string(), e, b);
    assert_eq!(
        carried,
        [
            row("plan", 1, false),
            row("implement", 1, false),
            row("implement", 2, false),
            row("review", 1, true),
            row("implement", 3, false),
            row("review", 2, true),
            row("handoff", 1, true),
        ]
    );
    assert_eq!(
        fingerprint(&rig.site.user),
        user_before,
        "使用者的 repo 被動到了"
    );
    // 用 git 取回時不複製檔（內容已經在控制程式那份的 git 裡）。
    let implement_runs: Vec<u64> = (rig.sys.orders.borrow().iter())
        .filter(|(s, _, _)| s == "implement")
        .map(|(_, _, o)| o.run)
        .collect();
    for run in implement_runs {
        assert!(!run_dir(&rig.runs, job, run).join("changes").exists());
    }
    // 計畫是第一個做事的 AI，沒有上一格：不還原。上一格標了改的檔要留（實作再進、審查）不還原；
    // 上一格是不留改動的、留改動的都取回過了（實作第 1、3 次、交接）才還原。
    let restore: Vec<(String, u32, bool)> = (rig.sys.orders.borrow().iter())
        .map(|(s, e, o)| (s.clone(), *e, o.restore))
        .collect();
    assert_eq!(
        restore,
        [
            ("plan".to_string(), 1, false),
            ("implement".to_string(), 1, true),
            ("implement".to_string(), 2, false),
            ("review".to_string(), 1, false),
            ("implement".to_string(), 3, true),
            ("review".to_string(), 2, false),
            ("handoff".to_string(), 1, true),
        ]
    );
}

#[test]
fn a_rebuilt_database_does_not_hand_old_code_or_talks_to_job_1() {
    let mut rig = Rig::new("rebuilt");
    // 重建資料檔前，工作 1 留下的：AI 那份（有一個舊檔）、歸屬記號（建立時間對不上）、控制程式那份、對話編號紀錄檔。
    let ai = rig.site.ai(1);
    std::fs::create_dir_all(&ai).unwrap();
    std::fs::write(ai.join("old.txt"), "舊工作的\n").unwrap();
    std::fs::write(
        rig.site.places.work.join("j1.owner"),
        r#"{"format":1,"created_at":1}"#,
    )
    .unwrap();
    let control = rig.site.control(1);
    std::fs::create_dir_all(control.join(".git")).unwrap();
    std::fs::write(control.join("old-control.txt"), "舊的\n").unwrap();
    std::fs::write(
        rig.runs.join("j1-talks.json"),
        r#"{"format":1,"talks":{"plan":"old-talk-id","plan-1":"old-talk-id"}}"#,
    )
    .unwrap();
    rig.script(
        "plan",
        1,
        &[
            "fake: sh test -e old.txt && echo 看到舊檔 > ../leak.txt",
            &files(&[]),
            "fake: result failed 停在這裡就好",
        ],
    );
    let job = rig.open();
    assert_eq!(job, 1);
    rig.until_it_stops(job);
    assert_eq!(rig.asked(), [("plan".to_string(), 1)]);
    let order = &rig.sys.orders.borrow()[0].2;
    let text = serde_json::to_string(order).unwrap();
    assert!(!text.contains("old-talk-id"), "新工作接到舊對話：{text}");
    assert!(
        !rig.site.places.work.join("leak.txt").exists(),
        "新工作看到舊工作的檔"
    );
    assert!(!rig.site.ai(1).join("old.txt").exists());
    assert!(
        rig.site.ai(1).join("src/lib.rs").exists(),
        "新工作要拿到使用者 repo 的程式碼"
    );
    assert!(!rig.site.control(1).join("old-control.txt").exists());
    // 舊的搬到旁邊，不刪。
    let moved: Vec<String> = std::fs::read_dir(&rig.site.places.repos)
        .unwrap()
        .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
        .filter(|n| n.starts_with("j1."))
        .collect();
    assert!(!moved.is_empty(), "舊的控制程式那份該搬到旁邊：{moved:?}");
}

/// AI 那份跟主分支差在哪（新加、改過、刪掉都算；被略過的不算），結果接在 `record` 後面：一行格子名，後面每個檔一行。
fn note_changes(step: &str, record: &Path) -> String {
    format!(
        "fake: sh (echo {step}; git status --porcelain -uall) >> {}",
        record.display()
    )
}

/// 開分支之前，換到別格就還原成主分支的樣子：審計畫、寫計畫看不到畫圖那格改的檔，畫圖交的圖還在；
/// 同一格再進來（圖被退回重畫）留著上一版。寫計畫的工人還沒動手就死掉，重派那次照樣還原；
/// 畫圖那格留下唯讀的資料夾也清得掉。
#[test]
fn before_the_branch_each_new_step_starts_from_main() {
    let mut rig = Rig::new("before-branch");
    let seen = rig.site.dir.join("seen.txt");
    rig.script(
        "draw",
        1,
        &[
            &note_changes("draw-1", &seen),
            "fake: sh echo '// 半成品' >> src/lib.rs",
            "fake: sh echo 新頁 > page.html; mkdir -p foreman-to-user target; touch foreman-to-user/a.png target/built",
            &files(&[("src/lib.rs", "modified"), ("page.html", "added")]),
        ],
    );
    rig.script(
        "draw",
        2,
        &[
            &note_changes("draw-2", &seen),
            "fake: sh rm README.md; mkdir locked; touch locked/a; chmod 555 locked",
            &files(&[("README.md", "deleted"), ("locked/a", "added")]),
        ],
    );
    rig.script(
        "plan",
        1,
        &[
            &note_changes("plan-1", &seen),
            &note_if("foreman-to-user/a.png", &seen),
            &note_if("target/built", &seen),
            "fake: sh echo 草稿 > draft.md",
            &files(&[("draft.md", "added")]),
        ],
    );
    rig.script(
        "plan-review",
        1,
        &[
            &note_changes("plan-review-1", &seen),
            "fake: sh echo 筆記 > note.md",
            &files(&[("note.md", "added")]),
            "fake: result failed 要改一處",
        ],
    );
    rig.script("plan", 2, &[&note_changes("plan-2", &seen), &files(&[])]);
    rig.script(
        "plan-review",
        2,
        &[&note_changes("plan-review-2", &seen), &files(&[])],
    );
    rig.sys.dead_once.borrow_mut().push(("plan".to_string(), 1));
    let job = rig.open_table(BEFORE_BRANCH);
    rig.until_it_stops(job);
    rig.answer(job, |run| Event::Reject {
        run,
        note: "再大一點".to_string(),
    });
    rig.until_it_stops(job);
    rig.approve(job);
    rig.until_it_stops(job);
    assert_eq!(
        std::fs::read_to_string(&seen).unwrap(),
        "draw-1\ndraw-2\n M src/lib.rs\n?? page.html\nplan-1\n有\n有\nplan-review-1\nplan-2\nplan-review-2\n"
    );
    assert_eq!(
        rig.asked()
            .iter()
            .filter(|a| **a == ("plan".to_string(), 1))
            .count(),
        2,
        "寫計畫第一次沒起來，要重派過一次"
    );
}

/// 專案的 `.gitignore` 寫「只收 .md」時會蓋過 `info/exclude`：控制程式放的教訓檔、AI 放給你看的檔照樣不收進提交，
/// 子資料夾裡同名的是專案自己的、照收；AI 開始前的還原也不刪教訓檔，其他多出來的照清。
#[test]
fn lessons_never_leave_with_the_changes() {
    let s = site("lessons-stay");
    s.opened(1);
    let (control, ai) = (s.control(1), s.ai(1));
    std::fs::write(ai.join(".gitignore"), "*\n!*/\n!*.md\n!.gitignore\n").unwrap();
    for file in [
        "foreman-from-user/lessons.md",
        "foreman-to-user/report.md",
        "docs/foreman-from-user/own.md",
        "new.md",
    ] {
        let at = ai.join(file);
        std::fs::create_dir_all(at.parent().unwrap()).unwrap();
        std::fs::write(at, "字\n").unwrap();
    }
    let read = |name: &str| {
        foreman::workspace::read_ref(&control, name)
            .unwrap()
            .unwrap()
    };
    // 裡面有管道也不算「帶不走的檔」，不會讓收回改動停下。
    let pipe = ai.join("foreman-to-user/pipe.md");
    let made = std::process::Command::new("mkfifo").arg(&pipe).status();
    assert!(made.unwrap().success());
    let before = read(foreman::workspace::REF_AI_TREE);
    workspace_common::assert_passed(s.act(1, 3, "collect-changes"));
    let files: Vec<String> = s.branch_files(1).into_keys().collect();
    let has = |f: &str| files.iter().any(|x| x == f);
    assert!(
        has("new.md") && has("docs/foreman-from-user/own.md"),
        "{files:?}"
    );
    assert!(
        !files.iter().any(|f| f.starts_with("foreman-")),
        "收走了交接的檔：{files:?}"
    );

    std::fs::write(ai.join("extra.md"), "多的\n").unwrap();
    foreman::workspace::put_back(&control, &ai, &read(foreman::workspace::REF_AI_TREE)).unwrap();
    assert!(!ai.join("extra.md").exists(), "多出來的沒清");
    assert!(
        ai.join("foreman-from-user/lessons.md").exists(),
        "還原把教訓檔刪了"
    );
    assert!(ai.join("foreman-to-user/report.md").exists());
    assert_ne!(
        before,
        read(foreman::workspace::REF_AI_TREE),
        "真的有收到東西"
    );
}

/// 還原 AI 那份時它是捷徑：回錯、什麼都不動。照樣還原的話，捷徑指去的資料夾會被清掉多的檔、寫進 repo 的檔。
/// 存內容（取回、放棄收尾）走同一道。拿掉 `snapshot` 開頭那行會紅。
#[test]
fn a_link_is_never_put_back_or_saved_through() {
    let s = site("link-put-back");
    s.opened(1);
    let (control, ai) = (s.control(1), s.ai(1));
    let away = s.dir.join("away");
    std::fs::create_dir_all(&away).unwrap();
    std::fs::write(away.join("mine.txt"), "我的\n").unwrap();
    std::fs::remove_dir_all(&ai).unwrap();
    std::os::unix::fs::symlink(&away, &ai).unwrap();
    let before = workspace_common::fingerprint(&away);
    let base = foreman::workspace::read_ref(&control, foreman::workspace::REF_BASE)
        .unwrap()
        .unwrap();
    let why = foreman::workspace::put_back(&control, &ai, &base).unwrap_err();
    assert!(why.contains(&format!("指到 {}", away.display())), "{why}");
    let why = foreman::workspace::snapshot(&control, &ai, &base).unwrap_err();
    assert!(why.contains("把這個捷徑刪掉"), "{why}");
    assert_eq!(workspace_common::fingerprint(&away), before);
}

/// 審過停在核准合併 → 拿到編輯器改（多一個檔、一個帶不走的管道）→ 交還 → 從取回那格接，取回不過退回實作：
/// 實作第 2 次看得到編輯器改的檔（交還後還沒取回過，不還原）；拿掉管道再交，改的檔進工作分支。
#[test]
fn handed_back_changes_survive_a_failed_collect() {
    let mut rig = Rig::new("hand-back-collect");
    let seen = rig.site.dir.join("seen.txt");
    rig.script(
        "implement",
        1,
        &[
            "fake: sh echo 第一段 > code.txt",
            &files(&[("code.txt", "added")]),
        ],
    );
    rig.script("review", 1, &[&files(&[])]);
    rig.script(
        "implement",
        2,
        &[
            &note_if("edited.txt", &seen),
            &note_if("code.txt", &seen),
            "fake: sh rm pipe; echo 第二段 >> code.txt",
            &files(&[("code.txt", "modified")]),
        ],
    );
    rig.script("review", 2, &[&files(&[])]);
    rig.script("plan", 1, &[&files(&[])]);
    let job = rig.open();
    let stopped = rig.until_it_stops(job);
    assert!(
        matches!(stopped, Status::WaitingYou { why: Why::Gate, .. }),
        "該停在核准合併：{stopped:?}"
    );
    let talk = "editor-1".to_string();
    let take = LoanWrite::Take {
        job,
        talk: talk.clone(),
        switch: false,
    };
    assert!(matches!(rig.h.loan(take).unwrap(), LoanDone::Done { .. }));
    let ai = rig.site.ai(job);
    std::fs::write(ai.join("edited.txt"), "編輯器改的\n").unwrap();
    let made = std::process::Command::new("mkfifo")
        .arg(ai.join("pipe"))
        .status();
    assert!(made.unwrap().success());
    let back = LoanWrite::HandBack {
        job,
        talk,
        note: "多一個檔".to_string(),
    };
    assert!(matches!(rig.h.loan(back).unwrap(), LoanDone::Done { .. }));
    let stopped = rig.until_it_stops(job);
    assert!(
        matches!(stopped, Status::WaitingYou { why: Why::Gate, .. }),
        "取回不過、重做後該再停在核准合併：{stopped:?}"
    );
    let to = |s: &str, e: u32| (s.to_string(), e);
    assert_eq!(
        rig.asked(),
        [
            to("plan", 1),
            to("implement", 1),
            to("review", 1),
            to("implement", 2),
            to("review", 2),
        ]
    );
    assert_eq!(
        std::fs::read_to_string(&seen).unwrap(),
        "有\n有\n",
        "實作第 2 次該看得到編輯器改的檔與原本的程式"
    );
    let implement_2 = (rig.sys.orders.borrow().iter())
        .find(|(s, e, _)| s == "implement" && *e == 2)
        .map(|(_, _, o)| o.restore);
    assert_eq!(implement_2, Some(false), "交還後還沒取回過，不該還原");
    let branch = rig.site.branch_files(job);
    assert_eq!(branch["edited.txt"].1, "編輯器改的\n");
    assert_eq!(branch["code.txt"].1, "第一段\n第二段\n");
    assert!(!branch.contains_key("pipe"));
}

/// 審查留了筆記、說不過退回實作；實作的工人還沒起（學它還沒動手）就被暫停，再移回本週按開始：
/// 重新派的那次照樣還原，看不到審查的筆記。那次沒動手的實作不算「上一個做事的 AI」。
#[test]
fn a_paused_queued_implement_still_drops_review_files() {
    let mut rig = Rig::new("paused-queued");
    let seen = rig.site.dir.join("seen.txt");
    rig.script("plan", 1, &[&files(&[])]);
    rig.script(
        "implement",
        1,
        &[
            "fake: sh echo 第一段 > code.txt",
            &files(&[("code.txt", "added")]),
        ],
    );
    rig.script(
        "review",
        1,
        &[
            "fake: sh echo 筆記 > note.md",
            &files(&[("note.md", "added")]),
            "fake: result failed 要改一處",
        ],
    );
    let again = [
        note_if("note.md", &seen),
        note_if("code.txt", &seen),
        "fake: sh echo 第二段 >> code.txt".to_string(),
        files(&[("code.txt", "modified")]),
    ];
    let again: Vec<&str> = again.iter().map(String::as_str).collect();
    rig.script("implement", 2, &again);
    rig.script("review", 2, &[&files(&[])]);
    rig.sys
        .dead_once
        .borrow_mut()
        .push(("implement".to_string(), 2));
    let job = rig.open();
    // 一輪一輪巡到實作第 2 次派出去（工人沒真的起），下一輪之前暫停。
    let began = Instant::now();
    while !rig.asked().contains(&("implement".to_string(), 2)) {
        assert!(
            // 秒數只防卡死：在等巡查派出實作第 2 次，平常幾秒內就派到。
            began.elapsed() < Duration::from_secs(90),
            "90 秒還沒派到實作第 2 次：{:?}",
            rig.status(job)
        );
        let report = rig.engine.tick(cmd_job::now()).unwrap();
        assert!(report.errors.is_empty(), "{:?}", report.errors);
        std::thread::sleep(Duration::from_millis(100));
    }
    move_to(&rig.h, job, Move::To(Shelf::Paused), Actor::Program).unwrap();
    move_to(&rig.h, job, Move::To(Shelf::ThisWeek), Actor::Program).unwrap();
    move_to(&rig.h, job, Move::Start, Actor::Program).unwrap();
    let stopped = rig.until_it_stops(job);
    assert!(
        matches!(stopped, Status::WaitingYou { why: Why::Gate, .. }),
        "該停在核准合併：{stopped:?}"
    );
    let implements: Vec<(u32, bool)> = (rig.sys.orders.borrow().iter())
        .filter(|(s, _, _)| s == "implement")
        .map(|(_, e, o)| (*e, o.restore))
        .collect();
    assert_eq!(implements.len(), 3, "{implements:?}");
    assert!(
        implements[1].1 && implements[2].1,
        "審查之後的實作都該還原：{implements:?}"
    );
    assert_eq!(
        std::fs::read_to_string(&seen).unwrap(),
        "沒有\n有\n",
        "重新派的實作看得到程式、看不到審查的筆記"
    );
    let branch = rig.site.branch_files(job);
    assert_eq!(branch["code.txt"].1, "第一段\n第二段\n");
    assert!(!branch.contains_key("note.md"));
}
