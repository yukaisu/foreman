//! 產出資料夾：AI 放進 `foreman-to-user/` 的檔與每一版示意圖，放進每件工作自己的產出資料夾，網頁拿得到；
//! 示意圖每畫一版存一版，之後的 AI 在自己那份的 `foreman-from-user/mockups/` 看得到最新一版；放不進去時那一格停下等你。
//! 看結果的格子（審程式）在 `foreman-from-user/outputs/` 拿得到前面幾格交給使用者看的檔、題目列出檔名；
//! `foreman-from-user` 被換成捷徑時不跟著寫到外面，產出資料夾不見了舊的副本被清掉、題目不提。
//!
//! 邊界：正式的巡查（`Engine` 裡的 `Watcher<Systemd>`）、真的使用者層 systemd、真的工人、真的背景程式、真的假 AI。
//! 每一格 AI 做什麼由測試決定（起工人前把劇本接在題目後面，同 tests/workspace_flow.rs）；AI 收到的題目由一支小 shell
//! 包在假 AI 外面記下來（`ai_argv`），看的是工人真的送出去的那一行。最後一段直接跑工人，看 `foreman-to-user/` 的規矩。
//! 要能用 `systemctl --user`：本機登入就有；GitHub 上由 CI 的「打開使用者層 systemd」那步打開。
//!
//! 「放檔後、記帳前被砍」用留下的殘局代替真的砍：先記好產出資料夾、在第 1 版的位置放一張不該在的圖，再照常走，
//! 看第 1 版只剩這次交的圖（`outputs::place_mockup` 不先清掉殘留的會紅）。
//!
//! 「改過的草稿不蓋掉」除了走整條流程那一支，其餘用小場地 `Desk`：直接叫 `outputs::place_files` 與 `outputs::edited`，
//! 產出資料夾、暫存處、檔案的大小與修改時間是真的（時間用 `File::set_modified` 設成假時鐘），資料檔記的那幾列由 `Desk`
//! 照 `Ledger::OutputFiles` 的規矩自己記。所以 `Desk` 保護不到：資料檔真的怎麼記（`writer.rs` 同名整列換掉的 `ON CONFLICT`）、
//! 讀回時帶的執行開始時間（`read.rs` 的 `LEFT JOIN runs`）、巡查放到一半失敗時先記已放好的再回錯（`watch.rs` 的 `try_place`），
//! 前兩樣只有整條流程那一支守，最後一樣沒有測試守（工人每格清空暫存處，整條流程做不出「第二份才失敗」）。
//!
//! 保護不到：真的 Claude Code 放不放檔（之後讓真的 AI 走一遍的那條看）；網頁畫面點不點得開（只驗網頁拿得到的資料）。
#![allow(clippy::unwrap_used, clippy::expect_used)]

mod store_common;
mod worker_common;
mod workspace_common;

use foreman::cmd_job;
use foreman::engine::Engine;
use foreman::engine::outside::AppendLog;
use foreman::store::read::Reader;
use foreman::store::said::Image;
use foreman::store::writer::{Handle, Writer};
use foreman::store::{Actor, By, JobId, Ledger, LedgerAct, NewJob, Opening, Read};
use foreman::web::data::{self, mockup_dir};
use foreman::worker::message::{
    Finish, Outcome, STEPS_FILE, read_finish, read_order, run_dir, write_order,
};
use foreman::worker::name::Names;
use foreman::worker::service::{ServiceError, Services, Started, Systemd, WorkerCommand};
use foreman::worker::watch::{Config, Watcher};
use foreman_core::decide::{Event, Status, Why};
use foreman_core::snapshot::freeze;
use foreman_core::table::FileError;
use std::cell::RefCell;
use std::collections::BTreeMap;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::time::{Duration, Instant};
use store_common::send;
use workspace_common::{Site, site, write_exec};

const TABLE: &str = r#"title = "畫圖表"
name = "outputs"
format = 4

[facts.changed_lines]
type = "int"
set_by = "collect"

[[step]]
id = "open-workspace"
kind = "program"
action = "open-workspace"

[[step]]
id = "draw"
kind = "ai"
prompt = "p/a.md"
gives = ["mockup"]

[[step]]
id = "look"
kind = "gate"
title = "核准示意圖"
reject_to = "draw"

[[step]]
id = "open-branch"
kind = "program"
action = "open-branch"

[[step]]
id = "write"
kind = "ai"
prompt = "p/a.md"
keeps_changes = true

[[step]]
id = "collect"
kind = "program"
action = "collect-changes"
sets = ["changed_lines"]
"#;

/// 同上，實作取回後多一格審程式（不留改動的 AI 格子，看結果用）。
const TABLE_REVIEW: &str = r#"title = "畫圖表"
name = "outputs"
format = 4

[facts.changed_lines]
type = "int"
set_by = "collect"

[[step]]
id = "open-workspace"
kind = "program"
action = "open-workspace"

[[step]]
id = "open-branch"
kind = "program"
action = "open-branch"

[[step]]
id = "write"
kind = "ai"
prompt = "p/a.md"
keeps_changes = true

[[step]]
id = "collect"
kind = "program"
action = "collect-changes"
sets = ["changed_lines"]

[[step]]
id = "review"
kind = "ai"
prompt = "p/a.md"
"#;

type Scripts = Rc<RefCell<BTreeMap<(String, u32), String>>>;

/// 起工人前把這一格這一次的劇本接在題目後面（同 tests/workspace_flow.rs）。
#[derive(Clone)]
struct Scripted {
    inner: Systemd,
    scripts: Scripts,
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

/// 假 AI 外面包一層：把工人送來的題目那一行記進 `<場地>/asked.txt`，其餘原樣交給假 AI。
fn ai_argv(site: &Site) -> Vec<String> {
    let wrapper = site.dir.join("ai.sh");
    write_exec(
        &wrapper,
        &format!(
            "#!/bin/sh\ntee -a '{}' | '{}' fake-ai \"$@\"\n",
            site.dir.join("asked.txt").display(),
            env!("CARGO_BIN_EXE_foreman")
        ),
    );
    vec!["/bin/sh".to_string(), wrapper.to_str().unwrap().to_string()]
}

impl Rig {
    /// 新場地，產出放在 `<場地>/out`。
    fn new(name: &str) -> Rig {
        let site = site(name);
        let out = site.dir.join("out");
        Rig::on(site, out)
    }

    /// 在既有的場地（資料檔照用）起一套巡查，產出放在 `outputs_root`。
    fn on(site: Site, outputs_root: PathBuf) -> Rig {
        let db = site.dir.join("db");
        let runs = foreman::cmd_run::runs_dir(&db);
        std::fs::create_dir_all(&runs).unwrap();
        std::fs::create_dir_all(site.dir.join("tables")).unwrap();
        let names = Names::new(&runs).unwrap();
        let exe = env!("CARGO_BIN_EXE_foreman");
        let mut config = Config::new(
            runs.clone(),
            site.places.work.clone(),
            vec![exe.into(), "worker".into()],
            ai_argv(&site),
        );
        config.beat_every = Duration::from_millis(200);
        config.outputs_root = Some(outputs_root);
        // 正式是 60 秒；這裡調成 1 秒，看「試一陣子還放不進去就停下」。
        config.outputs_give_up = Duration::from_secs(1);
        let writer = Writer::open(&db, cmd_job::clock()).unwrap();
        let h = writer.handle();
        h.set_project(site.project(), By::Program).unwrap();
        store_common::mark_checked(&db, "demo");
        let sys = Scripted {
            inner: Systemd::default(),
            scripts: Rc::default(),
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

    /// 收掉這套巡查（`Drop` 砍掉還活著的工人、關掉寫入的一支），留下場地給下一套用。
    fn close(self) -> Site {
        let site = Site {
            dir: self.site.dir.clone(),
            user: self.site.user.clone(),
            remote: self.site.remote.clone(),
            places: foreman::workspace::Places::beside_work(&self.site.places.work),
        };
        drop(self);
        site
    }

    fn script(&self, step: &str, entry: u32, lines: &[&str]) {
        // 第一行是記號，從記下的題目裡認得出是哪一格哪一次（`asked`）。
        let mut all = vec![format!("fake: sh : 劇本-{step}-{entry}")];
        all.extend(lines.iter().map(|l| (*l).to_string()));
        self.sys
            .scripts
            .borrow_mut()
            .insert((step.to_string(), entry), all.join("\n"));
    }

    fn open(&self, title: &str) -> JobId {
        self.open_with(title, TABLE)
    }

    fn open_with(&self, title: &str, table: &str) -> JobId {
        let read = |path: &str| match path {
            "p/a.md" => Ok("照下面做。\n".to_string()),
            _ => Err(FileError::Missing),
        };
        let new = NewJob {
            stream: None,
            project: "demo".to_string(),
            title: title.to_string(),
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

    fn reader(&self) -> Reader {
        Reader::open(&self.db).unwrap()
    }

    fn status(&self, job: JobId) -> Status {
        match self.reader().job(job).unwrap() {
            Some(Read::Ok(r)) => r.row.job.status,
            other => panic!("工作 {job} 讀不出來：{other:?}"),
        }
    }

    /// 一輪一輪巡到停下等你或做完；巡查記的錯照收，回停下的狀態與這段期間的錯。
    fn until_it_stops(&mut self, job: JobId) -> (Status, Vec<String>) {
        let began = Instant::now();
        let mut errors = Vec::new();
        loop {
            let s = self.status(job);
            if !matches!(s, Status::Running { .. }) {
                return (s, errors);
            }
            assert!(
                began.elapsed() < Duration::from_secs(90),
                "90 秒還沒停：{s:?}\n巡查的錯：{errors:?}"
            );
            let report = self.engine.tick(cmd_job::now()).unwrap();
            errors.extend(report.errors);
            std::thread::sleep(Duration::from_millis(100));
        }
    }

    /// 巡到停在關卡，途中巡查沒記任何錯。
    fn until_gate(&mut self, job: JobId) {
        let (s, errors) = self.until_it_stops(job);
        assert!(
            matches!(s, Status::WaitingYou { why: Why::Gate, .. }),
            "該停在關卡：{s:?}"
        );
        assert!(errors.is_empty(), "{errors:?}");
    }

    fn until_done(&mut self, job: JobId) {
        let (s, errors) = self.until_it_stops(job);
        assert_eq!(s, Status::Done);
        assert!(errors.is_empty(), "{errors:?}");
    }

    fn seen(&self, job: JobId) -> i64 {
        match self.reader().job(job).unwrap() {
            Some(Read::Ok(r)) => r.row.version,
            other => panic!("{other:?}"),
        }
    }

    fn approve(&self, job: JobId) {
        let Status::WaitingYou { run, .. } = self.status(job) else {
            panic!("沒在等你：{:?}", self.status(job));
        };
        let seen = self.seen(job);
        send(&self.h, job, Event::Approve { run }, Actor::Cli { seen }).unwrap();
    }

    fn reject(&self, job: JobId, note: &str) {
        let Status::WaitingYou { run, .. } = self.status(job) else {
            panic!("沒在等你：{:?}", self.status(job));
        };
        let seen = self.seen(job);
        let note = note.to_string();
        send(
            &self.h,
            job,
            Event::Reject { run, note },
            Actor::Cli { seen },
        )
        .unwrap();
    }

    /// 某一格某一次 AI 收到的題目（工人送出去的那一行）。
    fn asked(&self, step: &str, entry: u32) -> String {
        let all = std::fs::read_to_string(self.site.dir.join("asked.txt")).unwrap();
        let mark = format!("劇本-{step}-{entry}");
        all.lines()
            .find(|l| l.contains(&mark))
            .unwrap_or_else(|| panic!("{step} 第 {entry} 次沒問過 AI：{all}"))
            .to_string()
    }

    fn output_dir(&self, job: JobId) -> PathBuf {
        PathBuf::from(
            self.reader()
                .output_dir(job)
                .unwrap()
                .expect("沒記產出資料夾"),
        )
    }

    /// 資料檔裡這件工作每一版示意圖：（第幾版, 每張的檔名）。
    fn mockups(&self, job: JobId) -> Vec<(i64, Vec<String>)> {
        let conn = rusqlite::Connection::open(&self.db).unwrap();
        let mut stmt = conn
            .prepare("SELECT n, images FROM mockups WHERE job_id = ?1 ORDER BY n")
            .unwrap();
        stmt.query_map([job], |r| Ok((r.get::<_, i64>(0)?, r.get::<_, String>(1)?)))
            .unwrap()
            .map(|row| {
                let (n, images) = row.unwrap();
                let images: Vec<Image> = serde_json::from_str(&images).unwrap();
                (n, images.into_iter().map(|i| i.name).collect())
            })
            .collect()
    }

    /// 資料檔記的每一版，圖都在產出資料夾那一版的位置，而且那裡沒有別的。
    fn every_version_has_its_images(&self, job: JobId) {
        let out = self.output_dir(job);
        for (n, names) in self.mockups(job) {
            let dir = mockup_dir(out.to_str().unwrap(), n);
            assert_eq!(listing(&dir), names, "第 {n} 版的位置 {}", dir.display());
        }
    }

    /// 暫存處裡還有沒有這件工作的東西。
    fn staging_left(&self, root: &Path, job: JobId) -> Vec<String> {
        listing(&root.join(".foreman-staging"))
            .into_iter()
            .filter(|n| n.starts_with(&format!("j{job}-")))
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

/// 資料夾底下的名字，照字排；不在是空的。
fn listing(dir: &Path) -> Vec<String> {
    let mut v: Vec<String> = std::fs::read_dir(dir)
        .map(|d| {
            d.map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
                .collect()
        })
        .unwrap_or_default();
    v.sort();
    v
}

/// 一張只有檔頭的 PNG（工人只看檔頭的長寬），放在場地裡、AI 那份之外，劇本用 `cp` 拿進去。
fn png(site: &Site, name: &str, w: u32, h: u32) -> PathBuf {
    let mut bytes = b"\x89PNG\r\n\x1a\n\x00\x00\x00\x0dIHDR".to_vec();
    bytes.extend(w.to_be_bytes());
    bytes.extend(h.to_be_bytes());
    let path = site.dir.join("pngs").join(name);
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(&path, bytes).unwrap();
    path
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

/// 畫一張示意圖：從場地拿圖、交出去、列進改檔清單。
fn draw(png: &Path, name: &str) -> Vec<String> {
    vec![
        format!("fake: sh cp '{}' {name}", png.display()),
        format!(r#"fake: form {{"mockups":["{name}"]}}"#),
        files(&[(name, "added")]),
    ]
}

/// 在 AI 那份列出 `foreman-from-user/mockups/` 有哪些檔，記到場地裡的 `record`（沒有就記「沒有」）。
fn note_from_user(record: &Path) -> String {
    format!(
        "fake: sh ls foreman-from-user/mockups > '{0}' 2>/dev/null || echo 沒有 > '{0}'",
        record.display()
    )
}

fn strs(v: &[String]) -> Vec<&str> {
    v.iter().map(String::as_str).collect()
}

fn reason_of(s: &Status) -> &str {
    match s {
        Status::WaitingYou {
            why: Why::Broken { reason, .. } | Why::Failed { reason },
            ..
        } => reason,
        other => panic!("該停下等你、有原因：{other:?}"),
    }
}

#[test]
fn outputs_and_two_drawings_land_where_the_web_reads_them_and_the_next_ai_sees_the_latest() {
    let mut rig = Rig::new("outputs-flow");
    let (a, b) = (
        png(&rig.site, "a.png", 1280, 800),
        png(&rig.site, "b.png", 390, 844),
    );
    let seen_draw = rig.site.dir.join("seen-draw2.txt");
    let seen_write = rig.site.dir.join("seen-write.txt");
    // 第 1 版：一張圖、兩個給你看的檔。
    let mut first = draw(&a, "a.png");
    first.insert(0, "fake: sh mkdir -p foreman-to-user".to_string());
    first.insert(
        1,
        "fake: sh echo 報告一 > foreman-to-user/report.md".to_string(),
    );
    first.insert(
        2,
        "fake: sh echo 表 > foreman-to-user/table.csv".to_string(),
    );
    rig.script("draw", 1, &strs(&first));
    // 退回重畫的第 2 版：看得到上一版、同名的報告用新的。
    let mut second = vec![
        note_from_user(&seen_draw),
        "fake: sh mkdir -p foreman-to-user".to_string(),
        "fake: sh echo 報告二 > foreman-to-user/report.md".to_string(),
    ];
    second.extend(draw(&b, "b.png"));
    rig.script("draw", 2, &strs(&second));
    // 開分支換新 AI 那份之後的實作：看得到核准的那一版，只改程式。
    rig.script(
        "write",
        1,
        &[
            &note_from_user(&seen_write),
            "fake: sh echo 程式 > code.txt",
            &files(&[("code.txt", "added")]),
        ],
    );
    let job = rig.open("匯出 待辦/清單");
    rig.until_gate(job);

    let out = rig.output_dir(job);
    assert_eq!(
        out,
        rig.site.dir.join("out/工作1-匯出待辦清單"),
        "還沒編到號用內部數字加字；短名只留文字數字"
    );
    assert_eq!(listing(&out), ["mockups", "report.md", "table.csv"]);
    assert_eq!(rig.mockups(job), [(1, vec!["a.png".to_string()])]);
    rig.every_version_has_its_images(job);
    assert!(
        rig.staging_left(&rig.site.dir.join("out"), job).is_empty(),
        "暫存處要清掉"
    );
    // 網頁拿得到。
    let reader = rig.reader();
    let (path, _) = data::output(&reader, job, "report.md").unwrap();
    assert_eq!(std::fs::read_to_string(path).unwrap(), "報告一\n");
    let image = data::mockup_image(&reader, job, 1, "a.png").unwrap();
    assert_eq!(std::fs::read(image).unwrap(), std::fs::read(&a).unwrap());

    rig.reject(job, "字太小");
    rig.until_gate(job);
    assert_eq!(
        rig.mockups(job),
        [
            (1, vec!["a.png".to_string()]),
            (2, vec!["b.png".to_string()])
        ]
    );
    rig.every_version_has_its_images(job);
    assert_eq!(
        std::fs::read_to_string(out.join("report.md")).unwrap(),
        "報告二\n"
    );
    assert_eq!(
        listing(&out),
        ["mockups", "report.md", "table.csv"],
        "上一格的表照留"
    );
    let redraw = rig.asked("draw", 2);
    assert!(
        redraw.contains("上一版（第 1 版）在 foreman-from-user/mockups/，被退回了，照退回的意見改"),
        "{redraw}"
    );
    assert!(!redraw.contains("畫面照它做"), "{redraw}");
    assert_eq!(std::fs::read_to_string(&seen_draw).unwrap(), "a.png\n");
    assert!(
        rig.asked("draw", 1).contains("foreman-to-user/（只放檔"),
        "題目講給你看的檔放哪"
    );
    assert!(
        !rig.asked("draw", 1).contains("foreman-from-user"),
        "還沒有示意圖不提"
    );

    rig.approve(job);
    rig.until_done(job);
    let write = rig.asked("write", 1);
    assert!(
        write.contains("示意圖最新一版（第 2 版）在 foreman-from-user/mockups/，畫面照它做"),
        "{write}"
    );
    assert_eq!(std::fs::read_to_string(&seen_write).unwrap(), "b.png\n");
    // 兩個資料夾都不進工作分支。
    let branch = rig.site.branch_files(job);
    assert!(branch.contains_key("code.txt"));
    let leaked: Vec<&String> = (branch.keys())
        .filter(|p| p.starts_with("foreman-"))
        .collect();
    assert!(leaked.is_empty(), "進了工作分支：{leaked:?}");
    assert!(
        rig.site
            .ai(job)
            .join("foreman-from-user/mockups/b.png")
            .exists()
    );
}

/// 小修的樣子：示意圖 → 實作 → 收回 → 拍改完的畫面 → 審程式 → 你看，退回重畫。
const TABLE_SHOTS: &str = r#"title = "畫圖表"
name = "outputs"
format = 9

[facts.ui_changed]
type = "bool"
set_by = "collect"

[[step]]
id = "open-workspace"
kind = "program"
action = "open-workspace"

[[step]]
id = "draw"
kind = "ai"
prompt = "p/a.md"
gives = ["mockup"]

[[step]]
id = "open-branch"
kind = "program"
action = "open-branch"

[[step]]
id = "write"
kind = "ai"
prompt = "p/a.md"
keeps_changes = true

[[step]]
id = "collect"
kind = "program"
action = "collect-changes"
sets = ["ui_changed"]

[[step]]
id = "shots"
kind = "ai"
prompt = "p/a.md"
gives = ["shots"]

[[step]]
id = "review"
kind = "ai"
prompt = "p/a.md"

[[step]]
id = "look"
kind = "gate"
title = "看一下"
reject_to = "draw"
"#;

/// 示意圖、截圖、再一次示意圖、截圖：版號一路往上、每一版的圖都在自己的位置；審程式的 AI 拿得到最近一次的截圖與拍的 AI 那句話，
/// 拍的那格拿不到上一次的（資料夾清掉、題目不提），免得直接交舊的。
#[test]
fn ui_shots_share_the_version_numbers_with_the_drawings() {
    let mut rig = Rig::new("outputs-shots");
    let mut project = rig.site.project();
    project.ui_paths = Some(vec!["web/".to_string()]);
    rig.h.set_project(project, By::Program).unwrap();
    let ls = |record: &Path| {
        format!(
            "fake: sh ls foreman-from-user/shots > '{0}' 2>/dev/null || echo 沒有 > '{0}'",
            record.display()
        )
    };
    let dir = rig.site.dir.clone();
    let seen = |step: &str, n: u32| dir.join(format!("seen-{step}-{n}.txt"));
    for n in [1u32, 2] {
        // 每次的高不一樣：檔案內容才不同。
        let (drawn, phone, desktop) = (
            png(&rig.site, &format!("a{n}.png"), 1280, 10 + n),
            png(&rig.site, &format!("p{n}.png"), 390, 20 + n),
            png(&rig.site, &format!("d{n}.png"), 1280, 30 + n),
        );
        rig.script("draw", n, &strs(&draw(&drawn, "a.png")));
        rig.script(
            "write",
            n,
            &[
                &format!("fake: sh mkdir -p web && echo {n} > web/a.css"),
                &files(&[("web/a.css", if n == 1 { "added" } else { "modified" })]),
            ],
        );
        rig.script(
            "shots",
            n,
            &[
                &ls(&seen("shots", n)),
                &format!(
                    "fake: sh cp '{}' phone.png && cp '{}' desktop.png",
                    phone.display(),
                    desktop.display()
                ),
                r#"fake: form {"mockups":["phone.png","desktop.png"]}"#,
                &files(&[("phone.png", "added"), ("desktop.png", "added")]),
            ],
        );
        rig.script("review", n, &[&ls(&seen("review", n)), &files(&[])]);
    }
    let job = rig.open_with("拍畫面", TABLE_SHOTS);
    rig.until_gate(job);
    rig.reject(job, "再畫一版");
    rig.until_gate(job);
    let two = || vec!["phone.png".to_string(), "desktop.png".to_string()];
    let one = || vec!["a.png".to_string()];
    let all = [(1, one()), (2, two()), (3, one()), (4, two())];
    assert_eq!(rig.mockups(job), all);
    let out = rig.output_dir(job);
    for (n, names) in all {
        let mut names = names;
        names.sort();
        assert_eq!(listing(&mockup_dir(out.to_str().unwrap(), n)), names);
    }
    let read = |step: &str, n: u32| std::fs::read_to_string(seen(step, n)).unwrap();
    for n in [1, 2] {
        assert_eq!(read("shots", n), "沒有\n", "第 {n} 次拍拿到了舊圖");
        assert!(!rig.asked("shots", n).contains("改完的畫面最近一次拍的在"));
        assert_eq!(read("review", n), "desktop.png\nphone.png\n");
        let text = rig.asked("review", n);
        assert!(
            text.contains(
                "改完的畫面最近一次拍的在 foreman-from-user/shots/，拍的 AI 說：照題目做了"
            ),
            "{text}"
        );
    }
    assert!(
        rig.asked("draw", 2).contains("上一版（第 1 版）"),
        "重畫要看上一版示意圖，不是截圖"
    );
}

#[test]
fn a_leftover_from_a_crash_before_recording_is_replaced_and_the_version_does_not_skip() {
    let mut rig = Rig::new("outputs-crash");
    let a = png(&rig.site, "a.png", 10, 20);
    rig.script("draw", 1, &strs(&draw(&a, "a.png")));
    let job = rig.open("被砍過");
    // 上一次放好了第 1 版、記帳前被砍：產出資料夾已經記了，第 1 版的位置留著一張不是這次的圖。
    let out = rig.site.dir.join("out/工作1-被砍過");
    let leftover = mockup_dir(out.to_str().unwrap(), 1);
    std::fs::create_dir_all(&leftover).unwrap();
    std::fs::write(leftover.join("junk.png"), "上次的").unwrap();
    let write = Ledger::OutputDir {
        dir: out.to_str().unwrap().to_string(),
    };
    rig.h.ledger(LedgerAct { job, run: 1, write }).unwrap();

    rig.until_gate(job);
    assert_eq!(rig.output_dir(job), out);
    assert_eq!(rig.mockups(job), [(1, vec!["a.png".to_string()])]);
    rig.every_version_has_its_images(job);
}

#[test]
fn an_output_folder_that_cannot_be_written_stops_the_step_with_the_path() {
    let mut rig = Rig::new("outputs-readonly");
    let a = png(&rig.site, "a.png", 10, 20);
    rig.script("draw", 1, &strs(&draw(&a, "a.png")));
    // 暫存處寫得進去（工人複製得了），產出資料夾的上層寫不進去（巡查放不了）。
    let root = rig.site.dir.join("out");
    std::fs::create_dir_all(root.join(".foreman-staging")).unwrap();
    std::fs::set_permissions(&root, std::fs::Permissions::from_mode(0o555)).unwrap();
    let job = rig.open("唯讀");
    let began = Instant::now();
    let (stopped, errors) = rig.until_it_stops(job);
    let took = began.elapsed();
    std::fs::set_permissions(&root, std::fs::Permissions::from_mode(0o755)).unwrap();
    let reason = reason_of(&stopped);
    assert!(reason.contains("放不進產出資料夾"), "{reason}");
    assert!(
        reason.contains(root.to_str().unwrap()),
        "原因要有路徑：{reason}"
    );
    assert!(took >= Duration::from_secs(1), "要試滿時限才停：{took:?}");
    assert!(!errors.is_empty(), "每輪放不進去要記錯");
    assert!(rig.mockups(job).is_empty(), "沒放好的示意圖不記");
    assert!(rig.reader().output_dir(job).unwrap().is_none());
}

#[test]
fn a_staging_folder_that_cannot_be_written_breaks_the_step_in_the_worker() {
    let mut rig = Rig::new("outputs-staging");
    let a = png(&rig.site, "a.png", 10, 20);
    rig.script("draw", 1, &strs(&draw(&a, "a.png")));
    let staging = rig.site.dir.join("out/.foreman-staging");
    std::fs::create_dir_all(&staging).unwrap();
    std::fs::set_permissions(&staging, std::fs::Permissions::from_mode(0o555)).unwrap();
    let job = rig.open("暫存處唯讀");
    let (stopped, _) = rig.until_it_stops(job);
    std::fs::set_permissions(&staging, std::fs::Permissions::from_mode(0o755)).unwrap();
    let reason = reason_of(&stopped);
    assert!(reason.contains("暫存處"), "{reason}");
    assert!(reason.contains("寫不進去"), "{reason}");
    assert!(reason.contains(staging.to_str().unwrap()), "{reason}");
    assert!(rig.mockups(job).is_empty());
}

#[test]
fn a_deleted_output_folder_is_rebuilt_in_place_and_the_next_ai_is_not_told_about_a_missing_drawing()
{
    let mut rig = Rig::new("outputs-deleted");
    let a = png(&rig.site, "a.png", 10, 20);
    let seen = rig.site.dir.join("seen-write.txt");
    rig.script("draw", 1, &strs(&draw(&a, "a.png")));
    rig.script(
        "write",
        1,
        &[
            &note_from_user(&seen),
            "fake: sh mkdir -p foreman-to-user && echo 後來的 > foreman-to-user/after.md",
            "fake: sh echo 程式 > code.txt",
            &files(&[("code.txt", "added")]),
        ],
    );
    let job = rig.open("被刪掉");
    rig.until_gate(job);
    let out = rig.output_dir(job);
    std::fs::remove_dir_all(&out).unwrap();
    rig.approve(job);
    rig.until_done(job);
    let write = rig.asked("write", 1);
    assert!(!write.contains("畫面照它做"), "圖不在就不提：{write}");
    assert!(!write.contains("第 1 版"), "圖不在就不提：{write}");
    assert_eq!(std::fs::read_to_string(&seen).unwrap(), "沒有\n");
    // 工人記一行，不擋這一格。
    let write_run = (rig.reader().runs(job).unwrap().into_iter())
        .filter(|r| r.step == 4) // write 是第 4 格（從 0 數）
        .map(|r| r.run)
        .next_back()
        .unwrap();
    let steps =
        std::fs::read_to_string(run_dir(&rig.runs, job, write_run).join(STEPS_FILE)).unwrap();
    assert!(steps.contains("第 1 版示意圖沒放進 AI 那份"), "{steps}");
    // 照原路徑重建，放進後來的檔。
    assert_eq!(rig.output_dir(job), out);
    assert_eq!(listing(&out), ["after.md"]);
}

#[test]
fn the_output_folder_is_recorded_once() {
    let rig = Rig::new("outputs-once");
    let job = rig.open("只記一次");
    let record = |dir: &str| {
        let write = Ledger::OutputDir {
            dir: dir.to_string(),
        };
        rig.h.ledger(LedgerAct { job, run: 1, write }).unwrap();
    };
    record("/srv/first");
    record("/srv/second");
    assert_eq!(
        rig.reader().output_dir(job).unwrap().as_deref(),
        Some("/srv/first")
    );
}

#[test]
fn moving_the_outputs_keeps_old_jobs_where_they_were() {
    let mut rig = Rig::new("outputs-moved");
    let (a, b) = (
        png(&rig.site, "a.png", 10, 20),
        png(&rig.site, "b.png", 30, 40),
    );
    rig.script("draw", 1, &strs(&draw(&a, "a.png")));
    let old = rig.open("舊工作");
    rig.until_gate(old);
    let old_out = rig.output_dir(old);
    // 控制程式換了 --outputs 重開。
    let site = rig.close();
    let moved = site.dir.join("moved");
    let mut rig = Rig::on(site, moved.clone());
    rig.script("draw", 2, &strs(&draw(&b, "b.png")));
    rig.reject(old, "再畫一版");
    rig.until_gate(old);
    assert_eq!(rig.output_dir(old), old_out, "舊工作照舊位置");
    rig.every_version_has_its_images(old);
    assert_eq!(rig.mockups(old).len(), 2);
    assert!(
        listing(&moved).is_empty(),
        "舊工作的東西不放到新位置：{:?}",
        listing(&moved)
    );
    rig.script("draw", 1, &strs(&draw(&a, "a.png")));
    let new = rig.open("新工作");
    rig.until_gate(new);
    assert_eq!(rig.output_dir(new), moved.join(format!("工作{new}-新工作")));
}

/// 實作交給使用者看的截圖，審程式那格在 `foreman-from-user/outputs/` 拿得到（照字排），題目列出檔名；
/// 實作那格不帶（看自己的資料夾就是最新的）。點開頭的、資料夾不複製由下面直接跑工人那幾支看。
#[test]
fn the_review_step_gets_copies_of_what_earlier_steps_gave_the_user() {
    let mut rig = Rig::new("outputs-review");
    let seen = rig.site.dir.join("seen-review.txt");
    rig.script(
        "write",
        1,
        &[
            "fake: sh mkdir -p foreman-to-user && echo 桌機 > foreman-to-user/desktop.png && echo 手機 > foreman-to-user/phone.png",
            "fake: sh echo 程式 > code.txt",
            &files(&[("code.txt", "added")]),
        ],
    );
    rig.script(
        "review",
        1,
        &[&format!(
            "fake: sh ls -A foreman-from-user/outputs > '{0}' && cat foreman-from-user/outputs/phone.png >> '{0}'",
            seen.display()
        )],
    );
    let job = rig.open_with("審查看截圖", TABLE_REVIEW);
    rig.until_done(job);
    let out = rig.output_dir(job);
    assert_eq!(listing(&out), ["desktop.png", "phone.png"]);
    assert_eq!(
        std::fs::read_to_string(&seen).unwrap(),
        "desktop.png\nphone.png\n手機\n"
    );
    let review = rig.asked("review", 1);
    assert!(
        review.contains("## 前面幾格給使用者看的檔") && review.contains("desktop.png、phone.png"),
        "{review}"
    );
    assert!(review.contains("## 這次的改動"), "{review}");
    assert!(!rig.asked("write", 1).contains("前面幾格給使用者看的檔"));
    let branch = rig.site.branch_files(job);
    assert!(
        !branch.keys().any(|p| p.starts_with("foreman-")),
        "{:?}",
        branch.keys()
    );
}

// ---- 直接跑工人：`foreman-to-user/` 的規矩 ----

/// 跑一次工人：AI 先在 `foreman-to-user/` 放一個好檔和幾個不收的，第一輪交「過」；補正那一輪 `fix` 是 shell，
/// 跑完再交「過」。回結果、補正的題目、暫存處。
fn to_user_worker(name: &str, fix: &str, session: bool) -> (Finish, String, PathBuf) {
    // 工人起 AI 前會清空 `foreman-to-user/`，所以由 AI（第一輪）自己放。big.bin 是 501 MiB 的稀疏檔，不真的佔磁碟；
    // noread.txt 讀不了（靠 chmod 000：用 root 跑讀得了，這一項會紅；本機與 CI 都不是 root）。
    let put = "mkdir -p foreman-to-user/sub && cd foreman-to-user && echo 好的 > ok.txt && echo 子 > sub/in.txt \
        && echo 點 > .hidden && echo 撞名 > mockups && ln -s ok.txt link.txt && truncate -s 501M big.bin \
        && echo 讀不了 > noread.txt && chmod 000 noread.txt && cd ..";
    worker_with(name, put, fix, session, None).0
}

/// 跑一次工人（`foreman-to-user/` 的規矩）：AI 第一輪跑 `put` 再交「過」；補正那一輪 `fix` 跑完再交「過」。
/// `mockup` 是派工單帶的最新一版示意圖所在的資料夾。回（結果、補正的題目、暫存處）與 AI 的資料夾。
fn worker_with(
    name: &str,
    put: &str,
    fix: &str,
    session: bool,
    mockup: Option<&Path>,
) -> ((Finish, String, PathBuf), PathBuf) {
    let top = worker_common::temp_dir(&format!("to-user-{name}"));
    worker_with_in(top, put, fix, session, mockup, None)
}

/// 同 `worker_with`，在已經準備好的 `top` 裡跑（AI 的資料夾是 `top/work`）。
fn worker_with_in(
    top: PathBuf,
    put: &str,
    fix: &str,
    session: bool,
    mockup: Option<&Path>,
    given: Option<&Path>,
) -> ((Finish, String, PathBuf), PathBuf) {
    let (dir, work) = (top.join("j7-r2"), top.join("work"));
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::create_dir_all(&work).unwrap();
    let say = r#"echo '{"type":"result","outcome":{"kind":"passed"}}'"#;
    let open = if session {
        r#"printf '{"type":"session","id":"%s"}\n' "$1";"#
    } else {
        ""
    };
    let script = format!(
        r#"{open} IFS= read -r line; case "$line" in
*你說這一格過了*) printf '%s' "$line" > '{}'; {fix}; {say} ;;
*) {put}; {say} ;;
esac; cat > /dev/null"#,
        dir.join("fix").display(),
    );
    let mut o = worker_common::order("交報告", worker_common::sh(&script));
    o.ai.cwd = Some(work.clone());
    o.check_files = false;
    let staging = top.join("out/.foreman-staging/j7-r2");
    o.staging = Some(staging.clone());
    if let Some(m) = mockup {
        let brief = serde_json::json!({"title": "交報告", "mockup": {"n": 1, "dir": m}});
        o.brief = Some(serde_json::from_value(brief).unwrap());
    }
    if let Some(g) = given {
        let brief = serde_json::json!({"title": "交報告", "given": {"dir": g}});
        o.brief = Some(serde_json::from_value(brief).unwrap());
    }
    write_order(&dir, &o).unwrap();
    let ran = worker_common::run_worker(&dir);
    assert_eq!(ran.code, Some(0), "{}", ran.stderr);
    let asked = std::fs::read_to_string(dir.join("fix")).unwrap_or_default();
    ((read_finish(&dir).unwrap().unwrap(), asked, staging), work)
}

const REFUSED: [&str; 6] = [
    "給你看的檔 foreman-to-user/.hidden（點開頭的檔網頁看不到",
    "給你看的檔 foreman-to-user/big.bin（501 MB，超過 500 MB）",
    "給你看的檔 foreman-to-user/link.txt（是捷徑",
    "給你看的檔 foreman-to-user/mockups（不能叫 mockups",
    "給你看的檔 foreman-to-user/noread.txt（讀不了",
    "給你看的檔 foreman-to-user/sub（是資料夾",
];

#[test]
fn only_plain_top_level_files_are_taken_and_the_rest_are_asked_for_once() {
    let fix = "cd foreman-to-user && rm -rf sub .hidden mockups link.txt big.bin noread.txt";
    let (f, asked, staging) = to_user_worker("fixed", fix, true);
    for want in REFUSED {
        assert!(asked.contains(want), "補正的題目少了「{want}」：{asked}");
    }
    assert_eq!(f.outcome, Outcome::Passed { children: None });
    assert_eq!(f.to_user, ["ok.txt"]);
    assert_eq!(listing(&staging.join("files")), ["ok.txt"]);
    assert_eq!(
        std::fs::read_to_string(staging.join("files/ok.txt")).unwrap(),
        "好的\n"
    );
}

#[test]
fn refused_files_left_after_the_fix_fail_the_step_and_nothing_is_taken() {
    let (f, _, _) = to_user_worker("still", "true", true);
    let Outcome::Failed { reason } = &f.outcome else {
        panic!("該算不過：{:?}", f.outcome);
    };
    for want in REFUSED {
        assert!(reason.contains(want), "原因少了「{want}」：{reason}");
    }
    assert!(f.to_user.is_empty(), "不過的那次不收");
}

/// `foreman-to-user` 本身是捷徑：不跟著走，請 AI 改；指到的地方的檔一個都不收。
#[test]
fn a_hand_over_folder_that_is_a_link_is_not_followed() {
    let secret = worker_common::temp_dir("to-user-secret");
    std::fs::write(secret.join("pass.txt"), "不該送出去").unwrap();
    let put = format!("ln -s '{}' foreman-to-user", secret.display());
    let ((f, asked, staging), _) = worker_with("linked", &put, "rm foreman-to-user", true, None);
    assert!(asked.contains("foreman-to-user（不是真的資料夾"), "{asked}");
    assert_eq!(
        f.outcome,
        Outcome::Passed { children: None },
        "拿掉捷徑後就過"
    );
    assert!(f.to_user.is_empty());
    assert!(
        listing(&staging.join("files")).is_empty(),
        "捷徑指到的檔不能進暫存處"
    );
}

/// `foreman-from-user` 被 AI 換成捷徑：工人放示意圖前拿掉捷徑本身、建真的資料夾，不去刪、寫捷徑指到的地方。
#[test]
fn a_from_user_link_is_replaced_not_followed() {
    let top = worker_common::temp_dir("from-user-link");
    let outside = top.join("outside");
    std::fs::create_dir_all(outside.join("mockups")).unwrap();
    std::fs::write(outside.join("mockups/keep.txt"), "別人的").unwrap();
    let images = top.join("v1");
    std::fs::create_dir_all(&images).unwrap();
    std::fs::write(images.join("a.png"), "圖").unwrap();
    // 上一格的 AI 留下的捷徑（這一格工人起 AI 前看到它）。
    let ((f, _, _), work) = worker_with_prepared(&outside, &images);
    assert_eq!(f.outcome, Outcome::Passed { children: None });
    assert_eq!(
        std::fs::read_to_string(outside.join("mockups/keep.txt")).unwrap(),
        "別人的"
    );
    assert!(
        !outside.join("mockups/a.png").exists(),
        "不能寫到捷徑指到的地方"
    );
    let from = work.join("foreman-from-user");
    assert!(
        std::fs::symlink_metadata(&from).unwrap().is_dir(),
        "換成真的資料夾"
    );
    assert_eq!(listing(&from.join("mockups")), ["a.png"]);
}

/// 先在 AI 的資料夾放好指到 `outside` 的 `foreman-from-user` 捷徑，再跑工人（派工單帶 `images` 這一版示意圖）。
fn worker_with_prepared(outside: &Path, images: &Path) -> ((Finish, String, PathBuf), PathBuf) {
    let top = worker_common::temp_dir("to-user-from-user-prepared");
    let work = top.join("work");
    std::fs::create_dir_all(&work).unwrap();
    std::os::unix::fs::symlink(outside, work.join("foreman-from-user")).unwrap();
    worker_with_in(top, "true", "true", true, Some(images), None)
}

/// `foreman-from-user` 被換成捷徑時放前面幾格的檔：拿掉捷徑本身，不刪、不寫捷徑指到的地方。
#[test]
fn given_files_do_not_follow_a_from_user_link() {
    let top = worker_common::temp_dir("given-link");
    let outside = top.join("outside");
    std::fs::create_dir_all(outside.join("outputs")).unwrap();
    std::fs::write(outside.join("outputs/keep.txt"), "別人的").unwrap();
    std::fs::write(outside.join("changes.txt"), "別人的").unwrap();
    let given = top.join("given");
    std::fs::create_dir_all(given.join("sub")).unwrap();
    std::fs::write(given.join("shot.png"), "圖").unwrap();
    std::fs::write(given.join(".hidden"), "點").unwrap();
    // 指到外面檔的捷徑：不跟著複製（拿掉 `put_given` 的「不是捷徑」判斷這裡會紅）。
    std::fs::write(top.join("secret.txt"), "外面的").unwrap();
    std::os::unix::fs::symlink(top.join("secret.txt"), given.join("link.png")).unwrap();
    let work = top.join("work");
    std::fs::create_dir_all(&work).unwrap();
    std::os::unix::fs::symlink(&outside, work.join("foreman-from-user")).unwrap();
    let ((f, _, _), work) = worker_with_in(top, "true", "true", true, None, Some(&given));
    assert_eq!(f.outcome, Outcome::Passed { children: None });
    assert_eq!(
        listing(&outside.join("outputs")),
        ["keep.txt"],
        "不能寫到捷徑指到的地方"
    );
    assert_eq!(
        std::fs::read_to_string(outside.join("changes.txt")).unwrap(),
        "別人的"
    );
    let from = work.join("foreman-from-user");
    assert!(
        std::fs::symlink_metadata(&from).unwrap().is_dir(),
        "換成真的資料夾"
    );
    assert_eq!(
        listing(&from.join("outputs")),
        ["shot.png"],
        "只複製最上層的一般檔"
    );
}

/// 產出資料夾有一個讀不了的檔：放到一半失敗，已經複製的那幾個也拿掉（題目不提，不留沒人講的副本），這一格照樣做。
#[test]
fn a_half_copied_output_folder_is_taken_away() {
    let top = worker_common::temp_dir("given-half");
    let given = top.join("given");
    std::fs::create_dir_all(&given).unwrap();
    std::fs::write(given.join("a.png"), "圖").unwrap();
    std::fs::write(given.join("b.png"), "讀不了").unwrap();
    std::fs::set_permissions(given.join("b.png"), std::fs::Permissions::from_mode(0o000)).unwrap();
    let ((f, _, _), work) = worker_with_in(top.clone(), "true", "true", true, None, Some(&given));
    std::fs::set_permissions(given.join("b.png"), std::fs::Permissions::from_mode(0o644)).unwrap();
    assert_eq!(f.outcome, Outcome::Passed { children: None });
    assert!(
        !work.join("foreman-from-user/outputs").exists(),
        "放一半的要拿掉"
    );
    let steps = std::fs::read_to_string(top.join("j7-r2").join(STEPS_FILE)).unwrap();
    assert!(
        steps.contains("前面幾格給使用者看的檔沒放進 AI 那份"),
        "{steps}"
    );
}

/// 產出資料夾不見了：上一次留下的 `outputs/` 與 `changes.txt` 被清掉、題目不提，步驟紀錄記一行，這一格照樣做。
#[test]
fn a_missing_output_folder_clears_the_old_copies_and_is_not_mentioned() {
    let top = worker_common::temp_dir("given-gone");
    let work = top.join("work");
    std::fs::create_dir_all(work.join("foreman-from-user/outputs")).unwrap();
    std::fs::write(work.join("foreman-from-user/outputs/old.png"), "舊的").unwrap();
    std::fs::write(work.join("foreman-from-user/changes.txt"), "舊的").unwrap();
    let gone = top.join("gone");
    let record = top.join("asked.txt");
    let put = format!("printf '%s' \"$line\" > '{}'", record.display());
    let ((f, _, _), work) = worker_with_in(top.clone(), &put, "true", true, None, Some(&gone));
    assert_eq!(f.outcome, Outcome::Passed { children: None });
    let from = work.join("foreman-from-user");
    assert!(!from.join("outputs").exists(), "舊的副本要清掉");
    assert!(!from.join("changes.txt").exists(), "舊的改動檔要清掉");
    let asked = std::fs::read_to_string(&record).unwrap();
    assert!(asked.contains("交報告"), "{asked}");
    assert!(!asked.contains("前面幾格給使用者看的檔"), "{asked}");
    let steps = std::fs::read_to_string(top.join("j7-r2").join(STEPS_FILE)).unwrap();
    assert!(
        steps.contains("前面幾格給使用者看的檔沒放進 AI 那份"),
        "{steps}"
    );
}

/// AI 做事時把派工單換掉或刪掉：不知道這一格要交什麼，停下寫原因；不能當成過了、把它交的圖默默丟掉。
#[test]
fn a_swapped_order_stops_the_step_instead_of_dropping_what_was_given() {
    for (kind, harm) in [("pipe", "mkfifo"), ("folder", "mkdir"), ("gone", ":")] {
        let mut rig = Rig::new(&format!("order-{kind}"));
        let a = png(&rig.site, "a.png", 10, 20);
        // 畫圖是第 2 格，這件第一次跑到它的執行編號是 2。
        let order = rig.runs.join("j1-r2/order.json");
        let mut lines = vec![format!("fake: sh rm {0}; {harm} {0}", order.display())];
        lines.extend(draw(&a, "a.png"));
        rig.script("draw", 1, &strs(&lines));
        let job = rig.open("換掉派工單");
        let (stopped, _) = rig.until_it_stops(job);
        let reason = reason_of(&stopped);
        assert!(reason.contains("order.json"), "{kind}：{reason}");
        assert!(rig.mockups(job).is_empty(), "{kind}");
    }
}

/// 派工之後、起 AI 之前，AI 的資料夾才被換成捷徑：AI 不起，捷徑指去的同名資料夾一個檔都不動。
/// 這張派工單不用 git 取回（用的話更早就停了）；拿掉 `before_ai` 開頭那道會紅。
#[test]
fn a_work_folder_turned_into_a_link_is_never_cleared_through() {
    let top = worker_common::temp_dir("to-user-link");
    let away = top.join("away");
    for (path, text) in [
        ("foreman-to-user/own.txt", "我的報告"),
        ("foreman-from-user/mockups/own.png", "我的圖"),
        ("own.txt", "我的"),
    ] {
        let at = away.join(path);
        std::fs::create_dir_all(at.parent().unwrap()).unwrap();
        std::fs::write(at, text).unwrap();
    }
    std::os::unix::fs::symlink(&away, top.join("work")).unwrap();
    let pictures = top.join("mockup-v1");
    std::fs::create_dir_all(&pictures).unwrap();
    std::fs::write(pictures.join("new.png"), "新的圖").unwrap();
    let before = workspace_common::fingerprint(&away);
    let ((f, ..), _) = worker_with_in(top, "touch ai-ran", "true", true, Some(&pictures), None);
    let Outcome::Broken { reason } = &f.outcome else {
        panic!("該停下等你：{:?}", f.outcome);
    };
    assert!(
        reason.contains(&format!("指到 {}", away.display())) && reason.contains("再按重試"),
        "{reason}"
    );
    assert_eq!(workspace_common::fingerprint(&away), before);
}

/// 「這次的改動」產生不出來（這裡是派工單沒帶控制程式那份）：要交審查的那一格不起 AI、停下寫原因；別的格子照做。
#[test]
fn review_does_not_start_without_the_changes() {
    for (name, gives) in [("review", vec!["review"]), ("handover", vec![])] {
        let top = worker_common::temp_dir(&format!("no-changes-{name}"));
        let (dir, work) = (top.join("j7-r2"), top.join("work"));
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::create_dir_all(&work).unwrap();
        let started = top.join("started");
        let script = format!(
            r#"touch '{}'; IFS= read -r line; echo '{{"type":"result","outcome":{{"kind":"passed"}}}}'; cat > /dev/null"#,
            started.display()
        );
        let mut o = worker_common::order("審這件", worker_common::sh(&script));
        o.ai.cwd = Some(work);
        o.check_files = false;
        o.gives = gives.iter().map(ToString::to_string).collect();
        let brief = serde_json::json!({"title": "審這件", "changes": {"main": "main"}});
        o.brief = Some(serde_json::from_value(brief).unwrap());
        write_order(&dir, &o).unwrap();
        let ran = worker_common::run_worker(&dir);
        assert_eq!(ran.code, Some(0), "{}", ran.stderr);
        let outcome = read_finish(&dir).unwrap().unwrap().outcome;
        if gives.is_empty() {
            assert_eq!(outcome, Outcome::Passed { children: None });
            assert!(started.exists(), "不審的格子照做");
        } else {
            let Outcome::Broken { reason } = &outcome else {
                panic!("該停下：{outcome:?}")
            };
            assert!(reason.contains("這次的改動"), "{reason}");
            assert!(!started.exists(), "沒有改動就不起 AI");
        }
    }
}

// ---- 改過的草稿不蓋掉 ----

/// 走完整條：AI 交了草稿、你在產出資料夾改了它、退回重畫。重畫的 AI 在 `foreman-from-user/outputs/` 拿得到你改的那份、
/// 題目點名它；交回的同名檔另存成 `草稿-2.md`，你那份一個字都沒變。再退回一次（你沒再改）：題目不點名舊稿，
/// 新的蓋掉 `草稿-2.md`，不多出 `-3`。畫圖那格本來不帶前面的檔，這裡是因為你改過才帶。
#[test]
fn a_draft_the_user_edited_is_kept_and_the_rewrite_is_saved_beside_it() {
    let mut rig = Rig::new("outputs-edited");
    let seen = rig.site.dir.join("seen-edited.txt");
    // 每一版畫一張新名字的圖：沿用同名的圖算「改了」不算「加了」，改檔清單會對不上。
    let deliver = |text: &str, w: u32, before: Option<String>| {
        let pic = png(&rig.site, &format!("{w}.png"), w, 20);
        let mut lines: Vec<String> = before.into_iter().collect();
        lines.push("fake: sh mkdir -p foreman-to-user".to_string());
        lines.push(format!("fake: sh echo {text} > foreman-to-user/草稿.md"));
        lines.extend(draw(&pic, &format!("{w}.png")));
        lines
    };
    rig.script("draw", 1, &strs(&deliver("AI第一版", 10, None)));
    let look = format!(
        "fake: sh cat foreman-from-user/outputs/草稿.md > '{}'",
        seen.display()
    );
    rig.script("draw", 2, &strs(&deliver("AI第二版", 11, Some(look))));
    rig.script("draw", 3, &strs(&deliver("AI第三版", 12, None)));
    let job = rig.open("回覆草稿");
    rig.until_gate(job);
    let out = rig.output_dir(job);
    assert!(
        !rig.asked("draw", 1).contains("前面幾格給使用者看的檔"),
        "沒改過的不帶"
    );

    std::fs::write(out.join("草稿.md"), "使用者改過的字\n").unwrap();
    rig.reject(job, "語氣再軟一點");
    rig.until_gate(job);
    assert_eq!(
        std::fs::read_to_string(out.join("草稿.md")).unwrap(),
        "使用者改過的字\n",
        "你改的那份不能被蓋掉"
    );
    assert_eq!(
        std::fs::read_to_string(out.join("草稿-2.md")).unwrap(),
        "AI第二版\n"
    );
    assert_eq!(std::fs::read_to_string(&seen).unwrap(), "使用者改過的字\n");
    let second = rig.asked("draw", 2);
    assert!(
        second.contains("使用者改過這幾份：草稿.md。要重寫時從他改過的那份接著改"),
        "{second}"
    );

    rig.reject(job, "再短一點");
    rig.until_gate(job);
    let third = rig.asked("draw", 3);
    assert!(!third.contains("使用者改過這幾份"), "{third}");
    assert_eq!(listing(&out), ["mockups", "草稿-2.md", "草稿.md"]);
    assert_eq!(
        std::fs::read_to_string(out.join("草稿-2.md")).unwrap(),
        "AI第三版\n"
    );
    assert_eq!(
        std::fs::read_to_string(out.join("草稿.md")).unwrap(),
        "使用者改過的字\n"
    );
}

/// 直接叫 `place_files` 與 `edited` 的小場地：一個產出資料夾、每次交件一個暫存處，資料檔記的那幾列由這裡照樣記
/// （同 `Ledger::OutputFiles`：同名整列換掉）。時間用假的時鐘：執行開始、AI 交的檔、使用者存檔各往後撥一秒，
/// 檔案的修改時間用 `File::set_modified` 設成那個時間，不靠真時鐘、不用睡。
struct Desk {
    root: PathBuf,
    out: PathBuf,
    known: Vec<foreman::store::OutputFile>,
    run: u64,
    clock: i64,
}

impl Desk {
    fn new(name: &str) -> Desk {
        let root = store_common::temp_dir(name);
        let out = root.join("out");
        std::fs::create_dir_all(&out).unwrap();
        Desk {
            root,
            out,
            known: Vec::new(),
            run: 0,
            clock: 1_800_000_000_000,
        }
    }

    /// 假時鐘往後撥一秒，回撥完的毫秒。
    fn tick(&mut self) -> i64 {
        self.clock += 1_000;
        self.clock
    }

    /// 寫一個檔，修改時間設成假時鐘的下一秒。就地寫（不換 inode），同 VSCode 存檔與 `echo >`。
    fn write_at(&mut self, path: &Path, text: &str) {
        std::fs::write(path, text).unwrap();
        let at = std::time::UNIX_EPOCH + Duration::from_millis(u64::try_from(self.tick()).unwrap());
        (std::fs::File::options().write(true).open(path))
            .unwrap()
            .set_modified(at)
            .unwrap();
    }

    /// 開一次執行：記下開始時間，回這次的暫存處（還沒放檔）。
    fn start(&mut self) -> (PathBuf, i64) {
        self.run += 1;
        let started = self.tick();
        let staging = self.root.join(format!("stage-r{}", self.run));
        std::fs::create_dir_all(staging.join("files")).unwrap();
        (staging, started)
    }

    /// 把要交的檔寫進暫存處（已經在的不重寫：同一個暫存處重放），回檔名。
    fn stage(&mut self, staging: &Path, files: &[(&str, &str)]) -> Vec<String> {
        for (name, text) in files {
            let at = staging.join("files").join(name);
            if !at.exists() {
                self.write_at(&at, text);
            }
        }
        files.iter().map(|(n, _)| (*n).to_string()).collect()
    }

    fn known_files(&self) -> Vec<foreman::store::PlacedFile> {
        self.known.iter().map(|k| k.file.clone()).collect()
    }

    /// 只放、不記帳（記帳前被砍的情況），回放成什麼名字。
    fn place_only(
        &mut self,
        staging: &Path,
        files: &[(&str, &str)],
    ) -> Vec<foreman::store::PlacedFile> {
        let names = self.stage(staging, files);
        foreman::worker::outputs::place_files(staging, &self.out, &names, &self.known_files())
            .unwrap()
    }

    fn record(&mut self, placed: &[foreman::store::PlacedFile], started: i64) {
        for f in placed {
            self.known.retain(|k| k.file.name != f.name);
            self.known.push(foreman::store::OutputFile {
                file: f.clone(),
                run: self.run,
                run_started_at: started,
            });
        }
    }

    /// AI 交一次（開始、放、記帳），回放成什麼名字。
    fn give(&mut self, files: &[(&str, &str)]) -> Vec<String> {
        let (staging, started) = self.start();
        let placed = self.place_only(&staging, files);
        self.record(&placed, started);
        placed.into_iter().map(|p| p.name).collect()
    }

    /// 使用者在產出資料夾就地改一份。
    fn user(&mut self, name: &str, text: &str) {
        let at = self.out.join(name);
        self.write_at(&at, text);
    }

    fn read(&self, name: &str) -> String {
        std::fs::read_to_string(self.out.join(name)).unwrap()
    }

    fn edited(&self) -> Vec<String> {
        foreman::worker::outputs::edited(&self.out, &self.known)
    }
}

const DRAFT: &str = "草稿.md";

#[test]
fn an_untouched_draft_is_replaced_and_an_edited_one_is_kept() {
    let mut d = Desk::new("draft-kept");
    assert_eq!(d.give(&[(DRAFT, "A1")]), [DRAFT]);
    assert_eq!(d.give(&[(DRAFT, "A2")]), [DRAFT], "沒改過：照舊換新");
    assert_eq!(d.read(DRAFT), "A2");
    assert!(d.edited().is_empty());

    d.user(DRAFT, "使用者改的");
    assert_eq!(d.edited(), [DRAFT]);
    assert_eq!(d.give(&[(DRAFT, "A3")]), ["草稿-2.md"], "改過：另存");
    assert_eq!(d.read(DRAFT), "使用者改的");
    assert!(d.edited().is_empty(), "AI 已經照他改的交了，沒再改就不點名");
    assert_eq!(d.give(&[(DRAFT, "A4")]), ["草稿-2.md"], "沒再改：換新 -2");
    assert_eq!(d.read("草稿-2.md"), "A4");

    d.user(DRAFT, "回頭改舊的");
    assert_eq!(d.edited(), [DRAFT], "回頭改舊檔：點名舊檔");
    d.user("草稿-2.md", "改新的");
    assert_eq!(d.edited(), ["草稿-2.md"], "好幾份都改了：取最晚改的");
    assert_eq!(
        d.give(&[("草稿-2.md", "A5")]),
        ["草稿-3.md"],
        "AI 直接交 -2 的名字：認回原名、往下接"
    );
    assert_eq!(d.read(DRAFT), "回頭改舊的");
    assert_eq!(d.read("草稿-2.md"), "改新的");
    assert_eq!(listing(&d.out), ["草稿-2.md", "草稿-3.md", "草稿.md"]);
}

#[test]
fn a_same_named_file_nobody_recorded_is_left_alone_and_not_called_edited() {
    let mut d = Desk::new("draft-unrecorded");
    d.user(DRAFT, "舊看板留下的");
    assert_eq!(d.give(&[(DRAFT, "A")]), ["草稿-2.md"]);
    assert_eq!(d.read(DRAFT), "舊看板留下的");
    assert!(d.edited().is_empty(), "不知道是誰放的，不說使用者改過");
}

#[test]
fn an_old_draft_given_back_with_the_new_one_is_not_placed_again() {
    let mut d = Desk::new("draft-copy-back");
    d.give(&[(DRAFT, "A")]);
    d.user(DRAFT, "U");
    assert_eq!(d.give(&[(DRAFT, "B")]), ["草稿-2.md"]);
    // AI 交新的，又把給它看的舊稿原樣放回來。
    assert_eq!(d.give(&[(DRAFT, "新"), ("草稿-2.md", "B")]), ["草稿-2.md"]);
    assert_eq!(d.read("草稿-2.md"), "新");
    assert_eq!(d.read(DRAFT), "U");
    assert_eq!(listing(&d.out), ["草稿-2.md", "草稿.md"]);
}

#[test]
fn placing_again_after_a_crash_before_recording_adds_no_copy() {
    let mut d = Desk::new("draft-crash");
    d.give(&[(DRAFT, "A")]);
    d.user(DRAFT, "U");
    let (staging, started) = d.start();
    let first = d.place_only(&staging, &[(DRAFT, "B")]);
    assert_eq!(first[0].name, "草稿-2.md");
    // 沒記帳就被砍；下一輪拿同一個暫存處再放一次。
    let again = d.place_only(&staging, &[(DRAFT, "B")]);
    assert_eq!(again, first);
    d.record(&again, started);
    assert_eq!(listing(&d.out), ["草稿-2.md", "草稿.md"]);

    // 照舊蓋掉的那種也一樣：沒改過的 -2 被蓋掉、還沒記到就被砍。
    let (staging, started) = d.start();
    let first = d.place_only(&staging, &[(DRAFT, "C")]);
    assert_eq!(first[0].name, "草稿-2.md");
    let again = d.place_only(&staging, &[(DRAFT, "C")]);
    assert_eq!(again, first);
    d.record(&again, started);
    assert_eq!(listing(&d.out), ["草稿-2.md", "草稿.md"]);
    assert_eq!(d.read("草稿-2.md"), "C");
}

#[test]
fn a_save_during_the_rewrite_is_named_next_time() {
    let mut d = Desk::new("draft-midway");
    d.give(&[(DRAFT, "A")]);
    d.user(DRAFT, "U");
    let (staging, started) = d.start();
    d.user(DRAFT, "AI 在寫的時候他又存了一次");
    let placed = d.place_only(&staging, &[(DRAFT, "B")]);
    d.record(&placed, started);
    assert_eq!(d.edited(), [DRAFT], "比這次開始晚改的，下次要點名");
    d.give(&[(DRAFT, "C")]);
    assert!(d.edited().is_empty(), "之後沒再改就不點名");
}

/// 放好、記了帳之後同一個暫存處又放一次（送結果失敗、示意圖放不進去會重來），中間使用者就地改了剛放的檔：
/// 重放記的還是第一次放好時的大小與時間，他改的那份下次不會被當成程式放的蓋掉。
#[test]
fn a_user_edit_between_two_placements_of_the_same_staging_is_not_taken_as_ours() {
    let mut d = Desk::new("draft-replay-edit");
    d.give(&[(DRAFT, "A")]);
    let (staging, started) = d.start();
    let first = d.place_only(&staging, &[(DRAFT, "B")]);
    assert_eq!(first[0].name, DRAFT, "A 沒改過：B 蓋掉它");
    d.record(&first, started);
    d.user(DRAFT, "U");
    let again = d.place_only(&staging, &[(DRAFT, "B")]);
    assert_eq!(again, first, "重放記的跟第一次一樣，不從硬碟重量");
    d.record(&again, started);
    assert_eq!(d.give(&[(DRAFT, "C")]), ["草稿-2.md"]);
    assert_eq!(d.read(DRAFT), "U", "他改的那份不能被蓋掉");
}

/// 一次交兩份同原名的，第一份蓋掉沒改過的 `-2`、第二份放成 `-3`，記帳前被砍。重放時第一份跟硬碟上的 `-2`
/// 是同一個檔（上次自己放的），不能當成「把舊稿原樣放回來」丟掉：兩份都照第一次的記，之後不點名 AI 自己的檔。
#[test]
fn replaying_two_same_named_files_keeps_the_one_already_placed() {
    let mut d = Desk::new("draft-replay-two");
    d.give(&[(DRAFT, "A")]);
    d.user(DRAFT, "U");
    assert_eq!(d.give(&[(DRAFT, "B")]), ["草稿-2.md"]);
    let (staging, started) = d.start();
    let files = [(DRAFT, "新"), ("草稿-2.md", "AI 改過的 B")];
    let first = d.place_only(&staging, &files);
    let names: Vec<&str> = first.iter().map(|p| p.name.as_str()).collect();
    assert_eq!(names, ["草稿-2.md", "草稿-3.md"]);
    let again = d.place_only(&staging, &files);
    assert_eq!(again, first, "重放不少記一份");
    d.record(&again, started);
    assert!(d.edited().is_empty(), "{:?}", d.edited());
    assert_eq!(d.read("草稿-2.md"), "新");
    assert_eq!(d.read(DRAFT), "U");
}

/// AI 交新稿、又把舊稿 `草稿-2.md` 原樣放回來：第一次放丟掉舊稿、新稿蓋掉 `-2`。同一個暫存處重放時 `-2` 已經是新稿，
/// 舊稿比不到一樣的內容；要照第一次的決定照樣不放，不然舊稿會另存成 `-3`，號碼最大的「最新一份」變成舊稿。
/// 記帳後重放（送結果失敗、示意圖放不進去）與記帳前被砍都一樣。
#[test]
fn replaying_keeps_dropping_the_old_draft_given_back() {
    for recorded in [true, false] {
        let mut d = Desk::new(&format!("draft-replay-drop-{recorded}"));
        d.give(&[(DRAFT, "A")]);
        d.user(DRAFT, "U");
        assert_eq!(d.give(&[(DRAFT, "B")]), ["草稿-2.md"]);
        let (staging, started) = d.start();
        let files = [(DRAFT, "新"), ("草稿-2.md", "B")];
        let first = d.place_only(&staging, &files);
        let names: Vec<&str> = first.iter().map(|p| p.name.as_str()).collect();
        assert_eq!(names, ["草稿-2.md"], "第一次：舊稿丟掉、新稿蓋 -2");
        if recorded {
            d.record(&first, started);
        }
        let again = d.place_only(&staging, &files);
        assert_eq!(again, first, "記過帳={recorded}");
        assert_eq!(
            listing(&d.out),
            ["草稿-2.md", "草稿.md"],
            "記過帳={recorded}"
        );
    }
}

/// 重放的空檔裡使用者把剛放好的 `草稿.md` 改名成 `草稿-2.md`、另放一份自己的 `草稿.md`，再就地改 `-2`：
/// 重放在 `-2` 找到上次放的那份，記的照樣是放好時的大小與時間，他改的 `-2` 下次不會被蓋。
#[test]
fn a_placed_file_renamed_and_edited_before_the_replay_is_still_the_users() {
    let mut d = Desk::new("draft-replay-renamed");
    d.give(&[(DRAFT, "A")]);
    let (staging, started) = d.start();
    let first = d.place_only(&staging, &[(DRAFT, "B")]);
    assert_eq!(first[0].name, DRAFT);
    d.record(&first, started);
    std::fs::rename(d.out.join(DRAFT), d.out.join("草稿-2.md")).unwrap();
    d.user(DRAFT, "自己的");
    d.user("草稿-2.md", "改過的 B");
    let again = d.place_only(&staging, &[(DRAFT, "B")]);
    assert_eq!(again[0].name, "草稿-2.md");
    assert_eq!(
        (again[0].size, again[0].mtime_us),
        (first[0].size, first[0].mtime_us)
    );
    d.record(&again, started);
    assert_eq!(d.give(&[(DRAFT, "C")]), ["草稿-3.md"]);
    assert_eq!(d.read("草稿-2.md"), "改過的 B", "他改的不能被蓋");
    assert_eq!(d.read(DRAFT), "自己的");
}

/// 一次交兩份，第一份蓋掉沒改過的 `草稿.md`、第二份放失敗：錯誤帶著已放好的第一份，照樣記帳
/// （巡查 `try_place` 先記這幾份再回錯）。下一次 AI 交 `草稿.md` 照常蓋掉，不被當成使用者改過另存 `-2`。
/// 第二份用暫存處裡不在的檔代替磁碟滿：工人每格會清空暫存處，整條流程裡做不出「第二份才失敗」。
#[test]
fn a_batch_failing_halfway_still_reports_what_was_placed() {
    let mut d = Desk::new("draft-halfway");
    d.give(&[(DRAFT, "A")]);
    let (staging, started) = d.start();
    let mut names = d.stage(&staging, &[(DRAFT, "B")]);
    names.push("不在暫存處.md".to_string());
    let failed = foreman::worker::outputs::place_files(&staging, &d.out, &names, &d.known_files())
        .unwrap_err();
    assert!(failed.why.contains("不在暫存處.md"), "{}", failed.why);
    let placed: Vec<&str> = failed.placed.iter().map(|p| p.name.as_str()).collect();
    assert_eq!(placed, [DRAFT], "失敗前放好的要帶回來記帳");
    d.record(&failed.placed, started);
    assert!(d.edited().is_empty(), "{:?}", d.edited());
    assert_eq!(d.give(&[(DRAFT, "C")]), [DRAFT], "沒改過：照常蓋掉");
    assert_eq!(listing(&d.out), [DRAFT]);
}

#[test]
fn another_file_already_called_dash_two_is_not_overwritten() {
    let mut d = Desk::new("draft-other-two");
    d.give(&[("X.md", "1"), ("X-2.md", "另一份")]);
    d.user("X.md", "U");
    assert_eq!(d.give(&[("X.md", "2")]), ["X-3.md"]);
    assert_eq!(d.read("X-2.md"), "另一份");
    assert_eq!(d.read("X.md"), "U");
}

#[test]
fn copies_are_named_before_the_extension() {
    use foreman::worker::outputs::named;
    assert_eq!(named("草稿.md", 1), "草稿.md");
    assert_eq!(named("草稿.md", 2), "草稿-2.md");
    assert_eq!(named("README", 3), "README-3");
    assert_eq!(named("a.tar.gz", 2), "a.tar-2.gz");
}

/// 專案設了產出位置：新工作的產出資料夾開在 `<位置>/lines/<編號>-<短名>/`，暫存處在 `<位置>/.foreman-staging/`
/// （不在 `lines/` 裡，舊看板才不會把它當成一條線）；`lines/` 已經有同編號的資料夾（從舊看板搬來的）就用它，
/// 裡面原有的檔不動。有「上傳」資料夾時題目寫它在哪、不列檔名。沒設的專案照舊放 `--outputs`（其他測試守）。
/// 拿掉 `outputs_home` 查專案那段、`same_code`、`push_uploads` 任一處會紅。
#[test]
fn a_project_with_outputs_set_puts_new_jobs_under_lines_with_the_code() {
    let mut rig = Rig::new("outputs-project");
    rig.h.number_jobs(None).unwrap();
    let home = rig.site.dir.join("proj");
    std::fs::create_dir_all(home.join("上傳")).unwrap();
    std::fs::write(home.join("上傳/考核表.pdf"), "私人").unwrap();
    rig.h
        .project_outputs("demo", Some(home.to_str().unwrap()))
        .unwrap();
    let a = png(&rig.site, "a.png", 10, 20);
    let mut first = draw(&a, "a.png");
    first.insert(
        0,
        "fake: sh mkdir -p foreman-to-user && echo 新的 > foreman-to-user/report.md".to_string(),
    );
    rig.script("draw", 1, &strs(&first));
    let job = rig.open("feat(outputs): 產出照專案放，AI 搜得到");
    let code = rig.reader().code(job).unwrap().expect("要先編到號");
    // 舊看板搬來的同一件，已經有資料夾與一份舊報告。
    let old = home.join(format!("lines/{code}-舊看板取的名字"));
    std::fs::create_dir_all(&old).unwrap();
    std::fs::write(old.join("舊報告.md"), "舊的").unwrap();
    rig.until_gate(job);
    assert_eq!(rig.output_dir(job), old, "同編號就用舊看板那個資料夾");
    assert_eq!(listing(&old), ["mockups", "report.md", "舊報告.md"]);
    assert_eq!(
        std::fs::read_to_string(old.join("舊報告.md")).unwrap(),
        "舊的"
    );
    assert_eq!(listing(&home), [".foreman-staging", "lines", "上傳"]);
    assert!(rig.staging_left(&home, job).is_empty(), "暫存處要清掉");
    let asked = rig.asked("draw", 1);
    let up = home.join("上傳");
    assert!(asked.contains("## 使用者放給你看的檔"), "{asked}");
    assert!(asked.contains(&format!("{}/", up.display())), "{asked}");
    assert!(!asked.contains("考核表"), "不列檔名：{asked}");

    // 沒有舊資料夾的第二件：開新的 `<編號>-<短名>`；「上傳」拿掉了，題目不提。
    std::fs::remove_dir_all(&up).unwrap();
    rig.script("draw", 1, &strs(&draw(&a, "a.png")));
    let second = rig.open("plan(test-time): 盤點：卡很久");
    let code = rig.reader().code(second).unwrap().expect("要先編到號");
    rig.until_gate(second);
    assert_eq!(
        rig.output_dir(second),
        home.join(format!("lines/{code}-盤點"))
    );
    // 兩件的劇本記號一樣，取最後問的那一行（第二件的）。
    let all = std::fs::read_to_string(rig.site.dir.join("asked.txt")).unwrap();
    let last = all.lines().rfind(|l| l.contains("劇本-draw-1")).unwrap();
    assert!(last.contains("盤點：卡很久"), "{last}");
    assert!(!last.contains("使用者放給你看的檔"), "{last}");
}

/// 專案設的產出位置寫不進去：只停那一件，原因寫那裡的路徑。
#[test]
fn a_project_outputs_folder_that_cannot_be_written_stops_that_job() {
    let mut rig = Rig::new("outputs-project-readonly");
    let home = rig.site.dir.join("proj");
    let lines = home.join("lines");
    std::fs::create_dir_all(&lines).unwrap();
    std::fs::create_dir_all(home.join(".foreman-staging")).unwrap();
    rig.h
        .project_outputs("demo", Some(home.to_str().unwrap()))
        .unwrap();
    std::fs::set_permissions(&lines, std::fs::Permissions::from_mode(0o555)).unwrap();
    let a = png(&rig.site, "a.png", 10, 20);
    rig.script("draw", 1, &strs(&draw(&a, "a.png")));
    let job = rig.open("唯讀的專案位置");
    let (stopped, _) = rig.until_it_stops(job);
    std::fs::set_permissions(&lines, std::fs::Permissions::from_mode(0o755)).unwrap();
    let reason = reason_of(&stopped);
    assert!(reason.contains(lines.to_str().unwrap()), "{reason}");
    assert!(rig.reader().output_dir(job).unwrap().is_none());
    assert!(
        listing(&rig.site.dir.join("out"))
            .iter()
            .all(|n| n.starts_with('.')),
        "不改放 --outputs"
    );
}

/// 資料夾名字：編號開頭、短名照舊看板的規則；還沒編到號用 `工作<數字>`。暫存處遇到 `lines` 放上一層。
#[test]
fn folder_names_follow_the_old_board() {
    use foreman::worker::outputs::{dir_name, short_name, staging_root};
    for (title, want) in [
        (
            "plan(test-time): 盤點改動寫完後為什麼卡很久",
            "盤點改動寫完後為什麼卡很久",
        ),
        ("feat(outputs)!: 產出，照專案放", "產出"),
        ("fix: 修好 (那個) 按鈕", "修好"),
        ("匯出 待辦/清單", "匯出待辦清單"),
        ("盤點：看板", "盤點"),
        ("feat(x 沒關上: 留著", "feat"),
        ("...", ""),
        ("a_b-c.d", "a_b-cd"),
        (
            "一二三四五六七八九十一二三四五六七八九十一二三四五六七八九十多的",
            "一二三四五六七八九十一二三四五六七八九十一二三四五六七八九十",
        ),
    ] {
        assert_eq!(short_name(title), want, "{title}");
    }
    assert_eq!(dir_name(82, Some("C1038"), "改名"), "C1038-改名");
    assert_eq!(dir_name(82, None, "改名"), "工作82-改名");
    assert_eq!(dir_name(82, Some("C1038"), "..."), "C1038");
    assert_eq!(
        staging_root(Path::new("/w/t-outputs/lines")),
        Path::new("/w/t-outputs/.foreman-staging")
    );
    assert_eq!(
        staging_root(Path::new("/w/foreman-outputs")),
        Path::new("/w/foreman-outputs/.foreman-staging")
    );
}

/// 同編號的資料夾：只認 `<編號>` 或 `<編號>-…` 的資料夾，`C50-x` 不算 `C5`，檔不算；好幾個取名字排序第一個。
#[test]
fn an_existing_folder_with_the_same_code_is_reused() {
    use foreman::worker::outputs::make_dir;
    let root = store_common::temp_dir("outputs-same-code");
    for d in ["C50-別件", "C5-乙", "C5-甲"] {
        std::fs::create_dir_all(root.join(d)).unwrap();
    }
    std::fs::write(root.join("C5-檔"), "").unwrap();
    assert_eq!(
        make_dir(&root, 1, Some("C5"), "新的").unwrap(),
        root.join("C5-乙")
    );
    assert_eq!(
        make_dir(&root, 2, Some("C6"), "新的").unwrap(),
        root.join("C6-新的")
    );
    // 沒編號的照舊：同名不空就接 -2。
    std::fs::create_dir_all(root.join("工作3-新的")).unwrap();
    std::fs::write(root.join("工作3-新的/x"), "").unwrap();
    assert_eq!(
        make_dir(&root, 3, None, "新的").unwrap(),
        root.join("工作3-新的-2")
    );
}

/// 設產出位置前的試寫：上次試到一半留下的同名試寫檔先清掉再試，試完 `lines/` 與暫存處都不留東西，
/// 別的檔不動。拿掉先清的任一行，留下的試寫檔會讓建檔或硬連結失敗。
#[test]
fn trying_a_project_outputs_folder_cleans_its_own_leftovers_only() {
    use foreman::worker::outputs::try_home;
    let root = store_common::temp_dir("outputs-try-home");
    let lines = root.join("lines");
    std::fs::create_dir_all(&lines).unwrap();
    let name = format!(".foreman-try-{}", std::process::id());
    let staging = root.join(".foreman-staging");
    std::fs::create_dir_all(&staging).unwrap();
    for left in [lines.join(&name), staging.join(&name)] {
        std::fs::write(&left, "上次中斷").unwrap();
    }
    std::fs::write(lines.join("C5-報告.md"), "別的").unwrap();
    try_home(&root).unwrap();
    assert_eq!(listing(&lines), ["C5-報告.md"]);
    assert!(listing(&staging).is_empty());
}
