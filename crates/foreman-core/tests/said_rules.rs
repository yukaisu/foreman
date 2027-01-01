//! 審程式的人答「合併前要不要先給使用者看」那句，哪些算「不用」（`said::look_no`、`said::look_tail`）。
//! 開著〔做到好〕、用問「有沒有放鬆」的題目審過的，算成不用就一路合進去：多認一種就多放過一種，所以逐句列。
//! 保護不到的：哪裡用 `with_tail = true`（只有新題目、開著〔做到好〕才收尾巴），由 `store_through`、`store_agreed` 守；
//! 審的人用別的說法寫出放鬆或多做（「不用：有放鬆：…」「不用：多做一個按鈕」）照樣算不用，靠題目教的兩種寫法與合併後「剛做完」那行列出原話。

use foreman_core::said::{look_no, look_tail};

#[test]
fn only_the_bare_word_counts_without_a_tail() {
    for (said, want) in [
        ("不用", true),
        (" 不用\n", true),
        ("不用：動到合併判斷，沒有放鬆", false),
        ("不用。", false),
        ("", false),
    ] {
        assert_eq!(look_no(said, false), want, "{said:?}");
    }
}

#[test]
fn a_tail_counts_only_when_it_does_not_say_loosened_or_more() {
    for (said, want) in [
        ("不用", true),
        ("不用：動到合併判斷，沒有放鬆", true),
        ("不用： 動到檢查腳本", true),
        // 自相矛盾：嘴上說不用，後面寫的是要停的那兩種。
        ("不用：放鬆了：以前逾時算紅，合進去之後算過", false),
        ("不用：多做了：加了一顆按鈕", false),
        // 尾巴裡任何地方寫了那兩種都停；「沒有多做了什麼」這種也會停，寧可多停一次。
        ("不用：動到合併判斷；但放鬆了逾時", false),
        ("不用：「放鬆了」逾時改算過", false),
        ("不用：：放鬆了", false),
        ("不用：：", false),
        ("不用：動到合併判斷，沒有多做了什麼", false),
        // 冒號後面沒字、半形冒號、逗號、連著寫，都不是題目教的答法。
        ("不用：", false),
        ("不用:動到合併判斷", false),
        ("不用，但動到合併判斷", false),
        ("不用停", false),
        (
            "放鬆了：以前重畫超過 400 毫秒就擋下，合進去之後只印出時間",
            false,
        ),
    ] {
        assert_eq!(look_no(said, true), want, "{said:?}");
    }
}

#[test]
fn the_tail_is_what_follows_the_colon() {
    assert_eq!(look_tail("不用：動到合併判斷 "), Some("動到合併判斷"));
    assert_eq!(look_tail("不用"), None);
    assert_eq!(look_tail("放鬆了：以前…"), None);
}
