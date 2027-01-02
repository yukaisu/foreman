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
use std::sync::{PoisonError, RwLock};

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
    (
        "008_children",
        include_str!("../../migrations/008_children.sql"),
    ),
    (
        "009_worker_proc",
        include_str!("../../migrations/009_worker_proc.sql"),
    ),
    (
        "010_tables",
        include_str!("../../migrations/010_tables.sql"),
    ),
    (
        "011_switches",
        include_str!("../../migrations/011_switches.sql"),
    ),
    (
        "012_upgrades",
        include_str!("../../migrations/012_upgrades.sql"),
    ),
    (
        "013_upgrade_pick",
        include_str!("../../migrations/013_upgrade_pick.sql"),
    ),
    (
        "014_upgrade_again",
        include_str!("../../migrations/014_upgrade_again.sql"),
    ),
    (
        "015_stage_four",
        include_str!("../../migrations/015_stage_four.sql"),
    ),
    ("016_words", include_str!("../../migrations/016_words.sql")),
    (
        "017_check_head",
        include_str!("../../migrations/017_check_head.sql"),
    ),
    (
        "018_tidies",
        include_str!("../../migrations/018_tidies.sql"),
    ),
    (
        "019_retry_notes",
        include_str!("../../migrations/019_retry_notes.sql"),
    ),
    (
        "020_chat_seq",
        include_str!("../../migrations/020_chat_seq.sql"),
    ),
    (
        "021_denials",
        include_str!("../../migrations/021_denials.sql"),
    ),
    (
        "022_run_model",
        include_str!("../../migrations/022_run_model.sql"),
    ),
    (
        "023_pr_others",
        include_str!("../../migrations/023_pr_others.sql"),
    ),
    (
        "024_leftovers",
        include_str!("../../migrations/024_leftovers.sql"),
    ),
    (
        "025_project_check",
        include_str!("../../migrations/025_project_check.sql"),
    ),
    (
        "026_project_ui",
        include_str!("../../migrations/026_project_ui.sql"),
    ),
    (
        "027_leftovers_open",
        include_str!("../../migrations/027_leftovers_open.sql"),
    ),
    (
        "028_leftovers_later",
        include_str!("../../migrations/028_leftovers_later.sql"),
    ),
    (
        "029_leftovers_blocks",
        include_str!("../../migrations/029_leftovers_blocks.sql"),
    ),
    (
        "030_through",
        include_str!("../../migrations/030_through.sql"),
    ),
    (
        "031_pr_latest",
        include_str!("../../migrations/031_pr_latest.sql"),
    ),
    (
        "032_pr_local_only",
        include_str!("../../migrations/032_pr_local_only.sql"),
    ),
    (
        "033_chat_settled",
        include_str!("../../migrations/033_chat_settled.sql"),
    ),
    ("034_shots", include_str!("../../migrations/034_shots.sql")),
    (
        "035_project_lessons",
        include_str!("../../migrations/035_project_lessons.sql"),
    ),
    (
        "036_pr_title_and_issue",
        include_str!("../../migrations/036_pr_title_and_issue.sql"),
    ),
    (
        "037_agreed",
        include_str!("../../migrations/037_agreed.sql"),
    ),
    (
        "038_digest",
        include_str!("../../migrations/038_digest.sql"),
    ),
    (
        "039_upgrade_picked_by",
        include_str!("../../migrations/039_upgrade_picked_by.sql"),
    ),
    (
        "040_project_keep_running",
        include_str!("../../migrations/040_project_keep_running.sql"),
    ),
    (
        "041_helpers",
        include_str!("../../migrations/041_helpers.sql"),
    ),
    (
        "042_project_only_you",
        include_str!("../../migrations/042_project_only_you.sql"),
    ),
    (
        "043_pr_only_you",
        include_str!("../../migrations/043_pr_only_you.sql"),
    ),
    (
        "044_plan_looks",
        include_str!("../../migrations/044_plan_looks.sql"),
    ),
    (
        "045_parent_any",
        include_str!("../../migrations/045_parent_any.sql"),
    ),
    (
        "046_work_type",
        include_str!("../../migrations/046_work_type.sql"),
    ),
    (
        "047_work_panel",
        include_str!("../../migrations/047_work_panel.sql"),
    ),
    (
        "048_job_codes",
        include_str!("../../migrations/048_job_codes.sql"),
    ),
    (
        "049_chores",
        include_str!("../../migrations/049_chores.sql"),
    ),
    (
        "050_job_talks",
        include_str!("../../migrations/050_job_talks.sql"),
    ),
    (
        "051_conclusion_seen",
        include_str!("../../migrations/051_conclusion_seen.sql"),
    ),
    (
        "052_said_sorted",
        include_str!("../../migrations/052_said_sorted.sql"),
    ),
    (
        "053_chat_must_sort",
        include_str!("../../migrations/053_chat_must_sort.sql"),
    ),
    (
        "054_mainlines",
        include_str!("../../migrations/054_mainlines.sql"),
    ),
    (
        "055_mainline_settled",
        include_str!("../../migrations/055_mainline_settled.sql"),
    ),
    (
        "056_checks_left",
        include_str!("../../migrations/056_checks_left.sql"),
    ),
    (
        "057_checkups",
        include_str!("../../migrations/057_checkups.sql"),
    ),
    (
        "058_code_loans",
        include_str!("../../migrations/058_code_loans.sql"),
    ),
    (
        "059_output_files",
        include_str!("../../migrations/059_output_files.sql"),
    ),
    (
        "060_project_outputs",
        include_str!("../../migrations/060_project_outputs.sql"),
    ),
    (
        "061_subprojects",
        include_str!("../../migrations/061_subprojects.sql"),
    ),
    (
        "062_tidy_keep",
        include_str!("../../migrations/062_tidy_keep.sql"),
    ),
    (
        "063_checkup_retry",
        include_str!("../../migrations/063_checkup_retry.sql"),
    ),
    (
        "064_outputs_was",
        include_str!("../../migrations/064_outputs_was.sql"),
    ),
    (
        "065_checkup_actions",
        include_str!("../../migrations/065_checkup_actions.sql"),
    ),
    (
        "066_spoken",
        include_str!("../../migrations/066_spoken.sql"),
    ),
    (
        "067_project_merge_behind",
        include_str!("../../migrations/067_project_merge_behind.sql"),
    ),
    (
        "068_stall_checks",
        include_str!("../../migrations/068_stall_checks.sql"),
    ),
    (
        "069_settled_wait",
        include_str!("../../migrations/069_settled_wait.sql"),
    ),
    (
        "070_priority",
        include_str!("../../migrations/070_priority.sql"),
    ),
    ("071_dues", include_str!("../../migrations/071_dues.sql")),
    (
        "072_results_seen",
        include_str!("../../migrations/072_results_seen.sql"),
    ),
    (
        "073_results_start_fill",
        include_str!("../../migrations/073_results_start_fill.sql"),
    ),
    (
        "074_prevent",
        include_str!("../../migrations/074_prevent.sql"),
    ),
    (
        "075_question_held",
        include_str!("../../migrations/075_question_held.sql"),
    ),
    (
        "076_stall_detail",
        include_str!("../../migrations/076_stall_detail.sql"),
    ),
    (
        "077_stall_act",
        include_str!("../../migrations/077_stall_act.sql"),
    ),
    ("078_notes", include_str!("../../migrations/078_notes.sql")),
    (
        "079_question_repick",
        include_str!("../../migrations/079_question_repick.sql"),
    ),
    (
        "080_stall_misses",
        include_str!("../../migrations/080_stall_misses.sql"),
    ),
    (
        "081_settled_board",
        include_str!("../../migrations/081_settled_board.sql"),
    ),
    (
        "082_digest_gather",
        include_str!("../../migrations/082_digest_gather.sql"),
    ),
    (
        "083_question_auto",
        include_str!("../../migrations/083_question_auto.sql"),
    ),
    (
        "084_own_merge",
        include_str!("../../migrations/084_own_merge.sql"),
    ),
    (
        "085_own_off_backfill",
        include_str!("../../migrations/085_own_off_backfill.sql"),
    ),
];

/// 資料檔現在第幾版（SQLite 的 user_version；空檔是 0）。
pub fn version(conn: &Connection) -> Result<i64, StoreError> {
    Ok(conn.pragma_query_value(None, "user_version", |row| row.get(0))?)
}

/// 現在用的改版檔清單。`RwLock` 而不是只能設一次的格子：換新版的測試行程自己也讀資料檔，
/// 帶改版的那次換版之後要跟著換清單再重開 `Reader`。
static STEPS: RwLock<&'static [(&'static str, &'static str)]> = RwLock::new(MIGRATIONS);

/// 這支程式現在用的改版檔清單；沒人換過就是 `MIGRATIONS`。寫入、讀、指令通道的版本號都照這份。
pub fn steps() -> &'static [(&'static str, &'static str)] {
    // 別的執行緒拿著寫鎖時 panic 了，清單本身還是完整的一份（換清單只是換一個指標），照樣用。
    *STEPS.read().unwrap_or_else(PoisonError::into_inner)
}

/// 換掉這支程式用的改版檔清單。只給測試用的「下一版」執行檔（tests/next_version）與測試行程叫：
/// 正式執行檔叫了它，真的資料檔會被升到別人不認得的版本、正式版再也開不了。
/// `tests/schema_steps_one_caller.rs` 掃 `src/`，這個名字只准出現在這裡的定義。
pub fn set_steps(list: &'static [(&'static str, &'static str)]) {
    *STEPS.write().unwrap_or_else(PoisonError::into_inner) = list;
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

/// 不是 foreman 的資料檔（例如路徑打錯，指到別支程式的 SQLite 檔）：
/// - 結構版本是 0 卻已經有東西：foreman 第 1 號升級跟設結構版本在同一筆交易，自己的檔不會停在 0 又有表；
/// - 結構版本不是 0，卻缺第 1 版就有的 `jobs`、`snapshots` 兩張表。
///
/// 空檔不算（那是還沒建好的檔，建成 foreman 的無害）。寫入那一支在改檔之前、讀的那一支在讀之前都問這個。
/// 刻意不處理：別支程式剛好有這兩張同名的表、又設了結構版本（要刻意造才碰得到）。
pub fn foreign(conn: &Connection) -> Result<bool, StoreError> {
    // 三個數字用一句查詢一起讀：分開讀的話，寫入那一支剛好在中間把第一次升級寫完，
    // 會讀到「自家表 0 張、版本已經是最新」，把剛建好的檔誤認成別人的。
    let (objects, ours, version): (i64, i64, i64) = conn.query_row(
        "SELECT (SELECT count(*) FROM sqlite_master), \
         (SELECT count(*) FROM sqlite_master WHERE type = 'table' AND name IN ('jobs', 'snapshots')), \
         (SELECT user_version FROM pragma_user_version())",
        [],
        |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
    )?;
    Ok(match version {
        0 => objects > 0,
        _ => ours < 2,
    })
}

/// `foreign` 成立時回的錯。
pub fn foreign_error(path: &std::path::Path) -> StoreError {
    StoreError::Db(format!(
        "{} 不是 foreman 的資料檔，沒動它；檢查路徑有沒有打錯",
        path.display()
    ))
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
