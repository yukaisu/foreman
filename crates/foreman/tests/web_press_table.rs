//! 按鈕處理表：整包裡畫成能按的，按下去真的照做；畫成不能按的，按下去回的原因跟畫面寫的一樣。
//!
//! - 每件 × 每顆：`World::full` 造出的每一件，整包列出的每一顆歸按鈕處理表的按鈕，各在一份複製的資料檔上按一次
//!   （直接叫 `press::once`，不起 HTTP）。
//! - 期望表：寫死「哪一件哪幾顆一定要能按」，抓「判斷把該能按的判成不能按」——上一段只查說法一致，查不出這種。
//! - 整包沒列的按鈕直接送，回不能按、資料檔不變。
//! - 按鈕核對的那一份文字與示意圖，就是點開後面板給的那一份（`the_panel_shows_what_the_button_checks`）。
//! - 第二段：Rust 表每一列的動作名、`check`、`input`、版本號加不加一，跟格式說明動作表那一列一樣。
//!
//! 邊界：真的資料檔與寫入的執行緒；保護不到：防連按（`web_press_dedupe.rs`）、HTTP 那一層（`web_press_http.rs`）。
#![allow(clippy::unwrap_used, clippy::expect_used)]

mod store_common;
mod web_store;

use foreman::store::read::Reader;
use foreman::store::writer::Writer;
use foreman::store::{
    Actor, By, GrantAct, GrantWhat, JobId, LookAct, Move, MoveAct, SettleAct, SettleHow, Shelf,
    Words,
};
use foreman::web::data;
use foreman::web::press::{self, table};
use foreman::web::source::Ask;
use foreman::worker::gate::{Blocked, Gate, Why};
use foreman_core::criteria::Report;
use foreman_core::decide::{Event, Status};
use foreman_core::table::Value as Fact;
use serde_json::{Value, json};
use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use store_common::{NOW, clock};
use web_store::{DIR_RISK, World, left};

/// 接上的按鈕（D 節標 8 的，加 B70、B76；標 10 的 B11、B66、B72、B73，與新編的 B77、B82、B83、B85；標 13 的 B12、B13、B74；標 14 的 B37；B90；B97）。B16 要有統籌工作，另在 `a_lead_gets_its_own_tick` 按。
const MINE: &[&str] = &[
    "B14", "B17", "B18", "B21", "B22", "B23", "B24", "B26", "B31", "B33", "B34", "B38", "B39",
    "B11", "B57", "B58", "B59", "B60", "B63", "B66", "B70", "B72", "B73", "B76", "B77", "B15",
    "B25", "B71", "B12", "B13", "B74", "B37", "B82", "B83", "B85", "B87", "B88", "B89", "B90",
    "B91", "B95", "B96", "B97",
];

/// 每件一定要能按的（件名 → 按鈕）。
const MUST: &[(&str, &[&str])] = &[
    // 停在關卡的也停得掉、也能放著等：回來還是停在那一關。
    (
        "approve_plan",
        &["B22", "B87", "B14", "B70", "B11", "B15", "B71", "B37"],
    ),
    ("mockup", &["B17", "B18"]),
    ("confirm_direction", &["B57", "B58"]),
    ("risk_low", &["B57", "B58", "B76"]),
    ("risk_high", &["B57", "B58", "B76"]),
    ("merge", &["B22", "B87", "B24", "B26", "B71", "B23"]),
    ("merge_edited", &["B24", "B26", "B71", "B23"]),
    ("going_pr", &["B25"]),
    ("failed", &["B21", "B71", "B22", "B23", "B37"]),
    ("broken", &["B21", "B22", "B23", "B37"]),
    ("missing_fact", &["B59"]),
    ("child_cancelled", &["B60", "B23"]),
    ("lead_done", &["B85", "B23", "B11"]),
    ("not_started", &["B33", "B15", "B22", "B23"]),
    ("start", &["B63", "B22", "B23"]),
    ("halted", &["B33", "B22", "B23"]),
    ("later", &["B39", "B23"]),
    ("waits_outside", &["B88", "B23"]),
    ("paused", &["B38", "B37", "B23"]),
    ("undecided", &["B31"]),
    ("merge_held", &["B31", "B66"]),
    ("choose", &["B12", "B13", "B11", "B22", "B37", "B23"]),
    ("choose_held", &["B12", "B13", "B74", "B23"]),
    // 沒停下等你、還沒合併的都停得掉：在等日子、等別件，在做，AI 不見了。
    ("waiting", &["B22", "B23"]),
    ("working", &["B22", "B23"]),
    ("going_pr", &["B22", "B23"]),
    ("ai_gone", &["B34", "B22", "B23"]),
    // 等子工作的只放得掉：暫停停不了子工作。
    ("waiting_children", &["B23"]),
    // 合併之後做不完：跳得過去。舊版的表沒有收尾那關，跳過留的剩事沒有地方處理，照舊〔放棄〕。
    ("handoff_stuck", &["B21", "B82", "B22", "B37"]),
    ("cleanup_stuck", &["B21", "B82", "B22"]),
    ("cleanup_unmerged", &["B21", "B22", "B23"]),
    // 收尾問過 GitHub 說沒合併：沒有〔跳過〕、有〔放棄〕，有沒有剩事都一樣。問不到的照舊跳得過去。
    ("cleanup_unmerged_bare", &["B21", "B22", "B23"]),
    ("cleanup_unseen", &["B21", "B82", "B22"]),
    ("old_stuck", &["B21", "B22", "B23"]),
    // 逐條判的那格不過：改得了完成條件。
    ("cant_tell", &["B21", "B71", "B22", "B23"]),
    ("no_reject_to", &["B57", "B76"]),
    ("gate_unknown", &["B73", "B23", "B11"]),
    ("after_cancelled", &["B72", "B23", "B11"]),
    ("send_back", &["B77", "B21", "B22", "B23", "B11", "B37"]),
    // 停在合併那格、缺的只是你按：〔合併〕按得動，〔送回修正〕留著。
    ("merge_unpressed", &["B24", "B77", "B22", "B23"]),
    // 等檢查時有人在 GitHub 上先合了：停在合併那關照樣按得動。
    ("merge_outside", &["B24", "B26"]),
    ("merge_other", &["B21", "B77", "B22", "B23"]),
    ("confirm_start", &["B57", "B58", "B11", "B23"]),
    ("over_size", &["B73", "B22", "B23", "B11"]),
    ("outside", &["B22", "B23", "B11"]),
    ("ci_files", &["B73", "B77", "B23", "B11"]),
    ("conclusion", &["B96", "B22", "B23", "B11", "B87", "B37"]),
    ("conclusion_seen", &["B95", "B96", "B22", "B23"]),
    // 按過〔移交編輯器〕：在「暫停」拉得回本週。
    ("outside_paused", &["B38", "B23"]),
    ("snoozed", &["B11"]),
    ("snoozed_news", &["B11"]),
    ("through_merge", &["B83", "B24", "B26"]),
    // 沒結束、不在別件底下的都升級得了。
    ("working", &["B89", "B91"]),
    ("undecided", &["B89", "B91"]),
    ("finished", &["B90"]),
    ("dropped", &["B90"]),
];

/// 每件一定要畫成不能按、而且是這個原因的。
const MUST_NOT: &[(&str, &str, &str)] = &[
    ("merge_checking", "B24", "checks_running"),
    // 那一步沒寫退回到哪一步：照表退回會取消整件。
    ("no_reject_to", "B58", "not_now"),
    // 缺的只是你按〔合併〕：重跑只會再停一次，不給〔重試〕。
    ("merge_unpressed", "B21", "absent"),
    // 停在合併但原因是別的（PR 被關掉）：按〔合併〕沒用，不畫。
    ("merge_other", "B24", "absent"),
    // 還沒合的 PR 不是 `mergeable`。
    ("failed", "B24", "absent"),
    // 〔送回修正〕只在控制程式自己停下、表裡寫了退回到哪時畫：AI 格子沒做完、這一格不過的都不畫。
    ("failed", "B77", "absent"),
    ("broken", "B77", "absent"),
    // 存的狀態讀不回來：寫不出放棄後的狀態，放不掉（`store/apply.rs` 的 `plan_move`），但照格式一定要列。
    ("unreadable", "B23", "not_now"),
    // 〔檢查通過後自動合併〕只畫在還沒停下等你的在做卡上：走到合併頁直接按〔合併〕。
    ("merge", "B25", "absent"),
    // 沒 PR 的在做卡不畫。
    ("working", "B25", "absent"),
    // 表裡沒有核准計畫那一關（只有一關、問的是看示意圖）：不畫〔計畫審查通過後直接執行〕。
    ("mockup", "B15", "absent"),
    // 一般工作看示意圖時完成條件還沒鎖（計畫在後面）；小修那關改得了，由 `small_fix_flow.rs` 的 `ui_shots` 守。
    ("mockup", "B71", "absent"),
    // 〔對話〕：讀不出來的不知道該送給誰；做完的整顆不畫。
    ("unreadable", "B37", "not_now"),
    ("finished", "B37", "absent"),
    // 改到畫面或自動檢查設定的不收核准：不畫往下走的那顆。
    ("outside", "B73", "absent"),
    ("ci_files", "B22", "absent"),
    // 這一版還沒給你看過：整顆〔接受結論〕不列。看結論那關也不借別關的。
    ("conclusion", "B95", "absent"),
    ("first_take", "B95", "absent"),
    ("first_take", "B96", "absent"),
    ("conclusion", "B19", "absent"),
    ("conclusion", "B20", "absent"),
    ("conclusion", "B73", "absent"),
    // 改太多行是程式算的，沒有哪一格要重跑。
    ("over_size", "B21", "absent"),
    // 〔開始〕那張卡不放〔修改完成條件〕：不同意就按〔修改方向〕重寫。
    ("confirm_start", "B71", "absent"),
    // 沒有〔放棄〕的：停在收尾的還有剩事（放不掉）、核准計畫、確認方向。
    ("wrap_up", "B23", "absent"),
    ("approve_plan", "B23", "absent"),
    // 自己就是子專案、已經結束的不升級。
    ("lead_done", "B91", "absent"),
    ("finished", "B91", "absent"),
    // 類型只給還沒結束、不是子專案的改。
    ("lead_done", "B89", "absent"),
    ("finished", "B89", "absent"),
    ("dropped", "B89", "absent"),
    ("confirm_direction", "B23", "absent"),
    // 表裡沒有核准計畫那一關：標了也沒有用，不畫〔計畫完成後由我檢視〕。
    ("confirm_direction", "B76", "absent"),
    // 還沒決定去處的有自己那排的〔放棄〕（B31，會一起存懂多少），共用的那顆不能再出現一次。
    ("undecided", "B23", "absent"),
    ("undecided", "B22", "absent"),
    ("merge_held", "B23", "absent"),
    // 剛選了答案、10 秒內會送出：先按〔復原〕才停得掉。
    ("choose_held", "B22", "absent"),
    ("waiting_children", "B22", "absent"),
    ("later", "B22", "absent"),
    ("paused", "B22", "absent"),
    ("wrap_up", "B22", "absent"),
    ("waiting", "B88", "absent"),
    ("finished", "B87", "absent"),
    ("finished", "B22", "absent"),
    ("finished", "B23", "absent"),
    // 正在合、合併後正在做的：程式已經（或馬上）合進去了，停下或記成放棄都是錯的。
    ("merging_now", "B22", "absent"),
    ("merging_now", "B23", "absent"),
    ("handing_off", "B22", "absent"),
    ("handing_off", "B23", "absent"),
    // 有〔跳過〕就沒有〔放棄〕；〔跳過〕只在合併之後、後面有收尾那關時有。
    ("handoff_stuck", "B23", "absent"),
    ("cleanup_stuck", "B23", "absent"),
    ("cleanup_unmerged", "B82", "absent"),
    ("cleanup_unmerged_bare", "B82", "absent"),
    ("cleanup_unseen", "B23", "absent"),
    ("old_stuck", "B82", "absent"),
    ("merge_other", "B82", "absent"),
    ("merge_unpressed", "B82", "absent"),
    ("failed", "B82", "absent"),
    ("broken", "B82", "absent"),
    // 沒做完的重試就照現在的條件判；交接改了條件也沒用。
    ("broken", "B71", "absent"),
    ("handoff_stuck", "B71", "absent"),
    ("merge_other", "B71", "absent"),
    // 資料檔記著 PR 已經合掉的：事情做完了，不是不做。
    ("merge_outside", "B23", "absent"),
    ("working_merged", "B22", "absent"),
    ("working_merged", "B23", "absent"),
    ("paused_merged", "B22", "absent"),
    ("paused_merged", "B23", "absent"),
    // 走到合併那關之後、不在本週、子工作、改到不能改的地方：沒有〔做到好〕。
    ("merge", "B83", "absent"),
    ("merge_unpressed", "B83", "absent"),
    ("later", "B83", "absent"),
    ("child", "B83", "absent"),
    ("finished", "B83", "absent"),
    // 〔重新開啟〕只給已經結束的，併進別件的、讀不出來的不給。統籌工作在 `store_reopen.rs`。
    ("working", "B90", "absent"),
    ("paused", "B90", "absent"),
    ("merged", "B90", "absent"),
    ("unreadable", "B90", "absent"),
];

fn home(w: &World) -> Value {
    data::home(&w.reader, NOW).unwrap()
}

/// 這一件在整包裡的樣子。
fn job_of(home: &Value, id: JobId) -> &Value {
    home["jobs"]
        .as_array()
        .unwrap()
        .iter()
        .find(|j| j["id"] == id)
        .unwrap()
}

/// 把資料檔複製一份（同一刻、一致的），回新檔的路徑。
fn copy(w: &World, name: &str) -> PathBuf {
    let to = w.dir.join(format!("{name}.db"));
    let _ = std::fs::remove_file(&to);
    w.sql
        .execute("VACUUM INTO ?1", [to.to_str().unwrap()])
        .unwrap();
    to
}

/// 一列要填的字：每種欄位一個看得懂的值。〔選項〕選比對值指的那題的第一個選項，〔復原〕指這件第一筆在等的。
fn input(row: &table::Row, into: JobId, job: &Value, check: &Value) -> Value {
    if row.input.is_empty() {
        return Value::Null;
    }
    let mut out = serde_json::Map::new();
    for f in row.input {
        let v = match *f {
            "title" => json!("首頁改版"),
            "type" => json!("document"),
            "text" | "reason" => json!("改一下：先別動結帳頁"),
            "know" => json!("some"),
            "depth" => json!("gist"),
            "into" => json!(into),
            "kind" => json!("outside"),
            "what" => json!("設備到貨"),
            "job" => Value::Null,
            "until" => json!(NOW + 3_600_000),
            "on_news" => json!(false),
            "value" => json!(true),
            // 〔做到好〕開著的那件，同一顆是〔停止〕。
            // 標了要你本人看的，勾著的按下去是取消勾。
            "on" if row.button == "B76" => json!(job["look"].is_null()),
            "on" if row.button == "B97" => json!(job["card"]["priority"] != true),
            "on" => json!(job["through"].is_null()),
            "items" => json!(["改過的第一條", "改過的第二條"]),
            "key" => {
                let qs = job
                    .pointer("/you/detail/questions")
                    .and_then(Value::as_array);
                let q = qs.and_then(|qs| qs.iter().find(|q| q["id"] == check["question"]));
                q.map_or(json!("csv"), |q| q["options"][0]["key"].clone())
            }
            "held" => job.pointer("/held/0/id").cloned().unwrap_or(json!(0)),
            other => panic!("測試沒準備 input 欄 {other}"),
        };
        out.insert(f.to_string(), v);
    }
    Value::Object(out)
}

fn body(row: &table::Row, job: &Value, check: &Value, into: JobId) -> Value {
    json!({
        "format": 4, "button": row.button, "action": row.action, "job": job["id"], "version": job["version"],
        "check": check, "input": input(row, into, job, check),
    })
}

/// 在 `db` 上按一次，回（回應, 按完這件的版本號, 歷史最後一筆是誰）。
fn press_on(db: &Path, all: &Value) -> (Value, i64, String) {
    let writer = Writer::open(db, clock()).unwrap();
    let (reply, _) = press::once(db, &writer.handle(), all, NOW);
    drop(writer);
    let id = all["job"].as_i64().unwrap();
    let r = Reader::open(db).unwrap();
    let version = match r.job(id).unwrap().unwrap() {
        foreman::store::Read::Ok(x) => x.row.version,
        foreman::store::Read::Unreadable(u) => u.version,
    };
    let last = r.history(id).unwrap().last().unwrap().actor.clone();
    (reply, version, last)
}

/// 比對值每個欄位各改一個字（一次只改一欄）：字串後面多一個字、數字加一、null 換成一串字。
fn one_off(check: &Value) -> Vec<Value> {
    let obj = check.as_object().unwrap();
    obj.iter()
        .map(|(k, v)| {
            let mut out = check.clone();
            out[k] = match v {
                Value::String(s) => json!(format!("{s}x")),
                Value::Number(n) => json!(n.as_i64().unwrap() + 1),
                _ => json!("0".repeat(64)),
            };
            out
        })
        .collect()
}

/// 成功之後，跟著按鈕一起寫的那幾樣真的進了資料檔：〔合併〕記下按下時那一版、新工作那排記下懂多少。
fn written(db: &Path, row: &table::Row, all: &Value, what: &str) {
    let c = rusqlite::Connection::open(db).unwrap();
    let id = all["job"].as_i64().unwrap();
    if row.action == "pr_merge" {
        let head: Option<String> = c
            .query_row(
                "SELECT approved_head FROM prs WHERE job_id = ?1",
                [id],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(
            head.as_deref(),
            all["check"]["head"].as_str(),
            "{what} 要記下按下時那一版"
        );
    }
    // 〔併入〕先等 10 秒：記一筆在等的，懂多少等真的送出那刻才存（`store_held` 驗）。
    if row.action == "job_merge_into" {
        let n: i64 = c
            .query_row(
                "SELECT count(*) FROM held WHERE job_id = ?1 AND slot = ?2 AND ended IS NULL",
                rusqlite::params![id, format!("merge:{id}")],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(n, 1, "{what} 要記一筆在等的");
        return;
    }
    // 〔選項〕先等 10 秒：記一筆在等的，slot 是那一題；到時才答（`store_held`、`store_questions` 驗）。
    if row.action == "question_answer" {
        let slot = format!("question:{}", all["check"]["question"]);
        let n: i64 = c
            .query_row(
                "SELECT count(*) FROM held WHERE job_id = ?1 AND slot = ?2 AND ended IS NULL",
                rusqlite::params![id, slot],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(n, 1, "{what} 要記一筆在等的");
        return;
    }
    if row.action == "priority_set" {
        let n: i64 = c
            .query_row(
                "SELECT count(*) FROM priority WHERE job_id = ?1",
                [id],
                |r| r.get(0),
            )
            .unwrap();
        let on = all["input"]["on"].as_bool().unwrap();
        assert_eq!(n, i64::from(on), "{what} 標了要有一列、取消要刪掉");
        return;
    }
    if row.action == "question_rediscuss" {
        let at: Option<i64> = c
            .query_row(
                "SELECT rediscuss_at FROM questions WHERE id = ?1",
                [all["check"]["question"].as_i64().unwrap()],
                |r| r.get(0),
            )
            .unwrap();
        assert!(at.is_some(), "{what} 要記下按了再討論");
        return;
    }
    if row.action == "press_undo" {
        let ended: Option<String> = c
            .query_row(
                "SELECT ended FROM held WHERE id = ?1",
                [all["input"]["held"].as_i64().unwrap()],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(
            ended.as_deref(),
            Some("undone"),
            "{what} 指的那筆要收成 undone"
        );
        return;
    }
    // 〔對話〕：那句存成你說的、還沒送到（AI 讀到才填）。
    if row.action == "chat_send" {
        let got: (String, Option<i64>) = c
            .query_row(
                "SELECT text, delivered_at FROM chat WHERE job_id = ?1 AND who = 'you' ORDER BY id DESC",
                [id],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .unwrap();
        assert_eq!(
            got,
            (all["input"]["text"].as_str().unwrap().to_string(), None),
            "{what} 要存那句"
        );
        return;
    }
    if row.action == "job_merge_undo" {
        let ended: String = c
            .query_row("SELECT ended FROM held WHERE job_id = ?1", [id], |r| {
                r.get(0)
            })
            .unwrap();
        assert_eq!(ended, "undone", "{what} 在等的那筆要收成 undone");
        return;
    }
    if row.button == "B31" {
        let got: (Option<String>, Option<String>) = c
            .query_row("SELECT know, depth FROM jobs WHERE id = ?1", [id], |r| {
                Ok((r.get(0)?, r.get(1)?))
            })
            .unwrap();
        assert_eq!(
            got,
            (Some("some".into()), Some("gist".into())),
            "{what} 要存懂多少、要懂到多深"
        );
    }
}

/// 〔重新開啟〕另開的那件用步驟表現在的版本：把 `job` 用的那張表登記成發布過。
fn publish_table_of(db: &Path, job: JobId) {
    let r = Reader::open(db).unwrap();
    let foreman::store::Read::Ok(read) = r.job(job).unwrap().unwrap() else {
        panic!("工作 {job} 讀不出來");
    };
    let fingerprint = &read.row.fingerprint;
    let name = r.frozen(fingerprint).unwrap().table.name;
    let c = rusqlite::Connection::open(db).unwrap();
    for sql in [
        "INSERT OR IGNORE INTO table_versions (name, version, fingerprint, at) VALUES (?1, 1, ?2, 1)",
        "INSERT OR IGNORE INTO tables (name, current) SELECT ?1, 1 WHERE ?2 <> ''",
    ] {
        c.execute(sql, [&name, fingerprint]).unwrap();
    }
}

/// 〔重新開啟〕：表沒發布過的說得出原因、什麼都沒寫；發布了就成功。接回的那件版本加一；
/// 另開的回新的那件（畫面靠 `id` 不一樣認），原本那件的版本不動。回是不是另開的。
fn reopened(db: &Path, all: &Value, what: &str) -> bool {
    let (id, version) = (
        all["job"].as_i64().unwrap(),
        all["version"].as_i64().unwrap(),
    );
    let (reply, after, _) = press_on(db, all);
    let (reply, after) = if reply["ok"] == true {
        (reply, after)
    } else {
        assert_eq!(
            (&reply["error"], &reply["reason"]),
            (&json!("refused"), &json!("told")),
            "{what}：{reply}"
        );
        assert!(reply["raw"].as_str().unwrap().contains("步驟表"), "{reply}");
        assert_eq!(after, version, "{what} 不收的不能寫");
        publish_table_of(db, id);
        let (reply, after, _) = press_on(db, all);
        assert_eq!(reply["ok"], true, "{what} 畫成能按，按了沒成功：{reply}");
        (reply, after)
    };
    let job = &reply["job"];
    assert_eq!(job["buttons"]["B90"], Value::Null, "{what}");
    if job["id"] == all["job"] {
        assert_eq!((after, &job["version"]), (version + 1, &json!(version + 1)));
        return false;
    }
    assert_eq!((after, &job["version"]), (version, &json!(1)), "{what}");
    assert_eq!(job["state"], "not_started", "{what}");
    assert_eq!(job["buttons"]["B33"]["can"], true, "{what}：按得到〔開始〕");
    let (again, _, _) = press_on(db, all);
    assert_eq!(again["job"]["id"], job["id"], "{what} 再送一次不能多一件");
    true
}

/// 件名 → 編號、反查。
fn names(w: &World) -> BTreeMap<JobId, &'static str> {
    w.ids.iter().map(|(k, v)| (*v, *k)).collect()
}

/// 每件 × 整包列出的每一顆：能按的照做、不能按的回一樣的原因。
#[test]
fn every_listed_button_does_what_it_shows() {
    let w = World::full("web-press-each");
    let home = home(&w);
    let names = names(&w);
    let into = w.ids["finished"];
    let mut pressed_ok: BTreeSet<&str> = BTreeSet::new();
    let mut stale_probed: BTreeSet<&str> = BTreeSet::new();
    let probe = copy(&w, "odd");
    let (mut n, mut copies) = (0, BTreeSet::new());
    for job in home["jobs"].as_array().unwrap() {
        let id = job["id"].as_i64().unwrap();
        let name = names.get(&id).copied().unwrap_or("?");
        let version = job["version"].as_i64().unwrap();
        let (read, side) = data::for_press(&w.reader, id, NOW).unwrap().unwrap();
        let seen = data::seen(&read, &side, NOW);
        for row in table::ROWS {
            let Some(b) = job["buttons"].get(row.button) else {
                continue;
            };
            // 同一顆有好幾列、這件的卡只畫其中幾列（例：〔稍後提醒〕收著時才有「拿回來」）：只按畫的那幾列。
            if !row.shows(&seen) {
                continue;
            }
            n += 1;
            let what = format!("{name}（工作 {id}）的 {} {}", row.button, row.action);
            let check = b.get("check").cloned().unwrap_or(Value::Null);
            let all = body(row, job, &check, into);
            let db = copy(&w, &format!("each-{id}-{}-{}", row.button, row.action));
            // 帶的比對值差一個字：一律畫面過期、什麼都不寫（網頁這層真的把比對值交給寫入那一筆）。
            if b["can"] == true && check.is_object() {
                for odd_check in one_off(&check) {
                    let odd = body(row, job, &odd_check, into);
                    // 被擋的不寫，所有帶錯的共用一份複本（下面查版本號沒動）。
                    let (reply, after, _) = press_on(&probe, &odd);
                    assert_eq!(
                        reply["error"], "stale",
                        "{what} 帶差一個字的比對值 {odd_check}：{reply}"
                    );
                    assert_eq!(after, version, "{what} 比對值不對不能寫");
                }
                stale_probed.insert(row.button);
            }
            if row.action == "job_reopen" {
                copies.insert(reopened(&db, &all, &what));
                pressed_ok.insert(row.button);
                continue;
            }
            let (reply, after, last) = press_on(&db, &all);
            if b["can"] == true {
                assert_eq!(reply["ok"], true, "{what} 畫成能按，按了沒成功：{reply}");
                // 〔對話〕送出版本號「看情況」：AI 格子失敗停下那種跟重試同一筆、
                // 停在看 AI 回覆那關等於回一句，兩種都加一；其他只存著。
                let bumps = row.bumps
                    || (row.action == "chat_send"
                        && matches!(
                            seen.chat_mode(),
                            Some(
                                table::ChatMode::Retry
                                    | table::ChatMode::RetryReview
                                    | table::ChatMode::Reply
                            )
                        ));
                let want = if bumps { version + 1 } else { version };
                // 〔做到好〕停在它管的關卡時，同一筆當場過關，過一關再加一。
                let want = match row.action {
                    "job_through" => after.max(want),
                    _ => want,
                };
                assert_eq!(after, want, "{what} 成功後的版本號");
                assert_eq!(
                    reply["job"]["version"], want,
                    "{what} 回來的那件是寫完後的樣子"
                );
                if bumps && after == version + 1 {
                    assert_eq!(last, "web", "{what} 的歷史要記成網頁按的");
                }
                written(&db, row, &all, &what);
                pressed_ok.insert(row.button);
            } else {
                let why = b["why"].as_str().unwrap();
                let want = if why == "not_wired" { "failed" } else { why };
                assert_eq!(reply["error"], "refused", "{what}：{reply}");
                assert_eq!(reply["reason"], want, "{what} 畫面寫 {why}，按了回 {reply}");
                assert_eq!(after, version, "{what} 不能按的不能寫");
            }
        }
        // 畫面會畫、還沒接上的：按了回「還沒接上」。現在一顆都沒有。
        for (button, b) in job["buttons"].as_object().unwrap() {
            assert_ne!(b["why"], "not_wired", "{name} 的 {button} 還標還沒接上");
        }
    }
    assert_eq!(copies.len(), 2, "〔重新開啟〕接回與另開都要按到");
    assert!(n >= 40, "按了 {n} 次，World::full 少了幾種情況？");
    let missing: Vec<_> = MINE.iter().filter(|b| !pressed_ok.contains(*b)).collect();
    let checked: Vec<_> = table::ROWS
        .iter()
        .filter(|r| !r.check_fields.is_empty())
        .map(|r| r.button)
        .collect();
    let unprobed: Vec<_> = checked
        .iter()
        .filter(|b| !stale_probed.contains(*b))
        .collect();
    assert!(
        unprobed.is_empty(),
        "這幾顆有比對值，卻沒試過帶錯的：{unprobed:?}"
    );
    assert!(
        missing.is_empty(),
        "這幾顆沒有任何一件按得成功：{missing:?}"
    );
}

/// 按鈕成功後回的那一件，`ai.blocked` 跟整包同一件寫的一樣（拿掉 `back` 讀回時帶的 gate 這支會紅）。
/// 沒守到：網頁後端從 `Source::gate()` 取 gate 交給 `once_gated` 那一段（要起 HTTP 才碰得到）。
#[test]
fn press_reply_carries_the_same_blocked_as_the_home() {
    let w = World::full("web-press-blocked");
    let all_ids: Vec<JobId> = w.ids.values().copied().collect();
    let gate = Gate::new(true);
    gate.publish(
        all_ids
            .iter()
            .map(|id| {
                let b = Blocked {
                    why: Why::Quota,
                    until: Some(NOW + 1000),
                    raw: "帳號 main 的額度用完了".to_string(),
                };
                (*id, b)
            })
            .collect(),
    );
    let home = data::home_gated(&w.reader, NOW, &gate).unwrap();
    let mut pressed = 0;
    for job in home["jobs"].as_array().unwrap() {
        if job["ai"]["blocked"].is_null() {
            continue;
        }
        let id = job["id"].as_i64().unwrap();
        let Some(row) = table::ROWS
            .iter()
            .find(|r| MINE.contains(&r.button) && job["buttons"][r.button]["can"] == true)
        else {
            continue;
        };
        let check = job["buttons"][row.button]
            .get("check")
            .cloned()
            .unwrap_or(Value::Null);
        let all = body(row, job, &check, w.ids["finished"]);
        let db = copy(&w, &format!("blocked-{id}"));
        let writer = Writer::open(&db, clock()).unwrap();
        let (reply, _) = press::once_gated(&db, &writer.handle(), &gate, &all, NOW);
        assert_eq!(reply["ok"], true, "工作 {id} 的 {}：{reply}", row.button);
        assert_eq!(
            reply["job"]["ai"]["blocked"], job["ai"]["blocked"],
            "工作 {id} 按完回來的被擋資訊要跟整包一樣"
        );
        pressed += 1;
    }
    assert!(pressed >= 1, "World::full 裡沒有被擋又能按的工作");
}

/// 期望表：該能按的每一件都真的畫成能按（判斷寫錯成不能按時，上一支查不出來）。
#[test]
fn buttons_that_must_be_pressable_are() {
    let w = World::full("web-press-must");
    let home = home(&w);
    for (name, buttons) in MUST {
        let job = job_of(&home, w.ids[name]);
        for b in *buttons {
            assert_eq!(
                job["buttons"][b]["can"], true,
                "{name} 的 {b} 要能按：{}",
                job["buttons"]
            );
        }
    }
    for (name, b, why) in MUST_NOT {
        let job = job_of(&home, w.ids[name]);
        if *why == "absent" {
            assert!(job["buttons"].get(b).is_none(), "{name} 不畫 {b}");
        } else {
            assert_eq!(
                job["buttons"][b],
                json!({"can": false, "why": why}),
                "{name} 的 {b}"
            );
        }
    }
    for (name, risk) in [
        ("risk_low", json!("low")),
        ("risk_high", json!("high")),
        // 表裡沒有風險那項的也標得上。
        ("no_reject_to", Value::Null),
    ] {
        let b = &job_of(&home, w.ids[name])["buttons"]["B76"];
        assert_eq!(b["check"], json!({ "risk": risk }), "{name}");
    }
}

/// 〔計畫完成後由我檢視〕：沒標的，畫的跟寫入那邊收的是同一批（只有方向確認那頁、表裡有核准計畫）；
/// 標了的，在方向確認、核准計畫、沒停下等你又還沒合併時拿得掉，〔計畫審查通過後直接執行〕收起來。拿掉 `look_shows` 的條件會紅。
#[test]
fn the_look_box_is_listed_where_it_works() {
    let w = World::full("web-press-look");
    let db = copy(&w, "look");
    let writer = Writer::open(&db, clock()).unwrap();
    let h = writer.handle();
    let reader = Reader::open(&db).unwrap();
    let page = |id: JobId| data::one_job(&reader, id, NOW, &Gate::new(true)).unwrap();
    let names = names(&w);
    let (mut free, mut marked) = (BTreeSet::new(), BTreeSet::new());
    let home = home(&w);
    for job in home["jobs"].as_array().unwrap() {
        let id = job["id"].as_i64().unwrap();
        let name = names.get(&id).copied().unwrap_or("?");
        let seen = job["version"].as_i64().unwrap();
        let look = |why: Option<&str>, actor: Actor| {
            h.look(LookAct {
                job: id,
                on: true,
                why: why.and_then(Words::new),
                actor,
                editor: why.is_some(),
            })
            .is_ok()
        };
        let listed = job["buttons"].get("B76").is_some();
        let took = look(None, Actor::Web { seen });
        assert_eq!(listed, took, "{name}（工作 {id}）沒標時畫的跟收的不一樣");
        if took {
            free.insert(name);
        } else if !look(Some("會刪資料"), Actor::Cli { seen }) {
            continue;
        }
        let now = page(id).unwrap();
        assert!(!now["look"].is_null(), "{name} 標上了，整包要看得到");
        assert!(
            now["buttons"].get("B15").is_none(),
            "{name} 標了還列〔計畫審查通過後直接執行〕"
        );
        if now["buttons"].get("B76").is_some() {
            marked.insert(name);
        }
    }
    assert!(
        ["risk_low", "risk_high", "no_reject_to"]
            .iter()
            .all(|n| free.contains(n)),
        "{free:?}"
    );
    for name in &free {
        assert!(marked.contains(name), "{name} 勾上之後要拿得掉");
    }
    for name in [
        "approve_plan",
        "not_started",
        "waiting",
        "working",
        "paused",
    ] {
        assert!(!free.contains(name) && marked.contains(name), "{name}");
    }
    for name in ["mockup", "failed", "choose", "merge", "working_merged"] {
        assert!(!marked.contains(name), "{name} 標了也不列");
    }
}

/// 停在方向確認時移到「以後」的：卡沒在問方向，沒標的不列這個框（寫入那邊照收）。拿掉 `look_shows` 的 `direction` 會紅。
#[test]
fn a_shelved_direction_card_does_not_offer_the_look_box() {
    let w = World::full("web-press-look-shelved");
    let db = copy(&w, "look-shelved");
    let writer = Writer::open(&db, clock()).unwrap();
    let h = writer.handle();
    let reader = Reader::open(&db).unwrap();
    let id = w.ids["risk_high"];
    let page = || {
        data::one_job(&reader, id, NOW, &Gate::new(true))
            .unwrap()
            .unwrap()
    };
    let before = page();
    assert!(before["buttons"].get("B76").is_some(), "移走之前要有");
    let seen = before["version"].as_i64().unwrap();
    h.move_job(MoveAct {
        job: id,
        mv: Move::To(Shelf::Later),
        actor: Actor::Web { seen },
        grasp: None,
    })
    .unwrap();
    let buttons = &page()["buttons"];
    assert!(buttons.get("B76").is_none(), "{buttons}");
}

/// 停在合併那格給不給〔合併〕要三樣都對：原因、那格真的是合併、PR 還能合。少一樣就照舊給〔重試〕、不給〔合併〕。
/// 舊版寫進資料檔的那句原因也認得（換版前就卡住的工作）。
#[test]
fn the_merge_button_on_a_stuck_job_needs_the_reason_and_a_mergeable_pr() {
    let w = World::full("web-press-unpressed");
    let id = w.ids["merge_unpressed"];
    let given = |what: &str| {
        let home = home(&w);
        let b = &job_of(&home, id)["buttons"];
        let (merge, again) = (b.get("B24").is_some(), b.get("B21").is_some());
        assert_ne!(merge, again, "{what}：〔合併〕〔重試〕剛好一顆：{b}");
        merge
    };
    let reason = |text: &str| {
        w.exec(
            "UPDATE jobs SET state = json_set(state, '$.status.why.reason', ?2), version = version + 1 WHERE id = ?1",
            rusqlite::params![id, text],
        );
    };
    let pr = |state: &str| {
        w.exec(
            "UPDATE prs SET state = ?2 WHERE job_id = ?1",
            rusqlite::params![id, state],
        );
    };
    reason(
        "沒有你在網頁按〔合併〕的紀錄（用指令核准不會記下你看到的是哪一版），請到新首頁的工作面板按〔合併〕；PR #62",
    );
    assert!(given("舊版寫的那句"));
    for state in ["checking", "draft", "closed", "merged"] {
        pr(state);
        assert!(!given(state), "PR 是 {state} 時按〔合併〕沒用");
    }
    pr("mergeable");
    for other in [
        "gh 還沒登入 GitHub",
        "PR #62 已經在 GitHub 上合併了，合的不是你同意的那一版",
        "逾時：這一格跑了 30 分鐘沒交回",
    ] {
        reason(other);
        assert!(!given(other));
    }
    // 同一句話出現在別的格子（不是合併那格）：不算。
    let id = w.ids["send_back"];
    w.exec(
        "UPDATE jobs SET state = json_set(state, '$.status.why.reason', '沒有你在網頁按〔合併〕的紀錄'), version = version + 1 WHERE id = ?1",
        [id],
    );
    w.put("prs", json!({"job_id": id, "number": 70, "url": "https://github.com/example/shop/pull/70", "head": "a1b2c3", "state": "mergeable", "updated_at": 1}));
    assert!(
        job_of(&home(&w), id)["buttons"].get("B24").is_none(),
        "停在檢查那格不給〔合併〕"
    );
}

const GIVE_UP: &str = "先不做了，改版時一起換";

/// 按 `name` 那件的〔放棄〕（新工作那排的是 B31），一定要成功；回那件的編號。
fn give_up(w: &World, name: &str) -> JobId {
    let id = w.ids[name];
    let home = home(w);
    let job = job_of(&home, id);
    let button = ["B23", "B31"]
        .into_iter()
        .find(|b| job["buttons"][b]["can"] == true)
        .unwrap_or_else(|| panic!("{name} 沒有〔放棄〕：{}", job["buttons"]));
    let all = json!({
        "format": 4, "button": button, "action": "place_drop", "job": id, "version": job["version"],
        "check": null, "input": {"reason": GIVE_UP, "know": "some", "depth": "gist"},
    });
    let (reply, _) = press::once(&w.db, &w.h, &all, NOW);
    assert_eq!(reply["ok"], true, "{name}：{reply}");
    id
}

/// 開一件交了 `jobs.len()` 件剩事的，第 n 件登記成第 n 件工作；最後多一件沒處理，來源才不會跟著結束。回件號。
fn turned_into(w: &mut World, jobs: &[JobId]) -> Vec<i64> {
    let n = jobs.len() + 1;
    let list = (0..n).map(|i| left(&format!("剩事 {i}"), "you", "照畫面改"));
    let source = w.wrap("source", "收藏頁改版", list.collect());
    let items: Vec<i64> = (w.reader.leftovers(source).unwrap().iter())
        .map(|l| l.id)
        .collect();
    for (item, id) in items.iter().zip(jobs) {
        w.h.settle(SettleAct {
            item: *item,
            how: SettleHow::Job { id: *id },
            said: None,
            by: By::Cli,
        })
        .unwrap();
    }
    items
}

/// 這件剩事現在的（狀態, 怎麼收的, 誰收的）。
fn settled(w: &World, item: i64) -> (String, Option<String>, Option<String>) {
    let sql = "SELECT state, how, actor FROM leftovers WHERE id = ?1";
    let row = |r: &rusqlite::Row| Ok((r.get(0)?, r.get(1)?, r.get(2)?));
    w.sql.query_row(sql, [item], row).unwrap()
}

/// 〔放棄〕之後那件剩事去哪：還沒動工、或停著等你決定要不要它的，一起記成不用做；做壞了、超出範圍的回到「收尾」等你。
/// 拿掉 `press/mod.rs` 的 `settle_dropped`，或 `not_wanted` 多收少收一種，這支會紅。
#[test]
fn giving_up_also_drops_the_leftover_unless_the_work_went_wrong() {
    let mut w = World::full("web-press-give-up");
    let not_wanted = [
        "confirm_start",
        "merge",
        "merge_unpressed",
        "choose",
        "choose_held",
        "waiting",
        "after_cancelled",
        "undecided",
        "not_started",
        "start",
        "later",
    ];
    let went_wrong = [
        "failed",
        "broken",
        "send_back",
        "merge_other",
        "gate_unknown",
        "over_size",
        "outside",
        "child_cancelled",
        "lead_done",
        "working",
        "ai_gone",
        "halted",
        "paused",
        "cant_tell",
    ];
    let names: Vec<&str> = not_wanted.into_iter().chain(went_wrong).collect();
    let mut jobs: Vec<JobId> = names.iter().map(|n| w.ids[n]).collect();
    // 人可以把兩件登記成同一件工作：放棄時兩件都要記。
    jobs.push(w.ids["confirm_start"]);
    let items = turned_into(&mut w, &jobs);
    for (i, name) in names.iter().enumerate() {
        // 按鈕旁寫的（`settles`）要跟按下去做的一樣。
        let shown = home(&w);
        let b23 = &job_of(&shown, w.ids[name])["buttons"]["B23"];
        if !b23.is_null() {
            let settles = b23.get("settles").cloned();
            let want = not_wanted.contains(name).then_some(json!(true));
            assert_eq!(settles, want, "{name} 的 settles");
        }
        give_up(&w, name);
        let (state, how, by) = settled(&w, items[i]);
        if not_wanted.contains(name) {
            assert_eq!(
                (state.as_str(), how.as_deref(), by.as_deref()),
                ("dropped", Some(GIVE_UP), Some("web")),
                "放棄停在 {name} 的，那件剩事要一起記成不用做"
            );
        } else {
            assert_eq!(
                state, "job",
                "放棄做壞了的 {name}，那件剩事不能跟著記成不用做"
            );
        }
    }
    assert_eq!(
        settled(&w, items[names.len()]).0,
        "dropped",
        "指到同一件的第二件"
    );
    assert_eq!(
        settled(&w, items[names.len() + 1]).0,
        "open",
        "沒處理的那件不動"
    );
    // 「收尾」裡：做壞了的都要你決定，記成不用做的都在「最近劃掉的」。
    let wrap = home(&w)["wrap_up"].clone();
    let of = |list: &Value| -> BTreeSet<i64> {
        let list = list.as_array().unwrap().iter();
        list.map(|x| x["id"].as_i64().unwrap()).collect()
    };
    let gone = of(&wrap["dropped"]);
    let mine: BTreeSet<i64> = (wrap["blocks"].as_array().unwrap().iter())
        .flat_map(|b| b["items"].as_array().unwrap())
        .filter(|x| x["you"] == true)
        .map(|x| x["id"].as_i64().unwrap())
        .collect();
    for (i, name) in names.iter().enumerate() {
        let dropped = not_wanted.contains(name);
        assert_eq!(gone.contains(&items[i]), dropped, "{name} 在不在最近劃掉的");
        assert_eq!(mine.contains(&items[i]), !dropped, "{name} 要不要你決定");
    }
}

/// PR 已經合掉的，停在等你答題也沒有〔放棄〕；合掉之後才出錯停住的照舊有，那件剩事回到「收尾」。
#[test]
fn a_merged_pr_is_never_recorded_as_not_wanted() {
    let mut w = World::full("web-press-merged-pr");
    for (name, n) in [("choose", 81), ("failed", 82)] {
        let id = w.ids[name];
        w.put("prs", json!({"job_id": id, "number": n, "url": format!("https://github.com/example/shop/pull/{n}"), "head": "a1b2c3", "state": "merged", "updated_at": 1}));
    }
    let home = home(&w);
    let listed = |name: &str| job_of(&home, w.ids[name])["buttons"].get("B23").is_some();
    assert!(!listed("choose"), "PR 合掉了，答題那張卡沒有〔放棄〕");
    assert!(listed("failed"), "合掉之後出錯停住的照舊有");
    let failed = w.ids["failed"];
    let items = turned_into(&mut w, &[failed]);
    give_up(&w, "failed");
    assert_eq!(settled(&w, items[0]).0, "job");
}

/// 〔取回〕：剩下它的那件還沒收完就放回清單、回那件；已經收完就另開一件小修、回新的那件。
/// 已經在清單上的、沒有的件號回做不了。
#[test]
fn taking_back_a_dropped_leftover_from_the_page() {
    let mut w = World::full("web-press-take-back");
    let list = vec![
        left("手機寬度按鈕太擠", "you", "拉開間距"),
        left("還有一件", "you", "照畫面改"),
    ];
    let source = w.wrap("source", "收藏頁改版", list);
    let items: Vec<i64> = (w.reader.leftovers(source).unwrap().iter())
        .map(|l| l.id)
        .collect();
    let drop = |item: i64| {
        let why = Words::new("跟另一件重複").unwrap();
        let how = SettleHow::Dropped { why };
        let by = By::Cli;
        w.h.settle(SettleAct {
            item,
            how,
            said: None,
            by,
        })
        .unwrap();
    };
    // 照整包給的那顆送。
    let take = |item: i64| {
        let dropped = home(&w)["wrap_up"]["dropped"].clone();
        let one = (dropped.as_array().unwrap().iter()).find(|x| x["id"] == item);
        let button = one.map_or(json!({"can": true, "check": {"leftover": item}}), |x| {
            x["buttons"]["B81"].clone()
        });
        assert_eq!(button["can"], true);
        let all = json!({"format": 4, "button": "B81", "action": "leftover_take_back", "job": null,
            "version": null, "check": button["check"], "input": null});
        press::once(&w.db, &w.h, &all, NOW).0
    };
    drop(items[0]);
    let reply = take(items[0]);
    assert_eq!(reply["ok"], true, "{reply}");
    assert_eq!(reply["job"]["id"], source, "放回清單的回原本那件：{reply}");
    assert_eq!(settled(&w, items[0]).0, "open");
    let reply = take(items[0]);
    assert_eq!(reply["error"], "refused", "已經在清單上：{reply}");
    assert_eq!(take(9_999)["error"], "refused", "沒有這件");
    // 兩件都收掉，那件工作就結束了。小修的步驟表還沒發布：開不成，寫原因、什麼都不動。
    drop(items[0]);
    drop(items[1]);
    let reply = take(items[0]);
    assert_eq!(reply["error"], "refused", "{reply}");
    assert_eq!(settled(&w, items[0]).0, "dropped");
    w.publish_small_fix();
    let reply = take(items[0]);
    let raw = reply["raw"].as_str().unwrap_or_default();
    assert!(raw.contains("還沒登記"), "專案沒登記開不成：{reply}");
    register(&w, source);
    let reply = take(items[0]);
    assert_eq!(reply["ok"], true, "{reply}");
    let opened = reply["job"]["id"].as_i64().unwrap();
    assert_ne!(opened, source, "收完了要另開一件：{reply}");
    assert_eq!(reply["job"]["title"], "手機寬度按鈕太擠");
    let (state, _, by) = settled(&w, items[0]);
    assert_eq!((state.as_str(), by.as_deref()), ("job", Some("web")));
    let from = w.reader.became_from(opened).unwrap();
    assert_eq!(from, [items[0]]);
}

/// 把這件工作的專案登記起來、標成查過。
fn register(w: &World, job: JobId) {
    let Some(foreman::store::Read::Ok(r)) = w.reader.job(job).unwrap() else {
        panic!("工作 {job} 讀不出來");
    };
    let name = r.row.project;
    let project = foreman::store::Project {
        name: name.clone(),
        path: "/work/demo".to_string(),
        remote: None,
        branch: "main".to_string(),
        checks: None,
        ui_paths: None,
        lessons: None,
        pick: None,
        pr_title: None,
        keep_running: None,
        only_you: None,
        merge_behind: false,
    };
    w.h.set_project(project, By::Cli).unwrap();
    store_common::mark_checked(&w.db, &name);
}

/// 讀取端開不了時〔取回〕回沒成功，而且什麼都還沒動：先寫再開的話，會回沒成功卻已經拿回來。
#[test]
fn taking_back_changes_nothing_when_the_file_cannot_be_read() {
    let mut w = World::full("web-press-take-back-unread");
    let list = vec![
        left("手機寬度按鈕太擠", "you", "拉開間距"),
        left("還有一件", "you", "照畫面改"),
    ];
    let source = w.wrap("source", "收藏頁改版", list);
    let item = w.reader.leftovers(source).unwrap()[0].id;
    let how = SettleHow::Dropped {
        why: Words::new("跟另一件重複").unwrap(),
    };
    let by = By::Cli;
    let act = SettleAct {
        item,
        how,
        said: None,
        by,
    };
    w.h.settle(act).unwrap();
    let all = json!({"format": 4, "button": "B81", "action": "leftover_take_back", "job": null,
        "version": null, "check": {"leftover": item}, "input": null});
    let row = press::outer::find("B81", "leftover_take_back").unwrap();
    let nowhere = w.db.with_extension("gone");
    let gate = Gate::new(true);
    assert!(press::outer::press(&nowhere, &w.h, row, &all, NOW, &gate).is_err());
    assert_eq!(settled(&w, item).0, "dropped");
}

/// 因為「工作甲在做」劃掉的剩事，不是變成甲的那件：放棄甲時放回清單，不能跟著記成不用做。
#[test]
fn a_leftover_the_job_was_covering_goes_back_on_the_list() {
    let mut w = World::full("web-press-covering");
    let id = w.ids["confirm_start"];
    let mut covered = left("手機寬度按鈕太擠", "drop", "那件在改了");
    covered.drop_as = Some("taken".to_string());
    covered.by_job = Some(id);
    let list = vec![covered, left("還有一件", "you", "照畫面改")];
    let source = w.wrap("source", "收藏頁改版", list);
    let item = w.reader.leftovers(source).unwrap()[0].id;
    assert_eq!(
        settled(&w, item).0,
        "dropped",
        "那件真的在做，交的那刻就劃掉"
    );
    give_up(&w, "confirm_start");
    assert_eq!(settled(&w, item).0, "open");
}

/// 整包沒列的按鈕直接送：回不能按、資料檔不變。例：停在「其他」卡送〔確認方向〕。
#[test]
fn buttons_not_listed_are_refused() {
    let w = World::full("web-press-unlisted");
    let home = home(&w);
    let names = names(&w);
    let db = copy(&w, "unlisted");
    let mut n = 0;
    for job in home["jobs"].as_array().unwrap() {
        let id = job["id"].as_i64().unwrap();
        let name = names.get(&id).copied().unwrap_or("?");
        let version = job["version"].as_i64().unwrap();
        for row in table::ROWS {
            if job["buttons"].get(row.button).is_some() {
                continue;
            }
            n += 1;
            let all = body(row, job, &Value::Null, id);
            let (reply, after, _) = press_on(&db, &all);
            let reason = reply["reason"].as_str().unwrap_or("");
            assert!(
                matches!(reason, "not_now" | "finished"),
                "{name} 沒列 {} 卻沒回不能按：{reply}",
                row.button
            );
            assert_eq!(after, version, "{name} 的 {} 動了資料檔", row.button);
        }
    }
    assert!(n > 100, "只試了 {n} 次");
    let gate = job_of(&home, w.ids["gate_unknown"]);
    let b57 = table::find("B57", "direction_ok").unwrap();
    let (reply, _, _) = press_on(&db, &body(b57, gate, &Value::Null, 0));
    assert_eq!(
        reply["reason"], "not_now",
        "「其他」卡送〔確認方向〕：{reply}"
    );
}

/// 〔選項〕〔再討論〕〔復原〕的邊界（格式說明「`held`」那節）：舊分頁指到在等的那題回畫面過期、不動在等的那筆；
/// 選的不在選項裡回做不了；〔復原〕指別件的那筆不收；兩題都在等時只畫〔復原〕，再送〔選項〕回畫面過期。
#[test]
fn question_buttons_edges() {
    let w = World::full("web-press-questions");
    let home = home(&w);
    let id = w.ids["choose_held"];
    let job = job_of(&home, id);
    let version = job["version"].as_i64().unwrap();
    let first = job["held"][0]["question"].as_i64().unwrap();
    let held_id = job["held"][0]["id"].as_i64().unwrap();
    let open_held = |db: &Path| -> i64 {
        let c = rusqlite::Connection::open(db).unwrap();
        c.query_row(
            "SELECT count(*) FROM held WHERE job_id = ?1 AND ended IS NULL",
            [id],
            |r| r.get(0),
        )
        .unwrap()
    };
    let send = |button: &str, action: &str, check: Value, input: Value| {
        json!({"format": 4, "button": button, "action": action, "job": id, "version": version,
            "check": check, "input": input})
    };

    // 現在能選的是第二題：比對值指的就是它。
    let check = job["buttons"]["B12"]["check"].clone();
    assert_ne!(
        check["question"],
        json!(first),
        "在等的那題不能再選：{check}"
    );
    assert_eq!(check["text"], "日期怎麼寫？");

    // 舊分頁指到在等的第一題：〔選項〕〔再討論〕都回畫面過期，在等的那筆不動。
    let db = copy(&w, "q-old-tab");
    let old = json!({"question": first, "text": "日期放哪？"});
    let (reply, after, _) = press_on(
        &db,
        &send("B12", "question_answer", old, json!({"key": "back"})),
    );
    assert_eq!(reply["error"], "stale", "{reply}");
    let (reply, _, _) = press_on(
        &db,
        &send(
            "B13",
            "question_rediscuss",
            json!({"question": first}),
            json!({"on": true}),
        ),
    );
    assert_eq!(reply["error"], "stale", "{reply}");
    assert_eq!(after, version);
    assert_eq!(open_held(&db), 1, "在等的那筆照舊");
    let press: String = rusqlite::Connection::open(&db)
        .unwrap()
        .query_row("SELECT press FROM held WHERE id = ?1", [held_id], |r| {
            r.get(0)
        })
        .unwrap();
    assert!(
        press.contains("front"),
        "在等的那筆沒被換成舊分頁選的：{press}"
    );

    // 選的不在這題的選項裡：做不了，不記。
    let (reply, _, _) = press_on(
        &db,
        &send(
            "B12",
            "question_answer",
            check.clone(),
            json!({"key": "front"}),
        ),
    );
    assert_eq!(reply["reason"], "failed", "{reply}");
    assert_eq!(open_held(&db), 1);

    // 〔復原〕指別件的那筆（〔併入〕在等的）：不收，兩邊都照舊。
    let other = job_of(&home, w.ids["merge_held"])["held"][0]["id"].clone();
    let (reply, _, _) = press_on(
        &db,
        &send("B74", "press_undo", Value::Null, json!({"held": other})),
    );
    assert_eq!(reply["reason"], "not_now", "{reply}");
    assert_eq!(open_held(&db), 1);

    // 第二題也選了：兩題都在等，只畫〔復原〕；再送〔選項〕（舊畫面）回畫面過期。
    let (reply, _, _) = press_on(
        &db,
        &send(
            "B12",
            "question_answer",
            check.clone(),
            json!({"key": "dash"}),
        ),
    );
    assert_eq!(reply["ok"], true, "{reply}");
    assert_eq!(open_held(&db), 2);
    let after = data::home(&Reader::open(&db).unwrap(), NOW).unwrap();
    let buttons = &job_of(&after, id)["buttons"];
    assert!(
        buttons.get("B12").is_none() && buttons.get("B13").is_none(),
        "{buttons}"
    );
    assert_eq!(buttons["B74"]["can"], true, "{buttons}");
    let (reply, _, _) = press_on(
        &db,
        &send("B12", "question_answer", check, json!({"key": "plain"})),
    );
    assert_eq!(reply["error"], "stale", "{reply}");
    assert_eq!(open_held(&db), 2);

    // 〔復原〕第一題那筆：只收那一筆，第二題照等；第一題又變成能選的。
    let (reply, _, _) = press_on(
        &db,
        &send("B74", "press_undo", Value::Null, json!({"held": held_id})),
    );
    assert_eq!(reply["ok"], true, "{reply}");
    assert_eq!(open_held(&db), 1);
    let after = data::home(&Reader::open(&db).unwrap(), NOW).unwrap();
    assert_eq!(
        job_of(&after, id)["buttons"]["B12"]["check"]["question"],
        json!(first)
    );
}

/// 格式說明動作表的一列抄出來的三欄：check 欄名、input 欄名、版本號加不加一。
type DocRow = (Vec<String>, Vec<String>, bool);

/// 格式說明動作表：（按鈕編號, 動作名）→ 那一列。
fn readme_rows() -> BTreeMap<(String, String), DocRow> {
    let text = std::fs::read_to_string(
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../../web/format/README.md"),
    )
    .unwrap();
    let start = text.find("## 每顆按鈕的動作").unwrap();
    let fields = |cell: &str| -> Vec<String> {
        let cell = cell.trim().trim_matches('`');
        if cell == "—" {
            return Vec::new();
        }
        cell.trim_start_matches('{')
            .trim_end_matches('}')
            .split(',')
            .map(|s| s.trim().to_string())
            .collect()
    };
    let mut out = BTreeMap::new();
    for line in text[start..].lines() {
        let cells: Vec<&str> = line.split('|').map(str::trim).collect();
        // 開頭結尾各一格空的：| 按鈕 | 動作 | 退 | 兩次 | 備註 | 版本號 | check | input | 範例 |
        if cells.len() != 11 || !cells[1].starts_with('B') {
            continue;
        }
        let button = cells[1].split(' ').next().unwrap().to_string();
        let action = cells[2].trim_matches('`').to_string();
        let bumps = cells[6].starts_with("加一");
        out.insert(
            (button, action),
            (fields(cells[7]), fields(cells[8]), bumps),
        );
    }
    out
}

/// 第二段：Rust 表抄了格式說明的幾欄，靠這支對回正本。
#[test]
fn table_rows_match_the_format_doc() {
    let doc = readme_rows();
    for row in table::ROWS {
        let key = (row.button.to_string(), row.action.to_string());
        let Some((check, input, bumps)) = doc.get(&key) else {
            panic!("格式說明動作表沒有 {} {}", row.button, row.action);
        };
        let s = |v: &[&str]| v.iter().map(ToString::to_string).collect::<Vec<_>>();
        assert_eq!(
            &s(row.check_fields),
            check,
            "{} {} 的 check",
            row.button,
            row.action
        );
        assert_eq!(
            &s(row.input),
            input,
            "{} {} 的 input",
            row.button,
            row.action
        );
        assert_eq!(row.bumps, *bumps, "{} {} 的版本號", row.button, row.action);
    }
}

/// 沒有所屬工作的那張小表（`outer.rs`）也對回格式說明動作表：欄名一樣、版本號都不加一；
/// 工作那張處理表不再有這幾個動作（同一個動作只歸一張表）。
#[test]
fn outer_rows_match_the_format_doc() {
    let doc = readme_rows();
    for o in press::outer::all_rows() {
        let key = (o.button.to_string(), o.action.to_string());
        let Some((check, input, bumps)) = doc.get(&key) else {
            panic!("格式說明動作表沒有 {} {}", o.button, o.action);
        };
        let s = |v: &[&str]| v.iter().map(ToString::to_string).collect::<Vec<_>>();
        assert_eq!(
            &s(o.check_fields),
            check,
            "{} {} 的 check",
            o.button,
            o.action
        );
        assert_eq!(&s(o.input), input, "{} {} 的 input", o.button, o.action);
        assert!(
            !bumps,
            "{} {} 寫了加一，這張小表沒有加一的",
            o.button, o.action
        );
        assert!(
            table::find(o.button, o.action).is_none(),
            "{} {} 兩張表都有",
            o.button,
            o.action
        );
    }
}

/// 只有一格開著的子工作格（`tables/lead.toml` 的樣子）。
const LEAD: &str = r#"format = 12
name = "lead-demo"
title = "統籌"

[[step]]
id = "run"
kind = "children"
open = true
"#;

/// 停在改到不能改的地方那一關，後面還有合併。
const OUTSIDE_FLOW: &str = r#"format = 8
name = "outside"
title = "停在不能改的地方"

[[step]]
id = "stop"
kind = "gate"
title = "改到不能改的地方"
ask = "outside"

[[step]]
id = "merge"
kind = "gate"
title = "合併"
ask = "merge"
"#;

/// 〔做到好〕〔停止〕畫的跟寫入那邊（`store/grant.rs` 的 `plan_through`）收的是同一批：每件直接送寫入那層，不管畫面有沒有列。
/// 例外寫死三種，都是收但不畫：改到不能改的地方停下的（按了也走不下去）、開著而不在本週的〔停止〕、開著而步驟表讀不出來的〔停止〕。
/// 開著時另外兩個勾選框不列，按〔停止〕之後回來；〔計畫完成後由我檢視〕照列（它管得住做到好）。拿掉 `through_shows` 的條件，或 `merge_ahead` 放寬，這支會紅；守不到的兩種在別支：
/// 做完的不列〔停止〕在 `web_data.rs` 的 `every_through_stop_with_your_words_reaches_the_page`，表裡有兩個合併關的在 foreman-core 的 `needs_you.rs`。
#[test]
fn through_button_shows_exactly_where_the_store_takes_it() {
    let mut w = World::full("web-press-through");
    // 夾具裡「改到不能改的地方」那幾件後面沒有合併那關，另開兩件有的；第二件暫停後移回本週、還沒按開始：
    // 畫面沒有「超出範圍」那張卡，步驟表還停在那一格。
    let not_drawn =
        ["stuck_outside", "stuck_outside_back"].map(|key| w.open(key, key, OUTSIDE_FLOW, true));
    // 風險低、停在確認方向的，後面接一關合併：〔計畫完成後由我檢視〕（B76）只在這一關有。
    // 夾具裡的子工作後面也沒有合併，拿一件有的改成別件開出來的。
    let child = "UPDATE jobs SET parent_job = ?2, parent_step = 0, parent_run = 1, parent_index = 9, version = version + 1 WHERE id = ?1";
    w.exec(child, [w.ids["broken"], w.ids["approve_plan"]]);
    let merge = OUTSIDE_FLOW.split("[[step]]").last().unwrap();
    let table = format!("{DIR_RISK}\n[[step]]{merge}");
    let low = ("risk".to_string(), Fact::Str("low".to_string()));
    let id = w.open_with("dir_low", "方向", &table, true, |j| {
        j.given.extend([low]);
        j.brief.risk_why = foreman::store::Words::new("只改排法");
    });
    w.pass(id, Report::default(), json!({}));
    w.shelve(not_drawn[1], Shelf::Paused);
    w.shelve(not_drawn[1], Shelf::ThisWeek);
    // 統籌工作底下的一件，與同樣一件、只差上一層那格是照清單開的。
    for (lead, key) in [("lead", "under_lead"), ("lead_list", "under_list")] {
        let above = w.open(lead, lead, LEAD, true);
        let kid = foreman::store::NewJob {
            snapshot: store_common::snapshot_of(&table, "做一件事"),
            given: BTreeMap::from([("risk".to_string(), Fact::Str("high".to_string()))]),
            opening: foreman::store::Opening::StartNow,
            ..store_common::new_job(key)
        };
        let id = w.h.open_job_under(kid, Some(above)).unwrap();
        w.ids.insert(key, id);
    }
    w.exec(
        "UPDATE jobs SET state = json_remove(state, '$.status.open'), version = version + 1 WHERE id = ?1",
        [w.ids["lead_list"]],
    );
    let db = copy(&w, "through");
    let writer = Writer::open(&db, clock()).unwrap();
    let h = writer.handle();
    let sql = rusqlite::Connection::open(&db).unwrap();
    let reader = Reader::open(&db).unwrap();
    let page = |id: JobId| data::one_job(&reader, id, NOW, &Gate::new(true)).unwrap();
    let send = |id: JobId, on: bool| {
        let seen = page(id).unwrap()["version"].as_i64().unwrap();
        let (what, actor) = (GrantWhat::Through, Actor::Web { seen });
        h.grant(GrantAct {
            job: id,
            what,
            on,
            head: None,
            actor,
            check: None,
        })
        .is_ok()
    };
    let has = |id: JobId, b: &str| page(id).unwrap()["buttons"].get(b).is_some();
    let names = names(&w);
    let (mut on, mut off, mut back, mut looks) = (BTreeSet::new(), 0, 0, 0);
    for job in home(&w)["jobs"].as_array().unwrap() {
        let id = job["id"].as_i64().unwrap();
        let what = format!("{}（工作 {id}）", names.get(&id).unwrap_or(&"?"));
        if !page(id).unwrap()["through"].is_null() {
            assert!(
                has(id, "B83") && send(id, false),
                "{what} 本來就開著，先按〔停止〕"
            );
        }
        let listed = has(id, "B83");
        let ticks: Vec<&str> = (["B15", "B25"].into_iter())
            .filter(|b| has(id, b))
            .collect();
        let look = has(id, "B76");
        let took = send(id, true);
        if not_drawn.contains(&id) {
            assert!(took && !listed, "{what} 收但不畫");
            continue;
        }
        assert_eq!(listed, took, "{what} 〔做到好〕畫的跟收的不一樣");
        if !took {
            off += 1;
            continue;
        }
        on.extend(names.get(&id).copied());
        assert!(!send(id, true), "{what} 已經開著");
        if ["not_started", "halted"].contains(&names.get(&id).copied().unwrap_or("?")) {
            assert_eq!(page(id).unwrap()["state"], "working", "{what} 一起開始");
        }
        for b in ["B15", "B25"] {
            assert!(!has(id, b), "{what} 開著時不列 {b}");
        }
        assert!(!look || has(id, "B76"), "{what} 開著時 B76 還在");
        looks += usize::from(look);
        let b = page(id).unwrap()["buttons"].clone();
        assert!(
            b["B83"].get("ahead").is_none(),
            "{what} 〔停止〕沒有 ahead：{b}"
        );
        let listed = has(id, "B83");
        assert_eq!(listed, send(id, false), "{what} 〔停止〕畫的跟收的不一樣");
        // 按下去就往前走的（還沒開始、當場過的那一關），那幾顆照新的那一步算；其他的照原本的規則回來。
        let there = |j: &Value| (j["state"].clone(), j["you"]["kind"].clone());
        if listed && there(&page(id).unwrap()) == there(job) {
            back += ticks.len();
            for b in ticks {
                assert!(has(id, b), "{what} 按〔停止〕之後 {b} 要回來");
            }
        }
    }
    assert!(back >= 2, "兩個勾選框各要有一件按〔停止〕之後回來：{back}");
    assert!(looks >= 1, "沒有一件試過開著時 B76 還在");
    assert!(off >= 15, "沒收的只有 {off} 件，World::full 少了幾種情況？");
    for name in [
        "not_started",
        "waiting",
        "approve_plan",
        "going_pr",
        "dir_low",
        "failed",
        "choose",
        "under_lead",
    ] {
        assert!(on.contains(name), "{name} 要能按〔做到好〕：{on:?}");
    }
    assert!(!on.contains("under_list"), "照清單開的不收");
    // 開著之後移出本週、步驟表讀不出來：〔停止〕收但不畫。
    let id = w.ids["working"];
    assert!(send(id, true));
    let mv = |to: Shelf| {
        let seen = page(id).unwrap()["version"].as_i64().unwrap();
        let (mv, actor) = (Move::To(to), Actor::Web { seen });
        h.move_job(MoveAct {
            job: id,
            mv,
            actor,
            grasp: None,
        })
        .unwrap();
    };
    mv(Shelf::Later);
    assert!(
        !has(id, "B83") && send(id, false),
        "不在本週的〔停止〕收但不畫"
    );
    mv(Shelf::ThisWeek);
    // 停著的那件：在跑的要讀步驟表才知道是不是正在合，讀不出來寫入那邊也不收。
    let id = w.ids["approve_plan"];
    assert!(send(id, true) && has(id, "B83"));
    let broken = "UPDATE jobs SET fingerprint = ?2, version = version + 1 WHERE id = ?1";
    let print: String = sql
        .query_row("SELECT fingerprint FROM jobs WHERE id = ?1", [id], |r| {
            r.get(0)
        })
        .unwrap();
    sql.execute_batch("PRAGMA foreign_keys = OFF").unwrap();
    sql.execute(broken, rusqlite::params![id, "0".repeat(64)])
        .unwrap();
    assert!(
        !has(id, "B83") && send(id, false),
        "步驟表讀不出來的〔停止〕收但不畫"
    );
    sql.execute(broken, rusqlite::params![id, print]).unwrap();
}

/// 寫程式 → 審程式（不過退回寫程式，一次）→ 合併。
const REVIEWED: &str = r#"format = 4
name = "reviewed"
title = "寫程式再審"

[[step]]
id = "code"
kind = "ai"
prompt = "p/a.md"

[[step]]
id = "review"
kind = "ai"
prompt = "p/a.md"
gives = ["review"]
on_fail = { back_to = "code", max = 1 }

[[step]]
id = "merge"
kind = "gate"
title = "合併"
ask = "merge"
reject_to = "code"
"#;

/// 停在審查那格的四種：在跑、問了題、逾時或出錯、說不過。審的 AI 不收你的話，所以都不能寫「它會讀到」；
/// 停下的兩種送出後一樣重試，出錯的回到審查、說不過的退回寫程式。
#[test]
fn your_words_to_a_review_step_say_who_gets_them() {
    let mut w = World::empty("web-press-review-words");
    let mut at_review = |key: &'static str| {
        let id = w.open(key, key, REVIEWED, true);
        w.pass(id, Report::default(), json!({}));
        id
    };
    let (going, asked) = (at_review("在審"), at_review("問了題"));
    let (stuck, failed) = (at_review("審出錯"), at_review("審不過"));
    let event = |id, event| w.event(id, event, Actor::Program);
    let run = w.run(asked);
    w.question(
        asked,
        run,
        "照哪一種審？",
        json!([{"key": "a", "text": "甲", "outcome": null, "recommended": true}]),
        None,
    );
    let reason = || "不過".to_string();
    let run = w.run(stuck);
    event(
        stuck,
        Event::Broken {
            run,
            reason: reason(),
        },
    );
    let run = w.run(failed);
    event(
        failed,
        Event::Failed {
            run,
            reason: reason(),
        },
    );
    w.pass(failed, Report::default(), json!({}));
    let run = w.run(failed);
    event(
        failed,
        Event::Failed {
            run,
            reason: reason(),
        },
    );

    let home = home(&w);
    for (id, mode) in [
        (going, "reviewing"),
        (asked, "reviewing"),
        (stuck, "retry_review"),
        (failed, "retry"),
    ] {
        let job = job_of(&home, id);
        assert_eq!(job["ai"]["chat_mode"], mode, "{}", job["title"]);
    }
    for (id, step) in [(stuck, 1), (failed, 0)] {
        let row = table::find("B37", "chat_send").unwrap();
        let db = copy(&w, &format!("review-words-{id}"));
        let (reply, ..) = press_on(&db, &body(row, job_of(&home, id), &Value::Null, id));
        assert_eq!(reply["ok"], true, "{reply}");
        let read = Reader::open(&db).unwrap().job(id).unwrap().unwrap();
        let at = store_common::readable(read).row.job.status;
        assert!(
            matches!(at, Status::Running { step: s, .. } | Status::Ready { step: s } if s == step),
            "要回到第 {step} 格：{at:?}"
        );
    }
}

/// 〔子工作計畫審查通過後直接執行〕（B16）：只有停在管著底下那格的統籌工作列；勾上、取消勾，那一欄跟著換。
/// 〔對話〕送出後會不會叫 AI 起來看，看步驟表寫了沒、按過開始沒。
#[test]
fn a_lead_gets_its_own_tick() {
    let wakes = LEAD.replace("format = 12", "format = 15") + "prompt = \"p/a.md\"\n";
    let mut w = World::empty("web-press-lead");
    let leads = [
        w.open("lead", "統籌", LEAD, true),
        w.open("wakes", "會叫 AI 的統籌", &wakes, true),
        w.open("idle", "還沒開始的統籌", &wakes, false),
    ];
    let other = w.open("other", "一般工作", store_common::KID, true);
    let all = home(&w);
    let see = |id: JobId| {
        let j = job_of(&all, id);
        let mode = j["ai"]["chat_mode"].as_str().unwrap().to_string();
        let grant = j["grants"]["children_plan"].clone();
        (j["buttons"]["B16"]["can"].clone(), grant, mode)
    };
    let (yes, no) = (json!(true), json!(false));
    assert_eq!(see(leads[0]), (yes.clone(), no.clone(), "later".into()));
    assert_eq!(see(leads[1]), (yes, no.clone(), "wake".into()));
    assert_eq!(see(leads[2]), (Value::Null, no, "later".into()));
    // 按過開始、後來收到暫停的：收著的不會叫 AI，不能寫「下次起來看時會讀到」（拿掉 `going` 會紅）。
    w.shelve(leads[1], Shelf::Paused);
    let paused = data::one_job(&w.reader, leads[1], NOW, &Gate::new(true)).unwrap();
    assert_eq!(paused.unwrap()["ai"]["chat_mode"], "later");
    let plain = see(other);
    assert_eq!((plain.0, plain.1), (Value::Null, Value::Null));

    let db = copy(&w, "lead");
    let writer = Writer::open(&db, clock()).unwrap();
    let reader = Reader::open(&db).unwrap();
    for on in [true, false] {
        let job = data::one_job(&reader, leads[0], NOW, &Gate::new(true)).unwrap();
        let sent = json!({
            "format": 4, "button": "B16", "action": "children_plan_pass", "job": leads[0],
            "version": job.unwrap()["version"], "check": null, "input": {"on": on},
        });
        let (reply, _) = press::once(&db, &writer.handle(), &sent, NOW);
        assert_eq!(reply["ok"], true, "{reply}");
        assert_eq!(reply["job"]["grants"]["children_plan"], on, "{reply}");
    }
}

/// 〔對話〕送出會怎樣（畫面 `ai.chat_mode`）：每種狀態各一件，整包那欄與按鈕判斷同一個值；
/// AI 格子失敗停下的送出後回到在做（跟重試同一筆），程式格子失敗的照舊停著。
#[test]
fn chat_mode_follows_where_the_job_is() {
    let w = World::full("web-press-chat-mode");
    let home = home(&w);
    let want = [
        ("working", Some("live")),
        ("failed", Some("retry")),
        ("broken", Some("retry")),
        ("choose", Some("asked")),
        ("send_back", Some("program")),
        ("approve_plan", Some("later")),
        ("first_take", Some("reply")),
        ("conclusion", Some("reply")),
        ("paused", Some("later")),
        ("not_started", Some("later")),
        ("finished", None),
        ("unreadable", None),
    ];
    for (name, mode) in want {
        let id = w.ids[name];
        let job = job_of(&home, id);
        assert_eq!(job["ai"]["chat_mode"].as_str(), mode, "{name} 的 chat_mode");
    }
    for (name, state) in [("failed", "working"), ("send_back", "failed")] {
        let id = w.ids[name];
        let job = job_of(&home, id);
        let row = table::find("B37", "chat_send").unwrap();
        let db = copy(&w, &format!("chat-{name}"));
        let all = body(row, job, &Value::Null, id);
        let (reply, ..) = press_on(&db, &all);
        assert_eq!(reply["ok"], true, "{name}：{reply}");
        assert_eq!(reply["job"]["state"], state, "{name} 送出後的樣子：{reply}");
    }
}

/// 按鈕送出時核對的那一份，就是點開後面板給的那一份，而且不是空的：不然他按下去同意的，是畫面上沒有的字。
/// 對每種比對值逐種寫、不寫萬用分支：之後多一種，沒想好面板放哪就編不過。
/// 沒守到：示意圖只比第幾版（面板沒有指紋那半）；全文的字是不是那個指紋的（`web_data.rs` 與 `web_fixtures_store.rs` 在看）；畫面有沒有真的畫出來（真瀏覽器檢查在看）。
#[test]
fn the_panel_shows_what_the_button_checks() {
    use table::CheckOf;
    let w = World::full("web-press-panel-same");
    let home = home(&w);
    let mut bad = Vec::new();
    let mut compared: BTreeSet<String> = BTreeSet::new();
    for job in home["jobs"].as_array().unwrap() {
        let id = job["id"].as_i64().unwrap();
        let (read, side) = data::for_press(&w.reader, id, NOW).unwrap().unwrap();
        let seen = data::seen(&read, &side, NOW);
        for row in table::ROWS {
            let Some(b) = job["buttons"].get(row.button) else {
                continue;
            };
            if !row.shows(&seen) {
                continue;
            }
            match row.check {
                CheckOf::Direction
                | CheckOf::Take
                | CheckOf::Conclusion
                | CheckOf::Plan
                | CheckOf::Mockup
                | CheckOf::CiFiles => {}
                // 不是一份文字或圖：PR 與它的版本、風險、缺哪一項、完成條件第幾版、題號。
                CheckOf::None
                | CheckOf::Words
                | CheckOf::Pr { .. }
                | CheckOf::PrAgree
                | CheckOf::Risk
                | CheckOf::Fact
                | CheckOf::Criteria
                | CheckOf::Question { .. } => continue,
            }
            // 停用的按鈕不帶比對值。
            let Some(check) = b.get("check") else {
                continue;
            };
            let all = data::panel(&w.reader, Ask::Job(id), NOW).unwrap();
            for (key, want) in check.as_object().unwrap() {
                let got = &all["panel"][key];
                let same = match (want.as_str(), row.check) {
                    // 看法、結論的全文在摘要裡、不帶指紋：拿資料檔裡那個指紋的那份比。
                    (Some(want), CheckOf::Take | CheckOf::Conclusion) => {
                        let kind = if key == "take" { "take" } else { "handoff" };
                        let sql =
                            "SELECT body FROM texts WHERE job_id = ?1 AND kind = ?2 AND sha = ?3";
                        let body =
                            (w.sql).query_row(sql, (id, kind, want), |r| r.get::<_, String>(0));
                        all["panel"]["summary"][key] == body.unwrap()
                    }
                    (None, _) => got.is_null(),
                    (Some(want), CheckOf::Mockup) => {
                        want.split(':').next() == Some(got["n"].to_string().as_str())
                            && got["images"].as_array().is_some_and(|i| !i.is_empty())
                    }
                    (Some(want), _) => {
                        let body = if key == "ci_files" { "diff" } else { "text" };
                        got["sha"] == want
                            && got[body].as_str().is_some_and(|t| !t.trim().is_empty())
                    }
                };
                if !same {
                    bad.push(format!(
                        "工作 {id} 的 {} {}：核對 {key} 是 {want}，面板給的是 {got}",
                        row.button, row.action
                    ));
                }
                if !want.is_null() {
                    compared.insert(key.clone());
                }
            }
        }
    }
    assert!(bad.is_empty(), "{}", bad.join("\n"));
    // 數的是核對的每一欄，不是按鈕種類：〔核准〕一次核對計畫與審查兩欄。
    assert_eq!(
        compared.iter().map(String::as_str).collect::<Vec<_>>(),
        [
            "ci_files",
            "conclusion",
            "direction",
            "mockup",
            "plan",
            "review",
            "take"
        ],
        "每一欄都要真的比到至少一筆"
    );
}

/// 這一顆照畫面給的 `check` 原樣送要收下；拿掉 `said`、或換成不是這件裡你說的編號，回畫面過期、什麼都沒寫。
/// 走 `press::once`（網頁真的進來的那個入口）：`press/mod.rs` 漏帶時怎麼按都合不了，寫入那層的測試看不出來。
fn takes_only_what_was_seen(name: &'static str, pr_open: bool, button: &str) {
    let w = World::full(&format!("web-press-words-{name}"));
    let id = w.ids[name];
    if pr_open {
        w.exec("UPDATE prs SET state = 'mergeable' WHERE job_id = ?1", [id]);
    }
    let before = job_of(&home(&w), id)["buttons"][button].clone();
    assert!(
        before["check"].get("said").is_none(),
        "沒有話時不帶：{before}"
    );
    w.you_said(id, "先別合，還要加匯出");
    w.you_said(id, "欄位也要");
    let home = home(&w);
    let job = job_of(&home, id);
    let last = w.reader.unsent_chat(id).unwrap().pop().unwrap();
    let check = &job["buttons"][button]["check"];
    assert_eq!(check["said"], last.id, "要是清單最後一句");
    let words: Vec<_> = job["words"]
        .as_array()
        .unwrap()
        .iter()
        .map(|l| &l["text"])
        .collect();
    assert_eq!(words, ["先別合，還要加匯出", "欄位也要"]);
    let row = table::ROWS.iter().find(|r| r.button == button).unwrap();
    let mut none = check.clone();
    none.as_object_mut().unwrap().remove("said");
    let mut other = check.clone();
    other["said"] = json!(last.id + 1_000);
    for (what, bad) in [("沒帶", none), ("編號不是這件的", other)] {
        let db = copy(&w, "stale");
        let was = store_common::dump(&db);
        let (reply, _, _) = press_on(&db, &body(row, job, &bad, id));
        assert_eq!(reply["error"], "stale", "{what}：{reply}");
        assert_eq!(was, store_common::dump(&db), "{what}：資料檔變了");
    }
    let (reply, version, _) = press_on(&copy(&w, "seen"), &body(row, job, check, id));
    assert_eq!(reply["ok"], true, "{reply}");
    assert!(version > job["version"].as_i64().unwrap());
    assert_eq!(reply["job"]["words"], json!([]), "收下之後就不列了");
}

#[test]
fn waiting_words_on_the_merge_card_go_with_the_button() {
    takes_only_what_was_seen("merge", true, "B24");
}

#[test]
fn waiting_words_on_a_card_that_only_waits_for_the_press_go_with_the_button() {
    takes_only_what_was_seen("merge_unpressed", false, "B24");
}

#[test]
fn waiting_words_on_a_merge_that_stopped_for_another_reason_go_with_the_button() {
    takes_only_what_was_seen("merge_other", false, "B21");
}

/// 沒有話時，會合進去的兩顆帶的比對值跟以前一樣；有話時別張卡不列、也不帶。
#[test]
fn waiting_words_change_nothing_on_other_cards() {
    let w = World::full("web-press-words-none");
    let all = home(&w);
    for job in all["jobs"].as_array().unwrap() {
        assert_eq!(job["words"], json!([]), "{}", job["id"]);
        assert!(job["buttons"]["B21"].get("check").is_none());
        if let Some(c) = job["buttons"]["B24"].get("check") {
            let keys: Vec<_> = c.as_object().unwrap().keys().collect();
            assert_eq!(keys, ["head", "pr"]);
        }
    }
    let id = w.ids["failed"];
    w.you_said(id, "欄位也要");
    let all = home(&w);
    let job = job_of(&all, id);
    assert_eq!(job["words"], json!([]), "重試不會合進去");
    assert!(job["buttons"]["B21"].get("check").is_none());
}

/// 卡上寫〔送回修正〕退到哪：有還沒人照做的話時是寫程式那格；沒有話、或只剩 AI 讀過沒人分的，是表裡寫的那格。
#[test]
fn waiting_words_change_where_send_back_says_it_goes() {
    let w = World::full("web-press-words-back");
    let id = w.ids["merge_unpressed"];
    let to = |w: &World| job_of(&home(w), id)["you"]["detail"]["send_back_to"].clone();
    let before = to(&w);
    w.you_said(id, "沒貨的先不要排在後面");
    let after = to(&w);
    assert_ne!(before, after);
    assert!(before.as_str().unwrap().ends_with("wait-ci"), "{before}");
    assert!(after.as_str().unwrap().ends_with("code"), "{after}");
    w.all_heard(id);
    assert_eq!(job_of(&home(&w), id)["words"][0]["read"], true);
    assert_eq!(to(&w), before);
}

/// 你說不用了的那句：停在會合進去的卡上不再列（整包一次讀好幾件的那句 SQL），面板的對話標成 `settled`。
#[test]
fn waiting_words_you_dropped_are_not_listed_again() {
    let w = World::full("web-press-words-dropped");
    let id = w.ids["merge_other"];
    w.you_said(id, "先別合");
    w.you_said(id, "欄位也要");
    let first = w.reader.unsent_chat(id).unwrap()[0].id;
    w.exec(
        "UPDATE chat SET settled_at = ?2 WHERE id = ?1",
        [first, NOW],
    );
    let all = home(&w);
    let words = job_of(&all, id)["words"].as_array().unwrap();
    assert_eq!(words.len(), 1, "{words:?}");
    assert_eq!(words[0]["text"], "欄位也要");
    let all = data::panel(&w.reader, Ask::Job(id), NOW).unwrap();
    let chat = all["panel"]["chat"].as_array().unwrap();
    let marked = |text: &str| &chat.iter().find(|c| c["text"] == text).unwrap()["settled"];
    assert_eq!(
        (marked("先別合"), marked("欄位也要")),
        (&json!(true), &json!(false))
    );
    // AI 讀過、你在合併卡上只是看過的那句不算不用了：寫成不用了，等於說你收回了它。
    w.exec(
        "UPDATE chat SET run = 1, delivered_at = ?2 WHERE id = ?1",
        [first, NOW],
    );
    let all = data::panel(&w.reader, Ask::Job(id), NOW).unwrap();
    let chat = all["panel"]["chat"].as_array().unwrap();
    let seen = chat.iter().find(|c| c["text"] == "先別合").unwrap();
    assert_eq!(
        (&seen["read"], &seen["settled"]),
        (&json!(true), &json!(false))
    );
}

/// 停在「GitHub 上還沒合併」、交接列過剩事：按〔放棄〕真的收，那幾件在「最近劃掉的」看得到。
/// 沒有這條路的話，剩事擋著放棄、又跳不過去，那張卡沒有出口。
#[test]
fn dropping_an_unmerged_job_lists_its_leftovers_as_dropped() {
    let w = World::full("web-press-unmerged");
    let home = home(&w);
    for (key, listed) in [("cleanup_unmerged", true), ("cleanup_unmerged_bare", false)] {
        let id = w.ids[key];
        let row = table::find("B23", "place_drop").unwrap();
        let db = copy(&w, key);
        let (reply, ..) = press_on(&db, &body(row, job_of(&home, id), &Value::Null, id));
        assert_eq!(reply["ok"], true, "{key}：{reply}");
        let after = data::home(&Reader::open(&db).unwrap(), NOW).unwrap();
        let back = after["wrap_up"]["dropped"].as_array().unwrap();
        assert_eq!(
            back.iter().any(|l| l["from"]["id"] == id),
            listed,
            "{key}：{back:?}"
        );
    }
}

/// 卡片上「合併了沒」照原因寫：沒合併、問不到、別的原因各一種。
#[test]
fn the_card_says_whether_github_confirmed_the_merge() {
    let w = World::full("web-press-doubt");
    let home = home(&w);
    for (key, want) in [
        ("cleanup_unmerged", json!("not_merged")),
        ("cleanup_unseen", json!("unseen")),
        ("cleanup_stuck", Value::Null),
    ] {
        let you = &job_of(&home, w.ids[key])["you"];
        assert_eq!(you["detail"]["merge_doubt"], want, "{key}：{you}");
    }
}

/// 標了、停在核准計畫的那件，畫面是統籌工作勾之前的：勾了之後拿掉標記會當場開始寫程式，版本號卻沒變。
/// 舊畫面按下去回畫面過期、標記還在；重抓後再按才照做。拿掉 B76 比對值的 `off` 會紅。
#[test]
fn an_old_page_cannot_untick_after_the_lead_was_ticked() {
    let mut w = World::empty("web-press-lead-stale");
    let lead = w.open("lead", "統籌", LEAD, true);
    let table = r#"format = 5
name = "kid"
title = "底下的一件"

[[step]]
id = "plan"
kind = "ai"
prompt = "p/a.md"
gives = ["plan"]

[[step]]
id = "review"
kind = "ai"
prompt = "p/a.md"
gives = ["review"]

[[step]]
id = "ok"
kind = "gate"
title = "核准計畫"
ask = "approve_plan"
reject_to = "plan"

[[step]]
id = "code"
kind = "ai"
prompt = "p/a.md"
"#;
    let new = foreman::store::NewJob {
        snapshot: store_common::snapshot_of(table, "審一次，交 `look_first`。"),
        opening: foreman::store::Opening::StartNow,
        given: BTreeMap::new(),
        ..store_common::new_job("底下的一件")
    };
    let id = w.h.open_job_under(new, Some(lead)).unwrap();
    w.pass(id, Report::default(), json!({}));
    // 審計畫的 AI 沒答要不要先給使用者看：當成要，標上、停在核准計畫。
    w.pass(id, Report::default(), json!({}));

    let page = || {
        let job = data::one_job(&w.reader, id, NOW, &Gate::new(true)).unwrap();
        job.unwrap()
    };
    let untick = |job: &Value| {
        let sent = json!({
            "format": 4, "button": "B76", "action": "risk_raise", "job": id, "version": job["version"],
            "check": job["buttons"]["B76"]["check"], "input": {"on": false},
        });
        press::once(&w.db, &w.h, &sent, NOW).0
    };
    let old = page();
    assert_eq!(old["look"]["off"], "stay", "{old}");
    let seen = store_common::readable(w.reader.job(lead).unwrap().unwrap())
        .row
        .version;
    w.h.grant(GrantAct {
        job: lead,
        what: GrantWhat::ChildrenPlan,
        on: true,
        head: None,
        actor: Actor::Web { seen },
        check: None,
    })
    .unwrap();

    let now = page();
    assert_eq!(now["version"], old["version"], "只勾統籌，這件的版本號不變");
    assert_eq!(
        (&now["look"]["off"], &now["look"]["by"]),
        (&json!("go"), &json!("children_plan"))
    );
    let reply = untick(&old);
    assert_eq!(reply["error"], "stale", "{reply}");
    assert_eq!(page()["look"], now["look"], "標記還在");
    let reply = untick(&now);
    assert_eq!(reply["ok"], true, "{reply}");
    assert_eq!(page()["state"], "working");
}

/// 看結論那一關：沒看過時硬送〔接受結論〕不收；看過了整包寫第幾版、記下的那句，〔接受結論〕走到下一格。
/// 〔退回重寫〕之後重寫中、暫停中都不列〔接受結論〕，〔放棄〕照樣標 `drops_list`；第一次寫結論、沒有這一關的表不標。
#[test]
fn the_conclusion_gate_closes_only_what_was_shown() {
    let mut w = World::empty("web-press-conclusion");
    let shown = |w: &World, id: JobId| job_of(&home(w), id).clone();
    let marked = |w: &World, id: JobId| shown(w, id)["buttons"]["B23"]["drops_list"] == true;
    let press = |w: &World, id: JobId, button: &str, action: &str, input: Value| {
        let job = shown(w, id);
        // 還沒給看過時這顆不列：拿〔退回重寫〕的比對值硬送。
        let check = job["buttons"]["B96"]["check"].clone();
        let all = json!({
            "format": 4, "button": button, "action": action, "job": id, "version": job["version"],
            "check": check, "input": input,
        });
        press::once(&w.db, &w.writer().handle(), &all, NOW).0
    };
    let id = w.open("a", "搜尋要不要換引擎", web_store::SEE_FLOW, true);
    assert!(!marked(&w, id), "結論還沒寫過");
    w.pass(id, Report::default(), json!({"want": "決定要不要換"}));
    w.text(id, 1, "handoff", "先不換。\n");
    assert!(marked(&w, id));
    let job = shown(&w, id);
    assert_eq!(job["you"]["detail"], json!({"n": 1, "seen": null}));
    let early = press(&w, id, "B95", "conclusion_accept", Value::Null);
    assert_eq!(early["reason"], "not_now", "{early}");
    // 記完一定要通知網頁這件變了（版本號不動），不然〔接受結論〕要等下次重抓才出現。
    let told = w.h.subscribe().unwrap();
    let see = |n| {
        let said = "可以".to_string();
        w.h.conclusion_seen(foreman::store::SeenWrite { job: id, n, said })
    };
    see(1).unwrap();
    let version = job["version"].as_i64().unwrap();
    let want = foreman::store::Changed::Job { job: id, version };
    assert_eq!(told.try_recv().ok(), Some(want));
    let job = shown(&w, id);
    assert_eq!(job["you"]["detail"]["seen"]["said"], "可以");
    assert_eq!(job["buttons"]["B95"]["can"], true);

    let back = json!({"text": "少寫要花多少錢"});
    let sent = press(&w, id, "B96", "conclusion_comment", back);
    assert_eq!(sent["ok"], true, "{sent}");
    let rewriting = shown(&w, id);
    assert_eq!(rewriting["state"], "working");
    assert!(rewriting["buttons"].get("B95").is_none());
    assert!(marked(&w, id), "重寫中放棄一樣會收掉它列的剩事");
    w.shelve(id, Shelf::Paused);
    assert!(marked(&w, id), "暫停中也是");
    w.shelve(id, Shelf::ThisWeek);
    w.mv(id, Move::Start);
    let run = i64::try_from(w.run(id)).unwrap();
    w.pass(id, Report::default(), json!({"want": "決定要不要換"}));
    w.text(id, run, "handoff", "先不換，換要三萬。\n");
    let job = shown(&w, id);
    assert_eq!(job["you"]["detail"], json!({"n": 2, "seen": null}));
    assert!(job["buttons"].get("B95").is_none(), "新的一版要重新看過");
    see(2).unwrap();
    let done = press(&w, id, "B95", "conclusion_accept", Value::Null);
    assert_eq!(done["ok"], true, "{done}");
    assert_ne!(done["job"]["you"]["kind"], "conclusion");
    assert!(!marked(&w, id), "收掉之後放棄的不是結論");

    let plain = w.open("b", "加匯出指令", web_store::FLOW, true);
    assert!(!marked(&w, plain), "沒有這一關的表");
}

/// 〔標示完成〕〔標示不處理〕：還沒處理的每件都有兩顆，照整包給的送；記成網頁按的、原因是那句。
/// 收過的再送一次不收；最後一件收掉那件工作同一筆結束；按過的列進「最近關掉的」才拿得回來。
/// 變成工作、那件還在做的沒有這兩顆，硬送也不收。
#[test]
fn closing_a_leftover_from_the_page() {
    let mut w = World::full("web-press-close");
    let running = w.ids["confirm_start"];
    let items = turned_into(&mut w, &[running]);
    let (became, open) = (items[0], items[1]);
    let buttons = |item: i64| {
        let blocks = home(&w)["wrap_up"]["blocks"].clone();
        let all = blocks.as_array().unwrap().iter();
        let mut items = all.flat_map(|b| b["items"].as_array().unwrap().clone());
        items
            .find(|x| x["id"] == item)
            .map(|x| x["buttons"].clone())
    };
    let send = |button: &str, action: &str, item: i64| {
        let all = json!({"format": 4, "button": button, "action": action, "job": null,
            "version": null, "check": {"leftover": item}, "input": null});
        press::once(&w.db, &w.h, &all, NOW).0
    };
    assert_eq!(buttons(became), Some(Value::Null), "變成工作、還在做的不畫");
    let reply = send("B99", "leftover_drop", became);
    assert_eq!(reply["error"], "refused", "變成工作、還在做的不收：{reply}");
    assert_eq!(settled(&w, became).0, "job");
    let b = buttons(open).unwrap();
    assert_eq!(b["B98"]["check"]["leftover"], open, "{b}");
    assert_eq!(b["B99"]["can"], true, "{b}");
    let reply = send("B98", "leftover_done", open);
    assert_eq!(reply["ok"], true, "{reply}");
    let source = w.reader.leftover_source(open).unwrap().unwrap();
    assert_eq!(reply["job"]["id"], source, "回剩下它的那件：{reply}");
    let (state, how, by) = settled(&w, open);
    assert_eq!(
        (state.as_str(), how.as_deref(), by.as_deref()),
        ("done", Some("你在網頁按了〔標示完成〕"), Some("web"))
    );
    let again = send("B99", "leftover_drop", open);
    assert_eq!(again["error"], "refused", "收過的再送一次不收：{again}");
    assert_eq!(settled(&w, open).0, "done", "第二次沒有改成不用做");
    let closed = home(&w)["wrap_up"]["dropped"].clone();
    let listed = (closed.as_array().unwrap().iter()).find(|x| x["id"] == open);
    assert_eq!(
        listed.map(|x| x["buttons"]["B81"]["can"].clone()),
        Some(json!(true)),
        "網頁按的做好了要列進最近關掉的：{closed}"
    );
}

/// 最後一件用〔標示不處理〕關掉：那件停在收尾的工作同一筆結束；網頁按的記成 web，不是程式。
#[test]
fn the_last_leftover_closed_on_the_page_finishes_the_job() {
    let mut w = World::full("web-press-close-last");
    let list = vec![left("手機寬度按鈕太擠", "you", "拉開間距")];
    let source = w.wrap("source", "收藏頁改版", list);
    let item = w.reader.leftovers(source).unwrap()[0].id;
    let all = json!({"format": 4, "button": "B99", "action": "leftover_drop", "job": null,
        "version": null, "check": {"leftover": item}, "input": null});
    let reply = press::once(&w.db, &w.h, &all, NOW).0;
    assert_eq!(reply["ok"], true, "{reply}");
    let (state, how, by) = settled(&w, item);
    assert_eq!(
        (state.as_str(), how.as_deref(), by.as_deref()),
        ("dropped", Some("你在網頁按了〔標示不處理〕"), Some("web"))
    );
    let Some(foreman::store::Read::Ok(r)) = w.reader.job(source).unwrap() else {
        panic!("工作 {source} 讀不出來");
    };
    assert_eq!(r.row.job.status, Status::Done, "最後一件關掉那件就結束");
}
