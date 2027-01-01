//! 造 `web/fixtures/from-store.json` 與它的面板、圖：開一個真的暫存資料檔（`web_store`），由網頁後端組出來，
//! 存成一份情境。這樣查假資料的那兩支檢查（`web_fixtures_shape.rs`、`web/tests/panels.test.mjs`）
//! 與真瀏覽器檢查原封不動就查到真的組出來的東西，不用另寫一份規則。
//!
//! 這支同時是產生程式與檢查：重產一次跟 repo 裡的檔逐字比，不同就紅；帶 `FOREMAN_WRITE_FIXTURES=1` 跑時改成蓋掉。
//! 另查對照表「現在拿得出嗎」寫「有」的每一列，這裡都做得出一件五格全對的工作。
//!
//! 只有兩處整理過：暫存資料夾的路徑換成固定字；圖的網址換成 `fixtures/` 底下的檔（開發用的假後端不回 `api/file` 的圖）。
//! 真的網址由 `web_data.rs` 查。
//! 保護不到：讀檔的回應（`files`）是這裡照格式寫的，不是後端給的；後端接上讀檔那條線自己測。
#![allow(clippy::unwrap_used, clippy::expect_used)]

mod store_common;
mod web_common;
mod web_store;

use foreman::web::data;
use foreman::web::source::{Ask, FORMAT};
use serde_json::{Map, Value, json};
use std::collections::BTreeMap;
use std::path::PathBuf;
use store_common::NOW;
use web_common::{doc, mapping_rows, repo, row_matches};
use web_store::World;

const REWRITE: &str =
    "FOREMAN_WRITE_FIXTURES=1 cargo test --locked -p foreman --test all web_fixtures_store::";
const NAME: &str = "from-store";

/// 要寫的每個檔：相對於 `web/fixtures/` 的路徑 → 內容。
fn generate(w: &World) -> BTreeMap<String, Vec<u8>> {
    let mut out = BTreeMap::new();
    let mut snapshot = data::home(&w.reader, NOW).unwrap();
    let mut panels = Map::new();
    let mut files = Map::new();
    for job in snapshot["jobs"].as_array().unwrap() {
        if job.pointer("/buttons/B10").is_none() {
            continue;
        }
        let id = job["id"].as_i64().unwrap();
        let mut reply = data::panel(&w.reader, Ask::Job(id), NOW).unwrap();
        let mut panel = reply["panel"].take();
        let mut image = |name: &str, path: PathBuf| {
            let file = format!("panels/img/{NAME}-{id}-{name}");
            let url = format!("fixtures/{file}");
            out.insert(file, std::fs::read(path).unwrap());
            url
        };
        if let Some(n) = panel.pointer("/mockup/n").and_then(Value::as_i64) {
            for i in panel["mockup"]["images"].as_array_mut().unwrap() {
                let name = i["name"].as_str().unwrap().to_string();
                let path = data::mockup_image(&w.reader, id, n, &name).unwrap();
                i["url"] = json!(image(&name, path));
            }
        }
        for f in panel["outputs"]["files"].as_array().into_iter().flatten() {
            let name = f["name"].as_str().unwrap();
            let (path, kind) = data::output(&w.reader, id, name).unwrap();
            assert_eq!(f["kind"], kind.code());
            let reply = match kind.code() {
                "image" => {
                    json!({"format": FORMAT, "ok": true, "kind": "image", "url": image(name, path)})
                }
                "text" | "table" => {
                    let text = std::fs::read_to_string(path).unwrap();
                    json!({"format": FORMAT, "ok": true, "kind": "text", "text": text, "cut": false})
                }
                other => panic!("情境裡不放 {other} 這種檔：假後端沒東西可回"),
            };
            files.insert(format!("{id}/{name}"), reply);
        }
        panels.insert(id.to_string(), panel);
    }
    // 這五欄由送出去的那一層補；這裡填固定的。`discuss` 也是，可以不給，這份就不給（路徑每台不同）。
    for (k, v) in [
        ("boot", json!(NAME)),
        ("paired", json!(true)),
        ("buttons_open", json!(true)),
        ("buttons_off_raw", Value::Null),
        ("web_version", json!(NAME)),
    ] {
        assert!(snapshot.get(k).is_none(), "{k} 已經在整包裡了");
        snapshot[k] = v;
    }
    let jobs = snapshot.as_object_mut().unwrap().remove("jobs").unwrap();
    let outer = json!({
        "format": FORMAT, "scenario": NAME,
        "about": "從真的資料檔組出來的：foreman 現在分得出的每種情況各一件；程式造的，不要手改",
        "now": NOW, "transport": "up", "replies": [],
    });
    // 一件工作一行，讀 diff 時看得出是哪一件變了。
    let open = |v: &Value| v.to_string().strip_suffix('}').unwrap().to_string();
    let lines = |items: Vec<String>| items.join(",\n");
    let home = format!(
        "{},\"snapshot\":{},\"jobs\":[\n{}\n]}}}}\n",
        open(&outer),
        open(&snapshot),
        lines(
            jobs.as_array()
                .unwrap()
                .iter()
                .map(Value::to_string)
                .collect()
        )
    );
    let keyed = |m: &Map<String, Value>| {
        let mut all: Vec<_> = m.iter().collect();
        all.sort_by_key(|(k, _)| (k.split('/').next().unwrap().parse::<i64>().unwrap(), *k));
        lines(
            all.iter()
                .map(|(k, v)| format!("{}:{v}", json!(k)))
                .collect(),
        )
    };
    // 改版報告與回報的面板：整包裡每一份都點得開。
    let side_of = |key: &str, ask: fn(i64) -> Ask, field: &str| {
        let mut m = Map::new();
        for r in snapshot[key].as_array().unwrap() {
            let id = r["id"].as_i64().unwrap();
            let mut reply = data::panel(&w.reader, ask(id), NOW).unwrap();
            m.insert(id.to_string(), reply[field].take());
        }
        Value::Object(m)
    };
    let revisions = side_of("revisions", Ask::Revision, "revision_panel");
    let reports = side_of("reports", Ask::Report, "report_panel");
    let side = json!({"format": FORMAT, "scenario": NAME, "revisions": revisions, "reports": reports, "digests": {}, "standups": {}});
    let panel = format!(
        "{},\"jobs\":{{\n{}\n}},\"files\":{{\n{}\n}}}}\n",
        open(&side),
        keyed(&panels),
        keyed(&files)
    );
    let real = w.dir.join("outputs");
    let fixed = |s: String| {
        s.replace(real.to_str().unwrap(), "/srv/foreman/outputs")
            .into_bytes()
    };
    out.insert(format!("{NAME}.json"), fixed(home));
    out.insert(format!("panels/{NAME}.json"), fixed(panel));
    out
}

#[test]
fn from_store_files_are_up_to_date() {
    let w = World::full("web-from-store");
    let fresh = generate(&w);
    let root = repo().join("web/fixtures");
    // 以前造的圖、這次沒有了的也要算：留著沒人用的檔會讓人以為還在用。
    let old: Vec<String> = std::fs::read_dir(root.join("panels/img"))
        .unwrap()
        .map(|e| e.unwrap().file_name().into_string().unwrap())
        .filter(|n| n.starts_with(&format!("{NAME}-")))
        .map(|n| format!("panels/img/{n}"))
        .filter(|n| !fresh.contains_key(n))
        .collect();
    // 只認 1：設成 0 或空字串不該默默把檔蓋掉。
    if std::env::var("FOREMAN_WRITE_FIXTURES").as_deref() == Ok("1") {
        for (file, body) in &fresh {
            std::fs::write(root.join(file), body).unwrap();
        }
        for file in &old {
            std::fs::remove_file(root.join(file)).unwrap();
        }
        println!("已重寫 {} 個檔", fresh.len());
        return;
    }
    assert!(old.is_empty(), "多了不再產生的圖：{old:?}。重產：{REWRITE}");
    for (file, body) in &fresh {
        let disk = std::fs::read(root.join(file)).unwrap_or_default();
        if &disk != body {
            let (a, b) = (
                String::from_utf8_lossy(&disk),
                String::from_utf8_lossy(body),
            );
            let line = a.lines().zip(b.lines()).take_while(|(a, b)| a == b).count() + 1;
            let show = |s: &str| {
                s.lines()
                    .nth(line - 1)
                    .unwrap_or("（沒有這一行）")
                    .chars()
                    .take(400)
                    .collect::<String>()
            };
            panic!(
                "{file} 跟網頁後端組出來的不一樣，第 {line} 行。重產：{REWRITE}\n檔裡：{}\n現在：{}",
                show(&a),
                show(&b)
            );
        }
    }
}

/// 對照表說「有」的每一種，真的資料檔都組得出五格全對的一件。
#[test]
fn every_row_the_store_can_tell_has_a_job() {
    let w = World::full("web-from-store-rows");
    let home = data::home(&w.reader, NOW).unwrap();
    let jobs = home["jobs"].as_array().unwrap();
    let rows = mapping_rows(&doc());
    let have: Vec<_> = rows.iter().filter(|r| r[6].starts_with('有')).collect();
    assert!(have.len() >= 22, "對照表只讀到 {} 列「有」", have.len());
    for row in have {
        assert!(
            jobs.iter().any(|j| row_matches(row, j)),
            "沒有一件工作對得上這一列：{row:?}"
        );
    }
}

/// 每件真的落在它該落的那一格：上一支只看「有沒有一件」，結果一樣的幾列分不出誰是誰。
#[test]
fn each_situation_lands_where_it_should() {
    let w = World::full("web-from-store-each");
    let home = data::home(&w.reader, NOW).unwrap();
    let jobs = home["jobs"].as_array().unwrap();
    // （演什麼, place, state, you.kind, you.other）；`-` 是沒有。
    #[rustfmt::skip]
    let want = [
        ("approve_plan", "this_week", "needs_you", "approve_plan", "-"),
        ("snoozed", "this_week", "snoozed", "approve_plan", "-"),
        ("snoozed_news", "this_week", "snoozed", "merge", "-"),
        ("merge", "this_week", "needs_you", "merge", "-"),
        ("merge_edited", "this_week", "needs_you", "merge", "-"),
        ("going_pr", "this_week", "working", "-", "-"),
        ("start", "this_week", "not_started", "-", "-"),
        ("mockup", "this_week", "needs_you", "mockup", "-"),
        ("first_take", "this_week", "needs_you", "first_take", "-"),
        ("confirm_direction", "this_week", "needs_you", "confirm_direction", "-"),
        ("gate_unknown", "this_week", "needs_you", "other", "gate_unknown"),
        ("failed", "this_week", "failed", "failed", "-"),
        ("broken", "this_week", "failed", "failed", "-"),
        ("send_back", "this_week", "failed", "failed", "-"),
        ("checking", "this_week", "checking", "failed", "-"),
        ("missing_fact", "this_week", "needs_you", "missing_fact", "-"),
        ("child_cancelled", "this_week", "needs_you", "child_cancelled", "-"),
        ("lead_done", "this_week", "needs_you", "all_done", "-"),
        ("lead_going", "this_week", "working", "-", "-"),
        ("cancelled_child", "dropped", "-", "-", "-"),
        ("dropped", "dropped", "-", "-", "-"),
        ("after_cancelled", "this_week", "needs_you", "other", "after_cancelled"),
        ("ai_gone", "this_week", "ai_gone", "-", "-"),
        ("unreadable", "this_week", "failed", "unreadable", "-"),
        ("bad_side", "this_week", "needs_you", "approve_plan", "-"),
        ("choose", "this_week", "needs_you", "choose", "-"),
        ("choose_held", "this_week", "needs_you", "choose", "-"),
        ("working", "this_week", "working", "-", "-"),
        ("waiting_children", "this_week", "working", "-", "-"),
        ("child", "this_week", "needs_you", "other", "gate_unknown"),
        ("waiting", "this_week", "waiting", "-", "-"),
        ("finished", "this_week", "finished", "-", "-"),
        ("not_started", "this_week", "not_started", "-", "-"),
        ("undecided", "undecided", "-", "-", "-"),
        ("merge_held", "undecided", "-", "-", "-"),
        ("later", "later", "-", "-", "-"),
        ("paused", "paused", "-", "-", "-"),
        ("waits_outside", "paused", "waiting", "-", "-"),
        ("merged", "dropped", "-", "-", "-"),
        ("risk_low", "this_week", "needs_you", "confirm_direction", "-"),
        ("risk_high", "this_week", "needs_you", "confirm_direction", "-"),
        ("merge_checking", "this_week", "needs_you", "merge", "-"),
        ("no_reject_to", "this_week", "needs_you", "confirm_direction", "-"),
        ("upgrade_on", "this_week", "needs_you", "approve_plan", "-"),
        ("upgrade_back", "this_week", "needs_you", "approve_plan", "-"),
        ("upgrade_unsure", "this_week", "needs_you", "approve_plan", "-"),
        ("upgrade_skipped", "this_week", "failed", "unreadable", "-"),
        ("merge_unpressed", "this_week", "failed", "failed", "-"),
        ("merge_outside", "this_week", "needs_you", "merge", "-"),
        ("merge_other", "this_week", "failed", "failed", "-"),
        ("wrap_up", "this_week", "waiting", "-", "-"),
        ("small_thing", "this_week", "finished", "-", "-"),
        ("merging_now", "this_week", "working", "-", "-"),
        ("handing_off", "this_week", "working", "-", "-"),
        ("handoff_stuck", "this_week", "failed", "failed", "-"),
        ("cleanup_stuck", "this_week", "failed", "failed", "-"),
        ("cleanup_unmerged", "this_week", "failed", "failed", "-"),
        ("cleanup_unmerged_bare", "this_week", "failed", "failed", "-"),
        ("cleanup_unseen", "this_week", "failed", "failed", "-"),
        ("old_stuck", "this_week", "failed", "failed", "-"),
        ("cant_tell", "this_week", "failed", "failed", "-"),
        ("working_merged", "this_week", "working", "-", "-"),
        ("paused_merged", "paused", "-", "-", "-"),
        ("halted", "this_week", "not_started", "-", "-"),
        ("through_merge", "this_week", "needs_you", "merge", "-"),
        ("confirm_start", "this_week", "needs_you", "confirm_start", "-"),
        ("over_size", "this_week", "needs_you", "scope", "-"),
        ("outside", "this_week", "needs_you", "scope", "-"),
        ("outside_paused", "paused", "-", "-", "-"),
        ("ci_files", "this_week", "needs_you", "ci_files", "-"),
        ("conclusion", "this_week", "needs_you", "conclusion", "-"),
        ("conclusion_seen", "this_week", "needs_you", "conclusion", "-"),
    ];
    // 停在先看那關的改版工作只出改版報告，不列進總表。
    let up = &w.ids["upgrade"];
    assert!(
        !jobs.iter().any(|j| j["id"] == *up),
        "改版工作 {up} 列進了總表"
    );
    let revs = home["revisions"].as_array().unwrap();
    assert_eq!(revs.iter().map(|r| &r["id"]).collect::<Vec<_>>(), [up]);
    let mut names: Vec<&str> = want.iter().map(|w| w.0).collect();
    names.push("upgrade");
    let missing: Vec<_> = w.ids.keys().filter(|k| !names.contains(k)).collect();
    assert!(missing.is_empty(), "這幾件沒寫該落在哪：{missing:?}");
    for (key, place, state, kind, other) in want {
        let job = jobs.iter().find(|j| j["id"] == w.ids[key]).unwrap();
        let at = |p: &str| job.pointer(p).and_then(Value::as_str).unwrap_or("-");
        assert_eq!(
            (
                at("/place"),
                at("/state"),
                at("/you/kind"),
                at("/you/other")
            ),
            (place, state, kind, other),
            "{key}"
        );
    }
}
