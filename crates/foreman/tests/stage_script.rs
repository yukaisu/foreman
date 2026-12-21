//! 守 `scripts/stage.sh`（測試環境的裝、換版、換正式版）：
//! - promote 只換「測試環境全部過、工作樹乾淨、已經進主分支」的 commit；任一不成立時不叫 cargo、不叫系統重起服務。
//! - 重起後只看這次啟動的紀錄：只有舊的那次啟動印過「巡查開始」、或這次有「對不上收掉」都算失敗。
//! - deploy 跑完時正式服務檔或它的執行檔變了，結束碼 1。
//! - README「換新版之前先試跑」的指令行，每一行都出現在 promote 裡（換版步驟的正本是 stage.sh，兩邊釘在一起）。
//! - 推上 GitHub 前查金鑰的 gitleaks：deploy、promote 一開始就找（正式服務檔 → `FOREMAN_STAGE_GITLEAKS` → PATH），
//!   找不到就停、什麼都沒裝；找到了，裝好新版之後、重起之前叫新版 `service add-gitleaks` 補進服務檔。
//!   「補完指紋對得上」不在這裡驗（假的 foreman 只記一行），在 `tests/service_install.rs`。
//!
//! 邊界：腳本複製到這支測試自己的暫存 git repo（系統暫存區）（另建一個光禿 repo 當 origin）再跑；PATH 前面放假的
//! `cargo`、`systemctl`、`journalctl`，被叫到就在記錄檔寫一行，不碰真的服務與 `~/.cargo`（HOME 也換掉）。
//! 保護不到：setup（要真的 gh、Claude Code、常駐服務，靠真的裝一次）、真的系統紀錄長什麼樣（靠真的 deploy 一次）。
#![allow(clippy::unwrap_used, clippy::expect_used)]

#[path = "exec_file/mod.rs"]
mod exec_file;
#[path = "scratch/mod.rs"]
mod scratch;

use std::path::{Path, PathBuf};
use std::process::Command;

const CARGO: &str = r##"#!/bin/sh
echo "cargo $*" >> "$LOG"
case "$1" in
build) mkdir -p target/release && cp "$FAKE_FOREMAN" target/release/foreman ;;
install)
  root=; prev=
  for a in "$@"; do [ "$prev" = --root ] && root=$a; prev=$a; done
  mkdir -p "${root:-$HOME/.cargo}/bin" && cp "$FAKE_FOREMAN" "${root:-$HOME/.cargo}/bin/foreman" ;;
esac
"##;

/// `NOT_STAGE` 有值時 `stage check` 回 1（資料檔不是測試環境的）。
const FOREMAN: &str = r##"#!/bin/sh
echo "foreman $*" >> "$LOG"
[ "$1 $2" = "stage check" ] && [ -n "$NOT_STAGE" ] && exit 1
exit 0
"##;

/// `show -p InvocationID --value <服務>` 回現在的啟動編號；`restart` 換一個新的。
const SYSTEMCTL: &str = r##"#!/bin/sh
echo "systemctl $*" >> "$LOG"
case "$2" in
show) cat "$STATE/inv" ;;
restart)
  echo "new-$$" > "$STATE/inv"
  [ -n "$TOUCH_PROD" ] && echo "# 被改了" >> "$FOREMAN_STAGE_PROD_UNIT"
  : ;;
is-active) echo active ;;
esac
"##;

/// `JOURNAL`：`new` 這次啟動印巡查開始與接回；`old-only` 只有舊的那次啟動有；`mismatch` 這次有對不上收掉。
/// 用 `-u` 看整個服務的紀錄時，一律只印舊的那次（腳本改回看全部紀錄就會被舊的那句騙過）。
const JOURNALCTL: &str = r##"#!/bin/sh
echo "journalctl $*" >> "$LOG"
id=; unit=
for a in "$@"; do case "$a" in _SYSTEMD_INVOCATION_ID=*) id=${a#*=} ;; -u) unit=1 ;; esac; done
old() { echo "巡查開始：舊的那次"; echo "第 1 輪：接回工人 1 個"; }
if [ -n "$unit" ]; then old; exit 0; fi
if [ "$id" = old-id ]; then old; exit 0; fi
[ "$id" = "$(cat "$STATE/inv")" ] || exit 0
case "$JOURNAL" in
new) echo "巡查開始：這次"; echo "第 1 輪：接回工人 2 個" ;;
mismatch) echo "巡查開始：這次"; echo "第 1 輪：對不上收掉 1 個" ;;
esac
"##;

struct Site {
    dir: PathBuf,
}

struct Ran {
    code: Option<i32>,
    all: String,
    log: String,
}

impl Site {
    /// 暫存 repo（main 已推到 origin）、假指令、假的正式服務檔、測試環境資料夾（有資料檔）。
    fn new(test: &str) -> Site {
        // 放系統暫存區、不放 repo 底下的 target/：這裡要 git commit，放在 repo 裡面會被當成那個 repo 的一部分。
        let dir = scratch::make("foreman-ws", &format!("stage-{test}"))
            .canonicalize()
            .unwrap();
        for sub in [
            "repo/scripts",
            "repo/tables",
            "fake",
            "state",
            "home",
            "prod/bin",
            "stage",
            "tools",
        ] {
            std::fs::create_dir_all(dir.join(sub)).unwrap();
        }
        let script = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../scripts/stage.sh");
        exec_file::copy(&script, &dir.join("repo/scripts/stage.sh"));
        std::fs::write(dir.join("repo/tables/code-change.toml"), "# 表\n").unwrap();
        // 跟真的 repo 一樣不追蹤 target/：promote 編出來的執行檔不算沒提交的改動。
        std::fs::write(dir.join("repo/.gitignore"), "/target/\n").unwrap();
        for (name, text) in [
            ("cargo", CARGO),
            ("foreman", FOREMAN),
            ("systemctl", SYSTEMCTL),
            ("journalctl", JOURNALCTL),
        ] {
            exec_file::write(&dir.join("fake").join(name), text);
        }
        exec_file::write(&dir.join("prod/bin/foreman"), "#!/bin/sh\n# 正式那支\n");
        // 假 gitleaks 不放在 PATH 上（`FOREMAN_STAGE_GITLEAKS` 指過去）：找不到的那列拿掉這個變數就找不到。
        exec_file::write(&dir.join("tools/gitleaks"), "#!/bin/sh\nexit 0\n");
        // 測試環境上一次裝的那支（deploy 開頭拿它查資料檔帶不帶記號）。
        std::fs::create_dir_all(dir.join("stage/bin")).unwrap();
        exec_file::copy(&dir.join("fake/foreman"), &dir.join("stage/bin/foreman"));
        let unit = format!(
            "[Service]\nExecStart=\"{p}/bin/foreman\" run --tables \"{p}/tables\" --db \"{p}/foreman.db\" \
             --github gh --ai claude --ai-path-prepend \"{p}/guard\"\nEnvironment=\"PATH=/usr/bin:/bin\"\n",
            p = dir.join("prod").display()
        );
        std::fs::write(dir.join("prod/foreman.service"), unit).unwrap();
        std::fs::write(dir.join("state/inv"), "old-id\n").unwrap();
        std::fs::write(dir.join("stage/foreman.db"), "").unwrap();
        let s = Site { dir };
        s.git(&["init", "-q", "-b", "main"]);
        s.git(&["add", "-A"]);
        s.git(&["commit", "-q", "-m", "第一顆"]);
        let origin = s.dir.join("origin.git");
        let ok = Command::new("git")
            .args(["init", "-q", "--bare"])
            .arg(&origin)
            .status()
            .unwrap();
        assert!(ok.success());
        s.git(&["remote", "add", "origin", origin.to_str().unwrap()]);
        s.git(&["push", "-q", "origin", "main"]);
        s
    }

    fn repo(&self) -> PathBuf {
        self.dir.join("repo")
    }

    fn git(&self, args: &[&str]) -> String {
        let out = Command::new("git")
            .args([
                "-c",
                "user.name=t",
                "-c",
                "user.email=t@t",
                "-c",
                "commit.gpgsign=false",
            ])
            .args(args)
            .current_dir(self.repo())
            .output()
            .unwrap();
        assert!(out.status.success(), "git {args:?}：{out:?}");
        String::from_utf8(out.stdout).unwrap().trim().to_string()
    }

    fn gitleaks(&self) -> PathBuf {
        self.dir.join("tools/gitleaks")
    }

    fn head(&self) -> String {
        self.git(&["rev-parse", "HEAD"])
    }

    /// 記一筆「這個 commit 在測試環境全部過」。
    fn passed(&self, commit: &str) {
        std::fs::create_dir_all(self.dir.join("stage/passed")).unwrap();
        std::fs::write(self.dir.join("stage/passed").join(commit), "").unwrap();
    }

    fn run(&self, what: &str, vars: &[(&str, &str)]) -> Ran {
        let log = self.dir.join("calls.log");
        std::fs::write(&log, "").unwrap();
        // 不接真的 PATH：這台機器裝了 gitleaks 的話，「找不到 gitleaks」那列會被它騙過。
        let path = format!("{}:/usr/bin:/bin", self.dir.join("fake").display());
        let out = Command::new("bash")
            .arg(self.repo().join("scripts/stage.sh"))
            .arg(what)
            .current_dir(self.repo())
            .env("PATH", path)
            .env("HOME", self.dir.join("home"))
            .env("FOREMAN_STAGE_HOME", self.dir.join("stage"))
            .env(
                "FOREMAN_STAGE_PROD_UNIT",
                self.dir.join("prod/foreman.service"),
            )
            .env("FOREMAN_STAGE_WAIT_S", "2")
            .env("FOREMAN_STAGE_SETTLE_S", "0")
            .env("LOG", &log)
            .env("STATE", self.dir.join("state"))
            .env("FAKE_FOREMAN", self.dir.join("fake/foreman"))
            .env("JOURNAL", "new")
            .env("FOREMAN_STAGE_GITLEAKS", self.gitleaks())
            .env_remove("CARGO_HOME")
            .env_remove("TOUCH_PROD")
            .env_remove("NOT_STAGE")
            .envs(vars.iter().copied())
            .output()
            .unwrap();
        Ran {
            code: out.status.code(),
            all: format!(
                "{}{}",
                String::from_utf8(out.stdout).unwrap(),
                String::from_utf8(out.stderr).unwrap()
            ),
            log: std::fs::read_to_string(&log).unwrap(),
        }
    }
}

/// 沒叫 cargo，也沒叫系統重起或換服務（`show` 只是讀），foreman 只叫過查記號（`stage check` 只讀）。
fn touched_nothing(r: &Ran) -> bool {
    !r.log.lines().any(|l| {
        l.starts_with("cargo ")
            || (l.starts_with("systemctl ") && !l.contains(" show "))
            || (l.starts_with("foreman ") && !l.starts_with("foreman stage check "))
    })
}

#[test]
fn promote_refuses_unless_passed_clean_and_on_main() {
    let s = Site::new("promote-refuse");
    // 沒有過關紀錄。
    let r = s.run("promote", &[]);
    assert_eq!(r.code, Some(1), "{}", r.all);
    assert!(r.all.contains("不換：這個 commit"), "{}", r.all);
    assert!(touched_nothing(&r), "{}", r.log);
    // 過關的是別的 commit。
    s.passed("0123456789abcdef0123456789abcdef01234567");
    let r = s.run("promote", &[]);
    assert_eq!(r.code, Some(1), "{}", r.all);
    assert!(touched_nothing(&r), "{}", r.log);
    // 過了，但工作樹有沒提交的改動。
    s.passed(&s.head());
    std::fs::write(s.repo().join("tables/code-change.toml"), "# 改了\n").unwrap();
    let r = s.run("promote", &[]);
    assert_eq!(r.code, Some(1), "{}", r.all);
    assert!(r.all.contains("不換：工作樹有還沒提交的改動"), "{}", r.all);
    assert!(touched_nothing(&r), "{}", r.log);
    // 提交了、也過了，但還沒推到 origin 的 main。
    s.git(&["commit", "-qam", "第二顆"]);
    s.passed(&s.head());
    let r = s.run("promote", &[]);
    assert_eq!(r.code, Some(1), "{}", r.all);
    assert!(
        r.all.contains("不換：這個 commit 還沒進主分支"),
        "{}",
        r.all
    );
    assert!(touched_nothing(&r), "{}", r.log);
}

#[test]
fn promote_runs_the_four_steps_in_order() {
    let s = Site::new("promote-ok");
    s.passed(&s.head());
    let r = s.run("promote", &[]);
    assert_eq!(r.code, Some(0), "{}\n{}", r.all, r.log);
    let db = s.dir.join("prod/foreman.db");
    let want = [
        "cargo build --release --locked -p foreman".to_string(),
        format!("foreman selfcheck --db {}", db.display()),
        "cargo install --locked --path crates/foreman".to_string(),
        format!(
            "foreman service add-gitleaks --name foreman --gitleaks {}",
            s.gitleaks().display()
        ),
        "systemctl --user restart foreman".to_string(),
    ];
    let calls: Vec<&str> = r
        .log
        .lines()
        .filter(|l| {
            !l.starts_with("journalctl ") && !l.contains(" show ") && !l.contains("is-active")
        })
        .collect();
    assert_eq!(calls, want, "{}", r.log);
    assert!(r.all.contains("foreman 起來了"), "{}", r.all);
    assert!(r.all.contains("接回工人 2 個"), "{}", r.all);
    assert!(
        s.dir.join("home/.cargo/bin/foreman").exists(),
        "沒裝到正式的位置"
    );
}

/// 改回「看全部紀錄找那句」會被舊的那次啟動騙過；這次有對不上收掉也不算好。
#[test]
fn restarts_only_count_this_start_and_no_mismatch() {
    let s = Site::new("wait");
    s.passed(&s.head());
    for (journal, want) in [
        ("old-only", "秒內沒看到這次啟動印「巡查開始」"),
        ("mismatch", "這次啟動有工人對不上被收掉"),
    ] {
        for what in ["deploy", "promote"] {
            std::fs::write(s.dir.join("state/inv"), "old-id\n").unwrap();
            let r = s.run(what, &[("JOURNAL", journal)]);
            assert_eq!(r.code, Some(1), "{what} {journal}：{}", r.all);
            assert!(r.all.contains(want), "{what} {journal}：{}", r.all);
        }
    }
    std::fs::write(s.dir.join("state/inv"), "old-id\n").unwrap();
    let r = s.run("deploy", &[]);
    assert_eq!(r.code, Some(0), "{}", r.all);
}

#[test]
fn deploy_installs_into_the_stage_and_guards_the_real_one() {
    let s = Site::new("deploy");
    // 工作樹不乾淨：不裝。
    std::fs::write(s.repo().join("tables/code-change.toml"), "# 改了\n").unwrap();
    let r = s.run("deploy", &[]);
    assert_eq!(r.code, Some(1), "{}", r.all);
    assert!(touched_nothing(&r), "{}", r.log);
    s.git(&["checkout", "--", "tables"]);
    // 資料檔不是測試環境的（FOREMAN_STAGE_HOME 指錯）：不裝。拿掉 deploy 開頭查記號那道會紅。
    let r = s.run("deploy", &[("NOT_STAGE", "1")]);
    assert_eq!(r.code, Some(1), "{}", r.all);
    assert!(r.all.contains("不是測試環境的資料檔，不裝"), "{}", r.all);
    assert!(touched_nothing(&r), "{}", r.log);

    let r = s.run("deploy", &[]);
    assert_eq!(r.code, Some(0), "{}", r.all);
    let stage = s.dir.join("stage");
    assert!(
        r.log.contains(&format!(
            "cargo install --locked --path {} --root {}",
            s.repo().join("crates/foreman").display(),
            stage.display()
        )),
        "{}",
        r.log
    );
    assert!(
        r.log.contains(&format!(
            "foreman selfcheck --db {}",
            stage.join("foreman.db").display()
        )),
        "{}",
        r.log
    );
    assert!(
        r.log.contains("systemctl --user restart stage-foreman"),
        "{}",
        r.log
    );
    assert!(
        !r.log.contains("restart foreman\n"),
        "重起了正式那套：{}",
        r.log
    );
    assert!(stage.join("tables/code-change.toml").exists());
    assert_eq!(
        std::fs::read_to_string(stage.join("deployed"))
            .unwrap()
            .trim(),
        s.head()
    );
    assert!(
        !s.dir.join("home/.cargo/bin/foreman").exists(),
        "裝到正式的位置了"
    );

    // 重起時正式服務檔被改：結束碼 1。拿掉指紋守門會紅。
    let r = s.run("deploy", &[("TOUCH_PROD", "1")]);
    assert_eq!(r.code, Some(1), "{}", r.all);
    assert!(r.all.contains("正式那套在這次操作中被改了"), "{}", r.all);
    // 成功訊息排在比完指紋之後：被動到時不印「換成」。拿掉 guard_done 會紅。
    assert!(
        !r.all.contains("測試環境換成"),
        "正式那套被改了還印了成功：{}",
        r.all
    );
    // 重起之後才失敗（這次啟動有對不上收掉）：也比了指紋；裝上去的紀錄不留舊的 commit，免得替它記過關。
    std::fs::write(stage.join("deployed"), "舊的\n").unwrap();
    let r = s.run("deploy", &[("TOUCH_PROD", "1"), ("JOURNAL", "mismatch")]);
    assert_eq!(r.code, Some(1), "{}", r.all);
    assert!(
        r.all.contains("正式那套在這次操作中被改了"),
        "失敗時沒比指紋：{}",
        r.all
    );
    assert!(
        !stage.join("deployed").exists(),
        "失敗後還留著上一次裝上去的紀錄"
    );
}

/// README「換新版之前先試跑」code 區塊裡的指令行（cargo、target/、systemctl 開頭），每一行都出現在 promote 裡；
/// `--db` 後面的值兩邊寫法不同（README 寫路徑、腳本寫變數），比到 `--db` 為止。
#[test]
fn readme_steps_match_promote() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let readme = std::fs::read_to_string(root.join("README.md")).unwrap();
    let script = std::fs::read_to_string(root.join("scripts/stage.sh")).unwrap();
    let section = readme
        .split("\n### 換新版之前先試跑\n")
        .nth(1)
        .expect("README 沒有「換新版之前先試跑」")
        .split("\n### ")
        .next()
        .unwrap();
    let promote = script
        .split("cmd_promote() {")
        .nth(1)
        .expect("stage.sh 沒有 cmd_promote")
        .split("\n}\n")
        .next()
        .unwrap();
    let mut inside = false;
    let mut lines = Vec::new();
    for line in section.lines().map(str::trim) {
        if line.starts_with("```") {
            inside = !inside;
            continue;
        }
        if inside
            && ["cargo ", "target/", "systemctl "]
                .iter()
                .any(|p| line.starts_with(p))
        {
            lines.push(line.split(" --db ").next().unwrap().to_string());
        }
    }
    assert!(lines.len() >= 4, "README 那節的指令行少於四行：{lines:?}");
    for line in &lines {
        assert!(
            promote.lines().any(|l| l.trim().starts_with(line.as_str())),
            "README 的「{line}」不在 stage.sh 的 promote 裡"
        );
    }
}

/// 找不到 gitleaks：deploy、promote 一開始就停、什麼都沒裝。找得到：裝好新版之後、重起之前叫新版補進服務檔，
/// 位置照「正式服務檔 → 環境變數」的順序。拿掉補那一步、或挪到重起之後，這支會紅。
#[test]
fn gitleaks_is_found_first_and_added_after_install_before_restart() {
    let s = Site::new("gitleaks");
    s.passed(&s.head());
    for what in ["deploy", "promote"] {
        let r = s.run(what, &[("FOREMAN_STAGE_GITLEAKS", "")]);
        assert_eq!(r.code, Some(1), "{what}：{}", r.all);
        assert!(r.all.contains("找不到 gitleaks"), "{what}：{}", r.all);
        assert!(touched_nothing(&r), "{what}：{}", r.log);
    }
    let r = s.run("deploy", &[]);
    assert_eq!(r.code, Some(0), "{}", r.all);
    let lines: Vec<&str> = r.log.lines().collect();
    let at = |p: &str| {
        lines
            .iter()
            .position(|l| l.starts_with(p))
            .unwrap_or_else(|| panic!("沒叫 {p}：{}", r.log))
    };
    let add = at(&format!(
        "foreman service add-gitleaks --name stage-foreman --gitleaks {}",
        s.gitleaks().display()
    ));
    assert!(at("cargo install") < add, "{}", r.log);
    assert!(
        add < at("systemctl --user restart stage-foreman"),
        "{}",
        r.log
    );
    // 正式服務檔已經寫了 --gitleaks：用它，不看環境變數。
    let unit = s.dir.join("prod/foreman.service");
    let text = std::fs::read_to_string(&unit).unwrap();
    let other = s.dir.join("tools/gitleaks-prod");
    exec_file::write(&other, "#!/bin/sh\nexit 0\n");
    std::fs::write(
        &unit,
        text.replacen(
            " run ",
            &format!(" run --gitleaks \"{}\" ", other.display()),
            1,
        ),
    )
    .unwrap();
    let r = s.run("deploy", &[]);
    assert_eq!(r.code, Some(0), "{}", r.all);
    assert!(
        r.log.contains(&format!("--gitleaks {}", other.display())),
        "{}",
        r.log
    );
}
