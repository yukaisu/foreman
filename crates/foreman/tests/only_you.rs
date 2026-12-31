//! 改到就一定要本人按〔合併〕的檔怎麼比、同一個 repo 的清單怎麼合起來、一次登記會少掉哪幾項（`only_you.rs`）。
//!
//! 邊界：純計算，不碰檔案。登記與誰能減見 `cli_project.rs`、`inbox_who.rs`；合併時真的停下見 `github_flow.rs`。
#![allow(clippy::unwrap_used, clippy::expect_used)]

use foreman::only_you::{covers, good, hit, list_for, lost, some};
use foreman::store::Project;

fn words(list: &[&str]) -> Vec<String> {
    list.iter().map(ToString::to_string).collect()
}

fn project(name: &str, remote: &str, only_you: &[&str]) -> Project {
    Project {
        name: name.to_string(),
        path: format!("/work/{name}"),
        remote: (!remote.is_empty()).then(|| remote.to_string()),
        branch: "main".to_string(),
        checks: None,
        pick: None,
        ui_paths: None,
        lessons: None,
        pr_title: None,
        keep_running: None,
        only_you: (!only_you.is_empty()).then(|| words(only_you)),
        merge_behind: false,
    }
}

#[test]
fn only_relative_paths_with_single_stars_are_accepted() {
    for ok in [
        "hooks/",
        "a.md",
        "bin/wf*",
        "settings*.json",
        "*/x",
        "a*b*c",
        "*",
    ] {
        assert!(good(ok), "{ok}");
    }
    for bad in [
        "", "/", "/etc/x", "../x", "a/../b", "./a", "a//b", "**", "a/**/b", "a**", " a", "a ",
        "~/x", "c:/x", "a\\b",
    ] {
        assert!(!good(bad), "{bad:?}");
    }
}

#[test]
fn items_cover_the_files_they_name() {
    for (item, path, want) in [
        ("hooks/", "hooks/gate.py", true),
        ("hooks/", "hooks/a/b.py", true),
        // 整個資料夾換成捷徑或別的 repo 時，改到的路徑就叫 hooks。
        ("hooks/", "hooks", true),
        ("hooks/", "hooks2/a", false),
        ("hooks/", "a/hooks/b", false),
        ("hooks", "hooks", true),
        ("hooks", "hooks/gate.py", false),
        ("bin/wf*", "bin/wf", true),
        ("bin/wf*", "bin/wfboard.py", true),
        ("bin/wf*", "bin/wf/a", false),
        ("bin/wf*", "bin/a/wf", false),
        ("bin/wf*", "bin/xwf", false),
        ("settings*.json", "settings.local.json", true),
        ("settings*.json", "a/settings.json", false),
        ("*.json", "a.json", true),
        ("a*a", "a", false),
        ("a*b*c", "a1b2c", true),
        ("a*b*c", "abc", true),
        ("a*b*c", "acb", false),
        ("a*b*b", "ab", false),
        ("*/run/", "x/run/y", true),
        ("*/run/", "run/y", false),
        ("Hooks/", "hooks/a", false),
    ] {
        assert_eq!(covers(item, path), want, "{item} 對 {path}");
    }
}

#[test]
fn hits_are_listed_and_long_lists_are_cut() {
    let paths = words(&["README.md", "bin/wf", "hooks/a"]);
    let got = hit(&words(&["hooks/", "bin/wf*"]), &paths);
    assert_eq!(got, ["bin/wf", "hooks/a"]);
    assert_eq!(hit(&[], &paths), Vec::<String>::new());
    let five = words(&["1", "2", "3", "4", "5"]);
    assert_eq!(some(&five, 5), "1、2、3、4、5");
    let six = words(&["1", "2", "3", "4", "5", "6"]);
    assert_eq!(some(&six[..5], 6), "1、2、3、4、5 等 6 個");
}

#[test]
fn every_name_of_the_same_repo_shares_one_list() {
    let all = [
        project("a", "https://github.com/O/Demo.git", &["hooks/", "x"]),
        project("b", "git@github.com:o/demo", &["x", "y"]),
        project("c", "https://github.com/o/other", &["z"]),
        project("d", "", &["w"]),
        project("e", "", &[]),
    ];
    for (i, want) in [
        (0, &["hooks/", "x", "y"][..]),
        (1, &["hooks/", "x", "y"]),
        (2, &["z"]),
        (3, &["w"]),
        (4, &[]),
    ] {
        assert_eq!(list_for(&all, &all[i]), want, "{}", all[i].name);
    }
}

#[test]
fn a_registration_that_drops_protection_names_what_is_lost() {
    const URL: &str = "https://github.com/o/demo";
    let one = [project("a", URL, &["hooks/", "x"])];
    let two = [
        one[0].clone(),
        project("b", "git@github.com:O/Demo.git", &["x"]),
    ];
    for (what, before, new, want) in [
        (
            "加一項",
            &one[..],
            project("a", URL, &["hooks/", "x", "y"]),
            &[][..],
        ),
        ("沒變", &one, project("a", URL, &["x", "hooks/"]), &[]),
        ("清掉", &one, project("a", URL, &[]), &["hooks/", "x"]),
        ("改短", &one, project("a", URL, &["hooks/"]), &["x"]),
        (
            "換成更寬的",
            &one,
            project("a", URL, &["hooks/", "*"]),
            &["x"],
        ),
        ("另開一個名字、沒給", &one, project("c", URL, &[]), &[]),
        (
            "換到別的 repo",
            &one,
            project("a", "https://github.com/o/z", &["hooks/", "x"]),
            &["hooks/", "x"],
        ),
        (
            "改成只用本機",
            &one,
            project("a", "", &["hooks/", "x"]),
            &["hooks/", "x"],
        ),
        (
            "網址換大小寫",
            &one,
            project("a", "https://github.com/O/DEMO", &["hooks/", "x"]),
            &[],
        ),
        ("另一份還蓋著 x", &two, project("a", URL, &["hooks/"]), &[]),
        ("另一份只蓋著 x", &two, project("a", URL, &[]), &["hooks/"]),
        ("原本沒登記", &[], project("a", URL, &[]), &[]),
    ] {
        assert_eq!(lost(before, &new), want, "{what}");
    }
}
