//! 這一版附的步驟表還沒發布時，頁頂會說；照貼那行就發布得了，發布完提醒自己收掉。
//!
//! 邊界：真的 `tables/`、真的資料檔、編好的執行檔。「舊的現行版」是附的那份在提示詞尾巴多一個字。
//! 1. 收進執行檔的每一份跟資料夾裡的凍結出來一樣，資料夾多一份就要多一份。
//! 2. 什麼時候提醒、寫哪一種：直接給 `Shipped` 時間與資料檔，不起控制程式。判斷裡每個條件拿掉一個都有一支紅。
//! 3. `table publish --shipped`：發布的是附的那份、照給的順序、一份沒成就停、打錯字什麼都不發布。
//! 4. 真的 `foreman run`（假 AI）：兩種提醒各從資料檔拿原文，照畫面的樣子接上後面那段字，整段貼給 bash 跑，
//!    在沒有 repo 的資料夾裡也發布得了，提醒不用重開就收掉。
//!
//! 保護不到：畫面放不放得下（人看截圖）；執行檔的修改時間不照安裝時間走的情形（見 `shipped.rs` 檔頭「刻意不處理」）。
#![allow(clippy::unwrap_used, clippy::expect_used)]

mod store_common;
mod worker_common;

use foreman::cmd_table::read_under;
use foreman::shipped::{LOOK, Shipped, freeze_one, names};
use foreman::store::read::Reader;
use foreman::store::writer::{Handle, Writer};
use foreman::store::{ALERT_TABLES, AlertWrite, By, DropTrial, Millis, Publish, Words};
use foreman_core::snapshot::{Snapshot, freeze};
use rusqlite::Connection;
use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};
use store_common::{NOW, ticking_clock};
use worker_common::{Running, exec_file, wait_until_or};

const LIMIT: Duration = Duration::from_secs(60);

fn tables() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tables")
}

/// 從資料夾讀 `name` 那份凍結；`more` 接在步驟表檔後面，`prompt` 接在每個提示詞後面。
fn from_folder(name: &str, more: &str, prompt: &str) -> Snapshot {
    let text = std::fs::read_to_string(tables().join(format!("{name}.toml"))).unwrap() + more;
    let read = |rel: &str| {
        let body = read_under(&tables(), rel)?;
        Ok(if rel.ends_with(".md") {
            body + prompt
        } else {
            body
        })
    };
    freeze(&text, &read).unwrap().0
}

/// 附的那一份。
fn shipped(name: &str) -> Snapshot {
    freeze_one(name).unwrap().0
}

/// 內容不同的一份（提示詞多一個字）。
fn changed(name: &str) -> Snapshot {
    from_folder(name, "", "舊")
}

fn publish(h: &Handle, snapshot: Snapshot, trial: bool) {
    let why = Words::new("測試").unwrap();
    let p = Publish {
        snapshot,
        trial,
        why,
    };
    h.publish_table(p, By::Cli).unwrap();
}

/// 開著的提醒：（哪一種, 原文, 開始時間）。
fn open_alerts(db: &Path) -> Vec<(String, String, Millis)> {
    let sql = "SELECT subject, raw, since FROM alerts WHERE kind = ?1 AND cleared_at IS NULL ORDER BY subject";
    let conn = Connection::open(db).unwrap();
    let mut stmt = conn.prepare(sql).unwrap();
    stmt.query_map([ALERT_TABLES], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))
        .unwrap()
        .collect::<Result<_, _>>()
        .unwrap()
}

/// 比一次、把提醒真的寫進資料檔。
fn look(s: &mut Shipped, h: &Handle, at: Instant) {
    let mut put = |subject: &str, open: Option<String>| {
        let (kind, subject) = (ALERT_TABLES.to_string(), subject.to_string());
        let w = match open {
            Some(raw) => AlertWrite::Set { kind, subject, raw },
            None => AlertWrite::Clear { kind, subject },
        };
        h.alert(w).map(drop).map_err(|e| e.to_string())
    };
    assert_eq!(s.patrol(at, &mut put), Vec::<String>::new());
}

/// 執行檔比每次發布都新：現行的都是裝之前發布的。
const LATER: Option<Millis> = Some(NOW + 1_000_000_000);

/// 開控制程式後第一次比完，頁頂有哪幾則：（哪一種, 原文）。
fn first_look(db: &Path, h: &Handle, built: Option<Millis>) -> Vec<(String, String)> {
    let (mut s, bad) = Shipped::new("/opt/foreman", db, None, built);
    assert_eq!(bad, Vec::<String>::new());
    look(&mut s, h, Instant::now());
    let open = open_alerts(db);
    open.into_iter()
        .map(|(which, raw, _)| (which, raw))
        .collect()
}

fn setup(test: &str) -> (PathBuf, Writer) {
    let db = store_common::temp_dir(test).join("foreman.db");
    let writer = Writer::open(&db, ticking_clock()).unwrap();
    (db, writer)
}

#[test]
fn every_table_in_the_folder_is_built_in_unchanged() {
    let mut in_folder = BTreeSet::new();
    for entry in std::fs::read_dir(tables()).unwrap() {
        let name = entry.unwrap().file_name().into_string().unwrap();
        in_folder.extend(name.strip_suffix(".toml").map(str::to_string));
    }
    // 查專案那張不准發布（README〈接專案〉）。
    assert!(in_folder.remove("project-check"));
    // 補問以後怎麼防那張由控制程式自己開，也不發布（README〈避免再犯〉）。
    assert!(in_folder.remove("prevent-ask"));
    let have: BTreeSet<String> = names().iter().map(ToString::to_string).collect();
    assert_eq!(have, in_folder);
    assert!(freeze_one("project-check").is_err());
    assert!(freeze_one("prevent-ask").is_err());

    for name in names() {
        let (snapshot, frozen) = freeze_one(name).unwrap();
        assert_eq!(snapshot, from_folder(name, "", ""), "{name}");
        // 提醒與發布都拿檔名當表名查登記，兩個不同就永遠比不到。
        assert_eq!(frozen.table.name, name);
    }
    // 先發布改版工作自己用的，後面幾份開的改版工作才用得到新的。
    assert_eq!(names()[0], "upgrade");
}

#[test]
fn says_which_tables_are_not_published_yet() {
    let (db, w) = setup("shipped-new");
    let h = w.handle();
    // 沒發布過的不提醒；一樣的、只差步驟表檔裡註解的也不提醒。
    assert_eq!(first_look(&db, &h, LATER), []);
    publish(&h, shipped("topic"), false);
    publish(&h, from_folder("report", "\n# 只多一行註解\n", ""), false);
    assert_eq!(first_look(&db, &h, LATER), []);

    // 提示詞差一個字就算不同；`upgrade` 排最前。
    for name in ["code-change", "small-fix", "upgrade"] {
        publish(&h, changed(name), false);
    }
    let raw = "步驟表改好了還沒發布：upgrade、code-change、small-fix。新工作還在照舊的走。\
               有做到一半的舊工作時，會另開工作讓 AI 判斷要不要換，有空看再貼。要發布，在終端機貼：\
               /opt/foreman table publish --shipped upgrade code-change small-fix \
               --why '發布這一版附的步驟表' # 整行照貼";
    let new = || vec![("new".to_string(), raw.to_string())];
    assert_eq!(first_look(&db, &h, LATER), new());
    // 執行檔的時間讀不到時照樣提醒。
    assert_eq!(first_look(&db, &h, None), new());
}

#[test]
fn a_current_version_that_may_be_newer_is_not_called_unpublished() {
    // 附的那份以前當過現行的，後來換成別的：執行檔再新也不寫「還沒發布」。
    let (db, w) = setup("shipped-was-current");
    let h = w.handle();
    publish(&h, shipped("topic"), false);
    publish(&h, changed("topic"), false);
    let other = vec![(
        "other".to_string(),
        "步驟表 topic（現行第 2 版）現行的跟這一版程式附的不同，現行的可能比較新。\
         要繼續用現行的就不用理，下次換版會重算。要換成程式附的那份，在終端機貼：\
         /opt/foreman table publish --shipped topic --why '換成這一版附的步驟表' # 整行照貼"
            .to_string(),
    )];
    assert_eq!(first_look(&db, &h, LATER), other);

    // 附的從沒發布過，但現行的是執行檔裝好之後才發布的。
    let (db, w) = setup("shipped-after-install");
    let h = w.handle();
    publish(&h, changed("topic"), false);
    publish(&h, changed("report"), false);
    let got = first_look(&db, &h, Some(NOW - 1));
    assert_eq!(got.len(), 1, "{got:?}");
    assert_eq!(got[0].0, "other");
    assert!(
        got[0].1.starts_with(
            "步驟表 report（現行第 1 版）、topic（現行第 1 版）現行的跟這一版程式附的不同，"
        ),
        "{got:?}"
    );
    // 同一份資料檔，執行檔是發布之後才裝的：那就是還沒發布。
    let got = first_look(&db, &h, LATER);
    assert_eq!(got.len(), 1, "{got:?}");
    assert_eq!(got[0].0, "new");
}

/// 看的是現行版最近一次成為現行版的時間，不是第一次。
#[test]
fn publishing_an_old_version_again_counts_as_recent() {
    let (db, w) = setup("shipped-again");
    let h = w.handle();
    publish(&h, changed("topic"), false);
    publish(&h, from_folder("topic", "", "另一份"), false);
    let between = Reader::open(&db)
        .unwrap()
        .table_mark("topic", "")
        .unwrap()
        .unwrap()
        .current_at
        + 1;
    publish(&h, changed("topic"), false);
    let got = first_look(&db, &h, Some(between));
    assert_eq!(got.len(), 1, "{got:?}");
    assert_eq!(got[0].0, "other");
    assert!(got[0].1.contains("topic（現行第 1 版）"), "{got:?}");
}

#[test]
fn a_trial_of_the_shipped_one_is_quiet_until_it_is_dropped() {
    let (db, w) = setup("shipped-trial");
    let h = w.handle();
    publish(&h, changed("topic"), false);
    publish(&h, shipped("topic"), true);
    assert_eq!(first_look(&db, &h, LATER), []);
    // 試的是別份：附的這份還是沒人處理。
    publish(&h, from_folder("topic", "", "另一份"), true);
    assert_eq!(first_look(&db, &h, LATER)[0].0, "new");
    // 取消試用之後，試用過不算當過現行版，寫的是「還沒發布」。
    publish(&h, shipped("topic"), true);
    assert_eq!(first_look(&db, &h, LATER), []);
    let (name, why) = ("topic".to_string(), Words::new("不試了").unwrap());
    h.drop_trial(DropTrial { name, why }, By::Cli).unwrap();
    let got = first_look(&db, &h, LATER);
    assert_eq!(got.len(), 1, "{got:?}");
    assert_eq!(got[0].0, "new");
}

/// 重開後「幾分鐘前開始」不歸零；關著時發布了，重開就收掉；開著時發布了，下一次比就收掉。
#[test]
fn restart_keeps_the_start_time_and_publishing_clears_it() {
    let (db, w) = setup("shipped-restart");
    let h = w.handle();
    publish(&h, changed("topic"), false);
    publish(&h, changed("report"), false);
    first_look(&db, &h, LATER);
    let before = open_alerts(&db);
    assert_eq!(before.len(), 1);
    first_look(&db, &h, LATER);
    assert_eq!(open_alerts(&db), before);

    // 開著：不到 `LOOK` 不比，到了就換掉原文，開始時間照舊。
    let (mut s, _) = Shipped::new("/opt/foreman", &db, None, LATER);
    let at = Instant::now();
    look(&mut s, &h, at);
    publish(&h, shipped("report"), false);
    look(&mut s, &h, at + LOOK / 2);
    assert_eq!(open_alerts(&db), before);
    look(&mut s, &h, at + LOOK);
    let after = open_alerts(&db);
    assert!(after[0].1.starts_with("步驟表改好了還沒發布：topic。"));
    assert_eq!(after[0].2, before[0].2);

    // 關著時發布。
    publish(&h, shipped("topic"), false);
    assert_eq!(first_look(&db, &h, LATER), []);
}

/// 寫不進去、讀不了都只印一次、下一次照樣再試；讀不了時不動提醒。
#[test]
fn failures_are_said_once_and_tried_again() {
    let (db, w) = setup("shipped-fail");
    publish(&w.handle(), changed("topic"), false);
    let (mut s, _) = Shipped::new("/opt/foreman", &db, None, LATER);
    let at = Instant::now();
    let mut tried = 0;
    let mut refuse = |_: &str, _: Option<String>| {
        tried += 1;
        Err("寫不進去".to_string())
    };
    assert_eq!(s.patrol(at, &mut refuse), ["寫不進去"]);
    assert_eq!(s.patrol(at + LOOK, &mut refuse), Vec::<String>::new());
    assert_eq!(tried, 4, "兩則各交兩次");
    look(&mut s, &w.handle(), at + LOOK * 2);
    assert_eq!(open_alerts(&db).len(), 1);

    let gone = db.with_file_name("gone.db");
    let (mut s, _) = Shipped::new("/opt/foreman", &gone, None, LATER);
    let mut never = |_: &str, _: Option<String>| panic!("讀不了還動了提醒");
    let said = s.patrol(at, &mut never);
    assert_eq!(said.len(), 1, "{said:?}");
    assert!(said[0].starts_with("比不了附的步驟表發布了沒有："));
    assert_eq!(s.patrol(at + LOOK, &mut never), Vec::<String>::new());
}

/// 一個沒有 repo 的資料夾，`HOME` 也在裡面。
struct Site {
    dir: PathBuf,
    db: PathBuf,
}

impl Site {
    fn new(test: &str) -> Site {
        let dir = worker_common::temp_dir(test).canonicalize().unwrap();
        for sub in ["home", "empty", "app here"] {
            std::fs::create_dir(dir.join(sub)).unwrap();
        }
        let db = dir.join("my data.db");
        Site { dir, db }
    }

    fn env(&self, program: impl AsRef<std::ffi::OsStr>) -> Command {
        let mut c = Command::new(program);
        c.env("HOME", self.dir.join("home"))
            .env("FOREMAN_TEST_AS", "person")
            .env_remove("XDG_DATA_HOME")
            .current_dir(self.dir.join("empty"))
            .stdin(Stdio::null());
        c
    }

    fn done(mut c: Command) -> (Option<i32>, String, String) {
        let o = c.output().unwrap();
        (
            o.status.code(),
            String::from_utf8(o.stdout).unwrap(),
            String::from_utf8(o.stderr).unwrap(),
        )
    }

    fn run(&self, args: &[&str]) -> (Option<i32>, String, String) {
        let mut c = self.env(env!("CARGO_BIN_EXE_foreman"));
        c.args(args).arg("--db").arg(&self.db);
        Site::done(c)
    }

    /// 直接寫資料檔發布幾份內容不同的（控制程式還沒開）。
    fn publish_changed(&self, names: &[&str]) {
        let w = Writer::open(&self.db, foreman::cmd_job::clock()).unwrap();
        for name in names {
            publish(&w.handle(), changed(name), false);
        }
    }

    fn current(&self, name: &str) -> i64 {
        let reader = Reader::open(&self.db).unwrap();
        reader.table_state(name).unwrap().unwrap().0
    }

    /// 現行版就是附的那份。
    fn is_shipped(&self, name: &str) -> bool {
        let reader = Reader::open(&self.db).unwrap();
        let fingerprint = shipped(name).fingerprint;
        let mark = reader.table_mark(name, &fingerprint).unwrap().unwrap();
        mark.this == Some(mark.current)
    }
}

#[test]
fn publish_shipped_takes_names_in_order_and_stops_at_the_first_failure() {
    let s = Site::new("shipped-cli");
    let why = ["--why", "換新"];
    let publish = |more: &[&str]| s.run(&[&["table", "publish", "--shipped"], more, &why].concat());

    // 打錯字：連打對的那份也不發布，並列出有哪些。
    let (code, _, err) = publish(&["topic", "topics"]);
    assert_eq!(code, Some(2), "{err}");
    assert!(err.contains("沒有附「topics」這份步驟表，有的是：upgrade、code-change"));
    assert!(!s.db.exists());
    let (code, _, err) = publish(&["project-check"]);
    assert_eq!(code, Some(2), "{err}");
    let (code, _, err) = publish(&["topic", "tables/topic.toml"]);
    assert_eq!(code, Some(2), "檔案不能一起給：{err}");
    let (code, _, err) = publish(&[]);
    assert_eq!(code, Some(2), "{err}");
    assert!(err.contains("--shipped 後面要接表名"), "{err}");
    let (code, _, err) = s.run(&["table", "publish", "--shipped", "topic"]);
    assert_eq!(code, Some(2), "{err}");
    assert!(err.contains("要給 --why"), "{err}");
    for other in [
        &["drop-trial", "topic"][..],
        &["list"],
        &["diff", "topic", "1", "2"],
    ] {
        let (code, _, err) = s.run(&[&["table"], other, &["--shipped"]].concat());
        assert_eq!(code, Some(2), "{err}");
        assert!(err.contains("不收 --shipped"), "{err}");
    }

    let (code, out, err) = publish(&["topic", "report"]);
    assert_eq!(code, Some(0), "{out}{err}");
    let said: Vec<&str> = out.lines().collect();
    assert_eq!(said.len(), 2, "{out}");
    assert!(said[0].starts_with("發布了：topic 表第 1 版"), "{out}");
    assert!(said[1].starts_with("發布了：report 表第 1 版"), "{out}");
    assert!(s.is_shipped("topic") && s.is_shipped("report"));

    // 中間那份沒成（還沒有現行版不能先試用）：前一份留著，後一份不做。
    s.publish_changed(&["topic", "report"]);
    let (code, out, _) = publish(&["topic", "small-fix", "report", "--trial"]);
    assert_eq!(code, Some(1), "{out}");
    let state = |name| Reader::open(&s.db).unwrap().table_state(name).unwrap();
    assert_eq!(state("topic"), Some((2, Some(1))));
    assert_eq!(state("small-fix"), None);
    assert_eq!(state("report"), Some((2, None)));
}

/// 起 `program run`，等到 `which` 那則亮了，照畫面的樣子整段貼給 bash，等它自己收掉。回那則的原文。
fn paste_what_the_page_says(s: &Site, program: &Path, which: &str) -> String {
    let log = s.dir.join("run.log");
    let file = std::fs::File::create(&log).unwrap();
    let mut c = s.env(program);
    c.args(["run", "--web-port", "0", "--every", "100", "--db"])
        .arg(&s.db)
        .arg("--tables")
        .arg(s.dir.join("empty"))
        .stderr(file.try_clone().unwrap())
        .stdout(file);
    let run = Running(c.spawn().unwrap());
    let said = || std::fs::read_to_string(&log).unwrap();
    // 控制程式建好資料檔的新結構之前，讀的那一邊開不了，所以先等它巡起來。
    wait_until_or(LIMIT, "巡查開始", || said().contains("巡查開始"), said);
    wait_until_or(LIMIT, "提醒亮了", || !open_alerts(&s.db).is_empty(), said);
    let open = open_alerts(&s.db);
    assert_eq!(open.len(), 1, "{open:?}");
    assert_eq!(open[0].0, which, "{open:?}");
    let raw = open[0].1.clone();

    // 網頁接的字（web/js/text.js）。
    let page = format!("{raw}（3 分鐘前開始）");
    let (_, line) = page.split_once("在終端機貼：").unwrap();
    let mut bash = s.env("bash");
    bash.args(["-c", line]);
    let (code, out, err) = Site::done(bash);
    assert_eq!(code, Some(0), "{line}\n{out}{err}");
    let gone = || open_alerts(&s.db).is_empty();
    wait_until_or(LIMIT, "發布完提醒自己收掉", gone, said);
    assert!(run.stop().success());
    raw
}

#[test]
fn pasting_the_line_publishes_what_the_new_program_ships() {
    let s = Site::new("shipped-paste-new");
    s.publish_changed(&["small-fix", "code-change"]);
    // 複製出來的那支比剛剛的發布新，等於發布之後才換上的新版；路徑帶空白也要貼得過。
    let program = s.dir.join("app here/foreman");
    exec_file::copy(Path::new(env!("CARGO_BIN_EXE_foreman")), &program);
    let raw = paste_what_the_page_says(&s, &program, "new");
    assert!(raw.starts_with("步驟表改好了還沒發布：code-change、small-fix。"));
    assert!(raw.contains(&format!("'{}' table publish", program.display())));
    for name in ["code-change", "small-fix"] {
        assert_eq!(s.current(name), 2);
        assert!(s.is_shipped(name), "{name}");
    }
}

#[test]
fn pasting_the_line_replaces_a_version_published_after_install() {
    let s = Site::new("shipped-paste-other");
    s.publish_changed(&["topic"]);
    // 編好的那支比剛剛的發布舊。
    let program = Path::new(env!("CARGO_BIN_EXE_foreman"));
    let raw = paste_what_the_page_says(&s, program, "other");
    assert!(raw.starts_with("步驟表 topic（現行第 1 版）現行的跟這一版程式附的不同"));
    assert_eq!(s.current("topic"), 2);
    assert!(s.is_shipped("topic"));
}

/// 一般工作與小修：審程式那格後面都有一定會走到、排在合併之前的等檢查，「只差檢查有沒有過」的條件由它回答。
/// 交接都交剩下的事（程式查過的那幾條列在它的題目裡），逐條判的只有一般工作。
#[test]
fn both_code_tables_let_the_ci_step_answer() {
    for (name, judges_again) in [("code-change", true), ("small-fix", false)] {
        let table = foreman_core::table::parse(
            &std::fs::read_to_string(tables().join(format!("{name}.toml"))).unwrap(),
        )
        .unwrap();
        let at = |id: &str| table.steps.iter().position(|s| s.id == id).unwrap();
        let checks = |id: &str| {
            matches!(
                &table.steps[at(id)].body,
                foreman_core::table::Body::Ai { checks_criteria, .. } if *checks_criteria
            )
        };
        let answers = |id: &str| foreman_core::table::ci_answers(&table, at(id));
        assert!(checks("code-review") && answers("code-review"), "{name}");
        assert!(!answers("handoff"), "{name}：合併之後沒有等檢查了");
        assert!(table.steps[at("handoff")].gives_leftovers(), "{name}");
        assert_eq!(checks("handoff"), judges_again, "{name}");
    }
}
