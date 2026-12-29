//! `foreman job takeover`：編輯器裡的 AI 接手一件工作時讀的那一份。
//!
//! 說明與指令是寫給 AI 照做的，所以拿每一種狀態的工作各印一份，裡面每一道指令都在資料檔的副本上真的跑。
//! 邊界：資料檔、指令是真的；沒有工人、沒有控制程式。保護不到：AI 照著談得順不順。
#![allow(clippy::unwrap_used, clippy::expect_used)]

mod store_common;
mod web_common;
mod web_store;

use foreman::store::Actor;
use foreman_core::decide::Event;
use std::path::Path;
use std::process::Command;
use web_common::{repo, section, table, ticked};
use web_store::World;

const EXE: &str = env!("CARGO_BIN_EXE_foreman");
const END: &str = "（接手內容到這裡結束）";

fn takeover(db: &Path, job: &str) -> (Option<i32>, String) {
    let out = Command::new(EXE)
        .args(["job", "takeover", job, "--db"])
        .arg(db)
        .output()
        .unwrap();
    let all = [out.stdout, out.stderr].concat();
    (out.status.code(), String::from_utf8(all).unwrap())
}

/// 兩個標題中間那一段。
fn part<'a>(said: &'a str, title: &str) -> &'a str {
    let from = said.split_once(&format!("\n## {title}\n"));
    let rest = from.map_or("", |(_, rest)| rest);
    rest.split("\n## ").next().unwrap()
}

/// 每一種狀態的工作都接得了手：第一行認得出是哪件、最後一行是固定的結尾；說明裡的指令真的跑得動，工作一個字都沒變。
#[test]
fn every_kind_of_job_can_be_taken_over() {
    let w = World::full("takeover-full");
    let before = dump(&w);
    let copies = w.dir.join("copies");
    std::fs::create_dir_all(&copies).unwrap();
    let readme = std::fs::read_to_string(repo().join("README.md")).unwrap();
    let who = table(
        &section(&readme, "### 誰下的指令收不收"),
        "| 指令 | 你本人 | 編輯器裡的 AI | 工作裡的 AI |",
    );
    let editor_may = |name: &str| {
        let row = |r: &&Vec<String>| ticked(&r[0]).iter().any(|c| c == name);
        who.rows.iter().find(row).map(|r| r[2] == "收")
    };
    let (mut subs, mut bad) = (std::collections::BTreeSet::new(), 0);
    for (key, id) in &w.ids {
        let (code, said) = takeover(&w.db, &id.to_string());
        let first = said.lines().next().unwrap();
        assert!(
            first.starts_with(&format!("接手工作 {id}「")),
            "{key}：{first}"
        );
        assert_eq!(said.lines().last(), Some(END), "{key}：{said}");
        assert!(!said.contains(['{', '\u{1b}']), "{key} 有沒代入的：{said}");
        if first.contains("讀不出來") {
            assert_eq!(code, Some(1), "{key}：{said}");
            bad += 1;
            continue;
        }
        assert_eq!(code, Some(0), "{key}：{said}");
        for (n, c) in said.split('`').skip(1).step_by(2).enumerate() {
            if !c.starts_with(EXE) {
                continue;
            }
            let copy = copies.join(format!("{id}-{n}.db"));
            w.exec_copy(&copy);
            let list = w.dir.join("list.txt");
            std::fs::write(&list, "看得到庫存\n").unwrap();
            let c = c
                .replace(w.db.to_str().unwrap(), copy.to_str().unwrap())
                .replace("<檔>", list.to_str().unwrap())
                .replace("<編號>", &id.to_string())
                .replace("<值>", "true");
            let out = Command::new("sh")
                .args(["-c", &c])
                .env("FOREMAN_TEST_AS", "editor")
                .output()
                .unwrap();
            assert!(out.status.success(), "{key} 跑不成：{c}\n{out:?}");
            let sub = c.split(copy.to_str().unwrap()).nth(1).unwrap().trim();
            let sub = sub.split(' ').next().unwrap().to_string();
            let mut name = format!("job {sub}");
            for flag in ["--set", "--send-back"] {
                if c.contains(flag) {
                    name = format!("{name} {flag}");
                }
            }
            let reads = ["show", "takeover", "blocks"].contains(&sub.as_str());
            assert_eq!(editor_may(&name), (!reads).then_some(true), "{key}：{name}");
            subs.insert(sub);
        }
    }
    assert!(bad > 0, "沒有讀不出來的樣本");
    for want in ["show", "retry", "start", "give", "criteria", "takeover"] {
        assert!(subs.contains(want), "說明裡沒有 job {want}：{subs:?}");
    }
    assert_eq!(before, dump(&w), "接手只讀");
}

/// 停在關卡的印得出那份全文：計畫那關有計畫與審查、合併那關有審查結論，與使用者要按的那幾顆。
#[test]
fn a_gate_shows_what_the_user_is_asked_to_look_at() {
    let w = World::full("takeover-gates");
    let said = |key: &str| takeover(&w.db, &w.ids[key].to_string()).1;
    let plan = said("approve_plan");
    assert!(part(&plan, "計畫全文").contains("- 只做 CSV"), "{plan}");
    let items = part(&plan, "怎樣算做完");
    assert!(
        items.contains("草稿，還沒核准") && items.contains("2. 中文不會變亂碼"),
        "{plan}"
    );
    let how = part(&plan, "怎麼帶使用者談");
    assert!(how.contains("同意按〔核准〕，要改按〔退回重寫〕"), "{how}");
    let merge = said("merge");
    let review = part(&merge, "最近一次審查與檢查");
    assert!(review.contains("審了一輪，沒有剩下的問題。"), "{merge}");
    assert!(
        part(&merge, "怎麼帶使用者談").contains("同意按〔合併〕，要改按〔退回去修〕"),
        "{merge}"
    );
}

/// 接手內容叫使用者按的每一顆，面板上都還叫那個名字。查畫面程式裡畫出按鈕的那一行，不只查那幾個字在不在：
/// 說明文字也會提到按鈕名，改了按鈕、沒改說明時只查字會過。
#[test]
fn every_button_named_is_still_on_the_panel() {
    let buttons = [
        (
            "〔方向對，先做示意圖〕",
            "rows.js",
            "? '方向對，先做示意圖'",
        ),
        (
            "〔方向對，開始寫計畫〕",
            "rows.js",
            "? '方向對，開始寫計畫'",
        ),
        ("〔方向對，往下走〕", "rows.js", ": '方向對，往下走'"),
        ("〔改方向〕", "views.js", "b('B58', '改方向'"),
        ("〔開始〕", "views.js", "b('B57', '開始'"),
        ("〔核准〕", "views.js", "b('B14', '核准'"),
        ("〔退回重寫〕", "views.js", "b('B70', '退回重寫'"),
        (
            "〔示意圖可以，往下做〕",
            "views.js",
            "b('B17', '示意圖可以，往下做'",
        ),
        ("〔送意見〕", "views.js", "b('B18', '送意見'"),
        ("〔談完了〕", "text.js", "ok: '談完了'"),
        ("〔回一句〕", "text.js", "back: '回一句'"),
        ("〔可以〕", "text.js", "ok: '可以'"),
        ("〔退回重做〕", "text.js", "back: '退回重做'"),
        ("〔合併〕", "views.js", "b('B24', settleLabel(job, '合併')"),
        ("〔退回去修〕", "views.js", "b('B26', '退回去修'"),
        ("〔送回去修〕", "views.js", "b('B77', '送回去修'"),
        (
            "〔看過了，推上去〕",
            "views.js",
            "b('B73', '看過了，推上去'",
        ),
        ("〔退回重改〕", "views.js", "b('B77', '退回重改'"),
        (
            "〔這次照樣審完合併〕",
            "views.js",
            "b('B73', '這次照樣審完合併'",
        ),
        ("〔放棄〕", "views.js", "b('B23', '放棄'"),
        ("〔暫停〕", "views.js", "b('B22', '暫停'"),
        ("〔對話〕", "views.js", "key: 'chat', label: '對話'"),
        ("〔摘要〕", "views.js", "key: 'sum', label: '摘要'"),
        (
            "〔複製給編輯器的 AI〕",
            "views.js",
            "on: { click: copy } }, '複製給編輯器的 AI'",
        ),
    ];
    for (name, file, drawn) in buttons {
        let js = std::fs::read_to_string(repo().join("web/js").join(file)).unwrap();
        assert!(js.contains(drawn), "{name} 改名了：{file} 沒有 {drawn}");
    }
    let known: Vec<&str> = buttons.iter().map(|b| b.0).collect();
    for file in ["takeover.rs", "takeover.md"] {
        let text =
            std::fs::read_to_string(repo().join("crates/foreman/src/cmd_job").join(file)).unwrap();
        for piece in text.split('〔').skip(1) {
            let name = format!("〔{}〕", piece.split('〕').next().unwrap());
            assert!(known.contains(&name.as_str()), "{file} 的 {name} 沒有在查");
        }
    }
}

fn dump(w: &World) -> String {
    let sql = "SELECT group_concat(id || ':' || version) || (SELECT count(*) FROM history) || '/' || (SELECT count(*) FROM chat) FROM jobs";
    w.sql.query_row(sql, [], |r| r.get(0)).unwrap()
}

/// 用指令退回的字可能是編輯器裡的 AI 寫的，不能列成使用者的原話；控制字元不帶出來。
#[test]
fn words_sent_by_command_are_not_the_users() {
    let mut w = World::empty("takeover-said");
    let job = w.open("a", "搜尋結果加上庫存", web_store::FLOW, true);
    w.you_said(job, "先做\u{1b}[31m手機版");
    for (by_web, note) in [(true, "網頁退的"), (false, "指令退的")] {
        w.pass(
            job,
            web_store::criteria(&["看得到庫存"]),
            serde_json::json!({}),
        );
        let row = store_common::readable(w.reader.job(job).unwrap().unwrap()).row;
        let (run, seen) = (w.run(job), row.version);
        let actor = if by_web {
            Actor::Web { seen }
        } else {
            Actor::Cli { seen }
        };
        let note = note.to_string();
        w.event(job, Event::Reject { run, note }, actor);
    }
    w.put(
        "job_codes",
        serde_json::json!({"job_id": job, "letter": "C", "num": 1024}),
    );
    // 用真的指令改草稿：印得出動到哪一條，沒動的那條不印。這邊還占著寫入的鎖，所以改在副本上。
    w.pass(
        job,
        web_store::criteria(&["看得到庫存", "手機也看得到"]),
        serde_json::json!({}),
    );
    let seen = store_common::readable(w.reader.job(job).unwrap().unwrap())
        .row
        .version;
    let copy = w.dir.join("copy.db");
    w.exec_copy(&copy);
    let list = w.dir.join("list.txt");
    std::fs::write(&list, "看得到庫存\n沒貨時寫沒貨\n").unwrap();
    let edited = Command::new(EXE)
        .args(["job", "criteria", &job.to_string(), "--why", "手機另外做"])
        .args(["--seen", &seen.to_string(), "--set"])
        .arg(&list)
        .arg("--db")
        .arg(&copy)
        .env("FOREMAN_TEST_AS", "editor")
        .output()
        .unwrap();
    assert!(edited.status.success(), "{edited:?}");
    let (code, said) = takeover(&copy, "c1024");
    assert_eq!(code, Some(0), "{said}");
    assert!(
        said.starts_with("接手工作 C1024「搜尋結果加上庫存」"),
        "{said}"
    );
    let words = part(&said, "使用者說過的話");
    let (mine, cli) = words.split_once("### 用指令下的").expect(words);
    assert!(
        mine.contains("先做") && mine.contains("網頁退的"),
        "{words}"
    );
    assert!(
        !mine.contains("指令退的") && cli.contains("指令退的"),
        "{words}"
    );
    let edit = "改完成條件：拿掉「手機也看得到」、加上「沒貨時寫沒貨」，原因：手機另外做";
    assert!(cli.contains(edit) && !mine.contains(edit), "{words}");
    assert!(!said.contains('\u{1b}'), "{said:?}");
}

#[test]
fn an_unknown_job_is_refused() {
    let w = World::empty("takeover-none");
    for (job, want) in [
        ("T9999", "沒有照做：工作 T9999 不存在"),
        ("9", "沒有照做：工作 9 不存在"),
    ] {
        let (code, said) = takeover(&w.db, job);
        assert_eq!((code, said.trim_end()), (Some(1), want));
    }
}
