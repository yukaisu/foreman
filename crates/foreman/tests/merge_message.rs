//! 合併後主分支那個提交的內文：讀得出改了什麼與為什麼、不多關別張單、共同作者還在。
//!
//! 邊界：開 PR、合併是真的程式格子，GitHub 是假的（`github/fake.rs`）：沒帶內文時照專案設定「附上各個提交的訊息」自己填，
//! 提交訊息裡包在反引號的關單字樣也當成會關。
//! 保護不到：真的 GitHub 收下的樣子（合併後在練習專案走一件）。
#![allow(clippy::unwrap_used, clippy::expect_used)]

mod flow_common;
mod pr_common;
mod store_common;
mod workspace_common;

use foreman::engine::program::github::body::{NO_TEXT, SEPARATOR, quote};
use foreman::engine::program::github::merge_message::{co_authors, compose};
use foreman::store::Brief;
use pr_common::{JOB_TITLE, TABLE, each, rig};
use workspace_common::{assert_passed, pr_of, sh_git, site};

const OPEN: &str = "OPEN";
const CLOSED: &str = "CLOSED";
const BRANCH: &str = "foreman/1217-1";

const SAID: &str = "Closes #413

## 改了什麼

密碼打錯時寫出原因，順便 fixes #414。

## 為什麼

使用者以為網站壞了。

## 怎麼驗的

### 跑了什麼

1388 支全過

## 沒做，要的話說一聲

沒有。";

const WANT: &str = "改了什麼

密碼打錯時寫出原因，順便 ``fixes 工作單 #414``。

為什麼

使用者以為網站壞了。";

/// 從開工作走到合併：內文是改了什麼與為什麼，只關該關的那張。
#[test]
fn the_commit_on_main_says_what_changed_and_closes_only_its_issue() {
    let mut r = rig("message", None, each(&[SAID]));
    r.site.hub_set(|h| {
        h.issues = [412, 413, 414].map(|n| (n, OPEN.to_string())).into();
    });
    let brief = Brief {
        issue: Some(412),
        ..Brief::default()
    };
    let job = r.open_with(TABLE, brief);
    r.merge(job);
    assert_eq!(
        r.main_body().replace("``", "`"),
        format!("{}\n\nCloses #412", WANT.replace("``", "`"))
    );
    let issues = r.site.hub_state().issues;
    assert_eq!(
        [412, 413, 414].map(|n| issues[&n].as_str()),
        [CLOSED, OPEN, OPEN]
    );
}

/// 重做過、有別人推的提交、GitHub 先拒收一次再試：內文一樣，每個共同作者列一次，你自己不列。
#[test]
fn many_commits_and_a_refused_try_keep_the_text_and_the_co_authors() {
    let s = site("merge-message");
    let push = || assert_passed(s.gh_act(&s.gh_order(1, 4, "push-branch", None, &[])));
    s.coded(1, "pub fn a() { 1; }\n");
    push();
    let mut order = s.gh_order(1, 5, "open-pr", None, &[]);
    order
        .workspace
        .as_mut()
        .unwrap()
        .github
        .as_mut()
        .unwrap()
        .body = Some(format!("以下由 foreman 量的：\n{SEPARATOR}{SAID}\n"));
    assert_passed(s.gh_act(&order));
    // 做到一半你換了信箱：兩個提交各用一個，之後又換，都認得出是你自己。
    sh_git(&s.user, &["config", "user.email", "new@example.com"]);
    s.coded(1, "pub fn a() { 2; }\n");
    push();
    sh_git(&s.user, &["config", "user.email", "Third@Example.com"]);
    // 測試把控制程式那份的信箱設成同事的：同事照列。
    sh_git(&s.control(1), &["config", "user.email", "mate@example.com"]);
    let other = s.other_clone(BRANCH, "a.txt");
    std::fs::write(other.join("a.txt"), "x\n").unwrap();
    let message = "補清單\n\nCo-Authored-By: Pair <pair@example.com>\nco-authored-by: Mate <MATE@example.com>\n\
         Co-authored-by: Me <ME@example.com>\n\
         Co-authored-by: Me <12+fake-me@users.noreply.github.com>\nCo-authored-by: 沒寫信箱";
    let by = "--author=同事 <mate@example.com>";
    sh_git(&other, &["add", "-A"]);
    sh_git(&other, &["commit", "-q", by, "-m", message]);
    // 你自己手動存的：標題不是 foreman 寫的那種，信箱不分大小寫。
    let mine = "--author=使用者 <third@example.com>";
    let by_hand = ["commit", "-q", "--allow-empty", mine, "-m", "手動補的"];
    sh_git(&other, &by_hand);
    sh_git(&other, &["push", "-q", "origin", BRANCH]);

    let pr = pr_of(&s.gh_act(&s.gh_order(1, 6, "wait-ci", Some(pr_of(&s.gh_act(&order))), &[])));
    s.hub_set(|h| h.faults.policy = 1);
    let done = s.gh_act(&s.gh_order(1, 7, "merge", Some(pr.clone()), &[&pr.head]));
    assert_eq!(pr_of(&done).state, "merged");
    assert_eq!(s.hub_state().faults.policy, 0, "真的被拒過一次");
    let got = sh_git(&s.remote, &["log", "-1", "--format=%b", "main"]);
    assert_eq!(
        got.trim().replace("``", "`"),
        format!(
            "{}\n\nCo-authored-by: 同事 <mate@example.com>\nCo-authored-by: Pair <pair@example.com>",
            WANT.replace("``", "`")
        )
    );
}

/// PR 內文長得不一樣時挑出來的樣子。
#[test]
fn what_is_taken_from_the_pr_body() {
    let front = "以下由 foreman 量的：\n- 改了 3 行\n";
    let closing = format!("{front}- 合併後會關掉工作單：Closes #412\n");
    let of = |front: &str, said: &str| {
        // 真的內文一定先經過 `quote`，行首會多出一長串反引號。
        let body = format!("{front}{SEPARATOR}{}\n", quote(said));
        compose(&body, JOB_TITLE, 7, &[])
    };
    for (front, said, want) in [
        // 沒有說明、整份被使用者清空：用工作標題，不送空的。
        (front, NO_TEXT, JOB_TITLE),
        (front, "", JOB_TITLE),
        // 只有要拿掉的節：照留，好過什麼都沒有。
        (front, "## 怎麼驗的\n\n跑過", "怎麼驗的\n\n跑過"),
        // 講的是驗證碼，不是怎麼驗的。
        (front, "## 驗證碼打錯會說\n\n甲", "驗證碼打錯會說\n\n甲"),
        (front, "**改了什麼**\n甲\n\n**測試：**\n乙", "改了什麼\n甲"),
        // 程式碼區塊裡的 # 不是標題。
        (
            front,
            "甲\n```\n# 沒做\n```\n乙",
            "甲\n```\n# 沒做\n```\n乙",
        ),
        // 框線跟清單記號同一行。
        (
            front,
            "- ```\n  # x\n  ```\n1. ```\n   y\n   ```\n## 怎麼驗的\n乙\n## 為什麼\n丙",
            "- ```\n  # x\n  ```\n1. ```\n   y\n   ```\n為什麼\n丙",
        ),
        (
            front,
            "- ```\n  x\n  ```\n## 怎麼驗的\n乙",
            "- ```\n  x\n  ```",
        ),
        // 區塊裡面的清單記號不是框線的一部分。
        (
            front,
            "甲\n```\n- ```\n# 沒做\n```",
            "甲\n```\n- ```\n# 沒做\n```",
        ),
        // 區塊到同一種字、個數不少於開頭、後面沒有別的字的那行才算完。
        (
            front,
            "甲\n~~~\n```\n# 沒做\n~~~",
            "甲\n~~~\n```\n# 沒做\n~~~",
        ),
        (
            front,
            "甲\n````\n```\n# 沒做\n````",
            "甲\n````\n```\n# 沒做\n````",
        ),
        (
            front,
            "甲\n```\n```py\n# 沒做\n```",
            "甲\n```\n```py\n# 沒做\n```",
        ),
        // 說明裡有程式碼區塊時，`quote` 在行首包出的反引號比框線還長：不是框線，後面的節照挑。
        (
            front,
            "Closes #413\n\n## 改了什麼\n\n```\nx\n```\n\n## 怎麼驗的\n\n跑過",
            "改了什麼\n\n```\nx\n```",
        ),
        (
            front,
            "## 測試\n\n```\n@app.get(x)\n```\n\n## 為什麼\n\n甲",
            "為什麼\n\n甲",
        ),
        // 標題講的是改了什麼，要留。
        (
            front,
            "## 完成條件可以在網頁上改\n## 測試結果頁一眼看懂\n## 沒做到好的不再卡住",
            "完成條件可以在網頁上改\n測試結果頁一眼看懂\n沒做到好的不再卡住",
        ),
        (
            front,
            "甲\n## 每條完成條件怎麼做到的\n乙\n## 沒做的事\n丙\n## 4. 測試\n丁",
            "甲",
        ),
        (closing.as_str(), "甲", "甲\n\nCloses #412"),
        // 單已經關了，不寫關單的字。
        ("- 對應的工作單 #411 已經關了\n", "甲", "甲"),
        // AI 學程式那一行：不算。
        (
            front,
            "- 合併後會關掉工作單：Closes #9",
            "- 合併後會關掉工作單：`Closes 工作單 #9`",
        ),
    ] {
        assert_eq!(of(front, said), format!("{want}\n"), "{said}");
    }
    // 標題講的是測試、完成條件、沒做的：各種寫法都整節拿掉；講的是改了什麼就留。
    for (head, kept) in [
        ("## 檢查", false),
        ("## 這件工作的完成條件", false),
        ("## 每條完成條件的結果", false),
        ("## 完成條件怎麼達成", false),
        ("## 沒做到的", false),
        ("## 沒做，要的話說一聲", false),
        ("## ✅ 本機驗證結果", false),
        ("## 測試結果（全過）", false),
        ("## 怎麼驗的：1388 支全過", false),
        ("## 四、測試與結果", false),
        ("## 4) **測試**", false),
        ("**測試**：", false),
        ("## Test plan", false),
        ("## 防護測試的結果", false),
        ("## 怎麼驗證", false),
        ("## 怎麼測試的", false),
        ("## 怎麼確認", false),
        ("## 我怎麼驗的", false),
        ("## 怎麼驗、怎麼測", false),
        ("## 每一條完成條件：怎麼做到的", false),
        ("## 怎麼驗的那欄可以留空", true),
        ("## 完成條件可以逐條核准", true),
        ("## 完成條件對照表改成網頁", true),
        ("## 計畫要寫怎麼驗才能核准", true),
        ("## 檢查紅了會寫出是哪一支", true),
        ("## 結果", true),
    ] {
        let got = of(front, &format!("甲\n\n{head}\n\n乙"));
        assert_eq!(got.contains('乙'), kept, "{head}：{got}");
    }
    // 在 GitHub 網頁上改過，換行變成 \r\n。
    let web = format!("{closing}{SEPARATOR}甲\n\n乙\n").replace('\n', "\r\n");
    assert_eq!(
        compose(&web, JOB_TITLE, 7, &[]),
        "甲\n\n乙\n\nCloses #412\n"
    );
    // 使用者把說明刪光，連結尾的空行也沒了。
    let emptied = format!("{closing}{SEPARATOR}");
    assert_eq!(
        compose(emptied.trim_end(), JOB_TITLE, 7, &[]),
        format!("{JOB_TITLE}\n\nCloses #412\n")
    );
    // 使用者整份改寫，沒有分隔線。
    assert_eq!(compose("我自己寫的", JOB_TITLE, 7, &[]), "我自己寫的\n");
    // 工作標題也不能關單。
    assert_eq!(compose("", "Fix #12", 7, &[]), "`Fix 工作單 #12`\n");
    // 太長：切在整行，關單那行還在。
    let long = of(&closing, &format!("{}\n", "字".repeat(99)).repeat(60));
    assert!(long.chars().count() < 3100, "{}", long.chars().count());
    assert!(
        long.ends_with("字\n\n（後面還有，全文在 PR #7）\n\nCloses #412\n"),
        "{long}"
    );
    // 一整段沒有換行：照字數切，不是只剩標題。
    let long = of(front, &format!("## 改了什麼\n\n{}", "字".repeat(3500)));
    assert!(long.chars().count() > 2900, "{long}");
}

/// 提交讀不出來：少記名字，不擋合併。
#[test]
fn unreadable_commits_give_no_co_authors() {
    let s = site("merge-message-none");
    assert!(co_authors(&s.user, &s.user, "標題", "main", "0123456", "me").is_empty());
    assert!(co_authors(&s.dir.join("gone"), &s.user, "標題", "main", "HEAD", "me").is_empty());
}

/// 哪些提交算 foreman 替你存的：標題與內文那行都要對。同事取一樣的標題照樣列得到。
#[test]
fn a_colleague_with_the_same_title_is_still_listed() {
    let s = site("merge-message-same-title");
    sh_git(&s.user, &["checkout", "-q", "-b", "work"]);
    for (who, message) in [
        ("你 <old1@example.com>", "標題\n\ncollect 第 1 次"),
        (
            "你 <old2@example.com>",
            "併進主分支 1234567\n\n合併前 foreman 自動併進來，沒有衝突、AI 沒動手",
        ),
        ("甲 <a@example.com>", "標題"),
        ("乙 <b@example.com>", "併進主分支最新的\n\n順手"),
        ("丙 <c@example.com>", "別的\n\ncollect 第 1 次"),
    ] {
        let author = format!("--author={who}");
        let commit = ["commit", "-q", "--allow-empty", &author, "-m", message];
        sh_git(&s.user, &commit);
    }
    let got = co_authors(&s.user, &s.user, "標題", "main", "HEAD", "me");
    let want = [
        "甲 <a@example.com>",
        "乙 <b@example.com>",
        "丙 <c@example.com>",
    ];
    assert_eq!(got, want);
    // 工作標題有兩行：提交的標題只是第一行，照樣認得。
    let two = "標題\n第二行";
    let got = co_authors(&s.user, &s.user, two, "main", "HEAD", "me");
    assert_eq!(got, want);
}
