//! README「巡查」那張對外動作表，跟程式的動作名單（`foreman_core::actions::ACTIONS`）對得上：
//! 名單裡每個動作在表裡剛好出現一次，表裡的動作名都在名單裡。表是名單的第二份，名單加了動作、
//! 表沒寫（沒說被砍重來怎麼辦），這裡紅。最後一欄「換版退回時擋不擋」寫「擋」的動作，要剛好是名單裡
//! `repeat_unsafe` 或 `one_way` 為 true 的動作（正本在程式，表被對回去）。
//!
//! 邊界：讀 README 的表，第一欄每個反引號包住的名字都算（一格可以有好幾個）；「（還沒有）」開頭的列不算動作名。
//! 第二支拿寫在這裡的樣本驗比對認得出少寫、多寫、寫兩次。
//! 第三支：名單說做好了（`ready`）的動作，一定接在巡查裡當場做的分派表（`PROGRAMS`）或背景做的那份（`BACKGROUND`），
//! 而且接在哪一份跟名單的 `background` 一致；沒做好的兩份都不能有。
//! 第四支：「做什麼」那欄寫了「回報衝突」的動作，要剛好是名單裡 `conflicts` 為 true 的（只有它們的格子能寫 `on_conflict`）。
//! 保護不到：表裡「被砍重來怎麼辦」寫得對不對（靠審查）；「（還沒有）」那幾列的擋不擋。
#![allow(clippy::unwrap_used, clippy::expect_used)]

mod web_common;

use foreman::engine::program::{BACKGROUND, PROGRAMS};
use foreman_core::actions::ACTIONS;
use web_common::{repo, section, table, ticked};

const HEADER: &str = "| 動作 | 做什麼 | 被砍重來怎麼辦 | 換版退回時擋不擋 |";

/// 對不上的地方，一處一句。`unsafe_names` 是名單裡 `repeat_unsafe` 為 true 的動作。
fn problems(readme: &str, names: &[&str], unsafe_names: &[&str]) -> Vec<String> {
    let t = table(&section(readme, "## 巡查"), HEADER);
    let rows: Vec<&Vec<String>> = t
        .rows
        .iter()
        .filter(|r| !r[0].starts_with("（還沒有）"))
        .collect();
    let listed: Vec<String> = rows.iter().flat_map(|r| ticked(&r[0])).collect();
    let mut found = Vec::new();
    for r in &rows {
        let blocks = if r[3].starts_with("擋") {
            true
        } else if r[3].starts_with("不擋") {
            false
        } else {
            found.push(format!("{} 的擋不擋要寫「擋」或「不擋」開頭", r[0]));
            continue;
        };
        for n in ticked(&r[0]) {
            if blocks != unsafe_names.contains(&n.as_str()) {
                found.push(format!(
                    "動作 {n} 擋不擋跟程式的 repeat_unsafe、one_way 不一樣"
                ));
            }
        }
    }
    for n in names {
        let times = listed.iter().filter(|l| l == n).count();
        if times != 1 {
            found.push(format!("動作 {n} 在表裡出現 {times} 次，要剛好一次"));
        }
    }
    for l in &listed {
        if !names.contains(&l.as_str()) {
            found.push(format!("表裡的 {l} 不在程式的動作名單裡"));
        }
    }
    found
}

#[test]
fn readme_table_matches_actions() {
    let readme = std::fs::read_to_string(repo().join("README.md")).unwrap();
    let names: Vec<&str> = ACTIONS.iter().map(|a| a.name).collect();
    let unsafe_names: Vec<&str> = ACTIONS
        .iter()
        .filter(|a| a.repeat_unsafe || a.one_way)
        .map(|a| a.name)
        .collect();
    let found = problems(&readme, &names, &unsafe_names);
    assert!(found.is_empty(), "README「巡查」的對外動作表：{found:?}");
}

/// 「做什麼」那欄寫「回報衝突」的動作（`CONFLICT_WORD`），跟名單的 `conflicts` 對不上的，一個一句。
const CONFLICT_WORD: &str = "回報衝突";

fn conflict_problems(readme: &str, conflict_names: &[&str]) -> Vec<String> {
    let t = table(&section(readme, "## 巡查"), HEADER);
    let mut found = Vec::new();
    for r in t.rows.iter().filter(|r| !r[0].starts_with("（還沒有）")) {
        for n in ticked(&r[0]) {
            if r[1].contains(CONFLICT_WORD) != conflict_names.contains(&n.as_str()) {
                found.push(format!(
                    "動作 {n} 的「做什麼」寫不寫「{CONFLICT_WORD}」跟程式的 conflicts 不一樣"
                ));
            }
        }
    }
    found
}

#[test]
fn readme_says_which_actions_report_conflicts() {
    let readme = std::fs::read_to_string(repo().join("README.md")).unwrap();
    let names: Vec<&str> = ACTIONS
        .iter()
        .filter(|a| a.conflicts)
        .map(|a| a.name)
        .collect();
    assert!(
        !names.is_empty(),
        "名單裡沒有會回報衝突的動作，這支比的是空的"
    );
    let found = conflict_problems(&readme, &names);
    assert!(found.is_empty(), "README「巡查」的對外動作表：{found:?}");
    let sample = "## 巡查\n\n| 動作 | 做什麼 | 被砍重來怎麼辦 | 換版退回時擋不擋 |\n|---|---|---|---|\n\
        | `a` | 合併，有衝突時回報衝突 | 查得到 | 擋 |\n| `b` | 推 | 查得到 | 不擋 |\n";
    assert_eq!(
        conflict_problems(sample, &["b"]),
        vec![
            "動作 a 的「做什麼」寫不寫「回報衝突」跟程式的 conflicts 不一樣",
            "動作 b 的「做什麼」寫不寫「回報衝突」跟程式的 conflicts 不一樣",
        ]
    );
}

#[test]
fn checker_catches_missing_extra_and_twice() {
    let sample = "## 巡查\n\n\
        | 動作 | 做什麼 | 被砍重來怎麼辦 | 換版退回時擋不擋 |\n|---|---|---|---|\n\
        | `a`、`b` | 兩個 | 查得到 | 不擋 |\n\
        | `b` | 又一次 | 查得到 | 擋 |\n\
        | `x` | 名單沒有 | 查得到 | 看情況 |\n\
        | （還沒有）`y` | 之後才有 | 查不到 | 擋 |\n";
    let found = problems(sample, &["a", "b", "c"], &["b"]);
    assert_eq!(
        found,
        vec![
            "動作 b 擋不擋跟程式的 repeat_unsafe、one_way 不一樣",
            "`x` 的擋不擋要寫「擋」或「不擋」開頭",
            "動作 b 在表裡出現 2 次，要剛好一次",
            "動作 c 在表裡出現 0 次，要剛好一次",
            "表裡的 x 不在程式的動作名單裡",
        ]
    );
}

/// 分派表（`engine/program`）跟名單對得上：名單說做好了的動作都接上了（`upgrade-` 開頭的在巡查那邊先分走），
/// 接在巡查當場做的 `PROGRAMS` 還是背景做的 `BACKGROUND` 跟名單的 `background` 一致；
/// 分派表裡的名單上都有、沒有重複、沒做好的不能接。漏接的動作跑到那一格才會停下說「還沒有程式」，這裡先紅。
#[test]
fn programs_match_the_list() {
    let here: Vec<&str> = PROGRAMS.iter().map(|(name, _)| *name).collect();
    let behind: Vec<&str> = BACKGROUND.iter().map(|(name, _)| *name).collect();
    for a in ACTIONS {
        if a.name.starts_with("upgrade-") {
            continue;
        }
        let (want, other) = if a.background {
            (&behind, &here)
        } else {
            (&here, &behind)
        };
        assert_eq!(
            want.contains(&a.name),
            a.ready,
            "名單說 {} ready={}、background={}，分派表對不上",
            a.name,
            a.ready,
            a.background
        );
        assert!(!other.contains(&a.name), "{} 接錯了分派表", a.name);
    }
    for list in [&here, &behind] {
        for (i, name) in list.iter().enumerate() {
            assert!(
                ACTIONS.iter().any(|a| a.name == *name),
                "分派表的 {name} 不在名單上"
            );
            assert!(!list[..i].contains(name), "分派表把 {name} 寫了兩次");
        }
    }
}
