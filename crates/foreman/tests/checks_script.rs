//! 守 `scripts/checks.sh`（自動檢查只有這一支）與 `scripts/long-tests.mjs`（哪幾個後端測試檔要跑）：
//! - 小檢查挑得對：改到有關的檔、共用模組、測試資料、搬走的檔都挑得到；改到編譯設定、沒有測試認領的檔、什麼都沒改就全跑；
//!   比不出改了什麼時不會當成沒改。只改文件不跑測試。
//! - 每個測試檔都要分類：新加的沒寫，每一種跑法都紅、說得出是哪個檔。
//! - 只改網頁時大半的後端測試留給大檢查，會讀網頁檔的一支都不少，不管用哪種寫法讀。只改名單不全跑，改到做法就全跑、說得出是哪個檔。
//! - 分幾台跑（`--part`）：加起來剛好是全部，不重複、不漏。
//! - 推之前跑的 `near`：GitHub 會跑測試時只查排版和語法；GitHub 不會跑、改到檢查本身、或比不出來時改跑完整的。
//! - 「檢查本身」的名單對得回正本（`long-tests.mjs` 的 `ALL` 與 `checks.sh` 叫到的腳本），漏一支就紅。
//! - foreman 給了「可以只查語法」的開關：沒改到檢查本身才照做、回報寫出留給 GitHub 的關；點名重跑當沒給。
//! - 大檢查一項不少，任何一項紅整輪就紅，前面紅了後面照跑。
//! - `--browser` 只跑一種瀏覽器檢查，沒改到就不跑、寫明沒跑，不會寫成「全過」。
//! - `--no-tests` 只少跑 Rust 測試、寫明沒跑，而且只有 GitHub 上收；測試拿到的設定檔位置是新的空資料夾。
//! - 紅了再跑一次：偶發的會過而且記得下來，真的壞的不會變綠；說不出是哪個檔紅時整步重跑。
//! - foreman 叫的那種（沒帶模式、有 `FOREMAN_REPORT`）：每一種沒過都在回報裡、重跑也不會變成過、起不來不當成過；
//!   判過不過用正式的 `check_run`，不自己另寫一套。跳過名單上的每一支都還找得到。
//!   第一次照改動挑，重跑照名單不再挑；瀏覽器檢查只在改到畫面、或送資料給畫面的後端時開。
//! - 清單沒寫錯：每個程式檔都有測試認領，測試直接讀的檔都有寫到，每次都跑的有理由、不超過上限。
//! - 測試名單：拿掉一支測試那步紅、印得出名字，寫了理由才過；跑的是主分支那份比對程式，同一次改鬆沒用；
//!   主分支那份壞了只有改到它的那次能改用自己的；主分支還沒有時用自己的或不比，都說一聲。
//!
//! 邊界：兩支腳本複製到暫存 git repo 跑，那裡的 `long-tests.mjs` 換成三個測試的小清單；`cargo`、`node`、
//! 測試腳本、行數腳本是假的，只記一行自己怎麼被叫的（`long-tests.mjs` 與測試名單的比對程式用真的 node 跑）。
//! 真的那份清單另外在真的 repo 裡查；「只改網頁」那幾支把真的測試檔與腳本整份複製出去挑。`gh` 是假的。需要機器上有 bash、git、node。
//! 保護不到：真的指令跑起來對不對、在 GitHub 的機器上跑不跑得動（看那一輪）；認領寫得夠不夠寬（靠大檢查補）。
#![allow(clippy::unwrap_used, clippy::expect_used)]

#[path = "exec_file/mod.rs"]
mod exec_file;
mod lock_common;
#[path = "scratch/mod.rs"]
mod scratch;

use foreman::checks_queue;
use foreman_core::check_report;
use foreman_core::check_run::{self, Attempt, First, Verdict};
use std::path::{Path, PathBuf};
use std::process::{Command, Output};

/// 小清單：`slow_store` 用到共用模組 `outer`（再用到 `inner`）、測試資料 `rows`；`slow_web` 什麼共用的都不用；`quick` 每次都跑。
const TESTS: &str = "
  slow_store: ['crates/foreman/src/store/'],
  slow_web: ['crates/foreman/src/web/', 'docs/'],";
const EVERY: &str = "\n  quick: '掃全部程式碼',";
const BUILD: &str = "\n  'crates/foreman/src/main.rs': '進入點',";

const FILES: &[(&str, &str)] = &[
    ("Cargo.toml", ""),
    ("docs/說明 一.md", ""),
    ("docs/guide.md", "同一份內容，搬檔時 git 認得出來\n"),
    ("web/js/app.js", ""),
    ("web/tests/a.test.mjs", ""),
    ("crates/foreman/src/main.rs", ""),
    ("crates/foreman/src/store/mod.rs", ""),
    ("crates/foreman/src/web/mod.rs", ""),
    (
        "crates/foreman/tests/slow_store.rs",
        "#[path = \"outer/mod.rs\"]\nmod outer;\n",
    ),
    ("crates/foreman/tests/slow_web.rs", "// 沒用共用的\n"),
    (
        "crates/foreman/tests/quick.rs",
        "const A: &str = include_str!(\"fixtures/only-quick/a\");\n",
    ),
    (
        "crates/foreman/tests/outer/mod.rs",
        "use super::inner;\nconst R: &str = \"rows\";\n",
    ),
    ("crates/foreman/tests/outer/shot.png", ""),
    ("crates/foreman/tests/inner/mod.rs", ""),
    ("crates/foreman/tests/fixtures/rows/1.json", ""),
    ("crates/foreman/tests/fixtures/only-quick/a", ""),
    ("crates/foreman/tests/fixtures/nobody/a", ""),
    (".gitignore", "/target/\n"),
];

/// 記下怎麼被叫的；整行比中 `$BAD` 的前 `$TIMES` 次回 1。
/// `$SLOW` 比中的那一步先睡 2 秒，醒來記一行「睡完了」（驗叫停用）。
const DID: &str = r#"#!/bin/sh
echo "$*" >> "$LOG"
case "$*" in ${SLOW:-none}) sleep 2; echo 睡完了 >> "$LOG" ;; esac
n=$(grep -cxF -- "$*" "$LOG")
case "$*" in ${BAD:-none}) [ "$n" -gt "${TIMES:-99}" ] || exit 1 ;; esac
exit 0
"#;

/// 假的 node：挑測試那支、測試名單的比對程式（`checks.sh` 從主分支拿到暫存資料夾的那份）用真的；拿號碼牌（`scripts/ticket.mjs take`）不記進 `$LOG`（帶程序編號，每次不同），
/// 記進 `$LOG.ticket`，連同那時本機檢查那把鎖有沒有人握著；結束碼是 `TICKET_RC`（沒給是 0，拿到）。其他照 `DID`。
const NODE: &str = r#"#!/bin/sh
case "$1" in scripts/long-tests.mjs | scripts/test-guard.mjs | */scripts/test-guard.mjs) exec "$REAL_NODE" "$@" ;; esac
if [ "$1 $2" = "scripts/ticket.mjs take" ]; then
  flock -n "$FOREMAN_CHECKS_LOCK" true 2> /dev/null && l=free || l=held
  echo "$3 $4 checks-lock=$l pid=$PPID" >> "$LOG.ticket"
  exit "${TICKET_RC:-0}"
fi
exec did node "$@"
"#;

/// 假的 cargo：照 `DID`；有設 `SHOW_TICKET` 時另把看到的號碼牌記號寫進那個檔。
const CARGO: &str = r#"#!/bin/sh
[ -z "$SHOW_TICKET" ] || echo "held=${FOREMAN_TICKET_HELD_BY:-無} skip=${FOREMAN_TICKET_SKIP:-無}" >> "$SHOW_TICKET"
exec did cargo "$@"
"#;

/// 假的 test-parallel.sh。`CASE` 沒設時照 `DID`；有設時演一種紅法：第幾次跑由記錄檔數，紅的檔名寫進名單。
/// 真的壞的檔叫 `bad`，偶發的叫 `flaky`。
/// 有設 `$SHOW_CONF` 時把拿到的設定檔位置與裡面有幾個檔記進那個檔，再放一個檔進去。
const TESTS_SH: &str = r#"#!/bin/sh
if [ -n "$SHOW_CONF" ]; then
  echo "$(ls -A "$XDG_CONFIG_HOME" | wc -l) $XDG_CONFIG_HOME" >> "$SHOW_CONF"
  touch "$XDG_CONFIG_HOME/used"
fi
red=target/checks/red-tests.txt
[ -z "$CASE" ] || [ ! -e "$red" ] || echo "開跑時還留著舊名單" >> "$LOG"
rm -f "$red"
line=test-parallel
for a in "$@"; do
  if [ -f "$a" ]; then line="$line $(tr '\n' ' ' < "$a" | sed 's/ $//')"; else line="$line $a"; fi
done
[ -n "$CASE" ] || exec did "$line"
echo "$line" >> "$LOG"
n=$(grep -c '^test-parallel' "$LOG")
case "$1" in --only)
  [ -s "$2" ] || exit 2
  if grep -qx bad "$2"; then echo bad > "$red"; exit 1; fi
  exit 0 ;;
esac
case "$CASE $n" in
"compile-then-bad 1" | "compile-then-ok 1") exit 101 ;;
"killed-then-bad 1") exit 143 ;;
"compile-then-bad 2" | "killed-then-bad 2") echo bad > "$red"; exit 1 ;;
"compile-then-ok 2" | "flaky 2") exit 0 ;;
"flaky 1") echo flaky > "$red"; exit 1 ;;
"bad "*) echo bad > "$red"; exit 1 ;;
"noname "*) echo '*' > "$red"; exit 1 ;;
"mixed "*) printf 'flaky\n*\n' > "$red"; exit 1 ;;
"empty "*) : > "$red"; exit 1 ;;
esac
exit 0
"#;

/// 假的 gh：`$GH_PRIVATE` 是「專案是不是私人」的回答、`$GH_TESTS` 是變數 PR_TESTS 的值（沒設是 `-`）；沒給就是查不到。
const GH: &str = r#"#!/bin/sh
case "$1 $2" in
"api repos/{owner}/{repo}") [ -n "$GH_PRIVATE" ] || exit 1; echo "$GH_PRIVATE" ;;
"api repos/{owner}/{repo}/actions/variables?per_page=100") [ -n "$GH_TESTS" ] || exit 1; [ "$GH_TESTS" = - ] || echo "$GH_TESTS" ;;
*) echo "問了別的：$*" >&2; exit 1 ;;
esac
"#;

fn repo_file(path: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../..")
        .join(path)
}

/// 跑的時候多設的環境變數。
type Vars = &'static [(&'static str, &'static str)];

struct Site {
    dir: PathBuf,
}

struct Ran {
    code: Option<i32>,
    all: String,
    /// 假指令被叫的順序，一行一次。
    log: Vec<String>,
    /// `target/checks/result.txt`，沒有這份檔時是空的。
    result: String,
}

impl Ran {
    fn last(&self) -> &str {
        self.result.lines().last().unwrap_or("")
    }
    /// `--list` 印的「會跑的後端測試：…」後面那串。
    fn picked(&self) -> Vec<&str> {
        let line = self.all.lines().find(|l| l.starts_with("會跑的後端測試："));
        let (_, names) = line.expect(&self.all).split_once('：').unwrap();
        names.split('、').filter(|n| !n.is_empty()).collect()
    }
    fn says(&self, line: &str) -> bool {
        self.all.lines().any(|l| l == line)
    }
}

/// 把 `const <name> = {` 到 `};` 中間換成 `body`。
fn set_table(script: &str, name: &str, body: &str) -> String {
    let head = format!("const {name} = {{");
    let from = script.find(&head).expect(name) + head.len();
    let to = from + script[from..].find("\n};").unwrap();
    format!("{}{body}{}", &script[..from], &script[to..])
}

impl Site {
    /// 暫存 repo：main 有一顆提交，`origin/main` 指著它，工作樹乾淨。
    fn new(test: &str) -> Site {
        let dir = scratch::make("foreman-ws", &format!("checks-{test}"))
            .canonicalize()
            .unwrap();
        let s = Site { dir };
        for (path, text) in FILES {
            s.write(path, text);
        }
        for script in [
            "scripts/checks.sh",
            "scripts/queue.sh",
            "scripts/test-guard.mjs",
            "scripts/test-seconds.mjs",
        ] {
            s.write(script, &std::fs::read_to_string(repo_file(script)).unwrap());
        }
        s.tables(TESTS, EVERY, BUILD);
        s.write("scripts/test-parallel.sh", TESTS_SH);
        s.write("scripts/control-lines.sh", "exec did control-lines\n");
        std::fs::create_dir_all(s.dir.join("bin")).unwrap();
        exec_file::write(&s.dir.join("bin/did"), DID);
        exec_file::write(&s.dir.join("bin/cargo"), CARGO);
        exec_file::write(&s.dir.join("bin/node"), NODE);
        exec_file::write(&s.dir.join("bin/gh"), GH);
        s.start();
        s
    }

    /// 真的測試檔、腳本與網頁整份複製出來的 repo，挑的那支也是真的。只能 `--list`：沒有放假指令。
    fn real(test: &str) -> Site {
        let dir = scratch::make("foreman-ws", &format!("checks-{test}"))
            .canonicalize()
            .unwrap();
        let s = Site { dir };
        std::fs::create_dir_all(s.repo()).unwrap();
        std::fs::create_dir_all(s.dir.join("bin")).unwrap();
        let out = Command::new("cp")
            .arg("-r")
            .args(
                [
                    "crates",
                    "scripts",
                    "web",
                    "tables",
                    "examples",
                    "README.md",
                ]
                .map(repo_file),
            )
            .arg(s.repo())
            .output()
            .unwrap();
        assert!(out.status.success(), "{}", said(&out));
        s.start();
        s
    }

    fn start(&self) {
        self.git(&["init", "-q", "-b", "main"]);
        self.commit("第一顆");
        self.git(&["update-ref", "refs/remotes/origin/main", "HEAD"]);
    }

    /// 在這幾個檔最後加一行（原本沒有的就新增），只列會跑什麼，再還原。
    fn touching(&self, files: &[&str]) -> Ran {
        for file in files {
            let old = std::fs::read_to_string(self.repo().join(file)).unwrap_or_default();
            self.write(file, &format!("{old}# 改了\n"));
        }
        let ran = self.run(&["small", "--list"], &[]);
        self.reset();
        assert_eq!(ran.code, Some(0), "{files:?}：{}", ran.all);
        ran
    }

    fn repo(&self) -> PathBuf {
        self.dir.join("repo")
    }

    /// 這個場地排隊用的鎖檔（`run_in` 給 `FOREMAN_CHECKS_LOCK`）。
    fn lock(&self) -> PathBuf {
        self.dir.join("checks.lock")
    }

    fn write(&self, path: &str, text: &str) {
        let path = self.repo().join(path);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, text).unwrap();
    }

    /// 真的那支 `long-tests.mjs`，換上小清單。「每次都跑」的上限是 1 個。
    fn tables(&self, tests: &str, every: &str, build: &str) {
        let mut text = std::fs::read_to_string(repo_file("scripts/long-tests.mjs")).unwrap();
        for (name, body) in [
            ("TESTS", tests),
            ("READS_ANYWAY", ""),
            ("EVERY_TIME", every),
            ("BUILD_ONLY", build),
            ("SECONDS", ""),
        ] {
            text = set_table(&text, name, body);
        }
        let (head, rest) = text.split_once("\nconst EVERY_TIME_MAX = ").unwrap();
        let (_, rest) = rest.split_once(';').unwrap();
        let text = format!("{head}\nconst EVERY_TIME_MAX = 1;{rest}");
        self.write("scripts/long-tests.mjs", &text);
    }

    fn git(&self, args: &[&str]) {
        let out = Command::new("git")
            .args(["-c", "user.name=t", "-c", "user.email=t@t"])
            .args(["-c", "commit.gpgsign=false"])
            .args(args)
            .current_dir(self.repo())
            .output()
            .unwrap();
        assert!(out.status.success(), "git {args:?}：{out:?}");
    }

    fn commit(&self, what: &str) {
        self.git(&["add", "-A"]);
        self.git(&["commit", "-q", "-m", what]);
    }

    /// 回到第一顆，工作樹清乾淨。
    fn reset(&self) {
        self.git(&["reset", "-q", "--hard", "origin/main"]);
        self.git(&["clean", "-qfd"]);
    }

    fn run(&self, args: &[&str], vars: &[(&str, &str)]) -> Ran {
        self.run_in(&self.repo(), args, vars)
    }

    fn run_in(&self, repo: &Path, args: &[&str], vars: &[(&str, &str)]) -> Ran {
        let log = self.dir.join("calls.log");
        std::fs::write(&log, "").unwrap();
        let path = std::env::var("PATH").unwrap();
        let out = Command::new("bash")
            .arg(repo.join("scripts/checks.sh"))
            .args(args)
            .current_dir(&self.dir)
            .env("PATH", format!("{}:{path}", self.dir.join("bin").display()))
            .env("REAL_NODE", real_node())
            .env("LOG", &log)
            .env_remove("CARGO_TARGET_DIR")
            // 在 GitHub 上跑這些測試時它本來就有值，不拿掉就驗不到「本機會被拒絕」。
            .env_remove("GITHUB_ACTIONS")
            .env_remove("GH_PRIVATE")
            .env_remove("GH_TESTS")
            .env_remove(check_report::REPORT_ENV)
            .env_remove(check_report::ONLY_ENV)
            .env_remove(check_report::CHECKS_ENV)
            .env_remove(check_report::MAY_LEAVE_ENV)
            // 排隊用這個場地自己的鎖檔：不碰真的那把，也不會因為外面（真的 checks.sh）握著而當成自己人。
            .env(checks_queue::LOCK_ENV, self.lock())
            .env_remove(checks_queue::HELD_ENV)
            .env_remove("FOREMAN_QUEUE_MAX_WAIT")
            .env_remove("FOREMAN_TICKET_HELD_BY")
            .env_remove("FOREMAN_TICKET_SKIP")
            .env_remove("SHOW_TICKET")
            .env_remove("TICKET_RC")
            .envs(vars.iter().copied())
            .output()
            .unwrap();
        let log = std::fs::read_to_string(&log).unwrap();
        Ran {
            code: out.status.code(),
            all: said(&out),
            log: log.lines().map(|l| l.trim_end().to_string()).collect(),
            result: std::fs::read_to_string(repo.join("target/checks/result.txt"))
                .unwrap_or_default(),
        }
    }

    /// 小檢查挑到哪幾個。
    fn picked(&self) -> Vec<String> {
        let ran = self.run(&["small", "--list"], &[]);
        assert_eq!(ran.code, Some(0), "{}", ran.all);
        assert!(ran.log.is_empty(), "--list 不該跑東西：{:?}", ran.log);
        ran.picked().iter().map(ToString::to_string).collect()
    }
}

fn said(out: &Output) -> String {
    String::from_utf8_lossy(&[&out.stdout[..], &out.stderr].concat()).into_owned()
}

fn real_node() -> String {
    let out = Command::new("bash")
        .args(["-c", "command -v node"])
        .output()
        .unwrap();
    assert!(out.status.success(), "這台機器找不到 node，要先裝");
    said(&out).trim().to_string()
}

/// 真的 repo 裡那份清單。
#[test]
fn the_real_list_has_no_problems() {
    let out = Command::new(real_node())
        .arg(repo_file("scripts/long-tests.mjs"))
        .arg("--problems")
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "scripts/long-tests.mjs 要改：\n{}",
        said(&out)
    );
}

const QUICK: &str = "foreman/quick";
const SLOW_STORE: &str = "foreman/slow_store";
const SLOW_WEB: &str = "foreman/slow_web";
const ALL: &[&str] = &[QUICK, SLOW_STORE, SLOW_WEB];
/// `quick` 每次都跑，其他的挑。
const STORE: &[&str] = &[QUICK, SLOW_STORE];
const WEB: &[&str] = &[QUICK, SLOW_WEB];

#[test]
fn small_picks_the_tests_that_the_change_touches() {
    let s = Site::new("pick");
    for (file, want) in [
        ("crates/foreman/src/store/new.rs", STORE),
        ("crates/foreman/src/web/mod.rs", WEB),
        // 中文檔名、空白：git 平常會把它印成跳脫過的樣子。
        ("docs/說明 一.md", WEB),
        // 測試檔自己、直接用的共用模組、模組裡的圖、間接用的共用模組。
        ("crates/foreman/tests/slow_web.rs", WEB),
        ("crates/foreman/tests/quick.rs", &[QUICK]),
        ("crates/foreman/tests/outer/mod.rs", STORE),
        ("crates/foreman/tests/outer/shot.png", STORE),
        ("crates/foreman/tests/inner/mod.rs", STORE),
        // 測試資料：共用模組提到的、只有一個測試提到的。
        ("crates/foreman/tests/fixtures/rows/2.json", STORE),
        ("crates/foreman/tests/fixtures/only-quick/a", &[QUICK]),
        // 沒有任何測試對得到的：看不出影響誰，全跑。
        ("crates/foreman/tests/fixtures/nobody/a", ALL),
        ("crates/foreman/tests/all/main.rs", ALL),
        ("crates/foreman/tests/lonely/mod.rs", ALL),
        ("crates/foreman/src/fresh.rs", ALL),
        ("crates/foreman/examples/x.rs", ALL),
        ("tables/new.toml", ALL),
        (".gitignore", ALL),
        ("other/README.md", ALL),
        // 影響全部的。
        ("Cargo.toml", ALL),
        ("Cargo.lock", ALL),
        ("crates/foreman/Cargo.toml", ALL),
        ("crates/foreman-core/Cargo.toml", ALL),
        ("crates/foreman/build.rs", ALL),
        ("rust-toolchain.toml", ALL),
        (".cargo/config.toml", ALL),
        (".github/workflows/ci.yml", ALL),
        ("scripts/checks.sh", ALL),
        ("scripts/test-parallel.sh", ALL),
        ("scripts/own-systemd.sh", ALL),
        ("scripts/checks-leave.txt", ALL),
        ("crates/foreman/build_support/x.rs", ALL),
        ("crates/foreman/tests/next_version/next.rs", ALL),
        // 寫了理由不用跑的、網頁測試在驗的。
        ("crates/foreman/src/main.rs", &[QUICK]),
        ("web/js/app.js", &[QUICK]),
        ("scripts/tool.mjs", &[QUICK]),
        // 只改文件：每次都跑的也不跑。
        ("README.md", &[]),
        ("CLAUDE.md", &[]),
    ] {
        let path = s.repo().join(file);
        let old = std::fs::read_to_string(&path).unwrap_or_default();
        s.write(file, &format!("{old}# 改了\n"));
        assert_eq!(s.picked(), want, "{file}");
        s.reset();
    }
    assert_eq!(s.picked(), ALL, "什麼都沒改");

    // 挑選的那支自己：改了要全跑。內容得還能跑，所以只在最後加一行註解。
    let picker = std::fs::read_to_string(s.repo().join("scripts/long-tests.mjs")).unwrap();
    s.write("scripts/long-tests.mjs", &format!("{picker}// 改了\n"));
    assert_eq!(s.picked(), ALL);
    s.reset();
    // 提交了的也算，不只看工作樹。
    s.write("docs/說明 一.md", "改了\n");
    s.commit("改一個檔");
    assert_eq!(s.picked(), WEB);
    s.reset();
    // 整個搬走：舊的位置也算改到。
    s.git(&["mv", "docs/guide.md", "web/guide.md"]);
    s.commit("搬檔");
    assert_eq!(s.picked(), WEB);
    s.reset();
    s.git(&["rm", "-q", "crates/foreman/tests/outer/shot.png"]);
    s.commit("刪檔");
    assert_eq!(s.picked(), STORE);
    s.reset();
    // 文件跟程式一起改：照程式那個挑。
    s.write("README.md", "改了\n");
    s.write("crates/foreman/src/store/mod.rs", "// 改了\n");
    assert_eq!(s.picked(), STORE);
}

/// 新加一個測試檔沒寫改到哪些程式才跑它：每一種跑法都紅，印得出是哪個檔、補在哪。
#[test]
fn a_test_nobody_classified_is_red_however_it_runs() {
    let s = Site::for_job("unlisted");
    s.commit("換成 foreman 叫的那種");
    s.git(&["update-ref", "refs/remotes/origin/main", "HEAD"]);
    s.write("crates/foreman/src/store/mod.rs", "// 改了\n");
    let every_way = |red: bool| {
        let line =
            "foreman/fresh 還沒寫改到哪些程式才跑它：在 scripts/long-tests.mjs 的 TESTS 加一列";
        let ways: [(&[&str], Vars); 4] = [
            (&["small"], &[]),
            (&["small", "--no-tests"], &[ON_GITHUB]),
            (&["near"], PUBLIC),
            (&["full"], &[]),
        ];
        for (args, vars) in ways {
            let ran = s.run(args, &[vars, &[("T", OK)]].concat());
            assert_eq!(ran.code, Some(red as i32), "{args:?}：{}", ran.all);
            assert_eq!(ran.last() == "紅：測試分類", red, "{args:?}：{}", ran.all);
            assert_eq!(ran.all.contains(line), red, "{args:?}：{}", ran.all);
        }
        let job = s.job(None, OK, &[]);
        let want: &[&str] = if red { &["測試分類"] } else { &[] };
        assert_eq!(job.red(), want, "{}", job.ran.all);
        assert_eq!(job.ran.all.contains(line), red, "{}", job.ran.all);
    };
    every_way(false);
    s.write("crates/foreman/tests/fresh.rs", "");
    every_way(true);
    // 點名重跑還是紅；分出去只跑測試的那幾台不重複查。
    let again = s.job(Some(&["測試分類"]), OK, &[]);
    assert_eq!(again.red(), ["測試分類"], "{}", again.ran.all);
    assert!(again.ran.log.is_empty(), "{:?}", again.ran.log);
    let part = s.run(&["small", "--part", "1/2"], &[("T", OK)]);
    assert_eq!(part.code, Some(0), "{}", part.all);
}

/// 只改文件：只跑排版與測試分類，算過；分台跑的那幾份也算過。
#[test]
fn a_change_to_only_the_docs_runs_no_tests() {
    let s = Site::new("docs-only");
    s.write("README.md", "改了\n");
    s.write("CLAUDE.md", "改了\n");
    let only = "只改文件：其他步驟都沒跑";
    let ways: [(&[&str], Vars, &str); 3] = [
        (&["small"], &[], "全過"),
        (
            &["small", "--no-tests", "--no-browser"],
            &[ON_GITHUB],
            "全過",
        ),
        (&["near"], PUBLIC, NEAR_PASSED),
    ];
    for (args, vars, last) in ways {
        let ran = s.run(args, vars);
        assert_eq!(ran.log, [SMALL[0]], "{args:?}：{}", ran.all);
        assert_eq!((ran.code, ran.last()), (Some(0), last), "{args:?}");
        let steps: Vec<&str> = (ran.result.lines())
            .map(|l| l.split('：').next().unwrap())
            .collect();
        assert_eq!(steps[..2], ["排版", "測試分類"], "{args:?}");
        assert!(ran.result.lines().any(|l| l == only), "{}", ran.result);
        // `near` 公開時本來就不跑測試，不印挑測試那幾行。
        assert_eq!(
            ran.says("只改文件，不跑測試"),
            args[0] != "near",
            "{}",
            ran.all
        );
    }
    for part in ["1/4", "4/4"] {
        let ran = s.run(&["small", "--part", part], &[]);
        assert_eq!((ran.code, ran.log.len()), (Some(0), 0), "{}", ran.all);
        assert!(ran.result.contains("這一份沒有要跑的"), "{}", ran.result);
    }
    // 大檢查照樣一項不少。
    assert_eq!(s.run(&["full"], &[]).log, FULL);
    // 比不出改了什麼、挑的那支壞了：不能當成只改文件。
    s.git(&["update-ref", "-d", "refs/remotes/origin/main"]);
    let ran = s.run(&["small"], &[]);
    assert_eq!(ran.log, [&FULL[..5], &[FAKE_DATA]].concat(), "{}", ran.all);
}

/// 沒挑到的真的傳給測試腳本；全跑時不傳名單。
#[test]
fn what_is_not_picked_is_skipped_for_real() {
    let s = Site::new("skip");
    s.write("crates/foreman/src/store/mod.rs", "// 改了\n");
    let ran = s.run(&["small"], &[]);
    assert_eq!(
        (ran.code, ran.last()),
        (Some(0), "全過"),
        "{}\n{}",
        ran.all,
        ran.result
    );
    assert!(
        ran.log
            .contains(&"test-parallel --skip foreman/slow_web".to_string()),
        "{:?}",
        ran.log
    );
    s.write("Cargo.lock", "");
    let ran = s.run(&["small"], &[]);
    assert!(
        ran.log.contains(&"test-parallel".to_string()),
        "{:?}",
        ran.log
    );
}

/// 挑選的那支印到一半壞掉：印出來的不算數，全部都跑、瀏覽器也開，而且不會說成「挑到 0 個」或「只改文件」。
#[test]
fn a_broken_picker_runs_every_test() {
    let s = Site::new("broken-picker");
    s.write(
        "scripts/long-tests.mjs",
        "import { writeFileSync } from 'node:fs';\nconst to = process.argv[process.argv.indexOf('--to') + 1];\nif (process.argv[2] !== '--problems') {\n  for (const f of ['docs-only', 'run']) writeFileSync(`${to}/${f}`, '');\n  console.log('foreman/slow_store');\n  process.exitCode = 1;\n}\n",
    );
    let ran = s.run(&["small"], &[]);
    assert!(
        ran.log.contains(&"test-parallel".to_string()),
        "{:?}",
        ran.log
    );
    assert!(
        ran.all.contains("挑不出有關的測試檔，全部都跑") && !ran.all.contains("slow_store"),
        "{}",
        ran.all
    );
    assert_eq!(ran.log, [&FULL[..5], &[FAKE_DATA]].concat(), "{}", ran.all);
}

/// 只列不跑：上一次的結果還在。
#[test]
fn listing_keeps_the_last_result() {
    let s = Site::new("list");
    s.write("target/checks/result.txt", "全過\n");
    assert_eq!(s.run(&["full", "--list"], &[]).last(), "全過");
}

/// 叫停就停：正在跑的那一步一起停，後面的不跑、不留結果；不能當成「這一步紅了」再跑一次。
/// Ctrl-C 送給整組，`kill` 只送給腳本自己，兩種都要。
#[test]
fn stopping_it_stops_the_running_step() {
    use std::os::unix::process::CommandExt;
    let s = Site::new("stop");
    for (signal, whole_group, code) in
        [("INT", true, 130), ("TERM", false, 143), ("HUP", true, 129)]
    {
        let log = s.dir.join("stop.log");
        std::fs::write(&log, "").unwrap();
        s.write("target/checks/result.txt", "全過\n");
        let path = std::env::var("PATH").unwrap();
        let mut child = Command::new("bash")
            .arg(s.repo().join("scripts/checks.sh"))
            .arg("full")
            .env("PATH", format!("{}:{path}", s.dir.join("bin").display()))
            .env("LOG", &log)
            .env("SLOW", "test-parallel")
            .stdout(std::process::Stdio::piped())
            .stderr(std::process::Stdio::piped())
            .process_group(0)
            .spawn()
            .unwrap();
        let lines = || std::fs::read_to_string(&log).unwrap();
        let until = std::time::Instant::now() + std::time::Duration::from_secs(30);
        while !lines().contains("test-parallel") {
            assert!(
                std::time::Instant::now() < until,
                "30 秒還沒跑到測試那步：{}",
                lines()
            );
            std::thread::sleep(std::time::Duration::from_millis(20));
        }
        // 讀輸出的那頭先走（`checks.sh | tail` 按 Ctrl-C、關終端機都是這樣）：說不出話也要停得下來。
        drop((child.stdout.take(), child.stderr.take()));
        let to = format!("{}{}", if whole_group { "-" } else { "" }, child.id());
        let sent = Command::new("kill")
            .args(["-s", signal, "--", &to])
            .status();
        assert!(sent.unwrap().success());
        assert_eq!(child.wait().unwrap().code(), Some(code), "{signal}");
        assert!(
            !s.repo().join("target/checks/result.txt").exists(),
            "{signal}：留著結果"
        );
        // 沒停的話，睡完會多記一行、後面的步驟也會記。
        std::thread::sleep(std::time::Duration::from_millis(2300));
        assert_eq!(lines().lines().last(), Some("test-parallel"), "{signal}");
    }
}

/// 比不出改了什麼：沒指定時全跑；有指定就停下，不能當成什麼都沒改。
#[test]
fn an_unknown_base_never_means_nothing_changed() {
    let s = Site::new("base");
    s.git(&["update-ref", "-d", "refs/remotes/origin/main"]);
    let ran = s.run(&["small", "--list"], &[]);
    assert_eq!(ran.code, Some(0), "{}", ran.all);
    assert_eq!(ran.picked(), ALL, "{}", ran.all);
    assert!(ran.says("全跑，因為比不出改了什麼"), "{}", ran.all);
    assert!(
        ran.all.contains("當成全部改了") && ran.all.contains("瀏覽器配假資料"),
        "{}",
        ran.all
    );

    // 找得到要比的提交，但比的那一步失敗。
    let real = Command::new("bash")
        .args(["-c", "command -v git"])
        .output()
        .unwrap();
    exec_file::write(
        &s.dir.join("bin/git"),
        &format!(
            "#!/bin/sh\n[ \"$1\" != diff ] || exit 1\nexec {} \"$@\"\n",
            said(&real).trim()
        ),
    );
    let ran = s.run(&["small", "--base", "HEAD"], &[]);
    assert_eq!((ran.code, ran.log.len()), (Some(2), 0), "{}", ran.all);
    std::fs::remove_file(s.dir.join("bin/git")).unwrap();

    // GitHub 上只抓一層：沒有前一筆可以比。
    s.write("README.md", "二\n");
    s.commit("第二顆");
    let shallow = s.dir.join("shallow");
    let from = format!("file://{}", s.repo().display());
    s.git(&[
        "clone",
        "-q",
        "--depth",
        "1",
        &from,
        shallow.to_str().unwrap(),
    ]);
    let ran = s.run_in(&shallow, &["small", "--base", "HEAD^1"], &[]);
    assert_eq!(ran.code, Some(2), "{}", ran.all);
    assert!(ran.log.is_empty(), "比不出來還是跑了：{:?}", ran.log);
    // 抓兩層就比得出來。
    let ran = s.run(&["small", "--list", "--base", "HEAD^1"], &[]);
    assert_eq!((ran.code, ran.picked().len()), (Some(0), 0), "{}", ran.all);
}

const SMALL: &[&str] = &[
    "cargo fmt --all --check",
    "cargo clippy --workspace --all-targets --locked -- -D warnings",
    "test-parallel --skip foreman/slow_store foreman/slow_web",
    "control-lines",
    "node --test web/tests/a.test.mjs",
];
/// 改了它，只有每次都跑的那個測試會跑：`SMALL` 就是這樣的一輪。
const MAIN_RS: (&str, &str) = ("crates/foreman/src/main.rs", "// 改了\n");
const FAKE_DATA: &str = "node scripts/web-check.mjs";
const NO_BROWSER: &str = "這一台沒跑：瀏覽器（公開的專案由另外幾台跑；私人的在本機與大檢查跑）";

/// 改到畫面才跑真瀏覽器，全跑時也跑；帶 `--no-browser` 時不跑，但要說沒跑。
#[test]
fn small_opens_the_browser_only_for_screen_changes() {
    let s = Site::new("screen");
    s.write(MAIN_RS.0, MAIN_RS.1);
    let ran = s.run(&["small"], &[]);
    assert_eq!(ran.log, SMALL);
    s.reset();
    let ran = s.run(&["small"], &[]);
    assert_eq!(ran.log, [&FULL[..5], &[FAKE_DATA]].concat(), "什麼都沒改");
    // 送資料給畫面的後端：foreman 叫的那種才看。
    s.write("crates/foreman/src/web/mod.rs", "// 改了\n");
    let ran = s.run(&["small"], &[]);
    assert_eq!(ran.log.len(), SMALL.len(), "{:?}", ran.log);
    s.reset();
    for file in [
        "web/js/app.js",
        "web/css/中文.css",
        "web/index.html",
        "web/work.html",
        "web/prevent.html",
        "web/fixtures/a.json",
        "web/assets/a.svg",
        "scripts/web-check.mjs",
        "scripts/web-check-work.mjs",
        "scripts/web-check-work-real.mjs",
        "scripts/job-id.mjs",
        "scripts/web-check-prevent.mjs",
        "web/security-headers.json",
        "scripts/web-dev.mjs",
    ] {
        s.write(file, "改了\n");
        let ran = s.run(&["small"], &[]);
        assert_eq!(ran.log, [SMALL, &[FAKE_DATA]].concat(), "{file}");
        let ran = s.run(&["small", "--no-browser"], &[]);
        assert_eq!(ran.log, SMALL, "{file}");
        assert!(
            ran.result.lines().any(|l| l == NO_BROWSER),
            "{}",
            ran.result
        );
        s.reset();
    }
    s.write("web/tests/b.test.mjs", "");
    let ran = s.run(&["small"], &[]);
    assert!(
        !ran.log.contains(&FAKE_DATA.to_string()),
        "只改網頁的測試：{:?}",
        ran.log
    );
}

/// 瀏覽器檢查用到的每一支 `scripts/*.mjs`，改到時都要開瀏覽器：漏一支，改壞它合併前看不出來。
#[test]
fn every_script_the_browser_check_uses_opens_the_browser() {
    let checks = std::fs::read_to_string(repo_file("scripts/checks.sh")).unwrap();
    let ui = checks.lines().find_map(|l| l.strip_prefix("UI='")).unwrap();
    let ui = ui.strip_suffix('\'').unwrap();
    let mut seen = vec!["web-check.mjs".to_string()];
    let mut at = 0;
    while at < seen.len() {
        let text = std::fs::read_to_string(repo_file(&format!("scripts/{}", seen[at]))).unwrap();
        // 引號裡是 `./…`、前面接 `from`、`import` 或 `import(` 的都算，中間有沒有空白、換行都一樣。
        for quote in ['\'', '"'] {
            let mut rest = text.as_str();
            while let Some((before, used)) = rest.split_once(&format!("{quote}./")) {
                let before = before.trim_end();
                let before = before.strip_suffix('(').unwrap_or(before).trim_end();
                let name = used.split(quote).next().unwrap();
                if (before.ends_with("from") || before.ends_with("import"))
                    && repo_file(&format!("scripts/{name}")).exists()
                    && !seen.iter().any(|s| s == name)
                {
                    seen.push(name.to_string());
                }
                rest = used;
            }
        }
        at += 1;
    }
    assert!(seen.len() >= 5, "找不到它用到的檔：{seen:?}");
    for name in &seen {
        let file = format!("scripts/{name}");
        let out = Command::new("bash")
            .args(["-c", r#"grep -qE "$1" <<< "$2""#, "-", ui, &file])
            .status()
            .unwrap();
        assert!(out.success(), "checks.sh 的 UI 沒寫到 {file}");
    }
}

const ON_GITHUB: (&str, &str) = ("GITHUB_ACTIONS", "true");
const NO_TESTS: &str = "這一台沒跑：Rust 測試（公開的專案由另外幾台跑；私人的要在推之前的本機跑）";

/// `--browser`：只跑點名的那一種，要不要跑照改到哪些檔；沒有要跑的是綠的、寫明沒跑，紅了就是紅的。
#[test]
fn one_kind_of_browser_check_runs_alone() {
    let s = Site::new("one-browser");
    let part = format!("{FAKE_DATA} --part 2/3");
    let (check, real) = (&FULL[6..7], &FULL[6..]);
    let live = &FULL[7..];
    let rows: [(&str, &str, bool, &[&str]); 5] = [
        // 改到哪個檔、`這次算`、配假資料那種跑不跑、另外兩種跑哪幾步。
        ("web/js/app.js", "只改網頁", true, real),
        ("crates/foreman/src/web/mod.rs", "一般改動", false, live),
        ("crates/foreman/src/store/mod.rs", "一般改動", false, &[]),
        ("README.md", "一般改動", false, &[]),
        ("Cargo.toml", "一般改動", true, real),
    ];
    assert!(check[0].ends_with("--self-test") && live.len() == 2);
    for (file, says, fake, real) in rows {
        s.write(file, "改了\n");
        for (kind, want) in [
            ("fake", if fake { vec![FAKE_DATA] } else { vec![] }),
            ("fake 2/3", if fake { vec![&*part] } else { vec![] }),
            ("real", real.to_vec()),
        ] {
            let args = ["small", "--browser", kind];
            let ran = s.run(&args, &[]);
            assert_eq!(ran.log, want, "{file} {kind}：{}", ran.all);
            let last = format!("瀏覽器這一種過（{kind}）");
            assert_eq!((ran.code, ran.last()), (Some(0), &*last), "{}", ran.all);
            assert!(!ran.result.contains("全過"), "{}", ran.result);
            // 看時間的指令（batch.mjs ci）靠這行知道是哪一類。
            assert!(ran.says(&format!("這次算：{says}")), "{file}：{}", ran.all);
            assert_eq!(
                ran.result.contains("沒跑：瀏覽器"),
                want.is_empty() || want == live,
                "{file} {kind}：{}",
                ran.result
            );
            // ci.yml 靠 `會跑：瀏覽器` 決定裝不裝瀏覽器：沒有要跑的時候冒號後面是空的。
            let list = s.run(&["small", "--browser", kind, "--list"], &[]);
            assert_eq!((list.code, list.log.len()), (Some(0), 0), "{}", list.all);
            let will = list.all.lines().find_map(|l| l.strip_prefix("會跑："));
            let will = will.expect(&list.all);
            assert_eq!(will.is_empty(), want.is_empty(), "{file} {kind}：{will}");
            assert!(will.is_empty() || will.starts_with("瀏覽器"), "{will}");
            for bad in &want {
                let red = s.run(&args, &[("BAD", bad)]);
                assert_eq!(red.code, Some(1), "{file} {kind} {bad}：{}", red.all);
                assert!(red.last().starts_with("紅：瀏覽器"), "{}", red.all);
            }
        }
        s.reset();
    }
    // 挑不出來時照跑，不當成沒改到畫面。
    s.write("scripts/long-tests.mjs", "process.exitCode = 1;\n");
    let ran = s.run(&["small", "--browser", "real"], &[]);
    assert_eq!(ran.log, real, "{}", ran.all);
}

/// `--no-tests`：正好少跑 Rust 測試那一項，結果寫明沒跑；其他每一項紅了整輪照樣紅。
#[test]
fn without_tests_everything_else_still_counts() {
    let s = Site::new("no-tests");
    s.write(MAIN_RS.0, MAIN_RS.1);
    let args = &["small", "--no-tests"][..];
    let rest: Vec<&str> = (SMALL.iter().copied())
        .filter(|l| !l.starts_with("test-parallel"))
        .collect();
    assert_eq!(rest.len(), SMALL.len() - 1);
    let ran = s.run(args, &[ON_GITHUB]);
    assert_eq!(ran.log, rest);
    assert_eq!((ran.code, ran.last()), (Some(0), "全過"), "{}", ran.all);
    assert!(ran.result.lines().any(|l| l == NO_TESTS), "{}", ran.result);
    // 這次算哪一種照樣說；沒跑測試就不說跑幾個，看的人會以為跑了。
    assert!(ran.says("這次算：一般改動"), "{}", ran.all);
    assert!(
        !ran.all.contains("後端測試跑") && !ran.all.contains("留給大檢查"),
        "{}",
        ran.all
    );
    for (bad, step) in rest
        .iter()
        .zip(["排版", "clippy", "控制程式行數", "網頁測試"])
    {
        let ran = s.run(args, &[ON_GITHUB, ("BAD", bad)]);
        assert_eq!(ran.log, rest, "{bad} 紅了之後");
        assert_eq!(
            (ran.code, ran.last()),
            (Some(1), format!("紅：{step}").as_str())
        );
    }
    let ran = s.run(&["small", "--no-tests", "--list"], &[ON_GITHUB]);
    assert!(ran.log.is_empty(), "{:?}", ran.log);
    assert!(ran.all.lines().any(|l| l == NO_TESTS), "{}", ran.all);
    let will = ran
        .all
        .lines()
        .find_map(|l| l.strip_prefix("會跑："))
        .expect(&ran.all);
    assert!(!will.split('、').any(|n| n == "測試"), "{}", ran.all);
    // 兩件都沒跑，兩行都要在。
    s.write("web/js/app.js", "改了\n");
    let ran = s.run(&["small", "--no-tests", "--no-browser"], &[ON_GITHUB]);
    assert_eq!(ran.log, rest);
    for line in [NO_TESTS, NO_BROWSER] {
        assert!(ran.result.lines().any(|l| l == line), "{}", ran.result);
    }
}

/// 本機少跑了測試就沒有人跑：只有 GitHub 上收（小檢查與大檢查都由別台跑測試），不然不收，也不留著上一次的「全過」。
#[test]
fn only_github_may_leave_tests_out() {
    let s = Site::new("no-tests-refused");
    for (args, vars) in [
        (&["small", "--no-tests"][..], &[][..]),
        (&["small", "--no-tests", "--list"], &[]),
        (&["small", "--no-tests"], &[("GITHUB_ACTIONS", "")]),
        (&["small", "--no-tests"], &[("GITHUB_ACTIONS", "false")]),
        (&["full", "--no-tests"], &[]),
        (&["full", "--no-tests", "--list"], &[]),
    ] {
        s.write("target/checks/result.txt", "全過\n");
        let ran = s.run(args, vars);
        assert_eq!(ran.code, Some(2), "{args:?} {vars:?}：{}", ran.all);
        assert!(ran.log.is_empty(), "{args:?} {vars:?}：{:?}", ran.log);
        assert_eq!(ran.result, "", "{args:?} {vars:?}：留著上一次的結果");
    }
}

/// 測試拿到的設定檔位置每次都是新的空資料夾，不是這台電腦原本的，紅了再跑的那次也是。
#[test]
fn tests_get_an_empty_config_folder_every_time() {
    let s = Site::new("config");
    let mine = s.dir.join("mine");
    std::fs::create_dir(&mine).unwrap();
    let seen = s.dir.join("seen");
    for (args, case, times) in [
        (&["small"][..], "ok", 1),
        (&["full"], "ok", 1),
        (&["full"], "flaky", 2),
        (&["full"], "compile-then-ok", 2),
    ] {
        let _ = std::fs::remove_file(&seen);
        let vars = [
            ("CASE", case),
            ("SHOW_CONF", seen.to_str().unwrap()),
            ("XDG_CONFIG_HOME", mine.to_str().unwrap()),
        ];
        let ran = s.run(args, &vars);
        assert_eq!(ran.code, Some(0), "{args:?} {case}：{}", ran.all);
        let text = std::fs::read_to_string(&seen).unwrap();
        assert_eq!(text.lines().count(), times, "{args:?} {case}：{text}");
        for line in text.lines() {
            let (files, dir) = line.split_once(' ').unwrap();
            assert_eq!(files, "0", "{args:?} {case}：不是空的：{text}");
            assert!(
                dir.starts_with('/') && Path::new(dir) != mine,
                "{args:?} {case}：{text}"
            );
        }
    }
}

const FULL: &[&str] = &[
    "cargo fmt --all --check",
    "cargo clippy --workspace --all-targets --locked -- -D warnings",
    "test-parallel",
    "control-lines",
    "node --test web/tests/a.test.mjs",
    FAKE_DATA,
    "node scripts/web-check.mjs --self-test",
    "cargo build --locked -p foreman",
    "node scripts/web-check.mjs --foreman target/debug/foreman --out target/web-shots-real",
];

/// 大檢查一項不少；不管哪一項紅，整輪都紅、說得出是哪一項、其他照跑。
#[test]
fn full_runs_everything_and_any_red_makes_it_red() {
    let s = Site::new("full");
    // 只改網頁時也一樣：叫測試那支時什麼名單都不帶（`FULL` 那行後面沒有字）。分份見 the_full_one_splits_like_the_small_one。
    s.write("web/js/app.js", "改了\n");
    let ran = s.run(&["full"], &[]);
    assert_eq!(ran.log, FULL);
    assert!(!ran.all.contains("這次算") && !ran.all.contains("留給大檢查"));
    assert_eq!((ran.code, ran.last()), (Some(0), "全過"), "{}", ran.all);

    let steps = [
        "排版",
        "clippy",
        "測試",
        "控制程式行數",
        "網頁測試",
        "瀏覽器配假資料",
        "瀏覽器檢查自己有沒有壞",
        "瀏覽器接真的控制程式",
        "瀏覽器接真的控制程式",
    ];
    for (i, bad) in FULL.iter().enumerate() {
        let ran = s.run(&["full"], &[("BAD", bad)]);
        assert_eq!(ran.code, Some(1), "{bad}：{}", ran.all);
        assert_eq!(ran.last(), format!("紅：{}", steps[i]), "{bad}");
        let mut seen = ran.log.clone();
        seen.dedup();
        for other in FULL {
            // 編不出執行檔時，接真的控制程式那種沒東西可跑。
            let no_binary = i == 7 && *other == FULL[8];
            assert_eq!(
                seen.iter().any(|l| l == other),
                !no_binary,
                "{bad} 紅了之後的 {other}"
            );
        }
        // 結果固定的三項不重跑，其他再跑一次。
        let times = ran.log.iter().filter(|l| l == bad).count();
        let fixed = [0, 1, 3].contains(&i);
        assert_eq!(times, if fixed { 1 } else { 2 }, "{bad} 跑了幾次");
    }
    let ran = s.run(&["full", "--no-browser"], &[]);
    assert_eq!(ran.log, FULL[..5]);
    assert!(ran.result.contains("沒跑：瀏覽器\n"), "{}", ran.result);
    // 小檢查紅了不重跑。
    s.reset();
    s.write(MAIN_RS.0, MAIN_RS.1);
    let ran = s.run(&["small"], &[("BAD", "test-parallel*")]);
    assert_eq!((ran.code, ran.last()), (Some(1), "紅：測試"), "{}", ran.all);
    assert_eq!(ran.log, SMALL);
}

/// 偶發紅：第二次過就算過，但結果留得下「第一次紅」。
#[test]
fn a_flake_passes_and_is_written_down() {
    let s = Site::new("flake");
    for (bad, step) in [(FULL[4], "網頁測試"), (FULL[5], "瀏覽器配假資料")] {
        let ran = s.run(&["full"], &[("BAD", bad), ("TIMES", "1")]);
        assert_eq!((ran.code, ran.last()), (Some(0), "全過"), "{}", ran.all);
        let line = ran.result.lines().find(|l| l.starts_with(step)).unwrap();
        assert!(line.contains("第一次紅，再跑過了"), "{line}");
    }
}

/// 仿 #550：網頁檔、README、`checks_script.rs`，加上 `checks.sh` 裡「哪些檔要看畫面」那一行。
/// 大半的後端測試留給大檢查；讀得到這些檔的照跑，最久的兩個不在裡面。
#[test]
fn a_web_change_leaves_most_tests_for_the_full_run() {
    let s = Site::real("web-change");
    let checks = std::fs::read_to_string(s.repo().join("scripts/checks.sh")).unwrap();
    let more = checks.replacen("UI='^(", "UI='^(web/more\\.html$|", 1);
    assert_ne!(more, checks);
    for file in [
        "web/js/work.js",
        "web/css/work.css",
        "README.md",
        "crates/foreman/tests/checks_script.rs",
    ] {
        let old = std::fs::read_to_string(s.repo().join(file)).unwrap();
        s.write(file, &format!("{old}\n// 改了\n"));
    }
    s.write("scripts/checks.sh", &more);
    s.write("web/more.html", "新的一頁\n");
    let ran = s.run(&["small", "--list", "--no-browser"], &[]);
    assert_eq!(ran.code, Some(0), "{}", ran.all);
    assert!(ran.says("這次算：只改網頁"), "{}", ran.all);
    let line = ran.all.lines().find(|l| l.starts_with("後端測試跑 "));
    let numbers: Vec<usize> = (line.expect(&ran.all).split(' '))
        .filter_map(|w| w.parse().ok())
        .collect();
    let picked = ran.picked();
    assert_eq!(numbers[0], picked.len(), "{}", ran.all);
    assert!(numbers[1] > numbers[0], "{}", ran.all);
    for name in [
        "checks_script",
        "stage_script_readme",
        "readme_who",
        "web_server",
    ] {
        assert!(
            picked.contains(&format!("foreman/{name}").as_str()),
            "{name}"
        );
    }
    for name in ["stage_script", "redteam_run", "store_open"] {
        assert!(
            !picked.contains(&format!("foreman/{name}").as_str()),
            "{name}"
        );
    }
}

/// 沒登記、會讀網頁檔的測試，不管用哪種寫法讀，只改網頁時都留下來跑。想不跑要寫理由。
#[test]
fn a_test_that_reads_web_files_is_always_kept() {
    let s = Site::new("reads-web");
    let root = "Path::new(env!(\"CARGO_MANIFEST_DIR\"))";
    let reads = [
        // 直接寫路徑。
        "const A: &str = include_str!(\"../../../web/js/app.js\");\n".to_string(),
        "fn a() {\n    std::fs::read_to_string(\"../../web/js/app.js\");\n}\n".into(),
        "const A: &str = \"../../web/js\";\nfn a() {\n    list(A);\n}\n".into(),
        // 從專案資料夾接出來。
        format!("fn a() {{\n    read({root}.join(\"../../web/js/app.js\"));\n}}\n"),
        format!("fn a() {{\n    let web = {root}.join(\"../../web\");\n    read(web.join(\"js\").join(\"app.js\"));\n}}\n"),
        format!("fn a() {{\n    for n in names() {{\n        read({root}.join(format!(\"../../web/js/{{n}}.js\")));\n    }}\n}}\n"),
        "fn a() {\n    read(std::env::current_dir().unwrap().join(\"../../web/js/app.js\"));\n}\n".into(),
        // 看不出讀哪個檔。
        format!("fn top() -> PathBuf {{\n    {root}.join(\"../..\")\n}}\nfn a() {{\n    run().current_dir(top());\n}}\n"),
        "fn a() {\n    read(Path::new(&std::env::var(\"CARGO_MANIFEST_DIR\").unwrap()).join(x));\n}\n".into(),
        "fn a() {\n    read(Path::new(file!()).join(x));\n}\n".into(),
        "fn a() -> Option<()> {\n    let here = std::env::current_dir().ok()?;\n    read(here.join(x));\n}\n".into(),
        // 從專案資料夾往上找：每一種接法，之後接什麼都不用看。
        format!("fn a() {{\n    read({root}.ancestors().nth(2).unwrap().join(\"web/js/app.js\"));\n}}\n"),
        format!("fn a() {{\n    let top = {root}.parent().and_then(Path::parent).unwrap();\n    read(top.join(\"web/js/app.js\"));\n}}\n"),
        "fn a() {\n    let mut p = PathBuf::from(env!(\"CARGO_MANIFEST_DIR\"));\n    p.pop();\n    p.pop();\n    read(p.join(\"web/js/app.js\"));\n}\n".into(),
        format!("fn a() {{\n    let here = {root};\n    let top = here.components().take(3).collect::<PathBuf>();\n    read(top.join(x));\n}}\n"),
        format!("fn a() {{\n    let tests = {root}.join(\"tests\");\n    read(tests.ancestors().nth(3).unwrap().join(x));\n}}\n"),
        format!("fn a() {{\n    helper({root});\n}}\n"),
        format!("fn a() {{\n    let here = {root};\n    helper(&here);\n}}\n"),
        "fn here() -> PathBuf {\n    PathBuf::from(env!(\"CARGO_MANIFEST_DIR\"))\n}\nfn a() {\n    helper(&here());\n}\n".into(),
        format!("fn top() -> PathBuf {{\n    {root}.join(\"../..\")\n}}\nfn a() {{\n    let f = top;\n    read(f().join(x));\n}}\n"),
        format!("fn file(p: &str) -> PathBuf {{\n    {root}.join(\"../..\").join(p)\n}}\nfn a() {{\n    read(file(\"scripts\").join(\"../web/js/app.js\"));\n}}\n"),
        "fn a() {\n    read(format!(\"{}/{}\", env!(\"CARGO_MANIFEST_DIR\"), x));\n}\n".into(),
        "const A: &str = concat!(env!(\"CARGO_MANIFEST_DIR\"), \"/\");\nfn a() {\n    helper(A);\n}\n".into(),
        "fn a() {\n    let mut p = PathBuf::from(env!(\"CARGO_BIN_EXE_foreman\"));\n    while !p.join(\"Cargo.lock\").exists() {\n        p.pop();\n    }\n    read(p.join(x));\n}\n".into(),
        format!("fn a() {{\n    let docs = {root}.join(\"../../docs\");\n    read(docs.with_file_name(\"web\").join(x));\n}}\n"),
        format!("fn a() {{\n    let mut p = {root}.join(\"../../docs\");\n    p = sibling(p, \"web\");\n    read(p.join(x));\n}}\n"),
        "fn a() {\n    let exe = Path::new(env!(\"CARGO_BIN_EXE_foreman\"));\n    let top = exe.parent().unwrap().parent().unwrap().parent().unwrap();\n    read(top.join(x));\n}\n".into(),
        "fn a() {\n    let top = Path::new(env!(\"CARGO_BIN_EXE_foreman\")).parent().unwrap().parent().unwrap().parent().unwrap();\n    read(top.join(x));\n}\n".into(),
        // 從現在的資料夾往上走。
        "fn a() {\n    let up = std::fs::canonicalize(\"..\").unwrap();\n    read(up.join(\"../web/js/app.js\"));\n}\n".into(),
        "fn a() {\n    read(Path::new(\"../..\").join(\"web/js/app.js\"));\n}\n".into(),
        "fn a() {\n    let top = Path::new(\"../..\");\n    read(top.join(\"web/js/app.js\"));\n}\n".into(),
        "fn a() {\n    let top = Path::new(\"../..\");\n    read(top.join(x));\n}\n".into(),
        "fn a() {\n    read(Path::new(\"..\").join(\"..\").join(\"web/js/app.js\"));\n}\n".into(),
        "fn a() {\n    let top = std::fs::canonicalize(\"../..\").unwrap();\n    read(top.join(\"web/js/app.js\"));\n}\n".into(),
        "fn a() {\n    Command::new(\"cat\").arg(\"web/js/app.js\").current_dir(\"../..\");\n}\n".into(),
        "fn a() {\n    for n in names() {\n        read(format!(\"../../{n}\"));\n    }\n}\n".into(),
        "fn a() {\n    read(format!(\"../../{}\", x));\n}\n".into(),
        "const TOP: &str = \"../../\";\nfn a() {\n    read(TOP.to_owned() + \"web/js/app.js\");\n}\n".into(),
        "fn a() {\n    read([\"..\", \"..\", \"web\"].iter().collect::<PathBuf>());\n}\n".into(),
        // 路徑裡帶萬用字元、變數、佔位字，或後面黏著別的指令：看不出是哪個檔，退到找得到的資料夾。
        "fn a() {\n    sh(\"cat ../../web/js/*.js\");\n}\n".into(),
        "fn a() {\n    sh(\"for f in text work; do cat ../../web/js/$f.js; done\");\n}\n".into(),
        "fn a() {\n    sh(\"cat ../../web/js/app.js|wc -l\");\n}\n".into(),
        "fn a() {\n    sh(\"test -f ../../web/js/app.js&&echo y\");\n}\n".into(),
        "fn a() {\n    sh(\"ls -R ../../web|wc -l\");\n}\n".into(),
        "fn a() {\n    sh(\"cat ../../w*/js/app.js\");\n}\n".into(),
        "fn a() {\n    sh(\"cat ../../$d/js/app.js\");\n}\n".into(),
        "fn a() {\n    glob(\"../../web/js/*.js\");\n}\n".into(),
        "fn a() {\n    glob(Path::new(env!(\"CARGO_MANIFEST_DIR\")).join(\"../../web/js/*.js\"));\n}\n".into(),
        "fn a() {\n    glob(concat!(env!(\"CARGO_MANIFEST_DIR\"), \"/../../web/js/*.js\"));\n}\n".into(),
        "fn a() {\n    glob(format!(\"{}/../../web/js/*.js\", env!(\"CARGO_MANIFEST_DIR\")));\n}\n".into(),
        "fn a() {\n    read(\"../../web/js/NAME.js\".replace(\"NAME\", x));\n}\n".into(),
        "fn a() {\n    read(\"../../DIR/app.js\".replace(\"DIR\", x));\n}\n".into(),
        // 叫別的程式去找、去拿。
        "fn a() {\n    sh(\"git show HEAD:web/js/$f\");\n}\n".into(),
        "fn a() {\n    sh(\"x=$(git show HEAD:$f)\");\n}\n".into(),
        "fn a() {\n    sh(\"cd .. && cat ../web/js/app.js\");\n}\n".into(),
        "fn a() {\n    sh(\"npm --prefix=../.. test\");\n}\n".into(),
        "fn a() {\n    sh(\"cat ${PWD%/crates/*}/web/js/app.js\");\n}\n".into(),
        "fn a() {\n    git(&[\"show\", \"HEAD:web/js/app.js\"]);\n}\n".into(),
        "fn a() {\n    Command::new(\"node\").arg(\"../../scripts/runs-web.mjs\");\n}\n".into(),
        "fn a() {\n    let top = git(&[\"rev-parse\", \"--show-toplevel\"]);\n    read(Path::new(top.trim()).join(x));\n}\n".into(),
        "fn a() {\n    sh(\"cd ../.. && cat web/js/app.js\");\n}\n".into(),
        "fn a() {\n    sh(\"cat ../../web/js/app.js\");\n}\n".into(),
        format!("fn a() {{\n    let docs = {root}.join(\"../../docs\");\n    read(format!(\"{{}}/../web/js/app.js\", docs.display()));\n}}\n"),
        // 起網頁伺服器去要東西、直接問編進執行檔的網頁檔。
        "fn a() {\n    Command::new(\"curl\").arg(format!(\"{url}js/app.js\"));\n}\n".into(),
        "fn a() {\n    sh(&format!(\"curl -s {url}js/app.js\"));\n}\n".into(),
        "fn a() {\n    ureq::get(&format!(\"{url}js/app.js\")).call();\n}\n".into(),
        "use foreman::web::{files, pair};\nfn a() {\n    files::find(\"/js/app.js\");\n}\n".into(),
        "mod http_common;\nfn a() {\n    http_common::get(at, \"/js/app.js\");\n}\n".into(),
        "fn a() {\n    std::net::TcpStream::connect(at);\n}\n".into(),
        "fn a() {\n    foreman::web::files::find(\"/js/app.js\");\n}\n".into(),
    ];
    // 沒讀網頁檔的不留：跟得到只讀別的檔的、拿 `../` 當假資料的、註解裡提到的。不然什麼都留，等於沒挑。
    let others = [
        "// 見 TcpStream 與 file!()\nfn a() {\n    refuse(\"../../nowhere/x\");\n    symlink(\"../..\", x);\n    read(\"web/js/app.js\");\n}\n".to_string(),
        format!("fn a() {{\n    let docs = {root}.join(\"../../docs\");\n    read(docs.join(name)).unwrap();\n    assert!(docs.join(\"guide.md\").exists());\n}}\n"),
        format!("fn a() {{\n    let text = {root}.parent().unwrap().parent().unwrap().join(\"docs/guide.md\");\n    let text = read(text).unwrap();\n    let part = text.split(\"x\").nth(1);\n}}\n"),
        "fn a() {\n    let top = Path::new(\"../..\");\n    read(top.join(\"docs/guide.md\")).unwrap();\n}\n".into(),
        format!("fn file(p: &str) -> PathBuf {{\n    {root}.join(\"../..\").join(p)\n}}\nfn a() {{\n    read(file(\"docs/guide.md\")).unwrap();\n}}\n"),
        "fn a() {\n    sh(\"cat ../../docs/*.md|wc -l; git show HEAD:docs/guide.md\");\n}\n".into(),
        "fn a() {\n    glob(\"../../docs/*.md\");\n}\n".into(),
        "fn a() {\n    refuse(\"../../nowhere/*.js\");\n}\n".into(),
    ];
    // 一個例子一個測試檔，全部放好再一次挑完：一個一個試要跑一百多次。
    s.write("crates/foreman/tests/http_common/mod.rs", "// 問網頁\n");
    // 引了別支、那一支才讀網頁檔的腳本。
    s.write(
        "scripts/runs-web.mjs",
        "import { x } from './reads-web.mjs';\n",
    );
    s.write("scripts/reads-web.mjs", "read('web/js/app.js');\n");
    let mut names = Vec::new();
    for (i, text) in reads.iter().enumerate() {
        s.write(&format!("crates/foreman/tests/reads{i}.rs"), text);
        // 只寫在共用模組裡的也要認得；從那裡引的檔多往上一層。
        let shared = text.replace("(\"../../../web", "(\"../../../../web");
        s.write(&format!("crates/foreman/tests/common{i}/mod.rs"), &shared);
        s.write(
            &format!("crates/foreman/tests/shares{i}.rs"),
            &format!("mod common{i};\n"),
        );
        names.push((format!("foreman/reads{i}"), text));
        names.push((format!("foreman/shares{i}"), text));
    }
    for (i, text) in others.iter().enumerate() {
        s.write(&format!("crates/foreman/tests/other{i}.rs"), text);
    }
    s.commit("多幾支測試");
    s.write("web/js/app.js", "改了\n");
    let ran = s.run(&["small", "--list", "--base", "HEAD"], &[]);
    assert!(ran.says("這次算：只改網頁"), "{}", ran.all);
    let picked = ran.picked();
    for (name, text) in &names {
        assert!(picked.contains(&name.as_str()), "漏了 {name}：{text}");
    }
    for (i, text) in others.iter().enumerate() {
        let name = format!("foreman/other{i}");
        assert!(!picked.contains(&name.as_str()), "不用跑 {name}：{text}");
    }
    assert!(picked.contains(&QUICK), "每次都跑的：{}", ran.all);
    assert_eq!(picked.len(), names.len() + 1, "{}", ran.all);
    s.reset();

    let file = "crates/foreman/tests/fresh.rs";
    // 起伺服器的寫了理由才不跑；理由是空的，自己檢查那支會紅。
    s.tables(&format!("{TESTS}\n  fresh: ['docs/'],"), EVERY, BUILD);
    let list = std::fs::read_to_string(s.repo().join("scripts/long-tests.mjs")).unwrap();
    for (why, code) in [("只問 /api/", 0), ("", 1)] {
        s.write(file, "fn a() {\n    std::net::TcpStream::connect(at);\n}\n");
        let row = format!("\n  'fresh 網頁': '{why}',");
        s.write(
            "scripts/long-tests.mjs",
            &set_table(&list, "READS_ANYWAY", &row),
        );
        let out = Command::new(real_node())
            .arg(s.repo().join("scripts/long-tests.mjs"))
            .arg("--problems")
            .output()
            .unwrap();
        assert_eq!(out.status.code(), Some(code), "{}", said(&out));
        assert_eq!(said(&out).contains("「fresh 網頁」沒寫理由"), code == 1);
        s.commit("寫了理由");
        s.write("web/js/app.js", "改了\n");
        let ran = s.run(&["small", "--list", "--base", "HEAD"], &[]);
        let want = &["foreman/fresh", QUICK][1 - code as usize..];
        assert_eq!(ran.picked(), want, "{}", ran.all);
        s.reset();
    }

    // 真的那份：`redteam_run` 只在改到替它登記的檔時才跑。
    let s = Site::real("reads-web-real");
    for (file, runs) in [
        ("web/js/text.js", false),
        ("scripts/web-check.mjs", false),
        ("README.md", false),
        ("web/tests/redteam.test.mjs", true),
        ("crates/foreman/tests/redteam_run.rs", true),
        ("scripts/redteam.mjs", true),
        ("scripts/stage-args.mjs", true),
        ("tables/redteam.toml", true),
        ("tables/prompts/redteam-plan.md", true),
    ] {
        let ran = s.touching(&[file]);
        assert_eq!(
            ran.picked().contains(&"foreman/redteam_run"),
            runs,
            "{file}：{}",
            ran.all
        );
    }
}

/// 只改名單（哪個測試跟哪些檔有關、哪些檔要看畫面）時只跑有關的；改到做法、比不出舊內容時照舊全跑。
#[test]
fn a_change_to_only_the_lists_is_not_a_full_run() {
    let s = Site::new("lists");
    let mjs = "scripts/long-tests.mjs";
    let long = format!("{TESTS}\n  // 寫了好幾行的\n  quick: [\n    'docs/',\n  ],");
    s.tables(&long, "", BUILD);
    s.commit("名單");
    let old = std::fs::read_to_string(s.repo().join(mjs)).unwrap();
    let table = |name: &str, body: &str| set_table(&old, name, body);
    let pick = |file: &str, text: &str, why: &str| {
        assert_ne!(
            text,
            std::fs::read_to_string(s.repo().join(file)).unwrap(),
            "{why}"
        );
        s.write(file, text);
        let ran = s.run(&["small", "--list", "--base", "HEAD"], &[]);
        s.git(&["checkout", "-q", "--", "."]);
        assert_eq!(ran.code, Some(0), "{why}：{}", ran.all);
        ran
    };
    for (text, want, why) in [
        (
            table(
                "TESTS",
                &long.replace("'docs/'],", "'docs/', `${SRC}main.rs`, CORE],"),
            ),
            &[SLOW_WEB][..],
            "一列多寫幾個路徑",
        ),
        (
            table(
                "TESTS",
                &long.replace("    'docs/',\n", "    'docs/', // 說明\n    'web/',\n"),
            ),
            &[QUICK],
            "好幾行的那列多一行",
        ),
        (
            table(
                "TESTS",
                &long.replace("\n  slow_web: ['crates/foreman/src/web/', 'docs/'],", ""),
            ),
            &[SLOW_WEB],
            "拿掉一列",
        ),
        (
            table("TESTS", &format!("{long}\n  gone: ['docs/'],")),
            &[],
            "多一列還沒有的測試",
        ),
        (
            table("TESTS", &long.replace("寫了好幾行的", "換個說法")),
            &[],
            "只改註解",
        ),
        (
            table("READS_ANYWAY", "\n  'slow_store docs': '理由',"),
            &[SLOW_STORE],
            "寫理由",
        ),
        (
            table("EVERY_TIME", "\n  slow_web: '掃全部程式碼',"),
            &[SLOW_WEB],
            "多一個每次都跑的",
        ),
        (
            table("BUILD_ONLY", &BUILD.replace("進入點", "換個說法")),
            &[],
            "不用跑的理由",
        ),
        (
            table("SECONDS", "\n  slow_store: 40,"),
            &[SLOW_STORE],
            "幾秒",
        ),
    ] {
        let ran = pick(mjs, &text, why);
        assert_eq!(ran.picked(), want, "{why}：{}", ran.all);
        assert!(!ran.all.contains("全跑"), "{why}：{}", ran.all);
    }
    let sh = "scripts/checks.sh";
    let checks = std::fs::read_to_string(s.repo().join(sh)).unwrap();
    let ui = checks.replacen("UI='^(", "UI='^(docs/|", 1);
    let ran = pick(sh, &ui, "看畫面那行");
    assert_eq!(ran.picked(), [""; 0], "{}", ran.all);
    // 網頁檔、兩份名單一起改，照樣是只改網頁。
    s.write(sh, &ui);
    s.write("web/js/app.js", "改了\n");
    let ran = pick(mjs, &table("SECONDS", "\n  slow_store: 40,"), "一起改");
    assert!(ran.says("這次算：只改網頁"), "{}", ran.all);
    assert_eq!(ran.picked(), [SLOW_STORE]);

    let line = "\nUI='";
    for (file, text, why) in [
        (
            mjs,
            old.replacen("const USUAL = 3;", "const USUAL = 4;", 1),
            "名單外面的數字",
        ),
        (
            mjs,
            old.replacen("const EVERY_TIME_MAX = 1;", "const EVERY_TIME_MAX = 2;", 1),
            "每次都跑的上限",
        ),
        (
            mjs,
            old.replacen(
                "const ONLY_UPGRADE = '",
                "const ONLY_UPGRADE = '也', x = '",
                1,
            ),
            "名單用到的常數",
        ),
        (
            mjs,
            old.replacen("readFileSync(0)", "readFileSync( 0)", 1),
            "怎麼挑",
        ),
        (
            mjs,
            table("TESTS", &long.replace("'docs/'],", "'docs/'].slice(1),")),
            "名單裡寫程式",
        ),
        (
            mjs,
            table("TESTS", &long.replace("'docs/'],", "`${process.cwd()}`],")),
            "字串裡寫程式",
        ),
        (
            mjs,
            table("TESTS", &format!("{long}\n  ...(() => ({{}}))(),")),
            "展開裡寫程式",
        ),
        (
            sh,
            checks.replacen("\nbrowser=yes", "\nbrowser=no", 1),
            "別行",
        ),
        (
            sh,
            ui.replacen("\nbrowser=yes", "\nbrowser=no", 1),
            "看畫面那行加別行",
        ),
        (
            sh,
            checks.replacen(line, "\nui=1 UI='", 1),
            "看畫面那行前面多寫",
        ),
        (sh, checks.replacen(line, "\nUI='x'\nUI='", 1), "多一行"),
        (
            "scripts/test-parallel.sh",
            format!("{TESTS_SH}# 改了\n"),
            "跑測試那支",
        ),
    ] {
        let ran = pick(file, &text, why);
        assert_eq!(ran.picked(), ALL, "{why}：{}", ran.all);
        assert!(
            ran.says(&format!("全跑，因為改到 {file}")),
            "{why}：{}",
            ran.all
        );
    }

    // 比的那一版沒有這個檔：看不出改了什麼。
    for file in [mjs, sh] {
        let text = std::fs::read_to_string(s.repo().join(file)).unwrap();
        s.git(&["rm", "-q", "--cached", file]);
        s.git(&["commit", "-q", "-m", "拿掉"]);
        s.write(file, &text);
        let ran = s.run(&["small", "--list", "--base", "HEAD"], &[]);
        assert_eq!(ran.picked(), ALL, "{file}：{}", ran.all);
        s.commit("放回來");
    }
}

/// 全跑時說得出是哪個檔害的；沒有全跑就不說。
#[test]
fn a_full_run_names_the_file_that_caused_it() {
    let s = Site::new("full-why");
    for file in [
        "Cargo.toml",
        "Cargo.lock",
        ".github/workflows/ci.yml",
        "scripts/test-parallel.sh",
        "crates/foreman/tests/fixtures/nobody/a",
        "tables/new.toml",
    ] {
        let ran = s.touching(&["docs/guide.md", file]);
        assert!(
            ran.says(&format!("全跑，因為改到 {file}")),
            "{file}：{}",
            ran.all
        );
        assert!(ran.says("後端測試跑 3 個、留給大檢查 0 個"), "{}", ran.all);
    }
    let ran = s.touching(&["Cargo.toml", "Cargo.lock"]);
    assert!(
        ran.says("全跑，因為改到 Cargo.toml、Cargo.lock")
            || ran.says("全跑，因為改到 Cargo.lock、Cargo.toml"),
        "{}",
        ran.all
    );
    let ran = s.run(&["small", "--list"], &[]);
    assert!(ran.says("全跑，因為什麼都沒改"), "{}", ran.all);
    // 刪掉的檔找不到，要說它不在了。
    let gone = "crates/foreman/tests/fixtures/nobody/a";
    s.git(&["rm", "-q", gone]);
    let ran = s.run(&["small", "--list"], &[]);
    let says = format!("全跑，因為改到 {gone}（這個檔已經不在）");
    assert!(ran.says(&says), "{}", ran.all);
    s.reset();
    let ran = s.touching(&["docs/guide.md"]);
    assert!(!ran.all.contains("全跑"), "{}", ran.all);
    assert!(ran.says("後端測試跑 2 個、留給大檢查 1 個"), "{}", ran.all);
}

/// 分 4 份：每個該跑的剛好在其中一份，留給大檢查的一份都沒有；範例測試只在第 1 份跑；只是一部分，不能寫「全過」。
#[test]
fn the_parts_together_are_the_whole() {
    let s = Site::new("parts");
    for i in 0..9 {
        s.write(&format!("crates/foreman/tests/t{i}.rs"), "");
    }
    let rows: String = (0..9)
        .map(|i| format!("\n  t{i}: ['crates/foreman/src/store/'],"))
        .collect();
    s.tables(&format!("{TESTS}{rows}"), EVERY, BUILD);
    let seconds = "\n  t3: 60,\n  slow_store: 40,\n  t5: 20,";
    let list = std::fs::read_to_string(s.repo().join("scripts/long-tests.mjs")).unwrap();
    s.write(
        "scripts/long-tests.mjs",
        &set_table(&list, "SECONDS", seconds),
    );
    s.commit("多幾支測試");
    s.git(&["update-ref", "refs/remotes/origin/main", "HEAD"]);
    s.write("crates/foreman/src/store/mod.rs", "// 改了\n");
    let whole = s.run(&["small", "--list"], &[]);
    let want: Vec<String> = whole.picked().iter().map(ToString::to_string).collect();
    assert_eq!(want.len(), 11, "{}", whole.all);
    let mut seen = Vec::new();
    for part in 1..=4 {
        let which = format!("{part}/4");
        let ran = s.run(&["small", "--part", &which, "--list"], &[]);
        assert!(ran.says("後端測試跑 11 個、留給大檢查 1 個"), "{}", ran.all);
        let mine: Vec<String> = ran.picked().iter().map(ToString::to_string).collect();
        assert!(!mine.is_empty(), "{which} 沒有東西跑");
        // 真的跑時交給測試那支的是「不跑哪些」：留給大檢查的一份、在別份的一份。不認得的測試不在名單上，照跑。
        let others: Vec<&str> = (want.iter().map(String::as_str))
            .filter(|n| !mine.iter().any(|m| m == n))
            .collect();
        let doc = if part == 1 { "" } else { " --no-doc" };
        let ran = s.run(&["small", "--part", &which], &[]);
        let line = format!(
            "test-parallel --skip {SLOW_WEB} --elsewhere {}{doc}",
            others.join(" ")
        );
        assert_eq!(ran.log, [line], "只跑測試那一步：{}", ran.all);
        let last = format!("第 {part} 份過（共 4 份）");
        assert_eq!(
            (ran.code, ran.last()),
            (Some(0), last.as_str()),
            "{}",
            ran.all
        );
        assert!(!ran.result.contains("全過"), "{}", ran.result);
        let red = s.run(&["small", "--part", &which], &[("BAD", "test-parallel*")]);
        assert_eq!((red.code, red.last()), (Some(1), "紅：測試"), "{}", red.all);
        seen.extend(mine);
    }
    seen.sort();
    assert_eq!(seen, want, "加起來要剛好是全部");
    // 久的分得開，不會擠在同一份。
    for part in 1..=4 {
        let ran = s.run(&["small", "--list", "--part", &format!("{part}/4")], &[]);
        let slow = ["foreman/t3", SLOW_STORE, "foreman/t5"];
        assert!(
            slow.iter().filter(|n| ran.picked().contains(n)).count() <= 1,
            "{}",
            ran.all
        );
    }
    // 第 1 份另外要跑文件裡的範例：測試檔再少，它也不是空的，不然那份會紅、範例也沒跑到。
    for total in 4..=13 {
        let ran = s.run(&["small", "--list", "--part", &format!("1/{total}")], &[]);
        assert!(
            !ran.picked().is_empty(),
            "第 1 份（共 {total} 份）是空的：{}",
            ran.all
        );
    }
    s.reset();
    s.write(MAIN_RS.0, MAIN_RS.1); // 只挑到每次都跑的那一個
    let ran = s.run(&["small", "--part", "1/4"], &[]);
    assert_eq!((ran.code, ran.log.len()), (Some(0), 1), "{}", ran.all);
    assert!(!ran.log[0].contains("--no-doc"), "{}", ran.log[0]);
    let ran = s.run(&["small", "--part", "2/4"], &[]);
    assert_eq!((ran.code, ran.log.len()), (Some(0), 0), "{}", ran.all);
    s.reset();
    s.write("crates/foreman/src/store/mod.rs", "// 改了\n");
    // 份數比測試檔多：空的那份算過、說得出沒有要跑的，不叫測試那支（它會說名單寫錯）。
    let ran = s.run(&["small", "--part", "13/13"], &[]);
    assert_eq!((ran.code, ran.log.len()), (Some(0), 0), "{}", ran.all);
    assert_eq!(ran.last(), "第 13 份過（共 13 份）");
    assert!(ran.result.contains("這一份沒有要跑的"), "{}", ran.result);
    // 挑不出來時每一份都全跑：多跑，不少跑。
    s.write("scripts/long-tests.mjs", "process.exitCode = 1;\n");
    let ran = s.run(&["small", "--part", "2/4"], &[]);
    assert_eq!(ran.log, ["test-parallel --no-doc"], "{}", ran.all);
}

/// 大檢查在 GitHub 分 9 台（full.yml）：`--part` 不比對改動、全部測試分 4 份，加起來剛好是全部、沒有重複
/// （拿掉 full 分份時叫挑測試那支的那段，每份都會全跑，這裡會紅）；紅了照大檢查的規矩再跑一次。
/// `--browser` 只跑那一種、`--no-tests` 只少跑測試；最後一行照小檢查分份時的寫法。
#[test]
fn the_full_one_splits_like_the_small_one() {
    let s = Site::new("full-parts");
    for i in 0..9 {
        s.write(&format!("crates/foreman/tests/t{i}.rs"), "");
    }
    let rows: String = (0..9)
        .map(|i| format!("\n  t{i}: ['crates/foreman/src/store/'],"))
        .collect();
    s.tables(&format!("{TESTS}{rows}"), EVERY, BUILD);
    s.commit("多幾支測試");
    s.git(&["update-ref", "refs/remotes/origin/main", "HEAD"]);
    // 只改網頁：小檢查會把大半留給大檢查，大檢查分份時照樣全部都跑。
    s.write("web/js/app.js", "改了\n");
    let first = s.run(&["full", "--part", "1/4", "--list"], &[]);
    let rest = first
        .all
        .lines()
        .find_map(|l| l.strip_prefix("這裡不跑的後端測試："));
    let mut every: Vec<&str> = first.picked();
    every.extend(rest.expect(&first.all).split('、'));
    every.sort_unstable();
    assert!(every.len() > 9, "{}", first.all);
    let mut seen = Vec::new();
    for part in 1..=4 {
        let which = format!("{part}/4");
        let listed = s.run(&["full", "--part", &which, "--list"], &[]);
        assert!(
            listed.all.contains(&format!("這是第 {part} 份（共 4 份）")),
            "{}",
            listed.all
        );
        assert!(listed.all.contains("留給大檢查 0 個"), "{}", listed.all);
        seen.extend(listed.picked().iter().map(ToString::to_string));
        let ran = s.run(&["full", "--part", &which], &[]);
        assert_eq!(ran.log.len(), 1, "只跑測試那一步：{}", ran.all);
        assert!(ran.log[0].starts_with("test-parallel"), "{:?}", ran.log);
        let last = format!("第 {part} 份過（共 4 份）");
        assert_eq!(
            (ran.code, ran.last()),
            (Some(0), last.as_str()),
            "{}",
            ran.all
        );
        let red = s.run(&["full", "--part", &which], &[("BAD", "test-parallel*")]);
        assert_eq!((red.code, red.last()), (Some(1), "紅：測試"), "{}", red.all);
        assert_eq!(red.log.len(), 2, "大檢查紅了再跑一次：{:?}", red.log);
        assert_eq!(
            red.log[1], ran.log[0],
            "說不出哪個檔紅時，照同一份重跑、不改跑整套"
        );
    }
    seen.sort();
    assert_eq!(seen, every, "4 份加起來要剛好是全部、沒有重複");

    let ran = s.run(&["full", "--browser", "fake 2/3"], &[]);
    assert_eq!(ran.log, [format!("{FAKE_DATA} --part 2/3")], "{}", ran.all);
    assert_eq!(
        (ran.code, ran.last()),
        (Some(0), "瀏覽器這一種過（fake 2/3）")
    );
    let ran = s.run(&["full", "--browser", "real"], &[]);
    assert_eq!(ran.log, FULL[6..], "{}", ran.all);
    assert_eq!((ran.code, ran.last()), (Some(0), "瀏覽器這一種過（real）"));
    let ran = s.run(&["full", "--browser", "real", "--list"], &[]);
    assert!(
        ran.says("會跑：瀏覽器檢查自己有沒有壞、瀏覽器接真的控制程式"),
        "{}",
        ran.all
    );
    let ran = s.run(&["full", "--no-browser", "--no-tests"], &[ON_GITHUB]);
    assert_eq!(ran.log, [FULL[0], FULL[1], FULL[3], FULL[4]], "{}", ran.all);
    assert_eq!((ran.code, ran.last()), (Some(0), "全過"), "{}", ran.all);
    assert!(
        ran.result
            .contains("這一台沒跑：Rust 測試（由 rust 那 4 台跑）\n"),
        "{}",
        ran.result
    );
}

const PUBLIC: &[(&str, &str)] = &[("GH_PRIVATE", "false"), ("GH_TESTS", "-")];

/// 只查語法時假指令被叫到的：排版、clippy、行數（測試分類那步是真的 node，不記）。
const SYNTAX: [&str; 3] = [SMALL[0], SMALL[1], SMALL[3]];
const NEAR_PASSED: &str = "排版與語法都過（測試在 GitHub 跑）";

/// 推之前跑的：公開、沒改到檢查本身時只查排版和語法。改到編譯設定、沒有測試認領的檔、什麼都沒改也一樣：
/// GitHub 那輪碰到這些本來就全跑。
#[test]
fn near_checks_only_syntax_when_github_runs_the_tests() {
    let s = Site::new("near");
    s.git(&["checkout", "-q", "-b", "fix"]);
    for (file, text) in [
        ("", ""),
        ("crates/foreman/src/store/mod.rs", "// 改了\n"),
        ("web/js/app.js", "改了\n"),
        ("Cargo.toml", "# 改了\n"),
        (".gitignore", "/target/\n# 改了\n"),
    ] {
        if !file.is_empty() {
            s.write(file, text);
        }
        let ran = s.run(&["near"], PUBLIC);
        assert_eq!(ran.log, SYNTAX, "{file}：{}", ran.all);
        assert_eq!(
            (ran.code, ran.last()),
            (Some(0), NEAR_PASSED),
            "{file}：{}",
            ran.all
        );
        assert!(
            ran.result.contains("留給 GitHub：test、rust (1)、"),
            "{file}：{}",
            ran.result
        );
        s.reset();
    }
    // 只改文件：連 clippy 與行數都不用，一樣寫出留給誰。
    s.write("README.md", "改了\n");
    let ran = s.run(&["near"], PUBLIC);
    assert_eq!(ran.log, [SMALL[0]], "{}", ran.all);
    assert!(ran.result.contains("留給 GitHub："), "{}", ran.result);
    s.reset();
    // 紅了照樣是紅的。
    let ran = s.run(&["near"], &[PUBLIC, &[("BAD", SMALL[1])]].concat());
    assert_eq!((ran.code, ran.last()), (Some(1), "紅：clippy"));
}

/// 改到檢查本身的那次要在這台跑完：改鬆了，GitHub 照改鬆的那份跑。名單是抄的，正本是 `long-tests.mjs` 的 `ALL`
/// 與 `checks.sh` 自己叫到的腳本，少抄一支這裡會紅、印是哪一支。
#[test]
fn near_runs_everything_when_the_checks_themselves_changed() {
    let read = |path: &str| std::fs::read_to_string(repo_file(path)).unwrap();
    let picker = read("scripts/long-tests.mjs");
    let (_, all) = picker.split_once("const ALL = [").unwrap();
    let (all, _) = all.split_once("\n];").unwrap();
    let mut files: std::collections::BTreeSet<String> = (all.split('\'').skip(1).step_by(2))
        .filter(|f| f.starts_with("scripts/") || f.starts_with(".github/"))
        // 資料夾那一列拿裡面的一個檔試；挑測試的那支另外判（下一支測試）。
        .map(|f| f.replace(".github/", ".github/workflows/ci.yml"))
        .filter(|f| f != "scripts/long-tests.mjs")
        .collect();
    let checks = read("scripts/checks.sh");
    for after in checks.split("bash scripts/").skip(1) {
        let name = after.split(".sh").next().unwrap();
        files.insert(format!("scripts/{name}.sh"));
    }
    for must in [
        ".github/workflows/ci.yml",
        "scripts/checks.sh",
        "scripts/control-lines.sh",
        "scripts/test-parallel.sh",
        "scripts/own-systemd.sh",
        "scripts/checks-leave.txt",
    ] {
        assert!(files.contains(must), "正本讀法過期，少了 {must}：{files:?}");
    }

    let s = Site::new("near-self");
    for file in &files {
        let old = std::fs::read_to_string(s.repo().join(file)).unwrap_or_default();
        s.write(file, &format!("{old}# 改了\n"));
        let ran = s.run(&["near", "--list"], PUBLIC);
        s.reset();
        assert_eq!(ran.code, Some(0), "{file}：{}", ran.all);
        let says = format!("改到檢查本身：{file}：改跑完整的小檢查");
        assert!(ran.says(&says), "{file}：{}", ran.all);
    }

    // 跟 origin/main 比，不是跟上次推的：第一次推改了檢查、第二次推別的檔，一樣整套跑。
    s.git(&["checkout", "-q", "-b", "fix"]);
    s.write(
        "scripts/control-lines.sh",
        "exec did control-lines\n# 改了\n",
    );
    s.commit("改檢查");
    s.git(&["update-ref", "refs/remotes/origin/fix", "HEAD"]);
    s.write("crates/foreman/src/store/mod.rs", "// 改了\n");
    let ran = s.run(&["near"], PUBLIC);
    assert!(
        ran.says("改到檢查本身：scripts/control-lines.sh：改跑完整的小檢查"),
        "{}",
        ran.all
    );
    assert_eq!((ran.code, ran.last()), (Some(0), "全過"), "{}", ran.all);
    // 比不出跟 main 差在哪：也整套跑。
    s.git(&["update-ref", "-d", "refs/remotes/origin/main"]);
    let ran = s.run(&["near", "--list"], PUBLIC);
    assert!(
        ran.says("比不出跟 origin/main 差在哪：改跑完整的小檢查"),
        "{}",
        ran.all
    );
}

/// 挑測試的那支：只在登記名單加一列（新加測試檔都要）不算改到檢查本身；改到做法、或它壞了，算。
#[test]
fn near_tells_a_new_row_in_the_picker_from_a_changed_rule() {
    let s = Site::new("near-picker");
    s.write("crates/foreman/tests/slow_more.rs", "");
    let rows = format!("{TESTS}\n  slow_more: ['docs/'],");
    s.tables(&rows, EVERY, BUILD);
    let ran = s.run(&["near"], PUBLIC);
    assert_eq!(ran.log, SYNTAX, "{}", ran.all);
    assert_eq!(ran.last(), NEAR_PASSED, "{}", ran.all);
    s.reset();

    let picker = std::fs::read_to_string(s.repo().join("scripts/long-tests.mjs")).unwrap();
    let changed = picker.replacen("const NOTHING = '", "const NOTHING = '改", 1);
    assert_ne!(changed, picker, "做法沒改到");
    for text in [
        changed.as_str(),
        "process.exitCode = process.argv[2] === '--problems' ? 0 : 1;\n",
    ] {
        s.write("scripts/long-tests.mjs", text);
        let ran = s.run(&["near", "--list"], PUBLIC);
        assert!(
            ran.says("改到檢查本身：scripts/long-tests.mjs：改跑完整的小檢查"),
            "{}",
            ran.all
        );
        s.reset();
    }
}

/// 真的那份名單：改到核心套件時，小檢查挑得到它自己的每一支測試；`near` 在公開時一支都不跑。
#[test]
fn small_keeps_the_core_tests_and_near_leaves_them_to_github() {
    let s = Site::real("near-core");
    exec_file::write(&s.dir.join("bin/gh"), GH);
    // 另外編成執行檔的那份給好幾個測試叫，其中只有一個看得出來：全跑。
    let next = s.touching(&["crates/foreman/tests/next_version/next.rs"]);
    assert!(next.all.contains("、留給大檢查 0 個"), "{}", next.all);
    // 只有 foreman 自己的檢查用這兩個：整套包在裡面跑得過不過、少跑了哪幾支，大檢查看不出來，全跑。
    for file in ["scripts/own-systemd.sh", "scripts/checks-leave.txt"] {
        let ran = s.touching(&[file]);
        let says = format!("全跑，因為改到 {file}");
        assert!(ran.says(&says), "{}", ran.all);
    }
    let core = "crates/foreman-core/src/decide.rs";
    let ran = s.touching(&[core]);
    let own = std::fs::read_dir(repo_file("crates/foreman-core/tests")).unwrap();
    for file in own.map(|f| f.unwrap().path()) {
        if file.extension().is_some_and(|e| e == "rs") {
            let name = format!("foreman-core/{}", file.file_stem().unwrap().display());
            assert!(ran.picked().contains(&name.as_str()), "少了 {name}");
        }
    }
    let old = std::fs::read_to_string(s.repo().join(core)).unwrap();
    s.write(core, &format!("{old}// 改了\n"));
    let ran = s.run(&["near", "--list"], PUBLIC);
    assert!(
        ran.says("會跑：排版、測試分類、clippy、測試名單、控制程式行數"),
        "{}",
        ran.all
    );
    assert!(!ran.all.contains("會跑的後端測試"), "{}", ran.all);
}

/// GitHub 那輪不會跑後端測試、或不知道會不會跑：自己跑完整的小檢查，印得出原因。
#[test]
fn near_runs_everything_small_when_github_would_not() {
    let s = Site::new("near-private");
    s.write("crates/foreman/src/web/mod.rs", "// 改了\n");
    let small = s.run(&["small"], &[]);
    assert_eq!(small.log[2], format!("test-parallel --skip {SLOW_STORE}"));
    for (vars, why) in [
        (
            &[("GH_PRIVATE", "true"), ("GH_TESTS", "-")][..],
            "專案是私人的",
        ),
        (
            &[("GH_PRIVATE", "true"), ("GH_TESTS", "yes")],
            "專案是私人的",
        ),
        (
            &[("GH_PRIVATE", "false"), ("GH_TESTS", "no")],
            "變數 PR_TESTS 設成 no",
        ),
        (
            &[("GH_PRIVATE", "false"), ("GH_TESTS", "No")],
            "變數 PR_TESTS 設成 No",
        ),
        (&[("GH_TESTS", "-")], "查不到專案是不是公開的"),
        (
            &[("GH_PRIVATE", "null"), ("GH_TESTS", "-")],
            "查不到專案是不是公開的",
        ),
        (&[("GH_PRIVATE", "false")], "查不到變數 PR_TESTS"),
    ] {
        let ran = s.run(&["near"], vars);
        assert_eq!(ran.log, small.log, "{why}：{}", ran.all);
        assert_eq!((ran.code, ran.last()), (Some(0), "全過"), "{why}");
        let line = ran.all.lines().find(|l| l.ends_with("改跑完整的小檢查"));
        assert!(
            line.is_some_and(|l| l.starts_with(why)),
            "{why}：{}",
            ran.all
        );
        // 帶的參數照樣帶過去：只列的就只列。
        assert_eq!(s.run(&["near", "--list"], vars).log.len(), 0, "{why}");
    }
    for tests in ["-", "yes", "on"] {
        let ran = s.run(&["near"], &[("GH_PRIVATE", "false"), ("GH_TESTS", tests)]);
        assert_ne!(ran.log, small.log, "{tests}：{}", ran.all);
    }
}

/// 測試那步的九種紅法，各帶與不帶上一次留下的名單：真的壞的一定紅，偶發的才會過。
#[test]
fn rerunning_tests_never_turns_a_real_red_green() {
    let s = Site::new("rerun");
    let whole = "test-parallel";
    for (case, code, runs, says) in [
        ("ok", 0, &[whole][..], "測試：過，"),
        (
            "flaky",
            0,
            &[whole, "test-parallel --only flaky"],
            "測試：第一次紅，再跑過了（flaky）",
        ),
        (
            "bad",
            1,
            &[whole, "test-parallel --only bad"],
            "測試：紅（bad）",
        ),
        (
            "compile-then-ok",
            0,
            &[whole, whole],
            "第一次紅，再跑過了，",
        ),
        ("compile-then-bad", 1, &[whole, whole], "測試：紅（bad）"),
        ("killed-then-bad", 1, &[whole, whole], "測試：紅（bad）"),
        ("noname", 1, &[whole, whole], "說不出是哪個檔"),
        ("mixed", 1, &[whole, whole], "flaky，另有說不出是哪個檔的"),
        ("empty", 1, &[whole, whole], "測試：紅，"),
    ] {
        for stale in [false, true] {
            if stale {
                s.write("target/checks/red-tests.txt", "flaky\n");
                s.write("target/checks/red-first.txt", "flaky\n");
                s.write("target/checks/result.txt", "全過\n");
            } else {
                let _ = std::fs::remove_dir_all(s.repo().join("target"));
            }
            let ran = s.run(&["full"], &[("CASE", case)]);
            let got: Vec<&String> = ran.log.iter().filter(|l| l.starts_with(whole)).collect();
            assert_eq!(got, runs, "{case}（舊名單：{stale}）");
            assert_eq!(ran.code, Some(code), "{case}（舊名單：{stale}）");
            assert_eq!(ran.last() == "全過", code == 0, "{case}：{}", ran.result);
            assert!(ran.result.contains(says), "{case}：{}", ran.result);
            assert!(
                !ran.log.iter().any(|l| l.contains("舊名單")),
                "{case}：{:?}",
                ran.log
            );
        }
    }
}

#[test]
fn bad_arguments_exit_two() {
    let s = Site::new("args");
    for args in [
        &[][..],
        &["both"],
        &["small", "--bogus"],
        &["small", "--base"],
        &["small", "--base", "nope"],
        &["small", "--base", "--list"],
        &["full", "--base", "HEAD"],
        &["full", "--bogus", "--list"],
        &["near", "--base", "HEAD"],
        &["near", "--part", "1/2"],
        &["near", "--no-tests"],
        &["small", "--part"],
        &["small", "--part", "0/4"],
        &["small", "--part", "5/4"],
        &["small", "--part", "2"],
        &["small", "--part", "2/4x"],
        &["small", "--browser"],
        &["small", "--browser", "both"],
        &["small", "--browser", "fake 0/3"],
        &["small", "--browser", "fake 4/3"],
        &["small", "--browser", "fake 1/10"],
        &["small", "--browser", "fake  1/3"],
        &["small", "--browser", "real 1/3"],
        &["small", "--browser", "real", "--no-browser"],
        &["small", "--part", "1/4", "--browser", "real"],
        &["small", "--browser", "real", "--base", "nope", "--list"],
        &["near", "--browser", "real"],
        &["full", "--part", "5/4"],
        &["full", "--part", "1/4", "--browser", "real"],
        &["full", "--browser", "real", "--no-browser"],
    ] {
        s.write("target/checks/result.txt", "全過\n");
        let ran = s.run(args, &[]);
        assert_eq!(ran.code, Some(2), "{args:?}：{}", ran.all);
        assert!(ran.log.is_empty(), "{args:?}：{:?}", ran.log);
        assert_eq!(ran.result, "", "{args:?}：留著上一次的結果");
    }
}

/// 清單寫錯、寫漏時說得出是哪一個。每個例子從沒問題的小清單只改一處。
#[test]
fn problems_in_the_list_are_named() {
    let s = Site::new("problems");
    let check = || {
        let out = Command::new(real_node())
            .arg(s.repo().join("scripts/long-tests.mjs"))
            .arg("--problems")
            .output()
            .unwrap();
        (out.status.code(), said(&out))
    };
    let clean = "3 個測試檔都分類了，每次都跑 1 個（上限 1）\n";
    assert_eq!(check(), (Some(0), clean.to_string()));

    let (tests, every, build) = (TESTS.to_string(), EVERY.to_string(), BUILD.to_string());
    for (tests, every, build, says) in [
        (
            format!("{TESTS}\n  gone: ['docs/'],"),
            every.clone(),
            build.clone(),
            "沒有 crates/foreman/tests/gone.rs",
        ),
        (
            TESTS.replace("'docs/'", "'doc-s/'"),
            every.clone(),
            build.clone(),
            "slow_web 寫的路徑比不到任何檔：doc-s/",
        ),
        (
            TESTS.replace("src/web/'", "src/'"),
            every.clone(),
            build.clone(),
            "slow_web 認領了整個",
        ),
        (
            tests.clone(),
            every.clone(),
            String::new(),
            "沒有測試認領：crates/foreman/src/main.rs",
        ),
        (
            tests.clone(),
            every.clone(),
            format!("{BUILD}\n  'crates/foreman/src/store/mod.rs': '別的檔',"),
            "只准放 main.rs 與 lib.rs，拿掉 crates/foreman/src/store/mod.rs",
        ),
        (
            tests.clone(),
            every.clone(),
            build.replace("'進入點'", "''"),
            "BUILD_ONLY 的 crates/foreman/src/main.rs 沒寫理由",
        ),
        // 每個測試檔恰好在一張表裡。
        (
            tests.clone(),
            String::new(),
            build.clone(),
            "foreman/quick 還沒寫改到哪些程式才跑它",
        ),
        (
            format!("{TESTS}\n  quick: ['docs/'],"),
            every.clone(),
            build.clone(),
            "quick 在 TESTS 與 EVERY_TIME 都寫了",
        ),
        (
            format!("{TESTS}\n  quick: [],"),
            String::new(),
            build.clone(),
            "quick 那一列是空的",
        ),
        (
            tests.clone(),
            every.replace("'掃全部程式碼'", "''"),
            build.clone(),
            "EVERY_TIME 的 quick 沒寫理由",
        ),
        (
            TESTS
                .replace("\n  slow_store: ['crates/foreman/src/store/'],", "")
                .replace("'docs/'", "'docs/', 'crates/foreman/src/store/'"),
            format!("{EVERY}\n  slow_store: '掃全部程式碼',"),
            build.clone(),
            "EVERY_TIME 有 2 個，上限是 1",
        ),
    ] {
        s.tables(&tests, &every, &build);
        let (code, text) = check();
        // 沒分類的那句分兩行：第二行是可以照抄的例子。
        let lines = if says.contains("還沒寫") { 2 } else { 1 };
        assert_eq!(
            (code, text.lines().count()),
            (Some(1), lines),
            "{says}：{text}"
        );
        assert!(text.contains(says), "該有「{says}」：{text}");
    }
    s.tables(&tests, &every, &build);

    // 新的程式檔沒人認領。
    s.write("tables/new.toml", "");
    assert!(check().1.contains("沒有測試認領：tables/new.toml"));
    s.reset();

    // 不用再解釋的留著也算錯。
    let list = s.repo().join("scripts/long-tests.mjs");
    let text = std::fs::read_to_string(&list).unwrap();
    s.write(
        "scripts/long-tests.mjs",
        &set_table(&text, "READS_ANYWAY", "\n  'slow_web docs': '以前會讀',"),
    );
    assert!(check().1.contains("「slow_web docs」用不到了"));
    s.reset();

    // 測試直接讀的檔沒寫進它的路徑：幾種寫法、寫在共用模組裡、先存成變數或函式再接。
    let root = "Path::new(env!(\"CARGO_MANIFEST_DIR\"))";
    for (file, text) in [
        ("slow_store.rs", "fn a() {\n    read(format!(\"{}/../../docs/guide.md\", env!(\"CARGO_MANIFEST_DIR\")));\n}\n".into()),
        ("slow_store.rs", format!("fn file(p: &str) -> PathBuf {{\n    {root}.join(\"../..\").join(p)\n}}\nfn a() {{\n    file(\"docs/guide.md\");\n}}\n")),
        (
            "slow_store.rs",
            "const A: &str = include_str!(\"../../../docs/guide.md\");\n".to_string(),
        ),
        (
            "outer/mod.rs",
            format!("fn a() {{\n    let p = {root}.join(\"../../docs/guide.md\");\n}}\n"),
        ),
        (
            "outer/mod.rs",
            "const A: &str = concat!(env!(\"CARGO_MANIFEST_DIR\"), \"/../../docs/guide.md\");\n"
                .into(),
        ),
        (
            "slow_store.rs",
            format!(
                "fn a() {{\n    let top = {root}.join(\"../..\");\n    read(top.join(\"docs/guide.md\"));\n}}\n"
            ),
        ),
        (
            "slow_store.rs",
            format!(
                "fn top() -> PathBuf {{\n    {root}.join(\"../..\")\n}}\nfn a() {{\n    read(top().join(\"docs/guide.md\"));\n}}\n"
            ),
        ),
        // 往上走的：直接接、先存成變數。
        (
            "slow_store.rs",
            format!("fn a() {{\n    read({root}.parent().unwrap().parent().expect(\"上層\").join(\"docs/guide.md\"));\n}}\n"),
        ),
        (
            "slow_store.rs",
            format!("fn a() {{\n    let c = {root};\n    read(c.parent().unwrap().join(\"../docs/guide.md\"));\n}}\n"),
        ),
        // 註解與 use 裡同名的字不算「看不出讀什麼」。
        (
            "slow_store.rs",
            format!("use outer::{{\n    file,\n}};\nfn file(p: &str) -> PathBuf {{\n    {root}.join(\"../..\").join(p)\n}}\n// 見 file\nfn a() {{\n    file(\"docs/guide.md\"); // file 讀的\n}}\n"),
        ),
    ] {
        let path = format!("crates/foreman/tests/{file}");
        let old = std::fs::read_to_string(s.repo().join(&path)).unwrap();
        s.write(&path, &format!("{old}{text}"));
        let (code, said) = check();
        assert_eq!(code, Some(1), "沒看到：{text}");
        assert!(
            said.starts_with("slow_store 會讀 docs/guide.md") && said.lines().count() == 1,
            "{text}\n{said}"
        );
        s.reset();
    }
    // 看不出是哪個檔的寫法也要說，不能當成沒讀。
    let top = format!("fn top() -> PathBuf {{\n    {root}.join(\"../..\")\n}}\n");
    for text in [
        format!("{top}fn a() {{\n    run().current_dir(top());\n}}\n"),
        format!("{top}fn a() {{\n    let r = top();\n    helper(&r);\n}}\n"),
        format!("fn a() {{\n    let top = {root}.join(\"../..\");\n    for f in [\"docs/guide.md\"] {{\n        read(top.join(f));\n    }}\n}}\n"),
        "fn a() {\n    let d = env!(\"CARGO_MANIFEST_DIR\");\n    read(format!(\"{d}/../../docs/guide.md\"));\n}\n".into(),
        format!("fn file(p: &str) -> PathBuf {{\n    {root}.join(\"../..\").join(p)\n}}\nfn a() {{\n    file(name);\n}}\n"),
        format!("fn file(p: &str) -> PathBuf {{\n    {root}.join(\"../..\").join(p)\n}}\nfn a() {{\n    [\"docs/guide.md\"].map(file);\n}}\n"),
        format!("{top}fn a() {{\n    let r = given.unwrap_or_else(top);\n}}\n"),
        format!("{top}fn a() {{\n    let p = top().join(name);\n    read(p.join(\"guide.md\"));\n}}\n"),
    ] {
        s.write("crates/foreman/tests/slow_web.rs", &text);
        let (code, said) = check();
        assert_eq!(code, Some(1), "沒看到：{text}");
        assert!(said.starts_with("slow_web 會讀 repo 根目錄底下的檔"), "{text}\n{said}");
        s.reset();
    }
}

/// foreman 叫的那種用的假 test-parallel.sh：記下怎麼被叫、拿到哪些不該有的變數，再照 `$T` 演。
/// `$T` 是「結束碼 紅的檔（逗號隔開，- 是沒有名單） 跑了幾個檔（- 是沒寫）」，兩段用 `;` 隔開時第二段給帶 `--only` 或重跑的那次。
const JOB_TESTS_SH: &str = r#"#!/bin/sh
echo "test-parallel $(echo "$*" | sed "s#--\(only\|skip\) .*#--\1 $(cat "${4:-/dev/null}" | tr '\n' ' ')#")" >> "$LOG"
for v in FOREMAN_REPORT FOREMAN_ONLY FOREMAN_CHECKS FOREMAN_MAY_LEAVE OWN_SYSTEMD_FAILED; do
  eval "[ -z \"\${$v+x}\" ]" || echo "漏進來的變數 $v" >> "$LOG"
done
[ ! -e target/checks/red-tests.txt ] && [ ! -e target/checks/ran.txt ] || echo "開跑時還留著上一次的" >> "$LOG"
set -f; set -- $T
echo "測試印的第一行"; echo "測試印的最後一行"
mkdir -p target/test-logs
if [ "$2" != - ]; then
  for n in $(echo "$2" | tr , ' '); do
    echo "$n" >> target/checks/red-tests.txt
    seq -f "$n 的第 %g 行" 40 > "target/test-logs/$(echo "$n" | sed 's|/|__|g').log"
  done
fi
[ "$3" = - ] || echo "$3" > target/checks/ran.txt
exit "$1"
"#;

/// 假的私用 systemd：照跑，或演起不來。
const OWN_SH: &str = r#"
mark=$OWN_SYSTEMD_FAILED
unset OWN_SYSTEMD_FAILED
echo "包起來 $*" | sed 's/ --leave.*//' >> "$LOG.inside"
if [ -n "$NO_SYSTEMD" ]; then echo 假裝起不來 > "$mark"; exit 3; fi
exec "$@"
"#;

const NONAME: &str = "測試（說不出是哪個檔）";
const LEFT: &[&str] = &["foreman/quick::一", "foreman/quick::二"];
const OK: &str = "0 - 7";

/// foreman 叫一次的樣子。
struct Job {
    ran: Ran,
    /// 交給正式判斷函式的那份。
    attempt: Attempt,
}

impl Job {
    fn total(&self) -> u32 {
        self.attempt.report.as_ref().expect(&self.ran.all).total
    }
    fn red(&self) -> Vec<&str> {
        let report = self.attempt.report.as_ref().expect(&self.ran.all);
        report.red.iter().map(String::as_str).collect()
    }
    fn no_report(&self) -> bool {
        self.attempt.report.is_err()
    }
}

impl Site {
    fn for_job(test: &str) -> Site {
        let s = Site::new(test);
        s.write("scripts/test-parallel.sh", JOB_TESTS_SH);
        s.write("scripts/own-systemd.sh", OWN_SH);
        let names = LEFT.join("\n");
        s.write("scripts/checks-leave.txt", &format!("# 原因\n\n{names}\n"));
        s
    }

    /// 照 foreman 的叫法跑一次；`only` 是只重跑哪幾個，`tests` 是假測試怎麼演（見 `JOB_TESTS_SH`）。
    fn job(&self, only: Option<&[&str]>, tests: &str, vars: &[(&str, &str)]) -> Job {
        let report = self.dir.join("report.json");
        // 上一次留下的「全過」：這次停在哪裡都不能被讀成這次的。
        std::fs::write(&report, r#"{"format":1,"total":9,"red":[],"skipped":[]}"#).unwrap();
        let list = self.dir.join("only.txt");
        let mut all = vec![
            (check_report::REPORT_ENV, report.to_str().unwrap()),
            (check_report::CHECKS_ENV, ""),
            ("T", tests),
        ];
        if let Some(names) = only {
            let text: String = names.iter().map(|n| format!("{n}\n")).collect();
            std::fs::write(&list, text).unwrap();
            all.push((check_report::ONLY_ENV, list.to_str().unwrap()));
        }
        all.extend(vars);
        let ran = self.run(&[], &all);
        let report = match std::fs::read_to_string(&report) {
            Ok(text) => check_report::parse(&text),
            Err(_) => Err("沒寫回報".to_string()),
        };
        let attempt = Attempt {
            code: ran.code,
            report,
            output: ran.all.clone(),
        };
        Job { ran, attempt }
    }

    /// 照 foreman 的做法走完一輪：有紅的就只重跑紅的，用正式的判斷函式下結論。
    fn round(&self, first: (&str, &[(&str, &str)]), again: (&str, &[(&str, &str)])) -> Verdict {
        let one = self.job(None, first.0, first.1);
        let red = match check_run::first(&one.attempt) {
            Err(why) => return Verdict::Fail(why),
            Ok(First::Clean) => None,
            Ok(First::Rerun(names)) => {
                let only: Vec<&str> = names.iter().map(String::as_str).collect();
                let two = self.job(Some(&only), again.0, again.1);
                match check_run::rerun(&names, &two.attempt) {
                    Err(why) => return Verdict::Fail(why),
                    Ok(still) => Some(still),
                }
            }
        };
        let report = one.attempt.report.unwrap();
        let round = check_run::round(report, red, &one.attempt.output, true);
        check_run::judge(&[round], &[])
    }
}

/// 什麼都沒改（登記專案時就是這樣試跑）：跑的跟大檢查一樣多，每一步只跑一次；要用到使用者層 systemd 的三步都包起來。
#[test]
fn a_job_runs_every_step_and_reports_what_it_left_out() {
    let s = Site::for_job("job-ok");
    // 上一輪留下的：不能算到這一輪。
    s.write("target/checks/red-tests.txt", "foreman/old\n");
    s.write("target/checks/ran.txt", "99\n");
    let job = s.job(None, OK, &[]);
    let mut want: Vec<&str> = FULL.to_vec();
    want[2] = "test-parallel --leave scripts/checks-leave.txt";
    assert_eq!(job.ran.log, want, "{}", job.ran.all);
    assert_eq!(job.ran.code, Some(0), "{}", job.ran.all);
    let report = job.attempt.report.as_ref().unwrap();
    assert_eq!(report.skipped, LEFT);
    // 7 個測試檔、10 步、跳過 2 支。
    assert_eq!((report.total, report.red.len()), (19, 0));
    let inside = std::fs::read_to_string(s.dir.join("calls.log.inside")).unwrap();
    assert_eq!(
        inside.lines().collect::<Vec<_>>(),
        [
            "包起來 bash scripts/test-parallel.sh",
            "包起來 node --test web/tests/a.test.mjs",
            "包起來 node scripts/web-check.mjs --foreman target/debug/foreman --out target/web-shots-real",
        ]
    );
    // 平常那兩種不包、不帶名單。
    std::fs::remove_file(s.dir.join("calls.log.inside")).unwrap();
    let ran = s.run(&["full"], &[("T", OK)]);
    assert_eq!(ran.log[2], "test-parallel", "{}", ran.all);
    assert!(!s.dir.join("calls.log.inside").exists());
    // 沒有要寫回報時，沒帶模式照舊是參數錯。
    assert_eq!(s.run(&[], &[]).code, Some(2));
    assert_eq!(s.run(&["job"], &[]).code, Some(2));
}

/// foreman 第一次叫：跟 `origin/main` 比，只跑跟改動有關的；瀏覽器看改到什麼才開。看不出來的一律全跑、三種瀏覽器都開。
#[test]
fn a_job_runs_only_what_the_change_touches() {
    let s = Site::for_job("job-pick");
    s.commit("換成 foreman 叫的那種");
    s.git(&["update-ref", "refs/remotes/origin/main", "HEAD"]);
    let leave = "test-parallel --leave scripts/checks-leave.txt";
    let skip = |names: &[&str]| format!("{leave} --skip {}", names.join(" "));
    // 排版、clippy、測試、行數、網頁測試，加上瀏覽器那幾步。
    let steps = |tests: String, browser: &[&str]| -> Vec<String> {
        let mut all: Vec<String> = SMALL.iter().map(ToString::to_string).collect();
        all[2] = tests;
        all.extend(browser.iter().map(ToString::to_string));
        all
    };
    let (none, real, every): (&[&str], _, _) = (&[], &FULL[7..], &FULL[5..]);
    for (file, want, total) in [
        ("README.md", vec![SMALL[0].to_string()], 4),
        (
            "crates/foreman/src/store/mod.rs",
            steps(skip(&[SLOW_WEB]), none),
            16,
        ),
        (
            "crates/foreman/src/web/mod.rs",
            steps(skip(&[SLOW_STORE]), real),
            17,
        ),
        (
            "web/js/app.js",
            steps(skip(&[SLOW_STORE, SLOW_WEB]), every),
            19,
        ),
        ("scripts/checks.sh", steps(leave.into(), every), 19),
        ("scripts/test-parallel.sh", steps(leave.into(), every), 19),
        ("scripts/own-systemd.sh", steps(leave.into(), every), 19),
        ("scripts/checks-leave.txt", steps(leave.into(), every), 19),
        ("Cargo.toml", steps(leave.into(), every), 19),
        ("tables/new.toml", steps(leave.into(), every), 19),
    ] {
        let old = std::fs::read_to_string(s.repo().join(file)).unwrap_or_default();
        s.write(file, &format!("{old}# 改了\n"));
        s.commit("AI 改的");
        let job = s.job(None, OK, &[]);
        s.reset();
        assert_eq!(job.ran.log, want, "{file}：{}", job.ran.all);
        // 新的 `tables/new.toml` 沒有測試認領：測試分類那步會說。
        let red: &[&str] = if file == "tables/new.toml" {
            &["測試分類"]
        } else {
            &[]
        };
        assert_eq!((job.red(), job.total()), (red.to_vec(), total), "{file}");
    }
    // 送資料給畫面、放在 web/ 外面的那四處，正好這四處。
    for (file, opens) in [
        ("crates/foreman/src/card_view.rs", true),
        ("crates/foreman/src/upgrade_view.rs", true),
        ("crates/foreman/src/wrap_view.rs", true),
        ("crates/foreman/src/prevent_view.rs", true),
        ("crates/foreman/src/store/card_view.rs", false),
    ] {
        let rows = "\n  asks: ['crates/foreman/src/card_view.rs', 'crates/foreman/src/upgrade_view.rs', \
                    'crates/foreman/src/wrap_view.rs', 'crates/foreman/src/prevent_view.rs'],";
        s.tables(&format!("{TESTS}{rows}"), EVERY, BUILD);
        s.write("crates/foreman/tests/asks.rs", "");
        s.commit("多一個測試");
        s.git(&["update-ref", "refs/remotes/origin/main", "HEAD"]);
        s.write(file, "");
        let job = s.job(None, OK, &[]);
        s.git(&["clean", "-qfd"]);
        let ran = &job.ran.log[SMALL.len()..];
        assert_eq!(
            ran,
            if opens { real } else { none },
            "{file}：{}",
            job.ran.all
        );
        s.git(&["reset", "-q", "--hard", "HEAD^"]);
        s.git(&["update-ref", "refs/remotes/origin/main", "HEAD"]);
    }
    // 改了程式、但比不出來或挑不出來：全跑，不看「只改文件」。
    s.write("README.md", "改了\n");
    s.git(&["update-ref", "-d", "refs/remotes/origin/main"]);
    let job = s.job(None, OK, &[]);
    assert_eq!(job.ran.log, steps(leave.into(), every), "{}", job.ran.all);
    s.git(&["update-ref", "refs/remotes/origin/main", "HEAD"]);
    s.write(
        "scripts/long-tests.mjs",
        "process.exitCode = process.argv[2] === '--problems' ? 0 : 1;\n",
    );
    let job = s.job(None, OK, &[]);
    assert_eq!(job.ran.log, steps(leave.into(), every), "{}", job.ran.all);
    assert_eq!((job.ran.code, job.total()), (Some(0), 19));
}

/// foreman 給了開關：沒改到檢查本身才只查排版和語法，回報寫出留給 GitHub 的每一台；沒給、改到檢查本身、
/// 比不出改了什麼都整套跑、回報不寫 `left`；點名重跑當沒給，被點名的測試真的有跑。
#[test]
fn a_job_leaves_tests_to_github_only_when_allowed() {
    let s = Site::for_job("job-left");
    s.commit("換成 foreman 叫的那種");
    s.git(&["update-ref", "refs/remotes/origin/main", "HEAD"]);
    let may: &[(&str, &str)] = &[(check_report::MAY_LEAVE_ENV, "1")];
    let names: Vec<String> = (s.run(&["names"], &[]).all.lines())
        .map(ToString::to_string)
        .collect();
    assert_eq!(names.len(), 9, "{names:?}");
    let left = |job: &Job| {
        job.attempt
            .report
            .as_ref()
            .expect(&job.ran.all)
            .left
            .clone()
    };
    let tested = |job: &Job| job.ran.log.iter().any(|l| l.starts_with("test-parallel"));

    s.write("crates/foreman/src/store/mod.rs", "// 改了\n");
    let job = s.job(None, OK, may);
    assert_eq!(job.ran.log, SYNTAX, "{}", job.ran.all);
    assert_eq!(left(&job), names);
    // 最後一行不能寫「全過」：看輸出的人會以為測試跑過了。
    assert_eq!(job.ran.last(), NEAR_PASSED);
    // 4 步加跳過名單上的 2 支。
    assert_eq!((job.ran.code, job.total()), (Some(0), 7), "{}", job.ran.all);
    let red = s.job(None, OK, &[may, &[("BAD", SMALL[1])]].concat());
    assert_eq!((red.red(), left(&red)), (vec!["clippy"], names.clone()));
    let job = s.job(None, OK, &[]);
    assert!(tested(&job) && left(&job).is_empty(), "{}", job.ran.all);

    // 點名重跑：被點名的那個一定要跑。
    let again = s.job(Some(&[SLOW_WEB]), "1 foreman/slow_web 1", may);
    let line = format!("test-parallel --leave scripts/checks-leave.txt --only {SLOW_WEB}");
    assert_eq!(again.ran.log, [line], "{}", again.ran.all);
    assert_eq!((again.red(), left(&again)), (vec![SLOW_WEB], Vec::new()));
    s.reset();

    // 只改文件：GitHub 那幾台照樣會跑，照樣列。
    s.write("README.md", "改了\n");
    let job = s.job(None, OK, may);
    assert_eq!(job.ran.log, [SMALL[0]], "{}", job.ran.all);
    assert_eq!(left(&job), names);
    s.reset();

    // 改到檢查本身：整套跑；開關也不會漏進測試裡（`JOB_TESTS_SH` 會記下漏進來的變數）。
    s.write(
        "scripts/control-lines.sh",
        "exec did control-lines\n# 改了\n",
    );
    let job = s.job(None, OK, may);
    assert!(tested(&job) && left(&job).is_empty(), "{}", job.ran.all);
    assert!(
        !job.ran.log.iter().any(|l| l.starts_with("漏進來的變數")),
        "{:?}",
        job.ran.log
    );
    assert!(
        job.ran
            .says("改到檢查本身：scripts/control-lines.sh：整套在這台跑"),
        "{}",
        job.ran.all
    );
    s.reset();
    s.git(&["update-ref", "-d", "refs/remotes/origin/main"]);
    let job = s.job(None, OK, may);
    assert!(tested(&job) && left(&job).is_empty(), "{}", job.ran.all);
}

/// 點名重跑：照名單跑，不再挑一次。這次的改動對不到那個測試、瀏覽器也不用開時一樣重跑得到，真的紅的不會變綠。
#[test]
fn a_rerun_follows_the_names_not_the_change() {
    let s = Site::for_job("job-rerun-names");
    s.commit("換成 foreman 叫的那種");
    s.git(&["update-ref", "refs/remotes/origin/main", "HEAD"]);
    s.write("README.md", "改了\n");
    let leave = "test-parallel --leave scripts/checks-leave.txt";
    let red = "1 foreman/slow_web 1";
    let again = s.job(Some(&[SLOW_WEB, "瀏覽器配假資料"]), red, &[]);
    let line = format!("{leave} --only {SLOW_WEB}");
    assert_eq!(
        again.ran.log,
        [line.as_str(), FAKE_DATA],
        "{}",
        again.ran.all
    );
    assert_eq!(again.red(), [SLOW_WEB]);
    assert!(!again.ran.all.contains("這次算"), "{}", again.ran.all);
    // 說不出是哪個檔的：整步重跑，一個都不少。
    let again = s.job(Some(&[NONAME]), OK, &[]);
    assert_eq!(again.ran.log, [leave], "{}", again.ran.all);
}

/// 任何一步紅：回報裡有它的名字、後面照跑；單獨重跑只跑那一步。
#[test]
fn a_red_step_is_named_and_rerun_alone() {
    let s = Site::for_job("job-step");
    for (bad, step) in [
        (FULL[0], "排版"),
        (FULL[1], "clippy"),
        (FULL[3], "控制程式行數"),
        (FULL[4], "網頁測試"),
        (FULL[5], "瀏覽器配假資料"),
        (FULL[6], "瀏覽器檢查自己有沒有壞"),
        (FULL[7], "瀏覽器接真的控制程式"),
        (FULL[8], "瀏覽器接真的控制程式"),
    ] {
        let job = s.job(None, OK, &[("BAD", bad)]);
        assert_eq!((job.ran.code, job.red()), (Some(1), vec![step]), "{bad}");
        let again = s.job(Some(&[step]), "9 - -", &[]);
        assert_eq!((again.ran.code, again.red().len()), (Some(0), 0), "{step}");
        assert!(again.total() > 0, "共 0 個會被當成還紅");
        assert!(
            again.ran.log.contains(&bad.to_string()),
            "{:?}",
            again.ran.log
        );
        let most = if step == "瀏覽器接真的控制程式" {
            2
        } else {
            1
        };
        assert!(again.ran.log.len() <= most, "{step}：{:?}", again.ran.log);
        assert_eq!(s.round((OK, &[("BAD", bad)]), (OK, &[])), Verdict::Pass);
        let still = s.round((OK, &[("BAD", bad)]), (OK, &[("BAD", bad)]));
        assert!(matches!(still, Verdict::Fail(_)), "{step}：{still:?}");
    }
}

/// 測試那步第一次與重跑各種樣子的每一種組合：只有「重跑時真的全過」才會過。
#[test]
fn no_order_of_test_results_turns_a_real_red_green() {
    let s = Site::for_job("job-orders");
    let kinds = [
        ("全過", OK),
        ("甲檔紅", "1 foreman/a 7"),
        ("乙檔紅", "1 foreman/b 7"),
        ("甲檔紅、另有說不出的", "1 foreman/a,* 7"),
        ("編譯失敗", "101 - -"),
        ("沒寫跑了幾個", "0 - -"),
        ("名單不對", "2 - -"),
    ];
    for (one, first) in kinds {
        for (two, again) in kinds {
            let got = s.round((first, &[]), (again, &[]));
            // 沒寫跑了幾個、名單不對：第一次就沒有回報，不會重跑。
            let rerun = ["甲檔紅", "乙檔紅", "甲檔紅、另有說不出的", "編譯失敗"].contains(&one);
            // 只點了甲檔，重跑回報紅的卻是乙檔：不會發生（只跑點到的），foreman 也只看點名的。
            let other = [("甲檔紅", "乙檔紅"), ("乙檔紅", "甲檔紅")].contains(&(one, two));
            if other {
                continue;
            }
            let pass = one == "全過" || (rerun && two == "全過");
            assert_eq!(got == Verdict::Pass, pass, "先{one}、重跑{two}：{got:?}");
            assert!(
                !matches!(got, Verdict::Stop(_)),
                "先{one}、重跑{two}：{got:?}"
            );
        }
    }
}

#[test]
fn red_test_files_are_rerun_by_name_and_the_unnamed_rerun_the_whole_step() {
    let s = Site::for_job("job-names");
    let whole = "test-parallel --leave scripts/checks-leave.txt";
    let job = s.job(None, "1 foreman/a,foreman/b 7", &[]);
    assert_eq!(job.red(), ["foreman/a", "foreman/b"]);
    let again = s.job(Some(&["foreman/a", "foreman/b"]), "0 - 2", &[]);
    let line = format!("{whole} --only foreman/a foreman/b");
    assert_eq!(again.ran.log, [line], "{}", again.ran.all);
    assert_eq!((again.ran.code, again.total()), (Some(0), 5));

    // 說不出是哪個檔：整步重跑，不能只跑說得出名字的那個。
    let job = s.job(None, "1 foreman/a,* 7", &[]);
    assert_eq!(job.red(), ["foreman/a", NONAME]);
    let again = s.job(Some(&job.red()), OK, &[]);
    assert_eq!(again.ran.log, [whole], "{}", again.ran.all);
    // 編譯失敗：不知道有幾個測試檔，總數照樣放得下列出來的。
    let job = s.job(None, "101 - -", &[]);
    assert_eq!((job.red(), job.total()), (vec![NONAME], 12));
    // 重跑時才編譯失敗：點名的都還紅。
    let again = s.job(Some(&["foreman/a", "foreman/b"]), "101 - -", &[]);
    assert_eq!(again.red(), [NONAME, "foreman/a", "foreman/b"]);
}

/// 停下或退回，都不能是「過」，而且第一次就沒有回報。
#[test]
fn a_job_that_cannot_tell_writes_no_report() {
    let s = Site::for_job("job-refuse");
    let refused = |job: Job, why: &str, ran: bool| {
        assert_eq!(job.ran.code, Some(2), "{why}：{}", job.ran.all);
        assert!(job.no_report(), "{why}：留著舊的回報");
        assert!(job.ran.all.contains(why), "{why}：{}", job.ran.all);
        assert_eq!(!job.ran.log.is_empty(), ran, "{why}：{:?}", job.ran.log);
    };
    let checks = [(check_report::CHECKS_ENV, "web")];
    refused(s.job(None, OK, &checks), "不認得的檢查種類：web", false);
    refused(s.job(Some(&[]), OK, &[]), "名單是空的", false);
    refused(s.job(Some(&["", ""]), OK, &[]), "名單是空的", false);
    refused(
        s.job(Some(&["排版", "沒這步"]), OK, &[]),
        "不認得的名字：沒這步",
        false,
    );
    refused(s.job(Some(&["測試"]), OK, &[]), "不認得的名字：測試", false);
    let gone = [(check_report::ONLY_ENV, "/沒有這個檔")];
    refused(s.job(None, OK, &gone), "讀不到只重跑的名單", false);
    refused(s.job(None, "0 - -", &[]), "沒寫跑了幾個測試檔", true);
    refused(
        s.job(None, "2 - -", &[]),
        "測試沒有跑：測試印的第一行",
        true,
    );

    s.write("scripts/checks-leave.txt", "# 只剩原因\n");
    let job = s.job(None, OK, &[]);
    assert_eq!((job.ran.code, job.total()), (Some(0), 17), "空的就是都要跑");
    std::fs::remove_file(s.repo().join("scripts/checks-leave.txt")).unwrap();
    refused(s.job(None, OK, &[]), "找不到不跑的名單", false);
}

/// 私用的 systemd 起不來不是程式的錯：第一次停下等人；重跑時不過，而且 AI 看得到那句話。
#[test]
fn no_private_systemd_never_passes_and_says_why() {
    let s = Site::for_job("job-no-systemd");
    let none = &[("NO_SYSTEMD", "1")][..];
    let stop = s.round((OK, none), (OK, &[]));
    assert!(
        matches!(&stop, Verdict::Stop(w) if w.contains("共 0 個")),
        "{stop:?}"
    );
    for first in [("1 foreman/a 7", &[][..]), (OK, &[("BAD", FULL[4])])] {
        let got = s.round(first, (OK, none));
        assert!(
            matches!(&got, Verdict::Fail(w) if w.contains("私用 systemd 起不來，不是程式的問題")),
            "{got:?}"
        );
    }
}

/// foreman 只把最後 20 行給 AI：紅的名字與各自最後幾行都要在裡面。
#[test]
fn the_last_lines_name_every_red_and_show_its_end() {
    let s = Site::for_job("job-tail");
    let job = s.job(None, "1 foreman/a,foreman/b 7", &[("BAD", FULL[8])]);
    let tail = check_run::tail(&job.ran.all);
    for want in [
        "==== 紅的 3 個：瀏覽器接真的控制程式、foreman/a、foreman/b",
        "foreman/a 的第 40 行",
        "foreman/b 的第 40 行",
    ] {
        assert!(tail.lines().any(|l| l == want), "少了「{want}」：{tail}");
    }
    let many: Vec<String> = (0..30).map(|i| format!("foreman/m{i}")).collect();
    let job = s.job(None, &format!("1 {} 40", many.join(",")), &[]);
    let tail = check_run::tail(&job.ran.all);
    assert!(
        tail.contains("==== 紅的 30 個") && tail.contains("foreman/m29"),
        "{tail}"
    );
    let job = s.job(None, "101 - -", &[]);
    let tail = check_run::tail(&job.ran.all);
    assert!(tail.contains("測試印的最後一行"), "{tail}");
}

/// 工作改到檢查腳本時，foreman 把主分支那版換個名字放在旁邊跑，一樣找得到 repo。
/// 放的那份不算這次的改動，不然每件工作都全跑；改到 repo 裡那支要算。
#[test]
fn the_main_copy_placed_beside_it_works() {
    let s = Site::for_job("job-main-copy");
    s.commit("換成 foreman 叫的那種");
    s.git(&["update-ref", "refs/remotes/origin/main", "HEAD"]);
    let scripts = s.repo().join("scripts");
    let report = s.dir.join("r.json");
    let text = std::fs::read_to_string(scripts.join("checks.sh")).unwrap();
    std::fs::write(scripts.join(".foreman-main-checks"), text).unwrap();
    let path = std::env::var("PATH").unwrap();
    for (file, says, total) in [
        (
            "crates/foreman/src/store/mod.rs",
            "後端測試跑 2 個、留給大檢查 1 個",
            16,
        ),
        ("scripts/checks.sh", "全跑，因為改到 scripts/checks.sh", 19),
        // 名字像、不是那一份的照樣算改到。
        (
            "scripts/.foreman-main-checks2",
            "全跑，因為改到 scripts/.foreman-main-checks2",
            19,
        ),
    ] {
        s.write(file, "exit 1\n");
        let out = Command::new("bash")
            .arg(scripts.join(".foreman-main-checks"))
            .env("PATH", format!("{}:{path}", s.dir.join("bin").display()))
            .env("REAL_NODE", real_node())
            .env("LOG", s.dir.join("calls.log"))
            .env("T", OK)
            .env_remove(check_report::ONLY_ENV)
            .env_remove(check_report::CHECKS_ENV)
            .env_remove(check_report::MAY_LEAVE_ENV)
            .env(check_report::REPORT_ENV, &report)
            .output()
            .unwrap();
        s.git(&["checkout", "-q", "--", "."]);
        let _ = std::fs::remove_file(scripts.join(".foreman-main-checks2"));
        let all = said(&out);
        assert_eq!(out.status.code(), Some(0), "{file}：{all}");
        assert!(all.lines().any(|l| l == says), "{file}：{all}");
        let text = std::fs::read_to_string(&report).unwrap();
        assert_eq!(check_report::parse(&text).unwrap().total, total, "{file}");
    }
}

/// 跳過名單上的每一支都還在：改了測試名而名單沒跟著改，foreman 的每件工作都會停在「不認得」，
/// 平常的小檢查與大檢查卻不讀這份名單，只有這裡抓得到。
#[test]
fn every_test_left_out_still_exists() {
    let list = std::fs::read_to_string(repo_file("scripts/checks-leave.txt")).unwrap();
    let mut seen = 0;
    for line in list
        .lines()
        .filter(|l| !l.starts_with('#') && !l.is_empty())
    {
        let (file, name) = line
            .strip_prefix("foreman/")
            .unwrap()
            .split_once("::")
            .unwrap();
        let path = repo_file(&format!("crates/foreman/tests/{file}.rs"));
        let text = std::fs::read_to_string(&path).expect(line);
        let name = name.rsplit("::").next().unwrap();
        assert!(
            text.contains(&format!("fn {name}(")),
            "名單上的測試不見了：{line}"
        );
        seen += 1;
    }
    assert!(seen > 0, "一支都沒讀到");
}

/// 好幾步同時紅：每一步的名字都要在。少一個，foreman 就只重跑剩下的，那一步真的壞了也會被當成過。
/// 名單寫不全時（磁碟滿了）不寫回報，不能說成沒有紅的。
#[test]
fn several_red_steps_are_all_named_or_nothing_is_reported() {
    let s = Site::for_job("job-many-steps");
    let every = STEP_NAMES.to_vec();
    // 名單的寫法要是跟誰先寫完有關，一次看不出來。
    for _ in 0..5 {
        let job = s.job(None, "1 foreman/a 7", &[("BAD", "[cn]*")]);
        assert_eq!(job.red(), [every.clone(), vec!["foreman/a"]].concat());
        assert_eq!(job.ran.code, Some(1));
    }
    // 一行都沒寫、寫了兩行（行數夠）卻說失敗、一行都沒寫卻說成功：都不能回報。讀跳過名單也用同一句，讀到那份時照常做。
    for broken in ["exit 2", "head -n 2; exit 2", "exit 0"] {
        let text = format!(
            "#!/bin/sh\ncase \"$1\" in '!seen[$0]++') [ -e \"$LOG.once\" ] && {{ {broken}; }}; touch \"$LOG.once\" ;; esac\nexec /usr/bin/awk \"$@\"\n"
        );
        exec_file::write(&s.dir.join("bin/awk"), &text);
        let _ = std::fs::remove_file(s.dir.join("calls.log.once"));
        let job = s.job(None, "1 foreman/a,foreman/b 7", &[("BAD", FULL[0])]);
        assert_eq!(job.ran.code, Some(2), "{broken}：{}", job.ran.all);
        assert!(job.no_report() && job.ran.all.contains("紅的名單沒寫全"));
    }
}

const STEP_NAMES: &[&str] = &[
    "排版",
    "clippy",
    "控制程式行數",
    "網頁測試",
    "瀏覽器配假資料",
    "瀏覽器檢查自己有沒有壞",
    "瀏覽器接真的控制程式",
];

/// 跳過名單同一支寫了兩次：只算一次，不然每件工作都會跑完整套才被說「讀不懂」。
#[test]
fn a_name_written_twice_on_the_leave_list_counts_once() {
    let s = Site::for_job("job-twice");
    // 看起來是空的那種行（只有換行符號、空白）也不能當成名字。
    let text = format!("{0}\n\r\n \t\n{0}\n", LEFT[0]);
    s.write("scripts/checks-leave.txt", &text);
    let job = s.job(None, OK, &[]);
    assert_eq!(job.attempt.report.unwrap().skipped, [LEFT[0]]);
}

/// 測試中途失敗也不留下還在跑的程式。
struct Stop(std::process::Child);

impl Stop {
    fn term(&self) {
        let _ = Command::new("kill").arg(self.0.id().to_string()).status();
    }
    /// 等它結束，交回結束碼；`most` 秒還沒結束就是 None，不會跟著卡住。
    fn end(&mut self, most: u64) -> Option<i32> {
        let until = std::time::Instant::now() + std::time::Duration::from_secs(most);
        while std::time::Instant::now() < until {
            if let Some(status) = self.0.try_wait().unwrap() {
                return status.code();
            }
            std::thread::sleep(std::time::Duration::from_millis(20));
        }
        None
    }
}

impl Drop for Stop {
    fn drop(&mut self) {
        if !matches!(self.0.try_wait(), Ok(None)) {
            return;
        }
        // 先好好叫停：`checks.sh` 會連正在跑的那一步整組停掉，直接強制停的話那一步會留下。
        self.term();
        if self.end(5).is_none() {
            let _ = self.0.kill();
            let _ = self.0.wait();
        }
    }
}

/// 跑到一半被停掉（逾時、排鎖排太久）：已經印的看得到，才分得出是在排隊還是卡住；步驟留下的背景程式不會讓它等下去。
#[test]
fn a_job_shows_its_output_while_running() {
    let s = Site::for_job("job-live");
    let slow = "#!/bin/sh\necho 前面還有一套在跑\nsleep 30\n";
    s.write("scripts/test-parallel.sh", slow);
    // 接到檔案，跟 foreman 一樣：接管線的話，讀的人要等到留下的背景程式也關掉才讀得完。
    let said = s.dir.join("said");
    let path = std::env::var("PATH").unwrap();
    let start = || {
        let out = std::fs::File::create(&said).unwrap();
        let child = Command::new("bash")
            .arg(s.repo().join("scripts/checks.sh"))
            .env("PATH", format!("{}:{path}", s.dir.join("bin").display()))
            .env("REAL_NODE", real_node())
            .env("LOG", s.dir.join("calls.log"))
            .env("T", OK)
            .env_remove(check_report::ONLY_ENV)
            .env_remove(check_report::CHECKS_ENV)
            .env(check_report::REPORT_ENV, s.dir.join("r.json"))
            .stdout(out.try_clone().unwrap())
            .stderr(out)
            .spawn()
            .unwrap();
        Stop(child)
    };
    let mut child = start();
    let read = || std::fs::read_to_string(&said).unwrap();
    let until = std::time::Instant::now() + std::time::Duration::from_secs(20);
    while !read().contains("前面還有一套在跑") {
        assert!(
            std::time::Instant::now() < until,
            "跑的時候看不到：{}",
            read()
        );
        std::thread::sleep(std::time::Duration::from_millis(20));
    }
    child.term();
    assert_eq!(child.end(20), Some(143));
    assert!(read().contains("被叫停了"), "{}", read());

    s.write(
        "scripts/control-lines.sh",
        "while :; do echo 背景; sleep 0.01; done & echo $! > \"$LOG.left\"\nexit 0\n",
    );
    s.write("scripts/test-parallel.sh", JOB_TESTS_SH);
    let code = start().end(30);
    let left = std::fs::read_to_string(s.dir.join("calls.log.left")).unwrap();
    let _ = Command::new("kill").arg(left.trim()).output();
    assert_eq!(code, Some(0), "沒有值是被留下的背景程式卡住：{}", read());
    let said = read();
    let after = said.split("---- 控制程式行數").nth(1).expect(&said);
    assert!(!after.contains("背景"), "後面還混著背景程式印的字：{after}");
}

/// 要重跑的記不下來（磁碟滿了）：停下，不能略過它又說沒有紅的。
#[test]
fn a_rerun_that_cannot_note_its_names_is_refused() {
    let s = Site::for_job("job-no-note");
    // 暫存資料夾裡先放好寫不進去的兩個檔名：換成資料夾，誰來寫都不行。
    let mktemp = "#!/bin/sh\nd=$(/usr/bin/mktemp \"$@\") && mkdir \"$d/only-steps\" \"$d/only-tests\" && echo \"$d\"\n";
    exec_file::write(&s.dir.join("bin/mktemp"), mktemp);
    for name in ["排版", "foreman/a"] {
        let job = s.job(Some(&[name]), OK, &[("BAD", FULL[0])]);
        assert_eq!(job.ran.code, Some(2), "{name}：{}", job.ran.all);
        assert!(job.no_report() && job.ran.all.contains("記不下要重跑的"));
    }
}

/// 紀錄裡有截斷的中文、空字元時，最後那幾行照樣印得出原因，不會只剩一句「是二進位檔」。
#[test]
fn broken_characters_do_not_hide_the_reason() {
    let s = Site::for_job("job-binary");
    let tests = JOB_TESTS_SH.replacen(
        "echo \"測試印的第一行\"",
        r#"printf 'panicked: 前半 \344\270\n\000\n真正的原因\n'"#,
        1,
    );
    assert_ne!(tests, JOB_TESTS_SH);
    s.write("scripts/test-parallel.sh", &tests);
    let job = s.job(None, "101 - -", &[("LC_ALL", "C.UTF-8")]);
    let tail = check_run::tail(&job.ran.all);
    assert!(
        tail.contains("panicked: 前半") && tail.contains("真正的原因"),
        "{tail}"
    );
}

/// 紅的那一步留下一直印字的背景程式、或機器忙到抄得很慢：最後那幾行照樣看得到真正的原因。
/// 背景程式印 500 次（約 20 秒）就自己停：抄輸出那段壞掉時，這支很快就紅，不會一直等。
#[test]
fn the_reason_survives_noise_left_behind_and_a_slow_copy() {
    let s = Site::for_job("job-reason");
    s.write(
        "scripts/control-lines.sh",
        "echo 真正的原因\nprintf 沒換行的結尾\n[ -z \"$NOISE\" ] || { for i in $(seq 500); do sleep 0.04; echo 背景; done & echo $! > \"$LOG.left\"; }\nexit 1\n",
    );
    let slow =
        "#!/bin/sh\ncase \"$1\" in *said-控制程式行數) sleep 2 ;; esac\nexec /usr/bin/tee \"$@\"\n";
    exec_file::write(&s.dir.join("bin/tee"), slow);
    for noise in ["", "1"] {
        let job = s.job(None, OK, &[("NOISE", noise)]);
        if let Ok(left) = std::fs::read_to_string(s.dir.join("calls.log.left")) {
            let _ = Command::new("kill").arg(left.trim()).output();
        }
        assert_eq!(job.red(), ["控制程式行數"]);
        let seen = job.ran.all.matches("真正的原因").count();
        assert!(
            seen == 2,
            "{}\n「真正的原因」該出現 2 次，實際出現 {seen} 次",
            job.ran.all
        );
        let tail = check_run::tail(&job.ran.all);
        for want in ["真正的原因", "沒換行的結尾"] {
            assert!(tail.contains(want), "少了「{want}」：{tail}");
        }
        assert!(!job.ran.all.contains("這一步印完了"), "{}", job.ran.all);
    }
}

/// 這台一次只跑一條：別人握著時 `small`、`near` 都排隊（印「排隊：」），放開後接著跑完。拿掉 `checks.sh` 的 `queue_take` 就紅。
#[test]
fn small_and_near_wait_for_whoever_holds_the_place() {
    let s = Site::new("queue-two");
    for (mode, vars) in [("small", &[][..]), ("near", PUBLIC)] {
        let holder = lock_common::Holder::sleeping(&s.lock());
        let ran = std::thread::scope(|scope| {
            let run = scope.spawn(|| s.run(&[mode], vars));
            lock_common::until(
                &format!("{mode} 排隊"),
                || !checks_queue::waiters(&s.lock()).is_empty() || run.is_finished(),
                String::new,
            );
            assert!(!run.is_finished(), "{mode} 沒排隊就跑完了");
            drop(holder);
            run.join().unwrap()
        });
        assert!(ran.all.contains("排隊："), "{mode}：{}", ran.all);
        assert!(ran.all.contains("輪到這一條"), "{mode}：{}", ran.all);
        assert_eq!(ran.code, Some(0), "{mode}：{}", ran.all);
        s.reset();
    }
}

/// 一個步驟留了背景程式就結束：那支拿不到排隊的鎖檔代號，跑完之後別人馬上拿得到。
/// 拿掉 `together` 裡的 `queue_let_go` 就紅（背景那支會一直握著位置）。
#[test]
fn a_step_that_leaves_a_program_behind_does_not_keep_the_place() {
    let s = Site::new("queue-leave");
    let left = s.dir.join("left.pids");
    exec_file::write(
        &s.dir.join("bin/cargo"),
        "#!/bin/sh\nsleep 300 < /dev/null > /dev/null 2>&1 &\necho $! >> \"$LEFT\"\nexec did cargo \"$@\"\n",
    );
    let ran = s.run(&["small"], &[("LEFT", left.to_str().unwrap())]);
    let pids = std::fs::read_to_string(&left).unwrap_or_default();
    let _kill = lock_common::KillLater(pids.lines().map(|p| p.parse().unwrap()).collect());
    assert_eq!((ran.code, ran.last()), (Some(0), "全過"), "{}", ran.all);
    assert!(!pids.is_empty(), "假的 cargo 沒被叫到：{}", ran.all);
    let free = Command::new("flock")
        .arg("-n")
        .arg(s.lock())
        .arg("true")
        .status()
        .unwrap();
    assert!(free.success(), "步驟留下的背景程式把位置帶走了");
}

/// 不排的幾種：`full`（挑電腦閒時跑，`together` 的 `queue_let_go` 沒拿過鎖時什麼都不做）、foreman 叫的但沒帶
/// `FOREMAN_CHECKS_HELD_BY`（還不會握鎖的舊版 foreman，排隊時間不能算進那一格的時限）。別人握著也照跑。
/// foreman 帶了、指到真的握著的那支：當成外面已經握著，一樣不等。
#[test]
fn full_and_old_foreman_do_not_wait_and_a_held_turn_is_honoured() {
    // 只防卡死：該不排的排了，30 秒後結束碼 75。
    let wait = ("FOREMAN_QUEUE_MAX_WAIT", "30");
    let s = Site::new("queue-full");
    let _holder = lock_common::Holder::sleeping(&s.lock());
    let ran = s.run(&["full", "--no-browser"], &[wait]);
    assert_eq!((ran.code, ran.last()), (Some(0), "全過"), "{}", ran.all);
    assert!(!ran.all.contains("排隊："), "{}", ran.all);

    let s = Site::for_job("queue-job");
    let holder = lock_common::Holder::sleeping(&s.lock());
    let pid = holder.pid.to_string();
    for vars in [&[wait][..], &[wait, (checks_queue::HELD_ENV, pid.as_str())]] {
        let job = s.job(None, OK, vars);
        assert_eq!(job.attempt.code, Some(0), "{vars:?}：{}", job.ran.all);
        assert!(job.red().is_empty(), "{vars:?}：{}", job.ran.all);
        assert!(!job.ran.all.contains("排隊："), "{vars:?}：{}", job.ran.all);
    }
}

/// `near` 判成要跑完整的（私人專案）時換成 `small` 那支自己排：不等自己，跑完全過。改到 `queue.sh` 也算改到檢查本身。
#[test]
fn near_switching_to_small_does_not_wait_for_itself() {
    let s = Site::new("queue-near-small");
    let vars = [
        ("GH_PRIVATE", "true"),
        ("GH_TESTS", "-"),
        // 只防卡死：等自己的話 30 秒後結束碼 75。
        ("FOREMAN_QUEUE_MAX_WAIT", "30"),
    ];
    let ran = s.run(&["near"], &vars);
    assert!(
        ran.says("專案是私人的，GitHub 那輪不跑後端測試：改跑完整的小檢查"),
        "{}",
        ran.all
    );
    assert_eq!((ran.code, ran.last()), (Some(0), "全過"), "{}", ran.all);
    assert!(!ran.all.contains("排隊"), "{}", ran.all);

    let old = std::fs::read_to_string(s.repo().join("scripts/queue.sh")).unwrap();
    s.write("scripts/queue.sh", &format!("{old}# 改了\n"));
    let ran = s.run(&["near", "--list"], PUBLIC);
    assert!(
        ran.says("改到檢查本身：scripts/queue.sh：改跑完整的小檢查"),
        "{}",
        ran.all
    );
}

/// 號碼牌（scripts/ticket.mjs）：拿到本機檢查那把鎖之後才拿，替 checks.sh 自己拿（`--for` 是它的程序編號）；
/// 拿到（結束碼 0）就 export `FOREMAN_TICKET_HELD_BY`，裡面的編譯看得到；不用拿（3：外層已經有、張數 0 這類）兩個都不設；
/// 沒拿到（排滿、出錯）照跑並 export `FOREMAN_TICKET_SKIP`，裡面的別再各自排。大檢查也拿；只列不跑的不拿。
#[test]
fn takes_a_ticket_after_the_checks_lock() {
    let s = Site::new("ticket");
    let show = s.dir.join("show-ticket");
    let show_s = show.to_str().unwrap();
    let ticket = s.dir.join("calls.log.ticket");
    for rc in ["0", "3", "1"] {
        let _ = std::fs::remove_file(&ticket);
        let _ = std::fs::remove_file(&show);
        let ran = s.run(&["small"], &[("TICKET_RC", rc), ("SHOW_TICKET", show_s)]);
        assert_eq!(ran.code, Some(0), "{}", ran.all);
        let took = std::fs::read_to_string(&ticket).unwrap();
        assert_eq!(took.lines().count(), 1, "{took}");
        assert!(took.starts_with("--for "), "{took}");
        assert!(
            took.contains("checks-lock=held"),
            "要拿到本機檢查那把鎖之後才拿：{took}"
        );
        let pid = took.split_whitespace().nth(1).unwrap();
        let seen = std::fs::read_to_string(&show).unwrap();
        let want = match rc {
            "0" => format!("held={pid} skip=無"),
            "3" => "held=無 skip=無".to_string(),
            _ => "held=無 skip=1".to_string(),
        };
        assert!(
            seen.lines().all(|l| l == want),
            "裡面的編譯看到的：{seen}（要 {want}）"
        );
    }
    let _ = std::fs::remove_file(&ticket);
    assert_eq!(s.run(&["full"], &[]).code, Some(0));
    assert!(ticket.exists(), "大檢查也要拿");
    let _ = std::fs::remove_file(&ticket);
    assert_eq!(s.run(&["small", "--list"], &[]).code, Some(0));
    assert!(!ticket.exists(), "只列不跑的不拿");
}

/// 主分支那份 `quick.rs` 放兩支測試，`origin/main` 指到這一顆。
fn with_two_tests(s: &Site) {
    let old = std::fs::read_to_string(s.repo().join("crates/foreman/tests/quick.rs")).unwrap();
    s.write(
        "crates/foreman/tests/quick.rs",
        &format!("{old}#[test]\nfn keep() {{}}\n#[test]\nfn gone() {{}}\n"),
    );
    s.commit("兩支測試");
    s.git(&["update-ref", "refs/remotes/origin/main", "HEAD"]);
}

/// 刪掉 `gone` 那支。
fn drop_one(s: &Site) {
    let old = std::fs::read_to_string(s.repo().join("crates/foreman/tests/quick.rs")).unwrap();
    s.write(
        "crates/foreman/tests/quick.rs",
        &old.replace("#[test]\nfn gone() {}\n", ""),
    );
}

const GONE: &str = "  crates/foreman/tests/quick.rs::gone";

/// 結果檔裡「測試名單」那一步過了沒。
fn names_step(ran: &Ran) -> Option<bool> {
    let line = ran.result.lines().find(|l| l.starts_with("測試名單："))?;
    Some(line.starts_with("測試名單：過"))
}

/// 拿掉一支測試：測試名單那步紅、印得出是哪一支；在放行檔寫一行理由後過。near 與 small 都有這一步，大檢查沒有。
#[test]
fn a_removed_test_is_red_until_a_reason_is_written() {
    let s = Site::new("names-drop");
    with_two_tests(&s);
    let near = s.run(&["near", "--list"], PUBLIC);
    assert!(
        near.says("會跑：排版、測試分類、clippy、測試名單、控制程式行數"),
        "{}",
        near.all
    );
    let full = s.run(&["full", "--list"], &[]);
    assert!(!full.all.contains("測試名單"), "{}", full.all);

    drop_one(&s);
    let ran = s.run(&["small", "--no-browser"], &[]);
    assert_eq!(names_step(&ran), Some(false), "{}", ran.all);
    assert!(ran.all.lines().any(|l| l == GONE), "{}", ran.all);
    assert_eq!(
        (ran.code, ran.last()),
        (Some(1), "紅：測試名單"),
        "{}",
        ran.all
    );

    s.write(
        "scripts/test-removals.txt",
        "crates/foreman/tests/quick.rs::gone\t這支測的行為拿掉了\n",
    );
    let ran = s.run(&["small", "--no-browser"], &[]);
    assert_eq!(names_step(&ran), Some(true), "{}", ran.all);
    assert_eq!((ran.code, ran.last()), (Some(0), "全過"), "{}", ran.all);
}

/// 這次把比對程式改成永遠過、又刪一支測試：跑的是主分支那份，照樣紅、印得出名字
/// （只看紅不夠：拿主分支那份的做法壞掉也會紅）。
#[test]
fn loosening_the_guard_in_the_same_change_does_not_help() {
    let s = Site::new("names-loose");
    with_two_tests(&s);
    s.write("scripts/test-guard.mjs", "process.exit(0);\n");
    drop_one(&s);
    let ran = s.run(&["small", "--no-browser"], &[]);
    assert_eq!(names_step(&ran), Some(false), "{}", ran.all);
    assert!(ran.all.lines().any(|l| l == GONE), "{}", ran.all);
}

/// 主分支上還沒有比對程式：有自己的就用自己的並說一聲；兩邊都沒有（很舊的分支）不比、算過，也說一聲。
#[test]
fn without_a_guard_on_main_it_uses_its_own_or_skips() {
    let s = Site::new("names-none");
    with_two_tests(&s);
    let own = std::fs::read_to_string(s.repo().join("scripts/test-guard.mjs")).unwrap();
    s.git(&["rm", "-q", "scripts/test-guard.mjs"]);
    s.commit("還沒有比對程式");
    s.git(&["update-ref", "refs/remotes/origin/main", "HEAD"]);

    drop_one(&s);
    let ran = s.run(&["small", "--no-browser"], &[]);
    assert_eq!(names_step(&ran), Some(true), "{}", ran.all);
    assert!(ran.says("這條分支還沒有比對程式，不比"), "{}", ran.all);

    s.write("scripts/test-guard.mjs", &own);
    let ran = s.run(&["small", "--no-browser"], &[]);
    assert_eq!(names_step(&ran), Some(false), "{}", ran.all);
    assert!(
        ran.says("主分支上還沒有比對程式，這次用自己的"),
        "{}",
        ran.all
    );
    assert!(ran.all.lines().any(|l| l == GONE), "{}", ran.all);
}

/// 主分支那份一讀檔就出錯：沒改比對程式的照樣紅（不當成過）；這次有改比對程式的改用自己的，才修得好它。
#[test]
fn a_broken_guard_on_main_can_only_be_fixed_by_changing_it() {
    let s = Site::new("names-broken");
    with_two_tests(&s);
    let real = std::fs::read_to_string(s.repo().join("scripts/test-seconds.mjs")).unwrap();
    s.write(
        "scripts/test-seconds.mjs",
        "export function stripRust() { throw new TypeError('讀法壞了'); }\nexport function stripJs() { throw new TypeError('讀法壞了'); }\n",
    );
    s.commit("主分支的讀法壞了");
    s.git(&["update-ref", "refs/remotes/origin/main", "HEAD"]);

    drop_one(&s);
    let ran = s.run(&["small", "--no-browser"], &[]);
    assert_eq!(names_step(&ran), Some(false), "{}", ran.all);
    assert!(ran.all.contains("比對程式出錯"), "{}", ran.all);
    assert!(!ran.all.contains("這次用自己的"), "{}", ran.all);

    s.write("scripts/test-seconds.mjs", &real);
    let ran = s.run(&["small", "--no-browser"], &[]);
    assert!(
        ran.says("主分支那版讀不懂，這次用自己的（比對程式有改，審的人請看）"),
        "{}",
        ran.all
    );
    assert_eq!(names_step(&ran), Some(false), "{}", ran.all);
    assert!(ran.all.lines().any(|l| l == GONE), "{}", ran.all);
}
