//! `foreman job settled`：談定的事交代去處。檔的寫法對與錯、一行不合格整份不存、同主題印舊的全文、
//! 工作裡的 AI 下的不收。規則本身由 `store_settled.rs` 測，這裡只看指令讀檔、印字與誰能下。
//!
//! 邊界：真的執行檔、真的資料檔；分好類的那幾列直接寫進資料檔。
#![allow(clippy::unwrap_used, clippy::expect_used)]

mod said_common;
mod store_common;
mod web_store;

use foreman::cmd_job::settled::parse;
use foreman::store::{Move, SettledGo, SettledLine, SettledWrite, Words};
use said_common::Desk;

/// 一件 C1024，他談定了三條、還在談一條。
fn desk(test: &str) -> Desk {
    Desk::new(test, said)
}

/// C1024 分好的那四條。
fn said(w: &mut web_store::World, job: foreman::store::JobId) {
    let rows = [
        (
            1,
            "settled",
            "庫存只顯示有或沒有",
            "庫存只要顯示有或沒有就好",
        ),
        (2, "settled", "沒貨的書排在最後面", "沒貨的就排後面吧"),
        (3, "settled", "示範用 12/20 的資料", "這次先拿 12/20 的就好"),
        (4, "talking", "手機版要不要先做", "手機版我再想想"),
    ];
    for (n, kind, gist, quote) in rows {
        let sql = "INSERT INTO said_sorted VALUES (?1, ?2, ?2, ?3, ?4, ?5, 'chat:1#0', ?6, ?6)";
        let at: i64 = 1_798_000_000_000 + i64::from(n) * 60_000;
        w.exec(sql, rusqlite::params![job, n, kind, gist, quote, at]);
    }
}

fn settled(d: &Desk, text: Option<&str>, who: &str) -> (Option<i32>, String) {
    let mut args = vec![
        "job".to_string(),
        "settled".to_string(),
        "C1024".to_string(),
    ];
    if let Some(text) = text {
        let file = d.w.dir.join("去處.md");
        std::fs::write(&file, text).unwrap();
        args.extend(["--file".to_string(), file.to_str().unwrap().to_string()]);
    }
    let args: Vec<&str> = args.iter().map(String::as_str).collect();
    d.run(d.command(&args, who))
}

fn count(d: &Desk) -> i64 {
    let conn = rusqlite::Connection::open(&d.db).unwrap();
    conn.query_row("SELECT count(*) FROM settled_to", [], |r| r.get(0))
        .unwrap()
}

const GOOD: &str = "S1、S2 → 寫回主線「搜尋結果的庫存」：只顯示有或沒有；沒貨的排最後面\n\nS3 → 只管這件：只有這次示範用這一天的資料\n";

/// 先列還沒交代的與怎麼寫，照著寫一份就收；之後列得出各去了哪裡，主線查得到。
#[test]
fn listing_then_settling_from_a_file() {
    let d = desk("settled-cli");
    let (code, out) = settled(&d, None, "editor");
    assert_eq!(code, Some(0), "{out}");
    for want in [
        "談定的 3 件還沒交代：",
        "  S1 庫存只顯示有或沒有（",
        "「庫存只要顯示有或沒有就好」）",
        "主線「工具與流程」現在沒有定過的主題。",
        "交代：foreman job settled C1024 --file <檔> --db ",
        "S1、S2 → 寫回主線「主題」：內容",
    ] {
        assert!(out.contains(want), "少了「{want}」：\n{out}");
    }
    assert!(!out.contains("S4"), "還在談的不用交代：\n{out}");

    let (code, out) = settled(&d, Some(GOOD), "editor");
    assert_eq!(code, Some(0), "{out}");
    assert_eq!(
        out.trim(),
        "記好了：寫回 工具與流程 1 條，只管這件 1 條。都交代了。"
    );
    let (_, out) = settled(&d, None, "editor");
    for want in [
        "寫回主線的：\n  S1、S2 →「搜尋結果的庫存」：只顯示有或沒有；沒貨的排最後面",
        "只管這件的：\n  S3：只有這次示範用這一天的資料",
        "主線「工具與流程」現在有的主題：搜尋結果的庫存",
    ] {
        assert!(out.contains(want), "少了「{want}」：\n{out}");
    }
    assert!(!out.contains("還沒交代"), "{out}");
}

/// 同主題已經有、沒寫換掉：不收，印舊的全文；一行不合格整份都沒寫進去。
#[test]
fn the_same_topic_shows_the_old_text_and_nothing_is_kept() {
    let d = desk("settled-cli-same");
    settled(
        &d,
        Some("S1 → 寫回主線「搜尋結果的庫存」：顯示有幾本"),
        "editor",
    );
    let before = count(&d);
    let text = "S3 → 只管這件：只有這次\nS2 → 寫回主線「搜尋結果的庫存」：沒貨的排最後面";
    let (code, out) = settled(&d, Some(text), "editor");
    assert_eq!(code, Some(1), "{out}");
    assert!(
        out.contains("第 2 行：主線「工具與流程」已經有「搜尋結果的庫存」：顯示有幾本（"),
        "{out}"
    );
    assert!(
        out.contains("C1024）。要換掉就寫成「寫回主線「搜尋結果的庫存」（換掉舊的）：…」"),
        "{out}"
    );
    assert!(out.contains("；整份都沒有存"), "{out}");
    assert_eq!(count(&d), before, "第 1 行也沒存");

    let replace = "S2 → 寫回主線「搜尋結果的庫存」（換掉舊的）：沒貨的排最後面";
    assert_eq!(settled(&d, Some(replace), "editor").0, Some(0));
}

/// 檔寫錯：說是哪一行、兩種寫法怎麼寫，什麼都沒寫。
#[test]
fn a_wrong_file_says_which_line_and_how() {
    let d = desk("settled-cli-wrong");
    for (text, want) in [
        (
            "S1 寫回主線「庫存」：x",
            "第 1 行看不懂：S1 寫回主線「庫存」：x\n一行一條：",
        ),
        ("S1 → 定了：x", "第 1 行看不懂"),
        ("\nS1 → 只管這件：x\n1 → 只管這件：x", "第 3 行看不懂"),
        ("S1 → 只管這件：", "第 1 行：理由是空的"),
        ("", "這份檔是空的"),
    ] {
        let (code, out) = settled(&d, Some(text), "editor");
        assert_eq!(code, Some(2), "{text}\n{out}");
        assert!(out.contains(want), "{text}\n{out}");
    }
    assert_eq!(count(&d), 0);

    let lines = parse("- S1,S2 → 寫回主線「 庫存 」(換掉舊的)：有或沒有").unwrap();
    assert_eq!(lines[0].said, [1, 2]);
    let want = SettledGo::Main {
        topic: "庫存".to_string(),
        body: "有或沒有".to_string(),
        replace: true,
    };
    assert_eq!(lines[0].to, want);
}

/// 工作裡的 AI 下的不收；你本人、編輯器裡的 AI 收。
#[test]
fn a_job_ai_may_not_settle() {
    let d = desk("settled-cli-who");
    let (code, out) = settled(&d, Some(GOOD), "job");
    assert_eq!(code, Some(2), "{out}");
    assert!(out.starts_with("不收：這是工作裡的 AI"), "{out}");
    assert_eq!(count(&d), 0);
    assert_eq!(settled(&d, Some(GOOD), "person").0, Some(0));
}

/// 另一件在自己的主線（門市主線）談定、寫回之後併進 C1024：接在 S4 後面成了 S5，算交代過；
/// 列出時標出它留在門市主線，免得 AI 以為寫在這件的主線上、又重新交代一次。這件自己主線上的不標。
#[test]
fn one_merged_from_its_own_mainline_is_marked() {
    let d = Desk::new("settled-cli-merged", |w, job| {
        said(w, job);
        let own = w.open_with("own", "門市的庫存", web_store::FLOW, false, |j| {
            j.stream = Words::new("門市主線");
        });
        let sql = "INSERT INTO said_sorted VALUES (?1, 1, 1, 'settled', '顯示有幾本', '要顯示有幾本', 'chat:1#0', ?2, ?2)";
        w.exec(sql, rusqlite::params![own, 1_797_000_000_000_i64]);
        let lines = vec![SettledLine {
            line: 1,
            said: vec![1],
            to: SettledGo::Main {
                topic: "搜尋結果的庫存".to_string(),
                body: "顯示有幾本".to_string(),
                replace: false,
            },
        }];
        w.h.settle_to(SettledWrite { job: own, lines }).unwrap();
        w.mv(own, Move::MergeInto { into: job });
    });
    let (code, out) = settled(&d, None, "editor");
    assert_eq!(code, Some(0), "{out}");
    let mark = "寫回主線的：\n  S5 → 主線「門市主線」的「搜尋結果的庫存」：顯示有幾本\n    （併進前在那條寫的；他沒說要搬就不要重新交代）";
    assert!(out.contains(mark), "{out}");
    assert!(
        out.contains("談定的 3 件還沒交代："),
        "S5 不算還沒交代：\n{out}"
    );

    let text = "S1、S2 → 寫回主線「首頁的庫存」：只顯示有或沒有\nS3 → 只管這件：只有這次示範用";
    assert_eq!(settled(&d, Some(text), "editor").0, Some(0));
    let (_, out) = settled(&d, None, "editor");
    assert!(
        out.contains("  S1、S2 →「首頁的庫存」：只顯示有或沒有\n"),
        "這件自己主線上的不標：\n{out}"
    );
    assert!(out.contains(mark), "{out}");
}

/// 停在收尾、沒交過剩事清單：交代完不會跟著結束，存完那句要說還要他在終端機核准，不能只說「都交代了」。
#[test]
fn the_last_one_settled_without_a_list_says_who_ends_it() {
    let d = Desk::with("settled-no-list", web_store::WRAP_FLOW, |w, job| {
        said(w, job);
        w.exec("DELETE FROM said_sorted WHERE kind = 'talking'", []);
        let wrap = r#"{"kind":"waiting_you","step":1,"run":9,"why":{"kind":"wrap_up"}}"#;
        let sql = format!(
            "UPDATE jobs SET state = json_set(state, '$.status', json('{wrap}')), version = version + 1 WHERE id = ?1"
        );
        w.exec(&sql, [job]);
    });
    let (code, out) = settled(&d, Some(GOOD), "editor");
    assert_eq!(code, Some(0), "{out}");
    for want in [
        "都交代了。",
        "要使用者在自己的終端機下 foreman job approve C1024 --seen ",
    ] {
        assert!(out.contains(want), "少了「{want}」：\n{out}");
    }
    assert!(
        !out.contains("跟著結束"),
        "沒交過清單的不會自己結束：\n{out}"
    );
}

/// 最後一格的 AI 交的去處沒存進去：`job settled` 列還沒交代的之前、`job show` 接下來會怎樣那句前面都印原因；補完就不印。
#[test]
fn settle_at_end_a_refused_hand_in_says_why() {
    let why = "第 1 行：主線「工具與流程」已經有「搜尋結果的庫存」";
    let d = Desk::new("settled-cli-refused", |w, job| {
        said(w, job);
        let sql = "INSERT INTO settled_wait (job_id, run, lines, seqs, at, since, done_at, refused) \
             VALUES (?1, 1, '[]', '{}', 2, 1, 2, ?2)";
        w.exec(sql, rusqlite::params![job, why]);
    });
    let say = format!("最後一格的 AI 交的去處沒存進去：{why}");
    let (code, out) = settled(&d, None, "editor");
    assert_eq!(code, Some(0), "{out}");
    let (at, list) = (out.find(&say), out.find("談定的 3 件還沒交代："));
    assert!(at.is_some() && at < list, "原因要排在清單前面：\n{out}");
    let (_, show) = d.run(d.command(&["job", "show", "C1024"], "editor"));
    assert!(show.contains(&format!("{say}。")), "{show}");
    assert_eq!(settled(&d, Some(GOOD), "editor").0, Some(0));
    let (_, out) = settled(&d, None, "editor");
    assert!(!out.contains("沒存進去"), "補完了還在說：\n{out}");
    let (_, show) = d.run(d.command(&["job", "show", "C1024"], "editor"));
    assert!(!show.contains("沒存進去"), "{show}");
}
