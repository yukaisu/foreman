//! `foreman backup` 整支跑起來，與 README〈備份與還原〉的每個區塊：照原文貼上執行，控制程式起得來、工作都在。
//!
//! 邊界：真的起編好的執行檔（`foreman`，新版用 `foreman-next`）、真的 `foreman run`、真的強制刪檔；`HOME` 換成暫存資料夾，
//! `~/.cargo/bin/foreman` 是一行的包裝。`systemctl` 是假的（列哪些工人由測試寫，停控制程式是真的對那支程式送訊號），
//! 所以真的系統服務停不停得下來不在這裡驗。區塊的跑法跟編輯器裡的 AI 下指令一樣，外面多包一層 `true && { eval … ; }`：
//! 那種包法會讓裡面的 `set -e` 失效，所以「中間一步失敗，後面就不做」要這樣跑才驗得到。
//! 拿掉會紅的：〈救回被刪的檔〉不收沒有 `(deleted)` 的 `-wal`（只刪主檔那一種）、不先暫停就抄、改回平常的停法；〈放回對話編號〉不放 `.owner`（整顆硬碟那支）；
//! 〈退回舊版〉先用新程式看資料檔（結構升過那種）；「整顆硬碟壞掉」那列的順序（照 README 那列讀出來跑）、那列少了〈放回還沒推的改動〉、
//! 重做前搬開資料夾那塊少搬一個、README 引用 `put-back` 印的字而指令改了字、〈放回設定檔〉不蓋已經在的檔、
//! 〈裝回服務〉看有沒有開著與重起過幾次。
//! 每天自動那份：`foreman run --backups` 真的跑，看資料夾與首頁資料（什麼時候做、再試在 `tests/backup_daily.rs`）。
//! 保護不到：〈換新硬碟之後先裝好〉（真的登入、真的裝工具）、〈開控制程式之前〉照 GitHub 對那幾步（要真的 GitHub）、
//! 真的系統服務照抄回去的服務檔起不起得來、正式那套的還原演練；放回程式碼時的遠端是本機的光禿 repo，不是真的 GitHub。
#![allow(clippy::unwrap_used, clippy::expect_used)]

mod store_common;
mod web_common;
mod worker_common;

use foreman::cmd_run::{runs_dir, work_dir};
use foreman::exit;
use foreman::worker::name::Names;
use foreman::worker::service::{Services, Systemd};
use foreman::worker::talks::{read_talks, remember, talks_path};
use rusqlite::{Connection, OpenFlags};
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::Duration;
use store_common::{NO_CRONTAB, path_with_crontab};
use worker_common::{Running, exec_file, temp_dir, wait_until_or};

const LIMIT: Duration = Duration::from_secs(60);

/// `stop foreman` 真的停掉 `$STATE/pid` 那支、等它結束；其他單位只記一行。`restart` 不真的起，
/// `$STATE/restart-fails` 在就回失敗；重起過幾次從 `$STATE/restarts` 讀。
const SYSTEMCTL: &str = r##"#!/bin/sh
echo "$*" >> "$STATE/calls"
pid=$(cat "$STATE/pid" 2>/dev/null || echo 0)
alive() { grep -q '^State:.[RSDTt]' "/proc/$pid/status" 2>/dev/null; }
case "$*" in
"--user stop foreman")
  if alive; then kill -TERM "$pid"; kill -CONT "$pid"; n=0; while alive; do sleep 0.02; n=$((n+1)); [ $n -lt 1500 ] || exit 1; done; fi ;;
*"-p ActiveState"*) if alive; then echo active; else echo inactive; fi ;;
*" is-active foreman") if alive; then echo active; else echo inactive; exit 3; fi ;;
*"-p NRestarts"*) cat "$STATE/restarts" 2>/dev/null || echo 0 ;;
"--user restart foreman") [ ! -e "$STATE/restart-fails" ] ;;
*"-p MainPID"*) if alive; then echo "$pid"; else echo 0; fi ;;
"--user list-units "*) cat "$STATE/units" 2>/dev/null || true ;;
esac
"##;

struct Out {
    code: Option<i32>,
    all: String,
}

impl Out {
    /// 照做完了。
    fn ok(self) -> Out {
        assert_eq!(self.code, Some(0), "{}", self.all);
        self
    }

    /// 停在某一步，印了原因。
    fn stopped(self, why: &str) -> Out {
        assert_ne!(self.code, Some(0), "該停沒停：{}", self.all);
        assert!(self.all.contains(why), "要有「{why}」：{}", self.all);
        self
    }

    fn last(&self) -> &str {
        self.all.lines().last().unwrap_or_default()
    }
}

fn read(mut c: Command) -> Out {
    let o = c.stdin(Stdio::null()).output().unwrap();
    Out {
        code: o.status.code(),
        all: String::from_utf8(o.stdout).unwrap() + &String::from_utf8(o.stderr).unwrap(),
    }
}

struct Site {
    dir: PathBuf,
    db: PathBuf,
    backups: PathBuf,
    table: PathBuf,
}

impl Site {
    fn new(test: &str) -> Site {
        let dir = temp_dir(&format!("backup-{test}")).canonicalize().unwrap();
        let data = dir.join("home/.local/share/foreman");
        for sub in [
            "home/.cargo/bin",
            "home/.config/systemd/user",
            "fake",
            "state",
            "disk",
            "tables/p",
        ] {
            std::fs::create_dir_all(dir.join(sub)).unwrap();
        }
        std::fs::create_dir_all(&data).unwrap();
        exec_file::write(&dir.join("fake/systemctl"), SYSTEMCTL);
        // 不放假的會印出開發機真的紀錄。
        exec_file::write(&dir.join("fake/journalctl"), "#!/bin/sh\necho 最近的紀錄\n");
        let table = dir.join("tables/demo.toml");
        // 兩格 AI 中間隔一個關卡：開著還原完之後還有一格 AI 要派。
        std::fs::write(
            &table,
            "format = 1\nname = \"demo\"\ntitle = \"示範\"\n\n[[step]]\nid = \"a\"\nkind = \"ai\"\nprompt = \"p/a.md\"\n\n\
             [[step]]\nid = \"ok\"\nkind = \"gate\"\ntitle = \"核准\"\nreject_to = \"a\"\n\n\
             [[step]]\nid = \"b\"\nkind = \"ai\"\nprompt = \"p/b.md\"\n",
        )
        .unwrap();
        for step in ["a", "b"] {
            let mark = dir.join(format!("state/did-{step}"));
            let text = format!("做一件事。\nfake: sh touch '{}'\n", mark.display());
            std::fs::write(dir.join(format!("tables/p/{step}.md")), text).unwrap();
        }
        let s = Site {
            db: data.join("foreman.db"),
            backups: dir.join("disk/foreman-backups"),
            table,
            dir,
        };
        s.install(&s.bin(), &program(false));
        std::fs::write(s.unit(), "[Service]\n# 舊的服務檔\n").unwrap();
        s
    }

    fn bin(&self) -> PathBuf {
        self.dir.join("home/.cargo/bin/foreman")
    }

    fn config(&self) -> PathBuf {
        self.dir.join("home/.config")
    }

    fn unit(&self) -> PathBuf {
        self.config().join("systemd/user/foreman.service")
    }

    fn install(&self, at: &Path, text: &str) {
        exec_file::write(at, text);
    }

    fn env(&self, mut c: Command) -> Command {
        c.env("HOME", self.dir.join("home"))
            .env("STATE", self.dir.join("state"))
            .env("FOREMAN_TEST_AS", "person")
            .env_remove("XDG_DATA_HOME")
            .env_remove("XDG_CONFIG_HOME");
        c
    }

    fn foreman(&self, args: &[&str]) -> Out {
        let mut c = self.env(Command::new(self.bin()));
        c.args(args);
        read(c)
    }

    fn new_job(&self, title: &str, now: bool) {
        let mut args = vec![
            "job",
            "new",
            self.table.to_str().unwrap(),
            "--project",
            "foreman",
        ];
        args.extend(["--title", title]);
        if now {
            args.push("--now");
        }
        self.foreman(&args).ok();
    }

    /// 紀錄正式版裝著哪一筆的那個檔（`scripts/stage.sh` 換版時寫）。
    fn installed(&self) -> PathBuf {
        self.db.with_file_name("installed-commit")
    }

    /// 做一份備份，連當時的程式與服務檔；有紀錄裝的是哪一筆就一起帶。回它的資料夾。
    fn backup(&self) -> PathBuf {
        let keep = [self.bin(), self.unit(), self.installed()];
        let mut args = vec!["backup", "--to", self.backups.to_str().unwrap()];
        for file in keep.iter().filter(|f| f.exists()) {
            args.extend(["--keep", file.to_str().unwrap()]);
        }
        let out = self.foreman(&args).ok();
        let dir = out.last().split(['：', '（']).nth(1).unwrap();
        PathBuf::from(dir)
    }

    /// 起真的 `foreman run`，等到它開始巡查、網頁的網址也印完；假的 `systemctl` 從此認得它。
    fn start(&self) -> Running {
        self.start_with(&[])
    }

    fn start_with(&self, more: &[&str]) -> Running {
        let log = self.dir.join("state/run.log");
        let file = std::fs::File::create(&log).unwrap();
        let mut c = self.env(Command::new(env!("CARGO_BIN_EXE_foreman")));
        c.env("PATH", path_with_crontab(&self.dir, NO_CRONTAB))
            .args(["run", "--web-port", "0", "--every", "100", "--db"])
            .arg(&self.db)
            .arg("--tables")
            .arg(self.dir.join("tables"))
            .args(more)
            .stdin(Stdio::null())
            .stderr(file.try_clone().unwrap())
            .stdout(file);
        let run = Running(c.spawn().unwrap());
        std::fs::write(self.dir.join("state/pid"), run.0.id().to_string()).unwrap();
        let said = || std::fs::read_to_string(&log).unwrap();
        // 網址晚「巡查開始」一步才印：只等前一行的話，機器慢時 `home` 接著讀會讀不到。
        let web = |s: &str| s.contains("網頁開不了") || whole_url(s).is_some();
        let up = || said().contains("巡查開始") && web(&said());
        wait_until_or(LIMIT, "巡查開始、網頁的網址", up, said);
        run
    }

    /// README〈備份與還原〉裡 `heading` 那段的區塊，`BACKUP=` 填好，照編輯器裡的 AI 下指令的包法跑。
    fn block(&self, heading: &str, backup: Option<&Path>) -> Out {
        self.block_with(heading, backup, &self.dir.join("fake"))
    }

    fn block_with(&self, heading: &str, backup: Option<&Path>, fakes: &Path) -> Out {
        let mut text = block(heading);
        if let Some(dir) = backup {
            assert_eq!(text.matches("\nBACKUP=\n").count(), 1, "{text}");
            text = text.replace("\nBACKUP=\n", &format!("\nBACKUP={}\n", dir.display()));
        }
        self.paste(&text, fakes)
    }

    /// 照編輯器裡的 AI 下指令的包法跑一段字。
    fn paste(&self, text: &str, fakes: &Path) -> Out {
        let mut c = self.env(Command::new("bash"));
        let fakes = format!("{}:{}", fakes.display(), self.dir.join("fake").display());
        c.args(["-c", "true && { eval \"$1\"; }", "_", text])
            .env("PATH", format!("{fakes}:/usr/bin:/bin"));
        read(c)
    }

    /// 清單裡這個標題那件：（編號, 第幾版）。編號不寫死：查專案會自己多開一件。
    fn find(&self, title: &str) -> (i64, String) {
        let list = self.foreman(&["job", "list"]).ok().all;
        let line = list.lines().find(|l| l.contains(title));
        let line = line.unwrap_or_else(|| panic!("清單沒有「{title}」：{list}"));
        let id = line
            .split(|c: char| !c.is_ascii_digit())
            .find(|n| !n.is_empty());
        let seen = line.rsplit("第 ").next().unwrap().split(' ').next();
        (id.unwrap().parse().unwrap(), seen.unwrap().to_string())
    }

    fn line(&self, title: &str) -> String {
        let list = self.foreman(&["job", "list"]).all;
        let line = list.lines().find(|l| l.contains(title));
        line.unwrap_or_default().to_string()
    }

    fn approve(&self, title: &str) {
        let (id, seen) = self.find(title);
        self.foreman(&["job", "approve", &id.to_string(), "--seen", &seen])
            .ok();
    }

    /// 控制程式替這件管的那份程式碼。
    fn control(&self, id: i64) -> PathBuf {
        let mut dir = self.db.clone().into_os_string();
        dir.push(format!("-repos/j{id}"));
        PathBuf::from(dir)
    }

    /// 登記專案 `demo`，等它查過；要控制程式開著。遠端是本機的光禿 repo。
    fn register_demo(&self) {
        let (origin, repo) = (self.dir.join("origin.git"), self.dir.join("repo"));
        git(&self.dir, &["init", "-q", "--bare", "origin.git"]);
        git(
            &self.dir,
            &["clone", "-q", origin.to_str().unwrap(), "repo"],
        );
        git(&repo, &["checkout", "-q", "-B", "main"]);
        // 控制程式照專案 repo 的名字存提交，沒有就停在查專案：不設的話，只有個人設定寫過名字的電腦會過。
        git(&repo, &["config", "user.name", "t"]);
        git(&repo, &["config", "user.email", "t@t"]);
        exec_file::write(
            &repo.join("check.sh"),
            "#!/bin/sh\necho '{\"format\":1,\"total\":1,\"red\":[],\"skipped\":[]}' > \"$FOREMAN_REPORT\"\n",
        );
        git(&repo, &["add", "."]);
        git(&repo, &["commit", "-qm", "one"]);
        git(&repo, &["push", "-q", "origin", "main"]);
        let path = repo.to_str().unwrap();
        let set = ["project", "set", "demo", "--path", path, "--branch", "main"];
        self.foreman(&[&set[..], &["--checks", "check.sh", "--no-ui"]].concat())
            .ok();
        let shown = || self.foreman(&["project", "list", "demo"]).all;
        wait_until_or(
            LIMIT,
            "專案查過",
            || shown().contains("可以開工作（"),
            shown,
        );
    }

    /// 開兩件改程式的工作：`停著的`取回一次後停在關卡，核准後 AI 再加一行；`在做的`的 AI 寫了一行就一直做，
    /// 重派那次才加第二行、交出來。
    fn open_two_code_jobs(&self) {
        let head = "[[step]]\nid = \"ws\"\nkind = \"program\"\naction = \"open-workspace\"\n\n\
                    [[step]]\nid = \"br\"\nkind = \"program\"\naction = \"open-branch\"\n\n";
        let ai = |id: &str| {
            format!(
                "[[step]]\nid = \"{id}\"\nkind = \"ai\"\nprompt = \"p/{id}.md\"\nkeeps_changes = true\n\n\
                 [[step]]\nid = \"{id}-in\"\nkind = \"program\"\naction = \"collect-changes\"\n\n"
            )
        };
        let gate =
            "[[step]]\nid = \"ok\"\nkind = \"gate\"\ntitle = \"核准\"\nreject_to = \"held-a\"\n\n";
        let turns = self.dir.join("state/turns");
        std::fs::write(
            &turns,
            "fake: sh echo 半 > half.txt\nfake: work 600000\n---\nfake: sh echo 完 >> half.txt\n",
        )
        .unwrap();
        let tables = self.dir.join("tables");
        for (step, fake) in [
            ("held-a", "sh echo 一 > held.txt".to_string()),
            ("held-b", "sh echo 二 >> held.txt".to_string()),
            ("busy", format!("turns {}", turns.display())),
        ] {
            let text = format!("做一件事。\nfake: {fake}\n");
            std::fs::write(tables.join(format!("p/{step}.md")), text).unwrap();
        }
        let held = format!("{}{gate}{}", ai("held-a"), ai("held-b"));
        for (name, title, steps) in [("held", "停著的", held), ("busy", "在做的", ai("busy"))]
        {
            let table = tables.join(format!("{name}.toml"));
            let text =
                format!("format = 4\nname = \"{name}\"\ntitle = \"{title}\"\n\n{head}{steps}");
            std::fs::write(&table, text).unwrap();
            let new = ["job", "new", table.to_str().unwrap(), "--project", "demo"];
            self.foreman(&[&new[..], &["--title", title, "--now"]].concat())
                .ok();
        }
    }

    /// 停掉這份資料檔的工人。工人是另外的系統服務，控制程式停了還活著；用真的 `systemctl`，不是假的那支。
    fn stop_workers(&self) {
        let prefix = Names::new(&runs_dir(&self.db)).unwrap().all_prefix();
        let mut c = Command::new("systemctl");
        c.args(["--user", "stop", &format!("{prefix}*")]);
        read(c).ok();
    }

    /// 開著的那支現在的首頁資料：（結束碼那樣的狀態, 內容）。
    fn home(&self) -> (u16, serde_json::Value) {
        let log = std::fs::read_to_string(self.dir.join("state/run.log")).unwrap();
        let url = whole_url(&log).unwrap_or_else(|| panic!("沒有網址：{log}"));
        let out = Command::new("curl")
            .args(["-s", "-w", "\\n%{http_code}"])
            .arg(format!("{url}api/home"))
            .output()
            .unwrap();
        let text = String::from_utf8(out.stdout).unwrap();
        let (body, code) = text.rsplit_once('\n').unwrap();
        (
            code.parse().unwrap(),
            serde_json::from_str(body).unwrap_or_default(),
        )
    }

    /// 首頁頁頂的系統提醒裡，跟備份有關的那幾句。
    fn alerts(&self) -> Vec<String> {
        let (code, home) = self.home();
        assert_eq!(code, 200, "{home}");
        (home["health"].as_array().unwrap().iter())
            .map(|h| h["raw"].as_str().unwrap().to_string())
            .filter(|raw| raw.contains("備份"))
            .collect()
    }

    fn dailies(&self) -> usize {
        (std::fs::read_dir(&self.backups).into_iter().flatten())
            .filter(|e| {
                let name = e.as_ref().unwrap().file_name();
                let name = name.to_string_lossy();
                name.ends_with("-daily") && !name.starts_with('.')
            })
            .count()
    }

    fn calls(&self) -> String {
        std::fs::read_to_string(self.dir.join("state/calls")).unwrap_or_default()
    }

    fn titles(&self) -> Vec<String> {
        titles(&self.db)
    }

    /// 資料檔旁邊名字是這個開頭的那一個資料夾。
    fn aside(&self, prefix: &str) -> PathBuf {
        let found: Vec<PathBuf> = std::fs::read_dir(self.db.parent().unwrap())
            .unwrap()
            .map(|e| e.unwrap().path())
            .filter(|p| p.file_name().unwrap().to_str().unwrap().starts_with(prefix))
            .collect();
        assert_eq!(found.len(), 1, "{prefix}：{found:?}");
        found[0].clone()
    }
}

fn git(dir: &Path, args: &[&str]) -> String {
    let mut c = Command::new("git");
    c.args(["-c", "user.name=t", "-c", "user.email=t@t"])
        .args(args)
        .current_dir(dir);
    read(c).ok().all.trim().to_string()
}

/// 測試中途失敗也收掉工人：在做的那件會做 10 分鐘。
impl Drop for Site {
    fn drop(&mut self) {
        let sys = Systemd::default();
        if let Ok(names) = Names::new(&runs_dir(&self.db))
            && let Ok(units) = sys.alive(&names.all_prefix())
        {
            for unit in units {
                let _ = sys.kill(&unit);
            }
        }
    }
}

/// 裝在 `~/.cargo/bin/foreman` 的那一行包裝：現在這版，或結構多一號的下一版。
fn program(next: bool) -> String {
    let bin = PathBuf::from(env!("CARGO_BIN_EXE_foreman"));
    if !next {
        return format!("#!/bin/sh\nexec '{}' \"$@\"\n", bin.display());
    }
    let next = bin.with_file_name("examples").join("foreman-next");
    assert!(
        next.exists(),
        "找不到 {}；先編：cargo build --locked -p foreman --example foreman-next",
        next.display()
    );
    format!(
        "#!/bin/sh\nFOREMAN_NEXT=table exec '{}' \"$@\"\n",
        next.display()
    )
}

/// 紀錄裡印完整的那個網址（後面有換行）；還沒印、只印到一半回空的。
fn whole_url(log: &str) -> Option<&str> {
    let rest = log.split_once("網頁：http")?.1;
    let end = rest.find('\n')?;
    let from = log.len() - rest.len() - "http".len();
    Some(&log[from..from + "http".len() + end])
}

fn titles(db: &Path) -> Vec<String> {
    let c = Connection::open_with_flags(db, OpenFlags::SQLITE_OPEN_READ_ONLY).unwrap();
    let mut q = c.prepare("SELECT title FROM jobs ORDER BY id").unwrap();
    let rows = q.query_map([], |r| r.get(0)).unwrap();
    rows.collect::<Result<_, _>>().unwrap()
}

fn schema(db: &Path) -> i64 {
    let c = Connection::open_with_flags(db, OpenFlags::SQLITE_OPEN_READ_ONLY).unwrap();
    c.pragma_query_value(None, "user_version", |r| r.get(0))
        .unwrap()
}

/// README〈備份與還原〉那一節。
fn readme() -> String {
    let readme = std::fs::read_to_string(web_common::repo().join("README.md")).unwrap();
    web_common::section(&readme, "## 備份與還原")
}

/// README 那段唯一一個 `bash <<'RESTORE'` 區塊的原文；那段沒有區塊是 `None`。
fn find_block(heading: &str) -> Option<String> {
    let part = web_common::section(&readme(), &format!("### {heading}"));
    let mut found = part
        .split("```\n")
        .filter(|b| b.starts_with("bash <<'RESTORE'\n"));
    let text = found.next()?;
    assert!(found.next().is_none(), "〈{heading}〉有兩個區塊");
    assert!(text.ends_with("\nRESTORE\n"), "{text}");
    Some(text.to_string())
}

fn block(heading: &str) -> String {
    find_block(heading).unwrap_or_else(|| panic!("〈{heading}〉沒有區塊"))
}

const PUT_BACK: &str = "放回還沒推的改動";

/// README〈放回還沒推的改動〉那一節。
fn put_back_part() -> String {
    web_common::section(&readme(), &format!("### {PUT_BACK}"))
}

/// 那一節裡含 `has` 的那一塊指令。
fn put_back_paste(has: &str) -> String {
    let part = put_back_part();
    let mut found = part.split("```\n").skip(1).step_by(2);
    let text = found.find(|b| b.contains(has));
    text.unwrap_or_else(|| panic!("沒有含「{has}」的區塊"))
        .to_string()
}

/// 每一段數字換成 `N`。
fn no_numbers(text: &str) -> String {
    let mut out = String::new();
    for c in text.chars() {
        if !c.is_ascii_digit() {
            out.push(c);
        } else if !out.ends_with('N') {
            out.push('N');
        }
    }
    out
}

/// README 最上面那張表「整顆硬碟壞掉」那列要做的段名，照順序。
fn lost_disk_steps() -> Vec<String> {
    let text = readme();
    let row = (text.lines())
        .find(|l| l.starts_with("| 整顆硬碟壞掉"))
        .unwrap();
    let names = row.split('〈').skip(1);
    names
        .map(|n| n.split_once('〉').unwrap().0.to_string())
        .collect()
}

/// 底下每個檔的（相對路徑, 內容, 能不能執行）。
fn files(root: &Path) -> Vec<(PathBuf, String, bool)> {
    let mut out = Vec::new();
    let mut dirs = vec![root.to_path_buf()];
    while let Some(dir) = dirs.pop() {
        for e in std::fs::read_dir(dir).unwrap() {
            let path = e.unwrap().path();
            if path.is_dir() {
                dirs.push(path);
                continue;
            }
            let run = path.metadata().unwrap().permissions().mode() & 0o100 != 0;
            let name = path.strip_prefix(root).unwrap().to_path_buf();
            out.push((name, std::fs::read_to_string(&path).unwrap(), run));
        }
    }
    out.sort();
    out
}

#[test]
fn exit_codes_say_whether_to_try_again() {
    let s = Site::new("codes");
    s.new_job("一", false);
    let to = s.backups.to_str().unwrap();
    let far = s.dir.join("沒接上/ivan/foreman-backups");
    let far = far.to_str().unwrap();
    let bin = s.bin();
    let bin = bin.to_str().unwrap();
    let run = |args: &[&str], env: &[(&str, &str)]| {
        let mut c = s.env(Command::new(s.bin()));
        c.arg("backup").args(args).envs(env.iter().copied());
        read(c)
    };
    for (args, env, code, says) in [
        (
            &["--to"][..],
            &[][..],
            exit::BAD_INPUT,
            "--to 後面要接一個值",
        ),
        (&[], &[], exit::BAD_INPUT, "要給 --to"),
        (&["--to", "backups"], &[], exit::BAD_INPUT, "完整路徑"),
        (
            &["--to", to, "--every", "1"],
            &[],
            exit::BAD_INPUT,
            "不認得的參數",
        ),
        (
            &["--to", to, "--keep", bin, "--keep", "/別處/foreman"],
            &[],
            exit::BAD_INPUT,
            "同名",
        ),
        (
            &["--to", to, "--db", "/沒有/foreman.db"],
            &[],
            exit::BAD_INPUT,
            "資料檔不在",
        ),
        (&["--to", far], &[], exit::TRY_AGAIN, "上一層不在"),
        // 到時間就不等了：拿掉等待上限的話這列會做完、回 0。
        (
            &["--to", to],
            &[("FOREMAN_TEST_BACKUP_WAIT_MS", "0")],
            exit::TRY_AGAIN,
            "還沒好",
        ),
        // 工作裡的 AI 不收，什麼都不寫。
        (
            &["--to", to],
            &[("FOREMAN_TEST_AS", "job")],
            exit::BAD_INPUT,
            "不收：這是工作裡的 AI",
        ),
    ] {
        let out = run(args, env);
        assert_eq!(out.code, Some(i32::from(code)), "{args:?}：{}", out.all);
        assert!(out.all.contains(says), "{args:?}：{}", out.all);
        let good = std::fs::read_dir(&s.backups)
            .into_iter()
            .flatten()
            .flatten();
        let good = good.filter(|e| !e.file_name().to_string_lossy().starts_with(".tmp-"));
        assert_eq!(good.count(), 0, "{args:?}");
    }
    let s2 = Site::new("codes-job");
    s2.new_job("一", false);
    let mut c = s2.env(Command::new(s2.bin()));
    c.args(["backup", "--to"])
        .arg(&s2.backups)
        .env("FOREMAN_TEST_AS", "job");
    assert_eq!(read(c).code, Some(2));
    assert!(!s2.backups.exists(), "工作裡的 AI 下的還是建了資料夾");
    // 編輯器裡的 AI 收（換新版由它下）。
    let out = run(&["--to", to], &[("FOREMAN_TEST_AS", "editor")]).ok();
    assert!(out.last().starts_with("備份好了："), "{}", out.all);
    assert!(out.last().ends_with("1 件工作）"), "{}", out.all);
}

/// `backup put-back` 的四種結束碼；真的放回什麼在 `tests/backup_put_back.rs`。
#[test]
fn put_back_exit_codes_say_what_to_do() {
    let s = Site::new("put-back-codes");
    s.new_job("一", false);
    let run = |args: &[&str], who: Option<&str>| {
        let mut c = s.env(Command::new(s.bin()));
        c.args(["backup", "put-back"]).args(args);
        c.envs(who.map(|w| ("FOREMAN_TEST_AS", w)));
        read(c)
    };
    let mut c = s.env(Command::new(s.bin()));
    c.args(["backup", "--to"]).arg(&s.backups);
    read(c).ok();
    let made = std::fs::read_dir(&s.backups).unwrap().next().unwrap();
    let made = made.unwrap().path();
    let from = made.to_str().unwrap();
    let check = |args: &[&str], who, code: u8, says: &str| {
        let out = run(args, who);
        assert_eq!(out.code, Some(i32::from(code)), "{args:?}：{}", out.all);
        assert!(out.all.contains(says), "{args:?}：{}", out.all);
    };
    check(&[], None, exit::BAD_INPUT, "要給 --from");
    check(&["--from"], None, exit::BAD_INPUT, "--from 後面要接一個值");
    check(&["--to", from], None, exit::BAD_INPUT, "不認得的參數");
    let twice = ["--from", from, "--from", from];
    check(&twice, None, exit::BAD_INPUT, "給了兩次");
    let nowhere = ["--from", from, "--db", "/沒有/foreman.db"];
    check(&nowhere, None, exit::BAD_INPUT, "資料檔不在");
    let ai = Some("job");
    check(&["--from", from], ai, exit::BAD_INPUT, "這是工作裡的 AI");
    check(&["--from", from], None, exit::OK, "放回 0 件");

    let lock = foreman::store::writer::Writer::open(&s.db, Box::new(|| 0)).unwrap();
    check(&["--from", from], None, exit::BUSY, "控制程式還開著");
    drop(lock);

    // 這件備份時有程式碼、卻沒留到。
    let note = made.join("backup.json");
    let text = std::fs::read_to_string(&note).unwrap();
    std::fs::write(&note, text.replace("\"repos\": []", "\"repos\": [\"j1\"]")).unwrap();
    let why = "第 1 件放不回來，要收掉：這份備份沒留到它";
    check(&["--from", from], None, exit::NOT_DONE, why);

    // 收掉的那行，照 README 寫的換上編號與版本就收得掉。
    let line = put_back_paste("foreman job drop");
    let (id, seen) = s.find("一");
    let mine = line.replace(" 16 ", &format!(" {id} "));
    let mine = mine.replace(" 34 ", &format!(" {seen} "));
    assert!(!mine.contains("16") && !mine.contains("34"), "{mine}");
    let bin = s.bin();
    let out = s.paste(&mine, bin.parent().unwrap()).ok();
    assert!(out.all.contains("放棄了工作 1"), "{}", out.all);
}

/// README〈放回還沒推的改動〉引用指令印的字：指令那頭改了字，這裡就紅。比的是原始碼（去掉註解行）：
/// 每種情況真的印哪句在 `tests/backup_put_back.rs`，最後那行合計在 `a_lost_disk_comes_back_by_following_the_table`。
#[test]
fn the_readme_quotes_what_put_back_prints() {
    let part = put_back_part();
    let mut code = String::new();
    for file in ["backup_put_back.rs", "cmd_backup.rs"] {
        let at = web_common::repo().join("crates/foreman/src").join(file);
        let text = std::fs::read_to_string(at).unwrap();
        let lines = text.lines().filter(|l| !l.trim_start().starts_with("//"));
        code.extend(lines.flat_map(|l| [l, "\n"]));
    }
    for words in [
        "放回去了",
        "不用放",
        "的資料夾還在，沒動",
        "備份時就已經結束了，不用收",
        "還要它的話，開控制程式之前先",
        "這次沒放成，修好再跑一次",
        "連不上",
        "或沒登入",
        "放不回來，要收掉",
        "收掉之前，先",
        "備份時列不出有哪些工作的程式碼",
        "進度跟這份備份不一樣",
        "不認得的參數：",
        "沒做完：",
    ] {
        assert!(part.contains(words), "README 那一節沒有「{words}」");
        assert!(code.contains(words), "指令不印「{words}」了，README 還寫著");
    }
}

/// 有還沒推的改動沒留到：一件一行寫在前面，備份照樣算做好（換新版只看結束碼）。
#[test]
fn what_was_not_kept_is_printed_first() {
    let s = Site::new("left-out");
    s.new_job("一", false);
    let mut control = s.db.clone().into_os_string();
    control.push("-repos/j1");
    std::fs::create_dir_all(control).unwrap();
    let out = s
        .foreman(&["backup", "--to", s.backups.to_str().unwrap()])
        .ok();
    let lines: Vec<&str> = out.all.lines().collect();
    assert_eq!(lines[0], "第 1 件沒留到：專案沒登記", "{}", out.all);
    assert!(
        lines.len() == 2 && lines[1].starts_with("備份好了："),
        "{}",
        out.all
    );
}

/// 資料檔壞了：先停下來 → 換回備份。備份之後開的那件在搬開的那份裡；控制程式起得來。
#[test]
fn a_broken_file_is_replaced_by_the_backup() {
    let s = Site::new("broken");
    s.new_job("一", false);
    s.new_job("二", false);
    let run = s.start();
    let backup = s.backup();
    s.new_job("備份之後", false);

    // 還開著時不換。
    s.block("換回備份", Some(&backup)).stopped("控制程式還開著");
    let mine = "foreman-aaaa1111-j1-r1.service";
    let other = "foreman-bbbb2222-j1-r1.service";
    let units = format!(
        "{mine} loaded active running /x/foreman worker {db}-runs/j1-r1\n\
         {other} loaded active running /x/foreman worker /別套/foreman.db-runs/j1-r1\n",
        db = s.db.display()
    );
    std::fs::write(s.dir.join("state/units"), units).unwrap();
    let out = s.block("先停下來", None).ok();
    assert_eq!(out.last(), "停好了");
    assert!(
        s.calls().contains(&format!("--user stop {mine}")),
        "{}",
        s.calls()
    );
    assert!(
        !s.calls().contains(&format!("--user stop {other}")),
        "停到別套的：{}",
        s.calls()
    );
    drop(run);

    // 沒填、填錯、備份檔後來被改過：都停，資料檔沒被動。
    let before = std::fs::read(&s.db).unwrap();
    s.block("換回備份", None).stopped("還沒填");
    s.block("換回備份", Some(&s.dir)).stopped("不是一份備份");
    let bad = s.dir.join("disk/改過的");
    std::fs::create_dir(&bad).unwrap();
    exec_file::copy(&backup.join("backup.json"), &bad.join("backup.json"));
    std::fs::write(bad.join("foreman.db"), "壞了").unwrap();
    s.block("換回備份", Some(&bad)).stopped("換一份備份");
    // 算指紋的指令壞掉：不能當成對得上。
    let blind = s.dir.join("blind");
    std::fs::create_dir(&blind).unwrap();
    exec_file::write(&blind.join("sha256sum"), "#!/bin/sh\nexit 1\n");
    s.block_with("換回備份", Some(&backup), &blind)
        .stopped("換一份備份");
    // 中間一步失敗（放不下）：後面搬開那幾步不做。
    let full = s.dir.join("full");
    std::fs::create_dir(&full).unwrap();
    exec_file::write(
        &full.join("install"),
        "#!/bin/sh\necho 沒空間了 >&2\nexit 1\n",
    );
    s.block_with("換回備份", Some(&backup), &full)
        .stopped("沒空間了");
    assert_eq!(std::fs::read(&s.db).unwrap(), before, "停下了卻動到資料檔");
    // 換上去之後讀到的件數跟備份記的不一樣：不說換回來了，原本的還在。
    let few = s.dir.join("disk/件數不對");
    std::fs::create_dir(&few).unwrap();
    exec_file::copy(&backup.join("foreman.db"), &few.join("foreman.db"));
    let note = std::fs::read_to_string(backup.join("backup.json")).unwrap();
    let wrong = note.replace("\"jobs\": 2,", "\"jobs\": 9,");
    assert_ne!(wrong, note);
    std::fs::write(few.join("backup.json"), wrong).unwrap();
    s.block("換回備份", Some(&few))
        .stopped("備份 9 件，現在讀到 2 件");
    let old = s.aside("before-restore-");
    assert_eq!(std::fs::read(old.join("foreman.db")).unwrap(), before);
    std::fs::rename(old.join("foreman.db"), &s.db).unwrap();
    std::fs::remove_dir_all(old).unwrap();

    let out = s.block("換回備份", Some(&backup)).ok();
    assert!(out.last().starts_with("換回來了：2 件工作"), "{}", out.all);
    assert_eq!(s.titles(), ["一", "二"]);
    let mode = std::fs::metadata(&s.db).unwrap().permissions().mode();
    assert_eq!(mode & 0o777, 0o600);
    let old = s.aside("before-restore-").join("foreman.db");
    assert_eq!(titles(&old), ["一", "二", "備份之後"]);
    s.start().stop();
    assert_eq!(s.titles(), ["一", "二"]);
    // 〈開控制程式之前〉收掉一件的那行，控制程式關著時下得了。
    let list = s.foreman(&["job", "list"]).ok().all;
    let seen = list.split("第 ").nth(1).unwrap().split(' ').next().unwrap();
    s.foreman(&[
        "job",
        "drop",
        "1",
        "--seen",
        seen,
        "--reason",
        "還原前已經合併",
    ])
    .ok();
}

/// 一個工人都沒有時，先停下來也走得完。
#[test]
fn stopping_works_with_no_workers() {
    let s = Site::new("none");
    s.new_job("一", false);
    let run = s.start();
    let out = s.block("先停下來", None).ok();
    assert_eq!(out.last(), "停好了");
    drop(run);
    // 問不到系統：停下，不當成沒有工人。
    let broken = s.dir.join("broken");
    std::fs::create_dir(&broken).unwrap();
    exec_file::write(
        &broken.join("systemctl"),
        "#!/bin/sh\n[ \"$2\" = list-units ] && { echo 連不上 >&2; exit 1; }\nexit 0\n",
    );
    s.block_with("先停下來", None, &broken).stopped("連不上");
}

/// 新版有問題，結構沒變：只換回程式與服務檔，換版之後開的工作還在。
#[test]
fn going_back_keeps_the_file_when_the_old_program_can_read_it() {
    let s = Site::new("back-same");
    s.new_job("一", false);
    std::fs::write(s.installed(), "舊的那一筆\n").unwrap();
    let backup = s.backup();
    std::fs::write(s.installed(), "新的那一筆\n").unwrap();
    let old = std::fs::read(s.bin()).unwrap();
    s.install(&s.bin(), &format!("{}# 新版\n", program(false)));
    std::fs::write(s.unit(), "[Service]\n# 新的服務檔\n").unwrap();
    s.new_job("換版之後", false);
    // 控制程式還開著、或中間一步失敗：停下，程式與服務檔都還是新的。
    let new = std::fs::read(s.bin()).unwrap();
    let run = s.start();
    s.block("退回舊版", Some(&backup)).stopped("控制程式還開著");
    run.stop();
    let full = s.dir.join("full");
    std::fs::create_dir(&full).unwrap();
    exec_file::write(
        &full.join("install"),
        "#!/bin/sh\ncase \"$*\" in *service*) echo 沒空間了 >&2; exit 1 ;; esac\nexec /usr/bin/install \"$@\"\n",
    );
    s.block_with("退回舊版", Some(&backup), &full)
        .stopped("沒空間了");
    assert_eq!(std::fs::read(s.bin()).unwrap(), new, "停下了卻換了程式");
    let installed = || std::fs::read_to_string(s.installed()).unwrap();
    assert_eq!(installed(), "新的那一筆\n", "停下了卻改了紀錄");
    assert!(!s.calls().contains("daemon-reload"), "停下了還往下做");
    let out = s.block("退回舊版", Some(&backup)).ok();
    assert!(out.last().contains("資料檔不用動"), "{}", out.all);
    assert_eq!(std::fs::read(s.bin()).unwrap(), old);
    let unit = std::fs::read_to_string(s.unit()).unwrap();
    assert!(unit.contains("舊的服務檔"), "{unit}");
    assert_eq!(installed(), "舊的那一筆\n", "裝著哪一筆沒跟著退");
    assert!(s.calls().contains("--user daemon-reload"));
    assert_eq!(s.titles(), ["一", "換版之後"]);
    s.start().stop();
}

/// 換版腳本從 `備份好了：` 那句認出備份放在哪：拿它那條 `sed` 對真的輸出跑一次。那邊的測試用假的備份，這句改了它看不出來。
#[test]
fn the_promote_script_can_read_where_the_backup_is() {
    let s = Site::new("where");
    s.new_job("一", false);
    let out = s
        .foreman(&["backup", "--to", s.backups.to_str().unwrap()])
        .ok();
    let script = std::fs::read_to_string(web_common::repo().join("scripts/stage.sh")).unwrap();
    let mut lines = script.lines().filter(|l| l.contains("備份好了："));
    let line = lines.next().expect("stage.sh 沒有認備份位置那一行");
    assert!(lines.next().is_none(), "stage.sh 有兩行認備份位置");
    let sed = line.split_once("$(").unwrap().1;
    let sed = sed.split_once(" <<<").unwrap().0;
    let mut c = Command::new("bash");
    c.args(["-c", &format!("{sed} <<<\"$1\""), "_", &out.all]);
    let found = read(c).ok();
    let made: Vec<PathBuf> = std::fs::read_dir(&s.backups)
        .unwrap()
        .map(|e| e.unwrap().path())
        .filter(|p| p.to_str().unwrap().ends_with("-manual"))
        .collect();
    assert_eq!(made, [PathBuf::from(found.all.trim())], "{}", out.all);
}

/// 新版改過結構：舊程式讀不懂，用同一份備份換回；結構是舊的、舊程式起得來。
#[test]
fn going_back_over_a_new_structure_uses_the_backup() {
    let s = Site::new("back-new");
    s.new_job("一", false);
    let old = schema(&s.db);
    let backup = s.backup();
    s.install(&s.bin(), &program(true));
    std::fs::write(s.installed(), "新的那一筆\n").unwrap();
    // 新程式看一眼就升上去了。
    s.foreman(&["job", "list"]).ok();
    assert_eq!(schema(&s.db), old + 1);
    s.new_job("換版之後", false);

    // 備份裡沒有舊程式：停下，新程式還在。
    let bare = s.dir.join("disk/沒有程式");
    std::fs::create_dir(&bare).unwrap();
    s.block("退回舊版", Some(&bare)).stopped("沒有舊程式");
    assert!(
        std::fs::read_to_string(s.bin())
            .unwrap()
            .contains("foreman-next")
    );

    let out = s.block("退回舊版", Some(&backup)).ok();
    assert!(out.last().contains("接著做〈換回備份〉"), "{}", out.all);
    // 放回舊程式之後再查「用哪一份」答案會變：最後一句要帶著這一份的位置。
    let same = format!("用同一份備份 {} ", backup.display());
    assert!(out.last().contains(&same), "{}", out.all);
    assert_eq!(s.titles(), ["一", "換版之後"], "還沒說要換就動了資料檔");
    // 這份備份沒記當時裝的是哪一筆（舊的備份都沒有）：刪掉，不留已經不對的。
    assert!(!s.installed().exists(), "退回舊版後還寫著新的那一筆");
    s.block("換回備份", Some(&backup)).ok();
    assert_eq!(schema(&s.db), old);
    assert_eq!(s.titles(), ["一"]);
    s.start().stop();
    assert_eq!(schema(&s.db), old);
}

/// 舊程式放回去了、資料檔看不成：停下，並說重做這段時照樣用這一份（放回舊程式之後再查，印的會是再往前一版）。
#[test]
fn going_back_with_an_unreadable_file_names_the_backup_again() {
    let s = Site::new("back-unread");
    s.new_job("一", false);
    let backup = s.backup();
    std::fs::remove_file(&s.db).unwrap();
    let out = s.block("退回舊版", Some(&backup));
    let same = format!("BACKUP= 照樣填 {} ", backup.display());
    assert!(out.all.contains(&same), "{}", out.all);
    out.stopped("資料檔看不成");
}

/// 結構還沒升、換回的程式不見了：停在一開始，沒有哪一步用新程式把資料檔升上去。
#[test]
fn going_back_never_upgrades_the_file_on_the_way() {
    let s = Site::new("back-stop");
    s.new_job("一", false);
    let old = schema(&s.db);
    let backup = s.backup();
    s.install(&s.bin(), &program(true));
    std::fs::remove_file(backup.join("program/foreman")).unwrap();
    s.block("退回舊版", Some(&backup)).stopped("沒有舊程式");
    assert_eq!(schema(&s.db), old, "停下之前被新程式升上去了");
}

/// 控制程式開著時檔被刪：只刪主檔、三個檔都刪、整個資料夾刪掉，救回來的都跟刪之前一樣多（最新的那幾件只在寫入日誌裡）。
/// 抄的時候控制程式是暫停的（假的 `cat` 記下它那時的狀態）；停的時候不先做完手上那一輪（那一輪寫的只進得了被刪的檔）：
/// 平常停下會印「共巡 N 輪」，馬上停的不印。
#[test]
fn a_deleted_file_is_saved_from_the_running_program() {
    for (test, gone) in [
        ("deleted-main", &["foreman.db"][..]),
        (
            "deleted-all",
            &["foreman.db", "foreman.db-wal", "foreman.db-shm"][..],
        ),
        ("deleted-dir", &[][..]),
    ] {
        let s = Site::new(test);
        s.new_job("一", false);
        let run = s.start();
        for i in 0..5 {
            s.new_job(&format!("開著時 {i}"), false);
        }
        let want = s.titles();
        assert_eq!(want.len(), 6);
        for name in gone {
            std::fs::remove_file(s.db.with_file_name(name)).unwrap();
        }
        if gone.is_empty() {
            std::fs::remove_dir_all(s.db.parent().unwrap()).unwrap();
        }
        let watch = s.dir.join("watch");
        std::fs::create_dir(&watch).unwrap();
        exec_file::write(
            &watch.join("cat"),
            "#!/bin/sh\ngrep ^State: \"/proc/$(/bin/cat \"$STATE/pid\")/status\" >> \"$STATE/while-copying\"\nexec /bin/cat \"$@\"\n",
        );
        let out = s.block_with("救回被刪的檔", None, &watch).ok();
        let states = std::fs::read_to_string(s.dir.join("state/while-copying")).unwrap();
        let copying: Vec<&str> = states.lines().filter(|l| l.contains("stopped")).collect();
        assert!(copying.len() >= 2, "{test}：抄的時候沒暫停：{states}");
        let log = std::fs::read_to_string(s.dir.join("state/run.log")).unwrap();
        assert!(!log.contains("共巡"), "{test}：停之前又做了一輪：{log}");
        let saved = PathBuf::from(out.last().rsplit('：').next().unwrap());
        s.block("先停下來", None).ok();
        s.block("換回備份", Some(&saved)).ok();
        drop(run);
        assert_eq!(s.titles(), want, "{test}");
        s.start().stop();
        assert_eq!(s.titles(), want, "{test}");
    }
}

/// 下了暫停、作業系統還沒停好時先等：假的 `grep` 前三次說還在跑，之後才問真的；抄檔（假的 `cat`）要排在第四次以後。
/// 問幾次不寫死：電腦忙時真的那支會晚一點才停好，多問幾次是對的。這半的 `sleep` 真的睡，不然 100 次一瞬間就問完、直接放棄。
/// 一直沒停住就不抄，控制程式照跑。拿掉 README 那段等的迴圈，兩半都會紅。
#[test]
fn the_rescue_waits_until_the_program_has_really_stopped() {
    let s = Site::new("rescue-wait");
    s.new_job("一", false);
    let run = s.start();
    std::fs::remove_file(&s.db).unwrap();
    let fakes = |name: &str, running: &str, sleep: &str| {
        let dir = s.dir.join(name);
        std::fs::create_dir(&dir).unwrap();
        exec_file::write(
            &dir.join("grep"),
            &format!(
                "#!/bin/sh\n[ \"$1 $2\" = \"-hs ^State:\" ] || exec /bin/grep \"$@\"\n\
                 echo asked >> \"$STATE/{name}\"\n\
                 if [ \"$(/bin/grep -c asked \"$STATE/{name}\")\" {running} ]; then echo 'State: S (sleeping)'; else exec /bin/grep \"$@\"; fi\n"
            ),
        );
        exec_file::write(&dir.join("sleep"), &format!("#!/bin/sh\n{sleep}\n"));
        exec_file::write(
            &dir.join("cat"),
            &format!(
                "#!/bin/sh\ncase $1 in /proc/*) echo copied >> \"$STATE/{name}\" ;; esac\nexec /bin/cat \"$@\"\n"
            ),
        );
        dir
    };
    let log = |name: &str| std::fs::read_to_string(s.dir.join("state").join(name)).unwrap();

    let never = fakes("never", "-gt 0", "exit 0");
    s.block_with("救回被刪的檔", None, &never)
        .stopped("還沒停住");
    assert_eq!(log("never"), "asked\n".repeat(100));
    let state = || std::fs::read_to_string(format!("/proc/{}/status", run.0.id())).unwrap();
    wait_until_or(LIMIT, "它繼續跑", || !state().contains("(stopped)"), state);

    // 什麼都沒抄：空的才刪得掉。不刪的話，同一秒內再貼一次會撞名。
    std::fs::remove_dir(s.aside("rescued-")).unwrap();

    let late = fakes("late", "-le 3", "exec /bin/sleep \"$@\"");
    s.block_with("救回被刪的檔", None, &late).ok();
    let late = log("late");
    let asked = late.matches("asked\n").count();
    assert!(asked >= 4, "還沒停好就抄：{late}");
    assert_eq!(late, "asked\n".repeat(asked) + "copied\ncopied\n");
    drop(run);
}

/// 救不了的兩種：控制程式沒開；它手上沒有那兩個檔。後一種它要照跑，不能被停掉或停在暫停。
#[test]
fn a_failed_rescue_leaves_the_program_running() {
    let s = Site::new("rescue-stop");
    s.new_job("一", false);
    s.block("救回被刪的檔", None).stopped("控制程式沒開著");
    let other = Running(Command::new("sleep").arg("600").spawn().unwrap());
    let pid = other.0.id();
    std::fs::write(s.dir.join("state/pid"), pid.to_string()).unwrap();
    s.block("救回被刪的檔", None).stopped("不是剛好一份");
    assert!(!s.calls().contains("--user stop foreman"), "{}", s.calls());
    let state = || std::fs::read_to_string(format!("/proc/{pid}/status")).unwrap();
    wait_until_or(LIMIT, "它繼續跑", || state().contains("(sleeping)"), state);
}

/// 救出來、也做好備份之後，控制程式在暫停期間自己不見了：照樣印出要用哪一份，用它換得回來。
#[test]
fn a_program_that_dies_while_paused_still_gives_the_saved_copy() {
    let s = Site::new("rescue-dies");
    s.new_job("一", false);
    let run = s.start();
    s.new_job("二", false);
    std::fs::remove_file(&s.db).unwrap();
    let pid = run.0.id();
    let real = format!("'{}' \"$@\"", env!("CARGO_BIN_EXE_foreman"));
    // 收屍的是另一條執行緒：不收的話那個編號還在，砍它不會失敗，演不出「不見了」。
    let reap = std::thread::spawn(move || {
        let mut run = run;
        run.0.wait().unwrap()
    });
    s.install(
        &s.bin(),
        &format!(
            "#!/bin/sh\n[ \"$1\" = backup ] || exec {real}\n{real} || exit $?\n\
             kill -KILL {pid}; while [ -d /proc/{pid} ]; do sleep 0.02; done\n"
        ),
    );
    let out = s.block("救回被刪的檔", None).ok();
    reap.join().unwrap();
    let saved = PathBuf::from(out.last().rsplit('：').next().unwrap());
    s.install(&s.bin(), &program(false));
    s.block("換回備份", Some(&saved)).ok();
    assert_eq!(s.titles(), ["一", "二"]);
}

/// 放資料檔的資料夾整個不在、控制程式也沒開：用備份換得回來。
#[test]
fn a_missing_folder_is_made_again() {
    let s = Site::new("no-folder");
    s.new_job("一", false);
    let backup = s.backup();
    std::fs::remove_dir_all(s.db.parent().unwrap()).unwrap();
    s.block("救回被刪的檔", None).stopped("控制程式沒開著");
    s.block("先停下來", None).ok();
    s.block("換回備份", Some(&backup)).ok();
    assert_eq!(s.titles(), ["一"]);
}

/// 整顆硬碟壞掉：只剩備份。照 README 那列的順序做完，設定檔跟壞掉之前一樣，同一件工作派得出下一格 AI，
/// 也不會把它的對話編號當成別件的搬開。另外兩件改程式的（一件停在關卡、一件 AI 正在做）從備份那時的樣子接著做完，
/// 還沒推的提交與還沒存成提交的檔都在；中途從〈換回備份〉重做一次也一樣。
#[test]
fn a_lost_disk_comes_back_by_following_the_table() {
    let s = Site::new("lost");
    let config = s.config();
    let units = config.join("systemd/user");
    let guard = config.join("foreman/guard.toml");
    for dir in [config.join("foreman"), units.join("foreman.service.d")] {
        std::fs::create_dir(dir).unwrap();
    }
    std::fs::write(&guard, "format = 1\n").unwrap();
    exec_file::write(&config.join("foreman/batch-tell"), "#!/bin/sh\n");
    std::fs::write(units.join("foreman-batch.timer"), "[Timer]\n").unwrap();
    std::fs::write(
        units.join("foreman.service.d/path.conf"),
        "[Service]\n# 補充\n",
    )
    .unwrap();
    s.new_job("有對話的", true);
    let did = |step: &str| s.dir.join(format!("state/did-{step}"));
    let log = || std::fs::read_to_string(s.dir.join("state/run.log")).unwrap();
    let run = s.start();
    wait_until_or(LIMIT, "第一格 AI 做完", || did("a").exists(), log);
    let waiting = || s.foreman(&["job", "list"]).all;
    wait_until_or(LIMIT, "停在核准", || waiting().contains("核准"), waiting);
    remember(&runs_dir(&s.db), 1, "寫", "session-1").unwrap();
    s.register_demo();
    s.open_two_code_jobs();
    let (held, busy) = (s.find("停著的").0, s.find("在做的").0);
    let ai = |id: i64| work_dir(&s.db).join(format!("j{id}"));
    let half = ai(busy).join("half.txt");
    let wrote = || std::fs::read_to_string(&half).is_ok_and(|t| t == "半\n");
    let at_gate = || s.line("停著的").contains("核准");
    wait_until_or(LIMIT, "停著的停在核准", at_gate, || {
        log() + &waiting()
    });
    wait_until_or(LIMIT, "在做的寫了一半", wrote, || log() + &waiting());
    let unpushed = git(&s.control(held), &["rev-parse", "HEAD"]);
    let backup = s.backup();
    run.stop();
    s.stop_workers();
    let before = files(&config);
    assert_eq!(before.len(), 5, "{before:?}");

    for gone in ["home/.local", "home/.config"] {
        std::fs::remove_dir_all(s.dir.join(gone)).unwrap();
    }
    // 〈裝回服務〉等 5 秒那行不真的等。只給這一段：別段的 `sleep` 要真的睡。
    let quick = s.dir.join("quick");
    std::fs::create_dir(&quick).unwrap();
    exec_file::write(&quick.join("sleep"), "#!/bin/sh\nexit 0\n");
    let install = || s.block_with("裝回服務", None, &quick);
    install().stopped("停下：沒有服務檔");

    let mut steps = lost_disk_steps();
    // 服務一裝回就開始做事，所以排最後；沒有區塊、要人自己做的只有兩段。
    let by_hand = ["換新硬碟之後先裝好", "開控制程式之前"];
    let want = [
        by_hand[0],
        "換回備份",
        "放回對話編號",
        "放回設定檔",
        by_hand[1],
        PUT_BACK,
        "裝回服務",
    ];
    assert_eq!(steps, want);
    steps.pop();
    let total = "放回還沒推的改動：放回 2 件、不用放 0 件、放不回來 0 件、這次沒放成 0 件";
    let put_back = || {
        let out = s.block(PUT_BACK, Some(&backup)).ok();
        assert_eq!(out.last(), total, "{}", out.all);
        assert_eq!(out.all.matches("件放回去了").count(), 2, "{}", out.all);
        let one = std::fs::read_to_string(ai(held).join("held.txt")).unwrap();
        assert_eq!((one.as_str(), wrote()), ("一\n", true));
        assert_eq!(git(&s.control(held), &["rev-parse", "HEAD"]), unpushed);
    };
    for step in &steps {
        if step == "放回對話編號" {
            // 太早貼：說修好再跑，什麼都沒放；之後照順序貼仍然放得回來。
            let out = s.block(PUT_BACK, Some(&backup));
            assert_eq!(out.code, Some(i32::from(exit::NOT_DONE)), "{}", out.all);
            let again = out.all.matches("件這次沒放成，修好再跑一次：").count();
            assert_eq!(again, 2, "{}", out.all);
            for id in [held, busy] {
                assert!(!s.control(id).exists() && !ai(id).exists(), "第 {id} 件");
            }
        }
        if step == PUT_BACK {
            s.block(step, None).stopped("還沒填");
            put_back();
            continue;
        }
        match find_block(step) {
            Some(text) => {
                let backup = text.contains("\nBACKUP=\n").then_some(backup.as_path());
                s.block(step, backup).ok();
            }
            None => assert!(by_hand.contains(&step.as_str()), "〈{step}〉沒有區塊可貼"),
        }
    }
    assert!(work_dir(&s.db).join("j1.owner").exists());
    assert_eq!(files(&config), before, "設定檔跟壞掉之前不一樣");
    let part = put_back_part();
    let said = part
        .split('`')
        .find(|t| t.starts_with("放回還沒推的改動："));
    let said = said.expect("README 沒寫最後一行長怎樣");
    assert_eq!(no_numbers(said), no_numbers(total));

    // 從〈換回備份〉重做：控制程式開著時不搬；關著時搬開，之後多記的對話編號不會留下來。
    let aside = put_back_paste(".before-$(date");
    let aside = |fakes: &Path| s.paste(&aside, fakes);
    let fake = s.dir.join("fake");
    remember(&runs_dir(&s.db), held, "多的", "session-2").unwrap();
    let on = Running(Command::new("sleep").arg("600").spawn().unwrap());
    std::fs::write(s.dir.join("state/pid"), on.0.id().to_string()).unwrap();
    let out = aside(&fake).stopped("停下：控制程式還開著").all;
    assert!(s.control(held).exists(), "{out}");
    on.kill();
    // 第一個就搬不動：停在那裡，後面的不搬。
    let stuck = s.dir.join("stuck");
    std::fs::create_dir(&stuck).unwrap();
    let mv = "#!/bin/sh\ncase \"$*\" in *-repos*) echo 搬不動 >&2; exit 1 ;; esac\nexec /bin/mv \"$@\"\n";
    exec_file::write(&stuck.join("mv"), mv);
    aside(&stuck).stopped("搬不動");
    assert!(
        ai(held).exists() && runs_dir(&s.db).exists(),
        "停下了還往下搬"
    );
    let out = aside(&fake).ok();
    assert_eq!(out.last(), "搬開了");
    let out = out.all;
    let left = [s.control(held), ai(held), runs_dir(&s.db)];
    assert!(left.iter().all(|d| !d.exists()), "{out}");
    // 〈換回備份〉搬開舊資料檔的資料夾用秒取名，同一秒貼兩次會撞名。
    std::thread::sleep(Duration::from_millis(1100));
    s.block("換回備份", Some(&backup)).ok();
    s.block("放回對話編號", Some(&backup)).ok();
    put_back();
    let talks = read_talks(&runs_dir(&s.db), held).unwrap();
    assert!(
        !talks.contains_key("多的"),
        "重做後還留著之後的對話：{talks:?}"
    );

    // 已經在的不蓋，說是哪個；再貼一次結果一樣。
    std::fs::write(&guard, "format = 1\n# 新硬碟上先寫的\n").unwrap();
    let mine = files(&config);
    for _ in 0..2 {
        let out = s.block("放回設定檔", Some(&backup)).ok();
        let kept = format!("已經有了、內容不一樣，沒動：{}", guard.display());
        assert_eq!(out.all, format!("{kept}\n設定檔放好了\n"));
        assert_eq!(files(&config), mine);
    }
    s.block("放回設定檔", None).stopped("停下：BACKUP=");
    s.block("放回設定檔", Some(&s.dir)).stopped("裡沒有設定檔");

    // 沒起來的三種都要說：重起自己就失敗、沒開著、開著但一直在重起。
    let bad = "停下：控制程式沒起來";
    let state = |name: &str| s.dir.join("state").join(name);
    std::fs::write(state("restart-fails"), "").unwrap();
    assert!(install().stopped(bad).all.contains("最近的紀錄"));
    std::fs::remove_file(state("restart-fails")).unwrap();
    // 紀錄印不出來也要說停下。
    exec_file::write(&s.dir.join("fake/journalctl"), "#!/bin/sh\nexit 1\n");
    install().stopped(bad);
    let run = s.start();
    std::fs::write(state("restarts"), "2\n").unwrap();
    install().stopped(bad);
    let timer = "--user enable --now foreman-batch.timer";
    assert!(!s.calls().contains(timer), "沒起來卻打開了大檢查");
    std::fs::remove_file(state("restarts")).unwrap();
    let out = install().ok();
    assert_eq!(out.last(), "控制程式開起來了，開機會自己起");
    for call in ["--user daemon-reload", "--user enable foreman\n", timer] {
        assert!(s.calls().contains(call), "{call}：{}", s.calls());
    }
    // 沒有大檢查的定時：不碰，照樣算好。
    std::fs::remove_file(units.join("foreman-batch.timer")).unwrap();
    std::fs::remove_file(state("calls")).unwrap();
    install().ok();
    assert!(!s.calls().contains("foreman-batch"), "{}", s.calls());

    s.approve("有對話的");
    s.approve("停著的");
    wait_until_or(LIMIT, "第二格 AI 做完", || did("b").exists(), log);
    for title in ["有對話的", "停著的", "在做的"] {
        let done = || s.line(title).contains("走完了");
        wait_until_or(LIMIT, title, done, || log() + &waiting());
    }
    run.stop();
    // 備份時還沒推的提交在分支上；`half.txt` 兩行都在，所以第一行是放回來的（重派那次只加第二行）。
    let show = |id: i64, file: &str| git(&s.control(id), &["show", &format!("HEAD:{file}")]);
    git(
        &s.control(held),
        &["merge-base", "--is-ancestor", &unpushed, "HEAD"],
    );
    assert_eq!(show(held, "held.txt"), "一\n二");
    assert_eq!(show(busy, "half.txt"), "半\n完");
    let talks = read_talks(&runs_dir(&s.db), 1).unwrap();
    assert_eq!(
        talks.get("寫").map(String::as_str),
        Some("session-1"),
        "對話編號不在 {} 了",
        talks_path(&runs_dir(&s.db), 1).display()
    );
}

/// 每天自動那份接在真的控制程式上：開起來就有一份、重開不再多；位置不在時首頁有提醒、工作照走，好了重開就收掉；
/// 沒設定也提醒。跨過半夜的那一刻重開可能多一份，所以份數寫「不超過」。
#[test]
fn the_running_program_backs_up_every_day() {
    let s = Site::new("daily");
    s.new_job("一", false);
    let to = s.backups.to_str().unwrap();
    let log = || std::fs::read_to_string(s.dir.join("state/run.log")).unwrap();
    std::fs::create_dir(s.config().join("foreman")).unwrap();
    std::fs::write(s.config().join("foreman/guard.toml"), "format = 1\n").unwrap();
    let run = s.start_with(&["--backups", to]);
    wait_until_or(
        LIMIT,
        "今天那份",
        || log().contains("每天的備份做好了："),
        log,
    );
    assert_eq!((s.dailies(), s.alerts().len()), (1, 0));
    run.stop();
    let made = std::fs::read_dir(&s.backups).unwrap().next().unwrap();
    let settings = made.unwrap().path().join("settings");
    assert!(settings.join("foreman/guard.toml").exists(), "沒帶設定檔");
    let before = foreman::taipei::date(foreman::cmd_job::now());
    let run = s.start_with(&["--backups", to]);
    s.new_job("二", false);
    let list = || s.foreman(&["job", "list"]).all;
    wait_until_or(LIMIT, "第二件看得到", || list().contains("二"), list);
    if foreman::taipei::date(foreman::cmd_job::now()) == before {
        assert_eq!(s.dailies(), 1, "同一天又做了一份：{}", log());
    }
    run.stop();

    // 硬碟沒接上：提醒亮著、工作照走。
    let (disk, away) = (s.dir.join("disk"), s.dir.join("拔掉"));
    std::fs::rename(&disk, &away).unwrap();
    // 今天的已經有了也沒關係：列不到就當沒有。
    let run = s.start_with(&["--backups", to]);
    let has = |words: &str| s.alerts().iter().any(|a| a.contains(words));
    wait_until_or(LIMIT, "提醒", || has("上一層不在"), log);
    s.new_job("做得動", true);
    let did = s.dir.join("state/did-a");
    wait_until_or(LIMIT, "第一格 AI 做完", || did.exists(), log);
    run.stop();
    std::fs::rename(&away, &disk).unwrap();
    let run = s.start_with(&["--backups", to]);
    wait_until_or(LIMIT, "提醒收掉", || s.alerts().is_empty(), log);
    run.stop();

    let run = s.start();
    wait_until_or(LIMIT, "沒設定的提醒", || has("沒設定備份放哪"), log);
    run.stop();
}

/// 資料檔出事時頁頂寫什麼：只壞首頁不讀的那一塊、壞的剛好是放提醒的那張表（寫不進去），系統提醒都寫先不要關；
/// 整個不見，首頁那包回 503、帶原因。
#[test]
fn a_damaged_file_says_do_not_close_the_program() {
    for (short, table) in [("bad-1", "account_usage"), ("bad-2", "alerts")] {
        let s = Site::new(short);
        s.new_job("一", false);
        let page: i64 = Connection::open(&s.db)
            .unwrap()
            .query_row(
                "SELECT rootpage FROM sqlite_master WHERE name = ?1",
                [table],
                |r| r.get(0),
            )
            .unwrap();
        let page = usize::try_from(page).unwrap();
        let mut bytes = std::fs::read(&s.db).unwrap();
        bytes[(page - 1) * 4096..page * 4096].fill(0xA5);
        std::fs::write(&s.db, bytes).unwrap();
        let log = || std::fs::read_to_string(s.dir.join("state/run.log")).unwrap();
        let run = s.start_with(&["--backups", s.backups.to_str().unwrap()]);
        let unwritten = || log().contains("頁頂提醒寫不進資料檔");
        let said = || log().contains("先不要關控制程式") && unwritten() == (table == "alerts");
        wait_until_or(LIMIT, "備份沒做成那行，與寫不寫得進提醒", said, log);
        let code = s.home().0;
        assert_eq!(code, 200, "首頁開始讀 {table} 了：換一張它不讀的來壞");
        let alerts = s.alerts();
        assert_eq!(alerts.len(), 1, "{table}：{alerts:?}");
        assert!(
            alerts[0].contains("先不要關控制程式"),
            "{table}：{alerts:?}"
        );
        run.stop();
    }
    let s = Site::new("daily-gone");
    s.new_job("一", false);
    let _run = s.start();
    std::fs::remove_file(&s.db).unwrap();
    let (code, body) = s.home();
    assert_eq!(code, 503, "{body}");
    assert!(
        body["raw"].as_str().unwrap().contains("資料檔不在"),
        "{body}"
    );
}
