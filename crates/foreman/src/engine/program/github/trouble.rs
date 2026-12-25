//! GitHub 回錯時分是哪一種：再試會好的照舊試，再試也沒用的早點停、說對原因。`mod.rs` 的 `retrying` 收到回錯時叫，
//! 推分支、開 PR、等檢查、合併四格共用。
//!
//! 重試規則：`Soon`（斷線、GitHub 自己壞掉、剛推完還查不到分支）與 `Unknown`（表上沒有的句子）照 `mod.rs` 檔頭試到時限；
//! `Login` 第一次就停；`Refused` 整格從頭重查一次，連續兩次同一種才停：主分支剛動、有人剛推時第一次也會被拒，重查就分得出來。
//! 四格每輪都從頭查外面，多做一次沒有副作用。
//!
//! 刻意這樣，改之前先讀：
//! - 照表的順序，第一個對上的算。`SOON` 在最前面：GitHub 自己壞掉時，推送也會顯示成「被遠端拒絕」，兩種字在同一段話裡。
//! - `SOON` 不放單獨的 `timeout`：推送被拒時 GitHub 會列出檔名，檔名、專案名裡常有這個字，會把明白的拒絕當成斷線。
//! - 不拿 `HTTP 403` 整類當「不行」：每小時查詢次數用完也是 403，那種等一下就好。
//! - 認不出來就照舊試到時限：GitHub 或 `gh` 改了句子時退回原本的行為，不會早停也不會合錯；停下那句附原文，看到就補進表。
//!
//! 句子從哪來：`No commits between` 真的發生過；分支不見時它跟 `Head sha can't be blank` 一起出現（公開的回報）；沒登入、查詢次數、權限、`GH007`、`GH013` 照公開的回報與官方文件；
//! `merges are not allowed` 與 401 照 `gh` 2.106 的原始碼；`GH001`、`GH006` 只照文件，沒真的看過；
//! `does not have the correct permissions to execute` 沒查到出處，認錯了也只是早停、附原話。

/// 哪一種。`Soon` 帶試到時限才停下時最後那句，`Login`、`Refused` 帶給人看的白話。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Soon(&'static str),
    Login(&'static str),
    Refused(&'static str),
    Unknown,
}

/// 等一下會好的。
const SOON: &[&str] = &[
    "Internal Server Error",
    "HTTP 5",
    "returned error: 5",
    "Could not resolve host",
    "Failed to connect",
    "error connecting to",
    "Connection reset",
    "Connection closed",
    "connection refused",
    "timed out",
    "handshake timeout",
    "i/o timeout",
    "Client.Timeout exceeded",
    "Client.Timeout or context",
    "connection timeout",
    "timeout awaiting",
    "Request Timeout",
    "result of a timeout",
    "Gateway Timeout",
    "unexpected EOF",
    "early EOF",
    "Network is unreachable",
    "rate limit",
];

const LOGIN: Kind =
    Kind::Login("GitHub 不認這台機器的登入：在終端機跑 gh auth login，登入後按重試");
const SSH_KEY: Kind = Kind::Login(
    "GitHub 不認這台機器的 SSH 金鑰：在終端機跑 ssh -T git@github.com 看原因，修好後按重試",
);
const NO_BRANCH: Kind =
    Kind::Soon("GitHub 上找不到這條分支：到 GitHub 看它還在不在，處理好再按重試");
const NO_MAIN: Kind = Kind::Refused("GitHub 上找不到登記的主分支：到 GitHub 看它是不是改名了");
const NO_ACCESS: Kind = Kind::Refused("這台機器登入的帳號沒有這個專案的權限");
const NOT_FOUND: Kind = Kind::Refused("找不到這個專案，或登入的帳號看不到它");

/// 其他認得的：句子裡要全部出現的字、哪一種。除了「找不到這條分支」那一列，都是再試也沒用的。
const TABLE: &[(&[&str], Kind)] = &[
    (&["HTTP 401"], LOGIN),
    (&["Bad credentials"], LOGIN),
    (&["Authentication failed for"], LOGIN),
    (&["could not read Username"], LOGIN),
    (&["Permission denied (publickey)"], SSH_KEY),
    // GitHub 上沒有這條分支：同一句裡也會說「沒有新改動」，不是那個原因。剛推完偶爾查不到，照舊再試。
    // 主分支不見時也有下一列那幾個字，差在結尾，所以排前面。
    (&["Base ref must be a branch"], NO_MAIN),
    // 抓主分支時 git 印的。抓工作分支不見也是這句，但 `mod.rs` 的 `fetch_branch` 自己接掉了，走不到這張表。
    (&["couldn't find remote ref"], NO_MAIN),
    (&["Head sha can't be blank"], NO_BRANCH),
    (
        &["No commits between"],
        Kind::Refused("這條分支沒有比主分支多的改動，沒有東西可以開 PR"),
    ),
    (
        &["merges are not allowed"],
        Kind::Refused("這個專案不准用「壓成一個提交」的方式合併"),
    ),
    (&["GH001"], Kind::Refused("有檔案超過 GitHub 准的大小")),
    (
        &["without `workflow` scope"],
        Kind::Refused(
            "這台機器的登入沒有改檢查設定（.github/workflows）的權限，在終端機跑 gh auth refresh -s workflow",
        ),
    ),
    (&["Permission to", "denied to"], NO_ACCESS),
    (&["Resource not accessible by"], NO_ACCESS),
    (&["Write access to repository not granted"], NO_ACCESS),
    (
        &["does not have the correct permissions to execute"],
        NO_ACCESS,
    ),
    (&["GH006"], Kind::Refused("這個分支受保護，不准直接推")),
    (&["GH013"], Kind::Refused("違反專案在 GitHub 上設的規則")),
    (&["GH007"], Kind::Refused("提交裡有你設成不公開的 email")),
    (&["Repository not found"], NOT_FOUND),
    (&["Could not resolve to a Repository"], NOT_FOUND),
];

/// 這句錯是哪一種（不分大小寫）。
pub fn sort(said: &str) -> Kind {
    let said = said.to_lowercase();
    let has = |word: &&str| said.contains(&word.to_lowercase());
    if SOON.iter().any(has) {
        return Kind::Soon("確定網路與權限沒問題再按重試");
    }
    let hit = TABLE.iter().find(|(words, _)| words.iter().all(has));
    hit.map_or(Kind::Unknown, |(_, kind)| *kind)
}
