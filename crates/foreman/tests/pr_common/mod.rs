//! 「AI 改檔、交 PR 說明 → 收回 → 推 → 開 PR → 合併」的小流程：`pr_title.rs` 與 `pr_issue.rs` 共用。
//!
//! 步驟表是這裡一份小的，資料檔、巡查、派工單、題目、程式格子都是真的；AI 是測試給的函式，GitHub 是假的、遠端是本機資料夾。
#![allow(dead_code)]

use super::flow_common::{Answer, FakeSystem};
use super::store_common;
use super::workspace_common::{self, Site, sh_git, site};
use foreman::cmd_job;
use foreman::engine::Engine;
use foreman::engine::outside::AppendLog;
use foreman::store::read::Reader;
use foreman::store::writer::{Handle, Writer};
use foreman::store::{Act, Actor, Brief, By, Check, JobId, NewJob, Opening, Project, Read};
use foreman::worker::message::Order;
use foreman::worker::run::prompt_text;
use foreman::worker::watch::{Config, GithubMode, Watcher};
use foreman_core::decide::{Event, Status, Why};
use foreman_core::snapshot::freeze;
use serde_json::json;
use std::cell::RefCell;
use std::path::Path;
use std::rc::Rc;
use std::time::{Duration, Instant};

pub const TABLE: &str = r#"format = 7
name = "t"
title = "t"
[[step]]
id = "open"
kind = "program"
action = "open-workspace"
[[step]]
id = "branch"
kind = "program"
action = "open-branch"
[[step]]
id = "implement"
kind = "ai"
prompt = "a.md"
gives = ["pr"]
keeps_changes = true
[[step]]
id = "collect"
kind = "program"
action = "collect-changes"
on_fail = { back_to = "implement", max = 2 }
[[step]]
id = "push"
kind = "program"
action = "push-branch"
[[step]]
id = "pr"
kind = "program"
action = "open-pr"
on_fail = { back_to = "implement", max = 2 }
[[step]]
id = "ci"
kind = "program"
action = "wait-ci"
[[step]]
id = "merge-ok"
kind = "gate"
title = "合併"
ask = "merge"
[[step]]
id = "merge"
kind = "program"
action = "merge"
"#;

/// 交方向確認的格子（插在步驟表裡用）寫的「你要的」那句。
pub const WANT: &str = "修好登入頁的錯字";
/// 工作標題：跟 AI 寫的分得出來。
pub const JOB_TITLE: &str = "登入頁的錯字";

pub type Texts = Rc<RefCell<Vec<Order>>>;

pub struct Rig {
    pub site: Site,
    pub db: std::path::PathBuf,
    pub h: Handle,
    pub engine: Engine<Handle, Watcher<FakeSystem>, AppendLog>,
    /// 每次派給 AI 的派工單。
    pub orders: Texts,
    _writer: Writer,
}

/// `rule`：專案登記的格式。`table`：步驟表。`ai`：第幾次進實作（從 1 起）→ 這次交的 PR 說明，順便改 AI 那份的檔。
pub fn rig(name: &str, rule: Option<&str>, ai: impl Fn(&Path, u32) -> String + 'static) -> Rig {
    let site = site(&format!("title-{name}"));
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
    config.outbound = Some(workspace_common::fake_gitleaks::spec(&site.gitleaks()));
    config.editor_sessions = Some(site.dir.join("sessions"));
    config.stage = true;
    let writer = Writer::open(&db, cmd_job::clock()).unwrap();
    let h = writer.handle();
    let project = Project {
        pr_title: rule.map(str::to_string),
        keep_running: None,
        only_you: None,
        ..site.project()
    };
    h.set_project(project, By::Cli).unwrap();
    store_common::mark_checked(&db, "demo");
    let orders: Texts = Rc::default();
    let seen = orders.clone();
    let sys = FakeSystem::new(move |o: &Order| {
        seen.borrow_mut().push(o.clone());
        if o.gives.iter().any(|g| g == "direction") {
            return Answer::passed(json!({
                "texts": [{"kind": "direction", "body": "方向"}],
                "summary": {"want": WANT, "how": ["改字"], "not_doing": "不改版面", "outcome": "字對了"}
            }));
        }
        let work = o.ai.cwd.clone().unwrap();
        let body = ai(&work, o.entry);
        Answer::passed(
            json!({"texts": [{"kind": "pr", "body": body}], "summary": {"changes": "改了錯字"}}),
        )
    });
    let reader = || Reader::open(&db).unwrap();
    let watcher = Watcher::new(h.clone(), reader(), sys, config).unwrap();
    let engine = Engine::new(
        h.clone(),
        reader(),
        watcher,
        AppendLog::new(site.dir.join("outside.log")),
        site.dir.join("tables"),
    );
    Rig {
        site,
        db,
        h,
        engine,
        orders,
        _writer: writer,
    }
}

impl Rig {
    pub fn open(&self, table: &str) -> JobId {
        self.open_with(table, Brief::default())
    }

    pub fn open_with(&self, table: &str, brief: Brief) -> JobId {
        self.open_titled(table, JOB_TITLE, brief)
    }

    pub fn open_titled(&self, table: &str, title: &str, brief: Brief) -> JobId {
        let (snapshot, _) = freeze(table, &|_| Ok("做".to_string())).unwrap();
        self.h
            .open_job(NewJob {
                stream: None,
                project: "demo".to_string(),
                title: title.to_string(),
                snapshot,
                given: Default::default(),
                after: Vec::new(),
                not_before: None,
                moved_from: None,
                by: By::Cli,
                opening: Opening::StartNow,
                brief,
            })
            .unwrap()
    }

    pub fn row(&self, job: JobId) -> foreman::store::JobRow {
        match Reader::open(&self.db).unwrap().job(job).unwrap() {
            Some(Read::Ok(r)) => r.row,
            other => panic!("工作 {job} 讀不出來：{other:?}"),
        }
    }

    /// 巡到停下：回（停在第幾格, 為什麼）；做完是 `None`。
    pub fn stop(&mut self, job: JobId) -> Option<(usize, Why)> {
        let began = Instant::now();
        loop {
            let report = self.engine.tick(cmd_job::now()).unwrap();
            assert!(report.errors.is_empty(), "{:?}", report.errors);
            match self.row(job).job.status {
                Status::Running { .. } | Status::Ready { .. } => {}
                Status::Done => return None,
                Status::WaitingYou { step, why, .. } => return Some((step, why)),
                other => panic!("停在意外的狀態：{other:?}"),
            }
            assert!(began.elapsed() < Duration::from_secs(60), "60 秒還沒停");
        }
    }

    /// 停在哪一格沒做完或沒過，原因。
    pub fn stopped_at(&mut self, job: JobId, step: usize) -> String {
        match self.stop(job) {
            Some((at, Why::Failed { reason } | Why::Broken { reason, .. })) if at == step => reason,
            other => panic!("應該停在第 {step} 格：{other:?}"),
        }
    }

    /// 停在合併那一關 → 照網頁按〔合併〕→ 做完。
    pub fn merge(&mut self, job: JobId) {
        assert!(matches!(self.stop(job), Some((_, Why::Gate))));
        let row = self.row(job);
        let Status::WaitingYou { run, .. } = row.job.status else {
            unreachable!()
        };
        let pr = Reader::open(&self.db)
            .unwrap()
            .pr_row(job)
            .unwrap()
            .unwrap();
        let act = Act {
            check: Some(Check::Pr {
                number: pr.number,
                head: Some(pr.head),
                approve: true,
            }),
            ..Act::new(
                job,
                Event::Approve { run },
                Actor::Web { seen: row.version },
            )
        };
        self.h.apply(act).unwrap();
        assert_eq!(self.stop(job), None);
    }

    pub fn prs(&self) -> Vec<(String, String)> {
        (self.site.hub_state().prs.iter())
            .map(|p| (p.title.clone(), p.body.clone()))
            .collect()
    }

    /// 遠端主分支最新那個提交的標題。
    pub fn main_subject(&self) -> String {
        sh_git(&self.site.user, &["fetch", "-q", "origin"]);
        sh_git(
            &self.site.user,
            &["log", "-1", "--format=%s", "origin/main"],
        )
        .trim()
        .to_string()
    }

    /// 遠端主分支最新那個提交的內文。
    pub fn main_body(&self) -> String {
        sh_git(&self.site.remote, &["log", "-1", "--format=%b", "main"])
            .trim()
            .to_string()
    }

    pub fn entries(&self) -> usize {
        self.orders.borrow().len()
    }

    pub fn asked(&self, n: usize) -> String {
        prompt_text(&self.orders.borrow()[n])
    }
}

/// 每次都改到檔，交的說明照 `texts` 輪（用完一直用最後一個）。
pub fn each(texts: &'static [&'static str]) -> impl Fn(&Path, u32) -> String {
    move |work, n| {
        std::fs::write(work.join("a.txt"), format!("第 {n} 次\n")).unwrap();
        let i = (n as usize - 1).min(texts.len() - 1);
        texts[i].to_string()
    }
}
