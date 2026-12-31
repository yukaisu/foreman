//! 統籌工作的 AI 看完時一起交的調整：在底下加哪幾件，與改哪幾件要等誰（`lead_waits.rs`）。
//! 逐件驗過、整批做，一件不合就整批不做。先加、再改先後，改的才等得到這次加的。
//!
//! 刻意這樣，改之前先讀：
//! - 檢查與寫入都在 `add_all`，別條路叫不到沒檢查的版本。只有「看完了」那次寫入（`apply.rs`）會叫，跟它同一筆交易：
//!   砍在哪裡，工作與「看完了」不是都在、就是都不在，重收同一個結果檔不會多開。
//! - 加出來的一律要經過使用者的關卡：只開 `MAY_OPEN` 那四種；風險、會不會改到畫面由程式填（`risk::cautious`），AI 寫了就不收。
//! - 不合規矩時判斷與備忘照收，原因記進歷史與狀態，過 `ADD_AGAIN_MIN` 分鐘再叫一次讓它改；連續第二次就不自動叫，免得一直花額度。
//!
//! 規矩一條一種測試在 `tests/lead_add.rs`。

use super::{
    Applied, Loaded, change_state, checked, current_table, lead_waits, leftovers::one_line,
    leftovers::unstopped, load, mainline, parse_state,
};
use crate::store::read::project_in;
use crate::store::wake::open_run;
use crate::store::writer::insert_job_under;
use crate::store::{
    Actor, Brief, By, JobId, JobRow, Millis, NewJob, Opening, StoreError, Words, probe, risk,
};
use foreman_core::card::WORK_TYPES;
use foreman_core::decide::{ChildSpec, Note};
use foreman_core::snapshot;
use foreman_core::table::Value;
use rusqlite::{Connection, OptionalExtension, Transaction, params};
use std::collections::BTreeMap;

/// 一次最多加幾件。沒有量過：缺的多半是一兩件；歷史常寫「一次最多加」而那幾件真的都要，就調大。
/// 改這三個數字與下面的字數，`tables/prompts/lead-wake.md` 與 README 也要改（測試會比）。
pub const ADD_EACH: usize = 3;
/// 使用者沒再說話時累計最多加幾件；說任何一句就重新算。擋的是沒人看著時一直加。
/// 沒有量過：過去一件大事多半切成 4～8 件。常常加滿、而且那些都有做就調大；使用者放棄過半就調小。
pub const ADD_TOTAL: usize = 10;
/// 沒加成時過幾分鐘自動再叫一次。不馬上叫：原因多半是寫錯欄位，晚幾分鐘沒差，也跟沒看成第一次再試的間隔一樣。
/// 沒有量過；歷史常見第二次就加成、使用者卻在等，就縮短。
/// AI 改不了的（件數滿了、步驟表沒發布、專案沒登記）刻意不分開、也再叫這一次：最多多花一次，換到它把判斷改寫成對的。
pub const ADD_AGAIN_MIN: i64 = 10;

/// 步驟表的名字與印給 AI 的說法。
pub type Kinds = Vec<(&'static str, &'static str)>;

/// 加得了哪幾種，與印給 AI 的說法。每一種都有停下等使用者的關卡（測試會查），所以不能放 `lead`：它一開就能再往下加。
pub const MAY_OPEN: [(&str, &str); 4] = [
    ("small-fix", "小修，改得很少的程式"),
    ("code-change", "改程式"),
    ("topic", "討論"),
    ("report", "量測、寫文件"),
];

const GOAL: &str = "目標";
pub(super) const REASON: &str = "為什麼";
const ABOUT: &str = "說明";
pub(super) const WAITS: &str = "等";
const PROJECT: &str = "專案";
const TYPE: &str = "類型";
pub const FIELDS: [&str; 6] = [GOAL, REASON, ABOUT, WAITS, PROJECT, TYPE];

/// 字數上限：標題夠寫一句、為什麼兩三句、目標一段、說明一頁，擋的是把整份對話貼進來。沒有量過；歷史常寫「超過」而內容真的需要，就放寬。
pub const TITLE_MAX: usize = 100;
pub const GOAL_MAX: usize = 500;
pub const REASON_MAX: usize = 200;
pub const ABOUT_MAX: usize = 2_000;
/// 原因裡引用 AI 寫的字最多幾個：認得出是哪個字就夠，不讓歷史被塞滿；常看不出是哪個就放寬。
const QUOTE_MAX: usize = 100;

/// 不做的原因，或資料檔本身的錯（往外丟，整筆不寫，下一輪重收）。
pub(super) enum No {
    Rule(String),
    File(StoreError),
}

impl From<StoreError> for No {
    fn from(e: StoreError) -> No {
        match e {
            StoreError::Db(_) | StoreError::Io(_) => No::File(e),
            e => No::Rule(format!("開不成：{e}")),
        }
    }
}

impl From<rusqlite::Error> for No {
    fn from(e: rusqlite::Error) -> No {
        No::File(e.into())
    }
}

pub(super) fn no<T>(why: impl Into<String>) -> Result<T, No> {
    Err(No::Rule(why.into()))
}

pub(super) fn quote(text: &str) -> String {
    let text = one_line(text);
    let mut short: String = text.chars().take(QUOTE_MAX).collect();
    if short.len() < text.len() {
        short.push_str("……");
    }
    short
}

/// 收「看完了」帶的清單：`before` 是寫「看完了」之前讀到的那件統籌工作。
/// `may_add` 是假：它拿到的題目沒教過怎麼加（步驟表是舊的），不做也不再叫，再叫也是同一份題目。
/// 只教過加、沒教改先後的那一版題目不另外擋：AI 不會寫，真寫了規矩也一樣查。
pub(super) fn take(
    tx: &Transaction,
    now: Millis,
    before: &Loaded,
    specs: &[ChildSpec],
    may_add: bool,
) -> Result<Applied, StoreError> {
    let lead = before.id;
    // 看的是寫「看完了」之前那份：寫完就清掉了，讀錯會每 10 分鐘一直叫。
    let twice = parse_state(before)?.wake.refused.is_some();
    let added = if may_add {
        add_all(tx, now, lead, specs)?
    } else {
        Err("這件統籌工作用的題目還不收調整".to_string())
    };
    // 每加一件統籌工作就多一版，所以重讀。
    let row = load(tx, lead)?;
    let mut job = parse_state(&row)?;
    let Err(reason) = added else {
        return Ok(Applied {
            version: row.version,
            job,
            place: row.place,
            started: row.started,
        });
    };
    let again_at = (may_add && !twice).then_some(now + ADD_AGAIN_MIN * 60_000);
    job.wake.refused = Some(reason.clone());
    job.wake.again_at = again_at;
    let changes = specs.iter().filter(|s| lead_waits::is_change(s)).count();
    let count = |n: usize| u32::try_from(n).unwrap_or(u32::MAX);
    let note = Note::AddRefused {
        count: count(specs.len() - changes),
        changes: count(changes),
        reason,
        again_at,
    };
    let change = change_state(&row, job, note);
    checked(tx, now, lead, Actor::Program, &row, Ok(change))
}

/// 照清單加工作、改先後。一件不合就整批不做，回原因；資料檔本身的錯往外丟。
/// 包在存檔點裡：前面幾件已經寫進去了，後面一件不合要一起退掉。件數與「第 N 件」、`新N` 只數要加的。
fn add_all(
    tx: &Transaction,
    now: Millis,
    lead: JobId,
    specs: &[ChildSpec],
) -> Result<Result<(), String>, StoreError> {
    let (changes, adds): (Vec<&ChildSpec>, Vec<&ChildSpec>) =
        specs.iter().partition(|s| lead_waits::is_change(s));
    let n = adds.len();
    if n > ADD_EACH {
        return Ok(Err(format!("一次最多加 {ADD_EACH} 件，這次 {n} 件")));
    }
    let had = added(tx, lead)?;
    if n > 0 && had + n > ADD_TOTAL {
        return Ok(Err(format!(
            "使用者沒再說話時累計最多加 {ADD_TOTAL} 件，已經加了 {had} 件、這次 {n} 件"
        )));
    }
    let run = open_run(&parse_state(&load(tx, lead)?)?).unwrap_or(-1);
    let all = || {
        let mut opened = Vec::new();
        for (i, spec) in adds.iter().enumerate() {
            let id = add_one(tx, now, (lead, run), spec, &opened).map_err(|e| match e {
                No::Rule(why) => No::Rule(format!("第 {} 件{}", i + 1, unstopped(&why))),
                file => file,
            })?;
            opened.push(id);
        }
        // 還在存檔點裡：改先後不合時，前面加的也要一起退掉。
        lead_waits::change_all(tx, now, (lead, run), &changes, &opened)
    };
    tx.execute_batch("SAVEPOINT lead_add")?;
    match all() {
        Ok(()) => {
            tx.execute_batch("RELEASE lead_add")?;
            Ok(Ok(()))
        }
        Err(No::File(e)) => Err(e),
        Err(No::Rule(why)) => {
            tx.execute_batch("ROLLBACK TO lead_add; RELEASE lead_add")?;
            Ok(Err(why))
        }
    }
}

/// `opened` 是這次清單裡前面幾件開出來的編號。
fn add_one(
    tx: &Transaction,
    now: Millis,
    (lead, run): (JobId, i64),
    spec: &ChildSpec,
    opened: &[JobId],
) -> Result<JobId, No> {
    let kind = spec.table.trim();
    if !MAY_OPEN.iter().any(|(name, _)| *name == kind) {
        let all = MAY_OPEN.map(|(name, _)| name).join("、");
        return no(format!("的種類「{}」不能加，只能用 {all}", quote(kind)));
    }
    let title = one_line(&spec.title);
    if title.is_empty() {
        return no("沒有標題");
    }
    if title.chars().count() > TITLE_MAX {
        return no(format!("的標題超過 {TITLE_MAX} 字"));
    }
    if let Some(other) = (spec.facts.keys()).find(|k| !FIELDS.contains(&k.as_str())) {
        let all = FIELDS.join("、");
        return no(format!("寫了不收的欄位「{}」，只收 {all}", quote(other)));
    }
    let Some(goal) = text(&spec.facts, GOAL, GOAL_MAX)? else {
        return no(format!("沒寫「{GOAL}」"));
    };
    let why = reason(&spec.facts)?;
    let more = text(&spec.facts, ABOUT, ABOUT_MAX)?;
    // 沒寫的照步驟表；表也沒寫就留空，不退：舊題目沒教過這欄，退了那些統籌工作會加不了。
    let work_type = text(&spec.facts, TYPE, usize::MAX)?.map(|t| t.as_str().to_string());
    if let Some(t) = (work_type.as_ref()).filter(|t| !WORK_TYPES.iter().any(|(c, _)| c == t)) {
        let all: Vec<&str> = WORK_TYPES.iter().map(|(code, _)| *code).collect();
        return no(format!(
            "的「{TYPE}」不認得「{}」，只能寫 {}",
            quote(t),
            all.join("、")
        ));
    }
    let Some(snapshot) = current_table(tx, kind)? else {
        return no(format!("的種類 {kind} 還沒發布步驟表"));
    };
    let table = snapshot::thaw(&snapshot.fingerprint, snapshot.body.as_bytes())
        .map_err(StoreError::BadSnapshot)?
        .table;
    let after = waits(tx, (lead, run), spec.facts.get(WAITS), opened)?;
    let sql = "SELECT project, stream FROM jobs WHERE id = ?1";
    let (own, stream): (String, Option<String>) =
        tx.query_row(sql, [lead], |r| Ok((r.get(0)?, r.get(1)?)))?;
    let project = match text(&spec.facts, PROJECT, usize::MAX)? {
        Some(p) if p.as_str() != own => {
            let sql = "SELECT EXISTS (SELECT 1 FROM jobs \
                 WHERE parent_job = ?1 AND parent_run = ?2 AND project = ?3)";
            if !tx.query_row(sql, params![lead, run, p.as_str()], |r| r.get(0))? {
                return no(format!(
                    "的專案「{}」不是這件統籌工作的，底下也沒有工作用它",
                    quote(p.as_str())
                ));
            }
            p.as_str().to_string()
        }
        _ => own,
    };
    let known = project_in(tx, &project)?;
    // 沒登記的專案開了也停在第一格，不知道程式在哪。
    if known.is_none() && probe::opens_workspace(&table) {
        return no(format!("要改的專案 {project} 還沒登記"));
    }
    let mut about = format!("統籌工作 {lead} 的 AI 加的，因為：{}", unstopped(&why));
    if let Some(more) = &more {
        about.push_str(&format!("。{}", more.as_str()));
    }
    let new = NewJob {
        project,
        title,
        given: risk::cautious(&table, known.as_ref()),
        snapshot,
        after,
        not_before: None,
        moved_from: None,
        opening: Opening::StartNow,
        stream: mainline::inherited(tx, stream.as_deref())?,
        by: By::Program,
        brief: Brief {
            purpose: Some(goal),
            about: Words::new(&about),
            work_type,
            ..Brief::default()
        },
    };
    let (id, _) = insert_job_under(tx, now, &new, Some(lead), Some(&why))?;
    Ok(id)
}

/// 一欄文字：沒寫、空白是 `None`。
fn text(facts: &BTreeMap<String, Value>, name: &str, max: usize) -> Result<Option<Words>, No> {
    match facts.get(name) {
        None => Ok(None),
        Some(Value::Str(s)) => match Words::new(s) {
            Some(w) if w.as_str().chars().count() > max => no(format!("的「{name}」超過 {max} 字")),
            w => Ok(w),
        },
        Some(_) => no(format!("的「{name}」要寫成文字")),
    }
}

/// 為什麼：必填。只佔一行：下次給 AI 的題目與歷史一筆印一行，留著換行的話可以裝成題目裡別的段落（例如「使用者剛說的」）。
pub(super) fn reason(facts: &BTreeMap<String, Value>) -> Result<String, No> {
    let why = text(facts, REASON, REASON_MAX)?.map(|w| one_line(w.as_str()));
    match why.filter(|w| !unstopped(w).is_empty()) {
        Some(why) => Ok(why),
        None => no(format!("沒寫「{REASON}」")),
    }
}

/// 一欄裡寫的一件工作。
pub(super) enum Named {
    Id(JobId),
    /// `新1` 這種：這次要加的第幾件（從 1 數），與它寫的字。
    New(usize, String),
}

/// 把一欄拆成編號或 `新N`，用「、」或逗號分開；沒寫、空白是空的。
/// 看不懂的那個留在它的位置，呼叫的一方逐個查：一欄有兩個錯時，講的是寫在前面的那個。
pub(super) fn named(name: &str, wrote: Option<&Value>) -> Result<Vec<Result<Named, No>>, No> {
    let wrote = match wrote {
        None => return Ok(Vec::new()),
        Some(Value::Int(id)) => id.to_string(),
        Some(Value::Str(s)) => s.clone(),
        Some(Value::Bool(_)) => return no(format!("的「{name}」要寫工作編號")),
    };
    let read = |one: &str| {
        if let Some(k) = one.strip_prefix('新').and_then(|k| k.parse().ok()) {
            return Ok(Named::New(k, one.to_string()));
        }
        one.parse().map(Named::Id).or_else(|_| {
            let new = if name == WAITS { "或 新1" } else { "" };
            no(format!(
                "的「{name}」看不懂「{}」，要寫底下的工作編號{new}",
                quote(one)
            ))
        })
    };
    let all = wrote.split(['、', ',', '，']).map(str::trim);
    Ok(all.filter(|one| !one.is_empty()).map(read).collect())
}

/// 底下這一件的狀態；不在底下是 `None`。
pub(super) fn under(
    tx: &Transaction,
    (lead, run): (JobId, i64),
    id: JobId,
) -> Result<Option<String>, No> {
    let sql = "SELECT status FROM jobs WHERE id = ?1 AND parent_job = ?2 AND parent_run = ?3";
    let status = tx.query_row(sql, params![id, lead, run], |r| r.get(0));
    Ok(status.optional()?)
}

/// 這次加的第 `k` 件（從 1 數）。
pub(super) fn nth(opened: &[JobId], k: usize) -> Option<JobId> {
    k.checked_sub(1).and_then(|k| opened.get(k)).copied()
}

/// 要等的這件在底下、沒被放棄才收。
pub(super) fn waitable(tx: &Transaction, lead: (JobId, i64), id: JobId) -> Result<JobId, No> {
    match under(tx, lead, id)?.as_deref() {
        None => no(format!("要等工作 {id}，它不在底下")),
        Some("cancelled") => no(format!("要等工作 {id}，它已經放棄了")),
        Some(_) => Ok(id),
    }
}

/// 要等哪幾件：底下的編號，或 `新1`（這次清單的第 1 件）。
fn waits(
    tx: &Transaction,
    lead: (JobId, i64),
    wrote: Option<&Value>,
    opened: &[JobId],
) -> Result<Vec<JobId>, No> {
    let mut after = Vec::new();
    for one in named(WAITS, wrote)? {
        after.push(match one? {
            Named::Id(id) => waitable(tx, lead, id)?,
            Named::New(k, wrote) => match nth(opened, k) {
                Some(id) => id,
                None => {
                    return no(format!(
                        "要等「{}」，只能等這次清單裡排在它前面的",
                        quote(&wrote)
                    ));
                }
            },
        });
    }
    Ok(after)
}

/// 使用者最後一次對這件統籌工作說話之後，它的 AI 加了幾件（後來拿出去、放棄的照算）。使用者自己加的沒有寫為什麼，不算。
fn added(conn: &Connection, lead: JobId) -> Result<usize, StoreError> {
    let sql = "SELECT count(*) FROM history WHERE job_id = ?1 AND kind = 'child_added' \
         AND json_extract(note, '$.why') IS NOT NULL \
         AND at > coalesce((SELECT max(at) FROM chat WHERE job_id = ?1 AND who = 'you'), -1)";
    let n: i64 = conn.query_row(sql, [lead], |r| r.get(0))?;
    Ok(usize::try_from(n).unwrap_or(usize::MAX))
}

/// 除了統籌工作自己的，還寫得了哪幾個專案：底下的工作用到的（跟 `add_one` 收「專案」同一個條件），照名字排。
/// 沒登記的不列：加改程式的會被 `add_one` 擋下，AI 照著填只會整批不加。登記了還沒查過的照列，討論與量測加得了（`no_code`）。
fn projects(conn: &Connection, row: &JobRow) -> Result<Vec<String>, StoreError> {
    let sql = "SELECT DISTINCT project FROM jobs \
         WHERE parent_job = ?1 AND parent_run = ?2 AND project <> ?3 \
         AND project IN (SELECT name FROM projects) ORDER BY project";
    let run = open_run(&row.job).unwrap_or(-1);
    let mut stmt = conn.prepare(sql)?;
    let all = stmt.query_map(params![row.id, run, row.project], |r| r.get(0))?;
    Ok(all.collect::<Result<_, _>>()?)
}

/// `names` 裡現在開不了改程式的：沒登記、還沒查過跑得起來。跟開的時候擋的是同一個判斷（`probe::not_ready`），
/// 題目先講，AI 才不會照填、整批不加。會改程式的一種都沒發布時是空的。
/// 步驟表讀不懂的跳過、查的結果讀不懂的當成開不了：真的去加時會再擋一次，不該因此整份題目組不出來、AI 叫不起來。
fn no_code(conn: &Connection, kinds: &Kinds, names: &[String]) -> Result<Vec<String>, StoreError> {
    let mut tables = Vec::new();
    for (kind, _) in kinds {
        if let Some(s) = current_table(conn, kind)? {
            tables.extend(snapshot::thaw(&s.fingerprint, s.body.as_bytes()).map(|f| f.table));
        }
    }
    tables.retain(probe::opens_workspace);
    let mut all = Vec::new();
    for name in names {
        let check = probe::read(conn, name);
        let blocked = |t| match &check {
            Ok(Some(c)) => probe::not_ready(name, c, t).is_some(),
            Ok(None) | Err(_) => true,
        };
        if tables.iter().any(blocked) {
            all.push(name.clone());
        }
    }
    Ok(all)
}

/// 統籌工作的 AI 這次加得了什麼，題目照它印。
pub struct Room {
    /// 最多幾件。
    pub left: usize,
    pub kinds: Kinds,
    /// 除了統籌工作自己的，還寫得了哪幾個專案。
    pub projects: Vec<String>,
    /// 自己的與 `projects` 裡，現在開不了改程式的。
    pub no_code: Vec<String>,
}

pub(in crate::store) fn room(conn: &Connection, row: &JobRow) -> Result<Room, StoreError> {
    let left = ADD_TOTAL.saturating_sub(added(conn, row.id)?).min(ADD_EACH);
    let kinds = open_now(conn)?;
    let projects = projects(conn, row)?;
    let names = [std::slice::from_ref(&row.project), &projects[..]].concat();
    let no_code = no_code(conn, &kinds, &names)?;
    Ok(Room {
        left,
        kinds,
        projects,
        no_code,
    })
}

/// 現在加得了哪幾種：`MAY_OPEN` 裡發布過的。
fn open_now(conn: &Connection) -> Result<Kinds, StoreError> {
    let mut all = Vec::new();
    for (name, word) in MAY_OPEN {
        let sql = "SELECT EXISTS (SELECT 1 FROM tables WHERE name = ?1 AND current IS NOT NULL)";
        if conn.query_row(sql, [name], |r| r.get(0))? {
            all.push((name, word));
        }
    }
    Ok(all)
}
