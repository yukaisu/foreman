//! 只有一條寫入的路：`crates/foreman/src/` 裡開「可寫」連線的只有 `store/writer.rs` 兩處——寫入的執行緒那條、
//! 搬寫入日誌那條（`Mover`：只把寫好的頁抄回主檔、不改資料，所以不會跟寫入那條互相蓋掉）——
//! 其他地方都用只能讀的方式開；寫入的 SQL 只准出現在 `store/writer.rs`、`store/apply.rs` 與它的子模組 `store/grant.rs`、
//! `store/leftovers.rs`、`store/digest.rs`、`store/probe.rs`、`store/look.rs`、`store/waits.rs`、`store/pace.rs`、`store/reopen.rs`、`store/codes.rs`、`store/chores.rs`、`store/talks.rs`、`store/conclusion.rs`、`store/sorted.rs`、`store/mainline.rs`、`store/settled.rs`、`store/settled_pull.rs`、`store/checkup.rs`、`store/prevent.rs`、`store/loan.rs`、`store/spoken.rs`、`store/subproject.rs`、`store/stall.rs`、`store/settle_wait.rs`、`store/due.rs`、`store/notes.rs`（後二十六者只收前者開好的連線）。另驗只能讀的連線寫不進去。
//! `store/read.rs` 的 `copy_to` 在唯讀連線上跑 `VACUUM INTO`：它寫的是另一個新檔（試跑用的副本），不算寫資料檔。
//!
//! 另守：會組一件新工作（`NewJob {`）的地方就 `OPENS` 那幾處，每處的主線與子專案從哪來都有測試。
//!
//! 邊界：掃的是原始碼文字（每個 .rs 一行一行看），第二支拿幾行寫在這裡的樣本驗掃描認得出違規。
//! 第三支驗的是 SQLite 的唯讀旗標真的擋寫入；`Reader` 用的是不是這個旗標，由第一支的掃描守。
//! 保護不到：繞過字面的寫法（例如把 SQL 拆成兩段字串拼起來、或用別的套件開資料庫）；
//! 原始字串跨行、換行之後才寫的 SQL（只看同一行引號裡開頭的字）；`open_with_flags` 的引數被折成多行時會誤報；
//! 測試程式自己開的連線（`tests/` 不掃，測試要自己造舊版的檔）。
#![allow(clippy::unwrap_used, clippy::expect_used)]

mod store_common;

use rusqlite::{Connection, OpenFlags};
use std::path::{Path, PathBuf};
use store_common::{new_job, open_writer, temp_dir};

const WRITER: &str = "store/writer.rs";
/// `WRITER` 裡開可寫連線的地方：寫入的執行緒一處、搬寫入日誌那條一處。
const WRITER_OPENS: usize = 2;
/// 一件事發生時的寫入；只收別人開好的連線，自己不開。
const APPLY: &str = "store/apply.rs";
/// 授權的寫入：`apply.rs` 的子模組，同樣只收寫入那條開好的連線。
const GRANT: &str = "store/grant.rs";
/// 剩下的事的寫入：同 `GRANT`，也是 `apply.rs` 的子模組。
const LEFTOVERS: &str = "store/leftovers.rs";
/// 每日整理的一則開成工作：同 `GRANT`，也是 `apply.rs` 的子模組。
const DIGEST: &str = "store/digest.rs";
/// 查專案那件工作查到的：`write` 只收 `apply.rs` 那筆交易。
const PROBE: &str = "store/probe.rs";
const WAITS: &str = "store/waits.rs";
const PACE: &str = "store/pace.rs";
/// 計畫要使用者本人看的標記：同 `GRANT`，也是 `apply.rs` 的子模組。
const LOOK: &str = "store/look.rs";
/// 已結束的重新開啟：同 `GRANT`，也是 `apply.rs` 的子模組。
const REOPEN: &str = "store/reopen.rs";
/// 避免再犯：同 `GRANT`，也是 `apply.rs` 的子模組。
const PREVENT: &str = "store/prevent.rs";
/// 給人看的編號：只收寫入那條開好的連線。
const CODES: &str = "store/codes.rs";
/// 小事清單：同 `GRANT`，也是 `apply.rs` 的子模組。
const CHORES: &str = "store/chores.rs";
const READER: &str = "store/read.rs";
/// 在編輯器裡談到哪：只收寫入那條開好的連線。
const TALKS: &str = "store/talks.rs";
/// 使用者說過的話分成哪一種：同 `TALKS`。
const SORTED: &str = "store/sorted.rs";
/// 哪一版結論給使用者看過：同 `GRANT`，也是 `apply.rs` 的子模組。
const CONCLUSION: &str = "store/conclusion.rs";
/// 有哪些主線：同 `GRANT`，也是 `apply.rs` 的子模組。
const MAINLINE: &str = "store/mainline.rs";
/// 談定的事去了哪裡：同 `GRANT`，也是 `apply.rs` 的子模組。
const SETTLED: &str = "store/settled.rs";
/// 從舊看板抄定案進來：同 `GRANT`，也是 `apply.rs` 的子模組。
const SETTLED_PULL: &str = "store/settled_pull.rs";
/// 查停下原因那一列：排進去由 `apply.rs` 的 `write` 交它同一筆交易，寫查到哪由寫入的執行緒交它那條連線。
const CHECKUP: &str = "store/checkup.rs";
/// 拿到編輯器改：只收寫入那條開好的交易。
const LOAN: &str = "store/loan.rs";
/// 核對過的使用者那句話：記下由寫入的執行緒交它那條連線，用掉由 `apply.rs` 的 `write` 交它同一筆交易。
const SPOKEN: &str = "store/spoken.rs";
/// 有哪些子專案：同 `GRANT`，也是 `apply.rs` 的子模組。
const SUBPROJECT: &str = "store/subproject.rs";
const DUE: &str = "store/due.rs";
/// 記下的事：只收寫入那條開好的連線。
const NOTES: &str = "store/notes.rs";
/// 看 AI 有沒有卡住那一列：寫入的執行緒交它那條連線。
const STALL: &str = "store/stall.rs";
/// 最後一格交的談定的事去處：只收 `apply_in` 開好的交易，也是 `apply.rs` 的子模組。
const SETTLE_AT: &str = "store/settle_wait.rs";
/// 准寫入的檔就這些；加一個檔只改這裡，錯誤訊息跟著變。
const MAY_WRITE: [&str; 27] = [
    WRITER,
    APPLY,
    GRANT,
    LEFTOVERS,
    DIGEST,
    PROBE,
    LOOK,
    WAITS,
    PACE,
    REOPEN,
    CODES,
    CHORES,
    TALKS,
    CONCLUSION,
    SORTED,
    MAINLINE,
    SETTLED,
    SETTLED_PULL,
    CHECKUP,
    PREVENT,
    LOAN,
    SPOKEN,
    SUBPROJECT,
    STALL,
    SETTLE_AT,
    DUE,
    NOTES,
];
/// 會改資料或結構的 SQL 開頭的字。
const WRITES: [&str; 7] = [
    "INSERT", "UPDATE", "DELETE", "REPLACE", "DROP", "CREATE", "ALTER",
];

/// 會開工作的地方：檔、有幾處、它的主線與子專案對不對由哪支測試守。多一處就在那支補一個情況，再來改這裡；
/// 沒補的話，主線空白或看不出來、從挑過子專案的工作長出來時，那條路會怎麼樣沒有人看過。
const OPENS: [(&str, usize, &str); 14] = [
    ("cmd_board/import.rs", 1, "cli_board.rs"),
    ("cmd_claude_check.rs", 1, "用自己的暫存資料檔，沒有主線"),
    ("cmd_job/new.rs", 1, "mainline_ways.rs"),
    ("cmd_project.rs", 1, "cli_project.rs"),
    ("store/apply.rs", 1, "job_upgrade.rs"),
    ("store/chores.rs", 1, "mainline_ways.rs"),
    ("store/digest.rs", 1, "mainline_ways.rs"),
    ("store/lane.rs", 2, "mainline_ways.rs"),
    ("store/lead_add.rs", 1, "mainline_ways.rs"),
    ("store/leftovers.rs", 1, "mainline_ways.rs"),
    (
        "store/prevent.rs",
        2,
        "做成檢查與寫成規則：prevent_decide.rs；補答：prevent_owed.rs",
    ),
    ("store/reopen.rs", 1, "mainline_ways.rs"),
    ("store/writer.rs", 1, "mainline_ways.rs"),
    (
        "inbox/wire.rs",
        1,
        "把通道收到的還原成原本那件，不是另一條路",
    ),
];

/// 一行裡有沒有以這個字開頭的字串（不分大小寫，前面可以有空白）。只有這個字的不算：那是子指令的名字。
fn has_sql(line: &str, word: &str) -> bool {
    line.split('"').skip(1).step_by(2).any(|inside| {
        inside
            .trim()
            .to_ascii_uppercase()
            .starts_with(&format!("{word} "))
    })
}

/// 回違規的地方。`files` 是（相對於 src/ 的路徑, 內容）。
fn violations(files: &[(String, String)]) -> Vec<String> {
    let mut found = Vec::new();
    let mut writable_opens = 0;
    for (path, text) in files {
        for (n, line) in text.lines().enumerate() {
            let at = format!("{path}:{}", n + 1);
            if line.contains("Connection::open(") {
                if path == WRITER {
                    writable_opens += 1;
                } else {
                    found.push(format!("{at} 開了可寫的連線，只准在 {WRITER}"));
                }
            }
            if line.contains("Connection::open_in_memory(") {
                found.push(format!(
                    "{at} 開了記憶體裡的可寫連線，資料檔之外不該有別的資料庫"
                ));
            }
            if line.contains("open_with_flags") {
                if path != READER {
                    found.push(format!("{at} 用 open_with_flags 開連線，只准在 {READER}"));
                } else if !line.contains("SQLITE_OPEN_READ_ONLY") {
                    found.push(format!(
                        "{at} open_with_flags 同一行要有 SQLITE_OPEN_READ_ONLY"
                    ));
                }
            }
            for word in WRITES {
                if !MAY_WRITE.contains(&path.as_str()) && has_sql(line, word) {
                    found.push(format!(
                        "{at} 有 {word} 開頭的 SQL，寫入只准在 {}",
                        MAY_WRITE.join("、")
                    ));
                }
            }
        }
    }
    if writable_opens != WRITER_OPENS {
        found.push(format!(
            "{WRITER} 開可寫連線的地方應該剛好 {WRITER_OPENS} 處（寫入、搬寫入日誌），數到 {writable_opens} 處"
        ));
    }
    found
}

fn rs_files(dir: &Path, root: &Path, out: &mut Vec<(String, String)>) {
    for entry in std::fs::read_dir(dir).unwrap() {
        let path: PathBuf = entry.unwrap().path();
        if path.is_dir() {
            rs_files(&path, root, out);
        } else if path.extension().is_some_and(|e| e == "rs") {
            let rel = path
                .strip_prefix(root)
                .unwrap()
                .to_string_lossy()
                .replace('\\', "/");
            out.push((rel, std::fs::read_to_string(&path).unwrap()));
        }
    }
}

#[test]
fn only_the_writer_opens_a_writable_connection() {
    let src = Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
    let mut files = Vec::new();
    rs_files(&src, &src, &mut files);
    assert!(files.iter().any(|(p, _)| p == WRITER), "沒掃到 {WRITER}");
    let found = violations(&files);
    assert!(found.is_empty(), "{}", found.join("\n"));
    println!("掃了 {} 個檔，沒有別的寫入路", files.len());
}

/// 每一條會開出工作的路都列在 `OPENS`。大工作拆的不組 `NewJob`，也在 `mainline_ways.rs`。
#[test]
fn every_way_to_open_a_job_is_listed() {
    let src = Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
    let mut files = Vec::new();
    rs_files(&src, &src, &mut files);
    let builds = |line: &str| {
        let code = line.trim_start();
        // 型別的定義、回傳型別、拆開來讀的不是在開工作。
        let other = ["//", "pub struct", "let NewJob {"];
        code.contains("NewJob {")
            && !code.contains("-> NewJob {")
            && !other.iter().any(|o| code.starts_with(o))
    };
    let mut found = Vec::new();
    for (path, text) in &files {
        let n = text.lines().filter(|l| builds(l)).count();
        if n > 0 {
            found.push((path.as_str(), n));
        }
    }
    found.sort_unstable();
    let mut want = OPENS.map(|(path, n, _)| (path, n));
    want.sort_unstable();
    assert_eq!(
        found, want,
        "開工作的地方跟 OPENS 不一樣：多的那處先補主線與子專案的測試"
    );
}

#[test]
fn the_scan_recognises_violations() {
    let file = |p: &str, t: &str| (p.to_string(), t.to_string());
    let clean = vec![
        file(
            WRITER,
            "let c = Connection::open(path)?;\nlet m = Connection::open(db)?;\nx.execute(\"INSERT INTO jobs\")",
        ),
        file(
            READER,
            "Connection::open_with_flags(p, OpenFlags::SQLITE_OPEN_READ_ONLY)",
        ),
        file(
            "other.rs",
            "let s = \"SELECT * FROM jobs\"; // 提到 update 這個字不算",
        ),
        file(APPLY, "tx.execute(\"UPDATE jobs SET state = ?1\")"),
    ];
    assert!(violations(&clean).is_empty(), "{:?}", violations(&clean));
    let bad = [
        file("other.rs", "let c = Connection::open(p)?;"),
        file(
            "other.rs",
            "Connection::open_with_flags(p, OpenFlags::SQLITE_OPEN_READ_ONLY)",
        ),
        file(
            READER,
            "Connection::open_with_flags(p, OpenFlags::SQLITE_OPEN_READ_WRITE)",
        ),
        file("other.rs", "c.execute(\"  update jobs SET x = 1\")"),
        file(READER, "c.execute(\"DELETE FROM jobs\")"),
        file("other.rs", "c.execute(\"insert into jobs\")"),
        file("other.rs", "let c = Connection::open_in_memory()?;"),
        file("other.rs", "c.execute(\"REPLACE INTO jobs VALUES (1)\")"),
        file("other.rs", "c.execute(\"DROP TABLE jobs\")"),
        file("third.rs", "tx.execute(\"UPDATE jobs SET state = ?1\")"),
        file(APPLY, "let c = Connection::open(p)?;"),
    ];
    for extra in bad {
        let mut files = clean.clone();
        files.push(extra.clone());
        assert_eq!(violations(&files).len(), 1, "沒認出來：{extra:?}");
    }
    let thrice = vec![file(
        WRITER,
        "Connection::open(a)\nConnection::open(b)\nConnection::open(c)",
    )];
    assert_eq!(violations(&thrice).len(), 1, "多一處也要認出來");
    let once = vec![file(WRITER, "Connection::open(a)")];
    assert_eq!(violations(&once).len(), 1, "少一處也要認出來");
    assert_eq!(violations(&[]).len(), 1, "沒有寫入的地方也算違規");
}

#[test]
fn a_read_only_connection_cannot_write() {
    let dir = temp_dir("single-writer");
    let writer = open_writer(&dir);
    writer.handle().open_job(new_job("一件")).unwrap();
    let ro = Connection::open_with_flags(dir.join("foreman.db"), OpenFlags::SQLITE_OPEN_READ_ONLY)
        .unwrap();
    let err = ro.execute("DELETE FROM jobs", []).unwrap_err();
    assert_eq!(
        err.sqlite_error_code(),
        Some(rusqlite::ErrorCode::ReadOnly),
        "{err}"
    );
    let n: i64 = ro
        .query_row("SELECT count(*) FROM jobs", [], |r| r.get(0))
        .unwrap();
    assert_eq!(n, 1);
}
