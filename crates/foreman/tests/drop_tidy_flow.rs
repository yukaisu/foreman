//! 派放棄後收尾的那一層（`worker::watch` 的 `tidy_round`）：工作放棄後下一輪起收尾工人、收它交回的結果、
//! 做太久收掉、沒交結果就不在了隔一段時間再派、資料夾不是這件的不動、沒有要收的不起工人。
//!
//! 邊界：
//! - 假的：系統（`Sys`，記下被叫了什麼，由測試決定哪些單位算活著）、時間（`FakeClock`，寫入與巡查讀同一個值）、
//!   收尾工人（測試自己寫結果檔、從活著的名單拿掉它）。
//! - 真的：資料檔（暫存資料夾裡開、起寫入的執行緒）、`Watcher` 本身；AI 的資料夾、歸屬記號、收尾資料夾都是真的檔。
//!   不經巡查（`Engine`），直接叫 `Watcher::tick`、時間自己給；工作的放棄、去處由測試直接寫資料檔。
//!
//! 保護不到：收尾程式本身關 PR、推分支、刪資料夾（tests/drop_tidy.rs）；放棄那一筆同時排進收尾（tests/store_drop.rs）；
//! 放棄還沒進磁碟就派收尾（tests/power_loss.rs）；真的經過系統起與收（tests/worker_service.rs）。
#![allow(clippy::unwrap_used, clippy::expect_used)]

mod engine_common;
mod store_common;

use engine_common::{AI1, FakeClock, at, started};
use foreman::engine::program::message::{
    self as program_message, ORDER_FILE, ProgramFinish, ProgramOrder, ProgramOutcome,
};
use foreman::engine::program::workspace::tidy;
use foreman::store::read::Reader;
use foreman::store::writer::{Handle, Writer};
use foreman::store::{Actor, By, JobId, Millis, ProcId, Project, Read, Tidy, TidyState};
use foreman::worker::service::{ServiceError, Services, Started, WorkerCommand};
use foreman::worker::watch::{Config, Watcher, tidy_dir};
use foreman::workspace::Places;
use foreman_core::table::Value;
use rusqlite::Connection;
use std::cell::RefCell;
use std::collections::{BTreeMap, BTreeSet};
use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::time::Duration;
use store_common::{drop_job, temp_dir};

const SEC: Millis = 1_000;

/// 假的系統：活著的名單由測試擺，起的單位當場加進名單。
#[derive(Default)]
struct World {
    alive: BTreeSet<String>,
    starts: Vec<String>,
    commands: Vec<Vec<OsString>>,
    stops: Vec<String>,
    kills: Vec<String>,
}

#[derive(Clone, Default)]
struct Sys(Rc<RefCell<World>>);

impl Sys {
    fn w(&self) -> std::cell::RefMut<'_, World> {
        self.0.borrow_mut()
    }
}

impl Services for Sys {
    fn start(&self, unit: &str, cmd: &WorkerCommand) -> Result<Started, ServiceError> {
        let mut w = self.w();
        if w.alive.contains(unit) {
            return Ok(Started::AlreadyThere);
        }
        w.starts.push(unit.to_string());
        w.commands.push(cmd.argv.clone());
        w.alive.insert(unit.to_string());
        Ok(Started::Started)
    }

    fn stop(&self, unit: &str) -> Result<(), ServiceError> {
        self.w().stops.push(unit.to_string());
        Ok(())
    }

    fn kill(&self, unit: &str) -> Result<(), ServiceError> {
        self.w().kills.push(unit.to_string());
        Ok(())
    }

    fn alive(&self, prefix: &str) -> Result<Vec<String>, ServiceError> {
        Ok(self
            .w()
            .alive
            .iter()
            .filter(|u| u.starts_with(prefix))
            .cloned()
            .collect())
    }

    fn procs(&self, _prefix: &str) -> Result<BTreeMap<String, ProcId>, ServiceError> {
        Ok(BTreeMap::new())
    }
}

/// 一份資料檔、假的系統、看著工人的。時間從 `at(0)` 起，`tick` 每次往後一秒。
struct Rig {
    db: PathBuf,
    runs: PathBuf,
    proc: PathBuf,
    _writer: Writer,
    h: Handle,
    clock: FakeClock,
    sys: Sys,
    watcher: Watcher<Sys>,
    t: Millis,
}

fn rig(name: &str) -> Rig {
    let dir = temp_dir(&format!("tidy-flow-{name}"));
    let (db, runs) = (dir.join("foreman.db"), dir.join("runs"));
    std::fs::create_dir_all(&runs).unwrap();
    let clock = FakeClock::new(at(0));
    let writer = Writer::open(&db, clock.clock()).unwrap();
    let h = writer.handle();
    let sys = Sys::default();
    let mut config = Config::new(
        runs.clone(),
        runs.with_file_name("work"),
        vec!["/opt/foreman".into(), "worker".into()],
        vec!["/opt/foreman".to_string(), "fake-ai".to_string()],
    );
    // 假的 `/proc`：預設空的（沒有程式在資料夾裡），測試放捷徑扮有程式在用。
    let proc = dir.join("proc");
    std::fs::create_dir_all(&proc).unwrap();
    config.tidy_proc = proc.clone();
    let watcher = Watcher::new(h.clone(), Reader::open(&db).unwrap(), sys.clone(), config).unwrap();
    Rig {
        db,
        runs,
        proc,
        _writer: writer,
        h,
        clock,
        sys,
        watcher,
        t: at(0),
    }
}

impl Rig {
    /// 時間往後一秒再巡一輪。
    fn tick(&mut self) {
        self.tick_after(SEC);
    }

    /// 巡 `n` 輪（每輪一秒）。
    fn ticks(&mut self, n: usize) {
        for _ in 0..n {
            self.tick();
        }
    }

    fn tick_after(&mut self, gap: Millis) {
        self.t += gap;
        self.clock.set(self.t);
        self.watcher.tick(self.t);
    }

    /// 登記專案 `foreman`（`started` 開的工作都在這個專案底下），派工單才組得出專案那段。
    fn register(&self) {
        let p = Project {
            name: "foreman".to_string(),
            path: "/srv/repo".to_string(),
            remote: Some("https://github.com/someone/repo.git".to_string()),
            branch: "main".to_string(),
            checks: None,
            pick: None,
            ui_paths: None,
            lessons: None,
            pr_title: None,
            keep_running: None,
            only_you: None,
            merge_behind: false,
        };
        self.h.set_project(p, By::Program).unwrap();
    }

    /// 開一件在跑的工作（還沒起工人），登記專案。
    fn open(&self) -> JobId {
        self.register();
        self.h.open_job(started(AI1, "收尾那件")).unwrap()
    }

    fn drop_it(&self, job: JobId) {
        drop_job(&self.h, job, "不做了", Actor::Program).unwrap();
    }

    fn places(&self) -> Places {
        Places::beside_work(&self.runs.with_file_name("work"))
    }

    fn created_at(&self, job: JobId) -> Millis {
        Connection::open(&self.db)
            .unwrap()
            .query_row("SELECT created_at FROM jobs WHERE id = ?1", [job], |r| {
                r.get(0)
            })
            .unwrap()
    }

    /// 放一份 AI 的資料夾（裡面一個檔）與歸屬記號；`created_at` 給資料檔的就是這件的，給別的就是舊工作留下的。
    fn give_folder(&self, job: JobId, created_at: Millis) {
        let places = self.places();
        let ai = places.ai(job);
        std::fs::create_dir_all(&ai).unwrap();
        std::fs::write(ai.join("a.txt"), "改到一半").unwrap();
        std::fs::write(
            places.work.join(format!("j{job}.owner")),
            format!(r#"{{"format":1,"created_at":{created_at}}}"#),
        )
        .unwrap();
    }

    /// 這件工作一張開著的 PR（資料檔裡那一列，直接寫）。
    fn give_pr(&self, job: JobId) {
        Connection::open(&self.db)
            .unwrap()
            .execute(
                "INSERT INTO prs (job_id, number, url, head, state, updated_at) \
                 VALUES (?1, 7, 'https://github.com/someone/repo/pull/7', 'abc123', 'checking', ?2)",
                rusqlite::params![job, self.t],
            )
            .unwrap();
    }

    fn pr_state(&self, job: JobId) -> String {
        Connection::open(&self.db)
            .unwrap()
            .query_row("SELECT state FROM prs WHERE job_id = ?1", [job], |r| {
                r.get(0)
            })
            .unwrap()
    }

    fn tidy(&self, job: JobId) -> Tidy {
        Reader::open(&self.db)
            .unwrap()
            .tidy(job)
            .unwrap()
            .unwrap_or_else(|| panic!("工作 {job} 沒排進收尾"))
    }

    fn state(&self, job: JobId) -> TidyState {
        self.tidy(job).state
    }

    fn dir(&self, job: JobId) -> PathBuf {
        tidy_dir(&self.runs, job)
    }

    fn unit(&self, job: JobId) -> String {
        self.watcher.names().tidy_unit(job)
    }

    fn order(&self, job: JobId) -> ProgramOrder {
        program_message::read_order(&self.dir(job))
            .unwrap()
            .unwrap_or_else(|| panic!("工作 {job} 沒有收尾的派工單"))
    }

    fn starts(&self) -> Vec<String> {
        self.sys.w().starts.clone()
    }

    fn stops(&self) -> Vec<String> {
        self.sys.w().stops.clone()
    }

    fn die(&self, unit: &str) {
        self.sys.w().alive.remove(unit);
    }

    /// 扮收尾工人交結果：`state`、`detail`，有給 `pr` 就帶 PR 結局。
    fn finish(&self, job: JobId, state: &str, detail: &str, pr: Option<&str>) {
        let mut facts = BTreeMap::new();
        facts.insert(tidy::STATE.to_string(), Value::Str(state.to_string()));
        facts.insert(tidy::DETAIL.to_string(), Value::Str(detail.to_string()));
        if let Some(pr) = pr {
            facts.insert(tidy::PR.to_string(), Value::Str(pr.to_string()));
        }
        let dir = self.dir(job);
        std::fs::create_dir_all(&dir).unwrap();
        program_message::write_finish(
            &dir,
            &ProgramFinish {
                format: program_message::FORMAT,
                run: 0,
                outcome: ProgramOutcome::Passed { facts, pr: None },
                report: None,
                checks: None,
                probe: None,
                ci: None,
                changed: None,
                compared: false,
                judged: None,
            },
        )
        .unwrap();
    }

    /// 扮收尾工人交 `todo`（存好了、等著刪）：`saved` 是第一段存好的那句，第二段看到有程式在用時不帶。
    fn finish_todo(&self, job: JobId, detail: &str, saved: Option<&str>) {
        self.finish(job, "todo", detail, None);
        let Some(saved) = saved else { return };
        let dir = self.dir(job);
        let mut f = program_message::read_finish(&dir).unwrap().unwrap();
        if let ProgramOutcome::Passed { facts, .. } = &mut f.outcome {
            facts.insert(tidy::SAVED.to_string(), Value::Str(saved.to_string()));
        }
        program_message::write_finish(&dir, &f).unwrap();
    }

    fn result_file(&self, job: JobId) -> PathBuf {
        self.dir(job).join(program_message::RESULT_FILE)
    }
}

fn ms(d: Duration) -> Millis {
    Millis::try_from(d.as_millis()).unwrap()
}

/// 放棄後下一輪起收尾工人：起的是 `foreman program <收尾資料夾>`、派工單寫在收尾資料夾、資料檔記 `running`；
/// 派工單帶專案、兩份資料夾與資料檔裡的 PR。工人交「收完」、離開名單後下一輪照抄記 `done`、PR 同一筆改成 closed、刪結果檔。
#[test]
fn dropped_job_gets_a_tidy_worker_and_its_result_is_recorded() {
    let mut r = rig("done");
    let job = r.open();
    r.give_folder(job, r.created_at(job));
    r.give_pr(job);
    r.drop_it(job);
    assert_eq!(r.state(job), TidyState::Todo);
    r.tick();
    assert_eq!(r.starts(), vec![r.unit(job)]);
    let cmd = r.sys.w().commands[0].clone();
    assert_eq!(
        cmd,
        vec![
            OsString::from("/opt/foreman"),
            "program".into(),
            r.dir(job).into_os_string()
        ]
    );
    let o = r.order(job);
    assert_eq!((o.job, o.action.as_str()), (job, tidy::ACTION));
    let ws = o.workspace.expect("收尾的派工單要帶專案與資料夾");
    assert_eq!(ws.project.name, "foreman");
    assert_eq!(ws.title, "收尾那件");
    assert_eq!(
        (ws.ai, ws.control),
        (r.places().ai(job), r.places().control(job))
    );
    let gh = ws.github.expect("有 PR 時帶 GitHub 那段");
    assert_eq!(gh.pr.map(|p| p.number), Some(7));
    assert_eq!(r.state(job), TidyState::Running);

    // 收尾工人做完：交結果、離開名單。
    r.finish(job, "done", "關了 PR、刪了兩份資料夾", Some("closed"));
    let unit = r.unit(job);
    r.die(&unit);
    r.tick();
    let t = r.tidy(job);
    assert_eq!(
        (t.state, t.detail.as_deref()),
        (TidyState::Done, Some("關了 PR、刪了兩份資料夾"))
    );
    assert_eq!(r.pr_state(job), "closed", "PR 結局要跟收尾那一列同一筆寫");
    assert!(!r.result_file(job).exists(), "收下的結果檔要刪掉");
    r.ticks(3);
    assert_eq!(r.starts().len(), 1, "收完了不再派");
}

/// 工作不再是放棄的（直接改資料檔模擬之後的「放棄後復原」）：記 `skipped`；收尾工人還活著就請它收，還沒派的不派。
#[test]
fn job_no_longer_dropped_is_skipped_and_its_tidy_worker_stopped() {
    let mut r = rig("skipped");
    let running = r.open();
    r.give_folder(running, r.created_at(running));
    let waiting = r.h.open_job(started(AI1, "還沒派")).unwrap();
    r.give_folder(waiting, r.created_at(waiting));
    r.drop_it(running);
    r.tick();
    assert_eq!(r.state(running), TidyState::Running);
    r.drop_it(waiting);
    for job in [running, waiting] {
        undrop(&r.db, job);
    }
    r.tick();
    assert_eq!(r.state(running), TidyState::Skipped);
    assert_eq!(r.state(waiting), TidyState::Skipped);
    assert_eq!(r.starts(), vec![r.unit(running)], "不是放棄的就不派");
    assert!(r.stops().contains(&r.unit(running)), "還在收的要請它收");
}

/// 把放棄的工作改回「之後」：去處、原因、狀態一起改，不然 003、007 的觸發器擋。
fn undrop(db: &Path, job: JobId) {
    Connection::open(db)
        .unwrap()
        .execute(
            "UPDATE jobs SET place = 'later', started = 0, dropped_reason = NULL, merged_into = NULL, \
             state = json_set(state, '$.status', json('{\"kind\":\"ready\"}')), version = version + 1 \
             WHERE id = ?1",
            [job],
        )
        .unwrap();
}

/// 收尾資料夾裡留著上一次的「收完」結果（還沒派時）：不當成這次收完，派之前清掉、照樣起工人，等新的結果。
#[test]
fn an_old_done_result_left_in_the_folder_is_not_taken() {
    let mut r = rig("old-result");
    let job = r.open();
    r.give_folder(job, r.created_at(job));
    r.drop_it(job);
    r.finish(job, "done", "上一次的", None);
    r.tick();
    assert_eq!(r.starts(), vec![r.unit(job)]);
    assert!(!r.result_file(job).exists(), "派之前要清掉舊的結果");
    assert!(r.dir(job).join(ORDER_FILE).exists());
    r.tick();
    assert_eq!(r.state(job), TidyState::Running, "還在等這次的結果");
    assert_eq!(r.tidy(job).detail, None);
}

/// 收尾工人做超過 `tidy_limit`：請系統收掉、記 `retry`。
#[test]
fn tidy_worker_running_past_the_limit_is_stopped_and_retried() {
    let mut r = rig("limit");
    let limit = ms(r.watcher.config().tidy_limit);
    let job = r.open();
    r.give_folder(job, r.created_at(job));
    r.drop_it(job);
    r.tick();
    let unit = r.unit(job);
    r.tick_after(limit - 2 * SEC);
    assert!(r.stops().is_empty(), "還沒到時限不收");
    assert_eq!(r.state(job), TidyState::Running);
    r.tick_after(2 * SEC);
    assert_eq!(r.stops(), vec![unit], "滿時限請收一次");
    let t = r.tidy(job);
    assert_eq!(t.state, TidyState::Retry);
    assert!(t.detail.unwrap().contains("沒做完"));
}

/// 收尾工人沒交結果就不在了：記 `retry`；`tidy_retry` 之內不重派，過了才重派。
#[test]
fn tidy_worker_gone_without_result_is_retried_after_the_wait() {
    let mut r = rig("gone");
    let wait = ms(r.watcher.config().tidy_retry);
    let job = r.open();
    r.give_folder(job, r.created_at(job));
    r.drop_it(job);
    r.tick();
    let unit = r.unit(job);
    r.die(&unit);
    r.tick();
    let t = r.tidy(job);
    assert_eq!(t.state, TidyState::Retry);
    assert!(
        t.detail.unwrap().contains("沒交結果就不在了"),
        "{:?}",
        r.tidy(job)
    );
    r.tick_after(wait - 2 * SEC);
    assert_eq!(r.starts().len(), 1, "隔不到 tidy_retry 不重派");
    assert_eq!(r.state(job), TidyState::Retry);
    r.tick_after(2 * SEC);
    assert_eq!(r.starts(), vec![unit.clone(), unit], "過了 tidy_retry 重派");
    assert_eq!(r.state(job), TidyState::Running);
}

/// 歸屬記號是舊工作的（資料檔重建、編號從頭算）：不派、AI 資料夾與改名留著的舊份都不動，記 `done`。
#[test]
fn folders_owned_by_an_older_job_are_left_alone() {
    let mut r = rig("owner");
    let job = r.open();
    r.give_folder(job, r.created_at(job) - 123);
    let kept = r.places().work.join(format!("j{job}.kept-1"));
    std::fs::create_dir_all(&kept).unwrap();
    r.drop_it(job);
    r.tick();
    assert!(r.starts().is_empty(), "不是這件的不派收尾");
    assert!(r.places().ai(job).join("a.txt").exists());
    assert!(kept.exists());
    let t = r.tidy(job);
    assert_eq!(t.state, TidyState::Done);
    assert!(t.detail.unwrap().contains("不是這件工作的"));
}

/// 存的狀態讀不出來的工作：派工單只靠 `jobs` 表直接存的欄位組，照樣派得出收尾。
#[test]
fn a_dropped_job_whose_state_cannot_be_read_still_gets_tidied() {
    let mut r = rig("unreadable");
    let job = r.open();
    r.give_folder(job, r.created_at(job));
    r.drop_it(job);
    // 去處、狀態的種類照舊（觸發器要放棄的狀態是取消），少一個非有不可的欄位就讀不出來。
    Connection::open(&r.db)
        .unwrap()
        .execute(
            "UPDATE jobs SET state = json_remove(state, '$.last_run'), version = version + 1 WHERE id = ?1",
            [job],
        )
        .unwrap();
    assert!(
        matches!(
            Reader::open(&r.db).unwrap().job(job).unwrap(),
            Some(Read::Unreadable(_))
        ),
        "這件應該讀不出來"
    );
    r.tick();
    assert_eq!(r.starts(), vec![r.unit(job)]);
    let ws = r.order(job).workspace.expect("要帶專案與資料夾");
    assert_eq!(
        (ws.project.name.as_str(), ws.title.as_str()),
        ("foreman", "收尾那件")
    );
    assert_eq!(r.state(job), TidyState::Running);
}

/// 還在收的收尾工人不被當成沒人管的單位收掉；這件工作的 AI 工人還活著時先等，不起收尾工人。
#[test]
fn running_tidy_worker_is_not_reaped_and_waits_for_the_ai_worker() {
    let mut r = rig("reap");
    let job = r.open();
    r.give_folder(job, r.created_at(job));
    let ai = r.watcher.names().unit(job, 1);
    r.sys.w().alive.insert(ai.clone());
    r.drop_it(job);
    r.ticks(3);
    assert!(r.starts().is_empty(), "AI 工人還活著不起收尾工人");
    assert_eq!(r.state(job), TidyState::Todo);
    r.die(&ai);
    r.tick();
    let unit = r.unit(job);
    assert_eq!(r.starts(), vec![unit.clone()]);
    r.ticks(3);
    assert!(
        !r.stops().contains(&unit),
        "還在收的收尾工人被當成沒人管收掉：{:?}",
        r.stops()
    );
    assert_eq!(r.state(job), TidyState::Running);
}

/// 兩份資料夾、舊份、暫存處都不在，也沒有 PR：不起工人，直接記收完。
#[test]
fn nothing_left_is_done_without_a_worker() {
    let mut r = rig("nothing");
    let job = r.open();
    r.drop_it(job);
    r.tick();
    assert!(r.starts().is_empty());
    let t = r.tidy(job);
    assert_eq!(
        (t.state, t.detail.as_deref()),
        (TidyState::Done, Some("沒有要收的"))
    );
}

/// 專案沒登記、也沒開過分支與 PR（討論、量測、寫文件）：只剩 AI 自己的資料夾要刪，用不到 repo 在哪，當場派收尾。
#[test]
fn an_unregistered_project_without_a_branch_is_tidied_at_once() {
    let mut r = rig("unregistered-bare");
    let job = r.open();
    r.give_folder(job, r.created_at(job));
    r.drop_it(job);
    Connection::open(&r.db)
        .unwrap()
        .execute("DELETE FROM projects WHERE name = 'foreman'", [])
        .unwrap();
    r.tick();
    assert_eq!(r.starts(), vec![r.unit(job)]);
    assert_eq!(r.state(job), TidyState::Running);
}

/// 開過分支的（有控制程式那份）：專案取消登記了，收尾的派工單組不出來：記 `retry`（說要先登記），不卡死；
/// 登記回來、過了 `tidy_retry` 照常派。
#[test]
fn an_unregistered_project_waits_for_registration_instead_of_getting_stuck() {
    let mut r = rig("unregistered");
    let wait = ms(r.watcher.config().tidy_retry);
    let job = r.open();
    r.give_folder(job, r.created_at(job));
    std::fs::create_dir_all(r.places().control(job)).unwrap();
    r.drop_it(job);
    Connection::open(&r.db)
        .unwrap()
        .execute("DELETE FROM projects WHERE name = 'foreman'", [])
        .unwrap();
    r.tick();
    assert!(r.starts().is_empty(), "派工單組不出來不起工人");
    let t = r.tidy(job);
    assert_eq!(t.state, TidyState::Retry, "{t:?}");
    assert!(
        t.detail
            .as_deref()
            .is_some_and(|d| d.starts_with("專案 foreman 沒登記 repo 在哪，收不了")),
        "{t:?}"
    );
    r.register();
    r.tick_after(wait);
    assert_eq!(r.starts(), vec![r.unit(job)]);
    assert_eq!(r.state(job), TidyState::Running);
}

/// 專案登記著、只是這裡不准動它：原因照實寫，不說成沒登記。
#[test]
fn a_project_not_allowed_here_says_so_instead_of_unregistered() {
    let mut r = rig("not-allowed");
    let mut config = Config::new(
        r.runs.clone(),
        r.runs.with_file_name("work"),
        vec![],
        vec![],
    );
    config.stage = true;
    let reader = Reader::open(&r.db).unwrap();
    r.watcher = Watcher::new(r.h.clone(), reader, r.sys.clone(), config).unwrap();
    let job = r.open();
    r.give_folder(job, r.created_at(job));
    r.drop_it(job);
    r.tick();
    assert!(r.starts().is_empty());
    let t = r.tidy(job);
    assert_eq!(t.state, TidyState::Retry, "{t:?}");
    assert!(t.detail.unwrap().contains("只准動練習專案"));
}

/// 網頁頁頂那幾則的原文。
fn health(r: &Rig) -> Vec<String> {
    let home = foreman::web::data::home(&Reader::open(&r.db).unwrap(), r.t).unwrap();
    home["health"]
        .as_array()
        .unwrap()
        .iter()
        .map(|h| h["raw"].as_str().unwrap().to_string())
        .collect()
}

/// 收尾連不上、一直重試：每記一次 `retry` 次數加一、第一次的時間不動、下次的時間是記的那刻加 `tidy_retry`；
/// 網頁頁頂一件一則（從幾點起、試了幾次、下次幾點、收尾程式那句原文），重派途中那則照樣留著、改寫「正在試第 N 次」；
/// 收好了歸零、那則消失。每次變動都發整頁的通知。拿掉 `tidy_write` 歸零那段或頁頂那段這支會紅。
#[test]
fn a_failing_tidy_shows_on_top_with_its_count_until_it_is_done() {
    let mut r = rig("failing");
    let wait = ms(r.watcher.config().tidy_retry);
    let job = r.open();
    r.give_folder(job, r.created_at(job));
    r.drop_it(job);
    let changes = r.h.subscribe().unwrap();
    r.tick();
    assert_eq!(r.state(job), TidyState::Running);
    assert_eq!(r.tidy(job).tries, 0);
    assert!(health(&r).is_empty(), "{:?}", health(&r));
    let pages = |c: &std::sync::mpsc::Receiver<foreman::store::Changed>| {
        c.try_iter()
            .filter(|x| *x == foreman::store::Changed::Page)
            .count()
    };
    assert_eq!(pages(&changes), 0, "第一次派不算重試，不發整頁通知");
    let unit = r.unit(job);
    let said = "連不上，5 分鐘後再試：gh: error connecting to api.github.com";

    // 第一次連不上。
    r.finish(job, "retry", said, None);
    r.die(&unit);
    r.tick();
    let first = r.t;
    let t = r.tidy(job);
    assert_eq!(
        (t.state, t.tries, t.failing_since, t.next_at),
        (TidyState::Retry, 1, Some(first), Some(first + wait))
    );
    assert_eq!(pages(&changes), 1);
    let line = |h: &[String]| {
        h.iter()
            .find(|x| x.starts_with(&format!("已放棄的工作 #{job}「收尾那件」尚未完成收尾")))
            .cloned()
    };
    assert_eq!(
        line(&health(&r)),
        Some(format!(
            "已放棄的工作 #{job}「收尾那件」尚未完成收尾（自 {} 起已重試 1 次，下次 {}）：{said}",
            foreman::taipei::clock(r.t, first),
            foreman::taipei::clock(r.t, first + wait)
        ))
    );

    // 時間到重派：那則還在，括號寫正在進行第 2 次嘗試。
    r.tick_after(wait);
    assert_eq!(r.state(job), TidyState::Running);
    assert_eq!(r.tidy(job).tries, 1, "重派不動次數");
    assert_eq!(
        line(&health(&r)),
        Some(format!(
            "已放棄的工作 #{job}「收尾那件」尚未完成收尾（自 {} 起已重試 1 次，正在進行第 2 次嘗試）：{said}",
            foreman::taipei::clock(r.t, first)
        ))
    );
    assert_eq!(pages(&changes), 1, "重派那一下也通知");

    // 第二次連不上：次數 2，從幾點起照舊。
    r.finish(job, "retry", said, None);
    r.die(&unit);
    r.tick();
    let t = r.tidy(job);
    assert_eq!(
        (t.tries, t.failing_since, t.next_at),
        (2, Some(first), Some(r.t + wait))
    );
    assert!(line(&health(&r)).unwrap().contains("已重試 2 次"));
    assert_eq!(pages(&changes), 1);

    // 收好了：歸零、那則消失。
    r.tick_after(wait);
    r.finish(job, "done", "關了 PR、刪了兩份資料夾", None);
    r.die(&unit);
    r.tick();
    let t = r.tidy(job);
    assert_eq!(
        (t.state, t.tries, t.failing_since, t.next_at),
        (TidyState::Done, 0, None, None)
    );
    assert_eq!(line(&health(&r)), None, "{:?}", health(&r));
    assert!(pages(&changes) >= 1, "收好也通知");
}

/// 重試那串還沒收好時，工作被移出放棄、又再放棄一次：重新排進收尾那筆（`store/apply.rs`）把次數那三欄歸零，
/// 頁頂不會接著舊的次數寫。拿掉 `apply.rs` 那句的歸零這支會紅。
#[test]
fn dropping_again_starts_the_count_over() {
    let mut r = rig("again");
    let job = r.open();
    r.give_folder(job, r.created_at(job));
    r.drop_it(job);
    r.tick();
    let unit = r.unit(job);
    r.die(&unit);
    r.tick();
    assert_eq!(r.tidy(job).tries, 1);
    // 移出放棄（直接寫資料檔，照 `undrop` 但停在第一格，放棄那一筆才讀得回這件）。
    Connection::open(&r.db)
        .unwrap()
        .execute(
            "UPDATE jobs SET place = 'later', started = 0, dropped_reason = NULL, \
             state = json_set(state, '$.status', json('{\"kind\":\"ready\",\"step\":0}')), version = version + 1 \
             WHERE id = ?1",
            [job],
        )
        .unwrap();
    r.drop_it(job);
    let t = r.tidy(job);
    assert_eq!(
        (t.state, t.tries, t.failing_since, t.next_at),
        (TidyState::Todo, 0, None, None)
    );
    assert!(health(&r).is_empty(), "{:?}", health(&r));
}

/// 記 `retry` 的另外三種情況（收尾工人死了沒結果、做太久被收掉、派工單組不出來）都填下次派的時間：記的那刻加 `tidy_retry`。
/// 收尾程式自己回「再試」那種在上一支。拿掉 `tidy_row` 填 `next_at` 那行這支會紅。
#[test]
fn every_way_of_recording_a_retry_fills_the_next_time() {
    // 死了沒交結果。
    let mut r = rig("next-gone");
    let wait = ms(r.watcher.config().tidy_retry);
    let job = r.open();
    r.give_folder(job, r.created_at(job));
    r.drop_it(job);
    r.tick();
    let unit = r.unit(job);
    r.die(&unit);
    r.tick();
    let t = r.tidy(job);
    assert_eq!(
        (t.state, t.next_at, t.tries),
        (TidyState::Retry, Some(r.t + wait), 1)
    );

    // 做太久被收掉。
    let mut r = rig("next-limit");
    let limit = ms(r.watcher.config().tidy_limit);
    let job = r.open();
    r.give_folder(job, r.created_at(job));
    r.drop_it(job);
    r.tick();
    r.tick_after(limit);
    let t = r.tidy(job);
    assert_eq!(
        (t.state, t.next_at, t.tries),
        (TidyState::Retry, Some(r.t + wait), 1)
    );

    // 派工單組不出來（專案沒登記）。
    let mut r = rig("next-order");
    let job = r.open();
    r.give_folder(job, r.created_at(job));
    std::fs::create_dir_all(r.places().control(job)).unwrap();
    r.drop_it(job);
    Connection::open(&r.db)
        .unwrap()
        .execute("DELETE FROM projects WHERE name = 'foreman'", [])
        .unwrap();
    r.tick();
    let t = r.tidy(job);
    assert_eq!(
        (t.state, t.next_at, t.tries),
        (TidyState::Retry, Some(r.t + wait), 1)
    );
    assert_eq!(health(&r).len(), 1, "{:?}", health(&r));
}

/// AI 的資料夾是捷徑：收尾交「再試」，拿掉捷徑、搬回原本的之後，下一次派出去自己收完（派工單照巡查寫的那張真的跑）。
#[test]
fn a_linked_folder_is_retried_and_finishes_once_the_link_is_gone() {
    let mut r = rig("link");
    let wait = ms(r.watcher.config().tidy_retry);
    let job = r.open();
    r.give_folder(job, r.created_at(job));
    let ai = r.places().ai(job);
    let away = ai.with_file_name("away");
    std::fs::rename(&ai, &away).unwrap();
    std::os::unix::fs::symlink(&away, &ai).unwrap();
    r.drop_it(job);
    // 照巡查寫的派工單跑收尾程式，把它交的寫進結果檔、工人離開。這件沒有 PR，GitHub 那段拿掉。
    let work = |r: &mut Rig| {
        let mut o = r.order(job);
        o.workspace.as_mut().unwrap().github = None;
        let ProgramOutcome::Passed { facts, .. } = tidy::run(&o, &mut |_| Ok(())).unwrap() else {
            panic!("收尾一律交「過」");
        };
        let text = |k: &str| match &facts[k] {
            Value::Str(s) => s.clone(),
            other => panic!("{k} 該是字串：{other:?}"),
        };
        match facts.get(tidy::SAVED) {
            Some(_) => r.finish_todo(job, &text(tidy::DETAIL), Some(&text(tidy::SAVED))),
            None => r.finish(job, &text(tidy::STATE), &text(tidy::DETAIL), None),
        }
        let unit = r.unit(job);
        r.die(&unit);
        r.tick();
    };
    r.tick();
    work(&mut r);
    let t = r.tidy(job);
    assert_eq!(t.state, TidyState::Retry);
    assert!(t.detail.unwrap().contains("變成捷徑了"));
    assert!(away.join("a.txt").exists());

    std::fs::remove_file(&ai).unwrap();
    std::fs::rename(&away, &ai).unwrap();
    r.tick_after(wait);
    assert_eq!(r.starts().len(), 2, "過了間隔要自己再派");
    work(&mut r);
    assert_eq!(r.state(job), TidyState::Todo, "存好了，等一天");
    assert!(ai.exists());
    r.tick_after(ms(r.watcher.config().tidy_keep));
    assert_eq!(r.starts().len(), 3, "滿一天派第二段");
    work(&mut r);
    assert_eq!(r.state(job), TidyState::Done);
    assert!(!ai.exists());
}

/// 兩份資料夾都不在、紀錄寫 PR 已合併：放得掉就表示 GitHub 上可能還開著，照樣派去問一次；記著已關掉的才不用派。
#[test]
fn a_record_that_says_merged_still_gets_a_tidy_worker() {
    for (state, starts) in [("merged", 1), ("closed", 0)] {
        let mut r = rig(&format!("claimed-{state}"));
        let job = r.open();
        r.give_pr(job);
        Connection::open(&r.db)
            .unwrap()
            .execute(
                "UPDATE prs SET state = ?1 WHERE job_id = ?2",
                rusqlite::params![state, job],
            )
            .unwrap();
        r.drop_it(job);
        r.tick();
        assert_eq!(r.starts().len(), starts, "{state}");
    }
}

/// 兩份都不在、AI 那份的位置只剩一個指到不在的地方的捷徑：還有東西要收，照樣派。
#[test]
fn a_dangling_link_left_behind_still_gets_a_tidy_worker() {
    let mut r = rig("dangling");
    let job = r.open();
    let ai = r.places().ai(job);
    std::fs::create_dir_all(ai.parent().unwrap()).unwrap();
    std::os::unix::fs::symlink(ai.with_file_name("nowhere"), &ai).unwrap();
    r.drop_it(job);
    r.tick();
    assert_eq!(r.starts().len(), 1);
}

// ───── 放棄後留一天：存好之後等 `tidy_keep` 才派第二段 ─────

const SAVED: &str = "已關掉 PR #7；還沒推的 2 個提交推到分支 foreman/1217-1（c4d5e6f），要找回就 git fetch origin foreman/1217-1";

/// 放棄、派第一段、工人交回存好了：回這時的時間（`delete_at` 從這一刻起算）。
fn saved_rig(r: &mut Rig) -> (JobId, Millis) {
    let job = r.open();
    r.give_folder(job, r.created_at(job));
    r.drop_it(job);
    r.tick();
    assert_eq!(r.starts().len(), 1);
    r.finish_todo(job, "", Some(SAVED));
    let unit = r.unit(job);
    r.die(&unit);
    r.tick();
    (job, r.t)
}

/// 第一段的派工單帶存好的檔放哪、這次放棄的時間、不刪；工人交回存好了 → 記 `todo`、那句、幾點刪（現在加 `tidy_keep`）。
/// 差 1 毫秒不派，滿了才派第二段（派工單 `delete` 打開），資料夾一直都在。
#[test]
fn saved_work_waits_a_day_to_the_millisecond_then_comes_back_to_delete() {
    let mut r = rig("keep-day");
    let keep = ms(r.watcher.config().tidy_keep);
    assert_eq!(keep, ms(tidy::KEEP), "預設一天");
    let job = r.open();
    r.give_folder(job, r.created_at(job));
    r.drop_it(job);
    r.tick();
    let o = r.order(job);
    let d = o
        .workspace
        .unwrap()
        .dropped
        .expect("收尾的派工單要帶 dropped");
    assert!(!d.delete, "第一段不刪");
    assert_eq!(d.since, r.tidy(job).since);
    assert_eq!(
        d.keep,
        r.places()
            .dropped()
            .join(format!("j{job}-{}", r.created_at(job)))
    );
    r.finish_todo(job, "", Some(SAVED));
    let unit = r.unit(job);
    r.die(&unit);
    r.tick();
    let saved_at = r.t;
    let t = r.tidy(job);
    assert_eq!(
        (t.state, t.saved.as_deref(), t.delete_at, t.tries),
        (TidyState::Todo, Some(SAVED), Some(saved_at + keep), 0)
    );
    r.tick_after(keep - 1);
    assert_eq!(r.starts().len(), 1, "差 1 毫秒不派");
    assert_eq!(r.state(job), TidyState::Todo);
    r.tick_after(1);
    assert_eq!(r.starts().len(), 2, "滿一天派第二段");
    assert_eq!(r.state(job), TidyState::Running);
    assert!(r.order(job).workspace.unwrap().dropped.unwrap().delete);
    assert!(r.places().ai(job).exists(), "派之前資料夾都在");
}

/// 第二段的工人看到有程式在資料夾裡、交回沒帶存好那句的 `todo`：那句照抄、幾點刪往後 `tidy_retry`。
#[test]
fn a_delete_worker_that_saw_programs_running_comes_back_later() {
    let mut r = rig("keep-busy-worker");
    let (keep, wait) = (
        ms(r.watcher.config().tidy_keep),
        ms(r.watcher.config().tidy_retry),
    );
    let (job, _) = saved_rig(&mut r);
    r.tick_after(keep);
    assert_eq!(r.starts().len(), 2);
    r.finish_todo(job, tidy::BUSY, None);
    let unit = r.unit(job);
    r.die(&unit);
    r.tick();
    let t = r.tidy(job);
    assert_eq!(
        (
            t.state,
            t.saved.as_deref(),
            t.delete_at,
            t.detail.as_deref()
        ),
        (
            TidyState::Todo,
            Some(SAVED),
            Some(r.t + wait),
            Some(tidy::BUSY)
        )
    );
}

/// 到期時有程式待在資料夾裡（看 `/proc`）：不派、幾點刪往後 `tidy_retry` 寫回資料檔，之後幾輪不再看 `/proc`；
/// 時間到了、程式走了才派。`/proc` 列不出來也當成有程式在用。
#[test]
fn programs_in_the_folder_push_the_delete_back_without_scanning_every_tick() {
    let mut r = rig("keep-busy-proc");
    let (keep, wait) = (
        ms(r.watcher.config().tidy_keep),
        ms(r.watcher.config().tidy_retry),
    );
    let (job, _) = saved_rig(&mut r);
    let pid = r.proc.join("123");
    std::fs::create_dir_all(&pid).unwrap();
    std::os::unix::fs::symlink(r.places().ai(job), pid.join("cwd")).unwrap();
    r.tick_after(keep);
    assert_eq!(r.starts().len(), 1, "有程式在用不派");
    let t = r.tidy(job);
    assert_eq!(
        (
            t.state,
            t.delete_at,
            t.detail.as_deref(),
            t.saved.as_deref()
        ),
        (
            TidyState::Todo,
            Some(r.t + wait),
            Some(tidy::BUSY),
            Some(SAVED)
        )
    );
    // 程式走了，但還沒到往後的時間：不派，也就是沒有每輪看 `/proc`。
    std::fs::remove_dir_all(&pid).unwrap();
    r.ticks(3);
    assert_eq!(r.starts().len(), 1);
    // `/proc` 列不出來：當成有程式在用。
    let aside = r.proc.with_file_name("proc-aside");
    std::fs::rename(&r.proc, &aside).unwrap();
    r.tick_after(wait);
    assert_eq!(r.starts().len(), 1, "列不出來不派");
    std::fs::rename(&aside, &r.proc).unwrap();
    r.tick_after(wait);
    assert_eq!(r.starts().len(), 2, "程式走了、時間到了才派");
    assert!(r.order(job).workspace.unwrap().dropped.unwrap().delete);
}

/// 第二段的工人沒交結果就不在了：記 `retry`，隔 `tidy_retry` 再派的還是第二段，不會退回去又關 PR。
#[test]
fn a_delete_worker_that_dies_is_sent_again_as_a_delete() {
    let mut r = rig("keep-delete-dies");
    let (keep, wait) = (
        ms(r.watcher.config().tidy_keep),
        ms(r.watcher.config().tidy_retry),
    );
    let (job, _) = saved_rig(&mut r);
    r.tick_after(keep);
    let unit = r.unit(job);
    r.die(&unit);
    r.tick();
    assert_eq!(r.state(job), TidyState::Retry);
    r.tick_after(wait);
    assert_eq!(r.starts().len(), 3);
    let t = r.tidy(job);
    assert_eq!(
        (t.state, t.saved.as_deref()),
        (TidyState::Running, Some(SAVED))
    );
    assert!(r.order(job).workspace.unwrap().dropped.unwrap().delete);
}

/// 等的期間工作不再是放棄的：記 `skipped`、資料夾都在、不派。之後又放棄：從第一段來（存好那句、幾點刪都清掉）。
#[test]
fn undropped_while_waiting_is_skipped_and_dropped_again_starts_over() {
    let mut r = rig("keep-undrop");
    let keep = ms(r.watcher.config().tidy_keep);
    let (job, _) = saved_rig(&mut r);
    undrop(&r.db, job);
    r.tick();
    assert_eq!(r.state(job), TidyState::Skipped);
    assert!(r.places().ai(job).exists());
    r.tick_after(keep);
    assert_eq!(r.starts().len(), 1, "不是放棄的不派");
    // 移出放棄停在第一格，放棄那一筆才讀得回這件（同 `dropping_again_starts_the_count_over`）。
    Connection::open(&r.db)
        .unwrap()
        .execute(
            "UPDATE jobs SET state = json_set(state, '$.status', json('{\"kind\":\"ready\",\"step\":0}')), \
             version = version + 1 WHERE id = ?1",
            [job],
        )
        .unwrap();
    r.drop_it(job);
    let t = r.tidy(job);
    assert_eq!(
        (t.state, t.saved, t.delete_at),
        (TidyState::Todo, None, None)
    );
    r.tick();
    assert_eq!(r.starts().len(), 2);
    assert!(
        !r.order(job).workspace.unwrap().dropped.unwrap().delete,
        "重新放棄從第一段來"
    );
}

/// 等的期間你自己把資料夾刪了：下一輪就記 `done`「資料夾已經不在了」，不用等到期、不派，記下的樣子一起刪。
#[test]
fn folders_you_removed_while_waiting_are_done_at_once() {
    let mut r = rig("keep-removed");
    let (job, _) = saved_rig(&mut r);
    let keep = r
        .places()
        .dropped()
        .join(format!("j{job}-{}", r.created_at(job)));
    let left = tidy::left_file(&keep);
    std::fs::create_dir_all(left.parent().unwrap()).unwrap();
    std::fs::write(&left, "{}").unwrap();
    std::fs::remove_dir_all(r.places().ai(job)).unwrap();
    std::fs::remove_file(r.places().work.join(format!("j{job}.owner"))).unwrap();
    r.tick();
    let t = r.tidy(job);
    assert_eq!(
        (t.state, t.detail.as_deref()),
        (TidyState::Done, Some("資料夾已經不在了"))
    );
    assert_eq!(r.starts().len(), 1);
    assert!(!left.exists(), "記下的樣子一起刪");
}
