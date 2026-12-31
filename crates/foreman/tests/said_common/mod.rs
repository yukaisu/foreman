//! 分類使用者說過的話要的場地：一件叫 C1024 的工作、一份自己寫的編輯器對話紀錄（`HOME` 指到暫存資料夾，不讀真的）。
//! 指令是真的執行檔，跑在資料檔的副本上（原本那份的寫入權在 `World` 手上）。
#![allow(dead_code)]

use super::web_store::{FLOW, World};
use foreman::store::JobId;
use serde_json::{Value, json};
use std::cell::Cell;
use std::io::Write as _;
use std::path::PathBuf;
use std::process::Command;

pub const EXE: &str = env!("CARGO_BIN_EXE_foreman");
/// 這段對話的編號。
pub const TALK: &str = "11112222-3333-4444-5555-666677778888";

pub struct Desk {
    pub w: World,
    pub job: JobId,
    pub db: PathBuf,
    minute: Cell<u32>,
}

impl Desk {
    /// `ready`：資料檔複製出去之前還要準備什麼（可以再開別件）。
    pub fn new(test: &str, ready: impl FnOnce(&mut World, JobId)) -> Desk {
        Desk::with(test, FLOW, ready)
    }

    /// 照 `table` 這張步驟表開的。
    pub fn with(test: &str, table: &str, ready: impl FnOnce(&mut World, JobId)) -> Desk {
        let mut w = World::empty(test);
        let job = w.open("a", "搜尋結果加上庫存", table, true);
        let code = json!({"job_id": job, "letter": "C", "num": 1024});
        w.put("job_codes", code);
        ready(&mut w, job);
        let db = w.dir.join("copy.db");
        w.exec_copy(&db);
        let minute = Cell::new(0);
        Desk { w, job, db, minute }
    }

    /// 紀錄加一行，原樣寫。
    pub fn raw(&self, line: &str) {
        let dir = self.w.dir.join(".claude/projects/-work-demo");
        std::fs::create_dir_all(&dir).unwrap();
        let file = dir.join(format!("{TALK}.jsonl"));
        let mut file = (std::fs::OpenOptions::new().create(true).append(true))
            .open(file)
            .unwrap();
        file.write_all(line.as_bytes()).unwrap();
    }

    /// 他打的一則長什麼樣：每次晚一分鐘，從 2026-12-29 21:00（台北）起。
    pub fn typed(&self, text: &str) -> Value {
        let m = self.minute.get();
        self.minute.set(m + 1);
        json!({
            "type": "user", "uuid": format!("u{m}"), "origin": {"kind": "human"},
            "timestamp": format!("2026-12-29T{:02}:{:02}:05.120Z", 13 + m / 60, m % 60),
            "message": {"role": "user", "content": text},
        })
    }

    /// 他在編輯器打一則。
    pub fn says(&self, text: &str) {
        self.raw(&format!("{}\n", self.typed(text)));
    }

    pub fn command(&self, args: &[&str], who: &str) -> Command {
        let mut c = Command::new(EXE);
        c.args(args)
            .arg("--db")
            .arg(&self.db)
            .env_remove("CLAUDE_CONFIG_DIR")
            .env("HOME", &self.w.dir)
            .env("XDG_DATA_HOME", &self.w.dir)
            .env("CLAUDE_CODE_SESSION_ID", TALK)
            .env("FOREMAN_TEST_AS", who);
        c
    }

    pub fn run(&self, mut c: Command) -> (Option<i32>, String) {
        let out = c.output().unwrap();
        let all = [out.stdout, out.stderr].concat();
        (out.status.code(), String::from_utf8(all).unwrap())
    }

    /// 看分好的與還沒分的。
    pub fn list(&self) -> String {
        let (code, said) = self.run(self.command(&["job", "said", "C1024"], "editor"));
        assert_eq!(code, Some(0), "{said}");
        said
    }

    /// 「還沒分的」那幾句，去掉時間。
    pub fn loose(&self) -> Vec<String> {
        let said = self.list();
        let rest = said.split_once("還沒分的").map_or("", |(_, r)| r);
        let line = |l: &str| Some(l.split_once('）')?.1.to_string());
        rest.lines().skip(1).filter_map(line).collect()
    }

    pub fn sort_as(&self, text: &str, who: &str) -> (Option<i32>, String) {
        let file = self.w.dir.join("分類.md");
        std::fs::write(&file, text).unwrap();
        let args = ["job", "said", "C1024", "--file", file.to_str().unwrap()];
        self.run(self.command(&args, who))
    }

    /// 照這份分，要收。
    pub fn sort(&self, text: &str) -> String {
        let (code, said) = self.sort_as(text, "editor");
        assert_eq!(code, Some(0), "{text}\n{said}");
        said
    }

    /// 照這份分，要不收、而且什麼都沒寫；回為什麼。
    pub fn refused(&self, text: &str) -> String {
        let before = self.rows();
        let (code, said) = self.sort_as(text, "editor");
        assert!(matches!(code, Some(1 | 2)), "{text}\n{said}");
        assert_eq!(before, self.rows(), "不收卻寫了：{text}");
        said
    }

    /// 存了幾列。
    pub fn rows(&self) -> i64 {
        let conn = rusqlite::Connection::open(&self.db).unwrap();
        let sql = "SELECT count(*) FROM said_sorted";
        conn.query_row(sql, [], |r| r.get(0)).unwrap()
    }
}
