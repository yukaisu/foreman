//! `foreman job settled`：談定的事交代去處。檔的寫法對與錯、一行不合格整份不存、同主題印舊的全文、
//! 工作裡的 AI 下的不收。規則本身由 `store_settled.rs` 測，這裡只看指令讀檔、印字與誰能下。
//! 另外看查得到的地方：`foreman mainline settled` 用名字、舊名字、舊代號查與印法，`job show` 那一行。
//!
//! 邊界：真的執行檔、真的資料檔；分好類的那幾列直接寫進資料檔。
#![allow(clippy::unwrap_used, clippy::expect_used)]

mod said_common;
mod store_common;
mod web_store;

use foreman::cmd_job::settled::parse;
use foreman::cmd_job::shell_word;
use foreman::store::said::GaveSettled;
use foreman::store::{Move, SettledGo, SettledLine, SettledWrite, Words};
use said_common::Desk;
use serde_json::json;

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
        "需由使用者在自己的終端機執行 foreman job approve C1024 --seen ",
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
    let say = format!("最後一步的 AI 提交的去處未儲存：{why}");
    let (code, out) = settled(&d, None, "editor");
    assert_eq!(code, Some(0), "{out}");
    let (at, list) = (out.find(&say), out.find("談定的 3 件還沒交代："));
    assert!(at.is_some() && at < list, "原因要排在清單前面：\n{out}");
    let (_, show) = d.run(d.command(&["job", "show", "C1024"], "editor"));
    assert!(show.contains(&format!("{say}。")), "{show}");
    assert_eq!(settled(&d, Some(GOOD), "editor").0, Some(0));
    let (_, out) = settled(&d, None, "editor");
    assert!(!out.contains("未儲存"), "補完了還在說：\n{out}");
    let (_, show) = d.run(d.command(&["job", "show", "C1024"], "editor"));
    assert!(!show.contains("未儲存"), "{show}");
}

fn mainline(d: &Desk, name: &str) -> (Option<i32>, String) {
    d.run(d.command(&["mainline", "settled", name], "editor"))
}

fn show(d: &Desk, job: &str) -> String {
    let (code, out) = d.run(d.command(&["job", "show", job], "editor"));
    assert_eq!(code, Some(0), "{out}");
    out
}

/// 登記 C1024 的主線「工具與流程」，舊看板代號 P9001、舊名字「舊的工具線」。
fn register(w: &web_store::World) {
    w.put("mainlines", json!({"name": "工具與流程", "created_at": 1}));
    let old = json!({"code": "P9001", "label": "舊的工具線", "mainline": "工具與流程"});
    w.put("mainline_olds", old);
}

/// 用主線的名字、舊名字、舊代號查，印的一字不差；`job settled` 主題那行接得出查全文的整行指令，照抄跑得動。
#[test]
fn mainline_settled_by_name_old_name_and_code() {
    let d = Desk::new("settled-main-names", |w, job| {
        said(w, job);
        register(w);
    });
    assert_eq!(settled(&d, Some(GOOD), "editor").0, Some(0));
    let (code, out) = mainline(&d, "工具與流程");
    assert_eq!(code, Some(0), "{out}");
    let want = [
        "主線「工具與流程」定過的事，1 個主題：",
        "搜尋結果的庫存：只顯示有或沒有；沒貨的排最後面",
        "C1024，他說「庫存只要顯示有或沒有就好」「沒貨的就排後面吧」",
    ];
    for w in want {
        assert!(out.contains(w), "少了「{w}」：\n{out}");
    }
    assert!(!out.contains("示範"), "只管這件的不在主線上：\n{out}");
    for name in ["P9001", "舊的工具線"] {
        assert_eq!(mainline(&d, name), (Some(0), out.clone()), "{name}");
    }

    let (_, list) = settled(&d, None, "editor");
    let db = shell_word(d.db.to_str().unwrap());
    let full = format!("foreman mainline settled '工具與流程' --db {db}");
    let line = format!("主線「工具與流程」現在有的主題：搜尋結果的庫存；全文：{full}\n");
    assert!(list.contains(&line), "{list}");
    let ran = std::process::Command::new("sh")
        .args(["-c", &full.replacen("foreman", said_common::EXE, 1)])
        .output()
        .unwrap();
    assert_eq!(String::from_utf8(ran.stdout).unwrap(), out);
}

/// 換掉過一次接在同一行、兩次以上每次一行；他說不要了的主題列在「現在沒有定案」，現在還算數的不在那裡。
#[test]
fn mainline_settled_lists_replaced_and_gone() {
    let d = Desk::new("settled-main-gone", |w, job| {
        let rows = [
            (1, "顯示有幾本", "庫存要顯示有幾本"),
            (2, "只顯示有或沒有", "庫存只要顯示有或沒有就好"),
            (3, "有或沒有，沒貨的排最後", "沒貨的就排在最後面吧"),
            (4, "排序照書名", "排序照書名排就好"),
            (5, "排序照出版日", "排序改成照出版日"),
            (6, "門市代碼放書名旁", "門市代碼放在書名旁邊"),
        ];
        for (n, gist, quote) in rows {
            let sql = "INSERT INTO said_sorted VALUES (?1, ?2, ?2, 'settled', ?3, ?4, 'chat:1#0', ?5, ?5)";
            let at: i64 = 1_798_000_000_000 + i64::from(n) * 86_400_000;
            w.exec(sql, rusqlite::params![job, n, gist, quote, at]);
        }
    });
    for text in [
        "S1 → 寫回主線「庫存」：顯示有幾本\nS4 → 寫回主線「排序」：照書名\nS6 → 寫回主線「門市代碼」：放在書名旁邊",
        "S2 → 寫回主線「庫存」（換掉舊的）：只顯示有或沒有\nS5 → 寫回主線「排序」（換掉舊的）：照出版日",
        "S3 → 寫回主線「庫存」（換掉舊的）：有或沒有，沒貨的排最後面",
    ] {
        let (code, out) = settled(&d, Some(text), "editor");
        assert_eq!(code, Some(0), "{text}\n{out}");
    }
    // 他把門市代碼那條改成不要了。
    let conn = rusqlite::Connection::open(&d.db).unwrap();
    let sql = "INSERT INTO said_sorted VALUES (?1, 7, 6, 'dropped', '', '門市代碼那個不要了', 'chat:1#1', ?2, ?2)";
    conn.execute(sql, rusqlite::params![d.job, 1_798_900_000_000_i64])
        .unwrap();

    let (code, out) = mainline(&d, "工具與流程");
    assert_eq!(code, Some(0), "{out}");
    let (now, gone) = out.split_once("現在沒有定案的主題").unwrap();
    let want = [
        "主線「工具與流程」定過的事，2 個主題：\n排序：照出版日\n",
        "他說「排序改成照出版日」\n  換掉過 1 次：照書名（",
        "庫存：有或沒有，沒貨的排最後面\n",
        "他說「沒貨的就排在最後面吧」\n  換掉過 2 次：\n    只顯示有或沒有（",
        "C1024）\n    顯示有幾本（",
    ];
    for w in want {
        assert!(now.contains(w), "少了「{w}」：\n{out}");
    }
    assert!(!now.contains("門市代碼"), "{out}");
    assert!(
        gone.starts_with("（以前有過，後來他改口了）：\n  門市代碼：以前是 放在書名旁邊（"),
        "{out}"
    );
    assert_eq!(gone.lines().count(), 2, "現在還算數的不列：\n{out}");
}

/// 打錯名字：說沒有這條、怎麼查有哪些，結束碼 1。登記名單外的名字有定案照列、標題註明；名單內沒有定案的結束碼 0。
#[test]
fn mainline_settled_unknown_and_unlisted() {
    let d = Desk::new("settled-main-odd", |w, _| {
        let odd = w.open_with(
            "odd",
            "門市頁加上地圖",
            web_store::FLOW,
            false,
            |j| {
                j.stream = Words::new("舊的找書線");
            },
        );
        let sql = "INSERT INTO said_sorted VALUES (?1, 1, 1, 'settled', '地圖用門市座標', '地圖就用門市的座標', 'chat:1#0', ?2, ?2)";
        w.exec(sql, rusqlite::params![odd, 1_797_000_000_000_i64]);
        let lines = vec![SettledLine {
            line: 1,
            said: vec![1],
            to: SettledGo::Main {
                topic: "地圖".to_string(),
                body: "用門市座標".to_string(),
                replace: false,
            },
        }];
        w.h.settle_to(SettledWrite { job: odd, lines }).unwrap();
        register(w);
    });
    let (code, out) = mainline(&d, "工具與留程");
    assert_eq!(code, Some(1), "{out}");
    let db = shell_word(d.db.to_str().unwrap());
    let want = format!("沒有「工具與留程」這條主線：foreman mainline list --db {db} 看有哪些\n");
    assert_eq!(out, want);

    let (code, out) = mainline(&d, "舊的找書線");
    assert_eq!(code, Some(0), "{out}");
    let head = "主線「舊的找書線」（不在登記的清單裡）定過的事，1 個主題：\n地圖：用門市座標\n";
    assert!(out.starts_with(head), "{out}");

    let (code, out) = mainline(&d, "工具與流程");
    assert_eq!(
        (code, out.as_str()),
        (Some(0), "主線「工具與流程」還沒有定過的事。\n")
    );
}

/// `job show` 只印一行：件數對、全文去哪看；只有還在談的不印；併進別件的那件印去處看哪件。
#[test]
fn job_show_has_one_settled_line() {
    let d = desk("settled-show");
    let db = shell_word(d.db.to_str().unwrap());
    let line = |left: usize, main: usize, here: usize| {
        format!(
            "談定的事：還沒交代 {left} 件、寫回主線 {main} 件、只管這件 {here} 件；全文見 foreman job settled C1024 --db {db}\n"
        )
    };
    assert!(
        show(&d, "C1024").contains(&line(3, 0, 0)),
        "{}",
        show(&d, "C1024")
    );
    assert_eq!(settled(&d, Some(GOOD), "editor").0, Some(0));
    let out = show(&d, "C1024");
    assert!(out.contains(&line(0, 2, 1)), "{out}");
    assert_eq!(out.matches("談定的事").count(), 1, "{out}");

    let talking = Desk::new("settled-show-talking", |w, job| {
        let sql = "INSERT INTO said_sorted VALUES (?1, 1, 1, 'talking', '手機版要不要先做', '手機版我再想想', 'chat:1#0', 1, 1)";
        w.exec(sql, [job]);
    });
    let out = show(&talking, "C1024");
    assert!(!out.contains("談定的事"), "{out}");

    let merged = Desk::new("settled-show-merged", |w, job| {
        said(w, job);
        let into = w.open_with("into", "門市的庫存", web_store::FLOW, false, |_| {});
        w.put(
            "job_codes",
            json!({"job_id": into, "letter": "C", "num": 1030}),
        );
        w.mv(job, Move::MergeInto { into });
    });
    let out = show(&merged, "C1024");
    let db = shell_word(merged.db.to_str().unwrap());
    let want =
        format!("談定的事：這件已經換成 C1030，去處看那件：foreman job settled C1030 --db {db}\n");
    assert!(out.contains(&want), "{out}");
}

/// 一起交代的別條被他改了：別條都還要交代時一起重交；都不用交代時只叫這條；混合時只列還在名單上的。
#[test]
fn left_lines_names_only_what_is_still_left() {
    use foreman::cmd_job::settled::left_lines;
    use foreman::store::{Lapse, Lapsed};
    let with = |n: i64, others: Vec<i64>| Lapsed {
        n,
        topic: Some("搜尋結果的庫存".to_string()),
        why: Lapse::WithChanged(others),
    };
    for (left, lapsed, want) in [
        (
            vec![1, 2],
            with(1, vec![2]),
            "S1 跟 S2 是一起交代的「搜尋結果的庫存」，S2 他改過了，要一起重新交代",
        ),
        (
            vec![1],
            with(1, vec![2]),
            "S1 跟 S2 是一起交代的「搜尋結果的庫存」，S2 他改過了、現在不用交代，S1 要重新交代",
        ),
        (
            vec![2, 3],
            with(3, vec![1, 2]),
            "S3 跟 S1、S2 是一起交代的「搜尋結果的庫存」，S1、S2 他改過了，S2、S3 要一起重新交代",
        ),
    ] {
        let out = left_lines(&left, &[lapsed], "看");
        assert_eq!(out.last().map(String::as_str), Some(want), "{left:?}");
    }
    assert!(left_lines(&[], &[with(1, vec![2])], "看").is_empty());
}

/// 一條主線都還沒登記過時分不出打錯：照「還沒有定過的事」回 0（README 寫的例外）。
#[test]
fn mainline_settled_before_any_is_registered() {
    let d = desk("settled-main-none");
    let (code, out) = mainline(&d, "工具與留程");
    assert_eq!(
        (code, out.as_str()),
        (Some(0), "主線「工具與留程」還沒有定過的事。\n")
    );
}

/// 從舊看板抄來的（用舊代號登記到這條主線）：印哪天、「舊看板」與出處寫的線、出處原文；
/// 出處沒寫日期印「日期沒寫」，抓不到線就寫主線代號，出處是空的寫「出處沒寫」。
#[test]
fn mainline_settled_shows_where_a_board_row_came_from() {
    let d = Desk::new("settled-main-board", |w, _| {
        register(w);
        let sql = "INSERT INTO mainline_settled (job_id, topic, key, body, at, board, source, said_at, fp) \
             VALUES (NULL, ?1, ?2, ?3, 9, 'P9001', ?4, ?5, ?6)";
        // 2026-11-16 23:59:59.999（台北）。
        let day: Option<i64> = Some(1_794_844_799_999);
        let src = "線 T12，2026-11-16，使用者原話「照書名」";
        w.exec(
            sql,
            rusqlite::params!["排序", "排序", "照書名", src, day, "a"],
        );
        w.exec(
            sql,
            rusqlite::params!["分頁", "分頁", "一頁二十本", "", None::<i64>, "b"],
        );
    });
    let (code, out) = mainline(&d, "工具與流程");
    assert_eq!(code, Some(0), "{out}");
    let want = [
        "排序：照書名\n  11/16，舊看板 T12，出處：線 T12，2026-11-16，使用者原話「照書名」\n",
        "分頁：一頁二十本\n  日期沒寫，舊看板 P9001，出處沒寫\n",
    ];
    for w in want {
        assert!(out.contains(w), "少了「{w}」：\n{out}");
    }
}

/// 照討論的步驟表開 C1024，分好那四條，走到寫結論交了這份去處、停在看結論（`then`：交件之後、複製資料檔之前還要做什麼）。
fn at_conclusion(
    test: &str,
    lines: Vec<(Vec<i64>, SettledGo)>,
    then: impl FnOnce(&web_store::World, foreman::store::JobId),
) -> Desk {
    Desk::with(test, web_store::TOPIC_SEEN, |w, job| {
        said(w, job);
        w.give(job, "take", "先不要換", Vec::new());
        w.approve(job);
        // 分好的那四列 seq 就是 S 幾（`said`）。
        let gave = (lines.into_iter())
            .map(|(ns, to)| GaveSettled {
                said: ns.iter().map(|&n| (n, n)).collect(),
                rows: Vec::new(),
                to,
            })
            .collect();
        w.conclude(job, "先不換引擎。", gave, 1);
        then(w, job);
    })
}

fn stock() -> SettledGo {
    SettledGo::Main {
        topic: "搜尋結果的庫存".to_string(),
        body: "只顯示有或沒有；沒貨的排最後面".to_string(),
        replace: false,
    }
}

fn demo() -> SettledGo {
    SettledGo::Here {
        why: "只有這次示範用".to_string(),
    }
}

const AT_CLOSE: &str = "：結論那段有寫，按〔接受結論〕就寫進去";

/// 停在看結論、結論那段蓋住全部還沒交代的條：`job settled` 每條標「按〔收掉〕就寫進去」、不叫人交代，`job show` 也不接；
/// 只蓋住一部分時「交代」照印、註明標了的不用。
#[test]
fn settle_at_close_job_settled_marks_what_closing_writes() {
    let d = at_conclusion(
        "settled-cli-close-all",
        vec![(vec![1, 2], stock()), (vec![3], demo())],
        |_, _| {},
    );
    let (code, out) = settled(&d, None, "editor");
    assert_eq!(code, Some(0), "{out}");
    let marked = out.lines().filter(|l| l.ends_with(AT_CLOSE)).count();
    assert_eq!(marked, 3, "{out}");
    assert!(!out.contains("--file"), "全都標了還叫人交代：\n{out}");
    let shown = show(&d, "C1024");
    assert!(
        shown.contains(
            "尚有 3 項已定案事項未交代：結論最後一段已寫明其中 3 項的去處，按〔接受結論〕即寫入"
        ),
        "{shown}"
    );
    assert!(!shown.contains("--file"), "{shown}");

    let d = at_conclusion("settled-cli-close-some", vec![(vec![1], demo())], |_, _| {});
    let (_, out) = settled(&d, None, "editor");
    let marked: Vec<&str> = out.lines().filter(|l| l.ends_with(AT_CLOSE)).collect();
    assert!(marked.len() == 1 && marked[0].starts_with("  S1 "), "{out}");
    assert!(
        out.contains("交代（標「按〔接受結論〕就寫進去」的不用）："),
        "{out}"
    );
    assert!(show(&d, "C1024").contains("--file"));
}

/// 按〔收掉〕前編輯器先交代了 S1（AI 那份 S1、S2 同一行）：收掉後 `job settled`、`job show` 都說 AI 那段有幾條沒寫進去。
#[test]
fn settle_at_close_job_settled_says_what_closing_skipped() {
    let d = at_conclusion(
        "settled-cli-close-skip",
        vec![(vec![1, 2], stock()), (vec![3], demo())],
        |w, job| {
            w.at(2_990);
            let first = SettledLine {
                line: 1,
                said: vec![1],
                to: demo(),
            };
            let lines = vec![first];
            w.h.settle_to(SettledWrite { job, lines }).unwrap();
            w.close_conclusion(job);
        },
    );
    let say = "結論最後一段是按〔接受結論〕前 AI 提交的，有 1 條未寫入（S2），以此處所列為準";
    let (_, out) = settled(&d, None, "editor");
    assert!(out.contains(say), "{out}");
    assert!(out.contains("談定的 1 件還沒交代："), "{out}");
    assert!(
        !out.contains(AT_CLOSE),
        "收掉了還在說按〔接受結論〕：\n{out}"
    );
    assert!(show(&d, "C1024").contains(&format!("{say}。")));
}
