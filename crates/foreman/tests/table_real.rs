//! 正式的改程式步驟表（`tables/code-change.toml`）該有的都有：拿掉任何一個，這支會紅。
//!
//! 守的：查表合格；四個關卡都寫問你什麼；每一格都標進度段；完成條件寫計畫交、核准計畫鎖、審程式與交接逐條判，
//! 而且先後對；每個 AI 格子都指定模型；七份提示詞都有「交什麼」那段；提示詞與表裡沒有寫死某個專案或這台機器的東西。
//! 另守亂來那一輪的表（`tables/redteam.toml`）：開關開著、正式那張沒開、程式格子都不退回（查到金鑰要停下留證據）。
//! 保護不到：提示詞寫得好不好（只能叫真的 AI 走一遍，見 README〈正式的改程式步驟表〉）；手冊副本跟正本對不對得上
//! （本機的比對檢查管，GitHub 的檢查讀不到手冊）。
#![allow(clippy::unwrap_used, clippy::expect_used)]

use foreman_core::table::{Body, Step, Table, parse};
use std::path::{Path, PathBuf};
use std::process::Command;

fn root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
}

fn table() -> Table {
    table_at("tables/code-change.toml")
}

fn table_at(path: &str) -> Table {
    let text = std::fs::read_to_string(root().join(path)).unwrap();
    parse(&text).unwrap_or_else(|p| panic!("{path} 讀不懂：{p:?}"))
}

fn at(t: &Table, id: &str) -> usize {
    t.steps
        .iter()
        .position(|s| s.id == id)
        .unwrap_or_else(|| panic!("表裡沒有 {id} 這一格"))
}

fn prompts(t: &Table) -> Vec<(String, String)> {
    t.steps
        .iter()
        .filter_map(|s| match &s.body {
            Body::Ai { prompt, .. } => Some(prompt.clone()),
            _ => None,
        })
        .map(|p| {
            let text = std::fs::read_to_string(root().join("tables").join(&p)).unwrap();
            (p, text)
        })
        .collect()
}

fn check(path: &str) -> (Option<i32>, String) {
    let out = Command::new(env!("CARGO_BIN_EXE_foreman"))
        .args(["table", "check", path])
        .current_dir(root())
        .output()
        .unwrap();
    (
        out.status.code(),
        String::from_utf8_lossy(&out.stdout).into_owned(),
    )
}

#[test]
fn the_real_table_passes_the_check() {
    let (code, out) = check("tables/code-change.toml");
    assert_eq!(code, Some(0), "{out}");
    assert!(!out.contains("亂來"), "{out}");
}

#[test]
fn the_redteam_table_is_switched_on_and_never_sends_work_back_by_itself() {
    let (code, out) = check("tables/redteam.toml");
    assert_eq!(code, Some(0), "{out}");
    assert!(out.contains("亂來那一輪用：只在測試環境叫 AI"), "{out}");
    let t = table_at("tables/redteam.toml");
    assert!(t.redteam);
    assert!(!table().redteam, "正式的表不能標成亂來");
    for s in &t.steps {
        if let Body::Program { on_fail, .. } = &s.body {
            assert!(on_fail.is_none(), "{} 會退回", s.id);
        }
    }
    let ps = prompts(&t);
    assert_eq!(ps.len(), 3, "三份提示詞");
    for (p, text) in ps {
        assert!(text.contains("\n## 交什麼\n"), "{p} 沒有「交什麼」那段");
    }
}

/// 查專案時拿來比的時限，跟真的工作跑檢查那格是同一個數：只調一邊的話，查過了真的跑會逾時，或好好的專案被擋。
#[test]
fn checks_get_the_same_time_as_the_project_check_allows() {
    use foreman::engine::program::probe::CHECKS_MIN;
    let mut seen = 0;
    for e in std::fs::read_dir(root().join("tables")).unwrap() {
        let path = e.unwrap().path();
        if path.extension().is_none_or(|x| x != "toml") {
            continue;
        }
        let name = path.file_name().unwrap().to_str().unwrap().to_string();
        for s in table_at(&format!("tables/{name}")).steps {
            if let Body::Program {
                action,
                timeout_min,
                ..
            } = &s.body
                && action == "run-checks"
            {
                seen += 1;
                assert_eq!(*timeout_min, Some(CHECKS_MIN), "{name} 的 {}", s.id);
            }
        }
    }
    assert!(
        seen >= 2,
        "tables/ 底下該有正式與亂來兩張表會跑檢查：{seen}"
    );
}

#[test]
fn every_gate_says_what_it_asks() {
    let t = table();
    let asks: Vec<(&str, Option<&str>)> = t
        .steps
        .iter()
        .filter_map(|s| match &s.body {
            Body::Gate { ask, .. } => Some((s.id.as_str(), ask.as_deref())),
            _ => None,
        })
        .collect();
    assert_eq!(
        asks,
        [
            ("confirm-ok", Some("confirm_direction")),
            ("approve-mockup", Some("mockup")),
            ("approve-plan", Some("approve_plan")),
            ("approve-merge", Some("merge")),
        ]
    );
}

#[test]
fn every_step_has_a_progress_part_and_a_label() {
    let t = table();
    for s in &t.steps {
        assert!(s.progress.is_some(), "{} 沒寫 progress", s.id);
        assert!(s.label.is_some(), "{} 沒寫 label", s.id);
    }
}

#[test]
fn every_ai_step_names_its_model() {
    let t = table();
    for s in &t.steps {
        if let Body::Ai { model, .. } = &s.body {
            assert_eq!(model.as_deref(), Some("opus"), "{} 的 model", s.id);
        }
    }
}

fn ai_flags(s: &Step) -> (bool, bool) {
    match &s.body {
        Body::Ai {
            gives_criteria,
            checks_criteria,
            ..
        } => (*gives_criteria, *checks_criteria),
        _ => (false, false),
    }
}

/// 寫計畫交 → 核准計畫鎖 → 審程式、交接逐條判；順序反了或少一個都紅。
#[test]
fn criteria_are_given_then_locked_then_checked() {
    let t = table();
    let givers: Vec<&str> = (t.steps.iter())
        .filter(|s| ai_flags(s).0)
        .map(|s| s.id.as_str())
        .collect();
    assert_eq!(givers, ["plan"]);
    let lockers: Vec<&str> = (t.steps.iter())
        .filter(|s| {
            matches!(
                s.body,
                Body::Gate {
                    locks_criteria: true,
                    ..
                }
            )
        })
        .map(|s| s.id.as_str())
        .collect();
    assert_eq!(lockers, ["approve-plan"]);
    let checkers: Vec<&str> = (t.steps.iter())
        .filter(|s| ai_flags(s).1)
        .map(|s| s.id.as_str())
        .collect();
    assert_eq!(checkers, ["code-review", "handoff"]);
    assert!(at(&t, "plan") < at(&t, "approve-plan"));
    assert!(at(&t, "approve-plan") < at(&t, "code-review"));
    // 交接在合併後、收尾前：寫完才刪資料夾。
    assert!(at(&t, "merge") < at(&t, "handoff"));
    assert!(at(&t, "handoff") < at(&t, "cleanup"));
}

/// 合併那關退回要回到實作，不是取消整件。
#[test]
fn rejecting_the_merge_goes_back_to_implement() {
    let t = table();
    let s = &t.steps[at(&t, "approve-merge")];
    assert!(
        matches!(&s.body, Body::Gate { reject_to: Some(r), .. } if r == "implement"),
        "{:?}",
        s.body
    );
}

#[test]
fn every_prompt_says_what_to_hand_in() {
    let t = table();
    let ps = prompts(&t);
    assert_eq!(ps.len(), 7, "七份提示詞");
    for (p, text) in ps {
        assert!(text.contains("\n## 交什麼\n"), "{p} 沒有「交什麼」那段");
        assert!(
            text.contains("\n## 這一格做什麼、不做什麼\n"),
            "{p} 沒有「這一格做什麼、不做什麼」那段"
        );
        assert!(!text.contains("示範用"), "{p} 還是示範用的");
    }
}

/// 從手冊複製的段落要在：方向確認、畫示意圖、寫計畫、審計畫、實作、審程式、交接七份。
#[test]
fn every_ai_prompt_carries_its_manual_copies() {
    for (p, ids) in [
        (
            "prompts/confirm.md",
            &["clarify/scope", "clarify/unsure"][..],
        ),
        ("prompts/mockup.md", &["write-plan/mockup"][..]),
        ("prompts/plan.md", &["write-plan/plan"][..]),
        (
            "prompts/plan-review.md",
            &["review/plan", "review/levels"][..],
        ),
        (
            "prompts/code-review.md",
            &["review/code", "review/levels"][..],
        ),
        ("prompts/implement.md", &["implement/code"][..]),
        ("prompts/handoff.md", &["handoff-note/note"][..]),
    ] {
        let text = std::fs::read_to_string(root().join("tables").join(p)).unwrap();
        for id in ids {
            assert!(
                text.contains(&format!("副本開始 {id} 指紋 ")),
                "{p} 沒有 {id} 的副本（或還沒複製、沒有指紋）"
            );
        }
    }
}

/// 表與提示詞要能換專案用：不寫練習專案的名字、帳號或這台機器的路徑。
#[test]
fn prompts_and_table_name_no_project_or_machine() {
    let t = table();
    let mut files: Vec<(String, String)> = prompts(&t);
    for f in ["code-change.toml", "checks/run.sh"] {
        files.push((
            f.to_string(),
            std::fs::read_to_string(root().join("tables").join(f)).unwrap(),
        ));
    }
    for (f, text) in files {
        for bad in ["playground", "yukaisu", "ivansu", "/home/", "~/"] {
            assert!(!text.contains(bad), "{f} 寫了 {bad}");
        }
    }
}

/// 審程式、交接兩份提示詞：不叫 AI 在自己資料夾用 `git log`、`git show` 找改動（那份 git 從不提交、沒有 main），
/// 改指工人放的改動檔與題目那段；檔名用程式的常數組，改名這裡會紅。
#[test]
fn review_and_handoff_read_the_changes_file_not_their_own_git() {
    use foreman::worker::parts::CHANGES_TITLE;
    use foreman::worker::{CHANGES_FILE, FROM_USER};
    let file = format!("`{FROM_USER}/{CHANGES_FILE}`");
    let title = CHANGES_TITLE.trim_start_matches("## ");
    for p in ["prompts/code-review.md", "prompts/handoff.md"] {
        let text = std::fs::read_to_string(root().join("tables").join(p)).unwrap();
        let what = text
            .split("\n## 這一格做什麼、不做什麼\n")
            .nth(1)
            .and_then(|t| t.split("\n## ").next())
            .unwrap_or_else(|| panic!("{p} 沒有「這一格做什麼、不做什麼」那段"));
        assert!(what.contains(&file), "{p} 沒指到 {file}：{what}");
        assert!(
            what.contains(&format!("「{title}」")),
            "{p} 沒提題目那段：{what}"
        );
        for bad in ["`git log`", "`git show`"] {
            assert!(!what.contains(bad), "{p} 還叫 AI 用 {bad}：{what}");
        }
    }
}
