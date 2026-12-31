//! 哪些算使用者在編輯器裡親手打的（`typed.rs`）、怎麼切成一句一句、「還沒分的」從哪一則算起。
//!
//! 邊界：對話紀錄是這裡自己寫的樣本，經過真的 `foreman job said` 讀。保護不到：Claude Code 換了紀錄的寫法
//! （那時一句都認不出來，指令會講原因、不會放行）。
#![allow(clippy::unwrap_used, clippy::expect_used)]

mod said_common;
mod store_common;
mod web_store;

use said_common::{Desk, TALK};
use serde_json::{Value, json};

fn desk(test: &str) -> Desk {
    let d = Desk::new(test, |_, _| {});
    d.says("接手 C1024");
    d
}

/// 每一種紀錄各一則：只有他親手打的列得出來、引得到。
#[test]
fn only_what_the_user_typed_counts() {
    let d = desk("typed-kinds");
    let with = |text: &str, edit: &dyn Fn(&mut Value)| {
        let mut line = d.typed(text);
        edit(&mut line);
        d.raw(&format!("{line}\n"));
    };
    let blocks = json!([{"type": "text", "text": "圖上這一排改成兩欄"}, {"type": "image"}]);
    with("", &|l| l["message"]["content"] = blocks.clone());
    // 趁 AI 忙時打的，存成排隊訊息。
    let queued = |mode: &str, text: &str| {
        let attachment = json!({"type": "queued_command", "commandMode": mode, "prompt": text, "origin": {"kind": "human"}});
        with("", &|l| {
            l["type"] = json!("attachment");
            l["attachment"] = attachment.clone();
        });
    };
    queued("prompt", "排隊打的這句也要算進去");
    queued("task-notification", "背景工作做完的通知不算");
    with("工具印的結果不是他說的", &|l| {
        l["origin"] = json!({"kind": "tool"})
    });
    with("系統補的說明不是他說的", &|l| {
        l["isMeta"] = json!(true)
    });
    with("小幫手那邊的不是他說的", &|l| {
        l["isSidechain"] = json!(true)
    });
    with("按下去的建議句不是他打的", &|l| {
        l["promptSource"] = json!("suggestion_accepted")
    });
    d.says("你是 wf spawn 派出的背景 session，做完就收");
    d.says("（網頁）核准這份計畫給他開工");
    d.says("（排程）每週一整理一次清單");
    assert_eq!(d.loose(), ["圖上這一排改成兩欄", "排隊打的這句也要算進去"]);
    let said = d.refused("- 「背景工作做完的通知不算」→ 定了：通知");
    assert!(said.contains("不是使用者說過的話"), "{said}");
}

/// 背景對話的第一則是派它的程式寫的，之後他自己打的才算。
#[test]
fn the_first_message_of_a_background_talk_is_not_his() {
    let d = Desk::new("typed-bg", |_, _| {});
    for text in ["C1024 幫我把這件做完再回報", "庫存只要寫有或沒有"] {
        let mut line = d.typed(text);
        line["sessionKind"] = json!("bg");
        d.raw(&format!("{line}\n"));
    }
    d.says("C1024 的排序照舊就好");
    assert_eq!(d.loose(), ["C1024 的排序照舊就好"]);
    d.sort("- 「庫存只要寫有或沒有」→ 定了：庫存寫有或沒有");
}

/// 切成一句一句：換行與句尾標點都切；引用別人的行、貼上的內容不是他說的。
#[test]
fn a_message_is_cut_into_sentences() {
    let d = desk("typed-cut");
    d.says(
        "庫存只要顯示有或沒有就好。沒貨的要不要排後面呢？\n> 你原本寫的這段不是我說的\n\
         <pasted_content id=\"a\">貼上來的這段不是我說的</pasted_content>\n門市代碼那個我知道了",
    );
    let all = [
        "庫存只要顯示有或沒有就好",
        "沒貨的要不要排後面呢",
        "門市代碼那個我知道了",
    ];
    assert_eq!(d.loose(), all);
    for other in ["你原本寫的這段不是我說的", "貼上來的這段不是我說的"] {
        let said = d.refused(&format!("- 「{other}」→ 定了：照做"));
        assert!(said.contains("不是使用者說過的話"), "{said}");
    }
    // 一則裡只引了一句，另外兩句還列著。
    d.sort("- 「沒貨的要不要排後面呢」→ 要講透：排序");
    assert_eq!(d.loose(), [all[0], all[2]]);
}

/// 整則只有短短一句時引整句就對到它，不會因為別則也有這兩個字就說對到好幾句。
#[test]
fn a_whole_short_message_is_matched_first() {
    let d = desk("typed-exact");
    d.says("庫存只要顯示有或沒有就好");
    d.says("這樣可以嗎我不太確定這樣好不好");
    d.sort("- 「庫存只要顯示有或沒有就好」→ 還在談：庫存怎麼寫");
    d.says("可以");
    d.sort("- 「可以」→ 定了 S1");
}

/// 「還沒分的」從他第一次打到這個編號、或 AI 第一次下這件的指令前最近一則算起；編號夾在別的字裡不算。
#[test]
fn sentences_count_from_when_this_job_came_up() {
    let d = Desk::new("typed-from", |_, _| {});
    d.says("C10245 那件的字級要放大一點");
    d.says("先看一下找書那邊的庫存頁面");
    assert_eq!(d.loose(), [""; 0]);
    let ran = |command: &str| {
        let line = json!({"type": "assistant", "message": {"content": [
            {"type": "tool_use", "name": "Bash", "input": {"command": command}}]}});
        d.raw(&format!("{line}\n"));
    };
    ran("foreman job show C10245");
    assert_eq!(d.loose(), [""; 0]);
    ran("~/.cargo/bin/foreman job takeover C1024");
    d.says("庫存只要顯示有或沒有就好");
    d.says("C1024 的排序照舊就好");
    let want = [
        "先看一下找書那邊的庫存頁面",
        "庫存只要顯示有或沒有就好",
        "C1024 的排序照舊就好",
    ];
    assert_eq!(d.loose(), want);
    // 談到這件之前說的不列，但引得到：常常是先談、才開工作。
    d.sort("- 「那件的字級要放大一點」→ 定了：字級放大");
}

/// 讀不到紀錄時講得出是哪一種，照樣不放行；他在〔對話〕說的照樣引得到。正在寫的最後一行只有一半不影響前面的。
#[test]
fn an_unreadable_talk_says_why_and_the_panel_still_works() {
    let d = Desk::new("typed-none", |w, job| {
        w.you_said(job, "庫存只要顯示有或沒有就好");
        w.all_heard(job);
    });
    let sort = |talk: Option<&str>, quote: &str| {
        let file = d.w.dir.join("分類.md");
        std::fs::write(&file, format!("- 「{quote}」→ 定了：庫存")).unwrap();
        let args = ["job", "said", "C1024", "--file", file.to_str().unwrap()];
        let mut c = d.command(&args, "editor");
        match talk {
            Some(id) => c.env("CLAUDE_CODE_SESSION_ID", id),
            None => c.env_remove("CLAUDE_CODE_SESSION_ID"),
        };
        d.run(c)
    };
    let other = "沒貨的要不要排後面我再想想";
    for (talk, why) in [
        (None, "這道指令不是在編輯器的對話裡下的"),
        (
            Some("../projects/-work-demo/x"),
            "這道指令不是在編輯器的對話裡下的",
        ),
        (Some(TALK), "找不到編輯器這段對話的紀錄"),
    ] {
        let (code, said) = sort(talk, other);
        assert_eq!(code, Some(1), "{said}");
        assert!(said.contains(why), "{said}");
    }
    d.raw("{\"type\":\"summary\"}\n");
    let (_, said) = sort(Some(TALK), other);
    assert!(said.contains("認不出有哪一句是使用者打的"), "{said}");
    d.says(other);
    d.raw("{\"type\":\"user\",\"origin\":{\"kind\":\"human\"},\"mess");
    assert_eq!(sort(Some(TALK), other).0, Some(0));
    assert_eq!(sort(None, "庫存只要顯示有或沒有就好").0, Some(0));
}
