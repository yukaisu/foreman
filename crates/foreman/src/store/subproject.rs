//! 子專案：同一個專案底下長期存在的分類（例如一個網站的後台、前台）。有哪些、怎麼分，一件工作分到哪個也在這裡判。
//! 是 `apply.rs` 的子模組；登記只收寫入那條開好的連線。
//!
//! 刻意這樣，改之前先讀：
//! - 只有人或 AI 挑過的存進 `jobs.sub`；沒挑的照標題現算（`of`），分法改了，舊工作的歸類與件數立刻跟著變，不用補舊的。
//!   所以 `cmd_job/new.rs` 開之前算的結果只拿來決定開不開，不塞進 `Brief.sub`。
//! - 挑的名字要在名單上、指揮線不能有，都叫 `checked` 守：寫進 `jobs` 只有兩處，開工作的 `writer.rs` 的 `write_job`
//!   與改一件的 `apply.rs` 的 `plan_sub`。拿掉任一處的 `tests/subproject.rs` 會紅。
//! - 從別件長出來的（重開、剩下的事、子工作、補答）經 `inherited` 帶原本那件挑過的；沒挑過、名字不在名單上、新的是
//!   指揮線都不帶，照自己的標題現算。拿掉 `inherited` 或它的名單、統籌判斷，`tests/mainline_ways.rs` 會紅（補答那處是
//!   `tests/prevent_owed.rs`）。
//! - 「標題分不出來要自己選」（`rest = 2`）只在 `cmd_job/new.rs` 擋，不搬進 `checked`：從別件長出來的、網頁開的
//!   都沒有人能選，搬進來它們會卡住。
//! - 比字跟登記先後無關：完全一樣的優先，再來是結尾 `*` 比開頭、開頭長的優先。
//! - 一個專案整個算別的專案的子專案時（例如另一個 repo 整個算這個專案的一塊），只能一層：成串、成圈在 `set` 寫之前擋。

use super::*;
use crate::store::{
    NO_PROJECT, NoSubWhy, Sub, SubBoard, SubBoardName, SubHow, SubMoved, SubRest, SubprojectDone,
    SubprojectRow, SubprojectSet,
};
use std::collections::BTreeMap;

/// 一次讀進來的全部分法。
#[derive(Debug, Default)]
pub(in crate::store) struct Groups {
    /// 專案 → 它的子專案（名字、`rest`），照登記先後。
    subs: BTreeMap<String, Vec<(String, i64)>>,
    /// 專案 → 標題括號裡的字（字、子專案）。
    scopes: BTreeMap<String, Vec<(String, String)>>,
    /// 被涵蓋的專案 → （涵蓋它的專案、子專案）。
    homes: BTreeMap<String, (String, String)>,
}

impl Groups {
    pub(in crate::store) fn read(conn: &Connection) -> Result<Groups, StoreError> {
        let mut g = Groups::default();
        let mut stmt =
            conn.prepare("SELECT project, name, rest FROM subprojects ORDER BY rowid")?;
        let rows = stmt.query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))?;
        for row in rows {
            let (project, name, rest): (String, String, i64) = row?;
            g.subs.entry(project).or_default().push((name, rest));
        }
        let sql = "SELECT project, kind, word, name FROM subproject_rules ORDER BY rowid";
        let mut stmt = conn.prepare(sql)?;
        let rows = stmt.query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)))?;
        for row in rows {
            let (project, kind, word, name): (String, String, String, String) = row?;
            if kind == "project" {
                g.homes.insert(word, (project, name));
            } else {
                g.scopes.entry(project).or_default().push((word, name));
            }
        }
        Ok(g)
    }

    /// 子專案要看哪個專案的名單：整個算別的專案的換成那個（連帶它對到的子專案），其他是自己。
    fn home<'a>(&'a self, project: &'a str) -> (&'a str, Option<&'a str>) {
        match self.homes.get(project) {
            Some((home, name)) => (home, Some(name)),
            None => (project, None),
        }
    }

    /// 一件工作分到哪個子專案。順序：挑過而且還在名單上 → 整個專案的規則 → 標題括號裡的字 → 其他都算這個。
    /// 專案（或它歸到的專案）沒登記子專案、或都沒對到又沒有「其他都算這個」，是 `None`。
    pub(in crate::store) fn of(
        &self,
        project: &str,
        title: &str,
        picked: Option<&str>,
    ) -> Option<Sub> {
        let (home, whole) = self.home(project);
        let subs = self.subs.get(home)?;
        let sub = |name: &str, how| {
            Some(Sub {
                project: home.to_string(),
                name: name.to_string(),
                how,
            })
        };
        if let Some(name) = picked.filter(|p| subs.iter().any(|(n, _)| n == p)) {
            return sub(name, SubHow::Picked);
        }
        if let Some(name) = whole {
            return sub(name, SubHow::Rule);
        }
        let word = foreman_core::card::scope(title);
        if let Some(name) = word.and_then(|w| self.by_scope(home, w)) {
            return sub(name, SubHow::Rule);
        }
        let (name, rest) = subs.iter().find(|(_, rest)| *rest > 0)?;
        sub(name, SubHow::Rest { ask: *rest == 2 })
    }

    /// 括號裡的字對到哪個子專案：完全一樣的優先，再來是結尾 `*` 比開頭、開頭長的優先。
    fn by_scope(&self, project: &str, word: &str) -> Option<&str> {
        let rules = self.scopes.get(project)?;
        if let Some((_, name)) = rules.iter().find(|(w, _)| w == word) {
            return Some(name);
        }
        let starts = rules.iter().filter_map(|(w, name)| {
            let head = w.strip_suffix('*')?;
            word.starts_with(head)
                .then_some((head.len(), name.as_str()))
        });
        starts.max_by_key(|(len, _)| *len).map(|(_, name)| name)
    }

    /// 一個專案（或它歸到的專案）登記過的子專案名，照登記先後；沒登記是空的。
    fn names(&self, project: &str) -> Vec<String> {
        let (home, _) = self.home(project);
        let subs = self.subs.get(home).into_iter().flatten();
        subs.map(|(name, _)| name.clone()).collect()
    }
}

/// 要存進工作的子專案：沒挑是 `None`（照標題現算）；挑了的要在那個專案（或它歸到的專案）的名單上，指揮線不收。
/// 寫進 `jobs` 只有 `write_job` 與 `plan_sub` 兩處，都叫這支：網頁、程式自己開的、事後改的都繞不過。
pub(in crate::store) fn checked(
    conn: &Connection,
    project: &str,
    given: Option<&str>,
    leads: bool,
) -> Result<Option<String>, StoreError> {
    let Some(given) = given else {
        return Ok(None);
    };
    let groups = Groups::read(conn)?;
    let (home, _) = groups.home(project);
    let all = groups.names(project);
    let why = if leads {
        NoSubWhy::Lead
    } else if all.is_empty() {
        NoSubWhy::NoneHere
    } else if all.iter().any(|n| n == given) {
        return Ok(Some(given.to_string()));
    } else {
        NoSubWhy::NotListed
    };
    Err(StoreError::NoSub {
        project: home.to_string(),
        given: given.to_string(),
        all,
        why,
    })
}

/// 這個專案、這個標題（與挑的）會分到哪個子專案；開工作之前問（`cmd_job/new.rs` 經 `Reader::sub_for`）。
pub(in crate::store) fn sub_for(
    conn: &Connection,
    project: &str,
    title: &str,
    picked: Option<&str>,
) -> Result<Option<Sub>, StoreError> {
    Ok(Groups::read(conn)?.of(project, title, picked))
}

/// 從工作 `from` 長出來的新工作要帶的子專案：`from` 挑過、名字在新工作那個專案（或它歸到的專案）的名單上、
/// 新工作不是統籌，三樣都成立才帶；其他回 `None`（照標題現算）。名單外的不帶、不報錯，不讓一個舊名字卡住重開或小修。
pub(in crate::store) fn inherited(
    conn: &Connection,
    from: JobId,
    project: &str,
    leads: bool,
) -> Result<Option<String>, StoreError> {
    if leads {
        return Ok(None);
    }
    let sql = "SELECT sub FROM jobs WHERE id = ?1";
    let picked: Option<Option<String>> = conn.query_row(sql, [from], |r| r.get(0)).optional()?;
    let Some(picked) = picked.flatten() else {
        return Ok(None);
    };
    Ok(names(conn, project)?.contains(&picked).then_some(picked))
}

/// 一個專案（或它歸到的專案）登記過的子專案名；沒登記是空的。
pub(in crate::store) fn names(conn: &Connection, project: &str) -> Result<Vec<String>, StoreError> {
    Ok(Groups::read(conn)?.names(project))
}

/// 凍結那份步驟表是不是指揮線的；讀不出來的當一般工作。
pub(in crate::store) fn leads(conn: &Connection, fingerprint: &str) -> bool {
    super::frozen(conn, fingerprint).is_ok_and(|f| f.table.leads())
}

/// 這件工作分到哪個子專案；指揮線、沒登記的專案是 `None`。
pub(in crate::store) fn of_job(conn: &Connection, job: JobId) -> Result<Option<Sub>, StoreError> {
    let sql = "SELECT project, title, sub, fingerprint FROM jobs WHERE id = ?1";
    let row = conn
        .query_row(sql, [job], |r| {
            Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?))
        })
        .optional()?;
    let Some((project, title, sub, fingerprint)) = row else {
        return Ok(None);
    };
    let (project, title, sub, fingerprint): (String, String, Option<String>, String) =
        (project, title, sub, fingerprint);
    let sub = Groups::read(conn)?.of(&project, &title, sub.as_deref());
    Ok(sub.filter(|_| !leads(conn, &fingerprint)))
}

/// 網頁整包裡一件工作的子專案：分到哪（指揮線、沒登記的是 `None`）、改回照標題會分到哪、那個專案有沒有登記子專案。
#[derive(Debug, Default)]
pub(in crate::store) struct Placed {
    pub(in crate::store) sub: Option<Sub>,
    pub(in crate::store) auto: Option<String>,
    pub(in crate::store) here: bool,
}

/// 這幾件（編號、專案、標題、挑的、指紋）各分到哪：分法只讀一次，同一份步驟表只解一次（做完的工作讀出來不帶步驟表，
/// 所以指揮線照指紋認，跟 `list` 同一套）。
pub(in crate::store) fn placed(
    conn: &Connection,
    rows: Vec<(JobId, String, String, Option<String>, String)>,
) -> Result<BTreeMap<JobId, Placed>, StoreError> {
    let groups = Groups::read(conn)?;
    let mut lead_of: BTreeMap<String, bool> = BTreeMap::new();
    let mut out = BTreeMap::new();
    for (id, project, title, picked, fingerprint) in rows {
        let here = !groups.names(&project).is_empty();
        let lead = here
            && *lead_of
                .entry(fingerprint)
                .or_insert_with_key(|f| leads(conn, f));
        let place = if lead || !here {
            Placed {
                here,
                ..Placed::default()
            }
        } else {
            Placed {
                sub: groups.of(&project, &title, picked.as_deref()),
                auto: groups.of(&project, &title, None).map(|s| s.name),
                here,
            }
        };
        out.insert(id, place);
    }
    Ok(out)
}

/// 登記過子專案的專案，照登記先後：涵蓋哪些專案（各歸到哪個子專案）、每個子專案的名字、括號裡的字、標題都沒對到的算不算它。
/// 網頁整包頂層那份（`web/data/mod.rs` 的 `subprojects`），每次現讀。
pub(in crate::store) fn board(conn: &Connection) -> Result<Vec<SubBoard>, StoreError> {
    let sql = "SELECT project, name, rest FROM subprojects ORDER BY rowid";
    let mut stmt = conn.prepare(sql)?;
    let rows = stmt.query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))?;
    let mut out: Vec<SubBoard> = Vec::new();
    for row in rows {
        let (project, name, rest): (String, String, i64) = row?;
        let i = match out.iter().position(|b| b.project == project) {
            Some(i) => i,
            None => {
                out.push(SubBoard {
                    project: project.clone(),
                    covers: Vec::new(),
                    names: Vec::new(),
                });
                out.len() - 1
            }
        };
        out[i].names.push(SubBoardName {
            name,
            scopes: Vec::new(),
            rest,
        });
    }
    let sql = "SELECT project, kind, word, name FROM subproject_rules ORDER BY rowid";
    let mut stmt = conn.prepare(sql)?;
    let rows = stmt.query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)))?;
    for row in rows {
        let (project, kind, word, name): (String, String, String, String) = row?;
        let Some(b) = out.iter_mut().find(|b| b.project == project) else {
            continue;
        };
        if kind == "project" {
            if !b.covers.iter().any(|(p, _)| *p == word) {
                b.covers.push((word, name));
            }
        } else if let Some(n) = b.names.iter_mut().find(|n| n.name == name) {
            n.scopes.push(word);
        }
    }
    Ok(out)
}

/// 每個子專案的規則與幾件：算沒結束與做完的，不算放棄的、不算指揮線（做完的指揮線也不算）。現算。
pub(in crate::store) fn list(conn: &Connection) -> Result<Vec<SubprojectRow>, StoreError> {
    let groups = Groups::read(conn)?;
    let mut counts: BTreeMap<(String, String), i64> = BTreeMap::new();
    let mut lead_of: BTreeMap<String, bool> = BTreeMap::new();
    let sql =
        "SELECT project, title, sub, fingerprint FROM jobs WHERE status <> 'cancelled' ORDER BY id";
    let mut stmt = conn.prepare(sql)?;
    let rows = stmt.query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)))?;
    for row in rows {
        let (project, title, sub, fingerprint): (String, String, Option<String>, String) = row?;
        let Some(found) = groups.of(&project, &title, sub.as_deref()) else {
            continue;
        };
        let lead = *lead_of
            .entry(fingerprint)
            .or_insert_with_key(|f| leads(conn, f));
        if !lead {
            *counts.entry((found.project, found.name)).or_default() += 1;
        }
    }
    let mut out = Vec::new();
    for (project, subs) in &groups.subs {
        for (name, rest) in subs {
            let sql = "SELECT word FROM subproject_rules WHERE project = ?1 AND name = ?2 AND kind = ?3 ORDER BY word";
            let mut stmt = conn.prepare(sql)?;
            let mut words = |kind: &str| -> Result<Vec<String>, StoreError> {
                let all = stmt.query_map(params![project, name, kind], |r| r.get(0))?;
                Ok(all.collect::<Result<_, _>>()?)
            };
            let (scopes, projects) = (words("scope")?, words("project")?);
            out.push(SubprojectRow {
                project: project.clone(),
                name: name.clone(),
                scopes,
                projects,
                rest: match rest {
                    1 => Some(SubRest::Plain),
                    2 => Some(SubRest::Ask),
                    _ => None,
                },
                jobs: counts
                    .get(&(project.clone(), name.clone()))
                    .copied()
                    .unwrap_or(0),
            });
        }
    }
    Ok(out)
}

/// 括號裡的字不能這樣登記的原因：`*` 只能一個、放在結尾，不能只有 `*`。
fn scope_refused(word: &str) -> Option<String> {
    if word == "*" {
        return Some("只寫 * 等於什麼字都算，標題都沒對到的改用 --rest".to_string());
    }
    let stars = word.matches('*').count();
    (stars > 1 || (stars == 1 && !word.ends_with('*')))
        .then(|| format!("「{word}」的 * 只能放在結尾、寫一個"))
}

/// 沒登記過、也沒有工作用過的專案名。
fn unheard(conn: &Connection, project: &str) -> Result<bool, StoreError> {
    let sql = "SELECT EXISTS (SELECT 1 FROM projects WHERE name = ?1) \
         OR EXISTS (SELECT 1 FROM jobs WHERE project = ?1)";
    Ok(!conn.query_row(sql, [project], |r| r.get::<_, bool>(0))?)
}

/// 登記一個子專案：沒有就建，有就加；字、「其他都算這個」、整個專案原本給別的子專案的改過來。
/// 不收的（成串、成圈、`*` 不在結尾、寫自己、「不分專案」）整筆不寫。
pub(in crate::store) fn set(
    conn: &mut Connection,
    act: &SubprojectSet,
) -> Result<SubprojectDone, StoreError> {
    let tx = conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
    let (project, name) = (act.project.as_str(), act.name.as_str());
    let no = |why: String| Err(StoreError::SubprojectRefused(why));
    if project == NO_PROJECT {
        return no(format!("「{NO_PROJECT}」不是專案，沒有子專案"));
    }
    let sql = "SELECT project FROM subproject_rules WHERE kind = 'project' AND word = ?1";
    let home: Option<String> = tx.query_row(sql, [project], |r| r.get(0)).optional()?;
    if let Some(home) = home {
        return no(format!(
            "「{project}」整個算「{home}」的子專案，不能自己再分"
        ));
    }
    for word in &act.scopes {
        if let Some(why) = scope_refused(word.as_str()) {
            return no(why);
        }
    }
    for other in act.projects.iter().map(Words::as_str) {
        if let Some(why) = home_refused(&tx, project, other)? {
            return no(why);
        }
    }
    let sql = "INSERT OR IGNORE INTO subprojects (project, name) VALUES (?1, ?2)";
    let new = tx.execute(sql, params![project, name])? == 1;
    let mut moved = Vec::new();
    for word in act.scopes.iter().map(Words::as_str) {
        let sql =
            "SELECT name FROM subproject_rules WHERE project = ?1 AND kind = 'scope' AND word = ?2";
        let was: Option<String> = tx
            .query_row(sql, [project, word], |r| r.get(0))
            .optional()?;
        if let Some(was) = was.filter(|was| was != name) {
            let word = word.to_string();
            moved.push(SubMoved::Scope { word, was });
        }
        let sql = "INSERT INTO subproject_rules (project, kind, word, name) VALUES (?1, 'scope', ?2, ?3) \
             ON CONFLICT (project, kind, word) DO UPDATE SET name = excluded.name";
        tx.execute(sql, params![project, word, name])?;
    }
    let mut unheard_all = Vec::new();
    for other in act.projects.iter().map(Words::as_str) {
        let sql = "SELECT project, name FROM subproject_rules WHERE kind = 'project' AND word = ?1";
        let was: Option<(String, String)> = tx
            .query_row(sql, [other], |r| Ok((r.get(0)?, r.get(1)?)))
            .optional()?;
        if let Some((home, was)) = was.filter(|(h, n)| (h.as_str(), n.as_str()) != (project, name))
        {
            let sql = "DELETE FROM subproject_rules WHERE kind = 'project' AND word = ?1";
            tx.execute(sql, [other])?;
            let project = other.to_string();
            moved.push(SubMoved::Project { project, home, was });
        }
        let sql = "INSERT INTO subproject_rules (project, kind, word, name) VALUES (?1, 'project', ?2, ?3) \
             ON CONFLICT (project, kind, word) DO UPDATE SET name = excluded.name";
        tx.execute(sql, params![project, other, name])?;
        if unheard(&tx, other)? {
            unheard_all.push(other.to_string());
        }
    }
    if let Some(rest) = act.rest {
        let sql = "SELECT name FROM subprojects WHERE project = ?1 AND rest > 0";
        let was: Option<String> = tx.query_row(sql, [project], |r| r.get(0)).optional()?;
        if let Some(was) = was.filter(|was| was != name) {
            moved.push(SubMoved::Rest { was });
        }
        let sql = "UPDATE subprojects SET rest = 0 WHERE project = ?1 AND rest > 0";
        tx.execute(sql, [project])?;
        let code = match rest {
            SubRest::Plain => 1,
            SubRest::Ask => 2,
        };
        let sql = "UPDATE subprojects SET rest = ?3 WHERE project = ?1 AND name = ?2";
        tx.execute(sql, params![project, name, code])?;
    }
    if unheard(&tx, project)? {
        unheard_all.insert(0, project.to_string());
    }
    tx.commit()?;
    Ok(SubprojectDone {
        new,
        moved,
        unheard: unheard_all,
    })
}

/// `project` 的子專案要整個涵蓋 `other` 時不收的原因：寫自己、「不分專案」、`other` 自己有子專案或涵蓋別的（成串、成圈）。
fn home_refused(
    conn: &Connection,
    project: &str,
    other: &str,
) -> Result<Option<String>, StoreError> {
    if other == project {
        return Ok(Some(format!("--project 不能寫「{project}」自己")));
    }
    if other == NO_PROJECT {
        return Ok(Some(format!("「{NO_PROJECT}」不是專案，不能整個算進來")));
    }
    let sql = "SELECT EXISTS (SELECT 1 FROM subprojects WHERE project = ?1)";
    if conn.query_row(sql, [other], |r| r.get::<_, bool>(0))? {
        return Ok(Some(format!(
            "「{other}」自己登記了子專案，不能整個算「{project}」的"
        )));
    }
    let sql =
        "SELECT EXISTS (SELECT 1 FROM subproject_rules WHERE project = ?1 AND kind = 'project')";
    if conn.query_row(sql, [other], |r| r.get::<_, bool>(0))? {
        return Ok(Some(format!(
            "「{other}」自己涵蓋了別的專案，不能再整個算「{project}」的"
        )));
    }
    Ok(None)
}
