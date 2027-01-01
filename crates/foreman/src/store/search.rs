//! `foreman job search` 從資料檔讀的那一份：每件工作的標題與去處，與每一筆寫著字的紀錄（一筆一則）。
//! 只讀；全部在同一個快照裡讀，控制程式剛好在寫也不會讀到一半新一半舊。怎麼搜、怎麼排在 `crate::search`。
//!
//! 搜哪些表只寫在 `ROWS` 這一份：加一張寫著字的表，在這裡加一列（`tests/job_search.rs` 每種各放一個只出現一次的詞）。

use super::read::Reader;
use super::{JobId, StoreError};
use serde_json::Value;

/// 一件工作搜尋要的幾欄。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct JobBrief {
    pub id: JobId,
    /// 給人看的編號；還沒編到是空的。
    pub code: Option<String>,
    pub project: String,
    pub title: String,
    /// `jobs.place`（`foreman_core::place::Place` 的字）。
    pub place: String,
}

/// 一筆寫著字的紀錄。`job` 是空的：不屬於哪一件（小事清單、沒掛工作的回報）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Row {
    pub job: Option<JobId>,
    /// 哪一種（`ROWS` 的第一欄），`--read` 的位置裡也寫它。
    pub kind: &'static str,
    /// 同一件、同一種裡分得出是哪一筆：執行編號、第幾筆、列的編號。
    pub key: String,
    /// `texts`、`lines` 交的是哪一種（`plan`、`did` 這類），`chat` 是誰說的，`said`、`leftover` 是分成哪類，
    /// `chore` 是哪個專案；其他是空的。
    pub sub: String,
    pub text: String,
}

/// 每一種紀錄怎麼讀：（種類, SQL）。SQL 回四欄：工作（可空）、鍵、交的種類、內文；內文是 JSON 的，由 `flatten` 攤成字。
/// 種類的名字印在 `--read` 的位置上（`C1031/text/3-plan`），改名會讓已經寫出去的位置讀不到。
const ROWS: &[(&str, &str)] = &[
    (
        "card",
        "SELECT id, '', '', json_array(title, purpose, about, risk_why, dropped_reason) FROM jobs",
    ),
    (
        "text",
        "SELECT job_id, run || '-' || kind, kind, json_quote(body) FROM texts",
    ),
    (
        "line",
        "SELECT job_id, run || '-' || name, name, value FROM lines",
    ),
    ("history", "SELECT job_id, seq, '', note FROM history"),
    ("chat", "SELECT job_id, id, who, json_quote(text) FROM chat"),
    (
        "talk",
        "SELECT job_id, n, '', json_quote(note) FROM job_talks",
    ),
    (
        "said",
        "SELECT job_id, seq, kind, json_array(gist, quote) FROM said_sorted",
    ),
    (
        "question",
        "SELECT job_id, id, '', json_array(question, context, default_answer, options, answer) FROM questions",
    ),
    (
        "leftover",
        "SELECT job_id, id, kind, json_array(what, why, kind_why, advice, how, said, note) FROM leftovers",
    ),
    (
        "chore",
        "SELECT NULL, id, project, json_array(what, why, advice, how, note) FROM chores",
    ),
    (
        "report",
        "SELECT job_id, id, '', json_array(title, gist, body) FROM reports",
    ),
    (
        "denial",
        "SELECT job_id, run || '-' || n, '', json_array(tool, what, rule, why) FROM denials",
    ),
];

impl Reader {
    /// 全部工作（含已結束的），照內部數字排。
    pub fn search_jobs(&self) -> Result<Vec<JobBrief>, StoreError> {
        let sql = "SELECT j.id, c.letter || c.num, j.project, j.title, j.place \
                   FROM jobs j LEFT JOIN job_codes c ON c.job_id = j.id ORDER BY j.id";
        let mut stmt = self.conn.prepare(sql)?;
        let rows = stmt.query_map([], |r| {
            Ok(JobBrief {
                id: r.get(0)?,
                code: r.get(1)?,
                project: r.get(2)?,
                title: r.get(3)?,
                place: r.get(4)?,
            })
        })?;
        Ok(rows.collect::<Result<_, _>>()?)
    }

    /// 工作與每一筆寫著字的紀錄，同一個快照。
    pub fn search_rows(&self) -> Result<(Vec<JobBrief>, Vec<Row>), StoreError> {
        let tx = self.conn.unchecked_transaction()?;
        let jobs = self.search_jobs()?;
        let mut out = Vec::new();
        for (kind, sql) in ROWS {
            let mut stmt = self.conn.prepare(sql)?;
            let rows = stmt.query_map([], |r| {
                let key: rusqlite::types::Value = r.get(1)?;
                let key = match key {
                    rusqlite::types::Value::Integer(n) => n.to_string(),
                    rusqlite::types::Value::Text(t) => t,
                    _ => String::new(),
                };
                let raw: Option<String> = r.get(3)?;
                Ok(Row {
                    job: r.get(0)?,
                    kind,
                    key,
                    sub: r.get(2)?,
                    text: raw.map(|t| flatten(&t)).unwrap_or_default(),
                })
            })?;
            for row in rows {
                let row = row?;
                if !row.text.trim().is_empty() {
                    out.push(row);
                }
            }
        }
        tx.commit()?;
        Ok((jobs, out))
    }
}

/// JSON 裡的字一段一行：字串照原樣（換行照留），數字與是非照寫，鍵名不要（搜「kind」不該每筆都中）。
/// 讀不懂的（不該發生：SQL 都組成 JSON）照原字。
pub fn flatten(raw: &str) -> String {
    let Ok(value) = serde_json::from_str::<Value>(raw) else {
        return raw.to_string();
    };
    let mut out = Vec::new();
    walk(&value, &mut out);
    out.join("\n")
}

fn walk(v: &Value, out: &mut Vec<String>) {
    match v {
        Value::Null => {}
        Value::String(s) => {
            if !s.trim().is_empty() {
                out.push(s.clone());
            }
        }
        Value::Bool(_) | Value::Number(_) => out.push(v.to_string()),
        Value::Array(a) => a.iter().for_each(|x| walk(x, out)),
        Value::Object(o) => o.values().for_each(|x| walk(x, out)),
    }
}
