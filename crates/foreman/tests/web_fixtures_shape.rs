//! 每份假資料（`web/fixtures/*.json`）逐欄照格式說明（`web/format/README.md`）檢查：
//! 欄位齊不齊、型別對不對、可不可以是 null、代號是不是說明列的那些，以及說明明寫的連帶規則
//! （例如 `state` 只在本週有值、停用的按鈕要寫原因）。
//!
//! 欄位名、型別、可否 null、每種代號有哪些值、按鈕編號範圍、只在畫面上動的按鈕、回應五種的鍵、
//! 送出內容的鍵，都從說明讀，不在這裡抄第二份：說明加一個欄位或代號、假資料沒跟上，這裡就紅。
//! 只有寫成句子的巢狀物件（`ai`、`snooze`、`you.detail` 這類）的欄位型別抄在 `NESTED`、`DETAILS`，
//! 由 `nested_shapes_match_doc` 查說明裡真的有同樣的 `{a, b}` 那一段。
//!
//! 左欄清單的 `reports`、`quizzes`、`courses`、`standups_past`、`digest` 與面板的 `digests` 也照說明的表查；
//! 工作身上的〔看完了〕、考題按鈕要指到同一份裡的那一則（`RuleReport`、`RuleQuiz` 兩條連帶規則）。
//!
//! 保護不到：說明沒明寫的關係（例如等你的哪一類該配哪幾顆按鈕）；說明用句子寫、這裡沒逐條查的幾條：
//! 可以上的課 `state` 不是 `ok` 時 `done`、`total`、`next`、`due` 要是 null，`missing` 只在 `incomplete`、`why` 只在 `error`，
//! 看過的回報不列按鈕；後端真的照格式產資料（後端還沒寫，
//! 接上網頁後端時可以拿 `check_fixture` 去查後端產的整包）；說明寫法大改時讀說明的程式會 panic 並印哪一節，
//! 要回來跟著改。
#![allow(clippy::unwrap_used, clippy::expect_used)]

mod web_common;

use serde_json::{Value, json};
use std::collections::{BTreeMap, BTreeSet};
use web_common::{
    SCENARIOS, codes_after, doc, fixture, mapping_rows, row_matches, section, table, ticked,
};

// ───────────────────────── 從說明讀出來的規格 ─────────────────────────

/// 說明欄位表裡的型別字。
#[derive(Clone, Copy, Debug, PartialEq)]
enum Word {
    Int,
    Time,
    Str,
    Code,
    Bool,
    Obj,
    Arr,
    CodeArr,
}

fn word(s: &str) -> (Word, bool) {
    let (base, null_ok) = match s.strip_suffix("或 null") {
        Some(b) => (b.trim(), true),
        None => (s.trim(), false),
    };
    let w = match base {
        "整數" => Word::Int,
        "時間" => Word::Time,
        "字串" => Word::Str,
        "代號" => Word::Code,
        "真假" => Word::Bool,
        "物件" => Word::Obj,
        "陣列" => Word::Arr,
        "代號陣列" => Word::CodeArr,
        other => panic!(
            "說明欄位表的型別「{other}」測試不認得：在 web_fixtures_shape.rs 的 word() 加上它"
        ),
    };
    (w, null_ok)
}

/// 說明欄位表的一列。`path` 是「哪張表.欄位名」，例如 `job.place`。
#[derive(Clone, Debug)]
struct Field {
    path: String,
    name: String,
    word: Word,
    null_ok: bool,
}

struct Spec {
    /// 假資料最外層的欄位名（「假資料」那節的表）。
    fixture: Vec<String>,
    snapshot: Vec<Field>,
    job: Vec<Field>,
    you: Vec<Field>,
    revision: Vec<Field>,
    /// 「`accounts` 帳號」那張表。
    account: Vec<Field>,
    /// 整包可以整欄不給的那幾欄（「可以整欄不給的」那段第一句）；其他欄少了照樣報。
    optional: BTreeSet<String>,
    /// 平常整欄不給、出事才給的（「平常整欄不給的」那段第一句）。
    rare: BTreeSet<String>,
    /// 「每週功能」那節的四張表：週與目標、早會稿、記下的事每則、檢討與試行每筆。
    week: Vec<Field>,
    standup: Vec<Field>,
    note: Vec<Field>,
    check: Vec<Field>,
    /// 「左欄清單」那節的五張表（回報、每日整理、考題、可以上的課、過去的早會稿），鍵見 `LIST_TABLES`。
    lists: BTreeMap<String, Vec<Field>>,
    /// 每種代號有哪些值，鍵見 `CODE_KEYS`。
    codes: BTreeMap<String, BTreeSet<String>>,
    /// 等你類別表的順序（`you.more` 要照它排）。
    category_order: Vec<String>,
    /// 按鈕編號範圍，例如 (1, 67)。
    buttons: (u32, u32),
    /// 只在畫面上動、`can` 一律是 true 的按鈕。
    view_only: BTreeSet<String>,
    /// 回應五種各有哪些鍵：成功的鍵是 `ok`，其他是 `error` 的值。
    replies: BTreeMap<String, BTreeSet<String>>,
    /// 送出內容的鍵（說明那段 JSON 例子）。
    sent: BTreeSet<String>,
    /// 對照表每一列（每件工作至少要對上一列）。
    mapping: Vec<Vec<String>>,
    /// 進度格每種 `track` 有幾格（「`work`（一般工作五格：計畫・核准・實作・審查・合併）」數「・」隔開的項目）。
    progress_cells: BTreeMap<String, usize>,
}

/// 從表裡讀欄位：`名` 那欄可以一格寫兩個（「`from`、`to`」）；可否 null 看 `null_col`，沒有那欄就看型別字有沒有「或 null」。
fn fields(owner: &str, t: &web_common::Table, null_col: Option<&str>) -> Vec<Field> {
    let name_col = t.col("欄位");
    let ty_col = t.col("型別");
    let null_col = null_col.map(|c| t.col(c));
    let mut out = Vec::new();
    for row in &t.rows {
        let (w, null_in_type) = word(&row[ty_col]);
        let null_ok = match null_col {
            Some(c) => match row[c].as_str() {
                "可" => true,
                "否" => null_in_type,
                other => panic!("「可否 null」那格不認得：{other}（{row:?}）"),
            },
            None => null_in_type,
        };
        for name in ticked(&row[name_col]) {
            out.push(Field {
                path: format!("{owner}.{name}"),
                name,
                word: w,
                null_ok,
            });
        }
    }
    assert!(!out.is_empty(), "{owner} 的欄位表一個欄位都沒讀到");
    out
}

/// 寫在句子裡的代號：（代號的鍵、在哪一節、那一行要含什麼、從哪幾個字之後取）。
const CODES_IN_SENTENCES: &[(&str, &str, &str, &str)] = &[
    ("job.kind", "### 欄位", "| `kind` |", "| `kind` |"),
    ("pr.state", "### 欄位", "| `pr` |", "`state` 是"),
    ("job.place", "### 三個分類欄", "**`place` 去處**", "："),
    (
        "you.other",
        "### 三個分類欄",
        "`other` 現在有兩種",
        "現在有兩種：",
    ),
    ("snapshot.mode", "## 一包首頁資料", "| `mode` |", "模式："),
    (
        "progress.track",
        "### `progress`",
        "`{track, at}`",
        "`track` 是",
    ),
    (
        "card.type",
        "### `card`",
        "`type` 是哪一種工作：",
        "`type` 是哪一種工作：",
    ),
    (
        "wait.kind",
        "### `card`",
        "`kind` 是哪一種等待：",
        "`kind` 是哪一種等待：",
    ),
    (
        "wait.set_by",
        "### `card`",
        "`set_by` 是誰設的：",
        "`set_by` 是誰設的：",
    ),
    (
        "wait.held_by",
        "### `card`",
        "`held_by` 是條件到了卻被什麼擋著：",
        "`held_by` 是條件到了卻被什麼擋著：",
    ),
    (
        "card.column",
        "### `card`",
        "`column` 是看板哪一欄：",
        "`column` 是看板哪一欄：",
    ),
    ("failed.how", "### `you`", "| `failed` |", "`how` 是"),
    (
        "failed.why_stopped",
        "### `you`",
        "| `failed` |",
        "`why_stopped` 是",
    ),
    ("failed.skip", "### `you`", "| `failed` |", "`skip` 是"),
    (
        "failed.merge_doubt",
        "### `you`",
        "| `failed` |",
        "`merge_doubt` 是",
    ),
    (
        "failed.checkup.state",
        "### `you`",
        "| `failed` |",
        "`checkup.state` 是",
    ),
    (
        "failed.checkup.verdict",
        "### `you`",
        "| `failed` |",
        "`checkup.verdict` 是",
    ),
    (
        "missing_fact.type",
        "### `you`",
        "| `missing_fact` |",
        "`type` 是值的種類",
    ),
    (
        "fixture.transport",
        "## 假資料",
        "| `transport` |",
        "| `transport` |",
    ),
    (
        "job.review_pick",
        "### 欄位",
        "| `review_pick` |",
        "選了哪個：",
    ),
    (
        "job.label_pass",
        "### 欄位",
        "| `label_pass` |",
        "停在方向確認、",
    ),
    ("week.nudge", "### 週與目標", "| `nudge` |", "入口："),
    ("standup.part", "### 早會稿", "| `lines` |", "是哪一段："),
    ("note.source", "### 記下的事", "| `source` |", "從哪來："),
    ("check.kind", "### 檢討與試行", "| `kind` |", "哪種："),
    ("quiz.state", "### 考題", "| `state` |", "到哪一步："),
    ("quiz.verdict", "### 考題", "| `tries` |", "`verdict` 是"),
    ("course.state", "### 可以上的課", "| `state` |", "哪一種："),
    (
        "blocked.why",
        "### `ai`",
        "`blocked` 是為什麼現在沒去叫 AI",
        "`why` 是",
    ),
    ("ai.chat_mode", "### `ai`", "`chat_mode` 是你在", "值："),
    (
        "retry.action",
        "### `ai`",
        "`retry` 是控制程式自己做的那一格",
        "`action` 是哪個動作：",
    ),
    (
        "step.kind",
        "### `ai`",
        "`step` 是現在停在哪種步驟",
        "`kind` 是哪種步驟：",
    ),
    (
        "step.action",
        "### `ai`",
        "`step` 是現在停在哪種步驟",
        "`action` 是控制程式做哪個動作：",
    ),
    (
        "retry.after_you",
        "### `ai`",
        "`retry` 是控制程式自己做的那一格",
        "`after_you` 是這個動作是不是你按過才做的：",
    ),
    (
        "through.why",
        "### `through`",
        "`why` 是第一個中的原因",
        "原因：",
    ),
    (
        "look.who",
        "### `look`",
        "`who` 是誰標的：",
        "`who` 是誰標的：",
    ),
    (
        "look.off",
        "### `look`",
        "`off` 是現在拿掉會怎樣：",
        "`off` 是現在拿掉會怎樣：",
    ),
    (
        "look.by",
        "### `look`",
        "`by` 是由誰放行：",
        "`by` 是由誰放行：",
    ),
    (
        "usage.span",
        "## 一包首頁資料",
        "| `usage` |",
        "`span` 是哪一段：",
    ),
];

/// 「每週功能」與「左欄清單」兩節的表：（欄位路徑的開頭、小節標題）。表頭都是「| 欄位 | 型別 | 意思 |」。
/// 前四張各有自己的 `Spec` 欄位與 `T`；`LIST_TABLES` 那幾張放在 `Spec.lists`、用 `T::Table` 查。
const WEEKLY_TABLES: &[(&str, &str)] = &[
    ("week", "### 週與目標"),
    ("standup", "### 早會稿"),
    ("note", "### 記下的事"),
    ("check", "### 檢討與試行"),
    ("report", "### 回報"),
    ("digest", "### 每日整理"),
    ("quiz", "### 考題"),
    ("course", "### 可以上的課"),
    ("standup_past", "### 過去的早會稿"),
];

/// 「左欄清單」那節的五張表（欄位路徑的開頭）。
const LIST_TABLES: &[&str] = &["report", "digest", "quiz", "course", "standup_past"];

fn weekly_table(doc: &str, owner: &str) -> web_common::Table {
    let heading = WEEKLY_TABLES
        .iter()
        .find(|(o, _)| *o == owner)
        .unwrap_or_else(|| panic!("WEEKLY_TABLES 沒有 {owner}"))
        .1;
    table(&section(doc, heading), "| 欄位 | 型別 | 意思 |")
}

/// 寫成表的代號：（代號的鍵、在哪一節、表頭）；取表的第一欄。
const CODES_IN_TABLES: &[(&str, &str, &str)] = &[
    ("job.state", "### 三個分類欄", "| 代號 | 組 | 意思 |"),
    ("you.kind", "### 三個分類欄", "| 代號 | 類別 | 擋住 AI |"),
    ("button.why", "## 按鈕", "| 代號 | 意思 |"),
    ("reply.reason", "### 做不了", "| `reason` | 意思 |"),
];

/// 欄位表裡型別是代號（或代號陣列）的欄位，各用哪一種代號。
const CODE_OF: &[(&str, &str)] = &[
    ("job.kind", "job.kind"),
    ("job.place", "job.place"),
    ("job.state", "job.state"),
    ("snapshot.mode", "snapshot.mode"),
    ("you.kind", "you.kind"),
    ("you.other", "you.other"),
    ("you.more", "you.kind"),
    ("job.review_pick", "job.review_pick"),
    ("job.label_pass", "job.label_pass"),
    ("week.nudge", "week.nudge"),
    ("note.source", "note.source"),
    ("check.kind", "check.kind"),
    ("quiz.state", "quiz.state"),
    ("course.state", "course.state"),
];

/// 「一包首頁資料」那節有三張同表頭的表，照順序切開：整包的、帳號的、改版報告的。
fn page_parts(page: &str) -> (&str, &str, &str) {
    let (top, rest) = page
        .split_once("**`accounts` 帳號**")
        .expect("「一包首頁資料」那節找不到「`accounts` 帳號」那段");
    let (accounts, revisions) = rest
        .split_once("**`revisions` 改版報告**")
        .expect("「一包首頁資料」那節找不到「`revisions` 改版報告」那段");
    (top, accounts, revisions)
}

/// 整包可以少哪幾欄：`heading` 那段（「可以整欄不給的」「平常整欄不給的」）第一句列的欄位。
fn columns_in(page: &str, heading: &str) -> BTreeSet<String> {
    let line = line_with(page, &format!("**{heading}**"));
    ticked(line.split('。').next().unwrap())
        .into_iter()
        .collect()
}

fn line_with<'a>(text: &'a str, has: &str) -> &'a str {
    let found: Vec<&str> = text.lines().filter(|l| l.contains(has)).collect();
    assert!(
        found.len() == 1,
        "要剛好一行含「{has}」，找到 {} 行",
        found.len()
    );
    found[0]
}

/// 第 `q` 題有沒有 `key` 這個選項。
fn option_of(job: &Value, q: &Value, key: Option<&Value>) -> bool {
    let questions = job.pointer("/you/detail/questions");
    questions
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter(|x| x.get("id") == Some(q))
        .filter_map(|x| x.get("options").and_then(Value::as_array))
        .flatten()
        .any(|o| o.get("key").is_some() && o.get("key") == key)
}

impl Spec {
    fn from_doc(doc: &str) -> Spec {
        let page = section(doc, "## 一包首頁資料");
        let (page_top, page_accounts, page_revisions) = page_parts(&page);
        let job_sec = section(doc, "### 欄位");
        let you_sec = section(doc, "### `you`");
        let fixture_sec = section(doc, "## 假資料");
        let send_sec = section(doc, "## 送出與回應");

        let mut codes: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();
        for (key, sec, has, after) in CODES_IN_SENTENCES {
            let text = section(doc, sec);
            let found = codes_after(line_with(&text, has), after);
            assert!(
                !found.is_empty(),
                "{key} 一個代號都沒讀到（{sec}「{has}」）"
            );
            codes.insert((*key).to_string(), found.into_iter().collect());
        }
        let mut category_order = Vec::new();
        for (key, sec, header) in CODES_IN_TABLES {
            let t = table(&section(doc, sec), header);
            let first: Vec<String> = t
                .rows
                .iter()
                .map(|r| r[0].trim_matches('`').to_string())
                .collect();
            if *key == "you.kind" {
                category_order = first.clone();
            }
            codes.insert((*key).to_string(), first.into_iter().collect());
        }
        // 工作的 `you.kind` 是「上表之一（`revision` 除外）」：除外的那幾個從 `you` 表讀。
        let you_table = table(&you_sec, "| 欄位 | 型別 | 意思 |");
        let kind_row = you_table
            .rows
            .iter()
            .find(|r| r[0] == "`kind`")
            .expect("`you` 表沒有 kind 那列");
        let excluded = codes_after(&kind_row[2], "上表之一");
        let kinds = codes.get_mut("you.kind").unwrap();
        for e in &excluded {
            assert!(kinds.remove(e), "`you.kind` 說除外的 {e} 不在等你類別表裡");
        }
        category_order.retain(|c| !excluded.contains(c));

        let replies_table = table(&send_sec, "| 情況 | 回應 | 畫面 |");
        let mut replies = BTreeMap::new();
        let mut errors = BTreeSet::new();
        for row in &replies_table.rows {
            let Some(shape) = ticked(&row[1]).into_iter().find(|t| t.starts_with('{')) else {
                continue; // 斷線：沒有回應
            };
            let mut keys = BTreeSet::new();
            let mut tag = None;
            for part in shape.trim_matches(['{', '}']).split(',') {
                let (name, value) = match part.split_once(':') {
                    Some((n, v)) => (n.trim(), Some(v.trim().trim_matches('"'))),
                    None => (part.trim(), None),
                };
                match (name, value) {
                    ("ok", Some("true")) => tag = Some("ok".to_string()),
                    ("error", Some(e)) => {
                        tag = Some(e.to_string());
                        errors.insert(e.to_string());
                    }
                    _ => {}
                }
                keys.insert(name.to_string());
            }
            let tag = tag.unwrap_or_else(|| panic!("回應「{shape}」看不出是成功還是哪種錯"));
            replies.insert(tag, keys);
        }
        codes.insert("reply.error".to_string(), errors);

        // 動作名（`check.actions` 的值要是其中之一）：動作表第二欄。
        let actions = table(
            &section(doc, "## 每顆按鈕的動作"),
            "| 按鈕 | 動作 | 退 | 兩次 | 還原與備註 | 版本號 | check | input | 範例 |",
        );
        codes.insert(
            "button.action".to_string(),
            actions
                .rows
                .iter()
                .map(|r| r[1].trim_matches('`').to_string())
                .collect(),
        );
        // 試行規則能做的動作（`check.actions` 的值）：只收動作表裡 B47 那幾列。
        codes.insert(
            "rule.action".to_string(),
            actions
                .rows
                .iter()
                .filter(|r| r[0].starts_with("B47"))
                .map(|r| r[1].trim_matches('`').to_string())
                .collect(),
        );

        let sent_json = send_sec
            .split("```json")
            .nth(1)
            .and_then(|s| s.split("```").next())
            .expect("「送出與回應」那節找不到送出內容的 JSON 例子");
        let sent: Value = serde_json::from_str(sent_json).expect("送出內容的例子不是合格的 JSON");
        let sent = sent.as_object().unwrap().keys().cloned().collect();

        let range = doc
            .split_once("B01～B")
            .expect("說明裡找不到按鈕編號範圍「B01～Bnn」")
            .1;
        let hi: String = range.chars().take_while(char::is_ascii_digit).collect();
        let view_line = line_with(doc, "**只在畫面上動、不送後端的按鈕**");
        let view_list = view_line
            .split_once('：')
            .unwrap()
            .1
            .split('。')
            .next()
            .unwrap();
        let view_only: BTreeSet<String> = view_list
            .split('、')
            .filter_map(|item| item.split_whitespace().next())
            .map(str::to_string)
            .collect();
        assert!(
            view_only.iter().all(|b| is_button_name(b)),
            "只在畫面上動的按鈕讀到不是按鈕編號的字：{view_only:?}"
        );

        let progress_sec = section(doc, "### `progress`");
        let progress_line = line_with(&progress_sec, "`{track, at}`");
        let progress_cells: BTreeMap<String, usize> = codes
            .get("progress.track")
            .unwrap()
            .iter()
            .map(|track| {
                let after = progress_line
                    .split_once(&format!("`{track}`（"))
                    .unwrap_or_else(|| panic!("進度格那句找不到「`{track}`（」"))
                    .1;
                let inside = after.split('）').next().unwrap();
                let items = inside.split_once('：').map_or(inside, |(_, x)| x);
                (track.clone(), items.split('・').count())
            })
            .collect();

        let fixture_names = ticked(
            &table(&fixture_sec, "| 欄位 | 意思 |")
                .rows
                .iter()
                .map(|r| r[0].clone())
                .collect::<Vec<_>>()
                .join(" "),
        );
        Spec {
            fixture: fixture_names,
            snapshot: fields("snapshot", &table(page_top, "| 欄位 | 型別 | 意思 |"), None),
            job: fields(
                "job",
                &table(
                    &job_sec,
                    "| 欄位 | 意思 | 型別 | 可否 null | 版本號 | foreman 現在拿得出嗎 |",
                ),
                Some("可否 null"),
            ),
            you: fields("you", &you_table, None),
            revision: fields(
                "revision",
                &table(page_revisions, "| 欄位 | 型別 | 意思 |"),
                None,
            ),
            account: fields(
                "account",
                &table(page_accounts, "| 欄位 | 型別 | 意思 |"),
                None,
            ),
            optional: columns_in(&page, "可以整欄不給的"),
            rare: columns_in(&page, "平常整欄不給的"),
            week: fields("week", &weekly_table(doc, "week"), None),
            standup: fields("standup", &weekly_table(doc, "standup"), None),
            note: fields("note", &weekly_table(doc, "note"), None),
            check: fields("check", &weekly_table(doc, "check"), None),
            lists: LIST_TABLES
                .iter()
                .map(|o| ((*o).to_string(), fields(o, &weekly_table(doc, o), None)))
                .collect(),
            codes,
            category_order,
            buttons: (1, hi.parse().expect("按鈕編號範圍的上限不是數字")),
            view_only,
            replies,
            sent,
            mapping: mapping_rows(doc),
            progress_cells,
        }
    }

    fn code_set(&self, key: &str) -> &BTreeSet<String> {
        self.codes
            .get(key)
            .unwrap_or_else(|| panic!("規格沒有讀到 {key} 這種代號"))
    }

    fn button_ok(&self, name: &str) -> bool {
        is_button_name(name)
            && name[1..]
                .parse::<u32>()
                .is_ok_and(|n| n >= self.buttons.0 && n <= self.buttons.1)
    }
}

fn is_button_name(s: &str) -> bool {
    // B 加至少兩位數：B01～B99 之後接 B100。
    s.len() >= 3 && s.starts_with('B') && s[1..].chars().all(|c| c.is_ascii_digit())
}

// ───────────────────────── 寫成句子、只能抄在這裡的形狀 ─────────────────────────

/// 一個值該長什麼樣。
#[derive(Clone, Copy, Debug)]
enum T {
    Int,
    /// 時間：非負整數（毫秒）。
    Time,
    Str,
    Bool,
    /// 代號，值是 `Spec.codes` 裡那個鍵的其中之一。
    Code(&'static str),
    Obj(&'static [(&'static str, T)]),
    Arr(&'static T),
    Opt(&'static T),
    /// 有這一欄才查、沒有不算少：少數幾筆才給的欄位。
    Maybe(&'static T),
    /// 物件，內層不查（後端放的比對值，畫面原樣送回）。
    AnyObj,
    /// 數字，可以有小數（百分比）。
    Num,
    /// 什麼都可以（使用者填的東西）。
    Any,
    /// 照說明欄位表查的：一件工作、一包首頁資料、等你、改版報告、一筆按鈕回應。
    Job,
    Snapshot,
    You,
    Revision,
    Account,
    Reply,
    /// 照「每週功能」那節的四張表查。
    Week,
    Standup,
    Note,
    Check,
    /// 照「左欄清單」那節那一張表查（鍵見 `LIST_TABLES`）。
    Table(&'static str),
    /// 照「按鈕」那節查。
    Buttons,
    /// 物件或 null，形狀看 `you.kind`，由 `check_job` 照 `DETAILS` 查。
    Detail,
}

use T::{Any, AnyObj, Arr, Bool, Code, Int, Maybe, Num, Obj, Opt, Str, Time};

const ID_TITLE: T = Obj(&[("id", Int), ("title", Str)]);
/// 畫面會印編號的別件工作：多一欄 `code`（`C1004`），還沒編到是 null。
const NAMED: T = Obj(&[("id", Int), ("code", Opt(&Str)), ("title", Str)]);
/// 停在收尾、剩事都處理完、還差交代或還在談（`waits_for.settled`）。
const SETTLED: T = Obj(&[("left", Int), ("talking", Int), ("first", Str)]);
/// 「收尾」的一件剩下的事。
const LEFTOVER: T = Obj(&[
    ("id", Int),
    ("from", ID_TITLE),
    ("what", Str),
    ("why", Str),
    ("kind", Str),
    ("kind_why", Str),
    ("advice", Str),
    ("state", Str),
    ("you", Bool),
    ("live", Bool),
    ("job", Opt(&ID_TITLE)),
    ("how", Opt(&Str)),
    ("note", Opt(&Str)),
    ("buttons", Opt(&SETTLE)),
]);

/// 還收得了的剩事的〔做好了〕〔不用做〕，收不了是 null。
const SETTLE_ONE: T = Obj(&[("can", Bool), ("check", Obj(&[("leftover", Int)]))]);
const SETTLE: T = Obj(&[("B98", SETTLE_ONE), ("B99", SETTLE_ONE)]);

/// 關掉的一件：同上，多〔拿回來〕。
const DROPPED: T = Obj(&[
    ("id", Int),
    ("from", ID_TITLE),
    ("what", Str),
    ("why", Str),
    ("kind", Str),
    ("kind_why", Str),
    ("advice", Str),
    ("state", Str),
    ("you", Bool),
    ("live", Bool),
    ("job", Opt(&ID_TITLE)),
    ("how", Opt(&Str)),
    ("note", Opt(&Str)),
    (
        "buttons",
        Obj(&[(
            "B81",
            Obj(&[("can", Bool), ("check", Obj(&[("leftover", Int)]))]),
        )]),
    ),
]);

/// 欄位表型別是物件或陣列、內層寫在句子裡的欄位。
const NESTED: &[(&str, T)] = &[
    ("snapshot.discuss", Obj(&[("exe", Str), ("db", Opt(&Str))])),
    (
        "snapshot.subprojects",
        Arr(&Obj(&[
            ("project", Str),
            ("covers", Arr(&Obj(&[("project", Str), ("name", Str)]))),
            (
                "names",
                Arr(&Obj(&[("name", Str), ("scopes", Arr(&Str)), ("rest", Int)])),
            ),
        ])),
    ),
    (
        "snapshot.new_job",
        Obj(&[
            (
                "projects",
                Arr(&Obj(&[
                    ("name", Str),
                    ("why", Opt(&Str)),
                    ("line", Opt(&Str)),
                ])),
            ),
            ("types", Arr(&Str)),
            ("mainlines", Arr(&Str)),
        ]),
    ),
    (
        "snapshot.when_met",
        Obj(&[
            ("on", Bool),
            ("ignore_pace", Bool),
            ("held", Int),
            (
                "pace",
                Opt(&Obj(&[
                    ("account", Str),
                    ("used", Opt(&Num)),
                    ("expected", Opt(&Num)),
                    ("read_at", Time),
                    ("why", Opt(&Str)),
                ])),
            ),
        ]),
    ),
    (
        "snapshot.notes_dropped",
        Arr(&Obj(&[
            ("id", Int),
            ("text", Str),
            ("title", Opt(&Str)),
            ("project", Opt(&Str)),
            ("at", Time),
            ("dropped_at", Time),
            ("buttons", T::Buttons),
        ])),
    ),
    (
        "snapshot.chores",
        Arr(&Obj(&[
            ("id", Int),
            ("project", Str),
            ("what", Str),
            ("from", Arr(&NAMED)),
            ("job", Opt(&NAMED)),
            ("waits", Opt(&Str)),
        ])),
    ),
    (
        "snapshot.wrap_up",
        Obj(&[
            (
                "blocks",
                Arr(&Obj(&[
                    ("id", Int),
                    ("project", Str),
                    ("name", Str),
                    ("why", Opt(&Str)),
                    ("alone", Bool),
                    ("talk", Opt(&Obj(&[("note", Str), ("at", Time)]))),
                    ("items", Arr(&LEFTOVER)),
                ])),
            ),
            ("dropped", Arr(&DROPPED)),
            (
                "done",
                Arr(&Obj(&[
                    ("job", ID_TITLE),
                    ("project", Str),
                    ("at", Time),
                    ("merged", Opt(&Str)),
                    ("left", Int),
                    ("blocks", Arr(&Int)),
                    (
                        "touched",
                        Opt(&Obj(&[
                            ("files", Arr(&Str)),
                            ("total", Int),
                            ("said", Opt(&Str)),
                        ])),
                    ),
                    (
                        "buttons",
                        Obj(&[(
                            "B100",
                            Obj(&[("can", Bool), ("check", Obj(&[("job", Int)]))]),
                        )]),
                    ),
                ])),
            ),
        ]),
    ),
    ("job.parent", NAMED),
    (
        "job.children",
        Obj(&[("done", Int), ("cancelled", Int), ("total", Int)]),
    ),
    (
        "job.waits_for",
        Obj(&[
            ("jobs", Arr(&NAMED)),
            ("until", Opt(&Time)),
            ("leftovers", Opt(&Int)),
            ("settled", Opt(&SETTLED)),
        ]),
    ),
    (
        "job.ai",
        Obj(&[
            ("running", Opt(&Bool)),
            ("last_output_at", Opt(&Time)),
            ("run_started_at", Opt(&Time)),
            ("doing", Opt(&Str)),
            (
                "blocked",
                Opt(&Obj(&[
                    ("why", Code("blocked.why")),
                    ("until", Opt(&Time)),
                    ("raw", Str),
                ])),
            ),
            ("chat_mode", Opt(&Code("ai.chat_mode"))),
            (
                "retry",
                Opt(&Obj(&[
                    ("action", Code("retry.action")),
                    ("after_you", Opt(&Code("retry.after_you"))),
                    ("attempt", Int),
                    ("since", Time),
                    ("next_at", Time),
                    ("give_up_at", Time),
                    ("raw", Str),
                ])),
            ),
            (
                "step",
                Opt(&Obj(&[
                    ("kind", Code("step.kind")),
                    ("action", Opt(&Code("step.action"))),
                    ("since", Opt(&Time)),
                ])),
            ),
        ]),
    ),
    (
        "job.snooze",
        Obj(&[("until", Opt(&Time)), ("on_news", Bool)]),
    ),
    (
        "job.progress",
        Obj(&[("track", Code("progress.track")), ("at", Int)]),
    ),
    (
        "job.card",
        Obj(&[
            ("type", Opt(&Code("card.type"))),
            ("column", Opt(&Code("card.column"))),
            ("guessed", Bool),
            ("name", Opt(&Str)),
            ("change", Opt(&Str)),
            ("origin", Opt(&Str)),
            ("progress", Opt(&Str)),
            ("stuck", Opt(&Str)),
            ("todo", Opt(&Str)),
            ("after", Opt(&Str)),
            ("note", Opt(&Str)),
            ("incomplete", Bool),
            (
                "wait",
                Opt(&Obj(&[
                    ("kind", Code("wait.kind")),
                    ("what", Opt(&Str)),
                    ("until", Opt(&Time)),
                    ("job", Opt(&NAMED)),
                    ("set_by", Code("wait.set_by")),
                    ("picked", Opt(&Str)),
                    ("since", Time),
                    ("met_at", Opt(&Time)),
                    ("held_by", Opt(&Code("wait.held_by"))),
                ])),
            ),
            ("came_from", Opt(&NAMED)),
            ("priority", Bool),
            ("due", Opt(&Str)),
            ("behind", Int),
        ]),
    ),
    (
        "job.pr",
        Obj(&[
            ("number", Int),
            ("state", Code("pr.state")),
            ("url", Str),
            (
                "others",
                Arr(&Obj(&[("sha", Str), ("title", Str), ("seen", Bool)])),
            ),
            ("local_only", Bool),
        ]),
    ),
    (
        "job.through",
        Obj(&[
            ("at", Time),
            (
                "stopped",
                Opt(&Obj(&[("why", Code("through.why")), ("raw", Opt(&Str))])),
            ),
        ]),
    ),
    (
        "job.look",
        Obj(&[
            ("who", Code("look.who")),
            ("why", Opt(&Str)),
            ("review_why", Opt(&Str)),
            ("late", Bool),
            ("off", Code("look.off")),
            ("by", Opt(&Code("look.by"))),
        ]),
    ),
    (
        "job.words",
        Arr(&Obj(&[("at", Time), ("text", Str), ("read", Bool)])),
    ),
    (
        "job.talking",
        Arr(&Obj(&[
            ("n", Int),
            ("gist", Str),
            ("quote", Str),
            ("at", Time),
        ])),
    ),
    (
        "job.held",
        Arr(&Obj(&[
            ("id", Int),
            ("button", Str),
            ("action", Code("button.action")),
            ("question", Opt(&Int)),
            ("input", Opt(&AnyObj)),
            ("until", Time),
        ])),
    ),
    (
        "account.stopped",
        Obj(&[("since", Time), ("until", Opt(&Time)), ("raw", Str)]),
    ),
    (
        "account.usage",
        Arr(&Obj(&[
            ("span", Code("usage.span")),
            ("used", Int),
            ("resets_at", Opt(&Time)),
        ])),
    ),
    (
        "job.grants",
        Obj(&[
            ("plan", Opt(&Bool)),
            ("merge", Opt(&Bool)),
            ("children_plan", Opt(&Bool)),
            ("children_merge", Opt(&Bool)),
        ]),
    ),
    (
        "job.sub",
        Obj(&[
            ("project", Str),
            ("name", Str),
            ("picked", Bool),
            ("auto", Opt(&Str)),
        ]),
    ),
    (
        "job.merged_into",
        Obj(&[
            ("id", Int),
            ("code", Opt(&Str)),
            ("title", Str),
            ("at", Time),
        ]),
    ),
    (
        "job.merged_in",
        Arr(&Obj(&[
            ("id", Int),
            ("title", Str),
            ("at", Time),
            ("original", Str),
        ])),
    ),
    (
        "snapshot.health",
        Arr(&Obj(&[
            ("raw", Str),
            ("since", Time),
            ("link", Maybe(&Str)),
        ])),
    ),
    ("snapshot.prevent", Obj(&[("open", Int)])),
    ("week.goals", Arr(&Obj(&[("id", Int), ("text", Str)]))),
    ("week.done_before", Arr(&Int)),
    ("week.leftover", Arr(&Int)),
    (
        "standup.lines",
        Arr(&Obj(&[
            ("n", Int),
            ("stream", Str),
            ("part", Code("standup.part")),
            ("job", Opt(&Int)),
            ("text", Str),
            ("dropped", Bool),
        ])),
    ),
    ("note.guess", ID_TITLE),
    ("report.job", ID_TITLE),
    ("quiz.job", ID_TITLE),
    (
        "quiz.tries",
        Arr(&Obj(&[
            ("answer", Str),
            ("verdict", Code("quiz.verdict")),
            ("note", Opt(&Str)),
        ])),
    ),
    ("course.next", Obj(&[("no", Int), ("title", Str)])),
];

/// `you.detail` 依類別的形狀。不在這裡的類別 `detail` 一律是 null（說明「`detail` 依類別」那張表）。
const DETAILS: &[(&str, T)] = &[
    (
        "choose",
        Obj(&[(
            "questions",
            Arr(&Obj(&[
                ("id", Int),
                ("text", Str),
                ("context", Opt(&Str)),
                (
                    "options",
                    Arr(&Obj(&[
                        ("key", Str),
                        ("text", Str),
                        ("outcome", Opt(&Str)),
                        ("recommended", Bool),
                        // 六種去向的欄位各不相同，長相由 worker_claude 對。
                        ("goes", Opt(&AnyObj)),
                    ])),
                ),
                (
                    "due",
                    Opt(&Obj(&[("at", Time), ("default", Str), ("undoable", Bool)])),
                ),
            ])),
        )]),
    ),
    (
        "failed",
        Obj(&[
            ("how", Code("failed.how")),
            ("raw", Str),
            ("pr_draft", Opt(&Int)),
            ("send_back_to", Opt(&Str)),
            ("at_merge", Bool),
            ("why_stopped", Opt(&Code("failed.why_stopped"))),
            ("step", Opt(&Str)),
            ("retry_from", Opt(&Str)),
            ("count", Opt(&Int)),
            ("skip", Opt(&Code("failed.skip"))),
            ("judged", Opt(&Bool)),
            ("merge_doubt", Opt(&Code("failed.merge_doubt"))),
            (
                "checkup",
                Opt(&Obj(&[
                    ("state", Code("failed.checkup.state")),
                    ("verdict", Opt(&Code("failed.checkup.verdict"))),
                    ("found", Opt(&Str)),
                    ("advice", Opt(&Str)),
                    ("why", Opt(&Str)),
                    ("due_at", Opt(&Time)),
                    ("held", Opt(&Str)),
                ])),
            ),
        ]),
    ),
    ("unreadable", Obj(&[("raw", Str)])),
    (
        "missing_fact",
        Obj(&[
            ("fact", Str),
            ("type", Code("missing_fact.type")),
            ("why", Opt(&Str)),
        ]),
    ),
    ("child_cancelled", Obj(&[("count", Int)])),
    ("first_take", Obj(&[("shows_conclusion", Bool)])),
    (
        "conclusion",
        Obj(&[
            ("n", Int),
            ("seen", Opt(&Obj(&[("at", Time), ("said", Str)]))),
        ]),
    ),
    (
        "by_hand",
        Obj(&[
            (
                "items",
                Arr(&Obj(&[("n", Int), ("text", Str), ("done", Bool)])),
            ),
            ("local_update", Opt(&Obj(&[("repo", Str), ("raw", Str)]))),
        ]),
    ),
];

/// 回應裡每個鍵的型別（鍵有哪些從說明的回應表讀）。
const REPLY_TYPES: &[(&str, T)] = &[
    ("format", Int),
    ("ok", Bool),
    ("job", Opt(&T::Job)),
    ("error", Code("reply.error")),
    ("current_version", Opt(&Int)),
    ("reason", Code("reply.reason")),
    ("raw", Str),
];

/// 送出內容每個鍵的型別（鍵有哪些從說明的 JSON 例子讀）。`button` 另查編號範圍。
const SENT_TYPES: &[(&str, T)] = &[
    ("format", Int),
    ("button", Str),
    // 是不是那顆按鈕的動作，由 web_actions.rs 照「每顆按鈕的動作」表查。
    ("action", Str),
    ("job", Opt(&Int)),
    ("version", Opt(&Int)),
    ("check", Opt(&AnyObj)),
    ("input", Any),
];

/// 假資料最外層每個欄位的型別：「假資料」那節的表只有欄位與意思、沒有型別欄。
const FIXTURE_TYPES: &[(&str, T)] = &[
    ("format", Int),
    ("scenario", Str),
    ("about", Str),
    ("now", Time),
    ("transport", Code("fixture.transport")),
    ("snapshot", T::Snapshot),
    (
        "replies",
        Arr(&Obj(&[
            ("button", Str),
            ("job", Opt(&Int)),
            ("sent", AnyObj),
            ("reply", T::Reply),
        ])),
    ),
];

/// 欄位表裡型別是物件或陣列、由專屬的程式查的欄位，與理由。
const OWN_CHECK: &[(&str, T, &str)] = &[
    ("snapshot.jobs", Arr(&T::Job), "逐件照「一件工作」查"),
    (
        "snapshot.revisions",
        Arr(&T::Revision),
        "照改版報告那張表查",
    ),
    (
        "snapshot.accounts",
        Arr(&T::Account),
        "逐個照「`accounts` 帳號」那張表查",
    ),
    ("snapshot.buttons", T::Buttons, "照「按鈕」那節查"),
    ("job.buttons", T::Buttons, "照「按鈕」那節查"),
    ("job.you", T::You, "照「`you`」那張表查"),
    ("you.detail", T::Detail, "依類別照 DETAILS 查"),
    ("snapshot.week", T::Week, "照「週與目標」那張表查"),
    ("snapshot.standup", T::Standup, "照「早會稿」那張表查"),
    (
        "snapshot.notes",
        Arr(&T::Note),
        "逐則照「記下的事」那張表查",
    ),
    (
        "snapshot.checks",
        Arr(&T::Check),
        "逐筆照「檢討與試行」那張表查",
    ),
    ("note.buttons", T::Buttons, "照「按鈕」那節查"),
    ("check.buttons", T::Buttons, "照「按鈕」那節查"),
    (
        "snapshot.reports",
        Arr(&T::Table("report")),
        "逐則照「回報」那張表查",
    ),
    (
        "snapshot.digest",
        T::Table("digest"),
        "照「每日整理」那張表查",
    ),
    (
        "snapshot.quizzes",
        Arr(&T::Table("quiz")),
        "逐題照「考題」那張表查",
    ),
    (
        "snapshot.courses",
        Arr(&T::Table("course")),
        "逐門照「可以上的課」那張表查",
    ),
    (
        "snapshot.standups_past",
        Arr(&T::Table("standup_past")),
        "逐份照「過去的早會稿」那張表查",
    ),
    ("report.buttons", T::Buttons, "照「按鈕」那節查"),
    ("quiz.buttons", T::Buttons, "照「按鈕」那節查"),
];

/// 物件或陣列、刻意不查內層的欄位與理由。現在沒有：說明新加一個這種欄位、又決定不查時加在這裡。
const NOT_CHECKED_INSIDE: &[(&str, &str)] = &[];

/// 說明欄位表裡一個欄位該照什麼查；找不到就回 None（`every_compound_field_is_covered` 會紅）。
fn type_of(f: &Field) -> Option<T> {
    match f.word {
        Word::Int => Some(Int),
        Word::Time => Some(Time),
        Word::Str => Some(Str),
        Word::Bool => Some(Bool),
        Word::Code => CODE_OF
            .iter()
            .find(|(p, _)| *p == f.path)
            .map(|(_, k)| Code(k)),
        Word::CodeArr => {
            const CODE_ARRAYS: &[(&str, T)] = &[
                ("you.more", Arr(&Code("you.kind"))),
                ("check.actions", Arr(&Code("rule.action"))),
            ];
            CODE_ARRAYS
                .iter()
                .find(|(p, _)| *p == f.path)
                .map(|(_, t)| *t)
        }
        Word::Obj | Word::Arr => NESTED
            .iter()
            .find(|(p, _)| *p == f.path)
            .map(|(_, t)| *t)
            .or_else(|| {
                OWN_CHECK
                    .iter()
                    .find(|(p, _, _)| *p == f.path)
                    .map(|(_, t, _)| *t)
            })
            .or_else(|| {
                NOT_CHECKED_INSIDE
                    .iter()
                    .find(|(p, _)| *p == f.path)
                    .map(|_| Any)
            }),
    }
}

// ───────────────────────── 問題 ─────────────────────────

/// 定義問題種類，同時產出 `ALL_KINDS`（不會漏列）。
macro_rules! problem_kinds {
    ($($k:ident),* $(,)?) => {
        #[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
        enum ProblemKind { $($k),* }
        const ALL_KINDS: &[ProblemKind] = &[$(ProblemKind::$k),*];
    };
}

problem_kinds![
    // 少了必填（說明表上有）的欄位
    Missing,
    // 多了說明沒有的欄位
    Extra,
    // 型別不對
    WrongType,
    // 不可 null 的欄位是 null
    NullNotAllowed,
    // 代號不是說明列的那些
    UnknownCode,
    // 不在本週卻有 `state` 或 `you`（讀不出來除外）
    OutsideWeek,
    // `state` 是等你、晚點提醒、失敗、另一個 AI 在查四種之一，`you` 卻是 null；或反過來
    YouVsState,
    // `state` 是 `failed`，`you.kind` 卻不是 `failed` 或 `unreadable`；或 `state` 是 `checking`，`you.kind` 不是 `failed`
    FailedKind,
    // 讀不出來的那件：`state` 不是 `failed`、`blocks_ai` 不是 null，或給了要從狀態算的欄位
    Unreadable,
    // `you.other` 只在 `you.kind` 是 `other` 時有值
    OtherMismatch,
    // `you.more` 重複，或放了主類別
    MoreBad,
    // `you.more` 沒照類別表的順序
    MoreOrder,
    // `detail` 跟類別對不上：該 null 的有值、`due.default` 不是選項、本機沒更新時 `items` 不是空的
    DetailShape,
    // 晚點提醒：組是 `snoozed` 卻沒有 `snooze`；`on_news` 與 `until` 對不上；擋住 AI 的卻選了「有新動靜再說」
    SnoozeBad,
    // 不是指揮線，子工作的兩格授權卻有值
    ChildGrants,
    // 指揮線沒有 `children`
    UmbrellaNoChildren,
    // `approved_waiting_start` 是 true，`state` 卻不是 `not_started`
    WaitingStart,
    // 被併走（`merged_into` 有值）卻不在放棄
    MergedNotDropped,
    // `waits_for` 有值卻沒在等任何東西，或排定時間已經過了；放著等別件、等日期的卻是 null
    WaitsFor,
    // 按鈕編號不是 B01～Bnn 範圍內的
    ButtonUnknown,
    // 停用的按鈕沒寫原因，或能按的寫了原因
    ButtonWhy,
    // 只在畫面上動的按鈕被畫成停用
    ViewOnlyDisabled,
    // 按鈕開著卻有沒開的原因，或關著卻沒有
    ButtonsOffRaw,
    // 回應的鍵跟說明那種回應不一樣，或送出內容跟外層的按鈕、工作對不上
    ReplyShape,
    // 同一份裡工作編號重複
    DuplicateId,
    // 對照表一列都對不上（place、state、you.kind、other、擋 AI 五格的組合說明沒有）
    NoTableRow,
    // 在本週卻沒有 `state`
    WeekNoState,
    // 數字超出說明寫的範圍：編號從 1 起、進度格超過那種的格數、子工作做完加取消比共幾件多
    OutOfRange,
    // 組是 `ai_gone`，`ai.running` 卻不是 false
    AiGoneRunning,
    // 工作的 `goal` 不是這份 `week.goals` 裡的編號（`week` 是 null 時一律要是 null）
    GoalUnknown,
    // `week.leftover` 的編號不是同一份裡本週的工作
    LeftoverBad,
    // 不在本週的工作有 `review_pick`
    PickOutsideWeek,
    // 該選去處的工作沒有 B44：回顧中本週沒做完的每件、規劃中 `week.leftover` 的每件
    PickButtonMissing,
    // 不該選去處的工作有 B44（上面兩種以外的，例如平常模式的每件）
    PickButtonStray,
    // 檢討與試行那筆有 B47，`actions` 卻是空的
    RuleNoActions,
    // 工作身上的〔看完了〕（B27）的 `check.report` 不是同一份 `reports` 裡這件、還沒看的那則
    ReportLink,
    // 工作身上的考題按鈕（B28）的 `check.quiz` 不是同一份 `quizzes` 裡這件、還沒答完的那題
    QuizLink,
    // PR 的網址不是 GitHub 上同一號的 PR
    PrUrl,
    // `ai.blocked` 有值，這件卻不是在做、或 AI 其實在跑
    BlockedBad,
    // `held` 指到不在等的題目、同一題兩筆、按鈕沒有那個動作、已經過了時間、有在等的卻沒有 B74，
    // 或 B12、B13 的 `check` 對到在等的那題
    HeldBad,
    // 讀不出來、或兩種「其他」（關卡沒標種類、要等的被取消），`buttons` 卻沒有 B23 放棄
    NoDrop,
];

#[derive(Debug)]
struct Problem {
    at: String,
    kind: ProblemKind,
    what: String,
}

struct Checker<'a> {
    spec: &'a Spec,
    /// 這份假資料的「現在」。
    now: Option<u64>,
    out: Vec<Problem>,
}

fn is_time(v: &Value) -> bool {
    v.is_u64()
}

fn is_int(v: &Value) -> bool {
    v.is_i64() || v.is_u64()
}

impl Checker<'_> {
    fn push(&mut self, at: &str, kind: ProblemKind, what: impl Into<String>) {
        self.out.push(Problem {
            at: at.to_string(),
            kind,
            what: what.into(),
        });
    }

    fn value(&mut self, at: &str, v: &Value, t: T) {
        match t {
            Opt(inner) => {
                if !v.is_null() {
                    self.value(at, v, *inner);
                }
                return;
            }
            Maybe(inner) => return self.value(at, v, *inner),
            Any => return,
            _ => {}
        }
        if v.is_null() {
            self.push(at, ProblemKind::NullNotAllowed, "不可以是 null");
            return;
        }
        let ok = match t {
            Int => is_int(v),
            Time => is_time(v),
            Str => v.is_string(),
            Bool => v.is_boolean(),
            Num => v.is_number(),
            Code(_) => v.is_string(),
            Arr(_) => v.is_array(),
            _ => v.is_object(),
        };
        if !ok {
            self.push(
                at,
                ProblemKind::WrongType,
                format!("應該是 {t:?}，寫的是 {v}"),
            );
            return;
        }
        match t {
            Code(key) => {
                let s = v.as_str().unwrap();
                if !self.spec.code_set(key).contains(s) {
                    self.push(
                        at,
                        ProblemKind::UnknownCode,
                        format!("不認得的代號 {s}（{key}）"),
                    );
                }
            }
            Obj(shape) => self.object(at, v, shape),
            Arr(inner) => {
                for (i, item) in v.as_array().unwrap().iter().enumerate() {
                    self.value(&format!("{at}[{i}]"), item, *inner);
                }
            }
            T::Job => self.job(at, v),
            T::Snapshot => self.snapshot(at, v),
            T::You => {
                let spec = self.spec;
                self.fields(at, v, &spec.you);
            }
            T::Revision => {
                let spec = self.spec;
                self.fields(at, v, &spec.revision);
            }
            T::Account => {
                let spec = self.spec;
                self.fields(at, v, &spec.account);
            }
            T::Reply => self.reply(at, v),
            T::Week => {
                let spec = self.spec;
                self.fields(at, v, &spec.week);
            }
            T::Standup => {
                let spec = self.spec;
                self.fields(at, v, &spec.standup);
            }
            T::Note => {
                let spec = self.spec;
                self.fields(at, v, &spec.note);
            }
            T::Check => {
                let spec = self.spec;
                self.fields(at, v, &spec.check);
                let has_b47 = v.pointer("/buttons/B47").is_some();
                let no_actions = v
                    .get("actions")
                    .and_then(Value::as_array)
                    .is_none_or(Vec::is_empty);
                if has_b47 && no_actions {
                    self.push(
                        at,
                        ProblemKind::RuleNoActions,
                        "有 B47 時 actions 不能是空的",
                    );
                }
            }
            T::Table(owner) => {
                let spec = self.spec;
                let fields = spec
                    .lists
                    .get(owner)
                    .unwrap_or_else(|| panic!("LIST_TABLES 沒有 {owner}"));
                self.fields(at, v, fields);
            }
            T::Buttons => self.buttons(at, v),
            _ => {}
        }
    }

    /// 鍵要剛好是 `names`，少的報 Missing、多的報 Extra。
    fn keys(&mut self, at: &str, v: &Value, names: &[&str]) {
        let obj = v.as_object().unwrap();
        for n in names {
            if !obj.contains_key(*n) {
                self.push(&format!("{at}.{n}"), ProblemKind::Missing, "少了這個欄位");
            }
        }
        for k in obj.keys() {
            if !names.contains(&k.as_str()) {
                self.push(&format!("{at}.{k}"), ProblemKind::Extra, "說明沒有這個欄位");
            }
        }
    }

    fn object(&mut self, at: &str, v: &Value, shape: &[(&str, T)]) {
        let there = |n: &str| v.get(n).is_some();
        let names: Vec<&str> = (shape.iter())
            .filter(|(n, t)| !matches!(t, Maybe(_)) || there(n))
            .map(|(n, _)| *n)
            .collect();
        self.keys(at, v, &names);
        for (n, t) in shape {
            if let Some(x) = v.get(*n) {
                self.value(&format!("{at}.{n}"), x, *t);
            }
        }
    }

    fn fields(&mut self, at: &str, v: &Value, fields: &[Field]) {
        let names: Vec<&str> = fields.iter().map(|f| f.name.as_str()).collect();
        self.keys(at, v, &names);
        for f in fields {
            let Some(x) = v.get(&f.name) else { continue };
            let here = format!("{at}.{}", f.name);
            if x.is_null() {
                if !f.null_ok {
                    self.push(&here, ProblemKind::NullNotAllowed, "不可以是 null");
                }
                continue;
            }
            let t = type_of(f).unwrap_or_else(|| {
                panic!("說明的 {} 是{:?}，測試不知道怎麼查它：加進 NESTED、OWN_CHECK 或 NOT_CHECKED_INSIDE", f.path, f.word)
            });
            self.value(&here, x, t);
        }
    }

    fn fixture(&mut self, name: &str, f: &Value) {
        self.now = f.get("now").and_then(Value::as_u64);
        if !f.is_object() {
            self.push(name, ProblemKind::WrongType, "最外層不是物件");
            return;
        }
        let spec = self.spec;
        let names: Vec<&str> = spec.fixture.iter().map(String::as_str).collect();
        self.keys(name, f, &names);
        for n in names {
            let t = FIXTURE_TYPES
                .iter()
                .find(|(k, _)| *k == n)
                .unwrap_or_else(|| panic!("假資料最外層的 {n} 在 FIXTURE_TYPES 沒有型別"))
                .1;
            if let Some(x) = f.get(n) {
                self.value(&format!("{name}.{n}"), x, t);
            }
        }
        if let Some(replies) = f.get("replies").and_then(Value::as_array) {
            for (i, r) in replies.iter().enumerate() {
                self.reply_item(&format!("{name}.replies[{i}]"), r);
            }
        }
    }

    fn snapshot(&mut self, at: &str, v: &Value) {
        let spec = self.spec;
        // 「可以整欄不給的」沒有那一欄＝還沒接上，不算少；有那一欄就照查。
        let here: Vec<Field> = spec
            .snapshot
            .iter()
            .filter(|f| {
                let may_miss = spec.optional.contains(&f.name) || spec.rare.contains(&f.name);
                !may_miss || v.get(&f.name).is_some()
            })
            .cloned()
            .collect();
        self.fields(at, v, &here);
        let open = v.get("buttons_open");
        let raw = v.get("buttons_off_raw");
        if let (Some(open), Some(raw)) = (open, raw)
            && (open == &Value::Bool(true)) != raw.is_null()
        {
            self.push(
                &format!("{at}.buttons_off_raw"),
                ProblemKind::ButtonsOffRaw,
                format!("buttons_open 是 {open}，沒開的原因卻是 {raw}"),
            );
        }
        let mut seen = BTreeSet::new();
        for (i, job) in v
            .get("jobs")
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
            .enumerate()
        {
            if let Some(id) = job.get("id").and_then(Value::as_u64)
                && !seen.insert(id)
            {
                self.push(
                    &format!("{at}.jobs[{i}]"),
                    ProblemKind::DuplicateId,
                    format!("編號 {id} 重複"),
                );
            }
        }
        self.weekly_links(at, v);
        self.list_links(at, v);
    }

    /// 左欄清單的連帶規則：工作身上的〔看完了〕、考題按鈕指到的那則，清單裡一定有同一則
    /// （是這件的、還沒看或還沒答完），列上按了跟清單裡按了是同一件事。
    fn list_links(&mut self, at: &str, v: &Value) {
        const LINKS: &[(&str, &str, &str, ProblemKind)] = &[
            ("B27", "report", "reports", ProblemKind::ReportLink),
            ("B28", "quiz", "quizzes", ProblemKind::QuizLink),
        ];
        for job in v
            .get("jobs")
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
        {
            for (button, key, list, kind) in LINKS {
                let Some(id) = job.pointer(&format!("/buttons/{button}/check/{key}")) else {
                    continue;
                };
                let found = v
                    .get(*list)
                    .and_then(Value::as_array)
                    .into_iter()
                    .flatten()
                    .find(|item| item.get("id") == Some(id));
                let ok = found.is_some_and(|item| {
                    item.pointer("/job/id") == job.get("id")
                        && match *key {
                            "report" => item.get("seen") == Some(&Value::Bool(false)),
                            _ => item.get("state").and_then(Value::as_str) != Some("done"),
                        }
                });
                if !ok {
                    self.push(
                        &format!("{at}.jobs（id {}）.buttons.{button}", job["id"]),
                        *kind,
                        format!(
                            "check.{key} 是 {id}，{list} 裡要有同一個編號、屬於這件、{}的那則",
                            if *key == "report" {
                                "還沒看"
                            } else {
                                "還沒答完"
                            }
                        ),
                    );
                }
            }
        }
    }

    /// 每週功能的連帶規則：工作掛的目標要在這週的目標裡、上週沒選去處的要是本週的工作、
    /// 該選去處的工作都有 B44（回顧中本週沒做完的每件、規劃中上週沒選去處的每件），其他的都沒有。
    fn weekly_links(&mut self, at: &str, v: &Value) {
        let jobs: Vec<&Value> = v
            .get("jobs")
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
            .collect();
        let week = v.get("week").filter(|w| w.is_object());
        let goal_ids: BTreeSet<i64> = week
            .and_then(|w| w.get("goals"))
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
            .filter_map(|g| g.get("id").and_then(Value::as_i64))
            .collect();
        for j in &jobs {
            if let Some(g) = j.get("goal").filter(|g| !g.is_null())
                && !g.as_i64().is_some_and(|g| goal_ids.contains(&g))
            {
                self.push(
                    &format!("{at}.jobs（id {}）.goal", j["id"]),
                    ProblemKind::GoalUnknown,
                    format!("掛到目標 {g}，這週的目標只有 {goal_ids:?}"),
                );
            }
        }
        let this_week = |id: &Value| {
            jobs.iter()
                .find(|j| j.get("id") == Some(id))
                .is_some_and(|j| j.get("place").and_then(Value::as_str) == Some("this_week"))
        };
        let leftover: Vec<&Value> = week
            .and_then(|w| w.get("leftover"))
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
            .collect();
        for id in &leftover {
            if !this_week(id) {
                self.push(
                    &format!("{at}.week.leftover"),
                    ProblemKind::LeftoverBad,
                    format!("{id} 不是這份裡本週的工作"),
                );
            }
        }
        let mode = v.get("mode").and_then(Value::as_str);
        let has_b44 = |j: &Value| j.pointer("/buttons/B44").is_some();
        for j in &jobs {
            let s = |k: &str| j.get(k).and_then(Value::as_str);
            let must = match mode {
                Some("review") => s("place") == Some("this_week") && s("state") != Some("finished"),
                Some("planning") => j.get("id").is_some_and(|id| leftover.contains(&id)),
                _ => false,
            };
            if must && !has_b44(j) {
                self.push(
                    &format!("{at}.jobs（id {}）.buttons", j["id"]),
                    ProblemKind::PickButtonMissing,
                    format!("{mode:?} 模式裡這件要選去處，buttons 卻沒有 B44"),
                );
            }
            if !must && has_b44(j) {
                self.push(
                    &format!("{at}.jobs（id {}）.buttons", j["id"]),
                    ProblemKind::PickButtonStray,
                    format!("{mode:?} 模式裡這件不用選去處，buttons 卻有 B44"),
                );
            }
        }
    }

    fn job(&mut self, at: &str, job: &Value) {
        let at = &match job.get("id") {
            Some(id) => format!("{at}（id {id}）"),
            None => at.to_string(),
        };
        let spec = self.spec;
        self.fields(at, job, &spec.job);

        let s = |k: &str| job.get(k).and_then(Value::as_str);
        let place = s("place");
        let state = s("state");
        let you = job.get("you").filter(|y| y.is_object());
        let in_you = |k: &str| you.and_then(|y| y.get(k));
        let ykind = in_you("kind").and_then(Value::as_str);
        let unreadable = ykind == Some("unreadable");
        let null = |k: &str| job.get(k).is_none_or(Value::is_null);

        // 放著等的（`card.wait` 有值）不管去處都是 `waiting`，一樣沒有 `you`。
        let parked =
            (job.pointer("/card/wait")).is_some_and(|w| !w.is_null()) && state == Some("waiting");
        if place != Some("this_week")
            && !unreadable
            && ((!null("state") && !parked) || you.is_some())
        {
            self.push(
                at,
                ProblemKind::OutsideWeek,
                format!("去處是 {place:?}，state 與 you 要是 null"),
            );
        }
        // `checking`（另一個 AI 在查停下的原因）放在做組，`you` 照樣有值，點開照畫失敗卡。
        let needs = matches!(state, Some("needs_you" | "snoozed" | "failed" | "checking"));
        if needs != you.is_some() {
            self.push(
                at,
                ProblemKind::YouVsState,
                format!(
                    "state 是 {state:?}，you 卻{}",
                    if you.is_some() { "有值" } else { "是 null" }
                ),
            );
        }
        if state == Some("failed") && !matches!(ykind, Some("failed" | "unreadable")) {
            self.push(
                at,
                ProblemKind::FailedKind,
                format!("state 是 failed，you.kind 是 {ykind:?}"),
            );
        }
        if state == Some("checking") && ykind != Some("failed") {
            self.push(
                at,
                ProblemKind::FailedKind,
                format!("state 是 checking，you.kind 是 {ykind:?}"),
            );
        }
        if unreadable {
            let ai_null = job
                .get("ai")
                .and_then(Value::as_object)
                .is_none_or(|a| a.values().all(Value::is_null));
            if state != Some("failed")
                || in_you("blocks_ai").is_some_and(|b| !b.is_null())
                || !null("progress")
                || !null("card")
                || !null("waits_for")
                || !ai_null
            {
                self.push(at, ProblemKind::Unreadable, "讀不出來的那件：state 要是 failed、blocks_ai、progress、card、waits_for 與 ai 裡的值要是 null");
            }
        }
        if (ykind == Some("other")) != in_you("other").is_some_and(|o| !o.is_null()) {
            self.push(
                at,
                ProblemKind::OtherMismatch,
                "you.other 只在 you.kind 是 other 時有值",
            );
        }
        if let Some(more) = in_you("more").and_then(Value::as_array) {
            let more: Vec<&str> = more.iter().filter_map(Value::as_str).collect();
            let set: BTreeSet<&str> = more.iter().copied().collect();
            if set.len() != more.len() || ykind.is_some_and(|k| set.contains(k)) {
                self.push(
                    &format!("{at}.you.more"),
                    ProblemKind::MoreBad,
                    "重複或放了主類別",
                );
            }
            let pos = |c: &str| self.spec.category_order.iter().position(|x| x == c);
            let idx: Vec<Option<usize>> = more.iter().map(|c| pos(c)).collect();
            if idx
                .windows(2)
                .any(|w| matches!((w[0], w[1]), (Some(a), Some(b)) if a >= b))
            {
                self.push(
                    &format!("{at}.you.more"),
                    ProblemKind::MoreOrder,
                    "沒照類別表的順序",
                );
            }
        }
        if let Some(kind) = ykind {
            match in_you("detail").filter(|d| !d.is_null()) {
                Some(detail) => self.detail(&format!("{at}.you.detail"), kind, detail),
                // 假資料要畫得出來：類別有 detail 形狀的就一定要給（後端在來源補上前可能給 null，
                // 拿這支查後端時要另外放寬）。
                None if DETAILS.iter().any(|(k, _)| *k == kind) => self.push(
                    &format!("{at}.you.detail"),
                    ProblemKind::DetailShape,
                    format!("{kind} 要有 detail"),
                ),
                None => {}
            }
        }
        if !spec.mapping.iter().any(|r| row_matches(r, job)) {
            self.push(
                at,
                ProblemKind::NoTableRow,
                format!(
                    "place {place:?}、state {state:?}、you.kind {ykind:?}、other {:?}、擋 AI {:?} 對不上對照表任何一列",
                    in_you("other"),
                    in_you("blocks_ai")
                ),
            );
        }
        self.pr_blocked_held(at, job);
        if !null("review_pick") && place != Some("this_week") {
            self.push(
                &format!("{at}.review_pick"),
                ProblemKind::PickOutsideWeek,
                format!("去處是 {place:?}，回顧選的去處只有本週的工作有"),
            );
        }
        if place == Some("this_week") && state.is_none() {
            self.push(at, ProblemKind::WeekNoState, "在本週要有 state");
        }
        // 數字用 as_i64 讀：負數也要報，as_u64 會把它當成沒有。
        if job.get("id").and_then(Value::as_i64).is_some_and(|i| i < 1) {
            self.push(&format!("{at}.id"), ProblemKind::OutOfRange, "編號從 1 起");
        }
        if let Some(p) = job.get("progress").filter(|p| p.is_object())
            && let (Some(track), Some(n)) = (
                p.get("track").and_then(Value::as_str),
                p.get("at").and_then(Value::as_i64),
            )
            && let Some(cells) = spec.progress_cells.get(track)
            && (n < 0 || n >= *cells as i64)
        {
            self.push(
                &format!("{at}.progress.at"),
                ProblemKind::OutOfRange,
                format!("{track} 只有 {cells} 格（從 0 算），寫的是 {n}"),
            );
        }
        if let Some(c) = job.get("children").filter(|c| c.is_object()) {
            let n = |k: &str| c.get(k).and_then(Value::as_i64).unwrap_or(0);
            let parts = [n("done"), n("cancelled"), n("total")];
            if parts.iter().any(|x| *x < 0) || n("done") + n("cancelled") > n("total") {
                self.push(
                    &format!("{at}.children"),
                    ProblemKind::OutOfRange,
                    "件數不能是負的，做完加取消不比共幾件多",
                );
            }
        }
        if state == Some("ai_gone") && job.pointer("/ai/running") != Some(&Value::Bool(false)) {
            self.push(
                &format!("{at}.ai.running"),
                ProblemKind::AiGoneRunning,
                "ai_gone 是做事的 AI 已經不在，running 要是 false",
            );
        }
        if state == Some("snoozed") && null("snooze") {
            self.push(at, ProblemKind::SnoozeBad, "組是 snoozed，snooze 卻是 null");
        }
        if let Some(snooze) = job.get("snooze").filter(|z| z.is_object()) {
            let on_news = snooze.get("on_news") == Some(&Value::Bool(true));
            let has_until = snooze.get("until").is_some_and(|u| !u.is_null());
            if on_news == has_until {
                self.push(
                    &format!("{at}.snooze"),
                    ProblemKind::SnoozeBad,
                    "on_news 為 true 時 until 是 null，否則 until 要有時間",
                );
            }
            if on_news && in_you("blocks_ai") == Some(&Value::Bool(true)) {
                self.push(
                    &format!("{at}.snooze"),
                    ProblemKind::SnoozeBad,
                    "擋住 AI 的類別只會有時間",
                );
            }
        }
        let umbrella = s("kind") == Some("umbrella");
        if !umbrella
            && let Some(g) = job.get("grants").filter(|g| g.is_object())
            && ["children_plan", "children_merge"]
                .iter()
                .any(|k| g.get(*k).is_some_and(|x| !x.is_null()))
        {
            self.push(
                &format!("{at}.grants"),
                ProblemKind::ChildGrants,
                "子工作的兩格授權只有指揮線有值",
            );
        }
        if umbrella && null("children") {
            self.push(at, ProblemKind::UmbrellaNoChildren, "指揮線一定有 children");
        }
        if job.get("approved_waiting_start") == Some(&Value::Bool(true))
            && place == Some("this_week")
            && state != Some("not_started")
        {
            self.push(
                at,
                ProblemKind::WaitingStart,
                format!("approved_waiting_start 是 true，state 是 {state:?}"),
            );
        }
        if !null("merged_into") && place != Some("dropped") {
            self.push(
                at,
                ProblemKind::MergedNotDropped,
                format!("被併走了，去處是 {place:?}"),
            );
        }
        // 要等的都好了、還沒被推下一步的那一小段也是 null，範例裡沒有這種。
        let set = |k: &str| job.pointer(&format!("/card/wait/{k}"));
        if matches!(set("kind").and_then(Value::as_str), Some("job" | "date"))
            && set("met_at").is_some_and(Value::is_null)
            && job.get("waits_for").is_some_and(Value::is_null)
        {
            self.push(
                &format!("{at}.waits_for"),
                ProblemKind::WaitsFor,
                "放著等別件、等日期的，等的東西也要填在這裡",
            );
        }
        if let Some(w) = job.get("waits_for").filter(|w| w.is_object()) {
            let no_jobs = w
                .get("jobs")
                .and_then(Value::as_array)
                .is_none_or(Vec::is_empty);
            let until = w.get("until").and_then(Value::as_u64);
            let left = w.get("leftovers").and_then(Value::as_i64);
            if left.is_some_and(|n| n != -1 && n < 1) {
                self.push(
                    &format!("{at}.waits_for.leftovers"),
                    ProblemKind::WaitsFor,
                    "剩下的事是 1 件以上，或 -1（沒有交過清單）",
                );
            }
            let settled = w.get("settled").filter(|v| v.is_object());
            if let Some(st) = settled {
                let n = |k: &str| st.get(k).and_then(Value::as_i64).unwrap_or(0);
                let first = st.get("first").and_then(Value::as_str).unwrap_or("");
                // 面板寫「需要你處理」、兩份副本也照 settled 算，有別的等法混在一起件數就對不上。
                if (n("left") < 1 && n("talking") < 1)
                    || first.trim().is_empty()
                    || left.is_some()
                    || !no_jobs
                    || until.is_some()
                {
                    self.push(
                        &format!("{at}.waits_for.settled"),
                        ProblemKind::WaitsFor,
                        "還差交代或還在談至少一件、第一條有字，而且沒有剩下的事、沒在等別件或日期",
                    );
                }
            }
            if no_jobs && until.is_none() && left.is_none() && settled.is_none() {
                self.push(
                    &format!("{at}.waits_for"),
                    ProblemKind::WaitsFor,
                    "沒在等任何東西時整個要是 null",
                );
            }
            if let (Some(u), Some(now)) = (until, self.now)
                && u <= now
            {
                self.push(
                    &format!("{at}.waits_for.until"),
                    ProblemKind::WaitsFor,
                    "排定時間已經過了",
                );
            }
        }
    }

    /// 第 4 版新加那三樣的連帶規則：PR 網址、被擋住的原因、等 10 秒的選擇。
    fn pr_blocked_held(&mut self, at: &str, job: &Value) {
        if let (Some(n), Some(url)) = (
            job.pointer("/pr/number").and_then(Value::as_i64),
            job.pointer("/pr/url").and_then(Value::as_str),
        ) && !(url.starts_with("https://github.com/") && url.ends_with(&format!("/pull/{n}")))
        {
            self.push(
                &format!("{at}.pr.url"),
                ProblemKind::PrUrl,
                format!("要是 GitHub 上 #{n} 的網址，寫的是 {url}"),
            );
        }
        if job.pointer("/ai/blocked").is_some_and(|b| !b.is_null())
            && (job.get("state").and_then(Value::as_str) != Some("working")
                || job.pointer("/ai/running") == Some(&Value::Bool(true)))
        {
            self.push(
                &format!("{at}.ai.blocked"),
                ProblemKind::BlockedBad,
                "被擋住的那件 state 是 working、running 不會是 true",
            );
        }
        let code = |p: &str| job.pointer(p).and_then(Value::as_str);
        if (code("/you/kind") == Some("unreadable")
            || matches!(code("/you/other"), Some("gate_unknown" | "after_cancelled")))
            && job.pointer("/buttons/B23").is_none()
        {
            self.push(
                at,
                ProblemKind::NoDrop,
                "這一類的 buttons 一定要有 B23 放棄",
            );
        }
        let held: Vec<&Value> = job
            .get("held")
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
            .collect();
        let asked: Vec<&Value> = job
            .pointer("/you/detail/questions")
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
            .filter_map(|q| q.get("id"))
            .collect();
        let mut waiting: Vec<&Value> = Vec::new();
        // 兩種會先等 10 秒：B12 選項（復原用 B74）、新工作的〔併進〕（復原用 B66，一件最多一筆）。
        let mut merges = 0;
        for h in &held {
            let (Some(q), Some(until)) = (h.get("question"), h.get("until")) else {
                continue; // 少欄位另外報
            };
            let pair = (
                h.get("button").and_then(Value::as_str),
                h.get("action").and_then(Value::as_str),
            );
            if pair == (Some("B31"), Some("job_merge_into")) {
                merges += 1;
                let why = if !q.is_null() {
                    "〔併進〕那筆的 question 要是 null"
                } else if !h.pointer("/input/into").is_some_and(Value::is_i64) {
                    "〔併進〕那筆的 input 要有 into（併進哪件）"
                } else if job.get("place").and_then(Value::as_str) != Some("undecided") {
                    "〔併進〕只在去處還沒決定的新工作上等"
                } else if merges > 1 {
                    "〔併進〕一件最多一筆"
                } else if until.as_u64() <= self.now {
                    "時間已經過了，該送出、不該還在"
                } else if job.pointer("/buttons/B66").is_none() {
                    "〔併進〕在等的，buttons 要有 B66 復原"
                } else {
                    continue;
                };
                self.push(&format!("{at}.held"), ProblemKind::HeldBad, why);
                continue;
            }
            let why = if pair != (Some("B12"), Some("question_answer")) {
                "只有 B12 選項與 B31 併進會先等 10 秒"
            } else if !asked.contains(&q) {
                "question 不是這件還沒答的題"
            } else if !option_of(job, q, h.pointer("/input/key")) {
                "選的不是那題的選項"
            } else if waiting.contains(&q) {
                "同一題最多一筆"
            } else if until.as_u64() <= self.now {
                "時間已經過了，該送出、不該還在"
            } else {
                waiting.push(q);
                continue;
            };
            self.push(&format!("{at}.held"), ProblemKind::HeldBad, why);
        }
        if held.len() > merges && job.pointer("/buttons/B74").is_none() {
            self.push(at, ProblemKind::HeldBad, "有在等的，buttons 要有 B74 復原");
        }
        for button in ["B12", "B13"] {
            if let Some(q) = job.pointer(&format!("/buttons/{button}/check/question"))
                && asked.iter().find(|a| !waiting.contains(a)) != Some(&q)
            {
                self.push(
                    &format!("{at}.buttons.{button}"),
                    ProblemKind::HeldBad,
                    format!("check.question 要是第一題還沒答、也沒在等的，寫的是 {q}"),
                );
            }
        }
    }

    fn detail(&mut self, at: &str, kind: &str, detail: &Value) {
        let Some((_, shape)) = DETAILS.iter().find(|(k, _)| *k == kind) else {
            self.push(
                at,
                ProblemKind::DetailShape,
                format!("{kind} 的 detail 要是 null"),
            );
            return;
        };
        self.value(at, detail, *shape);
        let arr = |v: &Value, k: &str| {
            v.get(k)
                .and_then(Value::as_array)
                .cloned()
                .unwrap_or_default()
        };
        if kind == "choose" {
            for q in arr(detail, "questions") {
                let keys: BTreeSet<String> = arr(&q, "options")
                    .iter()
                    .filter_map(|o| o.get("key").and_then(Value::as_str).map(str::to_string))
                    .collect();
                if let Some(d) = q.pointer("/due/default").and_then(Value::as_str)
                    && !keys.contains(d)
                {
                    self.push(
                        at,
                        ProblemKind::DetailShape,
                        format!("due.default {d} 不是這題的選項"),
                    );
                }
            }
        }
        if kind == "by_hand"
            && detail.get("local_update").is_some_and(|l| !l.is_null())
            && !arr(detail, "items").is_empty()
        {
            self.push(
                at,
                ProblemKind::DetailShape,
                "本機沒更新時 items 要是空陣列",
            );
        }
    }

    fn buttons(&mut self, at: &str, v: &Value) {
        for (name, b) in v.as_object().unwrap() {
            let here = format!("{at}.{name}");
            if !self.spec.button_ok(name) {
                self.push(&here, ProblemKind::ButtonUnknown, "不是規格裡的按鈕編號");
            }
            if !b.is_object() {
                self.push(&here, ProblemKind::WrongType, "按鈕要是物件");
                continue;
            }
            let obj = b.as_object().unwrap();
            for k in obj.keys() {
                if !["can", "check", "why", "settles", "drops_list", "ahead"].contains(&k.as_str())
                {
                    self.push(
                        &format!("{here}.{k}"),
                        ProblemKind::Extra,
                        "按鈕只有 can、check、why",
                    );
                }
            }
            match obj.get("can") {
                None => self.push(&format!("{here}.can"), ProblemKind::Missing, "少了 can"),
                Some(c) => self.value(&format!("{here}.can"), c, Bool),
            }
            if let Some(c) = obj.get("check") {
                self.value(&format!("{here}.check"), c, AnyObj);
            }
            // 後面還會問你的關卡：代號是等你那張表裡的，只有〔做到好〕給。
            if let Some(a) = obj.get("ahead") {
                self.value(&format!("{here}.ahead"), a, Arr(&Code("you.kind")));
                if name != "B83" {
                    self.push(&here, ProblemKind::Extra, "只有 B83 給 ahead");
                }
            }
            if let Some(w) = obj.get("why") {
                self.value(&format!("{here}.why"), w, Code("button.why"));
            }
            let can = obj.get("can").and_then(Value::as_bool);
            if can.is_some() && (can == Some(false)) != obj.contains_key("why") {
                self.push(&here, ProblemKind::ButtonWhy, "停用的要寫 why，能按的不寫");
            }
            if self.spec.view_only.contains(name) && can == Some(false) {
                self.push(
                    &here,
                    ProblemKind::ViewOnlyDisabled,
                    "只在畫面上動的按鈕 can 一律是 true",
                );
            }
        }
    }

    /// `replies` 的一筆：`{button, job, sent, reply}`；型別由 `fixture.replies` 的形狀查，這裡查送出內容與兩邊對得上。
    fn reply_item(&mut self, at: &str, item: &Value) {
        let Some(sent) = item.get("sent").filter(|s| s.is_object()) else {
            return;
        };
        let spec = self.spec;
        let names: Vec<&str> = spec.sent.iter().map(String::as_str).collect();
        self.keys(&format!("{at}.sent"), sent, &names);
        for n in names {
            let t = SENT_TYPES
                .iter()
                .find(|(k, _)| *k == n)
                .unwrap_or_else(|| panic!("送出內容的 {n} 在 SENT_TYPES 沒有型別"))
                .1;
            if let Some(x) = sent.get(n) {
                self.value(&format!("{at}.sent.{n}"), x, t);
            }
        }
        if let Some(b) = sent.get("button").and_then(Value::as_str)
            && !self.spec.button_ok(b)
        {
            self.push(
                &format!("{at}.sent.button"),
                ProblemKind::ButtonUnknown,
                "不是規格裡的按鈕編號",
            );
        }
        if sent.get("button") != item.get("button") || sent.get("job") != item.get("job") {
            self.push(
                at,
                ProblemKind::ReplyShape,
                "送出內容的 button、job 跟外層對不上",
            );
        }
        // 頁面層的按鈕（`job` 是 null）：版本號、成功回應的 `job`、畫面過期的 `current_version` 都是 null；
        // 工作的按鈕：要帶版本號，成功回應帶的是同一件。
        let page_level = sent.get("job").is_none_or(Value::is_null);
        let reply = item.get("reply").unwrap_or(&Value::Null);
        let null_at = |v: &Value, k: &str| v.get(k).is_none_or(Value::is_null);
        if page_level != null_at(sent, "version") {
            self.push(
                at,
                ProblemKind::ReplyShape,
                "送出的 version：頁面層的按鈕是 null，工作的按鈕要帶版本號",
            );
        }
        if reply.get("ok") == Some(&Value::Bool(true)) {
            let same = reply.pointer("/job/id") == sent.get("job");
            // 〔拿回來〕〔做好了〕〔不用做〕〔新增工作〕例外：是頁面層，但要回另開的、剩下它的或新開的那件。
            let gives = matches!(
                item.get("button").and_then(Value::as_str),
                Some("B81" | "B92" | "B98" | "B99")
            );
            if (page_level && null_at(reply, "job") == gives) || (!page_level && !same) {
                self.push(
                    at,
                    ProblemKind::ReplyShape,
                    "成功回應的 job：頁面層的按鈕是 null，工作的按鈕是送出的那件",
                );
            }
        }
        if reply.get("error").and_then(Value::as_str) == Some("stale")
            && page_level != null_at(reply, "current_version")
        {
            self.push(
                at,
                ProblemKind::ReplyShape,
                "畫面過期的 current_version：頁面層的按鈕是 null，工作的按鈕是現在的版本號",
            );
        }
    }

    fn reply(&mut self, at: &str, r: &Value) {
        let tag = if r.get("ok") == Some(&Value::Bool(true)) {
            Some("ok".to_string())
        } else {
            r.get("error").and_then(Value::as_str).map(str::to_string)
        };
        let Some(keys) = tag.as_ref().and_then(|t| self.spec.replies.get(t)).cloned() else {
            self.push(
                at,
                ProblemKind::ReplyShape,
                format!(
                    "看不出是哪種回應：ok={:?} error={:?}",
                    r.get("ok"),
                    r.get("error")
                ),
            );
            return;
        };
        let got: BTreeSet<String> = r.as_object().unwrap().keys().cloned().collect();
        if got != keys {
            self.push(
                at,
                ProblemKind::ReplyShape,
                format!("{} 的回應要剛好有 {keys:?}，寫的是 {got:?}", tag.unwrap()),
            );
        }
        for (k, x) in r.as_object().unwrap() {
            if let Some((_, t)) = REPLY_TYPES.iter().find(|(n, _)| n == k) {
                self.value(&format!("{at}.{k}"), x, *t);
            }
        }
    }
}

fn check_fixture(name: &str, f: &Value, spec: &Spec) -> Vec<Problem> {
    let mut c = Checker {
        spec,
        now: None,
        out: Vec::new(),
    };
    c.fixture(&format!("{name}.json"), f);
    c.out
}

fn report(problems: &[Problem]) -> String {
    problems
        .iter()
        .map(|p| format!("- {}：{}（{:?}）", p.at, p.what, p.kind))
        .collect::<Vec<_>>()
        .join("\n")
}

// ───────────────────────── 測試 ─────────────────────────

#[test]
fn every_fixture_matches_format() {
    let spec = Spec::from_doc(&doc());
    let mut all = Vec::new();
    for name in SCENARIOS {
        all.extend(check_fixture(name, &fixture(name), &spec));
    }
    assert!(
        all.is_empty(),
        "假資料不合格式，{} 處：\n{}",
        all.len(),
        report(&all)
    );
}

/// 一種弄壞法：拿哪份假資料、改哪一件（`job` 是 None 就改整份）、怎麼改。
struct Broken {
    file: &'static str,
    job: Option<u64>,
    edit: fn(&mut Value),
}

fn b(file: &'static str, job: Option<u64>, edit: fn(&mut Value)) -> Broken {
    Broken { file, job, edit }
}

/// 一份合格的「看回報」等你（拿來塞給不該有 `you` 的工作）。
fn report_you() -> Value {
    json!({"kind": "report", "blocks_ai": false, "since": null,
        "asks": null, "other": null, "more": [], "detail": null})
}

/// 每種問題的弄壞法。`match` 列全部：新增一種問題沒補這裡編譯不過。
fn broken_cases(kind: ProblemKind) -> Vec<Broken> {
    use ProblemKind::*;
    match kind {
        Missing => vec![
            b("normal", Some(412), |j| {
                j.as_object_mut().unwrap().remove("place_since");
            }),
            b("normal", Some(413), |j| {
                j["you"]["detail"]["questions"][0]["options"][0]
                    .as_object_mut()
                    .unwrap()
                    .remove("recommended");
            }),
            b("planning", None, |f| {
                f["snapshot"].as_object_mut().unwrap().remove("accounts");
            }),
            b("review", Some(418), |j| {
                j.as_object_mut().unwrap().remove("goal");
            }),
            b("normal", None, |f| {
                f["snapshot"]["standup"]["lines"][0]
                    .as_object_mut()
                    .unwrap()
                    .remove("part");
            }),
        ],
        Extra => vec![
            b("normal", Some(412), |j| j["color"] = json!("red")),
            b("normal", Some(412), |j| j["ai"]["mood"] = json!("ok")),
        ],
        WrongType => vec![
            b("normal", Some(412), |j| j["version"] = json!("7")),
            b("normal", Some(412), |j| j["created_at"] = json!(-1)),
            b("normal", Some(412), |j| j["you"]["more"] = json!("report")),
        ],
        NullNotAllowed => vec![
            b("normal", Some(412), |j| j["title"] = Value::Null),
            b("normal", Some(420), |j| {
                j["snooze"]["on_news"] = Value::Null
            }),
        ],
        UnknownCode => vec![
            b("normal", Some(412), |j| j["place"] = json!("someday")),
            b("normal", Some(412), |j| {
                j["you"]["kind"] = json!("revision")
            }),
            b("trouble", Some(453), |j| j["pr"]["state"] = json!("open")),
            b("normal", Some(412), |j| j["card"]["type"] = json!("chore")),
            b("normal", Some(412), |j| j["card"]["column"] = json!("plan")),
            b("review", Some(418), |j| j["review_pick"] = json!("someday")),
            b("normal", None, |f| {
                f["snapshot"]["checks"][1]["actions"] = json!(["rule_fly"]);
            }),
            // 動作表裡有、但不是 B47 的動作
            b("normal", None, |f| {
                f["snapshot"]["checks"][1]["actions"] = json!(["job_start"]);
            }),
            b("normal", None, |f| {
                f["snapshot"]["notes"][0]["source"] = json!("email");
            }),
            b("partial", Some(470), |j| {
                j["ai"]["blocked"]["why"] = json!("tired")
            }),
            b("partial", None, |f| {
                f["snapshot"]["accounts"][0]["usage"][0]["span"] = json!("month");
            }),
        ],
        OutsideWeek => vec![
            b("normal", Some(440), |j| j["state"] = json!("working")),
            b("normal", Some(440), |j| j["you"] = report_you()),
        ],
        YouVsState => vec![
            b("normal", Some(418), |j| j["state"] = json!("needs_you")),
            b("normal", Some(412), |j| j["you"] = Value::Null),
            b("normal", Some(418), |j| j["you"] = report_you()),
            b("trouble", Some(471), |j| j["you"] = Value::Null),
        ],
        FailedKind => vec![
            b("normal", Some(412), |j| j["state"] = json!("failed")),
            b("normal", Some(412), |j| j["state"] = json!("checking")),
        ],
        Unreadable => vec![
            b("trouble", Some(450), |j| {
                j["progress"] = json!({"track": "work", "at": 1});
            }),
            b("trouble", Some(450), |j| {
                j["card"] = fixture("normal")["snapshot"]["jobs"][0]["card"].clone();
            }),
            b("trouble", Some(450), |j| j["state"] = json!("needs_you")),
            b("trouble", Some(450), |j| {
                j["you"]["blocks_ai"] = json!(true)
            }),
            b("trouble", Some(450), |j| {
                j["waits_for"] = json!({"jobs": [], "until": 1_900_000_000_000_u64});
            }),
            b("trouble", Some(450), |j| j["ai"]["running"] = json!(false)),
        ],
        OtherMismatch => vec![
            b("normal", Some(412), |j| {
                j["you"]["other"] = json!("gate_unknown")
            }),
            b("trouble", Some(452), |j| j["you"]["other"] = Value::Null),
        ],
        MoreBad => vec![
            b("normal", Some(412), |j| {
                j["you"]["more"] = json!(["approve_plan"])
            }),
            b("normal", Some(412), |j| {
                j["you"]["more"] = json!(["report", "report"])
            }),
        ],
        MoreOrder => vec![b("normal", Some(412), |j| {
            j["you"]["more"] = json!(["report", "merge"]);
        })],
        DetailShape => vec![
            b("normal", Some(412), |j| {
                j["you"]["detail"] = json!({"raw": "x"})
            }),
            b("normal", Some(413), |j| {
                j["you"]["detail"]["questions"][0]["due"]["default"] = json!("z");
            }),
            b("trouble", Some(459), |j| {
                j["you"]["detail"]["items"] = json!([{"n": 1, "text": "x", "done": false}]);
            }),
            b("trouble", Some(453), |j| j["you"]["detail"] = Value::Null),
        ],
        SnoozeBad => vec![
            b("normal", Some(420), |j| j["snooze"] = Value::Null),
            b("normal", Some(420), |j| {
                j["snooze"]["on_news"] = json!(true)
            }),
            // 只踩「擋住 AI 的只會有時間」那條：on_news 與 until 本身對得上。
            b("normal", Some(420), |j| {
                j["snooze"] = json!({"until": null, "on_news": true});
            }),
        ],
        ChildGrants => vec![
            b("normal", Some(412), |j| {
                j["grants"]["children_plan"] = json!(false)
            }),
            b("normal", Some(412), |j| {
                j["grants"]["children_merge"] = json!(true)
            }),
        ],
        UmbrellaNoChildren => vec![b("normal", Some(430), |j| j["children"] = Value::Null)],
        WaitingStart => vec![b("normal", Some(412), |j| {
            j["approved_waiting_start"] = json!(true);
        })],
        MergedNotDropped => vec![b("normal", Some(412), |j| {
            j["merged_into"] = json!({"id": 1, "title": "x", "at": 1});
        })],
        WaitsFor => vec![
            b("normal", Some(422), |j| {
                j["waits_for"] = json!({"jobs": [], "until": null});
            }),
            b("normal", Some(423), |j| j["waits_for"]["until"] = json!(1)),
            b("normal", Some(434), |j| {
                j["waits_for"]["leftovers"] = json!(0)
            }),
            b("normal", Some(436), |j| {
                j["waits_for"]["settled"]["left"] = json!(0)
            }),
            b("normal", Some(436), |j| {
                j["waits_for"]["settled"]["first"] = json!(" ")
            }),
            b("normal", Some(437), |j| {
                j["waits_for"]["leftovers"] = json!(2)
            }),
            b("normal", Some(437), |j| {
                j["waits_for"]["until"] = json!(1_900_000_000_000_u64)
            }),
            b("normal", Some(436), |j| {
                j["waits_for"]["jobs"] =
                    json!([{"id": 412, "code": null, "title": "搜尋結果加上庫存"}]);
            }),
            b("act-replies", None, |f| {
                let all = f["replies"].as_array_mut().unwrap();
                let it = all.iter_mut().find(|r| r["button"] == "B87").unwrap();
                it["reply"]["job"]["waits_for"] = json!(null);
            }),
        ],
        ButtonUnknown => vec![
            b("normal", Some(412), |j| {
                j["buttons"]["B999"] = json!({"can": true})
            }),
            b("act-replies", None, |f| {
                f["replies"][0]["sent"]["button"] = json!("B999")
            }),
        ],
        ButtonWhy => vec![
            b("normal", Some(412), |j| {
                j["buttons"]["B11"] = json!({"can": false})
            }),
            b("normal", Some(412), |j| {
                j["buttons"]["B11"] = json!({"can": true, "why": "not_now"});
            }),
        ],
        ViewOnlyDisabled => vec![b("normal", Some(412), |j| {
            j["buttons"]["B10"] = json!({"can": false, "why": "not_now"});
        })],
        ButtonsOffRaw => vec![
            b("normal", None, |f| {
                f["snapshot"]["buttons_off_raw"] = json!("沒開")
            }),
            b("normal", None, |f| {
                f["snapshot"]["buttons_open"] = json!(false)
            }),
        ],
        ReplyShape => vec![
            b("act-replies", None, |f| {
                f["replies"][2]["reply"]
                    .as_object_mut()
                    .unwrap()
                    .remove("current_version");
            }),
            b("act-replies", None, |f| {
                f["replies"][2]["reply"]["error"] = json!("oops")
            }),
            b("act-replies", None, |f| f["replies"][2]["job"] = json!(1)),
            b("act-replies", None, |f| {
                f["replies"][2]["button"] = json!("B11")
            }),
            // 頁面層的按鈕（B08）帶了版本號、成功回應帶了一件工作
            b("act-replies", None, |f| {
                f["replies"][1]["sent"]["version"] = json!(3)
            }),
            b("act-replies", None, |f| {
                f["replies"][1]["reply"]["job"] = f["replies"][0]["reply"]["job"].clone();
            }),
            // 工作的按鈕：成功回應帶的是別件、畫面過期卻沒有現在的版本號
            b("act-replies", None, |f| {
                f["replies"][0]["reply"]["job"]["id"] = json!(999);
            }),
            b("act-replies", None, |f| {
                f["replies"][2]["reply"]["current_version"] = Value::Null;
            }),
            // 工作的按鈕送出沒帶版本號；頁面層的按鈕畫面過期卻帶了版本號
            b("act-replies", None, |f| {
                f["replies"][0]["sent"]["version"] = Value::Null;
            }),
            b("act-replies", None, |f| {
                f["replies"][1]["reply"] =
                    json!({"format": 4, "ok": false, "error": "stale", "current_version": 5});
            }),
        ],
        NoTableRow => vec![
            b("normal", Some(416), |j| j["you"]["blocks_ai"] = json!(true)),
            b("trouble", Some(453), |j| j["state"] = json!("needs_you")),
        ],
        WeekNoState => vec![b("normal", Some(418), |j| j["state"] = Value::Null)],
        OutOfRange => vec![
            b("normal", Some(412), |j| j["id"] = json!(0)),
            b("normal", Some(412), |j| j["progress"]["at"] = json!(5)),
            b("normal", Some(430), |j| j["children"]["done"] = json!(5)),
            b("normal", Some(430), |j| {
                j["children"]["cancelled"] = json!(9)
            }),
            b("normal", Some(430), |j| j["children"]["done"] = json!(-1)),
            b("normal", Some(412), |j| j["id"] = json!(-1)),
            b("normal", Some(412), |j| j["progress"]["at"] = json!(-1)),
        ],
        AiGoneRunning => vec![b("trouble", Some(457), |j| {
            j["ai"]["running"] = json!(true);
        })],
        GoalUnknown => vec![
            b("normal", Some(412), |j| j["goal"] = json!(99)),
            // week 是 null：任何目標都不認得
            b("act-replies", Some(412), |j| j["goal"] = json!(1)),
        ],
        LeftoverBad => vec![
            b("planning", None, |f| {
                f["snapshot"]["week"]["leftover"] = json!([999]);
            }),
            // 440 在還沒決定，不在本週（另給它 B44，免得同時違反「要選去處的都有 B44」）
            b("planning", None, |f| {
                f["snapshot"]["week"]["leftover"] = json!([440]);
                let j = f["snapshot"]["jobs"]
                    .as_array_mut()
                    .unwrap()
                    .iter_mut()
                    .find(|j| j["id"] == 440)
                    .unwrap();
                j["buttons"]["B44"] = json!({"can": true});
            }),
        ],
        PickOutsideWeek => vec![b("planning", Some(440), |j| {
            j["review_pick"] = json!("keep");
        })],
        PickButtonMissing => vec![
            // 回顧中一件沒做完的子工作
            b("review", Some(481), |j| {
                j["buttons"].as_object_mut().unwrap().remove("B44");
            }),
            // 規劃中上週沒選去處的那件
            b("planning", Some(471), |j| {
                j["buttons"].as_object_mut().unwrap().remove("B44");
            }),
        ],
        PickButtonStray => vec![
            // 平常模式
            b("normal", Some(418), |j| {
                j["buttons"]["B44"] = json!({"can": true})
            }),
            // 回顧中已經做完的
            b("review", Some(406), |j| {
                j["buttons"]["B44"] = json!({"can": true})
            }),
        ],
        RuleNoActions => vec![b("normal", None, |f| {
            f["snapshot"]["checks"][1]["actions"] = json!([]);
        })],
        DuplicateId => vec![b("normal", None, |f| {
            let first = f["snapshot"]["jobs"][0].clone();
            f["snapshot"]["jobs"].as_array_mut().unwrap().push(first);
        })],
        // 看回報那件（417）的〔看完了〕：指到不存在的那則；或那則已經看過。
        ReportLink => vec![
            b("normal", Some(417), |j| {
                j["buttons"]["B27"]["check"]["report"] = json!(9999);
            }),
            b("normal", None, |f| {
                for r in f["snapshot"]["reports"].as_array_mut().unwrap() {
                    if r["job"]["id"] == 417 {
                        r["seen"] = json!(true);
                    }
                }
            }),
        ],
        // 417 身上的考題按鈕：指到不存在的那題；或那題已經答完。
        QuizLink => vec![
            b("normal", Some(417), |j| {
                j["buttons"]["B28"]["check"]["quiz"] = json!(9999);
            }),
            b("normal", None, |f| {
                for q in f["snapshot"]["quizzes"].as_array_mut().unwrap() {
                    if q["job"]["id"] == 417 {
                        q["state"] = json!("done");
                    }
                }
            }),
        ],
        PrUrl => vec![
            b("normal", Some(416), |j| {
                j["pr"]["url"] = json!("https://github.com/example/vfa/pull/1");
            }),
            b("normal", Some(416), |j| {
                j["pr"]["url"] = json!("http://example.com/pull/233");
            }),
        ],
        BlockedBad => vec![
            b("partial", Some(470), |j| j["ai"]["running"] = json!(true)),
            b("partial", Some(470), |j| j["state"] = json!("ai_gone")),
        ],
        NoDrop => vec![
            b("trouble", Some(450), |j| {
                j["buttons"].as_object_mut().unwrap().remove("B23");
            }),
            b("trouble", Some(452), |j| {
                j["buttons"].as_object_mut().unwrap().remove("B23");
            }),
            b("trouble", Some(460), |j| {
                j["buttons"].as_object_mut().unwrap().remove("B23");
            }),
        ],
        HeldBad => vec![
            b("normal", Some(413), |j| {
                j["held"][0]["question"] = json!(999)
            }),
            b("normal", Some(413), |j| {
                j["held"][1]["question"] = json!(89)
            }),
            b("normal", Some(413), |j| j["held"][0]["until"] = json!(1)),
            b("normal", Some(413), |j| {
                j["held"][0]["input"]["key"] = json!("hide")
            }),
            b("normal", Some(413), |j| {
                j["held"][0]["button"] = json!("B13")
            }),
            b("normal", Some(413), |j| {
                j["buttons"].as_object_mut().unwrap().remove("B74");
            }),
            b("normal", Some(413), |j| {
                j["buttons"]["B12"]["check"]["question"] = json!(89);
            }),
            b("from-store", Some(35), |j| {
                j["buttons"].as_object_mut().unwrap().remove("B66");
            }),
            b("from-store", Some(35), |j| j["held"][0]["until"] = json!(1)),
            b("from-store", Some(35), |j| {
                j["held"][0]["input"] = json!({"know": "some"})
            }),
        ],
    }
}

#[test]
fn broken_cases_are_caught() {
    let spec = Spec::from_doc(&doc());
    let mut missed = Vec::new();
    for kind in ALL_KINDS {
        let cases = broken_cases(*kind);
        assert!(!cases.is_empty(), "{kind:?} 沒有弄壞法");
        for (n, case) in cases.iter().enumerate() {
            let mut f = fixture(case.file);
            match case.job {
                Some(id) => {
                    let job = f["snapshot"]["jobs"]
                        .as_array_mut()
                        .unwrap()
                        .iter_mut()
                        .find(|j| j["id"] == id)
                        .unwrap_or_else(|| panic!("{}.json 沒有 id {id} 這件", case.file));
                    (case.edit)(job);
                }
                None => (case.edit)(&mut f),
            }
            let found = check_fixture(case.file, &f, &spec);
            if !found.iter().any(|p| p.kind == *kind) {
                missed.push(format!(
                    "{kind:?} 第 {n} 種弄壞法沒被抓到，抓到的是：\n{}",
                    report(&found)
                ));
            }
        }
    }
    assert!(missed.is_empty(), "{}", missed.join("\n"));
}

/// 「可以整欄不給的」那幾欄：partial 那份剛好少這幾欄；接上一半（有的給、有的不給）也合格；
/// 其他欄少一欄就報。
#[test]
fn only_the_listed_columns_can_be_left_out() {
    let spec = Spec::from_doc(&doc());
    let all: BTreeSet<String> = spec.snapshot.iter().map(|f| f.name.clone()).collect();
    assert_eq!(spec.optional.len(), 16, "{:?}", spec.optional);
    assert!(spec.optional.is_subset(&all), "{:?}", spec.optional);
    let partial = fixture("partial");
    let given: BTreeSet<String> = partial["snapshot"]
        .as_object()
        .unwrap()
        .keys()
        .cloned()
        .collect();
    assert!(spec.rare.is_subset(&all), "{:?}", spec.rare);
    assert_eq!(
        &(&all - &given) - &spec.rare,
        spec.optional,
        "partial.json 少的欄"
    );
    // 平常不給的那欄只有演出事的那份有。
    assert!(!spec.rare.is_empty());
    for name in SCENARIOS {
        for column in &spec.rare {
            let has = fixture(name)["snapshot"].get(column).is_some();
            assert_eq!(has, name == "stalled", "{name}.json 的 {column}");
        }
    }
    // act-replies 那份大多給了空的：拿掉哪一欄都不影響別的規則，看得出是這一條放行的。
    let full = fixture("act-replies");
    for name in &all - &spec.rare {
        let name = &name;
        let mut f = full.clone();
        f["snapshot"].as_object_mut().unwrap().remove(name);
        let missing = check_fixture("act-replies", &f, &spec)
            .iter()
            .any(|p| p.kind == ProblemKind::Missing && p.at.ends_with(&format!(".{name}")));
        assert_eq!(missing, !spec.optional.contains(name), "拿掉 {name}");
    }
}

#[test]
fn doc_edits_flow_into_spec() {
    let original = doc();
    let normal = fixture("normal");

    // 欄位表多一列：每件工作都報少了它。
    let row = "| `buttons` | 這件的按鈕，見「按鈕」 | 物件 | 否 | 不會 | 有（會改東西的按鈕各自接上時才列） |";
    assert!(
        original.contains(row),
        "欄位表的 buttons 那列改過了，這支測試要跟著改"
    );
    let added = original.replace(
        row,
        &format!("{row}\n| `priority` | 測試加的 | 整數 | 否 | 會 | 有 |"),
    );
    let problems = check_fixture("normal", &normal, &Spec::from_doc(&added));
    let jobs = normal["snapshot"]["jobs"].as_array().unwrap().len();
    let missing = problems
        .iter()
        .filter(|p| p.kind == ProblemKind::Missing && p.at.ends_with(".priority"))
        .count();
    assert!(
        missing >= jobs,
        "欄位表加了 priority，{jobs} 件工作只報了 {missing} 件少這個欄位"
    );

    // 去處拿掉 paused：用到它的報不認得的代號。
    let paused = "`paused` 暫停、";
    assert!(
        original.contains(paused),
        "去處那句改過了，這支測試要跟著改"
    );
    let removed = original.replace(paused, "");
    let problems = check_fixture("normal", &normal, &Spec::from_doc(&removed));
    assert!(
        problems
            .iter()
            .any(|p| p.kind == ProblemKind::UnknownCode && p.what.contains("paused")),
        "去處拿掉 paused 之後，normal.json 那件暫停的工作沒有報不認得的代號：\n{}",
        report(&problems)
    );

    // 整包表拿掉 week 那列：假資料多出來的 week 報說明沒有這個欄位。
    let week_row = original
        .lines()
        .find(|l| l.starts_with("| `week` |"))
        .expect("整包表找不到 week 那列，這支測試要跟著改");
    let no_week = original.replace(&format!("{week_row}\n"), "");
    let problems = check_fixture("normal", &normal, &Spec::from_doc(&no_week));
    assert!(
        problems
            .iter()
            .any(|p| p.kind == ProblemKind::Extra && p.at.ends_with(".week")),
        "整包表拿掉 week 之後，normal.json 沒有報多出 week：\n{}",
        report(&problems)
    );
}

/// 一個形狀寫成說明裡的樣子：`{a, b: [{c, d}], e}`（陣列裡是物件的寫在冒號後面）。
fn render(shape: &[(&str, T)]) -> String {
    let parts: Vec<String> = shape
        .iter()
        .map(|(n, t)| match t {
            Arr(Obj(inner)) => format!("{n}: [{}]", render(inner)),
            _ => (*n).to_string(),
        })
        .collect();
    format!("{{{}}}", parts.join(", "))
}

/// 一個形狀裡所有的物件（含巢在裡面的），每個都要在說明裡找得到同樣的寫法。
fn all_objects(t: T, out: &mut Vec<String>) {
    match t {
        Obj(shape) => {
            out.push(render(shape));
            for (_, inner) in shape {
                all_objects(*inner, out);
            }
        }
        Arr(inner) | Opt(inner) | Maybe(inner) => all_objects(*inner, out),
        _ => {}
    }
}

#[test]
fn nested_shapes_match_doc() {
    let doc = doc();
    // 每個形狀只在它自己那一格找：欄位表那個欄位的「意思」、detail 表那個類別、假資料表那個欄位；
    // 另有「### `名字`」小節的，小節裡也要找得到。同樣的寫法出現在說明別處不算。
    let job_table = table(
        &section(&doc, "### 欄位"),
        "| 欄位 | 意思 | 型別 | 可否 null | 版本號 | foreman 現在拿得出嗎 |",
    );
    let detail_table = table(&section(&doc, "### `you`"), "| `kind` | `detail` |");
    let fixture_table = table(&section(&doc, "## 假資料"), "| 欄位 | 意思 |");
    let cell = |t: &web_common::Table, key: &str| -> String {
        t.rows
            .iter()
            .find(|r| r[0] == format!("`{key}`"))
            .unwrap_or_else(|| panic!("表裡找不到 `{key}` 那列"))[1]
            .clone()
    };
    let mut places: Vec<(String, String, T)> = Vec::new();
    let page_sec = section(&doc, "## 一包首頁資料");
    let (page_top, page_accounts, _) = page_parts(&page_sec);
    let page_table = table(page_top, "| 欄位 | 型別 | 意思 |");
    let account_table = table(page_accounts, "| 欄位 | 型別 | 意思 |");
    for (path, t) in NESTED {
        let weekly = WEEKLY_TABLES
            .iter()
            .find_map(|(o, _)| path.strip_prefix(&format!("{o}.")).map(|n| (*o, n)));
        let (name, text) = if let Some(n) = path.strip_prefix("job.") {
            (n, cell(&job_table, n))
        } else if let Some((owner, n)) = weekly {
            let t = weekly_table(&doc, owner);
            let row = t
                .rows
                .iter()
                .find(|r| r[0] == format!("`{n}`"))
                .unwrap_or_else(|| panic!("{owner} 那張表找不到 `{n}` 那列"));
            (n, row[2].clone())
        } else if let Some(n) = path.strip_prefix("account.") {
            let row = account_table
                .rows
                .iter()
                .find(|r| r[0] == format!("`{n}`"))
                .unwrap_or_else(|| panic!("「`accounts` 帳號」表裡找不到 `{n}` 那列"));
            (n, row[2].clone())
        } else {
            let n = path
                .strip_prefix("snapshot.")
                .expect("NESTED 只放工作、整包與每週功能四張表的欄位");
            let row = page_table
                .rows
                .iter()
                .find(|r| r[0] == format!("`{n}`"))
                .unwrap_or_else(|| panic!("「一包首頁資料」表裡找不到 `{n}` 那列"));
            (n, row[2].clone())
        };
        places.push((format!("欄位表 {name}"), text, *t));
        let heading = format!("### `{name}`");
        if doc.lines().any(|l| l.trim_end() == heading) {
            places.push((format!("「{heading}」那節"), section(&doc, &heading), *t));
        }
    }
    for (kind, t) in DETAILS {
        places.push((format!("detail 表 {kind}"), cell(&detail_table, kind), *t));
    }
    for (name, t) in FIXTURE_TYPES {
        places.push((format!("假資料表 {name}"), cell(&fixture_table, name), *t));
    }
    let mut missing = Vec::new();
    for (where_, text, t) in &places {
        let mut wanted = Vec::new();
        all_objects(*t, &mut wanted);
        for w in wanted {
            if !text.contains(&w) {
                missing.push(format!("{where_}：{w}"));
            }
        }
    }
    assert!(
        missing.is_empty(),
        "測試抄的這幾個形狀在說明那一格找不到（說明改了寫法就回來改 NESTED／DETAILS）：{missing:#?}"
    );
    // 說明「`detail` 依類別」那張表寫成物件的類別，都要在 DETAILS；寫 null 的不能在。
    let t = table(&section(&doc, "### `you`"), "| `kind` | `detail` |");
    for row in &t.rows {
        let kind = row[0].trim_matches('`');
        let has = DETAILS.iter().any(|(k, _)| *k == kind);
        let is_obj = row[1].starts_with("`{");
        assert_eq!(
            has,
            is_obj,
            "detail 表的 {kind}：說明{}寫成物件，DETAILS {}有它",
            if is_obj { "" } else { "沒" },
            if has { "" } else { "沒" }
        );
    }
    // 回應與送出內容：說明有的鍵，這裡都要有型別。
    let spec = Spec::from_doc(&doc);
    for keys in spec.replies.values() {
        for k in keys {
            assert!(
                REPLY_TYPES.iter().any(|(n, _)| n == k),
                "回應的 {k} 在 REPLY_TYPES 沒有型別"
            );
        }
    }
    for k in &spec.sent {
        assert!(
            SENT_TYPES.iter().any(|(n, _)| n == k),
            "送出內容的 {k} 在 SENT_TYPES 沒有型別"
        );
    }
    for k in &spec.fixture {
        assert!(
            FIXTURE_TYPES.iter().any(|(n, _)| n == k),
            "假資料最外層的 {k} 在 FIXTURE_TYPES 沒有型別"
        );
    }
}

#[test]
fn every_compound_field_is_covered() {
    let spec = Spec::from_doc(&doc());
    let mut uncovered = Vec::new();
    for f in spec
        .snapshot
        .iter()
        .chain(&spec.job)
        .chain(&spec.you)
        .chain(&spec.revision)
        .chain(&spec.account)
        .chain(&spec.week)
        .chain(&spec.standup)
        .chain(&spec.note)
        .chain(&spec.check)
        .chain(spec.lists.values().flatten())
    {
        if matches!(f.word, Word::Obj | Word::Arr | Word::Code | Word::CodeArr)
            && type_of(f).is_none()
        {
            uncovered.push(f.path.clone());
        }
    }
    assert!(
        uncovered.is_empty(),
        "說明這幾個欄位是物件、陣列或代號，測試沒人管：{uncovered:?}（加進 NESTED、CODE_OF、OWN_CHECK，或寫了理由的 NOT_CHECKED_INSIDE）"
    );
    // 反過來：清單裡寫的欄位，說明都還有（拿掉欄位時一起清）。
    let paths: BTreeSet<&str> = spec
        .snapshot
        .iter()
        .chain(&spec.job)
        .chain(&spec.you)
        .chain(&spec.account)
        .chain(&spec.week)
        .chain(&spec.standup)
        .chain(&spec.note)
        .chain(&spec.check)
        .chain(spec.lists.values().flatten())
        .map(|f| f.path.as_str())
        .collect();
    let listed = NESTED
        .iter()
        .map(|(p, _)| *p)
        .chain(OWN_CHECK.iter().map(|(p, _, _)| *p))
        .chain(NOT_CHECKED_INSIDE.iter().map(|(p, _)| *p))
        .chain(CODE_OF.iter().map(|(p, _)| *p));
    let stale: Vec<&str> = listed.filter(|p| !paths.contains(p)).collect();
    assert!(
        stale.is_empty(),
        "這幾個欄位說明已經沒有了，清單要清掉：{stale:?}"
    );
}
