//! 從資料檔組出新首頁要的資料：一包裡看到的是同一刻、壞掉的只影響自己、每種面板該有的句子都在、
//! 檔只給得出清單上的。欄位與代號合不合格式不在這裡查：組出來的整包與面板存成情境 `from-store`，
//! 由查假資料的那兩支檢查照查（見 `web_fixtures_store.rs`）。
//!
//! 邊界：真的在暫存資料夾開資料檔（`web_store`），叫網頁後端那四支入口。
//! 保護不到：送到瀏覽器那一段（配對、開機編號、讀檔內容）；`mod.rs` 的入口把 `reader` 換個名字再直接讀
//! （掃原始碼只看字面），審查時看。
#![allow(clippy::unwrap_used, clippy::expect_used)]

mod store_common;
mod web_store;

use foreman::store::{AccountWrite, StopAccount, Usage};
use foreman::store::{Actor, DueAct, Edit, EditAct, JobId, Millis, Move, Words};
use foreman::web::data::{self, mockup_dir};
use foreman::web::source::{Ask, FileKind, Miss};
use foreman::worker::gate::{Blocked, Gate, NO_AGE_GATE_HEALTH, Why};
use foreman_core::criteria::Report;
use foreman_core::decide::Event;
use serde_json::{Value, json};
use std::collections::BTreeMap;
use std::path::Path;
use std::time::Instant;
use store_common::{NOW, new_job, readable, walk_job};
use web_store::{FLOW, World, ago};

fn home(w: &World) -> Value {
    data::home(&w.reader, NOW).unwrap()
}

fn job(home: &Value, id: JobId) -> Value {
    let jobs = home["jobs"].as_array().unwrap();
    jobs.iter().find(|j| j["id"] == id).unwrap().clone()
}

fn panel(w: &World, id: JobId) -> Value {
    let mut reply = data::panel(&w.reader, Ask::Job(id), NOW).unwrap();
    assert_eq!(reply["ok"], true);
    reply["panel"].take()
}

/// `paths` 每一格都有值（不是 null、不是空字串或空陣列）。
fn filled(v: &Value, what: &str, paths: &[&str]) {
    for p in paths {
        let got = v.pointer(p).unwrap_or(&Value::Null);
        let empty = got.is_null() || got == "" || got.as_array().is_some_and(Vec::is_empty);
        assert!(!empty, "{what} 的 {p} 是空的");
    }
}

/// 讀資料檔只准在一個快照裡：`web/data/` 底下 `reader` 後面只能接 `one_read(`。
#[test]
fn web_data_reads_only_inside_one_snapshot() {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("src/web/data");
    let mut seen = 0;
    for entry in std::fs::read_dir(dir).unwrap() {
        let path = entry.unwrap().path();
        let text: String = std::fs::read_to_string(&path)
            .unwrap()
            .lines()
            .filter(|l| !l.trim_start().starts_with("//"))
            .flat_map(str::chars)
            .filter(|c| !c.is_whitespace())
            .collect();
        for rest in text.split("reader.").skip(1) {
            assert!(
                rest.starts_with("one_read("),
                "{} 直接用 Reader 讀：改成在 one_read 的閉包裡用 Snap 讀，不然一包裡會新舊混在一起（{}…）",
                path.display(),
                rest.chars().take(30).collect::<String>()
            );
            seen += 1;
        }
        assert!(!text.contains("Reader::"), "{}", path.display());
    }
    assert!(seen >= 4, "只掃到 {seen} 處 one_read，掃的地方可能錯了");
}

#[test]
fn one_read_sees_one_moment_even_when_someone_writes() {
    let w = World::empty("web-data-moment");
    let id = w.h.open_job(walk_job("第一個標題", true)).unwrap();
    let title =
        |s: &foreman::store::snap::Snap| s.heads(&[id]).map(|mut h| h.remove(&id).unwrap().title);
    let (before, after) = w
        .reader
        .one_read(|s| {
            let before = title(s)?;
            // 寫入的那一支真的寫完一筆才往下讀。
            let edit = Edit::Title(Words::new("改過的標題").unwrap());
            let actor = Actor::Program;
            w.h.edit_job(EditAct::new(id, edit, actor)).unwrap();
            w.say(id, 1, json!({"want": "寫到一半加的"}));
            assert!(
                s.sides(&[id], NOW)?[&id].lines.is_empty(),
                "看到了後來才寫的那句"
            );
            Ok((before, title(s)?))
        })
        .unwrap();
    assert_eq!(
        (before.as_str(), after.as_str()),
        ("第一個標題", "第一個標題")
    );
    let now = w.reader.one_read(title).unwrap();
    assert_eq!(now, "改過的標題", "出了閉包要看得到新的");
}

#[test]
fn a_broken_job_or_side_piece_does_not_spoil_the_rest() {
    let w = World::full("web-data-broken");
    let h = home(&w);
    // 停在先看那關的改版工作只出改版報告，其他每件都在總表。
    assert_eq!(
        h["jobs"].as_array().unwrap().len() + h["revisions"].as_array().unwrap().len(),
        w.reader.jobs().unwrap().len()
    );

    let bad = job(&h, w.ids["unreadable"]);
    let raw = bad
        .pointer("/you/detail/raw")
        .and_then(Value::as_str)
        .unwrap();
    assert!(raw.contains("讀不回來"), "{raw}");
    assert_eq!(bad["title"], "通知信改版");

    // 附帶資料壞了：壞的那格空著，同一件其他格與按鈕照常，頁頂寫哪一件的哪一格。
    let id = w.ids["bad_side"];
    let (j, p) = (job(&h, id), panel(&w, id));
    assert_eq!(j["state"], "needs_you");
    assert_eq!(j["buttons"]["B10"]["can"], true);
    assert_eq!(
        (&p["summary"]["how"], &p["mockup"]),
        (&Value::Null, &Value::Null)
    );
    filled(&p, "附帶資料壞了那件", &["/summary/want"]);
    let health: Vec<&str> = h["health"]
        .as_array()
        .unwrap()
        .iter()
        .map(|x| x["raw"].as_str().unwrap())
        .collect();
    for what in ["怎麼做", "示意圖"] {
        let n = health
            .iter()
            .filter(|r| r.contains(&format!("工作 {id} 的「{what}」")))
            .count();
        assert_eq!(n, 1, "{what}：{health:?}");
    }
    assert_eq!(health.len(), 3, "多了別的提醒：{health:?}");
}

/// 其他幾種附帶資料各弄壞一次：都不讓整包失敗、都有提醒。
#[test]
fn every_kind_of_side_piece_can_break() {
    let w = World::full("web-data-side");
    let (choose, merge) = (w.ids["choose"], w.ids["merge"]);
    for (id, what, sql) in [
        (
            choose,
            "題目的選項",
            "UPDATE questions SET options = '[{\"key\":1}]' WHERE id = 1",
        ),
        (
            choose,
            "題目的選項",
            "UPDATE questions SET default_answer = 'none' WHERE id = 2",
        ),
        (merge, "檢查結果", "UPDATE checks SET flaky = '{}'"),
        (
            merge,
            "完成條件逐條結果",
            "UPDATE runs SET returned = json_set(returned, '$.judged.version', 'x') WHERE json_type(returned, '$.judged') IS NOT NULL",
        ),
        (
            merge,
            "改了什麼",
            "UPDATE lines SET value = '[]' WHERE name = 'changes'",
        ),
    ] {
        let count = |h: &Value| {
            let key = format!("工作 {id} 的「{what}」");
            h["health"]
                .as_array()
                .unwrap()
                .iter()
                .filter(|x| x["raw"].as_str().unwrap().contains(&key))
                .count()
        };
        let before = count(&home(&w));
        w.exec(sql, []);
        assert_eq!(count(&home(&w)), before + 1, "{what}：{sql}");
    }
    for odd in ["null", "5"] {
        w.exec("UPDATE runs SET returned = json_set(returned, '$.judged', json(?1)) WHERE json_type(returned, '$.judged') IS NOT NULL", [odd]);
        home(&w);
    }
    w.exec("UPDATE runs SET returned = json_set(returned, '$.judged', json('{\"version\":1}')) WHERE json_type(returned, '$.judged') IS NOT NULL", []);
    let q = job(&home(&w), choose)["you"]["detail"]["questions"].clone();
    assert_eq!((&q[0]["options"], &q[0]["due"]), (&json!([]), &Value::Null));
    assert_eq!(q[0]["text"], "匯出成哪一種？", "題目照樣看得到");
    let p = panel(&w, merge);
    assert_eq!(
        (&p["tests"], &p["summary"]["changes"]),
        (&Value::Null, &Value::Null)
    );
    assert_eq!(p["criteria"]["items"][0]["verdict"], Value::Null);
    assert_eq!(p["criteria"]["version"], 1);
}

/// 被擋下的動作：沒有是 null；有就給原始值。AI 寫的字照原字給（不轉義，畫面只當文字放），
/// 只有控制字元與改變文字方向的字換成空白。
#[test]
fn panel_denied_gives_raw_values_and_keeps_the_words() {
    let w = World::full("web-data-denied");
    let id = w.ids["merge"];
    assert_eq!(panel(&w, id)["denied"], Value::Null);
    // 一筆是 `[tool, what, layer, by, rule, why]`。
    let put = |n: i64, d: [Value; 6]| {
        let [tool, what, layer, by, rule, why] = d;
        let row = json!({
            "job_id": id, "run": 1, "n": n, "at": ago(n), "tool": tool, "what": what,
            "layer": layer, "by": by, "rule": rule, "why": why,
        });
        w.put("denials", row);
    };
    let img = "echo '<img src=x onerror=alert(1)>' && a &amp; b";
    let said = json!(["Bash", img, "claude_code", "auto_mode", "r1", "有 <script>"]);
    put(1, serde_json::from_value(said).unwrap());
    // 七欄裡的六欄字都帶換行、Esc 或方向字元；清完是空的 `by`、`rule` 給 null。
    let hidden = json!([
        "Ba\nsh",
        "a\nb\u{1b}[2J\u{202e}c",
        "claude_code\n",
        " ",
        "\u{202e}",
        "會\u{202e}改\n到"
    ]);
    put(2, serde_json::from_value(hidden).unwrap());
    assert_eq!(
        panel(&w, id)["denied"],
        json!({"total": 2, "recent": [
            {"at": ago(2), "tool": "Ba sh", "what": "a b [2J c", "layer": "claude_code",
             "by": null, "rule": null, "why": "會 改 到"},
            {"at": ago(1), "tool": "Bash", "what": img, "layer": "claude_code",
             "by": "auto_mode", "rule": "r1", "why": "有 <script>"},
        ]})
    );
    for n in 3..=7 {
        let plain = json!(["Bash", "x", "list", null, null, null]);
        put(n, serde_json::from_value(plain).unwrap());
    }
    let d = panel(&w, id)["denied"].clone();
    assert_eq!(
        (&d["total"], d["recent"].as_array().unwrap().len()),
        (&json!(7), 5)
    );
}

/// 另一個 AI 看有沒有卡住：正在做的那件給這次執行最近一次的結果；停下、按重試換了執行、只有不用看了的、沒看過的都是 null。
/// 查的 AI 寫的字每行洗掉控制字元與改方向的字，換行照留、空行拿掉。拿掉只在正在做時讀那道、只讀現在那次執行那道都紅。
#[test]
fn panel_stall_is_only_the_run_going_now() {
    use foreman::store::stall::{Key, Ring, StallWrite, State};
    let w = World::full("web-data-stall");
    assert_eq!(panel(&w, w.ids["merge"])["stall"], Value::Null, "沒在做");
    let id = w.ids["working"];
    assert_eq!(
        panel(&w, id)["stall"],
        json!({
            "state": "seen", "ring": "quiet", "mark": ago(35), "look": "fine",
            "found": "它在一個一個讀分享頁的樣板，\n每個檔都很大，讀得慢但有在往前。", "advice": "不用動它。", "why": null, "detail": null,
            "at": ago(20), "ended_at": ago(17), "due_at": null, "looked": 1, "capped": false,
        })
    );
    // 停下：那次執行的結果不再掛著。
    let run = w.run(id);
    w.at(10);
    let reason = "沒做完".to_string();
    w.event(id, Event::Broken { run, reason }, Actor::Program);
    assert_eq!(panel(&w, id)["stall"], Value::Null, "停下後還掛著");
    // 按重試換了執行：舊的那次不算。
    w.event(id, Event::Retry { run: w.run(id) }, Actor::Program);
    let now_run = w.run(id);
    assert_ne!(now_run, run);
    assert_eq!(panel(&w, id)["stall"], Value::Null, "換了執行還掛著舊的");
    let key = |mark| Key {
        job: id,
        run: now_run,
        ring: Ring::Quiet,
        mark,
    };
    let set = |key, state, found: Option<&str>, why: Option<&str>| StallWrite::Set {
        key,
        state,
        look: None,
        found: found.map(str::to_string),
        advice: None,
        why: why.map(str::to_string),
        no_fault: false,
        now: ago(1),
    };
    // 只有不用看了的：不畫。
    assert!(
        w.h.stall(StallWrite::Queue {
            detail: None,
            key: key(ago(9)),
            now: ago(8)
        })
        .unwrap()
    );
    assert!(
        w.h.stall(set(key(ago(9)), State::Skipped, None, None))
            .unwrap()
    );
    assert_eq!(panel(&w, id)["stall"], Value::Null, "只有不用看了的也畫了");
    // 沒看成：字帶換行、Esc、方向字元。
    assert!(
        w.h.stall(StallWrite::Queue {
            detail: None,
            key: key(ago(7)),
            now: ago(6)
        })
        .unwrap()
    );
    assert!(
        w.h.stall(set(key(ago(7)), State::Running, None, None))
            .unwrap()
    );
    let found = Some("在等\u{1b}[2J鎖\n\n\u{202e}第二行 ");
    assert!(
        w.h.stall(set(
            key(ago(7)),
            State::GaveUp,
            found,
            Some("看超過 20 分鐘")
        ))
        .unwrap()
    );
    let s = panel(&w, id)["stall"].clone();
    assert_eq!(
        (
            &s["state"],
            &s["found"],
            &s["why"],
            &s["looked"],
            &s["ended_at"]
        ),
        (
            &json!("not_seen"),
            &json!("在等 [2J鎖\n第二行"),
            &json!("看超過 20 分鐘"),
            &json!(0),
            &json!(ago(1))
        )
    );
    // 一直重複同一動作那種：帶響的細節，動作與回來的開頭是做事的 AI 的，一樣每行洗過。
    let repeat = Key {
        ring: Ring::Repeat,
        ..key(ago(5))
    };
    let detail = "同一個動作出現了 6 次\n動作：Bash make\u{1b}[2J".to_string();
    let queued = w.h.stall(StallWrite::Queue {
        detail: Some(detail),
        key: repeat,
        now: ago(5),
    });
    assert!(queued.unwrap());
    let s = panel(&w, id)["stall"].clone();
    assert_eq!(
        (&s["state"], &s["ring"], &s["detail"]),
        (
            &json!("waiting"),
            &json!("repeat"),
            &json!("同一個動作出現了 6 次\n動作：Bash make [2J")
        )
    );
}

/// 同一次執行看過好幾次：給響得最晚那一列、數看完幾次；滿 3 次又響那列不搶「最近一次」，只把 `capped` 打開。
/// 拿掉挑最晚（改挑最早）、`capped` 恆 false 都紅。
#[test]
fn panel_stall_takes_the_latest_and_counts_looks() {
    use foreman::store::stall::{Key, Ring, StallWrite, State};
    let w = World::full("web-data-stall-many");
    let id = w.ids["working"];
    let run = w.run(id);
    let key = |mark| Key {
        job: id,
        run,
        ring: Ring::Quiet,
        mark,
    };
    let queue = |mark, now| {
        let queued = w.h.stall(StallWrite::Queue {
            detail: None,
            key: key(mark),
            now,
        });
        assert!(queued.unwrap());
    };
    let done = |mark, now| {
        for state in [State::Running, State::Done] {
            let set = w.h.stall(StallWrite::Set {
                key: key(mark),
                state,
                look: None,
                found: None,
                advice: None,
                why: None,
                no_fault: false,
                now,
            });
            assert!(set.unwrap());
        }
    };
    let brief = |s: &Value| {
        (
            s["state"].clone(),
            s["at"].clone(),
            s["looked"].clone(),
            s["capped"].clone(),
        )
    };
    // 劇本裡這次執行已經看完一次（ago(20) 響）；再響一次、還沒派出去：最近一次是新響的那列。
    queue(ago(16), ago(15));
    assert_eq!(
        brief(&panel(&w, id)["stall"]),
        (json!("waiting"), json!(ago(15)), json!(1), json!(false))
    );
    // 再看完兩次：滿 3 次，還沒有滿了那列。
    done(ago(16), ago(14));
    queue(ago(13), ago(12));
    done(ago(13), ago(11));
    assert_eq!(
        brief(&panel(&w, id)["stall"]),
        (json!("seen"), json!(ago(12)), json!(3), json!(false))
    );
    // 又響：記成滿了不派。最近一次還是看完的那列，另說滿了。
    queue(ago(10), ago(9));
    assert_eq!(
        brief(&panel(&w, id)["stall"]),
        (json!("seen"), json!(ago(12)), json!(3), json!(true))
    );
}

/// 面板的 `tests` 帶出全套沒有、改了腳本沒有、這一格的結論；停下而且有不穩的，結論是 stopped；不穩同名（挑一部分與全套兩輪都不穩）只列一次。
/// 「上一次跳過幾個」只跟上一次全套的比：中間只挑一部分那次跳過再多也不算。
#[test]
fn panel_tests_carry_full_script_changed_and_outcome() {
    let w = World::full("web-data-tests");
    let merge = w.ids["merge"];
    let t = panel(&w, merge)["tests"].clone();
    assert_eq!(
        (&t["full"], &t["script_changed"], &t["outcome"]),
        (&json!(true), &json!(false), &json!("passed"))
    );
    let add = |skipped: &str, full: i64, outcome: &str| {
        w.exec(
            "INSERT INTO checks (job_id, run, place, total, red, skipped, flaky, at, head, full, script_changed, outcome)
             SELECT ?1, max(run) + 1, 'local', 214, '[]', ?2, '[\"home::scroll_twice\",\"home::scroll_twice\"]', ?3, 'def456', ?4, 1, ?5
             FROM checks WHERE job_id = ?1",
            rusqlite::params![merge, skipped, ago(10), full, outcome],
        );
    };
    add(r#"["a","b","c"]"#, 0, "stopped");
    let t = panel(&w, merge)["tests"].clone();
    assert_eq!(
        (&t["full"], &t["script_changed"], &t["outcome"], &t["flaky"]),
        (
            &json!(false),
            &json!(true),
            &json!("stopped"),
            &json!(["home::scroll_twice"])
        )
    );
    assert_eq!(t["skipped_before"], 1, "上一次全套跳過 1 個");
    add(r#"["a","b"]"#, 1, "passed");
    let t = panel(&w, merge)["tests"].clone();
    assert_eq!(
        t["skipped_before"], 1,
        "只挑一部分那次跳過 3 個不算，比的是再前一次全套的 1 個"
    );
    // 腳本沒交出結果的那次（共 0 個、跳過 0 個）也不拿來比。
    add("[]", 1, "failed");
    w.exec(
        "UPDATE checks SET total = 0 WHERE job_id = ?1 AND run = (SELECT max(run) FROM checks WHERE job_id = ?1)",
        [merge],
    );
    add(r#"["a","b"]"#, 1, "passed");
    let t = panel(&w, merge)["tests"].clone();
    assert_eq!(t["skipped_before"], 2, "比的是再前一次全套的 2 個");
}

/// 面板的 `tests.left`：最近一次檢查留給 GitHub 的關名（合併卡與「測試」那列靠它換句）；舊資料、空的都給空陣列
/// （資料檔擋掉不是 JSON 的字，讀不懂那條路走不到）。
#[test]
fn panel_tests_carry_the_names_left_to_github() {
    let w = World::full("web-data-tests-left");
    let merge = w.ids["merge"];
    assert_eq!(
        panel(&w, merge)["tests"]["left"],
        json!([]),
        "舊資料沒有這欄"
    );
    let set = |raw: &str| {
        w.exec(
            "UPDATE checks SET left_to = ?2 WHERE job_id = ?1 AND run = (SELECT max(run) FROM checks WHERE job_id = ?1)",
            rusqlite::params![merge, raw],
        );
        panel(&w, merge)["tests"]["left"].clone()
    };
    assert_eq!(set(r#"["test","rust (1)"]"#), json!(["test", "rust (1)"]));
    assert_eq!(set("[]"), json!([]));
}

#[test]
fn each_panel_has_the_sentences_it_needs() {
    let w = World::full("web-data-panels");
    let h = home(&w);
    let both = |key: &str| {
        let id = w.ids[key];
        json!({"job": job(&h, id), "panel": panel(&w, id)})
    };
    // 各要哪幾句照 `web/js/views.js` 的 summaryBody 那幾類。
    let plan = both("approve_plan");
    filled(
        &plan,
        "核准計畫",
        &[
            "/job/you/asks",
            "/panel/summary/want",
            "/panel/summary/how",
            "/panel/summary/not_doing",
            "/panel/summary/review_note",
            "/panel/summary/outcome",
            "/panel/summary/did",
            "/panel/plan/text",
            "/panel/review/text",
            "/panel/criteria/items",
        ],
    );
    assert_eq!(
        plan["panel"]["criteria"]["version"], 0,
        "還沒核准的草稿是第 0 版"
    );
    assert_eq!(
        plan["panel"]["risk"],
        json!({"value": "low", "why": "只加一個指令，不動既有的", "first": "low", "plan_shown": true, "will_stop": null, "by_you": false})
    );
    let merge = both("merge");
    filled(
        &merge,
        "合併",
        &[
            "/job/you/asks",
            "/job/intended",
            "/job/delivered",
            "/job/pr/url",
            "/panel/summary/changes",
            "/panel/facts/review/times",
            "/panel/criteria/items/1/evidence",
            "/panel/tests/skipped",
        ],
    );
    assert_eq!(merge["panel"]["tests"]["skipped_before"], 0);
    assert_eq!(merge["panel"]["criteria"]["items"][0]["verdict"], "met");
    assert_eq!(
        merge["job"]["grants"],
        json!({"plan": true, "merge": null, "children_plan": null, "children_merge": null})
    );
    filled(
        &both("missing_fact"),
        "補資料",
        &[
            "/job/you/asks",
            "/job/you/detail/fact",
            "/job/you/detail/type",
        ],
    );
    let failed = both("failed");
    filled(
        &failed,
        "失敗",
        &[
            "/job/you/asks",
            "/job/you/detail/raw",
            "/job/you/detail/pr_draft",
        ],
    );
    assert_eq!(failed["job"]["you"]["detail"]["how"], "not_passed");
    assert_eq!(
        failed["panel"]["criteria"]["items"][0]["verdict"],
        "not_met"
    );
    let kids = both("child_cancelled");
    let gone = w.ids["cancelled_child"];
    assert_eq!(
        kids["panel"]["summary"]["cancelled"],
        json!([{"id": gone, "title": "會員等級的徽章", "at": ago(120), "by": "you", "reason": "先不要，等會員系統上線再說"}])
    );
    assert_eq!(
        kids["panel"]["summary"]["others"],
        json!({"done": 2, "total": 2})
    );
    let merged = job(&h, w.ids["finished"])["merged_in"].clone();
    assert_eq!(
        merged[0]["original"],
        "搜尋條件不見了：每次回來都要重選分類"
    );
}

/// 條件改過之後，照舊版判的不能寫在新版的條件旁邊（條數一樣也不行）。
#[test]
fn verdicts_for_an_older_version_are_dropped() {
    let w = World::full("web-data-criteria");
    let id = w.ids["merge"];
    let items = vec!["第一屏在 1 秒內出現".to_string(), "圖會補上".to_string()];
    let why = "再快一點".to_string();
    let seen = job(&home(&w), id)["version"].as_i64().unwrap();
    w.event(id, Event::SetCriteria { items, why }, Actor::Web { seen });
    let c = panel(&w, id)["criteria"].clone();
    assert_eq!(c["version"], 2);
    let first = json!({"text": "第一屏在 1 秒內出現", "verdict": null, "evidence": null});
    assert_eq!(c["items"][0], first);
}

/// 改完的畫面：現在這一版改到畫面才給，跟示意圖各給各的；後來改成不碰畫面的，先前拍的圖留著也不給。
#[test]
fn shots_show_only_while_the_work_touches_the_screen() {
    let w = World::full("web-data-shots");
    let id = w.ids["merge"];
    let ui = |yes: &str| {
        let sql = "UPDATE jobs SET state = json_set(state, '$.facts.ui_changed', json(?2)), version = version + 1 WHERE id = ?1";
        w.exec(sql, rusqlite::params![id, yes]);
    };
    ui("true");
    assert_eq!(panel(&w, id)["shots"], Value::Null, "還沒拍過");
    w.mockup(id, 3, ["phone-list.png", "desktop-list.png"]);
    w.exec(
        "UPDATE mockups SET kind = 'shots' WHERE job_id = ?1 AND n = 3",
        [id],
    );
    let p = panel(&w, id);
    assert_eq!(p["shots"]["n"], 3);
    let first = json!({
        "name": "phone-list.png", "w": 240, "h": 400,
        "url": format!("api/file?job={id}&mockup=3&name=phone-list.png&raw=1"),
    });
    assert_eq!(p["shots"]["images"][0], first);
    assert_eq!(p["mockup"]["n"], 2, "截圖不算新一版示意圖");
    assert!(data::mockup_image(&w.reader, id, 3, "phone-list.png").is_ok());
    ui("false");
    let p = panel(&w, id);
    assert_eq!(p["shots"], Value::Null, "舊圖不是現在這一版");
    assert_eq!(p["mockup"]["n"], 2);
}

/// 示意圖給最新那版；網址照約定、檔名編碼過；圖只收那一版列的。
#[test]
fn mockups_show_the_latest_version_only() {
    let w = World::full("web-data-mockups");
    let id = w.ids["merge"];
    let m = panel(&w, id)["mockup"].clone();
    assert_eq!(m["n"], 2);
    let names: Vec<&str> = m["images"]
        .as_array()
        .unwrap()
        .iter()
        .map(|i| i["name"].as_str().unwrap())
        .collect();
    assert_eq!(names, ["phone-v2.png", "desktop-v2.png"]);

    w.mockup(id, 3, ["手機 A&B#1.png", "desktop-v3.png"]);
    let m = panel(&w, id)["mockup"].clone();
    assert_eq!(
        m["images"][0]["url"],
        format!("api/file?job={id}&mockup=3&name=%E6%89%8B%E6%A9%9F%20A%26B%231.png&raw=1")
    );
    let image = |n, name: &str| data::mockup_image(&w.reader, id, n, name);
    let path = image(3, "手機 A&B#1.png").unwrap();
    assert_eq!(
        path,
        mockup_dir(w.dir.join(format!("outputs/{id}")).to_str().unwrap(), 3).join("手機 A&B#1.png")
    );
    assert!(path.is_file());
    // 在資料夾裡、但那一版沒列的不給；別版的、沒有的版本也不給。
    w.file(id, "mockups/3/extra.png", b"x");
    for (n, name) in [
        (3, "extra.png"),
        (3, "phone-v2.png"),
        (9, "phone-v2.png"),
        (3, "../2/phone-v2.png"),
        (3, ""),
    ] {
        assert!(
            matches!(image(n, name), Err(Miss::NotFound(_))),
            "第 {n} 版的「{name}」給出去了"
        );
    }
}

#[test]
fn only_files_on_the_output_list_can_be_opened() {
    let w = World::full("web-data-files");
    let id = w.ids["merge"];
    let dir = w.output_dir(id);
    w.file(id, "引號.csv", b"a,b\n\"x\"\"\ny\",1\n2;\"p\nq\"\n");
    w.file(id, "頭.csv", "\u{feff}\"a\nb\",c\n1\t\"2\n\"\n".as_bytes());
    w.file(id, "大表.TSV", b"a\tb\n1\t27\"\n\n3\t\"4\n\"\"5\"\n6\t7");
    std::os::unix::fs::symlink(w.db.clone(), dir.join("link.txt")).unwrap();
    w.file(w.ids["mockup"], "other.txt", "別件的".as_bytes());
    std::fs::write(dir.join("打包.zip"), b"PK").unwrap();

    let files = panel(&w, id)["outputs"]["files"].clone();
    let got: Vec<(&str, &str, &Value)> = files
        .as_array()
        .unwrap()
        .iter()
        .map(|f| {
            (
                f["name"].as_str().unwrap(),
                f["kind"].as_str().unwrap(),
                &f["rows"],
            )
        })
        .collect();
    let null = &Value::Null;
    assert_eq!(
        got,
        [
            ("README.md", "text", null),
            ("before-after.png", "image", null),
            ("大表.TSV", "table", &json!(3)),
            ("引號.csv", "table", &json!(2)),
            ("打包.zip", "other", null),
            ("載入時間.csv", "table", &json!(2)),
            ("頭.csv", "table", &json!(1)),
        ],
        "資料夾（mockups）與符號連結不列"
    );
    let open = |name: &str| data::output(&w.reader, id, name);
    assert_eq!(
        open("載入時間.csv"),
        Ok((dir.join("載入時間.csv"), FileKind::Table))
    );
    for name in [
        "a/b",
        "..",
        "../foreman.db",
        "a\\b",
        "",
        ".",
        "mockups",
        "mockups/2/phone-v2.png",
        "link.txt",
        "other.txt",
        "沒有這個.md",
    ] {
        assert!(
            matches!(open(name), Err(Miss::NotFound(_))),
            "「{name}」給出去了"
        );
    }
    let none = w.ids["later"];
    assert!(matches!(
        data::output(&w.reader, none, "README.md"),
        Err(Miss::NotFound(_))
    ));
}

#[test]
fn what_is_not_wired_yet_stays_out() {
    let w = World::full("web-data-not-wired");
    let h = home(&w);
    for k in [
        "week",
        "standup",
        "checks",
        "digest",
        "quizzes",
        "courses",
        "standups_past",
    ] {
        assert!(h.get(k).is_none(), "{k} 還沒接上，要整欄不給");
    }
    // 回報接上了（第 4 關只有改版做完的系統通知）：沒有所屬工作，看過的不再有按鈕；沒有就是空陣列，不是整欄不給。
    let reports = h["reports"].as_array().unwrap();
    assert_eq!(reports.len(), 2);
    for r in reports {
        assert_eq!(r["job"], Value::Null);
        assert_eq!(r["seen"] == true, r["buttons"].get("B27").is_none(), "{r}");
    }
    let e = World::empty("web-data-no-reports");
    assert_eq!(home(&e)["reports"], serde_json::json!([]));
    // 記下的事接上了：沒有就是空陣列，頁面層有〔記下〕。
    for k in ["notes", "notes_dropped"] {
        assert_eq!(home(&e)[k], serde_json::json!([]), "{k}");
    }
    assert_eq!(home(&e)["buttons"]["B01"]["can"], true);
    // 每件的按鈕由按鈕處理表算（逐顆按的在 tests/web_press_table.rs）；這裡只守格式說明規定一定要畫的：
    // 做不下去的有〔放棄〕或〔跳過〕；讀不出來的沒有〔看摘要〕〔⋯〕。
    for j in h["jobs"].as_array().unwrap() {
        let buttons = j["buttons"].as_object().unwrap();
        let kind = j["you"]["kind"].as_str().unwrap_or("-");
        let has = |b: &str| buttons.contains_key(b);
        // 做不下去的一定有一顆收得掉：〔放棄〕或〔跳過〕，不會兩顆都有。
        let stuck = matches!(
            kind,
            "unreadable" | "failed" | "scope" | "ci_files" | "child_cancelled" | "all_done"
        ) || j["you"]["other"].is_string();
        assert!(!stuck || has("B23") != has("B82"), "工作 {}", j["id"]);
        // 可以退回去改的三關、還沒決定去處的、停在收尾的、PR 已經合掉的合併卡，沒有這顆〔放棄〕。
        let never = matches!(kind, "approve_plan" | "confirm_direction" | "mockup")
            || j["place"] == "undecided"
            || j["waits_for"]["leftovers"].is_number()
            || j["waits_for"]["settled"].is_object()
            || kind == "merge" && j["pr"]["state"] == "merged";
        assert!(!never || !has("B23"), "工作 {}", j["id"]);
        // 〔看摘要〕〔⋯〕只在畫面上動，讀得出來的都有、讀不出來的都沒有（〔⋯〕裡的〔對話〕要開面板）。
        for b in ["B10", "B36"] {
            assert_eq!(
                buttons.contains_key(b),
                j["you"]["kind"] != "unreadable",
                "工作 {} 的 {b}",
                j["id"]
            );
        }
    }
    // 改版報告與回報點得開；不是改版工作的編號、沒有的回報找不到。
    for ask in [Ask::Revision(w.ids["upgrade"]), Ask::Report(1)] {
        let got = data::panel(&w.reader, ask.clone(), NOW);
        assert!(got.is_ok(), "{ask:?}：{got:?}");
    }
    for ask in [
        Ask::Revision(w.ids["approve_plan"]),
        Ask::Report(9_999),
        Ask::Digest("2026-12-09".to_string()),
        Ask::Standup(1),
        Ask::Job(9_999),
    ] {
        let got = data::panel(&w.reader, ask.clone(), NOW);
        assert!(matches!(got, Err(Miss::NotFound(_))), "{ask:?}：{got:?}");
    }
    let bad = data::panel(&w.reader, Ask::Job(w.ids["unreadable"]), NOW);
    assert!(matches!(bad, Err(Miss::Server(_))), "{bad:?}");
}

/// 「它在問什麼」只給這一次停下的：你回應過的、失敗時不是沒過那次寫的，都不給。
#[test]
fn asks_from_an_earlier_stop_are_not_shown() {
    let w = World::full("web-data-asks");
    let id = w.ids["approve_plan"];
    let asks = || job(&home(&w), id)["you"]["asks"].clone();
    assert!(asks().is_string());
    w.at(20);
    w.approve(id);
    w.at(10);
    let run = w.run(id);
    let reason = "沒做完".to_string();
    w.event(id, Event::Broken { run, reason }, Actor::Program);
    assert_eq!(asks(), Value::Null, "計畫那時問的話出現在失敗上");
    // 那次執行自己有寫就給。
    w.say(id, run, json!({"asks": "少一個權限，要給嗎？"}));
    assert_eq!(asks(), "少一個權限，要給嗎？");

    // 停在核准計畫：計畫之後接一格 AI 審計畫、沒再問，問的還是計畫那句。
    let id = w.ids["bad_side"];
    let asks = |w: &World| job(&home(w), id)["you"]["asks"].clone();
    w.say(id, 2, json!({"did": "審過計畫，沒有問題"}));
    assert!(asks(&w).is_string());
    // 跳過的是 AI 格照樣算；跳過的是關卡（沒問你就往下走了），前面問的就不算。
    // 真的跳過跟交件寫在同一次寫入，時間跟問句一樣。
    let skip = |step: usize| {
        let note = json!({"kind": "skipped", "step": step, "why": {"kind": "no_children"}});
        w.put("history", json!({"job_id": id, "seq": 90 + step, "at": ago(130), "version": 1, "actor": "program", "note": note.to_string()}));
    };
    skip(0);
    assert!(asks(&w).is_string());
    // 手改成字串或負數的格子、執行編號，不當成哪一格、哪次執行：整包照常組得出來，問的照給。
    for (seq, step) in [(80, json!("x")), (81, json!(-1))] {
        let note = json!({"kind": "skipped", "step": step, "why": {"kind": "no_children"}});
        w.put("history", json!({"job_id": id, "seq": seq, "at": ago(1), "version": 1, "actor": "program", "note": note.to_string()}));
    }
    let note = json!({"kind": "entered", "step": 0, "run": "x", "entry": 1});
    w.put("history", json!({"job_id": id, "seq": 82, "at": ago(1), "version": 1, "actor": "program", "note": note.to_string()}));
    assert!(asks(&w).is_string());
    skip(1);
    assert_eq!(asks(&w), Value::Null);
    // 跳過之後才開始的執行再問，問的是現在這關。
    let entered = json!({"kind": "entered", "step": 0, "run": 5, "entry": 2}).to_string();
    w.put("history", json!({"job_id": id, "seq": 95, "at": ago(130), "version": 1, "actor": "program", "note": entered}));
    w.say(id, 5, json!({"asks": "改過了，要核准嗎？"}));
    assert_eq!(asks(&w), "改過了，要核准嗎？");
    // 你回應過之後才停下、這次沒寫，前面問的也不算。
    let id = w.ids["mockup"];
    let approved = json!({"kind": "approved", "step": 1}).to_string();
    w.put("history", json!({"job_id": id, "seq": 99, "at": ago(1), "version": 1, "actor": "web", "note": approved}));
    assert_eq!(job(&home(&w), id)["you"]["asks"], Value::Null);
    // 選一個：只認這次執行寫的。
    let id = w.ids["choose"];
    w.exec(
        "UPDATE lines SET run = 0 WHERE job_id = ?1 AND name = 'asks'",
        [id],
    );
    assert_eq!(job(&home(&w), id)["you"]["asks"], Value::Null);

    // 四種回應都算回應過。
    let id = w.ids["merge"];
    for kind in ["approved", "rejected", "retried", "fact_given"] {
        w.exec("DELETE FROM history WHERE job_id = ?1 AND seq > 2", [id]);
        w.put("history", json!({"job_id": id, "seq": 3, "at": ago(1), "version": 1, "actor": "web", "note": json!({"kind": kind}).to_string()}));
        let side = w.reader.one_read(|s| s.sides(&[id], NOW)).unwrap();
        assert_eq!(side[&id].answered_at, Some(ago(1)), "{kind}");
    }
    let w = World::full("web-data-asks-gate");

    // 走過一關、停在下一關，中間的 AI 沒寫：上一關問的不給。
    let id = w.ids["merge"];
    w.exec(
        "DELETE FROM lines WHERE job_id = ?1 AND name = 'asks' AND run > 1",
        [id],
    );
    let j = job(&home(&w), id);
    assert_eq!(
        (&j["you"]["kind"], &j["you"]["asks"]),
        (&json!("merge"), &Value::Null)
    );
}

/// 還沒查過黑話、或查了沒過的那份（短句、整份文字都一樣），網頁資料裡查不到，照舊給上一份過的。
#[test]
fn words_not_checked_or_failed_are_not_shown() {
    let w = World::full("web-data-words");
    let id = w.ids["approve_plan"];
    let now = |w: &World| {
        let you = job(&home(w), id)["you"]["asks"].clone();
        (you, panel(w, id)["plan"]["text"].clone())
    };
    let before = now(&w);
    assert!(before.0.is_string() && before.1.is_string(), "{before:?}");
    let put = |run: i64, words: &str, says: &str| {
        let value = json!(says).to_string();
        w.put("lines", json!({"job_id": id, "run": run, "name": "asks", "value": value, "at": ago(1), "words": words}));
        let sha = format!("{:0>64}", format!("{id}{run}"));
        w.put("texts", json!({
            "job_id": id, "run": run, "kind": "plan", "step": "plan", "entry": 1, "body": says, "sha": sha,
            "at": ago(1), "words": words,
        }));
    };
    put(7, "waiting", "還沒查過的");
    put(8, "failed", "查了沒過的");
    assert_eq!(now(&w), before);
    // 查過的那份就給：擋的是沒過，不是比較新。
    put(9, "passed", "查過的");
    assert_eq!(now(&w), (json!("查過的"), json!("查過的")));
}

#[test]
fn a_snooze_ends_by_time_or_by_news() {
    let w = World::full("web-data-snooze");
    let id = w.ids["merge"];
    let changed = job(&home(&w), id)["changed_at"].as_i64().unwrap();
    let set = |until: Option<Millis>, pressed: Millis| {
        w.sql
            .execute(
                "INSERT OR REPLACE INTO snoozes (job_id, until, on_news, pressed_at) VALUES (?1, ?2, ?3, ?4)",
                rusqlite::params![id, until, until.is_none(), pressed],
            )
            .unwrap();
        let j = job(&home(&w), id);
        (j["state"].clone(), j["snooze"].is_null())
    };
    assert_eq!(set(Some(NOW + 1), changed), (json!("snoozed"), false));
    assert_eq!(
        set(Some(NOW), changed),
        (json!("needs_you"), true),
        "時間到了"
    );
    assert_eq!(
        set(None, changed),
        (json!("snoozed"), false),
        "按了之後沒變過"
    );
    assert_eq!(
        set(None, changed - 1),
        (json!("needs_you"), true),
        "按了之後有變"
    );
}

#[test]
fn text_written_by_ai_is_passed_through_untouched() {
    let w = World::full("web-data-raw");
    let id = w.ids["merge"];
    let evil = "<script>alert(1)</script> & \"引號\"";
    w.exec(
        "UPDATE lines SET value = ?1 WHERE name = 'delivered' AND job_id = ?2",
        rusqlite::params![json!(evil).to_string(), id],
    );
    assert_eq!(job(&home(&w), id)["delivered"], evil);
}

/// 「取哪一列、算不算數」的規則，一條弄出一種情況、看那一格變成什麼。
#[test]
fn each_picking_rule_holds() {
    let w = World::full("web-data-rules");
    let id = |key: &str| w.ids[key];
    let at = |key: &str, p: &str| {
        let (j, d) = (job(&home(&w), id(key)), panel(&w, id(key)));
        json!({"job": j, "panel": d}).pointer(p).unwrap().clone()
    };
    let last: i64 = {
        let sql = "SELECT max(run) FROM checks WHERE job_id = ?1";
        w.sql.query_row(sql, [id("merge")], |r| r.get(0)).unwrap()
    };
    let check = |run: i64, place: &str, total: i64, skipped: &str, at: Millis| {
        w.put("checks", json!({"job_id": id("merge"), "run": run, "place": place, "total": total, "red": "[]", "skipped": skipped, "flaky": "[]", "at": at}));
    };
    check(last - 1, "ci", 99, r#"["a","b"]"#, NOW);
    assert_eq!(
        at("merge", "/panel/tests/total"),
        214,
        "比較舊的執行晚寫進來，不蓋掉新的"
    );
    check(last + 1, "ci", 300, "[]", NOW);
    check(last + 1, "local", 301, "[]", NOW - 1);
    assert_eq!(
        at("merge", "/panel/tests/total"),
        300,
        "同一次執行取比較晚寫的"
    );
    assert_eq!(at("merge", "/panel/tests/total"), 300);
    assert_eq!(
        at("merge", "/panel/tests/skipped_before"),
        2,
        "上一次要跟同一個地方比"
    );

    // 之前執行留下沒答的題：不給畫面，壞了也不提醒。
    let before = home(&w)["health"].clone();
    w.put("questions", json!({"job_id": id("choose"), "run": 99, "question": "別次問的", "default_answer": "a", "undoable": 1, "asked_at": NOW}));
    assert_eq!(
        at("choose", "/job/you/detail/questions")
            .as_array()
            .unwrap()
            .len(),
        2
    );
    assert_eq!(home(&w)["health"], before);

    w.exec(
        "UPDATE runs SET returned = json_set(returned, '$.judged.checks[0].evidence', '最後一次') WHERE (job_id, run) = \
         (SELECT job_id, max(run) FROM runs WHERE job_id = ?1 AND json_type(returned, '$.judged') IS NOT NULL)",
        [id("failed")],
    );
    assert_eq!(at("failed", "/panel/criteria/items/0/evidence"), "最後一次");

    // 歷史裡退回原因、舊標題存成數字：照字給，不讓整包失敗。
    w.exec(
        "UPDATE history SET note = json_set(note, '$.from', 5) WHERE kind = 'retitled'",
        [],
    );
    assert_eq!(
        at("finished", "/job/merged_in/0/original"),
        "5：每次回來都要重選分類"
    );
    w.exec(
        "UPDATE jobs SET dropped_reason = NULL, version = version + 1 WHERE id = ?1",
        [id("cancelled_child")],
    );
    let note = json!({"kind": "rejected", "step": 0, "to": null, "note": 7}).to_string();
    w.put("history", json!({"job_id": id("cancelled_child"), "seq": 99, "at": NOW, "version": 1, "actor": "web", "note": note}));
    assert_eq!(
        at("child_cancelled", "/panel/summary/cancelled/0/reason"),
        "7"
    );

    // 子工作只算最近一批；程式停掉的寫 ai。
    w.exec(
        "UPDATE history SET actor = 'program' WHERE job_id = ?1",
        [id("cancelled_child")],
    );
    assert_eq!(at("child_cancelled", "/panel/summary/cancelled/0/by"), "ai");
    w.exec(
        "UPDATE jobs SET parent_run = 0, version = version + 1 WHERE id = ?1",
        [id("cancelled_child")],
    );
    assert_eq!(
        at("child_cancelled", "/job/children"),
        json!({"done": 2, "cancelled": 0, "total": 2})
    );

    // 停下問你「還要做嗎」時照樣寫在等誰；按了照樣開始就不等了。
    w.put(
        "job_waits",
        json!({"job_id": id("after_cancelled"), "waits_for": id("approve_plan")}),
    );
    assert_eq!(
        at("after_cancelled", "/job/waits_for/jobs/0/id"),
        id("approve_plan")
    );
    w.approve(id("after_cancelled"));
    assert_eq!(at("after_cancelled", "/job/waits_for"), Value::Null);

    // 停在收尾的寫還有幾件；沒有交過清單的寫 -1，不會當成沒有剩下的。
    let wrap_up =
        |left: i64| json!({"jobs": [], "until": null, "leftovers": left, "settled": null});
    assert_eq!(at("wrap_up", "/job/waits_for"), wrap_up(2));
    // 剩事清光（留著清單）、談定的事還沒交代：寫差幾件與第一條；改成還在談寫還在談幾件；都沒有了照一般的判法（不在等）。
    w.exec("DELETE FROM leftovers WHERE job_id = ?1", [id("wrap_up")]);
    w.exec(
        "INSERT INTO said_sorted (job_id, seq, n, kind, gist, quote, src, said_at, at) \
         VALUES (?1, 1, 1, 'settled', '庫存只顯示有或沒有', '庫存只要寫有沒有', 'chat:1#1', 5, 5)",
        [id("wrap_up")],
    );
    let settled = |left: i64, talking: i64| {
        json!({"jobs": [], "until": null, "leftovers": null,
            "settled": {"left": left, "talking": talking, "first": "庫存只顯示有或沒有"}})
    };
    assert_eq!(at("wrap_up", "/job/waits_for"), settled(1, 0));
    w.exec(
        "UPDATE said_sorted SET kind = 'talking' WHERE job_id = ?1",
        [id("wrap_up")],
    );
    assert_eq!(at("wrap_up", "/job/waits_for"), settled(0, 1));
    w.exec("DELETE FROM said_sorted WHERE job_id = ?1", [id("wrap_up")]);
    assert_eq!(at("wrap_up", "/job/waits_for"), Value::Null);
    // 剩事上面已經清掉，再拿掉清單就是沒交過清單。
    w.exec(
        "DELETE FROM leftover_lists WHERE job_id = ?1",
        [id("wrap_up")],
    );
    assert_eq!(at("wrap_up", "/job/waits_for"), wrap_up(-1));

    // 工人那一列不是現在這次執行的：不知道 AI 在不在，不寫成在。
    w.exec(
        "UPDATE runs SET run = run + 50 WHERE ended_at IS NULL AND job_id = ?1",
        [id("working")],
    );
    assert_eq!(at("working", "/job/ai/running"), Value::Null);

    // 歷史記的是第幾格，要照停下那時的步驟表認：換到現在這版之後才停的算，停的那時還是別張表的不算。
    let print = |key: &str| -> String {
        let sql = "SELECT fingerprint FROM jobs WHERE id = ?1";
        w.sql.query_row(sql, [id(key)], |r| r.get(0)).unwrap()
    };
    let (mine, other) = (print("approve_plan"), print("gate_unknown"));
    for (from, to, shown) in [(&other, &mine, true), (&mine, &other, false)] {
        let note = json!({"kind": "table_switched", "from": from, "to": to, "how": "move_on", "step": null, "why": "x"});
        w.exec(
            "UPDATE history SET note = ?2 WHERE job_id = ?1 AND seq = 1",
            rusqlite::params![id("approve_plan"), note.to_string()],
        );
        assert_eq!(at("approve_plan", "/panel/risk/plan_shown"), shown);
    }
    // 歷史有一筆讀不懂：只空風險，面板照樣打得開。
    w.exec(
        "UPDATE history SET note = '{\"kind\":\"later\"}' WHERE job_id = ?1 AND seq = 1",
        [id("approve_plan")],
    );
    assert_eq!(at("approve_plan", "/panel/risk"), Value::Null);
    assert!(at("approve_plan", "/panel/plan/text").is_string());

    w.put(
        "alerts",
        json!({"kind": "upgrade", "subject": "空的", "raw": "", "since": NOW}),
    );
    w.put(
        "alerts",
        json!({"kind": "upgrade", "subject": "另一版", "raw": "第二個也沒換成", "since": NOW}),
    );
    let raw = home(&w)["upgrade_raw"].as_str().unwrap().to_string();
    assert!(raw.ends_with("少了一個資料夾；第二個也沒換成"), "{raw}");

    // 要等的那件停在收尾就不用等了：只剩排定時間，不寫在等它。
    assert_eq!(at("waiting", "/job/waits_for/jobs/0/id"), id("working"));
    w.exec(
        "UPDATE jobs SET state = (SELECT state FROM jobs WHERE id = ?1), \
         version = version + 1 WHERE id = ?2",
        [id("wrap_up"), id("working")],
    );
    assert_eq!(at("waiting", "/job/waits_for/jobs"), json!([]));
}

/// 短句的名字照共用的那份清單；多一句、改名時這裡要跟上，不然畫面默默少一句。
#[test]
fn line_labels_follow_the_shared_list() {
    let mut names: Vec<&str> = data::LABELS.iter().map(|(n, _)| *n).collect();
    // 不從這份清單給的：刪掉的測試另外讀（面板 `summary.deleted`）；「檢查」那句合併卡改放程式量的；「要不要先畫示意圖」只決定停不停示意圖那關；「要不要先給你看」帶在停在合併的原因裡（`ThroughStop::LookFirst`）。
    names.extend(["checks", "deleted_tests", "look_first", "mockup_first"]);
    let mut want = foreman_core::said::LINE_NAMES.to_vec();
    names.sort();
    want.sort();
    assert_eq!(names, want);
}

/// 用指令加在統籌工作底下的：統籌工作那張卡數得到幾件、做完幾件，底下那件指得回去。
#[test]
fn a_lead_counts_what_was_added_under_it() {
    const LEAD: &str = "title = \"統籌\"\nname = \"lead-demo\"\nformat = 12\n\n[[step]]\nid = \"run\"\nkind = \"children\"\nopen = true\n";
    let mut w = World::empty("web-data-lead");
    let lead = w.open("lead", "統籌", LEAD, true);
    let none = json!({"done": 0, "cancelled": 0, "total": 0});
    assert_eq!(job(&home(&w), lead)["children"], none);
    let add = |title: &str| {
        w.h.open_job_under(walk_job(title, true), Some(lead))
            .unwrap()
    };
    let (one, two) = (add("一"), add("二"));
    store_common::drop_job(&w.h, two, "不要了", Actor::Program).unwrap();
    let all = home(&w);
    let want = json!({"done": 0, "cancelled": 1, "total": 2});
    assert_eq!(job(&all, lead)["children"], want);
    let parent = json!({"id": lead, "code": null, "title": "統籌"});
    assert_eq!(job(&all, one)["parent"], parent);
    // 發過號之後，這件自己與它提到的別件都帶編號。
    w.h.number_jobs(None).unwrap();
    let three = w.h.open_job(walk_job("三", false)).unwrap();
    let into = Move::MergeInto { into: one };
    store_common::move_to(&w.h, three, into, Actor::Program).unwrap();
    let all = home(&w);
    assert_eq!(job(&all, three)["merged_into"]["code"], "C2");
    assert_eq!(job(&all, one)["code"], "C2");
    let parent = json!({"id": lead, "code": "C1", "title": "統籌"});
    assert_eq!(job(&all, one)["parent"], parent);
    // 畫面照 `kind` 決定列不列〔子線計畫審過就直接做〕。
    assert_eq!(
        (&job(&all, lead)["kind"], &job(&all, one)["kind"]),
        (&json!("umbrella"), &json!("work"))
    );
}

/// 1,000 件、每件有幾列附帶資料時，整包要在 1 秒內：首頁每次打開與每次有變都要組一包。
/// CI 不跑（`#[ignore]`）：時間看機器，放進 CI 只會偶爾誤紅。改讀取或組資料的人發 PR 前手動跑：
/// `cargo test --locked -p foreman --test all web_data::thousand_jobs_home -- --ignored --nocapture`，毫秒數寫進 PR。
#[test]
#[ignore]
fn thousand_jobs_home() {
    let w = World::empty("web-data-thousand");
    for i in 0..1_000 {
        let mut new = new_job(&format!("第 {i} 件"));
        new.opening = foreman::store::Opening::StartNow;
        let id = w.h.open_job(new).unwrap();
        let run = w.run(id);
        let reason = "沒過".to_string();
        let end = match i % 3 {
            0 => Event::Failed { run, reason },
            _ => Event::Passed {
                run,
                facts: Default::default(),
                children: None,
                report: Report::default(),
            },
        };
        w.event(id, end, Actor::Program);
    }
    w.sql
        .execute_batch(
            "BEGIN;
             INSERT INTO lines SELECT j.id, 1, n.value, '\"一句話，大約這麼長，講這件做了什麼\"', 1, 'passed' FROM jobs j,
               json_each('[\"asks\",\"want\",\"intended\",\"outcome\",\"did\",\"delivered\"]') n;
             INSERT INTO texts SELECT id, 1, 'plan', 'plan', 1, hex(zeroblob(4000)), hex(zeroblob(32)), 1, 'passed' FROM jobs;
             INSERT INTO checks (job_id, run, place, total, red, skipped, flaky, at) SELECT id, 1, 'local', 200, '[]', '[\"a\"]', '[]', 1 FROM jobs;
             INSERT INTO outputs SELECT id, '/srv/' || id, 1 FROM jobs;
             INSERT INTO seen SELECT id, 1 FROM jobs;
             INSERT INTO mockups (job_id, n, run, images, sha, at) SELECT id, 1, 1, '[{\"name\":\"a.png\",\"w\":1,\"h\":1}]', hex(zeroblob(32)), 1 FROM jobs;
             COMMIT;",
        )
        .unwrap();
    let start = Instant::now();
    let h = home(&w);
    let ms = start.elapsed().as_secs_f64() * 1_000.0;
    assert_eq!(h["jobs"].as_array().unwrap().len(), 1_000);
    assert_eq!(h["health"], json!([]));
    println!("1,000 件組一整包：{ms:.0} 毫秒");
    assert!(ms < 1_000.0, "超過 1 秒：{ms:.0} 毫秒");
}

/// 起 AI 前那幾關沒過（看工人的那一塊每輪算的 `Gate`）：還沒交給工人的那件 `ai.blocked` 照它給、照樣算在做；
/// 已經交給工人的不給（巡查一輪才換一次，中間起了工人就不算被擋）；沒設 7 天那道擋時頁頂多一則補法；
/// 各帳號用量與停用照資料檔給。全都過的時候三樣都沒有。
#[test]
fn blocked_and_quota_come_from_the_gate() {
    let mut w = World::empty("web-data-gate");
    let waiting = w.open("waiting", "等額度", FLOW, true);
    let lent = w.open("lent", "已經在跑", FLOW, true);
    w.lend(lent);
    let until = NOW + 3_600_000;
    let alert = "帳號 main 的 5 小時額度用完，13:00 重算後自己接著跑";
    w.h.account(AccountWrite::Seen {
        account: "main".to_string(),
        at: ago(5),
        usage: vec![
            Usage {
                span: "five_hour".to_string(),
                used: 100,
                resets_at: Some(until),
            },
            Usage {
                span: "seven_day".to_string(),
                used: 41,
                resets_at: None,
            },
        ],
        stop: Some(StopAccount {
            until: Some(until),
            raw: "{\"status\":\"rejected\"}".to_string(),
            alert: alert.to_string(),
        }),
    })
    .unwrap();
    let row = "帳號 main 的額度用完了，13:00 重算後自己接著做，不用你按";
    let blocked = |raw: &str| Blocked {
        why: Why::Quota,
        until: Some(until),
        raw: raw.to_string(),
    };
    let gate = Gate::without_age_gate(ago(9));
    let guard_file = std::path::Path::new("/c/foreman/guard.toml");
    gate.set_places_missing(Some(guard_file), ago(7));
    gate.publish(BTreeMap::from([
        (waiting, blocked(row)),
        (lent, blocked("舊的")),
    ]));

    let home = data::home_gated(&w.reader, NOW, &gate).unwrap();
    let j = job(&home, waiting);
    assert_eq!(
        j["ai"]["blocked"],
        json!({"why": "quota", "until": until, "raw": row})
    );
    assert_eq!(j["state"], "working", "被擋的不能畫成 AI 不見了");
    assert_eq!(job(&home, lent)["ai"]["blocked"], Value::Null);
    let health = home["health"].as_array().unwrap();
    assert!(
        health.contains(&json!({"raw": alert, "since": ago(5)})),
        "{health:?}"
    );
    assert!(
        health.contains(&json!({"raw": NO_AGE_GATE_HEALTH, "since": ago(9)})),
        "{health:?}"
    );
    let places = "沒有本機保護清單（/c/foreman/guard.toml），現在只保護程式裡那幾處；補法見 README";
    assert!(
        health.contains(&json!({"raw": places, "since": ago(7)})),
        "{health:?}"
    );
    assert_eq!(
        home["accounts"],
        json!([{
            "account": "main",
            "stopped": {"since": ago(5), "until": until, "raw": "{\"status\":\"rejected\"}"},
            "usage": [
                {"span": "five_hour", "used": 100, "resets_at": until},
                {"span": "seven_day", "used": 41, "resets_at": null},
            ],
            "read_at": ago(5),
        }])
    );

    let clear = data::home_gated(&w.reader, NOW, &Gate::new(true)).unwrap();
    assert_eq!(job(&clear, waiting)["ai"]["blocked"], Value::Null);
    let health = clear["health"].as_array().unwrap();
    assert!(
        !health.iter().any(|h| h["raw"] == NO_AGE_GATE_HEALTH),
        "{health:?}"
    );
}

/// 跑檢查那格還在排隊（這次執行還沒借出）：寫得出在等什麼、`running` 是 null、照樣算在做；真的起了就都不給。
/// 沒被擋、只是還沒借出的那一瞬間照舊算在跑。
#[test]
fn a_queued_check_shows_what_it_waits_for() {
    const CHECKS: &str = r#"format = 1
name = "checks"
title = "只跑檢查"

[[step]]
id = "checks"
kind = "program"
action = "run-checks"
"#;
    let mut w = World::empty("web-data-queued");
    let id = w.open("queued", "跑檢查", CHECKS, true);
    let gate = Gate::new(true);
    let ai = |w: &World| {
        let home = data::home_gated(&w.reader, NOW, &gate).unwrap();
        let j = job(&home, id);
        assert_eq!(j["state"], "working");
        (j["ai"]["running"].clone(), j["ai"]["blocked"].clone())
    };
    assert_eq!(ai(&w), (json!(true), Value::Null));
    let raw = "別件剛開始跑檢查，隔 1 分鐘再跑這件";
    gate.publish(BTreeMap::from([(
        id,
        Blocked {
            why: Why::Queued,
            until: None,
            raw: raw.to_string(),
        },
    )]));
    let want = json!({"why": "queued", "until": null, "raw": raw});
    assert_eq!(ai(&w), (Value::Null, want));
    w.lend(id);
    assert_eq!(ai(&w), (json!(true), Value::Null));
}

/// 跑檢查那格在等這台別的本機檢查：兩種代號（在跑、握著的那條可能卡住）照原文送出，`running` 是 null、照樣算在做。
#[test]
fn a_check_waiting_for_local_checks_says_which_kind() {
    const CHECKS: &str = r#"format = 1
name = "checks"
title = "只跑檢查"

[[step]]
id = "checks"
kind = "program"
action = "run-checks"
"#;
    let mut w = World::empty("web-data-local-checks");
    let id = w.open("local", "跑檢查", CHECKS, true);
    let gate = Gate::new(true);
    for (why, code, raw) in [
        (
            Why::LocalChecks,
            "local_checks",
            "這台有別的檢查在跑（checks.sh near，13:42 開始），跑完就換這件",
        ),
        (
            Why::LocalChecksStuck,
            "local_checks_stuck",
            "這台有別的檢查在跑（程序 4242），它握著位置卻 10 分鐘沒在跑，可能卡住",
        ),
    ] {
        gate.publish(BTreeMap::from([(
            id,
            Blocked {
                why,
                until: None,
                raw: raw.to_string(),
            },
        )]));
        let home = data::home_gated(&w.reader, NOW, &gate).unwrap();
        let j = job(&home, id);
        assert_eq!(j["state"], "working", "{code}");
        assert_eq!(j["ai"]["running"], Value::Null, "{code}");
        assert_eq!(
            j["ai"]["blocked"],
            json!({"why": code, "until": null, "raw": raw})
        );
    }
}

/// 備份提醒寫不進資料檔：首頁先寫新的那則、舊的不列；要收掉那次沒寫進去，舊的也不再冒出來；寫進去之後只剩資料檔那則。
#[test]
fn a_backup_alert_that_cannot_be_written_still_shows() {
    let w = World::empty("web-data-backup");
    let gate = Gate::new(true);
    let give = |open: Option<&str>, at: Millis| {
        gate.backup_alert(open.map(String::from), at, |open| {
            let (kind, subject) = (foreman::store::ALERT_BACKUP.to_string(), String::new());
            let write = match open {
                Some(raw) => foreman::store::AlertWrite::Set { kind, subject, raw },
                None => foreman::store::AlertWrite::Clear { kind, subject },
            };
            w.h.alert(write).map(drop).map_err(|e| e.to_string())
        })
    };
    let shown = || -> Vec<String> {
        let home = data::home_gated(&w.reader, NOW, &gate).unwrap();
        let all = home["health"].as_array().unwrap().iter();
        all.map(|h| h["raw"].as_str().unwrap().to_string())
            .collect()
    };
    give(Some("備份：甲"), ago(9)).unwrap();
    w.sql
        .execute_batch(
            "CREATE TRIGGER no_set BEFORE UPDATE ON alerts BEGIN SELECT RAISE(FAIL, '滿了'); END; \
             CREATE TRIGGER no_new BEFORE INSERT ON alerts BEGIN SELECT RAISE(FAIL, '滿了'); END;",
        )
        .unwrap();
    give(Some("備份：乙"), ago(8)).unwrap_err();
    assert_eq!(shown(), ["備份：乙"]);
    give(None, ago(7)).unwrap_err();
    assert!(shown().is_empty(), "收掉那次沒寫進去，舊的又冒出來");
    w.sql
        .execute_batch("DROP TRIGGER no_set; DROP TRIGGER no_new;")
        .unwrap();
    give(Some("備份：丙"), ago(6)).unwrap();
    assert_eq!(
        (gate.backup_health(), shown()),
        (None, vec!["備份：丙".to_string()])
    );
    give(None, ago(5)).unwrap();
    assert!(shown().is_empty());
}

/// 同一件事一直做不成多一則提醒，時間用巡查給的那個；停住那一欄平常沒有。
#[test]
fn trouble_is_a_reminder_and_stalled_since_is_left_out_until_it_stalls() {
    let w = World::empty("web-data-trouble");
    let gate = Gate::new(true);
    let shown = || data::home_gated(&w.reader, NOW, &gate).unwrap();
    gate.round_done(ago(1));
    let calm = shown();
    assert!(calm.get("stalled_since").is_none(), "平常不給這一欄");
    assert_eq!(calm["health"], json!([]));
    let news = gate.subscribe();
    gate.set_trouble(Some(("流水帳讀不了".to_string(), ago(5))));
    gate.set_trouble(Some(("流水帳讀不了".to_string(), ago(5))));
    assert_eq!(news.try_iter().count(), 1, "變了才通知");
    assert_eq!(
        shown()["health"],
        json!([{"raw": "控制程式有一件事一直做不成：流水帳讀不了", "since": ago(5)}])
    );
    gate.set_trouble(None);
    assert_eq!(shown()["health"], json!([]));
    let _ = news.try_iter().count();
    // 每秒走完一輪不通知（不然整頁每秒重抓）；停過、剛恢復才通知一次。
    gate.round_done(ago(0));
    assert_eq!(news.try_iter().count(), 0);
    gate.round_done(NOW + foreman::worker::gate::STALL_AFTER);
    assert_eq!(news.try_iter().count(), 1);
}

/// 被擋的原因變了才跟網頁說一聲（它不寫資料檔，沒有寫入的通知）；一樣的不說。
#[test]
fn gate_tells_the_page_only_when_blocked_changes() {
    let gate = Gate::new(true);
    let rx = gate.subscribe();
    let b = Blocked {
        why: Why::NoAgeGate,
        until: None,
        raw: "少了".to_string(),
    };
    gate.publish(BTreeMap::from([(1, b.clone())]));
    gate.publish(BTreeMap::from([(1, b)]));
    gate.publish(BTreeMap::new());
    assert_eq!(rx.try_iter().count(), 2);
}

/// 每個 PR 都帶「檢查是不是靠這台電腦判過的」，資料檔記什麼就給什麼：合併卡的黃字靠它。
#[test]
fn every_pr_says_whether_only_this_computer_checked_it() {
    let w = World::full("web-data-local-only");
    let all = home(&w);
    for (key, want) in [
        ("merge", true),
        ("merge_unpressed", true),
        ("merge_edited", false),
    ] {
        assert_eq!(job(&all, w.ids[key])["pr"]["local_only"], want, "{key}");
    }
}

/// 〔做到好〕那欄：開著時從按下去那刻起；停在合併時每一種原因都到得了首頁、代號與原話各對。
/// 停在別的地方、PR 合掉、工作放棄了不寫原因。改完成條件之後「幾點起」不變。
/// 規則怎麼判在 `store_through.rs`，這裡只看判出來的有沒有原樣送到；拿掉 `data/mod.rs` 查原因那段會紅。
#[test]
fn every_through_stop_with_your_words_reaches_the_page() {
    let w = World::full("web-data-through");
    let id = w.ids["through_merge"];
    let now = || job(&home(&w), id)["through"].clone();
    let stop = |what: &str, why: &str, raw: Value| {
        let want = json!({"at": ago(300), "stopped": {"why": why, "raw": raw, "blocked": null}});
        assert_eq!(now(), want, "{what}");
    };
    let fact = |sql: &str| {
        let sql = format!("UPDATE jobs SET state = {sql}, version = version + 1 WHERE id = ?1");
        w.exec(&sql, [id]);
    };
    let pr = |sql: &str| w.exec(&format!("UPDATE prs SET {sql} WHERE job_id = ?1"), [id]);
    let look = |said: &str| {
        let sql = "UPDATE lines SET value = ?2 WHERE job_id = ?1 AND name = 'look_first'";
        w.exec(sql, rusqlite::params![id, json!(said).to_string()]);
    };
    stop("審的人說要先看", "look_first", json!("改到登入檢查"));
    look("");
    stop("審的人沒答", "look_first", Value::Null);
    look("不用");
    stop("一種都沒中", "other", Value::Null);
    w.you_said(id, "沒貨的排在後面好不好");
    stop("說的話沒人照做", "words_waiting", Value::Null);
    w.all_heard(id);
    stop("讀過的沒有人分過", "unsorted", Value::Null);
    // 開著〔做到好〕：沒讀到的那句會自己退回，擋住它的是沒人分的那句，卡上寫擋住的。
    w.you_said(id, "按鈕改成藍色");
    stop("沒讀到又有沒人分的", "unsorted", Value::Null);
    pr("only_you = '{\"files\":[\"hooks/gate.py\"],\"total\":1}'");
    stop("改到要你按的檔", "only_you", Value::Null);
    pr("others = '[{\"sha\":\"f0\",\"title\":\"別人推的\"}]'");
    stop("別人推的", "others", Value::Null);
    fact("json_set(state, '$.facts.guarded', '.github/workflows/ci.yml')");
    stop("改到檢查設定", "guarded", json!(".github/workflows/ci.yml"));
    fact("json_remove(json_set(state, '$.facts.outside', json('true')), '$.facts.guarded')");
    stop("只知道有改到", "guarded", Value::Null);
    fact("json_remove(state, '$.facts.outside')");
    stop("舊的步驟表", "old_table", Value::Null);
    // 後面兩種開著〔做到好〕時程式會自己退回，還有別的原因擋著就寫那個原因：先把上面留下的都拿掉。
    fact("json_set(state, '$.facts.guarded', '')");
    pr("others = '[]', only_you = NULL");
    w.all_heard(id);
    w.all_sorted(id);
    stop("上面的都拿掉了", "other", Value::Null);
    // 做到好已經自己過了合併那關，才從寫入那層改完成條件：同意收回，「幾點起」照舊。
    w.exec(
        "UPDATE grants SET head = 'a1b2c3' WHERE job_id = ?1 AND what = 'through'",
        [id],
    );
    w.at(4);
    let seen = readable(w.reader.job(id).unwrap().unwrap()).row.version;
    // 已經從合併自己退回 3 次：改了完成條件不再退，停下，原因後面帶「退滿了」。
    for n in 0..3 {
        let note = json!({"kind": "auto_returned", "step": 1, "to": 0, "why": "not_reviewed", "head": format!("h{n}"), "from": "gate"});
        let sql = "INSERT INTO history (job_id, seq, at, actor, note, version) \
                   SELECT ?1, max(seq) + 1, 1, 'program', ?2, 1 FROM history WHERE job_id = ?1";
        w.exec(sql, rusqlite::params![id, note.to_string()]);
    }
    let (items, why) = (vec!["改過的".to_string()], "換一條".to_string());
    w.event(id, Event::SetCriteria { items, why }, Actor::Web { seen });
    let many = json!({"at": ago(300), "stopped": {"why": "criteria_changed", "raw": null, "blocked": "too_many"}});
    assert_eq!(now(), many, "改了完成條件");
    // 最後那次審程式的「過」認不出來，等於改完沒再審。
    w.exec("UPDATE history SET note = json_set(note, '$.run', 99) WHERE job_id = ?1 AND seq = (SELECT max(seq) FROM history WHERE job_id = ?1 AND kind = 'passed')", [id]);
    let many = json!({"at": ago(300), "stopped": {"why": "not_reviewed", "raw": null, "blocked": "too_many"}});
    assert_eq!(now(), many, "沒重審");
    pr("others = '[]', latest = 0");
    stop("被換回舊版", "not_latest", Value::Null);

    pr("state = 'merged'");
    assert_eq!(now(), Value::Null, "合掉了");
    pr("state = 'mergeable'");
    w.shelve(id, foreman::store::Shelf::Paused);
    assert_eq!(now(), json!({"at": ago(300), "stopped": null}), "不在本週");
    w.shelve(id, foreman::store::Shelf::ThisWeek);
    let reason = Words::new("不做了").unwrap();
    w.mv(id, foreman::store::Move::Drop { reason });
    assert_eq!(now(), Value::Null, "放棄了");
    let all = home(&w);
    assert_eq!(job(&all, w.ids["merge"])["through"], Value::Null, "沒開");

    // 已經過了合併那關、停在合併那格只缺你按〔合併〕的，一樣寫得出原因；做完的不再列〔停〕。
    let turn_on = |id: JobId| {
        let sql = "INSERT INTO grants (job_id, what, given, head, actor, at) VALUES (?1, 'through', 1, NULL, 'web', ?2)";
        w.exec(sql, [id, ago(300)]);
        job(&home(&w), id)
    };
    let held = turn_on(w.ids["merge_unpressed"]);
    assert_eq!(held["you"]["kind"], "failed", "{held}");
    let stopped = &held["through"]["stopped"];
    assert!(stopped["why"].is_string(), "{held}");
    // 移到暫停又拉回本週、還沒按開始：變成還沒開始，原因照樣在（首頁統籌工作底下的小列靠它寫）。
    w.shelve(w.ids["merge_unpressed"], foreman::store::Shelf::Paused);
    w.shelve(w.ids["merge_unpressed"], foreman::store::Shelf::ThisWeek);
    let back = job(&home(&w), w.ids["merge_unpressed"]);
    assert_eq!(back["state"], "not_started", "{back}");
    assert_eq!(&back["through"]["stopped"], stopped, "{back}");
    let done = turn_on(w.ids["finished"]);
    assert_eq!(done["through"], Value::Null, "做完了");
    assert!(done["buttons"].get("B83").is_none(), "{done}");
}

/// 背景程式重試中的那一格（`runs.retry`）寫成 `ai.retry`：合併那格照你是按〔合併〕還是勾〔檢查過了就自己合〕給
/// `after_you`（先在舊的一版按〔合併〕、之後勾了現在這一版的，算勾的），推分支那格是 null；存的原文讀不懂只空這格、頁頂寫一則。
#[test]
fn retry_note_shows_with_who_asked_for_it() {
    use foreman::engine::program::message::RetryNote;
    let w = World::full("web-data-retry");
    let id = w.ids["going_pr"];
    let set = |action: &str| {
        let n = RetryNote::new(
            action,
            8,
            ago(6),
            ago(-1),
            ago(-39),
            "gh: HTTP 502: Server Error",
        );
        w.exec(
            "UPDATE runs SET retry = ?1 WHERE job_id = ?2 AND ended_at IS NULL",
            rusqlite::params![n.to_text(), id],
        );
    };
    let retry = || job(&home(&w), id)["ai"]["retry"].clone();
    assert_eq!(retry(), Value::Null, "沒在重試");

    set("merge");
    let r = retry();
    assert_eq!(
        (&r["action"], &r["attempt"], &r["raw"]),
        (
            &json!("merge"),
            &json!(8),
            &json!("gh: HTTP 502: Server Error")
        )
    );
    assert_eq!(
        (&r["since"], &r["next_at"], &r["give_up_at"]),
        (&json!(ago(6)), &json!(ago(-1)), &json!(ago(-39)))
    );
    assert_eq!(r["after_you"], Value::Null, "沒按也沒勾：{r}");
    w.exec(
        "UPDATE prs SET approved_head = 'old999', approved_at = 1 WHERE job_id = ?1",
        [id],
    );
    assert_eq!(retry()["after_you"], "pr_merge");
    // 勾的是舊的一版：不算勾的，照按過算。
    w.put("grants", json!({"job_id": id, "what": "merge", "given": 1, "head": "old999", "actor": "web", "at": ago(3)}));
    assert_eq!(retry()["after_you"], "pr_merge");
    w.exec("UPDATE grants SET head = 'a1b2c3' WHERE job_id = ?1", [id]);
    assert_eq!(retry()["after_you"], "pr_merge_agree");
    // 做到好自己過的就是現在這一版：算它的，排在勾的前面；自己過的是舊的一版不算。這一版你按過〔合併〕的算按的。
    w.put("grants", json!({"job_id": id, "what": "through", "given": 1, "head": "a1b2c3", "actor": "web", "at": ago(3)}));
    assert_eq!(retry()["after_you"], "job_through");
    let through = |head: &str| {
        let sql = "UPDATE grants SET head = ?2 WHERE job_id = ?1 AND what = 'through'";
        w.exec(sql, rusqlite::params![id, head]);
    };
    through("old999");
    assert_eq!(retry()["after_you"], "pr_merge_agree");
    w.exec(
        "DELETE FROM grants WHERE job_id = ?1 AND what = 'merge'",
        [id],
    );
    assert_eq!(retry()["after_you"], "pr_merge");
    through("a1b2c3");
    w.exec(
        "UPDATE prs SET approved_head = 'a1b2c3' WHERE job_id = ?1",
        [id],
    );
    assert_eq!(retry()["after_you"], "pr_merge");

    set("push-branch");
    assert_eq!(retry()["after_you"], Value::Null, "不是合併那格不算你按的");
    // 後端存的動作名帶連字號，給畫面的代號照格式說明只用底線（畫面照代號找字，找不到就照原樣寫）。
    for (stored, shown) in [
        ("push-branch", "push_branch"),
        ("open-pr", "open_pr"),
        ("wait-ci", "wait_ci"),
        ("merge", "merge"),
    ] {
        set(stored);
        assert_eq!(retry()["action"], shown, "{stored}");
    }

    // 讀不懂：只空這格，頁頂寫一則。
    w.exec(
        "UPDATE runs SET retry = '{\"format\":1}' WHERE job_id = ?1 AND ended_at IS NULL",
        [id],
    );
    let h = home(&w);
    assert_eq!(job(&h, id)["ai"]["retry"], Value::Null);
    let key = format!("工作 {id} 的「卡在哪」");
    assert!(
        h["health"]
            .as_array()
            .unwrap()
            .iter()
            .any(|x| x["raw"].as_str().unwrap().contains(&key)),
        "{}",
        h["health"]
    );
}

/// 失敗卡的（原因, 停在哪步, 〔重試〕從哪步重來, 幾次或幾條, 跳過的是哪種）。
fn stopped(w: &World, name: &str) -> (String, String, String, Value, Value) {
    let h = home(w);
    let id = w.ids[name];
    let job = h["jobs"].as_array().unwrap().iter().find(|j| j["id"] == id);
    let d = &job.unwrap()["you"]["detail"];
    let s = |k: &str| d[k].as_str().unwrap_or("-").to_string();
    let (count, skip) = (d["count"].clone(), d["skip"].clone());
    (s("why_stopped"), s("step"), s("retry_from"), count, skip)
}

/// 失敗卡的 `judged`：停下的那次有沒有逐條判。
fn judged_now(w: &World, name: &str) -> Value {
    let h = home(w);
    job(&h, w.ids[name])["you"]["detail"]["judged"].clone()
}

/// 合併那格有衝突就退回寫程式，最多一次。
const CONFLICT_FLOW: &str = r#"format = 5
name = "conflict-flow"
title = "寫程式到合併"

[[step]]
id = "code"
kind = "ai"
prompt = "p/a.md"

[[step]]
id = "merge"
label = "合併"
kind = "program"
action = "merge"
on_conflict = { back_to = "code", max = 1 }
"#;

/// 停下的五種原因各寫對；上一輪停在看不出來、這一輪是 AI 自己說不過的，不會還寫看不出來。
#[test]
fn a_stopped_job_says_the_real_reason_and_where_retry_goes() {
    let mut w = World::full("web-data-stopped");
    // 跟主分支衝突、退回次數用完：停在合併那格沒做完，重試只重做它。
    let id = w.open("conflicts", "書單頁加上排序", CONFLICT_FLOW, true);
    for _ in 0..2 {
        w.pass(id, Report::default(), json!({}));
        let (run, reason) = (w.run(id), "跟主分支改到同一段".to_string());
        let event = Event::Conflicted { run, reason };
        w.event(id, event, Actor::Program);
    }
    let w = w;
    let is = |name: &str, why: &str, step: &str, from: &str, count: Value, skip: Value| {
        let want = (
            why.to_string(),
            step.to_string(),
            from.to_string(),
            count,
            skip,
        );
        assert_eq!(stopped(&w, name), want, "{name}");
    };
    let none = Value::Null;
    is(
        "failed",
        "used_up",
        "review",
        "code",
        json!(1),
        none.clone(),
    );
    is(
        "cant_tell",
        "cant_tell",
        "review",
        "code",
        json!(1),
        none.clone(),
    );
    is(
        "broken",
        "not_finished",
        "plan",
        "plan",
        none.clone(),
        none.clone(),
    );
    is(
        "merge_unpressed",
        "not_pressed",
        "merge",
        "merge",
        none.clone(),
        none.clone(),
    );
    is(
        "merge_other",
        "not_finished",
        "merge",
        "merge",
        none.clone(),
        none.clone(),
    );
    is(
        "handoff_stuck",
        "not_finished",
        "交接",
        "交接",
        none.clone(),
        json!("handoff"),
    );
    is(
        "cleanup_stuck",
        "not_finished",
        "清資料夾",
        "清資料夾",
        none.clone(),
        json!("cleanup"),
    );

    is(
        "conflicts",
        "not_finished",
        "合併",
        "合併",
        none.clone(),
        none.clone(),
    );
    assert_eq!(judged_now(&w, "cant_tell"), json!(true));
    assert_eq!(judged_now(&w, "broken"), json!(false));

    // 交接的 AI 自己說不過：那一步沒寫退回到哪。
    let actor = foreman::store::Actor::Program;
    let id = w.ids["handing_off"];
    let fail = |id| foreman_core::decide::Event::Failed {
        run: w.run(id),
        reason: "AI 說做不完".to_string(),
    };
    w.event(id, fail(id), actor);
    is(
        "handing_off",
        "no_way_back",
        "交接",
        "交接",
        none.clone(),
        json!("handoff"),
    );

    // 看不出來之後重試，這一輪 AI 自己說不過，退回一次、再不過停下：原因是次數用完。
    let id = w.ids["cant_tell"];
    let run = w.run(id);
    w.event(id, foreman_core::decide::Event::Retry { run }, actor);
    for _ in 0..2 {
        w.pass(id, foreman_core::criteria::Report::default(), json!({}));
        w.event(id, fail(id), actor);
    }
    is("cant_tell", "used_up", "review", "code", json!(1), none);
    // 面板的完成條件還帶著上一輪的「看不出來」，要說得出那不是這次判的。
    assert_eq!(judged_now(&w, "cant_tell"), json!(false));
}

/// 別人推的提交送到網頁時帶審過沒：資料檔沒記的（換版前寫的）算沒審過。檔名那些只給題目用，不送。
#[test]
fn others_say_if_reviewed() {
    let w = World::full("web-data-others");
    let id = w.ids["merge"];
    w.exec(
        r#"UPDATE prs SET others = '[{"sha":"f0","title":"別人推的","seen":true,"files":["a.txt"]},{"sha":"f1","title":"舊的"}]' WHERE job_id = ?1"#,
        [id],
    );
    assert_eq!(
        job(&home(&w), id)["pr"]["others"],
        json!([{"sha": "f0", "title": "別人推的", "seen": true}, {"sha": "f1", "title": "舊的", "seen": false}])
    );
}

/// 卡片的截止日與後面幾件：整包的 `card` 照資料檔給（`card_view.rs`），改了截止日整包跟著變，沒填、沒人等的是 null 與 0。
/// 哪些等法算進「後面幾件」在 `store_due.rs`。
#[test]
fn the_card_carries_the_due_date_and_how_many_wait_behind() {
    let mut w = World::empty("web-data-due");
    let on = w.open_with("on", "被等的", FLOW, true, |j| {
        j.brief.due = Some("2027-01-08".to_string());
    });
    let waiter = w.open_with("waiter", "等它的", FLOW, true, |j| j.after = vec![on]);
    let card = |id| job(&home(&w), id)["card"].clone();
    assert_eq!(card(on)["due"], json!("2027-01-08"));
    assert_eq!(card(on)["behind"], json!(1));
    assert_eq!(card(waiter)["due"], Value::Null);
    assert_eq!(card(waiter)["behind"], json!(0));
    let seen = readable(w.reader.job(on).unwrap().unwrap()).row.version;
    w.h.set_due(DueAct {
        job: on,
        due: Some("2027-01-15".to_string()),
        why: Words::new("晚一週").unwrap(),
        seen,
        editor: true,
    })
    .unwrap();
    assert_eq!(card(on)["due"], json!("2027-01-15"));
}

/// 看板那張卡：舊表的欄是估的、字全空；步驟表有寫的照它放。AI 交了說明的，只有停在那一關時給「目前進度」那幾格，
/// 按過就收回；讀不出來的工作整張是 null，存壞的那句空著並提醒。
#[test]
fn the_board_card_follows_the_step_and_drops_old_words() {
    let mut w = World::full("web-data-card");
    let h = home(&w);
    for (key, column) in [
        ("approve_plan", json!("answer")),
        ("merge", json!("result")),
        ("undecided", json!("goal")),
        ("finished", Value::Null),
    ] {
        let card = job(&h, w.ids[key])["card"].clone();
        let mut want = json!({"type": null, "column": column, "guessed": !column.is_null(), "incomplete": false});
        for k in [
            "name",
            "change",
            "origin",
            "progress",
            "stuck",
            "todo",
            "after",
            "note",
            "wait",
            "came_from",
            "due",
        ] {
            want[k] = Value::Null;
        }
        want["priority"] = json!(false);
        want["behind"] = json!(0);
        assert_eq!(card, want, "{key}");
    }
    assert_eq!(job(&h, w.ids["unreadable"])["card"], Value::Null);
    // 表上連進度段都沒有：還沒決定要不要做的放定目標，開始做了放做出來。
    let bare = "format = 4\nname = \"bare\"\ntitle = \"x\"\n\n[[step]]\nid = \"a\"\nkind = \"ai\"\nprompt = \"p/a.md\"\n";
    for (key, start, column) in [("bare_new", false, "goal"), ("bare_on", true, "make")] {
        let id = w.open(key, "沒標進度的", bare, start);
        let card = job(&home(&w), id)["card"].clone();
        assert_eq!(
            (&card["column"], &card["guessed"]),
            (&json!(column), &json!(true)),
            "{key}"
        );
    }

    let table = "format = 16\nname = \"card\"\ntitle = \"x\"\nwork_type = \"feature\"\n\n\
        [[step]]\nid = \"say\"\nkind = \"ai\"\nprompt = \"p/a.md\"\ncolumn = \"goal\"\ncard = \"ask\"\n\n\
        [[step]]\nid = \"ok\"\nkind = \"gate\"\ntitle = \"方向\"\ncolumn = \"goal\"\nreject_to = \"say\"\n\n\
        [[step]]\nid = \"code\"\nkind = \"ai\"\nprompt = \"p/a.md\"\ncolumn = \"make\"\ncard = \"ask\"\n\n\
        [[step]]\nid = \"again\"\nkind = \"gate\"\ntitle = \"合併\"\ncolumn = \"result\"\nreject_to = \"say\"\n";
    let id = w.open("card", "搜尋加庫存", table, true);
    let card = |w: &World| job(&home(w), id)["card"].clone();
    let at = |w: &World| {
        let c = card(w);
        let shown = ["progress", "stuck", "todo", "after"].map(|k| c[k].is_string());
        (c["column"].clone(), c["name"].is_string(), shown)
    };
    let written = |step: &str| {
        json!({"card": {
            "name": "搜尋｜庫存", "change": "看得到庫存", "origin": "要打電話問", "progress": "寫好了",
            "stuck": "要你同意", "todo": "看一眼", "after": "開始寫", "step": step,
        }})
    };
    assert_eq!(at(&w), (json!("goal"), false, [false; 4]));
    w.pass(id, Report::default(), written("say"));
    assert_eq!(at(&w), (json!("goal"), true, [true; 4]));
    assert_eq!(
        (&card(&w)["type"], &card(&w)["guessed"]),
        (&json!("feature"), &json!(false))
    );
    // 核准過：下一格 AI 在跑，舊的進度收回，名稱留著。
    w.approve(id);
    assert_eq!(at(&w), (json!("make"), true, [false; 4]));
    // 核准之後才開始的那次寫的是現在的事：同一刻的核准比它早一筆，不算過期。
    w.pass(id, Report::default(), written("code"));
    assert_eq!(at(&w), (json!("result"), true, [true; 4]));
    // 停在同一關、寫卡之後又有關卡核准過（合併沒過退回來就是這樣）：收回。
    let approved = json!({"kind": "approved", "step": 3}).to_string();
    w.put("history", json!({"job_id": id, "seq": 90, "at": ago(1), "version": 1, "actor": "web", "note": approved}));
    assert_eq!(at(&w), (json!("result"), true, [false; 4]));

    w.exec(
        "UPDATE lines SET value = '{\"name\":1}' WHERE job_id = ?1",
        [id],
    );
    let h = home(&w);
    assert_eq!(job(&h, id)["card"]["name"], Value::Null);
    let key = format!("工作 {id} 的「說明卡」讀不出來");
    let told = h["health"].as_array().unwrap().iter();
    assert!(
        told.map(|x| x["raw"].as_str().unwrap())
            .any(|r| r.contains(&key))
    );
}

/// 六種去向都照原樣給網頁；沒寫的那個選項是 null，不是少一格。
#[test]
fn every_place_an_option_can_go_reaches_the_page() {
    let w = World::full("web-data-goes");
    let choose = w.ids["choose"];
    let all = [
        json!({"to": "outside", "what": "定位器到貨"}),
        json!({"to": "notice", "what": "你談完合約"}),
        json!({"to": "date", "date": "2027-01-31"}),
        json!({"to": "job", "job": 31}),
        json!({"to": "pause"}),
        json!({"to": "end"}),
    ];
    let options =
        |w: &World| job(&home(w), choose)["you"]["detail"]["questions"][0]["options"].clone();
    for goes in all {
        w.exec(
            "UPDATE questions SET options = json_set(options, '$[1].goes', json(?1)) WHERE id = 1",
            [goes.to_string()],
        );
        let got = options(&w);
        assert_eq!(got[1]["goes"], goes);
        assert_eq!(got[0].get("goes"), Some(&Value::Null), "{got}");
    }
}

/// `ai.step`：在跑、判斷做不做、等底下時照停的那一格給種類（控制程式的動作名換成底線）；
/// 按過開始、要等的都到了的給 `start` 與條件到的那刻；停在收尾、還有剩事給 `wrap_up`（剩事都處理完是 null）；停在其他關卡、沒按開始、條件還沒到、做完、格子不在都是 null。
#[test]
fn step_shows_what_kind_of_step() {
    let w = World::full("web-data-step");
    let step = |id: JobId| job(&home(&w), id)["ai"]["step"].clone();
    let kind = |id: JobId| step(id)["kind"].clone();
    assert_eq!(
        step(w.ids["merging_now"]),
        json!({"kind": "program", "action": "merge", "since": null})
    );
    assert_eq!(
        step(w.ids["going_pr"]),
        json!({"kind": "ai", "action": null, "since": null})
    );
    assert_eq!(kind(w.ids["lead_going"]), "children");
    // 停在收尾、還有剩事：面板靠它認出在等你談完，不當成沒人在動。剩事都刪光還停著的是漏接，給 null。
    assert_eq!(
        step(w.ids["wrap_up"]),
        json!({"kind": "wrap_up", "action": null, "since": null})
    );
    w.exec(
        "DELETE FROM leftovers WHERE job_id = ?1",
        rusqlite::params![w.ids["wrap_up"]],
    );
    assert_eq!(step(w.ids["wrap_up"]), Value::Null, "剩事都處理完");
    for key in [
        "approve_plan",
        "merge",
        "finished",
        "halted",
        "not_started",
        "unreadable",
    ] {
        assert_eq!(step(w.ids[key]), Value::Null, "{key}");
    }

    // 判斷做不做（Ready）照樣給那一格；格子不在步驟表裡是 null。資料檔規定 Ready 不會是本週按過開始的，所以一起拿掉按過開始。
    let id = w.ids["going_pr"];
    let status = |v: Value| {
        w.exec(
            "UPDATE jobs SET version = version + 1, started = 0, state = json_set(state, '$.status', json(?1)) WHERE id = ?2",
            rusqlite::params![v.to_string(), id],
        );
    };
    status(json!({"kind": "ready", "step": 3}));
    assert_eq!(kind(id), "ai");
    status(json!({"kind": "ready", "step": 99}));
    assert_eq!(step(id), Value::Null, "格子不在");

    // 沒按開始是 null；按過開始、條件到了是 start，since 是條件到的那刻；時間還沒到是 null。
    let id = w.ids["not_started"];
    let set = |started: i64, not_before: Option<i64>| {
        w.exec(
            "UPDATE jobs SET version = version + 1, started = ?1, not_before = ?2 WHERE id = ?3",
            rusqlite::params![started, not_before, id],
        );
    };
    set(1, Some(ago(5)));
    assert_eq!(
        step(id),
        json!({"kind": "start", "action": null, "since": ago(5)})
    );
    set(1, None);
    assert_eq!(
        step(id),
        json!({"kind": "start", "action": null, "since": null}),
        "本來就沒有要等的"
    );
    set(1, Some(ago(-5)));
    assert_eq!(step(id), Value::Null, "時間還沒到");
}
