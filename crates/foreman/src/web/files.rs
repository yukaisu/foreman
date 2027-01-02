//! 兩種檔：編進執行檔的網頁檔，與一件工作產出的檔。
//!
//! 網頁檔由 `build.rs` 從 `web/` 現讀產出，所以換新版控制程式就是換新版網頁；`version` 是它們全部內容的指紋。

use super::source::{Ask, FORMAT};
use super::source::{FileKind, Miss, Source};
use crate::store::JobId;
use crate::store::read::Reader;
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::fs::File;
use std::io::Read;
use std::path::Path;
use std::sync::OnceLock;

include!(concat!(env!("OUT_DIR"), "/web_files.rs"));

/// 文字檔最多給前幾個位元組（格式說明「讀產出的檔」定的）。
const CUT_AT: usize = 204_800;

/// 網址路徑 → 型別與內容。打開網址（`/`）是新面板，原本的首頁在 `/index.html`。只認清單裡的，其他一律沒有，所以不必擋 `..`。
pub fn find(path: &str) -> Option<(&'static str, &'static [u8])> {
    let name = match path.strip_prefix('/')? {
        "" => "work.html",
        name => name,
    };
    FILES
        .iter()
        .find(|(n, _, _)| *n == name)
        .map(|(_, kind, body)| (*kind, *body))
}

/// 網頁檔的版本碼：全部檔名與內容的 SHA-256 前 12 個字。第一次有人要才算、算一次：
/// 起來時就算的話，沒最佳化的建置（測試用的）會讓控制程式晚開始巡查。
pub fn version() -> &'static str {
    static VERSION: OnceLock<String> = OnceLock::new();
    VERSION.get_or_init(compute_version)
}

fn compute_version() -> String {
    let mut all = Sha256::new();
    for (name, _, body) in FILES {
        all.update(name.as_bytes());
        all.update([0]);
        all.update(Sha256::digest(body));
    }
    super::pair::hex(&all.finalize())[..12].to_string()
}

/// `api/file` 的參數。
#[derive(Debug, serde::Deserialize)]
pub struct FileAsk {
    pub job: Option<JobId>,
    pub name: Option<String>,
    pub mockup: Option<i64>,
    pub raw: Option<String>,
}

/// `api/file` 的成功回應：一包 JSON，或圖的位元組。
pub enum Got {
    Json(Value),
    Image(&'static str, Vec<u8>),
}

/// 讀一個產出的檔或一張示意圖。哪些檔給看由 `Source` 查，這裡只讀它給的路徑。
/// 圖整張讀進記憶體、不設上限：只有本機的人看，產出是自己的工作做的。
pub fn read(source: &dyn Source, reader: &Reader, ask: &FileAsk) -> Result<Got, Miss> {
    let (Some(job), Some(name)) = (ask.job, ask.name.as_deref()) else {
        return Err(Miss::NotFound("未指定工作或檔案".to_string()));
    };
    if let Some(n) = ask.mockup {
        return image(&source.mockup_image(reader, job, n, name)?);
    }
    let (path, kind) = source.output(reader, job, name)?;
    match kind {
        FileKind::Text | FileKind::Table => text(&path).map(Got::Json),
        FileKind::Image if ask.raw.is_some() => image(&path),
        FileKind::Image => Ok(Got::Json(json!({
            "format": FORMAT,
            "ok": true,
            "kind": "image",
            "url": format!("api/file?job={job}&name={}&raw=1", encode(name)),
        }))),
        FileKind::Other => Err(Miss::NotFound("不支援在網頁開啟此類檔案".to_string())),
    }
}

fn unread(path: &Path, e: &std::io::Error) -> Miss {
    Miss::Server(format!("無法讀取 {}：{e}", path.display()))
}

/// 前 `CUT_AT` 個位元組，截在完整的字之後。不是 UTF-8 的地方換成 �，照樣給看。
fn text(path: &Path) -> Result<Value, Miss> {
    let limit = u64::try_from(CUT_AT).unwrap_or(u64::MAX) + 1;
    let mut body = Vec::new();
    File::open(path)
        .and_then(|f| f.take(limit).read_to_end(&mut body))
        .map_err(|e| unread(path, &e))?;
    let cut = body.len() > CUT_AT;
    if cut {
        // 一個字最多 4 個位元組：第一個被截掉的位元組是某個字的中間（10xxxxxx）時，退到那個字的開頭。
        let end = (CUT_AT.saturating_sub(3)..=CUT_AT)
            .rev()
            .find(|i| body[*i] & 0xC0 != 0x80)
            .unwrap_or(CUT_AT);
        body.truncate(end);
    }
    Ok(json!({
        "format": FORMAT,
        "ok": true,
        "kind": "text",
        "text": String::from_utf8_lossy(&body),
        "cut": cut,
    }))
}

fn image(path: &Path) -> Result<Got, Miss> {
    let ext = path
        .extension()
        .and_then(|e| e.to_str())
        .unwrap_or_default()
        .to_ascii_lowercase();
    let kind = match ext.as_str() {
        "png" => "image/png",
        "jpg" | "jpeg" => "image/jpeg",
        "gif" => "image/gif",
        "webp" => "image/webp",
        _ => return Err(Miss::NotFound("不支援在網頁開啟此類圖片".to_string())),
    };
    std::fs::read(path)
        .map(|body| Got::Image(kind, body))
        .map_err(|e| unread(path, &e))
}

/// 檔名放進網址：英文字母、數字與 `-_.~` 以外的位元組都寫成 `%XX`（`&`、`#`、中文都編）。
/// 產出的圖與示意圖的網址都用這支，兩邊才編得一樣。
pub(crate) fn encode(name: &str) -> String {
    name.bytes().fold(String::new(), |mut s, b| {
        if b.is_ascii_alphanumeric() || b"-_.~".contains(&b) {
            s.push(char::from(b));
        } else {
            s.push_str(&format!("%{b:02X}"));
        }
        s
    })
}

/// `api/panel` 的參數。只給一個；給了好幾個照格式說明的順序取第一個。
#[derive(Debug, serde::Deserialize)]
pub struct PanelAsk {
    job: Option<JobId>,
    revision: Option<i64>,
    report: Option<i64>,
    digest: Option<String>,
    standup: Option<i64>,
    prevent: Option<String>,
}

impl PanelAsk {
    pub fn pick(self) -> Option<Ask> {
        self.job
            .map(Ask::Job)
            .or(self.revision.map(Ask::Revision))
            .or(self.report.map(Ask::Report))
            .or(self.digest.map(Ask::Digest))
            .or(self.standup.map(Ask::Standup))
            .or(self.prevent.map(|_| Ask::Prevent))
    }
}
