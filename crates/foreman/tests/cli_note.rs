//! `foreman note`：帶使用者一次看完一組記下的事、劃掉、記成開成哪件工作。
//!
//! 說明是寫給 AI 照做的，裡面的指令錯一個字就整段白談，所以每一道都代入樣本值真的跑；網頁〔帶我討論〕複製的那句
//! （`web/js/work-notes.js` 的 `talkLine`，引號照 `shell` 一律加單引號）也照同一個樣子真的跑一次。
//! 邊界：資料檔、指令是真的；資料檔放在有空白的資料夾，照貼的指令要引號才跑得成。控制程式開著那支由測試行程
//! 拿寫入權、開真的通道扮（`Inbox::open`），其他沒開（指令自己寫）。
#![allow(clippy::unwrap_used, clippy::expect_used)]

mod store_common;

use foreman::inbox::serve::Inbox;
use foreman::store::notes::{NoteDone, NoteWrite};
use foreman::store::read::Reader;
use foreman::store::writer::{Handle, Writer};
use foreman::store::{By, JobId, NO_PROJECT, Project, Publish, Words};
use foreman::web::pair::Pairing;
use foreman::worker::gate::Gate;
use foreman_core::snapshot;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::Arc;
use store_common::{clock, dump, mark_checked, new_job, temp_dir};

const EXE: &str = env!("CARGO_BIN_EXE_foreman");

fn cli_as(who: &str, db: &Path, args: &[&str]) -> (Option<i32>, String) {
    let out = Command::new(EXE)
        .arg("note")
        .args(args)
        .arg("--db")
        .arg(db)
        .env("FOREMAN_TEST_AS", who)
        .output()
        .unwrap();
    let all = [out.stdout, out.stderr].concat();
    (out.status.code(), String::from_utf8(all).unwrap())
}

fn cli(db: &Path, args: &[&str]) -> String {
    let (code, said) = cli_as("person", db, args);
    assert_eq!(code, Some(0), "{args:?}：{said}");
    said
}

/// 照 `sh` 的單引號包起來（跟網頁的 `shell` 同一種寫法）。
fn quoted(s: &str) -> String {
    format!("'{}'", s.replace('\'', "'\\''"))
}

fn sh(who: &str, line: &str) -> (Option<i32>, String) {
    let out = Command::new("sh")
        .args(["-c", line])
        .env("FOREMAN_TEST_AS", who)
        .output()
        .unwrap();
    let told = String::from_utf8([out.stdout, out.stderr].concat()).unwrap();
    (out.status.code(), told)
}

struct Site {
    db: PathBuf,
    /// 編號 C902 的那件工作。
    job: JobId,
    /// findmybook 那組的四條，照記的順序；第一條全文有兩行。
    mine: [i64; 4],
    /// 不分專案那組的一條。
    loose: i64,
}

fn project(name: &str) -> Project {
    Project {
        name: name.to_string(),
        path: format!("/work/{name}"),
        remote: Some("git@github.com:me/demo.git".to_string()),
        branch: "main".to_string(),
        checks: Some("checks.sh".to_string()),
        ui_paths: None,
        lessons: None,
        pick: None,
        pr_title: None,
        keep_running: None,
        only_you: None,
        merge_behind: false,
    }
}

fn publish(h: &Handle, table: &str) {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tables");
    let text = std::fs::read_to_string(dir.join(format!("{table}.toml"))).unwrap();
    let read = |rel: &str| foreman::cmd_table::read_under(&dir, rel);
    let (snapshot, _) = snapshot::freeze(&text, &read).unwrap();
    let p = Publish {
        snapshot,
        trial: false,
        why: Words::new("第一版").unwrap(),
    };
    h.publish_table(p, By::Cli).unwrap();
}

fn add(h: &Handle, text: &str, project: Option<&str>) -> i64 {
    let w = NoteWrite::Add {
        text: text.to_string(),
        project: project.map(str::to_string),
        by: By::Web,
    };
    match h.note(w).unwrap() {
        NoteDone::Done(id) => id,
        other => panic!("記「{text}」該收，回了 {other:?}"),
    }
}

/// findmybook 查過、改得了程式，小修與改程式兩張表發布了；四條 findmybook、一條不分專案、一件 C902。
fn filled(name: &str) -> Site {
    let dir = temp_dir(name).join("資料 檔");
    std::fs::create_dir_all(&dir).unwrap();
    let db = dir.join("foreman.db");
    let w = Writer::open(&db, clock()).unwrap();
    let h = w.handle();
    h.set_project(project("findmybook"), By::Cli).unwrap();
    for table in ["small-fix", "code-change"] {
        publish(&h, table);
    }
    let mine = [
        "藏書地圖在平板橫放時，圖例會蓋到櫃位\n店員說下午最常遇到",
        "店員版字級太小，站著看不清楚",
        "搜尋結果要標有沒有庫存",
        "書目頁加上封面",
    ]
    .map(|t| add(&h, t, Some("findmybook")));
    let loose = add(&h, "地圖要不要換一家", None);
    let job = h.open_job(new_job("藏書地圖")).unwrap();
    drop(h);
    drop(w);
    mark_checked(&db, "findmybook");
    let conn = rusqlite::Connection::open(&db).unwrap();
    let sql = "INSERT INTO job_codes (job_id, letter, num) VALUES (?1, 'C', 902)";
    conn.execute(sql, [job]).unwrap();
    Site {
        db,
        job,
        mine,
        loose,
    }
}

/// 還在清單上的號碼。
fn open_ids(db: &Path) -> Vec<i64> {
    let all = Reader::open(db).unwrap().notes().unwrap();
    all.iter().map(|n| n.id).collect()
}

/// (狀態, 開成哪件)。
fn state(db: &Path, note: i64) -> (String, Option<i64>) {
    let conn = rusqlite::Connection::open(db).unwrap();
    let sql = "SELECT state, job_id FROM notes WHERE id = ?1";
    conn.query_row(sql, [note], |r| Ok((r.get(0)?, r.get(1)?)))
        .unwrap()
}

/// 先印帶談做法，再只印指定那組每條的全文與出處；都不給印全部，照專案分段、不分專案的放最後。
#[test]
fn discuss_prints_the_script_then_only_that_group() {
    let s = filled("cli-note-discuss");
    let [a, b, ..] = s.mine;
    let said = cli(&s.db, &["discuss", "--project", "findmybook"]);
    let data = said.find("下面是那一組的內容").unwrap();
    assert!(said[..data].contains("你要帶使用者把下面這組"), "{said}");
    for want in [
        "【findmybook】4 條",
        &format!("第 {a} 條　藏書地圖在平板橫放時，圖例會蓋到櫃位"),
        "       店員說下午最常遇到",
        "專案：findmybook　出處：你 ",
        &format!("第 {b} 條　店員版字級太小，站著看不清楚"),
    ] {
        assert!(said[data..].contains(want), "少了「{want}」：\n{said}");
    }
    assert!(!said.contains("地圖要不要換一家"), "{said}");
    let said = cli(&s.db, &["discuss", "--no-project"]);
    assert!(said.contains(&format!("【{NO_PROJECT}】1 條")), "{said}");
    assert!(said.contains(&format!("第 {} 條　地圖要不要換一家", s.loose)));
    assert!(!said.contains("店員版字級太小"), "{said}");
    let said = cli(&s.db, &["discuss"]);
    let (mine, loose) = (
        said.find("【findmybook】"),
        said.find(&format!("【{NO_PROJECT}】")),
    );
    assert!(mine.unwrap() < loose.unwrap(), "{said}");
    let said = cli(&s.db, &["discuss", "--project", "沒有這個"]);
    assert!(said.ends_with("沒有還沒開成工作的事。\n"), "{said}");
}

/// 網頁〔帶我討論〕複製的那句，照貼到終端機就跑得出那一組（資料檔路徑有空白）。
#[test]
fn the_web_sentence_runs_as_written() {
    let s = filled("cli-note-web");
    let db = s.db.to_string_lossy().into_owned();
    for (which, name, want, not) in [
        (
            format!("--project {}", quoted("findmybook")),
            "findmybook",
            "書目頁加上封面",
            "地圖要不要換一家",
        ),
        (
            "--no-project".to_string(),
            NO_PROJECT,
            "地圖要不要換一家",
            "書目頁加上封面",
        ),
    ] {
        // 跟 `talkLine` 組的同一個樣子：`跑 <程式> note discuss <哪組> --db <資料檔>，照它印的…`
        let sentence = format!(
            "跑 {} note discuss {which} --db {}，照它印的帶我把 {name} 還沒開成工作的 1 條一次看完",
            quoted(EXE),
            quoted(&db)
        );
        let line = sentence.strip_prefix("跑 ").unwrap().split('，').next();
        let (code, told) = sh("editor", line.unwrap());
        assert_eq!(code, Some(0), "{sentence}：{told}");
        assert!(told.contains(want) && !told.contains(not), "{told}");
    }
}

/// 說明裡的指令（反引號包著、從這支程式開始的），照出現的順序。
fn commands(said: &str) -> Vec<String> {
    let parts = said.split('`').skip(1).step_by(2);
    let exe = quoted(EXE);
    parts
        .filter(|c| c.starts_with(EXE) || c.starts_with(&exe))
        .map(str::to_string)
        .collect()
}

/// 帶談做法裡每一道指令，代入樣本值之後編輯器裡的 AI 都跑得成，劃掉、記成開成真的寫到。
#[test]
fn every_command_in_the_script_runs() {
    let s = filled("cli-note-script");
    let said = cli(&s.db, &["discuss", "--project", "findmybook"]);
    let all = commands(&said);
    let subs: Vec<String> = all
        .iter()
        .map(|c| {
            let after = c.split(" note ").nth(1).or(c.split(" job ").nth(1));
            let words = after.unwrap().split(' ');
            let mut sub = words.filter(|w| !w.starts_with("--") && !w.contains('/'));
            sub.next().unwrap().to_string()
        })
        .collect();
    let want = [
        "search", "new", "new", "open", "open", "drop", "drop", "discuss",
    ];
    assert_eq!(subs, want, "{all:#?}");
    let mut next = s.mine.into_iter();
    for (c, sub) in all.iter().zip(&subs) {
        let mut run = c
            .replace("<這條的關鍵詞>", "地圖")
            .replace("<true 或 false>", "false")
            .replace("<新工作編號>", "C902")
            .replace("<工作編號>", "C902")
            .replace("<那邊的編號>", "C1")
            .replace("<查到的理由>", "已經做掉了");
        if run.contains("<號>") {
            run = run.replace("<號>", &next.next().unwrap().to_string());
        }
        assert!(!run.contains('<'), "還有沒代入的：{run}");
        let (code, told) = sh("editor", &run);
        // 這裡沒接舊看板：搜尋照樣印找到的，結束碼是「有來源讀不到」。
        let unread = sub == "search" && told.contains("讀不到：舊看板");
        let want = if unread { 5 } else { 0 };
        assert_eq!(code, Some(want), "{run}：{told}");
    }
    assert_eq!(
        open_ids(&s.db),
        vec![s.loose],
        "findmybook 那四條都該處理掉"
    );
    let [a, b, c, d] = s.mine;
    assert_eq!(state(&s.db, a), ("opened".to_string(), Some(s.job)));
    assert_eq!(state(&s.db, b), ("opened".to_string(), Some(s.job)));
    assert_eq!(state(&s.db, c).0, "dropped");
    assert_eq!(state(&s.db, d).0, "dropped");
}

/// 劃掉要寫理由；記成開成收 `C902` 這種編號；不在清單上的、沒有的工作不收、什麼都沒改；參數打錯印用法。
#[test]
fn drop_needs_a_why_and_open_takes_a_code() {
    let s = filled("cli-note-write");
    let [a, b, ..] = s.mine;
    let (a_, b_) = (a.to_string(), b.to_string());
    let before = dump(&s.db);
    let wrong: [&[&str]; 11] = [
        &[],
        &["what"],
        &["drop", &a_],
        &["drop", &a_, "--why", "  "],
        &["drop", "x", "--why", "做掉了"],
        &["drop", &a_, "--why", "一", "--why", "二"],
        &["open", &b_],
        &["discuss", "--project", "findmybook", "--no-project"],
        &["discuss", "--project", " "],
        &["discuss", "--why", "a"],
        &["discuss", &a_],
    ];
    for args in wrong {
        let (code, told) = cli_as("person", &s.db, args);
        assert_eq!(code, Some(2), "{args:?}：{told}");
        assert!(told.contains("用法"), "{args:?}：{told}");
    }
    assert_eq!(dump(&s.db), before);
    let said = cli(&s.db, &["drop", &a_, "--why", "已經做掉了"]);
    let want = format!(
        "記好了：第 {a} 條「藏書地圖在平板橫放時，圖例會蓋到櫃位」：劃掉了（網頁三天內拿得回來）"
    );
    assert_eq!(said.trim_end(), want);
    let (code, told) = cli_as("person", &s.db, &["drop", &a_, "--why", "再一次"]);
    assert_eq!(code, Some(1), "{told}");
    let want = format!("沒有照做：第 {a} 條：這一條已經不在清單上了；什麼都沒改");
    assert_eq!(told.trim_end(), want);
    let said = cli(&s.db, &["open", &b_, "--job", "C902"]);
    assert!(said.contains("：記成開成 C902"), "{said}");
    assert_eq!(state(&s.db, b), ("opened".to_string(), Some(s.job)));
    let before = dump(&s.db);
    for job in ["C999", "999"] {
        let loose = s.loose.to_string();
        let (code, told) = cli_as("person", &s.db, &["open", &loose, "--job", job]);
        assert_eq!(code, Some(1), "{job}：{told}");
        assert!(told.contains("沒有這件工作"), "{told}");
    }
    assert_eq!(dump(&s.db), before);
}

/// 工作裡的 AI 下的 drop、open 一律不收、資料檔沒動；編輯器裡的 AI 收；discuss 只讀，誰都能看。
#[test]
fn a_job_ai_cannot_write() {
    let s = filled("cli-note-who");
    let [a, ..] = s.mine;
    let a_ = a.to_string();
    let before = dump(&s.db);
    for args in [
        ["drop", &a_, "--why", "做掉了"],
        ["open", &a_, "--job", "C902"],
    ] {
        let (code, told) = cli_as("job", &s.db, &args);
        assert_eq!(code, Some(2), "{args:?}：{told}");
        assert!(told.contains("不收：這是工作裡的 AI 下的指令"), "{told}");
    }
    assert_eq!(dump(&s.db), before);
    let (code, _) = cli_as("job", &s.db, &["discuss"]);
    assert_eq!(code, Some(0));
    let (code, told) = cli_as("editor", &s.db, &["drop", &a_, "--why", "做掉了"]);
    assert_eq!(code, Some(0), "{told}");
}

/// 控制程式開著（寫入權在它手上）時，drop、open 走通道照樣做到、印的字一樣；工作裡的 AI 下的照樣不收。
#[test]
fn writes_go_through_the_inbox_while_the_control_program_runs() {
    let s = filled("cli-note-inbox");
    let [a, b, c, _] = s.mine;
    let w = Writer::open(&s.db, clock()).unwrap();
    let pairing = Arc::new(Pairing::new(Err("測試".to_string())));
    let inbox = Inbox::open(&s.db, &w, pairing, Gate::new(true)).unwrap();
    let said = cli(&s.db, &["drop", &a.to_string(), "--why", "已經做掉了"]);
    assert!(said.contains(&format!("記好了：第 {a} 條")), "{said}");
    let (code, told) = cli_as("editor", &s.db, &["open", &b.to_string(), "--job", "C902"]);
    assert_eq!(code, Some(0), "{told}");
    let (code, told) = cli_as("person", &s.db, &["drop", &a.to_string(), "--why", "再"]);
    assert_eq!(code, Some(1), "{told}");
    assert!(told.contains("這一條已經不在清單上了"), "{told}");
    let (code, told) = cli_as("job", &s.db, &["drop", &c.to_string(), "--why", "x"]);
    assert_eq!(code, Some(2), "{told}");
    drop(inbox);
    drop(w);
    assert_eq!(state(&s.db, a).0, "dropped");
    assert_eq!(state(&s.db, b), ("opened".to_string(), Some(s.job)));
    assert_eq!(state(&s.db, c).0, "open");
}
