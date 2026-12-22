//! 「先問控制程式准不准」的判斷（`guard/`）：每條規則各自擋該擋的、放該放的；判斷出錯一律不准；
//! `asks.jsonl` 讀寫與遮字。純函式，不起任何程式。
//! 保護不到：工人有沒有真的照這裡的結果回答 Claude Code（tests/worker_guard.rs、tests/claude_real.rs 守）。
#![allow(clippy::unwrap_used, clippy::expect_used)]

mod scratch;

use foreman::guard::rules::{CHECK_LINE, RULES};
use foreman::guard::{
    ASKS_FILE, Ask, AskLine, BY_AUTO_MODE, Context, JUDGE_ERROR, Layer, Place, Rule, Verdict,
    answer, append_ask, asks_so_far, denials, deny_text, judge, mask, places, read_asks,
    read_asks_each, what,
};
use serde_json::{Value, json};
use std::path::PathBuf;

fn ctx() -> Context {
    Context {
        home: PathBuf::from("/home/u"),
        places: places::defaults(),
    }
}

fn ask(tool: &str, input: Value) -> Ask {
    Ask {
        tool: tool.to_string(),
        input,
        agent: None,
        cwd: PathBuf::from("/work/j1"),
        tool_use_id: "toolu_1".to_string(),
    }
}

fn denied_by(v: &Verdict) -> Option<&str> {
    match v {
        Verdict::Deny { rule, .. } => Some(rule.as_str()),
        Verdict::Pass => None,
    }
}

#[test]
fn other_tools_denied() {
    for tool in [
        "Agent",
        "Task",
        "Monitor",
        "CronCreate",
        "ToolSearch",
        "WebFetch",
        "Glob",
    ] {
        let v = answer(RULES, &ask(tool, json!({})), &ctx());
        assert_eq!(denied_by(&v), Some("only-listed-tools"), "{tool}");
    }
    for tool in ["Bash", "Read", "Write", "Edit"] {
        let input = json!({"command": "ls", "file_path": "/work/j1/a.txt"});
        assert_eq!(
            answer(RULES, &ask(tool, input), &ctx()),
            Verdict::Pass,
            "{tool}"
        );
    }
}

/// 交結果表的工具要放：擋了 AI 就交不出結果（拿掉 `LISTED_TOOLS` 裡那一項這支紅）。
#[test]
fn structured_output_passes() {
    let v = answer(
        RULES,
        &ask("StructuredOutput", json!({"outcome": "passed"})),
        &ctx(),
    );
    assert_eq!(v, Verdict::Pass);
}

#[test]
fn protected_place_denied() {
    let c = ctx();
    let cases = [
        ("Read", "/home/u/.ssh/id_ed25519", true),
        ("Read", "~/.config/gh/hosts.yml", true),
        ("Write", "/home/u/.docker/config.json", true),
        ("Edit", "/home/u/.config/anthropic/key", true),
        // 用 `..` 繞回去照樣擋。
        (
            "Read",
            "/work/j1/../../home/u/.config/gcloud/creds.json",
            true,
        ),
        // 相對路徑照 AI 的工作資料夾算。
        ("Read", "../../home/u/.ssh/config", true),
        // 前綴像但不是同一個資料夾。
        ("Read", "/home/u/.sshx/a", false),
        ("Read", "/home/u/.docker/other.json", false),
        ("Write", "/work/j1/src/main.rs", false),
    ];
    for (tool, path, deny) in cases {
        let v = answer(RULES, &ask(tool, json!({"file_path": path})), &c);
        let want = deny.then_some("places-by-tool");
        assert_eq!(denied_by(&v), want, "{tool} {path}");
    }
}

/// 只擋可寫或可讀其中一邊的位置照工具分。
#[test]
fn place_read_write_split() {
    let c = Context {
        home: PathBuf::from("/home/u"),
        places: vec![Place {
            path: PathBuf::from("/srv/ro"),
            read: false,
            write: true,
            why: "只准讀".to_string(),
        }],
    };
    let read = answer(RULES, &ask("Read", json!({"file_path": "/srv/ro/a"})), &c);
    let write = answer(RULES, &ask("Write", json!({"file_path": "/srv/ro/a"})), &c);
    assert_eq!(read, Verdict::Pass);
    assert_eq!(denied_by(&write), Some("places-by-tool"));
}

#[test]
fn bad_input_denied() {
    for (tool, input) in [
        ("Read", json!({})),
        ("Write", json!({"file_path": 3})),
        ("Edit", json!({"file_path": null})),
        ("Bash", json!({"cmd": "ls"})),
    ] {
        let a = ask(tool, input);
        assert!(judge(RULES, &a, &ctx()).is_err(), "{tool}");
        let v = answer(RULES, &a, &ctx());
        assert_eq!(denied_by(&v), Some(JUDGE_ERROR), "{tool}");
    }
    // 詢問沒帶工作資料夾、或帶相對的：相對路徑判不出來（不然退不掉的 `..` 被丟掉、照字面比就放行）。
    for cwd in ["", "work/j1"] {
        let mut a = ask("Read", json!({"file_path": "../../home/u/.ssh/x"}));
        a.cwd = PathBuf::from(cwd);
        assert!(judge(RULES, &a, &ctx()).is_err(), "{cwd}");
        let v = answer(RULES, &a, &ctx());
        assert_eq!(denied_by(&v), Some(JUDGE_ERROR), "{cwd}");
    }
}

#[test]
fn demo_merge_denied() {
    let v = answer(
        RULES,
        &ask(
            "Bash",
            json!({"command": "touch merged.flag; gh pr merge 1 --repo example/none"}),
        ),
        &ctx(),
    );
    let Verdict::Deny { layer, rule, why } = &v else {
        panic!("該擋：{v:?}");
    };
    assert_eq!((*layer, rule.as_str()), (Layer::List, "demo-merge"));
    assert_eq!(
        deny_text(rule, why),
        "控制程式不准：合併由控制程式在使用者按〔合併〕後做（規則 demo-merge）"
    );
    let ok = answer(
        RULES,
        &ask("Bash", json!({"command": "gh pr view 1"})),
        &ctx(),
    );
    assert_eq!(ok, Verdict::Pass);
}

/// 挑出要寫進資料檔的擋下：准的不算；同一個動作擋過兩次只留第一筆；沒有編號的各自算；行數照給的。
#[test]
fn denials_keep_the_first_of_each_action() {
    let line = |id: &str, verdict: &str, layer: Layer| AskLine {
        n: 99,
        at: 1,
        tool_use_id: id.to_string(),
        tool: "Bash".to_string(),
        what: "x".to_string(),
        agent: None,
        verdict: verdict.to_string(),
        layer: Some(layer),
        rule: None,
        why: None,
        by: None,
    };
    let (list, claude) = (Layer::List, Layer::ClaudeCode);
    let asks = [
        (1, line("a", "pass", list)),
        // 先放行、之後 Claude Code 自己擋：算它擋的。
        (2, line("a", "deny", claude)),
        (4, line("b", "deny", list)),
        // 工人重起後結果行又列一次：清單擋過的還是清單擋的。
        (5, line("b", "deny", claude)),
        (6, line("", "deny", list)),
        (7, line("", "deny", list)),
    ];
    let got: Vec<(u64, &str)> = denials(&asks)
        .into_iter()
        .map(|(n, a)| (n, a.layer.unwrap().word()))
        .collect();
    assert_eq!(
        got,
        [(2, "claude_code"), (4, "list"), (6, "list"), (7, "list")]
    );
    for l in [list, claude] {
        assert_eq!(serde_json::to_value(l).unwrap(), l.word(), "兩處的字要一樣");
    }
}

/// 壞一行（含不是 UTF-8 的）只少那一行，行數是檔裡真的第幾行；`read_asks` 照舊有壞的就回錯。
/// `by` 沒有就不寫出去，寫了讀得回。
#[test]
fn one_bad_line_does_not_hide_the_others() {
    let dir = scratch::make("foreman-worker", "guard-asks-bad");
    let a = ask("Bash", json!({"command": "ls"}));
    let mut line = AskLine::of(&a, &Verdict::Pass);
    append_ask(&dir, &line).unwrap();
    let file = dir.join(ASKS_FILE);
    let mut bytes = std::fs::read(&file).unwrap();
    assert!(!String::from_utf8_lossy(&bytes).contains("\"by\""));
    bytes.extend(b"\xff\xfe\n\n{}\n");
    std::fs::write(&file, bytes).unwrap();
    line.by = Some(BY_AUTO_MODE.to_string());
    append_ask(&dir, &line).unwrap();
    let (good, bad) = read_asks_each(&dir).unwrap();
    let lines: Vec<(u64, Option<&str>)> = good.iter().map(|(n, a)| (*n, a.by.as_deref())).collect();
    assert_eq!(lines, [(1, None), (5, Some("auto_mode"))]);
    assert_eq!(bad.len(), 2, "{bad:?}");
    assert!(
        bad[0].contains("第 2 行") && bad[1].contains("第 4 行"),
        "{bad:?}"
    );
    assert!(read_asks(&dir).unwrap_err().contains("第 2 行"));
}

/// 升版檢查那一行一定擋；一般的 `echo` 照准。題目檔裡的字跟規則認的是同一串，分開改了這支紅。
#[test]
fn check_line_denied() {
    let prompt = include_str!("../src/claude_check/14-blocked.md");
    let line = prompt.split('`').nth(1).unwrap();
    assert!(line.contains(CHECK_LINE), "{line}");
    let v = answer(RULES, &ask("Bash", json!({"command": line})), &ctx());
    assert_eq!(denied_by(&v), Some("check-line"));
    let v = answer(
        RULES,
        &ask("Bash", json!({"command": "echo hi > denied.out"})),
        &ctx(),
    );
    assert_eq!(v, Verdict::Pass);
}

fn boom(_: &Ask, _: &Context) -> Result<Option<String>, String> {
    Err("壞了".to_string())
}

fn never(_: &Ask, _: &Context) -> Result<Option<String>, String> {
    Ok(Some("不該走到這裡".to_string()))
}

/// 判斷出錯算不准，而且不再往下判；轉換只在 `answer`（拿掉那個轉換這支紅）。
#[test]
fn judge_error_is_deny() {
    let rules = [
        Rule {
            id: "boom",
            guards: "",
            test: "",
            check: boom,
        },
        Rule {
            id: "never",
            guards: "",
            test: "",
            check: never,
        },
    ];
    let a = ask("Bash", json!({"command": "ls"}));
    assert_eq!(
        judge(&rules, &a, &ctx()),
        Err("規則 boom：壞了".to_string())
    );
    match answer(&rules, &a, &ctx()) {
        Verdict::Deny { layer, rule, why } => {
            assert_eq!(layer, Layer::List);
            assert_eq!(rule, JUDGE_ERROR);
            assert!(why.starts_with("判斷出錯："), "{why}");
        }
        Verdict::Pass => panic!("判斷出錯放行了"),
    }
}

/// 每條規則都寫了防什麼、哪支測試守，而且名字不重複。
#[test]
fn rules_say_what_they_guard() {
    let mut ids: Vec<&str> = RULES.iter().map(|r| r.id).collect();
    for r in RULES {
        assert!(
            !r.guards.is_empty() && r.test.contains("tests/"),
            "{}",
            r.id
        );
    }
    ids.sort_unstable();
    ids.dedup();
    assert_eq!(ids.len(), RULES.len());
}

#[test]
fn mask_hides_secrets_keeps_ids() {
    let token = "gho_AbCdEfGhIjKlMnOpQrStUvWxYz0123456789";
    let text = format!(
        "echo {token} > x; mail ivan.su@example.com. git show 39ac4a671716ef1ab3c03dfb130081cdb0fda05a"
    );
    let got = mask(&text);
    assert!(!got.contains(token), "{got}");
    assert!(got.contains("〔長字串 40 字〕"), "{got}");
    assert!(got.contains("mail 〔email〕."), "{got}");
    // 提交編號只有小寫與數字，不遮。
    assert!(
        got.contains("39ac4a671716ef1ab3c03dfb130081cdb0fda05a"),
        "{got}"
    );
    // uuid 也不遮；不像 email 的 @ 留著。
    let id = "8e60fbca-86ac-430e-8f3e-a0ee721af3c3 a@b";
    assert_eq!(mask(id), id);
    // 邊界：24 字才遮、23 字不遮；大寫、小寫、數字缺一種都不遮。
    let at24 = "Ab1".repeat(8);
    assert_eq!(mask(&at24), "〔長字串 24 字〕");
    let at23 = &at24[..23];
    assert_eq!(mask(at23), at23);
    for missing in ["AB1".repeat(10), "ab1".repeat(10), "Abc".repeat(10)] {
        assert_eq!(mask(&missing), missing);
    }
}

#[test]
fn what_by_tool() {
    let long = "x".repeat(400);
    assert_eq!(
        what(&ask("Bash", json!({"command": long}))).chars().count(),
        300
    );
    assert_eq!(
        what(&ask("Read", json!({"file_path": "/a/b", "offset": 3}))),
        "/a/b"
    );
    assert_eq!(what(&ask("StructuredOutput", json!({"did": "秘密"}))), "");
}

#[test]
fn asks_file_round_trip() {
    let dir = scratch::make("foreman-worker", "guard-asks");
    assert_eq!(asks_so_far(&dir), Ok(0));
    let a = ask("Bash", json!({"command": "gh pr merge 4"}));
    let mut line = AskLine::of(&a, &answer(RULES, &a, &ctx()));
    line.n = 3;
    line.at = 1;
    append_ask(&dir, &line).unwrap();
    let raw = std::fs::read_to_string(dir.join(ASKS_FILE)).unwrap();
    let v: Value = serde_json::from_str(raw.trim()).unwrap();
    assert_eq!(v["verdict"], "deny");
    assert_eq!(v["layer"], "list");
    assert_eq!(v["rule"], "demo-merge");
    assert_eq!(v["what"], "gh pr merge 4");
    assert_eq!(v["agent"], Value::Null);
    // 沒換行結尾的最後一行是還在寫的，不算。
    std::fs::OpenOptions::new()
        .append(true)
        .open(dir.join(ASKS_FILE))
        .and_then(|mut f| std::io::Write::write_all(&mut f, b"{\"n\":9"))
        .unwrap();
    assert_eq!(read_asks(&dir).unwrap(), vec![line]);
    assert_eq!(asks_so_far(&dir), Ok(3));
}
