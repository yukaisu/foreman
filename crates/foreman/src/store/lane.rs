//! 新面板的〔新增工作〕與〔開指揮線〕（程式裡是把一件收進新開的統籌工作），各自整件同一筆寫入。是 `apply.rs` 的子模組，自己不下寫入的 SQL。
//! 面板上的「指揮線」在資料上就是一件統籌工作（`tables/lead.toml`），底下的掛在它的那一格。
//!
//! 刻意這樣，改之前先讀：
//! - 不收的一律回 `StoreError::LaneRefused`，句子直接給使用者看，所以不帶指令、不用內部的講法。
//!   規則本身還是別處那一份（`insert_job_under`、`attach.rs` 的 `plan_attach`），這裡只換句子。
//! - 從這裡開的「功能開發」一律當成風險高（`risk::cautious`），所以一定停下給使用者看計畫。
//! - 同樣的內容 10 分鐘內再送一次，回原本那件（`same_as_before`）：斷線後重按不會多開。防連按（`web/press/dedupe.rs`）只記 5 秒。
//!   只比標題、為什麼、類型、專案、這次會存的主線（算好的那條，不是送來的值：選一般專案時送來的是空的）。按的是另一顆（開始、先放著）也回原本那件，不替使用者改它。
//!   這次選了子專案、原本那件不在它底下的不收並說明：回原本那件的話，使用者會以為放進去了。
//! - 從記下的事開的（`note` 有值）：開好那件之後、提交之前把那條記成開成它（`notes::open_in`），那條已經不在清單上就整筆不寫，
//!   同一條在兩個分頁各按一次不會多開一件。10 分鐘內重送回原本那件時也記到那件。
//! - 升級是另開一件統籌、把原本那件收進去，不改原本那件的步驟表：改了會打斷正在跑的 AI。
//!
//! 每道檢查拿掉，`tests/store_lane.rs` 都有一支會紅。

use super::*;
use crate::engine::program::github::issue;
use crate::store::notes;
use crate::store::read::{project_in, projects_in};
use crate::store::writer::insert_job_under;
use crate::store::{
    LaneNew, LaneOpened, LaneWrap, LaneWrapped, Project, Rearrange, RearrangeAct, probe, risk,
};
use foreman_core::card::WORK_TYPES;
use foreman_core::said::plain;
use serde::Serialize;

/// 標題、子專案名字與「為什麼要做」最多幾個字。畫面抄一份（`web/js/work-new.js`），由前端測試對回這裡。
pub const TITLE_MAX: usize = 100;
pub const PURPOSE_MAX: usize = 2_000;
/// 同樣的內容多久內算重送。沒有量過：夠使用者看到「沒成功」再按一次；有人抱怨故意開兩件開不成就調短。
pub const SAME_MS: Millis = 10 * 60 * 1_000;

/// 統籌的步驟表。
const LEAD: &str = "lead";
/// 哪一種工作用哪張步驟表；測試對回 `card::WORK_TYPES`，多一種類型會紅。
pub const TABLES: &[(&str, &str)] = &[
    ("feature", "code-change"),
    ("fix", "small-fix"),
    ("topic", "topic"),
    ("measure", "report"),
    ("document", "report"),
];

/// 〔新增工作〕那張表的選項（整包的 `new_job`）。
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct LaneChoices {
    pub projects: Vec<LaneProject>,
    /// 步驟表發布了、開得了的類型。
    pub types: Vec<&'static str>,
    /// 登記過的主線，照登記的先後；空的是一條都沒登記（「不分專案」照舊一項）。
    pub mainlines: Vec<String>,
}

/// 登記過的專案；`why` 是現在不能開改程式的工作的原因，能開是空的。
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct LaneProject {
    pub name: String,
    pub why: Option<String>,
    /// 主線名單不空、這個專案又沒對到時的原因；每種類型都選不到（選了掛著登記過主線的子專案除外，
    /// 畫面那份判斷在 `web/js/work-new.js` 的 `projectsOf`，先後照 `mainline::pick`）。
    pub line: Option<String>,
}

fn no<T>(why: impl Into<String>) -> Result<T, StoreError> {
    Err(StoreError::LaneRefused(why.into()))
}

/// 必填、不超過 `max` 個字的一段；可以有好幾行。
fn short(what: &str, raw: &str, max: usize) -> Result<Words, StoreError> {
    let Some(words) = Words::new(raw) else {
        return no(format!("請輸入{what}"));
    };
    let n = words.as_str().chars().count();
    if n > max {
        return no(format!("{what}最多 {max} 個字，目前 {n} 個"));
    }
    // 只有標點、看不見的字的，畫面上等於空白。
    if !words.as_str().chars().any(char::is_alphanumeric) {
        return no(format!("請輸入{what}"));
    }
    Ok(words)
}

/// 同 `short`，只能一行、不能有看不見的字：標題、子專案名字、專案。
fn one_line(what: &str, raw: &str, max: usize) -> Result<Words, StoreError> {
    let words = short(what, raw.trim(), max)?;
    if plain(words.as_str()) != words.as_str() {
        return no(format!("{what}須為單行，且不可包含不可見字元"));
    }
    Ok(words)
}

/// 這種工作用的那張步驟表；還沒發布不收。
fn table_for(tx: &Connection, work_type: &str) -> Result<(Snapshot, Frozen), StoreError> {
    let (Some((_, table)), Some((_, name))) = (
        TABLES.iter().find(|(code, _)| *code == work_type),
        WORK_TYPES.iter().find(|(code, _)| *code == work_type),
    ) else {
        return no("請選擇工作類型");
    };
    match current(tx, table)? {
        Some(found) => Ok(found),
        None => no(format!("「{name}」的步驟表尚未發布，目前無法建立")),
    }
}

fn current(tx: &Connection, table: &str) -> Result<Option<(Snapshot, Frozen)>, StoreError> {
    let Some(snapshot) = current_table(tx, table)? else {
        return Ok(None);
    };
    let frozen = snapshot::thaw(&snapshot.fingerprint, snapshot.body.as_bytes())
        .map_err(StoreError::BadSnapshot)?;
    Ok(Some((snapshot, frozen)))
}

/// 從網頁開一件。檢查與寫入同一筆交易，任何一項不過什麼都沒寫。
/// `note` 是從哪一條記下的事開的（網頁〔建立工作〕），一般開的是 `None`。
pub(in crate::store) fn open_new(
    conn: &mut Connection,
    now: Millis,
    act: &LaneNew,
    note: Option<i64>,
) -> Result<LaneOpened, StoreError> {
    let tx = conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
    let title = one_line("工作名稱", &act.title, TITLE_MAX)?;
    let purpose = short("目的", &act.purpose, PURPOSE_MAX)?;
    let (snapshot, frozen) = table_for(&tx, &act.work_type)?;
    if act.project.trim().is_empty() {
        return no("請選擇專案");
    }
    let named = one_line("專案", &act.project, TITLE_MAX)?;
    let named = named.as_str();
    let project = project_in(&tx, named)?;
    if project.is_none() && probe::opens_workspace(&frozen.table) {
        return no(format!("專案「{named}」尚未登記，無法建立修改程式的工作"));
    }
    title_is_safe(&title, &frozen.table, project.as_ref())?;
    let stream = will_store(&tx, act, named)?;
    if let Some(job) = same_as_before(&tx, now, act, named, &title, &purpose, stream.as_deref())? {
        if let Some(lane) = act.parent
            && rearrange::parent_of(&tx, job)?.0 != Some(lane)
        {
            return no(format!(
                "已有剛建立的相同工作 {job}，但不屬於所選指揮線，因此未重複建立；如需另建，請修改工作名稱"
            ));
        }
        let version = load(&tx, job)?.version;
        if note.is_some() {
            note_opened(&tx, now, note, job)?;
            tx.commit()?;
        }
        return Ok(LaneOpened {
            job,
            version,
            new: false,
            lead: None,
        });
    }
    let new = NewJob {
        project: named.to_string(),
        title: title.as_str().to_string(),
        given: risk::cautious(&frozen.table, project.as_ref()),
        snapshot,
        after: Vec::new(),
        not_before: None,
        moved_from: None,
        opening: if act.start {
            Opening::StartNow
        } else {
            Opening::Undecided
        },
        stream: stream.as_deref().and_then(Words::new),
        by: By::Web,
        brief: Brief {
            purpose: Some(purpose),
            work_type: Some(act.work_type.clone()),
            ..Brief::default()
        },
    };
    let (job, lead) = match insert_job_under(&tx, now, &new, act.parent, None) {
        Err(StoreError::BadUnder { under, .. }) => return no(closed_lane(&tx, under)?),
        Err(StoreError::ProjectNotReady { why, .. }) => return no(why),
        other => other?,
    };
    note_opened(&tx, now, note, job)?;
    tx.commit()?;
    Ok(LaneOpened {
        job,
        version: 1,
        new: true,
        lead: act.parent.zip(lead),
    })
}

/// 把開工作的那條記下的事記成開成 `job`；不收就換成給使用者看的那句，呼叫的一方不提交、整筆不寫。
fn note_opened(
    tx: &Connection,
    now: Millis,
    note: Option<i64>,
    job: JobId,
) -> Result<(), StoreError> {
    let Some(n) = note else {
        return Ok(());
    };
    match notes::open_in(tx, now, n, job, By::Web)? {
        notes::NoteDone::Done(_) => Ok(()),
        notes::NoteDone::Refused(why) => no(format!("{why}，未建立工作")),
    }
}

/// 標題會進主分支的提交訊息，GitHub 照著關單。提到單號、不會關的照收。
fn title_is_safe(
    title: &Words,
    table: &Table,
    project: Option<&Project>,
) -> Result<(), StoreError> {
    if !issue::opens_pr(table, project) {
        return Ok(());
    }
    let repo = issue::repo_on_github(project);
    match issue::title_closes(title.as_str(), None, repo.as_deref()) {
        Some((said, _)) => no(format!(
            "工作名稱含有「{said}」，合併時 GitHub 會關閉對應的 issue，請修改名稱"
        )),
        None => Ok(()),
    }
}

/// 這件會存的主線：送來的只有空白當沒給，有字的只能一行、不能有看不見的字（一條都沒登記時會原樣存）；
/// 不像標題要有字母或數字：主線名由指令登記，只有表情符號、標點的也登記得了。
/// 有子專案照 `pick`，沒有照 `settle`，認不出回 `NoMainline`、什麼都沒寫；
/// 選的子專案根本不在時改說子專案不在了（原本是開的時候才判，那句比主線的先出來）。
/// 開的時候 `write_job` 會再判一次，給的是已認得的名字，結果一樣。
fn will_store(
    tx: &Transaction,
    act: &LaneNew,
    project: &str,
) -> Result<Option<String>, StoreError> {
    let given = match act.stream.as_deref().map(str::trim) {
        None | Some("") => None,
        Some(said) if plain(said) != said => {
            return no("主線須為單行，且不可包含不可見字元");
        }
        Some(said) => Some(said),
    };
    let Some(lane) = act.parent else {
        return mainline::settle(tx, project, given);
    };
    match mainline::pick(tx, given, lane, project) {
        Err(StoreError::NoMainline { .. })
            if matches!(load(tx, lane), Err(StoreError::NoSuchJob(_))) =>
        {
            no(closed_lane(tx, lane)?)
        }
        other => other,
    }
}

/// 剛開過一樣的、沒放棄的那件。主線用 `IS` 比：一條都沒登記時算出來是空的。
fn same_as_before(
    tx: &Transaction,
    now: Millis,
    act: &LaneNew,
    project: &str,
    title: &Words,
    purpose: &Words,
    stream: Option<&str>,
) -> Result<Option<JobId>, StoreError> {
    let sql = "SELECT id FROM jobs WHERE created_at > ?1 AND title = ?2 AND purpose = ?3 \
         AND work_type = ?4 AND project = ?5 AND stream IS ?6 AND place <> 'dropped' \
         ORDER BY id DESC LIMIT 1";
    let key = params![
        now - SAME_MS,
        title.as_str(),
        purpose.as_str(),
        act.work_type,
        project,
        stream
    ];
    Ok(tx.query_row(sql, key, |r| r.get(0)).optional()?)
}

/// 為什麼加不進這條指揮線（統籌工作）。
fn closed_lane(tx: &Transaction, lane: JobId) -> Result<String, StoreError> {
    let row = match load(tx, lane) {
        Err(StoreError::NoSuchJob(_)) => return Ok("所選指揮線已不存在，請重新選擇".to_string()),
        other => other?,
    };
    let title = &row.title;
    Ok(match parse_state(&row)?.status {
        Status::Done | Status::Cancelled => {
            format!("指揮線「{title}」已結束，無法加入，請重新選擇或不指定")
        }
        _ => format!("「{title}」目前無法加入工作：尚未開始，或並非指揮線"),
    })
}

/// 另開一條指揮線（統籌工作），把這件收進去。哪一步不過兩件都不留下改動。
pub(in crate::store) fn wrap(
    conn: &mut Connection,
    now: Millis,
    act: &LaneWrap,
) -> Result<LaneWrapped, StoreError> {
    let tx = conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
    let title = one_line("指揮線名稱", &act.title, TITLE_MAX)?;
    let Some((snapshot, _)) = current(&tx, LEAD)? else {
        return no("指揮線的步驟表尚未發布，目前無法建立指揮線");
    };
    let row = load(&tx, act.job)?;
    let (project, purpose): (String, Option<String>) = tx.query_row(
        "SELECT project, purpose FROM jobs WHERE id = ?1",
        [act.job],
        |r| Ok((r.get(0)?, r.get(1)?)),
    )?;
    let new = NewJob {
        project,
        title: title.as_str().to_string(),
        snapshot,
        given: BTreeMap::new(),
        after: Vec::new(),
        not_before: None,
        moved_from: None,
        // 開始之後才停在收得了工作的那一格；沒有勾任何授權，所以不會替使用者核准計畫。
        opening: Opening::StartNow,
        stream: mainline::inherited(&tx, row.stream.as_deref())?,
        by: By::Web,
        brief: Brief {
            purpose: purpose.as_deref().and_then(Words::new),
            ..Brief::default()
        },
    };
    let lane = super::super::writer::insert_job_in(&tx, now, &new)?;
    let Some(why) = Words::new("已建立指揮線並歸入其下") else {
        return no("原因是空的");
    };
    let attach = RearrangeAct {
        job: act.job,
        how: Rearrange::Attach { under: lane },
        why,
        seen: act.seen,
        by: By::Web,
        editor: false,
    };
    // 版本號在這裡比（`checked`）：對不上回 `Stale`，上面開的那件跟著整筆丟掉。
    let (applied, lead) = match rearrange::rearrange_in(&tx, now, &attach) {
        Err(StoreError::RearrangeRefused { why, .. }) => return no(cannot_wrap(&tx, &row, why)?),
        other => other?,
    };
    tx.commit()?;
    Ok(LaneWrapped {
        version: applied.version,
        lane,
        lane_version: lead.map_or(1, |(_, version)| version),
    })
}

/// 收不進去的原因換成畫面上的講法；不在這幾種裡的照原文。
fn cannot_wrap(tx: &Transaction, row: &Loaded, why: String) -> Result<String, StoreError> {
    if matches!(parse_state(row)?.status, Status::Done | Status::Cancelled) {
        return Ok("此工作已結束，無法放入新的指揮線".to_string());
    }
    if let (Some(above), _) = rearrange::parent_of(tx, row.id)? {
        let title = load(tx, above)?.title;
        return Ok(format!("此工作已屬於「{title}」，無法放入新的指揮線"));
    }
    if thaw(tx, row)?.0.leads() {
        return Ok("此工作本身即為指揮線".to_string());
    }
    Ok(format!("此工作無法放入新的指揮線：{why}"))
}

/// 〔新增工作〕的表能選什麼；一種都開不了回 `None`，畫面不放入口。
pub(in crate::store) fn choices(conn: &Connection) -> Result<Option<LaneChoices>, StoreError> {
    let mut types = Vec::new();
    // 會改程式的那幾張都一樣擋，拿到一張就夠問。
    let mut coding = None;
    for (code, name) in TABLES {
        // 讀不回來的當沒發布：一張表壞了不該讓整頁打不開，真的去開時會說原因。
        let Ok(Some((_, frozen))) = current(conn, name) else {
            continue;
        };
        types.push(*code);
        if coding.is_none() && probe::opens_workspace(&frozen.table) {
            coding = Some(frozen.table);
        }
    }
    if types.is_empty() {
        return Ok(None);
    }
    let mainlines = mainline::names(conn)?;
    let mut projects = Vec::new();
    for p in projects_in(conn)? {
        let check = probe::read(conn, &p.name)?;
        let why = (check.zip(coding.as_ref()))
            .and_then(|(check, table)| probe::not_ready(&p.name, &check, table));
        let line = match mainline::of_project(conn, &p.name)? {
            None if !mainlines.is_empty() => Some(no_line(&p.name, &mainlines)),
            _ => None,
        };
        projects.push(LaneProject {
            name: p.name,
            why,
            line,
        });
    }
    Ok(Some(LaneChoices {
        projects,
        types,
        mainlines,
    }))
}

/// 專案沒對到主線的原因：跟開的時候被拒的同一句（`StoreError::NoMainline`）。
fn no_line(project: &str, all: &[String]) -> String {
    StoreError::NoMainline {
        project: project.to_string(),
        given: None,
        all: all.to_vec(),
    }
    .to_string()
}
