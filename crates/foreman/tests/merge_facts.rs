//! 合併卡分得出哪幾行是控制程式量的、哪幾行是 AI 說的：兩份正式步驟表（`tables/`）走到合併，看面板的 `facts`、`review`。
//! 量到的那一塊不能來自 AI 寫的句子；審計畫那份不能拿來頂審程式；審過幾次、之後改過沒、退回幾次都要數對。
//!
//! 邊界：條件、退回、查詞、歷史、資料檔、組面板都是真的；開資料夾、推、GitHub 那幾格換成假的對外動作，改幾行由腳本給。
//! 真的跑檢查、真的收回改動走到合併那兩件在 `small_fix_flow.rs`。保護不到：畫面把 AI 的句子放錯塊（`web-check.mjs` 看）。
#![allow(clippy::unwrap_used, clippy::expect_used)]

mod flow_common;
mod store_common;

use flow_common::{Answer, Flow, brief, flow, full};
use foreman::cmd_table::read_under;
use foreman::store::facts::ReviewShown;
use foreman::store::said::{Gave, Said};
use foreman::store::{Act, Actor, Brief, Check, JobId};
use foreman::web::data;
use foreman::web::source::Ask;
use foreman::worker::message::{Order, Outcome};
use foreman::worker::parts::EXPLAIN_ASK;
use foreman_core::criteria::{Check as CheckLine, Judged, Verdict};
use foreman_core::decide::{Event, Note, Skip, Status};
use foreman_core::table::Value as Fact;
use rusqlite::Connection;
use serde_json::{Value, json};
use std::cell::RefCell;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::time::{Duration, Instant};
use store_common::{readable, send};

fn tables() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tables")
}

/// 正式的表，要連外面的動作換成假的；收回改動照 `facts.json` 交。
fn formal(file: &str) -> String {
    let mut t = std::fs::read_to_string(tables().join(file)).unwrap();
    for (from, to) in [
        ("action = \"open-workspace\"", "action = \"fake-external\""),
        ("action = \"open-branch\"", "action = \"fake-external\""),
        ("keeps_changes = true", "keeps_changes = false"),
        ("action = \"run-checks\"", "action = \"fake-external\""),
        (
            "action = \"collect-changes\"",
            "action = \"fake-facts\"\nscript = \"facts.json\"",
        ),
        ("action = \"push-branch\"", "action = \"fake-external\""),
        ("action = \"open-pr\"", "action = \"fake-external\""),
        ("action = \"wait-ci\"", "action = \"fake-external\""),
    ] {
        assert!(t.contains(from), "{file} 沒有 {from}，這支測試要跟著改");
        t = t.replace(from, to);
    }
    // 假的等檢查不會回報衝突；只拿掉這一格的，合併那格的留著。
    let at = t.find("id = \"wait-ci\"").unwrap();
    let (head, tail) = t.split_at(at);
    format!("{head}{}", tail.replacen("on_conflict = ", "# ", 1))
}

fn open(f: &Flow, table: &str, lines: i64) -> JobId {
    open_as(f, table, lines, None)
}

/// 同上，`depth` 是要懂到多深。
fn open_as(f: &Flow, table: &str, lines: i64, depth: Option<&str>) -> JobId {
    let small = table.contains("name = \"small-fix\"");
    let facts = if small {
        json!({"changed_lines": lines, "outside": false, "scope_note": "", "ui_changed": false})
    } else {
        json!({"changed_lines": lines, "guarded": "", "ci_files": "", "ui_changed": false})
    };
    let facts = json!({ "facts": facts }).to_string();
    let read = |rel: &str| match rel {
        "facts.json" => Ok(facts.clone()),
        other => read_under(&tables(), other),
    };
    let given = [
        ("touches_ui", Fact::Bool(false)),
        ("risk", Fact::Str("high".to_string())),
    ];
    let given = if small { &given[..0] } else { &given[..] };
    let brief = Brief {
        depth: depth.map(str::to_string),
        ..brief("", "", "")
    };
    f.open(table, &read, given, brief)
}

/// 要什麼交什麼；審程式第 `bad` 列的那幾次說不過。
fn ai(bad: &'static [u32]) -> impl FnMut(&Order) -> Answer + 'static {
    move |o| {
        let mut a = Answer::passed(full(o));
        if o.step_name == "code-review" && bad.contains(&o.entry) {
            a = Answer::failed("少一個測試", full(o));
            a.verdict = Some(Verdict::NotMet);
            return a;
        }
        if o.gives_criteria {
            a.criteria = Some(vec!["最後一行有總數".to_string()]);
        }
        if o.checks_criteria {
            a.verdict = Some(Verdict::Met);
        }
        a
    }
}

/// 停在〔開始〕的照網頁那樣按（要帶看到的那一份），其他關卡直接核准。
fn approve(f: &Flow, job: JobId) {
    let row = f.row(job);
    let run = row.job.status.run().unwrap();
    let texts = f.reader().texts_shown(&[job]).unwrap();
    let sha = (texts.get(&job).into_iter().flatten())
        .find(|t| t.kind == "direction")
        .map(|t| t.sha.clone());
    let check = Check::Texts(vec![("direction".to_string(), sha)]);
    let actor = Actor::Web { seen: row.version };
    f.h.apply(Act {
        check: Some(check),
        ..Act::new(job, Event::Approve { run }, actor)
    })
    .unwrap();
}

/// 一路同意到停在 `gate`。
fn walk_to(f: &mut Flow, job: JobId, gate: &str) {
    for _ in 0..10 {
        let Status::WaitingYou { step, .. } = f.until_it_stops(job) else {
            panic!("沒停在關卡：{:?}", f.status(job));
        };
        if f.step_name(job, step) == gate {
            return;
        }
        approve(f, job);
    }
    panic!("走不到 {gate}");
}

/// 一輪一輪巡到在跑 `step` 的第 `entry` 次。
fn until_running(f: &mut Flow, job: JobId, step: &str, entry: usize) {
    for _ in 0..80 {
        if let Status::Running { step: at, .. } = f.status(job)
            && f.step_name(job, at) == step
            && f.reader().walked(&f.row(job)).unwrap().times_in(step) == entry
        {
            return;
        }
        f.tick_after(1_000);
    }
    panic!("走不到 {step} 第 {entry} 次：{:?}", f.status(job));
}

fn panel(f: &Flow, job: JobId) -> Value {
    let got = data::panel(&f.reader(), Ask::Job(job), f.now());
    got.unwrap_or_else(|_| panic!("面板讀不出來"))["panel"].clone()
}

fn sql(f: &Flow, text: &str) {
    Connection::open(&f.db)
        .unwrap()
        .execute_batch(text)
        .unwrap();
}

/// 兩份正式的表走到合併：固定的幾列都有值，審查那一句與全文是審程式的；把 AI 寫的全文與短句清空，量到的那塊一字不變。
#[test]
fn both_formal_tables_have_every_measured_line_and_none_is_written_by_ai() {
    for file in ["code-change.toml", "small-fix.toml"] {
        let mut f = flow(&format!("facts-{file}"), ai(&[1]));
        let job = open(&f, &formal(file), 61);
        walk_to(&mut f, job, "approve-merge");
        let p = panel(&f, job);
        let want = json!({
            "changed_lines": 61, "review": {"times": 2, "last": "passed", "stale": false, "latest": false},
            "returned": [{"by": "審程式", "n": 1}], "defaulted": [],
            "only_you": {"listed": false, "files": [], "total": 0},
        });
        assert_eq!(p["facts"], want, "{file}");
        assert_eq!(p["review"]["of"], "code", "{file}");
        assert_eq!(
            p["review"]["text"], "code-review第 2 次寫的review",
            "{file}"
        );
        let note = &p["summary"]["review_note"];
        assert_eq!(note, "code-review第 2 次寫的review_note", "{file}");
        sql(&f, "DELETE FROM lines; DELETE FROM texts;");
        let blank = panel(&f, job);
        assert_eq!(blank["facts"], want, "{file}：量到的那塊用了 AI 寫的句子");
        assert_eq!(blank["review"], Value::Null, "{file}");
        assert_eq!(blank["summary"]["changes"], Value::Null, "真的清空了");
    }
}

/// 改到專案指定要本人按的檔：列出來的與總數照 PR 那一版存的給；清單登記在同一個 repo 的另一個名字下也算有登記。
/// 存的內容讀不懂只空這幾個檔名，面板照開。
#[test]
fn your_files_are_listed_with_their_total() {
    let mut f = flow("facts-only-you", ai(&[]));
    let job = open(&f, &formal("small-fix.toml"), 61);
    walk_to(&mut f, job, "approve-merge");
    let shown = |f: &Flow| panel(f, job)["facts"]["only_you"].clone();
    let list = |f: &Flow, name: &str, items: &str| {
        let sql = format!(
            "INSERT INTO projects (name, path, remote, branch, only_you, updated_at) \
             VALUES ('{name}', '/work/{name}', 'https://github.com/o/r', 'main', {items}, 1)"
        );
        self::sql(f, &sql);
    };
    let name = f.row(job).project;
    sql(&f, "DELETE FROM projects");
    list(&f, &name, "NULL");
    assert_eq!(
        shown(&f),
        json!({"listed": false, "files": [], "total": 0}),
        "沒登記"
    );
    list(&f, "again", "'[\"hooks/\"]'");
    assert_eq!(
        shown(&f),
        json!({"listed": true, "files": [], "total": 0}),
        "登記了、沒改到"
    );
    let keep = |f: &Flow, text: &str| {
        let sql = format!(
            "INSERT OR REPLACE INTO prs (job_id, number, url, head, state, updated_at, only_you) \
             VALUES ({job}, 7, 'https://github.com/o/r/pull/7', 'a1', 'mergeable', 1, '{text}')"
        );
        self::sql(f, &sql);
    };
    keep(&f, r#"{"files":["h/1","h/2","h/3","h/4","h/5"],"total":7}"#);
    let want = json!({"listed": true, "files": ["h/1", "h/2", "h/3", "h/4", "h/5"], "total": 7});
    assert_eq!(shown(&f), want, "7 個只列 5 個");
    let press = |f: &Flow, head: &str| {
        let sql = format!("UPDATE prs SET approved_head = '{head}', approved_at = 9999999999999");
        self::sql(f, &sql);
    };
    press(&f, "a0");
    assert_eq!(shown(&f), want, "按的是舊的一版，不算數");
    press(&f, "a1");
    assert_eq!(
        shown(&f)["pressed"],
        true,
        "按的就是這一版：停下不是因為這些檔"
    );
    keep(&f, "[1]");
    let want = json!({"listed": true, "files": [], "total": 0});
    assert_eq!(shown(&f), want, "讀不懂");
}

/// 停在核准計畫、實作中都還是審計畫那份；審程式開始之後（還沒交）就不給，不拿審計畫那份頂。
#[test]
fn the_plan_review_is_named_and_never_stands_in_for_the_code_review() {
    let mut f = flow("facts-of", ai(&[]));
    let job = open(&f, &formal("code-change.toml"), 61);
    walk_to(&mut f, job, "approve-plan");
    let of_plan = |p: &Value| {
        assert_eq!(p["review"]["of"], "plan");
        assert_eq!(p["review"]["text"], "plan-review第 1 次寫的review");
        assert_eq!(
            p["summary"]["review_note"],
            "plan-review第 1 次寫的review_note"
        );
        let none = json!({"times": 0, "last": null, "stale": false, "latest": false});
        assert_eq!(p["facts"]["review"], none);
    };
    of_plan(&panel(&f, job));
    approve(&f, job);
    until_running(&mut f, job, "implement", 1);
    of_plan(&panel(&f, job));
    until_running(&mut f, job, "code-review", 1);
    let p = panel(&f, job);
    assert_eq!(p["review"], Value::Null);
    assert_eq!(p["summary"]["review_note"], Value::Null);
}

/// 改得少就不審程式的舊表：沒有審查那一頁，次數是 0。
#[test]
fn a_skipped_code_review_shows_no_review_at_all() {
    let mut f = flow("facts-skip", ai(&[]));
    let from = "checks_criteria = true\n# 不寫 when";
    let table = formal("code-change.toml");
    assert_eq!(table.matches(from).count(), 1);
    let when = "when = [{ fact = \"changed_lines\", op = \"gt\", value = 50 }]\n";
    let table = table.replace(from, &format!("{when}{from}"));
    let job = open(&f, &table, 30);
    walk_to(&mut f, job, "approve-merge");
    let p = panel(&f, job);
    assert_eq!(p["review"], Value::Null, "拿審計畫那份頂了");
    assert_eq!(p["summary"]["review_note"], Value::Null);
    let none = json!({"times": 0, "last": null, "stale": false, "latest": false});
    assert_eq!(p["facts"]["review"], none);
}

/// 審不過退回、改完還沒再審：說得出之後又改過；你在合併退回也數得到，照第一次出現的先後。
#[test]
fn changed_after_the_last_review_is_told_and_returns_are_counted_by_whom() {
    let mut f = flow("facts-stale", ai(&[1, 2]));
    let job = open(&f, &formal("code-change.toml"), 61);
    walk_to(&mut f, job, "approve-plan");
    approve(&f, job);
    until_running(&mut f, job, "implement", 2);
    let review = |f: &Flow| panel(f, job)["facts"]["review"].clone();
    let refused = json!({"times": 1, "last": "failed", "stale": false, "latest": false});
    assert_eq!(review(&f), refused, "還沒改完");
    until_running(&mut f, job, "code-review", 2);
    let changed = json!({"times": 1, "last": "failed", "stale": true, "latest": false});
    assert_eq!(review(&f), changed);
    f.until_gate(job, "approve-merge");
    let run = f.row(job).job.status.run().unwrap();
    let note = "欄名改短一點".to_string();
    let seen = f.row(job).version;
    send(&f.h, job, Event::Reject { run, note }, Actor::Web { seen }).unwrap();
    until_running(&mut f, job, "code-review", 4);
    let p = panel(&f, job);
    let changed = json!({"times": 3, "last": "passed", "stale": true, "latest": false});
    assert_eq!(p["facts"]["review"], changed, "過了之後又改過，也要再審");
    let returned = json!([{"by": "審程式", "n": 2}, {"by": "you", "n": 1}]);
    assert_eq!(p["facts"]["returned"], returned);
}

/// 退回次數用完停下：最後一次是不過；你按〔重試〕從寫程式那格重來，也算退回一次。
#[test]
fn stopped_on_a_refusal_then_retry_counts_as_a_return() {
    let mut f = flow("facts-retry", ai(&[1, 2, 3, 4, 5, 6, 7, 8, 9, 10]));
    let job = open(&f, &formal("small-fix.toml"), 61);
    walk_to(&mut f, job, "start-ok");
    approve(&f, job);
    f.stopped_because(job);
    let p = panel(&f, job);
    let ten = json!({"times": 10, "last": "failed", "stale": false, "latest": false});
    assert_eq!(p["facts"]["review"], ten);
    assert_eq!(p["review"]["of"], "code", "不過的那份也看得到");
    let nine = json!([{"by": "審程式", "n": 9}]);
    assert_eq!(p["facts"]["returned"], nine);
    let run = f.row(job).job.status.run().unwrap();
    let seen = f.row(job).version;
    send(&f.h, job, Event::Retry { run }, Actor::Web { seen }).unwrap();
    f.until_gate(job, "approve-merge");
    let returned = json!([{"by": "審程式", "n": 9}, {"by": "retry", "n": 1}]);
    assert_eq!(panel(&f, job)["facts"]["returned"], returned);
}

/// 審程式說不過的那次，逐條結果查得到、停下的卡上看得到；原因照舊是次數用完，不會寫成「看不出來」。
#[test]
fn a_refusal_keeps_its_verdicts_and_still_stops_for_the_same_reason() {
    let mut f = flow("facts-verdicts", |o| {
        let mut a = ai(&[1, 2, 3, 4, 5, 6, 7, 8, 9, 10])(o);
        if o.step_name == "code-review" {
            a.verdict = Some(Verdict::CantTell);
        }
        a
    });
    let job = open(&f, &formal("small-fix.toml"), 61);
    walk_to(&mut f, job, "start-ok");
    approve(&f, job);
    until_running(&mut f, job, "implement", 2);
    let line = &panel(&f, job)["criteria"]["items"][0];
    assert_eq!(line["verdict"], "cant_tell", "退回去改的時候就看得到");
    f.stopped_because(job);
    assert_eq!(
        panel(&f, job)["criteria"]["items"][0]["verdict"],
        "cant_tell"
    );
    let home = data::home(&f.reader(), f.now()).unwrap();
    let detail = &home["jobs"][0]["you"]["detail"];
    assert_eq!(detail["why_stopped"], "used_up");
    assert_eq!(detail["count"], 9);
    assert_eq!(detail["judged"], true);
    let judged = f.sql("SELECT count(*) FROM history WHERE kind = 'judged'");
    assert_eq!(judged, ["0"], "歷史不記：〔做到好〕只認過的那次");
}

/// 審到一半你改了完成條件：不過的那次判的是舊的那份，不存。
#[test]
fn verdicts_on_an_older_version_of_the_criteria_are_not_kept() {
    for edit in [false, true] {
        let db = Rc::new(RefCell::new(PathBuf::new()));
        let place = db.clone();
        let mut f = flow(&format!("facts-version-{edit}"), move |o| {
            // 派工單已經帶著第 1 版出去，交回來之前換成第 2 版。
            if edit && o.step_name == "code-review" {
                let sql = "UPDATE jobs SET version = version + 1, state = json_set(state, '$.criteria.locked.version', 2)";
                let db = Connection::open(&*place.borrow()).unwrap();
                assert_eq!(db.execute(sql, []).unwrap(), 1);
            }
            ai(&[1])(o)
        });
        db.replace(f.db.clone());
        let job = open(&f, &formal("small-fix.toml"), 61);
        walk_to(&mut f, job, "start-ok");
        approve(&f, job);
        until_running(&mut f, job, "implement", 2);
        let kept = f.sql("SELECT returned IS NOT NULL FROM runs WHERE result = 'failed'");
        assert_eq!(kept, [i32::from(!edit).to_string()], "改過條件：{edit}");
    }
}

/// 條數跟鎖住的不一樣就不存：配不到是哪一條。工人那邊先比過原文，這裡是寫進資料檔前的最後一道。
#[test]
fn verdicts_that_do_not_match_the_number_of_criteria_are_not_kept() {
    for (n, kept) in [(1, "1"), (2, "0")] {
        let mut f = flow(&format!("facts-count-{n}"), ai(&[]));
        let job = open(&f, &formal("small-fix.toml"), 61);
        walk_to(&mut f, job, "start-ok");
        approve(&f, job);
        until_running(&mut f, job, "code-review", 1);
        let line = CheckLine {
            verdict: Verdict::NotMet,
            evidence: "沒有總數".to_string(),
            by_checks: None,
        };
        let judged = Some(Judged {
            version: 1,
            checks: vec![line; n],
        });
        let run = f.row(job).job.status.run().unwrap();
        let reason = "少一個測試".to_string();
        let gave = Gave {
            judged,
            ..Gave::default()
        };
        f.h.apply(Act {
            said: Some(Said::Gave(gave)),
            ..Act::new(job, Event::Failed { run, reason }, Actor::Program)
        })
        .unwrap();
        let got = f.sql("SELECT returned IS NOT NULL FROM runs WHERE result = 'failed'");
        assert_eq!(got, [kept], "{n} 條");
    }
}

/// 只數退回寫程式那一步的：計畫被退、寫程式的 AI 自己沒做完你按〔重試〕，都不會改變你要不要合。
#[test]
fn returns_that_are_not_to_the_coder_are_not_counted() {
    let mut f = flow("facts-not-counted", |o| {
        if o.step_name == "plan-review" && o.entry == 1 {
            return Answer::failed("計畫少一塊", full(o));
        }
        let mut a = ai(&[])(o);
        if o.step_name == "implement" && !o.retried {
            a.outcome = Outcome::Broken {
                reason: "逾時".to_string(),
            };
        }
        a
    });
    let job = open(&f, &formal("code-change.toml"), 61);
    walk_to(&mut f, job, "approve-plan");
    assert_eq!(f.times("plan-review"), 2);
    approve(&f, job);
    f.stopped_because(job);
    let run = f.row(job).job.status.run().unwrap();
    let seen = f.row(job).version;
    send(&f.h, job, Event::Retry { run }, Actor::Web { seen }).unwrap();
    f.until_gate(job, "approve-merge");
    assert_eq!(f.times("implement"), 2);
    assert_eq!(panel(&f, job)["facts"]["returned"], json!([]));
}

/// 審過一次、最後一次走到時跳過了：上一輪那份講的不是現在這份程式，不給。
#[test]
fn a_review_from_before_the_step_was_skipped_is_not_shown() {
    let mut f = flow("facts-skipped-later", ai(&[]));
    let job = open(&f, &formal("code-change.toml"), 61);
    walk_to(&mut f, job, "approve-merge");
    assert_eq!(panel(&f, job)["review"]["of"], "code");
    let table = f.reader().frozen(&f.row(job).fingerprint).unwrap().table;
    let step = (table.steps.iter())
        .position(|s| s.id == "code-review")
        .unwrap();
    let why = Skip::CondFalse {
        fact: "changed_lines".to_string(),
    };
    let note = serde_json::to_string(&Note::Skipped { step, why }).unwrap();
    sql(
        &f,
        &format!(
            "INSERT INTO history (job_id, seq, at, version, actor, note) \
             SELECT job_id, max(seq) + 1, at, version, actor, '{note}' FROM history WHERE job_id = {job};"
        ),
    );
    assert_eq!(panel(&f, job)["review"], Value::Null);
}

/// 你沒回、照預設做的題列出題目與選的字；你自己選的不列；選項讀不懂時給存的代號。
/// 同一句題目只看最新那列：AI 重問、都照預設答的只列一次；最新那列是你選的或沿用你的，整題不列。
#[test]
fn only_questions_settled_by_the_default_are_listed() {
    let mut f = flow("facts-default", ai(&[]));
    let job = open(&f, &formal("small-fix.toml"), 61);
    walk_to(&mut f, job, "start-ok");
    let options =
        r#"[{"key":"a","text":"留著，可以切回","outcome":"多佔一份空間","recommended":true}]"#;
    for (q, options, how) in [
        ("舊模型要不要留著？", options, "default"),
        ("欄名用哪個？", options, "chosen"),
        ("排序照什麼？", r#"[{"key":"a"}]"#, "default"),
        ("舊模型要不要留著？", options, "default"),
        ("分隔用什麼？", options, "default"),
        ("分隔用什麼？", options, "chosen"),
    ] {
        sql(
            &f,
            &format!(
                "INSERT INTO questions (job_id, run, question, default_answer, undoable, asked_at, options, answer, answered_as) \
                 VALUES ({job}, 1, '{q}', 'a', 1, 0, '{options}', 'a', '{how}');"
            ),
        );
    }
    let want = json!([{"q": "排序照什麼？", "a": "a"}, {"q": "舊模型要不要留著？", "a": "留著，可以切回"}]);
    assert_eq!(panel(&f, job)["facts"]["defaulted"], want);
}

/// 刪掉的測試：同一個名字只留最後一次說的。
#[test]
fn a_deleted_test_keeps_only_what_was_said_last() {
    let mut one = ai(&[1]);
    let mut f = flow("facts-deleted", move |o| {
        let mut a = one(o);
        if o.step_name == "implement" {
            let why = format!("第 {} 次的理由", o.entry);
            a.form["deleted_tests"] = json!([{"test": "old_total", "why": why}]);
        }
        a
    });
    let job = open(&f, &formal("small-fix.toml"), 61);
    walk_to(&mut f, job, "approve-merge");
    let want = json!([{"test": "old_total", "why": "第 2 次的理由"}]);
    assert_eq!(panel(&f, job)["summary"]["deleted"], want);
}

/// 審程式的 AI 也在表格填了刪掉的測試：不是寫程式的 AI 說的，不放進那一塊。
#[test]
fn a_deleted_test_named_by_the_reviewer_is_not_the_coders_word() {
    let mut f = flow("facts-deleted-by", |o| {
        let mut a = ai(&[])(o);
        if o.step_name == "code-review" {
            a.form["deleted_tests"] = json!([{"test": "old_total", "why": "它刪了沒說"}]);
        }
        a
    });
    let job = open(&f, &formal("small-fix.toml"), 61);
    walk_to(&mut f, job, "start-ok");
    approve(&f, job);
    f.until_gate(job, "approve-merge");
    assert_eq!(panel(&f, job)["summary"]["deleted"], json!([]));
}

/// 換版把寫程式那格改名：認不出是誰說的也照列，不變成「它沒有說刪了哪個」。
#[test]
fn a_deleted_test_from_a_step_that_is_gone_is_still_listed() {
    let mut f = flow("facts-deleted-gone", |o| {
        let mut a = ai(&[])(o);
        if o.step_name == "implement" {
            a.form["deleted_tests"] = json!([{"test": "old_total", "why": "改成算兩種"}]);
        }
        a
    });
    let job = open(&f, &formal("small-fix.toml"), 61);
    walk_to(&mut f, job, "approve-merge");
    let want = json!([{"test": "old_total", "why": "改成算兩種"}]);
    assert_eq!(panel(&f, job)["summary"]["deleted"], want);
    // 換版時認不出的格子改成 10000 加原序號（`apply.rs` 的 `GONE_STEP`）。
    let gone = "UPDATE runs SET step = 10000 + step WHERE run IN (SELECT run FROM lines WHERE name = 'deleted_tests')";
    sql(&f, gone);
    assert_eq!(panel(&f, job)["summary"]["deleted"], want);
}

/// 換版把審程式那格改名：認不出是哪一格交的就不給，不標錯。
#[test]
fn a_review_from_a_step_that_is_gone_is_not_shown() {
    let mut f = flow("facts-renamed", ai(&[]));
    let job = open(&f, &formal("code-change.toml"), 61);
    walk_to(&mut f, job, "approve-merge");
    let reader = f.reader();
    let r = readable(reader.job(job).unwrap().unwrap());
    let walked = reader.walked(&r.row).unwrap();
    let texts = reader.texts_shown(&[job]).unwrap().remove(&job).unwrap();
    let mut table = r.table.unwrap();
    let shown = walked.review_shown(&table, &texts);
    assert!(matches!(shown, Some(ReviewShown { of_code: true, .. })));
    let at = (table.steps.iter())
        .position(|s| s.id == "code-review")
        .unwrap();
    table.steps[at].id = "second-look".to_string();
    assert_eq!(walked.review_shown(&table, &texts), None);
}

/// 歷史很長的工作，面板照樣快：平常幾毫秒，留寬到 200 毫秒，免得機器忙時誤報。
#[test]
fn a_thousand_lines_of_history_do_not_slow_the_panel() {
    let mut f = flow("facts-long", ai(&[]));
    let job = open(&f, &formal("small-fix.toml"), 61);
    walk_to(&mut f, job, "approve-merge");
    // 複製「進格」那筆 1,000 次：走到的格子最多，每一筆都要照步驟表認。
    sql(
        &f,
        &format!(
            "WITH RECURSIVE n(i) AS (SELECT 1 UNION ALL SELECT i + 1 FROM n WHERE i < 1000) \
             INSERT INTO history (job_id, seq, at, version, actor, note) \
             SELECT job_id, (SELECT max(seq) FROM history WHERE job_id = {job}) + i, at, version, actor, note \
             FROM (SELECT * FROM history WHERE job_id = {job} AND kind = 'entered' LIMIT 1), n;"
        ),
    );
    assert!(f.reader().history(job).unwrap().len() > 1_000);
    let fastest = (0..3)
        .map(|_| {
            let began = Instant::now();
            panel(&f, job);
            began.elapsed()
        })
        .min()
        .unwrap();
    assert!(fastest < Duration::from_millis(200), "{fastest:?}");
}

/// 審程式那格順手多交一份「第 N 次的講解」，不管題目有沒有要；第 `missing` 次漏交。
fn explaining(
    mut base: impl FnMut(&Order) -> Answer + 'static,
    missing: u32,
) -> impl FnMut(&Order) -> Answer + 'static {
    move |o| {
        let mut a = base(o);
        if o.step_name == "code-review" && o.entry != missing {
            let one = json!({"kind": "explain", "body": format!("第 {} 次的講解", o.entry)});
            a.form["texts"].as_array_mut().unwrap().push(one);
        }
        a
    }
}

fn reject_merge(f: &Flow, job: JobId) {
    let row = f.row(job);
    let run = row.job.status.run().unwrap();
    let note = "欄名改短一點".to_string();
    let seen = row.version;
    send(&f.h, job, Event::Reject { run, note }, Actor::Web { seen }).unwrap();
}

const KEPT: &str = "SELECT count(*) FROM texts WHERE kind = 'explain'";

/// 標了懂透：審過才有講解；退回重改、還沒重審時給舊的而且標得出是舊的；再審過給新的；再審過卻漏交就說沒有，不拿舊的頂。
#[test]
fn the_explanation_always_belongs_to_the_review_on_the_card() {
    for file in ["code-change.toml", "small-fix.toml"] {
        let mut f = flow(&format!("explain-{file}"), explaining(ai(&[1]), 4));
        let job = open_as(&f, &formal(file), 61, Some("deep"));
        let shown = |f: &Flow| panel(f, job)["explain"].clone();
        let stale = |f: &Flow| panel(f, job)["facts"]["review"]["stale"].clone();
        for _ in 0..3 {
            let Status::WaitingYou { step, .. } = f.until_it_stops(job) else {
                panic!("{file} 沒停在關卡");
            };
            assert_eq!(shown(&f), Value::Null, "{file}：還沒審程式");
            approve(&f, job);
            if ["approve-plan", "start-ok"].contains(&f.step_name(job, step).as_str()) {
                break;
            }
        }
        until_running(&mut f, job, "implement", 2);
        assert_eq!(f.sql(KEPT), ["0"], "{file}：審不過那次的不存");
        assert_eq!(shown(&f), Value::Null, "{file}：退回重改中不提");
        f.until_gate(job, "approve-merge");
        assert_eq!(shown(&f), json!({"text": "第 2 次的講解"}), "{file}");
        assert_eq!(stale(&f), false);
        // 步驟表讓查用詞的格子讀審程式那格時，講解不在要查的裡面：它有黑話不能退回審查。
        let checked = f.reader().to_check(&f.row(job), &["code-review".into()]);
        let checked = checked.unwrap();
        let kinds: Vec<&str> = (checked[0].texts.iter()).map(|(k, _)| k.as_str()).collect();
        assert_eq!(kinds, ["review"], "{file}");

        reject_merge(&f, job);
        until_running(&mut f, job, "code-review", 3);
        assert_eq!(shown(&f), json!({"text": "第 2 次的講解"}), "{file}");
        assert_eq!(stale(&f), true, "{file}：改完還沒重審，畫面靠它標是舊的");
        f.until_gate(job, "approve-merge");
        assert_eq!(shown(&f), json!({"text": "第 3 次的講解"}), "{file}");

        reject_merge(&f, job);
        f.until_gate(job, "approve-merge");
        assert_eq!(shown(&f), json!({"text": null}), "{file}：拿舊的頂了");
        assert_eq!(f.times("code-review"), 4, "{file}：漏交多叫了一次");
    }
}

/// 沒標、標了別的深度：AI 自己多交也不存、面板不提；題目跟標了懂透的只差講解那段，別格的題目都沒有那段。
#[test]
fn only_deep_jobs_are_asked_to_explain() {
    for file in ["code-change.toml", "small-fix.toml"] {
        let mut asked = Vec::new();
        for depth in [None, Some("edit"), Some("deep")] {
            let mut f = flow("explain-only", explaining(ai(&[]), 0));
            let job = open_as(&f, &formal(file), 61, depth);
            walk_to(&mut f, job, "approve-merge");
            let deep = depth == Some("deep");
            assert_eq!(f.sql(KEPT), [i32::from(deep).to_string()], "{depth:?}");
            assert_eq!(panel(&f, job)["explain"].is_null(), !deep, "{depth:?}");
            for (step, _, text) in f.sys.asked.borrow().iter() {
                let here = deep && step == "code-review";
                assert_eq!(text.contains(EXPLAIN_ASK), here, "{depth:?} {step}");
            }
            let root = f.db.parent().unwrap().to_str().unwrap().to_string();
            asked.push(f.asked("code-review", 1).replace(&root, ""));
        }
        assert_eq!(asked[0], asked[1], "{file}");
        assert_eq!(asked[0], asked[2].replace(EXPLAIN_ASK, ""), "{file}");
    }
}

/// AI 說「過」、逐條判定卻有沒達到或看不出來的：程式改判不過，順手交的講解也不存。
#[test]
fn an_explanation_from_a_review_that_did_not_really_pass_is_not_kept() {
    for verdict in [Verdict::NotMet, Verdict::CantTell] {
        let base = move |o: &Order| {
            let mut a = ai(&[])(o);
            if o.step_name == "code-review" {
                a.verdict = Some(verdict);
            }
            a
        };
        let mut f = flow(&format!("explain-{verdict:?}"), explaining(base, 0));
        let job = open_as(&f, &formal("small-fix.toml"), 61, Some("deep"));
        walk_to(&mut f, job, "start-ok");
        approve(&f, job);
        f.stopped_because(job);
        assert!(f.times("code-review") > 0);
        assert_eq!(f.sql(KEPT), ["0"], "{verdict:?}");
        assert_eq!(panel(&f, job)["explain"], Value::Null, "{verdict:?}");
    }
}
