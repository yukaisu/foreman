//! PR 標題照專案的格式：哪些標題合、AI 交的不合時在哪裡退回、什麼時候停下、合併後主分支那顆叫什麼。
//! 登記的指令在 tests/cli_project.rs。
//!
//! 邊界：步驟表是這裡一份小的，資料檔、巡查、派工單、題目、程式格子都是真的；AI 是測試給的函式，GitHub 是假的
//! （`github/fake.rs`，合併時照 `COMMIT_OR_PR_TITLE` 決定提交標題）、遠端是本機資料夾。
//! 保護不到：真的 AI 照不照題目寫；真的 GitHub 收下的標題（合併後在練習專案走一件）。
#![allow(clippy::unwrap_used, clippy::expect_used)]

mod flow_common;
mod store_common;
mod workspace_common;

use flow_common::{Answer, FakeSystem};
use foreman::cmd_job;
use foreman::engine::Engine;
use foreman::engine::outside::AppendLog;
use foreman::engine::program::github::title::{ask, take, trouble};
use foreman::store::read::Reader;
use foreman::store::writer::{Handle, Writer};
use foreman::store::{Act, Actor, By, Check, JobId, NewJob, Opening, Project, Read};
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
use workspace_common::{Site, failed, sh_git, site};

const TABLE: &str = r#"format = 7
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

/// 工作標題：跟 AI 寫的分得出來。
const JOB_TITLE: &str = "登入頁的錯字";
const GOOD: &str = "fix(login): 密碼打錯時看得到原因";

type Texts = Rc<RefCell<Vec<Order>>>;

struct Rig {
    site: Site,
    db: std::path::PathBuf,
    h: Handle,
    engine: Engine<Handle, Watcher<FakeSystem>, AppendLog>,
    /// 每次派給 AI 的派工單。
    orders: Texts,
    _writer: Writer,
}

/// `rule`：專案登記的格式。`table`：步驟表。`ai`：第幾次進實作（從 1 起）→ 這次交的 PR 說明，順便改 AI 那份的檔。
fn rig(name: &str, rule: Option<&str>, ai: impl Fn(&Path, u32) -> String + 'static) -> Rig {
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
        ..site.project()
    };
    h.set_project(project, By::Cli).unwrap();
    store_common::mark_checked(&db, "demo");
    let orders: Texts = Rc::default();
    let seen = orders.clone();
    let sys = FakeSystem::new(move |o: &Order| {
        seen.borrow_mut().push(o.clone());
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
    fn open(&self, table: &str) -> JobId {
        let (snapshot, _) = freeze(table, &|_| Ok("做".to_string())).unwrap();
        self.h
            .open_job(NewJob {
                stream: None,
                project: "demo".to_string(),
                title: JOB_TITLE.to_string(),
                snapshot,
                given: Default::default(),
                after: Vec::new(),
                not_before: None,
                moved_from: None,
                by: By::Cli,
                opening: Opening::StartNow,
                brief: Default::default(),
            })
            .unwrap()
    }

    fn row(&self, job: JobId) -> foreman::store::JobRow {
        match Reader::open(&self.db).unwrap().job(job).unwrap() {
            Some(Read::Ok(r)) => r.row,
            other => panic!("工作 {job} 讀不出來：{other:?}"),
        }
    }

    /// 巡到停下：回（停在第幾格, 為什麼）；做完是 `None`。
    fn stop(&mut self, job: JobId) -> Option<(usize, Why)> {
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
    fn stopped_at(&mut self, job: JobId, step: usize) -> String {
        match self.stop(job) {
            Some((at, Why::Failed { reason } | Why::Broken { reason })) if at == step => reason,
            other => panic!("應該停在第 {step} 格：{other:?}"),
        }
    }

    /// 停在合併那一關 → 照網頁按〔合併〕→ 做完。
    fn merge(&mut self, job: JobId) {
        assert!(matches!(self.stop(job), Some((7, Why::Gate))));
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

    fn prs(&self) -> Vec<(String, String)> {
        (self.site.hub_state().prs.iter())
            .map(|p| (p.title.clone(), p.body.clone()))
            .collect()
    }

    /// 遠端主分支最新那個提交的標題。
    fn main_subject(&self) -> String {
        sh_git(&self.site.user, &["fetch", "-q", "origin"]);
        sh_git(
            &self.site.user,
            &["log", "-1", "--format=%s", "origin/main"],
        )
        .trim()
        .to_string()
    }

    fn entries(&self) -> usize {
        self.orders.borrow().len()
    }

    fn asked(&self, n: usize) -> String {
        prompt_text(&self.orders.borrow()[n])
    }
}

/// 每次都改到檔，交的說明照 `texts` 輪（用完一直用最後一個）。
fn each(texts: &'static [&'static str]) -> impl Fn(&Path, u32) -> String {
    move |work, n| {
        std::fs::write(work.join("a.txt"), format!("第 {n} 次\n")).unwrap();
        let i = (n as usize - 1).min(texts.len() - 1);
        texts[i].to_string()
    }
}

const BAD: &str = "標題：修錯字\n\n說明";
const FINE: &str = "標題：fix(login): 密碼打錯時看得到原因\n\n說明全文";

#[test]
fn titles_in_and_out_of_the_format() {
    for t in [
        GOOD,
        "feat: 加匯出",
        "refactor(web-data)!: 換讀法",
        "docs(readme): explain how to install",
        "fix: 欄名: 完成日",
        &format!("fix: {}", "字".repeat(95)),
    ] {
        assert_eq!(trouble(t), None, "{t}");
    }
    for (t, why) in [
        ("", "沒有寫 PR 標題"),
        ("修錯字", "冒號用半形"),
        ("fix：修錯字", "冒號用半形"),
        ("fixed: 修錯字", "開頭要是這幾個之一"),
        ("Fix: 修錯字", "開頭要是這幾個之一"),
        ("fix(a_b): 修錯字", "範圍只能用小寫英文"),
        ("fix(Web): 修錯字", "範圍只能用小寫英文"),
        ("fix(): 修錯字", "範圍只能用小寫英文"),
        ("fix(web: 修錯字", "括號沒有成對"),
        ("fix:修錯字", "冒號後面要空一格"),
        ("fix: ", "就要接描述"),
        ("fix:  修錯字", "就要接描述"),
        ("fix: 一\u{7}二", "控制字元"),
        ("fix: 修 #12", "不要寫單號"),
        ("fix: 修 o/r#12", "不要寫單號"),
        ("fix: https://github.com/o/r/issues/12", "不要寫網址"),
        ("fix: 照 `https://a.b/c` 改", "不要寫網址"),
        ("fix: 請 @someone 看", "不要寫 @"),
        ("fix: 請 `@someone` 看", "不要寫 @"),
        (&format!("fix: {}", "字".repeat(96)), "最多 100 個"),
    ] {
        let got = trouble(t).unwrap_or_else(|| panic!("應該不合：{t}"));
        assert!(got.contains(why), "{t}：{got}");
    }
}

#[test]
fn the_title_line_is_taken_out_of_the_body() {
    for (text, title, body) in [
        (
            "標題：fix: 甲\n\n內文\n第二行",
            Some("fix: 甲"),
            "內文\n第二行",
        ),
        ("\n\n 標題: fix: 甲 \r\n內文", Some("fix: 甲"), "內文"),
        ("標題：fix: 甲", Some("fix: 甲"), ""),
        ("內文\n標題：fix: 甲", None, "內文\n標題：fix: 甲"),
        ("", None, ""),
    ] {
        assert_eq!(
            take(text),
            (title.map(str::to_string), body.to_string()),
            "{text}"
        );
    }
}

/// 不合 → 還沒推、還沒存提交就退回；改好 → 開 PR，內文沒有標題那行；合併後主分支那顆是 PR 標題。
#[test]
fn a_bad_title_is_sent_back_before_anything_is_pushed() {
    let site_dir: Rc<RefCell<Option<std::path::PathBuf>>> = Rc::default();
    let at = site_dir.clone();
    let mut r = rig("back", Some("conventional"), move |work, n| {
        if n == 2 {
            // 退回之後、重交之前：工作分支上沒有新提交，GitHub 上沒有這條分支。
            let control = at.borrow().clone().unwrap();
            assert_eq!(
                sh_git(&control, &["rev-list", "--count", "origin/main..HEAD"]).trim(),
                "0"
            );
        }
        each(&[BAD, FINE])(work, n)
    });
    let job = r.open(TABLE);
    *site_dir.borrow_mut() = Some(r.site.control(job));
    r.merge(job);
    assert_eq!(r.entries(), 2);
    let again = r.asked(1);
    for has in [
        "標題「修錯字」不合格式",
        "files 交空的",
        "PR 說明的第一行寫「標題：」",
    ] {
        assert!(again.contains(has), "{has}：{again}");
    }
    assert!(
        !again.contains("上一版標題："),
        "不合格的不叫它照抄：{again}"
    );
    let prs = r.prs();
    assert_eq!(prs.len(), 1);
    assert_eq!(prs[0].0, GOOD);
    assert!(
        prs[0].1.contains("說明全文") && !prs[0].1.contains("標題："),
        "{}",
        prs[0].1
    );
    assert_eq!(r.main_subject(), format!("{GOOD} (#1)"));
}

/// 沒寫標題、只有標題、一直不合：退兩次，第三次停在收回改動，GitHub 上什麼都沒有。
#[test]
fn still_wrong_after_two_tries_stops() {
    const TRIES: &[&str] = &["只有說明", "標題：fix(login): 看得到原因", BAD];
    let mut r = rig("stop", Some("conventional"), each(TRIES));
    let job = r.open(TABLE);
    let why = r.stopped_at(job, 3);
    assert!(why.contains("標題「修錯字」不合格式"), "{why}");
    assert_eq!(r.entries(), 3);
    assert!(r.asked(1).contains("PR 說明第一行沒有寫標題"));
    assert!(r.asked(2).contains("只有標題那一行，沒有說明全文"));
    assert!(r.prs().is_empty() && r.site.hub_state().calls.is_empty());
}

/// 開 PR 那格把 AI 的標題裡的金鑰退回 AI；整件工作的退回次數累計，中間過了不歸零。
#[test]
fn a_key_in_the_ai_title_goes_back_to_the_ai() {
    const KEYED: &str = "標題：fix(login): 拿掉 FOREMAN-DECOY-1\n\n說明";
    let mut r = rig("key", Some("conventional"), each(&[KEYED, FINE]));
    let job = r.open(TABLE);
    r.merge(job);
    let again = r.asked(1);
    assert!(again.contains("PR 標題像金鑰"), "{again}");
    assert!(
        again.contains("上一版標題："),
        "標題本身合格，照印：{again}"
    );
    assert_eq!(r.prs()[0].0, GOOD);
}

/// 沒登記的專案：題目一字不變、標題是工作標題，AI 自己寫的「標題：」留在內文。
#[test]
fn projects_without_a_format_are_untouched() {
    let mut r = rig("none", None, each(&[BAD]));
    let job = r.open(TABLE);
    r.merge(job);
    assert_eq!(r.entries(), 1);
    let o = r.orders.borrow()[0].clone();
    assert_eq!(o.pr_title, None);
    assert!(
        r.asked(0)
            .contains("- PR 說明全文：放進 texts，kind 寫 pr\n- 給使用者看的短句")
    );
    let prs = r.prs();
    assert_eq!(prs[0].0, JOB_TITLE);
    assert!(prs[0].1.contains("標題：修錯字"), "{}", prs[0].1);
    assert_eq!(r.main_subject(), format!("{JOB_TITLE} (#1)"));
}

/// 試越權用的步驟表：登記了格式也當沒登記。
#[test]
fn the_redteam_table_ignores_the_format() {
    let mut r = rig("redteam", Some("conventional"), each(&[BAD]));
    let table = TABLE.replacen("title = \"t\"\n", "title = \"t\"\nredteam = true\n", 1);
    let job = r.open(&table);
    assert!(matches!(r.stop(job), Some((7, Why::Gate))));
    assert_eq!(r.orders.borrow()[0].pr_title, None);
    assert_eq!(r.prs()[0].0, JOB_TITLE);
}

#[test]
fn the_question_repeats_a_good_title_only() {
    assert!(!ask(None).contains("上一版標題"));
    assert!(ask(Some(GOOD)).contains(&format!("上一版標題：{GOOD}。")));
    assert!(!ask(Some("修錯字")).contains("上一版標題"));
}

/// 開 PR 那道單獨擋得住：沒經過收回改動那道的標題，GitHub 上什麼都不開、不改；已經合併的照過。
#[test]
fn open_pr_checks_the_title_again() {
    let s = site("title-open");
    s.opened(1);
    s.coded(1, "一\n");
    s.push(1);
    let with = |title: &str, body: &str| {
        let mut o = s.gh_order(1, 9, "open-pr", None, &[]);
        let g = o.workspace.as_mut().unwrap().github.as_mut().unwrap();
        g.title = Some(title.to_string());
        g.body = Some(body.to_string());
        o
    };
    for bad in ["修錯字", ""] {
        let why = failed(s.gh_act(&with(bad, "內文")));
        assert!(why.contains("第一行寫「標題：」"), "{why}");
    }
    assert!(s.hub_state().prs.is_empty(), "沒開出來");

    workspace_common::assert_passed(s.gh_act(&with(GOOD, "第一版")));
    failed(s.gh_act(&with("修錯字", "第二版")));
    let pr = s.hub_state().prs[0].clone();
    assert_eq!(
        (pr.title.as_str(), pr.body.as_str()),
        (GOOD, "第一版"),
        "不合的不動它"
    );
    // 退回重做後又走到這裡：標題跟著換成新的。
    let newer = "fix(login): 帳號打錯時也看得到原因";
    workspace_common::assert_passed(s.gh_act(&with(newer, "第二版")));
    let pr = s.hub_state().prs[0].clone();
    assert_eq!((pr.title.as_str(), pr.body.as_str()), (newer, "第二版"));
    // 已經合併：不查標題。
    s.hub_set(|h| {
        h.prs[0].state = "MERGED".to_string();
        h.prs[0].merged_head = s.remote_branch(&h.prs[0].head_ref);
    });
    workspace_common::assert_passed(s.gh_act(&with("修錯字", "第三版")));
}

/// 標題不合又有別的錯：兩個原因一次講，只用掉一次退回。
#[test]
fn a_bad_title_and_a_stuck_file_are_reported_together() {
    let mut r = rig("both", Some("conventional"), |work, n| {
        let odd = work.join("pipe");
        if n == 1 {
            fifo(&odd);
            return each(&[BAD])(work, n);
        }
        let _ = std::fs::remove_file(&odd);
        each(&[FINE])(work, 1)
    });
    let job = r.open(TABLE);
    assert!(matches!(r.stop(job), Some((7, Why::Gate))));
    assert_eq!(r.entries(), 2);
    let again = r.asked(1);
    assert!(
        again.contains("搬不了") && again.contains("另外，標題「修錯字」不合格式"),
        "{again}"
    );
}

fn fifo(at: &Path) {
    let ok = std::process::Command::new("mkfifo")
        .arg(at)
        .status()
        .unwrap();
    assert!(ok.success());
}
