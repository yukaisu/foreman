//! 整支 `foreman run` 送通知到 Google Chat，與系統叫的 `foreman notify down`。
//!
//! 邊界：真的起編好的執行檔、真的 `curl`，收件端是測試自己在 127.0.0.1 開的假的；工作由測試用 `Writer` 開好再起。
//! 等待用 `FOREMAN_TEST_NOTIFY_SPEED` 縮短：300 時一分鐘變 0.2 秒、兩則至少隔 1 秒、一小時變 12 秒。
//! 1. 停下的兩件跟「接好了」合成一則，內容只有編號與固定的字；之後不再說、重開也不再說，新的一件才再送。
//! 2. 收訊網址是密碼：送成功、被拒收、連不上都走過，印的字、資料檔、狀態檔、首頁資料、`curl` 的參數都找不到。
//! 3. 沒貼收訊網址：不送、不提醒、不留狀態檔；開著時貼上就生效。
//! 4. 收件端一直不回時工作照樣做完、停得下來；一直回 500 最多送 4 次。
//! 5. 當掉三次送「停過 3 次」；你自己停下再開不送，再開之後馬上當掉的照算；狀態檔寫不進去就不送、頁頂提醒，好了自己接著送。
//! 6. 直接叫 `notify::start`（不起執行檔）：配一個不再走的巡查，送一則「卡住了」；狀態檔寫不進去的提醒，寫得進去就收掉；
//!    沒貼網址時資料檔的變動也有收，不堆著。
//!    放網址的檔空了一下又寫回同一個（編輯器存檔會這樣）不再說一次。
//! 7. `notify down`：真的停著、或最後還是問不到系統才送；同一次停下只說一次；收訊網址貼錯不印內容。
//! 8. AI 停著（`bin` 放一支讀不出版本的假 `claude`）送一則，重開不再說。
//! 9. 結束碼不是 0（寫資料檔的那一支停了）不算你自己停；讀資料檔失敗一次不重說；頁頂提醒的兩種原因分開記；
//!    換上的新檔照樣收緊權限；`curl` 不讀使用者的 `.curlrc`。
//!
//! 保護不到：合併、間隔、放棄的每一種組合（tests/notify.rs 用給定的時間驗）；真的 systemd 叫起 `notify down`
//! （tests/service_install.rs）；Google Chat 那頭的樣子。
#![allow(clippy::unwrap_used, clippy::expect_used)]

mod chat_common;
mod engine_common;
mod exec_file;
mod http_common;
mod store_common;

use chat_common::{Chat, LIMIT, until};
use engine_common::AI1;
use foreman::exit;
use foreman::notify::{self, Times};
use foreman::store::writer::Writer;
use foreman::store::{Actor, Changed, JobId, Millis};
use foreman::worker::gate::{Gate, STALL_AFTER};
use foreman_core::decide::Event;
use std::net::TcpListener;
use std::os::unix::fs::{OpenOptionsExt, PermissionsExt};
use std::path::{Path, PathBuf};
use std::process::{Child, Command};
use std::sync::atomic::Ordering;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use store_common::{KID, snapshot_of, temp_dir};

/// 放在標題、停下的原因裡的記號字：訊息裡不能有。
const PRIVATE: &str = "MARKPRIVATE";
/// 放在收訊網址裡的記號字：除了那個檔，哪裡都不能有。
const TOKEN: &str = "MARKTOKEN";

/// 一個現場：資料檔、收件端、`curl` 前面那支記參數的。
struct Site {
    dir: PathBuf,
    db: PathBuf,
    chat: Chat,
}

impl Site {
    fn new(name: &str) -> Site {
        let dir = temp_dir(&format!("cli-notify-{name}"));
        std::fs::create_dir_all(dir.join("tables")).unwrap();
        std::fs::create_dir_all(dir.join("bin")).unwrap();
        // PATH 最前面這支記下自己的參數，再轉叫真的 `curl`。
        exec_file::write(
            &dir.join("bin/curl"),
            &format!(
                "#!/bin/sh\nprintf '%s\\n' \"$*\" >> '{}'\nPATH=\"${{PATH#*:}}\"\nexec curl \"$@\"\n",
                dir.join("curl-args").display()
            ),
        );
        let site = Site {
            db: dir.join("foreman.db"),
            dir,
            chat: Chat::open(),
        };
        drop(site.writer());
        site
    }

    fn writer(&self) -> Writer {
        Writer::open(&self.db, foreman::cmd_job::clock()).unwrap()
    }

    fn path(&self) -> String {
        let bin = self.dir.join("bin");
        format!("{}:{}", bin.display(), std::env::var("PATH").unwrap())
    }

    fn beside(&self, tail: &str) -> PathBuf {
        self.dir.join(format!("foreman.db{tail}"))
    }

    fn paste(&self, url: &str) {
        // 寫好再換上去：直接寫會先清空，讀的那一刻剛好是空的就跟要測的事混在一起（空檔另有一支）。
        let fresh = self.dir.join("paste");
        let _ = std::fs::remove_file(&fresh);
        let mut open = std::fs::OpenOptions::new();
        let made = open.write(true).create_new(true).mode(0o600).open(&fresh);
        std::io::Write::write_all(&mut made.unwrap(), format!("{url}\n").as_bytes()).unwrap();
        std::fs::rename(&fresh, self.beside("-chat-webhook")).unwrap();
    }

    /// 一件停在關卡的工作，標題帶記號字。
    fn at_gate(&self, writer: &Writer) -> JobId {
        let new = engine_common::started(KID, &format!("{PRIVATE} 標題"));
        writer.handle().open_job(new).unwrap()
    }

    /// 一件沒過的工作，原因帶記號字。
    fn failed(&self, writer: &Writer) -> JobId {
        let mut new = engine_common::started(AI1, &format!("{PRIVATE} 標題"));
        new.snapshot = snapshot_of(AI1, "做一件事");
        let job = writer.handle().open_job(new).unwrap();
        let event = Event::Failed {
            run: 1,
            reason: format!("{PRIVATE} 原因"),
        };
        store_common::send(&writer.handle(), job, event, Actor::Program).unwrap();
        // 查原因那列直接收成沒查出來：不然這件先藏著（另一個 AI 在查），巡查第一輪才收，第一則通知就不一定有它。
        let w = foreman::store::checkup::CheckupWrite {
            job,
            run: 2,
            to: foreman::store::checkup::To::GaveUp(foreman::store::checkup::Fault::Outside),
            verdict: None,
            found: None,
            advice: None,
            why: Some("測試裡沒有人查".to_string()),
            now: 0,
        };
        assert!(writer.handle().checkup(w).unwrap(), "停下那次沒排進查原因");
        job
    }

    fn run(&self, speed: u32) -> Fm {
        self.run_with(speed, &[])
    }

    fn run_with(&self, speed: u32, more: &[&str]) -> Fm {
        let log = self.dir.join("run.out");
        let out = std::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(&log)
            .unwrap();
        let before = self.printed().len();
        let child = Command::new(env!("CARGO_BIN_EXE_foreman"))
            .args(["run", "--web-port", "0", "--every", "100"])
            .arg("--ledger")
            .arg(self.dir.join("ledger.log"))
            .arg("--tables")
            .arg(self.dir.join("tables"))
            .arg("--db")
            .arg(&self.db)
            .args(more)
            .env("HOME", &self.dir)
            .env_remove("XDG_CONFIG_HOME")
            .env_remove("XDG_DATA_HOME")
            .env("CURL_HOME", &self.dir)
            .env("PATH", self.path())
            .env("FOREMAN_TEST_NOTIFY_SPEED", speed.to_string())
            .stdout(out.try_clone().unwrap())
            .stderr(out)
            .spawn()
            .unwrap();
        let fm = Fm(child, self.db.clone());
        until(
            "開場的「通知」那行",
            || self.printed()[before..].contains("\n通知："),
            || self.printed(),
        );
        fm
    }

    /// 每次起來印的都接在後面。
    fn printed(&self) -> String {
        std::fs::read_to_string(self.dir.join("run.out")).unwrap_or_default()
    }

    /// 開著的那則頁頂提醒。
    fn alert(&self) -> Option<String> {
        let conn = rusqlite::Connection::open(&self.db).unwrap();
        conn.busy_timeout(LIMIT).unwrap();
        conn.query_row(
            "SELECT raw FROM alerts WHERE kind = 'notify' AND cleared_at IS NULL",
            [],
            |r| r.get(0),
        )
        .ok()
    }

    fn wait_alert(&self, what: &str, ok: impl Fn(Option<&str>) -> bool) {
        until(
            what,
            || ok(self.alert().as_deref()),
            || format!("{:?}\n{}", self.alert(), self.printed()),
        );
    }

    /// 現在的首頁網址：最近一次起來印的那行。
    fn page(&self) -> String {
        let printed = self.printed();
        let (_, rest) = printed.rsplit_once("\n網頁：").unwrap();
        rest.lines().next().unwrap().to_string()
    }

    fn home(&self) -> serde_json::Value {
        let at = self.page();
        let at = at.trim_start_matches("http://").trim_end_matches('/');
        http_common::home(at.parse().unwrap(), None)
    }

    /// 開著時從指令開一件停在關卡的。
    fn job_new(&self, table: &str) -> String {
        let file = self.dir.join("new.toml");
        std::fs::write(&file, table).unwrap();
        let out = Command::new(env!("CARGO_BIN_EXE_foreman"))
            .args(["job", "new"])
            .arg(&file)
            .args(["--project", "foreman", "--title", PRIVATE, "--now", "--db"])
            .arg(&self.db)
            .env("HOME", &self.dir)
            .output()
            .unwrap();
        let said = String::from_utf8_lossy(&out.stdout).into_owned();
        assert!(
            out.status.success(),
            "{said}{}",
            String::from_utf8_lossy(&out.stderr)
        );
        said
    }

    /// 資料夾底下每個檔（收訊網址那個除外）與首頁資料，找得到 `word` 的是哪些。
    fn leaks(&self, word: &str) -> Vec<String> {
        let mut found = Vec::new();
        let mut dirs = vec![self.dir.clone()];
        while let Some(dir) = dirs.pop() {
            for e in std::fs::read_dir(dir).unwrap() {
                let e = e.unwrap();
                let kind = e.file_type().unwrap();
                if kind.is_dir() {
                    dirs.push(e.path());
                } else if kind.is_file()
                    && !e.path().ends_with("foreman.db-chat-webhook")
                    && String::from_utf8_lossy(&std::fs::read(e.path()).unwrap()).contains(word)
                {
                    found.push(e.path().display().to_string());
                }
            }
        }
        if self.home().to_string().contains(word) {
            found.push("首頁資料".to_string());
        }
        found
    }
}

/// 跑著的一支（第二個是資料檔）；丟掉時一定收掉。
struct Fm(Child, PathBuf);

impl Fm {
    /// 好好停下。
    fn stop(mut self) {
        let pid = self.0.id().to_string();
        assert!(Command::new("kill").arg(pid).status().unwrap().success());
        let end = Instant::now() + Duration::from_secs(15);
        while self.0.try_wait().unwrap().is_none() {
            assert!(Instant::now() < end, "叫它停，15 秒還沒停");
            std::thread::sleep(Duration::from_millis(20));
        }
    }

    /// 當掉。
    fn crash(mut self) {
        self.0.kill().unwrap();
        self.0.wait().unwrap();
        store_common::wait_lock_released(&self.1);
    }
}

impl Drop for Fm {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

/// 夠它再送好幾次的時間（300 倍時兩則隔 1 秒）；之後數目不變才算「沒有再送」。
fn quiet() {
    std::thread::sleep(Duration::from_secs(4));
}

#[test]
fn stopped_jobs_are_told_once_without_their_words() {
    let s = Site::new("once");
    let (gate, failed) = {
        let w = s.writer();
        (s.at_gate(&w), s.failed(&w))
    };
    s.paste(&s.chat.url("A", TOKEN));
    let fm = s.run(300);
    let got = s.chat.wait(1, "第一則");
    // 兩件誰先列照資料檔的順序；內容除了這幾句沒有別的。
    assert_eq!(
        got,
        [format!(
            "foreman 的通知接好了\nforeman：2 件在等你\n• #{gate} 停在一關，等你決定\n• #{failed} 沒過或沒做完，停下了\n<{}|打開首頁>（要在跑 foreman 的那台電腦上開）",
            s.page()
        )]
    );
    quiet();
    assert_eq!(s.chat.got().len(), 1, "同一件又說了：{:#?}", s.chat.got());
    fm.stop();
    let fm = s.run(300);
    quiet();
    assert_eq!(s.chat.got().len(), 1, "重開又說了：{:#?}", s.chat.got());

    s.job_new(KID);
    let got = s.chat.wait(2, "新的一件");
    assert!(got[1].starts_with("foreman：1 件在等你\n• #"), "{got:#?}");
    assert!(!got.concat().contains(PRIVATE), "{got:#?}");
    assert_eq!(s.alert(), None);
    fm.stop();
}

#[test]
fn the_webhook_never_shows_up_anywhere() {
    let s = Site::new("secret");
    s.paste(&s.chat.url("A", TOKEN));
    let fm = s.run(300);
    s.chat.wait(1, "接好了");

    s.chat.code.store(404, Ordering::SeqCst);
    s.paste(&s.chat.url("B", TOKEN));
    s.wait_alert("被拒收的提醒", |a| {
        a.is_some_and(|a| a.contains("回 404"))
    });
    quiet();
    assert_eq!(s.chat.got().len(), 2, "被拒收還再試：{:#?}", s.chat.got());

    // 改壞又改回被拒收的那個：還是不送，提醒要在。
    s.paste(&format!("{} x", s.chat.url("B", TOKEN)));
    s.wait_alert("弄壞的提醒", |a| {
        a.is_some_and(|a| a.contains("用不了"))
    });
    s.paste(&s.chat.url("B", TOKEN));
    s.wait_alert("被拒收的提醒還在", |a| {
        a.is_some_and(|a| a.contains("回 404"))
    });

    let closed = TcpListener::bind("127.0.0.1:0")
        .unwrap()
        .local_addr()
        .unwrap();
    s.paste(&format!("http://{closed}/{TOKEN}"));
    s.wait_alert("連不上的提醒", |a| {
        a.is_some_and(|a| a.contains("連不上"))
    });

    s.paste(&format!("https://example.com/{TOKEN}"));
    s.wait_alert("用不了的提醒", |a| {
        a.is_some_and(|a| a.contains("用不了"))
    });
    let health = s.home()["health"].to_string();
    assert!(health.contains("收訊網址用不了"), "{health}");

    s.chat.code.store(200, Ordering::SeqCst);
    let good = s.chat.url("C", TOKEN);
    s.paste(&good);
    s.wait_alert("換好網址收掉提醒", |a| a.is_none());
    // 弄壞又改回同一個：沒有新的事要送，提醒照樣收掉。別人讀得到的檔也收緊。
    s.chat.wait(3, "換網址後的「接好了」");
    let state = || std::fs::read_to_string(s.beside("-notify.json")).unwrap_or_default();
    until("記下說過", || state().contains("\"hello\":false"), state);
    s.paste(&format!("{good} x"));
    s.wait_alert("弄壞的提醒", |a| {
        a.is_some_and(|a| a.contains("用不了"))
    });
    let file = s.beside("-chat-webhook");
    // 有的編輯器存檔是寫一個新檔再換上去，權限是新檔的。
    let fresh = s.dir.join("fresh");
    let mut open = std::fs::OpenOptions::new();
    let made = open.write(true).create_new(true).mode(0o644).open(&fresh);
    std::io::Write::write_all(&mut made.unwrap(), good.as_bytes()).unwrap();
    std::fs::rename(&fresh, &file).unwrap();
    s.wait_alert("改回來收掉提醒", |a| a.is_none());
    assert_eq!(s.chat.got().len(), 3, "{:#?}", s.chat.got());
    let mode = std::fs::metadata(&file).unwrap().permissions().mode();
    assert_eq!(mode & 0o777, 0o600);
    // 停著時改好：上次留下的提醒一起來就收掉。
    s.paste(&format!("{good} x"));
    s.wait_alert("弄壞的提醒", |a| {
        a.is_some_and(|a| a.contains("用不了"))
    });
    fm.stop();
    s.paste(&good);
    let fm = s.run(300);
    s.wait_alert("重開後收掉提醒", |a| a.is_none());
    assert_eq!(s.leaks(TOKEN), Vec::<String>::new(), "這幾處看得到收訊網址");
    // 記參數的那支真的有被叫到，上面那句才算數。
    let args = std::fs::read_to_string(s.dir.join("curl-args")).unwrap();
    assert!(args.lines().count() >= 4, "{args}");
    fm.stop();
}

#[test]
fn without_a_webhook_nothing_is_sent_until_one_is_pasted() {
    let s = Site::new("off");
    let gate = s.at_gate(&s.writer());
    let fm = s.run(300);
    let file = s.beside("-chat-webhook");
    let mode = std::fs::metadata(&file).unwrap().permissions().mode();
    assert_eq!(mode & 0o777, 0o600, "收訊網址的檔只有本人能讀寫");
    assert_eq!(std::fs::read(&file).unwrap(), b"");
    quiet();
    assert_eq!((s.chat.got(), s.alert()), (Vec::new(), None));
    assert!(!s.beside("-notify.json").exists(), "沒網址也記了");
    assert!(!s.dir.join("curl-args").exists(), "沒網址也叫了 curl");

    s.paste(&s.chat.url("A", TOKEN));
    let got = s.chat.wait(1, "貼上之後的那則");
    assert!(
        got[0].starts_with("foreman 的通知接好了\nforeman：1 件在等你\n")
            && got[0].contains(&format!("• #{gate} ")),
        "{got:#?}"
    );
    // 拿掉：提醒與記的都收掉。
    s.paste("");
    until(
        "狀態檔刪掉",
        || !s.beside("-notify.json").exists(),
        String::new,
    );
    fm.stop();
}

#[test]
fn a_silent_receiver_holds_nothing_up_and_a_broken_one_gets_four() {
    let s = Site::new("silent");
    s.chat.code.store(0, Ordering::SeqCst);
    s.paste(&s.chat.url("A", TOKEN));
    let fm = s.run(1_000);
    s.chat.wait(1, "收了不回的那則");
    let demo =
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples/tables/demo-program.toml");
    s.job_new(&std::fs::read_to_string(demo).unwrap());
    until(
        "送不出去時工作照樣做完",
        || std::fs::read_to_string(s.dir.join("ledger.log")).is_ok_and(|t| t.lines().count() == 3),
        || s.printed(),
    );
    assert_eq!(s.chat.got().len(), 1, "還卡在第一則：{:#?}", s.chat.got());
    fm.stop();

    let s = Site::new("broken");
    s.chat.code.store(500, Ordering::SeqCst);
    s.paste(&s.chat.url("A", TOKEN));
    let fm = s.run(1_000);
    s.chat.wait(4, "試滿四次");
    quiet();
    assert_eq!(s.chat.got().len(), 4, "{:#?}", s.chat.got());
    s.wait_alert("回 500 的提醒", |a| {
        a.is_some_and(|a| a.contains("回 500"))
    });
    fm.stop();
}

#[test]
fn crashes_are_counted_and_your_own_restart_is_not() {
    let s = Site::new("crash");
    s.paste(&s.chat.url("A", TOKEN));
    let fm = s.run(300);
    s.chat.wait(1, "接好了");
    // 等送成功記進檔，不然下一次起來會再說一次「接好了」。
    let state = || std::fs::read_to_string(s.beside("-notify.json")).unwrap_or_default();
    until("記下說過", || state().contains("\"hello\":false"), state);
    // 你自己停、馬上再開：不算。之後那兩支用原本的速度，一分鐘內不會自己送。
    fm.stop();
    s.run(1).crash();
    s.run(1).crash();
    assert_eq!(s.chat.got().len(), 1, "{:#?}", s.chat.got());
    s.run(1).crash();
    let fm = s.run(300);
    let got = s.chat.wait(2, "停過那則");
    assert!(
        got[1].starts_with("foreman 停過 3 次，最近一次大約 ")
            && got[1].contains("起來，現在接著做。\n<http"),
        "{got:#?}"
    );
    quiet();
    assert_eq!(s.chat.got().len(), 2, "{:#?}", s.chat.got());
    fm.stop();
}

#[test]
fn when_the_record_cannot_be_written_nothing_is_sent() {
    let s = Site::new("unwritable");
    let gate = s.at_gate(&s.writer());
    s.paste(&s.chat.url("A", TOKEN));
    // 那個名字被一個資料夾占著：改名蓋不過去。
    let blocked = s.beside("-notify.json");
    std::fs::create_dir(&blocked).unwrap();
    let fm = s.run(300);
    s.wait_alert("寫不進去的提醒", |a| {
        a.is_some_and(|a| a.contains("寫不進去"))
    });
    quiet();
    assert_eq!(s.chat.got(), Vec::<String>::new());
    std::fs::remove_dir(&blocked).unwrap();
    let got = s.chat.wait(1, "寫得進去就接著送");
    assert!(got[0].contains(&format!("• #{gate} ")), "{got:#?}");
    s.wait_alert("收掉提醒", |a| a.is_none());
    fm.stop();
}

#[test]
fn the_record_mends_itself_and_changes_never_pile_up() {
    let s = Site::new("mended");
    let writer = s.writer();
    let mut times = Times::normal();
    (times.wake, times.gap, times.gather, times.beat) = (20, 50, 1, 50);
    let alert: Arc<Mutex<Option<String>>> = Arc::default();
    let put = Arc::clone(&alert);
    // 只放得下一則：沒人收，第二則就塞不進去。
    let (change, changes) = std::sync::mpsc::sync_channel(1);
    let (running, _) = notify::start(notify::Setup {
        db: s.db.clone(),
        gate: Gate::new(true),
        page: None,
        changes,
        put: Box::new(move |open| {
            *put.lock().unwrap() = open;
            Ok(())
        }),
        clock: foreman::cmd_job::now,
        times,
    });
    for _ in 0..3 {
        until(
            "沒貼網址也收變動",
            || change.try_send(Changed::Page).is_ok(),
            String::new,
        );
    }
    s.paste(&s.chat.url("A", TOKEN));
    s.chat.wait(1, "接好了");
    let said = || alert.lock().unwrap().clone();
    // 狀態檔寫不進去時停下一件；處理掉、也寫得進去之後，沒有東西要送也收掉提醒。
    let state = s.beside("-notify.json");
    // 背景那條可能剛好又把檔寫回來：刪到建得成資料夾為止。
    until(
        "狀態檔占住",
        || {
            let _ = std::fs::remove_file(&state);
            std::fs::create_dir(&state).is_ok()
        },
        String::new,
    );
    let job = s.at_gate(&writer);
    until(
        "寫不進去的提醒",
        || said().is_some_and(|a| a.contains("寫不進去")),
        || format!("{:?}", said()),
    );
    store_common::drop_job(&writer.handle(), job, "不做了", Actor::Program).unwrap();
    // 等它重讀過資料檔，才確定那件不算在等你了。
    std::thread::sleep(Duration::from_millis(500));
    std::fs::remove_dir(&state).unwrap();
    until("收掉提醒", || said().is_none(), || format!("{:?}", said()));
    assert_eq!(s.chat.got().len(), 1, "{:#?}", s.chat.got());
    running.unwrap().finish(exit::OK);
}

/// 時鐘往前撥到巡查「超過 2 分鐘沒走完一輪」；巡查那一份只記過一次。
fn later() -> Millis {
    foreman::cmd_job::now() + STALL_AFTER + 1_000
}

#[test]
fn a_stuck_patrol_is_told_once() {
    let s = Site::new("stuck");
    s.paste(&s.chat.url("A", TOKEN));
    let writer = s.writer();
    let gate = Gate::new(true);
    gate.round_done(foreman::cmd_job::now());
    let mut times = Times::normal();
    (times.wake, times.gap) = (20, 50);
    let (running, line) = notify::start(notify::Setup {
        db: s.db.clone(),
        gate,
        page: None,
        changes: writer.handle().subscribe().unwrap(),
        put: Box::new(|_| Ok(())),
        clock: later,
        times,
    });
    assert!(
        line.starts_with("通知：停下等你時送到 Google Chat"),
        "{line}"
    );
    let stuck = |got: &[String]| {
        got.iter()
            .filter(|t| t.contains("foreman 卡住了，從 "))
            .count()
    };
    until(
        "卡住那則",
        || stuck(&s.chat.got()) == 1,
        || format!("{:?}", s.chat.got()),
    );
    std::thread::sleep(Duration::from_secs(1));
    assert_eq!(stuck(&s.chat.got()), 1, "{:#?}", s.chat.got());
    running.unwrap().finish(exit::OK);
}

#[test]
fn ai_halted_is_told_once_by_the_real_program() {
    let s = Site::new("halt");
    // `--version` 印亂字的假 claude：沒有能用的，也不受這台電腦裝了什麼影響。
    exec_file::write(&s.dir.join("bin/claude"), "#!/bin/sh\necho 亂字\n");
    let guard = s.dir.join("guard");
    std::fs::create_dir_all(&guard).unwrap();
    let more = [
        "--ai",
        "claude",
        "--ai-path-prepend",
        guard.to_str().unwrap(),
    ];
    let writer = s.writer();
    writer
        .handle()
        .open_job(engine_common::started(AI1, "標題"))
        .unwrap();
    drop(writer);
    s.paste(&s.chat.url("A", TOKEN));
    let halted = || {
        (s.chat.got().into_iter())
            .filter(|t| t.contains("AI 停著"))
            .collect::<Vec<_>>()
    };
    let fm = s.run_with(300, &more);
    until(
        "AI 停著那則",
        || !halted().is_empty(),
        || format!("{:?}\n{}", s.chat.got(), s.printed()),
    );
    let got = halted().remove(0);
    let rest = got.strip_prefix("AI 停著，從 ").unwrap();
    assert_eq!(
        &rest[5..],
        format!(
            " 起要叫 AI 的工作都在等，原因看首頁。\n<{}|打開首頁>（要在跑 foreman 的那台電腦上開）",
            s.page()
        ),
        "{got}"
    );
    quiet();
    assert_eq!(halted().len(), 1, "{:#?}", s.chat.got());
    fm.stop();
    let fm = s.run_with(300, &more);
    quiet();
    assert_eq!(halted().len(), 1, "重開又說了：{:#?}", s.chat.got());
    fm.stop();
}

/// 直接叫 `notify::start`，各種等待縮到幾十毫秒；回執行緒與現在開著的頁頂提醒。
fn started_fast(s: &Site, writer: &Writer) -> (notify::Running, Arc<Mutex<Option<String>>>) {
    let mut times = Times::normal();
    (times.wake, times.gap, times.gather, times.beat) = (20, 50, 1, 50);
    times.retry = vec![1, 1, 1];
    let alert: Arc<Mutex<Option<String>>> = Arc::default();
    let put = Arc::clone(&alert);
    let (running, _) = notify::start(notify::Setup {
        db: s.db.clone(),
        gate: Gate::new(true),
        page: None,
        changes: writer.handle().subscribe().unwrap(),
        put: Box::new(move |open| {
            *put.lock().unwrap() = open;
            Ok(())
        }),
        clock: foreman::cmd_job::now,
        times,
    });
    (running.unwrap(), alert)
}

/// 編輯器存檔會先清空再寫：空了一下又寫回同一個網址，不是新的一次。
#[test]
fn a_file_emptied_while_saving_does_not_say_it_again() {
    let s = Site::new("emptied");
    let writer = s.writer();
    let url = s.chat.url("A", TOKEN);
    s.paste(&url);
    let (running, _) = started_fast(&s, &writer);
    s.chat.wait(1, "接好了");
    let state = || std::fs::read_to_string(s.beside("-notify.json")).unwrap_or_default();
    until("記下說過", || state().contains("\"hello\":false"), state);
    s.paste("");
    std::thread::sleep(Duration::from_secs(1));
    s.paste(&url);
    std::thread::sleep(Duration::from_secs(1));
    assert_eq!(s.chat.got().len(), 1, "{:#?}", s.chat.got());
    running.finish(exit::OK);
}

#[test]
fn one_failed_read_does_not_say_it_again() {
    let s = Site::new("reread");
    let writer = s.writer();
    s.at_gate(&writer);
    s.paste(&s.chat.url("A", TOKEN));
    let (running, _) = started_fast(&s, &writer);
    s.chat.wait(1, "第一則");
    let conn = rusqlite::Connection::open(&s.db).unwrap();
    conn.busy_timeout(LIMIT).unwrap();
    conn.execute_batch(
        "PRAGMA foreign_keys = OFF; PRAGMA legacy_alter_table = ON; ALTER TABLE jobs RENAME TO jobs_away;",
    )
    .unwrap();
    std::thread::sleep(Duration::from_millis(500));
    conn.execute_batch("ALTER TABLE jobs_away RENAME TO jobs;")
        .unwrap();
    std::thread::sleep(Duration::from_secs(1));
    assert_eq!(s.chat.got().len(), 1, "{:#?}", s.chat.got());
    running.finish(exit::OK);
}

#[test]
fn the_two_troubles_are_remembered_apart() {
    let s = Site::new("troubles");
    let writer = s.writer();
    s.chat.code.store(500, Ordering::SeqCst);
    s.paste(&s.chat.url("A", TOKEN));
    let (running, alert) = started_fast(&s, &writer);
    let said = || alert.lock().unwrap().clone();
    let why = || format!("{:?}", said());
    let says = |word: &str| said().is_some_and(|a| a.contains(word));
    s.chat.wait(4, "試滿四次");
    until("回 500 的提醒", || says("回 500"), why);
    let state = s.beside("-notify.json");
    until(
        "狀態檔占住",
        || {
            let _ = std::fs::remove_file(&state);
            std::fs::create_dir(&state).is_ok()
        },
        why,
    );
    let job = s.at_gate(&writer);
    until("寫不進去的提醒", || says("寫不進去"), why);
    store_common::drop_job(&writer.handle(), job, "不做了", Actor::Program).unwrap();
    std::thread::sleep(Duration::from_millis(500));
    std::fs::remove_dir(&state).unwrap();
    until("回到回 500", || says("回 500"), why);
    assert_eq!(s.chat.got().len(), 4, "{:#?}", s.chat.got());
    running.finish(exit::OK);
}

#[test]
fn only_a_clean_exit_counts_as_your_own_stop() {
    for (code, own) in [(exit::TRY_AGAIN, false), (exit::OK, true)] {
        let s = Site::new(&format!("code-{code}"));
        let writer = s.writer();
        s.paste(&s.chat.url("A", TOKEN));
        let (running, _) = started_fast(&s, &writer);
        s.chat.wait(1, "接好了");
        running.finish(code);
        let text = std::fs::read_to_string(s.beside("-notify.json")).unwrap();
        let saved: serde_json::Value = serde_json::from_str(&text).unwrap();
        assert_eq!(!saved["stopped"].is_null(), own, "{code} {text}");
    }
}

#[test]
fn a_swapped_in_file_is_tightened_too() {
    let s = Site::new("swap");
    let writer = s.writer();
    let url = s.chat.url("A", TOKEN);
    s.paste(&url);
    let mut times = Times::normal();
    // 兩秒醒一次：換檔要在同一次醒來的間隔裡做完，兩次看到的才是「都放寬著」的兩個檔。
    times.wake = 2_000;
    let (running, _) = notify::start(notify::Setup {
        db: s.db.clone(),
        gate: Gate::new(true),
        page: None,
        changes: writer.handle().subscribe().unwrap(),
        put: Box::new(|_| Ok(())),
        clock: foreman::cmd_job::now,
        times,
    });
    s.chat.wait(1, "接好了");
    let file = s.beside("-chat-webhook");
    let mode = |p: &Path| std::fs::metadata(p).unwrap().permissions().mode() & 0o777;
    let open_up = |p: &Path| {
        std::fs::set_permissions(p, std::fs::Permissions::from_mode(0o644)).unwrap();
    };
    open_up(&file);
    until("收緊", || mode(&file) == 0o600, String::new);
    let fresh = s.dir.join("fresh");
    std::fs::write(&fresh, &url).unwrap();
    open_up(&fresh);
    std::fs::rename(&fresh, &file).unwrap();
    assert_eq!(mode(&file), 0o644);
    until("換上的也收緊", || mode(&file) == 0o600, String::new);
    running.unwrap().finish(exit::OK);
}

#[test]
fn curl_does_not_read_your_curlrc() {
    let s = Site::new("curlrc");
    let trace = s.dir.join("curl-trace");
    let rc = format!("trace-ascii = \"{}\"\n", trace.display());
    std::fs::write(s.dir.join(".curlrc"), rc).unwrap();
    s.paste(&s.chat.url("A", TOKEN));
    let fm = s.run(300);
    s.chat.wait(1, "接好了");
    fm.stop();
    assert!(!trace.exists(), "讀了 .curlrc，送的內容與網址被抄一份");
}

#[test]
fn down_does_not_print_a_bad_webhook() {
    let s = Site::new("down-bad");
    s.paste(&format!("https://example.com/{TOKEN}"));
    // 印出來的字有沒有記號字，`notify_down` 自己查。
    let (code, said, _) = notify_down(&s, "failed");
    assert_eq!(code, exit::BAD_INPUT, "{said}");
}

/// 叫一次 `foreman notify down`，前面放一支問到的狀態是 `state` 的假 `systemctl`（空字串是一直連不上系統）。
/// 回（結束碼, 印的字, 問了系統幾次）。
fn notify_down(s: &Site, state: &str) -> (u8, String, usize) {
    let answer = if state.is_empty() {
        "echo 'Transport endpoint is not connected' >&2; exit 1".to_string()
    } else {
        format!("echo ActiveState={state}")
    };
    let asked = s.dir.join("asked");
    let _ = std::fs::remove_file(&asked);
    exec_file::write(
        &s.dir.join("bin/systemctl"),
        &format!("#!/bin/sh\necho x >> '{}'\n{answer}\n", asked.display()),
    );
    let out = Command::new(env!("CARGO_BIN_EXE_foreman"))
        .args(["notify", "down", "--name", "fm", "--db"])
        .arg(&s.db)
        .env("PATH", s.path())
        .env("FOREMAN_TEST_NOTIFY_SPEED", "100")
        .output()
        .unwrap();
    let said = [out.stdout, out.stderr].concat();
    let said = String::from_utf8_lossy(&said).into_owned();
    assert!(!said.contains(TOKEN), "印出收訊網址：{said}");
    let asked = std::fs::read_to_string(&asked).map_or(0, |t| t.lines().count());
    let code = u8::try_from(out.status.code().unwrap()).unwrap();
    (code, said, asked)
}

#[test]
fn down_is_told_once_and_only_when_it_is_really_down() {
    let s = Site::new("down");
    assert_eq!(
        notify_down(&s, "failed"),
        (exit::OK, String::new(), 0),
        "沒網址"
    );
    s.paste(&s.chat.url("A", TOKEN));
    // 換版重起、有人自己另外開著一支：都不是停了。
    assert_eq!(notify_down(&s, "active").0, exit::OK);
    assert_eq!(notify_down(&s, "activating").0, exit::OK);
    let sock = foreman::inbox::serve::sock_path(&s.db);
    let other = std::os::unix::net::UnixListener::bind(&sock).unwrap();
    assert_eq!(notify_down(&s, "failed").0, exit::OK);
    assert_eq!(s.chat.got(), Vec::<String>::new());
    drop(other);
    std::fs::remove_file(&sock).unwrap();

    // 一直問不到系統：問滿三次照送。
    let (code, said, asked) = notify_down(&s, "");
    assert_eq!((code, asked), (exit::OK, 3), "{said}");
    assert_eq!(
        s.chat.got(),
        ["foreman 停了，不會自己起來，工作都停在原地。請編輯器裡的 AI 看它為什麼停。"]
    );
    // 之後沒有再起來過就不再說；起來過又停就再說。
    let alive = |at: Millis| {
        let saved = format!(
            r#"{{"format":1,"space":"x","hello":false,"told":{{}},"alive":{at},"stops":{{"count":0,"last":null}},"stopped":null,"last_sent":null,"last_stop_sent":null}}"#
        );
        std::fs::write(s.beside("-notify.json"), saved).unwrap();
    };
    alive(foreman::cmd_job::now() - 60_000);
    assert_eq!(notify_down(&s, "failed").0, exit::OK);
    assert_eq!(s.chat.got().len(), 1, "同一次停下又說了");
    alive(foreman::cmd_job::now() + 60_000);
    assert_eq!(notify_down(&s, "inactive").0, exit::OK);
    assert_eq!(s.chat.got().len(), 2);

    alive(foreman::cmd_job::now() + 60_000);
    s.chat.code.store(500, Ordering::SeqCst);
    let (code, said, _) = notify_down(&s, "failed");
    assert_eq!((code, s.chat.got().len()), (exit::TRY_AGAIN, 5), "{said}");
    s.chat.code.store(404, Ordering::SeqCst);
    let (code, said, _) = notify_down(&s, "failed");
    assert_eq!((code, s.chat.got().len()), (exit::BAD_INPUT, 6), "{said}");
}
