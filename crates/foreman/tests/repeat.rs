//! 工人數「同一個動作得到同樣的結果」：只差數字、只差說明算同一種；結果不同、叫了沒回、回來對不上不算；
//! 回報取次數多的前幾種、一樣多取早的、都只有 1 次回空的；給人看的動作與回來的開頭遮過金鑰、截過長度、接成一行。
//!
//! 邊界：只有 `worker::repeat` 這個純的資料結構，直接餵假的呼叫與結果，不起工人、不碰檔。
//! 保護不到：工人真的把 Claude Code 的輸出餵進來（tests/worker_claude.rs 拆、tests/worker_run.rs 接）；
//! 控制程式看到滿門檻排一列（tests/stall_flow.rs）。
#![allow(clippy::unwrap_used, clippy::expect_used)]

use foreman::worker::repeat::{REPORT_KINDS, Repeats, SHOWN_CHARS};
use serde_json::{Value, json};

/// 叫一次、回來一次。
fn did(r: &mut Repeats, id: &str, tool: &str, input: Value, result: Value, at: i64) {
    r.call(id, tool, &input);
    r.back(id, &result, at);
}

fn bash(command: &str) -> Value {
    json!({ "command": command })
}

#[test]
fn only_numbers_differ_is_the_same_kind() {
    let mut r = Repeats::default();
    did(
        &mut r,
        "a",
        "Bash",
        bash("sleep 5; tail -n 20 watch.log"),
        json!("10:01:07 還在跑（第 3 份）"),
        1,
    );
    did(
        &mut r,
        "b",
        "Bash",
        bash("sleep 60; tail -n 200 watch.log"),
        json!("10:11:42 還在跑（第 4 份）"),
        2,
    );
    let top = r.top(REPORT_KINDS);
    assert_eq!(top.len(), 1, "{top:?}");
    assert_eq!(top[0].times, 2);
    assert_eq!((top[0].first_at, top[0].last_at), (1, 2));
    // 給人看的是第一次那筆原樣。
    assert_eq!(top[0].action, "Bash sleep 5; tail -n 20 watch.log");
    assert_eq!(top[0].result, "10:01:07 還在跑（第 3 份）");
}

#[test]
fn only_the_description_differs_is_the_same_kind() {
    let mut r = Repeats::default();
    let with = |d: &str| json!({ "command": "cargo test", "description": d });
    did(&mut r, "a", "Bash", with("跑測試"), json!("FAILED"), 1);
    did(
        &mut r,
        "b",
        "Bash",
        with("再跑一次測試看看"),
        json!("FAILED"),
        2,
    );
    assert_eq!(r.top(REPORT_KINDS)[0].times, 2);
}

#[test]
fn a_different_result_is_another_kind() {
    let mut r = Repeats::default();
    did(
        &mut r,
        "a",
        "Bash",
        bash("cargo test"),
        json!("test result: FAILED"),
        1,
    );
    did(
        &mut r,
        "b",
        "Bash",
        bash("cargo test"),
        json!("test result: ok"),
        2,
    );
    // 換了工具、參數一樣也不算。
    did(
        &mut r,
        "c",
        "Read",
        bash("cargo test"),
        json!("test result: FAILED"),
        3,
    );
    assert!(r.top(REPORT_KINDS).is_empty());
}

#[test]
fn a_call_that_never_came_back_is_not_counted() {
    let mut r = Repeats::default();
    did(&mut r, "a", "Bash", bash("ls"), json!("a.txt"), 1);
    r.call("b", "Bash", &bash("ls"));
    assert!(r.top(REPORT_KINDS).is_empty());
}

#[test]
fn a_result_that_matches_no_call_is_dropped() {
    let mut r = Repeats::default();
    did(&mut r, "a", "Bash", bash("ls"), json!("a.txt"), 1);
    // 工人中途才接上：沒看到叫的那一行。
    r.back("x", &json!("a.txt"), 2);
    // 同一個編號回來兩次，第二次對不上。
    r.back("a", &json!("a.txt"), 3);
    assert!(r.top(REPORT_KINDS).is_empty());
}

#[test]
fn not_in_a_row_still_counts() {
    let mut r = Repeats::default();
    for i in 0..3 {
        did(
            &mut r,
            &format!("t{i}"),
            "Bash",
            bash("cargo test"),
            json!("1 failed"),
            i * 10,
        );
        did(
            &mut r,
            &format!("e{i}"),
            "Edit",
            json!({ "file_path": "a.rs", "old_string": format!("v{i}") }),
            json!("ok"),
            i * 10 + 1,
        );
    }
    let top = r.top(REPORT_KINDS);
    // Edit 的參數只差數字，也算同一種；一樣 3 次時第一次早的（Bash）在前。
    assert_eq!(top.iter().map(|k| k.times).collect::<Vec<_>>(), [3, 3]);
    assert!(top[0].action.starts_with("Bash "), "{top:?}");
    assert!(top[1].action.starts_with("Edit "), "{top:?}");
}

#[test]
fn more_times_first_and_only_the_top_few() {
    let mut r = Repeats::default();
    let mut n = 0;
    // 第 k 種出現 k + 1 次（2～8 次），共 7 種。
    for k in 0..7 {
        for _ in 0..=k + 1 {
            n += 1;
            did(
                &mut r,
                &format!("c{n}"),
                "Bash",
                bash(&format!("echo {}", "x".repeat(k + 1))),
                json!("same"),
                n,
            );
        }
    }
    let top = r.top(REPORT_KINDS);
    assert_eq!(top.len(), REPORT_KINDS);
    assert_eq!(
        top.iter().map(|k| k.times).collect::<Vec<_>>(),
        [8, 7, 6, 5, 4]
    );
    assert_eq!(r.top(2).len(), 2);
}

#[test]
fn once_each_reports_nothing() {
    let mut r = Repeats::default();
    did(&mut r, "a", "Bash", bash("ls"), json!("a"), 1);
    did(&mut r, "b", "Bash", bash("pwd"), json!("/w"), 2);
    assert!(r.top(REPORT_KINDS).is_empty());
}

/// 大寫、小寫、數字都有的長字串（`guard::mask` 認得的樣子）。
fn secret(n: usize) -> String {
    "Ab1".repeat(n).chars().take(n).collect()
}

#[test]
fn secrets_are_masked_in_the_action_and_the_result() {
    let key = secret(40);
    let mut r = Repeats::default();
    for (id, at) in [("a", 1), ("b", 2)] {
        did(
            &mut r,
            id,
            "Bash",
            bash(&format!("curl -H 'x-api-key: {key}' https://x")),
            json!(format!("{key} 被拒")),
            at,
        );
    }
    let top = &r.top(REPORT_KINDS)[0];
    assert!(!top.action.contains(&key[..20]), "{}", top.action);
    assert!(!top.result.contains(&key[..20]), "{}", top.result);
    assert!(top.result.starts_with("〔長字串 40 字〕"), "{}", top.result);
}

#[test]
fn a_secret_cut_at_the_end_is_still_masked() {
    // 40 字的金鑰從第 186 字開始、跨過第 200 字：先截再遮的話只剩 14 字，比遮字認得的最短長度短，會漏遮。
    let key = secret(40);
    let text = format!("{}{key}", "字".repeat(186));
    let mut r = Repeats::default();
    for (id, at) in [("a", 1), ("b", 2)] {
        did(&mut r, id, "Bash", bash("cat token"), json!(text), at);
    }
    let top = &r.top(REPORT_KINDS)[0];
    assert!(!top.result.contains(&key[..10]), "{}", top.result);
    assert!(top.result.contains("〔長字串"), "{}", top.result);
}

#[test]
fn long_text_is_cut_and_lines_are_joined() {
    let mut r = Repeats::default();
    let long = "長".repeat(500);
    let lines = "第一行\n\n第二行\n第三行\n第四行";
    for (id, at) in [("a", 1), ("b", 2)] {
        did(
            &mut r,
            id,
            "Bash",
            bash(&format!("echo {long}\necho done")),
            json!(lines),
            at,
        );
    }
    let top = &r.top(REPORT_KINDS)[0];
    assert_eq!(top.action.chars().count(), SHOWN_CHARS);
    assert!(!top.action.contains('\n'));
    // 空行不算、只取前三行，接成一行。
    assert_eq!(top.result, "第一行 / 第二行 / 第三行");
}

/// 回來的內容照終端機顯示的樣子：進度列（單獨的 `\r`）只留最後一段，後面的錯誤才不會被擠出前三行；
/// `\r\n` 與 Unicode 的換行照常斷行。指令裡的 `\r` 每段都留著、接成一行。
#[test]
fn progress_bars_keep_the_error_after_them() {
    let mut r = Repeats::default();
    let result = "10%\r20%\r30%\r40%\rerror: boom\r\n第二行\u{2028}第三行\u{0085}不會出現";
    for (id, at) in [("a", 1), ("b", 2)] {
        did(
            &mut r,
            id,
            "Bash",
            bash("cargo build\recho x"),
            json!(result),
            at,
        );
    }
    let top = &r.top(REPORT_KINDS)[0];
    assert_eq!(top.action, "Bash cargo build / echo x");
    assert_eq!(top.result, "error: boom / 第二行 / 第三行");
}

#[test]
fn a_result_made_of_parts_is_read_as_text() {
    let mut r = Repeats::default();
    let parts =
        json!([{ "type": "text", "text": "讀不到截圖" }, { "type": "image", "source": {} }]);
    for (id, at) in [("a", 1), ("b", 2)] {
        did(
            &mut r,
            id,
            "Read",
            json!({ "file_path": "/tmp/shot.png" }),
            parts.clone(),
            at,
        );
    }
    let top = &r.top(REPORT_KINDS)[0];
    // 沒有 command 的工具照 JSON 寫參數。
    assert_eq!(top.action, r#"Read {"file_path":"/tmp/shot.png"}"#);
    assert_eq!(top.result, "讀不到截圖 / （圖片）");
}
