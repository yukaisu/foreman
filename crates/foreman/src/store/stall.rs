//! 看 AI 有沒有卡住那一列（`stall_checks`，`migrations/068_stall_checks.sql`、`076_stall_detail.sql`）：排進去、寫看到哪、讀回來。
//! 排進去、派查的 AI、收答案在 `worker/watch/stall_round.rs`；什麼時候響、查的 AI 本身在 `worker/stall.rs`。
//!
//! 規矩：
//! - 排進去只在那一列還沒有時寫（同一段安靜每秒都會再響，不重寫）；寫入那一刻這次執行已經真的看完
//!   `LOOKS_MAX` 次就直接記 `capped`，不派。起不來、沒看成、不用看了都不算「看完」。
//! - 寫看到哪只改還沒看完的那一列（`todo`、`running`）：那次執行結束後晚到的答案不存。

use super::{JobId, Millis, StoreError};
use crate::worker::stall::{LOOKS_MAX, Look, look_code};
use rusqlite::{Connection, Row, TransactionBehavior, params};

/// 看到哪（`stall_checks.state`；資料檔的 CHECK 抄一份，`tests/store_migrations.rs` 拿這裡比）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum State {
    /// 響了，等巡查派。
    Todo,
    /// 查的 AI 在看。
    Running,
    Done,
    /// 沒看成，`why` 寫原因。
    GaveUp,
    /// 不用看了：那次執行已經結束，或派之前又有新動作。
    Skipped,
    /// 同一次執行已經看完 `LOOKS_MAX` 次，不再派。
    Capped,
}

impl State {
    pub const ALL: [State; 6] = [
        State::Todo,
        State::Running,
        State::Done,
        State::GaveUp,
        State::Skipped,
        State::Capped,
    ];

    pub fn as_str(self) -> &'static str {
        match self {
            State::Todo => "todo",
            State::Running => "running",
            State::Done => "done",
            State::GaveUp => "gave_up",
            State::Skipped => "skipped",
            State::Capped => "capped",
        }
    }

    pub fn parse(s: &str) -> Option<State> {
        State::ALL.into_iter().find(|t| t.as_str() == s)
    }
}

/// 為什麼響（`stall_checks.ring`；資料檔的 CHECK 抄一份）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Ring {
    /// 滿 15 分鐘沒有新動作。
    Quiet,
    /// 一格做太久（之後的改動才產生，先放好免得重建表）。
    Long,
    /// 同一個動作得到同樣結果出現滿 `stall::REPEAT_MIN` 次；第幾回是那一種第一次回來的時刻。
    Repeat,
}

impl Ring {
    pub const ALL: [Ring; 3] = [Ring::Quiet, Ring::Long, Ring::Repeat];

    pub fn as_str(self) -> &'static str {
        match self {
            Ring::Quiet => "quiet",
            Ring::Long => "long",
            Ring::Repeat => "repeat",
        }
    }

    pub fn parse(s: &str) -> Option<Ring> {
        Ring::ALL.into_iter().find(|r| r.as_str() == s)
    }

    /// 給人看、也帶給查的 AI 的一句白話。
    pub fn words(self) -> &'static str {
        match self {
            Ring::Quiet => "15 分鐘沒有新動作",
            Ring::Long => "這一格做很久了",
            Ring::Repeat => "一直做同一個動作、得到同樣結果",
        }
    }
}

fn look_of(code: &str) -> Option<Look> {
    (Look::ALL.into_iter())
        .map(|(l, _)| l)
        .find(|l| look_code(*l) == code)
}

/// 哪一列：（工作, 執行, 訊號, 第幾回）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub struct Key {
    pub job: JobId,
    pub run: u64,
    pub ring: Ring,
    pub mark: Millis,
}

/// 看 AI 有沒有卡住那一列。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StallCheck {
    pub key: Key,
    pub state: State,
    pub look: Option<Look>,
    pub found: Option<String>,
    pub advice: Option<String>,
    pub why: Option<String>,
    /// 響的時間。
    pub at: Millis,
    /// 開始看的時間。
    pub started_at: Option<Millis>,
    /// 走到最後（看完、沒看成、不用看了、滿 3 次）的時間。
    pub ended_at: Option<Millis>,
    /// 為什麼響的細節（第 76 版起）：只有 `Repeat` 那種寫一行白話，派查的 AI 時原樣帶給它；其他是空的。
    pub detail: Option<String>,
}

const COLUMNS: &str =
    "job_id, run, ring, mark, state, look, found, advice, why, at, started_at, ended_at, detail";

fn to_i64(n: u64) -> i64 {
    i64::try_from(n).unwrap_or(i64::MAX)
}

fn row(r: &Row) -> rusqlite::Result<StallCheck> {
    let bad = |i: usize, what: String| {
        rusqlite::Error::FromSqlConversionFailure(i, rusqlite::types::Type::Text, what.into())
    };
    let run: i64 = r.get(1)?;
    let run = u64::try_from(run).map_err(|e| {
        rusqlite::Error::FromSqlConversionFailure(1, rusqlite::types::Type::Integer, e.into())
    })?;
    let ring: String = r.get(2)?;
    let ring = Ring::parse(&ring).ok_or_else(|| bad(2, format!("訊號 {ring} 讀不懂")))?;
    let state: String = r.get(4)?;
    let state = State::parse(&state).ok_or_else(|| bad(4, format!("看的狀態 {state} 讀不懂")))?;
    let look: Option<String> = r.get(5)?;
    let look = match look {
        Some(code) => Some(look_of(&code).ok_or_else(|| bad(5, format!("判斷 {code} 讀不懂")))?),
        None => None,
    };
    Ok(StallCheck {
        key: Key {
            job: r.get(0)?,
            run,
            ring,
            mark: r.get(3)?,
        },
        state,
        look,
        found: r.get(6)?,
        advice: r.get(7)?,
        why: r.get(8)?,
        at: r.get(9)?,
        started_at: r.get(10)?,
        ended_at: r.get(11)?,
        detail: r.get(12)?,
    })
}

/// 一次執行所有的列，照響的先後。
pub(super) fn of_run(
    conn: &Connection,
    job: JobId,
    run: u64,
) -> Result<Vec<StallCheck>, StoreError> {
    let sql = format!(
        "SELECT {COLUMNS} FROM stall_checks WHERE job_id = ?1 AND run = ?2 ORDER BY at, ring, mark"
    );
    let mut stmt = conn.prepare(&sql)?;
    let rows = stmt
        .query_map(params![job, to_i64(run)], row)?
        .collect::<Result<_, _>>()?;
    Ok(rows)
}

/// 還沒看完的（`todo`、`running`），照響的先後。
pub(super) fn open(conn: &Connection) -> Result<Vec<StallCheck>, StoreError> {
    let sql = format!(
        "SELECT {COLUMNS} FROM stall_checks WHERE state IN ('todo', 'running') \
         ORDER BY at, job_id, run, ring, mark"
    );
    let mut stmt = conn.prepare(&sql)?;
    let rows = stmt.query_map([], row)?.collect::<Result<_, _>>()?;
    Ok(rows)
}

/// 兩種查的 AI（查停下原因、看有沒有卡住）現在記著在看的合計幾支。
pub(super) fn running_lookers(conn: &Connection) -> Result<usize, StoreError> {
    let n: i64 = conn.query_row(
        "SELECT (SELECT count(*) FROM checkups WHERE state = 'running') \
         + (SELECT count(*) FROM stall_checks WHERE state = 'running')",
        [],
        |r| r.get(0),
    )?;
    Ok(usize::try_from(n).unwrap_or(usize::MAX))
}

/// 寫看 AI 有沒有卡住那一列（巡查的工人層寫）。不動工作、不加版本號。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum StallWrite {
    /// 響了：還沒有這一列才寫。`detail` 是為什麼響的細節（只有 `Repeat` 那種有）。
    Queue {
        key: Key,
        now: Millis,
        detail: Option<String>,
    },
    /// 改看到哪：只改還沒看完的。記 `running` 時同一句記開始看的時間，走到最後記結束的時間。
    Set {
        key: Key,
        state: State,
        look: Option<Look>,
        found: Option<String>,
        advice: Option<String>,
        why: Option<String>,
        now: Millis,
    },
}

/// 寫那一列，回有沒有真的多一列或換狀態（呼叫的一方只在這時發通知）。
pub(super) fn write(conn: &mut Connection, w: &StallWrite) -> Result<bool, StoreError> {
    let tx = conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
    let changed = match w {
        StallWrite::Queue { key, now, detail } => {
            // 只數真的看完的：起不來、沒看成、不用看了都不算。拿掉 tests/stall_flow.rs 滿 3 次那支紅。
            let looked: i64 = tx.query_row(
                "SELECT count(*) FROM stall_checks WHERE job_id = ?1 AND run = ?2 AND state = 'done'",
                params![key.job, to_i64(key.run)],
                |r| r.get(0),
            )?;
            let capped = usize::try_from(looked).unwrap_or(usize::MAX) >= LOOKS_MAX;
            let (state, why, ended) = if capped {
                let why = format!("這次執行已經看完 {LOOKS_MAX} 次");
                (State::Capped, Some(why), Some(*now))
            } else {
                (State::Todo, None, None)
            };
            tx.execute(
                "INSERT INTO stall_checks (job_id, run, ring, mark, state, why, at, ended_at, detail) \
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9) ON CONFLICT DO NOTHING",
                params![
                    key.job,
                    to_i64(key.run),
                    key.ring.as_str(),
                    key.mark,
                    state.as_str(),
                    why,
                    now,
                    ended,
                    detail
                ],
            )?
        }
        StallWrite::Set {
            key,
            state,
            look,
            found,
            advice,
            why,
            now,
        } => tx.execute(
            "UPDATE stall_checks SET state = ?5, look = ?6, found = ?7, advice = ?8, why = ?9, \
             started_at = CASE WHEN ?5 = 'running' THEN ?10 ELSE started_at END, \
             ended_at = CASE WHEN ?5 IN ('todo', 'running') THEN NULL ELSE ?10 END \
             WHERE job_id = ?1 AND run = ?2 AND ring = ?3 AND mark = ?4 \
             AND state IN ('todo', 'running') AND state != ?5",
            params![
                key.job,
                to_i64(key.run),
                key.ring.as_str(),
                key.mark,
                state.as_str(),
                look.map(look_code),
                found,
                advice,
                why,
                now
            ],
        )?,
    };
    tx.commit()?;
    Ok(changed == 1)
}

/// 給人看的五種（`job show` 歷史、網頁摘要；代號是網頁格式說明那份的正本）。`skipped` 不給人看。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Shown {
    /// 響了、還沒派出去（排隊等空位也算：對看的人沒有差別）。
    Waiting,
    /// 查的 AI 在看。
    Looking,
    /// 看完。
    Seen,
    /// 沒看成，`why` 寫原因。
    NotSeen,
    /// 這次執行已經看完 `LOOKS_MAX` 次，不再派。
    Capped,
}

impl Shown {
    pub const ALL: [Shown; 5] = [
        Shown::Waiting,
        Shown::Looking,
        Shown::Seen,
        Shown::NotSeen,
        Shown::Capped,
    ];

    pub fn as_str(self) -> &'static str {
        match self {
            Shown::Waiting => "waiting",
            Shown::Looking => "looking",
            Shown::Seen => "seen",
            Shown::NotSeen => "not_seen",
            Shown::Capped => "capped",
        }
    }
}

/// 這一列給人看的樣子；不用看了（`skipped`）是 `None`。不帶萬用分支：狀態多一種就編不過。
pub fn shown(c: &StallCheck) -> Option<Shown> {
    match c.state {
        State::Todo => Some(Shown::Waiting),
        State::Running => Some(Shown::Looking),
        State::Done => Some(Shown::Seen),
        State::GaveUp => Some(Shown::NotSeen),
        State::Capped => Some(Shown::Capped),
        State::Skipped => None,
    }
}

/// 最晚幾點有結果：還沒派出去是響的時刻＋最多等多久派出去＋最多看多久，在看是開始看的時刻＋最多看多久；
/// 其他是 `None`。上限跟巡查用同一份（`store/checkup.rs` 的 `WAIT`、`LIMIT`，`worker/watch/stall_round.rs` 的 `Stalls::new`）。
pub fn due_at(c: &StallCheck) -> Option<Millis> {
    use super::checkup::{LIMIT, WAIT};
    let ms = |d: std::time::Duration| i64::try_from(d.as_millis()).unwrap_or(i64::MAX);
    match c.state {
        State::Todo => Some(c.at.saturating_add(ms(WAIT)).saturating_add(ms(LIMIT))),
        State::Running => Some(c.started_at.unwrap_or(c.at).saturating_add(ms(LIMIT))),
        State::Done | State::GaveUp | State::Skipped | State::Capped => None,
    }
}

/// 查的 AI 寫的一段字（為什麼響的細節也是：動作與回來的開頭是做事的 AI 的）：照換行分行、每行洗掉控制字元與改方向的字（整段一起洗會黏成一行），空的那行丟掉；全空是 `None`。
pub(crate) fn said(text: Option<&str>) -> Option<String> {
    let lines: Vec<String> = (text.unwrap_or_default().lines())
        .map(foreman_core::said::plain)
        .filter(|l| !l.is_empty())
        .collect();
    (!lines.is_empty()).then(|| lines.join("\n"))
}

/// 網頁點開一件正在做的工作，摘要「另一個 AI」那列（格式說明「面板的欄位」`stall`）。`rows` 是工作現在在跑的那次執行的列。
/// 取還沒派出去、正在看、看完、沒看成裡響得最晚的那列當「最近一次」，另給這次執行看完幾次、有沒有滿 3 次不再派；
/// 兩樣都沒有（沒看過、只有不用看了的）回 `None`。只有滿 3 次那列時 `state` 是 `capped`，其他欄是 null。
/// 放在這裡不放 `web/`：網頁後端只接線（`scripts/control-lines.sh` 的上限）。
pub fn panel(rows: &[StallCheck]) -> Option<serde_json::Value> {
    let latest = (rows.iter())
        .filter(|c| !matches!(shown(c), None | Some(Shown::Capped)))
        .max_by_key(|c| (c.at, c.key));
    let capped = rows.iter().any(|c| c.state == State::Capped);
    if latest.is_none() && !capped {
        return None;
    }
    let looked = rows.iter().filter(|c| c.state == State::Done).count();
    let state = latest.and_then(shown).unwrap_or(Shown::Capped);
    Some(serde_json::json!({
        "state": state.as_str(),
        "ring": latest.map(|c| c.key.ring.as_str()),
        "mark": latest.map(|c| c.key.mark),
        "look": latest.and_then(|c| c.look).map(look_code),
        "found": latest.and_then(|c| said(c.found.as_deref())),
        "advice": latest.and_then(|c| said(c.advice.as_deref())),
        "why": latest.and_then(|c| said(c.why.as_deref())),
        "detail": latest.and_then(|c| said(c.detail.as_deref())),
        "at": latest.map(|c| c.at),
        "ended_at": latest.and_then(|c| c.ended_at),
        "due_at": latest.and_then(due_at),
        "looked": looked,
        "capped": capped,
    }))
}
