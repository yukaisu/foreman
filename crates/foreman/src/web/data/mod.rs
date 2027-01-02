//! 從資料檔組出新首頁要的資料：首頁一整包、點開一件的面板、產出資料夾裡哪些檔能給。只讀，不寫。
//!
//! 欄位、代號、什麼情況給什麼，一律照 `web/format/README.md`；組出來的由假資料那套檢查查
//! （`tests/web_fixtures_store.rs` 把一個真的資料檔組成情境 `from-store`，整包與面板兩支檢查照查）。
//!
//! 刻意這樣，改之前先讀：
//! - 讀資料檔只准經過 `Reader::one_read`：一包裡每個欄位要是同一刻的樣子。底下的函式只收 `Snap`，
//!   入口裡繞過它直接用 `Reader` 的話 `tests/web_data.rs` 掃原始碼會紅。
//! - 「要不要你出手」只用讀工作時算好的 `Readable.you`，這裡只換成網頁的寫法。
//! - 一件工作附帶的資料壞了（例如摘要那句存成數字）只空那一格，工作照常顯示，整包的 `health` 多一則
//!   寫哪一件哪一格；使用者選的，理由是一句摘要壞了不該讓整件停擺。
//! - 停在先看那關的改版工作只出改版報告（`revisions`），不列進 `jobs`（`src/upgrade_view.rs`）。
//! - 還沒接上的那幾欄（沒給 `--digest` 時含每日整理）整欄不放（見格式說明「可以整欄不給的」），不給空值：空值會被畫成「真的沒有」。

mod chores;
mod extra;
pub(crate) mod files;
mod job;
mod panel;
mod sort;

pub use crate::upgrade_view::{RevisionNow, looking};
pub use extra::LABELS;
pub use files::mockup_dir;
pub use job::{named, seen};

use crate::paused_work::Asked;
use crate::prevent_view;
use crate::store::read::{Reader, mentioned};
use crate::store::snap::{Head, Side, Snap};
use crate::store::{IGNORE_PACE, JobId, Millis, Read, START_WHEN_MET, StoreError, SubBoardName};
use crate::upgrade_view as upgrade;
use crate::worker::gate::Gate;
use extra::{Bad, Extra};
use serde_json::{Value, json};
use std::collections::BTreeMap;
use std::path::PathBuf;

use crate::web::source::{Ask, FORMAT, FileKind, Miss};

impl From<StoreError> for Miss {
    fn from(e: StoreError) -> Miss {
        Miss::Server(e.to_string())
    }
}

/// 首頁一整包，起 AI 前那幾關都過（沒有工作被擋、7 天那道擋有給）。測試與假資料用。
pub fn home(reader: &Reader, now: Millis) -> Result<Value, StoreError> {
    home_gated(reader, now, &Gate::new(true))
}

/// 首頁一整包。`boot`、`paired`、`buttons_open`、`buttons_off_raw`、`web_version`、`discuss` 六欄不在裡面：
/// 那是「這個瀏覽器、這次開機」的事，由送出去的那一層補。
/// `gate` 是看工人的那一塊最近一輪算的起 AI 前那幾關：每件的 `ai.blocked` 與沒設擋的那則 `health` 從它現算，不存。
#[expect(
    clippy::too_many_lines,
    reason = "首頁一整包的每一塊在同一次讀取裡算出來，各塊的數字才對得起來"
)]
pub fn home_gated(reader: &Reader, now: Millis, gate: &Gate) -> Result<Value, StoreError> {
    // 讀日報的檔不佔著唯讀交易。
    let digest = gate.digest().map(|d| d.home(now));
    reader.one_read(|s| {
        let all = s.jobs()?;
        // 停在先看那關的改版工作只出改版報告，`jobs` 不再列那件（同一件事不出現兩次）。
        let looking = upgrade::looking(s, &all)?;
        let revisions = upgrade::revisions(s, &looking)?;
        let hidden: Vec<JobId> = looking.iter().map(|(r, _)| r.row.id).collect();
        let reads: Vec<Read> = all
            .into_iter()
            .filter(|r| !hidden.contains(&r.id()))
            .collect();
        let (jobs, bad) = jobs(s, &reads, now, gate)?;
        let (mut health, mut upgrade_raw) = (Vec::new(), None::<String>);
        let backup = gate.backup_health();
        for a in s.alerts()? {
            // 有更新的一次（換了字或收掉）還沒寫進資料檔：舊的那則不列。
            if a.kind == crate::store::ALERT_BACKUP && backup.is_some() {
                continue;
            }
            // 換新版沒換成只放 `upgrade_raw`，頁頂才不會同一件事寫兩行。
            if a.kind == crate::store::ALERT_UPGRADE {
                upgrade_raw = match upgrade_raw {
                    _ if a.raw.is_empty() => upgrade_raw,
                    Some(before) => Some(format!("{before}；{}", a.raw)),
                    None => Some(a.raw),
                };
            } else {
                health.push(json!({"raw": a.raw, "since": a.since}));
            }
        }
        health.extend(
            bad.iter()
                .map(|b| json!({"raw": b.raw, "since": b.since})),
        );
        if let Some((raw, since)) = gate.health() {
            health.push(json!({"raw": raw, "since": since.unwrap_or(now)}));
        }
        if let Some((raw, since)) = gate.gitleaks_health() {
            health.push(json!({"raw": raw, "since": since}));
        }
        if let Some((raw, since)) = gate.editor_health() {
            health.push(json!({"raw": raw, "since": since}));
        }
        if let Some((raw, since)) = gate.places_health() {
            health.push(json!({"raw": raw, "since": since}));
        }
        if let Some((raw, since)) = gate.lessons_health() {
            health.push(json!({"raw": raw, "since": since}));
        }
        if let Some((raw, since)) = gate.trouble() {
            let raw = format!("控制程式有一件事一直做不成：{raw}");
            health.push(json!({"raw": raw, "since": since}));
        }
        if let Some((raw, since)) = backup.filter(|(raw, _)| !raw.is_empty()) {
            health.push(json!({"raw": raw, "since": since}));
        }
        // 放棄後的收尾連不上、正在重試：一件一則，收好就沒了（不存進提醒表）。
        for t in s.tidies_failing()? {
            let since = t.since.unwrap_or(now);
            health.push(json!({"raw": t.raw(now), "since": since}));
        }
        // 查停下原因的這一套自己連續 3 次沒查成（`Snap::checkups_failing`，不存進提醒表）。
        if let Some(c) = s.checkups_failing(now)? {
            health.push(json!({"raw": c.raw(), "since": c.since}));
        }
        // 從 7 天前那天零點算起：`since` 一天才換一次，畫面才不會每次重抓都當成「有變」整頁重畫、寫「剛剛開始」。
        let from = crate::taipei::day_start(now - (STALE_DAYS - 1) * DAY);
        let (total, stale) = s.press_days(&crate::taipei::date(from))?;
        if let Some(raw) = stale_rate(total, stale) {
            health.push(json!({"raw": raw, "since": from}));
        }
        health.extend(prevent_view::reminder(s, now)?);
        let accounts: Vec<Value> = s
            .accounts()?
            .into_iter()
            .map(|a| {
                let usage: Vec<Value> = a
                    .usage
                    .iter()
                    .map(|(span, used, at)| json!({"span": span, "used": used, "resets_at": at}))
                    .collect();
                let stopped = a
                    .stopped
                    .map(|(since, until, raw)| json!({"since": since, "until": until, "raw": raw}));
                json!({"account": a.account, "stopped": stopped, "usage": usage, "read_at": a.read_at})
            })
            .collect();
        let when_met = when_met(s, &jobs)?;
        let mut all = json!({
            "format": FORMAT,
            "at": now,
            "mode": "normal",
            "last_seen_all_at": s.seen_all_at()?,
            // 頁面層接了〔記下〕（`note_press.rs`）、〔全部看過〕（`web/press/mod.rs`）與兩個開關。
            "buttons": {"B01": {"can": true}, "B08": {"can": true}, "B93": {"can": true}, "B94": {"can": true}},
            "revisions": revisions,
            "jobs": jobs,
            "reports": upgrade::reports(s, now)?,
            "upgrade_raw": upgrade_raw,
            "health": health,
            "accounts": accounts,
            "wrap_up": crate::wrap_view::wrap_up(s, now)?,
            "chores": chores::chores(s, now)?,
            "notes": crate::note_view::open(s)?,
            "notes_dropped": crate::note_view::dropped(s, now)?,
            "new_job": s.new_job()?,
            "subprojects": subprojects(s)?,
            "when_met": when_met,
            "prevent": prevent_view::count(s)?,
        });
        // 平常整欄不給。給「上一輪幾點」的話每秒都在變，整頁會一直重畫；這個值停住期間不變。
        if let Some(since) = gate.stalled_since(now) {
            all["stalled_since"] = json!(since);
        }
        if let Some(digest) = &digest {
            all["digest"] = digest.clone();
        }
        Ok(all)
    })
}

/// 條件到了自己開始的兩個開關、被擋著幾件、最後一次讀到的 7 天用量（還沒讀過是 null）。
fn when_met(s: &Snap, jobs: &[Value]) -> Result<Value, StoreError> {
    let held = |j: &&Value| !j["card"]["wait"]["held_by"].is_null();
    let pace = s.pace()?.map(|p| {
        json!({"account": p.account, "used": p.used, "expected": p.expected, "read_at": p.read_at, "why": p.why})
    });
    Ok(json!({
        "on": s.switch_on(START_WHEN_MET)?,
        "ignore_pace": s.switch_on(IGNORE_PACE)?,
        "held": jobs.iter().filter(held).count(),
        "pace": pace,
    }))
}

const DAY: Millis = 86_400_000;
/// 畫面過期比例看最近幾天（含今天，台北日期）。
const STALE_DAYS: i64 = 7;
/// 至少按幾次才算比例：次數太少時一兩次過期就超過，提醒會亂跳。
const STALE_MIN: i64 = 20;

/// 網頁按鈕回「畫面過期」佔幾成：超過 5% 代表版本號的比法太嚴、使用者常被擋，頁頂提醒一行，要不要改比法由人決定
/// （只記、不自動調）。每次組整包現算，不存。剛好 5% 不算超過。
pub fn stale_rate(total: i64, stale: i64) -> Option<String> {
    if total < STALE_MIN || stale * 20 <= total {
        return None;
    }
    let pct = (stale * 100 + total / 2) / total;
    Some(format!(
        "最近 {STALE_DAYS} 天網頁按鈕按了 {total} 次，{stale} 次（{pct}%）回畫面過期，超過 5%，要回頭看版本號的比法"
    ))
}

/// 登記過子專案的專案，照登記先後（判斷在 `store/subproject.rs` 的 `board`，這裡只換寫法）。
fn subprojects(s: &Snap) -> Result<Vec<Value>, StoreError> {
    let names = |n: &[SubBoardName]| -> Vec<Value> {
        n.iter()
            .map(|n| json!({"name": n.name, "scopes": n.scopes, "rest": n.rest}))
            .collect()
    };
    let covers = |c: &[(String, String)]| -> Vec<Value> {
        c.iter()
            .map(|(project, name)| json!({"project": project, "name": name}))
            .collect()
    };
    Ok((s.subprojects()?.iter())
        .map(|b| json!({"project": b.project, "covers": covers(&b.covers), "names": names(&b.names)}))
        .collect())
}

/// 這幾件工作各組成一筆，照給的順序；第二個是讀壞的那幾格。
fn jobs(
    s: &Snap,
    reads: &[Read],
    now: Millis,
    gate: &Gate,
) -> Result<(Vec<Value>, Vec<Bad>), StoreError> {
    let ids: Vec<JobId> = reads.iter().map(Read::id).collect();
    let mut sides = s.sides(&ids, now)?;
    let mut named = mentioned(reads);
    named.extend(sides.values().filter_map(|s| s.wait.as_ref()?.on.parts().2));
    let heads: BTreeMap<JobId, Head> = s.heads(&named)?;
    let mut bad = Vec::new();
    let mut out = Vec::new();
    for read in reads {
        let id = read.id();
        let side = sides.remove(&id).unwrap_or_default();
        let mut extra = Extra::new(id, &side, &mut bad);
        if let Read::Ok(r) = read {
            extra.swaps = s.swaps_at_stop(r)?;
            extra.checkup = s.checkup_at_stop(r, side.pr.as_ref().map(|p| p.state.as_str()))?;
        }
        // 做到好停在合併的原因：只有真的停在那裡的才查（一件一次，不是每件都查）。
        let at_merge = {
            let seen = job::seen(read, &side, now);
            seen.through().is_some() && seen.stopped_at_merge()
        };
        let stop = match read {
            Read::Ok(r) if at_merge => s.through_stop(r)?,
            _ => None,
        };
        let blocked = gate.blocked(id);
        let one = job::one(
            read,
            &side,
            &extra,
            &heads,
            now,
            blocked.as_ref(),
            stop.as_ref(),
        );
        out.push(one);
    }
    Ok((out, bad))
}

/// 按鈕送出時要看的這一件：讀到的樣子與附帶的資料（跟組整包同一份）；沒有這件回 `None`。
pub fn for_press(
    reader: &Reader,
    id: JobId,
    now: Millis,
) -> Result<Option<(Read, Side)>, StoreError> {
    reader.one_read(|s| {
        let Some(read) = s.job(id)? else {
            return Ok(None);
        };
        let side = s.sides(&[id], now)?.remove(&id).unwrap_or_default();
        Ok(Some((read, side)))
    })
}

/// 按改版報告的按鈕前讀那份改版工作（同一次讀）：不是改版工作回 `None`，讀不出來回 `Some(Err(原文))`。
pub fn revision_for_press(
    reader: &Reader,
    id: JobId,
) -> Result<Option<Result<RevisionNow, String>>, StoreError> {
    reader.one_read(|s| upgrade::revision_now(s, id))
}

/// 一件工作在整包裡那一筆（按鈕成功後回給畫面換掉那一列）；沒有這件回 `None`。
/// 附帶資料讀壞的那幾格照組整包的規矩空著（頁頂的提醒等下次重抓整包時才有）。
pub fn one_job(
    reader: &Reader,
    id: JobId,
    now: Millis,
    gate: &Gate,
) -> Result<Option<Value>, StoreError> {
    reader.one_read(|s| {
        let Some(read) = s.job(id)? else {
            return Ok(None);
        };
        let (mut jobs, _) = jobs(s, std::slice::from_ref(&read), now, gate)?;
        Ok(jobs.pop())
    })
}

/// 點開面板要的內容，沒接每日整理。測試用。
pub fn panel(reader: &Reader, ask: Ask, now: Millis) -> Result<Value, Miss> {
    panel_gated(reader, &Gate::new(true), ask, now).map(|(all, _)| all)
}

/// 點開面板要的內容，回整個成功的回應，與做到一半的程式要怎麼算（`paused_work` 在這裡是 null，`Live::panel` 補）。
/// 產出清單在讀完資料檔之後才去看資料夾，不佔著唯讀交易。
pub fn panel_gated(
    reader: &Reader,
    gate: &Gate,
    ask: Ask,
    now: Millis,
) -> Result<(Value, Option<Asked>), Miss> {
    let id = match ask {
        Ask::Job(id) => id,
        Ask::Revision(id) => {
            let panel = reader.one_read(|s| upgrade::revision_panel(s, id, now))??;
            let all = json!({"format": FORMAT, "ok": true, "revision_panel": panel});
            return Ok((all, None));
        }
        Ask::Report(id) => {
            let panel = reader.one_read(|s| upgrade::report_panel(s, id))??;
            let all = json!({"format": FORMAT, "ok": true, "report_panel": panel});
            return Ok((all, None));
        }
        Ask::Prevent => {
            let page = reader.one_read(prevent_view::page)?;
            return Ok((json!({"format": FORMAT, "ok": true, "prevent": page}), None));
        }
        // 不寫 `_`：多一種面板時這裡編不過，逼著想清楚這一關給不給。
        Ask::Digest(date) => return Ok((digest_panel(reader, gate, &date)?, None)),
        Ask::Standup(_) => {
            return Err(Miss::NotFound(NOT_WIRED.to_string()));
        }
    };
    let (mut panel, dir, paused) = reader.one_read(|s| panel::read(s, id, now))??;
    panel["outputs"] = match dir {
        Some(dir) => files::outputs(&dir, now),
        None => Value::Null,
    };
    let all = json!({"format": FORMAT, "ok": true, "panel": panel});
    Ok((all, paused))
}

const NOT_WIRED: &str = "這一關還沒接上";

/// 每日整理的一天：檔在交易外面讀，交易裡只查哪幾則開成了工作。
fn digest_panel(reader: &Reader, gate: &Gate, date: &str) -> Result<Value, Miss> {
    let digest = gate
        .digest()
        .ok_or_else(|| Miss::NotFound(NOT_WIRED.to_string()))?;
    let items = digest.read(date).map(|d| d.items).unwrap_or_default();
    let taken = reader.one_read(|s| {
        let mut taken = BTreeMap::new();
        for i in &items {
            if let Some(job) = s.digest_taken(&i.date, &i.key, &i.url)? {
                taken.insert(i.id, job);
            }
        }
        Ok(taken)
    })?;
    let panel = (digest.panel(date, &taken).map_err(Miss::Server)?)
        .ok_or_else(|| Miss::NotFound(format!("找不到 {date} 的每日整理")))?;
    Ok(json!({"format": FORMAT, "ok": true, "digest_panel": panel}))
}

/// 產出資料夾裡的一個檔：路徑與種類。只給清單上列得出來的（`files::listed` 一條規則管清單與這裡）。
pub fn output(reader: &Reader, job: JobId, name: &str) -> Result<(PathBuf, FileKind), Miss> {
    let dir = reader.one_read(|s| s.output_dir(job))?;
    let found = dir.and_then(|dir| files::listed(&dir, name));
    found.ok_or_else(|| Miss::NotFound(format!("工作 {job} 的產出裡沒有「{name}」")))
}

/// 第 `n` 版示意圖的一張圖在哪；只收那一版列的檔名。
pub fn mockup_image(reader: &Reader, job: JobId, n: i64, name: &str) -> Result<PathBuf, Miss> {
    let (row, dir) = reader.one_read(|s| Ok((s.mockup(job, n)?, s.output_dir(job)?)))?;
    let on_list = row
        .and_then(|m| extra::images(&m.images).ok())
        .is_some_and(|images| images.iter().any(|i| i.name == name));
    let path = dir.filter(|_| on_list).and_then(|dir| {
        let dir = mockup_dir(&dir, n);
        files::listed(&dir.to_string_lossy(), name).map(|(path, _)| path)
    });
    path.ok_or_else(|| Miss::NotFound(format!("工作 {job} 第 {n} 版示意圖裡沒有「{name}」")))
}
