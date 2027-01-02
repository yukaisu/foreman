//! AI 說「過」時，這一格要交的（派工單的 `gives`、`lines`）交齊了沒；示意圖量指紋與長寬；`foreman-to-user/` 的檔收不收。
//! 少交、放錯的由 `run.rs` 在同一段對話請它補一輪，補完還少就算不過。
//!
//! 示意圖在工人這裡量：圖檔在 AI 的資料夾，控制程式不讀那裡的大檔；結果檔記的就是這一刻的內容。
//! 只收 PNG：網頁與截圖工具都用它，長寬從檔頭固定位置就讀得到。
//!
//! 改完的畫面（截圖）走同一條路，另查是不是真的手機、桌機各一張、是不是這一次拍的（`shots`）。程式認不出拍錯頁：
//! 審程式的 AI 會打開看，使用者按〔合併〕前也看得到。
//!
//! 派工單有暫存處（`staging`，設了產出資料夾才有）時，量指紋那次讀進來的圖順便寫進暫存處 `mockups/`，
//! `foreman-to-user/` 最上層的一般檔複製進 `files/`（巡查再放進產出資料夾，`outputs.rs`）。開始前先清空暫存處：
//! 補正那一輪重交、同一次執行被重起都從乾淨的開始。寫不進暫存處（磁碟滿、權限）算沒做完，原因寫路徑與系統的錯誤。
//! 以後怎麼防那一題的證據檔也放進 `files/`（`prevent.rs`）。
//! `foreman-to-user/` 的規矩：只收最上層的一般檔；子資料夾、捷徑、特殊檔、超過 `TO_USER_MAX_BYTES` 的、名字是 `mockups`、
//! 點開頭、網頁開不了的檔名，各列一條請 AI 改。資料夾不在或空的不算少交（給你看的檔是選填）。

use super::message::{CriteriaSaid, FormSaid, Order, Outcome};
use super::outputs::{FILES, MOCKUPS};
use super::prevent;
use super::{FROM_USER, TO_USER};
use crate::store::opinion;
use crate::store::prevent_rows::Prevented;
use crate::store::said::Image;
use crate::workspace::remove_tree;
use foreman_core::criteria::Verdict;
use foreman_core::said::{LEFTOVERS, MOCKUP, SHOTS, label};
use std::collections::BTreeSet;
use std::os::unix::ffi::OsStrExt;
use std::path::{Path, PathBuf};

/// 給使用者看的檔一個最多多大（位元組）。500 MiB：產出不進提交，取回用的 50 MiB（GitHub 的限制）不適用；
/// 擋的是 AI 把整包資料誤放進來，螢幕錄影一般在這以內。
pub const TO_USER_MAX_BYTES: u64 = 500 * MIB;

const MIB: u64 = 1024 * 1024;

/// 改完的畫面靠檔名分手機與桌機（不分大小寫，只能有其中一個）。不看固定寬度：高解析度的手機截圖有 1000 多像素寬。
pub const PHONE: &str = "phone";
pub const DESKTOP: &str = "desktop";
/// 桌機那張至少多寬（像素）。比這窄的多半是把手機那張改了名；要驗更窄的桌機版面時再調。
pub const DESKTOP_MIN: u32 = 1000;
/// 請 AI 補拍桌機時說的寬度：有的手機圖寬 1290 以內，照這個拍多半就比它寬。
const DESKTOP_ASK: u32 = 1280;

/// 查的結果。`short` 是空的就是交齊了。
#[derive(Debug, Default, PartialEq, Eq)]
pub struct Gave {
    pub short: Vec<String>,
    pub mockups: Vec<Image>,
    /// 複製進暫存處 `files/` 的 `foreman-to-user/` 檔名。
    pub to_user: Vec<String>,
    /// 寫不進暫存處：這一格算沒做完的原因。
    pub broken: Option<String>,
    /// 少了改完的畫面：給使用者看的一句（`short` 那幾句是講給 AI 聽的，寫檔名與寬度）。
    pub no_shots: Option<String>,
    /// 收下的改完的畫面，路徑照 AI 寫的：補拍那一輪沒再交的沿用。
    pub shots: Vec<String>,
    /// 沒收、但不影響交齊的事：`run.rs` 記一行步驟紀錄。
    pub notes: Vec<String>,
    /// 因為跟示意圖是同一張而沒收的那幾張的指紋：補拍那一輪還是同一張就收。
    pub same_as_drawn: Vec<String>,
    /// 以後怎麼防的答案，查過的；沒問、沒交齊是空的。
    pub prevent: Option<Prevented>,
    /// `short` 裡哪幾句是以後怎麼防那一題缺的：最後一輪照收時拿掉（`prevent::let_through`）。
    pub prevent_short: Vec<String>,
}

impl Gave {
    /// 「計畫全文、怎麼做」。
    pub fn short_text(&self) -> String {
        self.short.join("、")
    }
}

/// 說「過」才查；`work` 是 AI 的資料夾，`retaken` 是前一輪因為跟示意圖是同一張而退回的（第一輪是空的）。沒被要求的多交了不管。
pub fn check(
    order: &Order,
    outcome: &Outcome,
    form: &FormSaid,
    crit: &CriteriaSaid,
    work: &Path,
    retaken: &[String],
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
        // 小事湊成的一批：沒交代的不算修好，每一號都要講到。拿掉 tests/leftovers_list.rs「漏講一件」會紅。
        let told = form.chores_told();
        for (n, what) in order.brief.iter().flat_map(|b| &b.batch) {
            if !told.contains(n) {
                out.short.push(format!(
                    "清單第 {n} 件怎麼了（{what}：做完寫進 chores_done、這次沒動手寫進 chores_skipped，其他列成一件剩下的事、same_as 寫 {n}）"
                ));
            }
        }
    }
    let before = out.short.len();
    prevent::check(order, form.prevent.as_ref(), work, &mut out);
    out.prevent_short = out.short[before..].to_vec();
    // 討論交看法：一句結論與題目是這一格主要交的，不合格照少交請補，補完還不合格算沒做完（不照說明卡那種照樣放行）。
    // 拿掉這段 tests/opinion.rs 會紅。
    if order.opinion {
        out.short.extend(opinion::problems(form.opinion.as_ref()));
    }
    if order.check_first && form.start_check.is_none() {
        out.short.push(
            "能不能自己做（放進 start_check：go 與 why 都要寫，填了 look_on 就要是真的有的日子）"
                .to_string(),
        );
    }
    for kind in (order.gives.iter()).filter(|k| ![MOCKUP, SHOTS, LEFTOVERS].contains(&k.as_str())) {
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
                Ok((i, bytes)) => keep_image(staging, i, &bytes, &mut out),
            }
        }
    }
    if order.gives.iter().any(|k| k == SHOTS) {
        shots(order, form, work, retaken, &mut out);
    }
    if let Some(st) = staging {
        to_user(work, st, &mut out);
    }
    out
}

/// 收下一張圖：放進暫存處（有的話）、記進 `mockups`。
fn keep_image(staging: Option<&Path>, i: Image, bytes: &[u8], out: &mut Gave) {
    if let Some(st) = staging
        && let Err(why) = put(&st.join(MOCKUPS), &i.name, |to| std::fs::write(to, bytes))
    {
        out.broken.get_or_insert(why);
    }
    out.mockups.push(i);
}

/// 改完的畫面：手機、桌機各至少一張才算交齊，不合的那張當沒交。拿掉任何一項，tests/said_texts.rs 的 `ui_shots` 那張表會紅。
fn shots(order: &Order, form: &FormSaid, work: &Path, retaken: &[String], out: &mut Gave) {
    let drawn = match drawn(order) {
        Ok(list) => list,
        Err(why) => {
            (out.notes).push(format!("示意圖讀不到，沒比截圖是不是直接拿它來交：{why}"));
            Vec::new()
        }
    };
    let mut same = Vec::new();
    let mut names = BTreeSet::new();
    let mut good: Vec<(bool, &String, Image, Vec<u8>)> = Vec::new();
    let mut bad: Vec<(&String, String)> = Vec::new();
    for said in &form.mockups {
        let one = this_run(order, work, said).and_then(|()| {
            let (i, bytes) = image(work, said)?;
            // 做得跟示意圖一模一樣的，重拍還是同一個檔：擋一次、請 AI 確認拍的是改完的程式，同一張再交就收。
            // 排在看檔名前面：檔名也不對的那張，改名再交時才認得出擋過了。
            // 補交時才第一次拿出來的照擋：還沒重拍過。
            if drawn.contains(&i.sha) && !retaken.contains(&i.sha) {
                same.push(i.sha);
                return Err("跟示意圖是同一張：確認畫面跑的是改完的程式，重拍一次再交".to_string());
            }
            let phone = is_phone(&i.name)?;
            if !names.insert(i.name.clone()) {
                return Err("檔名跟另一張重複".to_string());
            }
            if !phone && i.w < DESKTOP_MIN {
                return Err(format!("只有 {} 像素寬，桌機那張至少要 {DESKTOP_MIN}", i.w));
            }
            Ok((phone, said, i, bytes))
        });
        match one {
            Ok(one) => good.push(one),
            Err(why) => bad.push((said, why)),
        }
    }
    out.same_as_drawn = same;
    let narrowest = (good.iter().filter(|g| !g.0).map(|g| g.2.w)).min();
    good.retain(|(phone, said, i, _)| {
        let too_wide = *phone && narrowest.is_some_and(|w| i.w >= w);
        if too_wide {
            let why = format!(
                "{} 像素寬，沒有比桌機那張窄：兩張要用手機與桌機的寬度各拍一次",
                i.w
            );
            bad.push((said, why));
        }
        !too_wide
    });
    let has = |phone: bool| good.iter().any(|g| g.0 == phone);
    let (phone, desktop) = (has(true), has(false));
    let refused = (bad.iter()).map(|(said, why)| format!("改完的畫面 {said}（{why}）"));
    if phone && desktop {
        out.notes.extend(refused.map(|r| format!("沒收：{r}")));
    } else {
        out.short.extend(refused);
        if !phone {
            (out.short).push(format!(
                "改完的畫面：手機寬度那張（檔名要有 {PHONE}，比桌機那張窄）"
            ));
        }
        if !desktop {
            let wider = (good.iter().map(|g| g.2.w).max())
                .map_or(String::new(), |w| format!("；手機那張寬 {w}，桌機要比它寬"));
            out.short.push(format!(
                "改完的畫面：桌機寬度那張（檔名要有 {DESKTOP}，拍 {DESKTOP_ASK} 像素以上{wider}）"
            ));
        }
        let which = match (phone, desktop) {
            (false, false) => "手機與桌機寬度各一張",
            (false, true) => "手機寬度那張",
            _ => "桌機寬度那張",
        };
        out.no_shots = Some(format!("少了{}：{which}", label(SHOTS)));
    }
    for (_, said, i, bytes) in good {
        out.shots.push(said.clone());
        keep_image(order.staging.as_deref(), i, &bytes, out);
    }
}

/// 檔名看得出是手機（`true`）還是桌機。
fn is_phone(name: &str) -> Result<bool, String> {
    let name = name.to_lowercase();
    match (name.contains(PHONE), name.contains(DESKTOP)) {
        (true, false) => Ok(true),
        (false, true) => Ok(false),
        _ => Err(format!(
            "檔名看不出是手機還是桌機：要有 {PHONE} 或 {DESKTOP} 其中一個"
        )),
    }
}

/// 這張是這一次執行拍的：控制程式放給 AI 參考的那個資料夾裡都是舊的；檔案時間比這次執行開始還早的，
/// 是留在被 git 忽略的資料夾裡、還原清不掉的。派工單沒寫開始時間（舊的）就不看時間。
fn this_run(order: &Order, work: &Path, said: &str) -> Result<(), String> {
    let (root, path) = real(work, said)?;
    let given = root.join(FROM_USER);
    if path.starts_with(given.canonicalize().unwrap_or(given)) {
        return Err(format!("{FROM_USER}/ 裡的是給你參考的舊圖，自己重拍一張"));
    }
    let Some(opened) = order.opened_at else {
        return Ok(());
    };
    let made = std::fs::metadata(&path)
        .and_then(|m| m.modified())
        .map_err(|e| format!("看不到檔案時間：{e}"))?;
    let made = made
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default();
    if i64::try_from(made.as_millis()).unwrap_or(i64::MAX) < opened {
        return Err("這一步開始之前就有的檔，重拍一張".to_string());
    }
    Ok(())
}

/// 最新一版示意圖每張的指紋（產出資料夾裡的原檔，AI 改不到）；沒有示意圖是空的。
fn drawn(order: &Order) -> Result<Vec<String>, String> {
    let Some(m) = order.brief.as_ref().and_then(|b| b.mockup.as_ref()) else {
        return Ok(Vec::new());
    };
    let fail = |e: std::io::Error| format!("{}：{e}", m.dir.display());
    let mut out = Vec::new();
    for entry in std::fs::read_dir(&m.dir).map_err(fail)? {
        let path = entry.map_err(fail)?.path();
        if path.is_file() {
            let bytes = std::fs::read(&path).map_err(fail)?;
            out.push(foreman_core::snapshot::fingerprint(&bytes));
        }
    }
    Ok(out)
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

/// AI 寫的路徑實際在哪：（AI 的資料夾, 那個檔）。照連結走到底才比在不在資料夾裡：連到外面的檔，資料夾收掉後就指不到了。
fn real(work: &Path, said: &str) -> Result<(PathBuf, PathBuf), String> {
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
    Ok((root, path))
}

/// 一張圖（示意圖、改完的畫面）的檔名、指紋、長寬與內容。
fn image(work: &Path, said: &str) -> Result<(Image, Vec<u8>), String> {
    let (_, path) = real(work, said)?;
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
