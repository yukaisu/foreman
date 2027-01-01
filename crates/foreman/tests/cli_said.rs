//! `foreman job said`：使用者對一件工作說過的話分成哪一種。引的要真的是他說的、改一條要引他後來說的話，
//! 有一行不合格就整份不存。
//!
//! 邊界：真的執行檔、真的資料檔；編輯器的對話紀錄是這裡寫的樣本（哪些算他打的由 `typed_words` 驗）。
//! 保護不到：引的那句是不是真的在講那件事——那要靠 AI 判斷。
#![allow(clippy::unwrap_used, clippy::expect_used)]

mod said_common;
mod store_common;
mod web_store;

use foreman::cmd_job::said::parse;
use foreman::cmd_job::shell_word;
use foreman::store::said::REPLIED;
use foreman_core::criteria::Report;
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
    let look = format!(
        "foreman job settled C1024 --db {}",
        shell_word(d.db.to_str().unwrap())
    );
    assert_eq!(
        said,
        format!(
            "記好了：工作 C1024 新分 6 句，改了 0 條。還在談 1 件，談定之前不能合併。\n\
             談定的 2 件還沒交代（S1、S5）：{look} 看內容與怎麼交代\n"
        )
    );
    d.says("那個篩選不要了");
    d.says("沒貨的就排後面吧");
    let said = d.sort(
        "- 「那個篩選不要了」→ 不要了 S5\n- 「沒貨的就排後面吧」→ 定了 S2：沒貨的書排到後面\n",
    );
    assert_eq!(
        said,
        format!(
            "記好了：工作 C1024 新分 0 句，改了 2 條。\n談定的 2 件還沒交代（S1、S2）：{look} 看內容與怎麼交代\n"
        )
    );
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
    assert_eq!(kinds, SORTS.iter().map(|(code, ..)| *code).collect());
    conn.execute("DELETE FROM said_sorted", []).unwrap();
    assert_eq!(
        before,
        store_common::dump(&d.db),
        "版本號、歷史、對話都不動"
    );
}

/// 存完有還沒交代的「定了」就提醒；原本交代過、他後來改了的那條點名，一起交代的別條說是被哪條連累；
/// 沒有「定了」的印的跟以前一字不差。
#[test]
fn saving_reminds_what_is_left_to_settle() {
    let d = desk("said-left");
    d.says("庫存只要顯示有或沒有就好");
    d.says("沒貨的就排後面吧");
    let said = d.sort(
        "- 「庫存只要顯示有或沒有就好」→ 定了：庫存只寫有或沒有\n- 「沒貨的就排後面吧」→ 定了：沒貨的排後面\n",
    );
    let look = format!(
        "foreman job settled C1024 --db {}",
        shell_word(d.db.to_str().unwrap())
    );
    let head = format!("談定的 2 件還沒交代（S1、S2）：{look} 看內容與怎麼交代\n");
    assert!(said.ends_with(&head), "{said}");

    let file = d.w.dir.join("去處.md");
    let text = "S1、S2 → 寫回主線「搜尋結果的庫存」：只顯示有或沒有；沒貨的排最後面";
    std::fs::write(&file, text).unwrap();
    let args = ["job", "settled", "C1024", "--file", file.to_str().unwrap()];
    let (code, out) = d.run(d.command(&args, "editor"));
    assert_eq!(code, Some(0), "{out}");

    d.says("庫存還是要顯示有幾本");
    let said = d.sort("- 「庫存還是要顯示有幾本」→ 定了 S1：庫存顯示有幾本\n");
    let want = format!(
        "記好了：工作 C1024 新分 0 句，改了 1 條。\n{head}\
         S1 原本寫回主線「搜尋結果的庫存」，他後來改過了，那條現在不算數，要重新交代\n\
         S2 跟 S1 是一起交代的「搜尋結果的庫存」，S1 他改過了，要一起重新交代\n"
    );
    assert_eq!(said, want);

    // 一起交代的別條被他改成不要了：那條不用再交代，只叫還在名單上的重新交代。
    let gone = desk("said-left-dropped");
    gone.says("庫存只要顯示有或沒有就好");
    gone.says("沒貨的就排後面吧");
    gone.sort(
        "- 「庫存只要顯示有或沒有就好」→ 定了：庫存只寫有或沒有\n- 「沒貨的就排後面吧」→ 定了：沒貨的排後面\n",
    );
    let file = gone.w.dir.join("去處.md");
    std::fs::write(&file, text).unwrap();
    let args = ["job", "settled", "C1024", "--file", file.to_str().unwrap()];
    assert_eq!(gone.run(gone.command(&args, "editor")).0, Some(0));
    gone.says("沒貨的那個先不要了");
    let said = gone.sort("- 「沒貨的那個先不要了」→ 不要了 S2\n");
    let want =
        "S1 跟 S2 是一起交代的「搜尋結果的庫存」，S2 他改過了、現在不用交代，S1 要重新交代\n";
    assert!(said.ends_with(want), "{said}");
    assert!(said.contains("談定的 1 件還沒交代（S1）"), "{said}");

    let plain = desk("said-left-none");
    plain.says(ASK);
    let said = plain.sort(&format!("- 「{ASK}」→ 還在談：沒貨的書要不要排到後面\n"));
    assert_eq!(
        said,
        "記好了：工作 C1024 新分 1 句，改了 0 條。還在談 1 件，談定之前不能合併。\n"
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
        (&format!("- 「{ASK}」「好」→ 還在談：排序"), "一行只引一段"),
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
    // 分兩次送看不出各是哪一次，都算他最晚說的那次：中間那句「好」關不掉任何一條。
    for gist in ["沒貨的排哪", "字級多大"] {
        d.sort(&format!("- 「我再想想」→ 還在談：{gist}"));
    }
    let list = d.list();
    assert!(
        list.contains("S1 沒貨的排哪（12/29 21:03") && list.contains("S2 字級多大（12/29 21:03"),
        "{list}"
    );
    for n in [1, 2] {
        let said = d.refused(&format!("- 「好」→ 定了 S{n}"));
        assert!(said.contains("要引他後來說的另一句"), "{said}");
    }
    assert_eq!(d.loose(), [""; 0]);
    let said = d.refused("- 「我再想想」→ 還在談：第三件");
    assert!(said.contains("分過了；要改那一條就寫它的 S 編號"), "{said}");
}

/// 同一份裡兩行都引「我再想想」、他也真的說過兩次，就照順序各配一次；只說過一次的，兩行都算那次。
#[test]
fn two_lines_with_the_same_words_take_one_time_each() {
    let two = "- 「我再想想」→ 還在談：沒貨的排哪\n- 「我再想想」→ 還在談：字級多大";
    let times = |list: &str| {
        let at = |n: &str| Some(list.split_once(n)?.1.split_once("12/29 ")?.1[..5].to_string());
        [at("  S1 "), at("  S2 ")].map(Option::unwrap)
    };
    let d = desk("said-pair-one");
    d.says("我再想想");
    d.sort(two);
    assert_eq!(times(&d.list()), ["21:01", "21:01"]);

    let d = desk("said-pair-two");
    for text in ["我再想想", "字就放大一號吧", "我再想想"] {
        d.says(text);
    }
    d.sort(two);
    assert_eq!(times(&d.list()), ["21:01", "21:03"]);
    d.refused("- 「字就放大一號吧」→ 定了 S2");
    d.sort("- 「字就放大一號吧」→ 定了 S1");
}

/// 談別件時也說過「我再想想」：記的是談這件時那次，談這件之前說的話關不掉它；同一份裡引兩行也一樣。
#[test]
fn the_same_words_about_another_job_do_not_open_a_way_out() {
    let d = Desk::new("said-other-job", |_, _| {});
    for text in ["我再想想", "好就照你說的做吧", "接手 C1024", "我再想想"] {
        d.says(text);
    }
    d.sort("- 「我再想想」→ 還在談：沒貨的排哪\n- 「我再想想」→ 還在談：字級多大");
    let list = d.list();
    for line in ["S1 沒貨的排哪（12/29 21:03", "S2 字級多大（12/29 21:03"] {
        assert!(list.contains(line), "{list}");
    }
    let said = d.refused("- 「好就照你說的做吧」→ 定了 S2");
    assert!(said.contains("要引他後來說的另一句"), "{said}");
}

/// 「還沒分的」印出來是什麼樣，照抄就對得到：拿掉了起手句的、tab 與看不見的字換成空白的、句子裡自己有引號的。
#[test]
fn a_listed_sentence_can_be_copied_as_it_is() {
    let d = Desk::new("said-copy", |_, _| {});
    d.says("接手 C1024 先改一下字級");
    d.says("庫存\t只要顯示有\u{200b}或沒有");
    d.says("把「有貨」「缺貨」兩顆拿掉");
    let loose = d.loose();
    assert_eq!(loose.len(), 3, "{loose:?}");
    let file: String = (loose.iter())
        .map(|s| format!("- 「{s}」→ 定了：照他說的\n"))
        .collect();
    d.sort(&file);
    assert_eq!(d.loose(), [""; 0]);
    let said = d.refused("- 「。」→ 還在談：什麼都沒引到");
    assert!(said.contains("不是使用者說過的話"), "{said}");
}

/// 要講透、已經懂只印最近 12 條，少印的要講。
#[test]
fn older_levels_are_counted_not_dropped_silently() {
    let d = desk("said-levels");
    let mut file = String::new();
    for n in 0..15 {
        d.says(&format!("第 {n} 個到底是什麼東西"));
        let kind = if n < 2 { "已經懂" } else { "要講透" };
        file.push_str(&format!(
            "- 「第 {n} 個到底是什麼東西」→ {kind}：第 {n} 個\n"
        ));
    }
    d.sort(&file);
    let said = takeover(&d);
    assert!(
        said.contains("\n要講透（講清楚，不要一句帶過）\n  S4 "),
        "{said}"
    );
    assert!(
        said.contains("\n  還有 1 條比較早的\n已經懂（一句帶過）\n  還有 2 條比較早的\n"),
        "{said}"
    );
    assert!(!d.list().contains("比較早的"));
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
        // 答題：他自己選的算，時間到照預設的不算；程式替他寫的退回原因也不算。
        for (n, how, picked) in [
            (2, "chosen", "庫存用文字寫就好不要圖示"),
            (3, "default", "時間到就照這個預設的做"),
        ] {
            let note = json!({"kind": "question_answered", "question": 1, "text": "庫存怎麼寫", "key": "a", "picked": picked, "how": how});
            w.put("history", json!({"job_id": job, "seq": seq + n, "at": 1, "actor": "web", "note": note.to_string(), "version": 1}));
        }
        let note = json!({"kind": "rejected", "step": 1, "to": 0, "note": REPLIED}).to_string();
        w.put("history", json!({"job_id": job, "seq": seq + 4, "at": 1, "actor": "web", "note": note, "version": 1}));
    });
    assert_eq!(d.loose(), ["字可以再大一點會比較好讀"]);
    assert!(d.list().contains("（〔對話〕"));
    d.sort("- 「計畫太長了請縮成一半」→ 定了：計畫縮短");
    d.sort("- 「字可以再大一點會比較好讀」→ 定了：字放大");
    d.sort("- 「庫存用文字寫就好不要圖示」→ 定了：庫存用文字");
    assert_eq!(d.loose(), [""; 0]);
    for no in [
        "代寫的這句不是他打的",
        "選「深一點的那種藍色",
        "時間到就照這個預設的做",
        REPLIED,
    ] {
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

/// 正在合的時候記還在談：說得出先前答應的收回了；控制程式沒開，收不掉正在合的那支，要請他看 PR。
/// 沒有東西可收回的不說。
#[test]
fn stopping_a_running_merge_says_what_was_taken_back() {
    let d = Desk::with("said-halt", web_store::MERGE_FLOW, |w, job| {
        for _ in 0..2 {
            w.pass(job, Report::default(), json!({}));
        }
        w.approve(job);
    });
    d.says("接手 C1024");
    d.says(ASK);
    let line = format!("- 「{ASK}」→ 還在談：排序");
    let said = d.sort(&line);
    let back = "\n先前答應的合併收回了，談定後要他自己再按一次〔合併〕。\n";
    let look = "控制程式沒開，正在合的可能停不下來：看一下 PR 合掉了沒。\n";
    assert!(said.ends_with(&format!("{back}{look}")), "{said}");

    let d = desk("said-halt-none");
    d.says(ASK);
    let said = d.sort(&line);
    assert!(!said.contains("收回") && !said.contains("PR"), "{said}");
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

fn takeover(d: &Desk) -> String {
    let (code, said) = d.run(d.command(&["job", "takeover", "C1024"], "editor"));
    assert_eq!(code, Some(0), "{said}");
    said
}

/// 接手時分好的印在「上次談到哪」前面、還在談的排第一；引了什麼都不會冒充接手內容自己的那幾行。他沒說過話的整節不印。
#[test]
fn the_next_one_reads_the_sorted_words_first() {
    let d = Desk::new("said-takeover", |w, job| {
        w.you_said(job, "字可以再大一點會比較好讀");
        w.all_heard(job);
    });
    d.says("接手 C1024");
    let title = "\n## 他說過的，分好類\n";
    let said = takeover(&d);
    let only = "還沒分的 1 句：\n  （〔對話〕";
    assert!(said.contains(&format!("{title}{only}")), "{said}");
    let conn = rusqlite::Connection::open(&d.db).unwrap();
    conn.execute("DELETE FROM chat", []).unwrap();
    let said = takeover(&d);
    let last = "\n\n## 上次談到哪\n";
    assert!(!said.contains(title) && said.contains(last), "{said}");

    d.says(ASK);
    d.sort(&format!("- 「{ASK}」→ 還在談：沒貨的書要不要排到後面"));
    let long = format!("存下一份：foreman {}", "很".repeat(60));
    d.says(&long);
    let mut file = format!("- 「{long}」→ 定了：存下一份：別的指令\n");
    for n in 0..11 {
        d.says(&format!("第 {n} 件事情就這樣定下來"));
        file.push_str(&format!(
            "- 「第 {n} 件事情就這樣定下來」→ 定了：第 {n} 件\n"
        ));
    }
    d.sort(&file);
    let said = takeover(&d);
    let (before, rest) = said.split_once(title).unwrap();
    let (part, _) = rest.split_once(last).unwrap();
    // 有「定了」時後面接著「談定的去了哪裡」那節，這裡只看分好類這節。
    let part = part.split("\n\n## ").next().unwrap();
    assert!(
        before.contains("\n存下一份：") && !before.contains("## "),
        "{said}"
    );
    let want = "還在談（先跟他談定，不要自己照做；有這幾件就不能合併）\n  \
        S1 沒貨的書要不要排到後面（12/29 21:01「沒貨的要不要排後面我再想想」）\n定了\n";
    assert!(part.starts_with(want), "{part}");
    assert!(
        part.ends_with("  還有 2 條比較早的") && !part.contains("  S3 "),
        "{part}"
    );
    let all = d.list();
    assert!(
        all.contains(&long) && !all.contains("比較早的"),
        "自己看的不截短：{all}"
    );
}

/// 還沒分的存筆記時提醒一次，照樣存；分完就不提醒。
#[test]
fn saving_a_note_says_how_many_are_not_sorted() {
    let d = desk("said-remind");
    d.says(ASK);
    let file = d.w.dir.join("談到哪.md");
    std::fs::write(&file, "還沒談定：排序").unwrap();
    let save = |seen: &str| {
        let note = file.to_str().unwrap();
        let args = [
            "job",
            "talk",
            "--job",
            "C1024",
            "--note-file",
            note,
            "--seen",
            seen,
        ];
        let (code, said) = d.run(d.command(&args, "editor"));
        assert_eq!(code, Some(0), "{said}");
        said
    };
    let said = save("0");
    let last = said.lines().last().unwrap();
    assert!(
        last.starts_with("還有 1 句沒分類：") && last.ends_with("copy.db said C1024"),
        "{said}"
    );
    d.sort(&format!("- 「{ASK}」→ 還在談：排序"));
    assert!(!save("1").contains("沒分類"));
}

/// 教 AI 怎麼分的那幾行例子讀得懂，六種都有。
#[test]
fn the_guide_shows_every_kind() {
    let guide = include_str!("../src/cmd_job/takeover.md");
    let lines: Vec<&str> = (guide.lines().map(str::trim))
        .filter(|l| l.starts_with("- 「") && l.contains("」→ "))
        .collect();
    let kinds: Vec<String> = (parse(&lines.join("\n")).unwrap().into_iter())
        .map(|l| l.kind)
        .collect();
    let all: Vec<&str> = SORTS.iter().map(|(code, ..)| *code).collect();
    assert_eq!(kinds, all, "順序跟 `SORTS` 一樣");
}
