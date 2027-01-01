//! 登記的專案查過跑不跑得起來沒有：查到什麼（`Found`）、記進 `projects` 那一列（`write`）、
//! 還沒查過就不開會碰程式碼的工作（`not_ready`）。查的程式在 `engine/program/probe.rs`，
//! 做成一件普通的工作（`tables/project-check.toml`），結果跟那一格的「過」同一筆寫進來。
//!
//! 擋的地方有兩處，都叫 `not_ready`：開工作時（`writer.rs` 的 `insert_job_in`），與組開資料夾那格的派工單時
//! （`worker/watch.rs`：先開工作後登記、上層工作開的子工作、升級前就排著的、退回重開資料夾的，都不經過第一處）。

use super::writer::pick_text;
use super::{JobId, Millis, Project, StoreError};
use crate::cmd_job::shell_word;
use foreman_core::snapshot;
use foreman_core::table::{Body, OPEN_WORKSPACE, Table};
use rusqlite::{Connection, OptionalExtension, Transaction, params};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

/// 查專案那張步驟表的表名與動作名。
pub const PROBE_TABLE: &str = "project-check";
pub const PROBE_PROJECT: &str = "probe-project";

/// 查一次查到的。`missing` 是空的就是可以開工作，不另外存一個「過不過」。
/// 存成 `projects.check_found` 的 JSON：欄位只加不改，新的給預設值。
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Found {
    /// 缺什麼、怎麼補，一樣一項。
    pub missing: Vec<String>,
    /// 前面沒過、所以沒查到的。
    pub unchecked: Vec<String>,
    /// 真的工作跑檢查那格最久要幾分鐘（無條件進位）；沒跑完是空的。
    pub took_min: Option<u64>,
    /// 全部跑一次時共幾個測試、跳過哪幾個。
    pub total: u32,
    pub skipped: Vec<String>,
}

/// 查專案那格交回的：用的是哪一份登記、查到什麼。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProbeSaid {
    pub project: Project,
    pub found: Found,
}

/// 記在專案上的結果。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CheckState {
    /// 還沒查，或查過之後登記改了。
    Unknown,
    Passed {
        at: Millis,
        found: Found,
    },
    Failed {
        at: Millis,
        found: Found,
    },
}

/// 一個專案查得怎樣：記著的結果，與最近一件查專案的工作。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProjectCheck {
    pub state: CheckState,
    /// 登記了檢查腳本沒有：沒有的查了也不會過，叫人去查沒有用。
    pub has_checks: bool,
    pub last: Option<LastProbe>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LastProbe {
    pub job: JobId,
    pub now: ProbeNow,
}

/// 那件查專案的工作現在怎樣（只看到「查」那格為止）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ProbeNow {
    /// 還沒走過查的那格。
    Running,
    /// 沒查成，停著等你（專案的狀態不動）。
    Stopped,
    Ended,
}

/// 讀一個專案查得怎樣；沒登記回 `None`。寫入的交易與唯讀的連線共用。
pub fn read(conn: &Connection, name: &str) -> Result<Option<ProjectCheck>, StoreError> {
    type Row = (Option<String>, Option<String>, Option<Millis>, bool);
    let sql = "SELECT check_state, check_found, check_at, checks IS NOT NULL FROM projects WHERE name = ?1";
    let row: Option<Row> = conn
        .query_row(sql, [name], |r| {
            Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?))
        })
        .optional()?;
    let Some((state, found, at, has_checks)) = row else {
        return Ok(None);
    };
    let at = at.unwrap_or_default();
    let found: Found = match found {
        Some(text) => serde_json::from_str(&text)
            .map_err(|e| StoreError::Db(format!("專案 {name} 查過的結果讀不懂：{e}")))?,
        None => Found::default(),
    };
    let state = match state.as_deref() {
        Some("passed") => CheckState::Passed { at, found },
        Some(_) => CheckState::Failed { at, found },
        None => CheckState::Unknown,
    };
    Ok(Some(ProjectCheck {
        state,
        has_checks,
        last: last_probe(conn, name)?,
    }))
}

/// 這個專案最近一件查專案的工作。資料檔沒存表名，從新到舊看凍結的那份（同一份內容只讀一次）。
fn last_probe(conn: &Connection, name: &str) -> Result<Option<LastProbe>, StoreError> {
    let mut stmt = conn.prepare(
        "SELECT id, fingerprint, status, step FROM jobs WHERE project = ?1 ORDER BY id DESC",
    )?;
    let mut rows = stmt.query([name])?;
    // 指紋 → 查專案那格是第幾格；不是查專案的表是空的。
    let mut known: BTreeMap<String, Option<usize>> = BTreeMap::new();
    while let Some(r) = rows.next()? {
        let (job, print): (JobId, String) = (r.get(0)?, r.get(1)?);
        let probe_step = match known.get(&print) {
            Some(at) => *at,
            None => {
                let sql = "SELECT body FROM snapshots WHERE fingerprint = ?1";
                let body: Vec<u8> = conn.query_row(sql, [&print], |r| r.get(0))?;
                // 讀不回來的不是它：別件壞掉的工作不該讓登記的專案也讀不出來。
                let at = (snapshot::thaw(&print, &body).ok())
                    .filter(|f| f.table.name == PROBE_TABLE)
                    .and_then(|f| step_of(&f.table, PROBE_PROJECT));
                known.insert(print, at);
                at
            }
        };
        let Some(probe_step) = probe_step else {
            continue;
        };
        let (status, step): (Option<String>, Option<i64>) = (r.get(2)?, r.get(3)?);
        // 過了查的那格，結果就記好了：只剩收尾時（在跑或收不掉停著）不算在查，補好就能再查一次。
        // 拿掉 tests/project_check.rs 從指令走一遍那支會紅。
        let past = step.is_some_and(|s| usize::try_from(s).is_ok_and(|s| s > probe_step));
        let now = match status.as_deref() {
            Some("done" | "cancelled") => ProbeNow::Ended,
            _ if past => ProbeNow::Ended,
            Some("running") => ProbeNow::Running,
            _ => ProbeNow::Stopped,
        };
        return Ok(Some(LastProbe { job, now }));
    }
    Ok(None)
}

/// 表裡第一個做這個動作的是第幾格（從 0 算）。
fn step_of(table: &Table, want: &str) -> Option<usize> {
    (table.steps.iter())
        .position(|s| matches!(&s.body, Body::Program { action, .. } if action == want))
}

/// 這張表會不會碰專案的程式碼（查專案自己那張不算）。
pub fn opens_workspace(table: &Table) -> bool {
    step_of(table, OPEN_WORKSPACE).is_some() && table.name != PROBE_TABLE
}

/// 這張表開的工作現在能不能碰這個專案的程式碼：不能就回為什麼、怎麼辦。
/// 只管會開資料夾的表；查專案自己那張不擋（不然永遠查不了），照表名認：別張表裡放了查專案那格也照擋，那一格查了沒過照樣往下走。
/// 查過、正在重查的照舊能開。怎麼辦那半句由 `next_steps` 接（指令那側要帶 `--db`）。
pub fn not_ready(name: &str, check: &ProjectCheck, table: &Table) -> Option<String> {
    if !opens_workspace(table) {
        return None;
    }
    let running = (check.last.as_ref()).filter(|l| l.now == ProbeNow::Running);
    Some(match (&check.state, running) {
        (CheckState::Passed { .. }, _) => return None,
        (_, Some(l)) => format!(
            "專案 {name} 正在檢查能否執行（工作 {}），完成後才能建立工作",
            l.job
        ),
        (CheckState::Failed { .. }, None) => format!("專案 {name} 未通過檢查，目前無法建立工作"),
        (CheckState::Unknown, None) if !check.has_checks => {
            format!(
                "專案 {name} 尚未登記檢查腳本，無法建立修改程式的工作（仍可建立討論、量測等工作）"
            )
        }
        (CheckState::Unknown, None) => format!("專案 {name} 尚未檢查能否執行"),
    })
}

/// 接在 `not_ready` 後面：要下哪兩行。`cmd` 把 `list 名字` 變成整行指令。
pub fn next_steps(name: &str, cmd: impl Fn(&str) -> String) -> String {
    let name = shell_word(name);
    format!(
        "看查得怎樣、缺什麼：{}；還沒查過、或補好了要重查：{}",
        cmd(&format!("list {name}")),
        cmd(&format!("check {name}"))
    )
}

/// 記下查到的。登記的內容跟查的時候用的那一份不一樣（查到一半改了登記）就不記：那是查舊的那份得到的。
/// 拿掉比對 tests/project_check.rs「查到一半改登記」會紅。
pub(super) fn write(tx: &Transaction, now: Millis, said: &ProbeSaid) -> Result<(), StoreError> {
    let (p, found) = (&said.project, &said.found);
    let state = if found.missing.is_empty() {
        "passed"
    } else {
        "failed"
    };
    let text = serde_json::to_string(found).map_err(|e| StoreError::Db(e.to_string()))?;
    tx.execute(
        "UPDATE projects SET check_state = ?1, check_found = ?2, check_at = ?3 \
         WHERE name = ?4 AND path = ?5 AND remote IS ?6 AND branch = ?7 AND checks IS ?8 AND pick IS ?9",
        params![
            state,
            text,
            now,
            p.name,
            p.path,
            p.remote,
            p.branch,
            p.checks,
            pick_text(p)?
        ],
    )?;
    Ok(())
}
