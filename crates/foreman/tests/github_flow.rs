//! 照一份小表整條走到合併：開資料夾 → 開分支 → 實作 → 取回 → 推分支 → 開 PR → 等 CI → 等你按合併 → 合併 → 合併後看一下。
//! 用本機的假遠端加假 GitHub（`github/fake.rs`），一件工作 PR 剛好一張、合併剛好一次，主分支上有 AI 的改動，
//! 資料檔 `prs` 那列跟著走（檢查中 → 可以合併 → 已合併），`job show` 印得出那一行。
//! 另幾列：你按合併之後 PR 又多一顆（退回等 CI、重新停下等你、重按才合）；查完到合併之間多一顆（GitHub 拒合、重查後退回）；
//! CI 紅三次第 4 次停下、每次實作在工作分支上各一顆提交；用指令核准合併馬上停下、不吃退回次數；
//! 合併過的工作換回、換到新版退回合併前都不收，換回後仍在合併後面的照收；停在合併那格、GitHub 上沒合的照收，
//! `prs` 記著已合併的不收（拿掉 `apply.rs` 的 `one_way_back`，「停在合併那格」那支紅）。
//!
//! 邊界：正式的巡查（`Engine` 裡的 `Watcher`）、資料檔、派工單與收結果都是真的；四個 GitHub 動作與碰程式碼的動作
//! 照正式的程式在測試行程裡當場跑完寫結果（不起 systemd、不起 `foreman program`）；AI 格子由測試當場改 AI 那份的檔、寫結果。
//! 按〔合併〕照網頁送的寫法：核准關卡時帶「看到的是 PR 現在那一版」，收下的同一筆記成你同意的那一版（`prs.approved_head`）。
//! 保護不到：背景程式在另一個行程被砍（tests/github_crash.rs 砍在每個小步驟）；真的 GitHub（練習 repo 那條線）；
//! `upgrade undo` 走同一個寫入函式（`put_back`），這裡只走 `job switch-back` 那條入口。
#![allow(clippy::unwrap_used, clippy::expect_used)]

mod flow_common;
mod store_common;
mod workspace_common;

use foreman::cmd_job;
use foreman::engine::Engine;
use foreman::engine::outside::AppendLog;
use foreman::engine::program::message as program_message;
use foreman::engine::program::run_background;
use foreman::store::read::Reader;
use foreman::store::writer::{Handle, Writer};
use foreman::store::{
    Act, Actor, Applied, By, Check, JobId, NewJob, Opening, Publish, Read, StoreError, SwitchAct,
    SwitchBack, SwitchHow, Words,
};
use foreman::worker::message::{
    FORMAT, FilesSaid, Finish, FormSaid, Order, Outcome, read_order, write_finish,
};
use foreman::worker::service::{ServiceError, Services, Started, WorkerCommand};
use foreman::worker::watch::{Config, GithubMode, Watcher};
use foreman_core::decide::{Event, Status, Why};
use foreman_core::snapshot::{Snapshot, freeze};
use foreman_core::table::FileError;
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};
use store_common::send;
use workspace_common::{Site, sh_git, site};

const BRANCH: &str = "foreman/";

/// 小表；`after_title` 換掉最後那關的標題就是下一版（換版那幾支用）。
fn table(after_title: &str) -> String {
    format!(
        r#"title = "到合併的小表"
name = "gh-flow"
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
id = "implement"
kind = "ai"
prompt = "p/a.md"
gives = ["pr"]
keeps_changes = true

[[step]]
id = "collect"
kind = "program"
action = "collect-changes"
sets = ["changed_lines"]

[[step]]
id = "push"
kind = "program"
action = "push-branch"

[[step]]
id = "open-pr"
kind = "program"
action = "open-pr"

[[step]]
id = "wait-ci"
kind = "program"
action = "wait-ci"
on_fail = {{ back_to = "implement", max = 3 }}

[[step]]
id = "approve-merge"
kind = "gate"
title = "合併"

[[step]]
id = "merge"
kind = "program"
action = "merge"
on_fail = {{ back_to = "wait-ci", max = 3 }}

[[step]]
id = "after"
kind = "gate"
title = "{after_title}"
"#
    )
}

fn snap(after_title: &str) -> Snapshot {
    let read = |path: &str| match path {
        "p/a.md" => Ok("照下面做。\n".to_string()),
        _ => Err(FileError::Missing),
    };
    freeze(&table(after_title), &read).unwrap().0
}

/// 起工人＝當場做完寫結果。AI 格子：在 AI 那份把 `src/lib.rs` 改成第幾次進格的內容、交 PR 說明；
/// 程式格子：照正式的背景程式跑完（`run_background`）。
#[derive(Clone)]
struct InPlace;

impl Services for InPlace {
    fn start(&self, _: &str, cmd: &WorkerCommand) -> Result<Started, ServiceError> {
        let dir = PathBuf::from(cmd.argv.last().unwrap());
        if let Ok(Some(order)) = program_message::read_order(&dir) {
            let done = run_background(&order, &mut |_| Ok(()));
            let finish = program_message::ProgramFinish {
                format: program_message::FORMAT,
                run: order.run,
                outcome: done.outcome,
                report: done.report,
                checks: done.checks,
            };
            program_message::write_finish(&dir, &finish).unwrap();
            return Ok(Started::Started);
        }
        let order = read_order(&dir).unwrap().unwrap();
        ai_does(&order);
        let (form, bad) = FormSaid::read(Some(&flow_common::full(&order)));
        assert!(bad.is_empty(), "測試給的表格不合格：{bad:?}");
        let finish = Finish {
            format: FORMAT,
            run: Some(order.run),
            outcome: Outcome::Passed { children: None },
            conversation_id: None,
            ai_error: None,
            api_key_source: None,
            result_line_at: None,
            files_said: Some(FilesSaid {
                did: "照題目做完了".to_string(),
                files: Vec::new(),
                bulk_dirs: Vec::new(),
            }),
            files_check: None,
            criteria_said: None,
            criteria_check: None,
            criteria_version: None,
            quote_first_gaps: Vec::new(),
            account: None,
            form: Some(form),
            mockup_files: Vec::new(),
            to_user: Vec::new(),
            compactions: 0,
            quota: None,
        };
        write_finish(&dir, &finish).unwrap();
        Ok(Started::Started)
    }
    fn stop(&self, _: &str) -> Result<(), ServiceError> {
        Ok(())
    }
    fn kill(&self, _: &str) -> Result<(), ServiceError> {
        Ok(())
    }
    fn alive(&self, _: &str) -> Result<Vec<String>, ServiceError> {
        Ok(Vec::new())
    }
    fn procs(&self, _: &str) -> Result<BTreeMap<String, foreman::store::ProcId>, ServiceError> {
        Ok(BTreeMap::new())
    }
}

/// 實作那格：每次進格把 `src/lib.rs` 改成不同的內容（取回才有改動可存）。
fn ai_does(order: &Order) {
    if order.step_name != "implement" {
        return;
    }
    let ai = order.ai.cwd.as_ref().expect("實作那格該在 AI 那份裡做");
    std::fs::write(
        ai.join("src/lib.rs"),
        format!("pub fn a() {{ {}; }}\n", order.entry),
    )
    .unwrap();
}

struct Rig {
    site: Site,
    db: PathBuf,
    h: Handle,
    engine: Engine<Handle, Watcher<InPlace>, AppendLog>,
    _writer: Writer,
}

impl Rig {
    fn new(name: &str) -> Rig {
        let site = site(name);
        let db = site.dir.join("db");
        let runs = foreman::cmd_run::runs_dir(&db);
        std::fs::create_dir_all(&runs).unwrap();
        std::fs::create_dir_all(site.dir.join("tables")).unwrap();
        let mut config = Config::new(
            runs,
            site.places.work.clone(),
            vec!["/opt/foreman".into(), "worker".into()],
            vec!["/opt/foreman".to_string(), "fake-ai".to_string()],
        );
        config.github = GithubMode::Fake { state: site.hub() };
        config.github_poll_ms = Some(10);
        config.github_no_checks_ms = Some(2_000);
        let writer = Writer::open(&db, cmd_job::clock()).unwrap();
        let h = writer.handle();
        h.set_project(site.project(), By::Program).unwrap();
        let watcher = Watcher::new(h.clone(), Reader::open(&db).unwrap(), InPlace, config).unwrap();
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
            h,
            engine,
            _writer: writer,
        }
    }

    /// 發布第一版、開一件直接開始。
    fn open(&self) -> JobId {
        self.publish("合併後看一下");
        self.h
            .open_job(NewJob {
                stream: None,
                project: "demo".to_string(),
                title: "示範工作".to_string(),
                snapshot: snap("合併後看一下"),
                given: BTreeMap::new(),
                after: Vec::new(),
                not_before: None,
                moved_from: None,
                by: By::Program,
                opening: Opening::StartNow,
                brief: Default::default(),
            })
            .unwrap()
    }

    fn publish(&self, after_title: &str) -> i64 {
        self.h
            .publish_table(
                Publish {
                    snapshot: snap(after_title),
                    trial: false,
                    why: Words::new("測試").unwrap(),
                },
                By::Cli,
            )
            .unwrap()
            .version
    }

    fn status(&self, job: JobId) -> Status {
        match Reader::open(&self.db).unwrap().job(job).unwrap() {
            Some(Read::Ok(r)) => r.row.job.status,
            other => panic!("工作 {job} 讀不出來：{other:?}"),
        }
    }

    fn version(&self, job: JobId) -> i64 {
        match Reader::open(&self.db).unwrap().job(job).unwrap() {
            Some(Read::Ok(r)) => r.row.version,
            other => panic!("{other:?}"),
        }
    }

    fn step_name(&self, job: JobId, step: usize) -> String {
        match Reader::open(&self.db).unwrap().job(job).unwrap() {
            Some(Read::Ok(r)) => r.table.unwrap().steps[step].id.clone(),
            other => panic!("{other:?}"),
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
                began.elapsed() < Duration::from_secs(60),
                "60 秒還沒停：{s:?}"
            );
            let report = self.engine.tick(cmd_job::now()).unwrap();
            assert!(report.errors.is_empty(), "{:?}", report.errors);
            std::thread::sleep(Duration::from_millis(5));
        }
    }

    /// 走到停在關卡 `gate`。
    fn until_gate(&mut self, job: JobId, gate: &str) {
        let s = self.until_it_stops(job);
        let Status::WaitingYou {
            step,
            why: Why::Gate,
            ..
        } = s
        else {
            panic!("該停在關卡 {gate}：{s:?}");
        };
        assert_eq!(self.step_name(job, step), gate);
    }

    /// 停在不過或沒做完：回（格子名, 原因）。
    fn stopped(&mut self, job: JobId) -> (String, String) {
        match self.until_it_stops(job) {
            Status::WaitingYou {
                step,
                why: Why::Failed { reason } | Why::Broken { reason },
                ..
            } => (self.step_name(job, step), reason),
            other => panic!("該停在不過或沒做完：{other:?}"),
        }
    }

    /// 用指令核准停著的關卡。
    fn approve(&self, job: JobId) {
        let Status::WaitingYou { run, .. } = self.status(job) else {
            panic!("沒在等你：{:?}", self.status(job));
        };
        let seen = self.version(job);
        send(&self.h, job, Event::Approve { run }, Actor::Cli { seen }).unwrap();
    }

    /// 你在網頁按〔合併〕：照網頁送的寫法核准關卡，帶「看到的是 PR 現在那一版」，收下的同一筆記成你同意的那一版。
    /// 回那一版。
    fn press_merge(&self, job: JobId) -> String {
        let (number, _, head, _) = self.pr(job);
        // 程式併主分支後推的那版（carried_head）由另一張 issue 寫；這裡先填同一版，守「寫 PR 那列不動它」。
        self.sql(&format!(
            "UPDATE prs SET carried_head = '{head}' WHERE job_id = {job}"
        ));
        let Status::WaitingYou { run, .. } = self.status(job) else {
            panic!("沒在等你：{:?}", self.status(job));
        };
        let act = Act {
            check: Some(Check::Pr {
                number,
                head: Some(head.clone()),
                approve: true,
            }),
            ..Act::new(
                job,
                Event::Approve { run },
                Actor::Web {
                    seen: self.version(job),
                },
            )
        };
        self.h.apply(act).unwrap();
        head
    }

    /// `prs` 那一列：（號、網址、head、狀態）。
    fn pr(&self, job: JobId) -> (i64, String, String, String) {
        rusqlite::Connection::open(&self.db)
            .unwrap()
            .query_row(
                "SELECT number, url, head, state FROM prs WHERE job_id = ?1",
                [job],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)),
            )
            .unwrap()
    }

    fn sql(&self, sql: &str) {
        rusqlite::Connection::open(&self.db)
            .unwrap()
            .execute_batch(sql)
            .unwrap();
    }

    /// 某一格每次執行不過或沒做完的原因。
    fn reasons(&self, job: JobId, step: &str) -> Vec<String> {
        let at = (0..20).find(|i| self.step_name(job, *i) == step).unwrap();
        flow_common::query(
            &self.db,
            &format!(
                "SELECT reason FROM runs WHERE job_id = {job} AND step = {at} AND reason IS NOT NULL ORDER BY run"
            ),
        )
    }

    fn main_file(&self, path: &str) -> Option<String> {
        let main = self.site.remote_branch("main").unwrap();
        let o = std::process::Command::new("git")
            .args(["show", &format!("{main}:{path}")])
            .current_dir(&self.site.remote)
            .env("GIT_CONFIG_GLOBAL", "/dev/null")
            .output()
            .unwrap();
        o.status
            .success()
            .then(|| String::from_utf8(o.stdout).unwrap())
    }

    fn calls(&self, what: &str) -> usize {
        let st = self.site.hub_state();
        st.calls.iter().filter(|c| c.starts_with(what)).count()
    }

    fn switch(&self, job: JobId, to: i64, how: SwitchHow) -> Result<Applied, StoreError> {
        self.h.switch_table(SwitchAct {
            job,
            to,
            how,
            why: Words::new("換版的原因").unwrap(),
            seen: self.version(job),
            by: By::Cli,
        })
    }

    fn back(&self, job: JobId) -> Result<Applied, StoreError> {
        self.h.switch_back(SwitchBack {
            job,
            why: Words::new("換錯了").unwrap(),
            seen: self.version(job),
            by: By::Cli,
        })
    }

    /// 這件工作那一列與它每次執行，比「資料檔沒動」用。
    fn job_rows(&self, job: JobId) -> Vec<String> {
        let mut rows = flow_common::query(
            &self.db,
            &format!("SELECT version, fingerprint, state FROM jobs WHERE id = {job}"),
        );
        rows.extend(flow_common::query(
            &self.db,
            &format!("SELECT run, step, entry, result FROM runs WHERE job_id = {job} ORDER BY run"),
        ));
        rows.extend(flow_common::query(
            &self.db,
            &format!("SELECT * FROM job_switches WHERE job_id = {job} ORDER BY id"),
        ));
        rows
    }
}

fn job_show(db: &Path, job: JobId) -> String {
    let o = std::process::Command::new(env!("CARGO_BIN_EXE_foreman"))
        .args(["job", "show", &job.to_string(), "--db"])
        .arg(db)
        .output()
        .unwrap();
    assert!(o.status.success(), "{}", String::from_utf8_lossy(&o.stderr));
    String::from_utf8(o.stdout).unwrap()
}

#[test]
fn a_job_walks_to_merge_with_one_pr_and_one_merge() {
    let mut r = Rig::new("ghf-walk");
    let job = r.open();
    r.until_gate(job, "approve-merge");
    let (number, url, head, state) = r.pr(job);
    assert_eq!(
        (number, url.as_str(), state.as_str()),
        (1, "https://github.com/fake/demo/pull/1", "mergeable"),
        "停在等你按合併時 PR 是可以合併"
    );
    let control = r.site.control(job);
    let now = sh_git(&control, &["rev-parse", "HEAD"]);
    assert_eq!(head, now.trim(), "prs.head 記控制程式那份推的那一顆");
    // PR 內文：程式量的在前（改了幾行），AI 寫的在分隔線後。
    let body = r.site.hub_state().prs[0].body.clone();
    assert!(body.starts_with("以下由 foreman 量的："), "{body}");
    assert!(body.contains("改了 2 行"), "{body}");
    assert!(body.contains("implement第 1 次寫的pr"), "{body}");
    assert!(
        job_show(&r.db, job).contains(&format!("PR #1 可以合併 {url}")),
        "{}",
        job_show(&r.db, job)
    );

    r.press_merge(job);
    r.until_gate(job, "after");
    assert_eq!(r.pr(job).3, "merged");
    assert_eq!(
        r.main_file("src/lib.rs").as_deref(),
        Some("pub fn a() { 1; }\n")
    );
    assert_eq!((r.calls("opened "), r.calls("merged ")), (1, 1));
    let shown = job_show(&r.db, job);
    assert!(shown.contains(&format!("PR #1 已合併 {url}")), "{shown}");
    // 使用者的 repo 沒被動：還在第一顆。
    assert_eq!(
        sh_git(&r.site.user, &["rev-list", "--count", "HEAD"]).trim(),
        "1"
    );
}

#[test]
fn a_commit_after_you_pressed_merge_sends_it_back_until_you_press_again() {
    let mut r = Rig::new("ghf-sneak");
    let job = r.open();
    r.until_gate(job, "approve-merge");
    let seen = r.press_merge(job);
    let agreed = flow_common::query(
        &r.db,
        &format!("SELECT approved_head, approved_at, carried_head FROM prs WHERE job_id = {job}"),
    );
    assert!(
        agreed[0].starts_with(&format!("{seen}|")),
        "按下那一筆記下你同意的那一版：{agreed:?}"
    );
    // 你按完、合併那格還沒跑之前，有人往 PR 推了一顆。
    let b = sh_git(&r.site.control(job), &["branch", "--show-current"]);
    let b = b.trim();
    assert!(b.starts_with(BRANCH), "{b}");
    let other = r.site.push_other(b, "other.txt");
    r.until_gate(job, "approve-merge");
    let why = r.reasons(job, "merge");
    assert_eq!(why.len(), 1, "{why:?}");
    assert!(
        why[0].contains(&format!("你看的是 {}，現在是 {}", &seen[..7], &other[..7])),
        "{why:?}"
    );
    assert_eq!(
        (r.pr(job).2.as_str(), r.pr(job).3.as_str()),
        (other.as_str(), "mergeable"),
        "等過新那一版的 CI，重新停下等你"
    );
    assert_eq!(r.calls("merged "), 0, "沒合");
    // 合併那格退回、等 CI 那格又各寫了一次 PR 那列，你同意的那一版（與時間）、程式併主分支後推的那版都沒被動。
    assert_eq!(
        flow_common::query(
            &r.db,
            &format!(
                "SELECT approved_head, approved_at, carried_head FROM prs WHERE job_id = {job}"
            )
        ),
        agreed
    );
    assert_eq!(r.main_file("other.txt"), None);

    // 重按（看到的是新那一版），但查完到合併之間又多一顆：GitHub 拒合，重查後退回等 CI。
    r.site.hub_set(|st| st.faults.sneak_on_merge = true);
    r.press_merge(job);
    r.until_gate(job, "approve-merge");
    assert_eq!(r.reasons(job, "merge").len(), 2);
    assert_eq!(r.calls("merged "), 0, "GitHub 那一側拒合");
    let third = r.pr(job).2;
    assert_ne!(third, other);

    // 再按：合，主分支上有 AI 的改動與別人推的兩顆。
    r.press_merge(job);
    r.until_gate(job, "after");
    assert_eq!(r.calls("merged "), 1);
    assert_eq!(r.pr(job).3, "merged");
    assert_eq!(
        r.main_file("src/lib.rs").as_deref(),
        Some("pub fn a() { 1; }\n")
    );
    assert!(r.main_file("other.txt").is_some());
}

#[test]
fn red_ci_goes_back_three_times_then_stops_and_every_try_stays_on_the_branch() {
    let mut r = Rig::new("ghf-red");
    let job = r.open();
    r.site
        .hub_set(|st| st.faults.ci_default = foreman::github::fake::Ci::Red);
    let (step, why) = r.stopped(job);
    assert_eq!(step, "wait-ci");
    assert!(why.contains("PR #1 的檢查沒過"), "{why}");
    assert_eq!(r.reasons(job, "wait-ci").len(), 4, "退 3 次、第 4 次停下");
    // 每次實作取回後在工作分支上各一顆提交（訊息第二段「collect 第 N 次」）：換回或退回時不還原檔案，改過的都看得到也拿得回來。
    let log = sh_git(
        &r.site.control(job),
        &["log", "--format=%B", "origin/main..HEAD"],
    );
    for n in 1..=4 {
        assert!(log.contains(&format!("collect 第 {n} 次")), "{log}");
    }
    assert_eq!(r.calls("opened "), 1, "同一張 PR 一直用");
    assert_eq!(r.calls("merged "), 0);
}

#[test]
fn approving_merge_by_command_stops_at_merge_and_switching_back_there_follows_github() {
    let mut r = Rig::new("ghf-command");
    let job = r.open();
    r.until_gate(job, "approve-merge");
    // 用指令核准（沒有網頁記下的版本）：合併那格馬上停下請你到網頁按，不退回、不吃次數。
    r.approve(job);
    let (step, why) = r.stopped(job);
    assert_eq!(step, "merge");
    assert!(why.contains("沒有你在網頁按〔合併〕的紀錄"), "{why}");
    assert!(matches!(
        r.status(job),
        Status::WaitingYou {
            why: Why::Broken { .. },
            ..
        }
    ));
    assert_eq!(r.calls("merged "), 0);

    // 停在合併那格、GitHub 上沒合：換過去再換回照收。
    r.publish("第二版");
    r.switch(job, 2, SwitchHow::MoveOn).unwrap();
    r.back(job).unwrap();

    // 同樣停在合併那格，但資料檔記著 GitHub 上已經合了：換回不收，資料檔不變。
    r.switch(job, 2, SwitchHow::MoveOn).unwrap();
    r.sql(&format!(
        "UPDATE prs SET state = 'merged' WHERE job_id = {job}"
    ));
    let before = r.job_rows(job);
    let e = r.back(job).unwrap_err();
    assert!(
        matches!(&e, StoreError::SwitchRefused { problems, .. }
            if problems.iter().any(|p| p.contains("已經走到 merge"))),
        "{e}"
    );
    assert!(e.to_string().contains("不能換回舊版"), "{e}");
    assert_eq!(r.job_rows(job), before);
}

#[test]
fn a_merged_job_cannot_go_back_before_the_merge() {
    let mut r = Rig::new("ghf-merged");
    let job = r.open();
    r.until_gate(job, "approve-merge");
    r.press_merge(job);
    r.until_gate(job, "after");
    assert_eq!(r.pr(job).3, "merged");

    // 換到新版、退回合併前：不收，資料檔不變。
    r.publish("第二版");
    let before = r.job_rows(job);
    let e = r
        .switch(
            job,
            2,
            SwitchHow::MoveBack {
                to: "implement".to_string(),
            },
        )
        .unwrap_err();
    assert!(e.to_string().contains("已經走到 merge"), "{e}");
    assert_eq!(r.job_rows(job), before);

    // 換到新版、位置仍在合併後面：收；換回後也仍在合併後面：收。
    r.switch(job, 2, SwitchHow::MoveOn).unwrap();
    r.back(job).unwrap();
    r.until_gate(job, "after");
    assert_eq!((r.calls("opened "), r.calls("merged ")), (1, 1));
}
