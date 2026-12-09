//! README「巡查」那張對外動作表，跟程式的動作名單（`foreman_core::actions::ACTIONS`）對得上：
//! 名單裡每個動作在表裡剛好出現一次，表裡的動作名都在名單裡。表是名單的第二份，名單加了動作、
//! 表沒寫（沒說被砍重來怎麼辦），這裡紅。
//!
//! 邊界：讀 README 的表，第一欄每個反引號包住的名字都算（一格可以有好幾個）；「（還沒有）」開頭的列不算動作名。
//! 第二支拿寫在這裡的樣本驗比對認得出少寫、多寫、寫兩次。
//! 保護不到：表裡「被砍重來怎麼辦」寫得對不對（靠審查）。
#![allow(clippy::unwrap_used, clippy::expect_used)]

mod web_common;

use foreman_core::actions::ACTIONS;
use web_common::{repo, section, table, ticked};

const HEADER: &str = "| 動作 | 做什麼 | 被砍重來怎麼辦 |";

/// 對不上的地方，一處一句。
fn problems(readme: &str, names: &[&str]) -> Vec<String> {
    let t = table(&section(readme, "## 巡查"), HEADER);
    let listed: Vec<String> = t
        .rows
        .iter()
        .filter(|r| !r[0].starts_with("（還沒有）"))
        .flat_map(|r| ticked(&r[0]))
        .collect();
    let mut found = Vec::new();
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
    let found = problems(&readme, &names);
    assert!(found.is_empty(), "README「巡查」的對外動作表：{found:?}");
}

#[test]
fn checker_catches_missing_extra_and_twice() {
    let sample = "## 巡查\n\n\
        | 動作 | 做什麼 | 被砍重來怎麼辦 |\n|---|---|---|\n\
        | `a`、`b` | 兩個 | 查得到 |\n\
        | `b` | 又一次 | 查得到 |\n\
        | `x` | 名單沒有 | 查得到 |\n\
        | （還沒有）`y` | 之後才有 | 查不到 |\n";
    let found = problems(sample, &["a", "b", "c"]);
    assert_eq!(
        found,
        vec![
            "動作 b 在表裡出現 2 次，要剛好一次",
            "動作 c 在表裡出現 0 次，要剛好一次",
            "表裡的 x 不在程式的動作名單裡",
        ]
    );
}
