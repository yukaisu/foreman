//! AI 說「過」時，這一格要交的（派工單的 `gives`、`lines`）交齊了沒；示意圖量指紋與長寬；`foreman-to-user/` 的檔收不收。
//! 少交、放錯的由 `run.rs` 在同一段對話請它補一輪，補完還少就算不過。
//!
//! 示意圖在工人這裡量：圖檔在 AI 的資料夾，控制程式不讀那裡的大檔；結果檔記的就是這一刻的內容。
//! 只收 PNG：網頁與截圖工具都用它，長寬從檔頭固定位置就讀得到。
//!
//! 派工單有暫存處（`staging`，設了產出資料夾才有）時，量指紋那次讀進來的圖順便寫進暫存處 `mockups/`，
//! `foreman-to-user/` 最上層的一般檔複製進 `files/`（巡查再放進產出資料夾，`outputs.rs`）。開始前先清空暫存處：
//! 補正那一輪重交、同一次執行被重起都從乾淨的開始。寫不進暫存處（磁碟滿、權限）算沒做完，原因寫路徑與系統的錯誤。
//! `foreman-to-user/` 的規矩：只收最上層的一般檔；子資料夾、捷徑、特殊檔、超過 `TO_USER_MAX_BYTES` 的、名字是 `mockups`、
//! 點開頭、網頁開不了的檔名，各列一條請 AI 改。資料夾不在或空的不算少交（給你看的檔是選填）。

use super::TO_USER;
use super::message::{CriteriaSaid, FormSaid, Order, Outcome};
use super::outputs::{FILES, MOCKUPS};
use crate::store::said::Image;
use crate::workspace::remove_tree;
use foreman_core::criteria::Verdict;
use foreman_core::said::{LEFTOVERS, MOCKUP, label};
use std::collections::BTreeSet;
use std::os::unix::ffi::OsStrExt;
use std::path::Path;

/// 給使用者看的檔一個最多多大（位元組）。500 MiB：產出不進提交，取回用的 50 MiB（GitHub 的限制）不適用；
/// 擋的是 AI 把整包資料誤放進來，螢幕錄影一般在這以內。
pub const TO_USER_MAX_BYTES: u64 = 500 * MIB;

const MIB: u64 = 1024 * 1024;

/// 查的結果。`short` 是空的就是交齊了。
#[derive(Debug, Default, PartialEq, Eq)]
pub struct Gave {
    pub short: Vec<String>,
    pub mockups: Vec<Image>,
    /// 複製進暫存處 `files/` 的 `foreman-to-user/` 檔名。
    pub to_user: Vec<String>,
    /// 寫不進暫存處：這一格算沒做完的原因。
    pub broken: Option<String>,
}

impl Gave {
    /// 「計畫全文、怎麼做」。
    pub fn short_text(&self) -> String {
        self.short.join("、")
    }
}

/// 說「過」才查；`work` 是 AI 的資料夾。沒被要求的多交了不管。
pub fn check(
    order: &Order,
    outcome: &Outcome,
    form: &FormSaid,
    crit: &CriteriaSaid,
    work: &Path,
) -> Gave {
    let mut out = Gave::default();
    if !matches!(outcome, Outcome::Passed { .. }) {
        return out;
    }
    let staging = order.staging.as_deref();
    if let Some(st) = staging
        && let Err(why) = fresh(st)
    {
        out.broken = Some(why);
        return out;
    }
    if order.gives.iter().any(|k| k == LEFTOVERS) {
        // 沒叫它逐條判的（小修、條件還沒鎖）多交了判定不管，跟 `run.rs` 的 `quote_gaps` 同一個條件。
        let asked = order.checks_criteria && order.criteria.is_some();
        let mut judged = crit.check.iter().flatten().filter(|_| asked);
        match &form.leftovers {
            None => out.short.push(
                "剩下的事（放進 leftovers：每件五樣都要寫、劃掉的要寫 drop_as、時候沒到的要寫 wait_job 或 look_on；沒有就交空陣列）"
                    .to_string(),
            ),
            // 判了沒達到照樣算過（`decide.rs` 的 `passed`），清單再空著，工作會直接結束、沒有人知道。
            // 清單不是空的、只漏了其中一條的，程式看不出來。
            Some(all) if all.is_empty() && judged.any(|c| c.verdict != Verdict::Met) => out.short.push(
                "剩下的事（你判了有完成條件沒達到或看不出來，leftovers 卻是空的：每一條各列成一件）"
                    .to_string(),
            ),
            Some(_) => {}
        }
    }
    if order.check_first && form.start_check.is_none() {
        out.short.push(
            "能不能自己做（放進 start_check：go 與 why 都要寫，填了 look_on 就要是真的有的日子）"
                .to_string(),
        );
    }
    for kind in (order.gives.iter()).filter(|k| *k != MOCKUP && *k != LEFTOVERS) {
        if !form.texts.iter().any(|t| t.kind == *kind) {
            out.short.push(format!("{}全文", label(kind)));
        }
    }
    let lines = form.summary.lines();
    for line in &order.lines {
        if !lines.contains_key(line) {
            out.short.push(label(line).to_string());
        }
    }
    if order.gives.iter().any(|k| k == MOCKUP) {
        if form.mockups.is_empty() {
            out.short.push(label(MOCKUP).to_string());
        }
        let mut names = BTreeSet::new();
        for said in &form.mockups {
            match image(work, said) {
                Err(why) => out.short.push(format!("示意圖 {said}（{why}）")),
                Ok((i, _)) if !names.insert(i.name.clone()) => {
                    out.short.push(format!("示意圖 {said}（檔名跟另一張重複）"));
                }
                Ok((i, bytes)) => {
                    if let Some(st) = staging
                        && let Err(why) =
                            put(&st.join(MOCKUPS), &i.name, |to| std::fs::write(to, &bytes))
                    {
                        out.broken.get_or_insert(why);
                    }
                    out.mockups.push(i);
                }
            }
        }
    }
    if let Some(st) = staging {
        to_user(work, st, &mut out);
    }
    out
}

/// 清空並建好暫存處。
fn fresh(staging: &Path) -> Result<(), String> {
    remove_tree(staging).map_err(|e| format!("暫存處清不掉：{e}"))?;
    std::fs::create_dir_all(staging)
        .map_err(|e| format!("暫存處 {} 寫不進去：{e}", staging.display()))
}

/// 在 `dir`（沒有就建）底下寫一個叫 `name` 的檔。
fn put(
    dir: &Path,
    name: &str,
    write: impl FnOnce(&Path) -> std::io::Result<()>,
) -> Result<(), String> {
    let to = dir.join(name);
    std::fs::create_dir_all(dir)
        .and_then(|()| write(&to))
        .map_err(|e| format!("暫存處 {} 寫不進去：{e}", to.display()))
}

/// `foreman-to-user/` 最上層：照檔頭的規矩收進暫存處 `files/`，不收的列進 `short`。
fn to_user(work: &Path, staging: &Path, out: &mut Gave) {
    let dir = work.join(TO_USER);
    // 資料夾本身是捷徑或檔就整個不收：跟著捷徑走會把 AI 那份以外的檔（例如家目錄的設定）送進產出資料夾。
    // 拿掉這段 tests/job_outputs.rs「foreman-to-user 本身是捷徑」那列會紅。
    match std::fs::symlink_metadata(&dir) {
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return,
        Ok(m) if m.is_dir() => {}
        Ok(_) => {
            out.short.push(format!(
                "{TO_USER}（不是真的資料夾：是捷徑或檔，改成資料夾、把檔本身放進去）"
            ));
            return;
        }
        Err(e) => {
            out.short.push(format!("{TO_USER}/ 讀不了（{e}）"));
            return;
        }
    }
    let entries = match std::fs::read_dir(&dir) {
        Ok(e) => e,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return,
        Err(e) => {
            out.short.push(format!("{TO_USER}/ 讀不了（{e}）"));
            return;
        }
    };
    let mut found: Vec<_> = entries.flatten().collect();
    found.sort_by_key(std::fs::DirEntry::file_name);
    for entry in found {
        let raw = entry.file_name();
        let shown = String::from_utf8_lossy(raw.as_bytes()).into_owned();
        let bad = |why: &str| format!("給你看的檔 {TO_USER}/{shown}（{why}）");
        let Some(name) = raw.to_str().filter(|n| crate::web::data::files::plain(n)) else {
            out.short.push(bad("檔名網頁開不了，換一個名字"));
            continue;
        };
        if name.starts_with('.') {
            out.short.push(bad("點開頭的檔網頁看不到，換一個名字"));
            continue;
        }
        if name == MOCKUPS {
            out.short.push(bad("不能叫 mockups，跟示意圖的資料夾撞名"));
            continue;
        }
        let meta = match std::fs::symlink_metadata(entry.path()) {
            Ok(m) => m,
            Err(e) => {
                out.short.push(bad(&format!("讀不了：{e}")));
                continue;
            }
        };
        let kind = meta.file_type();
        let why = if kind.is_dir() {
            Some("是資料夾：只放檔，把裡面的檔拿到最上層或刪掉".to_string())
        } else if kind.is_symlink() {
            Some("是捷徑：放檔本身".to_string())
        } else if !kind.is_file() {
            Some("是管道、裝置這類特殊檔".to_string())
        } else if meta.len() > TO_USER_MAX_BYTES {
            Some(format!(
                "{} MB，超過 {} MB",
                meta.len().div_ceil(MIB),
                TO_USER_MAX_BYTES / MIB
            ))
        } else {
            None
        };
        if let Some(why) = why {
            out.short.push(bad(&why));
            continue;
        }
        match copy_checked(&entry.path(), &meta, &staging.join(FILES), name) {
            Copied::Ok => out.to_user.push(name.to_string()),
            Copied::Refused(why) => out.short.push(bad(&why)),
            Copied::CannotWrite(why) => {
                out.broken.get_or_insert(why);
            }
        }
    }
}

/// 複製一個給你看的檔的結果。
enum Copied {
    Ok,
    /// 這個檔的問題（讀不了、檢查後被換掉、變得太大）：請 AI 改。
    Refused(String),
    /// 暫存處寫不進去（磁碟滿、權限）：這一格算沒做完。
    CannotWrite(String),
}

/// 打開來源檔、確認打開的就是剛才檢查的那個一般檔（AI 留在背景的程式可能在檢查後把它換成捷徑），
/// 最多讀 `TO_USER_MAX_BYTES` 加一個位元組，超過算太大（檢查後還在長的檔）。
/// 刻意不處理：檢查後、打開前那一瞬間被換成具名管道（打開會卡住，工人停住、照時限被收掉重派），或上層資料夾被換成
/// 捷徑（dev/ino 比對擋不到）；要擋得用 `O_NONBLOCK`／`O_NOFOLLOW` 打開，這個 crate 沒有 libc，窗口又窄，先不做。
/// 總量也不設上限：每檔最多 500 MiB，暫存處放好就刪，磁碟滿會走「暫存處寫不進去」（那一格算沒做完），不會默默壞掉。
fn copy_checked(from: &Path, seen: &std::fs::Metadata, dir: &Path, name: &str) -> Copied {
    use std::io::{Read, Write};
    use std::os::unix::fs::MetadataExt;
    let mut src = match std::fs::File::open(from) {
        Ok(f) => f,
        Err(e) => return Copied::Refused(format!("讀不了：{e}，改權限或刪掉")),
    };
    match src.metadata() {
        Ok(m) if m.is_file() && m.dev() == seen.dev() && m.ino() == seen.ino() => {}
        Ok(_) => return Copied::Refused("檢查之後被換掉了：放好之後不要再動它".to_string()),
        Err(e) => return Copied::Refused(format!("讀不了：{e}")),
    }
    let to = dir.join(name);
    let fail =
        |e: std::io::Error| Copied::CannotWrite(format!("暫存處 {} 寫不進去：{e}", to.display()));
    if let Err(e) = std::fs::create_dir_all(dir) {
        return fail(e);
    }
    let mut dst = match std::fs::File::create(&to) {
        Ok(f) => f,
        Err(e) => return fail(e),
    };
    let mut limited = (&mut src).take(TO_USER_MAX_BYTES + 1);
    let mut buf = vec![0u8; 1 << 16];
    let mut total: u64 = 0;
    loop {
        let n = match limited.read(&mut buf) {
            Ok(0) => break,
            Ok(n) => n,
            Err(e) => return Copied::Refused(format!("讀到一半失敗：{e}")),
        };
        total += n as u64;
        if total > TO_USER_MAX_BYTES {
            drop(dst);
            let _ = std::fs::remove_file(&to);
            return Copied::Refused(format!(
                "複製時超過 {} MB（檢查之後還在變大）",
                TO_USER_MAX_BYTES / MIB
            ));
        }
        if let Err(e) = dst.write_all(&buf[..n]) {
            return fail(e);
        }
    }
    Copied::Ok
}

/// 一張示意圖。路徑照連結走到底才比在不在資料夾裡：連到外面的檔，資料夾收掉後就指不到了。
fn image(work: &Path, said: &str) -> Result<(Image, Vec<u8>), String> {
    let root = work
        .canonicalize()
        .map_err(|e| format!("資料夾讀不到：{e}"))?;
    let path = root
        .join(said)
        .canonicalize()
        .map_err(|_| "沒有這個檔".to_string())?;
    if !path.starts_with(&root) {
        return Err("不在目前所在的資料夾裡".to_string());
    }
    if !path.is_file() {
        return Err("不是檔案".to_string());
    }
    let name = (Path::new(said).file_name())
        .and_then(|n| n.to_str())
        .ok_or("檔名不是文字")?
        .to_string();
    let bytes = std::fs::read(&path).map_err(|e| format!("讀不到：{e}"))?;
    let (w, h) = png_size(&bytes).ok_or("不是 PNG 圖檔")?;
    let sha = foreman_core::snapshot::fingerprint(&bytes);
    Ok((Image { name, sha, w, h }, bytes))
}

/// PNG 檔頭的長寬：8 個固定的字、第一段一定是 `IHDR`，接著寬、高各 4 個位元組。
fn png_size(bytes: &[u8]) -> Option<(u32, u32)> {
    let rest = bytes.strip_prefix(b"\x89PNG\r\n\x1a\n")?;
    if rest.get(4..8)? != b"IHDR" {
        return None;
    }
    let side = |at: usize| -> Option<u32> {
        let four: [u8; 4] = rest.get(at..at + 4)?.try_into().ok()?;
        Some(u32::from_be_bytes(four)).filter(|n| *n > 0)
    };
    Some((side(8)?, side(12)?))
}
