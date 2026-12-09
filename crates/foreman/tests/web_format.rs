//! 守 `web/format/README.md`（畫面與後端之間的資料格式）跟 foreman 內部的種類名、`web/fixtures/` 的假資料對得上。
//!
//! 邊界：只查說明、假資料、foreman 種類名三者對得上——對照表第一欄寫到每種狀態與停下原因、
//! 「做不了」那節寫到每種拒絕原因、「資料檔出錯時」那節寫到資料檔每種錯、七份情境檔都在而且讀得成、
//! 對照表每一列在它寫的情境檔裡至少有一件對得上、`act-replies` 每種回應都有、
//! 等你類別表的代號與順序跟測試裡抄的規格順序一樣、假資料每件工作／每包／每份改版報告的
//! 第一層欄位名剛好是說明表列的那些、假資料裡有核准後等你按開始、被併走、有併進來、
//! 合併後本機沒更新這幾種工作，也有至少一份改版報告。
//! 保護不到：每個欄位的型別，以及 `you.detail` 這類巢狀物件裡的鍵（欄位測試只比第一層的鍵集合）；
//! 等你類別的順序是跟這裡手抄的常數比，規格正本在 repo 外、改了不會自動紅；
//! 後端真的照表產資料（後端還沒寫）；
//! 對照表第一欄的內部條件——比的是結果那五格，結果一樣的兩列（`failed` 與 `broken`、`ready` 與
//! `waiting_children`、收工後與不在本週、核准後等你按開始與本週沒按過開始、合併後本機沒更新與
//! 還沒有來源的要你親手做）其中一列的工作拿掉了，這裡照樣過；後兩組另由
//! `fixtures_show_every_new_row` 查假資料裡有那種工作。
#![allow(clippy::unwrap_used, clippy::expect_used)]

use foreman::store::StoreError;
use foreman_core::decide::{Refusal, Status, Why};
use foreman_core::snapshot::ThawError;
use serde_json::Value;
use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

const SCENARIOS: [&str; 7] = [
    "normal",
    "planning",
    "review",
    "trouble",
    "act-replies",
    "unpaired",
    "offline",
];
const TABLE: &str = "## foreman 的情況對到哪";

fn repo() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
}

fn doc() -> String {
    std::fs::read_to_string(repo().join("web/format/README.md")).unwrap()
}

fn fixture(name: &str) -> Value {
    let path = repo().join(format!("web/fixtures/{name}.json"));
    let text =
        std::fs::read_to_string(&path).unwrap_or_else(|e| panic!("讀不到 {}：{e}", path.display()));
    serde_json::from_str(&text).unwrap_or_else(|e| panic!("{name}.json 不是合格的 JSON：{e}"))
}

/// 從標題那一行取到下一個同級或更高一級的標題前。
fn section(doc: &str, heading: &str) -> String {
    let level = heading.chars().take_while(|c| *c == '#').count();
    let mut lines = doc.lines().skip_while(|l| l.trim_end() != heading);
    assert!(lines.next().is_some(), "說明裡找不到「{heading}」這一節");
    let mut out = String::new();
    for line in lines {
        let hashes = line.chars().take_while(|c| *c == '#').count();
        if hashes > 0 && hashes <= level && line.chars().nth(hashes) == Some(' ') {
            break;
        }
        out.push_str(line);
        out.push('\n');
    }
    out
}

/// 對照表的每一列（不含表頭與分隔列），每列 8 格。
fn table_rows() -> Vec<Vec<String>> {
    let rows: Vec<Vec<String>> = section(&doc(), TABLE)
        .lines()
        .filter(|l| l.starts_with('|'))
        .skip(2)
        .map(|l| {
            l.trim()
                .trim_matches('|')
                .split('|')
                .map(|c| c.trim().to_string())
                .collect()
        })
        .collect();
    assert!(!rows.is_empty(), "「{TABLE}」那節解析不到任何列");
    for row in &rows {
        assert_eq!(row.len(), 8, "對照表這一列不是 8 格：{row:?}");
    }
    rows
}

/// foreman 每種狀態各一件。`match` 列舉全部：foreman 多一種狀態這裡編不過，回來補對照表。
fn every_status() -> Vec<Status> {
    let all = vec![
        Status::Pending,
        Status::Ready { step: 0 },
        Status::Running { step: 0, run: 1 },
        Status::WaitingYou {
            step: 0,
            run: 1,
            why: Why::Gate,
        },
        Status::WaitingChildren { step: 0, run: 1 },
        Status::Done,
        Status::Cancelled,
    ];
    let seen: BTreeSet<usize> = all
        .iter()
        .map(|s| match s {
            Status::Pending => 0,
            Status::Ready { .. } => 1,
            Status::Running { .. } => 2,
            Status::WaitingYou { .. } => 3,
            Status::WaitingChildren { .. } => 4,
            Status::Done => 5,
            Status::Cancelled => 6,
        })
        .collect();
    assert_eq!(seen.len(), 7, "每種狀態要各一件");
    all
}

/// foreman 每種停下原因各一件，同上。
fn every_why() -> Vec<Why> {
    let all = vec![
        Why::Gate,
        Why::Failed {
            reason: String::new(),
        },
        Why::Broken {
            reason: String::new(),
        },
        Why::MissingFact {
            fact: String::new(),
        },
        Why::ChildCancelled { count: 1 },
    ];
    let seen: BTreeSet<usize> = all
        .iter()
        .map(|w| match w {
            Why::Gate => 0,
            Why::Failed { .. } => 1,
            Why::Broken { .. } => 2,
            Why::MissingFact { .. } => 3,
            Why::ChildCancelled { .. } => 4,
        })
        .collect();
    assert_eq!(seen.len(), 5, "每種停下原因要各一件");
    all
}

/// 資料檔裡存的種類名（`{"kind": "waiting_you", …}` 的那個字）。
fn kind_name(value: Value) -> String {
    value["kind"].as_str().unwrap().to_string()
}

#[test]
fn table_names_every_status_and_why() {
    let first: String = table_rows()
        .iter()
        .map(|r| r[0].clone())
        .collect::<Vec<_>>()
        .join("\n");
    let mut names: Vec<String> = every_status()
        .iter()
        .map(|s| kind_name(serde_json::to_value(s).unwrap()))
        .collect();
    names.extend(
        every_why()
            .iter()
            .map(|w| kind_name(serde_json::to_value(w).unwrap())),
    );
    let missing: Vec<&String> = names
        .iter()
        .filter(|n| !first.contains(&format!("`{n}`")))
        .collect();
    assert!(
        missing.is_empty(),
        "對照表第一欄沒寫到這幾種 foreman 狀態或停下原因：{missing:?}"
    );
}

/// foreman 每種拒絕原因的名字。`match` 列舉全部：多一種這裡編不過，回來補「做不了」那節。
fn refusal_name(r: &Refusal) -> &'static str {
    match r {
        Refusal::Finished => "Finished",
        Refusal::NotNow => "NotNow",
        Refusal::StaleRun { .. } => "StaleRun",
        Refusal::WrongFact { .. } => "WrongFact",
        Refusal::BadGiven { .. } => "BadGiven",
        Refusal::TableBroken { .. } => "TableBroken",
    }
}

/// 資料檔每種錯的名字。`match` 列舉全部：多一種這裡編不過，回來補「資料檔出錯時」那節。
fn store_error_name(e: &StoreError) -> &'static str {
    match e {
        StoreError::Locked { .. } => "Locked",
        StoreError::TooNew { .. } => "TooNew",
        StoreError::NotCurrent { .. } => "NotCurrent",
        StoreError::BadSnapshot(_) => "BadSnapshot",
        StoreError::NoSuchSnapshot(_) => "NoSuchSnapshot",
        StoreError::BadGiven(_) => "BadGiven",
        StoreError::NoSuchJob(_) => "NoSuchJob",
        StoreError::Stale { .. } => "Stale",
        StoreError::Refused(_) => "Refused",
        StoreError::EmptyProject => "EmptyProject",
        StoreError::BadState { .. } => "BadState",
        StoreError::Closed => "Closed",
        StoreError::Db(_) => "Db",
        StoreError::Io(_) => "Io",
    }
}

#[test]
fn store_section_names_every_store_error() {
    let all = [
        StoreError::Locked {
            lock_file: PathBuf::new(),
        },
        StoreError::TooNew {
            file: 2,
            program: 1,
        },
        StoreError::NotCurrent {
            file: 1,
            program: 2,
        },
        StoreError::BadSnapshot(ThawError::Truncated),
        StoreError::NoSuchSnapshot(String::new()),
        StoreError::BadGiven(String::new()),
        StoreError::NoSuchJob(1),
        StoreError::Stale {
            job: 1,
            current: 2,
            seen: 1,
        },
        StoreError::Refused(Refusal::NotNow),
        StoreError::EmptyProject,
        StoreError::BadState {
            job: 1,
            detail: String::new(),
        },
        StoreError::Closed,
        StoreError::Db(String::new()),
        StoreError::Io(String::new()),
    ];
    let names: BTreeSet<&str> = all.iter().map(store_error_name).collect();
    assert_eq!(names.len(), 14, "資料檔每種錯要各一件");
    let store = section(&doc(), "### 資料檔出錯時");
    let missing: Vec<&&str> = names
        .iter()
        .filter(|n| !store.contains(&format!("`{n}`")))
        .collect();
    assert!(
        missing.is_empty(),
        "「資料檔出錯時」那節沒寫到這幾種資料檔的錯：{missing:?}"
    );
}

#[test]
fn refused_section_names_every_refusal() {
    let detail = || String::new();
    let all = [
        Refusal::Finished,
        Refusal::NotNow,
        Refusal::StaleRun { current: 2, got: 1 },
        Refusal::WrongFact { detail: detail() },
        Refusal::BadGiven { detail: detail() },
        Refusal::TableBroken { detail: detail() },
    ];
    let names: BTreeSet<&str> = all.iter().map(refusal_name).collect();
    assert_eq!(names.len(), 6, "每種拒絕原因要各一件");
    let refused = section(&doc(), "### 做不了");
    let missing: Vec<&&str> = names
        .iter()
        .filter(|n| !refused.contains(&format!("`{n}`")))
        .collect();
    assert!(
        missing.is_empty(),
        "「做不了」那節沒寫到這幾種 foreman 拒絕原因：{missing:?}"
    );
}

#[test]
fn every_scenario_file_is_there_and_readable() {
    let on_disk: BTreeSet<String> = std::fs::read_dir(repo().join("web/fixtures"))
        .unwrap()
        .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
        .collect();
    let expected: BTreeSet<String> = SCENARIOS.iter().map(|s| format!("{s}.json")).collect();
    assert_eq!(on_disk, expected, "web/fixtures/ 的檔要剛好是七份情境");
    for name in SCENARIOS {
        let f = fixture(name);
        assert_eq!(f["format"], 2, "{name}.json 的 format 要是 2");
        assert_eq!(f["scenario"], name, "{name}.json 的 scenario 要跟檔名一樣");
        assert_eq!(
            f["snapshot"]["format"], 2,
            "{name}.json 那包資料的 format 要是 2"
        );
        for (i, r) in f["replies"].as_array().unwrap().iter().enumerate() {
            assert_eq!(
                r["sent"]["format"], 2,
                "{name}.json 第 {i} 筆送出的 format 要是 2"
            );
            assert_eq!(
                r["reply"]["format"], 2,
                "{name}.json 第 {i} 筆回應的 format 要是 2"
            );
        }
        assert!(
            f["snapshot"]["jobs"].is_array(),
            "{name}.json 沒有 jobs 陣列"
        );
    }
    for row in table_rows() {
        assert!(
            SCENARIOS.contains(&row[7].as_str()),
            "對照表寫的情境檔「{}」不在 web/fixtures/：{row:?}",
            row[7]
        );
    }
}

/// 一格對不對得上：`*` 什麼都對；`—` 要是沒有或 null；其他要等於那個字。
fn cell_matches(cell: &str, value: Option<&Value>) -> bool {
    match cell {
        "*" => true,
        "—" => value.is_none_or(Value::is_null),
        _ => value.and_then(Value::as_str) == Some(cell),
    }
}

/// 「擋 AI」那格：是、否、null 對 `you.blocks_ai`；`*`、`—` 同 `cell_matches`。
fn blocks_matches(cell: &str, value: Option<&Value>) -> bool {
    match cell {
        "是" => value == Some(&Value::Bool(true)),
        "否" => value == Some(&Value::Bool(false)),
        "null" => value == Some(&Value::Null),
        "*" | "—" => cell_matches(cell, value),
        other => panic!("對照表「擋 AI」那格不認得：{other}"),
    }
}

fn row_matches(row: &[String], job: &Value) -> bool {
    let you = job.get("you").filter(|y| y.is_object());
    let in_you = |key: &str| you.and_then(|y| y.get(key));
    cell_matches(&row[1], job.get("place"))
        && cell_matches(&row[2], job.get("state"))
        && cell_matches(&row[3], in_you("kind"))
        && cell_matches(&row[4], in_you("other"))
        && blocks_matches(&row[5], in_you("blocks_ai"))
}

#[test]
fn every_table_row_has_a_job_in_its_scenario() {
    let mut missing = Vec::new();
    for row in table_rows() {
        let f = fixture(&row[7]);
        let jobs = f["snapshot"]["jobs"].as_array().unwrap();
        if !jobs.iter().any(|j| row_matches(&row, j)) {
            missing.push(format!("{}（{}.json）", row[0], row[7]));
        }
    }
    assert!(
        missing.is_empty(),
        "對照表這幾列在它寫的情境檔裡找不到對得上的工作：{missing:?}"
    );
}

#[test]
fn version_section_and_replies_cover_everything() {
    let version = section(&doc(), "## 版本號");
    for field in [
        "ai.last_output_at",
        "ai.doing",
        "ai.running",
        "snooze",
        "seen_at",
    ] {
        assert!(
            version.contains(&format!("`{field}`")),
            "「版本號」那節沒寫到不讓版本號加一的 {field}"
        );
    }

    let f = fixture("act-replies");
    let replies: Vec<&Value> = f["replies"]
        .as_array()
        .unwrap()
        .iter()
        .map(|r| &r["reply"])
        .collect();
    assert!(
        replies.iter().any(|r| r["ok"] == true),
        "act-replies 沒有成功的回應"
    );
    let errors: BTreeSet<&str> = replies.iter().filter_map(|r| r["error"].as_str()).collect();
    let reasons: BTreeSet<&str> = replies
        .iter()
        .filter(|r| r["error"] == "refused")
        .filter_map(|r| r["reason"].as_str())
        .collect();
    for error in ["stale", "not_paired", "refused", "server"] {
        assert!(errors.contains(error), "act-replies 沒有 {error} 的回應");
    }
    for reason in [
        "not_now",
        "finished",
        "in_progress",
        "buttons_off",
        "failed",
    ] {
        assert!(
            reasons.contains(reason),
            "act-replies 沒有做不了、原因 {reason} 的回應"
        );
    }
}

/// 等你類別的代號，照畫面規格的順序由上到下，最後加 `other`。
/// 正本是 now 新版《版面規格》第 8 節的類別表（不在這個 repo）；規格改了先改這裡，再改說明。
const SPEC_CATEGORIES: [&str; 14] = [
    "choose",
    "confirm_direction",
    "approve_plan",
    "missing_fact",
    "mockup",
    "first_take",
    "child_cancelled",
    "failed",
    "unreadable",
    "revision",
    "merge",
    "report",
    "by_hand",
    "other",
];
const CATEGORIES: &str = "**`you.kind` 等你的哪一類**";

/// 從開頭是 `start` 的那行往下，取第一張表每列第一格（去掉反引號，不含表頭與分隔列）。
/// `start` 可以是表前那段話的開頭，也可以就是表頭那行。
fn first_column_after(doc: &str, start: &str) -> Vec<String> {
    let mut lines = doc.lines().skip_while(|l| !l.starts_with(start)).peekable();
    let first = lines
        .peek()
        .unwrap_or_else(|| panic!("說明裡找不到「{start}」那一段"));
    if !first.starts_with('|') {
        lines.next();
    }
    lines
        .skip_while(|l| !l.starts_with('|'))
        .take_while(|l| l.starts_with('|'))
        .skip(2)
        .map(|l| {
            l.trim_matches('|')
                .split('|')
                .next()
                .unwrap()
                .trim()
                .trim_matches('`')
                .to_string()
        })
        .collect()
}

#[test]
fn waiting_you_categories_follow_spec_order() {
    let doc = doc();
    let codes = first_column_after(&doc, CATEGORIES);
    assert_eq!(
        codes, SPEC_CATEGORIES,
        "等你類別表的代號或順序跟規格第 8 節不一樣"
    );
    assert!(
        doc.contains("`other` 現在只剩一種：`gate_unknown`"),
        "`other` 的種類要只剩 gate_unknown；規格補了畫面位置的要改成正式類別"
    );
}

#[test]
fn doc_does_not_use_old_board_names() {
    let doc = doc();
    for old in ["next.rows", "main.body", "/api/act", "grant_plan"] {
        assert!(
            !doc.contains(old),
            "說明裡出現舊看板的名字 {old}：改用這份格式自己的欄位名"
        );
    }
}

/// 說明裡某張表每列第一格的欄位名；`a`、`b` 寫成一格的（「`from`、`to`」）拆成兩個。
fn field_names(doc: &str, heading: &str, start: &str) -> BTreeSet<String> {
    first_column_after(&section(doc, heading), start)
        .iter()
        .flat_map(|cell| {
            cell.split('、')
                .map(|n| n.trim().trim_matches('`').to_string())
        })
        .collect()
}

fn keys(v: &Value) -> BTreeSet<String> {
    v.as_object().unwrap().keys().cloned().collect()
}

/// 兩份鍵集合不一樣時寫出多了哪些、少了哪些。
fn key_diff(want: &BTreeSet<String>, got: &BTreeSet<String>) -> Option<String> {
    let extra: Vec<&String> = got.difference(want).collect();
    let lacking: Vec<&String> = want.difference(got).collect();
    (!extra.is_empty() || !lacking.is_empty()).then(|| format!("多了 {extra:?}、少了 {lacking:?}"))
}

#[test]
fn fixture_fields_match_doc_tables() {
    let doc = doc();
    let job_fields = field_names(&doc, "### 欄位", "| 欄位 |");
    let snapshot_fields = field_names(&doc, "## 一包首頁資料", "| 欄位 |");
    let revision_fields = field_names(&doc, "## 一包首頁資料", "**`revisions` 改版報告**");
    assert!(
        job_fields.contains("touches_ui"),
        "欄位表解析不到：{job_fields:?}"
    );
    assert!(
        snapshot_fields.contains("revisions"),
        "整包表解析不到：{snapshot_fields:?}"
    );
    let mut wrong = Vec::new();
    for name in SCENARIOS {
        let f = fixture(name);
        let snapshot = &f["snapshot"];
        if let Some(d) = key_diff(&snapshot_fields, &keys(snapshot)) {
            wrong.push(format!("{name}.json 整包：{d}"));
        }
        for job in snapshot["jobs"].as_array().unwrap() {
            if let Some(d) = key_diff(&job_fields, &keys(job)) {
                wrong.push(format!("{name}.json 第 {} 件：{d}", job["id"]));
            }
        }
        // 成功的回應裡帶的是那件工作的新樣子，欄位一樣要齊。
        for reply in f["replies"].as_array().unwrap() {
            let job = &reply["reply"]["job"];
            if job.is_object()
                && let Some(d) = key_diff(&job_fields, &keys(job))
            {
                wrong.push(format!("{name}.json 回應裡的第 {} 件：{d}", job["id"]));
            }
        }
        for rev in snapshot["revisions"].as_array().unwrap() {
            if let Some(d) = key_diff(&revision_fields, &keys(rev)) {
                wrong.push(format!("{name}.json 改版報告 {}：{d}", rev["id"]));
            }
        }
    }
    assert!(wrong.is_empty(), "假資料的欄位跟說明的表對不上：{wrong:#?}");
}

#[test]
fn fixtures_show_every_new_row() {
    let normal = fixture("normal");
    let jobs = normal["snapshot"]["jobs"].as_array().unwrap();
    assert!(
        jobs.iter()
            .any(|j| j["approved_waiting_start"] == true && j["state"] == "not_started"),
        "normal.json 要有一件核准後等你按開始的工作（approved_waiting_start 是 true、還沒開始組）"
    );
    assert!(
        jobs.iter()
            .any(|j| !j["merged_into"].is_null() && j["place"] == "dropped"),
        "normal.json 要有一件被併走的工作（merged_into 有值、去處是放棄）"
    );
    assert!(
        jobs.iter()
            .any(|j| j["merged_in"].as_array().is_some_and(|m| !m.is_empty())),
        "normal.json 要有一件有併進來的工作（merged_in 不是空的）"
    );
    assert!(
        normal["snapshot"]["revisions"]
            .as_array()
            .is_some_and(|r| !r.is_empty()),
        "normal.json 要有一份改版報告"
    );
    let trouble = fixture("trouble");
    assert!(
        trouble["snapshot"]["jobs"]
            .as_array()
            .unwrap()
            .iter()
            .any(|j| j["you"]["kind"] == "by_hand" && !j["you"]["detail"]["local_update"].is_null()),
        "trouble.json 要有一件合併後本機沒更新的工作（要你親手做、detail.local_update 有值）"
    );
}
