//! `foreman job takeover`：編輯器裡的 AI 接手一件工作時讀的那一份。
//!
//! 說明與指令是寫給 AI 照做的，所以拿每一種狀態的工作各印一份，裡面每一道指令都在資料檔的副本上真的跑。
//! 邊界：資料檔、指令是真的；沒有工人、沒有控制程式。保護不到：AI 照著談得順不順。
#![allow(clippy::unwrap_used, clippy::expect_used)]

mod store_common;
mod web_store;

use foreman::store::Actor;
use foreman_core::decide::Event;
use std::path::Path;
use std::process::Command;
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
            subs.insert(
                c.split(copy.to_str().unwrap())
                    .nth(1)
                    .unwrap()
                    .trim()
                    .split(' ')
                    .next()
                    .unwrap()
                    .to_string(),
            );
        }
    }
    assert!(bad > 0, "沒有讀不出來的樣本");
    for want in ["show", "retry", "start", "give", "criteria", "takeover"] {
        assert!(subs.contains(want), "說明裡沒有 job {want}：{subs:?}");
    }
    assert_eq!(before, dump(&w), "接手只讀");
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
    let (code, said) = takeover(&w.db, "c1024");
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
