//! 這次要推的、還沒推過的自己的提交裡「多出來的」：每顆的新增行（對回哪個檔第幾行）、新增或改過的檔名、提交說明。
//!
//! - 範圍：`rev-list <要推的那顆> --not <遠端同名分支那顆（有的話）> refs/remotes/origin/<主分支> refs/foreman/base`。
//!   主分支上已經公開的、上次推過的不重查。
//! - 一個上一個的：`diff-tree -p -U0 --no-renames`（改名算刪掉加新加，新檔名整份都算新加的行）。
//!   兩個的（衝突解完那顆、放棄時接舊份那顆）：`show --remerge-diff -U0`，只列「AI 解衝突時寫的、跟自動合併結果不一樣的」；
//!   12-21 實測 git 2.43：解衝突那行、同一顆另加在檔尾的行、同一顆新加的檔都列成 `+`。
//!   三個以上的 `--remerge-diff` 什麼都不列：回錯、不當成沒東西（控制程式自己不會做出這種，別人推的會）。
//! - 屬性一律從空的樹讀（`--attr-source`）：AI 在 repo 裡放 `.gitattributes` 寫 `-diff`，不會把文字檔變成「二進位、不列內容」。
//!   真的二進位檔（git 自己判的）只有「Binary files differ」，內容不查（README 擋不住那節）。
//! - 檔名另跑一次同一種 diff 的 `--name-only -z`：二進位檔、空檔在 `-p` 的輸出裡沒有 `+++` 那行，檔名只能從這裡拿；
//!   `-z` 不加引號，怪字元的檔名也原樣拿到。
//! - 讀不懂一律回錯、不送（`parse`）：檔名解不開、區塊標頭的數字讀不懂、有新增行卻不知道是哪個檔。
//!   以前讀不懂就當沒有：檔名同時有空白與引號的檔（git 在 `+++` 那行尾巴多補一個 tab），整個檔的內容都沒查到。

use super::Piece;
use crate::engine::program::github::have;
use crate::workspace::git::Git;
use crate::workspace::{lossy, parents};
use std::path::Path;

/// git 內建的空樹。
pub(crate) const EMPTY_TREE: &str = "4b825dc642cb6eb9a060e54bf8d69288fbee4904";

/// 範圍裡的提交（新的在前）。`not` 是要排除的那幾個 ref 或提交，不在控制程式那份的先拿掉。
pub fn commits(control: &Path, tip: &str, not: &[String]) -> Result<Vec<String>, String> {
    let mut cmd = Git::local(control).args(["rev-list", tip, "--not"]);
    for n in not {
        if have(control, n)? {
            cmd = cmd.arg(n);
        }
    }
    Ok(String::from_utf8_lossy(&cmd.run()?.stdout)
        .lines()
        .map(str::to_string)
        .filter(|l| !l.is_empty())
        .collect())
}

/// 一顆提交要查的（上一個提交有三個以上的回錯，控制程式自己不會做出這種）：說明（AI 改不了）、新增或改過的檔名與新增行（AI 改得掉）。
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
    // `--remerge-diff` 只會重算兩邊的合併，三個以上的什麼都不列（git 2.43 實測）：當成沒東西會漏查。
    if ps.len() > 2 {
        return Err(format!(
            "提交 {short} 一次合了三條以上的分支，讀不出多了什麼，要把它從分支拿掉才查得完"
        ));
    }
    let attr = format!("--attr-source={EMPTY_TREE}");
    // 兩個上一個的：只看解衝突時寫的；一個上一個的：跟上一顆比。`-p` 拿內容、`--name-only -z` 拿檔名。
    let diff = |format: &[&str]| -> Result<Vec<u8>, String> {
        let mut cmd = Git::local(control).arg(attr.as_str());
        cmd = if ps.len() >= 2 {
            cmd.args(["show", "--remerge-diff", "--format="])
        } else {
            cmd.args(["diff-tree", "-r", "--root", "--no-commit-id"])
        };
        Ok(cmd
            .args(format)
            .args([
                "--no-renames",
                "--no-color",
                "--no-ext-diff",
                "--no-textconv",
                commit,
            ])
            .run()?
            .stdout)
    };
    let names = diff(&["--name-only", "-z", "--diff-filter=d"])?;
    for (i, name) in names
        .split(|b| *b == 0)
        .filter(|n| !n.is_empty())
        .enumerate()
    {
        // 檔名本身可能就是那串值：原因不寫原文，寫第幾個。編號照 git 列檔名的順序（路徑排序）、不算刪掉的檔；
        // 衝突解完那顆只數解衝突時改到的檔。
        out.push(Piece::new(
            name,
            format!("提交 {short} 新加或改過的第 {} 個檔的檔名", i + 1),
            true,
        ));
    }
    parse(&diff(&["-p", "-U0"])?, &mut out)
        .map_err(|why| format!("讀不懂提交 {short} 的改動：{why}"))?;
    Ok(out)
}

/// 讀 `-U0` 的 diff：`+++ b/<檔>` 記檔名，`@@ -a,b +c,d @@` 起算行號，區塊裡 `+` 開頭的是新增行。
/// 區塊用行數數完才算結束，內容本身以 `+++` 開頭的行不會被當成標頭。
/// 檔名解不開、區塊標頭讀不懂、有新增行卻沒有檔名：回錯（見檔頭，讀不懂就當沒有會漏查整個檔）。
pub fn parse(diff: &[u8], out: &mut Vec<Piece>) -> Result<(), String> {
    let mut file: Option<String> = None;
    let (mut old_left, mut new_left, mut line_no) = (0u64, 0u64, 0u64);
    for line in diff.split(|b| *b == b'\n') {
        if old_left > 0 || new_left > 0 {
            match line.first() {
                Some(b'+') => {
                    let Some(f) = &file else {
                        return Err("有新增的行，卻不知道是哪個檔".to_string());
                    };
                    out.push(Piece::new(&line[1..], format!("{f} 第 {line_no} 行"), true));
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
            // 檔名有空白時 git 在尾巴補一個 tab（檔名本身的 tab 會加引號寫成 `\t`，不會是裸的）。
            let rest = rest.strip_suffix(b"\t").unwrap_or(rest);
            file = if rest == b"/dev/null" {
                None
            } else {
                Some(
                    path_of(rest)
                        .ok_or_else(|| format!("解不開檔名那行（{} 個位元組）", rest.len()))?,
                )
            };
        } else if let Some(rest) = line.strip_prefix(b"@@ ") {
            let (o, n, start) = hunk(rest).ok_or("區塊標頭的行號讀不懂")?;
            old_left = o;
            new_left = n;
            line_no = start;
        }
    }
    Ok(())
}

/// `+++ ` 後面那段（尾巴的 tab 已拿掉）換成路徑；git 用 C 的寫法加引號的（含換行、tab、引號、反斜線）解開。要 `b/` 開頭。
fn path_of(rest: &[u8]) -> Option<String> {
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
