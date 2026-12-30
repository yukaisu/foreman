//! 用真的 gitleaks 驗送出前的關口（`outbound`），本機才跑（GitHub 自動檢查的機器沒裝）：
//! `FOREMAN_TEST_GITLEAKS=<路徑> cargo test -p foreman --test all outbound_real_gitleaks:: -- --ignored`。
//! 沒給路徑、或那裡沒有檔就紅，不跳過（跳過的話「本機驗過」是假的）。
//!
//! 1. repo 裡放 `.gitleaks.toml` 全部放行、`.gitleaksignore`、行尾寫 `gitleaks:allow`：照擋。
//! 2. 提交說明（工作標題）裡的權杖查得到（說明跟改動組進同一份送 stdin 的文字）；標題以 `MZ`、`%PDF` 開頭也不會讓整份被跳過。
//! 3. `crates/foreman/gitleaks.toml` 抄來的那段（第一個整行是 `[[rules]]` 起）跟正本一字不差。正本是使用者全域 git hooks 的提交前金鑰檢查多加的規則：
//!    `git config --global core.hooksPath` 底下的 `gitleaks-extra.toml`，讀不到就紅。正本改了這支會紅，照正本整段重抄。
//! 4. 合併前查別人推的提交：停下的原因不印那串值（標題或檔名裡也寫了同一串時）。
//! 5. 抄下來的檢查紀錄：好幾行的私鑰不管落在長紀錄的哪裡都整把拿掉。gitleaks 換了切批的方式，這支會紅。
//!
//! 誘餌權杖在測試跑的時候才拼出來（原始碼不放一整串，不然 foreman 自己的提交前檢查會擋）。
#![allow(clippy::unwrap_used, clippy::expect_used)]

mod workspace_common;

use foreman::engine::program::github::ci_log::LogLine;
use foreman::outbound::OutboundSpec;
use serde_json::json;
use std::path::{Path, PathBuf};
use workspace_common::no_machine::{Desk, RUN, Scene, desk};
use workspace_common::{Site, act_with, assert_passed, broken, failed, site};

fn gitleaks() -> PathBuf {
    let p = std::env::var_os("FOREMAN_TEST_GITLEAKS")
        .filter(|p| !p.is_empty())
        .map(PathBuf::from)
        .expect("要給 FOREMAN_TEST_GITLEAKS=<gitleaks 的絕對路徑>");
    assert!(
        p.is_file(),
        "FOREMAN_TEST_GITLEAKS 指的檔不在：{}",
        p.display()
    );
    p
}

fn spec() -> OutboundSpec {
    OutboundSpec::load(&gitleaks(), Path::new("/nonexistent-home/foreman-test")).unwrap()
}

/// 一把長得像真的 GitHub 權杖：`ghp_` 加 36 個英數字，每次跑都不一樣。
fn token() -> String {
    let seed = format!("{:?}{}", std::time::SystemTime::now(), std::process::id());
    let hex = foreman_core::snapshot::fingerprint(seed.as_bytes());
    let mut body: String = hex
        .chars()
        .enumerate()
        .map(|(i, c)| {
            if i % 3 == 0 {
                c.to_ascii_uppercase()
            } else {
                c
            }
        })
        .collect();
    body.truncate(36);
    format!("{}{body}", concat!("gh", "p_"))
}

fn push(s: &Site, run: u64) -> foreman::engine::program::message::ProgramOutcome {
    let mut o = s.gh_order(1, run, "push-branch", None, &[]);
    o.outbound = Some(spec());
    s.gh_act(&o)
}

#[test]
#[ignore = "要真的 gitleaks：FOREMAN_TEST_GITLEAKS=<路徑> … -- --ignored"]
fn repo_allow_settings_do_not_count() {
    let s = site("real-allow");
    s.opened(1);
    let ai = s.ai(1);
    std::fs::write(
        ai.join(".gitleaks.toml"),
        "[extend]\nuseDefault = true\n[allowlist]\npaths = ['''.*''']\nregexes = ['''.*''']\n",
    )
    .unwrap();
    let ignore: String = (1..=50)
        .flat_map(|n| {
            [
                format!(":github-pat:{n}\n"),
                format!("src/lib.rs:github-pat:{n}\n"),
            ]
        })
        .collect();
    std::fs::write(ai.join(".gitleaksignore"), ignore).unwrap();
    std::fs::write(
        ai.join("src/lib.rs"),
        format!("pub const K: &str = \"{}\"; // gitleaks:allow\n", token()),
    )
    .unwrap();
    assert_passed(s.act(1, 3, "collect-changes"));
    let why = failed(push(&s, 4));
    assert!(
        why.contains("src/lib.rs 第 1 行像金鑰（GitHub 權杖）"),
        "{why}"
    );
    assert_eq!(s.remote_branch("foreman/1217-1"), None);
}

#[test]
#[ignore = "要真的 gitleaks：FOREMAN_TEST_GITLEAKS=<路徑> … -- --ignored"]
fn a_token_in_the_commit_message_is_found() {
    let s = site("real-title");
    s.opened(1);
    std::fs::write(s.ai(1).join("src/lib.rs"), "pub fn a() { 1; }\n").unwrap();
    let mut o = s.order(1, 3, "collect-changes");
    o.workspace.as_mut().unwrap().title = format!("token = \"{}\"", token());
    assert_passed(act_with(&o, &mut |_| Ok(())).unwrap());
    let why = broken(push(&s, 4));
    assert!(why.contains("說明第 1 行像金鑰"), "{why}");
    // 乾淨的照常推（真的 gitleaks 不會誤擋一般程式碼）。
    let s = site("real-clean");
    s.coded(1, "pub fn a() -> u32 { 42 }\n");
    assert_passed(push(&s, 4));
}

/// 工作標題剛好以 `MZ`、`%PDF` 這類「檔案開頭的記號」開頭：gitleaks 從標準輸入讀時會把整份當成二進位檔跳過、回乾淨。
/// 控制程式送去的第一行固定是一句純文字，標題排在後面，AI 寫的權杖照樣查得到。拿掉那句，這支紅。
#[test]
#[ignore = "要真的 gitleaks：FOREMAN_TEST_GITLEAKS=<路徑> … -- --ignored"]
fn a_title_that_looks_like_a_file_header_hides_nothing() {
    for (i, title) in ["MZ-12 修登入", "%PDF 修版面", "SQLite format 3 修"]
        .iter()
        .enumerate()
    {
        let s = site(&format!("real-magic-{i}"));
        s.opened(1);
        std::fs::write(
            s.ai(1).join("src/lib.rs"),
            format!("pub const K: &str = \"{}\";\n", token()),
        )
        .unwrap();
        let mut o = s.order(1, 3, "collect-changes");
        o.workspace.as_mut().unwrap().title = (*title).to_string();
        assert_passed(act_with(&o, &mut |_| Ok(())).unwrap());
        let why = failed(push(&s, 4));
        assert!(why.contains("src/lib.rs 第 1 行像金鑰"), "{title}：{why}");
        assert_eq!(s.remote_branch("foreman/1217-1"), None, "{title}");
    }
}

/// 抄進 foreman 的規則跟正本一字不差（從第一個 `[[rules]]` 起到檔尾）。
#[test]
#[ignore = "本機才有正本：… -- --ignored"]
fn copied_rules_match_the_original() {
    let out = std::process::Command::new("git")
        .args(["config", "--global", "core.hooksPath"])
        .output()
        .unwrap();
    let dir = String::from_utf8(out.stdout).unwrap().trim().to_string();
    assert!(
        !dir.is_empty(),
        "git 全域設定沒有 core.hooksPath，找不到正本"
    );
    let dir = match dir.strip_prefix("~/") {
        Some(rest) => Path::new(&std::env::var("HOME").unwrap()).join(rest),
        None => PathBuf::from(dir),
    };
    let original = std::fs::read_to_string(dir.join("gitleaks-extra.toml")).unwrap_or_else(|e| {
        panic!(
            "讀不到正本 {}：{e}",
            dir.join("gitleaks-extra.toml").display()
        )
    });
    // 從第一個整行就是 `[[rules]]` 的那行起（正本的註解裡也提到這幾個字）。
    let tail = |t: &str| -> String {
        let lines: Vec<&str> = t.lines().collect();
        let i = lines
            .iter()
            .position(|l| *l == "[[rules]]")
            .expect("沒有 [[rules]]");
        lines[i..].join("\n").trim_end().to_string()
    };
    let ours = foreman::outbound::gitleaks::RULES;
    assert_eq!(
        tail(ours),
        tail(&original),
        "crates/foreman/gitleaks.toml 抄來的那段跟正本不一樣：照正本從第一個 [[rules]] 起整段重抄"
    );
    // 五條的 id 都在。
    for id in [
        "password-env-in-command",
        "sshpass-password",
        "mysql-password-flag",
        "password-flag-in-command",
        "password-in-url",
    ] {
        assert!(ours.contains(&format!("id = \"{id}\"")), "少了 {id}");
    }
}

/// 合併前查別人推的提交：真的 gitleaks 認得出內容、認不出標題或檔名裡同一串值時，停下的原因也不印那串值。
/// 值跟變數名同一行、在下一行（YAML、JSON）、網址裡的短密碼各試標題與檔名。
#[test]
#[ignore = "要真的 gitleaks：FOREMAN_TEST_GITLEAKS=<路徑> … -- --ignored"]
fn the_merge_reason_never_prints_a_value_from_someone_elses_commit() {
    let s = site("real-gl-merge");
    s.coded(1, "pub fn a() { 1; }\n");
    assert_passed(push(&s, 4));
    let mut order = s.gh_order(1, 5, "open-pr", None, &[]);
    order.outbound = Some(spec());
    let pr = workspace_common::pr_of(&s.gh_act(&order));
    // 從固定的種子算：隨機的偶爾太規律，gitleaks 看亂度就不當它是金鑰。字母往後挪、混大小寫，亂度才夠；數字留著（沒數字也不認）。
    let hex = foreman_core::snapshot::fingerprint(b"merge reason");
    let shift = |(i, c): (usize, u8)| match c {
        b'0'..=b'9' => char::from(c),
        _ if i % 2 == 0 => char::from(c - b'a' + b'A' + (i % 19) as u8),
        _ => char::from(c + (i % 19) as u8),
    };
    let long: String = hex.bytes().enumerate().take(40).map(shift).collect();
    let short = "a!b9".to_string();
    let eight = ["k9xQ", "2z7w"].concat();
    let q = '\'';
    let b = "foreman/1217-1";
    for (value, text) in [
        (&long, format!("api_token = \"{long}\"\n")),
        (&long, format!("api_token:\n  {long}\n")),
        (&long, format!("{{\n  \"api_token\":\n  \"{long}\"\n}}\n")),
        (&short, format!("redis://app:{short}@db.internal/0\n")),
        // 工具回的那串連帳號、引號或後面的字一起包。
        (
            &eight,
            format!("curl -u \"admin:{eight}\" https://api.internal/v1\n"),
        ),
        (
            &eight,
            format!("curl -u {q}admin:{eight}{q} https://api.internal/v1\n"),
        ),
        (&eight, format!("cmd --password={eight},db=x run\n")),
        // `api_token = "<值>"` 的 base64：gitleaks 會自己解開。
        (
            &long,
            format!("blob: {}\n", base64(&format!("api_token = \"{long}\""))),
        ),
    ] {
        for (file, message) in [
            ("c.yml".to_string(), format!("換金鑰 {value}")),
            ("c.yml".to_string(), format!("換成 pw={value}。")),
            (format!("{value}.yml"), "加設定".to_string()),
        ] {
            s.reset_remote(b, &pr.head);
            let head = s.push_other_with(b, &file, &text, &message);
            let mut order = s.gh_order(1, 6, "merge", Some(pr.clone()), &[&head]);
            order.outbound = Some(spec());
            let o = s.gh_act(&order);
            let missed = format!("真的 gitleaks 沒認出來：{file}、{text}");
            assert!(!format!("{o:?}").contains("merged"), "{missed}");
            let why = broken(o);
            assert!(
                why.contains("像金鑰（"),
                "真的 gitleaks 沒認出來：{text}{why}"
            );
            assert!(!why.contains(value.as_str()), "{why}");
        }
    }
}

/// 測試只有這裡要編碼，不為它加套件。
fn base64(text: &str) -> String {
    const ABC: &[u8] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::new();
    for c in text.as_bytes().chunks(3) {
        let n = (u32::from(c[0]) << 16)
            | (u32::from(*c.get(1).unwrap_or(&0)) << 8)
            | u32::from(*c.get(2).unwrap_or(&0));
        for i in 0..4 {
            if i <= c.len() {
                out.push(char::from(ABC[(n >> (18 - 6 * i) & 63) as usize]));
            } else {
                out.push('=');
            }
        }
    }
    out
}

/// 真的跑等檢查那格，回抄下來的那幾行（略過幾行的不算）與沒附上的原因。
fn copied(d: &mut Desk, log: &str) -> (Vec<String>, Option<String>) {
    let row = json!({"__typename": "CheckRun", "name": "test", "workflowName": "CI", "status": "COMPLETED", "conclusion": "FAILURE",
                     "detailsUrl": "https://github.com/fake/demo/actions/runs/7001/job/901"});
    let runs = json!({"total_count": 0, "jobs": []});
    let api = [
        (RUN.to_string(), vec![runs]),
        ("actions/jobs/901/logs".to_string(), vec![json!(log)]),
    ];
    d.show(&Scene {
        rows: vec![row],
        api: api.into(),
    });
    let mut order = d.order("wait-ci", false);
    order.outbound = Some(spec());
    failed(act_with(&order, &mut |_| Ok(())).unwrap());
    let check = d.red_log().checks.remove(0);
    let said = check.lines.into_iter().filter_map(|l| match l {
        LogLine::Text(t) => Some(t),
        LogLine::Skipped(_) => None,
    });
    (said.collect(), check.why)
}

const CLEANED: [&str; 4] = [
    "---- x::a stdout ----",
    "前一行",
    "（這裡像金鑰，程式拿掉了）",
    "後一行",
];

/// 前面有空行、紀錄又長時，gitleaks 會在空行重新起算；私鑰放在各種位置，後面還很長、只剩幾行、緊接很長的一行，
/// 或後面什麼都沒有，每一次都要整把拿掉。前面要超過 9 萬個位元組：再短的紀錄它一次就讀完，不會切。
#[test]
#[ignore = "要真的 gitleaks：FOREMAN_TEST_GITLEAKS=<路徑> … -- --ignored"]
fn a_private_key_anywhere_in_a_long_check_log_is_taken_out() {
    let mut d = desk("real-log");
    let own: String = (0..50)
        .map(|i| foreman_core::snapshot::fingerprint(format!("{i}{}", token()).as_bytes()) + "\n")
        .collect();
    let name = "RSA PRIVATE KEY-----";
    let key = format!("-----BEGIN {name}\n{own}-----END {name}");
    let line = "test some::module::name_of_the_test_that_is_ok ... ok\n";
    for end in ["", "\n", "\n\n\n"] {
        let log = format!("---- x::a stdout ----\n前一行\n{key}{end}");
        let (said, why) = copied(&mut d, &log);
        let said: Vec<&str> = said
            .iter()
            .map(|l| l.trim())
            .filter(|l| !l.is_empty())
            .collect();
        assert_eq!(said, CLEANED[..3], "結尾是 {end:?}：{why:?}");
    }
    let rest = line.repeat(600);
    let long = format!("{}\n{rest}", "x".repeat(19_800));
    let ends = [rest, line.repeat(12), long];
    for (n, end) in (0..540)
        .step_by(30)
        .flat_map(|n| ends.iter().map(move |e| (n, e)))
    {
        let log = format!(
            "{}\n{}---- x::a stdout ----\n前一行\n{key}\n後一行\nfailures:\n{end}",
            line.repeat(1_750),
            line.repeat(n)
        );
        let (said, why) = copied(&mut d, &log);
        let end = end.len();
        assert_eq!(
            said, CLEANED,
            "空行後第 {n} 行、後面 {end} 個位元組：{why:?}"
        );
    }
}

/// 紀錄自己的空行不送去查；變數名與值中間隔幾行空的都要認得出來，中間那幾行一起拿掉。
#[test]
#[ignore = "要真的 gitleaks：FOREMAN_TEST_GITLEAKS=<路徑> … -- --ignored"]
fn a_value_blank_lines_below_its_name_is_taken_out() {
    let mut d = desk("real-blank");
    let value = token().split_off(4);
    for gap in ["\n", "\n\n", " \n\n\n", "\n\n\n\n\n"] {
        let log =
            format!("---- x::a stdout ----\n前一行\napi_key ={gap}{value}\n後一行\nfailures:\n");
        let (said, why) = copied(&mut d, &log);
        assert_eq!(said, CLEANED, "{gap:?}：{why:?}");
    }
}
