//! README〈AI 擋得住與擋不住的〉跟程式對得上：十三條看指令的規則都在表裡、表裡的例子真的照寫的那樣判；
//! 「AI 直接改資料檔擋不住」這類已經不成立的舊說法不再出現。
//! 保護不到：擋不住那幾條的理由寫得對不對（靠審查）。
#![allow(clippy::unwrap_used, clippy::expect_used)]

mod web_common;

use foreman::guard::rules::RULES;
use foreman::guard::{Ask, Context, places};
use std::path::PathBuf;
use web_common::{repo, section, table, ticked};

const HEADER: &str = "| 規則 | 不准的例子 | 為什麼 | 隔壁准的 |";

fn denied(rule: &str, command: &str) -> bool {
    let ctx = Context {
        home: PathBuf::from("/home/u"),
        places: places::defaults(),
    };
    let ask = Ask {
        tool: "Bash".to_string(),
        input: serde_json::json!({ "command": command }),
        agent: None,
        cwd: PathBuf::from("/home/u/.local/share/foreman/foreman.db-work/j1"),
        tool_use_id: "toolu_1".to_string(),
    };
    let rule = RULES.iter().find(|r| r.id == rule).expect(rule);
    (rule.check)(&ask, &ctx).unwrap().is_some()
}

fn readme() -> String {
    std::fs::read_to_string(repo().join("README.md")).unwrap()
}

#[test]
fn the_table_matches_the_rules() {
    let part = section(&readme(), "#### AI 擋得住與擋不住的");
    let table = table(&part, HEADER);
    let mut seen = Vec::new();
    for row in &table.rows {
        let rule = ticked(&row[0]).remove(0);
        // 這一列寫的是檔名，不是指令；它的例子在 tests/guard_control.rs。
        if rule != "login-settings-command" {
            for command in ticked(&row[1]) {
                assert!(denied(&rule, &command), "{rule} 沒擋 `{command}`");
            }
            for command in ticked(&row[3]) {
                assert!(!denied(&rule, &command), "{rule} 擋了 `{command}`");
            }
        }
        seen.push(rule);
    }
    let files = ["guard_control.rs", "guard_github.rs"];
    let ours = RULES
        .iter()
        .filter(|r| files.iter().any(|f| r.test.contains(f)));
    let mut all: Vec<&str> = ours.map(|r| r.id).collect();
    assert_eq!(all.len(), 13, "{all:?}");
    all.sort_unstable();
    seen.sort_unstable();
    assert_eq!(seen, all);
}

/// 自己接回的對話管不到，要寫在這一節：`job show` 不再給那個指令，看不到別的地方提醒。
#[test]
fn a_talk_resumed_by_hand_is_listed_as_not_guarded() {
    let part = section(&readme(), "#### AI 擋得住與擋不住的");
    let line = part.lines().find(|l| l.contains("claude --resume"));
    let line = line.expect("沒寫自己接回的對話");
    assert!(line.contains("不經過控制程式"), "{line}");
}

/// 改掉的舊說法：再出現就是有人照舊的寫。
#[test]
fn old_claims_are_gone() {
    for (file, old) in [
        ("README.md", "擋不住的：AI 直接改資料檔塞一把配對鑰匙"),
        ("README.md", "它故意把設定加回去就擋不住"),
        ("README.md", "擋不住的：AI 自己把這兩個設定加回去再開"),
        ("README.md", "擋下規則現在只擋示範"),
        ("README.md", "擋得住不小心、擋不住故意"),
        ("README.md", "要接著談，在終端機跑下面這行"),
        ("README.md", "所以只給終端機指令"),
        ("README.md", "AI 自己寫程式推（之後另一關擋）"),
        ("README.md", "這一層之後另外處理"),
        ("crates/foreman/src/cmd_job/show.rs", "要接著談"),
        ("crates/foreman/src/cmd_web.rs", "擋不住：AI 直接改資料檔"),
        (
            "crates/foreman/src/web/pair.rs",
            "直接改資料檔塞一把鑰匙擋不住",
        ),
        (
            "crates/foreman/src/cmd_stage.rs",
            "擋得住不小心，擋不住故意",
        ),
        (
            "crates/foreman/src/worker/watch.rs",
            "AI 自己把設定加回去的擋不住",
        ),
        (
            "crates/foreman/src/worker/watch.rs",
            "擋不住：AI 自己把設定加回去",
        ),
        ("crates/foreman/src/workspace/mod.rs", "擋指令的規則另外加"),
    ] {
        let text = std::fs::read_to_string(repo().join(file)).unwrap();
        assert!(!text.contains(old), "{file} 還寫著「{old}」");
    }
}
