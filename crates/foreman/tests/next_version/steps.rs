//! 測試用的「下一版」比正式版多出來的改版檔，只寫這一份：「下一版」執行檔（`next.rs`）與
//! 換新版的測試（`swap_kill.rs`）都用 `#[path]` 引進來，不各抄一份。
//!
//! 三種模式（環境變數 `FOREMAN_NEXT`）：
//! - 沒設或 `table`：接第 10 號，建一張空表——演「帶資料檔改版的新版」。
//! - `broken`：第 10 號之後再接第 11 號，一句會失敗的 SQL——演「改版檔寫壞」。接成第 11 號是因為
//!   改版只跑資料檔還沒跑過的號：壞的放第 10 號，資料檔已經升到第 10 版時就不會跑，試跑反而過。
//! - `drops`：第 11 號把編號最大的那件工作連指到它的列刪掉——演「改版把工作弄丟」。
//!   這裡用的資料檔沒有換過日子（那是唯一會讓編號小的等編號大的），編號最大的那件沒人等，也不會有子工作（子工作編號比父工作大），外鍵檢查過得了。
#![allow(dead_code)]

use foreman::store::schema::MIGRATIONS;

type Steps = &'static [(&'static str, &'static str)];

const PROBE: (&str, &str) = (
    "010_next_probe",
    "CREATE TABLE next_probe (id INTEGER PRIMARY KEY);",
);
const BROKEN: (&str, &str) = ("011_next_broken", "INSERT INTO no_such_table VALUES (1);");
const DROPS: (&str, &str) = (
    "011_next_drops",
    "DELETE FROM history WHERE job_id = (SELECT max(id) FROM jobs);
     DELETE FROM effects WHERE job_id = (SELECT max(id) FROM jobs);
     DELETE FROM questions WHERE job_id = (SELECT max(id) FROM jobs);
     DELETE FROM runs WHERE job_id = (SELECT max(id) FROM jobs);
     DELETE FROM job_waits WHERE job_id = (SELECT max(id) FROM jobs);
     DELETE FROM jobs WHERE id = (SELECT max(id) FROM jobs);",
);

/// 照模式名回改版檔清單；不認得的名字回錯。
pub fn steps_for(mode: Option<&str>) -> Result<Steps, String> {
    let extra: &[(&str, &str)] = match mode.unwrap_or("table") {
        "table" => &[PROBE],
        "broken" => &[PROBE, BROKEN],
        "drops" => &[PROBE, DROPS],
        other => {
            return Err(format!(
                "FOREMAN_NEXT 不認得：{other}（只收 table、broken、drops）"
            ));
        }
    };
    let list: Vec<(&'static str, &'static str)> =
        MIGRATIONS.iter().chain(extra.iter()).copied().collect();
    // 一支行程只換幾次，留著不收回沒關係。
    Ok(Box::leak(list.into_boxed_slice()))
}

/// 「下一版」懂到第幾版（`table` 模式）。
pub fn next_version() -> i64 {
    i64::try_from(MIGRATIONS.len()).unwrap_or(i64::MAX) + 1
}
