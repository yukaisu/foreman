//! 剩下的事照一份步驟表真的走：題目、派工單、收結果、存下、停在收尾、`job show` 與 `job list` 印的字。
//!
//! 邊界：AI 是測試的函式，資料檔、巡查、指令是真的。少交時真的工人請它補一輪在 `said_texts.rs`。
//! 保護不到：真的 Claude Code 交不交得齊、分得對不對。
#![allow(clippy::unwrap_used, clippy::expect_used)]

mod flow_common;
mod store_common;

use flow_common::{Answer, Flow, flow};
use foreman::store::{
    Actor, Brief, By, JobId, Move, Publish, SettleAct, SettleHow, Shelf, Words, WrapUp,
};
use foreman_core::decide::{Status, Why};
use foreman_core::table::FileError;
use serde_json::{Value, json};
use std::process::Command;

const WRAP: &str = r#"format = 7
name = "wrap"
title = "收尾"
[[step]]
id = "handoff"
kind = "ai"
prompt = "handoff.md"
gives = ["leftovers"]
[[step]]
id = "wrap-up"
kind = "gate"
title = "收尾"
ask = "wrap_up"
"#;

/// 沒要求交剩下的事（現在平常用的流程）。
const PLAIN: &str = r#"format = 6
name = "plain"
title = "平常"
[[step]]
id = "handoff"
kind = "ai"
prompt = "handoff.md"
[[step]]
id = "ok"
kind = "gate"
title = "看一下"
"#;

fn any(rel: &str) -> Result<String, FileError> {
    Ok(format!("（{rel}）"))
}

fn open(f: &Flow, table: &str) -> JobId {
    f.open(table, &any, &[], Brief::default())
}

fn item(what: &str, kind: &str) -> Value {
    json!({"what": what, "why": "還是舊版面", "kind": kind, "kind_why": "要選", "advice": "照現在的畫面重畫"})
}

fn wraps(s: &Status) -> bool {
    let why = Why::WrapUp;
    matches!(s, Status::WaitingYou { why: w, .. } if *w == why)
}

/// 對資料檔的複本真的跑一次 `foreman job <args>`（帶現在的版本號），不收也算，回印出來的字。
/// 用複本：寫入權在這支測試手上。
fn press(f: &Flow, what: &str, id: JobId, more: &[&str]) -> String {
    let seen = f.row(id).version.to_string();
    let copy = f.root.join(format!("copy-{what}-{seen}.db"));
    let _ = std::fs::remove_file(&copy);
    let conn = rusqlite::Connection::open(&f.db).unwrap();
    conn.execute("VACUUM INTO ?1", [copy.to_str().unwrap()])
        .unwrap();
    let out = Command::new(env!("CARGO_BIN_EXE_foreman"))
        .args(["job", what, &id.to_string(), "--seen", &seen])
        .args(more)
        .arg("--db")
        .arg(&copy)
        .output()
        .unwrap();
    format!(
        "{}{}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    )
}

/// 真的跑一次 `foreman job <args>`，回印出來的字。
fn job(f: &Flow, args: &[&str]) -> String {
    let out = Command::new(env!("CARGO_BIN_EXE_foreman"))
        .arg("job")
        .args(args)
        .arg("--db")
        .arg(&f.db)
        .output()
        .unwrap();
    assert!(out.status.success(), "{out:?}");
    String::from_utf8(out.stdout).unwrap()
}

#[test]
fn a_list_is_kept_shown_and_holds_the_job() {
    let mut f = flow("leftovers", |order| {
        if order.step_name != "handoff" || order.gives.is_empty() {
            return Answer::passed(json!({}));
        }
        let mut taken = item("提示的錯字", "drop");
        taken["drop_as"] = json!("taken");
        taken["by_job"] = json!(1);
        let mut wrong = taken.clone();
        wrong["what"] = json!("沒人在做的事");
        wrong["by_job"] = json!(99);
        Answer::passed(json!({"leftovers": [item("示意圖要不要換", "you"), taken, wrong]}))
    });
    // 第 1 件：同專案、停在關卡等人，算還在做。
    let busy = open(&f, PLAIN);
    let id = open(&f, WRAP);
    assert!(wraps(&f.until_it_stops(id)), "{:?}", f.status(id));

    // 題目：四種怎麼分、沒有就交空的、同專案還在做的只列別件。
    let asked = f.asked("handoff", 1);
    let all = f
        .sys
        .asked
        .borrow()
        .iter()
        .map(|a| a.2.clone())
        .collect::<String>();
    assert!(
        !asked.contains("- 剩下的事：放進 leftovers"),
        "沒要求的格子不提：{asked}"
    );
    for want in [
        "- 剩下的事：放進 leftovers，一件一筆，沒有就交空陣列 []",
        "you（只有五種：改目標或範圍、花錢、退不掉或對外公開、碰到登入權限核准合併、只有使用者本人做得到）",
        "還沒實際試過的不是一件事，寫進 delivered",
        "同專案小事清單上還沒做的：\n",
        "- 工作 1：匯出待辦",
    ] {
        assert!(all.contains(want), "題目少了「{want}」：{all}");
    }
    assert!(!all.contains("- 工作 2："), "不列自己");

    let shown = job(&f, &["show", &id.to_string()]);
    for want in [
        "本週，程式已合併，還有 2 件剩下的事沒處理（第",
        "剩下的事（3 件）：",
        "  1 要你決定：示意圖要不要換",
        "     為什麼：還是舊版面　建議：照現在的畫面重畫",
        "  2 劃掉了：提示的錯字（有人在做：工作 1「匯出待辦」）",
        "  3 AI 建議劃掉：沒人在做的事",
        "     AI 說有人在做，查不到：沒有工作 99",
    ] {
        assert!(shown.contains(want), "少了「{want}」：\n{shown}");
    }
    // 停在收尾的不指去跟 AI 說話：AI 的格子都做完了，送的話沒有下一格會讀到。停在一般關卡的照樣指。
    let runs = foreman::cmd_run::runs_dir(&f.db);
    std::fs::create_dir_all(&runs).unwrap();
    for (n, talk) in [(busy, 1), (id, 0)] {
        let kept = r#"{"format":1,"talks":{"main":"id-main"}}"#;
        std::fs::write(runs.join(format!("j{n}-talks.json")), kept).unwrap();
        let said = job(&f, &["show", &n.to_string()]);
        assert!(said.contains("AI 對話 main：id-main"), "{said}");
        let count = said.matches("要跟這個 AI 說話").count();
        assert_eq!(count, talk, "工作 {n}：\n{said}");
    }

    let row = job(&f, &["list"]);
    let row = row
        .lines()
        .find(|l| l.trim_start().starts_with("2 "))
        .unwrap();
    assert!(row.contains("還有 2 件剩下的事沒處理"), "{row}");
    for text in [shown.as_str(), row] {
        assert!(!text.contains("等你"), "停在收尾不算等你：{text}");
    }

    for item in [1, 3] {
        let how = SettleHow::Done {
            how: Words::new("好了").unwrap(),
        };
        let act = SettleAct {
            item,
            how,
            said: None,
            by: By::Cli,
        };
        f.h.settle(act).unwrap();
    }
    assert_eq!(f.status(id), Status::Done);
    assert!(matches!(
        f.status(busy),
        Status::WaitingYou { .. } | Status::Running { .. }
    ));
}

/// 交空的：直接做完，`job show` 不多印那一段。
#[test]
fn an_empty_list_ends_the_job() {
    let mut f = flow("leftovers-empty", |_| {
        Answer::passed(json!({"leftovers": []}))
    });
    let id = open(&f, WRAP);
    assert_eq!(f.until_it_stops(id), Status::Done);
    assert!(!job(&f, &["show", &id.to_string()]).contains("剩下的事（"));
    assert_eq!(f.sql("SELECT job_id, run FROM leftover_lists"), ["1|1"]);
}

/// 平常的流程多填、填壞都不影響：不存、照樣往下走。
#[test]
fn extra_items_in_a_plain_flow_are_ignored_even_when_broken() {
    let mut broken = item("提示寫錯", "ai");
    broken["advice"] = json!("");
    for (name, list) in [
        ("good", json!([item("示意圖", "you")])),
        ("bad", json!([broken])),
    ] {
        let mut f = flow(&format!("leftovers-plain-{name}"), move |_| {
            Answer::passed(json!({"leftovers": list}))
        });
        let id = open(&f, PLAIN);
        f.until_gate(id, "ok");
        assert!(f.sql("SELECT id FROM leftovers").is_empty(), "{name}");
        f.approve(id);
        assert_eq!(f.status(id), Status::Done, "{name}");
    }
}

/// 不過也收：清單照樣存下來，停在那一格。
#[test]
fn a_failed_handoff_still_hands_over_its_list() {
    let mut f = flow("leftovers-failed", |_| {
        Answer::failed("寫不完", json!({"leftovers": [item("示意圖", "you")]}))
    });
    let id = open(&f, WRAP);
    assert_eq!(f.stopped_because(id), "寫不完");
    assert_eq!(f.sql("SELECT what, state FROM leftovers"), ["示意圖|open"]);
    let wrap_up = store_common::readable(f.reader().job(id).unwrap().unwrap()).wrap_up;
    assert_eq!(wrap_up, None::<WrapUp>, "還沒走到收尾");
    assert!(job(&f, &["show", &id.to_string()]).contains("剩下的事（1 件）："));
}

/// 收尾時按了不收的：印的字要說還有幾件，不能跟現況相反。
#[test]
fn refusals_at_wrap_up_say_how_many_are_left() {
    let mut f = flow("leftovers-refused", |_| {
        Answer::passed(json!({"leftovers": [item("示意圖", "you"), item("提示", "you")]}))
    });
    let id = open(&f, WRAP);
    assert!(wraps(&f.until_it_stops(id)));
    let left = "還有 2 件剩下的事沒處理";
    let has = |out: String, want: &str| assert!(out.contains(want), "少了「{want}」：\n{out}");
    has(press(&f, "approve", id, &[]), "尚有 2 項遺留事項待處理");
    has(press(&f, "reject", id, &["--note", "重做"]), left);
    has(
        press(&f, "drop", id, &["--reason", "不做"]),
        "尚有 2 項遺留事項待處理",
    );

    store_common::move_to(&f.h, id, Move::To(Shelf::Later), Actor::Program).unwrap();
    has(press(&f, "approve", id, &[]), left);
    has(press(&f, "start", id, &[]), left);

    // 都處理完、不在本週：說拉回本週按開始就結束，不說還沒處理完。
    for item in [1, 2] {
        let how = SettleHow::Done {
            how: Words::new("好了").unwrap(),
        };
        let (said, by) = (None, By::Cli);
        let act = SettleAct {
            item,
            how,
            said,
            by,
        };
        f.h.settle(act).unwrap();
    }
    has(
        press(&f, "approve", id, &[]),
        "都處理完了，拉回本週按開始就結束",
    );
    has(press(&f, "start", id, &[]), "走完了");
}

/// 開一件照 `tables[0]` 走、AI 交 `list` 的工作，停在第 `gates` 道關卡（前面的都核准），發布 `tables[1]`，
/// 對複本下 `job switch` 退回到 `to` 那格，回印出來的字。
fn switched(name: &str, list: Vec<Value>, gates: usize, tables: [&str; 2], to: &str) -> String {
    let mut f = flow(name, move |_| {
        Answer::passed(json!({"leftovers": list.clone()}))
    });
    let extra = [("extra", foreman_core::table::Value::Bool(false))];
    let given = if tables[0].contains("[facts.extra]") {
        &extra[..]
    } else {
        &[]
    };
    let id = f.open(tables[0], &any, given, Brief::default());
    f.until_it_stops(id);
    for _ in 1..gates {
        f.approve(id);
        f.until_it_stops(id);
    }
    let publish = Publish {
        snapshot: foreman_core::snapshot::freeze(tables[1], &any).unwrap().0,
        trial: false,
        why: Words::new("改版").unwrap(),
    };
    f.h.publish_table(publish, By::Cli).unwrap();
    let args = ["--to", "1", "--back-to", to, "--why", "試"];
    press(&f, "switch", id, &args)
}

/// 換版成功印的字：停在收尾寫還有幾件；當場做完的不叫人用做不到的指令換回；跟收尾無關、只是後面的格子都跳過而
/// 走完的照樣換得回。
#[test]
fn a_switch_says_where_it_landed_and_whether_it_can_go_back() {
    let look = "[[step]]\nid = \"look\"\nkind = \"gate\"\ntitle = \"先看\"\n";
    let wrap = "[[step]]\nid = \"wrap-up\"";
    let first = WRAP.replace(wrap, &format!("{look}{wrap}"));

    let two = vec![item("示意圖", "you"), item("提示", "ai")];
    let out = switched("switch-two", two, 1, [&first, WRAP], "wrap-up");
    assert!(out.contains("還有 2 件剩下的事沒處理"), "{out}");
    assert!(out.contains("switch-back"), "{out}");

    let out = switched("switch-none", Vec::new(), 1, [&first, WRAP], "wrap-up");
    assert!(out.contains("，走完了（第"), "{out}");
    assert!(out.contains("換不回去"), "{out}");
    assert!(!out.contains("switch-back"), "{out}");

    let last = "[[step]]\nid = \"last\"\nkind = \"gate\"\ntitle = \"最後\"\n";
    let old = format!(
        "format = 2\nname = \"skip\"\ntitle = \"跳過\"\n\
         [facts.extra]\ntype = \"bool\"\ngiven = true\n{look}{last}"
    );
    let new = format!("{old}when = [{{ fact = \"extra\", op = \"eq\", value = true }}]\n");
    let out = switched("switch-skip", Vec::new(), 2, [&old, &new], "last");
    assert!(out.contains("，走完了（第"), "{out}");
    assert!(out.contains("switch-back"), "{out}");
    assert!(!out.contains("換不回去"), "{out}");
}
