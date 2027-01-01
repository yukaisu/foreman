//! 送上 GitHub 前的關口：控制程式每次把東西送出去（推分支、合併前併主分支後的那次推、放棄時把沒推的改動存上去、
//! 開 PR、改 PR 內文、在 PR 留言）之前，先查裡面有沒有金鑰、你電腦的家目錄路徑、你的 email；查到就不送。
//!
//! 防的是：寫程式的 AI 把一把金鑰寫進改動、PR 說明，控制程式照推，金鑰就公開在 GitHub 上、只能作廢重發。
//! 控制程式自己下 git 時刻意關掉 hooks（AI 那份 `.git/config` 設的不能被執行，`workspace/git.rs`），
//! 你電腦上那道「提交前掃金鑰」不會跑，所以改在這裡自己查。
//!
//! 查什麼（`check`）：
//! - gitleaks（`gitleaks.rs`）：預設規則加抄進來的五條（`crates/foreman/gitleaks.toml`）；repo 裡的放行設定一律不算。
//! - 家目錄（啟動時的 `HOME`）：後面接的字不是字母、數字、`.`、`_`、`-` 才算（`/home/x2` 不算 `/home/x`）。
//! - email：每次現讀你的 git 設定（專案 repo 讀得到的全部 `user.email`，含全域那份），不分大小寫；不寫進任何檔。
//!   提交的作者欄照常是你的 email（跟你自己推的一樣），不查。
//!
//! 查哪些字（`diff.rs`、`pr_create`）：只查多出來的。推送是這次要推的提交裡的新增行、新增或改過的檔名、提交說明、分支名；
//! PR 是標題與內文。每一筆記「在哪」與「AI 改不改得掉」：AI 這一輪的改動（行與檔名）、PR 內文分隔線之後那段是改得掉的；
//! 工作標題、提交說明、分支名、內文分隔線之前（含舊輪 AI 說刪掉的測試）改不掉；專案登記了標題格式時 PR 標題是 AI 寫的，改得掉。呼叫的一方照這個決定退回 AI 還是停下等你。
//!
//! 出錯一律不送：沒給 `--gitleaks`、gitleaks 被換過、跑不起來、超過時限、輸出讀不懂、讀不到 email 設定。
//! 原因只寫哪個檔第幾行、哪一種，不寫那串值。
//!
//! 規則與守它的測試：
//! | 規則 | 拿掉時紅的測試 |
//! |---|---|
//! | 推分支前查（`github/push.rs`） | `tests/outbound_scan.rs` 誘餌那列 |
//! | 推之前把沒推的壓成一顆（`push.rs` 的 `squash_unpushed`） | `tests/outbound_squash.rs` |
//! | 放棄時存沒推的改動前查（`workspace/tidy.rs`） | `tests/outbound_other_paths.rs` 放棄那列 |
//! | 合併前併主分支後的推前查（`github/merge.rs`） | `tests/outbound_other_paths.rs` 併主分支那列 |
//! | 開 PR、改 PR 內文前查（`github/open_pr.rs`） | `tests/outbound_other_paths.rs` PR 那幾列 |
//! | 在 PR 留言前查（`github/local_pass.rs`） | `tests/github_local_pass.rs` 誘餌那支 |
//! | 合併前查別人直接推上 PR 的提交（`github/merge.rs` 叫 `keys_in`，只查金鑰） | `tests/github_others.rs` 誘餌那幾列；原因不印那串值另有 `tests/outbound_real_gitleaks.rs` |
//! | 使用者沒看過的 `.github/` 改動不推（`push` 的 `Ci`） | `tests/github_actions.rs` 沒看過那幾列 |
//! | 長的一份切成幾遍、切點錯開查（`gitleaks::scan_lines`，`scan` 不對外，別處只能走這支） | `tests/outbound_scan.rs` 長改動私鑰那支；`tests/github_red_log.rs` 切批那段 |
//! | 推送另有一遍空行照送（「名字沒值、隔幾行空的才是另一組名字和值」） | `tests/outbound_scan.rs` 的 `FOREMAN-GAP` 那組 |
//! | 拿掉空行那兩遍，原本中間隔著空行的兩行不算一把（私鑰除外） | `tests/outbound_scan.rs` 的 `FOREMAN-JOIN` 那組 |
//! | 空行照送那遍全收（報回的範圍中間有空行也收） | `tests/outbound_scan.rs` 的 `FOREMAN-SPAN` 那組 |
//! | 拿掉空行那兩遍不只收私鑰（跨兩行的「`api_key =` 換行接值」被照送那遍切開時接得住） | `tests/outbound_scan.rs` 的 `FOREMAN-PAIR` 那組 |
//! | 送上 GitHub 只能經過這裡 | `tests/only_outbound_sends.rs` |
//!
//! 之後要加任何會把文字送上 GitHub 的動作（開 issue、`gh api`），一律在這個模組加一個入口、先 `check` 再送；
//! 直接在別處叫，`tests/only_outbound_sends.rs` 會紅。
//!
//! 擋不住（README「推上 GitHub 前查什麼」）：AI 把金鑰拆開、編碼、塞進圖片或壓縮檔這類副檔名的二進位檔；AI 自己寫程式在控制程式重啟前換掉 gitleaks
//! （直接下指令蓋掉的由 `guard/` 擋）；
//! 比對完指紋到執行之間被換掉；長改動裡超過 5,000 個位元組的一把、單獨一行超過 2 萬個位元組裡的金鑰（見 `gitleaks::batches`）。

pub mod diff;
pub mod gitleaks;

use crate::engine::program::github::body::SEPARATOR;
use crate::engine::program::github::{Step, gh_ok};
use crate::engine::program::workspace::ci;
use crate::engine::program::workspace::open::{NoMain, fetch_main};
use crate::github::gh::{Gh, GhOut};
use crate::workspace::git::Git;
use crate::workspace::{lossy, main_ref};
use gitleaks::{Blanks, LineHit, Lines, Secret, Show};
use serde::{Deserialize, Serialize};
use std::ops::RangeInclusive;
use std::path::{Path, PathBuf};
use std::time::Duration;

/// 查的設定：每張程式派工單都帶（`ProgramOrder::outbound`）。沒有 → 推送、開 PR、放棄收尾都不送。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct OutboundSpec {
    /// gitleaks 的絕對路徑（`foreman run --gitleaks`）。
    pub gitleaks: PathBuf,
    /// 啟動時算的 gitleaks 檔案內容 SHA-256：每次查之前重算比對。
    pub sha256: String,
    /// 控制程式啟動時的家目錄。
    pub home: PathBuf,
    /// gitleaks 最多跑多久（毫秒）；空的是 `gitleaks::LIMIT`。只有測試給。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub timeout_ms: Option<u64>,
}

impl OutboundSpec {
    /// 啟動時：要是絕對路徑、讀得到；算指紋。
    pub fn load(gitleaks: &Path, home: &Path) -> Result<OutboundSpec, String> {
        if !gitleaks.is_absolute() {
            return Err(format!(
                "--gitleaks 要給絕對路徑，給的是 {}",
                gitleaks.display()
            ));
        }
        Ok(OutboundSpec {
            gitleaks: gitleaks.to_path_buf(),
            sha256: gitleaks::fingerprint(gitleaks)
                .map_err(|e| format!("--gitleaks 的檔有問題：{e}"))?,
            home: home.to_path_buf(),
            timeout_ms: None,
        })
    }
}

/// 沒給 `--gitleaks` 時停下的原因。
pub const NO_SPEC: &str = "沒給推上 GitHub 前查金鑰的工具（gitleaks），不送；啟動控制程式時加 --gitleaks <路徑>，再按重試";

/// 要查的一行字：內容、在哪（給人看）、AI 改不改得掉。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Piece {
    pub text: Vec<u8>,
    pub where_: String,
    pub fixable: bool,
}

impl Piece {
    /// 換行拿掉（一筆一行，行號才對得回來）。
    pub fn new(text: &[u8], where_: String, fixable: bool) -> Piece {
        Piece {
            text: text
                .iter()
                .map(|b| if *b == b'\n' { b' ' } else { *b })
                .collect(),
            where_,
            fixable,
        }
    }
}

/// 一筆命中：在哪、哪一種、AI 改不改得掉。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Finding {
    pub where_: String,
    pub kind: String,
    pub fixable: bool,
}

/// 查的結果。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Verdict {
    Clean,
    Hit(Vec<Finding>),
    /// 沒查完：原因、是不是 gitleaks 逾時。
    Error {
        why: String,
        timeout: bool,
    },
}

/// 送去 gitleaks 的第一行（見 `scan_keys`）。
const HEAD: &str = "foreman outbound scan";

/// `scan_keys` 的一筆：`pieces` 的第幾筆到第幾筆、哪一種、那串值（`Show::Secret` 才有）。
struct Key {
    at: RangeInclusive<usize>,
    kind: String,
    secret: Option<Secret>,
}

/// 只查金鑰的那一段：回像金鑰的那幾筆（照行排、同一筆只列一次）；沒查完回 `Verdict::Error`。
fn scan_keys(spec: &OutboundSpec, pieces: &[Piece], show: Show) -> Result<Vec<Key>, Verdict> {
    // 第一行固定放一句純文字：gitleaks 從標準輸入讀時看開頭幾個字判斷是不是二進位檔，第一行以 `MZ`、`%PDF` 這類開頭
    // 就整份跳過、回乾淨（12-21 實測 8.30.1）；第一行是工作標題或提交說明，碰到這種標題整件工作都會查不到。
    // 長的一份切成三遍、切點錯開（`gitleaks::scan_lines`）：gitleaks 自己切會把好幾行的私鑰切成兩半、整把漏掉。
    let lines: Vec<&[u8]> = pieces.iter().map(|p| p.text.as_slice()).collect();
    let each = spec
        .timeout_ms
        .map_or(gitleaks::LIMIT, Duration::from_millis);
    match gitleaks::scan_lines(spec, HEAD, &lines, Blanks::Both, show, || each) {
        Lines::Clean => Ok(Vec::new()),
        Lines::Hits(hits) => Ok(hits
            .into_iter()
            .map(|LineHit { at, rule, secret }| Key {
                at,
                kind: format!("像金鑰（{}）", gitleaks::say_rule(&rule)),
                secret,
            })
            .collect()),
        Lines::Error { why, timeout } => Err(Verdict::Error { why, timeout }),
    }
}

/// 像金鑰的那一行在提交的哪裡。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum KeyAt {
    /// 提交說明，或檔名本身。
    Commit,
    /// 檔案內容：`Finding::where_` 是「檔名 第 N 行」。
    File,
}

/// 別人推的提交裡一筆像金鑰的：哪個提交、在哪、哪一種。那串值與那幾行只留在這裡比對（`shares`），不給別人讀、不印。
#[derive(Clone, PartialEq, Eq)]
pub struct KeyHit {
    pub commit: String,
    pub at: KeyAt,
    pub finding: Finding,
    keys: Vec<(Option<Secret>, Vec<Vec<u8>>)>,
}

/// 標題、檔名只寫了那串值的一段：連續這麼多個字一樣就算。再短會撞到常見字（`password`、`config` 這類）。
const PART: usize = 9;
/// 那串值照標點拆開的每一段，連續 3 個字以上整段出現就算：gitleaks 有時連帳號、引號、後面的字一起包進去
/// （`curl -u "admin:密碼"`），標題只寫密碼時整串比不到。3：`gitleaks.toml` 抄來的規則最短從 3 個字就認成密碼。
const PIECE: usize = 3;
/// 拆的時候當分隔的字：帳號密碼之間、引號、清單。其他符號留著，`a!b9` 這種密碼才不會被拆碎。
const SPLIT: &[u8] = b":,;=@/&?\"'`<>()[]{} \t\r\n";
/// 標題、檔名抄的是編碼過的寫法（gitleaks 解開 base64 才查到，`Secret` 是解開後的）：跟原本那幾行連續這麼多個字一樣就算。
/// 比 `PART` 長：那幾行裡還有變數名與路徑，短了會把正常的檔名也藏掉。
const RAW: usize = 16;

impl KeyHit {
    /// `text`（標題、檔名）裡有沒有這一筆查到的值，整串或一段。gitleaks 沒給那串值就當成有（寧可少寫標題或檔名）。
    /// 認不出：一邊是明碼、一邊是 gitleaks 沒解開的編碼（Basic 標頭、Kubernetes Secret、網址的 `%40`），兩個方向都是；
    /// 只寫了密碼裡不到 `PART` 個字的一小段；工具回的那串尾巴多黏著 `SPLIT` 沒列的符號（`密碼.`、`密碼#x`）；
    /// 前面有帳號、密碼自己又被 `SPLIT` 切成不到 `PIECE` 個字的碎片（`p@4,x9`）。反過來，帳號名也算一段：
    /// 檔名或標題剛好有它（`deploy.sh`）會少寫，靠提交短號與行號找。標題與檔名本來就公開在 GitHub 上，漏的是多抄一份進工作紀錄。
    pub fn shares(&self, text: &str) -> bool {
        let text = text.as_bytes();
        let part = |of: &[u8], n: usize| {
            of.windows(n)
                .any(|w| w.iter().all(u8::is_ascii_graphic) && find(text, w).is_some())
        };
        self.keys.iter().any(|(secret, lines)| match secret {
            None => true,
            Some(Secret(s)) => {
                find(text, s).is_some()
                    || part(s, PART)
                    || s.split(|b| SPLIT.contains(b))
                        .any(|w| w.len() >= PIECE && find(text, w).is_some())
                    || lines.iter().any(|l| part(l, RAW))
            }
        })
    }
}

/// `keys_in` 的結果。
#[derive(Clone, PartialEq, Eq)]
pub enum Keys {
    Clean,
    Hit(Vec<KeyHit>),
    /// 沒查完（原因）：不算過。
    Error(String),
}

/// 沒給 `--gitleaks` 時 `keys_in` 的原因。
const NO_TOOL: &str =
    "沒給推上 GitHub 前查金鑰的工具（gitleaks）；啟動控制程式時加 --gitleaks <路徑>";

/// 已經在 GitHub 上的那幾個提交裡有沒有金鑰（合併前查別人推的）。逐個提交查，不是只查最後的樣子：
/// 「推一把金鑰、再推一個刪掉」那把還在 PR 的紀錄裡。只查金鑰，不查家目錄與 email：已經公開了，擋也沒有用，
/// 而且提交說明常有合法的 email（共同作者那行）。沒有要查的先回乾淨，所以沒有別人推的時候不需要工具。
pub fn keys_in(spec: Option<&OutboundSpec>, control: &Path, commits: &[String]) -> Keys {
    if commits.is_empty() {
        return Keys::Clean;
    }
    let Some(spec) = spec else {
        return Keys::Error(NO_TOOL.to_string());
    };
    let (mut pieces, mut from) = (Vec::new(), Vec::new());
    for c in commits {
        match diff::pieces_of(control, c) {
            Ok(got) => {
                from.extend(got.iter().map(|p| {
                    // `pieces_of` 只有這兩種的「在哪」用「提交 <短號> 」開頭；檔案內容那種是檔名開頭。
                    let own = format!("提交 {} ", &c[..c.len().min(7)]);
                    let at = if p.where_.starts_with(&own) {
                        KeyAt::Commit
                    } else {
                        KeyAt::File
                    };
                    (c, at)
                }));
                pieces.extend(got);
            }
            Err(why) => return Keys::Error(why),
        }
    }
    if pieces.is_empty() {
        return Keys::Clean;
    }
    let mut found: Vec<KeyHit> = Vec::new();
    match scan_keys(spec, &pieces, Show::Secret) {
        Ok(hits) => {
            for Key { at, kind, secret } in hits {
                let i = *at.start();
                let (commit, place) = from[i];
                let finding = Finding {
                    where_: pieces[i].where_.clone(),
                    kind,
                    fixable: pieces[i].fixable,
                };
                let key = (secret, pieces[at].iter().map(|p| p.text.clone()).collect());
                // 同一處查到兩把的只列一次，兩把的值都留著比。
                match found
                    .iter_mut()
                    .find(|h| h.commit == *commit && h.finding == finding)
                {
                    Some(h) => h.keys.push(key),
                    None => found.push(KeyHit {
                        commit: commit.clone(),
                        at: place,
                        finding,
                        keys: vec![key],
                    }),
                }
            }
        }
        Err(Verdict::Error { why, .. }) => return Keys::Error(why),
        Err(other) => return Keys::Error(format!("查金鑰回了看不懂的結果：{other:?}")),
    }
    if found.is_empty() {
        Keys::Clean
    } else {
        Keys::Hit(found)
    }
}

/// 查一串字（見檔頭）。`repo` 是專案登記的 repo（讀 email 用）。
pub fn check(spec: &OutboundSpec, repo: &Path, pieces: &[Piece]) -> Verdict {
    if pieces.is_empty() {
        return Verdict::Clean;
    }
    let mut found: Vec<Finding> = Vec::new();
    let mut add = |f: Finding| {
        if !found.contains(&f) {
            found.push(f);
        }
    };
    match scan_keys(spec, pieces, Show::Redacted) {
        Ok(hits) => {
            for Key { at, kind, .. } in hits {
                let i = *at.start();
                add(Finding {
                    where_: pieces[i].where_.clone(),
                    kind,
                    fixable: pieces[i].fixable,
                });
            }
        }
        Err(e) => return e,
    }
    let emails = match emails(repo) {
        Ok(e) => e,
        Err(why) => {
            return Verdict::Error {
                why,
                timeout: false,
            };
        }
    };
    let home = spec.home.as_os_str().as_encoded_bytes();
    for p in pieces {
        if has_home(&p.text, home) {
            add(Finding {
                where_: p.where_.clone(),
                kind: "有你電腦的家目錄路徑".to_string(),
                fixable: p.fixable,
            });
        }
        if emails.iter().any(|e| has_email(&p.text, e)) {
            add(Finding {
                where_: p.where_.clone(),
                kind: "有你的 email".to_string(),
                fixable: p.fixable,
            });
        }
    }
    if found.is_empty() {
        Verdict::Clean
    } else {
        Verdict::Hit(found)
    }
}

/// `text` 裡有沒有家目錄：後面接的字不是字母、數字、`.`、`_`、`-` 才算（行尾也算）。家目錄是空的或 `/` 不查。
pub fn has_home(text: &[u8], home: &[u8]) -> bool {
    let home = home.strip_suffix(b"/").unwrap_or(home);
    if home.is_empty() {
        return false;
    }
    let mut from = 0;
    while let Some(i) = find(&text[from..], home) {
        let end = from + i + home.len();
        match text.get(end) {
            None => return true,
            Some(c) if !(c.is_ascii_alphanumeric() || matches!(c, b'.' | b'_' | b'-')) => {
                return true;
            }
            Some(_) => from = from + i + 1,
        }
    }
    false
}

fn find(hay: &[u8], needle: &[u8]) -> Option<usize> {
    hay.windows(needle.len()).position(|w| w == needle)
}

/// 不分大小寫找 email。
fn has_email(text: &[u8], email: &str) -> bool {
    let low: Vec<u8> = text.to_ascii_lowercase();
    find(&low, email.to_ascii_lowercase().as_bytes()).is_some()
}

/// 專案 repo 讀得到的全部 `user.email`（含全域那份）；一個都沒設回空的，讀失敗回錯。
pub fn emails(repo: &Path) -> Result<Vec<String>, String> {
    let out = Git::user(repo)
        .args(["config", "--get-all", "user.email"])
        .output()?;
    match out.code {
        0 => Ok(lossy(&out.stdout)
            .lines()
            .map(str::trim)
            .filter(|l| !l.is_empty())
            .map(str::to_string)
            .collect()),
        // 沒設這個鍵。
        1 => Ok(Vec::new()),
        c => Err(format!(
            "讀不到你的 git email 設定（結束碼 {c}）：{}",
            out.stderr.trim()
        )),
    }
}

/// 推送的結果。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Sent {
    Pushed,
    Hit(Vec<Finding>),
    /// 沒查完、不推（原因）。
    Error(String),
    /// gitleaks 逾時、不推。
    Timeout(String),
    /// 抓主分支或推的時候 GitHub 回錯（呼叫的一方照自己的規矩重試）。
    Flaky(String),
    /// 改到 `.github/` 的這幾個檔，使用者還沒看過這一份、不推。再試結果一樣，要人看。
    CiUnseen(Vec<String>),
}

/// 要推的那一版裡，`.github/` 的改動是誰的。必填：之後多一個會推的地方，要先選一種才編得過。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Ci<'a> {
    /// 這件自己的改動：`looked` 是使用者看過的那份指紋（`Job::looked`，沒看過是空的）；`pushed` 是推過的那一版，
    /// 平常就是 `there`，合併後遠端分支被 GitHub 刪掉時是 PR 記得的那一版（放棄收尾）。
    Own {
        looked: &'a str,
        pushed: Option<&'a str>,
    },
    /// 程式自己併主分支、沒有衝突的那一版（只有 `merge.rs` 的 `catch_up`）：每一段都有人看過或已經在主分支上，不比。
    MergedMain,
}

/// 要推的那一份：控制程式那份、專案 repo、要推的提交、分支、遠端同名分支現在那顆、主分支名。
pub struct Push<'a> {
    pub control: &'a Path,
    pub repo: &'a Path,
    pub tip: &'a str,
    pub branch: &'a str,
    pub there: Option<&'a str>,
    pub main: &'a str,
    pub ci: Ci<'a>,
}

/// 查過才推（見檔頭與 `diff.rs`）。只往前推、不強推；hooks 照關（`Git::remote`）。
pub fn push(spec: Option<&OutboundSpec>, p: &Push) -> Result<Sent, String> {
    let Some(spec) = spec else {
        return Ok(Sent::Error(NO_SPEC.to_string()));
    };
    match fetch_main(p.control, p.main) {
        Ok(()) => {}
        Err(NoMain::Fetch(e)) => return Ok(Sent::Flaky(e)),
        Err(e) => return Ok(Sent::Error(String::from(e))),
    }
    // 使用者沒看過的 `.github/` 不推：推上去、還沒合併 GitHub 就可能照新的跑。拿掉 tests/github_actions.rs 會紅。
    if let Ci::Own { looked, pushed } = p.ci
        && ci::not_yet_pushed(p.control, p.main, pushed)?
        && ci::fingerprint(p.control, p.main)? != looked
    {
        return Ok(Sent::CiUnseen(ci::paths(p.control, p.main)?));
    }
    // 不扣 `REF_BASE`：它本來就在主分支裡，扣了沒有好處，被動過卻會少查。
    let mut not = vec![main_ref(p.main)];
    not.extend(p.there.map(str::to_string));
    let mut pieces = Vec::new();
    for c in diff::commits(p.control, p.tip, &not)? {
        pieces.extend(diff::pieces_of(p.control, &c)?);
    }
    if !pieces.is_empty() {
        pieces.push(Piece::new(p.branch.as_bytes(), "分支名".to_string(), false));
    }
    match check(spec, p.repo, &pieces) {
        Verdict::Clean => {}
        Verdict::Hit(found) => return Ok(Sent::Hit(found)),
        Verdict::Error { why, timeout: true } => return Ok(Sent::Timeout(why)),
        Verdict::Error { why, .. } => return Ok(Sent::Error(why)),
    }
    let out = Git::remote(p.control)
        .args(["push", "-q", "--no-verify", "origin"])
        .arg(format!("{}:refs/heads/{}", p.tip, p.branch))
        .output()?;
    if out.code != 0 {
        return Ok(Sent::Flaky(format!(
            "git push 失敗（結束碼 {}）：{}",
            out.code,
            out.stderr.trim()
        )));
    }
    Ok(Sent::Pushed)
}

/// 開 PR、改內文、留言沒送出去的原因。
pub(crate) enum Blocked {
    Hit(Vec<Finding>),
    Error(String),
    /// `gh` 回錯（呼叫的一方照 `github/mod.rs` 的規矩處理）。
    Gh(Step),
}

/// PR 標題：哪來的決定查到金鑰時退回 AI 還是停下等你。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum PrTitle<'a> {
    /// AI 照專案的格式寫的，改得掉。
    Ai(&'a str),
    /// 工作標題，AI 改不了。
    Job(&'a str),
}

impl<'a> PrTitle<'a> {
    fn text(self) -> &'a str {
        match self {
            PrTitle::Ai(t) | PrTitle::Job(t) => t,
        }
    }
}

/// PR 標題與內文要查的字：工作標題、內文分隔線之前 AI 改不了，AI 寫的標題、分隔線之後改得掉。
fn pr_pieces(title: Option<PrTitle>, body: &str) -> Vec<Piece> {
    let mut out = Vec::new();
    if let Some(t) = title {
        out.push(Piece::new(
            t.text().as_bytes(),
            "PR 標題".to_string(),
            matches!(t, PrTitle::Ai(_)),
        ));
    }
    let (ours, ai) = match body.split_once(SEPARATOR) {
        Some((a, b)) => (a, Some(b)),
        None => (body, None),
    };
    for (i, l) in ours.lines().enumerate() {
        out.push(Piece::new(
            l.as_bytes(),
            format!("PR 內文（控制程式量的那段）第 {} 行", i + 1),
            false,
        ));
    }
    for (i, l) in ai.unwrap_or_default().lines().enumerate() {
        out.push(Piece::new(
            l.as_bytes(),
            format!("PR 內文（AI 寫的說明）第 {} 行", i + 1),
            true,
        ));
    }
    out
}

fn pr_check(spec: Option<&OutboundSpec>, repo: &Path, pieces: &[Piece]) -> Result<(), Blocked> {
    let spec = spec.ok_or_else(|| Blocked::Error(NO_SPEC.to_string()))?;
    match check(spec, repo, pieces) {
        Verdict::Clean => Ok(()),
        Verdict::Hit(found) => Err(Blocked::Hit(found)),
        Verdict::Error { why, .. } => Err(Blocked::Error(why)),
    }
}

/// 查過才 `gh pr create`（內文從標準輸入送）。
pub(crate) fn pr_create(
    gh: &Gh,
    spec: Option<&OutboundSpec>,
    repo: &Path,
    head: &str,
    base: &str,
    title: PrTitle,
    body: &str,
) -> Result<GhOut, Blocked> {
    pr_check(spec, repo, &pr_pieces(Some(title), body))?;
    gh_ok(gh.call(
        &[
            "pr",
            "create",
            "--head",
            head,
            "--base",
            base,
            "--title",
            title.text(),
            "--body-file",
            "-",
        ],
        Some(body),
    ))
    .map_err(Blocked::Gh)
}

/// 查過才 `gh pr edit <號> --body-file -`；`title` 有給就一起換標題，沒給的不送、不查。
pub(crate) fn pr_edit(
    gh: &Gh,
    spec: Option<&OutboundSpec>,
    repo: &Path,
    number: &str,
    title: Option<PrTitle>,
    body: &str,
) -> Result<GhOut, Blocked> {
    pr_check(spec, repo, &pr_pieces(title, body))?;
    gh_ok(match title {
        Some(t) => gh.call(
            &[
                "pr",
                "edit",
                number,
                "--title",
                t.text(),
                "--body-file",
                "-",
            ],
            Some(body),
        ),
        None => gh.call(&["pr", "edit", number, "--body-file", "-"], Some(body)),
    })
    .map_err(Blocked::Gh)
}

/// 查過才 `gh pr comment <號> --body-file -`：留言只有控制程式組的字，沒有 AI 改得掉的。
pub(crate) fn pr_comment(
    gh: &Gh,
    spec: Option<&OutboundSpec>,
    repo: &Path,
    number: &str,
    body: &str,
) -> Result<GhOut, Blocked> {
    let pieces: Vec<Piece> = (body.lines().enumerate())
        .map(|(i, l)| Piece::new(l.as_bytes(), format!("PR 留言第 {} 行", i + 1), false))
        .collect();
    pr_check(spec, repo, &pieces)?;
    gh_ok(gh.call(&["pr", "comment", number, "--body-file", "-"], Some(body))).map_err(Blocked::Gh)
}

/// 原因裡最多列幾筆：很多筆時全列太長，AI 照前面幾筆改完下一輪會再列剩下的。
const MAX_LISTED: usize = 20;

fn listed(found: &[Finding]) -> String {
    let mut items: Vec<String> = found
        .iter()
        .take(MAX_LISTED)
        .map(|f| format!("{}{}", f.where_, f.kind))
        .collect();
    if found.len() > MAX_LISTED {
        items.push(format!("另外還有 {} 筆", found.len() - MAX_LISTED));
    }
    items.join("；")
}

/// 查到了什麼（放棄收尾卡住時用：沒有 AI 可以退回）。
pub fn say_found(found: &[Finding]) -> String {
    format!("查到不能送上 GitHub 的東西：{}", listed(found))
}

/// 全部 AI 改得掉：退回 AI 的原因（寫怎麼改）。
pub fn say_fix(found: &[Finding]) -> String {
    format!(
        "送上 GitHub 前查到不能送出去的東西，這次沒送：{}。拿掉它再交回：真的金鑰改從環境變數讀，測試用的假值改成明顯是假的（例如全是 x），家目錄路徑改成相對路徑，email 拿掉",
        listed(found)
    )
}

/// 有 AI 改不了的：停下等你的原因。
pub fn say_stuck(found: &[Finding]) -> String {
    format!(
        "送上 GitHub 前查到不能送出去的東西，有些在 AI 改不到的地方（標題、提交說明、分支名、控制程式量的那段），這次沒送：{}。在標題或提交說明裡的：按〔放棄〕後換個標題重開一件；其他的看過後按重試",
        listed(found)
    )
}
