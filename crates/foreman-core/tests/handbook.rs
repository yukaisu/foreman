//! 提示詞裡的手冊記號：哪些行算記號、寫壞的報第幾行、從手冊的檔找出那一段、換進去。
//!
//! 邊界：輸入全是寫在這裡的字，沒有讀檔。
//! 保護不到：派工時真的讀哪些檔、讀不到時不起 AI（`crates/foreman/tests/handbook_live.rs`）；
//! 查步驟表時報哪一種問題（`table_problems.rs`）。
#![allow(clippy::unwrap_used, clippy::expect_used)]

use foreman_core::handbook::{BadMark, NoSection, SectionId, fill, marks, section};

fn id(text: &str) -> SectionId {
    let mut found = marks(&format!("<!-- 手冊 {text} -->")).unwrap();
    assert_eq!(found.len(), 1);
    found.remove(0).1
}

fn file(name: &str, text: &str) -> (String, String) {
    (name.to_string(), text.to_string())
}

#[test]
fn marks_are_listed_with_their_line_numbers() {
    let text = "# 題目\n<!-- 手冊 review/code -->\n\n  <!-- 手冊 write-plan/plan-2 -->  \n<!-- 一般的註解 -->\n手冊那份\n";
    let found: Vec<(usize, String)> = (marks(text).unwrap().into_iter())
        .map(|(line, id)| (line, id.to_string()))
        .collect();
    assert_eq!(
        found,
        [
            (2, "review/code".to_string()),
            (4, "write-plan/plan-2".to_string())
        ]
    );
    assert_eq!(id("review/code").folder(), "review");
}

/// 看得出想寫記號、卻寫錯的都要報，不當成一般註解：放過的話 AI 少一段標準，沒有人知道。
#[test]
fn a_mark_that_is_almost_right_is_reported_not_skipped() {
    for bad in [
        "<!-- 手冊 -->",
        "<!-- 手冊 review -->",
        "<!-- 手冊 review/ -->",
        "<!-- 手冊 /code -->",
        "<!-- 手冊 Review/code -->",
        "<!-- 手冊 review/code/more -->",
        "<!-- 手冊 ../code -->",
        "<!-- 手冊 review/../code -->",
        "<!-- 手冊  review/code -->",
        "<!-- 手冊 review/code",
        "<!--手冊 review/code-->",
        "- <!-- 手冊 review/code -->",
        "<!-- 手冊 review/code --> 後面有字",
        "<!-- 手冊 review/code --> <!-- 手冊 review/levels -->",
    ] {
        let text = format!("第一行\n{bad}\n");
        let want = BadMark {
            line: 2,
            text: bad.to_string(),
        };
        assert_eq!(marks(&text), Err(want), "{bad}");
        let said = fill(&text, |_| Ok("內容".to_string())).unwrap_err();
        assert!(said.contains("第 2 行") && said.contains(bad), "{said}");
    }
}

#[test]
fn a_section_is_the_text_between_its_two_lines() {
    let files = [
        file(
            "SKILL.md",
            "前言\n<!-- 標準開始 review/levels｜輕重（說明） -->\n輕重\n<!-- 標準結束 review/levels -->\n",
        ),
        file(
            "references/code.md",
            "<!-- 標準開始 review/code｜審程式（說明） -->\n\n  縮排留著  \n\n第二行\t\n\n<!-- 標準結束 review/code -->\n後面\n",
        ),
    ];
    // 中間的空行、行首的縮排留著；行尾空白、頭尾空行去掉。
    assert_eq!(
        section(&files, &id("review/code")).unwrap(),
        "  縮排留著\n\n第二行"
    );
    assert_eq!(section(&files, &id("review/levels")).unwrap(), "輕重");
}

/// 手冊那邊的檢查收這種寫法，這裡不收的話，提交時說對、派工時說沒有結尾。
#[test]
fn a_fence_without_the_last_space_still_counts() {
    let text = "<!-- 標準開始 review/code-->\n字\n<!-- 標準結束 review/code-->\n";
    assert_eq!(
        section(&[file("a.md", text)], &id("review/code")).as_deref(),
        Ok("字")
    );
}

#[test]
fn a_section_that_cannot_be_trusted_says_which_way_it_is_broken() {
    const START: &str = "<!-- 標準開始 review/code｜審程式 -->\n";
    const END: &str = "<!-- 標準結束 review/code -->\n";
    let at = |text: &str| section(&[file("a.md", text)], &id("review/code"));
    let a = || "a.md".to_string();
    assert_eq!(section(&[], &id("review/code")), Err(NoSection::Missing));
    // 名字只差後面幾個字的不算同一段。
    let longer = format!("{START}x\n{END}").replace("review/code", "review/code-2");
    assert_eq!(at(&longer), Err(NoSection::Missing));
    assert_eq!(at(&format!("x\n{END}")), Err(NoSection::Missing));
    assert_eq!(
        at(&format!("{START}一\n{END}{START}二\n{END}")),
        Err(NoSection::Twice(vec![a(), a()]))
    );
    assert_eq!(
        at(&format!("{START}一\n")),
        Err(NoSection::Unclosed(a())),
        "檔寫到一半"
    );
    // 少了自己的結束、後面接著別段：不把別段也算進來。
    let next = "<!-- 標準開始 review/levels -->\n別段\n<!-- 標準結束 review/levels -->\n";
    assert_eq!(
        at(&format!("{START}一\n{next}{END}")),
        Err(NoSection::Unclosed(a()))
    );
    assert_eq!(
        at(&format!("{START}\n  \n{END}")),
        Err(NoSection::Empty(a()))
    );
    // 兩個檔各有一段也是兩次。
    let one = format!("{START}一\n{END}");
    let two = [file("a.md", &one), file("references/b.md", &one)];
    assert_eq!(
        section(&two, &id("review/code")),
        Err(NoSection::Twice(vec![a(), "references/b.md".to_string()]))
    );
}

#[test]
fn filling_replaces_the_whole_mark_line_once() {
    let text = "前\n<!-- 手冊 review/code -->\n\n<!-- 手冊 review/levels -->\n後";
    let filled = fill(text, |id| {
        Ok(match id.to_string().as_str() {
            // 手冊的內容裡有長得像記號的行：照原樣給 AI，不再換一次。
            "review/code" => "一\n<!-- 手冊 review/levels -->".to_string(),
            other => format!("〔{other}〕"),
        })
    });
    assert_eq!(
        filled.unwrap(),
        "前\n一\n<!-- 手冊 review/levels -->\n\n〔review/levels〕\n後"
    );
    // 沒有記號就一個字都不動，連換行的寫法也是。
    let plain = "沒有記號\r\n<!-- 註解 -->\n";
    assert_eq!(
        fill(plain, |_| Err("不該叫".to_string())).unwrap(),
        plain,
        "沒有記號的題目不動"
    );
    let why = fill(text, |_| Err("讀不到".to_string())).unwrap_err();
    assert_eq!(why, "讀不到");
}
