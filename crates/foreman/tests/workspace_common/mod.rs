//! 碰程式碼那四個動作（開資料夾、開分支、取回、收尾）的測試共用：造一個使用者的 repo 與它的「遠端」（同一台機器上的一份空 repo，
//! 用路徑當網址）、組派工單、直接叫動作、把資料夾整個記成指紋比前後。
//!
//! 造 repo、查結果用的 git 在測試裡直接叫（`sh_git`），環境跟使用者的全域設定隔開；被測的動作照正式的寫法走 `workspace/git.rs`。
#![allow(clippy::unwrap_used, clippy::expect_used, dead_code)]

// 同一支測試同時引兩個共用模組時 scratch 會編兩份：各自有清單與 panic hook（hook 串起來、各記各的），行為一樣。
#[allow(clippy::duplicate_mod)]
#[path = "../scratch/mod.rs"]
pub mod scratch;

// 同一支測試同時引兩個共用模組時 exec_file 會編兩份：只有兩個函式、沒有狀態，行為一樣。
#[allow(clippy::duplicate_mod)]
#[path = "../exec_file/mod.rs"]
pub mod exec_file;

// 假 gitleaks（推送、開 PR、放棄收尾前查金鑰要用）。
#[allow(clippy::duplicate_mod)]
#[path = "../fake_gitleaks/mod.rs"]
pub mod fake_gitleaks;

pub mod no_machine;
pub mod unit;

use foreman::engine::program::github::{merge, open_pr, push, wait_ci};
use foreman::engine::program::message::{
    FORMAT, OrderGithub, OrderWorkspace, PrSaid, ProgramOrder, ProgramOutcome,
};
use foreman::engine::program::workspace::{branch, ci, cleanup, collect, open};
use foreman::store::{JobId, Project};
use foreman::workspace::Places;
use sha2::{Digest, Sha256};
use std::collections::BTreeMap;
use std::os::unix::fs::MetadataExt;
use std::path::{Path, PathBuf};
use std::process::Command;

/// 測試裡直接叫的 git：不讀使用者的全域設定，固定作者。失敗就紅，回標準輸出。
pub fn sh_git(dir: &Path, args: &[&str]) -> String {
    let o = Command::new("git")
        .args([
            "-c",
            "user.name=測試",
            "-c",
            "user.email=t@example.com",
            "-c",
            "init.defaultBranch=main",
            "-c",
            "core.hooksPath=/dev/null",
            "-c",
            "protocol.file.allow=always",
        ])
        .args(args)
        .current_dir(dir)
        .env("GIT_CONFIG_GLOBAL", "/dev/null")
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .env("LC_ALL", "C")
        .output()
        .unwrap();
    assert!(
        o.status.success(),
        "git {args:?} 在 {}：{}",
        dir.display(),
        String::from_utf8_lossy(&o.stderr)
    );
    String::from_utf8(o.stdout).unwrap()
}

/// 一個場地：使用者的 repo（`user`，有提交與設好的姓名信箱）、它的遠端（`remote`，裸的 repo）、放兩份資料夾的上層。
pub struct Site {
    pub dir: PathBuf,
    pub user: PathBuf,
    pub remote: PathBuf,
    pub places: Places,
}

/// 造場地。使用者的 repo 有 `README.md`、`src/lib.rs`、`.gitignore`（略過 `target/`）、可執行的 `run.sh`，
/// 推上遠端的 `main`。
pub fn site(name: &str) -> Site {
    let dir = scratch::make("foreman-ws", name).canonicalize().unwrap();
    let remote = dir.join("remote.git");
    std::fs::create_dir_all(&remote).unwrap();
    sh_git(&remote, &["init", "-q", "--bare"]);
    let user = dir.join("user");
    std::fs::create_dir_all(user.join("src")).unwrap();
    std::fs::write(user.join("README.md"), "示範 repo\n").unwrap();
    std::fs::write(user.join("src/lib.rs"), "pub fn a() {}\n").unwrap();
    std::fs::write(user.join(".gitignore"), "target/\n").unwrap();
    write_exec(&user.join("run.sh"), "#!/bin/sh\necho hi\n");
    sh_git(&user, &["init", "-q"]);
    sh_git(&user, &["config", "user.name", "使用者"]);
    sh_git(&user, &["config", "user.email", "me@example.com"]);
    // git 自己在背景整理時會留一下鎖檔，比「一個檔都沒動」的測試會時好時壞。
    sh_git(&user, &["config", "maintenance.auto", "false"]);
    sh_git(&user, &["config", "gc.auto", "0"]);
    sh_git(&user, &["add", "-A"]);
    sh_git(&user, &["commit", "-q", "-m", "第一顆"]);
    sh_git(
        &user,
        &["remote", "add", "origin", remote.to_str().unwrap()],
    );
    sh_git(&user, &["push", "-q", "origin", "main"]);
    let places = Places::beside_work(&dir.join("db-work"));
    write_exec(&dir.join("gitleaks"), fake_gitleaks::DECOY);
    Site {
        dir,
        user,
        remote,
        places,
    }
}

/// 寫一支能執行的檔（交給子程序寫，理由見 `exec_file`）。
pub fn write_exec(path: &Path, text: &str) {
    exec_file::write(path, text);
}

impl Site {
    pub fn project(&self) -> Project {
        Project {
            name: "demo".to_string(),
            path: self.user.to_str().unwrap().to_string(),
            remote: Some(self.remote.to_str().unwrap().to_string()),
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

    pub fn ai(&self, job: JobId) -> PathBuf {
        self.places.ai(job)
    }

    /// 場地裡那支假 gitleaks（`fake_gitleaks::DECOY`）。
    pub fn gitleaks(&self) -> PathBuf {
        self.dir.join("gitleaks")
    }

    pub fn control(&self, job: JobId) -> PathBuf {
        self.places.control(job)
    }

    /// 控制程式那份放主分支記號的資料夾換成捷徑：記號整理不了。
    pub fn link_mains(&self, job: JobId) {
        let mains = self.control(job).join(".git/refs/remotes/origin");
        let aside = self.dir.join("mains");
        std::fs::rename(&mains, &aside).unwrap();
        std::os::unix::fs::symlink(&aside, &mains).unwrap();
    }

    /// 一張派工單：`action` 是四個動作之一，`run` 是執行編號（換編號＝被砍後重派）。
    pub fn order(&self, job: JobId, run: u64, action: &str) -> ProgramOrder {
        ProgramOrder {
            format: FORMAT,
            job,
            run,
            step_name: action.to_string(),
            entry: 1,
            key: format!("{job}:{action}:1"),
            action: action.to_string(),
            script: None,
            checks: Vec::new(),
            only: Vec::new(),
            pick: Vec::new(),
            flaky_before: Vec::new(),
            // 2026-12-17 中午（台北時間）：分支名是 foreman/1217-<工作>。
            started_at: 1_797_480_000_000,
            deadline: None,
            sets: if action == "collect-changes" {
                vec!["changed_lines".to_string()]
            } else {
                Vec::new()
            },
            beat_every_ms: None,
            workspace: Some(OrderWorkspace {
                project: self.project(),
                ai: self.ai(job),
                control: self.control(job),
                title: format!("工作 {job} 的標題"),
                pr: None,
                staging: None,
                take_in: false,
                no_judging: false,
                github: None,
                dropped: None,
            }),
            outbound: Some(fake_gitleaks::spec(&self.gitleaks())),
            decoy: None,
            path_prepend: None,
            said_title: None,
            checks_lock: None,
            dir: None,
            watch: None,
        }
    }

    /// 直接叫一個動作做完（中間不砍）。
    pub fn act(&self, job: JobId, run: u64, action: &str) -> ProgramOutcome {
        let order = self.order(job, run, action);
        act_with(&order, &mut |_| Ok(())).unwrap_or_else(|e| panic!("{action} 出錯：{e}"))
    }

    /// 開資料夾、開分支都做完。
    pub fn opened(&self, job: JobId) {
        assert_passed(self.act(job, 1, "open-workspace"));
        assert_passed(self.act(job, 2, "open-branch"));
    }

    /// 把控制程式那份現在的工作分支推上遠端（同名），回推上去的那一版。
    pub fn push(&self, job: JobId) -> String {
        let control = self.control(job);
        let b = foreman::workspace::branch(&control).unwrap().unwrap();
        sh_git(
            &control,
            &["push", "-q", "origin", &format!("HEAD:refs/heads/{b}")],
        );
        sh_git(&control, &["rev-parse", "HEAD"]).trim().to_string()
    }

    /// 遠端上某條分支在哪一版；不在回 `None`。
    pub fn remote_branch(&self, b: &str) -> Option<String> {
        let o = Command::new("git")
            .args(["rev-parse", "--verify", "-q", &format!("refs/heads/{b}")])
            .current_dir(&self.remote)
            .env("GIT_CONFIG_GLOBAL", "/dev/null")
            .output()
            .unwrap();
        o.status
            .success()
            .then(|| String::from_utf8(o.stdout).unwrap().trim().to_string())
    }

    /// 控制程式那份工作分支上的提交數（從主分支分岔起算）。
    pub fn commits(&self, job: JobId) -> usize {
        let out = sh_git(
            &self.control(job),
            &["rev-list", "--count", "origin/main..HEAD"],
        );
        out.trim().parse().unwrap()
    }

    /// 控制程式那份工作分支上最新那顆的檔案清單：路徑 → (模式, 內容)。
    pub fn branch_files(&self, job: JobId) -> BTreeMap<String, (String, String)> {
        let control = self.control(job);
        let list = sh_git(&control, &["ls-tree", "-r", "-z", "HEAD"]);
        let mut out = BTreeMap::new();
        for row in list.split('\0').filter(|r| !r.is_empty()) {
            let (meta, path) = row.split_once('\t').unwrap();
            let parts: Vec<&str> = meta.split(' ').collect();
            let content = sh_git(&control, &["cat-file", "-p", parts[2]]);
            out.insert(path.to_string(), (parts[0].to_string(), content));
        }
        out
    }
}

impl Site {
    /// 假 GitHub 的狀態檔（場地裡）。
    pub fn hub(&self) -> PathBuf {
        self.dir.join("fake-github.json")
    }

    /// GitHub 那四格的派工單：假 GitHub、每 10 毫秒查一次、2 秒沒有檢查算沒有、時限 2 分鐘後。
    /// `pr` 是資料檔裡的那一列（沒開過是 `None`），`approved` 是你同意的那幾版（合併那格用）。
    pub fn gh_order(
        &self,
        job: JobId,
        run: u64,
        action: &str,
        pr: Option<PrSaid>,
        approved: &[&str],
    ) -> ProgramOrder {
        let mut o = self.order(job, run, action);
        o.sets = Vec::new();
        o.deadline = Some(now_ms() + 120_000);
        let ws = o.workspace.as_mut().unwrap();
        ws.github = Some(OrderGithub {
            repo: "fake/demo".to_string(),
            fake: Some(self.hub()),
            pr,
            body: (action == "open-pr").then(|| format!("工作 {job} 的內文 r{run}")),
            title: None,
            issue: None,
            approved: approved.iter().map(|a| (*a).to_string()).collect(),
            agreed: None,
            carried_allowed: action == "merge",
            only_you: Vec::new(),
            pressed: None,
            through: None,
            own: None,
            // 當成使用者看過現在這份 `.github/` 改動；要驗沒看過的，測試自己改這一欄。
            looked: if action == "push-branch" {
                ci::fingerprint(&self.control(job), "main").unwrap_or_default()
            } else {
                String::new()
            },
            asks_ci: false,
            local: None,
            local_red: None,
            local_only: false,
            poll_ms: Some(10),
            no_checks_ms: Some(2_000),
            errors_ms: None,
            waiting: None,
            left: Vec::new(),
        });
        o
    }

    /// 直接叫一個 GitHub 那四格的動作做完（中間不砍）。
    pub fn gh_act(&self, order: &ProgramOrder) -> ProgramOutcome {
        act_with(order, &mut |_| Ok(())).unwrap_or_else(|e| panic!("{} 出錯：{e}", order.action))
    }

    /// 開資料夾、開分支、AI 改一個檔、取回：控制程式那份的工作分支上有一顆提交。回那一顆。
    pub fn coded(&self, job: JobId, text: &str) -> String {
        self.opened(job);
        std::fs::write(self.ai(job).join("src/lib.rs"), text).unwrap();
        assert_passed(self.act(job, 3, "collect-changes"));
        sh_git(&self.control(job), &["rev-parse", "HEAD"])
            .trim()
            .to_string()
    }

    /// 假 GitHub 上從 `b` 開的一張 PR。`merged` 是合併的那一版（合進 main）；沒有就是開著。
    pub fn hub_pr(&self, number: i64, b: &str, merged: Option<&str>) {
        self.hub_set(|st| {
            st.prs.push(foreman::github::fake::FakePr {
                repo: "fake/demo".to_string(),
                number,
                head_ref: b.to_string(),
                base: "main".to_string(),
                title: "標題".to_string(),
                body: String::new(),
                state: if merged.is_some() { "MERGED" } else { "OPEN" }.to_string(),
                merged_head: merged.map(str::to_string),
                shown: None,
                lagged: 0,
                comments: Vec::new(),
            });
        });
    }

    /// 改假 GitHub 的狀態（演毛病）。
    pub fn hub_set(&self, f: impl FnOnce(&mut foreman::github::fake::State)) {
        foreman::github::fake::with_state(&self.hub(), f).unwrap();
    }

    pub fn hub_state(&self) -> foreman::github::fake::State {
        foreman::github::fake::read(&self.hub()).unwrap()
    }

    /// 在主分支上直接多一個提交（學別件工作先合進去）：照 `files` 改，內容是 `None` 的刪掉。回那一個提交。
    pub fn on_main(&self, tag: &str, files: &[(&str, Option<&[u8]>)]) -> String {
        let tmp = self.dir.join(format!("main-{tag}"));
        let _ = std::fs::remove_dir_all(&tmp);
        sh_git(
            &self.dir,
            &[
                "clone",
                "-q",
                "-b",
                "main",
                self.remote.to_str().unwrap(),
                tmp.to_str().unwrap(),
            ],
        );
        for (p, body) in files {
            let full = tmp.join(p);
            match body {
                Some(b) => {
                    std::fs::create_dir_all(full.parent().unwrap()).unwrap();
                    std::fs::write(full, b).unwrap();
                }
                None => std::fs::remove_file(full).unwrap(),
            }
        }
        sh_git(&tmp, &["add", "-A", "-f"]);
        sh_git(
            &tmp,
            &["commit", "-q", "-m", &format!("別件先合進主分支 {tag}")],
        );
        sh_git(&tmp, &["push", "-q", "origin", "main"]);
        sh_git(&tmp, &["rev-parse", "HEAD"]).trim().to_string()
    }

    /// 在遠端的某條分支上直接多一顆提交（學別人推的）：內容加一個檔。回那一顆。
    pub fn push_other(&self, b: &str, file: &str) -> String {
        self.push_other_with(b, file, "別人加的\n", "別人推的")
    }

    /// 同上，指定檔案內容與提交說明。
    pub fn push_other_with(&self, b: &str, file: &str, text: &str, message: &str) -> String {
        let tmp = self.other_clone(b, file);
        std::fs::create_dir_all(tmp.join(file).parent().unwrap()).unwrap();
        std::fs::write(tmp.join(file), text).unwrap();
        self.push_from(&tmp, b, message)
    }

    /// 別人電腦上的那一份：另外 clone 一次、切在 `b`。
    pub fn other_clone(&self, b: &str, file: &str) -> PathBuf {
        let tmp = self.dir.join(format!("other-{file}"));
        let _ = std::fs::remove_dir_all(&tmp);
        sh_git(
            &self.dir,
            &[
                "clone",
                "-q",
                "-b",
                b,
                self.remote.to_str().unwrap(),
                tmp.to_str().unwrap(),
            ],
        );
        tmp
    }

    /// 別人那一份裡改好的存成一個提交推上去。回那一個提交。
    pub fn push_from(&self, tmp: &Path, b: &str, message: &str) -> String {
        sh_git(tmp, &["add", "-A", "-f"]);
        sh_git(tmp, &["commit", "-q", "-m", message]);
        sh_git(tmp, &["push", "-q", "origin", b]);
        sh_git(tmp, &["rev-parse", "HEAD"]).trim().to_string()
    }

    /// 遠端的某條分支直接換到 `to`（學有人把提交從 PR 拿掉）。
    pub fn reset_remote(&self, b: &str, to: &str) {
        sh_git(
            &self.remote,
            &["update-ref", &format!("refs/heads/{b}"), to],
        );
    }
}

/// 改控制程式那份加速用的提交索引（`.git/objects/info/commit-graph`）：讓主分支看起來是從 `HEAD` 長出來的。
/// ref 與提交本身都沒動。主分支要有兩個以上的提交。
pub fn bend_commit_graph(control: &Path) {
    let at = |rev: &str| sh_git(control, &["rev-parse", rev]).trim().to_string();
    let main = "refs/remotes/origin/main";
    let (tip, before, work) = (at(main), at(&format!("{main}~1")), at("HEAD"));
    sh_git(control, &["commit-graph", "write", "--reachable"]);
    let file = control.join(".git/objects/info/commit-graph");
    let mut d = std::fs::read(&file).unwrap();
    let be = |b: &[u8]| b.iter().fold(0usize, |n, x| (n << 8) | usize::from(*x));
    // 開頭 8 位元組（第 7 個是有幾段），接著每段 12 位元組：4 個字的名字、8 位元組的位置。
    let chunk = |d: &[u8], name: &[u8]| {
        (0..usize::from(d[6]))
            .map(|i| &d[8 + 12 * i..20 + 12 * i])
            .find(|row| &row[..4] == name)
            .map(|row| be(&row[4..]))
    };
    let (ids, data) = (chunk(&d, b"OIDL").unwrap(), chunk(&d, b"CDAT").unwrap());
    let fanout = chunk(&d, b"OIDF").unwrap();
    let count = be(&d[fanout + 1020..fanout + 1024]);
    let hex = |b: &[u8]| b.iter().map(|x| format!("{x:02x}")).collect::<String>();
    let nth = |d: &[u8], sha: &str| {
        (0..count)
            .find(|i| hex(&d[ids + 20 * i..ids + 20 * i + 20]) == sha)
            .unwrap()
    };
    // 每個提交 36 位元組：內容 20、兩個上一個各 4、第幾代與時間 8。
    let put = |d: &mut Vec<u8>, pos: usize, bytes: &[u8]| {
        d[pos..pos + bytes.len()].copy_from_slice(bytes);
    };
    let work_nth = nth(&d, &work);
    let row = |i: usize| data + 36 * i;
    let before_row = row(nth(&d, &before));
    put(&mut d, before_row + 20, &(work_nth as u32).to_be_bytes());
    put(&mut d, row(work_nth) + 20, &0x7000_0000u32.to_be_bytes());
    let newer = chunk(&d, b"GDA2");
    for (k, sha) in [&work, &before, &tip].into_iter().enumerate() {
        let (i, k) = (nth(&d, sha), k as u64);
        let age = ((k + 1) << 34) | (1_766_000_000 + k);
        put(&mut d, row(i) + 28, &age.to_be_bytes());
        if let Some(g) = newer {
            put(&mut d, g + 4 * i, &[0; 4]);
        }
    }
    // git 寫出來的是唯讀的：換一個檔，不改原本那個。
    std::fs::remove_file(&file).unwrap();
    std::fs::write(&file, d).unwrap();
    // 一般的 git 信它，當成工作分支上沒有自己的提交：這裡真的改到了。
    assert_eq!(sh_git(control, &["rev-list", "HEAD", "--not", main]), "");
}

/// 現在幾點（毫秒）。
pub fn now_ms() -> i64 {
    foreman::worker::run::now_ms()
}

/// 過的時候交回的 PR；沒交或不是過就紅。
pub fn pr_of(o: &ProgramOutcome) -> PrSaid {
    match o {
        ProgramOutcome::Passed { pr: Some(pr), .. }
        | ProgramOutcome::Failed { pr: Some(pr), .. } => pr.clone(),
        other => panic!("該交回 PR：{other:?}"),
    }
}

pub fn act_with(
    order: &ProgramOrder,
    mark: &mut dyn FnMut(&str) -> Result<(), String>,
) -> Result<ProgramOutcome, String> {
    match order.action.as_str() {
        "open-workspace" => open::run(order, mark),
        "open-branch" => branch::run(order, mark),
        "collect-changes" => collect::run(order, mark).map(|d| d.outcome),
        "cleanup" => cleanup::run(order, mark),
        "push-branch" => push::run(order, mark),
        "open-pr" => open_pr::run(order, mark),
        "wait-ci" => wait_ci::run(order, mark).map(|d| d.outcome),
        "merge" => merge::run(order, mark).map(|d| d.outcome),
        other => panic!("不認得的動作 {other}"),
    }
}

pub fn assert_passed(o: ProgramOutcome) {
    assert!(matches!(o, ProgramOutcome::Passed { .. }), "該過：{o:?}");
}

/// 「沒做完」的原因；不是沒做完就紅。
pub fn broken(o: ProgramOutcome) -> String {
    match o {
        ProgramOutcome::Broken { reason, .. } => reason,
        other => panic!("該是沒做完：{other:?}"),
    }
}

/// 「不過」的原因；不是不過就紅。
pub fn failed(o: ProgramOutcome) -> String {
    match o {
        ProgramOutcome::Failed { reason, .. } => reason,
        other => panic!("該是不過：{other:?}"),
    }
}

/// 取回交的改了幾行。
pub fn lines_of(o: &ProgramOutcome) -> i64 {
    match o {
        ProgramOutcome::Passed { facts, .. } => match facts.get("changed_lines") {
            Some(foreman_core::table::Value::Int(n)) => *n,
            other => panic!("取回沒交改了幾行：{other:?}"),
        },
        other => panic!("取回該過：{other:?}"),
    }
}

/// 整個資料夾（含 `.git`）每一項的指紋：路徑 → 種類、權限、內容雜湊（捷徑記指到哪）。比前後就知道動過沒。
pub fn fingerprint(root: &Path) -> BTreeMap<String, String> {
    let mut out = BTreeMap::new();
    let mut todo = vec![root.to_path_buf()];
    while let Some(dir) = todo.pop() {
        for entry in std::fs::read_dir(&dir).unwrap() {
            let entry = entry.unwrap();
            let path = entry.path();
            let rel = path
                .strip_prefix(root)
                .unwrap()
                .to_string_lossy()
                .into_owned();
            let meta = std::fs::symlink_metadata(&path).unwrap();
            let mode = meta.mode() & 0o7777;
            let what = if meta.file_type().is_symlink() {
                format!("捷徑→{}", std::fs::read_link(&path).unwrap().display())
            } else if meta.is_dir() {
                todo.push(path);
                format!("資料夾 {mode:o}")
            } else {
                let hash: String = Sha256::digest(std::fs::read(&path).unwrap())
                    .iter()
                    .map(|b| format!("{b:02x}"))
                    .collect();
                format!("檔 {mode:o} {hash}")
            };
            out.insert(rel, what);
        }
    }
    out
}

/// 資料夾裡（不含 `.git` 與 `target/`）的一般檔：路徑 → 內容。
pub fn files(root: &Path) -> BTreeMap<String, String> {
    fingerprint(root)
        .into_iter()
        .filter(|(p, what)| {
            !(p == ".git" || p.starts_with(".git/") || p.starts_with("target"))
                && what.starts_with("檔")
        })
        .map(|(p, _)| {
            let text = String::from_utf8_lossy(&std::fs::read(root.join(&p)).unwrap()).into_owned();
            (p, text)
        })
        .collect()
}
