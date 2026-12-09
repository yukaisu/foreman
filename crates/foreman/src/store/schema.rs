//! 資料檔的結構與改版。
//!
//! 規矩（各有測試守，見 `tests/store_migrations.rs`）：
//! - 改版檔編號從 001 起連續，資料夾裡的檔與下面的清單一致。
//! - 已經合併的改版檔不改，要改結構就加下一號。
//! - 每一版留一份樣本資料（`tests/fixtures/db/vNNN.sql`），升到最新要讀得回來。
//! - 改結構和補舊資料分兩號。只寫升上去的方向：升級是整筆交易，失敗就停在原本的版本；
//!   升得上去但結構不對時，退法是換回上一版程式、資料檔刪掉重建（第 6 關之前裡面只有假工作）。

use super::StoreError;
use rusqlite::Connection;
use rusqlite_migration::{M, Migrations};

/// 改版檔清單，照編號排。加一號：在 migrations/ 放 NNN_名字.sql，這裡加一列。
pub const MIGRATIONS: &[(&str, &str)] = &[
    ("001_init", include_str!("../../migrations/001_init.sql")),
    (
        "002_history_effects",
        include_str!("../../migrations/002_history_effects.sql"),
    ),
    ("003_place", include_str!("../../migrations/003_place.sql")),
    (
        "004_place_fill",
        include_str!("../../migrations/004_place_fill.sql"),
    ),
    ("005_runs", include_str!("../../migrations/005_runs.sql")),
    (
        "006_runs_fill",
        include_str!("../../migrations/006_runs_fill.sql"),
    ),
    (
        "007_drop_merge_stream",
        include_str!("../../migrations/007_drop_merge_stream.sql"),
    ),
];

/// 資料檔現在第幾版（SQLite 的 user_version；空檔是 0）。
pub fn version(conn: &Connection) -> Result<i64, StoreError> {
    Ok(conn.pragma_query_value(None, "user_version", |row| row.get(0))?)
}

/// 清單有幾號。
pub fn latest(steps: &[(&str, &str)]) -> i64 {
    i64::try_from(steps.len()).unwrap_or(i64::MAX)
}

/// 檔比 `steps` 新就回 `TooNew`。只讀，不動檔。
pub fn refuse_newer(conn: &Connection, steps: &[(&str, &str)]) -> Result<(), StoreError> {
    let (file, program) = (version(conn)?, latest(steps));
    if file > program {
        return Err(StoreError::TooNew { file, program });
    }
    Ok(())
}

/// 把資料檔升到 `steps` 的最後一號。檔比 `steps` 新就回 `TooNew`、不動它。
///
/// 升級時外鍵是關的：SQLite 要改欄位的檢查條件或算出來的欄位只能整張表重建，外鍵開著時刪舊表會失敗；
/// 在改版檔裡面關沒有用（交易裡改這個設定不生效），所以在這裡關、不管成敗都再開。
/// 每一號帶外鍵檢查，補回「升完沒有指不到的列」。還沒跑的幾號在同一筆交易裡跑，哪一號失敗就整筆退回。
pub fn migrate(conn: &mut Connection, steps: &[(&str, &str)]) -> Result<(), StoreError> {
    refuse_newer(conn, steps)?;
    conn.pragma_update(None, "foreign_keys", "OFF")?;
    let migrations = Migrations::new(
        steps
            .iter()
            .map(|(_, sql)| M::up(sql).foreign_key_check())
            .collect(),
    );
    let result = migrations
        .to_latest(conn)
        .map_err(|e| StoreError::Db(e.to_string()));
    let on = conn.pragma_update(None, "foreign_keys", "ON");
    result?;
    on?;
    Ok(())
}
