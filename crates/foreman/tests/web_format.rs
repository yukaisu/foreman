//! 守 `web/format/README.md`（畫面與後端之間的資料格式）跟 foreman 內部的種類名、`web/fixtures/` 的假資料對得上。
//!
//! 邊界：只查說明、假資料、foreman 種類名三者對得上——對照表第一欄寫到每種狀態與停下原因、
//! 「做不了」那節寫到每種拒絕原因、「資料檔出錯時」那節寫到資料檔每種錯、每份情境檔都在而且讀得成、
//! 對照表每一列在它寫的情境檔裡至少有一件對得上、`act-replies` 每種回應都有、
//! 等你類別表的代號與順序跟測試裡抄的規格順序一樣、假資料每件工作／每包／每份改版報告的
//! 第一層欄位名剛好是說明表列的那些、假資料裡有核准後等你按開始、被併走、有併進來、
//! 合併後本機沒更新這幾種工作，也有至少一份改版報告；foreman 的六個去處代號跟說明列的一樣。
//! 保護不到：每個欄位的型別與連帶規則、`you.detail` 這類巢狀物件裡的鍵（這裡只比第一層的鍵集合；
//! 這些由 `web_fixtures_shape.rs` 查）；
//! 等你類別的順序是跟這裡手抄的常數比，規格正本在 repo 外、改了不會自動紅；
//! 後端真的照表產資料（後端還沒寫）；
//! 對照表第一欄的內部條件——比的是結果那五格，結果一樣的兩列（`failed` 與 `broken`、`ready` 與
//! `waiting_children`、收工後與不在本週、核准後等你按開始與本週沒按過開始、合併後本機沒更新與
//! 還沒有來源的要你親手做）其中一列的工作拿掉了，這裡照樣過；後兩組另由
//! `fixtures_show_every_new_row` 查假資料裡有那種工作。
#![allow(clippy::unwrap_used, clippy::expect_used)]

use foreman::store::{RearrangeWhat, StoreError};
use foreman_core::decide::{Refusal, Status, Why};
use foreman_core::place::Place;
use foreman_core::snapshot::ThawError;
use serde_json::Value;
use std::collections::BTreeSet;
use std::path::PathBuf;

mod web_common;

use web_common::{
    SCENARIOS, codes_after, doc, fixture, mapping_rows, row_matches, section, ticked,
};

fn table_rows() -> Vec<Vec<String>> {
    mapping_rows(&doc())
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
        Status::WaitingChildren {
            step: 0,
            run: 1,
            open: false,
        },
        Status::Halted { step: 0 },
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
            Status::Halted { .. } => 7,
        })
        .collect();
    assert_eq!(seen.len(), 8, "每種狀態要各一件");
    all
}

/// foreman 每種停下原因各一件，同上。
fn every_why() -> Vec<Why> {
    let all = vec![
        Why::Gate,
        Why::WrapUp,
        Why::Failed {
            reason: String::new(),
        },
        Why::Broken {
            reason: String::new(),
            doubt: None,
        },
        Why::MissingFact {
            fact: String::new(),
        },
        Why::ChildCancelled { count: 1 },
        Why::AfterCancelled {
            count: 1,
            was: None,
        },
    ];
    let seen: BTreeSet<usize> = all
        .iter()
        .map(|w| match w {
            Why::Gate => 0,
            Why::Failed { .. } => 1,
            Why::Broken { .. } => 2,
            Why::MissingFact { .. } => 3,
            Why::ChildCancelled { .. } => 4,
            Why::AfterCancelled { .. } => 5,
            Why::WrapUp => 6,
        })
        .collect();
    assert_eq!(seen.len(), 7, "每種停下原因要各一件");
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
        Refusal::BadCriteria { .. } => "BadCriteria",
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
        StoreError::NoSuchEffect(_) => "NoSuchEffect",
        StoreError::BadMergeTarget { .. } => "BadMergeTarget",
        StoreError::Closed => "Closed",
        StoreError::TidyNotSaved(_) => "TidyNotSaved",
        StoreError::Db(_) => "Db",
        StoreError::Io(_) => "Io",
        StoreError::NoReply { .. } => "NoReply",
        StoreError::Inbox(_) => "Inbox",
        StoreError::NotPublished { .. } => "NotPublished",
        StoreError::Table { .. } => "Table",
        StoreError::NoSuchVersion { .. } => "NoSuchVersion",
        StoreError::SwitchRefused { .. } => "SwitchRefused",
        StoreError::SwitchMoved { .. } => "SwitchMoved",
        StoreError::NoSwitch { .. } => "NoSwitch",
        StoreError::UpgradeRefused { .. } => "UpgradeRefused",
        StoreError::NoRiskWhy { .. } => "NoRiskWhy",
        StoreError::BadUnder { .. } => "BadUnder",
        StoreError::RearrangeRefused { .. } => "RearrangeRefused",
        StoreError::LookRefused { .. } => "LookRefused",
        StoreError::BriefRefused { .. } => "BriefRefused",
        StoreError::LaneRefused(_) => "LaneRefused",
        StoreError::WaitRefused { .. } => "WaitRefused",
        StoreError::OldTable(_) => "OldTable",
        StoreError::Missing(_) => "Missing",
        StoreError::ReportRefused { .. } => "ReportRefused",
        StoreError::MergeOnWeb { .. } => "MergeOnWeb",
        StoreError::StartOnWeb { .. } => "StartOnWeb",
        StoreError::CiOnWeb { .. } => "CiOnWeb",
        StoreError::ConclusionOnWeb { .. } => "ConclusionOnWeb",
        StoreError::ConclusionRefused { .. } => "ConclusionRefused",
        StoreError::WordsWaiting { .. } => "WordsWaiting",
        StoreError::LeftoversOpen { .. } => "LeftoversOpen",
        StoreError::NoSuchLeftover(_) => "NoSuchLeftover",
        StoreError::NoSuchBlock(_) => "NoSuchBlock",
        StoreError::LeftoverSettled(_) => "LeftoverSettled",
        StoreError::BadLeftover { .. } => "BadLeftover",
        StoreError::NoSuchPrevent(_) => "NoSuchPrevent",
        StoreError::PreventStale(_) => "PreventStale",
        StoreError::PreventRefused(_) => "PreventRefused",
        StoreError::ChoreRefused { .. } => "ChoreRefused",
        StoreError::TalkStale { .. } => "TalkStale",
        StoreError::TalkTooLong { .. } => "TalkTooLong",
        StoreError::SaidRefused { .. } => "SaidRefused",
        StoreError::SpokenRefused { .. } => "SpokenRefused",
        StoreError::ProjectNotReady { .. } => "ProjectNotReady",
        StoreError::NoMainline { .. } => "NoMainline",
        StoreError::MainlineRefused(_) => "MainlineRefused",
        StoreError::StillTalking(_) => "StillTalking",
        StoreError::SettledLeft(_) => "SettledLeft",
        StoreError::Unsorted { .. } => "Unsorted",
        StoreError::Lent { .. } => "Lent",
        StoreError::NoSub { .. } => "NoSub",
        StoreError::SubprojectRefused(_) => "SubprojectRefused",
        StoreError::DueRefused { .. } => "DueRefused",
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
        StoreError::NoSuchEffect(1),
        StoreError::BadMergeTarget {
            into: 1,
            detail: String::new(),
        },
        StoreError::Closed,
        StoreError::TidyNotSaved(1),
        StoreError::Db(String::new()),
        StoreError::Io(String::new()),
        StoreError::NoReply { job: None },
        StoreError::Inbox(String::new()),
        StoreError::NotPublished {
            name: String::new(),
            this: None,
            current: 1,
            trial: None,
        },
        StoreError::Table {
            name: String::new(),
            why: foreman::store::TableRefusal::NoTrial,
        },
        StoreError::NoSuchVersion {
            name: String::new(),
            version: 1,
        },
        StoreError::SwitchRefused {
            job: 1,
            problems: vec![],
        },
        StoreError::SwitchMoved { job: 1, old: None },
        StoreError::NoSwitch { job: 1 },
        StoreError::UpgradeRefused {
            job: 1,
            why: String::new(),
        },
        StoreError::ReportRefused {
            report: 1,
            why: String::new(),
        },
        StoreError::NoRiskWhy {
            gate: String::new(),
            because: String::new(),
            child: None,
        },
        StoreError::Missing(PathBuf::new()),
        StoreError::BadUnder {
            under: 1,
            why: String::new(),
        },
        StoreError::RearrangeRefused {
            job: 1,
            what: RearrangeWhat::Detach,
            why: String::new(),
        },
        StoreError::WaitRefused {
            job: 1,
            why: String::new(),
        },
        StoreError::LookRefused {
            job: 1,
            why: String::new(),
        },
        StoreError::BriefRefused {
            job: 1,
            why: String::new(),
        },
        StoreError::LaneRefused(String::new()),
        StoreError::LeftoversOpen { job: 1, count: 1 },
        StoreError::NoSuchLeftover(1),
        StoreError::NoSuchBlock(1),
        StoreError::LeftoverSettled(1),
        StoreError::BadLeftover {
            item: 1,
            detail: String::new(),
        },
        StoreError::NoSuchPrevent(1),
        StoreError::PreventStale(1),
        StoreError::PreventRefused(String::new()),
        StoreError::MergeOnWeb { job: 1, pr: 1 },
        StoreError::StartOnWeb { job: 1 },
        StoreError::CiOnWeb { job: 1 },
        StoreError::ConclusionOnWeb { job: 1 },
        StoreError::ConclusionRefused {
            job: 1,
            why: String::new(),
        },
        StoreError::WordsWaiting { job: 1, count: 1 },
        StoreError::StillTalking(String::new()),
        StoreError::SettledLeft(String::new()),
        StoreError::Unsorted { job: 1, count: 1 },
        StoreError::NoMainline {
            project: "p".to_string(),
            given: None,
            all: Vec::new(),
        },
        StoreError::MainlineRefused("x".to_string()),
        StoreError::SpokenRefused {
            job: 1,
            why: String::new(),
        },
        StoreError::ProjectNotReady {
            project: "p".to_string(),
            why: "w".to_string(),
        },
        StoreError::Lent {
            job: 1,
            taken_at: 0,
        },
        StoreError::NoSub {
            project: "p".to_string(),
            given: "s".to_string(),
            all: Vec::new(),
            why: foreman::store::NoSubWhy::NotListed,
        },
        StoreError::SubprojectRefused("x".to_string()),
    ];
    let names: BTreeSet<&str> = all.iter().map(store_error_name).collect();
    assert_eq!(names.len(), 59, "資料檔每種錯要各一件");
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
        Refusal::BadCriteria { detail: detail() },
    ];
    let names: BTreeSet<&str> = all.iter().map(refusal_name).collect();
    assert_eq!(names.len(), 7, "每種拒絕原因要各一件");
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
    let on_disk: BTreeSet<String> = std::fs::read_dir(web_common::repo().join("web/fixtures"))
        .unwrap()
        .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
        // 子資料夾 panels/ 是面板的假資料，不是情境。
        .filter(|n| n.ends_with(".json"))
        .collect();
    let expected: BTreeSet<String> = SCENARIOS.iter().map(|s| format!("{s}.json")).collect();
    assert_eq!(
        on_disk, expected,
        "web/fixtures/ 的檔要剛好是 SCENARIOS 列的那幾份情境"
    );
    for name in SCENARIOS {
        let f = fixture(name);
        assert_eq!(f["format"], 4, "{name}.json 的 format 要是 4");
        assert_eq!(f["scenario"], name, "{name}.json 的 scenario 要跟檔名一樣");
        assert_eq!(
            f["snapshot"]["format"], 4,
            "{name}.json 那包資料的 format 要是 4"
        );
        for (i, r) in f["replies"].as_array().unwrap().iter().enumerate() {
            assert_eq!(
                r["sent"]["format"], 4,
                "{name}.json 第 {i} 筆送出的 format 要是 4"
            );
            assert_eq!(
                r["reply"]["format"], 4,
                "{name}.json 第 {i} 筆回應的 format 要是 4"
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
    assert_eq!(
        first_column_after(&version, "| 欄位 |"),
        [
            "ai.last_output_at",
            "ai.doing",
            "ai.retry",
            "ai.running",
            "snooze",
            "seen_at",
            "card.priority",
            "goal",
            "held",
            "lead_plan",
            "look.off",
            "look.by",
            "label_pass",
        ],
        "「版本號」那節不讓它加一的那張表"
    );
    for count in ["不讓它加一的十三個欄位", "前九樣", "最後四樣"] {
        assert!(version.contains(count), "「版本號」那節要寫「{count}」");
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

/// 等你類別的代號，照畫面規格的順序由上到下，最後加 `other`；`confirm_start`、`scope` 是小修流程的、`all_done` 是統籌工作的、`conclusion` 是收掉前看結論的，規格還沒有，位置是這個 repo 定的。
/// 正本是 now 新版《版面規格》第 8 節的類別表（不在這個 repo）；規格改了先改這裡，再改說明。
const SPEC_CATEGORIES: [&str; 19] = [
    "choose",
    "confirm_direction",
    "confirm_start",
    "approve_plan",
    "missing_fact",
    "mockup",
    "first_take",
    "conclusion",
    "scope",
    "ci_files",
    "child_cancelled",
    "all_done",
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
        doc.contains("`other` 現在有兩種：`gate_unknown`、`after_cancelled`。"),
        "`other` 的種類要是 gate_unknown、after_cancelled 兩種；規格補了畫面位置的要改成正式類別"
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
    let optional_line = doc
        .lines()
        .find(|l| l.starts_with("**可以整欄不給的**"))
        .expect("說明找不到「可以整欄不給的」那段");
    let mut optional = ticked(optional_line.split('。').next().unwrap());
    // 平常不給、出事才給的（控制程式卡住）：同樣少了不算。
    let rare = doc
        .lines()
        .find(|l| l.starts_with("**平常整欄不給的**"))
        .expect("說明找不到「平常整欄不給的」那段");
    optional.extend(ticked(rare.split('。').next().unwrap()));
    let mut wrong = Vec::new();
    for name in SCENARIOS {
        let f = fixture(name);
        let snapshot = &f["snapshot"];
        // 「可以整欄不給的」那幾欄少了不算；哪幾欄、少了別欄會不會紅，由 web_fixtures_shape.rs 查。
        let wanted: BTreeSet<String> = snapshot_fields
            .iter()
            .filter(|f| !optional.contains(*f) || snapshot.get(f.as_str()).is_some())
            .cloned()
            .collect();
        if let Some(d) = key_diff(&wanted, &keys(snapshot)) {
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
    assert!(
        jobs.iter()
            .any(|j| j["waits_for"]["leftovers"].as_i64() > Some(0) && j["state"] == "waiting"),
        "normal.json 要有一件停在收尾的工作（waits_for.leftovers 有值、在等組）"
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
    // 失敗卡「另一個 AI」那列：截圖檢查拍正在查、查完、沒查出來三種。
    for state in ["checking", "found", "not_found"] {
        assert!(
            trouble["snapshot"]["jobs"]
                .as_array()
                .unwrap()
                .iter()
                .any(|j| j["you"]["detail"]["checkup"]["state"] == state),
            "trouble.json 要有一張失敗卡的 detail.checkup.state 是 {state}"
        );
    }
    // 被額度擋住那列跟「AI 在」那列結果五格一樣，拿掉哪一邊上面那支都看不出來。
    let blocked = |name: &str| {
        let f = fixture(name);
        let jobs = f["snapshot"]["jobs"].as_array().unwrap();
        jobs.iter().any(|j| !j["ai"]["blocked"].is_null())
    };
    let row = table_rows()
        .into_iter()
        .find(|r| r[0].contains("`ai.blocked`"))
        .expect("對照表要有被額度或叫 AI 前的檢查擋住那列");
    assert!(
        blocked(&row[7]),
        "{} 要有一件 ai.blocked 有值的工作",
        row[7]
    );
}

/// 「`ai`」那節 `step.action` 列的代號跟控制程式的動作名單（`actions::ACTIONS`，測試用的 `fake-` 不算）一樣：
/// 多一個動作沒補進說明就紅；面板的名稱表再由 `format-sync.test.mjs` 對這一行，動作多了面板一定跟著補。
#[test]
fn step_actions_match_the_program() {
    let doc = doc();
    let lines: Vec<&str> = doc
        .lines()
        .filter(|l| l.starts_with("`step` 是現在停在哪種步驟"))
        .collect();
    assert_eq!(
        lines.len(),
        1,
        "要剛好一行以「`step` 是現在停在哪種步驟」開頭"
    );
    let listed: BTreeSet<String> = codes_after(lines[0], "`action` 是控制程式做哪個動作：")
        .into_iter()
        .collect();
    let program: BTreeSet<String> = foreman_core::actions::ACTIONS
        .iter()
        .map(|a| a.name)
        .filter(|n| !n.starts_with("fake-"))
        .map(|n| n.replace('-', "_"))
        .collect();
    assert_eq!(
        listed, program,
        "格式說明 step.action 的代號跟動作名單不一樣"
    );
}

/// 說明裡寫的代號跟程式共用的那一份（`said.rs`、逐條結果的判定）一樣：多一個、少一個都紅。
#[test]
fn shared_codes_match_the_program() {
    use foreman_core::said::{
        ALERT_KINDS, DEPTH, DEPTH_NAMES, KNOW, KNOW_NAMES, LINE_NAMES, SPANS,
    };
    let doc = doc();
    let after = |has: &str, lead: &str| {
        let lines: Vec<&str> = doc.lines().filter(|l| l.contains(has)).collect();
        assert_eq!(lines.len(), 1, "要剛好一行含「{has}」");
        codes_after(lines[0], lead)
    };
    let know = "**熟悉程度、希望了解程度**";
    assert_eq!(after(know, "目前熟悉程度："), KNOW);
    assert_eq!(after(know, "希望了解程度："), DEPTH);
    // 中文名也要一樣：指令打錯時印的是程式那份，畫面選單的由 `format-sync.test.mjs` 對這一行。
    let line = doc.lines().find(|l| l.contains(know)).unwrap();
    for (codes, names) in [(KNOW, KNOW_NAMES), (DEPTH, DEPTH_NAMES)] {
        let pairs: Vec<String> = (codes.iter().zip(names))
            .map(|(code, name)| format!("`{code}` {name}"))
            .collect();
        assert_eq!(codes.len(), names.len());
        assert!(
            line.contains(&format!(
                "{}{}",
                pairs.join("、"),
                if codes == KNOW { "；" } else { "。" }
            )),
            "{pairs:?}"
        );
    }
    assert_eq!(after("| `usage` |", "是哪一段："), SPANS);
    assert_eq!(after("| `health` |", "十四種事產生："), ALERT_KINDS);
    use foreman_core::card::{COLUMNS, WORK_TYPES};
    let types: Vec<&str> = WORK_TYPES.iter().map(|(code, _)| *code).collect();
    assert_eq!(after("`type` 是哪一種工作：", "哪一種工作："), types);
    for (code, name) in WORK_TYPES {
        assert!(doc.contains(&format!("`{code}` {name}")), "{code} {name}");
    }
    assert_eq!(after("`column` 是看板哪一欄：", "哪一欄："), COLUMNS);
    let verdicts = after("| `criteria` |", "`verdict` 是");
    assert_eq!(verdicts.len(), 3, "{verdicts:?}");
    for v in &verdicts {
        let known = foreman_core::criteria::Verdict::parse(v).is_some();
        assert!(known, "逐條結果的判定 {v} 程式不認得");
    }
    // 另一個 AI 查停下原因：給人看的五種照 `Shown::ALL`，判斷三種照 `Verdict::ALL` 經存進資料檔的代號。
    use foreman::store::checkup::{Shown, verdict_code};
    let shown: Vec<&str> = Shown::ALL.iter().map(|s| s.code()).collect();
    assert_eq!(after("`checkup.state` 是", "`checkup.state` 是"), shown);
    let verdicts: Vec<&str> = (foreman::worker::checkup::Verdict::ALL.iter())
        .map(|(v, _)| verdict_code(*v))
        .collect();
    assert_eq!(
        after("`checkup.verdict` 是", "`checkup.verdict` 是"),
        verdicts
    );
    // 另一個 AI 看卡住：給人看的五種照 `Shown::ALL`，原因三種照 `Ring::ALL`，判斷三種照 `Look::ALL` 經存進資料檔的代號，判斷的字也一樣。
    use foreman::store::stall::{Ring, Shown as StallShown};
    use foreman::worker::stall::{Look, look_code};
    let shown: Vec<&str> = StallShown::ALL.iter().map(|s| s.as_str()).collect();
    assert_eq!(after("`stall.state` 是", "`stall.state` 是"), shown);
    let rings: Vec<&str> = Ring::ALL.iter().map(|r| r.as_str()).collect();
    assert_eq!(after("`stall.ring` 是", "`stall.ring` 是"), rings);
    let looks: Vec<&str> = Look::ALL.iter().map(|(l, _)| look_code(*l)).collect();
    assert_eq!(after("`stall.look` 是", "`stall.look` 是"), looks);
    let pairs: Vec<String> = (Look::ALL.iter())
        .map(|(l, word)| format!("`{}` {word}", look_code(*l)))
        .collect();
    let line = doc.lines().find(|l| l.contains("`stall.look` 是")).unwrap();
    assert!(line.contains(&pairs.join("、")), "{pairs:?}");
    // 給人看的短句每一句都有地方放：首頁那包的工作、`you`，或面板的摘要。刪掉的測試在摘要叫 `deleted`；
    // 「檢查」那句是 AI 寫的，合併卡改放程式量的（面板 `tests`、`facts`）；「要不要先給你看」帶在停在合併的原因裡（`ThroughStop::LookFirst`），面板不另放。
    let mut places = field_names(&doc, "### 欄位", "| 欄位 |");
    places.extend(field_names(&doc, "### `you`", "| 欄位 |"));
    places.extend(field_names(&doc, "### 面板的摘要", "| 欄位 |"));
    let homeless: Vec<&&str> = LINE_NAMES
        .iter()
        .filter(|n| {
            !["checks", "deleted_tests", "look_first", "mockup_first"].contains(n)
                && !places.contains(**n)
        })
        .collect();
    assert!(
        homeless.is_empty(),
        "這幾句網頁格式沒有地方放：{homeless:?}"
    );
}

/// foreman 的去處代號（`Place`）跟說明「`place` 去處」那行列的一樣：多一個少一個、拼錯都紅。
/// 資料檔 CHECK 那一份由 `store_place.rs` 比。
#[test]
fn place_codes_match_the_doc() {
    let listed: BTreeSet<String> = codes_after(&doc(), "**`place` 去處**（每件都有）：")
        .into_iter()
        .collect();
    let ours: BTreeSet<String> = Place::ALL.iter().map(|p| p.as_str().to_string()).collect();
    assert_eq!(listed.len(), 6, "說明那行應該列六個去處：{listed:?}");
    assert_eq!(ours, listed, "foreman 的去處代號跟說明列的不一樣");
    for p in Place::ALL {
        assert_eq!(Place::parse(p.as_str()), Some(p), "{p:?} 讀不回來");
        let json = serde_json::to_value(p).unwrap();
        assert_eq!(
            json,
            Value::String(p.as_str().to_string()),
            "存成 JSON 的寫法跟代號不一樣"
        );
    }
}
