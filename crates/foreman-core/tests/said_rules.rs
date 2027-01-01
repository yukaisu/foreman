//! 審程式的人答「合併前要不要先給使用者看」那句，哪些算「不用」（`said::look_no`、`said::look_tail`）。
//! 開著〔做到好〕、用問「有沒有放鬆」的題目審過的，算成不用就一路合進去：多認一種就多放過一種，所以逐句列。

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
