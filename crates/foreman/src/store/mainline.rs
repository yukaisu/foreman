//! 主線：有哪些、哪個專案屬於哪條、舊名字現在算哪條；一件新工作該掛哪條也在這裡判。
//! 是 `apply.rs` 的子模組；登記只收寫入那條開好的連線。
//!
//! 刻意這樣，改之前先讀：
//! - 開工作一定有主線，由 `writer.rs` 的 `write_job` 叫 `settle` 守：寫進 `jobs` 只有那一處，哪條路都繞不過。
//!   拿掉 `tests/mainline_ways.rs` 會紅。
//! - 一條都沒登記過的資料檔照舊什麼都收：新裝的人、測試用的資料檔不會第一步就卡住。沒有「取消登記」。
//! - 從別件長出來的先過 `inherited`：那件寫的是名單外的字時當沒寫、改看專案，不讓一個舊名字卡死整條路。
//! - 錯誤只講原因，怎麼補由印的一方接：網頁上的人下不了指令。

use super::*;
use crate::store::{Filled, Mainline, MainlineDone, MainlineRow, MainlineSet, NO_PROJECT, OffLine};

/// 一條都還沒登記過。
fn none_yet(conn: &Connection) -> Result<bool, StoreError> {
    let sql = "SELECT NOT EXISTS (SELECT 1 FROM mainlines)";
    Ok(conn.query_row(sql, [], |r| r.get(0))?)
}

/// 這個名字、舊名字或舊代號現在是哪條；不認得是 `None`。
fn known(conn: &Connection, said: &str) -> Result<Option<String>, StoreError> {
    let sql = "SELECT name FROM mainlines WHERE name = ?1";
    match conn.query_row(sql, [said], |r| r.get(0)).optional()? {
        None => old(conn, said),
        found => Ok(found),
    }
}

/// 寫在工作上、或查的時候給的主線名現在算哪條：登記過的換成現在的名字（舊名字、舊代號也認），
/// 不認得的照寫的（一條都沒登記過時也是）。談定的事照這個歸到主線（`settled.rs`）。
pub(in crate::store) fn named(conn: &Connection, said: &str) -> Result<String, StoreError> {
    if none_yet(conn)? {
        return Ok(said.to_string());
    }
    Ok(known(conn, said)?.unwrap_or_else(|| said.to_string()))
}

/// 查的時候給的名字在不在登記的清單裡：在的回現在的名字（舊名字、舊代號也認），一條都沒登記過時回原字，
/// 名單外是 `None`。跟 `named` 分開：`named` 遇到名單外照原字回，分不出打錯與舊工作寫的名單外名字。
pub(in crate::store) fn listed(
    conn: &Connection,
    said: &str,
) -> Result<Option<String>, StoreError> {
    if none_yet(conn)? {
        return Ok(Some(said.to_string()));
    }
    known(conn, said)
}

/// 這個舊名字或舊代號現在算哪條。
fn old(conn: &Connection, said: &str) -> Result<Option<String>, StoreError> {
    let sql = "SELECT mainline FROM mainline_olds WHERE label = ?1 OR code = ?1";
    Ok(conn.query_row(sql, [said], |r| r.get(0)).optional()?)
}

/// 這個專案屬於哪條；沒對到是 `None`。
pub(in crate::store) fn of_project(
    conn: &Connection,
    project: &str,
) -> Result<Option<String>, StoreError> {
    let sql = "SELECT mainline FROM mainline_projects WHERE project = ?1";
    Ok(conn.query_row(sql, [project], |r| r.get(0)).optional()?)
}

/// 要存進工作的主線：有寫的要認得，沒寫的看專案；認不出來就不開。
pub(in crate::store) fn settle(
    conn: &Connection,
    project: &str,
    given: Option<&str>,
) -> Result<Option<String>, StoreError> {
    if none_yet(conn)? {
        return Ok(given.map(str::to_string));
    }
    let found = match given {
        Some(said) => known(conn, said)?,
        None => of_project(conn, project)?,
    };
    if found.is_some() {
        return Ok(found);
    }
    Err(StoreError::NoMainline {
        project: project.to_string(),
        given: given.map(str::to_string),
        all: names(conn)?,
    })
}

/// 改一件工作的主線（`job edit --stream`）時要存的：一條都沒登記過時照給的（`None` 是拿掉）；
/// 登記過之後不能改成空的、沒登記的名字，舊名字、舊代號存成現在那條。不走 `settle`：
/// 給 `None` 時它會改看專案，「改成空的」就被悄悄換成專案那條。
pub(in crate::store) fn edited(
    conn: &Connection,
    project: &str,
    to: Option<&str>,
) -> Result<Option<String>, StoreError> {
    if none_yet(conn)? {
        return Ok(to.map(str::to_string));
    }
    if let Some(found) = to.map(|said| known(conn, said)).transpose()?.flatten() {
        return Ok(Some(found));
    }
    Err(StoreError::NoMainline {
        project: project.to_string(),
        given: to.map(str::to_string),
        all: names(conn)?,
    })
}

/// 從別件工作接過來的主線。
pub(in crate::store) fn inherited(
    conn: &Connection,
    stream: Option<&str>,
) -> Result<Option<Words>, StoreError> {
    let Some(stream) = stream else {
        return Ok(None);
    };
    if none_yet(conn)? {
        return Ok(Words::new(stream));
    }
    Ok(known(conn, stream)?.as_deref().and_then(Words::new))
}

/// 加在工作 `above` 底下的：明寫的、上面那件的、專案的，照這個先後，先有的算。
/// 一條都沒登記過時不跟著上面那件：那時加在底下的主線要自己寫，照舊。
/// 畫面〔新增工作〕先擋的那份抄這個先後（`web/js/work-new.js` 的 `projectsOf`），改了兩邊一起改。
pub(in crate::store) fn pick(
    conn: &Connection,
    given: Option<&str>,
    above: JobId,
    project: &str,
) -> Result<Option<String>, StoreError> {
    if given.is_some() || none_yet(conn)? {
        return settle(conn, project, given);
    }
    let sql = "SELECT stream FROM jobs WHERE id = ?1";
    let stream: Option<Option<String>> = conn.query_row(sql, [above], |r| r.get(0)).optional()?;
    let stream = inherited(conn, stream.flatten().as_deref())?;
    settle(conn, project, stream.as_ref().map(Words::as_str))
}

/// 專案還沒對到主線時怎麼補；`cmd` 把後半句接成一整行指令。
pub fn fix(project: &str, cmd: impl Fn(&str) -> String) -> String {
    let project = crate::cmd_job::shell_word(project);
    format!("先 {}", cmd(&format!("set <主線> --project {project}")))
}

/// 登記過的主線，照登記的先後。
pub(in crate::store) fn names(conn: &Connection) -> Result<Vec<String>, StoreError> {
    let mut stmt = conn.prepare("SELECT name FROM mainlines ORDER BY created_at, rowid")?;
    let all = stmt.query_map([], |r| r.get(0))?;
    Ok(all.collect::<Result<_, _>>()?)
}

/// 登記一條：沒有就建，有就加。撞名的整筆不收。
pub(in crate::store) fn set(
    conn: &mut Connection,
    now: Millis,
    act: &MainlineSet,
) -> Result<MainlineDone, StoreError> {
    let tx = conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
    let name = act.name.as_str();
    let no = |why: String| Err(StoreError::MainlineRefused(why));
    match known(&tx, name)? {
        Some(line) if line != name => {
            return no(format!("「{name}」已經登記成「{line}」的舊名字或舊代號"));
        }
        _ => {}
    }
    let sql = "INSERT OR IGNORE INTO mainlines (name, created_at) VALUES (?1, ?2)";
    let new = tx.execute(sql, params![name, now])? == 1;
    for (code, label) in &act.olds {
        let (code, label) = (code.as_str(), label.as_str());
        let sql = "SELECT EXISTS (SELECT 1 FROM mainline_olds WHERE code = ?1 AND label = ?2 AND mainline = ?3)";
        if tx.query_row(sql, params![code, label, name], |r| r.get(0))? {
            continue;
        }
        if code == label {
            return no(format!("舊代號與原本的名字都寫「{code}」"));
        }
        // 原本的名字可以跟這條自己同名：舊看板的主線原封不動搬過來就是這樣。
        let taken = if label == name { old } else { known };
        for (said, line) in [(code, known(&tx, code)?), (label, taken(&tx, label)?)] {
            if let Some(line) = line {
                return no(format!("「{said}」已經是「{line}」的名字、舊名字或舊代號"));
            }
        }
        let sql = "INSERT INTO mainline_olds (code, label, mainline) VALUES (?1, ?2, ?3)";
        tx.execute(sql, params![code, label, name])?;
    }
    let (mut moved, mut unheard) = (Vec::new(), Vec::new());
    for project in &act.projects {
        let project = project.as_str();
        // 對上去的話，不屬於哪個專案的工作就全掛同一條，不會再有人選。
        if project == NO_PROJECT {
            return no(format!("「{NO_PROJECT}」不是專案，開那種工作時各自寫主線"));
        }
        if let Some(was) = of_project(&tx, project)?.filter(|was| was != name) {
            moved.push((project.to_string(), was));
        }
        let sql = "INSERT INTO mainline_projects (project, mainline) VALUES (?1, ?2) \
             ON CONFLICT (project) DO UPDATE SET mainline = excluded.mainline";
        tx.execute(sql, params![project, name])?;
        let sql = "SELECT EXISTS (SELECT 1 FROM projects WHERE name = ?1) \
             OR EXISTS (SELECT 1 FROM jobs WHERE project = ?1)";
        if !tx.query_row(sql, [project], |r| r.get(0))? {
            unheard.push(project.to_string());
        }
    }
    let (filled, skipped) = fill(&tx, now, name)?;
    tx.commit()?;
    Ok(MainlineDone {
        new,
        moved,
        unheard,
        filled,
        skipped,
    })
}

/// 存的狀態讀不出來、沒補的那件：（工作, 代號）。
type Skipped = (JobId, Option<String>);

/// 登記的同一筆交易裡補上舊工作：專案屬於這條、主線空白的，與寫著這條舊名字、舊代號的，改成這條。
/// 寫著不認得的字的不猜。每件走改主線同一條路（`plan_edit` → `checked`），記成程式改的、不寫原因：
/// 看得出是登記時補的，退回舊版程式時這幾件的歷史也照樣讀得懂。
/// 存的狀態讀不出來的那件跳過（`checked` 在寫之前就回錯，那件什麼都沒寫），其他錯整筆不收。
fn fill(
    tx: &Transaction,
    now: Millis,
    name: &str,
) -> Result<(Vec<Filled>, Vec<Skipped>), StoreError> {
    let sql = "SELECT id FROM jobs WHERE \
         (stream IS NULL AND project IN (SELECT project FROM mainline_projects WHERE mainline = ?1)) \
         OR (stream <> ?1 AND stream IN (SELECT label FROM mainline_olds WHERE mainline = ?1 \
             UNION SELECT code FROM mainline_olds WHERE mainline = ?1)) \
         ORDER BY id";
    let mut stmt = tx.prepare(sql)?;
    let ids = stmt.query_map([name], |r| r.get(0))?;
    let ids: Vec<JobId> = ids.collect::<Result<_, _>>()?;
    let (mut filled, mut skipped) = (Vec::new(), Vec::new());
    for job in ids {
        let row = load(tx, job)?;
        let computed = plan_edit(tx, &row, &Edit::Stream(Words::new(name)), None, false);
        let code = crate::store::codes::code_of(tx, job)?;
        match checked(tx, now, job, Actor::Program, &row, computed) {
            Ok(applied) => filled.push(Filled {
                job,
                code,
                version: applied.version,
            }),
            Err(StoreError::BadState { .. }) => skipped.push((job, code)),
            Err(e) => return Err(e),
        }
    }
    Ok((filled, skipped))
}

/// 一條主線與它的舊看板代號。
fn one(conn: &Connection, name: String) -> Result<Mainline, StoreError> {
    let sql = "SELECT code, label FROM mainline_olds WHERE mainline = ?1 ORDER BY rowid";
    let mut stmt = conn.prepare(sql)?;
    let olds = stmt.query_map([&name], |r| Ok((r.get(0)?, r.get(1)?)))?;
    let olds = olds.collect::<Result<_, _>>()?;
    Ok(Mainline { name, olds })
}

/// 這件工作掛在哪條登記過的主線（寫的是舊名字也認得）；沒寫、寫的不在名單上是 `None`。
pub(in crate::store) fn of_job(
    conn: &Connection,
    job: JobId,
) -> Result<Option<Mainline>, StoreError> {
    let sql = "SELECT stream FROM jobs WHERE id = ?1";
    let said: Option<Option<String>> = conn.query_row(sql, [job], |r| r.get(0)).optional()?;
    let Some(said) = said.flatten() else {
        return Ok(None);
    };
    let name = known(conn, &said)?;
    name.map(|name| one(conn, name)).transpose()
}

/// 全部登記過的主線，與主線空白、寫的不是現在名字的工作。
pub(in crate::store) fn list(
    conn: &Connection,
) -> Result<(Vec<MainlineRow>, Vec<OffLine>), StoreError> {
    let mut rows = Vec::new();
    for name in names(conn)? {
        let sql = "SELECT project FROM mainline_projects WHERE mainline = ?1 ORDER BY rowid";
        let mut stmt = conn.prepare(sql)?;
        let projects = stmt.query_map([&name], |r| r.get(0))?;
        let projects = projects.collect::<Result<_, _>>()?;
        let sql = "SELECT count(*) FROM jobs WHERE stream = ?1";
        let jobs = conn.query_row(sql, [&name], |r| r.get(0))?;
        let line = one(conn, name)?;
        rows.push(MainlineRow {
            line,
            projects,
            jobs,
        });
    }
    let sql = "SELECT id, stream FROM jobs \
         WHERE stream IS NULL OR stream NOT IN (SELECT name FROM mainlines) ORDER BY id";
    let mut stmt = conn.prepare(sql)?;
    let found = stmt.query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?;
    let mut off = Vec::new();
    for row in found {
        let (job, said): (JobId, Option<String>) = row?;
        let code = crate::store::codes::code_of(conn, job)?;
        off.push(OffLine { job, code, said });
    }
    Ok((rows, off))
}
