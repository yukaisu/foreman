//! 讀資料檔：用只能讀的方式開，不掛鎖、不會被寫的那一支擋，也寫不進去。
//!
//! 讀工作時逐件讀到底：一件讀不出來（狀態轉不回、父工作兩欄不合、凍結的表讀不回）只標那一件，
//! 其他件照常；每件順便算好要不要你出手（`foreman_core::needs_you`），網頁與指令都拿這份。
//! 每件各讀回一次凍結的表、不快取：1,000 件同一份表量過不慢（`tests/store_read_each.rs` 的計時測試）。

use super::apply::{GONE_STEP, chore_home, chores, conclusion, grant, leftovers};
use super::checkup;
use super::codes::{code_of, label};
use super::probe::{PROBE_TABLE, ProjectCheck};
use super::said::{LineRow, TextRow};
use super::schema;
use super::snap::Snap;
use super::stall;
use super::wake;
use super::{
    AiNow, EffectRow, HistoryRow, ITEM_OUTCOMES, ItemRow, JobId, JobRow, Mark, Millis, OutputFile,
    PlacedFile, PlanStops, ProcId, Project, Read, Readable, ReportRow, RunRow, StoreError,
    TableMark, TableRow, TableVersion, Unreadable, UpgradeRow, VERDICTS, WebState, WhichPlan,
    WillStop, You,
};
use crate::web::files::encode;
use foreman_core::check_run;
use foreman_core::criteria::Judged;
use foreman_core::decide::{Job, Note, RecoverHow, Status, Why};
use foreman_core::needs_you::{OpenQuestion, Waiting, needs_you, waiting_start};
use foreman_core::place::Place;
use foreman_core::progress::progress;
use foreman_core::snapshot::{self, Frozen, Snapshot};
use foreman_core::start::Waited;
use foreman_core::table::Body;
use rusqlite::types::Type;
use rusqlite::{Connection, OpenFlags, OptionalExtension, Row, params};
use std::collections::BTreeMap;
use std::path::Path;

/// 某一次執行的檢查：共幾個、紅的、跳過的、不穩的。
pub type RunChecks = (i64, Vec<String>, Vec<String>, Vec<String>);

/// 按過開始、還在等開始的一件工作，給巡查判能不能開始。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StartCandidate {
    pub job: JobId,
    pub waits: Vec<Waited>,
    pub not_before: Option<Millis>,
}

pub struct Reader {
    pub(super) conn: Connection,
}

pub(super) const RUN_COLUMNS: &str = "job_id, run, step, entry, started_at, ended_at, result, reason, \
     returned, account, reported_by, worker, lease_until, beat_at, last_output_at, present, \
     present_changed_at, worker_pid, worker_started, retry, model";

const JOB_COLUMNS: &str = "id, version, project, title, fingerprint, state, not_before, \
     waiting_since, parent_job, parent_step, moved_from, created_at, updated_at, place, place_since, \
     started, stream, dropped_reason, merged_into, parent_run, parent_index, purpose, about, risk_why, \
     issue, depth, work_type, came_from, sub";

const UPGRADE_COLUMNS: &str =
    "job_id, table_name, to_version, preview, summary, at, again_of, skipped";

fn upgrade_row(r: &Row) -> rusqlite::Result<UpgradeRow> {
    let skipped = match r.get::<_, Option<String>>(7)? {
        Some(text) => serde_json::from_str(&text)
            .map_err(|e| rusqlite::Error::FromSqlConversionFailure(7, Type::Text, Box::new(e)))?,
        None => Vec::new(),
    };
    Ok(UpgradeRow {
        skipped,
        job: r.get(0)?,
        table: r.get(1)?,
        to: r.get(2)?,
        preview: r.get::<_, Option<i64>>(3)?.map(|p| p == 1),
        summary: r.get(4)?,
        at: r.get(5)?,
        again_of: r.get(6)?,
    })
}

fn report_row(r: &Row) -> rusqlite::Result<ReportRow> {
    Ok(ReportRow {
        id: r.get(0)?,
        job: r.get(1)?,
        title: r.get(2)?,
        gist: r.get(3)?,
        body: r.get(4)?,
        at: r.get(5)?,
        seen_at: r.get(6)?,
    })
}

/// 改版工作 `upgrade` 裡還有幾件拿不準、沒選做法的：結果還是列出、判拿不準、沒選、你沒留在舊版、那件還沒做完也沒取消。
/// 網頁改版報告面板的〔照這樣換〕（B62）能不能按、按下去收不收都呼叫這一句，不各寫一份。
pub fn undecided(conn: &Connection, upgrade: JobId) -> Result<i64, StoreError> {
    Ok(conn.query_row(
        &format!(
            "SELECT count(*) FROM upgrade_items i JOIN jobs j ON j.id = i.target \
             WHERE i.upgrade = ?1 AND i.outcome = ?2 AND i.verdict = ?3 AND i.picked IS NULL \
             AND i.kept_by_you = 0 AND {}",
            child_open("j.status")
        ),
        params![upgrade, ITEM_OUTCOMES[0], VERDICTS[3]],
        |r| r.get(0),
    )?)
}

/// 改版工作 `upgrade` 留下要再判一輪的舊工作（`again = 1`），只留還沒結束、還用列出時那份表（指紋等於 `from_fp`）的：
/// 做完的、被你手動換掉的不再等、不再判。補判的 wait 那格（等哪幾件）、list 那格（判哪幾件）與 apply 開不開補判
/// 共用這一句；apply 在同一筆交易裡呼叫，才看得到剛記的 `again = 1`。照工作編號排。
pub(super) fn again_targets(conn: &Connection, upgrade: JobId) -> Result<Vec<JobId>, StoreError> {
    let mut stmt = conn.prepare(&format!(
        "SELECT i.target FROM upgrade_items i JOIN jobs j ON j.id = i.target \
         WHERE i.upgrade = ?1 AND i.again = 1 AND j.fingerprint = i.from_fp AND {} \
         ORDER BY i.target",
        child_open("j.status")
    ))?;
    let rows = stmt
        .query_map([upgrade], |r| r.get(0))?
        .collect::<Result<Vec<JobId>, _>>()?;
    Ok(rows)
}

/// 同一張表、編號比 `upgrade` 大、還沒結束的改版工作（新改版在排）裡編號最小的；沒有是 `None`。
/// 補判不等、apply 不開補判都看它。
pub(super) fn newer_upgrade(
    conn: &Connection,
    upgrade: JobId,
) -> Result<Option<JobId>, StoreError> {
    Ok(conn
        .query_row(
            &format!(
                "SELECT n.job_id FROM upgrades u JOIN upgrades n ON n.table_name = u.table_name \
                 JOIN jobs j ON j.id = n.job_id \
                 WHERE u.job_id = ?1 AND n.job_id > ?1 AND {} ORDER BY n.job_id LIMIT 1",
                child_open("j.status")
            ),
            [upgrade],
            |r| r.get(0),
        )
        .optional()?)
}

/// 一件子工作「還沒結束」：狀態欄 `status` 不是做完、取消。狀態讀不出來（`status` 是 NULL）算沒結束。
/// `children`、`waiting_parents` 與 `apply.rs` 的 `walk` 都用這一句。
pub(super) fn child_open(status: &str) -> String {
    format!("coalesce({status}, '') NOT IN ('done', 'cancelled')")
}

/// 停在收尾：程式已經合併，只剩人跟 AI 談剩下的事。等它的別件工作與開它的大工作照樣往下走，不等談完。
/// `t` 是 `jobs` 在那句查詢裡的名字。
pub(super) fn wrapping(t: &str) -> String {
    format!(
        "({t}.status IS 'waiting_you' AND json_extract({t}.state, '$.status.why.kind') IS 'wrap_up')"
    )
}

/// 還要等它：沒結束，也不是停在收尾。改版工作要的「還沒結束」照用 `child_open`。
pub(super) fn child_busy(t: &str) -> String {
    let open = child_open(&format!("{t}.status"));
    format!("({open} AND NOT {})", wrapping(t))
}

/// 照步驟表清單一次開出來的子工作：有上一層，而且上一層不是停在開著的那一格（隨時加得了工作的那種）。這種不收〔做到好〕。
/// 底下還有沒結束的時候，上一層離不開開著的那一格，所以看它現在的狀態就分得出來；認不出來的算照清單開的。
/// 按下去收不收（`grant.rs`）與首頁畫不畫（`snap.rs` 的 `Side::listed`）都用這一句。
pub(super) fn listed_child(t: &str) -> String {
    format!(
        "({t}.parent_job IS NOT NULL AND NOT EXISTS (SELECT 1 FROM jobs above WHERE above.id = {t}.parent_job \
          AND above.status = 'waiting_children' AND json_extract(above.state, '$.status.open') IS 1))"
    )
}

/// 一件剩下的事還沒有結果：還沒處理，或變成的那件工作還在走（停在收尾的算走完）、放棄了（等於又沒人處理，要人登記）。
/// `l` 是剩下的事、`m` 是變成的那件。
fn live_sql() -> String {
    let busy = child_busy("m");
    format!("(l.state = 'open' OR (l.state = 'job' AND ({busy} OR m.place = 'dropped')))")
}

/// 變成的那件工作停著等人（按〔開始〕、〔合併〕、出錯了、問了一題還沒答），或放棄了。
fn stuck_sql() -> String {
    let wrap = wrapping("m");
    format!(
        "(l.state = 'job' AND (m.place = 'dropped' OR (m.status = 'waiting_you' AND NOT {wrap}) \
         OR (m.status = 'running' AND EXISTS (SELECT 1 FROM questions q \
         WHERE q.job_id = m.id AND q.run = m.run AND q.answer IS NULL))))"
    )
}

/// 交接重做時換掉的不算：在來源最近一次交的那份清單裡，或重做前就變成工作、你登記過的（新的那份多半不列它；又列了的話拿回來會有兩件，劃掉一件）。
pub(super) const LATEST: &str = "(l.state = 'job' OR l.actor IS NOT 'program' OR l.run IS (SELECT max(run) FROM leftover_lists x WHERE x.job_id = l.job_id))";

/// 等它的工作看它現在怎樣（給 `Waited::from_kind`）：停在收尾的算做完。
pub(super) fn waited_kind(t: &str) -> String {
    format!("CASE WHEN {} THEN 'done' ELSE {t}.status END", wrapping(t))
}

/// 一件拿來等的工作是什麼時候結束的：停在收尾那刻就算（之後談完變成做完，時間不變），沒停過的看做完、放棄那刻。
/// 還沒結束的算出來沒有意義，先用 `waited_kind` 擋。
pub(super) fn ended_at(t: &str) -> String {
    format!(
        "coalesce((SELECT max(h.at) FROM history h WHERE h.job_id = {t}.id AND h.kind = 'stopped' \
           AND json_extract(h.note, '$.why.kind') = 'wrap_up'), \
         (SELECT max(h.at) FROM history h WHERE h.job_id = {t}.id AND h.kind IN ('finished', 'cancelled')), \
         {t}.updated_at)"
    )
}

/// 真的有人在做：在本週、按過開始、還沒結束、不是停在收尾。題目列的「還在做的工作」與查 AI 說的「有人在做」同一句。
pub(super) fn busy_sql(t: &str) -> String {
    format!(
        "({t}.place = 'this_week' AND {t}.started = 1 AND {})",
        child_busy(t)
    )
}

/// 放著等、條件到了的一件（`Reader::waits_met`）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct MetWait {
    pub job: JobId,
    /// 條件什麼時候到的。
    pub at: Millis,
    pub noted: bool,
    pub gone: bool,
}

/// 一件在等子工作的大工作，加上那一次執行開的子工作數字（給巡查判斷要不要推它往下走）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WaitingParent {
    pub job: JobId,
    pub run: u64,
    pub place: Place,
    pub started: bool,
    /// 這一次執行開的子工作件數。
    pub total: u32,
    /// 其中還沒結束的（停在收尾的算結束了）。
    pub open: u32,
    /// 其中取消的。
    pub cancelled: u32,
}

/// `copy_to` 沒複製成：分三種，是因為下指令的人該做的事不同。
#[derive(Debug)]
pub enum CopyError {
    /// 原檔有問題（不在、開不了、不是 foreman 的檔、空檔、路徑不是 UTF-8）：重跑一樣，要改參數。
    Source(StoreError),
    /// 複製時讀到壞掉的內容：資料檔本身可能壞了。
    Damaged(StoreError),
    /// 其他：副本寫不出來或讀不回（磁碟滿、權限）、一時讀不到。等一下再跑可能就好。
    Copy(StoreError),
}

/// 試跑與備份要的原檔查一遍：在、開得了、是 foreman 的檔、不是空檔。給 `copy_to` 用，
/// 試跑與備份也在建自己的資料夾之前先叫一次，原檔有問題時旁邊不留東西。
pub fn check_source(src: &Path) -> Result<(), StoreError> {
    open_source(src).map(drop)
}

fn open_source(src: &Path) -> Result<Connection, StoreError> {
    // 副本放在原檔旁邊、路徑交給 SQLite 要是文字：原檔路徑不是 UTF-8 時副本一定寫不出來，重跑也一樣。
    if src.to_str().is_none() {
        return Err(StoreError::Io(format!(
            "資料檔路徑不是 UTF-8，放不了副本：{}",
            src.display()
        )));
    }
    if !src.exists() {
        return Err(StoreError::Io(format!("資料檔不在：{}", src.display())));
    }
    let conn = Connection::open_with_flags(src, OpenFlags::SQLITE_OPEN_READ_ONLY)?;
    if schema::foreign(&conn)? {
        return Err(schema::foreign_error(src));
    }
    // 空檔 `foreign` 放過（那是還沒建好的檔），但它沒有工作可以試。
    if schema::version(&conn)? == 0 {
        return Err(StoreError::Db(format!(
            "{} 是空的，還不是 foreman 的資料檔（先用 foreman job new 開一件工作）",
            src.display()
        )));
    }
    Ok(conn)
}

/// 把資料檔複製一份到 `dest`（給換新版前的試跑與備份）：唯讀開、不掛鎖，寫入的那一支開著也能跑。
/// `VACUUM INTO` 寫的是另一個新檔，原檔不動；副本是那一刻已經寫完的內容（寫入方還沒交的交易不在裡面）。
/// 回副本的（結構版本, 工作件數），兩個數字都從副本讀：數件數與複製包不進同一筆交易
/// （SQLite 不准在交易裡跑 `VACUUM INTO`），在原檔數的話控制程式剛好在中間開一件就對不上。
/// `dest` 要還不存在（`VACUUM INTO` 不蓋過已有的檔）。
pub fn copy_to(src: &Path, dest: &Path) -> Result<(i64, i64), CopyError> {
    // 路徑不是 UTF-8（SQLite 收的是文字）重跑也一樣，算原檔這邊的問題。
    let dest_text = dest.to_str().ok_or_else(|| {
        CopyError::Source(StoreError::Io(format!(
            "副本路徑不是 UTF-8：{}",
            dest.display()
        )))
    })?;
    let conn = open_source(src).map_err(CopyError::Source)?;
    conn.execute("VACUUM INTO ?1", [dest_text])
        .map_err(sorted)?;
    let copy = || -> Result<(i64, i64), StoreError> {
        let copy = Connection::open_with_flags(dest, OpenFlags::SQLITE_OPEN_READ_ONLY)?;
        let version = schema::version(&copy)?;
        let jobs: i64 = copy.query_row("SELECT count(*) FROM jobs", [], |r| r.get(0))?;
        Ok((version, jobs))
    };
    copy().map_err(CopyError::Copy)
}

/// 資料檔現在有幾件工作。結構不必是這支程式的最新版（備份舊結構的檔時也要數）。
pub fn count_jobs(db: &Path) -> Result<i64, CopyError> {
    let conn = open_source(db).map_err(CopyError::Source)?;
    conn.query_row("SELECT count(*) FROM jobs", [], |r| r.get(0))
        .map_err(sorted)
}

/// 一件工作的專案（`branches_of`）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct JobBranch {
    /// 專案的主分支；專案沒登記是 `None`。
    pub main: Option<String>,
    /// 專案有沒有遠端。
    pub remote: bool,
}

/// 副本裡每一件工作的專案主分支（備份還沒推的改動要用）。不走 `Reader::open`：備份舊結構的檔時它會拒絕。
pub fn branches_of(copy: &Path) -> Result<BTreeMap<JobId, JobBranch>, StoreError> {
    let conn = Connection::open_with_flags(copy, OpenFlags::SQLITE_OPEN_READ_ONLY)?;
    let mut rows = conn.prepare(
        "SELECT j.id, p.branch, p.remote IS NOT NULL FROM jobs j LEFT JOIN projects p ON p.name = j.project",
    )?;
    let rows = rows.query_map([], |r| {
        let (main, remote) = (r.get(1)?, r.get(2)?);
        Ok((r.get(0)?, JobBranch { main, remote }))
    })?;
    Ok(rows.collect::<Result<_, _>>()?)
}

/// 一件工作裡，放回還沒推的改動要看的（`jobs_for_put_back`）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PutBackJob {
    pub created_at: Millis,
    pub version: i64,
    /// 哪件大工作開的。
    pub parent: Option<JobId>,
    pub done: bool,
    pub cancelled: bool,
    /// 查專案的工作：沒有程式碼要放。
    pub probe: bool,
    /// 專案現在登記的；沒登記是 `None`。
    pub project: Option<PutBackProject>,
}

/// 專案登記的位置。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PutBackProject {
    pub path: String,
    pub remote: Option<String>,
    pub branch: String,
}

/// 每一件工作的 `PutBackJob`。不看結構版本，由叫的一方先弄成這一版的。
pub fn jobs_for_put_back(db: &Path) -> Result<BTreeMap<JobId, PutBackJob>, StoreError> {
    let conn = Connection::open_with_flags(db, OpenFlags::SQLITE_OPEN_READ_ONLY)?;
    let mut probes = std::collections::BTreeSet::new();
    let mut tables = conn.prepare("SELECT fingerprint, body FROM snapshots")?;
    let mut rows = tables.query([])?;
    while let Some(r) = rows.next()? {
        let (print, body): (String, Vec<u8>) = (r.get(0)?, r.get(1)?);
        // 讀不回來的當成一般工作：頂多多停下一次。
        if snapshot::thaw(&print, &body).is_ok_and(|f| f.table.name == PROBE_TABLE) {
            probes.insert(print);
        }
    }
    let mut jobs = conn.prepare(
        "SELECT j.id, j.created_at, j.version, j.parent_job, coalesce(j.status, ''), j.fingerprint, \
         p.path, p.remote, p.branch FROM jobs j LEFT JOIN projects p ON p.name = j.project",
    )?;
    let rows = jobs.query_map([], |r| {
        let status: String = r.get(4)?;
        let path: Option<String> = r.get(6)?;
        let project = match path {
            None => None,
            Some(path) => Some(PutBackProject {
                path,
                remote: r.get(7)?,
                branch: r.get(8)?,
            }),
        };
        let job = PutBackJob {
            created_at: r.get(1)?,
            version: r.get(2)?,
            parent: r.get(3)?,
            done: status == "done",
            cancelled: status == "cancelled",
            probe: probes.contains(&r.get::<_, String>(5)?),
            project,
        };
        Ok((r.get(0)?, job))
    })?;
    Ok(rows.collect::<Result<_, _>>()?)
}

/// 讀的時候 SQLite 說的錯是哪一種：內容壞了，還是別的。
fn sorted(e: rusqlite::Error) -> CopyError {
    use rusqlite::ErrorCode::{DatabaseCorrupt, NotADatabase};
    match e.sqlite_error_code() {
        Some(DatabaseCorrupt | NotADatabase) => CopyError::Damaged(e.into()),
        _ => CopyError::Copy(e.into()),
    }
}

/// 用 SQLite 自己的檢查把 `copy` 從頭到尾看一遍：沒壞回 `None`，壞了回它說的第一句。給副本用，大檔會看很久。
/// 看得出結構、索引壞掉與必填的欄位是空的；欄位值合不合 `CHECK` 看不出來（唯讀開時 SQLite 不查那個）。
/// 查不下去也分兩種：SQLite 說內容壞了是 `Damaged`，副本開不了是 `Copy`。讀到一半磁碟出錯也算壞了：
/// SQLite 把讀不到的頁當成檢查出來的一句、把 EIO 換成「壞了」。不另外分：副本就在資料檔旁邊、同一顆硬碟，
/// 讀不到多半是資料檔那顆有問題，叫人先不要關不會害人。
pub fn integrity(copy: &Path) -> Result<Option<String>, CopyError> {
    let conn =
        Connection::open_with_flags(copy, OpenFlags::SQLITE_OPEN_READ_ONLY).map_err(sorted)?;
    let said: String = conn
        .query_row("PRAGMA integrity_check(1)", [], |r| r.get(0))
        .map_err(sorted)?;
    Ok((said != "ok").then_some(said))
}

/// 檔頭的 `application_id`（測試環境的記號，見 `cmd_stage`）；讀不到（不在、不是 SQLite、路徑不是 UTF-8）回 `None`。
/// 只經 SQLite 讀，不自己開檔：Linux 上同一支程式關掉那個檔的任何一個把手，就把它對那個檔的鎖全部放掉，
/// 之後別的程式開關一次資料檔，控制程式讀檔就全回 disk I/O error（`tests/stage_mark.rs` 守）。
/// `immutable`：不拿鎖，也不在旁邊建 `-wal`、`-shm`（一般的唯讀開法會留下這兩個）。它不看 WAL 裡還沒搬的內容，
/// 沒關係：記號在開 WAL 之前就寫進主檔、之後不改。
pub fn mark(db: &Path) -> Option<i32> {
    let real = db.canonicalize().ok()?;
    // 路徑裡的空白、`?`、`#` 要編過，不然會被當成網址的參數。
    let path: Vec<String> = real.to_str()?.split('/').map(encode).collect();
    let uri = format!("file:{}?immutable=1", path.join("/"));
    let uri_flag = OpenFlags::SQLITE_OPEN_URI;
    let conn =
        Connection::open_with_flags(uri, OpenFlags::SQLITE_OPEN_READ_ONLY | uri_flag).ok()?;
    // 控制程式把寫入日誌搬回主檔時先寫第一頁、再把檔接長：那一瞬間檔頭寫的頁數比檔案實際的多，SQLite 會說檔案壞了。
    // 開這個開關它就不比頁數（只影響這條唯讀連線）。拿掉 tests/stage_mark.rs 檔比檔頭短那支會紅。
    conn.pragma_update(None, "writable_schema", true).ok()?;
    (conn.pragma_query_value(None, "application_id", |r| r.get(0))).ok()
}

/// 現在這份 `kind`（`plan`、`direction`…）的題目何時交給 AI；沒交過、查不到時間是 `None`。
/// 只看已經交回的那份，正在重寫的不算（那次用 `handed_times`）。
/// 不用 `runs.started_at`：那是輪到這一格的時間，等電腦、等額度時會早好幾分鐘。
pub(in crate::store) fn text_handed_at(
    conn: &Connection,
    job: JobId,
    kind: &str,
) -> Result<Option<Millis>, StoreError> {
    let sql = "SELECT min(done_at) FROM effects WHERE job_id = ?1 AND kind = 'run' \
        AND json_extract(effect, '$.run') = (SELECT max(run) FROM texts WHERE job_id = ?1 AND kind = ?2)";
    Ok(conn.query_row(sql, params![job, kind], |r| r.get(0))?)
}

impl Reader {
    pub(super) fn conn(&self) -> &Connection {
        &self.conn
    }

    /// 用只能讀的方式開。檔不在回 Io（不會建檔）；不是 foreman 的檔回 Db（`schema::foreign`）；
    /// 結構不是這支程式的最新版回 NotCurrent（讀的這一邊不升級）。
    pub fn open(path: &Path) -> Result<Reader, StoreError> {
        if !path.exists() {
            return Err(StoreError::Io(format!("資料檔不在：{}", path.display())));
        }
        let conn = Connection::open_with_flags(path, OpenFlags::SQLITE_OPEN_READ_ONLY)?;
        if schema::foreign(&conn)? {
            return Err(schema::foreign_error(path));
        }
        let (file, program) = (schema::version(&conn)?, schema::latest(schema::steps()));
        if file != program {
            return Err(StoreError::NotCurrent { file, program });
        }
        Ok(Reader { conn })
    }

    /// 閉包裡讀的全部看同一個快照：控制程式剛好在寫，也不會讀到一半新一半舊。
    /// 網頁資料只透過這裡讀：`Snap` 只在閉包裡拿得到，組資料的函式只收它。
    pub fn one_read<T>(
        &self,
        f: impl FnOnce(&Snap) -> Result<T, StoreError>,
    ) -> Result<T, StoreError> {
        let tx = self.conn.unchecked_transaction()?;
        let out = f(&Snap::new(self))?;
        tx.commit()?;
        Ok(out)
    }

    /// 每個訂閱帳號（`Snap::accounts`）：只要這一樣的從這裡拿。
    #[expect(
        clippy::redundant_closure_for_method_calls,
        reason = "`one_read` 要收得下任何一次讀取的快照，照建議寫 `Snap::accounts` 只認得其中一次，編不過"
    )]
    pub fn accounts(&self) -> Result<Vec<super::snap::AccountRow>, StoreError> {
        self.one_read(|s| s.accounts())
    }

    /// 網頁能顯示的整份文字：這幾件工作每種最後一份，照種類排。能不能給人看只在這一句的 `WHERE` 濾（沒查過黑話、
    /// 沒過的不給），先濾再取執行編號最大的；倒過來的話，不能看的新版會讓能看的舊版一起消失。
    pub fn texts_shown(&self, ids: &[JobId]) -> Result<BTreeMap<JobId, Vec<TextRow>>, StoreError> {
        let mut stmt = self
            .conn
            .prepare(&format!("{TEXTS_SHOWN} ORDER BY job_id, kind"))?;
        let mut out: BTreeMap<JobId, Vec<TextRow>> = BTreeMap::new();
        let mut rows = stmt.query([ids_json(ids)])?;
        while let Some(r) = rows.next()? {
            out.entry(r.get(0)?).or_default().push(TextRow {
                kind: r.get(1)?,
                run: r.get(2)?,
                body: r.get(3)?,
                sha: r.get(4)?,
                at: r.get(5)?,
            });
        }
        Ok(out)
    }

    /// 網頁能顯示的短句：這幾件工作每句最後一次交的。濾與取最後一次的先後同 `texts_shown`。
    pub fn lines_shown(&self, ids: &[JobId]) -> Result<BTreeMap<JobId, Vec<LineRow>>, StoreError> {
        let mut stmt = self.conn.prepare(
            "SELECT l.job_id, l.name, l.run, l.value, l.at, r.result FROM \
             (SELECT job_id, name, max(run) AS run, value, at FROM lines \
             WHERE job_id IN (SELECT value FROM json_each(?1)) \
             AND (words IS NULL OR words = 'passed') \
             GROUP BY job_id, name) l \
             LEFT JOIN runs r ON r.job_id = l.job_id AND r.run = l.run ORDER BY l.job_id, l.name",
        )?;
        let mut out: BTreeMap<JobId, Vec<LineRow>> = BTreeMap::new();
        let mut rows = stmt.query([ids_json(ids)])?;
        while let Some(r) = rows.next()? {
            out.entry(r.get(0)?).or_default().push(LineRow {
                name: r.get(1)?,
                run: r.get(2)?,
                value: r.get(3)?,
                at: r.get(4)?,
                result: r.get(5)?,
            });
        }
        Ok(out)
    }

    /// 一件工作；沒有這件回 `None`。讀不出來回 `Read::Unreadable`，外層的錯只有整個資料檔讀不了。
    pub fn job(&self, id: JobId) -> Result<Option<Read>, StoreError> {
        let sql = format!("SELECT {JOB_COLUMNS} FROM jobs WHERE id = ?1");
        let raw = self.conn.query_row(&sql, [id], raw_row).optional()?;
        raw.map(|raw| self.read_one(raw)).transpose()
    }

    /// 網頁的開關；還沒開過（沒有那一列）回預設（關著）。
    pub fn web_state(&self) -> Result<WebState, StoreError> {
        let row = self.conn.query_row(
            "SELECT buttons_open, seen_all_at FROM web_state WHERE id = 1",
            [],
            |r| {
                Ok(WebState {
                    buttons_open: r.get(0)?,
                    seen_all_at: r.get(1)?,
                })
            },
        );
        Ok(row.optional()?.unwrap_or_default())
    }

    /// 這個指紋的鑰匙現在有沒有效：存過、而且沒被作廢。
    pub fn key_valid(&self, sha: &str) -> Result<bool, StoreError> {
        Ok(self.conn.query_row(
            "SELECT EXISTS (SELECT 1 FROM pair_keys WHERE sha = ?1 AND revoked_at IS NULL)",
            [sha],
            |r| r.get(0),
        )?)
    }

    /// 全部的工作，照編號排。一件讀不出來不影響其他件：那件回 `Read::Unreadable`。
    /// 外層的錯只有整個資料檔讀不了。
    pub fn jobs(&self) -> Result<Vec<Read>, StoreError> {
        let sql = format!("SELECT {JOB_COLUMNS} FROM jobs ORDER BY id");
        let mut stmt = self.conn.prepare(&sql)?;
        let raws = stmt
            .query_map([], raw_row)?
            .collect::<Result<Vec<_>, _>>()?;
        raws.into_iter().map(|raw| self.read_one(raw)).collect()
    }

    /// 這件工作最近一次檢查（本機與 GitHub 取比較晚的那次）；沒跑過是 `None`。`job show` 與網頁同一套（`snap::checks_sql`）。
    pub fn latest_checks(&self, job: JobId) -> Result<Option<super::snap::CheckRow>, StoreError> {
        let mut stmt = self.conn.prepare(&super::snap::checks_sql("= ?1"))?;
        let rows = stmt
            .query_map([job], super::snap::check_row)?
            .collect::<Result<Vec<_>, _>>()?;
        Ok(rows.into_iter().last())
    }

    /// 某一次執行在本機跑的檢查（`job show` 在歷史那行補數字）；沒有是 `None`。
    pub fn checks_of_run(&self, job: JobId, run: u64) -> Result<Option<RunChecks>, StoreError> {
        let run = i64::try_from(run).map_err(|_| StoreError::Db(format!("執行編號 {run} 太大")))?;
        let row: Option<(i64, String, String, String)> = self
            .conn
            .query_row(
                "SELECT total, red, skipped, flaky FROM checks WHERE job_id = ?1 AND run = ?2 AND place = 'local'",
                rusqlite::params![job, run],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)),
            )
            .optional()?;
        let Some((total, red, skipped, flaky)) = row else {
            return Ok(None);
        };
        let list = |raw: &str| -> Result<Vec<String>, StoreError> {
            serde_json::from_str(raw).map_err(|e| StoreError::BadState {
                job,
                detail: format!("檢查結果的清單讀不懂：{e}"),
            })
        };
        Ok(Some((total, list(&red)?, list(&skipped)?, list(&flaky)?)))
    }

    /// 這件工作之前不穩過、還算數的測試（名字, 那次第一次紅的最後幾行），舊的在前；同一個名字不穩幾次就出現幾次。
    /// 只看本機那幾列。你在檢查那格停下（`stopped`）後按的重試＝看過、放行：只算那筆重試之後進格的執行；
    /// 查停下原因的 AI 判「再跑一次多半會過」、程式重跑同一格（`Recovered`）也一樣算放行。
    /// 斷線、找不到腳本、逾時、工人不見這類停下沒有檢查那一列，重試不算放行；退回次數用完停在「不過」的重試也不算；
    /// `--send-back`（歷史記成退回）、程式照查到的答案退回去修（`Recovered` 的 `Fix`）不算。被重試的那次＝那筆重試前面同一格最後一次停下時，那一格最後一次進格的執行編號
    /// （停下那筆帶的是停下後新發的編號）。
    /// 「之後」用歷史的先後（`seq`）比，不用時間：重試跟下一次執行開始是同一個時間。
    pub fn flaky_seen(&self, job: JobId) -> Result<Vec<(String, String)>, StoreError> {
        let mut stmt = self.conn.prepare(
            "SELECT run, flaky, coalesce(first_red, ''), outcome FROM checks \
             WHERE job_id = ?1 AND place = 'local' ORDER BY run",
        )?;
        let rows = stmt
            .query_map([job], |r| {
                Ok((
                    r.get::<_, i64>(0)?,
                    r.get::<_, String>(1)?,
                    r.get::<_, String>(2)?,
                    r.get::<_, Option<String>>(3)?,
                ))
            })?
            .collect::<Result<Vec<_>, _>>()?;
        if rows.iter().all(|(_, flaky, _, _)| flaky == "[]") {
            return Ok(Vec::new());
        }
        let stopped_row = |run: u64| {
            rows.iter().any(|(r, _, _, outcome)| {
                u64::try_from(*r).ok() == Some(run) && outcome.as_deref() == Some("stopped")
            })
        };
        let history = self.history(job)?;
        // 停下那筆帶的是停下後新發的編號（等你用的），不是做那一次的；做那一次是同一格停下前最後一筆進格。
        let mut entered: BTreeMap<usize, u64> = BTreeMap::new();
        let mut last_stop: BTreeMap<usize, u64> = BTreeMap::new();
        let mut cutoff: Option<i64> = None;
        for h in &history {
            match &h.note {
                Note::Entered { step, run, .. } => {
                    entered.insert(*step, *run);
                }
                Note::Stopped { step, .. } => {
                    if let Some(run) = entered.get(step) {
                        last_stop.insert(*step, *run);
                    }
                }
                // 程式照查到的答案重跑也算放行：不然一重跑就又是第二次不穩、又停（拿掉 recover_flow 時好時壞那支紅）。
                Note::Retried { step, to }
                | Note::Recovered {
                    step,
                    to,
                    how: RecoverHow::Again,
                } if step == to && last_stop.get(step).is_some_and(|run| stopped_row(*run)) => {
                    cutoff = Some(h.seq);
                }
                _ => {}
            }
        }
        let counted: Option<Vec<u64>> = cutoff.map(|c| {
            (history.iter())
                .filter(|h| h.seq > c)
                .filter_map(|h| match h.note {
                    Note::Entered { run, .. } => Some(run),
                    _ => None,
                })
                .collect()
        });
        let mut out = Vec::new();
        for (run, flaky, first_red, _) in rows {
            let run = u64::try_from(run).unwrap_or(0);
            if counted.as_ref().is_some_and(|c| !c.contains(&run)) {
                continue;
            }
            let names: Vec<String> =
                serde_json::from_str(&flaky).map_err(|e| StoreError::BadState {
                    job,
                    detail: format!("檢查結果的不穩清單讀不懂：{e}"),
                })?;
            out.extend(names.into_iter().map(|n| (n, first_red.clone())));
        }
        Ok(out)
    }

    /// 這件工作的歷史，照第幾筆排。沒有這件工作、或這版之前開、還沒走過的，回空的。
    /// 哪一筆轉不回來回 `BadState`。
    pub fn history(&self, job: JobId) -> Result<Vec<HistoryRow>, StoreError> {
        let mut stmt = self.conn.prepare(
            "SELECT seq, at, version, actor, note FROM history WHERE job_id = ?1 ORDER BY seq",
        )?;
        let raws = stmt
            .query_map([job], |r| {
                Ok((
                    r.get::<_, i64>(0)?,
                    r.get::<_, i64>(1)?,
                    r.get::<_, i64>(2)?,
                    r.get::<_, String>(3)?,
                    r.get::<_, String>(4)?,
                ))
            })?
            .collect::<Result<Vec<_>, _>>()?;
        raws.into_iter()
            .map(|(seq, at, version, actor, note)| {
                let note = serde_json::from_str(&note).map_err(|e| StoreError::BadState {
                    job,
                    detail: format!("歷史第 {seq} 筆：{e}"),
                })?;
                Ok(HistoryRow {
                    seq,
                    at,
                    version,
                    actor,
                    note,
                })
            })
            .collect()
    }

    /// 還沒做完的要做的事，照編號排（巡查一筆筆領）。一筆的 `effect` 讀不懂只標那一筆，其他筆照常；
    /// 外層的錯只有整個資料檔讀不了。
    pub fn open_effects(&self) -> Result<Vec<EffectRow>, StoreError> {
        let mut stmt = self.conn.prepare(
            "SELECT id, job_id, effect, created_at FROM effects WHERE done_at IS NULL ORDER BY id",
        )?;
        let rows = stmt
            .query_map([], |r| {
                let text: String = r.get(2)?;
                Ok(EffectRow {
                    id: r.get(0)?,
                    job: r.get(1)?,
                    effect: serde_json::from_str(&text).map_err(|e| format!("{e}：{text}")),
                    created_at: r.get(3)?,
                })
            })?
            .collect::<Result<Vec<_>, _>>()?;
        Ok(rows)
    }

    /// 登記的專案；沒登記回 `None`。
    pub fn project(&self, name: &str) -> Result<Option<Project>, StoreError> {
        project_in(&self.conn, name)
    }

    /// 這件工作掛在哪條登記過的主線，連它的舊看板代號；沒寫、寫的不在名單上是 `None`。
    pub fn mainline_of(&self, job: JobId) -> Result<Option<super::Mainline>, StoreError> {
        super::apply::mainline::of_job(&self.conn, job)
    }

    /// 把工作 `job` 的主線改成 `to` 會存成什麼；登記過主線後認不得的回 `NoMainline`。
    /// 規則跟寫的時候同一支（`mainline::edited`），`job edit --stream` 只看的那次問它。
    pub fn stream_for(&self, job: JobId, to: &str) -> Result<Option<String>, StoreError> {
        let sql = "SELECT project FROM jobs WHERE id = ?1";
        let project: Option<String> = self.conn.query_row(sql, [job], |r| r.get(0)).optional()?;
        let project = project.ok_or(StoreError::NoSuchJob(job))?;
        super::apply::mainline::edited(&self.conn, &project, Some(to))
    }

    /// 全部登記過的主線，與主線空白、寫的不是現在名字的工作。
    pub fn mainlines(&self) -> Result<(Vec<super::MainlineRow>, Vec<super::OffLine>), StoreError> {
        super::apply::mainline::list(&self.conn)
    }

    /// 這件工作分到哪個子專案；指揮線、沒登記子專案的專案是 `None`。規則在 `subproject.rs`。
    pub fn sub_of(&self, job: JobId) -> Result<Option<super::Sub>, StoreError> {
        super::apply::subproject::of_job(&self.conn, job)
    }

    /// 這個專案、這個標題（與挑的）開成工作會分到哪個子專案；開之前問，跟寫進去之後 `sub_of` 讀的同一套規則。
    pub fn sub_for(
        &self,
        project: &str,
        title: &str,
        picked: Option<&str>,
    ) -> Result<Option<super::Sub>, StoreError> {
        super::apply::subproject::sub_for(&self.conn, project, title, picked)
    }

    /// 一個專案（或它整個歸到的專案）登記過的子專案名，照登記先後；沒登記是空的。
    pub fn sub_names(&self, project: &str) -> Result<Vec<String>, StoreError> {
        super::apply::subproject::names(&self.conn, project)
    }

    /// 每個子專案的規則與幾件（`subproject list`）。
    pub fn subprojects(&self) -> Result<Vec<super::SubprojectRow>, StoreError> {
        super::apply::subproject::list(&self.conn)
    }

    /// 全部登記的專案，照名字排。
    pub fn projects(&self) -> Result<Vec<Project>, StoreError> {
        projects_in(&self.conn)
    }

    /// 有遠端、有工作合進去過的專案：最晚那次合併的時間、`local_repo` 提醒開著沒有。照名字排。
    pub fn merged_projects(&self) -> Result<Vec<(Project, Millis, bool)>, StoreError> {
        let mut stmt = self.conn.prepare(
            "SELECT p.name, p.path, p.remote, p.branch, p.checks, p.pick, p.ui_paths, p.lessons, p.pr_title, p.keep_running, p.only_you, p.merge_behind, max(r.updated_at),
               EXISTS (SELECT 1 FROM alerts a WHERE a.kind = ?1 AND a.subject = p.name AND a.cleared_at IS NULL)
             FROM projects p JOIN jobs j ON j.project = p.name JOIN prs r ON r.job_id = j.id AND r.state = 'merged'
             WHERE p.remote IS NOT NULL GROUP BY p.name ORDER BY p.name",
        )?;
        let rows = stmt
            .query_map([super::ALERT_LOCAL_REPO], |r| {
                Ok((project_row(r)?, r.get(12)?, r.get(13)?))
            })?
            .collect::<Result<_, _>>()?;
        Ok(rows)
    }

    /// 停著等你、而且從 `before` 或更早就開始等的工作：內部編號、給人看的編號、建立時間（對歸屬記號用），照編號排。
    /// `waiting_since` 只有停著等你時有值（`apply.rs`），移到暫停、以後時不變，所以另外看按過開始沒；在等別件或日期的也不算。
    pub fn stopped_before(
        &self,
        before: Millis,
    ) -> Result<Vec<(JobId, String, Millis)>, StoreError> {
        let mut stmt = self.conn.prepare(
            "SELECT id, created_at FROM jobs WHERE waiting_since <= ?1 AND started = 1
               AND NOT EXISTS (SELECT 1 FROM waits w WHERE w.job_id = jobs.id) ORDER BY id",
        )?;
        let rows = stmt
            .query_map([before], |r| Ok((r.get(0)?, r.get(1)?)))?
            .collect::<Result<Vec<(JobId, Millis)>, _>>()?;
        (rows.into_iter())
            .map(|(id, at)| Ok((id, label(id, code_of(&self.conn, id)?.as_deref()), at)))
            .collect()
    }

    /// `local_repo` 提醒開著、但專案沒登記了或沒有遠端的那幾個名字。
    pub fn stray_local_alerts(&self) -> Result<Vec<String>, StoreError> {
        let mut stmt = self.conn.prepare(
            "SELECT subject FROM alerts WHERE kind = ?1 AND cleared_at IS NULL
               AND subject NOT IN (SELECT name FROM projects WHERE remote IS NOT NULL)",
        )?;
        let rows = stmt
            .query_map([super::ALERT_LOCAL_REPO], |r| r.get(0))?
            .collect::<Result<_, _>>()?;
        Ok(rows)
    }

    /// 這種提醒開著的每一則：（`subject`, 原文）。
    pub fn open_alerts(&self, kind: &str) -> Result<Vec<(String, String)>, StoreError> {
        let mut stmt = self.conn.prepare(
            "SELECT subject, raw FROM alerts WHERE kind = ?1 AND cleared_at IS NULL ORDER BY subject",
        )?;
        let rows = stmt
            .query_map([kind], |r| Ok((r.get(0)?, r.get(1)?)))?
            .collect::<Result<_, _>>()?;
        Ok(rows)
    }

    /// 這個專案算不算自己的工具（面板〔工具自己合〕開著時審過就自己合，`projects.own_tool`）；沒登記的一律不算。
    pub fn own_tool(&self, project: &str) -> Result<bool, StoreError> {
        let sql = "SELECT own_tool FROM projects WHERE name = ?1";
        let on = self.conn.query_row(sql, [project], |r| r.get(0));
        Ok(on.optional()?.unwrap_or(false))
    }

    /// 自動開的小修，這個專案是不是不用等你按〔開始〕；沒登記的一律要等。
    pub fn auto_start(&self, project: &str) -> Result<bool, StoreError> {
        let sql = "SELECT auto_start FROM projects WHERE name = ?1";
        let on = self.conn.query_row(sql, [project], |r| r.get(0));
        Ok(on.optional()?.unwrap_or(false))
    }

    /// 專案查過跑不跑得起來沒有；沒登記回 `None`。
    pub fn project_check(&self, name: &str) -> Result<Option<ProjectCheck>, StoreError> {
        super::probe::read(&self.conn, name)
    }

    /// 這個專案現在為什麼開不了小修（沒登記、沒登記檢查腳本、還沒查過）；開得了是 `None`。
    pub fn no_small_fix(&self, project: &str) -> Result<Option<String>, StoreError> {
        super::apply::chore_home::shut(&self.conn, project)
    }

    /// 這件工作的產出資料夾（`outputs.dir`）；還沒記回 `None`。
    pub fn output_dir(&self, job: JobId) -> Result<Option<String>, StoreError> {
        let sql = "SELECT dir FROM outputs WHERE job_id = ?1";
        Ok(self.conn.query_row(sql, [job], |r| r.get(0)).optional()?)
    }

    /// 每件記過產出資料夾的工作：編號、資料夾、搬之前在哪（`outputs.was`，沒搬過是 `None`），照編號排。
    pub fn outputs_all(&self) -> Result<Vec<(JobId, String, Option<String>)>, StoreError> {
        let sql = "SELECT job_id, dir, was FROM outputs ORDER BY job_id";
        let mut stmt = self.conn.prepare(sql)?;
        let rows = stmt.query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))?;
        Ok(rows.collect::<Result<_, _>>()?)
    }

    /// 這件工作產出資料夾裡記過的每一份檔，照檔名排；帶放它的那次執行什麼時候開始（那一列不在是 0）。
    pub fn output_files(&self, job: JobId) -> Result<Vec<OutputFile>, StoreError> {
        let sql = "SELECT f.name, f.base, f.n, f.size, f.mtime_us, f.run, coalesce(r.started_at, 0) \
                   FROM output_files f LEFT JOIN runs r ON r.job_id = f.job_id AND r.run = f.run \
                   WHERE f.job_id = ?1 ORDER BY f.name";
        let mut stmt = self.conn.prepare(sql)?;
        let rows = stmt.query_map([job], |r| {
            let run: i64 = r.get(5)?;
            Ok(OutputFile {
                file: PlacedFile {
                    name: r.get(0)?,
                    base: r.get(1)?,
                    n: r.get(2)?,
                    size: r.get(3)?,
                    mtime_us: r.get(4)?,
                },
                run: u64::try_from(run).unwrap_or(0),
                run_started_at: r.get(6)?,
            })
        })?;
        Ok(rows.collect::<Result<_, _>>()?)
    }

    /// 各專案的產出放哪（`project_outputs`）：專案名與資料夾，照專案名排。
    pub fn project_outputs(&self) -> Result<Vec<(String, String)>, StoreError> {
        let sql = "SELECT project, dir FROM project_outputs ORDER BY project";
        let mut stmt = self.conn.prepare(sql)?;
        let rows = stmt
            .query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?
            .collect::<Result<_, _>>()?;
        Ok(rows)
    }

    /// 這個專案的產出設在哪個資料夾（不含 `lines/`）；沒設回 `None`。
    pub fn project_output(&self, project: &str) -> Result<Option<String>, StoreError> {
        let sql = "SELECT dir FROM project_outputs WHERE project = ?1";
        Ok(self
            .conn
            .query_row(sql, [project], |r| r.get(0))
            .optional()?)
    }

    /// 認得的專案名：登記過的，加開過工作的（「不分專案」這種沒登記 repo 的也在），照名字排。
    /// 設產出位置時拿來擋打錯字（`foreman project outputs`）。
    pub fn project_names(&self) -> Result<Vec<String>, StoreError> {
        let sql = "SELECT name FROM projects UNION SELECT project FROM jobs ORDER BY 1";
        let mut stmt = self.conn.prepare(sql)?;
        let rows = stmt
            .query_map([], |r| r.get(0))?
            .collect::<Result<_, _>>()?;
        Ok(rows)
    }

    /// 這件工作最新一版示意圖：第幾版與那一版的圖（`mockups.images` 原文，`[{name, sha, w, h}]`）；沒有回 `None`。
    pub fn latest_mockup(&self, job: JobId) -> Result<Option<(i64, String)>, StoreError> {
        let sql = "SELECT n, images FROM mockups WHERE job_id = ?1 AND kind = 'mockup' ORDER BY n DESC LIMIT 1";
        Ok(self
            .conn
            .query_row(sql, [job], |r| Ok((r.get(0)?, r.get(1)?)))
            .optional()?)
    }

    /// 這件工作最近一次拍的改完的畫面：放在第幾版的位置、拍的 AI 那句「做了什麼」（沒交是空的）；沒拍過回 `None`。
    pub fn latest_shots(&self, job: JobId) -> Result<Option<(i64, Option<String>)>, StoreError> {
        let sql = "SELECT m.n, l.value FROM mockups m \
                   LEFT JOIN lines l ON l.job_id = m.job_id AND l.run = m.run AND l.name = 'did' \
                   WHERE m.job_id = ?1 AND m.kind = 'shots' ORDER BY m.n DESC LIMIT 1";
        let found: Option<(i64, Option<String>)> = (self.conn)
            .query_row(sql, [job], |r| Ok((r.get(0)?, r.get(1)?)))
            .optional()?;
        Ok(found.map(|(n, did)| (n, did.and_then(|d| serde_json::from_str(&d).ok()))))
    }

    /// 下一批圖（示意圖、改完的畫面都算）要放在第幾版的位置：兩種共用版號，跟記帳那邊（`apply.rs` 的 `write_said`）同一個算法。
    pub fn next_mockup_n(&self, job: JobId) -> Result<i64, StoreError> {
        let sql = "SELECT coalesce(max(n), 0) + 1 FROM mockups WHERE job_id = ?1";
        Ok(self.conn.query_row(sql, [job], |r| r.get(0))?)
    }

    /// 這件工作的 PR 狀態與 `head`（推分支與合併那一步寫的 `prs` 那一列）；沒有回 `None`。
    pub fn pr_state(&self, job: JobId) -> Result<Option<(String, String)>, StoreError> {
        let sql = "SELECT state, head FROM prs WHERE job_id = ?1";
        Ok(self
            .conn
            .query_row(sql, [job], |r| Ok((r.get(0)?, r.get(1)?)))
            .optional()?)
    }

    /// 這件工作的 PR（`prs` 那一列）；沒開過是 `None`。
    pub fn pr_row(&self, job: JobId) -> Result<Option<super::PrSaid>, StoreError> {
        let sql = "SELECT number, url, head, state, updated_at, others FROM prs WHERE job_id = ?1";
        Ok(self
            .conn
            .query_row(sql, [job], |r| {
                let others: String = r.get(5)?;
                let others = serde_json::from_str(&others).map_err(|e| {
                    rusqlite::Error::FromSqlConversionFailure(
                        5,
                        rusqlite::types::Type::Text,
                        Box::new(e),
                    )
                })?;
                Ok(super::PrSaid {
                    number: r.get(0)?,
                    url: r.get(1)?,
                    head: r.get(2)?,
                    state: r.get(3)?,
                    updated_at: Some(r.get(4)?),
                    carried: false,
                    others: Some(others),
                    latest: false,
                    local_only: false,
                    resolved: None,
                    only_you: None,
                })
            })
            .optional()?)
    }

    /// 這一版是等檢查那格靠這台電腦的結果判過的（`prs.local_only`）；沒開過 PR 是假。
    /// 跟 `pr_row` 分開讀：那邊的 `PrSaid` 會整列寫回去，帶著舊值會把它留到不該留的版本。
    pub fn pr_local_only(&self, job: JobId) -> Result<bool, StoreError> {
        let sql = "SELECT local_only FROM prs WHERE job_id = ?1";
        let row = self.conn.query_row(sql, [job], |r| r.get(0)).optional()?;
        Ok(row.unwrap_or(false))
    }

    /// 最近一份逐條結果：編號最大、交過的那次執行，跟畫面讀的是同一份（`snap.rs`）。不比格子序號：步驟表換版會重編，
    /// 靠序號會漏掉，漏掉就沒有人回答。AI 自己說不過的那次（`said_failed`）與沒判過的是 `None`；讀不懂回錯。
    /// `own` 有值時，那一格自己說不過的跳過、看更早的：交接說過不過、重試時，程式查過的還在。
    pub fn last_judged(
        &self,
        job: JobId,
        own: Option<usize>,
    ) -> Result<Option<Judged>, StoreError> {
        let own = own.and_then(|s| i64::try_from(s).ok());
        let sql = "SELECT returned -> '$.judged' FROM runs \
                   WHERE job_id = ?1 AND json_type(returned, '$.judged') IS NOT NULL \
                   AND NOT (step IS ?2 AND json_type(returned, '$.judged.said_failed') IS NOT NULL) \
                   ORDER BY run DESC LIMIT 1";
        let raw: Option<String> = (self.conn)
            .query_row(sql, params![job, own], |r| r.get(0))
            .optional()?;
        let Some(raw) = raw else {
            return Ok(None);
        };
        let bad = |e: serde_json::Error| StoreError::BadState {
            job,
            detail: format!("完成條件的逐條結果讀不懂：{e}"),
        };
        let value: serde_json::Value = serde_json::from_str(&raw).map_err(bad)?;
        if value["said_failed"] == true {
            return Ok(None);
        }
        serde_json::from_value(value).map(Some).map_err(bad)
    }

    /// 這台電腦最近一次檢查：過的只有前者，沒過的只有後者，停下的、看不出結論的兩個都空。
    /// 先挑最新的再看結論：最近一次紅了，不能拿前一次過的。只挑一部分的那次也算最新的一次：過了帶成 `picked`
    /// （不能代替 GitHub，見 `LocalPass::picked`），沒過、停下兩個都空（沒過的那欄只放整套的，跟以前一樣）。
    /// `re_registered` 比的是那次執行開始的時間，不是跑完的（`checks.at`）：用哪支腳本在開跑時就定了。
    pub fn last_full_local(
        &self,
        job: JobId,
    ) -> Result<(Option<super::LocalPass>, Option<super::LocalRed>), StoreError> {
        let sql = "SELECT c.head, c.total, json_array_length(c.skipped), \
                   (SELECT count(DISTINCT value) FROM json_each(c.flaky)), coalesce(c.script_changed, 1), \
                   coalesce((SELECT p.updated_at >= r.started_at FROM runs r JOIN jobs j ON j.id = r.job_id \
                     JOIN projects p ON p.name = j.project WHERE r.job_id = c.job_id AND r.run = c.run), 1), \
                   c.at, coalesce(c.outcome, ''), c.red, coalesce(c.left_to, '[]'), c.full \
                   FROM checks c WHERE c.job_id = ?1 AND c.place = 'local' AND c.head IS NOT NULL \
                   ORDER BY c.run DESC LIMIT 1";
        let row = self.conn.query_row(sql, [job], |r| {
            let pass = super::LocalPass {
                head: r.get(0)?,
                total: r.get(1)?,
                skipped: r.get(2)?,
                flaky: r.get(3)?,
                script_changed: r.get(4)?,
                re_registered: r.get(5)?,
                at: r.get(6)?,
                left: Vec::new(),
                picked: !r.get::<_, bool>(10)?,
            };
            let texts = (r.get::<_, String>(7)?, r.get::<_, String>(8)?);
            Ok((pass, texts, r.get::<_, String>(9)?))
        });
        let Some((mut pass, (outcome, red), left)) = row.optional()? else {
            return Ok((None, None));
        };
        pass.left = names_of(job, &left)?;
        Ok(match outcome.as_str() {
            check_run::PASSED => (Some(pass), None),
            check_run::FAILED if !pass.picked => {
                let red = super::LocalRed {
                    head: pass.head,
                    names: names_of(job, &red)?,
                    re_registered: pass.re_registered,
                };
                (None, Some(red))
            }
            _ => (None, None),
        })
    }

    /// 最近一次跑檢查那格的腳本留給 GitHub 跑的關名：`checks.left_to` 有寫的最新一列（`NULL` 是舊資料與合併那格的重跑，不當名單）。
    /// 一列都沒有是空的：不核對。
    pub fn left_to_github(&self, job: JobId) -> Result<Vec<String>, StoreError> {
        let sql = "SELECT left_to FROM checks WHERE job_id = ?1 AND left_to IS NOT NULL \
                   ORDER BY run DESC, at DESC LIMIT 1";
        match self
            .conn
            .query_row(sql, [job], |r| r.get::<_, String>(0))
            .optional()?
        {
            Some(text) => names_of(job, &text),
            None => Ok(Vec::new()),
        }
    }

    /// 還沒收完的收尾（`todo`、`retry`、`running`），照工作編號排，連工作現在是不是放棄的（巡查的工人層每輪走一次）。
    pub fn open_tidies(&self) -> Result<Vec<super::Tidy>, StoreError> {
        let sql = format!(
            "SELECT {TIDY_COLUMNS} FROM tidies t JOIN jobs j ON j.id = t.job_id \
             WHERE t.state IN ('todo', 'retry', 'running') ORDER BY t.job_id"
        );
        let mut stmt = self.conn.prepare(&sql)?;
        let rows = stmt.query_map([], tidy_row)?.collect::<Result<_, _>>()?;
        Ok(rows)
    }

    /// 一件工作的收尾那一列（`job show` 印收尾那行）；沒排進過收尾回 `None`。
    pub fn tidy(&self, job: JobId) -> Result<Option<super::Tidy>, StoreError> {
        let sql = format!(
            "SELECT {TIDY_COLUMNS} FROM tidies t JOIN jobs j ON j.id = t.job_id WHERE t.job_id = ?1"
        );
        Ok(self.conn.query_row(&sql, [job], tidy_row).optional()?)
    }

    /// 一件工作某次停下的查原因那一列（`job show` 與卡片印查到的、測試看）；沒排過回 `None`。
    pub fn checkup(&self, job: JobId, run: u64) -> Result<Option<checkup::Checkup>, StoreError> {
        checkup::one(&self.conn, job, run)
    }

    /// 工作現在停著的這一次的查原因那一列與給人看的樣子（`job show` 與網頁失敗卡）；不是這次停下的、略過的、
    /// 只差按〔合併〕的回 `None`（`checkup::at_stop`）。`pr` 是 PR 的狀態。
    pub fn checkup_at_stop(
        &self,
        job: JobId,
        status: &foreman_core::decide::Status,
        table: Option<&foreman_core::table::Table>,
        pr: Option<&str>,
    ) -> Result<Option<checkup::AtStop>, StoreError> {
        checkup::at_stop(&self.conn, job, status, table, pr)
    }

    /// 還沒查完的查原因那幾列（`todo`、`running`），照停下的先後（巡查的工人層每輪走一次）。
    pub fn open_checkups(&self) -> Result<Vec<checkup::Checkup>, StoreError> {
        checkup::open(&self.conn)
    }

    /// 一次執行所有「看有沒有卡住」的列，照響的先後（巡查第一次碰到這次執行時讀回排過哪些、印出來、測試看）。
    pub fn stall_checks(&self, job: JobId, run: u64) -> Result<Vec<stall::StallCheck>, StoreError> {
        stall::of_run(&self.conn, job, run)
    }

    /// 還沒看完的「看有沒有卡住」那幾列（`todo`、`running`），照響的先後（巡查每輪走一次）。
    pub fn open_stall_checks(&self) -> Result<Vec<stall::StallCheck>, StoreError> {
        stall::open(&self.conn)
    }

    /// 兩種查的 AI（查停下原因、看有沒有卡住）現在記著在看的合計幾支（起查的工人前判空位）。
    pub fn running_lookers(&self) -> Result<usize, StoreError> {
        stall::running_lookers(&self.conn)
    }

    /// 查完、還沒照答案判做什麼的那幾列，照停下的先後（巡查每輪接著查原因那步走一次）。
    pub fn unacted_checkups(&self) -> Result<Vec<checkup::Checkup>, StoreError> {
        checkup::unacted(&self.conn)
    }

    /// 看 AI 有沒有卡住：看完（看完、沒看成、滿 3 次）還沒照答案動手的，照響的先後。
    pub fn unacted_stall_checks(&self) -> Result<Vec<stall::StallCheck>, StoreError> {
        stall::unacted(&self.conn)
    }

    /// 這件工作現在開著〔做到好〕沒。
    pub fn through_on(&self, job: JobId) -> Result<bool, StoreError> {
        grant::through_on(&self.conn, job)
    }

    /// 這件自己有授權等著代使用者過核准計畫那一關（〔計畫審過就直接做〕或〔做到好〕開著，而且表裡有審計畫的格子）。
    pub fn plan_agreed(
        &self,
        job: JobId,
        table: &foreman_core::table::Table,
    ) -> Result<bool, StoreError> {
        grant::plan_agreed(&self.conn, job, table)
    }

    /// 統籌工作勾著〔子線計畫審過就直接做〕，而且管得到這件的計畫（`grant.rs` 的 `lead_plan`）。
    pub fn lead_plan(&self, job: JobId, frozen: &Frozen) -> Result<bool, StoreError> {
        grant::lead_plan(&self.conn, job, frozen)
    }

    /// 見 `grant.rs` 的 `stops_for_old_goal`；步驟表讀不出來是假的。
    pub fn stops_for_old_goal(&self, r: &Readable) -> Result<bool, StoreError> {
        if r.table.is_none() {
            return Ok(false);
        }
        let frozen = self.frozen(&r.row.fingerprint)?;
        grant::stops_for_old_goal(&self.conn, r.row.id, &frozen, &r.row.job)
    }

    /// 同 `plan_mark`，加上計畫是不是已經過了、拿掉會怎樣；沒標、步驟表讀不出來是 `None`。
    pub fn plan_look(&self, r: &Readable) -> Result<Option<super::Look>, StoreError> {
        match &r.table {
            Some(_) => {
                let frozen = self.frozen(&r.row.fingerprint)?;
                super::apply::look::look_of(&self.conn, r.row.id, &frozen, &r.row.job)
            }
            None => Ok(None),
        }
    }

    /// 計畫停不停，步驟表以外還要看的那幾項。
    pub fn plan_stops(&self, job: JobId, frozen: &Frozen) -> Result<PlanStops, StoreError> {
        PlanStops::read(&self.conn, job, frozen)
    }

    /// 計畫會不會停下給使用者看（`look.rs`）。
    pub fn plan_will_stop(&self, r: &Readable, which: WhichPlan) -> Result<WillStop, StoreError> {
        let frozen = self.frozen(&r.row.fingerprint)?;
        super::apply::look::plan_will_stop(&self.conn, r.row.id, &frozen, &r.row.job, which)
    }

    /// 方向還沒確認、按〔方向對〕時會照標籤替使用者勾上〔計畫審過就直接做〕的：回標籤（`look.rs` 的 `label_ahead`）。
    /// 步驟表讀不出來是 `None`。
    pub fn label_ahead(&self, r: &Readable) -> Result<Option<&'static str>, StoreError> {
        if r.table.is_none() {
            return Ok(None);
        }
        let frozen = self.frozen(&r.row.fingerprint)?;
        super::apply::look::label_ahead(&self.conn, r.row.id, &frozen, &r.row.job)
    }

    /// 這件的計畫標成要使用者本人看：誰標的、為什麼；沒標是 `None`。
    pub fn plan_mark(&self, job: JobId) -> Result<Option<Mark>, StoreError> {
        super::apply::look::mark_of(&self.conn, job)
    }

    /// 你最近一次同意合併的是哪一版；之後你又按過、說過什麼就不算（`None`）。怎麼算見 `store/grant.rs` 的 `agreed`。
    pub fn agreed(&self, job: JobId) -> Result<Option<String>, StoreError> {
        grant::agreed(&self.conn, job, false)
    }

    /// 你同意合的那幾版。能不能合只看 PR 現在那一版在不在裡面（`migrations/015_stage_four.sql` 的 `prs` 註解）。
    /// - 〔做到好〕開著、過合併那關的就是 PR 現在那一版：只有這一版。
    /// - 〔工具自己合〕讓它過合併那關的就是 PR 現在那一版（`prs.own_head`），而且開關還開著、專案還標著（`grant::own_covers`）：只有這一版。
    /// - 其他時候照這個順序、沒有的不列：按〔合併〕時看到的（`prs.approved_head`）、〔檢查過了就自己合〕還勾著時的
    ///   （`grants` 的 merge；〔做到好〕開著時要是 PR 現在那一版才列）、解完衝突、照先前的同意過關的
    ///   （`prs.agreed_passed`，要是 PR 現在那一版、那次同意還算數才列）、程式併主分支後推的（`prs.carried_head`，要是 PR 現在那一版才列；
    ///   照先前的同意過關過的，也要那次同意還算數）。
    pub fn approved_heads(&self, job: JobId) -> Result<Vec<String>, StoreError> {
        type Heads = (
            String,
            Option<String>,
            Option<String>,
            Option<String>,
            Option<String>,
        );
        let row: Option<Heads> = self
            .conn
            .query_row(
                "SELECT head, approved_head, carried_head, agreed_passed, own_head FROM prs WHERE job_id = ?1",
                [job],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?)),
            )
            .optional()?;
        let Some((now, approved, carried, passed, own)) = row else {
            return Ok(Vec::new());
        };
        // 勾著的那格記的是哪一版：沒勾是外層的 `None`，勾了還沒記是裡層的。
        let ticked = |what: &str| -> Result<Option<Option<String>>, StoreError> {
            let sql = "SELECT head FROM grants WHERE job_id = ?1 AND what = ?2 AND given = 1";
            Ok(self
                .conn
                .query_row(sql, params![job, what], |r| r.get(0))
                .optional()?)
        };
        let through = ticked("through")?;
        let on = through.is_some();
        // 做到好自己過的只認過關那一版：你更早按過的可能是你退回過的那版（退回不清 `approved_head`）。
        if through.flatten().as_deref() == Some(now.as_str()) {
            return Ok(vec![now]);
        }
        // 總開關自己過的同理，而且開關還開著、專案還標著、這件沒記不要自己合。
        if own.as_deref() == Some(now.as_str()) && grant::own_covers(&self.conn, job)? {
            return Ok(vec![now]);
        }
        // 程式自己記的（做到好過關的、自己併主分支的）換了新版就不算：沒有人看過。拿掉 `tests/store_through.rs` 會紅。
        let carried = carried.filter(|h| *h == now);
        // 照先前的同意過關的：同意之後你又按過、說過什麼就不算，程式接著併主分支的那版也一起不算。
        let alive = passed.is_none() || grant::agreed(&self.conn, job, true)?.is_some();
        let carried = carried.filter(|_| alive);
        let passed = passed.filter(|h| alive && *h == now);
        // 做到好開著時〔檢查過了就自己合〕那個勾在畫面上看不到：替舊版勾的不算。
        let merge = ticked("merge")?.flatten().filter(|h| !on || *h == now);
        let mut out = Vec::new();
        for h in (approved.into_iter())
            .chain(merge)
            .chain(passed)
            .chain(carried)
        {
            if !out.contains(&h) {
                out.push(h);
            }
        }
        Ok(out)
    }

    /// 使用者本人在網頁按〔合併〕時看到的那一版（`prs.approved_head` 只有那一下會寫）；按過之後又有人退回
    /// （〔退回去修〕〔送回去修〕，哪一關的都算）就當沒按過。歷史裡〔放行重跑〕不是退回，那是叫它接著合。
    /// 同一毫秒當成退回在後：寧可多問一次。刻意不去清 `approved_head`：沒登記那份清單的專案也看它，清了會多停一次。
    pub fn pressed_head(&self, job: JobId) -> Result<Option<String>, StoreError> {
        grant::pressed_head(&self.conn, job)
    }

    /// 〔做到好〕過合併那關的那一版，開著、用問「有沒有放鬆」的題目審過才有（規則正本是 `grant::through_head`）。
    pub fn through_head(&self, job: JobId) -> Result<Option<String>, StoreError> {
        grant::through_head(&self.conn, job)
    }

    /// 〔工具自己合〕過合併那關的那一版，還管得到、用問「有沒有放鬆」的題目審過才有（規則正本是 `grant::own_head`）。
    pub fn own_head(&self, job: JobId) -> Result<Option<String>, StoreError> {
        grant::own_head(&self.conn, job)
    }

    /// 合併那格能不能把「程式自己併主分支做出的那一版」當成你同意的（派工單的 `carried_allowed`）。
    /// 你收回同意（〔先同意合併〕取消勾、〔做到好〕按了停，`grants` 的 merge、through 兩格都沒開著）之後沒再按過〔合併〕（`prs.approved_at` 比最晚那次取消早或沒有）→ 不能：
    /// 照 015 的 `prs` 註解，收回同意要有用。其他時候能（之前同意的那一版合併那格會另外查）。
    /// 〔工具自己合〕過了關、還管得到的能：不然之前按過〔停〕又靠總開關過的工作，程式自己併主分支那版會被當成沒人同意。
    pub fn carried_allowed(&self, job: JobId) -> Result<bool, StoreError> {
        let own: Option<Option<String>> = (self.conn)
            .query_row("SELECT own_head FROM prs WHERE job_id = ?1", [job], |r| {
                r.get(0)
            })
            .optional()?;
        if own.flatten().is_some() && grant::own_covers(&self.conn, job)? {
            return Ok(true);
        }
        let (any_on, last_off): (bool, Option<Millis>) = self.conn.query_row(
            "SELECT coalesce(max(given), 0), max(CASE WHEN given = 0 THEN at END) FROM grants \
             WHERE job_id = ?1 AND what IN ('merge', 'through')",
            [job],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )?;
        let pressed: Option<Millis> = self
            .conn
            .query_row(
                "SELECT approved_at FROM prs WHERE job_id = ?1",
                [job],
                |r| r.get(0),
            )
            .optional()?
            .flatten();
        // 兩格任一個開著就能；都關著，拿最晚的取消時間比。兩格都沒有列照舊能。
        Ok(match (any_on, last_off) {
            (true, _) | (false, None) => true,
            (false, Some(at)) => pressed.is_some_and(|p| p > at),
        })
    }

    /// PR 內文要的資料（`engine/program/github/body.rs`）：本機檢查（舊的在前）、
    /// 每一次 AI 說刪掉的測試（照執行編號）、AI 最新一份 PR 說明。
    pub fn pr_body_facts(&self, job: JobId) -> Result<PrBodyFacts, StoreError> {
        let list = |text: String| serde_json::from_str::<Vec<String>>(&text).unwrap_or_default();
        let mut stmt = self.conn.prepare(
            "SELECT total, red, skipped, coalesce(left_to, '[]') FROM checks WHERE job_id = ?1 AND place = 'local' ORDER BY run",
        )?;
        let checks = stmt
            .query_map([job], |r| {
                Ok(PrCheckRow {
                    total: r.get(0)?,
                    red: list(r.get(1)?),
                    skipped: list(r.get(2)?),
                    left: list(r.get(3)?),
                })
            })?
            .collect::<Result<_, _>>()?;
        let deleted = self.deleted_tests(job, None)?;
        Ok(PrBodyFacts {
            changed_lines: None,
            checks,
            deleted,
            ai_text: self.pr_text(job)?,
        })
    }

    /// 等檢查那格最近一次抄來的紀錄（`ci_log::RedLog` 的 JSON）；沒有是 `None`。
    pub fn ci_log(&self, job: JobId) -> Result<Option<String>, StoreError> {
        Ok(self
            .conn
            .query_row(
                "SELECT body FROM texts WHERE job_id = ?1 AND kind = 'ci_log' ORDER BY run DESC LIMIT 1",
                [job],
                |r| r.get(0),
            )
            .optional()?)
    }

    /// AI 最新一份 PR 說明；還沒交過是 `None`。
    pub fn pr_text(&self, job: JobId) -> Result<Option<String>, StoreError> {
        Ok(self
            .conn
            .query_row(
                "SELECT body FROM texts WHERE job_id = ?1 AND kind = 'pr' ORDER BY run DESC LIMIT 1",
                [job],
                |r| r.get(0),
            )
            .optional()?)
    }

    /// 每一次 AI 說刪掉的測試（測試名, 理由），照執行編號；同一個測試說過幾次就有幾筆。
    /// 有黑話、還沒查用詞的也給：藏起來畫面會變成「它沒有說刪了哪個」。`steps`：只要這幾格交的；沒給是每一格。
    /// 換版拿掉或改名的格子（`GONE_STEP` 以後）認不出是誰，照給：多列一個，好過說沒有刪。
    pub fn deleted_tests(
        &self,
        job: JobId,
        steps: Option<&[usize]>,
    ) -> Result<Vec<(String, String)>, StoreError> {
        let mut stmt = self.conn.prepare(
            "SELECT l.value, r.step FROM lines l LEFT JOIN runs r ON r.job_id = l.job_id AND r.run = l.run \
             WHERE l.job_id = ?1 AND l.name = 'deleted_tests' ORDER BY l.run",
        )?;
        let rows: Vec<(String, Option<i64>)> = stmt
            .query_map([job], |r| Ok((r.get(0)?, r.get(1)?)))?
            .collect::<Result<_, _>>()?;
        let wanted = |step: Option<i64>| {
            let step = step.and_then(|s| usize::try_from(s).ok());
            steps.is_none_or(|list| step.is_some_and(|s| s >= GONE_STEP || list.contains(&s)))
        };
        let mut deleted = Vec::new();
        for (text, _) in rows.into_iter().filter(|(_, step)| wanted(*step)) {
            let items: Vec<serde_json::Value> = serde_json::from_str(&text).unwrap_or_default();
            for it in items {
                let get = |k: &str| {
                    it.get(k)
                        .and_then(serde_json::Value::as_str)
                        .unwrap_or("")
                        .to_string()
                };
                deleted.push((get("test"), get("why")));
            }
        }
        Ok(deleted)
    }

    /// 一件工作每次執行的每一列，照編號排。沒有這件工作回空的。
    pub fn runs(&self, job: JobId) -> Result<Vec<RunRow>, StoreError> {
        let sql = format!("SELECT {RUN_COLUMNS} FROM runs WHERE job_id = ?1 ORDER BY run");
        let mut stmt = self.conn.prepare(&sql)?;
        let rows = stmt.query_map([job], run_row)?.collect::<Result<_, _>>()?;
        Ok(rows)
    }

    /// 這件現在拿不拿得到編輯器改（`store/loan.rs` 的 `can_take`）；拿得了是 `None`。
    pub fn can_take(&self, job: JobId) -> Result<Option<super::LoanRefusal>, StoreError> {
        super::apply::loan::can_take(&self.conn, job)
    }

    /// 這件每一次拿到編輯器改的紀錄，照第幾次排（`apply/loan.rs`）：派工前看最近一次交還，派工單列每次交還說的話。
    pub fn loans(&self, job: JobId) -> Result<Vec<super::Loan>, StoreError> {
        super::apply::loan::all(&self.conn, job)
    }

    /// 別件工作從 `from` 到 `to` 之間結束、沒過或沒做完的執行，照結束的先後。
    pub fn stopped_beside(
        &self,
        job: JobId,
        from: Millis,
        to: Millis,
    ) -> Result<Vec<RunRow>, StoreError> {
        let sql = format!(
            "SELECT {RUN_COLUMNS} FROM runs WHERE job_id <> ?1 AND ended_at BETWEEN ?2 AND ?3 \
             AND result IN ('failed', 'broken') ORDER BY ended_at, job_id"
        );
        let mut stmt = self.conn.prepare(&sql)?;
        let rows = stmt.query_map([job, from, to], run_row)?;
        Ok(rows.collect::<Result<_, _>>()?)
    }

    /// 全部還沒結束的執行，照工作、編號排（給巡查用）。
    pub fn open_runs(&self) -> Result<Vec<RunRow>, StoreError> {
        let sql =
            format!("SELECT {RUN_COLUMNS} FROM runs WHERE ended_at IS NULL ORDER BY job_id, run");
        let mut stmt = self.conn.prepare(&sql)?;
        let rows = stmt.query_map([], run_row)?.collect::<Result<_, _>>()?;
        Ok(rows)
    }

    /// 按過開始、還在等開始的每件工作（本週、按過開始、狀態是等開始），照編號排，給巡查判能不能開始：
    /// 編號、要等的各自怎樣（照 `job_waits` 的編號排）、最早時間。要等的那件狀態讀不出來算還沒結束。
    pub fn start_candidates(&self) -> Result<Vec<StartCandidate>, StoreError> {
        let mut stmt = self.conn.prepare(
            "SELECT id, not_before FROM jobs \
             WHERE status = 'pending' AND place = 'this_week' AND started = 1 ORDER BY id",
        )?;
        let jobs = stmt
            .query_map([], |r| {
                Ok((r.get::<_, JobId>(0)?, r.get::<_, Option<Millis>>(1)?))
            })?
            .collect::<Result<Vec<_>, _>>()?;
        jobs.into_iter()
            .map(|(id, not_before)| {
                let waits = waits_of(&self.conn, id)?;
                Ok(StartCandidate {
                    job: id,
                    waits,
                    not_before,
                })
            })
            .collect()
    }

    /// 按過開始、條件都到了的這件，是什麼時候到的：最早時間與要等的各件結束那刻裡最晚的；都沒有是 0。
    /// 只給排先後與畫面用，准不准開始照舊問 `start::gate`。
    pub fn start_due_at(&self, job: JobId) -> Result<Millis, StoreError> {
        let sql = format!(
            "SELECT max(coalesce(j.not_before, 0), coalesce((SELECT max({}) FROM job_waits w \
             JOIN jobs k ON k.id = w.waits_for WHERE w.job_id = j.id), 0)) FROM jobs j WHERE j.id = ?1",
            ended_at("k")
        );
        Ok(self.conn.query_row(&sql, [job], |r| r.get(0))?)
    }

    /// 開工時就寫好要等什麼、都到了的這件，最晚到的是哪一個、什麼時候到；本來就沒有要等的是 `None`。
    pub fn last_met(&self, job: JobId) -> Result<Option<(super::WaitOn, Millis)>, StoreError> {
        let due = self.start_due_at(job)?;
        if due == 0 {
            return Ok(None);
        }
        let sql = format!(
            "SELECT w.waits_for, {} AS ended FROM job_waits w JOIN jobs k ON k.id = w.waits_for \
             WHERE w.job_id = ?1 ORDER BY ended DESC, w.waits_for DESC LIMIT 1",
            ended_at("k")
        );
        let last: Option<(JobId, Millis)> = self
            .conn
            .query_row(&sql, [job], |r| Ok((r.get(0)?, r.get(1)?)))
            .optional()?;
        Ok(Some(match last {
            Some((id, at)) if at == due => (super::WaitOn::Job(id), due),
            _ => (super::WaitOn::Date(due), due),
        }))
    }

    /// 放著等、條件已經到了的：日期到了、等的那件做完或被放棄。
    /// `noted` 是先前就記過到了（在等額度或開關），`gone` 是等的那件被放棄。
    pub fn waits_met(&self, now: Millis) -> Result<Vec<MetWait>, StoreError> {
        let sql = format!(
            "SELECT w.job_id, coalesce(w.met_at, w.until, {}), w.met_at IS NOT NULL, \
               coalesce({} = 'cancelled', 0) \
             FROM waits w LEFT JOIN jobs k ON k.id = w.on_job \
             WHERE w.until <= ?1 OR {} IN ('done', 'cancelled') ORDER BY w.job_id",
            ended_at("k"),
            waited_kind("k"),
            waited_kind("k"),
        );
        let mut stmt = self.conn.prepare_cached(&sql)?;
        let rows = stmt.query_map([now], |r| {
            Ok(MetWait {
                job: r.get(0)?,
                at: r.get(1)?,
                noted: r.get(2)?,
                gone: r.get(3)?,
            })
        })?;
        Ok(rows.collect::<Result<_, _>>()?)
    }

    /// 這件在等什麼（`waits.rs`）；沒在等是 `None`。
    pub fn wait_of(&self, job: JobId) -> Result<Option<super::WaitRow>, StoreError> {
        super::apply::waits::wait_of(&self.conn, job)
    }

    /// 現在能不能由程式自己開始一件（`pace.rs`，跟寫入那筆交易同一支）。
    pub fn may_start(&self, now: Millis) -> Result<Result<(), super::PaceHeld>, StoreError> {
        super::apply::pace::may_start(&self.conn, now)
    }

    /// 開關（`START_WHEN_MET`、`IGNORE_PACE`）開著沒。
    pub fn switch_on(&self, name: &str) -> Result<bool, StoreError> {
        super::apply::pace::switch_on(&self.conn, name)
    }

    /// 最後一次讀到的 7 天用量；還沒讀過是 `None`。
    pub fn pace(&self) -> Result<Option<super::PaceRow>, StoreError> {
        super::apply::pace::reading(&self.conn)
    }

    /// 見 `text_handed_at`。
    pub fn text_handed_at(&self, job: JobId, kind: &str) -> Result<Option<Millis>, StoreError> {
        text_handed_at(&self.conn, job, kind)
    }

    /// 還沒結束的每次執行，叫 AI 做那一格的那筆要做的事是什麼時候交給工人的（那筆標做完的時間）。
    /// 還沒交出去的不在裡面。鍵是（工作, 執行編號）。一句查完，巡查每輪查一次。
    pub fn handed_times(&self) -> Result<BTreeMap<(JobId, u64), Millis>, StoreError> {
        let mut stmt = self.conn.prepare(
            "SELECT r.job_id, r.run, min(e.done_at) FROM runs r JOIN effects e \
             ON e.job_id = r.job_id AND json_extract(e.effect, '$.kind') = 'run' \
             AND json_extract(e.effect, '$.run') = r.run \
             WHERE r.ended_at IS NULL AND e.done_at IS NOT NULL GROUP BY r.job_id, r.run",
        )?;
        let rows = stmt
            .query_map([], |r| {
                Ok((
                    r.get::<_, JobId>(0)?,
                    r.get::<_, i64>(1)?,
                    r.get::<_, Millis>(2)?,
                ))
            })?
            .collect::<Result<Vec<_>, _>>()?;
        rows.into_iter()
            .map(|(job, run, at)| {
                let run = u64::try_from(run)
                    .map_err(|_| StoreError::Db(format!("執行編號 {run} 是負的")))?;
                Ok(((job, run), at))
            })
            .collect()
    }

    /// 這件工作的 AI 現在在不在（見 `ai_now`），加上這件工作所有執行裡最晚的「AI 最後輸出時間」
    /// （重派後新那一列還沒輸出時，照樣看得到上一次的）。沒有這件工作回 `None`。
    /// 這件讀不出來（狀態或凍結的表讀不回）時，在跑的是 AI 還是程式不知道，回不知道。
    pub fn ai(
        &self,
        id: JobId,
        now: Millis,
    ) -> Result<Option<(AiNow, Option<Millis>)>, StoreError> {
        let last_output: Option<Millis> = self.conn.query_row(
            "SELECT max(last_output_at) FROM runs WHERE job_id = ?1",
            [id],
            |r| r.get(0),
        )?;
        let read = match self.job(id)? {
            None => return Ok(None),
            Some(Read::Unreadable(_)) => {
                let unknown = AiNow {
                    running: None,
                    since: None,
                };
                return Ok(Some((unknown, last_output)));
            }
            Some(Read::Ok(r)) => r,
        };
        let status = &read.row.job.status;
        let Status::Running { step, run } = *status else {
            return Ok(Some((ai_now(status, None, None, now), last_output)));
        };
        // 在跑的工作一定讀回了表（只有做完、取消不讀）；格子對不上表就當不知道。
        let is_ai = is_ai(&read, step);
        let sql = format!("SELECT {RUN_COLUMNS} FROM runs WHERE job_id = ?1 AND run = ?2");
        let run = run_int(run)?;
        let current = self
            .conn
            .query_row(&sql, rusqlite::params![id, run], run_row)
            .optional()?;
        Ok(Some((
            ai_now(status, is_ai, current.as_ref(), now),
            last_output,
        )))
    }

    /// 這件工作第 `run` 次執行開的、還要等的子工作（沒結束、不是停在收尾），照編號排。
    pub fn children(&self, job: JobId, run: u64) -> Result<Vec<JobId>, StoreError> {
        self.child_ids(job, run, &format!("AND {}", child_busy("jobs")))
    }

    /// 這件工作第 `run` 次執行底下的每一件，含做完、放棄、停在收尾、讀不出來的，照編號排。
    pub fn all_children(&self, job: JobId, run: u64) -> Result<Vec<JobId>, StoreError> {
        self.child_ids(job, run, "")
    }

    /// `only` 是接在後面的條件，空字串就是全部。
    fn child_ids(&self, job: JobId, run: u64, only: &str) -> Result<Vec<JobId>, StoreError> {
        let sql = format!(
            "SELECT id FROM jobs WHERE parent_job = ?1 AND parent_run = ?2 {only} ORDER BY id"
        );
        let run = run_int(run)?;
        let mut stmt = self.conn.prepare(&sql)?;
        let ids = stmt
            .query_map(rusqlite::params![job, run], |r| r.get(0))?
            .collect::<Result<Vec<JobId>, _>>()?;
        Ok(ids)
    }

    /// 全部在等子工作的工作（開著的格子不列：它只有核准才往下，巡查不推），照編號排，連同那一次執行的子工作件數、還沒結束的、取消的。
    /// 去處讀不懂、執行編號讀不出來的跳過（它們讀的時候會標成讀不出來）。
    pub fn waiting_parents(&self) -> Result<Vec<WaitingParent>, StoreError> {
        let sql = format!(
            "SELECT p.id, p.run, p.place, p.started, count(c.id), \
             count(CASE WHEN c.id IS NOT NULL AND {open} THEN 1 END), \
             count(CASE WHEN c.status = 'cancelled' THEN 1 END) \
             FROM jobs p LEFT JOIN jobs c ON c.parent_job = p.id AND c.parent_run = p.run \
             WHERE p.status = 'waiting_children' \
             AND json_extract(p.state, '$.status.open') IS NOT 1 GROUP BY p.id ORDER BY p.id",
            open = child_busy("c")
        );
        let mut stmt = self.conn.prepare(&sql)?;
        let raws = stmt
            .query_map([], |r| {
                Ok((
                    r.get::<_, JobId>(0)?,
                    r.get::<_, Option<i64>>(1)?,
                    r.get::<_, String>(2)?,
                    r.get::<_, i64>(3)?,
                    (
                        r.get::<_, i64>(4)?,
                        r.get::<_, i64>(5)?,
                        r.get::<_, i64>(6)?,
                    ),
                ))
            })?
            .collect::<Result<Vec<_>, _>>()?;
        let count = |n: i64| u32::try_from(n).unwrap_or(u32::MAX);
        Ok(raws
            .into_iter()
            .filter_map(|(job, run, place, started, (total, open, cancelled))| {
                Some(WaitingParent {
                    job,
                    run: u64::try_from(run?).ok()?,
                    place: Place::parse(&place)?,
                    started: started == 1,
                    total: count(total),
                    open: count(open),
                    cancelled: count(cancelled),
                })
            })
            .collect())
    }

    /// 同一個專案真的在做的工作（`busy_sql`），扣掉 `job` 自己，照編號排：（編號, 標題）。交剩下的事的那格題目列這幾件。
    pub fn others_busy(
        &self,
        job: JobId,
        project: &str,
    ) -> Result<Vec<(JobId, String)>, StoreError> {
        let sql = format!(
            "SELECT id, title FROM jobs WHERE project = ?1 AND id <> ?2 AND {} ORDER BY id",
            busy_sql("jobs")
        );
        let mut stmt = self.conn.prepare(&sql)?;
        let rows = stmt.query_map(params![project, job], |r| Ok((r.get(0)?, r.get(1)?)))?;
        Ok(rows.collect::<Result<_, _>>()?)
    }

    /// 程式現在可以接手的剩事（收進小事清單、或開成小修等著），照編號排。
    pub fn leftovers_to_open(&self) -> Result<Vec<i64>, StoreError> {
        let sql = format!(
            "SELECT l.id FROM leftovers l JOIN jobs s ON s.id = l.job_id \
             WHERE {} AND l.kind IN ('later', 'ai') ORDER BY l.id",
            leftovers::opening_sql("l", "s"),
        );
        let mut stmt = self.conn.prepare(&sql)?;
        let rows = stmt.query_map([], |r| r.get(0))?;
        Ok(rows.collect::<Result<_, _>>()?)
    }

    /// 小事清單現在可以開一批的專案。
    pub fn chores_ready(&self, now: Millis) -> Result<Vec<String>, StoreError> {
        chores::ready(&self.conn, now)
    }

    /// 小事清單上還沒清掉的，照專案、號碼排。
    pub fn chores(&self, now: Millis) -> Result<Vec<super::ChoreRow>, StoreError> {
        chores::list(&self.conn, now)
    }

    /// 給寫交接的 AI 認同一件用：同專案清單上還沒清掉（與最近用指令拿掉）、不在工作 `job` 這一批的（號, 內容）。
    pub fn chores_to_match(
        &self,
        now: Millis,
        job: JobId,
        project: &str,
    ) -> Result<Vec<(i64, String)>, StoreError> {
        chores::told(&self.conn, now, job, project, false)
    }

    /// 給寫交接的 AI 看的：要改的檔在別的專案時能歸到哪幾個、那邊清單上有什麼、哪些字不能寫；沒有能歸的是空的。
    pub fn chores_elsewhere(
        &self,
        now: Millis,
        job: JobId,
        project: &str,
    ) -> Result<Option<super::Elsewhere>, StoreError> {
        chore_home::elsewhere(&self.conn, now, job, project)
    }

    /// 工作 `job` 是小事湊成的一批時，還歸它管的每一件（號, 內容）；不是就是空的。
    pub fn chores_in(&self, job: JobId) -> Result<Vec<(i64, String)>, StoreError> {
        chores::told(&self.conn, Millis::MAX, job, "-", true)
    }

    /// 停在收尾的這件，程式會接手的剩事現在為什麼沒去做；沒什麼擋著回 `None`。
    fn why_not_opening(&self, job: JobId) -> Result<Option<String>, StoreError> {
        let sql = format!(
            "SELECT {} FROM jobs s WHERE s.id = ?1 AND {}",
            leftovers::can_open_from("s"),
            wrapping("s"),
        );
        let ready: Option<bool> = (self.conn.query_row(&sql, [job], |r| r.get(0))).optional()?;
        Ok((ready == Some(false)).then(|| format!("工作 {job} 放回本週、按開始之後才會開")))
    }

    /// 一件工作剩下的事，照交的先後，處理過的也在。
    pub fn leftovers(&self, job: JobId) -> Result<Vec<super::LeftoverRow>, StoreError> {
        self.leftover_rows("l.job_id = ?1", job)
    }

    /// 一件工作最近那份清單列的（換掉的舊清單不算）；結論還沒收掉的也給，帶使用者看結論時要一起看。
    pub fn leftovers_now(&self, job: JobId) -> Result<Vec<super::LeftoverRow>, StoreError> {
        self.leftover_rows(&format!("l.job_id = ?1 AND {LATEST}"), job)
    }

    /// `since` 之後人關掉的剩事：劃掉的，與人記成做好了的。程式記成做好了的不給：收進小事清單、
    /// 小事那批交回來說沒做成而放回清單的（`chore_id` 是空的），都還在清單上、拿不回來。
    /// 結論還沒收掉的工作列的先不給。
    pub fn leftovers_closed(&self, since: Millis) -> Result<Vec<super::LeftoverRow>, StoreError> {
        let at = conclusion::later("l.settled_at", "s");
        let only = format!(
            "(l.state = 'dropped' OR (l.state = 'done' AND l.chore_id IS NULL AND l.actor IS NOT 'program')) \
             AND {at} >= ?1 AND {LATEST}"
        );
        self.without_open_conclusions(self.leftover_rows(&only, since)?, &mut BTreeMap::new())
    }

    /// 剩下的事一塊一塊：帶塊號是那一塊（談完的也給），沒帶是還沒談完的（裡面有一件還沒有結果）。
    /// 沒帶塊號時，結論還沒收掉的工作列的先不給；拿掉之後沒有還沒結果的，整塊不給。
    pub fn blocks(&self, one: Option<i64>) -> Result<Vec<super::BlockRow>, StoreError> {
        let sql = format!(
            "SELECT id, project, name, why, alone, talk, talked_at FROM blocks b \
             WHERE id = ?1 OR (?1 IS NULL AND EXISTS (SELECT 1 FROM leftovers l \
             LEFT JOIN jobs m ON m.id = l.became_job WHERE l.block_id = b.id AND {})) ORDER BY id",
            live_sql()
        );
        let mut stmt = self.conn.prepare(&sql)?;
        let rows = stmt.query_map([one], |r| {
            let (talk, at): (Option<String>, Option<Millis>) = (r.get(5)?, r.get(6)?);
            Ok(super::BlockRow {
                id: r.get(0)?,
                project: r.get(1)?,
                name: r.get(2)?,
                why: r.get(3)?,
                alone: r.get(4)?,
                talk: talk.zip(at),
                items: Vec::new(),
            })
        })?;
        let mut blocks: Vec<super::BlockRow> = rows.collect::<Result<_, _>>()?;
        for b in &mut blocks {
            b.items = self.leftover_rows(&format!("l.block_id = ?1 AND {LATEST}"), b.id)?;
        }
        if one.is_some() {
            return Ok(blocks);
        }
        let mut asked = BTreeMap::new();
        let mut out = Vec::new();
        for mut b in blocks {
            let all = b.items.len();
            b.items = self.without_open_conclusions(b.items, &mut asked)?;
            if b.items.len() == all || b.items.iter().any(|l| l.live) {
                out.push(b);
            }
        }
        Ok(out)
    }

    /// 專案 `project` 新的剩事可以併進去的塊，給寫交接的 AI 挑：名字、理由、裡面還沒有結果的每一件。
    /// 使用者拿出來過的不列。
    pub fn blocks_to_join(&self, project: &str) -> Result<Vec<(i64, String)>, StoreError> {
        let joins = |b: super::BlockRow| {
            let why = b.why.map(|w| format!("（{w}）")).unwrap_or_default();
            let live = b.items.iter().filter(|l| l.live);
            let live: Vec<String> = live.map(|l| leftovers::one_line(&l.what)).collect();
            (
                b.id,
                format!(
                    "{}{why}。裡面有：{}",
                    leftovers::one_line(&b.name),
                    live.join("；")
                ),
            )
        };
        let all = self.blocks(None)?.into_iter();
        Ok(all
            .filter(|b| b.project == project && !b.alone)
            .map(joins)
            .collect())
    }

    /// `only` 是 SQL 條件，`l` 是 `leftovers`、`?1` 是 `id`。
    fn leftover_rows(&self, only: &str, id: i64) -> Result<Vec<super::LeftoverRow>, StoreError> {
        let sql = format!(
            "SELECT l.id, l.what, l.why, l.kind, l.kind_why, l.advice, l.drop_as, l.by_job, b.title, \
             l.doubt, l.state, l.became_job, m.title, l.how, l.said, l.actor, l.note, \
             l.kind IN ('ai', 'later') AND l.state = 'open' AND l.yours = 0, l.go, l.looks > 0 AND l.go IS NULL, \
             l.job_id, s.title, {}, {}, l.chore_id, \
             (SELECT {} FROM chores WHERE chores.id = l.chore_id), l.other_project, \
             l.id IN (SELECT id FROM leftovers WHERE {}) \
             FROM leftovers l JOIN jobs s ON s.id = l.job_id \
             LEFT JOIN jobs b ON b.id = l.by_job LEFT JOIN jobs m ON m.id = l.became_job \
             WHERE {only} ORDER BY l.job_id, l.run, l.n",
            live_sql(),
            stuck_sql(),
            chores::OVER,
            leftovers::settleable()
        );
        let mut stmt = self.conn.prepare(&sql)?;
        let named = |r: &Row, at: usize| -> rusqlite::Result<Option<(JobId, Option<String>)>> {
            let id: Option<JobId> = r.get(at)?;
            let title = r.get(at + 1)?;
            Ok(id.map(|id| (id, title)))
        };
        let rows = stmt.query_map([id], |r| {
            let waits: bool = r.get(17)?;
            let go: Option<bool> = r.get(18)?;
            let note: Option<String> = r.get(16)?;
            let looked: bool = r.get(19)?;
            let state: String = r.get(10)?;
            let alone = note.as_deref().filter(|_| go == Some(false));
            let (not_alone, not_made) = alone.map(leftovers::split_note).unzip();
            Ok(super::LeftoverRow {
                queue: None,
                other_project: r.get(26)?,
                chore: (r.get::<_, Option<i64>>(24)?)
                    .map(|n| Ok::<_, rusqlite::Error>((n, r.get(25)?)))
                    .transpose()?,
                from: (r.get(20)?, r.get(21)?),
                you: (state == "open" && !waits) || r.get(23)?,
                live: r.get(22)?,
                id: r.get(0)?,
                what: r.get(1)?,
                why: r.get(2)?,
                kind: r.get(3)?,
                kind_why: r.get(4)?,
                advice: r.get(5)?,
                drop_as: r.get(6)?,
                by_job: named(r, 7)?,
                doubt: r.get(9)?,
                state,
                became_job: named(r, 11)?,
                how: r.get(13)?,
                said: r.get(14)?,
                actor: r.get(15)?,
                not_alone: not_alone.map(str::to_string),
                not_made: not_made.flatten().map(str::to_string),
                note,
                looked,
                can_settle: r.get(27)?,
            })
        })?;
        let mut rows: Vec<super::LeftoverRow> = rows.collect::<Result<_, _>>()?;
        for l in rows.iter_mut().filter(|l| l.state == "open" && !l.you) {
            l.queue = self.why_not_opening(l.from.0)?;
        }
        Ok(rows)
    }

    /// 第 `step` 格派工時要不要請 AI 先看能不能自己做：程式從剩下的事開的，而且是表裡第一個 AI 格。
    pub fn checks_first(
        &self,
        job: JobId,
        table: &foreman_core::table::Table,
        step: usize,
    ) -> Result<bool, StoreError> {
        Ok(leftovers::first_ai(table) == Some(step) && leftovers::opened_alone(&self.conn, job)?)
    }

    /// 這件是程式從剩下的事開的、AI 看過說不該自己做：回原因，與程式接在後面的一句（`not_made`）。
    pub fn not_alone(&self, job: JobId) -> Result<Option<(String, Option<String>)>, StoreError> {
        let sql = "SELECT note FROM leftovers WHERE became_job = ?1 AND state = 'job' AND go = 0";
        let note: Option<String> = self.conn.query_row(sql, [job], |r| r.get(0)).optional()?;
        Ok(note.map(|note| {
            let (why, not_made) = leftovers::split_note(&note);
            (why.to_string(), not_made.map(str::to_string))
        }))
    }

    /// 因為這件在做而劃掉、現在還劃著的：（件號, 內容, 哪件工作剩下的）。這件放棄了才印。
    pub fn taken_by(&self, job: JobId) -> Result<Vec<(i64, String, JobId)>, StoreError> {
        let sql = format!(
            "SELECT id, what, job_id FROM leftovers WHERE by_job = ?1 AND {}",
            leftovers::TAKEN
        );
        let mut stmt = self.conn.prepare(&sql)?;
        let rows = stmt.query_map([job], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))?;
        Ok(rows.collect::<Result<_, _>>()?)
    }

    /// 變成工作 `job` 的剩事各是第幾件。人可以把好幾件登記成同一件工作。
    pub fn became_from(&self, job: JobId) -> Result<Vec<i64>, StoreError> {
        let sql = "SELECT id FROM leftovers WHERE became_job = ?1 AND state = 'job' ORDER BY id";
        let mut stmt = self.conn.prepare(sql)?;
        let rows = stmt.query_map([job], |r| r.get(0))?;
        Ok(rows.collect::<Result<_, _>>()?)
    }

    /// 第 `item` 件剩下的事是哪件工作剩下的；沒有那件回 `None`。
    pub fn leftover_source(&self, item: i64) -> Result<Option<JobId>, StoreError> {
        let sql = "SELECT job_id FROM leftovers WHERE id = ?1";
        Ok(self.conn.query_row(sql, [item], |r| r.get(0)).optional()?)
    }

    /// 一個表名登記的現行版（`trial` 為 true 時是試用版）：凍結內容、讀回的表、第幾版。
    /// 表名沒發布過、或要試用版而沒有，回 `None`。凍結內容讀不回來回 `BadSnapshot`。
    pub fn published(
        &self,
        name: &str,
        trial: bool,
    ) -> Result<Option<(Snapshot, Frozen, i64)>, StoreError> {
        let column = if trial { "trial" } else { "current" };
        let sql = format!(
            "SELECT v.version, v.fingerprint, s.body FROM tables t \
             JOIN table_versions v ON v.name = t.name AND v.version = t.{column} \
             JOIN snapshots s ON s.fingerprint = v.fingerprint WHERE t.name = ?1"
        );
        let row: Option<(i64, String, Vec<u8>)> = self
            .conn
            .query_row(&sql, [name], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))
            .optional()?;
        let Some((version, fingerprint, body)) = row else {
            return Ok(None);
        };
        let frozen = snapshot::thaw(&fingerprint, &body).map_err(StoreError::BadSnapshot)?;
        // thaw 過了就是 UTF-8：凍結內容是一行 JSON。
        let body = String::from_utf8(body).map_err(|e| StoreError::Db(e.to_string()))?;
        Ok(Some((Snapshot { fingerprint, body }, frozen, version)))
    }

    /// 這份凍結內容登記成哪個表名的第幾版；沒登記過（這一版之前開的、從沒發布過的表）回 `None`。
    pub fn version_of(&self, fingerprint: &str) -> Result<Option<(String, i64)>, StoreError> {
        Ok(self
            .conn
            .query_row(
                "SELECT name, version FROM table_versions WHERE fingerprint = ?1 \
                 ORDER BY name LIMIT 1",
                [fingerprint],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .optional()?)
    }

    /// 一個表名現在的（現行版, 試用版）；沒發布過是 `None`。
    pub fn table_state(&self, name: &str) -> Result<Option<(i64, Option<i64>)>, StoreError> {
        Ok(self
            .conn
            .query_row(
                "SELECT current, trial FROM tables WHERE name = ?1",
                [name],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .optional()?)
    }

    /// 這個表名的現行版、試用版，跟指紋是 `fingerprint` 的那份比起來怎樣；表名沒發布過是 `None`。
    pub fn table_mark(
        &self,
        name: &str,
        fingerprint: &str,
    ) -> Result<Option<TableMark>, StoreError> {
        let sql = "SELECT t.current, \
             (SELECT p.at FROM table_publishes p WHERE p.name = t.name AND p.role = 'current' ORDER BY p.id DESC LIMIT 1), \
             t.trial, v.version, \
             EXISTS (SELECT 1 FROM table_publishes p \
                     WHERE p.name = t.name AND p.role = 'current' AND p.version = v.version) \
             FROM tables t LEFT JOIN table_versions v ON v.name = t.name AND v.fingerprint = ?2 \
             WHERE t.name = ?1";
        let mark = |r: &rusqlite::Row| {
            Ok(TableMark {
                current: r.get(0)?,
                current_at: r.get(1)?,
                trial: r.get(2)?,
                this: r.get(3)?,
                was_current: r.get(4)?,
            })
        };
        Ok((self.conn.query_row(sql, [name, fingerprint], mark)).optional()?)
    }

    /// 每個發布過的表名：現行版、試用版，各自的格式號與還沒結束的工作件數。照表名排。
    pub fn tables(&self) -> Result<Vec<TableRow>, StoreError> {
        let mut stmt = self
            .conn
            .prepare("SELECT name, current, trial FROM tables ORDER BY name")?;
        let rows = stmt
            .query_map([], |r| {
                Ok((
                    r.get::<_, String>(0)?,
                    r.get::<_, i64>(1)?,
                    r.get::<_, Option<i64>>(2)?,
                ))
            })?
            .collect::<Result<Vec<_>, _>>()?;
        rows.into_iter()
            .map(|(name, current, trial)| {
                Ok(TableRow {
                    current: self.table_version(&name, current)?,
                    trial: trial.map(|t| self.table_version(&name, t)).transpose()?,
                    name,
                })
            })
            .collect()
    }

    fn table_version(&self, name: &str, version: i64) -> Result<TableVersion, StoreError> {
        let sql = format!(
            "SELECT v.fingerprint, s.body, \
             (SELECT count(*) FROM jobs j WHERE j.fingerprint = v.fingerprint AND {}) \
             FROM table_versions v JOIN snapshots s ON s.fingerprint = v.fingerprint \
             WHERE v.name = ?1 AND v.version = ?2",
            child_open("j.status")
        );
        let (fingerprint, body, open_jobs): (String, Vec<u8>, i64) =
            self.conn
                .query_row(&sql, rusqlite::params![name, version], |r| {
                    Ok((r.get(0)?, r.get(1)?, r.get(2)?))
                })?;
        let format = snapshot::thaw(&fingerprint, &body)
            .ok()
            .map(|f| f.table.format);
        Ok(TableVersion {
            version,
            format,
            open_jobs,
        })
    }

    /// 一個表名第 `version` 版的指紋；沒登記回 `None`。
    pub fn fingerprint_of(&self, name: &str, version: i64) -> Result<Option<String>, StoreError> {
        Ok(self
            .conn
            .query_row(
                "SELECT fingerprint FROM table_versions WHERE name = ?1 AND version = ?2",
                rusqlite::params![name, version],
                |r| r.get(0),
            )
            .optional()?)
    }

    /// 用這份凍結內容、還沒結束的工作，照編號排（給 `table diff`）。一件讀不出來只標那一件。
    pub fn unfinished_on(&self, fingerprint: &str) -> Result<Vec<Read>, StoreError> {
        let sql = format!(
            "SELECT {JOB_COLUMNS} FROM jobs WHERE fingerprint = ?1 AND {} ORDER BY id",
            child_open("status")
        );
        let mut stmt = self.conn.prepare(&sql)?;
        let raws = stmt
            .query_map([fingerprint], raw_row)?
            .collect::<Result<Vec<_>, _>>()?;
        raws.into_iter().map(|raw| self.read_one(raw)).collect()
    }

    /// 這個專案還沒合併、帶著工作單號碼的工作：（編號, 單號），照編號排。專案換到別的 repo 時提醒用。
    pub fn open_issues(&self, project: &str) -> Result<Vec<(JobId, i64)>, StoreError> {
        let sql = format!(
            "SELECT id, issue FROM jobs WHERE project = ?1 AND issue IS NOT NULL AND {} AND NOT {} ORDER BY id",
            child_open("status"),
            wrapping("jobs")
        );
        let mut stmt = self.conn.prepare(&sql)?;
        let rows = stmt.query_map([project], |r| Ok((r.get(0)?, r.get(1)?)))?;
        Ok(rows.collect::<Result<_, _>>()?)
    }

    /// 表名是 `name`、用的那份沒登記成任何一版（發布之前開的）、還沒結束的工作件數（給 `table diff` 另列一行）。
    /// 凍結內容讀不回來的不算（認不出表名）。
    pub fn unregistered(&self, name: &str) -> Result<i64, StoreError> {
        let sql = format!(
            "SELECT fingerprint, count(*) FROM jobs WHERE {} AND fingerprint NOT IN \
             (SELECT fingerprint FROM table_versions) GROUP BY fingerprint",
            child_open("status")
        );
        let mut stmt = self.conn.prepare(&sql)?;
        let groups = stmt
            .query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, i64>(1)?)))?
            .collect::<Result<Vec<_>, _>>()?;
        let mut total = 0;
        for (fingerprint, n) in groups {
            if self
                .frozen(&fingerprint)
                .is_ok_and(|f| f.table.name == name)
            {
                total += n;
            }
        }
        Ok(total)
    }

    /// 用這張表登記過的舊版（版號不在 `keep` 裡）、還沒結束的工作，與它用的版號，照編號排（給改版工作列出）。
    /// 一件讀不出來只標那一件。
    pub fn old_unfinished(&self, name: &str, keep: &[i64]) -> Result<Vec<(i64, Read)>, StoreError> {
        let sql = format!(
            "SELECT {}, v.version AS table_version FROM jobs j \
             JOIN table_versions v ON v.fingerprint = j.fingerprint AND v.name = ?1 \
             WHERE {} ORDER BY j.id",
            JOB_COLUMNS
                .split(", ")
                .map(|c| format!("j.{c}"))
                .collect::<Vec<_>>()
                .join(", "),
            child_open("j.status")
        );
        let mut stmt = self.conn.prepare(&sql)?;
        let raws = stmt
            .query_map([name], |r| {
                // 照欄名讀：版號接在 `JOB_COLUMNS` 後面，寫欄號的話那邊加一欄就讀錯。
                Ok((r.get::<_, i64>("table_version")?, raw_row(r)?))
            })?
            .collect::<Result<Vec<_>, _>>()?;
        raws.into_iter()
            .filter(|(v, _)| !keep.contains(v))
            .map(|(v, raw)| Ok((v, self.read_one(raw)?)))
            .collect()
    }

    /// 給人看的編號（`C1004`，拆好的，見 `codes::parse`）是哪件工作；沒有是 `None`。
    pub fn job_of_code(&self, code: super::codes::Code) -> Result<Option<JobId>, StoreError> {
        super::codes::job_of(&self.conn, code)
    }

    /// 這件給人看的編號；還沒編到是 `None`。
    pub fn code(&self, job: JobId) -> Result<Option<String>, StoreError> {
        super::codes::code_of(&self.conn, job)
    }

    /// 這張表每次發布的（第幾版, 做了什麼, 原因），照發布順序。
    pub fn publishes(&self, name: &str) -> Result<Vec<(i64, String, String)>, StoreError> {
        let mut stmt = self.conn.prepare(
            "SELECT version, role, why FROM table_publishes WHERE name = ?1 ORDER BY id",
        )?;
        let rows = stmt
            .query_map([name], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))?
            .collect::<Result<Vec<_>, _>>()?;
        Ok(rows)
    }

    /// 一件改版工作；不是改版工作回 `None`。
    pub fn upgrade(&self, job: JobId) -> Result<Option<UpgradeRow>, StoreError> {
        let sql = format!("SELECT {UPGRADE_COLUMNS} FROM upgrades WHERE job_id = ?1");
        Ok(self.conn.query_row(&sql, [job], upgrade_row).optional()?)
    }

    /// 全部改版工作，照編號排。
    pub fn upgrades(&self) -> Result<Vec<UpgradeRow>, StoreError> {
        let sql = format!("SELECT {UPGRADE_COLUMNS} FROM upgrades ORDER BY job_id");
        let mut stmt = self.conn.prepare(&sql)?;
        let rows = stmt
            .query_map([], upgrade_row)?
            .collect::<Result<Vec<_>, _>>()?;
        Ok(rows)
    }

    /// 讀出來的這件是不是改版工作、停在「先看 AI 怎麼判」那關：只有這時編輯器裡的 AI 按得了核准、退回。
    pub fn at_upgrade_look(&self, r: &Readable) -> Result<bool, StoreError> {
        let at = (r.table.as_ref()).is_some_and(|t| super::upgrade_look(t, &r.row.job.status));
        Ok(at && self.upgrade(r.row.id)?.is_some())
    }

    /// 改版工作 `upgrade` 裡拿不準、還沒選做法的件數（規則見 `undecided`）。
    pub fn undecided(&self, upgrade: JobId) -> Result<i64, StoreError> {
        undecided(&self.conn, upgrade)
    }

    /// 回報：最近 `since` 之後寫的，加上更早但還沒看的，照時間新的在前。
    pub fn reports(&self, since: Millis) -> Result<Vec<ReportRow>, StoreError> {
        let mut stmt = self.conn.prepare(
            "SELECT id, job_id, title, gist, body, at, seen_at FROM reports \
             WHERE at >= ?1 OR seen_at IS NULL ORDER BY at DESC, id DESC",
        )?;
        let rows = stmt
            .query_map([since], report_row)?
            .collect::<Result<Vec<_>, _>>()?;
        Ok(rows)
    }

    /// 一則回報；沒有這則回 `None`。
    pub fn report(&self, id: i64) -> Result<Option<ReportRow>, StoreError> {
        Ok(self
            .conn
            .query_row(
                "SELECT id, job_id, title, gist, body, at, seen_at FROM reports WHERE id = ?1",
                [id],
                report_row,
            )
            .optional()?)
    }

    /// 改版工作 `upgrade` 留下、還要再判一輪的舊工作（規則見 `again_targets`）。
    pub fn again_targets(&self, upgrade: JobId) -> Result<Vec<JobId>, StoreError> {
        again_targets(&self.conn, upgrade)
    }

    /// 補改版工作 `upgrade` 的那件補判；沒開是 `None`。
    pub fn again_by(&self, upgrade: JobId) -> Result<Option<JobId>, StoreError> {
        Ok(self
            .conn
            .query_row(
                "SELECT job_id FROM upgrades WHERE again_of = ?1 ORDER BY job_id LIMIT 1",
                [upgrade],
                |r| r.get(0),
            )
            .optional()?)
    }

    /// 同一張表、編號比 `upgrade` 大、還沒結束的改版工作裡編號最小的（規則見 `newer_upgrade`）。
    pub fn newer_upgrade(&self, upgrade: JobId) -> Result<Option<JobId>, StoreError> {
        newer_upgrade(&self.conn, upgrade)
    }

    /// 改版工作列出的每件，照工作編號排。`failed_at` 讀不懂回 `BadState`。
    pub fn upgrade_items(&self, job: JobId) -> Result<Vec<ItemRow>, StoreError> {
        let mut stmt = self.conn.prepare(
            "SELECT target, from_version, from_fp, listed, cell, verdict, back_to, reason, choices, \
             failed_at, problem, outcome, switch_id, picked, again, kept_by_you, picked_by_editor FROM upgrade_items \
             WHERE upgrade = ?1 \
             ORDER BY target",
        )?;
        let rows = stmt
            .query_map([job], |r| {
                Ok((
                    ItemRow {
                        target: r.get(0)?,
                        from_version: r.get(1)?,
                        from_fp: r.get(2)?,
                        listed: r.get(3)?,
                        cell: r.get(4)?,
                        verdict: r.get(5)?,
                        back_to: r.get(6)?,
                        reason: r.get(7)?,
                        choices: r.get(8)?,
                        failed_at: Vec::new(),
                        problem: r.get(10)?,
                        outcome: r.get(11)?,
                        switch_id: r.get(12)?,
                        picked: r.get(13)?,
                        picked_by_editor: r.get::<_, i64>(16)? == 1,
                        again: r.get::<_, i64>(14)? == 1,
                        kept_by_you: r.get::<_, i64>(15)? == 1,
                    },
                    r.get::<_, String>(9)?,
                ))
            })?
            .collect::<Result<Vec<_>, _>>()?;
        rows.into_iter()
            .map(|(mut row, failed)| {
                row.failed_at =
                    serde_json::from_str(&failed).map_err(|e| StoreError::BadState {
                        job,
                        detail: format!("改版的工作 {} 的 failed_at：{e}", row.target),
                    })?;
                Ok(row)
            })
            .collect()
    }

    /// 一筆換版紀錄被換回了沒：換回了回換回那筆寫的原因，沒有（或沒這筆）回 `None`。
    pub fn undone(&self, switch_id: i64) -> Result<Option<String>, StoreError> {
        Ok(self
            .conn
            .query_row(
                "SELECT u.why FROM job_switches s JOIN job_switches u ON u.id = s.undone_by \
                 WHERE s.id = ?1",
                [switch_id],
                |r| r.get(0),
            )
            .optional()?)
    }

    /// 這件最近一次換版是哪件改版工作換的；沒換過、最近一次是你手動換或換回的回 `None`。
    pub fn last_switched_by(&self, job: JobId) -> Result<Option<JobId>, StoreError> {
        Ok(self
            .conn
            .query_row(
                "SELECT upgrade FROM upgrade_items WHERE target = ?1 \
                 AND switch_id = (SELECT max(id) FROM job_switches WHERE job_id = ?1)",
                [job],
                |r| r.get(0),
            )
            .optional()?)
    }

    /// 讀出凍結的內容再驗一次、讀回成表與檔。
    pub fn frozen(&self, fingerprint: &str) -> Result<Frozen, StoreError> {
        let body: Option<Vec<u8>> = self
            .conn
            .query_row(
                "SELECT body FROM snapshots WHERE fingerprint = ?1",
                [fingerprint],
                |r| r.get(0),
            )
            .optional()?;
        let body = body.ok_or_else(|| StoreError::NoSuchSnapshot(fingerprint.to_string()))?;
        snapshot::thaw(fingerprint, &body).map_err(StoreError::BadSnapshot)
    }

    /// 一件工作讀到底：驗父工作兩欄 → 轉狀態 → 讀要等的 →（做完、取消到此為止；做完的另讀一次表
    /// 只為進度格，讀壞不連累）→ 讀回凍結的表 → 讀沒答的題 → 算要不要你出手、進度格、等不等你按開始。
    /// 這件自己的錯（`BadState`、`BadSnapshot`、`NoSuchSnapshot`）放進 `Read::Unreadable`；
    /// 資料庫本身的錯往外回，那是後端壞了，不是這一件壞了。
    fn read_one(&self, mut raw: RawRow) -> Result<Read, StoreError> {
        raw.code = super::codes::code_of(&self.conn, raw.id)?;
        match self.readable(&raw) {
            Ok(r) => Ok(Read::Ok(Box::new(r))),
            Err(
                e @ (StoreError::BadState { .. }
                | StoreError::BadSnapshot(_)
                | StoreError::NoSuchSnapshot(_)),
            ) => Ok(Read::Unreadable(Box::new(raw.unreadable(e)))),
            Err(e) => Err(e),
        }
    }

    #[expect(
        clippy::too_many_lines,
        reason = "資料檔的一列逐欄讀成一件工作，每一欄讀不出來都要說是哪一件"
    )]
    fn readable(&self, raw: &RawRow) -> Result<Readable, StoreError> {
        let id = raw.id;
        let bad = |detail: String| StoreError::BadState { job: id, detail };
        let parent = parent(id, raw.parent_job, raw.parent_step)?;
        let batch = batch(id, parent.is_some(), raw.parent_run, raw.parent_index)?;
        let place =
            Place::parse(&raw.place).ok_or_else(|| bad(format!("不認得的去處 {}", raw.place)))?;
        let job: Job = serde_json::from_str(&raw.state).map_err(|e| bad(e.to_string()))?;
        let mut stmt = self
            .conn
            .prepare("SELECT waits_for FROM job_waits WHERE job_id = ?1 ORDER BY waits_for")?;
        let waits = stmt
            .query_map([id], |r| r.get(0))?
            .collect::<Result<Vec<JobId>, _>>()?;
        let done = matches!(job.status, Status::Done | Status::Cancelled);
        let row = JobRow {
            id,
            version: raw.version,
            project: raw.project.clone(),
            title: raw.title.clone(),
            fingerprint: raw.fingerprint.clone(),
            job,
            waits,
            not_before: raw.not_before,
            waiting_since: raw.waiting_since,
            parent,
            batch,
            moved_from: raw.moved_from.clone(),
            place,
            place_since: raw.place_since,
            started: raw.started == 1,
            created_at: raw.created_at,
            updated_at: raw.updated_at,
            stream: raw.stream.clone(),
            dropped_reason: raw.dropped_reason.clone(),
            merged_into: raw.merged_into,
            purpose: raw.purpose.clone(),
            about: raw.about.clone(),
            risk_why: raw.risk_why.clone(),
            issue: raw.issue,
            depth: raw.depth.clone(),
            work_type: raw.work_type.clone(),
            came_from: raw.came_from,
            code: raw.code.clone(),
        };
        // 判等你不讀回表：做完、取消的不會再等你，讀回壞掉的表只會讓早就收掉的工作一起冒出讀不出來。
        // 做完的只為進度格另讀一次，讀壞了進度格空著、那件照樣讀得出來；讀了也不放進 `table`
        // （有表代表這件照表判等你、收回應，`show` 也靠它是 `None` 才自己補讀）。
        if done {
            let progress = match row.job.status {
                Status::Done => match self.frozen(&row.fingerprint) {
                    Ok(f) => progress(&f.table, &row.job),
                    Err(StoreError::BadSnapshot(_) | StoreError::NoSuchSnapshot(_)) => None,
                    Err(e) => return Err(e),
                },
                Status::Cancelled => None,
                // 其他狀態不會進這段（`done` 只含上面兩種）；不寫 `_`，狀態多一種時這裡編不過。
                Status::Pending
                | Status::Ready { .. }
                | Status::Running { .. }
                | Status::WaitingYou { .. }
                | Status::WaitingChildren { .. }
                | Status::Halted { .. } => None,
            };
            return Ok(Readable {
                row,
                table: None,
                you: None,
                progress,
                waiting_start: false,
                wrap_up: None,
            });
        }
        let table = self.frozen(&row.fingerprint)?.table;
        // 停的格子不在表裡（只有手改過的工作會這樣）：照表試收哪幾種會說能做、真的送卻被拒，所以標讀不出來。
        if let Some(step) = step_of(&row.job.status)
            && step >= table.steps.len()
        {
            let n = table.steps.len();
            return Err(bad(format!(
                "停在第 {step} 格（從 0 算），步驟表只有 {n} 格"
            )));
        }
        let open = self.open_questions(id)?;
        let asked: Vec<OpenQuestion> = open.iter().map(|(q, _)| *q).collect();
        let all_done = wake::all_done_since(&self.conn, id, &row.job)?;
        let you = match needs_you(&table, &row.job, &asked, all_done.is_some()) {
            None => None,
            Some(need) => {
                if let Waiting::MissingFact { fact, ty: None } = &need.waiting {
                    // 畫面格式的 missing_fact.type 一定有值；只有手改過的工作會走到這裡，補了也會被拒。
                    return Err(bad(format!("缺的資料 {fact} 步驟表沒宣告")));
                }
                let since = match &need.waiting {
                    Waiting::Choose { questions } => open
                        .iter()
                        .filter(|(q, _)| questions.contains(&q.id))
                        .map(|(_, at)| *at)
                        .min(),
                    Waiting::AllDone => all_done,
                    _ => row.waiting_since,
                };
                // 停下出錯、另一個 AI 還在查：查完可能由程式自己處理的，藏到查原因那列的「最晚」為止（`checkup::hidden_until`）。
                let hidden = match &need.waiting {
                    Waiting::Failed { .. } => checkup::hidden_until(
                        &self.conn,
                        id,
                        &row.job.status,
                        &table,
                        row.place,
                        row.started,
                    ),
                    _ => None,
                };
                Some(You {
                    need,
                    since,
                    hidden,
                })
            }
        };
        let progress = progress(&table, &row.job);
        let waiting_start = waiting_start(&table, &row.job);
        let wrap_up = match &row.job.status {
            Status::WaitingYou {
                why: Why::WrapUp, ..
            } => Some(leftovers::wrap_up(&self.conn, id)?),
            _ => None,
        };
        Ok(Readable {
            row,
            table: Some(table),
            you,
            progress,
            waiting_start,
            wrap_up,
        })
    }

    /// 到時（`due_at` 不晚於 `now`）還沒結束的等 10 秒選擇，舊的在前（巡查每輪結尾送出）。
    pub fn held_due(&self, now: Millis) -> Result<Vec<super::snap::HeldRow>, StoreError> {
        let mut stmt = self.conn.prepare(
            "SELECT job_id, id, slot, press, at, due_at FROM held \
             WHERE ended IS NULL AND due_at <= ?1 ORDER BY due_at, id",
        )?;
        let rows = stmt.query_map([now], super::snap::held_row)?;
        Ok(rows.collect::<Result<_, _>>()?)
    }

    /// 過期要處理的題，（工作, 題號），舊的在前（巡查每輪結尾逐題送 `QuestionWrite::Due`，寫入那邊再驗一次）：
    /// 還沒答、沒按〔再討論〕、`due_at` 不晚於 `now`、是那件現在這次執行問的；而且
    /// 退得掉的：沒有還在等 10 秒的〔選項〕、也不是 1 分鐘內剛被〔復原〕或送不出去（給人改選的時間）；
    /// 退不掉的：晚點提醒是在期限之前按的（清掉讓卡回到等你清單，之後再按就不會再列出來）。
    pub fn questions_due(&self, now: Millis) -> Result<Vec<(JobId, i64)>, StoreError> {
        let mut stmt = self.conn.prepare(
            "SELECT q.job_id, q.id FROM questions q JOIN jobs j ON j.id = q.job_id AND j.run = q.run \
             WHERE q.answer IS NULL AND q.rediscuss_at IS NULL AND q.due_at <= ?1 \
             AND NOT EXISTS (SELECT 1 FROM waits w WHERE w.job_id = q.job_id) \
             AND ((q.undoable = 1 AND NOT EXISTS (SELECT 1 FROM held h WHERE h.slot = 'question:' || q.id \
                   AND (h.ended IS NULL OR (h.ended IN ('undone', 'refused') AND h.ended_at > ?2)))) \
               OR (q.undoable = 0 AND EXISTS (SELECT 1 FROM snoozes s WHERE s.job_id = q.job_id \
                   AND s.pressed_at < q.due_at))) \
             ORDER BY q.due_at, q.id",
        )?;
        let rows = stmt.query_map(
            rusqlite::params![now, now.saturating_sub(super::RECHOOSE_MS)],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )?;
        Ok(rows.collect::<Result<_, _>>()?)
    }

    /// 這件工作標了優先沒（巡查排等電腦的隊伍時問，`worker/queue.rs`）。
    pub fn prioritized(&self, job: JobId) -> Result<bool, StoreError> {
        let sql = "SELECT EXISTS (SELECT 1 FROM priority WHERE job_id = ?1)";
        Ok(self.conn.query_row(sql, [job], |r| r.get(0))?)
    }

    /// 這件工作你說過、還沒送到 AI 的話，舊的在前（巡查寫 `say/` 檔、組派工單時帶）。
    pub fn unsent_chat(&self, job: JobId) -> Result<Vec<super::chat::ChatLine>, StoreError> {
        super::chat::unsent(&self.conn, job)
    }

    /// 這件工作的整段對話（新首頁〔對話〕分頁）。
    pub fn chat_of(&self, job: JobId) -> Result<Vec<super::chat::ChatRow>, StoreError> {
        super::chat::of_job(&self.conn, job)
    }

    /// 這件工作裡 AI 被擋下的每一筆動作，照執行與先後（`job show` 插進歷史）。
    pub fn denials(&self, job: JobId) -> Result<Vec<super::denials::DeniedRow>, StoreError> {
        super::denials::of_job(&self.conn, job)
    }

    /// 這件工作裡 AI 派過的每一個小幫手，照執行與第幾個（`job show` 插進歷史）。
    pub fn helpers(&self, job: JobId) -> Result<Vec<super::helpers::HelperRow>, StoreError> {
        super::helpers::of_job(&self.conn, job)
    }

    /// 這件工作裡 AI 共被擋下幾次，與最近 `limit` 筆，新的在前（新首頁的面板）。
    pub fn denials_recent(
        &self,
        job: JobId,
        limit: u32,
    ) -> Result<(u64, Vec<super::denials::DeniedRow>), StoreError> {
        super::denials::recent_of_job(&self.conn, job, limit)
    }

    /// 這件工作第 `step` 格第 `entry` 次進格時問過、已經答了的題，照問的順序（給答完那次的派工單）。
    /// 同一次進格可能問過好幾輪（答完又問），全部都給；選項讀不懂（只有手改資料檔）的那題，選了哪個照 key 寫。
    /// 退回後重新進格是新的一次，上一次進格的答案不帶（拿掉比 `entry` tests/questions_flow.rs 的 `a_rejected_step_starts_over_without_the_old_answers` 會紅）。
    pub fn answered_in(
        &self,
        job: JobId,
        step: usize,
        entry: u32,
    ) -> Result<Vec<super::said::Answered>, StoreError> {
        let mut stmt = self.conn.prepare(
            // 怎麼答的照列推（字見 `store/mod.rs` 的常數）：改選過 → chosen、沿用 → kept、當場照建議 → auto、其他照 answered_as。
            "SELECT q.question, q.context, q.options, q.answer, CASE WHEN q.was IS NOT NULL THEN 'chosen' \
             WHEN q.kept_from IS NOT NULL THEN ?4 WHEN q.auto_at IS NOT NULL THEN ?5 ELSE coalesce(q.answered_as, 'chosen') END \
             FROM questions q JOIN runs r ON r.job_id = q.job_id AND r.run = q.run \
             WHERE q.job_id = ?1 AND r.step = ?2 AND r.entry = ?3 AND q.answer IS NOT NULL \
             ORDER BY q.id",
        )?;
        let step = super::apply::sql_int(step)?;
        let rows = stmt.query_map(
            rusqlite::params![job, step, entry, super::HOW_KEPT, super::HOW_AUTO],
            |r| {
                Ok((
                    r.get::<_, String>(0)?,
                    r.get::<_, Option<String>>(1)?,
                    r.get::<_, Option<String>>(2)?,
                    r.get::<_, String>(3)?,
                    r.get::<_, String>(4)?,
                ))
            },
        )?;
        let mut out = Vec::new();
        for row in rows {
            let (text, context, options, key, how) = row?;
            let picked = picked(options.as_deref(), &key);
            out.push(super::said::Answered {
                text,
                context,
                key,
                picked,
                how,
            });
        }
        Ok(out)
    }

    /// 這件 AI 先替使用者選的題，給第 `step` 格第 `entry` 次進格的派工單（`picks::for_order`）。
    pub fn picks_for_order(
        &self,
        job: JobId,
        step: usize,
        entry: u32,
    ) -> Result<Vec<super::said::Picked>, StoreError> {
        super::picks::for_order(&self.conn, job, step, entry)
    }

    /// 開著、`since` 早於 `before` 的「等 10 秒送不出去」提醒有幾則（有才叫寫入那邊收）。
    pub fn old_held_alerts(&self, before: Millis) -> Result<i64, StoreError> {
        Ok(self.conn.query_row(
            "SELECT count(*) FROM alerts WHERE kind = ?1 AND cleared_at IS NULL AND since < ?2",
            rusqlite::params![super::ALERT_HELD_REFUSED, before],
            |r| r.get(0),
        )?)
    }

    /// 這件工作還沒答的題，帶被問的時間。執行編號是負的回 `BadState`。
    fn open_questions(&self, job: JobId) -> Result<Vec<(OpenQuestion, Millis)>, StoreError> {
        let mut stmt = self.conn.prepare(
            "SELECT id, run, asked_at FROM questions WHERE job_id = ?1 AND answer IS NULL ORDER BY id",
        )?;
        let raws = stmt
            .query_map([job], |r| {
                Ok((
                    r.get::<_, i64>(0)?,
                    r.get::<_, i64>(1)?,
                    r.get::<_, i64>(2)?,
                ))
            })?
            .collect::<Result<Vec<_>, _>>()?;
        raws.into_iter()
            .map(|(id, run, at)| {
                let run = u64::try_from(run).map_err(|_| StoreError::BadState {
                    job,
                    detail: format!("題目 {id} 的執行編號是負的：{run}"),
                })?;
                Ok((OpenQuestion { id, run }, at))
            })
            .collect()
    }
}

/// 選的那個選項的字；選項讀不懂、找不到時照 `key` 寫。
pub(super) fn picked(options: Option<&str>, key: &str) -> String {
    let options: Vec<super::said::SaidOption> = options
        .and_then(|o| serde_json::from_str(o).ok())
        .unwrap_or_default();
    (options.iter().find(|o| o.key == key)).map_or_else(|| key.to_string(), |o| o.text.clone())
}

/// 好幾件工作的編號，給 SQL 的 `json_each` 一次收。
pub(super) fn ids_json(ids: &[JobId]) -> String {
    serde_json::Value::from(ids).to_string()
}

/// 這件第 `step` 格是 AI 還是程式做的；格子對不上表、或不是這兩種，回 `None`（不知道）。
fn is_ai(read: &Readable, step: usize) -> Option<bool> {
    match read.table.as_ref()?.steps.get(step)?.body {
        Body::Ai { .. } => Some(true),
        Body::Program { .. } => Some(false),
        Body::Gate { .. } | Body::Children { .. } => None,
    }
}

impl Read {
    pub fn id(&self) -> JobId {
        match self {
            Read::Ok(r) => r.row.id,
            Read::Unreadable(u) => u.id,
        }
    }
}

/// 這幾件提到的別件工作（誰開的、併進哪件、在等哪幾件）：它們的標題要另外查。
pub fn mentioned(reads: &[Read]) -> Vec<JobId> {
    let mut ids = Vec::new();
    for read in reads {
        match read {
            Read::Ok(r) => {
                ids.extend(r.row.parent.map(|(id, _)| id));
                ids.extend(r.row.merged_into);
                ids.extend(r.row.came_from);
                ids.extend(&r.row.waits);
            }
            Read::Unreadable(u) => ids.extend([u.parent_job, u.merged_into].into_iter().flatten()),
        }
    }
    ids
}

/// 讀得出來的一件，AI 現在在不在（規則見 `ai_now`）。`open` 是它還沒結束的那次執行；
/// 編號跟狀態裡的不一樣就當沒有。一次組很多件時用這支，不必每件再查。
pub fn ai_of(read: &Readable, open: Option<&RunRow>, now: Millis) -> AiNow {
    let status = &read.row.job.status;
    let Status::Running { step, run } = *status else {
        return ai_now(status, None, None, now);
    };
    let open = open.filter(|r| r.run == run);
    ai_now(status, is_ai(read, step), open, now)
}

/// AI 現在在不在。照順序：
/// 1. 工作不是在跑：不在；`since` 空（離開在跑那次寫入加了版本號，`updated_at` 已經記了時間）。
/// 2. 在跑的是程式格子：在（控制程式自己在做，不看工人）；`since` 空（進格那次寫入記了時間）。
/// 3. 不知道這一格是 AI 還是程式（`is_ai` 空，表讀不回來）：不知道。
/// 4. 沒有這次執行的列、或還沒借出：不知道。
/// 5. 標成不在：不在，從標成不在那一刻起。
/// 6. 期限過了：不在，從期限那一刻起（巡查確認工人是不是真的停了的這段時間，畫面看到的是不在）。
/// 7. 其他：在，從最後一次翻成在起。
pub fn ai_now(status: &Status, is_ai: Option<bool>, run: Option<&RunRow>, now: Millis) -> AiNow {
    let answer = |running, since| AiNow { running, since };
    if !matches!(status, Status::Running { .. }) {
        return answer(Some(false), None);
    }
    match is_ai {
        Some(false) => return answer(Some(true), None),
        None => return answer(None, None),
        Some(true) => {}
    }
    let Some(r) = run else {
        return answer(None, None);
    };
    match r.present {
        None => answer(None, None),
        Some(false) => answer(Some(false), r.present_changed_at),
        Some(true) => match r.lease_until {
            Some(until) if until < now => answer(Some(false), Some(until)),
            _ => answer(Some(true), r.present_changed_at),
        },
    }
}

/// 每次執行一列。編號、格子、進格次數是負的或太大只會是有人手改過資料檔，當讀錯回出去。
pub(super) fn run_row(r: &Row) -> rusqlite::Result<RunRow> {
    let int = |i: usize| -> rusqlite::Result<i64> { r.get(i) };
    let bad = |i: usize, e: std::num::TryFromIntError| {
        rusqlite::Error::FromSqlConversionFailure(i, Type::Integer, Box::new(e))
    };
    let present: Option<i64> = r.get(15)?;
    Ok(RunRow {
        job: r.get(0)?,
        run: u64::try_from(int(1)?).map_err(|e| bad(1, e))?,
        step: usize::try_from(int(2)?).map_err(|e| bad(2, e))?,
        entry: u32::try_from(int(3)?).map_err(|e| bad(3, e))?,
        started_at: r.get(4)?,
        ended_at: r.get(5)?,
        result: r.get(6)?,
        reason: r.get(7)?,
        returned: r.get(8)?,
        account: r.get(9)?,
        reported_by: r.get(10)?,
        worker: r.get(11)?,
        lease_until: r.get(12)?,
        beat_at: r.get(13)?,
        last_output_at: r.get(14)?,
        present: present.map(|p| p == 1),
        present_changed_at: r.get(16)?,
        proc: proc_of(r)?,
        retry: r.get(19)?,
        model: r.get(20)?,
    })
}

/// 第 17、18 欄（工人主程序的編號與啟動時間）：兩欄都有值才算記過。
fn proc_of(r: &Row) -> rusqlite::Result<Option<ProcId>> {
    let bad = |i: usize, e: std::num::TryFromIntError| {
        rusqlite::Error::FromSqlConversionFailure(i, Type::Integer, Box::new(e))
    };
    let (pid, started): (Option<i64>, Option<i64>) = (r.get(17)?, r.get(18)?);
    let (Some(pid), Some(started)) = (pid, started) else {
        return Ok(None);
    };
    Ok(Some(ProcId {
        pid: u32::try_from(pid).map_err(|e| bad(17, e))?,
        started: u64::try_from(started).map_err(|e| bad(18, e))?,
    }))
}

/// 狀態停在第幾格；沒有格子的狀態是 `None`。不寫 `_`：狀態多一種時這裡編不過。
fn step_of(status: &Status) -> Option<usize> {
    match status {
        Status::Ready { step }
        | Status::Running { step, .. }
        | Status::WaitingYou { step, .. }
        | Status::WaitingChildren { step, .. }
        | Status::Halted { step } => Some(*step),
        Status::Pending | Status::Done | Status::Cancelled => None,
    }
}

/// 父工作兩欄：要同時有值或同時空、格子序號不能是負的；不合是這一件讀不出來，不當成「沒有父工作」。
fn parent(
    id: JobId,
    job: Option<JobId>,
    step: Option<i64>,
) -> Result<Option<(JobId, usize)>, StoreError> {
    let bad = |detail: String| StoreError::BadState { job: id, detail };
    match (job, step) {
        (None, None) => Ok(None),
        (Some(j), Some(s)) => usize::try_from(s)
            .map(|s| Some((j, s)))
            .map_err(|_| bad(format!("parent_step 是負的：{s}"))),
        _ => Err(bad("parent_job、parent_step 要同時有值或同時空".to_string())),
    }
}

/// 子工作的另兩欄（哪一次執行開的、清單第幾件）：要同時有值或同時空、不能是負的，有值時一定有父工作。
/// 不合是這一件讀不出來。
fn batch(
    id: JobId,
    has_parent: bool,
    run: Option<i64>,
    index: Option<i64>,
) -> Result<Option<(u64, u32)>, StoreError> {
    let bad = |detail: String| StoreError::BadState { job: id, detail };
    match (run, index) {
        (None, None) => Ok(None),
        (Some(_), Some(_)) if !has_parent => {
            Err(bad("有 parent_run、parent_index 卻沒有父工作".to_string()))
        }
        (Some(r), Some(i)) => {
            let r = u64::try_from(r).map_err(|_| bad(format!("parent_run 是負的：{r}")))?;
            let i = u32::try_from(i).map_err(|_| bad(format!("parent_index 讀不出來：{i}")))?;
            Ok(Some((r, i)))
        }
        _ => Err(bad(
            "parent_run、parent_index 要同時有值或同時空".to_string()
        )),
    }
}

/// 執行編號存成 SQLite 的整數；太大只會是手改過的工作。
fn run_int(run: u64) -> Result<i64, StoreError> {
    i64::try_from(run).map_err(|_| StoreError::Db(format!("執行編號 {run} 超過資料檔整數的範圍")))
}

/// 一列的原始欄位，還沒驗、還沒轉。欄位名就是 `jobs` 表的欄位名。
struct RawRow {
    id: JobId,
    version: i64,
    project: String,
    title: String,
    fingerprint: String,
    state: String,
    not_before: Option<Millis>,
    waiting_since: Option<Millis>,
    parent_job: Option<JobId>,
    parent_step: Option<i64>,
    moved_from: Option<String>,
    created_at: Millis,
    updated_at: Millis,
    place: String,
    place_since: Millis,
    started: i64,
    stream: Option<String>,
    dropped_reason: Option<String>,
    merged_into: Option<JobId>,
    parent_run: Option<i64>,
    parent_index: Option<i64>,
    purpose: Option<String>,
    about: Option<String>,
    risk_why: Option<String>,
    issue: Option<i64>,
    depth: Option<String>,
    work_type: Option<String>,
    came_from: Option<JobId>,
    sub: Option<String>,
    code: Option<String>,
}

impl RawRow {
    fn unreadable(self, error: StoreError) -> Unreadable {
        Unreadable {
            id: self.id,
            version: self.version,
            project: self.project,
            title: self.title,
            fingerprint: self.fingerprint,
            waiting_since: self.waiting_since,
            not_before: self.not_before,
            parent_job: self.parent_job,
            parent_step: self.parent_step,
            parent_run: self.parent_run,
            parent_index: self.parent_index,
            moved_from: self.moved_from,
            created_at: self.created_at,
            updated_at: self.updated_at,
            place: self.place,
            place_since: self.place_since,
            started: self.started == 1,
            stream: self.stream,
            dropped_reason: self.dropped_reason,
            merged_into: self.merged_into,
            purpose: self.purpose,
            about: self.about,
            risk_why: self.risk_why,
            issue: self.issue,
            depth: self.depth,
            work_type: self.work_type,
            came_from: self.came_from,
            sub: self.sub,
            code: self.code,
            error,
        }
    }
}

/// 一列只讀原始欄位；驗與轉在 `readable`，錯的是那一件。
fn raw_row(r: &Row) -> rusqlite::Result<RawRow> {
    Ok(RawRow {
        id: r.get(0)?,
        version: r.get(1)?,
        project: r.get(2)?,
        title: r.get(3)?,
        fingerprint: r.get(4)?,
        state: r.get(5)?,
        not_before: r.get(6)?,
        waiting_since: r.get(7)?,
        parent_job: r.get(8)?,
        parent_step: r.get(9)?,
        moved_from: r.get(10)?,
        created_at: r.get(11)?,
        updated_at: r.get(12)?,
        place: r.get(13)?,
        place_since: r.get(14)?,
        started: r.get(15)?,
        stream: r.get(16)?,
        dropped_reason: r.get(17)?,
        merged_into: r.get(18)?,
        parent_run: r.get(19)?,
        parent_index: r.get(20)?,
        purpose: r.get(21)?,
        about: r.get(22)?,
        risk_why: r.get(23)?,
        issue: r.get(24)?,
        depth: r.get(25)?,
        work_type: r.get(26)?,
        came_from: r.get(27)?,
        sub: r.get(28)?,
        code: None, // 在 `job_codes`，由 `read_one` 補
    })
}

/// 工作 `job` 開始前要等的各自怎樣，照要等的編號排。巡查挑候選與寫入前再驗都用這一句，兩邊才判得一樣。
/// 要等的那件狀態讀不出來、或那一列不見了（外鍵擋著，只有繞過程式改資料檔才會）算還沒結束，
/// 跟 `job show` 印的一致。
pub(super) fn waits_of(conn: &Connection, job: JobId) -> Result<Vec<Waited>, StoreError> {
    let mut stmt = conn.prepare_cached(&format!(
        "SELECT {} FROM job_waits w LEFT JOIN jobs j ON j.id = w.waits_for \
         WHERE w.job_id = ?1 ORDER BY w.waits_for",
        waited_kind("j")
    ))?;
    let waits = stmt
        .query_map([job], |r| r.get::<_, Option<String>>(0))?
        .map(|k| k.map(|k| Waited::from_kind(k.as_deref())))
        .collect::<Result<Vec<_>, _>>()?;
    Ok(waits)
}

/// `open_tidies`、`tidy` 讀的欄位（`tidy_row` 照這個順序讀）。
const TIDY_COLUMNS: &str = "t.job_id, t.state, t.detail, t.at, j.place = 'dropped', j.project, j.title, j.created_at, \
     t.tries, t.failing_since, t.next_at, t.saved, t.delete_at, j.place_since";

fn tidy_row(r: &Row) -> rusqlite::Result<super::Tidy> {
    let state: String = r.get(1)?;
    let state = super::TidyState::parse(&state).ok_or_else(|| {
        rusqlite::Error::FromSqlConversionFailure(
            1,
            Type::Text,
            format!("收尾狀態 {state} 讀不懂").into(),
        )
    })?;
    Ok(super::Tidy {
        job: r.get(0)?,
        state,
        detail: r.get(2)?,
        at: r.get(3)?,
        dropped: r.get(4)?,
        project: r.get(5)?,
        title: r.get(6)?,
        created_at: r.get(7)?,
        tries: r.get(8)?,
        failing_since: r.get(9)?,
        next_at: r.get(10)?,
        saved: r.get(11)?,
        delete_at: r.get(12)?,
        since: r.get(13)?,
    })
}

/// 一格 JSON 讀成值；空的是 `None`，讀不懂回這一格的錯（寫的只有控制程式自己，讀不懂就是資料檔壞了）。
fn json_cell<T: serde::de::DeserializeOwned>(r: &Row, i: usize) -> rusqlite::Result<Option<T>> {
    let text: Option<String> = r.get(i)?;
    text.map(|t| serde_json::from_str(&t))
        .transpose()
        .map_err(|e| {
            rusqlite::Error::FromSqlConversionFailure(i, rusqlite::types::Type::Text, Box::new(e))
        })
}

/// 登記的專案；寫入那一層在自己的交易裡也用它。
pub(super) fn project_in(conn: &Connection, name: &str) -> Result<Option<Project>, StoreError> {
    let mut stmt = conn.prepare(
        "SELECT name, path, remote, branch, checks, pick, ui_paths, lessons, pr_title, keep_running, only_you, merge_behind FROM projects WHERE name = ?1",
    )?;
    let mut rows = stmt.query_map([name], project_row)?;
    Ok(rows.next().transpose()?)
}

/// 全部登記的專案，照名字排；寫入那一層在自己的交易裡也用它。
pub(super) fn projects_in(conn: &Connection) -> Result<Vec<Project>, StoreError> {
    let mut stmt = conn.prepare(
        "SELECT name, path, remote, branch, checks, pick, ui_paths, lessons, pr_title, keep_running, only_you, merge_behind FROM projects ORDER BY name",
    )?;
    let rows = stmt.query_map([], project_row)?.collect::<Result<_, _>>()?;
    Ok(rows)
}

fn project_row(r: &Row) -> rusqlite::Result<Project> {
    Ok(Project {
        name: r.get(0)?,
        path: r.get(1)?,
        remote: r.get(2)?,
        branch: r.get(3)?,
        checks: r.get(4)?,
        pick: json_cell(r, 5)?,
        ui_paths: json_cell(r, 6)?,
        lessons: r.get(7)?,
        pr_title: r.get(8)?,
        keep_running: json_cell(r, 9)?,
        only_you: json_cell(r, 10)?,
        merge_behind: r.get(11)?,
    })
}

/// PR 內文要的資料（`Reader::pr_body_facts`）。
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct PrBodyFacts {
    /// 改了幾行；取回那格還沒算過是空的。在工作的資料裡（`Job::facts`），`pr_body_facts` 不填、由呼叫的一方填。
    pub changed_lines: Option<i64>,
    /// 本機檢查，舊的在前（每次一筆）。
    pub checks: Vec<PrCheckRow>,
    /// AI 說刪掉的測試（測試名, 理由），照執行編號。
    pub deleted: Vec<(String, String)>,
    /// AI 最新一份 PR 說明。
    pub ai_text: Option<String>,
}

/// 一次本機檢查（`checks` 表 `place = 'local'` 那一列）。
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct PrCheckRow {
    pub total: i64,
    pub red: Vec<String>,
    pub skipped: Vec<String>,
    /// 那次留給 GitHub 跑的關名（`checks.left_to`）；空的是沒留、舊資料、合併那格的重跑。
    pub left: Vec<String>,
}

/// 網頁看得到的文字：這幾件工作（`?1` 是編號的 JSON 陣列）每種最後一次交、查過黑話的那份。
/// 欄位：工作, 種類, 執行編號, 全文, 指紋, 時間。面板給的（`texts_shown`，不含只給 AI 看的 `ci_log`）與按鈕送來比的（`shown_shas`）
/// 都用這一句，畫面上看到的那份就是核准時比的那份。
/// max() 那一列的其他欄位就是執行編號最大那列的（SQLite 對單一個 max 的保證）。
const TEXTS_SHOWN: &str = "SELECT job_id, kind, max(run), body, sha, at FROM texts \
     WHERE job_id IN (SELECT value FROM json_each(?1)) \
     AND kind <> 'ci_log' AND (words IS NULL OR words = 'passed') \
     GROUP BY job_id, kind";

/// 這幾件工作網頁看得到的每種文字的指紋（工作 → 種類 → 指紋）。寫入那一筆交易比對值時也用它。
pub(super) fn shown_shas(
    conn: &Connection,
    ids: &[JobId],
) -> Result<BTreeMap<JobId, BTreeMap<String, String>>, StoreError> {
    let mut stmt = conn.prepare(&format!("SELECT job_id, kind, sha FROM ({TEXTS_SHOWN})"))?;
    let mut out: BTreeMap<JobId, BTreeMap<String, String>> = BTreeMap::new();
    let mut rows = stmt.query([ids_json(ids)])?;
    while let Some(r) = rows.next()? {
        out.entry(r.get(0)?)
            .or_default()
            .insert(r.get(1)?, r.get(2)?);
    }
    Ok(out)
}

/// 資料檔 `checks` 裡存成 JSON 字串陣列的一欄（`red`、`left_to`）。
fn names_of(job: JobId, text: &str) -> Result<Vec<String>, StoreError> {
    serde_json::from_str(text).map_err(|e| StoreError::BadState {
        job,
        detail: format!("檢查結果的清單讀不懂：{e}"),
    })
}
