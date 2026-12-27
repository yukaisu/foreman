//! 第 4、5 關整關測試共用的現場：正式步驟表接上劇本、一支控制程式、一份假 GitHub、一個專案 repo 與它的假遠端，
//! 加上「等到停在哪一關」「照網頁現在畫的樣子按一顆」。每支自己的搗亂與斷言留在各自的檔裡。
//! 用的一方自己引 `exec_file`、`fake_gitleaks`、`http_common`、`kill_common`、`store_common`、`worker_common`。
#![allow(clippy::unwrap_used, clippy::expect_used, dead_code)]

use super::kill_common::Stage;
use super::{exec_file, fake_gitleaks, http_common};
use foreman::store::Read;
use foreman::worker::fake_ai::{RecordEvent, read_record};
use foreman::worker::message::read_order;
use foreman_core::decide::{Status, Why};
use foreman_core::table::{Body, parse};
use rusqlite::Connection;
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, BTreeSet};
use std::ffi::OsString;
use std::net::{SocketAddr, TcpStream};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::{Duration, Instant};

/// 網頁送出帶的鑰匙（測試自己寫進暫存資料檔，配對碼不經 AI）。
pub const KEY: &str = "5eed5eed5eed5eed5eed5eed5eed5eed5eed5eed5eed5eed5eed5eed5eed5eed";
/// 等工作走到下一步最多多久（假 AI 每格幾十毫秒、巡查每 100 毫秒；機器忙時放寬）。
pub const WAIT: Duration = Duration::from_secs(90);
pub fn root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
}

pub fn fixtures(name: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures")
        .join(name)
}

/// 劇本怎麼接：第 4 關那份打底，`over` 那個資料夾裡同名的蓋過它（只放不一樣的格）。
#[derive(Default)]
pub struct Script {
    pub over: Option<&'static str>,
    /// 劇本裡另外要換的 `{{名字}}`。
    pub fill: Vec<(&'static str, String)>,
    /// 起 `foreman run` 時多帶的環境變數。
    pub env: Vec<(String, OsString)>,
}

/// 測試裡直接叫的 git：不讀使用者的全域設定。
pub fn git(dir: &Path, args: &[&str]) -> String {
    let o = Command::new("git")
        .args(["-c", "user.name=測試", "-c", "user.email=t@example.com"])
        .args([
            "-c",
            "init.defaultBranch=main",
            "-c",
            "core.hooksPath=/dev/null",
        ])
        .args(args)
        .current_dir(dir)
        .env("GIT_CONFIG_GLOBAL", "/dev/null")
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .output()
        .unwrap();
    assert!(
        o.status.success(),
        "git {args:?}：{}",
        String::from_utf8_lossy(&o.stderr)
    );
    String::from_utf8(o.stdout).unwrap()
}

pub fn copy_dir(from: &Path, to: &Path) {
    std::fs::create_dir_all(to).unwrap();
    for e in std::fs::read_dir(from).unwrap() {
        let e = e.unwrap();
        let p = e.path();
        if p.is_dir() {
            copy_dir(&p, &to.join(e.file_name()));
        } else {
            // 正式表資料夾裡有能執行的檔（tables/checks/run.sh）：照規矩交給子程序複製。
            exec_file::copy(&p, &to.join(e.file_name()));
        }
    }
}

/// 把正式表整個資料夾複製到 `to`，每個 AI 格子的提示詞後面接上劇本（`{{DIR}}` 換成 `dir`），合併那格時限改 2 分鐘。
/// 正式表的 AI 格子與第 4 關的劇本檔要一一對上、`over` 不能有對不到格子的，對不上就紅：正式表改了格子，劇本要跟著改（`web-check.mjs` 也讀這份）。
pub fn copy_table(to: &Path, dir: &Path, implement_ms: u64, script: &Script) {
    copy_dir(&root().join("tables"), to);
    let path = to.join("code-change.toml");
    let text = std::fs::read_to_string(&path).unwrap();
    let table = parse(&text).unwrap_or_else(|p| panic!("{p:?}"));
    let ai: BTreeSet<(String, String)> = table
        .steps
        .iter()
        .filter_map(|s| match &s.body {
            Body::Ai { prompt, .. } => Some((s.id.clone(), prompt.clone())),
            _ => None,
        })
        .collect();
    let base = fixtures("stage-four");
    let mut files: BTreeMap<String, PathBuf> = BTreeMap::new();
    for folder in std::iter::once(base.clone()).chain(script.over.map(fixtures)) {
        for e in std::fs::read_dir(folder).unwrap() {
            let e = e.unwrap();
            files.insert(e.file_name().into_string().unwrap(), e.path());
        }
    }
    let scripts: BTreeSet<String> = files
        .keys()
        .filter_map(|n| n.strip_suffix(".txt").map(str::to_string))
        .collect();
    let ids: BTreeSet<String> = ai.iter().map(|(id, _)| id.clone()).collect();
    assert_eq!(
        ids, scripts,
        "正式表的 AI 格子跟 tests/fixtures/ 的劇本對不上：改了表要跟著改劇本"
    );
    let fill = |t: &str| {
        let t = t
            .replace("{{DIR}}", dir.to_str().unwrap())
            .replace("{{IMPLEMENT_MS}}", &implement_ms.to_string());
        let t = (script.fill.iter()).fold(t, |t, (k, v)| t.replace(&format!("{{{{{k}}}}}"), v));
        assert!(!t.contains("{{"), "劇本有沒換掉的名字：{t}");
        t
    };
    for (id, prompt) in &ai {
        let script = std::fs::read_to_string(&files[&format!("{id}.txt")]).unwrap();
        let p = to.join(prompt);
        let mut body = std::fs::read_to_string(&p).unwrap();
        body.push_str("\n\n");
        body.push_str(&fill(&script));
        std::fs::write(&p, body).unwrap();
    }
    for (name, from) in files.iter().filter(|(n, _)| n.ends_with(".turns")) {
        let turns = std::fs::read_to_string(from).unwrap();
        std::fs::write(dir.join(name), fill(&turns)).unwrap();
    }
    for png in [
        "phone.png",
        "desktop.png",
        "after-phone.png",
        "after-desktop.png",
    ] {
        std::fs::write(dir.join(png), std::fs::read(base.join(png)).unwrap()).unwrap();
    }
    // 合併那格一直回錯時要真的等到時限（時限前 1 分鐘停下），所以縮成 2 分鐘。
    assert_eq!(
        text.matches("timeout_min = 180\n").count(),
        1,
        "合併那格的時限"
    );
    std::fs::write(
        &path,
        text.replace("timeout_min = 180\n", "timeout_min = 2\n"),
    )
    .unwrap();
}

/// 一件工作的現場：一支控制程式、一份資料檔、一份假 GitHub、一個專案 repo 與它的假遠端。
pub struct Walk {
    pub stage: Stage,
    pub remote: PathBuf,
    pub job: i64,
    /// 步驟表每一格的名字（照順序）。
    pub steps: Vec<String>,
    pub at: SocketAddr,
}

impl Walk {
    pub fn new(name: &str, ui: bool, risk: &str, implement_ms: u64) -> Walk {
        Walk::with(name, ui, risk, implement_ms, |_| Script::default())
    }

    /// `script` 收現場的資料夾，回劇本怎麼接。`ui` 是真的，劇本改的 `sort.txt` 登記成畫面檔；不然登記成沒有畫面。
    pub fn with(
        name: &str,
        ui: bool,
        risk: &str,
        implement_ms: u64,
        script: impl FnOnce(&Stage) -> Script,
    ) -> Walk {
        let mut stage = Stage::new(name);
        let script = script(&stage);
        let dir = stage.dir.clone();
        let remote = dir.join("remote.git");
        std::fs::create_dir_all(&remote).unwrap();
        git(&remote, &["init", "-q", "--bare"]);
        let user = dir.join("user");
        std::fs::create_dir_all(user.join("scripts")).unwrap();
        std::fs::write(user.join("README.md"), "書單\n").unwrap();
        std::fs::write(
            user.join("scripts/check.sh"),
            "#!/bin/sh\nprintf '{\"format\":1,\"total\":1,\"red\":[],\"skipped\":[]}\\n' > \"$FOREMAN_REPORT\"\n",
        )
        .unwrap();
        git(&user, &["init", "-q"]);
        // 控制程式存提交讀的是這個 repo 的設定；CI 機器沒有全域的名字，沒寫在 repo 裡第一格就停。
        git(&user, &["config", "user.name", "使用者"]);
        git(&user, &["config", "user.email", "me@example.com"]);
        git(
            &user,
            &["update-index", "--add", "--chmod=+x", "scripts/check.sh"],
        );
        git(&user, &["add", "-A"]);
        git(&user, &["commit", "-q", "-m", "第一顆"]);
        git(
            &user,
            &["remote", "add", "origin", remote.to_str().unwrap()],
        );
        git(&user, &["push", "-q", "origin", "main"]);
        let tables = dir.join("tables");
        copy_table(&tables, &dir, implement_ms, &script);
        stage.run_env.extend(script.env);
        let steps = parse(&std::fs::read_to_string(tables.join("code-change.toml")).unwrap())
            .unwrap()
            .steps
            .iter()
            .map(|s| s.id.clone())
            .collect();
        // 配對：測試自己在暫存資料檔寫一把鑰匙（`web_press_http.rs` 同一種做法），配對碼不經 AI。
        let sha: String = Sha256::digest(KEY.as_bytes())
            .iter()
            .map(|b| format!("{b:02x}"))
            .collect();
        let c = Connection::open(&stage.db).unwrap();
        c.execute("INSERT INTO pair_keys (sha, at) VALUES (?1, 1)", [sha])
            .unwrap();
        c.execute("INSERT INTO web_state VALUES (1, 1, 1, NULL)", [])
            .unwrap();
        drop(c);
        let db = stage.db.to_str().unwrap().to_string();
        let mut set = vec!["project", "set", "demo", "--path", user.to_str().unwrap()];
        set.extend(["--branch", "main", "--checks", "scripts/check.sh"]);
        set.extend(match ui {
            true => &["--ui-paths", "sort.txt"][..],
            false => &["--no-ui"],
        });
        set.extend(["--db", &db]);
        cli(&set);
        // 推上去、開 PR 前查金鑰用的假 gitleaks（沒給的話每件停在推上去）。
        let gitleaks = dir.join("gitleaks");
        exec_file::write(&gitleaks, fake_gitleaks::DECOY);
        stage.extra_args = ["--github", "fake", "--github-poll-ms", "50"]
            .map(Into::into)
            .to_vec();
        stage.extra_args.push("--gitleaks".into());
        stage.extra_args.push(gitleaks.into_os_string());
        stage.start_run();
        let at = stage.web();
        // 登記時自己排了一件「查專案」：控制程式起來才會查，查過了才開得了工作。
        let until = Instant::now() + WAIT;
        loop {
            let said = cli(&["project", "list", "demo", "--db", &db]);
            if said.contains("可以開工作（") {
                break;
            }
            assert!(
                Instant::now() < until && !said.contains("還不能開工作，缺"),
                "練習專案沒查過：{said}\n{}",
                stage.output(stage.started)
            );
            std::thread::sleep(Duration::from_millis(50));
        }
        let ui = format!("touches_ui={ui}");
        let risk = format!("risk={risk}");
        let said = cli(&[
            "job",
            "new",
            tables.join("code-change.toml").to_str().unwrap(),
            "--project",
            "demo",
            "--title",
            "書單頁依出版年排",
            "--purpose",
            "書單能照出版年看",
            "--given",
            &ui,
            "--given",
            &risk,
            "--risk-why",
            "只改書單頁",
            "--now",
            "--db",
            &db,
        ]);
        let job = (said.split_once("工作 "))
            .and_then(|(_, t)| t.split(|c: char| !c.is_ascii_digit()).next())
            .and_then(|n| n.parse().ok())
            .unwrap_or_else(|| panic!("開工作沒印出編號：{said}"));
        Walk {
            stage,
            remote,
            job,
            steps,
            at,
        }
    }

    /// 控制程式那份（放鎖檔的地方）。
    pub fn control(&self) -> PathBuf {
        let mut p = self.stage.db.as_os_str().to_owned();
        p.push("-repos");
        PathBuf::from(p).join(format!("j{}", self.job))
    }

    pub fn ai_dir(&self) -> PathBuf {
        let mut p = self.stage.db.as_os_str().to_owned();
        p.push("-work");
        PathBuf::from(p).join(format!("j{}", self.job))
    }

    pub fn hub(&self) -> PathBuf {
        let mut p = self.stage.db.as_os_str().to_owned();
        p.push("-github.json");
        PathBuf::from(p)
    }

    pub fn hub_set(&self, f: impl FnOnce(&mut foreman::github::fake::State)) {
        foreman::github::fake::with_state(&self.hub(), f).unwrap();
    }

    pub fn calls(&self, word: &str) -> usize {
        let s = foreman::github::fake::read(&self.hub()).unwrap();
        s.calls.iter().filter(|c| c.starts_with(word)).count()
    }

    /// 放一個殘留的鎖檔（學 git 做到一半被砍掉）。
    pub fn lock(&self) {
        let lock = self.control().join(".git/index.lock");
        assert!(lock.parent().unwrap().is_dir(), "控制程式那份還沒開");
        std::fs::write(lock, b"").unwrap();
    }

    pub fn status(&self) -> Status {
        match self.stage.reader.job(self.job).unwrap() {
            Some(Read::Ok(r)) => r.row.job.status,
            other => panic!("工作讀不出來：{other:?}"),
        }
    }

    /// 現在停在／在做哪一格的名字；做完是「done」。
    pub fn at_step(&self) -> String {
        match self.status() {
            Status::Running { step, .. }
            | Status::WaitingYou { step, .. }
            | Status::Ready { step }
            | Status::WaitingChildren { step, .. }
            | Status::Halted { step } => self.steps[step].clone(),
            Status::Done => "done".to_string(),
            other => format!("{other:?}"),
        }
    }

    /// 控制程式這時接得上網頁嗎（被砍、還沒重起時接不上）。
    pub fn up(&self) -> bool {
        self.stage.current.is_some() && TcpStream::connect(self.at).is_ok()
    }

    pub fn row(&self) -> Value {
        let h = http_common::home(self.at, Some(KEY));
        let jobs = h["jobs"].as_array().unwrap();
        jobs.iter().find(|j| j["id"] == self.job).unwrap().clone()
    }

    pub fn panel(&self) -> Value {
        http_common::get(self.at, &format!("/api/panel?job={}", self.job)).json()
    }

    pub fn explain(&self) -> String {
        format!(
            "停在 {}（{:?}）\n控制程式第 {} 支印的：\n{}",
            self.at_step(),
            self.status(),
            self.stage.started,
            self.stage.output(self.stage.started)
        )
    }

    /// 等到 `ok` 成立（每段先看該不該重起控制程式）；`Failed`、`Broken` 不會自己好，當場紅。
    pub fn wait(&mut self, what: &str, mut ok: impl FnMut(&Walk) -> bool) {
        let until = Instant::now() + WAIT;
        loop {
            self.stage.restart_if_due();
            if ok(self) {
                return;
            }
            // 停成沒做完、不過的不會自己好（乙那件自己等，不走這裡）：當場紅，不等到時間到。
            if let Status::WaitingYou {
                why: Why::Broken { .. } | Why::Failed { .. },
                ..
            } = self.status()
            {
                panic!("等{what}時停下了：{}", self.explain());
            }
            assert!(Instant::now() < until, "等不到{what}：{}", self.explain());
            self.stage.nap(Duration::from_millis(50));
        }
    }

    /// 等到網頁上停在這種關卡（`you.kind`）。
    pub fn wait_kind(&mut self, kind: &str) -> Value {
        self.wait(&format!("網頁停在 {kind}"), |w| {
            w.up() && w.row()["you"]["kind"] == kind
        });
        self.row()
    }

    pub fn wait_step(&mut self, id: &str) {
        self.wait(&format!("走到 {id}"), |w| w.at_step() == id);
    }

    /// 照網頁現在畫的樣子按一顆：版本號、`check` 都抄整包裡的。
    pub fn press(&self, button: &str, action: &str, input: Value) -> Value {
        let job = self.row();
        assert_eq!(
            job["buttons"][button]["can"], true,
            "{button} 按不動：{job}"
        );
        let body = json!({
            "format": 4, "button": button, "action": action, "job": job["id"],
            "version": job["version"], "check": job["buttons"][button]["check"], "input": input,
        });
        let r = http_common::post(self.at, "/api/press", Some(KEY), &body);
        assert_eq!(r.code, 200, "{}", String::from_utf8_lossy(&r.body));
        let reply = r.json();
        assert_eq!(reply["ok"], true, "按 {button} {action}：{reply}");
        reply
    }

    /// 這件每次執行的派工單（照執行編號），沒有派工單的（程式格子）跳過。
    pub fn orders(&self) -> Vec<foreman::worker::message::Order> {
        let runs = foreman::cmd_run::runs_dir(&self.stage.db);
        (1..200)
            .filter_map(|r| {
                read_order(&runs.join(format!("j{}-r{r}", self.job)))
                    .ok()
                    .flatten()
            })
            .collect()
    }

    /// 某一格的 AI 起了幾次（起落紀錄的 `start`，對回派工單的格子名）。
    pub fn ai_starts(&self, step: &str) -> usize {
        let runs: BTreeSet<u64> = self
            .orders()
            .into_iter()
            .filter(|o| o.step_name == step)
            .map(|o| o.run)
            .collect();
        read_record(&self.stage.record)
            .unwrap()
            .iter()
            .filter(|e| e.event == RecordEvent::Start && runs.contains(&e.run))
            .count()
    }
}

pub fn cli(args: &[&str]) -> String {
    let out = Command::new(env!("CARGO_BIN_EXE_foreman"))
        .args(args)
        .output()
        .unwrap();
    let text = String::from_utf8_lossy(&out.stdout).to_string();
    assert!(
        out.status.success(),
        "foreman {args:?}：{text}{}",
        String::from_utf8_lossy(&out.stderr)
    );
    text
}
