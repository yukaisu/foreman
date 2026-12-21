//! 這次要推的、還沒推過的自己的提交裡「多出來的」：每顆的新增行（對回哪個檔第幾行）、新增或改過的檔名、提交說明。
//!
//! - 範圍：`rev-list <要推的那顆> --not <遠端同名分支那顆（有的話）> refs/remotes/origin/<主分支> refs/foreman/base`。
//!   主分支上已經公開的、上次推過的不重查。
//! - 一個上一個的：`diff-tree -p -U0 --no-renames`（改名算刪掉加新加，新檔名整份都算新加的行）。
//!   兩個以上的（衝突解完那顆、放棄時接舊份那顆）：`show --remerge-diff -U0`，只列「AI 解衝突時寫的、跟自動合併結果不一樣的」；
//!   12-21 實測 git 2.43：解衝突那行、同一顆另加在檔尾的行、同一顆新加的檔都列成 `+`。
//! - 屬性一律從空的樹讀（`--attr-source`）：AI 在 repo 裡放 `.gitattributes` 寫 `-diff`，不會把文字檔變成「二進位、不列內容」。
//!   真的二進位檔（git 自己判的）只有「Binary files differ」，內容不查（README 擋不住那節）。

use super::Piece;
use crate::workspace::git::Git;
use crate::workspace::{lossy, parents};
use std::path::Path;

/// git 內建的空樹。
const EMPTY_TREE: &str = "4b825dc642cb6eb9a060e54bf8d69288fbee4904";

/// 範圍裡的提交（新的在前）。`not` 是要排除的那幾個 ref 或提交，不在控制程式那份的先拿掉。
pub fn commits(control: &Path, tip: &str, not: &[String]) -> Result<Vec<String>, String> {
    let mut cmd = Git::local(control).args(["rev-list", tip, "--not"]);
    for n in not {
        if exists(control, n)? {
            cmd = cmd.arg(n);
        }
    }
    Ok(String::from_utf8_lossy(&cmd.run()?.stdout)
        .lines()
        .map(str::to_string)
        .filter(|l| !l.is_empty())
        .collect())
}

fn exists(control: &Path, rev: &str) -> Result<bool, String> {
    Ok(Git::local(control)
        .args(["rev-parse", "-q", "--verify"])
        .arg(format!("{rev}^{{commit}}"))
        .output()?
        .code
        == 0)
}

/// 一顆提交要查的：說明（AI 改不了）、新增或改過的檔名與新增行（AI 改得掉）。
pub fn pieces_of(control: &Path, commit: &str) -> Result<Vec<Piece>, String> {
    let mut out = Vec::new();
    let short = &commit[..commit.len().min(7)];
    let raw = Git::local(control)
        .args(["cat-file", "commit", commit])
        .run()?
        .stdout;
    // 提交物件：標頭、空行、說明。
    let message = raw
        .windows(2)
        .position(|w| w == b"\n\n")
        .map_or(&raw[..0], |i| &raw[i + 2..]);
    for (i, line) in message.split(|b| *b == b'\n').enumerate() {
        if !line.is_empty() {
            out.push(Piece::new(
                line,
                format!("提交 {short} 的說明第 {} 行", i + 1),
                false,
            ));
        }
    }
    let ps = parents(control, commit)?;
    let attr = format!("--attr-source={EMPTY_TREE}");
    let diff = if ps.len() >= 2 {
        Git::local(control)
            .args([
                attr.as_str(),
                "show",
                "--remerge-diff",
                "-U0",
                "--no-renames",
                "--no-color",
                "--no-ext-diff",
                "--no-textconv",
                "--format=",
                commit,
            ])
            .run()?
    } else {
        Git::local(control)
            .args([
                attr.as_str(),
                "diff-tree",
                "-p",
                "-r",
                "-U0",
                "--root",
                "--no-renames",
                "--no-color",
                "--no-ext-diff",
                "--no-textconv",
                commit,
            ])
            .run()?
    };
    parse(&diff.stdout, &mut out);
    Ok(out)
}

/// 讀 `-U0` 的 diff：`+++ b/<檔>` 記檔名，`@@ -a,b +c,d @@` 起算行號，區塊裡 `+` 開頭的是新增行。
/// 區塊用行數數完才算結束，內容本身以 `+++` 開頭的行不會被當成標頭。
pub fn parse(diff: &[u8], out: &mut Vec<Piece>) {
    let mut file: Option<String> = None;
    let (mut old_left, mut new_left, mut line_no) = (0u64, 0u64, 0u64);
    for line in diff.split(|b| *b == b'\n') {
        if old_left > 0 || new_left > 0 {
            match line.first() {
                Some(b'+') => {
                    if let Some(f) = &file {
                        out.push(Piece::new(&line[1..], format!("{f} 第 {line_no} 行"), true));
                    }
                    line_no += 1;
                    new_left = new_left.saturating_sub(1);
                }
                Some(b'-') => old_left = old_left.saturating_sub(1),
                Some(b' ') => {
                    line_no += 1;
                    old_left = old_left.saturating_sub(1);
                    new_left = new_left.saturating_sub(1);
                }
                // `\ No newline at end of file`
                _ => {}
            }
            continue;
        }
        if line.starts_with(b"diff --git ") {
            file = None;
        } else if let Some(rest) = line.strip_prefix(b"+++ ") {
            file = path_of(rest);
            if let Some(f) = &file {
                out.push(Piece::new(f.as_bytes(), format!("檔名 {f}"), true));
            }
        } else if let Some(rest) = line.strip_prefix(b"@@ ")
            && let Some((o, n, start)) = hunk(rest)
        {
            old_left = o;
            new_left = n;
            line_no = start;
        }
    }
}

/// `+++ ` 後面那段換成路徑：`/dev/null`（刪掉的檔）回 `None`；git 用 C 的寫法加引號的（含換行、tab、引號、反斜線）解開。
fn path_of(rest: &[u8]) -> Option<String> {
    if rest == b"/dev/null" {
        return None;
    }
    let raw = if rest.first() == Some(&b'"') {
        unquote(rest)?
    } else {
        rest.to_vec()
    };
    raw.strip_prefix(b"b/").map(lossy)
}

/// 解開 git 的 C 寫法引號：`\n`、`\t`、`\"`、`\\`、`\ooo`（八進位）。
fn unquote(s: &[u8]) -> Option<Vec<u8>> {
    let inner = s.strip_prefix(b"\"")?.strip_suffix(b"\"")?;
    let mut out = Vec::new();
    let mut i = 0;
    while i < inner.len() {
        let c = inner[i];
        if c != b'\\' {
            out.push(c);
            i += 1;
            continue;
        }
        let next = *inner.get(i + 1)?;
        match next {
            b'n' => out.push(b'\n'),
            b't' => out.push(b'\t'),
            b'r' => out.push(b'\r'),
            b'a' => out.push(7),
            b'b' => out.push(8),
            b'f' => out.push(12),
            b'v' => out.push(11),
            b'0'..=b'7' => {
                let digits = inner.get(i + 1..i + 4)?;
                let s = std::str::from_utf8(digits).ok()?;
                out.push(u8::from_str_radix(s, 8).ok()?);
                i += 4;
                continue;
            }
            other => out.push(other),
        }
        i += 2;
    }
    Some(out)
}

/// `-a,b +c,d @@…` → (b, d, c)。沒寫逗號的行數是 1。
fn hunk(rest: &[u8]) -> Option<(u64, u64, u64)> {
    let text = std::str::from_utf8(rest).ok()?;
    let mut parts = text.split(' ');
    let old = parts.next()?.strip_prefix('-')?;
    let new = parts.next()?.strip_prefix('+')?;
    let count = |s: &str| -> Option<(u64, u64)> {
        match s.split_once(',') {
            Some((a, b)) => Some((a.parse().ok()?, b.parse().ok()?)),
            None => Some((s.parse().ok()?, 1)),
        }
    };
    let (_, o) = count(old)?;
    let (start, n) = count(new)?;
    Some((o, n, start))
}
