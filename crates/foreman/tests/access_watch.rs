//! 多了使用者沒認過的登入鑰匙、開機自動執行時首頁看得到；認得哪些只有使用者本人在終端機記得了。
//!
//! 邊界：真的資料檔、暫存的登入名單、假的 `crontab`（一支小腳本）；鑰匙、名字與路徑都是編的，不讀這台真的。
//! 1. 看一次的結果、什麼時候開與收：直接給 `TimerWatch` 時間，不起控制程式。
//! 2. 真的 `foreman access accept`：用系統的 `script` 開一個終端機，`HOME` 換成暫存資料夾。
//! 3. 真的 `foreman run`：資料檔在預設位置才看。
//!
//! 保護不到：sshd、cron 真的怎麼讀那幾個檔；名單被工作裡的 AI 改（`guard_files`、`guard_prints`）；
//! 畫面放不放得下（人看截圖）。
#![allow(clippy::unwrap_used, clippy::expect_used)]

mod store_common;
mod worker_common;

use foreman::access::{ABOUT, Crontab, known_path, looker, shown};
use foreman::store::read::Reader;
use foreman::store::writer::Writer;
use foreman::store::{ALERT_ACCESS, AlertWrite};
use foreman::timer_watch::{GRACE, LOOK, STUCK, TimerWatch};
use std::io::{Read, Write};
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};
use store_common::{NO_CRONTAB, NOW, path_with_crontab, ticking_clock};
use worker_common::{Running, wait_until, wait_until_or};

const LIMIT: Duration = Duration::from_secs(60);
const ALICE: &str = "ssh-ed25519 AAAAalice alice@desktop";
const BOB: &str = "ssh-ed25519 AAAAbob bob@laptop";

struct Rig {
    dir: PathBuf,
    db: PathBuf,
    path: String,
    w: Writer,
    s: TimerWatch,
    at: Instant,
}

impl Rig {
    /// 家目錄是 `home/`；一把鑰匙都沒有，也沒有 crontab。
    fn new(test: &str) -> Rig {
        let dir = store_common::temp_dir(test).canonicalize().unwrap();
        std::fs::create_dir_all(dir.join("home/.ssh")).unwrap();
        let db = dir.join("foreman.db");
        let w = Writer::open(&db, ticking_clock()).unwrap();
        let path = path_with_crontab(&dir, NO_CRONTAB);
        let crontab = Crontab {
            program: String::leak(format!("{}/cron/crontab", dir.display())),
            limit: Duration::from_secs(1),
        };
        let look = looker(&db, dir.join("home/.ssh"), crontab);
        let s = TimerWatch::about(&db, Some(look), &ABOUT);
        let at = Instant::now();
        Rig {
            dir,
            db,
            path,
            w,
            s,
            at,
        }
    }

    fn keys(&self) -> PathBuf {
        self.dir.join("home/.ssh/authorized_keys")
    }

    fn put_keys(&self, text: impl AsRef<[u8]>) {
        std::fs::write(self.keys(), text).unwrap();
    }

    /// `crontab -l` 印 `text`。
    fn put_crontab(&self, text: &str) {
        let file = self.dir.join("cron/list");
        std::fs::write(&file, text).unwrap();
        self.crontab(&format!("cat '{}'", file.display()));
    }

    fn crontab(&self, script: &str) {
        path_with_crontab(&self.dir, script);
    }

    fn patrol(&mut self) -> Vec<String> {
        let h = self.w.handle();
        let mut put = |subject: &str, open: Option<String>| {
            let (kind, subject) = (ALERT_ACCESS.to_string(), subject.to_string());
            let w = match open {
                Some(raw) => AlertWrite::Set { kind, subject, raw },
                None => AlertWrite::Clear { kind, subject },
            };
            h.alert(w).map(drop).map_err(|e| e.to_string())
        };
        self.s.patrol(NOW, self.at, &mut put)
    }

    /// 過 `after` 之後看一次，回開著的（哪一處, 原文）。
    fn look(&mut self, after: Duration) -> Vec<(String, String)> {
        self.at += after;
        self.patrol();
        wait_until(LIMIT, "看完一次", || {
            self.patrol();
            !self.s.busy()
        });
        self.open()
    }

    fn open(&self) -> Vec<(String, String)> {
        open(&self.db)
    }

    /// 下一次看只開著一則，回它的原文。
    fn said(&mut self) -> String {
        let open = self.look(LOOK);
        assert_eq!(open.len(), 1, "{open:?}");
        open.into_iter().map(|(_, raw)| raw).collect()
    }

    /// 在終端機下 `foreman access accept`，看到要打字時先做 `between`、再打 `answer`。回（結束碼, 印的字）。
    fn accept(&self, who: &str, answer: &str, between: impl FnOnce()) -> (i32, String) {
        let line = format!(
            "'{}' access accept --db '{}'",
            env!("CARGO_BIN_EXE_foreman"),
            self.db.display()
        );
        let mut c = Command::new("script");
        c.args(["-qec", &line, "/dev/null"])
            .env("HOME", self.dir.join("home"))
            .env("PATH", &self.path)
            .env("FOREMAN_TEST_AS", who)
            .env_remove("XDG_DATA_HOME")
            .stdin(Stdio::piped())
            .stdout(Stdio::piped());
        let mut child = c.spawn().unwrap();
        let mut input = child.stdin.take().unwrap();
        let mut output = child.stdout.take().unwrap();
        let mut said = Vec::new();
        let mut byte = [0];
        let mut between = Some(between);
        while output.read(&mut byte).unwrap() == 1 {
            said.push(byte[0]);
            if said.ends_with("yes：".as_bytes())
                && let Some(between) = between.take()
            {
                between();
                input.write_all(format!("{answer}\n").as_bytes()).unwrap();
            }
        }
        drop(input);
        let code = child.wait().unwrap().code().unwrap();
        (code, String::from_utf8_lossy(&said).replace('\r', ""))
    }

    fn accepted(&self) {
        let (code, said) = self.accept("person", "yes", || {});
        assert_eq!(code, 0, "{said}");
    }

    fn known(&self) -> PathBuf {
        known_path(&self.db)
    }
}

fn open(db: &Path) -> Vec<(String, String)> {
    Reader::open(db)
        .and_then(|r| r.open_alerts(ALERT_ACCESS))
        .unwrap_or_default()
}

fn key_line(which: &str) -> String {
    format!(
        "這台電腦多了你沒認過的登入鑰匙：{which}。拿著它的人能從遠端登入這台電腦。\
         是你自己加的，在你自己的終端機跑 foreman access accept；不是的話，\
         在你自己的終端機跑 nano ~/.ssh/authorized_keys 刪掉那一行，再請編輯器裡的 AI 查是被什麼加的；\
         刪之前先記下這行寫的開始時間（後來才多的會比它晚），查的時候要用。"
    )
}

#[test]
fn a_new_line_is_said_at_once_and_goes_when_removed_or_accepted() {
    let mut r = Rig::new("access-new");
    r.put_keys(format!("# 我的\n{ALICE}\n"));
    r.put_crontab("0 1 * * * /home/me/daily.sh\n@reboot /home/me/up.sh\n");
    r.accepted();
    assert_eq!(r.look(LOOK), []);

    r.put_keys(format!("# 我的\n{ALICE}\n{BOB}\n"));
    let bob = key_line("authorized_keys 第 3 行（結尾是「bob@laptop」）");
    assert_eq!(r.said(), bob, "不等 20 分鐘");
    r.put_keys(format!("# 我的\n{ALICE}\n"));
    assert_eq!(r.look(LOOK), [], "刪掉就收");
    r.put_keys(format!("{BOB}\n{ALICE}\n"));
    assert_eq!(r.look(LOOK).len(), 1);
    r.accepted();
    assert_eq!(r.look(LOOK), [], "認了就收");

    // 一般定時不算；開機那種寫出整行。
    r.put_crontab(
        "0 1 * * * /home/me/daily.sh\n@reboot /home/me/up.sh\n5 * * * * /x\n\n \t@reboot /home/me/x.sh\n",
    );
    let want = "這台電腦多了你沒認過的開機自動執行：crontab 第 5 行（@reboot /home/me/x.sh）。每次開機它都會自己跑。\
                是你自己加的，在你自己的終端機跑 foreman access accept；不是的話，跑 crontab -e 刪掉那一行，\
                再請編輯器裡的 AI 查是被什麼加的。";
    assert_eq!(r.said(), want);

    // 第二個登入名單自己一則。
    std::fs::write(r.dir.join("home/.ssh/authorized_keys2"), ALICE).unwrap();
    let open = r.look(LOOK);
    let which: Vec<&str> = open.iter().map(|(s, _)| s.as_str()).collect();
    assert_eq!(which, ["authorized_keys2", "crontab"], "另一個檔認過的不算");
    assert!(open[0].1.contains("nano ~/.ssh/authorized_keys2 刪掉"));
}

#[test]
fn only_lines_that_can_let_someone_in_and_were_not_there_count() {
    let mut r = Rig::new("access-lines");
    let limited = format!("from=\"192.0.2.1\",no-pty {BOB}");
    r.put_keys(format!("{ALICE}\n{limited}\n"));
    r.accepted();
    for quiet in [
        format!("{limited}\n{ALICE}\n"),
        format!("{ALICE}\n"),
        format!("{ALICE}\n# ssh-ed25519 AAAAeve eve@x\n\n  #x\n"),
        format!(" \t{ALICE} \r\n{limited}"),
        String::new(),
    ] {
        r.put_keys(&quiet);
        assert_eq!(r.look(LOOK), [], "{quiet}");
    }
    for (keys, which) in [
        // 限制被拿掉。
        (
            format!("{ALICE}\n{BOB}\n"),
            "authorized_keys 第 2 行（結尾是「bob@laptop」）",
        ),
        (
            "ssh-ed25519 AAAAeve eve@example.com\n".to_string(),
            "authorized_keys 第 1 行（結尾是「eve@example.com」）",
        ),
        // 沒有備註：只有行號，不把鑰匙本體當備註。
        (
            "ssh-ed25519 AAAAeve\n".to_string(),
            "authorized_keys 第 1 行",
        ),
        (
            "restrict ssh-ed25519 AAAAeve\n".to_string(),
            "authorized_keys 第 1 行",
        ),
        // 換行以外的怪字元不斷行，看得見。
        (
            "ssh-ed25519 AAAAeve a\u{85}\u{202e}b\n".to_string(),
            "authorized_keys 第 1 行（結尾是「a\\x85\\u202eb」）",
        ),
        (
            format!("ssh-ed25519 AAAAeve x{}\n", "9".repeat(40)),
            "authorized_keys 第 1 行（結尾是「9999999999999999999999999999999999999999」）",
        ),
        (
            "s AAAA1 a\ns AAAA2 b\ns AAAA3 c\ns AAAA4 d\ns AAAA5 e\n".to_string(),
            "authorized_keys 第 1 行（結尾是「a」）、authorized_keys 第 2 行（結尾是「b」）、\
             authorized_keys 第 3 行（結尾是「c」）、另外還有 2 行",
        ),
    ] {
        r.put_keys(&keys);
        assert_eq!(r.said(), key_line(which));
    }
}

/// 備註夾著不是 UTF-8 的位元組，sshd 照樣放行：要看得出來，也要認得了。
#[test]
fn a_key_with_odd_bytes_is_seen_and_can_be_accepted() {
    let mut r = Rig::new("access-bytes");
    r.accepted();
    r.put_keys(b"ssh-ed25519 AAAAeve caf\xe9\n");
    assert!(r.said().contains("第 1 行（結尾是「caf\u{fffd}」）"));
    r.accepted();
    assert_eq!(r.look(LOOK), []);
}

/// `@reboot` 那行可能帶密碼：頁頂那句會進資料檔，先遮再寫、只留開頭。
#[test]
fn a_boot_line_is_masked_and_cut() {
    let mut r = Rig::new("access-mask");
    r.accepted();
    // 編的：大小寫與數字都有的長字串。
    let secret = "aB3".repeat(12);
    r.put_crontab(&format!(
        "@reboot TOKEN={secret} /x {}\n",
        "很長".repeat(100)
    ));
    let said = r.said();
    assert!(
        !said.contains(&secret) && said.contains("〔長字串"),
        "{said}"
    );
    assert!(!said.contains(&"很長".repeat(40)), "{said}");
}

#[test]
fn before_the_first_accept_it_says_nothing_is_recorded() {
    let mut r = Rig::new("access-first");
    assert_eq!(r.look(LOOK), [], "什麼都沒有就不用記");
    r.put_keys(ALICE);
    let want = "還沒記下你認得的登入鑰匙與開機自動執行，多了別人的也看不出來。\
                在你自己的終端機跑 foreman access accept，看過它列的、沒問題就打 yes。";
    assert_eq!(r.look(LOOK), [(String::new(), want.to_string())]);
    r.accepted();
    assert_eq!(r.look(LOOK), []);

    // 名單壞了：原本亮著的留著。
    r.put_keys(format!("{ALICE}\n{BOB}\n"));
    assert_eq!(r.look(LOOK).len(), 1);
    let good = std::fs::read_to_string(r.known()).unwrap();
    for bad in [
        "{".to_string(),
        good.replace("\"format\":1", "\"format\":2"),
        good.replace("\"crontab\"", "\"cron\""),
    ] {
        std::fs::write(r.known(), bad).unwrap();
        let open = r.look(LOOK);
        assert_eq!(open.len(), 2, "{open:?}");
        assert!(open[0].1.starts_with("記下你認得哪些的那份檔讀不懂（"));
        assert!(
            open[0]
                .1
                .ends_with("在你自己的終端機重跑 foreman access accept。")
        );
        assert_eq!(open[1].0, "authorized_keys");
    }
    let (code, said) = r.accept("person", "yes", || {});
    assert_eq!(code, 0, "{said}");
    assert!(
        said.contains("原本那份紀錄讀不懂") && said.contains(ALICE),
        "整份重列：{said}"
    );
    assert_eq!(r.look(LOOK), []);
}

/// 讀不到：前 20 分鐘不說、原本亮著的不動，滿了換成「讀不到」那句；好了就收。
#[test]
fn what_cannot_be_read_is_said_after_twenty_minutes() {
    let mut r = Rig::new("access-unread");
    r.accepted();
    r.put_keys(BOB);
    let before = r.look(LOOK);
    assert_eq!(before.len(), 1);
    std::fs::remove_file(r.keys()).unwrap();
    // 管道沒有人寫時，照一般開法會一直等。
    let made = Command::new("mkfifo").arg(r.keys()).status().unwrap();
    assert!(made.success());
    r.crontab("echo 'must be privileged' >&2; exit 1");
    assert_eq!(r.look(LOOK), before);
    assert_eq!(r.look(GRACE - Duration::from_secs(1)), before);
    let open = r.look(LOOK);
    assert_eq!(open.len(), 2, "{open:?}");
    assert!(
        open[0]
            .1
            .starts_with("讀不到 authorized_keys（不是一般的檔")
    );
    assert_eq!(
        open[1].1,
        "讀不到 crontab（must be privileged），多了開機自動執行也看不出來。請編輯器裡的 AI 查原因。"
    );
    std::fs::remove_file(r.keys()).unwrap();
    for (script, want) in [
        ("sleep 60", "1 秒沒回來"),
        ("exit 1", "沒說原因"),
        ("echo 'no crontab for me' >&2; exit 2", "no crontab for me"),
        ("printf 'a\\033[31mb' >&2; exit 1", "a\\x1b[31mb"),
    ] {
        r.crontab(script);
        let said = r.said();
        assert!(
            said.starts_with(&format!("讀不到 crontab（{want}）")),
            "{said}"
        );
    }
    std::fs::remove_file(r.dir.join("cron/crontab")).unwrap();
    assert!(r.said().starts_with("讀不到 crontab（起不來："));
    r.crontab(NO_CRONTAB);
    assert_eq!(r.look(LOOK), [], "沒有 crontab 不算讀不到");
}

/// 檢查整個不回來時，說的是鑰匙那句，不是定時工作那句。
#[test]
fn a_stuck_check_has_its_own_words() {
    let mut r = Rig::new("access-stuck");
    let (release, wait) = std::sync::mpsc::channel::<()>();
    let wait = std::sync::Mutex::new(wait);
    let look = move |_| {
        let _ = wait.lock().unwrap().recv();
        foreman::timer_watch::Seen::Each(Vec::new())
    };
    r.s = TimerWatch::about(&r.db, Some(std::sync::Arc::new(look)), &ABOUT);
    r.patrol();
    r.at += STUCK;
    r.patrol();
    let open = r.open();
    assert_eq!(open.len(), 1);
    assert!(
        open[0]
            .1
            .starts_with("檢查登入鑰匙與開機自動執行時卡住了，現在沒在盯。")
    );
    drop(release);
}

#[test]
fn hidden_letters_are_shown_as_codes() {
    assert_eq!(
        shown("a\u{1b}[2K\u{202e}b\u{200b}\tc 中文"),
        "a\\x1b[2K\\u202eb\\u200b\\x09c 中文"
    );
}

#[test]
fn accept_writes_only_what_was_shown_and_only_after_yes() {
    let r = Rig::new("access-accept");
    r.put_keys(format!("{ALICE}\nssh-ed25519 AAAAeve \u{202e}eve\n"));
    r.put_crontab("@reboot /home/me/up.sh\n");
    for answer in ["y", "", "YES", "yes yes"] {
        let (code, said) = r.accept("person", answer, || {});
        assert_eq!(code, 1, "{said}");
        assert!(said.contains("沒有記。"), "{said}");
        assert!(!r.known().exists(), "{answer}");
    }
    // 印出來之後才多的，不能跟著記進去。
    let (code, said) = r.accept("person", "yes", || {
        r.put_keys(format!("{ALICE}\nssh-ed25519 AAAAeve \u{202e}eve\n{BOB}\n"));
    });
    assert_eq!(code, 0, "{said}");
    for want in [
        "這次要記成你認得的：\n  authorized_keys 第 1 行：ssh-ed25519 AAAAalice alice@desktop\n",
        "  authorized_keys 第 2 行：ssh-ed25519 AAAAeve \\u202eeve\n",
        "  crontab 第 1 行：@reboot /home/me/up.sh\n",
        "手上那一步會停下",
        "按〔重試〕就好，不要刪檔",
        "記下了。",
    ] {
        assert!(said.contains(want), "{want}\n---\n{said}");
    }
    assert!(!said.contains("已經不在"), "{said}");
    assert!(!said.contains("一分鐘內消失"), "不是首頁看的那份：{said}");
    let mode = std::fs::metadata(r.known()).unwrap().permissions().mode();
    assert_eq!(mode & 0o777, 0o600);

    // 剩下的那把下一次列出來；少掉的一起拿掉，之後被加回來要亮。
    r.put_keys(format!("{BOB}\n"));
    let (code, said) = r.accept("person", "yes", || {});
    assert_eq!(code, 0, "{said}");
    assert!(said.contains("authorized_keys 第 1 行：ssh-ed25519 AAAAbob"));
    assert!(
        said.contains(
            "已經不在、會從紀錄拿掉的：\n  authorized_keys：ssh-ed25519 AAAAalice alice@desktop\n"
        ),
        "{said}"
    );
    let known = std::fs::read_to_string(r.known()).unwrap();
    assert!(known.contains("AAAAbob") && !known.contains("AAAAalice"));
    let (code, said) = r.accept("person", "", || {});
    assert_eq!((code, said.trim()), (0, "沒有新的，不用記。"));
}

#[test]
fn accept_refuses_everyone_but_the_user_at_a_terminal() {
    let r = Rig::new("access-who");
    r.put_keys(ALICE);
    for who in ["editor", "job"] {
        let (code, said) = r.accept(who, "yes", || {});
        assert_eq!(code, 2, "{said}");
        assert!(
            said.contains("不收：") && said.contains("沒有記。"),
            "{said}"
        );
    }
    let direct = |db: &Path| {
        let out = Command::new(env!("CARGO_BIN_EXE_foreman"))
            .args(["access", "accept", "--db"])
            .arg(db)
            .env("HOME", r.dir.join("home"))
            .env("PATH", &r.path)
            .env("FOREMAN_TEST_AS", "person")
            .stdin(Stdio::null())
            .output()
            .unwrap();
        let said = String::from_utf8_lossy(&out.stderr).into_owned();
        (out.status.code().unwrap(), said)
    };
    let (code, said) = direct(&r.db);
    assert_eq!(code, 2, "{said}");
    assert!(said.contains("不是終端機"), "{said}");
    // 有一處讀不到就整個不記。
    r.crontab("echo broken >&2; exit 1");
    let (code, said) = r.accept("person", "yes", || {});
    assert_eq!(code, 1, "{said}");
    assert!(said.contains("讀不到 crontab（broken）"), "{said}");
    r.crontab(NO_CRONTAB);
    assert!(!r.known().exists());
    // 什麼都沒有、又寫不進去：也要說沒有記。
    r.put_keys("");
    std::fs::create_dir(r.known()).unwrap();
    let (code, said) = r.accept("person", "yes", || {});
    assert_eq!(code, 1, "{said}");
    assert!(said.contains("寫不進去，沒有記："), "{said}");
    // `--db` 打錯。
    let mut wrong = Rig::new("access-wrong-db");
    wrong.db = wrong.dir.join("none.db");
    let (code, said) = wrong.accept("person", "yes", || {});
    assert_eq!(code, 1, "{said}");
    assert!(said.contains("資料檔不在："), "{said}");
    assert!(!wrong.known().exists());
}

/// 起 `foreman run`，等 `ready` 成立。
fn run_until(dir: &Path, db: &Path, ready: impl FnMut() -> bool) -> Running {
    let log = dir.join("run.log");
    let file = std::fs::File::create(&log).unwrap();
    let mut c = Command::new(env!("CARGO_BIN_EXE_foreman"));
    c.env("HOME", dir.join("home"))
        .env("PATH", path_with_crontab(dir, "echo '@reboot /x.sh'"))
        .env("FOREMAN_TEST_AS", "person")
        .env_remove("XDG_DATA_HOME")
        .env_remove("XDG_CONFIG_HOME")
        .current_dir(dir.join("empty"))
        .stdin(Stdio::null())
        .stderr(file.try_clone().unwrap())
        .stdout(file)
        .args(["run", "--web-port", "0", "--every", "100", "--db"])
        .arg(db)
        .arg("--tables")
        .arg(dir.join("empty"));
    let run = Running(c.spawn().unwrap());
    wait_until_or(LIMIT, "控制程式巡到了", ready, || {
        std::fs::read_to_string(&log).unwrap()
    });
    run
}

#[test]
fn only_the_default_data_file_watches_this_machine() {
    let dir = worker_common::temp_dir("access-run")
        .canonicalize()
        .unwrap();
    std::fs::create_dir_all(dir.join("empty")).unwrap();
    let usual = dir.join("home/.local/share/foreman/foreman.db");
    let other = dir.join("elsewhere/foreman.db");
    for db in [&usual, &other] {
        std::fs::create_dir_all(db.parent().unwrap()).unwrap();
        drop(Writer::open(db, foreman::cmd_job::clock()).unwrap());
    }
    let run = run_until(&dir, &usual, || !open(&usual).is_empty());
    assert!(open(&usual)[0].1.starts_with("還沒記下你認得的"));
    run.kill();
    store_common::wait_lock_released(&usual);

    // 備份沒設定放哪那則在同一輪、排在它前面；再等幾輪確定它沒有接著開。
    let backup = || {
        Reader::open(&other)
            .and_then(|r| r.open_alerts("backup"))
            .is_ok_and(|a| !a.is_empty())
    };
    let run = run_until(&dir, &other, backup);
    std::thread::sleep(Duration::from_secs(1));
    assert_eq!(open(&other), []);
    run.kill();
}
