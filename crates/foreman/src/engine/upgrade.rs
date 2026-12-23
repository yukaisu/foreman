//! 改版工作的四格程式動作（步驟表 `tables/upgrade.toml`）：讀資料檔、寫 AI 資料夾裡的題目檔、讀答案檔，
//! 算好之後整格的結果跟要記的東西用一筆 `Store::upgrade` 寫進去。判斷過不過的規則在 `foreman_core::upgrade`。
//!
//! - wait：一般改版直接過。補判（`upgrades.again_of` 有值）等要再判的那幾件（`again_targets`）都停下（`busy` 不成立）
//!   才過；同一張表有編號比自己大、還沒結束的改版工作（新改版在排），或從開補判起滿 `AGAIN_WAIT`，也過。
//!   等的時候回 `NotYet`、不寫資料檔，巡查下一輪再看；被砍重領照樣判，不會多做。
//! - list：要換去的那版已經不是現行版（輪到時被更新的版本取代）就交回 judge＝0、記一句「被第 N 版取代」。
//!   否則列出用舊版、還沒結束的工作（試用版的不算；補判只列 `again_targets` 那幾件），AI 在跑的記成 running、
//!   不給判（等它停下由補判再判一輪，見 `store/apply.rs` 的 `apply_items`；補判自己列到在跑的照舊版）；
//!   寫 `upgrade/input.md`（補判的每件多一行上一輪判了什麼）。被砍重做時，已經記過的那幾件照原樣用（不重列），
//!   題目檔重寫。存的狀態讀不出來的不判、不換，記進 `upgrades.skipped`（報告、通知、指令三處列出）。
//! - check：先找這次進格已經搬開的答案檔 `upgrade/used/answer-<第幾次進格>.json`，沒有才把 `upgrade/answer.json`
//!   改名搬過去再讀：被砍重做讀同一份、不白退一次；重判時 AI 沒寫新檔就是沒交，不會讀到上一輪的。
//!   搬過去的那份不是一般的檔（被換成管道這類）或太大：停下等你，那份改名成 `answer-<第幾次進格>.bad`；按重試時讀新交的，
//!   沒有新的就當沒交、退回給 AI 重寫。
//!   「第二次不過」只數最後一次在關卡被退回之後的進格（從歷史讀）。
//! - apply：交給資料檔那邊逐件換、記要再判的、開補判（`store/apply.rs` 的 `apply_items`）。
//!
//! 做不下去的（沒設 AI 資料夾、讀不到凍結的表、寫不了題目檔）送「沒做完」，改版工作停下等你按再試；
//! 資料檔暫時讀不了（`Db`、`Io`）照巡查的 Retry，下一輪再來。

use super::outside::Outside;
use super::{Engine, Hand, Outcome, Store, outcome_of};
use crate::read_file::{RUN_FILE_MAX, is_odd, read_regular};
use crate::store::{
    AGAIN_WAIT, CheckResult, ItemRow, ItemVerdict, JobId, Millis, NewItem, Read, Readable, Skipped,
    StoreError, UpgradeRow, UpgradeWrite,
};
use crate::worker::watch::claim_work;
use foreman_core::criteria::Report;
use foreman_core::decide::{Event, Job, Note, Status};
use foreman_core::snapshot::Frozen;
use foreman_core::upgrade::{self, Group, Listed, Question, Settled, Verdict};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

/// `ITEM_OUTCOMES` 裡「列出還沒判」「列出時 AI 正在跑」那兩個。
const LISTED: &str = crate::store::ITEM_OUTCOMES[0];
const RUNNING: &str = crate::store::ITEM_OUTCOMES[1];

/// 做不下去：原因寫給你看，改版工作停下等你。帶著資料檔暫時讀不了的錯（`Db`、`Io`）時不停，巡查下一輪再來。
struct Stuck(String, Option<StoreError>);

impl From<StoreError> for Stuck {
    fn from(e: StoreError) -> Stuck {
        let why = e.to_string();
        match e {
            StoreError::Db(_) | StoreError::Io(_) | StoreError::Closed => Stuck(why, Some(e)),
            _ => Stuck(why, None),
        }
    }
}

fn stuck(why: String) -> Stuck {
    Stuck(why, None)
}

/// 改版那一格的入口。`r` 是改版工作本身，`now` 是巡查這一輪的時間（wait 與 list 算補判等了多久）。
pub(super) fn run<S: Store, H: Hand, O: Outside>(
    e: &mut Engine<S, H, O>,
    action: &str,
    r: &Readable,
    run: u64,
    entry: u32,
    now: Millis,
) -> Result<Outcome, StoreError> {
    let job = r.row.id;
    if action == "upgrade-wait" {
        // 一般改版直接過；補判等要再判的那幾件停下，最多 24 小時，同表有新改版在排就不等。
        return match wait(e, job, now) {
            Ok(true) => e.send(
                job,
                Event::Passed {
                    run,
                    facts: BTreeMap::new(),
                    children: None,
                    report: Report::default(),
                },
            ),
            Ok(false) => Ok(Outcome::NotYet),
            Err(Stuck(_, Some(err))) => outcome_of(job, Err(err)),
            Err(Stuck(why, None)) => e.send(job, Event::Broken { run, reason: why }),
        };
    }
    let write = match action {
        "upgrade-list" => list(e, r, run, now),
        "upgrade-check" => check(e, r, run, entry),
        "upgrade-apply" => Ok(UpgradeWrite::Apply { job, run }),
        other => Err(stuck(format!("動作 {other} 還沒有程式"))),
    };
    let write = match write {
        Ok(w) => w,
        Err(Stuck(_, Some(err))) => return outcome_of(job, Err(err)),
        Err(Stuck(why, None)) => return e.send(job, Event::Broken { run, reason: why }),
    };
    outcome_of(job, e.store.upgrade(write).map(|_| ()))
}

/// 資料檔的錯包成做不下去；暫時讀不了的（`Db`、`Io`）帶著錯，`run` 照巡查的 Retry 下一輪再來。
fn db<T>(r: Result<T, StoreError>) -> Result<T, Stuck> {
    r.map_err(Stuck::from)
}

fn the_upgrade<S: Store, H: Hand, O: Outside>(
    e: &Engine<S, H, O>,
    job: JobId,
) -> Result<UpgradeRow, Stuck> {
    db(e.reader.upgrade(job))?
        .ok_or_else(|| stuck("這件不是改版工作（資料檔沒有它的改版紀錄）".to_string()))
}

/// 這張表第 `version` 版的凍結內容。
fn version<S: Store, H: Hand, O: Outside>(
    e: &Engine<S, H, O>,
    table: &str,
    version: i64,
) -> Result<Frozen, Stuck> {
    let fp = db(e.reader.fingerprint_of(table, version))?
        .ok_or_else(|| stuck(format!("{table} 表沒有登記第 {version} 版")))?;
    db(e.reader.frozen(&fp))
}

/// 改版工作的 AI 資料夾裡放題目、答案的那一層。
fn upgrade_dir<S: Store, H: Hand, O: Outside>(
    e: &Engine<S, H, O>,
    r: &Readable,
) -> Result<PathBuf, Stuck> {
    let (root, runs) = e
        .work
        .as_ref()
        .ok_or_else(|| stuck("巡查沒設 AI 的資料夾，題目檔、答案檔放不下去".to_string()))?;
    let work = claim_work(root, runs, r.row.id, r.row.created_at).map_err(stuck)?;
    Ok(work.join("upgrade"))
}

/// AI 或程式正在做它（不是停下）。停下＝停在關卡、等子工作、被停掉、該走下一格（不在本週或沒按過開始的
/// 才會留在這裡，見 `store/apply.rs` 的 `walk_on`）、還沒開始。list 判「列出時在跑」、wait 判「停下了沒」、
/// 報告數「還有幾件在跑」共用這一處。
pub(crate) fn busy(status: &Status) -> bool {
    matches!(status, Status::Running { .. })
}

/// wait 那格能不能過（規則見檔頭）。讀不回來的那件不等（不卡住補判）。
fn wait<S: Store, H: Hand, O: Outside>(
    e: &Engine<S, H, O>,
    job: JobId,
    now: Millis,
) -> Result<bool, Stuck> {
    let up = the_upgrade(e, job)?;
    let Some(of) = up.again_of else {
        return Ok(true);
    };
    if db(e.reader.newer_upgrade(job))?.is_some() || now - up.at >= AGAIN_WAIT {
        return Ok(true);
    }
    for t in db(e.reader.again_targets(of))? {
        if let Some(Read::Ok(x)) = db(e.reader.job(t))?
            && busy(&x.row.job.status)
        {
            return Ok(false);
        }
    }
    Ok(true)
}

fn list<S: Store, H: Hand, O: Outside>(
    e: &mut Engine<S, H, O>,
    r: &Readable,
    run: u64,
    now: Millis,
) -> Result<UpgradeWrite, Stuck> {
    let job = r.row.id;
    let up = the_upgrade(e, job)?;
    let (current, trial) = db(e.reader.table_state(&up.table))?
        .ok_or_else(|| stuck(format!("{} 表沒發布過", up.table)))?;
    let existing = db(e.reader.upgrade_items(job))?;
    if current != up.to && existing.is_empty() {
        return Ok(UpgradeWrite::List {
            job,
            run,
            items: Vec::new(),
            skipped: Vec::new(),
            preview: false,
            summary: Some(format!(
                "第 {} 版已經被第 {current} 版取代，交給後面那件改版",
                up.to
            )),
            judge: 0,
        });
    }
    let new = version(e, &up.table, up.to)?;
    // 補判只列原本那件留下、還要再判的；在跑的照舊版，原因分等滿了沒。
    let only = match up.again_of {
        Some(of) => Some(db(e.reader.again_targets(of))?),
        None => None,
    };
    let still = if now - up.at >= AGAIN_WAIT {
        "等滿 24 小時還在跑，照舊版"
    } else {
        "補判列出時又在跑，照舊版"
    };
    // 讀不出來的不給 AI 判、不換，記進報告（`upgrades.skipped`）；修好後下次改版再判，不另開補判。
    // 補判只記要再判的那幾件裡讀不出來的：別的讀不出來的件已經在原本那件的報告裡。
    let mut skipped = Vec::new();
    let items = if existing.is_empty() {
        let keep: Vec<i64> = std::iter::once(up.to).chain(trial).collect();
        let mut items = Vec::new();
        for (v, read) in db(e.reader.old_unfinished(&up.table, &keep))? {
            let id = match &read {
                Read::Ok(x) => x.row.id,
                Read::Unreadable(u) => u.id,
            };
            if only.as_ref().is_some_and(|o| !o.contains(&id)) {
                continue;
            }
            let x = match read {
                Read::Ok(x) => x,
                Read::Unreadable(u) => {
                    skipped.push(Skipped {
                        job: u.id,
                        title: u.title,
                        raw: u.error.to_string(),
                    });
                    continue;
                }
            };
            let old = version(e, &up.table, v)?;
            let running = busy(&x.row.job.status);
            items.push(NewItem {
                target: x.row.id,
                from_version: v,
                from_fp: x.row.fingerprint.clone(),
                cell: cell_of(&x.row.job, &old),
                running,
                problem: (running && only.is_some()).then(|| still.to_string()),
                listed: x.row.job,
            });
        }
        items
    } else {
        existing
            .iter()
            .map(|i| {
                Ok(NewItem {
                    target: i.target,
                    from_version: i.from_version,
                    from_fp: i.from_fp.clone(),
                    listed: listed_job(i)?,
                    cell: i.cell.clone(),
                    running: i.outcome == RUNNING,
                    problem: i.problem.clone(),
                })
            })
            .collect::<Result<_, Stuck>>()?
    };
    let judge = i64::try_from(items.iter().filter(|i| !i.running).count()).unwrap_or(i64::MAX);
    if judge > 0 {
        let text = input(e, &up, &new, &items)?;
        let dir = upgrade_dir(e, r)?;
        std::fs::create_dir_all(&dir)
            .and_then(|()| std::fs::write(dir.join("input.md"), text))
            .map_err(|err| stuck(format!("題目檔寫不進 {}：{err}", dir.display())))?;
    }
    // 補判照原本那件（開補判時抄進來）：原本是前三次之一才停；補判不算進前三次。
    let preview = match up.again_of {
        Some(_) => up.preview.unwrap_or(false),
        None => db(e.reader.upgrades_seen(job))? < 3,
    };
    // 被砍重做走「已經記過的照原樣用」那條路時 `skipped` 是空的：寫入那邊記過就不蓋。
    Ok(UpgradeWrite::List {
        job,
        run,
        items,
        skipped,
        preview,
        summary: None,
        judge,
    })
}

/// 補判題目裡「上一輪」那行：原本那件改版工作怎麼處理這件。
fn earlier_words(of: JobId, i: &ItemRow) -> String {
    if i.outcome == RUNNING {
        return format!("改版工作 {of} 列出時 AI 正在做它，沒判");
    }
    let verdict = i.verdict.as_deref().unwrap_or("（沒判）");
    let back = i
        .back_to
        .as_deref()
        .map_or(String::new(), |b| format!("（退回 {b}）"));
    let reason = i.reason.as_deref().unwrap_or("");
    format!(
        "改版工作 {of} 判 {verdict}{back}：{reason}；之後它動過了（往前走、被退回或補了資料），沒換"
    )
}

/// 停的格子名（照它用的那一版）。
fn cell_of(job: &Job, old: &Frozen) -> Option<String> {
    let step = match job.status {
        Status::Ready { step }
        | Status::Running { step, .. }
        | Status::WaitingYou { step, .. }
        | Status::WaitingChildren { step, .. }
        | Status::Halted { step } => step,
        Status::Pending | Status::Done | Status::Cancelled => return None,
    };
    old.table.steps.get(step).map(|s| s.id.clone())
}

fn listed_job(i: &ItemRow) -> Result<Job, Stuck> {
    serde_json::from_str(&i.listed)
        .map_err(|err| stuck(format!("工作 {} 列出時的狀態讀不回來：{err}", i.target)))
}

/// 組題目檔：每組舊版附上它到新版之間每次發布的原因。
fn input<S: Store, H: Hand, O: Outside>(
    e: &Engine<S, H, O>,
    up: &UpgradeRow,
    new: &Frozen,
    items: &[NewItem],
) -> Result<String, Stuck> {
    let publishes = db(e.reader.publishes(&up.table))?;
    let mut olds: BTreeMap<i64, (Frozen, Vec<(i64, String)>)> = BTreeMap::new();
    for it in items.iter().filter(|i| !i.running) {
        if olds.contains_key(&it.from_version) {
            continue;
        }
        let whys = publishes
            .iter()
            .filter(|(v, role, _)| *v > it.from_version && *v <= up.to && role != "drop_trial")
            .map(|(v, _, why)| (*v, why.clone()))
            .collect();
        olds.insert(
            it.from_version,
            (version(e, &up.table, it.from_version)?, whys),
        );
    }
    let groups: Vec<Group> = olds
        .iter()
        .map(|(v, (old, whys))| Group {
            version: *v,
            old,
            whys,
        })
        .collect();
    // 補判：每件上一輪判了什麼、為什麼沒換（原本那件的紀錄）。
    let mut earlier = BTreeMap::new();
    if let Some(of) = up.again_of {
        for i in db(e.reader.upgrade_items(of))? {
            earlier.insert(i.target, earlier_words(of, &i));
        }
    }
    let mut titles = BTreeMap::new();
    for it in items {
        let title = match db(e.reader.job(it.target))? {
            Some(Read::Ok(x)) => x.row.title,
            _ => String::new(),
        };
        titles.insert(it.target, title);
    }
    let questions: Vec<Question> = items
        .iter()
        .filter(|i| !i.running)
        .map(|i| Question {
            job: i.target,
            title: titles.get(&i.target).map_or("", String::as_str),
            version: i.from_version,
            state: &i.listed,
            earlier: earlier.get(&i.target).map(String::as_str),
        })
        .collect();
    Ok(upgrade::input(&up.table, up.to, new, &groups, &questions))
}

fn check<S: Store, H: Hand, O: Outside>(
    e: &mut Engine<S, H, O>,
    r: &Readable,
    run: u64,
    entry: u32,
) -> Result<UpgradeWrite, Stuck> {
    let job = r.row.id;
    let up = the_upgrade(e, job)?;
    let items: Vec<ItemRow> = db(e.reader.upgrade_items(job))?
        .into_iter()
        .filter(|i| i.outcome == LISTED)
        .collect();
    let pass = |stop| UpgradeWrite::Check {
        job,
        run,
        entry,
        failed: Vec::new(),
        verdicts: Vec::new(),
        summary: None,
        result: CheckResult::Pass { stop },
    };
    if items.is_empty() {
        return Ok(pass(false));
    }
    let answer = take_answer(&upgrade_dir(e, r)?, entry)?;
    let new = version(e, &up.table, up.to)?;
    let mut states = Vec::new();
    for i in &items {
        states.push((listed_job(i)?, db(e.reader.frozen(&i.from_fp))?));
    }
    let listed: Vec<Listed> = items
        .iter()
        .zip(&states)
        .map(|(i, (state, old))| Listed {
            job: i.target,
            state,
            old,
            new: &new,
        })
        .collect();
    let checked = upgrade::check(&listed, answer.as_deref());
    let failed: Vec<(JobId, String)> = checked
        .items
        .iter()
        .filter_map(|(j, res)| res.as_ref().err().map(|why| (*j, why.clone())))
        .collect();
    let since = last_reject_entry(e, r)?;
    let before: BTreeMap<i64, u32> = items
        .iter()
        .map(|i| {
            let n = i
                .failed_at
                .iter()
                // 不算這次進格：照理記進 failed_at 跟交回結果同一筆寫入，不會重做到記過的那次；保險。
                .filter(|at| **at > since && **at != entry)
                .count();
            (i.target, u32::try_from(n).unwrap_or(u32::MAX))
        })
        .collect();
    Ok(match upgrade::settle(checked, &before, &listed) {
        Settled::Fail { reason } => UpgradeWrite::Check {
            job,
            run,
            entry,
            failed,
            verdicts: Vec::new(),
            summary: None,
            result: CheckResult::Fail { reason },
        },
        Settled::Pass { items, summary } => {
            let unsure = items.iter().any(|(_, j, _)| j.verdict == Verdict::Unsure);
            let stop = up.preview.unwrap_or(true) || unsure;
            let verdicts = items
                .into_iter()
                .map(|(target, j, problem)| ItemVerdict {
                    target,
                    verdict: j.verdict.as_str(),
                    back_to: j.back_to,
                    reason: j.reason,
                    choices: (!j.choices.is_empty())
                        .then(|| serde_json::to_string(&j.choices).unwrap_or_default()),
                    problem,
                })
                .collect();
            UpgradeWrite::Check {
                job,
                run,
                entry,
                failed,
                verdicts,
                summary,
                result: CheckResult::Pass { stop },
            }
        }
    })
}

/// 這次進格要讀的答案檔：這次已經搬開的那份；沒有就把新交的搬過去再讀；都沒有是 `None`。
fn take_answer(dir: &Path, entry: u32) -> Result<Option<String>, Stuck> {
    let used = dir.join("used").join(format!("answer-{entry}.json"));
    let fresh = dir.join("answer.json");
    let io = |what: &str, err: std::io::Error| stuck(format!("答案檔{what}：{err}"));
    if !used.exists() {
        if !fresh.exists() {
            return Ok(None);
        }
        std::fs::create_dir_all(dir.join("used")).map_err(|err| io("的資料夾建不了", err))?;
        std::fs::rename(&fresh, &used).map_err(|err| io("搬不開", err))?;
    }
    // 這格由巡查自己做：AI 交的是管道或無底的檔時馬上回錯，不會卡住。
    let (bytes, _) = read_regular(&used, RUN_FILE_MAX).map_err(|err| {
        // 再讀也不會好的（不是一般的檔、太大）搬到旁邊：留著的話按重試永遠讀到這一份，不看新交的。
        // 拿掉 tests/job_upgrade.rs 答案檔換成管道那支會紅。
        if is_odd(&err) || err.kind() == std::io::ErrorKind::InvalidData {
            let _ = std::fs::rename(&used, used.with_extension("bad"));
        }
        io("讀不了", err)
    })?;
    // 不是 UTF-8 交給檢查那邊說讀不懂。
    Ok(Some(String::from_utf8_lossy(&bytes).into_owned()))
}

/// 最後一次在關卡被退回之前，check 那格（現在這格）最多進到第幾次；沒被退回過是 0。
fn last_reject_entry<S: Store, H: Hand, O: Outside>(
    e: &Engine<S, H, O>,
    r: &Readable,
) -> Result<u32, Stuck> {
    let Status::Running { step: here, .. } = r.row.job.status else {
        return Ok(0);
    };
    let history = db(e.reader.history(r.row.id))?;
    let Some(last) = history
        .iter()
        .rposition(|h| matches!(h.note, Note::Rejected { .. }))
    else {
        return Ok(0);
    };
    Ok(history[..last]
        .iter()
        .filter_map(|h| match h.note {
            Note::Entered { step, entry, .. } if step == here => Some(entry),
            _ => None,
        })
        .max()
        .unwrap_or(0))
}
