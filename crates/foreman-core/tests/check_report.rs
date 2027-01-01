//! 檢查腳本的回報：合格的讀得進來；數字說不通、名字重複、缺欄位的被拒絕，原因說得出是哪裡。
//! README「檢查腳本怎麼回報」寫的環境變數名字與範例，跟程式認的一樣。
//!
//! 邊界：回報的內容寫在這裡，沒有真的跑腳本。
//! 保護不到：腳本有沒有照實寫（把紅的寫成沒有，讀的一方看不出來）。
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::too_many_lines)]

use foreman_core::check_report::{CHECKS_ENV, CheckReport, ONLY_ENV, REPORT_ENV, parse};

#[test]
fn good_reports_are_read() {
    let names = |list: &[&str]| list.iter().map(ToString::to_string).collect::<Vec<_>>();
    let rows = [
        (
            r#"{"format":1,"total":120,"red":["a b","c"],"skipped":["d"]}"#,
            120,
            names(&["a b", "c"]),
            names(&["d"]),
        ),
        // 零個測試收得進來：算不算過由跑檢查的那一格判。
        (
            r#"{"format":1,"total":0,"red":[],"skipped":[]}"#,
            0,
            vec![],
            vec![],
        ),
        // 全部都紅或跳過，剛好等於總數；多了不認得的鍵照樣讀。
        (
            r#"{"format":1,"total":2,"red":["a"],"skipped":["b"],"seconds":3}"#,
            2,
            names(&["a"]),
            names(&["b"]),
        ),
    ];
    for (text, total, red, skipped) in rows {
        let want = CheckReport {
            format: 1,
            total,
            red,
            skipped,
            left: Vec::new(),
        };
        assert_eq!(parse(text).unwrap(), want, "{text}");
    }
    // 留給 GitHub 的關名照讀；跟測試名同名不算重複（一邊是測試、一邊是 GitHub 的關）。
    let text = r#"{"format":1,"total":4,"red":[],"skipped":["test"],"left":["test","rust (1)"]}"#;
    assert_eq!(parse(text).unwrap().left, names(&["test", "rust (1)"]));
    // 沒留的不寫這一欄：別的專案的腳本、舊的結果檔跟加它之前一字不差。
    let none = parse(r#"{"format":1,"total":0,"red":[],"skipped":[]}"#).unwrap();
    assert!(!serde_json::to_string(&none).unwrap().contains("left"));
}

#[test]
fn bad_reports_say_what_is_wrong() {
    let rows = [
        ("沒寫完", "不是合法 JSON"),
        (r#"{"total":1,"red":[],"skipped":[]}"#, "沒有格式號"),
        (
            r#"{"format":2,"total":1,"red":[],"skipped":[]}"#,
            "格式號 2 不認得",
        ),
        (r#"{"format":1,"total":1,"red":[]}"#, "skipped"),
        (r#"{"format":1,"red":[],"skipped":[]}"#, "total"),
        (
            r#"{"format":1,"total":-1,"red":[],"skipped":[]}"#,
            "欄位不對",
        ),
        (r#"{"format":1,"total":1,"red":3,"skipped":[]}"#, "欄位不對"),
        (
            r#"{"format":1,"total":1,"red":["a","b"],"skipped":[]}"#,
            "共 1 個，紅的加跳過的卻有 2 個",
        ),
        (
            r#"{"format":1,"total":5,"red":["a","a"],"skipped":[]}"#,
            "把 a 寫了兩次",
        ),
        (
            r#"{"format":1,"total":5,"red":["a"],"skipped":["a"]}"#,
            "把 a 寫了兩次",
        ),
        (r#"{"format":1,"total":5,"red":[" "],"skipped":[]}"#, "空白"),
        (
            r#"{"format":1,"total":5,"red":["a\nb"],"skipped":[]}"#,
            "有換行",
        ),
        (
            r#"{"format":1,"total":5,"red":[],"skipped":[],"left":[""]}"#,
            "檢查名稱有一個為空白",
        ),
        (
            r#"{"format":1,"total":5,"red":[],"skipped":[],"left":["rust\n(1)"]}"#,
            "檢查名稱含有換行",
        ),
        (
            r#"{"format":1,"total":5,"red":[],"skipped":[],"left":["test","test"]}"#,
            "檢查名稱 test 重複",
        ),
        (
            r#"{"format":1,"total":5,"red":[],"skipped":[],"left":"test"}"#,
            "欄位不對",
        ),
    ];
    for (text, words) in rows {
        let why = parse(text).expect_err(text);
        assert!(why.contains(words), "{text}：{why}");
    }
}

#[test]
fn readme_names_the_same_variables_and_shows_a_readable_report() {
    let readme =
        std::fs::read_to_string(concat!(env!("CARGO_MANIFEST_DIR"), "/../../README.md")).unwrap();
    let (_, rest) = readme
        .split_once("### 檢查腳本怎麼回報\n")
        .expect("README 沒有「檢查腳本怎麼回報」");
    let section = rest.split("\n#").next().unwrap();
    for name in [REPORT_ENV, CHECKS_ENV, ONLY_ENV] {
        assert!(section.contains(&format!("`{name}`")), "那一節沒寫 {name}");
    }
    let example = section
        .lines()
        .find(|l| l.starts_with("{\"format\""))
        .expect("那一節沒有範例");
    parse(example).unwrap();
}
