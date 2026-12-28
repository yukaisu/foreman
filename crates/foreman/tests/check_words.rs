//! 查黑話那一格（`check-words`）：用了詞表上的詞就退回請 AI 重寫、點名句子；沒過的不給網頁；連三份不過停下。
//!
//! 邊界：步驟表、凍結、巡查、資料檔、題目都是真的（`flow_common`），AI 是測試的函式；詞表用 repo 附的那份。
//! 保護不到：詞表該收哪些詞；真的 AI 照不照原因改。
#![allow(clippy::unwrap_used, clippy::expect_used)]

mod flow_common;
mod store_common;

use flow_common::{Answer, Flow, brief, flow, full};
use foreman::store::JobId;
use foreman_core::table::FileError;

const JARGON: &str = include_str!("../../../examples/tables/style/jargon.txt");

/// 寫計畫 → 查詞（退回最多兩次）→ 核准計畫。
const TABLE: &str = r#"format = 4
name = "t"
title = "t"
[[step]]
id = "plan"
kind = "ai"
prompt = "plan.md"
gives = ["plan"]
[[step]]
id = "words"
kind = "program"
action = "check-words"
script = "jargon.txt"
reads = ["plan"]
on_fail = { back_to = "plan", max = 2 }
[[step]]
id = "ok"
kind = "gate"
title = "核准計畫"
"#;

fn files(rel: &str) -> Result<String, FileError> {
    Ok(if rel == "jargon.txt" {
        JARGON.to_string()
    } else {
        format!("（{rel} 的內容）")
    })
}

/// 第 `n` 次寫的計畫全文是 `bodies[n-1]`，超過的用最後一份；短句都乾淨。
fn writes(name: &str, bodies: &'static [&'static str]) -> Flow {
    flow(name, move |o| {
        let mut form = full(o);
        let n = usize::try_from(o.entry).unwrap().min(bodies.len());
        form["texts"][0]["body"] = bodies[n - 1].into();
        Answer::passed(form)
    })
}

fn open(f: &Flow) -> JobId {
    f.open(TABLE, &files, &[], brief("", "", ""))
}

fn shown(f: &Flow, job: JobId) -> Vec<String> {
    let all = f.reader().texts_shown(&[job]).unwrap();
    let mine = all.get(&job).into_iter().flatten();
    mine.map(|t| t.body.clone()).collect()
}

const DIRTY: &str = "# 計畫\n- 重跑也冪等，不會多做一次。平常的一句\n這層和網頁解耦！";

#[test]
fn jargon_goes_back_to_the_writer_and_stays_off_the_web() {
    let mut f = writes("dirty", &[DIRTY, "重跑不會多做一次"]);
    let job = open(&f);
    f.until_gate(job, "ok");
    assert_eq!(f.times("plan"), 2, "第二份就乾淨，只退一次");
    // 第一次的題目就寫明哪些詞不能用；退回的原因點名句子與詞。
    let first = f.asked("plan", 1);
    assert!(
        first.contains("寫成「白話（詞）」也算用了") && first.contains("冪等、語義"),
        "{first}"
    );
    let again = f.asked("plan", 2);
    for want in [
        "計畫有 2 句用了沒人看得懂的詞，換成平常的講法再交：",
        "- 「重跑也冪等，不會多做一次」用了「冪等」",
        "- 「這層和網頁解耦」用了「解耦」",
    ] {
        assert!(again.contains(want), "少了「{want}」：\n{again}");
    }
    assert_eq!(
        f.sql("SELECT run, words FROM texts ORDER BY run"),
        ["1|failed", "3|passed"],
        "每一份都留著，標查過沒"
    );
    assert_eq!(
        f.sql("SELECT DISTINCT run, words FROM lines ORDER BY run"),
        ["1|failed", "3|passed"]
    );
    assert_eq!(shown(&f, job), ["重跑不會多做一次"]);
}

/// 還沒查、沒過的都不給網頁；乾淨的舊版不會因為新版沒過就跟著不見。
#[test]
fn the_web_only_gets_what_passed() {
    let mut f = writes("shown", &["乾淨的第一份", DIRTY]);
    let table = TABLE.replace(
        "title = \"核准計畫\"",
        "title = \"t\"\nreject_to = \"plan\"",
    );
    let job = f.open(&table, &files, &[], brief("", "", ""));
    f.until_gate(job, "ok");
    assert_eq!(shown(&f, job), ["乾淨的第一份"]);
    let status = f.status(job);
    let seen = f.row(job).version;
    let reject = foreman_core::decide::Event::Reject {
        run: status.run().unwrap(),
        note: "再寫清楚".to_string(),
    };
    let me = foreman::store::Actor::Cli { seen };
    store_common::send(&f.h, job, reject, me).unwrap();
    let reason = f.stopped_because(job);
    assert!(reason.contains("冪等"), "{reason}");
    assert_eq!(shown(&f, job), ["乾淨的第一份"]);
    let lines = f.reader().lines_shown(&[job]).unwrap();
    assert!(lines[&job].iter().all(|l| l.run == 1), "{lines:?}");
}

#[test]
fn the_third_dirty_version_stops_and_waits() {
    let mut f = writes("third", &[DIRTY]);
    let job = open(&f);
    let reason = f.stopped_because(job);
    assert_eq!(f.times("plan"), 3);
    assert!(
        reason.contains("「這層和網頁解耦」用了「解耦」"),
        "{reason}"
    );
    assert_eq!(shown(&f, job), [""; 0]);
}

/// 短句也查，原因寫是哪一句；使用者自己用過的詞、程式碼、「# 實作細節」以下的不算。
#[test]
fn short_lines_are_checked_and_own_words_code_and_details_are_not() {
    let mut f = flow("rules", |o| {
        let mut form = full(o);
        form["texts"][0]["body"] =
            "查 `解耦` 這個字\n```\n賦能\n```\n要處理治理的事\n# 實作細節\n這裡冪等".into();
        if o.entry == 1 {
            form["summary"]["how"] = serde_json::json!(["先加一層", "再做抽象層"]);
        }
        Answer::passed(form)
    });
    let job = f.open(TABLE, &files, &[], brief("把治理的規則寫下來", "", ""));
    f.until_gate(job, "ok");
    assert_eq!(f.times("plan"), 2);
    let again = f.asked("plan", 2);
    assert!(
        again.contains("計畫有 1 句用了")
            && again.contains("- 怎麼做那句「再做抽象層」用了「抽象層」"),
        "{again}"
    );
    let list = again.split("不能用下面這些").nth(1).unwrap();
    assert!(!list.contains("治理"), "使用者寫過的詞不用避開：{list}");
}

/// 沒收尾的 ``` 後面照查；長句截短、最多列 20 句。
#[test]
fn an_unclosed_fence_does_not_hide_the_rest_and_the_list_is_capped() {
    let long = "很長的一句話".repeat(15);
    let body: String = (0..23).map(|_| format!("{long}解耦。")).collect();
    let body: &'static str = Box::leak(format!("```\n{body}").into_boxed_str());
    let bodies: &'static [&'static str] = Box::leak(vec![body, "好"].into_boxed_slice());
    let mut f = writes("long", bodies);
    let job = open(&f);
    f.until_gate(job, "ok");
    let again = f.asked("plan", 2);
    assert!(again.contains("計畫有 23 句用了"), "{again}");
    assert!(again.contains("…」用了「解耦」") && again.contains("- 另外還有 3 句"));
    assert_eq!(again.matches("用了「解耦」").count(), 20);
}

/// 詞表檔壞掉：那格停在沒做完、說哪裡不對，不會每一輪重試；寫計畫的照寫。
#[test]
fn a_broken_word_list_stops_the_step() {
    for (name, list, want) in [
        ("no-end", "# 選詞開始 黑話詞\n冪等\n", "# 選詞結束 黑話詞"),
        ("no-begin", "冪等\n", "# 選詞開始 黑話詞"),
        (
            "empty",
            "# 選詞開始 黑話詞\n# 選詞結束 黑話詞\n",
            "一個詞都沒有",
        ),
    ] {
        let mut f = writes(name, &["好"]);
        let read = |rel: &str| match rel {
            "jargon.txt" => Ok(list.to_string()),
            other => files(other),
        };
        let job = f.open(TABLE, &read, &[], brief("", "", ""));
        let reason = f.stopped_because(job);
        assert!(
            reason.contains("詞表 jargon.txt") && reason.contains(want),
            "{name}：{reason}"
        );
        assert_eq!(shown(&f, job), [""; 0], "{name}：沒查過的不給網頁");
    }
}

/// 資料檔自己擋不認得的字，代號只有這三個加空的。
#[test]
fn the_file_only_takes_the_three_known_marks() {
    let mut f = writes("marks", &["好"]);
    let job = open(&f);
    f.until_gate(job, "ok");
    let conn = rusqlite::Connection::open(&f.db).unwrap();
    for table in ["texts", "lines"] {
        let set = |v: &str| conn.execute(&format!("UPDATE {table} SET words = {v}"), []);
        set("'maybe'").unwrap_err();
        for ok in ["NULL", "'waiting'", "'passed'", "'failed'"] {
            set(ok).unwrap();
        }
    }
}

/// 一格查兩格：乾淨的方向確認照樣給網頁，原因只寫有黑話的計畫。
#[test]
fn one_check_over_two_steps_judges_each_on_its_own() {
    let table = TABLE
        .replace(
            "[[step]]\nid = \"plan\"",
            "[[step]]\nid = \"confirm\"\nkind = \"ai\"\nprompt = \"confirm.md\"\ngives = [\"direction\"]\n[[step]]\nid = \"plan\"",
        )
        .replace("reads = [\"plan\"]", "reads = [\"confirm\", \"plan\"]");
    let mut f = flow("two", |o| {
        let mut form = full(o);
        if o.step_name == "plan" {
            form["texts"][0]["body"] = "重跑也冪等".into();
        }
        Answer::passed(form)
    });
    let job = f.open(&table, &files, &[], brief("", "", ""));
    let reason = f.stopped_because(job);
    assert!(
        reason.starts_with("計畫有 1 句用了") && reason.contains("「重跑也冪等」用了「冪等」"),
        "{reason}"
    );
    assert_eq!(
        f.sql("SELECT kind, words FROM texts WHERE run = 1"),
        ["direction|passed"]
    );
    assert_eq!(shown(&f, job), ["confirm第 1 次寫的direction"]);
}

/// 使用者把完成條件改成用了那個詞、核准過，計畫重寫時照抄：不退回，題目要 AI 逐字照抄那一版。
#[test]
fn copying_what_you_locked_is_not_jargon() {
    let table = TABLE.replace("gives = [\"plan\"]\n", "gives = [\"plan\"]\ngives_criteria = true\n").replace("title = \"核准計畫\"\n", "title = \"核准計畫\"\nask = \"approve_plan\"\nreject_to = \"plan\"\nlocks_criteria = true\n[[step]]\nid = \"last\"\nkind = \"gate\"\ntitle = \"看\"\nreject_to = \"plan\"\n");
    let mut f = flow("locked", move |o| {
        let mut form = full(o);
        let items: Vec<String> = o
            .criteria
            .as_ref()
            .map(|c| c.items.clone())
            .unwrap_or(vec!["重跑不會多做一次".into()]);
        form["texts"][0]["body"] =
            format!("# 計畫\n## 怎麼知道做對了\n- {}\n# 實作細節\n改", items[0]).into();
        let mut a = Answer::passed(form);
        a.criteria = Some(items);
        a
    });
    let job = f.open(&table, &files, &[], brief("", "", ""));
    f.until_gate(job, "ok");
    use foreman_core::decide::{Event, Status};
    let run = |f: &Flow| match f.status(job) {
        Status::WaitingYou { run, .. } => run,
        s => panic!("{s:?}"),
    };
    let web = |f: &Flow| foreman::store::Actor::Web {
        seen: f.row(job).version,
    };
    store_common::send(
        &f.h,
        job,
        Event::SetCriteria {
            items: vec!["重跑也冪等".into()],
            why: "我的講法".into(),
        },
        web(&f),
    )
    .unwrap();
    let r = run(&f);
    store_common::send(&f.h, job, Event::Approve { run: r }, web(&f)).unwrap();
    f.until_gate(job, "last");
    let r = run(&f);
    store_common::send(
        &f.h,
        job,
        Event::Reject {
            run: r,
            note: "重寫".into(),
        },
        web(&f),
    )
    .unwrap();
    f.until_gate(job, "ok");
}

/// 說明卡裡有不能用的詞不退回整格：卡寫壞由工人請 AI 改，改不好留空，不為它重寫計畫。
#[test]
fn jargon_in_the_board_card_does_not_send_the_step_back() {
    let table = TABLE.replace("format = 4", "format = 16").replace(
        "gives = [\"plan\"]",
        "gives = [\"plan\"]\ncard = \"progress\"",
    );
    let mut f = flow("card", |o| {
        assert!(o.card.is_some());
        let mut form = full(o);
        form["summary"]["card"] = serde_json::json!({"progress": "重跑也冪等"});
        Answer::passed(form)
    });
    let job = f.open(&table, &files, &[], brief("", "", ""));
    f.until_gate(job, "ok");
    assert_eq!(f.times("plan"), 1);
    let kept =
        f.sql("SELECT words, json_extract(value, '$.progress') FROM lines WHERE name = 'card'");
    assert_eq!(kept, ["passed|重跑也冪等"]);
}
