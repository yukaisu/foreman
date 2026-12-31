//! GitHub 沒開機器跑檢查的場景與場地：`github_no_machine.rs`（停下）與 `github_local_pass.rs`（這台電腦的結果代替）共用；
//! 專案沒有自動檢查的（`github_no_checks.rs`）只用場地。
//!
//! 檢查清單、那一輪的關、說明是 2026-12-24 抄下來的真實回應（`tests/fixtures/gh/no-machine-*.json`，專案名、關名、編號換成假的，
//! 版本號寫成 `HEAD`、測試時換成那顆提交）。手寫的：這一輪是哪一份設定檔（`actions/runs/<輪>`，只留用得到的欄位）、
//! 重跑到一半、另一輪、各支測試改壞的那一項。

use super::{Site, act_with, assert_passed, broken, failed, now_ms, pr_of, sh_git, site};
use foreman::engine::program::github::ci_log::{self, RedLog};
use foreman::engine::program::message::{
    LocalPass, LocalRed, PrSaid, ProgramOrder, ProgramOutcome,
};
use foreman::worker::message::run_dir;
use serde_json::{Value, json};
use std::collections::BTreeMap;
use std::path::Path;

pub const GATES: [&str; 2] = ["wait-ci", "merge"];
pub const RUN: &str = "actions/runs/7001/jobs?filter=all&per_page=100";
pub const LAST_RUN: &str = "actions/runs/7002/jobs?filter=all&per_page=100";

pub fn fixture(name: &str) -> String {
    let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/gh");
    std::fs::read_to_string(dir.join(name)).unwrap()
}

/// GitHub 這時回什麼：檢查清單，與 `gh api` 每個路徑照順序回的。
#[derive(Clone)]
pub struct Scene {
    pub rows: Vec<Value>,
    pub api: BTreeMap<String, Vec<Value>>,
}

pub fn notes_of(job: u64) -> String {
    format!("check-runs/{job}/annotations")
}

pub fn run_path(run: u64) -> String {
    format!("actions/runs/{run}")
}

impl Scene {
    /// 這一輪是哪一份設定檔（`workflow_id`）。
    pub fn flow(&mut self, run: u64, id: u64) {
        let answer = json!({"id": run, "name": "CI", "workflow_id": id});
        self.api.insert(run_path(run), vec![answer]);
    }

    pub fn read(head: &str, name: &str) -> Value {
        serde_json::from_str(&fixture(name).replace("HEAD", head)).unwrap()
    }

    /// 整輪都沒開：檢查甲（104）、檢查乙（105）、總結果（106），是同一輪重跑的第 2 次，第 1 次（101～103）也沒開。
    pub fn whole(head: &str) -> Scene {
        let rows = Scene::read(head, "no-machine-rollup.json");
        let notes = Scene::read(head, "no-machine-annotations.json");
        let mut api: BTreeMap<String, Vec<Value>> = [104, 105, 106]
            .map(|j| (notes_of(j), vec![notes.clone()]))
            .into();
        api.insert(RUN.into(), vec![Scene::read(head, "no-machine-run.json")]);
        Scene {
            rows: rows.as_array().unwrap().clone(),
            api,
        }
    }

    /// 前兩關真的綠，只有最後的總結果（209）沒開。
    pub fn last_only(head: &str) -> Scene {
        let run = Scene::read(head, "no-machine-run-last-only.json");
        let rows = run["jobs"].as_array().unwrap().iter();
        let rows = rows.map(|j| {
            json!({"__typename": "CheckRun", "name": j["name"], "workflowName": "CI", "status": "COMPLETED",
                   "conclusion": j["conclusion"].as_str().unwrap().to_uppercase(), "detailsUrl": j["html_url"]})
        });
        let notes = Scene::read(head, "no-machine-annotations.json");
        Scene {
            rows: rows.collect(),
            api: [(LAST_RUN.into(), vec![run]), (notes_of(209), vec![notes])].into(),
        }
    }

    pub fn row(&mut self, name: &str) -> &mut Value {
        self.rows.iter_mut().find(|r| r["name"] == name).unwrap()
    }

    pub fn run(&mut self) -> &mut Value {
        &mut self.api.get_mut(RUN).unwrap()[0]
    }

    pub fn job(&mut self, id: u64) -> &mut Value {
        let jobs = self.run()["jobs"].as_array_mut().unwrap();
        jobs.iter_mut().find(|j| j["id"] == id).unwrap()
    }

    /// 同一輪又重跑一次（第 3 次）：甲、乙已經建立（107、108），總結果還沒。
    pub fn rerun_started(&mut self) {
        for (id, from) in [(107, 104), (108, 105)] {
            let mut j = self.job(from).clone();
            j["id"] = json!(id);
            j["run_attempt"] = json!(3);
            j["status"] = json!("in_progress");
            j["conclusion"] = Value::Null;
            j["runner_id"] = json!(9);
            j["steps"] = json!([{"name": "第一步", "status": "in_progress"}]);
            self.run()["jobs"].as_array_mut().unwrap().push(j);
        }
        self.run()["total_count"] = json!(8);
        for (name, id) in [("檢查甲", 107), ("檢查乙", 108)] {
            let row = self.row(name);
            row["status"] = json!("IN_PROGRESS");
            row["conclusion"] = json!("");
            row["detailsUrl"] = json!(format!(
                "https://github.com/fake/demo/actions/runs/7001/job/{id}"
            ));
        }
    }

    pub fn all_green(&mut self) {
        for r in &mut self.rows {
            r["status"] = json!("COMPLETED");
            r["conclusion"] = json!("SUCCESS");
        }
    }
}

/// 開好 PR 的場地，一格一格叫；每叫一次換一個執行編號。
pub struct Desk {
    pub site: Site,
    pub pr: PrSaid,
    pub run: u64,
    /// 派工單帶的「這台電腦最近一次整套檢查」與專案登記的檢查腳本；兩個都空＝不能代替，停下。
    pub local: Option<LocalPass>,
    /// 最近一次整套沒過；只有等檢查那格的派工單帶。
    pub local_red: Option<LocalRed>,
    pub checks: Option<String>,
}

pub fn desk(name: &str) -> Desk {
    let site = site(name);
    site.coded(1, "pub fn a() { 1; }\n");
    assert_passed(site.gh_act(&site.gh_order(1, 4, "push-branch", None, &[])));
    let pr = PrSaid {
        updated_at: Some(now_ms()),
        ..pr_of(&site.gh_act(&site.gh_order(1, 5, "open-pr", None, &[])))
    };
    Desk {
        site,
        pr,
        run: 5,
        local: None,
        local_red: None,
        checks: None,
    }
}

/// 這台電腦跑完的時間：台北時間 2026-12-24 21:10。
pub const AT: i64 = 1_798_117_800_000;

/// 開好 PR 的場地。AI 做了兩輪、存成兩個提交，檢查跑的是第二個；推的時候壓成一個，編號不同、內容相同。
/// `on_main` 是先放進主分支的檔，`edit` 是第二輪另外改的。回場地與第一個提交（內容只差一個字）。
pub fn ready(name: &str, on_main: &[(&str, Option<&[u8]>)], edit: fn(&Path)) -> (Desk, String) {
    let site = site(name);
    if !on_main.is_empty() {
        site.on_main("before", on_main);
    }
    let first = site.coded(1, "pub fn a() { 1; }\n");
    std::fs::write(site.ai(1).join("src/lib.rs"), "pub fn a() { 2; }\n").unwrap();
    edit(&site.ai(1));
    assert_passed(site.act(1, 4, "collect-changes"));
    let tested = sh_git(&site.control(1), &["rev-parse", "HEAD"]);
    assert_passed(site.gh_act(&site.gh_order(1, 5, "push-branch", None, &[])));
    let pr = PrSaid {
        updated_at: Some(now_ms()),
        ..pr_of(&site.gh_act(&site.gh_order(1, 6, "open-pr", None, &[])))
    };
    assert_ne!(pr.head, tested.trim(), "沒有壓成一個，沒驗到編號不同");
    let local = LocalPass {
        head: tested.trim().to_string(),
        total: 312,
        skipped: 3,
        flaky: 2,
        script_changed: false,
        re_registered: false,
        at: AT,
        left: Vec::new(),
        picked: false,
    };
    let desk = Desk {
        site,
        pr,
        run: 6,
        local: Some(local),
        local_red: None,
        checks: Some("./scripts/checks.sh".to_string()),
    };
    (desk, first)
}

impl Desk {
    pub fn head(&self) -> String {
        self.pr.head.clone()
    }

    pub fn show(&self, scene: &Scene) {
        let (head, scene) = (self.head(), scene.clone());
        self.site.hub_set(|st| {
            st.faults.rows.insert(head, Value::Array(scene.rows));
            st.faults.api = scene.api;
            st.asked.clear();
        });
    }

    /// 最近一次執行抄下來的檢查紀錄（`ci-log.json`）。
    pub fn red_log(&self) -> RedLog {
        let dir = run_dir(&self.site.dir.join("runs"), 1, self.run);
        ci_log::read(&dir).unwrap().expect("沒寫 ci-log.json")
    }

    /// 一格的派工單，每叫一次換一個執行編號。`short` 是只給夠查幾輪的時限（一直在等時很快停下）。
    pub fn order(&mut self, gate: &str, short: bool) -> ProgramOrder {
        self.run += 1;
        let head = self.head();
        let approved: &[&str] = if gate == "merge" { &[&head] } else { &[] };
        let pr = Some(self.pr.clone());
        let mut order = self.site.gh_order(1, self.run, gate, pr, approved);
        let ws = order.workspace.as_mut().unwrap();
        ws.project.checks = self.checks.clone();
        let github = ws.github.as_mut().unwrap();
        github.errors_ms = Some(300);
        github.local = self.local.clone();
        github.local_red = self.local_red.clone().filter(|_| gate == "wait-ci");
        let runs = self.site.dir.join("runs");
        let dir = foreman::worker::message::run_dir(&runs, 1, self.run);
        std::fs::create_dir_all(&dir).unwrap();
        order.dir = Some(dir);
        if short {
            order.deadline = Some(now_ms() + 60_000 + 300);
        }
        order
    }

    /// 叫一格；`mark` 每個小步驟叫一次。
    pub fn act_marked(
        &mut self,
        gate: &str,
        short: bool,
        mark: &mut dyn FnMut(&Site, &str),
    ) -> ProgramOutcome {
        let order = self.order(gate, short);
        let site = &self.site;
        act_with(&order, &mut |m| {
            mark(site, m);
            Ok(())
        })
        .unwrap()
    }

    pub fn act(&mut self, gate: &str) -> ProgramOutcome {
        self.act_marked(gate, false, &mut |_, _| {})
    }

    pub fn act_short(&mut self, gate: &str) -> ProgramOutcome {
        self.act_marked(gate, true, &mut |_, _| {})
    }

    pub fn merges(&self) -> usize {
        let calls = self.site.hub_state().calls;
        calls.iter().filter(|c| c.starts_with("merged")).count()
    }

    /// 停下、說是沒開機器、列的剛好是這幾關、沒有合併。回那段話。
    /// 等檢查那格手上沒有能用的結果時（`no_result`）可能是合併那格退回來的：不說「不用按」，說怎麼交給 AI。
    pub fn stops_as(&mut self, gate: &str, names: &str, no_result: bool) -> String {
        let why = broken(self.act(gate));
        assert!(
            why.starts_with("PR #1：GitHub 沒有開機器跑檢查（"),
            "{gate}：{why}"
        );
        assert!(why.contains(&format!("：{names}。")), "{gate}：{why}");
        for (part, want) in [
            ("不是程式寫錯，沒有叫 AI 改", !no_result),
            ("不用按〔送回去修〕", !no_result),
            ("要 AI 改的：按〔送回去修〕，寫上哪裡沒過", no_result),
        ] {
            assert_eq!(why.contains(part), want, "{gate}：{part}：{why}");
        }
        assert_eq!(self.merges(), 0, "{gate}");
        why
    }

    pub fn stops(&mut self, gate: &str, names: &str) -> String {
        self.stops_as(gate, names, false)
    }

    /// 退回給 AI、原因只列這幾關、沒有合併。
    pub fn sends_back(&mut self, gate: &str, names: &str, case: &str) {
        let why = failed(self.act(gate));
        assert!(
            why.ends_with(&format!("檢查沒過：{names}")),
            "{gate}、{case}：{why}"
        );
        assert_eq!(self.merges(), 0, "{gate}、{case}");
    }
}

pub const ALL: &str = "檢查乙、檢查甲、總結果";
