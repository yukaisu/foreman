//! 推上去前看一眼：`.github/` 的改動算成的指紋與給卡片的內容（`engine/program/workspace/ci.rs`）。
//! 指紋守「看過之後又改到就要再問一次」：改內容、改執行權限、刪檔、改名都要變，沒動、只動別的檔不能變。
//! 內容守「卡上看得到改了什麼」：加幾行刪幾行、留意的行（拿掉的也算）、放不下時寫得出還有幾行。
//!
//! 邊界：拿真的 git 比控制程式那份。保護不到：比對值有沒有真的擋住推送（tests/github_actions.rs）、
//! 停在哪一關（tests/small_fix_flow.rs）、卡片怎麼畫（web/tests/、scripts/web-check.mjs）。
#![allow(clippy::unwrap_used, clippy::expect_used)]

mod workspace_common;

use foreman::engine::program::workspace::ci::{CiNote, MAX_DIFF, MAX_HOT, fingerprint, note};
use workspace_common::{Site, assert_passed, sh_git, site, write_exec};

const OLD: &str = ".github/workflows/old.yml";
const NEW: &str = ".github/workflows/new.yml";

/// 主分支上已經有 `OLD` 的場地，工作的兩份資料夾開好了。
fn with_old(name: &str) -> Site {
    let s = site(name);
    s.on_main(
        "old",
        &[(OLD, Some(b"on: push\npermissions: read-all\njobs: 1\n"))],
    );
    sh_git(&s.user, &["pull", "-q", "origin", "main"]);
    s.opened(1);
    s
}

fn write(s: &Site, path: &str, body: &[u8]) {
    let full = s.ai(1).join(path);
    std::fs::create_dir_all(full.parent().unwrap()).unwrap();
    std::fs::write(full, body).unwrap();
}

fn collect(s: &Site, run: u64) {
    assert_passed(s.act(1, run, "collect-changes"));
}

fn print(s: &Site) -> String {
    fingerprint(&s.control(1), "main").unwrap()
}

fn look(s: &Site) -> CiNote {
    note(&s.control(1), "main").unwrap()
}

#[test]
fn the_fingerprint_changes_with_every_kind_of_ci_change_and_nothing_else() {
    let s = with_old("ci-print");
    write(&s, "src/lib.rs", b"pub fn a() { 1; }\n");
    collect(&s, 3);
    assert_eq!(print(&s), "", "沒改到 .github/");

    let mut seen = Vec::new();
    let mut step = |run: u64, what: &str| {
        collect(&s, run);
        let now = print(&s);
        assert!(!now.is_empty() && !seen.contains(&now), "{what}：指紋沒變");
        assert_eq!(look(&s).print, now, "{what}：卡片那份跟比對的是同一個");
        seen.push(now);
    };
    write(&s, NEW, b"on: push\n");
    step(4, "新加");
    write(&s, NEW, b"on: pull_request\n");
    step(5, "改內容");
    let full = s.ai(1).join(NEW);
    write_exec(&full, "on: pull_request\n");
    step(6, "改執行權限");
    std::fs::rename(&full, s.ai(1).join(".github/workflows/b.yml")).unwrap();
    step(7, "改名");
    std::fs::remove_file(s.ai(1).join(OLD)).unwrap();
    step(8, "刪檔");
    write(&s, ".github/logo.bin", b"\0\x01");
    step(9, "二進位");
    write(&s, ".github/logo.bin", b"\0\x02");
    step(10, "二進位換內容");

    // 只動別的檔、主分支上別人改了這件沒碰的 `.github/`：不用再問。
    let last = print(&s);
    write(&s, "src/lib.rs", b"pub fn a() { 2; }\n");
    collect(&s, 11);
    s.on_main("theirs", &[(".github/theirs.yml", Some(b"on: push\n"))]);
    sh_git(&s.control(1), &["fetch", "-q", "origin", "main"]);
    assert_eq!(print(&s), last);

    // 全改回原樣：回到空的，跟沒改到一樣。
    for gone in [".github/workflows/b.yml", ".github/logo.bin"] {
        std::fs::remove_file(s.ai(1).join(gone)).unwrap();
    }
    write(&s, OLD, b"on: push\npermissions: read-all\njobs: 1\n");
    collect(&s, 12);
    assert_eq!(print(&s), "");
}

#[test]
fn the_card_lists_files_line_counts_and_lines_to_look_at() {
    let s = with_old("ci-note");
    write(&s, OLD, b"on: push\njobs: 1\n--- x\n+++ y\n");
    write(&s, NEW, b"on: push\nenv:\n  T: ${{ SECRETS.T }}\n");
    write(&s, "src/lib.rs", b"// secrets\n");
    collect(&s, 3);
    let n = look(&s);
    let files: Vec<_> = (n.files.iter())
        .map(|f| (f.path.as_str(), f.what.as_str(), f.add, f.del, f.main_too))
        .collect();
    assert_eq!(
        files,
        [(NEW, "added", 3, 0, false), (OLD, "changed", 2, 1, false)]
    );
    // 不分大小寫；拿掉的也列、行號是舊檔的；別的檔不列。
    let hot: Vec<_> = (n.hot.iter())
        .map(|h| (h.path.as_str(), h.line, h.text.trim(), h.gone))
        .collect();
    assert_eq!(
        hot,
        [
            (NEW, 3, "T: ${{ SECRETS.T }}", false),
            (OLD, 2, "permissions: read-all", true)
        ]
    );
    assert_eq!((n.hot_more, n.cut_lines), (0, 0));
    for line in ["+  T: ${{ SECRETS.T }}", "-permissions: read-all", "+--- x"] {
        assert!(n.diff.lines().any(|l| l == line), "{line}：{}", n.diff);
    }

    // 主分支也改了同一個檔：標出來。
    s.on_main("same", &[(OLD, Some(b"on: push\n"))]);
    sh_git(&s.control(1), &["fetch", "-q", "origin", "main"]);
    let too: Vec<bool> = look(&s).files.iter().map(|f| f.main_too).collect();
    assert_eq!(too, [false, true]);

    std::fs::remove_file(s.ai(1).join(OLD)).unwrap();
    collect(&s, 4);
    let gone = &look(&s).files[1];
    assert_eq!((gone.what.as_str(), gone.add, gone.del), ("deleted", 0, 3));
}

#[test]
fn a_change_too_big_is_cut_at_a_whole_line_and_still_scanned_to_the_end() {
    let s = with_old("ci-big");
    let line = format!("# {}\n", "長".repeat(30));
    let many = MAX_DIFF / line.len() + 50;
    let hot = "permissions: write-all\n".repeat(MAX_HOT + 3);
    write(&s, NEW, format!("{}{hot}", line.repeat(many)).as_bytes());
    collect(&s, 3);
    let n = look(&s);
    assert!(
        n.diff.len() <= MAX_DIFF && n.cut_lines > 0,
        "{}",
        n.diff.len()
    );
    let last = n.diff.lines().last().unwrap();
    assert_eq!(last, format!("+{}", line.trim_end()), "切在一行中間");
    // 開頭那幾行是 git 的（檔名、`@@`），放進去的加上沒放的剛好是全部。
    let kept = n.diff.lines().filter(|l| l.starts_with("+#")).count();
    assert_eq!(kept + n.cut_lines, many + MAX_HOT + 3);
    // 留意的行掃的是全部，不受放不下影響。
    assert_eq!((n.hot.len(), n.hot_more), (MAX_HOT, 3));
    assert_eq!(n.hot[0].line, many as u64 + 1);
    assert_eq!(n.files[0].add, (many + MAX_HOT + 3) as u64);
}

/// 前面的檔就把全文放滿了，後面二進位檔那一行放不進去：檔案清單還是標得出它看不到內容。
#[test]
fn a_binary_file_after_a_too_big_one_is_still_marked() {
    let s = with_old("ci-big-bin");
    let big = format!("# {}\n", "長".repeat(30)).repeat(MAX_DIFF / 90 + 50);
    write(&s, ".github/a.yml", big.as_bytes());
    write(&s, ".github/z.bin", &[0u8, 159, 146, 150, 0, 1]);
    collect(&s, 3);
    let got = look(&s);
    assert!(
        !got.diff.contains("Binary files"),
        "這支要試的是放不下的情況"
    );
    let marked: Vec<(&str, bool)> = (got.files.iter())
        .map(|f| (f.path.as_str(), f.binary))
        .collect();
    assert_eq!(marked, [(".github/a.yml", false), (".github/z.bin", true)]);
}

/// repo 裡的 `.gitattributes` 叫 git 不要列內容（AI 加的、本來就有的、放在 `.github/` 裡的）：卡上照樣列得出改了什麼。
#[test]
fn attributes_in_the_repo_cannot_hide_the_change() {
    for (n, at) in [".gitattributes", ".github/.gitattributes"]
        .iter()
        .enumerate()
    {
        let s = with_old(&format!("ci-attr-{n}"));
        write(&s, at, b"*.yml -diff\n* binary\n");
        write(&s, NEW, b"on: push\npermissions: write-all\n");
        collect(&s, 3);
        let got = look(&s);
        let f = got.files.iter().find(|f| f.path == NEW).unwrap();
        assert_eq!((f.add, f.del), (2, 0), "{at}：{}", got.diff);
        assert_eq!(got.hot[0].text, "permissions: write-all", "{at}");
        assert!(!got.diff.contains("Binary files"), "{at}：{}", got.diff);
    }
}

/// 檔案裡一個 NUL，git 自己就當二進位：卡上照樣列得出每一行、挑得出要留意的，NUL 印成看得見的字。
#[test]
fn a_nul_byte_cannot_hide_the_change() {
    let s = with_old("ci-nul");
    write(&s, NEW, b"on: push\n# \0\npermissions: write-all\n");
    collect(&s, 3);
    let got = look(&s);
    let f = got.files.iter().find(|f| f.path == NEW).unwrap();
    assert_eq!((f.add, f.del, f.binary), (3, 0, false), "{}", got.diff);
    assert_eq!(got.hot[0].text, "permissions: write-all");
    assert!(
        got.diff.contains("+# ␀") && !got.diff.contains('\0'),
        "{:?}",
        got.diff
    );
}
