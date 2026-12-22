//! 本機保護清單（`guard/local.rs`）：讀得懂的每一種寫法換成哪個位置；讀不懂的每一種都回錯、寫得出哪裡不對。
//!
//! 邊界：設定檔與它指的 Claude Code 設定都是暫存資料夾裡的假檔，家目錄是假的路徑。
//! 保護不到：讀不懂時真的不起 AI（tests/watch_tick.rs）、進得了派工單（tests/cli_run_claude.rs）。
#![allow(clippy::unwrap_used, clippy::expect_used)]

mod scratch;

use foreman::guard::local::{default_file, load};
use serde_json::json;
use std::path::{Path, PathBuf};

const HOME: &str = "/home/u";

struct Site {
    dir: PathBuf,
}

impl Site {
    fn new(name: &str) -> Site {
        Site {
            dir: scratch::make("foreman-worker", &format!("guard-local-{name}")),
        }
    }

    /// 寫 guard.toml 再讀；`@list` 換成這裡那份 settings.json 的路徑。回（路徑, 擋讀, 擋寫）。
    fn load(&self, text: &str) -> Result<Vec<(String, bool, bool)>, String> {
        let file = self.dir.join("guard.toml");
        let list = self.dir.join("settings.json");
        std::fs::write(&file, text.replace("@list", list.to_str().unwrap())).unwrap();
        let places = load(&file, Path::new(HOME))?.expect("檔在卻說不在");
        Ok(places
            .into_iter()
            .map(|p| (p.path.display().to_string(), p.read, p.write))
            .collect())
    }

    fn deny(&self, rules: serde_json::Value) {
        let text = json!({"permissions": {"deny": rules}}).to_string();
        std::fs::write(self.dir.join("settings.json"), text).unwrap();
    }
}

fn place(path: &str) -> String {
    format!(
        "format = 1\n[[place]]\npath = {path:?}\nread = true\nwrite = false\nwhy = \"本機的\"\n"
    )
}

fn both(path: &str) -> (String, bool, bool) {
    (path.to_string(), true, true)
}

#[test]
fn a_missing_file_is_none_and_an_empty_list_is_fine() {
    let s = Site::new("missing");
    assert_eq!(load(&s.dir.join("guard.toml"), Path::new(HOME)), Ok(None));
    assert_eq!(s.load("format = 1\n"), Ok(vec![]));
}

#[test]
fn paths_are_taken_from_home() {
    let s = Site::new("paths");
    for (raw, want) in [
        ("/srv/keys", "/srv/keys"),
        ("~/keys/a", "/home/u/keys/a"),
        ("keys/./b/", "/home/u/keys/b"),
        ("Photos (old)/a", "/home/u/Photos (old)/a"),
        ("Photos (~old)/a", "/home/u/Photos (~old)/a"),
    ] {
        assert_eq!(
            s.load(&place(raw)),
            Ok(vec![(want.to_string(), true, false)]),
            "{raw}"
        );
    }
}

/// 哪一類、內容平常會不會變可以不寫；寫了就照寫的，寫錯類別要說。
#[test]
fn kind_and_steady_are_optional() {
    use foreman::guard::PlaceKind;
    let s = Site::new("kind");
    let file = s.dir.join("guard.toml");
    for (more, want) in [
        ("", Some((PlaceKind::Key, false))),
        (
            "kind = \"old_tools\"\nsteady = true\n",
            Some((PlaceKind::OldTools, true)),
        ),
        ("kind = \"別的\"\n", None),
    ] {
        std::fs::write(&file, format!("{}{more}", place("/srv/x"))).unwrap();
        let got = load(&file, Path::new(HOME)).ok().flatten();
        assert_eq!(got.map(|l| (l[0].kind, l[0].steady)), want, "{more}");
    }
}

/// 擋讀清單：使用者現在那份的兩種寫法（絕對路徑、結尾 `/**`）與家目錄的寫法都認得，讀寫都擋；別種工具的規則不看。
#[test]
fn deny_lists_are_read_on_the_spot() {
    let s = Site::new("list");
    s.deny(json!([
        "Read(//home/u/.claude/daemon/**)",
        "Read(//home/u/.docker/config.json)",
        "Read(~/.ssh/*)",
        "Bash(rm *)",
        "Edit(//x/*.rs)",
        "ReadMcpResource",
    ]));
    let text = "format = 1\ndeny_lists = [\"@list\"]\n";
    let want = [
        both("/home/u/.claude/daemon"),
        both("/home/u/.docker/config.json"),
        both("/home/u/.ssh"),
        // 那份清單本身：看得到、改不得。
        (
            s.dir.join("settings.json").display().to_string(),
            false,
            true,
        ),
    ];
    assert_eq!(s.load(text), Ok(want.to_vec()));
    // 不另抄一份：那份清單改了，下一次讀就跟著變。
    s.deny(json!(["Read(//srv/new)"]));
    assert_eq!(s.load(text).unwrap()[0], both("/srv/new"));
}

/// 讀不懂的每一種都要錯，不能略過那一條：略過等於默默少擋。
#[test]
fn anything_unreadable_is_an_error_that_says_where() {
    let s = Site::new("bad");
    s.deny(json!(["Read(//srv/a)"]));
    for (text, want) in [
        ("format = 1\nplace = 秘密的字\n".to_string(), "第 2 行"),
        ("format = 2\n".to_string(), "format 是 2"),
        ("deny_lists = []\n".to_string(), "format"),
        ("format = 1\ndeny_list = []\n".to_string(), "deny_list"),
        (
            "format = 1\n[[place]]\npath = \"/a\"\nread = true\nwhy = \"x\"\n".to_string(),
            "write",
        ),
        // 寫在 [[place]] 後面的 deny_lists 變成那一段的欄位：不擋的話整份清單默默不見。
        (
            format!("{}deny_lists = [\"@list\"]\n", place("/a")),
            "deny_lists",
        ),
        (place(""), "是空的"),
        // 照字面收下就對不到任何檔：寫了卻沒擋。
        (place("/srv/keys/**"), "直接寫路徑"),
        (place("/srv/*.pem"), "直接寫路徑"),
        (place("$HOME/keys"), "直接寫路徑"),
        (place("Read(//srv/keys)"), "直接寫路徑"),
        (place("Edit(//srv/keys)"), "直接寫路徑"),
        (place("Write (~/keys)"), "直接寫路徑"),
        (place("Read(./.env)"), "直接寫路徑"),
        (place("Read( //srv/keys)"), "直接寫路徑"),
        (place("Read()"), "直接寫路徑"),
        (place("Edit(secrets/a)"), "直接寫路徑"),
        (place("read(//srv/keys)"), "直接寫路徑"),
        (place(" /srv/keys"), "頭尾有空白"),
        (place("/srv/keys "), "頭尾有空白"),
        (place("~"), "~ 後面要接 /"),
        (place("~other/x"), "~ 後面要接 /"),
        (place("/a/../b"), ".."),
        (place("~/"), "整個家目錄"),
        (place("/home"), "整個家目錄"),
        (place("/"), "整個家目錄"),
        (
            "format = 1\ndeny_lists = [\"settings.json\"]\n".to_string(),
            "不是絕對路徑",
        ),
        (
            "format = 1\ndeny_lists = [\"/no/such/settings.json\"]\n".to_string(),
            "/no/such/settings.json 讀不到",
        ),
    ] {
        let got = s.load(&text).expect_err(&text);
        assert!(got.contains(want), "{text}\n→ {got}");
        assert!(
            got.contains("guard.toml") || got.contains("deny_lists"),
            "{got}"
        );
        assert!(!got.contains("秘密的字"), "印了設定檔原文：{got}");
    }
}

#[test]
fn unknown_deny_rules_are_all_listed() {
    let s = Site::new("rules");
    let text = "format = 1\ndeny_lists = [\"@list\"]\n[[place]]\npath = \"/a/../b\"\nread = true\nwrite = true\nwhy = \"x\"\n";
    let bad = [
        "Read",
        "Read(/a)",
        "Read(./a)",
        "Read(//a/*.pem)",
        "Read(//a/**/b)",
        "Read(//**)",
        "Read(//a",
        " Read(//a)",
        "Read (//a)",
        "Read(//a )",
        r"Read(//a\(1\))",
    ];
    let mut rules = vec!["Read(//ok)"];
    rules.extend(bad);
    s.deny(json!(rules));
    let got = s.load(text).unwrap_err();
    for rule in bad {
        assert!(got.contains(&format!("的 {rule} ")), "{rule}：{got}");
    }
    assert!(got.contains("/a/../b") && !got.contains("//ok"), "{got}");
    for (deny, want) in [
        (json!([]), "一條 Read(…) 都沒有"),
        (json!(["Bash(rm *)"]), "一條 Read(…) 都沒有"),
        (json!([3]), "不是文字"),
        (json!("Read(//a)"), "沒有 permissions.deny"),
    ] {
        s.deny(deny);
        let got = s.load(text).unwrap_err();
        assert!(got.contains(want), "{got}");
    }
    std::fs::write(s.dir.join("settings.json"), "{").unwrap();
    assert!(s.load(text).unwrap_err().contains("不是 JSON"));
}

#[test]
fn default_file_follows_xdg_then_home() {
    let at = |x: Option<&str>, h: Option<&str>| default_file(x.map(Into::into), h.map(Into::into));
    let path = |p: &str| Some(PathBuf::from(p));
    assert_eq!(at(Some("/c"), Some("/h")), path("/c/foreman/guard.toml"));
    for x in [None, Some(""), Some("rel")] {
        assert_eq!(at(x, Some("/h")), path("/h/.config/foreman/guard.toml"));
    }
    assert_eq!(at(None, None), None);
}
