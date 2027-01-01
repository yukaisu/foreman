//! 守 `web/format/README.md`「每顆按鈕的動作」那張表，跟說明裡的按鈕編號、`web/fixtures/` 的假資料對得上。
//!
//! 邊界：查的是——規格的每個按鈕編號在說明裡都有著落（動作表，或「只在畫面上動」那段）；
//! 動作表每一列的寫法（動作名、退、兩次、版本號、範例欄只收固定的幾種字）；假資料裡出現的按鈕都查得到；
//! 每筆送出範例的動作屬於它送的那顆按鈕、`check` 與 `input` 的欄名跟表一樣；成功的範例送出的版本號與
//! `check` 跟假資料裡那件一樣（記下的事、檢討與試行的按鈕到那一則找；回報、考題先找工作、工作身上沒有就照
//! `check.report`、`check.quiz` 到整包 `reports`、`quizzes` 找；每日整理照 `input.item` 到面板假資料的 `digests` 找）、
//! 回來的版本號照表加一或不變；
//! B41、B45 的件號清單跟同一份檔對得上；選項與復原的範例回來的 `held` 多一筆、少一筆；改版報告面板那幾顆的 `check`；
//! 範例欄寫「有」的動作都有成功的例子；〔開始〕兩種結果都有例子。
//! 保護不到：後端真的照表做事（後端還沒寫）；`input` 每欄值的型別；退與兩次抄得對不對——正本是
//! 《版面規格》第 9 節，不在這個 repo，靠改表時逐列對照與審查；成功範例回來那件除了版本號以外改得合不合理；
//! `notice_seen` 的範例有沒有指到沒有所屬工作的那則回報（只查找得到那則與它的按鈕）。
#![allow(clippy::unwrap_used, clippy::expect_used)]

mod web_common;

use foreman_core::said::{DEPTH, KNOW};
use serde_json::{Value, json};
use std::collections::BTreeSet;
use web_common::{SCENARIOS, doc, fixture, repo, section};

const ACTIONS: &str = "## 每顆按鈕的動作";
const ACTION_HEADER: &str = "| 按鈕 | 動作 |";
const ONLY_SCREEN: &str = "**只在畫面上動、不送後端的按鈕**";

/// 動作表的一列。`check`、`input` 是欄名集合，表上寫「—」的是 `None`。
#[derive(Debug)]
struct Row {
    button: String,
    label: String,
    action: String,
    retreat: String,
    twice: String,
    note: String,
    version: String,
    check: Option<BTreeSet<String>>,
    input: Option<BTreeSet<String>>,
    example: String,
}

/// 「`{a, b}`」拆成欄名集合；「—」是 `None`。其他寫法直接報錯。
fn field_set(cell: &str, row: &str) -> Option<BTreeSet<String>> {
    if cell == "—" {
        return None;
    }
    let inner = cell
        .trim_matches('`')
        .strip_prefix('{')
        .and_then(|c| c.strip_suffix('}'))
        .unwrap_or_else(|| {
            panic!("動作表 check／input 那格要寫「—」或 `{{欄, 欄}}`：{cell}（{row}）")
        });
    Some(inner.split(',').map(|f| f.trim().to_string()).collect())
}

/// 格子開頭的按鈕編號（`B11 晚點提醒` → `B11`）。
fn button_id(cell: &str) -> Option<String> {
    let digits: String = cell
        .strip_prefix('B')?
        .chars()
        .take_while(char::is_ascii_digit)
        .collect();
    // B 加至少兩位數：B01～B99 之後接 B100。
    (digits.len() >= 2).then(|| format!("B{digits}"))
}

/// 動作表每一列（不含表頭與分隔列），每列 9 格。
fn action_rows() -> Vec<Row> {
    let sec = section(&doc(), ACTIONS);
    let lines: Vec<&str> = sec
        .lines()
        .skip_while(|l| !l.starts_with(ACTION_HEADER))
        .take_while(|l| l.starts_with('|'))
        .skip(2)
        .collect();
    assert!(!lines.is_empty(), "「{ACTIONS}」那節找不到動作表");
    lines
        .iter()
        .map(|line| {
            let c: Vec<String> = line
                .trim()
                .trim_matches('|')
                .split('|')
                .map(|c| c.trim().to_string())
                .collect();
            assert_eq!(c.len(), 9, "動作表這一列不是 9 格：{line}");
            Row {
                button: button_id(&c[0])
                    .unwrap_or_else(|| panic!("動作表「按鈕」欄要用 B 加至少兩位數開頭：{line}")),
                label: c[0].clone(),
                action: c[1].trim_matches('`').to_string(),
                retreat: c[2].clone(),
                twice: c[3].clone(),
                note: c[4].clone(),
                version: c[5].clone(),
                check: field_set(&c[6], line),
                input: field_set(&c[7], line),
                example: c[8].clone(),
            }
        })
        .collect()
}

/// 一段文字裡提到的按鈕編號。
fn ids_in(text: &str) -> BTreeSet<String> {
    let chars: Vec<char> = text.chars().collect();
    (0..chars.len())
        .filter_map(|i| button_id(&chars[i..].iter().collect::<String>()))
        .collect()
}

/// 「只在畫面上動」那段開頭那串編號（到「其他按鈕都算會改東西的」為止；同一段後面提到的不算）。
fn only_screen_ids() -> BTreeSet<String> {
    ids_in(only_screen_paragraph().split(LIST_END).next().unwrap())
}

const LIST_END: &str = "其他按鈕都算會改東西的";

/// 不在動作表、也不只在畫面上動的按鈕，各要在「只在畫面上動」那段有一句交代。
const NOT_SENT_ALONE: [(&str, &str); 3] = [
    ("B32", "B32（懂多少、要懂到多深）不單獨送"),
    ("B65", "B65 打開是讀檔"),
    ("B86", "B86 沒有用到"),
];

fn only_screen_paragraph() -> String {
    let doc = doc();
    let para = doc
        .lines()
        .find(|l| l.starts_with(ONLY_SCREEN))
        .unwrap_or_else(|| panic!("說明裡找不到「{ONLY_SCREEN}」那段"));
    assert!(
        para.contains(LIST_END),
        "「{ONLY_SCREEN}」那段要有「{LIST_END}」這句"
    );
    para.to_string()
}

/// 表格那格去掉括號裡的說明（「不變（工作沒有模型欄）」→「不變」）。
fn base(cell: &str) -> &str {
    cell.split('（').next().unwrap().trim()
}

#[test]
fn every_button_number_has_a_place() {
    let doc = doc();
    let max: u32 = doc
        .split("編號 B01～B")
        .nth(1)
        .expect("說明開頭要寫按鈕用「編號 B01～Bnn」稱呼")
        .chars()
        .take_while(char::is_ascii_digit)
        .collect::<String>()
        .parse()
        .unwrap();
    let mut known: BTreeSet<String> = action_rows().into_iter().map(|r| r.button).collect();
    known.extend(only_screen_ids());
    let para = only_screen_paragraph();
    for (id, sentence) in NOT_SENT_ALONE {
        if para.contains(sentence) {
            known.insert(id.to_string());
        }
    }
    let missing: Vec<String> = (1..=max)
        .map(|n| format!("B{n:02}"))
        .filter(|b| !known.contains(b))
        .collect();
    assert!(
        missing.is_empty(),
        "這幾個按鈕在動作表與「只在畫面上動」那段都找不到：{missing:?}"
    );
}

#[test]
fn every_action_row_is_well_formed() {
    let mut wrong = Vec::new();
    for r in action_rows() {
        let ok_name = r.action.starts_with(|c: char| c.is_ascii_lowercase())
            && r.action
                .chars()
                .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_');
        if !ok_name {
            wrong.push(format!(
                "{}：動作名要是小寫英文加底線：{}",
                r.label, r.action
            ));
        }
        if !["可", "難", "不可", "—", "規格沒定"].contains(&r.retreat.as_str()) {
            wrong.push(format!(
                "{}：「退」只收可、難、不可、—、規格沒定：{}",
                r.label, r.retreat
            ));
        }
        if !["是", "否", "規格沒定"].contains(&r.twice.as_str()) {
            wrong.push(format!(
                "{}：「兩次」只收是、否、規格沒定：{}",
                r.label, r.twice
            ));
        }
        if !["加一", "不變", "看情況", "—"].contains(&base(&r.version)) {
            wrong.push(format!(
                "{}：「版本號」只收加一、不變、看情況、—：{}",
                r.label, r.version
            ));
        }
        if r.retreat == "可" && (r.note.is_empty() || r.note == "—") {
            wrong.push(format!(
                "{}：「退」是可，要寫用哪顆還原或「規格沒寫」",
                r.label
            ));
        }
        if r.example != "有" && !r.example.starts_with('等') {
            wrong.push(format!(
                "{}：「範例」寫「有」，或「等…」開頭一句為什麼還沒有",
                r.label
            ));
        }
    }
    assert!(wrong.is_empty(), "動作表這幾列寫法不對：{wrong:#?}");
}

/// 一份假資料裡出現的每顆按鈕（整包、每件工作、成功回應裡的那件）。
fn buttons_in(f: &Value) -> BTreeSet<String> {
    let mut out = BTreeSet::new();
    let mut add = |b: &Value| {
        if let Some(o) = b.as_object() {
            out.extend(o.keys().cloned());
        }
    };
    add(&f["snapshot"]["buttons"]);
    for job in f["snapshot"]["jobs"].as_array().unwrap() {
        add(&job["buttons"]);
    }
    for list in ["notes", "checks", "reports", "quizzes"] {
        for item in f["snapshot"][list].as_array().into_iter().flatten() {
            add(&item["buttons"]);
        }
    }
    for r in f["replies"].as_array().unwrap() {
        add(&r["reply"]["job"]["buttons"]);
    }
    out
}

#[test]
fn fixture_buttons_are_all_in_the_doc() {
    let mut known: BTreeSet<String> = action_rows().into_iter().map(|r| r.button).collect();
    known.extend(only_screen_ids());
    let mut wrong = Vec::new();
    for name in SCENARIOS {
        for b in buttons_in(&fixture(name)) {
            if !known.contains(&b) {
                wrong.push(format!("{name}.json 的 {b}"));
            }
        }
    }
    assert!(
        wrong.is_empty(),
        "假資料裡這幾顆按鈕在動作表與「只在畫面上動」那段都找不到：{wrong:?}"
    );
}

/// `check`、`input` 送出的欄名跟表一樣：表上「—」要送 null，否則要送物件、鍵剛好是那幾個。
fn fields_match(want: &Option<BTreeSet<String>>, got: &Value) -> bool {
    match want {
        None => got.is_null(),
        Some(w) => got
            .as_object()
            .is_some_and(|o| o.keys().cloned().collect::<BTreeSet<_>>() == *w),
    }
}

/// B41、B45 的 `check` 是 `{jobs: [{id, version}]}`：件號集合要剛好是同一份檔裡那一組，版本號都對得上。
fn job_list_problem(f: &Value, button: &str, check: &Value) -> Option<String> {
    let in_group = |j: &&Value| match button {
        "B41" => j["state"] == "not_started",
        "B45" => j["place"] == "this_week",
        _ => false,
    };
    let want: BTreeSet<(i64, i64)> = f["snapshot"]["jobs"]
        .as_array()
        .unwrap()
        .iter()
        .filter(in_group)
        .map(|j| (j["id"].as_i64().unwrap(), j["version"].as_i64().unwrap()))
        .collect();
    let got: BTreeSet<(i64, i64)> = check["jobs"]
        .as_array()?
        .iter()
        .map(|j| (j["id"].as_i64().unwrap(), j["version"].as_i64().unwrap()))
        .collect();
    (want != got).then(|| format!("{button} 的件號與版本號清單要是 {want:?}，現在是 {got:?}"))
}

/// 頁面層的動作裡，按鈕放在記下的事或檢討與試行那一則的（格式說明「按鈕放在哪」）：
/// （按鈕、動作名開頭、放在整包的哪一欄、`input` 裡哪個欄位是那一則的編號）。照按鈕與動作名判斷，
/// 不照 `input` 的鍵名：每日整理的 B49、B54 也用 `item`，卻不在 `checks`；B01 記下是 `note_add`，卻在整包。
const ITEM_ACTIONS: &[(&str, &str, &str, &str)] = &[
    ("B48", "note_", "notes", "note"),
    ("B53", "said_confirm", "notes", "said"),
    ("B27", "suggestion_", "checks", "item"),
    ("B54", "suggestion_", "checks", "item"),
    ("B47", "rule_", "checks", "rule"),
];

/// 一份情境的面板假資料（`web/fixtures/panels/<情境>.json`）；那份情境沒有面板假資料是 null。
fn panels(name: &str) -> Value {
    std::fs::read_to_string(repo().join(format!("web/fixtures/panels/{name}.json")))
        .map_or(Value::Null, |t| serde_json::from_str(&t).unwrap())
}

/// 列在整包某一欄、用 `check` 裡的編號認那一則的：（按鈕、動作名、整包的哪一欄、`check` 裡的欄名、那一則的編號在哪）。
/// 系統通知那種回報沒有所屬工作，是頁面層送出；有所屬工作的回報與考題送出帶那件，
/// 那件身上沒有這顆時（例如已經做完的工作附的考題）也到這裡找。
/// 做完的結果（`wrap_up.done`）沒有自己的編號，認的是那件工作的 `job.id`。
const CHECK_ITEMS: &[(&str, &str, &str, &str, &str)] = &[
    ("B27", "notice_seen", "reports", "report", "/id"),
    ("B27", "report_seen", "reports", "report", "/id"),
    ("B28", "quiz_", "quizzes", "quiz", "/id"),
    (
        "B81",
        "leftover_take_back",
        "wrap_up/dropped",
        "leftover",
        "/id",
    ),
    (
        "B98",
        "leftover_done",
        "wrap_up/blocks/*/items",
        "leftover",
        "/id",
    ),
    (
        "B99",
        "leftover_drop",
        "wrap_up/blocks/*/items",
        "leftover",
        "/id",
    ),
    ("B100", "result_seen", "wrap_up/done", "job", "/job/id"),
];

/// 照 `check` 裡的編號到整包那一欄找那一則；不是 `CHECK_ITEMS` 的動作回 `Ok(None)`。
/// 欄名中間的 `*` 是「每一個」：`wrap_up/blocks/*/items` 是每一塊的 `items` 接起來。
fn check_item<'a>(
    f: &'a Value,
    button: &str,
    action: &str,
    check: &Value,
) -> Result<Option<&'a Value>, String> {
    let Some((_, _, list, key, id_at)) = CHECK_ITEMS
        .iter()
        .find(|(b, p, _, _, _)| *b == button && action.starts_with(p))
    else {
        return Ok(None);
    };
    let id = &check[*key];
    let (outer, inner) = list.split_once("/*/").unwrap_or((list, ""));
    let all = f["snapshot"]
        .pointer(&format!("/{outer}"))
        .and_then(Value::as_array);
    let rows = all.into_iter().flatten().flat_map(|v| match inner {
        "" => vec![v],
        _ => (v.pointer(&format!("/{inner}")).and_then(Value::as_array))
            .map_or_else(Vec::new, |a| a.iter().collect()),
    });
    rows.into_iter()
        .find(|item| item.pointer(id_at) == Some(id))
        .map(Some)
        .ok_or_else(|| format!("{action} 的 check.{key} 是 {id}，整包的 {list} 裡找不到那一則"))
}

/// 「避免再犯」的按鈕（B101、B102）：畫面照那一筆的 `state`、`back` 畫，整包與面板都不列。照同一個條件算能不能按、check 該是什麼。
fn prevent_button(p: &Value, action: &str, check: &Value) -> Value {
    let find = |list: &str, at: &str, id: &Value| {
        let all = p["prevents"]["1"][list].as_array().unwrap();
        all.iter()
            .find(|i| i.pointer(at) == Some(id))
            .cloned()
            .unwrap_or_default()
    };
    if matches!(action, "prevent_again" | "prevent_waive") {
        let owed = find("owed", "/job/id", &check["owed"]);
        return json!({"can": owed.is_object(), "check": {"owed": owed["job"]["id"]}});
    }
    let item = find("items", "/id", &check["item"]);
    let can = match action {
        "prevent_back" => item["back"] == true,
        _ => item["state"] == "open",
    };
    json!({"can": can, "check": {"item": item["id"], "rev": item["rev"]}})
}

/// 每日整理的按鈕（B49、`digest_` 開頭的 B54）在面板假資料 `digests` 某天的 `items` 裡，照 `input.item` 找。
fn digest_item(p: &Value, input: &Value) -> Result<Value, String> {
    p["digests"]
        .as_object()
        .into_iter()
        .flat_map(|days| days.values())
        .flat_map(|day| day["items"].as_array().into_iter().flatten())
        .find(|it| it["id"] == input["item"])
        .cloned()
        .ok_or_else(|| {
            format!(
                "input.item 是 {}，面板假資料的 digests 裡找不到那一則",
                input["item"]
            )
        })
}

/// 改版報告的按鈕（B61、B62、B67）在面板假資料 `revisions` 那份（`check.revision`）裡：
/// 〔套用新版〕在整份的 `buttons`，另外兩顆在 `input.job` 那件的 `buttons`。
fn revision_button(p: &Value, button: &str, sent: &Value) -> Result<Value, String> {
    let id = sent["check"]["revision"].to_string();
    let rev = &p["revisions"][&id];
    if rev.is_null() {
        return Err(format!(
            "check.revision 是 {id}，面板假資料的 revisions 裡找不到那一份"
        ));
    }
    if button == "B62" {
        return Ok(rev["buttons"][button].clone());
    }
    rev["items"]
        .as_array()
        .into_iter()
        .flatten()
        .find(|it| it["job"] == sent["input"]["job"])
        .map(|it| it["buttons"][button].clone())
        .ok_or_else(|| {
            format!(
                "input.job 是 {}，改版報告 {id} 裡沒有那件",
                sent["input"]["job"]
            )
        })
}

/// 頁面層送出的那顆按鈕在哪一則：`Ok(None)` 是在整包的 `buttons`；`Err` 是 `input` 指到的那則找不到。
fn page_item<'a>(
    f: &'a Value,
    button: &str,
    action: &str,
    input: &Value,
) -> Result<Option<&'a Value>, String> {
    let Some((_, _, list, key)) = ITEM_ACTIONS
        .iter()
        .find(|(b, p, _, _)| *b == button && action.starts_with(p))
    else {
        return Ok(None);
    };
    let id = &input[*key];
    f["snapshot"][*list]
        .as_array()
        .into_iter()
        .flatten()
        .find(|item| item["id"] == *id)
        .map(Some)
        .ok_or_else(|| format!("{action} 的 input.{key} 是 {id}，整包的 {list} 裡找不到那一則"))
}

/// 選了先等 10 秒、按〔復原〕收回：成功後回來那件的 `held` 要跟著多一筆、少一筆，`question` 與選的也要對。
fn held_problem(action: &str, sent: &Value, jobs: &[Value], back: &Value) -> Option<String> {
    let ids = |j: &Value| -> BTreeSet<i64> {
        j["held"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|h| h["id"].as_i64())
            .collect()
    };
    let before = ids(jobs.iter().find(|j| j["id"] == sent["job"])?);
    let after = ids(back);
    match action {
        "question_answer" => {
            let new: Vec<&Value> = back["held"]
                .as_array()?
                .iter()
                .filter(|h| h["id"].as_i64().is_some_and(|i| !before.contains(&i)))
                .collect();
            let ok = new.len() == 1
                && before.is_subset(&after)
                && new[0]["question"] == sent["check"]["question"]
                && new[0]["input"] == sent["input"];
            (!ok).then(|| "選了之後 held 要剛好多一筆、是送出的那題與那個選項".to_string())
        }
        // 〔併入〕：按了先放進 held、去處不動，到時才真的併（見格式說明「held」）。
        "job_merge_into" => {
            let new: Vec<&Value> = back["held"]
                .as_array()?
                .iter()
                .filter(|h| h["id"].as_i64().is_some_and(|i| !before.contains(&i)))
                .collect();
            let ok = new.len() == 1
                && new[0]["action"] == "job_merge_into"
                && new[0]["input"] == sent["input"]
                && back["place"] == "undecided";
            (!ok).then(|| "按了〔併入〕要剛好多一筆在等、去處還是沒決定".to_string())
        }
        "job_merge_undo" => {
            let was = jobs.iter().find(|j| j["id"] == sent["job"])?;
            let merging = |j: &Value| {
                j["held"]
                    .as_array()
                    .is_some_and(|hs| hs.iter().any(|h| h["action"] == "job_merge_into"))
            };
            (!merging(was) || merging(back))
                .then(|| "〔復原〕之前那件要有〔併入〕在等、回來就沒有了".to_string())
        }
        "press_undo" => {
            let id = sent["input"]["held"].as_i64()?;
            let want: BTreeSet<i64> = before.iter().copied().filter(|i| *i != id).collect();
            (!before.contains(&id) || after != want)
                .then(|| format!("復原的那筆 {id} 本來要在 held、回來只少它一筆"))
        }
        _ => None,
    }
}

/// 改版報告面板那幾顆（B61、B62、B67）的 `check` 欄名跟動作表一樣，值指到自己那份報告與它的修改次數。
#[test]
fn revision_panel_buttons_match_the_table() {
    let rows = action_rows();
    let mut seen = BTreeSet::new();
    let mut wrong = Vec::new();
    for name in SCENARIOS {
        let p = panels(name);
        for (id, panel) in p["revisions"].as_object().into_iter().flatten() {
            let items = panel["items"].as_array().unwrap();
            for buttons in items
                .iter()
                .map(|i| &i["buttons"])
                .chain([&panel["buttons"]])
            {
                for (b, v) in buttons.as_object().unwrap() {
                    seen.insert(b.clone());
                    // 按不動的只有 `why`（格式說明「按鈕」那張表），沒有要送的 `check`。
                    if v["can"] == false {
                        continue;
                    }
                    let row = rows.iter().find(|r| r.button == *b);
                    if !row.is_some_and(|r| fields_match(&r.check, &v["check"])) {
                        wrong.push(format!("{name} 改版報告 {id} 的 {b}：check 欄名跟表不一樣"));
                    }
                    if v["check"]["revision"].as_i64() != id.parse().ok()
                        || v["check"]["version"] != panel["version"]
                    {
                        wrong.push(format!("{name} 改版報告 {id} 的 {b}：{}", v["check"]));
                    }
                }
            }
        }
    }
    assert!(wrong.is_empty(), "{wrong:#?}");
    assert_eq!(
        seen.iter().map(String::as_str).collect::<Vec<_>>(),
        ["B61", "B62", "B67"],
        "面板假資料要三顆都有"
    );
}

#[test]
fn every_reply_example_matches_the_table_and_its_fixture() {
    let rows = action_rows();
    let sent_keys: BTreeSet<String> = [
        "format", "button", "action", "job", "version", "check", "input",
    ]
    .iter()
    .map(ToString::to_string)
    .collect();
    let mut wrong = Vec::new();
    for name in SCENARIOS {
        let f = fixture(name);
        let panel = panels(name);
        let jobs = f["snapshot"]["jobs"].as_array().unwrap();
        for b in ["B41", "B45"] {
            let check = &f["snapshot"]["buttons"][b]["check"];
            if !check.is_null()
                && let Some(p) = job_list_problem(&f, b, check)
            {
                wrong.push(format!("{name}.json 整包的 {p}"));
            }
        }
        for (i, r) in f["replies"].as_array().unwrap().iter().enumerate() {
            let at = format!("{name}.json 第 {i} 筆");
            let sent = &r["sent"];
            let keys: BTreeSet<String> = sent.as_object().unwrap().keys().cloned().collect();
            if keys != sent_keys {
                wrong.push(format!(
                    "{at}：送出的欄位要剛好是 {sent_keys:?}，現在是 {keys:?}"
                ));
                continue;
            }
            let button = sent["button"].as_str().unwrap();
            let action = sent["action"].as_str().unwrap_or_default();
            let matching: Vec<&Row> = rows
                .iter()
                .filter(|row| row.button == button && row.action == action)
                .collect();
            if matching.is_empty() {
                wrong.push(format!("{at}：動作表沒有 {button} 送 {action} 這一列"));
                continue;
            }
            if !matching
                .iter()
                .any(|row| fields_match(&row.check, &sent["check"]))
            {
                wrong.push(format!(
                    "{at}：check 的欄名跟動作表 {button} {action} 那列不一樣"
                ));
            }
            if !matching
                .iter()
                .any(|row| fields_match(&row.input, &sent["input"]))
            {
                wrong.push(format!(
                    "{at}：input 的欄名跟動作表 {button} {action} 那列不一樣"
                ));
            }
            let page_level = matching.iter().all(|row| row.version == "—");
            if page_level != sent["job"].is_null() {
                wrong.push(format!(
                    "{at}：動作表版本號寫「—」的才是頁面層（job 是 null），兩邊對不上"
                ));
                continue;
            }
            if sent["check"]["jobs"].is_array()
                && let Some(p) = job_list_problem(&f, button, &sent["check"])
            {
                wrong.push(format!("{at}：送出的 {p}"));
            }
            if r["reply"]["ok"] != true {
                continue;
            }
            let digest;
            let btn = if page_level {
                // 〔取回〕〔標示完成〕〔標示不處理〕〔新增工作〕例外：回另開的、剩下它的或新開的那件。
                let gives_job = [
                    "leftover_take_back",
                    "leftover_done",
                    "leftover_drop",
                    "job_new",
                ]
                .contains(&action);
                if !sent["version"].is_null() || r["reply"]["job"].is_null() == gives_job {
                    wrong.push(format!(
                        "{at}：頁面層的送出 version 要是 null，回應 job 也是（〔取回〕〔標示完成〕〔標示不處理〕〔新增工作〕要給）"
                    ));
                }
                if action.starts_with("upgrade_") {
                    match revision_button(&panel, button, sent) {
                        Ok(b) => digest = b,
                        Err(why) => {
                            wrong.push(format!("{at}：{why}"));
                            continue;
                        }
                    }
                    &digest
                } else if action == "job_new" {
                    // 不列在 `buttons` 裡：整包的 `new_job` 有值才畫入口。
                    digest = serde_json::json!({"can": !f["snapshot"]["new_job"].is_null()});
                    &digest
                } else if action == "digest_seen" {
                    // 自動送的，不是哪一則的按鈕：日期要是面板假資料裡有的那天，借那天第一則的 B49 查。
                    let date = sent["input"]["date"].as_str().unwrap_or_default();
                    digest = panel["digests"][date]["items"][0].clone();
                    &digest["buttons"][button]
                } else if action.starts_with("prevent_") {
                    digest = prevent_button(&panel, action, &sent["check"]);
                    &digest
                } else if action.starts_with("digest_") {
                    match digest_item(&panel, &sent["input"]) {
                        Ok(item) => digest = item,
                        Err(why) => {
                            wrong.push(format!("{at}：{why}"));
                            continue;
                        }
                    }
                    &digest["buttons"][button]
                } else {
                    let found = match check_item(&f, button, action, &sent["check"]) {
                        Ok(None) => page_item(&f, button, action, &sent["input"]),
                        other => other,
                    };
                    match found {
                        Ok(Some(item)) => &item["buttons"][button],
                        Ok(None) => &f["snapshot"]["buttons"][button],
                        Err(why) => {
                            wrong.push(format!("{at}：{why}"));
                            continue;
                        }
                    }
                }
            } else {
                let Some(job) = jobs.iter().find(|j| j["id"] == sent["job"]) else {
                    wrong.push(format!("{at}：同一份檔裡找不到工作 {}", sent["job"]));
                    continue;
                };
                if sent["version"] != job["version"] {
                    wrong.push(format!("{at}：送出的版本號跟那件現在的不一樣"));
                }
                let back = &r["reply"]["job"];
                if back["id"] != sent["job"] {
                    wrong.push(format!("{at}：回來的不是同一件"));
                }
                let (sv, bv) = (
                    sent["version"].as_i64().unwrap(),
                    back["version"].as_i64().unwrap_or(-1),
                );
                match base(&matching[0].version) {
                    "加一" if bv != sv + 1 => wrong.push(format!(
                        "{at}：動作表寫加一，回來的版本號是 {bv}、送出的是 {sv}"
                    )),
                    "不變" if bv != sv => wrong.push(format!(
                        "{at}：動作表寫不變，回來的版本號是 {bv}、送出的是 {sv}"
                    )),
                    _ => {}
                }
                // 那件身上沒有這顆（例如做完的工作附的考題）：到整包的回報、考題找同一則。
                if job["buttons"][button].is_null() {
                    match check_item(&f, button, action, &sent["check"]) {
                        Ok(Some(item)) if item["job"]["id"] == sent["job"] => {
                            &item["buttons"][button]
                        }
                        Ok(Some(_)) => {
                            wrong.push(format!("{at}：check 指到的那則不屬於送出的這件"));
                            continue;
                        }
                        Ok(None) => &job["buttons"][button],
                        Err(why) => {
                            wrong.push(format!("{at}：{why}"));
                            continue;
                        }
                    }
                } else {
                    &job["buttons"][button]
                }
            };
            // B78〔看過這件〕不列在 `buttons`（打開面板時畫面自動送），不查能不能按。
            if btn["can"] != true && button != "B78" {
                wrong.push(format!("{at}：成功的例子，那顆按鈕在假資料裡要能按"));
            }
            if let Some(p) = held_problem(action, sent, jobs, &r["reply"]["job"]) {
                wrong.push(format!("{at}：{p}"));
            }
            if action == "criteria_edit" {
                let now = &panel["jobs"][sent["job"].to_string()]["criteria"]["version"];
                if sent["check"]["criteria"] != *now {
                    wrong.push(format!("{at}：check.criteria 要是面板上那一版（{now}）"));
                }
            }
            for (key, codes) in [("know", KNOW), ("depth", DEPTH)] {
                let v = &sent["input"][key];
                if !v.is_null() && !v.as_str().is_some_and(|v| codes.contains(&v)) {
                    wrong.push(format!("{at}：input.{key} 要送代號 {codes:?}，寫的是 {v}"));
                }
            }
            let want_check = btn.get("check").cloned().unwrap_or(Value::Null);
            if sent["check"] != want_check {
                wrong.push(format!(
                    "{at}：送出的 check 要原樣是假資料裡那顆按鈕的 check"
                ));
            }
        }
    }
    assert!(wrong.is_empty(), "這幾筆送出範例對不上：{wrong:#?}");
}

/// 各份假資料合起來，按了成功的（按鈕, 動作）。
fn successes() -> Vec<(String, String, Value)> {
    let mut out = Vec::new();
    for name in SCENARIOS {
        let f = fixture(name);
        for r in f["replies"].as_array().unwrap() {
            if r["reply"]["ok"] == true {
                out.push((
                    r["sent"]["button"].as_str().unwrap().to_string(),
                    r["sent"]["action"].as_str().unwrap_or_default().to_string(),
                    r["reply"]["job"].clone(),
                ));
            }
        }
    }
    out
}

#[test]
fn every_row_marked_with_example_has_one() {
    let ok = successes();
    let missing: Vec<String> = action_rows()
        .iter()
        .filter(|r| r.example == "有")
        .filter(|r| !ok.iter().any(|(b, a, _)| *b == r.button && *a == r.action))
        .map(|r| format!("{} {}", r.label, r.action))
        .collect();
    assert!(
        missing.is_empty(),
        "動作表範例寫「有」，但假資料裡沒有按了成功的例子：{missing:?}"
    );
}

#[test]
fn start_button_shows_both_outcomes() {
    let starts: Vec<Value> = successes()
        .into_iter()
        .filter(|(b, a, _)| b == "B33" && a == "job_start")
        .map(|(_, _, job)| job)
        .collect();
    assert!(
        starts.iter().any(|j| j["state"] == "working"),
        "〔開始〕要有一筆成功範例回來是在做（working）"
    );
    assert!(
        starts
            .iter()
            .any(|j| j["state"] == "needs_you" && j["you"]["kind"] == "approve_plan"),
        "〔開始〕要有一筆成功範例回來是等你組的核准計畫（原本停在那裡的）"
    );
}
