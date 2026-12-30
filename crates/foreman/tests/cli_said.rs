//! `foreman job said`：使用者對一件工作說過的話分成哪一種。引的要真的是他說的、改一條要引他後來說的話，
//! 有一行不合格就整份不存。
//!
//! 邊界：真的執行檔、真的資料檔；編輯器的對話紀錄是這裡寫的樣本（哪些算他打的由 `typed_words` 驗）。
//! 保護不到：引的那句是不是真的在講那件事——那要靠 AI 判斷。
#![allow(clippy::unwrap_used, clippy::expect_used)]

mod said_common;
mod store_common;
mod web_store;

use foreman_core::said::SORTS;
use said_common::Desk;
use serde_json::json;
use std::io::{BufRead, BufReader};
use std::process::Stdio;

const ASK: &str = "沒貨的要不要排後面我再想想";

fn desk(test: &str) -> Desk {
    let d = Desk::new(test, |_, _| {});
    d.says("接手 C1024");
    d
}

/// 六種各分一句，看得到照哪一種排；改一條之後印的是新的那句。工作本身一個字都沒變。
#[test]
fn each_kind_is_kept_and_a_change_replaces_the_old_line() {
    let d = desk("said-kinds");
    let before = store_common::dump(&d.db);
    for text in [
        "庫存只要顯示有或沒有就好",
        ASK,
        "門市代碼那個我已經知道了",
        "庫存數字到底多久更新一次",
        "先加一個可以篩選門市的",
        "辛苦了今天就先談到這裡",
    ] {
        d.says(text);
    }
    let file = "- 「庫存只要顯示有或沒有就好」→ 定了：庫存只寫有或沒有\n\n\
        - 「沒貨的要不要排後面我再想想」→ 還在談：沒貨的書要不要排到後面\n\
        - 「門市代碼那個我已經知道了」→ 已經懂：門市代碼不用解釋\n\
        - 「庫存數字到底多久更新一次」→ 要講透：庫存多久更新一次\n\
        - 「先加一個可以篩選門市的」→ 定了：加門市篩選\n\
        - 「辛苦了今天就先談到這裡」→ 隨口\n";
    let said = d.sort(file);
    assert_eq!(
        said,
        "記好了：工作 C1024 新分 6 句，改了 0 條。還在談 1 件，談定之前不能合併。\n"
    );
    d.says("那個篩選不要了");
    d.says("沒貨的就排後面吧");
    let said = d.sort(
        "- 「那個篩選不要了」→ 不要了 S5\n- 「沒貨的就排後面吧」→ 定了 S2：沒貨的書排到後面\n",
    );
    assert_eq!(said, "記好了：工作 C1024 新分 0 句，改了 2 條。\n");
    let list = d.list();
    let want = "要講透（講清楚，不要一句帶過）\n  S4 庫存多久更新一次（12/29 21:04「庫存數字到底多久更新一次」）\n\
        已經懂（一句帶過）\n  S3 門市代碼不用解釋（12/29 21:03「門市代碼那個我已經知道了」）\n\
        定了\n  S1 庫存只寫有或沒有（12/29 21:01「庫存只要顯示有或沒有就好」）\n  \
        S2 沒貨的書排到後面（12/29 21:08「沒貨的就排後面吧」）\n";
    assert_eq!(list, want);
    let conn = rusqlite::Connection::open(&d.db).unwrap();
    let sql = "SELECT group_concat(DISTINCT kind) FROM (SELECT kind FROM said_sorted ORDER BY seq)";
    let kinds: String = conn.query_row(sql, [], |r| r.get(0)).unwrap();
    let kinds: std::collections::BTreeSet<&str> = kinds.split(',').collect();
    assert_eq!(kinds, SORTS.iter().map(|(code, _)| *code).collect());
    conn.execute("DELETE FROM said_sorted", []).unwrap();
    assert_eq!(
        before,
        store_common::dump(&d.db),
        "版本號、歷史、對話都不動"
    );
}

/// 每一種不收的都講得出哪一行、哪裡不對，而且整份都沒存。
#[test]
fn one_bad_line_keeps_nothing() {
    let d = desk("said-bad");
    d.says("庫存只要顯示有或沒有就好");
    d.says(ASK);
    d.says("庫存只要顯示有或沒有就好了吧");
    d.says("好");
    let good = "- 「庫存只要顯示有或沒有就好」→ 定了：庫存";
    let long = "字".repeat(61);
    for (line, why) in [
        (
            "- 「沒貨的排後面」→ 定了：排後面",
            "「沒貨的排後面」不是使用者說過的話",
        ),
        ("- 「再想想」→ 還在談：排序", "至少 8 個字"),
        (
            "- 「只要顯示有或沒有就好」→ 定了：庫存",
            "對到內容不同的好幾句",
        ),
        ("- 「好」→ 定了：照做", "這句太短"),
        (
            &format!("- 「{ASK}」→ 還在談：{long}"),
            "最多 60 字，現在 61 字",
        ),
        (&format!("- 「{ASK}」→ 還在談"), "要接「：白話一句」"),
        (&format!("- 「{ASK}」→ 還在談：  "), "白話一句是空的"),
        (&format!("- 「{ASK}」→ 隨口：謝謝"), "隨口不用寫白話或編號"),
        (&format!("- 「{ASK}」→ 不要了 S9"), "沒有 S9 這一條"),
        (&format!("- 「{ASK}」「好」→ 還在談：排序"), "看不懂"),
        (&format!("- 「{ASK}」→ 用詞：排序"), "看不懂"),
        (&format!("「{ASK}」→ 還在談：排序"), "看不懂"),
    ] {
        let said = d.refused(&format!("{good}\n\n{line}\n"));
        assert!(
            said.contains("第 3 行") && said.contains(why),
            "{line}\n{said}"
        );
    }
    assert!(d.refused("\n").contains("空的"));
    let sixty = "字".repeat(60);
    d.sort(&format!("{good}\n- 「{ASK}」→ 還在談：{sixty}"));
}

/// 改一條要引他後來說的另一句；已經懂、要講透只能改成不要了；不要了的不能再改。
#[test]
fn a_change_needs_something_he_said_later() {
    let d = desk("said-later");
    d.says("庫存只要顯示有或沒有就好");
    d.says(ASK);
    d.says("門市代碼那個我已經知道了");
    d.sort(&format!(
        "- 「{ASK}」→ 還在談：沒貨的排哪\n- 「門市代碼那個我已經知道了」→ 已經懂：門市代碼"
    ));
    let early = "- 「庫存只要顯示有或沒有就好」→ 定了 S1";
    for line in [&format!("- 「{ASK}」→ 定了 S1"), early] {
        let said = d.refused(line);
        assert!(said.contains("要引他後來說的另一句"), "{said}");
    }
    d.says("好");
    for (line, why) in [
        ("- 「好」→ 還在談 S1", "S1 本來就是還在談"),
        ("- 「好」→ 定了 S2", "S2 是已經懂，不能改成定了"),
        ("- 「好」→ 要講透 S1", "S1 是還在談，不能改成要講透"),
    ] {
        let said = d.refused(line);
        assert!(said.contains(why), "{line}\n{said}");
    }
    d.sort("- 「好」→ 定了 S1\n- 「好」→ 不要了 S2");
    assert!(
        d.list().contains("S1 沒貨的排哪（12/29 21:04「好」）"),
        "沒給新的就照抄"
    );
    d.says("還是再說吧");
    let said = d.refused("- 「還是再說吧」→ 還在談 S2");
    assert!(said.contains("S2 已經是不要了"), "{said}");
    // 談定的又翻案。
    let said = d.sort("- 「還是再說吧」→ 還在談 S1");
    assert!(said.contains("還在談 1 件"), "{said}");
}

/// 「我再想想」短，還是准拿來記成還在談；說兩次就能記兩條，第三次送同一句不收。沒分時「我再想想」會列出來，「好」不會。
#[test]
fn think_again_can_open_a_talk_each_time_he_says_it() {
    let d = desk("said-again");
    d.says("我再想想");
    d.says("好");
    d.says("我再想想");
    assert_eq!(d.loose(), ["我再想想", "我再想想"]);
    assert!(
        d.refused("- 「我再想想」→ 定了：排後面")
            .contains("這句太短")
    );
    for gist in ["沒貨的排哪", "字級多大"] {
        d.sort(&format!("- 「我再想想」→ 還在談：{gist}"));
    }
    let list = d.list();
    assert!(
        list.contains("S1 沒貨的排哪（12/29 21:01") && list.contains("S2 字級多大（12/29 21:03")
    );
    let said = d.refused("- 「我再想想」→ 還在談：第三件");
    assert!(said.contains("分過了；要改那一條就寫它的 S 編號"), "{said}");
}

/// 面板上說的也引得到、也列；他按了「不用了」的、AI 還沒讀到的、程式替他組的不列。退回原因引得到但不列；用指令下的退回引不到。
#[test]
fn words_from_the_panel_count_too() {
    let d = Desk::new("said-panel", |w, job| {
        w.at(500);
        w.you_said(job, "字可以再大一點會比較好讀");
        w.you_said(job, "這一句他自己按了不用了喔");
        w.you_said(job, "回答過「顏色要用哪一種」：選「深一點的那種藍色」");
        w.all_heard(job);
        w.exec(
            "UPDATE chat SET settled_at = 1 WHERE text LIKE '這一句%'",
            [],
        );
        w.you_said(job, "這一句還沒有任何一個讀到");
        let seq = 90;
        for (n, actor, note) in [
            (0, "web", "計畫太長了請縮成一半"),
            (1, "cli", "代寫的這句不是他打的"),
        ] {
            let note = json!({"kind": "rejected", "step": 1, "to": 0, "note": note}).to_string();
            w.put("history", json!({"job_id": job, "seq": seq + n, "at": 1, "actor": actor, "note": note, "version": 1}));
        }
    });
    assert_eq!(d.loose(), ["字可以再大一點會比較好讀"]);
    assert!(d.list().contains("（〔對話〕"));
    d.sort("- 「計畫太長了請縮成一半」→ 定了：計畫縮短");
    d.sort("- 「字可以再大一點會比較好讀」→ 定了：字放大");
    assert_eq!(d.loose(), [""; 0]);
    for no in ["代寫的這句不是他打的", "選「深一點的那種藍色"] {
        let said = d.refused(&format!("- 「{no}」→ 定了：x"));
        assert!(said.contains("不是使用者說過的話"), "{said}");
    }
}

/// 工作裡的 AI 不收；沒有這件是 1；看不認人，沒分過時講清楚。
#[test]
fn who_may_sort() {
    let d = desk("said-who");
    assert_eq!(d.list(), "還沒有分過，也沒有還沒分的話。\n");
    d.says(ASK);
    let line = format!("- 「{ASK}」→ 還在談：排序");
    let (code, said) = d.sort_as(&line, "job");
    assert_eq!(code, Some(2));
    assert!(said.starts_with("不收：這是工作裡的 AI"), "{said}");
    assert_eq!(d.rows(), 0);
    let file = d.w.dir.join("分類.md");
    let args = ["job", "said", "T9", "--file", file.to_str().unwrap()];
    let (code, said) = d.run(d.command(&args, "editor"));
    assert_eq!(
        (code, said.contains("T9 不存在")),
        (Some(1), true),
        "{said}"
    );
    assert_eq!(d.sort_as(&line, "person").0, Some(0));
}

/// 控制程式開著時由它核對：它從下指令那支程式的環境認出是哪段對話，結果跟沒開時一樣。
#[test]
fn the_control_program_checks_the_words_itself() {
    let d = desk("said-daemon");
    d.says(ASK);
    let mut run = d.command(&["run", "--web-port", "0", "--every", "100"], "person");
    run.args(["--tables", d.w.dir.to_str().unwrap(), "--ledger"])
        .arg(d.w.dir.join("ledger"))
        .env_remove("CLAUDE_CODE_SESSION_ID")
        .stdout(Stdio::piped());
    let mut child = run.spawn().unwrap();
    let up = BufReader::new(child.stdout.take().unwrap())
        .lines()
        .map_while(Result::ok)
        .any(|l| l.contains("指令通道："));
    let line = format!("- 「{ASK}」→ 還在談：排序");
    let good = d.sort_as(&line, "editor");
    let bad = d.sort_as("- 「沒有說過的這一句話」→ 定了：x", "editor");
    let lock = d.sort_as(&line, "job");
    child.kill().unwrap();
    child.wait().unwrap();
    assert!(up, "控制程式沒起來");
    assert_eq!(good.0, Some(0), "{good:?}");
    assert!(good.1.contains("還在談 1 件"), "{good:?}");
    assert_eq!(bad.0, Some(1), "{bad:?}");
    assert!(
        bad.1.contains("不是使用者說過的話") && !bad.1.contains("（"),
        "{bad:?}"
    );
    assert_eq!(lock.0, Some(2), "{lock:?}");
}
