//! 等到條件的工作現在能不能由程式自己開始：兩個開關、7 天用量有沒有超過每天進度、一份讀數最多放一件。
//! 是 `apply.rs` 的子模組；讀用量的是 `pace_watch.rs`，這裡只存、只判。
//!
//! 刻意這樣，改之前先讀：
//! - 會問的只有兩處，都跟開始同一筆交易：`waits.rs` 的 `arrive`、`apply.rs` 裡巡查送的 `Event::Start`。
//! - 不問的：使用者按的（〔開始〕〔照樣開始〕〔不再等待〕〔重試〕）、開工作時條件已經成立當場開始的、統籌工作的 AI 新開的、
//!   剩下的事自動開的小修（沒有條件要等的）。它們照原有的 5 小時、7 天上限走。之後加會自己開始的入口，先想它是不是在等條件。
//! - 讀不到用量就不開始：當成可以的話，會在最不該開的時候一直開。
//! - 一份讀數放一件：放了就記下那份讀數的時間，要等到更新的一份才放下一件。一起追上時全開，用量又會衝過頭。
//!   記在另一列（`TURN`）、不跟讀數放一起：重開、讀失敗、換帳號都不會讓同一份再放一件。
//! - 沒有任何一列讀數時放行：只有直接組引擎的測試會這樣。`foreman run` 一開場先寫一列「還沒讀到用量」，
//!   正式環境沒讀到一律擋；拿掉那一列 `tests/cli_run.rs` 會紅。
//!
//! 每條規則拿掉，`tests/store_pace.rs` 都有一列會紅。

use crate::store::{Millis, PaceWrite, StoreError};
use crate::worker::gate::NO_ACCOUNT;
use foreman_core::decide::Status;
use rusqlite::{Connection, OptionalExtension, Transaction, TransactionBehavior, params};

/// 條件到了自己開始；預設開。
pub const START_WHEN_MET: &str = "start_when_met";
/// 不管每天額度；預設關。
pub const IGNORE_PACE: &str = "ignore_pace";
/// 面板的〔工具自己合〕：標成自己的工具的專案，審過、檢查過就自己合；預設關。規則在 `grant.rs` 的 `own_covers`、`own_switch`。
pub const OWN_MERGE: &str = "own_merge";
/// 上次放出去一件時用的是哪一份讀數（時間在 `at`）。不是開關，借同一張表放。
const TURN: &str = "pace_turn";

/// 讀數超過這麼久就當讀不到。`cswap` 正常幾分鐘換一份；讀的那邊壞掉一陣子就會碰到。一小時沒有量過。
/// 什麼時候放寬：`cswap` 好好的、卻常常因為這個說讀不到（例如它改成更久才換一份）。
const STALE: Millis = 3_600_000;

/// 讀數的時間最多比現在晚多久還收：只為容許兩支程式取時間的先後差，沒有量過。
/// 什麼時候放寬：兩邊時鐘都對，卻常常說「用量的時間比現在還晚」。
const AHEAD: Millis = 5 * 60_000;

/// 這份讀數的時間晚到不能用的原因；能用是 `None`。讀的那支（`pace_watch.rs`）也問，印的才跟存的一致。
pub fn too_new(now: Millis, read_at: Millis) -> Option<&'static str> {
    (read_at > now.saturating_add(AHEAD)).then_some("用量的時間比現在還晚，先不用")
}

/// 不能自己開始的原因；代號就是網頁 `held_by`。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Held {
    Switch,
    Pace,
    PaceUnknown,
    /// 剛開始一件，等下一份讀數。
    Turn,
}

impl Held {
    pub fn code(self) -> &'static str {
        match self {
            Held::Switch => "switch",
            Held::Pace => "pace",
            Held::PaceUnknown => "pace_unknown",
            Held::Turn => "pace_turn",
        }
    }
}

/// 最後一次讀到的。`why` 有值是這次讀不到，`used` 那幾個留著上一次的。
#[derive(Debug, Clone, PartialEq)]
pub struct PaceRow {
    pub account: String,
    pub used: Option<f64>,
    /// 到現在該用幾 %；剛重算、還沒有是空的。
    pub expected: Option<f64>,
    pub read_at: Millis,
    pub why: Option<String>,
}

pub(in crate::store) fn reading(conn: &Connection) -> Result<Option<PaceRow>, StoreError> {
    let sql = "SELECT account, used, expected, read_at, why FROM account_pace \
         ORDER BY read_at DESC LIMIT 1";
    let row = conn
        .prepare_cached(sql)?
        .query_row([], |r| {
            Ok(PaceRow {
                account: r.get(0)?,
                used: r.get(1)?,
                expected: r.get(2)?,
                read_at: r.get(3)?,
                why: r.get(4)?,
            })
        })
        .optional()?;
    Ok(row)
}

/// 開關開著沒；沒按過照預設。
pub(in crate::store) fn switch_on(conn: &Connection, name: &str) -> Result<bool, StoreError> {
    let sql = "SELECT is_on FROM switches WHERE name = ?1";
    let on: Option<bool> = conn
        .prepare_cached(sql)?
        .query_row([name], |r| r.get(0))
        .optional()?;
    Ok(on.unwrap_or(name == START_WHEN_MET))
}

/// 現在能不能由程式自己開始一件。讀的那邊（巡查、網頁）與寫入那筆交易都問這一支。
pub(in crate::store) fn may_start(
    conn: &Connection,
    now: Millis,
) -> Result<Result<(), Held>, StoreError> {
    if !switch_on(conn, START_WHEN_MET)? {
        return Ok(Err(Held::Switch));
    }
    if switch_on(conn, IGNORE_PACE)? {
        return Ok(Ok(()));
    }
    let Some(p) = reading(conn)? else {
        return Ok(Ok(()));
    };
    let used = match p.used {
        Some(used) if p.why.is_none() && now.saturating_sub(p.read_at) <= STALE => used,
        _ => return Ok(Err(Held::PaceUnknown)),
    };
    if p.expected.is_some_and(|e| used > e) {
        return Ok(Err(Held::Pace));
    }
    let sql = "SELECT at FROM switches WHERE name = ?1";
    let turn: Option<Millis> = conn.query_row(sql, [TURN], |r| r.get(0)).optional()?;
    // 記的是未來的時間（`write` 還沒擋的時候記下的）當沒記過，不然要一直等到那個時間。
    if turn.is_some_and(|at| at <= now.saturating_add(AHEAD) && p.read_at <= at) {
        return Ok(Err(Held::Turn));
    }
    Ok(Ok(()))
}

/// 從 `was` 走到 `now` 有沒有真的開始做：叫了 AI 或程式，或開了子工作。
pub(super) fn begins(was: &Status, now: &Status) -> bool {
    match now {
        Status::Running { .. } => true,
        Status::WaitingChildren { .. } => !matches!(was, Status::WaitingChildren { .. }),
        _ => false,
    }
}

/// 放出去一件了：記下用的是哪一份讀數。跟開始同一筆交易。
pub(super) fn took(tx: &Transaction) -> Result<(), StoreError> {
    if switch_on(tx, IGNORE_PACE)? {
        return Ok(());
    }
    // 沒有讀數（只有測試）就沒有東西要記。
    let Some(p) = reading(tx)? else {
        return Ok(());
    };
    put_switch(tx, TURN, true, p.read_at)
}

pub(in crate::store) fn put_switch(
    conn: &Connection,
    name: &str,
    on: bool,
    at: Millis,
) -> Result<(), StoreError> {
    conn.execute(
        "INSERT INTO switches (name, is_on, at) VALUES (?1, ?2, ?3) \
         ON CONFLICT (name) DO UPDATE SET is_on = ?2, at = ?3",
        params![name, on, at],
    )?;
    Ok(())
}

/// 按開關、存讀數。回有沒有變（有變才叫網頁重拿）。
pub(in crate::store) fn write(
    conn: &mut Connection,
    now: Millis,
    w: &PaceWrite,
) -> Result<bool, StoreError> {
    let tx = conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
    // 未來的時間照收的話，`took` 會記住它，之後每一份都比它舊，就一直等不到下一份。
    let ahead = match w {
        PaceWrite::Read { read_at, .. } => too_new(now, *read_at),
        _ => None,
    };
    let missed = ahead.map(|why| PaceWrite::Missed {
        why: why.to_string(),
    });
    let changed = match missed.as_ref().unwrap_or(w) {
        PaceWrite::StartWhenMet(on) => flip(&tx, now, START_WHEN_MET, *on)?,
        PaceWrite::IgnorePace(on) => flip(&tx, now, IGNORE_PACE, *on)?,
        // 同一份快取讀十次也只算一次讀數：帳號與時間都一樣就不寫。
        PaceWrite::Read {
            account,
            used,
            expected,
            read_at,
        } => match reading(&tx)? {
            Some(p) if p.account == *account && p.read_at == *read_at && p.why.is_none() => false,
            _ => {
                tx.execute("DELETE FROM account_pace", [])?;
                tx.execute(
                    "INSERT INTO account_pace (account, used, expected, read_at) VALUES (?1, ?2, ?3, ?4)",
                    params![account, used, expected, read_at],
                )?;
                true
            }
        },
        // 只換原因，上一次的數字與時間留著。
        PaceWrite::Missed { why } => match reading(&tx)? {
            Some(p) if p.why.as_ref() == Some(why) => false,
            Some(_) => tx.execute("UPDATE account_pace SET why = ?1", [why])? > 0,
            None => {
                tx.execute(
                    "INSERT INTO account_pace (account, read_at, why) VALUES (?1, ?2, ?3)",
                    params![NO_ACCOUNT, now, why],
                )?;
                true
            }
        },
    };
    tx.commit()?;
    Ok(changed)
}

fn flip(tx: &Transaction, now: Millis, name: &str, on: bool) -> Result<bool, StoreError> {
    if switch_on(tx, name)? == on {
        return Ok(false);
    }
    put_switch(tx, name, on, now)?;
    Ok(true)
}
