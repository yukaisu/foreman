//! 專案以前踩過的坑（使用者登記的那份檔，下面叫教訓檔）：每次派 AI 前抄一份放進 AI 資料夾的 `foreman-from-user/lessons.md`，
//! 題目只寫它在哪、怎麼找（`parts.rs` 的 `push_lessons`），不整份塞進題目。
//!
//! 由控制程式在組派工單時放（`watch.rs` 的 `lessons_for`），不是工人：走到那裡時已經確定沒有舊工人活著，不會跟 AI 搶著改。
//! 工人起 AI 前那步（`run.rs` 的 `before_ai`）只刪它自己放的那幾樣；之後要改成清空整個 `foreman-from-user/` 的話，
//! 這份也要改到那裡放（tests/lessons.rs「真的工人開工後檔還在」那支會紅）。
//!
//! 每次派工都重抄當下那一份：使用者中途補的一條，下一格就看得到。派工單記指紋，對得出兩格拿到的是不是同一份。
//!
//! 刻意不處理：
//! - 原檔放在會卡住的硬碟上：巡查每輪讀它，會跟著卡（README 寫要放本機硬碟）。
//! - 「AI 有沒有改到原檔」不做前後比對：使用者在 AI 做事時補一條，那一格會被誤停。只擋寫（`place`）。

use super::message::OrderLessons;
use super::{FROM_USER, LESSONS_FILE, SETTLED_FILE};
use crate::guard::{Place, PlaceKind};
use crate::read_file::{self, RUN_FILE_MAX};
use crate::store::{Project, SettleFile};
use crate::workspace::remove_tree;
use foreman_core::said::REVIEW;
use foreman_core::snapshot::fingerprint;
use std::io::Write as _;
use std::path::Path;

/// 交這幾種的格子才給：前三種決定做法或真的動手，審查是最後擋的人。看「交什麼」不看格子名，換一張步驟表不用改。
/// 畫示意圖、拍圖只出圖，交接時程式已經合併，不給。
const FOR: [&str; 4] = ["direction", "plan", "pr", REVIEW];

pub fn wanted(gives: &[String]) -> bool {
    gives.iter().any(|g| FOR.contains(&g.as_str()))
}

/// 讀教訓檔。登記時、派工時、每輪巡查都用這一支，不會一處說好一處說壞；空的也算讀不到（多半是寫到一半或放錯檔）。
pub fn read(file: impl AsRef<Path>) -> Result<String, String> {
    let text = read_file::read_linked(file.as_ref(), RUN_FILE_MAX)
        .and_then(read_file::text)
        .map_err(|e| {
            // 系統的錯後面有「(os error 2)」，使用者用不到。
            let why = e.to_string();
            why.split(" (os error").next().unwrap_or(&why).to_string()
        })?;
    if text.trim().is_empty() {
        return Err("檔是空的".to_string());
    }
    Ok(text)
}

/// 換掉 AI 資料夾裡那一份：先刪上一格留的，`from` 有給再放新的。`from` 是空的（沒登記、這一格不給）只刪。
/// 原檔讀不到不算錯：回的 `bad` 寫原因，題目說這次讀不到。回錯的只有 AI 的資料夾刪不掉、寫不進。
///
/// 刪的是整個 `foreman-from-user/`：其他幾樣本來就由工人在這之後重放，AI 把它換成捷徑、唯讀的也一次處理掉（捷徑只刪它本身）。
/// 在巡查那條執行緒做：量過 5 萬個小檔約 0.26 秒，離一輪的上限還遠。
pub fn give(work: &Path, from: Option<&str>) -> Result<Option<OrderLessons>, String> {
    let text = from.map(read);
    let body = text.as_ref().and_then(|t| t.as_ref().ok());
    put(work, body).or_else(|_| {
        // AI 對自己的資料夾下過 `chmod -R a-w .` 時不補就永遠刪不掉；只補最上層這一層，不走整棵。
        top_writable(work);
        put(work, body)
    })?;
    Ok(text.map(|t| match t {
        Ok(t) => OrderLessons {
            lines: t.lines().count(),
            sha: Some(fingerprint(t.as_bytes())),
            bad: None,
        },
        Err(why) => OrderLessons {
            lines: 0,
            sha: None,
            bad: Some(why),
        },
    }))
}

fn put(work: &Path, text: Option<&String>) -> Result<(), String> {
    // AI 的資料夾本身被換成捷徑：底下刪的、寫的都會落在別處，什麼都不動。
    crate::workspace::own_dir(work)?;
    let dir = work.join(FROM_USER);
    remove_tree(&dir)?;
    let Some(text) = text else {
        return Ok(());
    };
    std::fs::create_dir_all(&dir).map_err(|e| format!("建不了 {}：{e}", dir.display()))?;
    let at = dir.join(LESSONS_FILE);
    std::fs::File::create_new(&at)
        .and_then(|mut f| f.write_all(text.as_bytes()))
        .map_err(|e| format!("寫不進 {}：{e}", at.display()))
}

/// 最後一格要交代去處時，把這條主線現在定過的事的全文放進 `foreman-from-user/定過的事.md`（`watch.rs` 的 `order`），
/// 題目只寫它在哪、只列主題。要在 `give` 之後叫：`give` 會先刪整個資料夾，這裡不刪，不然剛放的教訓檔會不見。
/// 回行數與指紋記進派工單；放不進去回原因，題目就不提這個檔（主題照列）。
pub fn put_settled(work: &Path, text: &str) -> Result<SettleFile, String> {
    let write = || -> Result<(), String> {
        crate::workspace::own_dir(work)?;
        let dir = work.join(FROM_USER);
        std::fs::create_dir_all(&dir).map_err(|e| format!("建不了 {}：{e}", dir.display()))?;
        let at = dir.join(SETTLED_FILE);
        remove_tree(&at)?;
        std::fs::File::create_new(&at)
            .and_then(|mut f| f.write_all(text.as_bytes()))
            .map_err(|e| format!("寫不進 {}：{e}", at.display()))
    };
    write().or_else(|_| {
        top_writable(work);
        write()
    })?;
    Ok(SettleFile {
        lines: text.lines().count(),
        sha: fingerprint(text.as_bytes()),
    })
}

/// 補不了就算了，由接著刪的那一次回錯。本身是捷徑的不動：權限會改到別處去。
fn top_writable(work: &Path) {
    use std::os::unix::fs::PermissionsExt;
    if let Ok(m) = std::fs::symlink_metadata(work)
        && m.is_dir()
    {
        let mut p = m.permissions();
        p.set_mode(p.mode() | 0o700);
        let _ = std::fs::set_permissions(work, p);
    }
}

/// 登記的原檔 AI 只准讀。不靠每台電腦自己寫的本機保護清單剛好有列。
pub fn place(p: &Project) -> Option<Place> {
    let file = p.lessons.as_ref()?;
    // `steady` 是「前後比對有沒有被改」：不比，理由見檔頭。
    Some(Place::write_only(
        file,
        "使用者記的踩過的坑，只有使用者改",
        PlaceKind::OldTools,
        false,
    ))
}

/// 登記了卻讀不到的，首頁那一句（好幾個專案接在一起）；都好的是空的。
pub fn unreadable(all: &[Project]) -> Option<String> {
    let bad: Vec<String> = (all.iter())
        .filter_map(|p| {
            let file = p.lessons.as_ref()?;
            let why = read(file).err()?;
            Some(format!(
                "專案 {} 的教訓檔 {file} 讀不到（{why}）：AI 照常做，但看不到以前踩過的坑。放回去就好；不要了，登記時寫 --no-lessons",
                p.name
            ))
        })
        .collect();
    (!bad.is_empty()).then(|| bad.join("。"))
}
