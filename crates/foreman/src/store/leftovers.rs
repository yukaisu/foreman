//! 合併後剩下的事：存下 AI 交的清單、一件一件收掉、收完讓停在收尾的工作自己結束。
//!
//! 刻意這樣，改之前先讀：
//! - 只存步驟表寫了 `gives = ["leftovers"]` 那一格交的（`save` 再查一次表）：交件表格每個 AI 格共用，
//!   別的流程順手多填的話，存了就會讓工作結束不了、又沒有收尾那關可以處理。
//! - AI 說「過期」「重複」的照收（劃掉的都印在 `job show`，看得到理由）；說「有人在做」要寫是哪件，程式查那件
//!   真的在做（`busy_sql`）才劃掉，查不過就留著並寫原因。拿 47 件真的剩事試過，兩個 AI 都把同一件沒人做的事當成有人在做。
//! - 「還有沒處理的就不能結束」不擋在這裡，擋在 `apply.rs` 的 `write`：改狀態的每條路都經過它。
//!   例外有兩個，都是放棄時同一筆記成不用做（`drop_unmerged`）：停在「GitHub 上還沒合併」（清單是照「已經合併」列的，
//!   沒合併就不成立）；結論還沒收掉（`conclusion.rs`，清單還沒給使用者看過）。
//! - 沒有清單紀錄的（換版過來才會）不自己過：不知道有沒有剩，要人看過再核准。
//! - 「AI 做得了」的由巡查收進小事清單、湊成一批才開（`chores.rs`），名額 `AUTO_AT_ONCE` 在開批那裡查。
//!   要改別的專案的檔的進那個專案的清單，歸不過去的交給使用者（`chore_home.rs`）。
//!   只接 `AUTO_LAYERS` 層：修一件又冒出好幾件時停得下來。
//! - 「時候沒到」的由 `open_one` 開成小修，開出來先等著（等哪件工作做完，或哪天早上九點），等著的不占名額。
//!   開工作跟記剩事同一筆寫入，條件含「還沒處理」，砍掉重開也只會開一件。
//!   存的當下就查有沒有東西可等（`save`），沒有的交給使用者：留著的話沒有人會記得去看。
//! - 到了那天 AI 說還沒到，是另開一件排下一個日子、把舊的併進去（`look_again`），不是把同一件退回去等：
//!   它的資料夾是那天的程式，放幾週就舊了。舊的併掉算放棄，所以指著它的要先改指新的那件，收在統籌工作底下的也換新的那件掛上去（`attach.rs` 的 `follow`）。
//! - 每一件存的當下就有一塊（`blocks_for`）：AI 說放一起、又寫得出為什麼的才放一起，其他一件一塊。使用者拿出來的那塊不再收新的。
//! - 使用者跳過合併後的格子（`skipped`）一定留一件給他決定（`kind = 'you'`、`yours = 1`，`open_one` 不開它），
//!   加在最近那份清單：只有那份算數。
//! - 不等人按〔開始〕只有 `start_by_itself` 一處，條件跟寫入在同一個函式；外面送進來的核准照舊只收網頁按的（`unseen_start`）。

use super::*;
use crate::engine::program::workspace::CLEANUP;
use crate::store::read::{LATEST, busy_sql, picked, wrapping};
use crate::store::said::{Gave, SaidLeftover, StartCheck};
use crate::store::{
    BlockDone, BlockWrite, Brief, LeftoverDone, LeftoverWrite, SettleAct, SettleHow, Settled,
    TakeBackAct, TookBack, WrapUp,
};
use crate::taipei::{day, day_start, morning};
use foreman_core::table::{Body, Step, WRAP_UP};

/// 剩下的事開成工作用哪張步驟表（`tables/small-fix.toml` 的表名）。
pub const SMALL_FIX: &str = "small-fix";

/// 程式從剩下的事自動開的，同時最多幾件在跑。停下等使用者的不算，所以使用者一次按好幾件〔開始〕可以超過。
/// 什麼時候調：排隊的常常等超過半天、而機器與 AI 用量都還有餘。
pub const AUTO_AT_ONCE: i64 = 3;

/// 自動接著做幾層：甲剩乙、乙剩丙都自動開，丙再剩下的交給使用者。
/// 什麼時候調：第 2 層做出來的大多被放棄就降，第 3 層交給使用者的大多照樣叫 AI 做就加。
pub const AUTO_LAYERS: i64 = 2;

/// 同一格重做時，前一份還沒處理的怎麼收的。`job show` 照印。
const REPLACED: &str = "這一格重做，換成新的一份";

/// 這件還有幾件沒處理。
pub(in crate::store) fn open_count(conn: &Connection, job: JobId) -> Result<i64, StoreError> {
    let sql = "SELECT count(*) FROM leftovers WHERE job_id = ?1 AND state = 'open'";
    Ok(conn.query_row(sql, [job], |r| r.get(0))?)
}

/// 停在收尾的工作現在怎樣：還有幾件剩事、談定的事還差交代（或還在談），或沒交過清單。
/// 程式自己核准的路都先問這支（`pass_if_settled` 只在 `Open(0)` 時過），所以不會撞上 `write` 擋沒交代的那道。
pub(in crate::store) fn wrap_up(conn: &Connection, job: JobId) -> Result<WrapUp, StoreError> {
    let sql = "SELECT EXISTS (SELECT 1 FROM leftover_lists WHERE job_id = ?1)";
    let listed: bool = conn.query_row(sql, [job], |r| r.get(0))?;
    let open = open_count(conn, job)?;
    if open > 0 {
        return Ok(WrapUp::Open(open));
    }
    // 有沒交代的，或還在談的：程式不自己結束。拿掉 tests/store_settled.rs 會紅。
    Ok(match super::settled::pending(conn, job, listed)? {
        Some(p) => WrapUp::Settled(p),
        None if listed => WrapUp::Open(0),
        None => WrapUp::NoList,
    })
}

impl WrapUp {
    /// 停在收尾時網頁 `waits_for` 那一塊（`web/format/README.md`）；剩事都處理完、也不差交代的（`Open(0)`）回 `None`。
    /// 逐種列、不寫 `_`：加新種類時這裡編譯不過，網頁才不會把新的那種寫成「馬上接著走」。
    pub fn waits(&self) -> Option<serde_json::Value> {
        use serde_json::json;
        let (leftovers, settled) = match self {
            Self::Open(0) => return None,
            Self::NoList => (json!(-1), json!(null)),
            Self::Open(n) => (json!(n), json!(null)),
            Self::Settled(p) => (
                json!(null),
                json!({"left": p.left, "talking": p.talking, "first": p.first}),
            ),
        };
        Some(json!({"jobs": [], "until": null, "leftovers": leftovers, "settled": settled}))
    }
}

/// 換去的那一版沒有收尾關卡、又還有沒處理的：回幾件（不准換）。准換過去的話，最後一格的結果會一直被 `write` 拒，沒有出口。
pub(super) fn stuck_on(
    tx: &Transaction,
    job: JobId,
    to: &Table,
) -> Result<Option<i64>, StoreError> {
    let wraps = |s: &Step| matches!(&s.body, Body::Gate { ask: Some(a), .. } if a == WRAP_UP);
    if to.steps.iter().any(wraps) {
        return Ok(None);
    }
    Ok(Some(open_count(tx, job)?).filter(|n| *n > 0))
}

/// 存第 `run` 次執行交的清單（跟收下結果同一筆交易）。清單是 `None` 是沒交：說「過」的整筆拒絕（工人會先請它補，
/// 這裡是底線），不過的什麼都不寫。較早那幾次還沒處理的先劃掉，換成這一份。
#[expect(
    clippy::too_many_lines,
    reason = "AI 交的每件剩事依種類決定歸誰、存成什麼，逐件判完同一筆寫入"
)]
pub(super) fn save(
    tx: &Transaction,
    now: Millis,
    (job, run): (JobId, i64),
    passed: bool,
    gave: &Gave,
) -> Result<(), StoreError> {
    let Some(list) = gave.leftovers.as_deref() else {
        return if passed {
            let why = format!("工作 {job} 第 {run} 次執行說過了，卻沒交剩下的事：不收");
            Err(StoreError::Db(why))
        } else {
            Ok(())
        };
    };
    tx.execute(
        "INSERT INTO leftover_lists (job_id, run, at) VALUES (?1, ?2, ?3)",
        params![job, run, now],
    )?;
    tx.execute(
        "UPDATE leftovers SET state = 'dropped', how = ?1, actor = 'program', settled_at = ?2 \
         WHERE job_id = ?3 AND state = 'open'",
        params![REPLACED, now, job],
    )?;
    // 寫了要改別的專案的檔：能歸過去的進那個專案的清單，不能的交給使用者（`chore_home.rs`）。填成自己的專案當沒填。
    let sql = "SELECT project FROM jobs WHERE id = ?1";
    let project: String = tx.query_row(sql, [job], |r| r.get(0))?;
    let elsewhere = |x: &SaidLeftover| {
        let to = x.other_project.as_deref().map(one_line);
        to.filter(|to| !to.is_empty() && *to != project)
    };
    let mut doubts = Vec::new();
    for x in list {
        doubts.push(match x.drop_as.as_deref() {
            Some("taken") if x.kind == "drop" => doubt(tx, job, x.by_job)?,
            _ => None,
        });
    }
    // 存的當下就判層數，不等輪到它收：那時移出本週的輪不到，`job show` 不會寫是層數到了。
    let too_deep = layers(tx, job)? >= AUTO_LAYERS;
    // 別的專案那幾件（與只寫了別的專案清單的號的）各歸不歸得過去；說不收的，原因就是要寫給使用者看的那句。
    let mut places = Vec::new();
    for x in list {
        let to = elsewhere(x).filter(|_| x.kind != "drop");
        places.push(match to {
            Some(to) if x.kind == "ai" => {
                let text = [&x.what, &x.why, &x.advice].map(String::as_str);
                Some(goes_to(tx, (job, run), &to, x.same_as, text)?.map(|_| to))
            }
            Some(to) => Some(Err(chore_home::for_you(&to, "要等時間的排不進清單"))),
            None if x.kind == "ai" => chore_home::unnamed(tx, &project, x)?.map(Err),
            None => None,
        });
    }
    let about: Vec<_> = (list.iter().zip(&doubts).zip(&places))
        .map(|((x, d), place)| {
            let theirs = match place {
                None => chores::Theirs::No,
                Some(Ok(to)) => chores::Theirs::Moves(to.clone()),
                Some(Err(_)) => chores::Theirs::Yours,
            };
            (x, theirs, d.is_some())
        })
        .collect();
    let said = (gave.chores_done.as_slice(), gave.chores_skipped.as_slice());
    let fates = chores::account(tx, now, job, &about, said)?;
    let blocks = blocks_for(tx, job, list)?;
    for (((n, x), (block, place)), (fate, doubt)) in (1i64..)
        .zip(list)
        .zip(blocks.into_iter().zip(places))
        .zip(fates.into_iter().zip(doubts))
    {
        let later = x.kind == "later";
        let (wait_job, lost) = match x.wait_job {
            Some(by) if later => waits_on(tx, job, by)?,
            _ => (None, None),
        };
        // 寫了等哪件、查得過，就只等那件：兩樣都等的話，那件做完了還要乾等到那天。
        let look_on = (x.look_on.as_ref())
            .filter(|d| later && wait_job.is_none() && morning(d.as_str()).is_some());
        let blind = later && wait_job.is_none() && look_on.is_none();
        let work = later || x.kind == "ai";
        let note = if let Some(chores::Fate::Yours(why)) = fate {
            Some(why.to_string())
        } else if let Some(Err(why)) = place.as_ref().filter(|_| work && fate.is_none()) {
            Some(why.clone())
        } else if fate.is_some() || place.is_some() {
            None
        } else if too_deep
            && work
            && (later
                || (chores::on_list(tx, &project, x.same_as)?.is_none()
                    && chores::moved_before(tx, (job, run), None, x.same_as, &x.what)?.is_none()))
        {
            Some(deep_note())
        } else if blind {
            let why = lost.unwrap_or_else(|| "沒寫在等什麼".to_string());
            Some(format!("{why}，交給你看"))
        } else {
            None
        };
        let dropped = x.kind == "drop" && doubt.is_none();
        let (state, how) = match fate {
            Some(chores::Fate::Back(id)) => ("done", Some(format!("{PUT_BACK} {id} 件"))),
            Some(chores::Fate::Gone(id, over)) => {
                ("dropped", Some(format!("小事清單第 {id} 件{over}")))
            }
            _ if dropped => ("dropped", Some(x.kind_why.clone())),
            _ => ("open", None),
        };
        let closed = how.is_some();
        tx.execute(
            "INSERT INTO leftovers (job_id, run, n, what, why, kind, kind_why, advice, drop_as, by_job, \
             doubt, state, how, actor, at, settled_at, yours, note, wait_job, look_on, block_id, same_as, other_project) \
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15, ?16, ?17, ?18, ?19, ?20, ?21, ?22, ?23)",
            params![
                job,
                run,
                n,
                x.what,
                x.why,
                x.kind,
                x.kind_why,
                x.advice,
                x.drop_as,
                x.by_job,
                doubt,
                state,
                how,
                closed.then_some(By::Program.as_str()),
                now,
                closed.then_some(now),
                note.is_some(),
                note,
                wait_job,
                look_on,
                block,
                x.same_as,
                elsewhere(x)
            ],
        )?;
    }
    Ok(())
}

/// 要改別的專案的檔的一件收進哪裡。
struct Landing {
    /// 掛在清單的哪一件；空的是在那個專案開新的一筆。
    same: Option<i64>,
    /// 自己專案清單上同一件、還沒開成一批的：換過去之後這邊不留。
    leaves: Option<i64>,
}

/// 工作 `job` 第 `run` 次交的、要改專案 `to` 的檔的一件：能收就回收進哪裡，不能回寫給使用者看的那句。
/// 清單上本來就有的不是新冒出來的事：不看層數，也不看這次寫了什麼。
fn goes_to(
    tx: &Transaction,
    (job, run): (JobId, i64),
    to: &str,
    same: Option<i64>,
    text: [&str; 3],
) -> Result<Result<Landing, String>, StoreError> {
    let there = match chores::on_list(tx, to, same)? {
        Some(chore) => Some(chore),
        None => chores::moved_before(tx, (job, run), Some(to), same, text[0])?,
    };
    // 寫的是自己專案清單的號（不是在交代這一批）：同一件已經在這邊，另開一筆就兩邊各一份。
    let sql = "SELECT project FROM jobs WHERE id = ?1";
    let project: String = tx.query_row(sql, [job], |r| r.get(0))?;
    let here = match chores::on_list(tx, &project, same)? {
        Some(chore) if !chores::held_by(tx, job, chore)? => Some(chore),
        _ => None,
    };
    let stay = |same| Landing { same, leaves: None };
    if there.is_some() {
        let shut = chore_home::home(tx, job, to, None)?.err();
        return Ok(shut.map_or(Ok(stay(there)), |why| Err(chore_home::for_you(to, &why))));
    }
    if let Some(at) = chores::listed_at(tx, same)?.filter(|at| *at != project) {
        let why = format!("寫的號卻是 {at} 清單上的");
        return Ok(Err(chore_home::for_you(to, &why)));
    }
    let shut = chore_home::home(tx, job, to, Some(text))?.err();
    if let Some(chore) = here {
        // 已經在一批裡、拿掉過、或歸不過去的：掛回這邊那件，由裝它的那一批發現要換過去。
        return Ok(Ok(if shut.is_none() && chores::waiting(tx, chore)? {
            Landing {
                same: None,
                leaves: here,
            }
        } else {
            stay(here)
        }));
    }
    Ok(match shut {
        Some(why) => Err(chore_home::for_you(to, &why)),
        None if layers(tx, job)? >= AUTO_LAYERS => Err(deep_note()),
        None => Ok(stay(None)),
    })
}

/// 合併後的格子分三種：〔跳過〕那顆的字、留下的那件剩事寫什麼都照它（格式說明 `detail.skip`）。
pub fn skip_kind(step: &Step) -> &'static str {
    match &step.body {
        _ if step.gives_leftovers() => "handoff",
        Body::Program { action, .. } if action == CLEANUP => "cleanup",
        _ => "other",
    }
}

/// 你按了跳過（`before` 是寫入前、還停著的樣子）：留一件要你決定的剩事。加在最近那份清單後面，
/// 沒交過清單就用停下的那個編號開一份：沒有清單紀錄的停在收尾會寫成「沒交過」。
pub(super) fn skipped(tx: &Transaction, now: Millis, before: &Loaded) -> Result<(), StoreError> {
    let (table, job) = thaw(tx, before)?;
    let Status::WaitingYou {
        step,
        run,
        why: Why::Failed { reason } | Why::Broken { reason, .. },
    } = &job.status
    else {
        return Err(StoreError::Refused(Refusal::NotNow));
    };
    let Some(step) = table.steps.get(*step) else {
        return Err(StoreError::Refused(Refusal::NotNow));
    };
    let (what, advice) = match skip_kind(step) {
        "handoff" => (
            "交接沒寫成：還剩什麼事沒有人整理".to_string(),
            "請 AI 看過這次的改動，把還沒做完的事列出來；都做完了就登記成做完了",
        ),
        "cleanup" => (
            "資料夾與分支沒清".to_string(),
            "請 AI 確認改動都在 GitHub 上，再刪掉資料夾與分支",
        ),
        _ => (
            format!("「{}」沒做完", step.shown_name()),
            "請 AI 看停下的原因，決定補做還是不用做",
        ),
    };
    let sql = "SELECT max(run) FROM leftover_lists WHERE job_id = ?1";
    let last: Option<i64> = tx.query_row(sql, [before.id], |r| r.get(0))?;
    let list = match last {
        Some(list) => list,
        None => {
            let run = sql_int(*run)?;
            let sql = "INSERT INTO leftover_lists (job_id, run, at) VALUES (?1, ?2, ?3)";
            tx.execute(sql, params![before.id, run, now])?;
            run
        }
    };
    let block = new_block(tx, before.id, &what, None)?;
    tx.execute(
        "INSERT INTO leftovers (job_id, run, n, what, why, kind, kind_why, advice, state, at, yours, block_id) \
         VALUES (?1, ?2, (SELECT coalesce(max(n), 0) + 1 FROM leftovers WHERE job_id = ?1 AND run = ?2), \
         ?3, ?4, 'you', '這一步沒做完就往下走，要你決定補不補', ?5, 'open', ?6, 1, ?7)",
        params![
            before.id,
            list,
            what,
            format!("你按了跳過。停下的原因：{reason}"),
            advice,
            now,
            block
        ],
    )?;
    Ok(())
}

/// 沒合併就放棄的工作，剩事怎麼收掉的。
pub(super) const UNMERGED: &str = "這次的修改沒有合併就放棄了";
/// 結論還沒收掉就放棄的工作，剩事怎麼收掉的。
pub(super) const UNREAD: &str = "結論尚未接受即放棄";
/// 一批自己沒做成的那件，剩事怎麼收掉的（後面接第幾件）。`job show` 認這幾個字印「沒做成」。
pub const PUT_BACK: &str = "放回小事清單第";

/// 沒合併、或結論還沒收掉就放棄的工作：還沒處理的剩事一起記成不用做，`how` 是原因（`write` 同一筆交易叫）。
/// 誰做的照這次是誰放棄的。
/// 三天內在「最近劃掉的」拿得回來。
pub(super) fn drop_unmerged(
    tx: &Transaction,
    now: Millis,
    job: JobId,
    by: By,
    how: &str,
) -> Result<(), StoreError> {
    tx.execute(
        "UPDATE leftovers SET state = 'dropped', how = ?4, actor = ?1, \
         settled_at = ?2, go = NULL, note = NULL, look_on = NULL WHERE job_id = ?3 AND state = 'open'",
        params![by.as_str(), now, job, how],
    )?;
    Ok(())
}

/// 交的每一件放哪一塊，照順序回塊號：
/// - 寫了併進哪一塊舊的：同專案、使用者沒拿出來過、有寫為什麼才收，不然當沒寫。那塊談完了沒不看：交接重做時，
///   前一份那幾塊在這之前就劃掉了。
/// - 塊名一樣的兩件以上、至少一件寫了為什麼：放一塊新的；沒人寫的拆開，各用自己的內容當塊名。
/// - 其他自己一塊：塊名用 AI 取的，沒取就用那件的內容。
fn blocks_for(tx: &Transaction, job: JobId, list: &[SaidLeftover]) -> Result<Vec<i64>, StoreError> {
    // 沒有一個看得懂的字等於沒寫，跟 `SaidLeftover::complete` 同一個認法。
    let words = |t: &String| t.chars().any(char::is_alphanumeric);
    let said = |t: &Option<String>| t.as_deref().map(one_line).filter(words);
    let mut out: Vec<Option<i64>> = Vec::new();
    // 塊名 → （幾件, 為什麼, 開好的塊號）。
    let mut named: BTreeMap<String, (usize, Option<String>, Option<i64>)> = BTreeMap::new();
    for x in list {
        let (why, mut to) = (said(&x.block_why), None);
        if let (Some(old), Some(why)) = (x.join_block, &why) {
            // 原本一件自己一塊的沒有理由，用這件寫的。
            let sql = "UPDATE blocks SET why = coalesce(why, ?1) WHERE id = ?2 AND alone = 0 \
                 AND project = (SELECT project FROM jobs WHERE id = ?3)";
            to = (tx.execute(sql, params![why, old, job])? == 1).then_some(old);
        }
        if let (None, Some(name)) = (to, said(&x.block)) {
            let group = named.entry(name).or_default();
            group.0 += 1;
            group.1 = group.1.take().or(why);
        }
        out.push(to);
    }
    (list.iter().zip(out))
        .map(|(x, to)| {
            let group = said(&x.block).and_then(|n| named.get_mut(&n).map(|g| (n, g)));
            match (to, group) {
                (Some(to), _) => Ok(to),
                (None, Some((_, (2.., Some(_), Some(made))))) => Ok(*made),
                (None, Some((name, (2.., why @ Some(_), made)))) => {
                    let id = new_block(tx, job, &name, why.as_deref())?;
                    *made = Some(id);
                    Ok(id)
                }
                (None, Some((name, (1, ..)))) => new_block(tx, job, &name, None),
                (None, _) => new_block(tx, job, &x.what, None),
            }
        })
        .collect()
}

/// 只佔一行：AI 寫的字可能有換行。
pub(in crate::store) fn one_line(text: &str) -> String {
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

fn new_block(
    tx: &Transaction,
    job: JobId,
    name: &str,
    why: Option<&str>,
) -> Result<i64, StoreError> {
    let sql =
        "INSERT INTO blocks (project, name, why) SELECT project, ?2, ?3 FROM jobs WHERE id = ?1";
    tx.execute(sql, params![job, one_line(name), why])?;
    Ok(tx.last_insert_rowid())
}

fn replaced(item: i64) -> StoreError {
    let detail = "此項屬於已替換的舊清單，請查看新清單".to_string();
    StoreError::BadLeftover { item, detail }
}

/// 使用者把一件拿出來（自成一塊，之後不收新的），或記下一塊談到哪（只留最後一次）。
pub(in crate::store) fn block(
    conn: &mut Connection,
    now: Millis,
    w: &BlockWrite,
) -> Result<BlockDone, StoreError> {
    let tx = conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
    let (block, job, name) = match w {
        BlockWrite::Split { item } => {
            let sql = format!(
                "SELECT block_id, job_id, what, \
                 (SELECT iif(sum(l.id = o.id), count(*), 0) FROM leftovers l WHERE l.block_id = o.block_id AND {LATEST}) \
                 FROM leftovers o WHERE id = ?1"
            );
            let found: Option<(i64, JobId, String, i64)> = tx
                .query_row(&sql, [item], |r| {
                    Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?))
                })
                .optional()?;
            let (mut to, job, what, with) = found.ok_or(StoreError::NoSuchLeftover(*item))?;
            // 這一塊還算數的有幾件；它自己是換掉的就是 0。
            if with == 0 {
                return Err(replaced(*item));
            }
            // 本來就自己一塊的不換塊號：談到哪記在那一塊上。
            if with > 1 {
                to = new_block(&tx, job, &what, None)?;
                let sql = "UPDATE leftovers SET block_id = ?1 WHERE id = ?2";
                tx.execute(sql, [to, *item])?;
            }
            tx.execute("UPDATE blocks SET alone = 1 WHERE id = ?1", [to])?;
            (to, job, what)
        }
        BlockWrite::Talk { block, note } => {
            let sql = "UPDATE blocks SET talk = ?1, talked_at = ?2 WHERE id = ?3 RETURNING name, \
                 (SELECT max(job_id) FROM leftovers WHERE block_id = blocks.id)";
            let found: Option<(String, JobId)> = tx
                .query_row(sql, params![note.as_str(), now, block], |r| {
                    Ok((r.get(0)?, r.get(1)?))
                })
                .optional()?;
            let (name, job) = found.ok_or(StoreError::NoSuchBlock(*block))?;
            (*block, job, name)
        }
    };
    let version = load(&tx, job)?.version;
    tx.commit()?;
    Ok(BlockDone {
        block,
        name,
        job,
        version,
    })
}

/// 時候沒到、說要等工作 `by`：還在做的、已經做完的都收（做完的等於到了），其他回為什麼對不上。
fn waits_on(
    tx: &Transaction,
    job: JobId,
    by: JobId,
) -> Result<(Option<JobId>, Option<String>), StoreError> {
    let sql = format!(
        "SELECT EXISTS (SELECT 1 FROM jobs w JOIN jobs s ON s.id = ?2 \
         WHERE w.id = ?1 AND w.id <> s.id AND w.project = s.project AND {} = 'done')",
        crate::store::read::waited_kind("w")
    );
    if tx.query_row(&sql, [by, job], |r| r.get(0))? {
        return Ok((Some(by), None));
    }
    let lost = doubt(tx, job, Some(by))?;
    Ok((lost.is_none().then_some(by), lost))
}

/// 層數到頂的那一件上寫的話。
fn deep_note() -> String {
    format!("已經是自動接著做的第 {AUTO_LAYERS} 層，交給你看")
}

/// 這件工作是自動接著做的第幾層：由程式把剩事開成它的，往上算一層；人登記的不算。清單湊成的一批看裡面每件的來源，
/// 取最深的加一。最多數到 `AUTO_LAYERS`。
fn layers(conn: &Connection, job: JobId) -> Result<i64, StoreError> {
    let sql = "WITH RECURSIVE up (job, n) AS (SELECT ?1, 0 UNION \
         SELECT l.job_id, up.n + 1 FROM up JOIN leftovers l \
         ON l.became_job = up.job AND l.actor = 'program' WHERE up.n < ?2 UNION \
         SELECT l.job_id, up.n + 1 FROM up JOIN chore_batches b ON b.job_id = up.job \
         JOIN leftovers l ON l.chore_id = b.chore_id WHERE up.n < ?2) SELECT max(n) FROM up";
    Ok(conn.query_row(sql, [job, AUTO_LAYERS], |r| r.get(0))?)
}

/// 程式從剩下的事自動開的（含清單湊成的一批）、現在真的在跑的有幾件。只有這一句，開一批之前查（`chores.rs`）。
/// 停下等使用者的、AI 問了題在等答案的（狀態仍是在跑，最長等 7 天）、移出本週的都不占名額。
pub(in crate::store) fn auto_running_sql() -> String {
    format!(
        "(SELECT count(*) FROM jobs j WHERE {} AND j.status NOT IN ('waiting_you', 'pending') \
         AND (EXISTS (SELECT 1 FROM leftovers a WHERE a.became_job = j.id AND a.actor = 'program') \
         OR EXISTS (SELECT 1 FROM chore_batches b WHERE b.job_id = j.id)) \
         AND NOT EXISTS (SELECT 1 FROM questions q \
         WHERE q.job_id = j.id AND q.run = j.run AND q.answer IS NULL))",
        busy_sql("j")
    )
}

/// 能往下走的來源：停在收尾、在本週、按過開始。`t` 是 `jobs` 在那句查詢裡的名字。
pub(in crate::store) fn can_open_from(t: &str) -> String {
    let wrap = wrapping(t);
    format!("({wrap} AND {t}.place = 'this_week' AND {t}.started = 1)")
}

/// 還沒處理、程式會自己接手的剩事（`l`），而且來源（`s`）能往下走。巡查列哪幾件、開一批之前等不等都用它。
pub(in crate::store) fn opening_sql(l: &str, s: &str) -> String {
    let ready = can_open_from(s);
    format!("({l}.state = 'open' AND {l}.yours = 0 AND {ready})")
}

pub(in crate::store) fn write(
    conn: &mut Connection,
    now: Millis,
    w: &LeftoverWrite,
) -> Result<LeftoverDone, StoreError> {
    let tx = conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
    let done = match w {
        LeftoverWrite::Open { item } => open_one(&tx, now, *item)?,
        LeftoverWrite::Batch { project } => chores::open_batch(&tx, now, project)?,
    };
    tx.commit()?;
    Ok(done)
}

/// 把一件「AI 做得了」的收進小事清單、或把「時候沒到」的開成小修並記成變成那件工作；是最後一件的話，來源同一筆結束。
/// 巡查列出來之後可能又變了，條件在這裡全部重查一次。
fn open_one(tx: &Transaction, now: Millis, item: i64) -> Result<LeftoverDone, StoreError> {
    let sql = format!(
        "SELECT j.id, j.version, l.note, l.kind = 'later', l.wait_job, l.look_on, l.kind_why \
         FROM leftovers l JOIN jobs j ON j.id = l.job_id \
         WHERE l.id = ?1 AND l.kind IN ('ai', 'later') AND {}",
        opening_sql("l", "j"),
    );
    type Found = (JobId, i64, Option<String>, bool, When);
    let found: Option<Found> = tx
        .query_row(&sql, [item], |r| {
            let look_on: Option<String> = r.get(5)?;
            let later: bool = r.get(3)?;
            let when = When {
                after: r.get(4)?,
                not_before: look_on.as_deref().and_then(|d| look_at(now, d)),
                story: later
                    .then(|| r.get(6).map(|w: String| format!("時候沒到，在等：{w}")))
                    .transpose()?,
            };
            Ok((r.get(0)?, r.get(1)?, r.get(2)?, later, when))
        })
        .optional()?;
    let Some((from, version, note, later, when)) = found else {
        return Ok(LeftoverDone::NotNow);
    };
    let held = LeftoverDone::Held { from, version };
    let yours = |note: String| {
        let sql = "UPDATE leftovers SET yours = 1, note = ?1 WHERE id = ?2";
        tx.execute(sql, params![note, item])
    };
    let sql = "SELECT j.project, l.same_as, l.other_project, l.what, l.why, l.advice, l.run \
         FROM leftovers l JOIN jobs j ON j.id = l.job_id WHERE l.id = ?1";
    type Row = (String, Option<i64>, Option<String>, [String; 3], i64);
    let (project, same, other, text, run): Row = tx.query_row(sql, [item], |r| {
        let text = [r.get(3)?, r.get(4)?, r.get(5)?];
        Ok((r.get(0)?, r.get(1)?, r.get(2)?, text, r.get(6)?))
    })?;
    // 存完到現在，那個專案可能取消登記或改了登記：再查一次。
    if let Some(to) = other {
        let text = text.each_ref().map(String::as_str);
        return match goes_to(tx, (from, run), &to, same, text)? {
            Ok(Landing { same, leaves }) => {
                if let Some(chore) = leaves {
                    chores::leave_for(tx, now, chore, &to)?;
                }
                chores::collect(tx, now, item, &to, same)
            }
            Err(why) => {
                yours(why)?;
                Ok(held)
            }
        };
    }
    // 清單上本來就有的不是新冒出來的事：掛上去就好，不看層數。
    let same = match later {
        true => None,
        // 交接的時候，那件剛被別件工作換到別的專案：掛到換過去的那筆。
        false => match chores::on_list(tx, &project, same)? {
            None => chores::moved_before(tx, (from, run), None, same, &text[0])?,
            on => on,
        },
    };
    if same.is_none() && layers(tx, from)? >= AUTO_LAYERS {
        yours(deep_note())?;
        return Ok(held);
    }
    // AI 做得了的不各開一件：收進清單，湊成一批才開。專案沒登記的（例如「不分專案」的報告）不收：
    // 永遠湊不成一批，原本那件又結束了，就沒有人看得到。拿掉 tests/report_flow.rs「專案沒登記」那支會紅。
    let made = if later {
        open_fix(tx, now, item, By::Program, when)?
    } else {
        match unregistered(tx, &project)? {
            Some(why) => Err(why),
            None => return chores::collect(tx, now, item, &project, same),
        }
    };
    let job = match made {
        Ok(job) => job,
        Err(e) => {
            let why = format!("尚未自動建立：{e}");
            if note.as_deref() != Some(why.as_str()) {
                let sql = "UPDATE leftovers SET note = ?1 WHERE id = ?2";
                tx.execute(sql, params![why, item])?;
            }
            return Ok(held);
        }
    };
    let settle = SettleAct {
        item,
        how: SettleHow::Job { id: job },
        said: None,
        by: By::Program,
    };
    let version = settle_in(tx, now, &settle, "state = 'open'")?.version;
    Ok(LeftoverDone::Opened { from, version, job })
}

/// AI 說工作 `by` 在做這件事：查得過回 `None`，查不過回原因（給人看）。
fn doubt(tx: &Transaction, job: JobId, by: Option<JobId>) -> Result<Option<String>, StoreError> {
    let Some(by) = by else {
        return Ok(Some("沒寫是哪件工作在做".to_string()));
    };
    if by == job {
        return Ok(Some(format!("寫的工作 {by} 就是這件自己")));
    }
    let sql = format!(
        "SELECT project = (SELECT project FROM jobs WHERE id = ?2), {busy}, \
         status IN ('done', 'cancelled'), {wrap} FROM jobs WHERE id = ?1",
        busy = busy_sql("jobs"),
        wrap = wrapping("jobs")
    );
    let found: Option<(bool, bool, Option<bool>, bool)> = tx
        .query_row(&sql, [by, job], |r| {
            Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?))
        })
        .optional()?;
    Ok(match found {
        None => Some(format!("沒有工作 {by}")),
        Some((false, ..)) => Some(format!("工作 {by} 是別的專案的")),
        Some((_, true, ..)) => None,
        Some((.., Some(true), _)) => Some(format!("工作 {by} 已經結束了")),
        Some((.., true)) => Some(format!("工作 {by} 的程式也合併完了，只剩收尾")),
        Some(_) => Some(format!("工作 {by} 現在沒在做（不在本週，或還沒按開始）")),
    })
}

/// 第 `became_job` 件工作已經放棄（含併進別件）：那件剩下的事等於又沒人處理。
pub(super) const GAVE_UP: &str = "(state = 'job' AND EXISTS \
     (SELECT 1 FROM jobs WHERE id = leftovers.became_job AND place = 'dropped'))";

/// `settle` 收哪些（SQL 條件，表是 `leftovers`）：還沒處理的，與變成的那件工作已經放棄的。
/// 網頁畫不畫〔標示完成〕〔標示不處理〕（`LeftoverRow::can_settle`）也照這一句，不各寫一份。
pub(in crate::store) fn settleable() -> String {
    format!("(state = 'open' OR {GAVE_UP})")
}

/// 收掉一件：做完、劃掉、變成另一件工作。收哪些見 `settleable`。
pub(in crate::store) fn settle(
    conn: &mut Connection,
    now: Millis,
    act: &SettleAct,
) -> Result<Settled, StoreError> {
    let tx = conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
    let settled = settle_in(&tx, now, act, &settleable())?;
    tx.commit()?;
    Ok(settled)
}

/// `settle` 寫進外面開好的交易、不提交。`from`：現在是哪些狀態才收（SQL 條件）。
/// 最後一件收掉的那一刻，停在收尾的工作同一筆寫入自己結束；已經結束的只改這一列。
/// 上一次的 `go`、`note` 一律清掉：不清的話，上一件工作的原因會印在新的這件上。
pub(super) fn settle_in(
    tx: &Transaction,
    now: Millis,
    act: &SettleAct,
    from: &str,
) -> Result<Settled, StoreError> {
    let item = act.item;
    let found: Option<(JobId, String)> = tx
        .query_row(
            "SELECT job_id, what FROM leftovers WHERE id = ?1",
            [item],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .optional()?;
    let (job, what) = found.ok_or(StoreError::NoSuchLeftover(item))?;
    let (state, how, became) = match &act.how {
        SettleHow::Job { id } => {
            job_target(tx, item, job, *id)?;
            ("job", None, Some(*id))
        }
        // 做完、劃掉是人的判斷；程式只會把它開成工作。
        _ if act.by == By::Program => {
            return Err(StoreError::BadLeftover {
                item,
                detail: "程式只能把它變成一件工作".to_string(),
            });
        }
        SettleHow::Done { how } => ("done", Some(how.as_str()), None),
        SettleHow::Dropped { why } => ("dropped", Some(why.as_str()), None),
    };
    let hit = tx.execute(
        &format!(
            "UPDATE leftovers SET state = ?1, how = ?2, became_job = ?3, said = ?4, actor = ?5, \
             settled_at = ?6, go = NULL, note = NULL, look_on = NULL WHERE id = ?7 AND {from}"
        ),
        params![
            state,
            how,
            became,
            act.said.as_ref().map(Words::as_str),
            act.by.as_str(),
            now,
            item
        ],
    )?;
    if hit != 1 {
        return Err(StoreError::LeftoverSettled(item));
    }
    let applied = pass_if_settled(tx, now, job)?;
    let version = match &applied {
        Some(a) => a.version,
        None => load(tx, job)?.version,
    };
    Ok(Settled {
        job,
        version,
        what,
        left: open_count(tx, job)?,
        applied,
    })
}

/// 收進小事清單第 `chore` 件，算處理好了；最後一件收掉時，停在收尾的來源同一筆結束。回來源與它的修改次數。
/// 只有這裡寫 `chore_id`，人登記不走這條。
pub(super) fn list_it(
    tx: &Transaction,
    now: Millis,
    item: i64,
    chore: i64,
) -> Result<(JobId, i64), StoreError> {
    let sql = "UPDATE leftovers SET state = 'done', how = '收進小事清單', actor = 'program', settled_at = ?1, \
         note = NULL, look_on = NULL, chore_id = ?2 WHERE id = ?3 AND state = 'open' RETURNING job_id";
    let job = tx.query_row(sql, [now, chore, item], |r| r.get(0));
    let job = job.optional()?.ok_or(StoreError::LeftoverSettled(item))?;
    let version = match pass_if_settled(tx, now, job)? {
        Some(applied) => applied.version,
        None => load(tx, job)?.version,
    };
    Ok((job, version))
}

/// 把處理過的一件拿回來：登記錯了，或 AI 自己劃錯了。原本那件還沒結束就放回清單，並標成交給使用者（`yours`），
/// 不然又會被自動開走；已經結束的不重新打開，另開一件小修。另開的記成 `act.by` 開的，所以一定停在〔開始〕。
#[expect(
    clippy::too_many_lines,
    reason = "拿回一件先擋掉每一種不能拿的，再分放回清單或另開一件，都在同一筆交易"
)]
pub(in crate::store) fn take_back(
    conn: &mut Connection,
    now: Millis,
    act: &TakeBackAct,
) -> Result<TookBack, StoreError> {
    let tx = conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
    let item = act.item;
    let bad = |detail: String| StoreError::BadLeftover { item, detail };
    let over_sql = chores::OVER;
    let sql = format!(
        "SELECT job_id, what, state, became_job, {GAVE_UP}, \
         EXISTS (SELECT 1 FROM leftovers l WHERE l.id = leftovers.id AND {LATEST}), \
         c.chore, c.over \
         FROM leftovers LEFT JOIN (SELECT id AS chore, {over_sql} AS over \
         FROM chores) c ON c.chore = coalesce(chore_id, (SELECT b.chore_id FROM chore_batches b \
         JOIN chores n ON n.id = b.chore_id WHERE b.job_id = leftovers.job_id AND b.chore_id = leftovers.same_as \
         AND ((leftovers.state = 'done' AND leftovers.actor = 'program') \
         OR (leftovers.how = '{UNMERGED}' AND n.state <> 'dropped')))) WHERE leftovers.id = ?1"
    );
    type Found = (
        JobId,
        String,
        String,
        Option<JobId>,
        bool,
        bool,
        Option<i64>,
        Option<String>,
    );
    let found: Option<Found> = tx
        .query_row(&sql, [item], |r| {
            Ok((
                r.get(0)?,
                r.get(1)?,
                r.get(2)?,
                r.get(3)?,
                r.get(4)?,
                r.get(5)?,
                r.get(6)?,
                r.get(7)?,
            ))
        })
        .optional()?;
    let (job, what, state, became, gave_up, latest, chore, over) =
        found.ok_or(StoreError::NoSuchLeftover(item))?;
    if state == "open" {
        return Err(bad("尚未處理，仍在清單中".to_string()));
    }
    // 拿回來會變兩件：清單那件照樣會被湊進一批。
    if let Some(chore) = chore {
        return Err(bad(match over {
            Some(over) => {
                let next = match over.starts_with(chores::TO_YOU) {
                    true => "在那件工作處理就好",
                    false => "還要做就另開一件",
                };
                format!("小事清單第 {chore} 件{over}，不用拿回來；{next}")
            }
            None => {
                format!("在小事清單第 {chore} 件，不想做就 foreman small drop {chore} --why <原因>")
            }
        }));
    }
    // 重做時程式換掉的舊份：同一件多半在新的那份裡，拿回來會變兩件。你登記過的照收。
    if !latest {
        return Err(replaced(item));
    }
    if let (Some(to), false) = (became, gave_up) {
        return Err(bad(format!("已成為工作 {to}，該工作並未放棄")));
    }
    let source = load(&tx, job)?;
    let mut version = source.version;
    let over = matches!(
        parse_state(&source)?.status,
        Status::Done | Status::Cancelled
    );
    let opened = if over {
        let when = When {
            story: Some(format!("本來處理過，又拿回來：{}", act.why.as_str())),
            ..When::default()
        };
        let id = open_fix(&tx, now, item, act.by, when)?
            .map_err(|e| bad(format!("工作 {job} 已結束，但無法另建小修工作：{e}")))?;
        let settle = SettleAct {
            item,
            how: SettleHow::Job { id },
            said: None,
            by: act.by,
        };
        version = settle_in(&tx, now, &settle, "state <> 'open'")?.version;
        Some(id)
    } else {
        tx.execute(
            "UPDATE leftovers SET state = 'open', how = NULL, became_job = NULL, said = NULL, \
             actor = NULL, settled_at = NULL, go = NULL, yours = 1, note = ?1 WHERE id = ?2",
            params![format!("拿回來了：{}", act.why.as_str()), item],
        )?;
        // 換到沒有收尾那版的：放回去的話，最後一格的結果會一直被拒。`stuck_on` 數的是改完之後還有幾件，所以放在改之後查。
        if stuck_on(&tx, job, &frozen(&tx, &source.fingerprint)?.table)?.is_some() {
            return Err(bad(format!(
                "工作 {job} 目前的步驟表沒有收尾階段，移回後將無法結束；請於其完成後再取回"
            )));
        }
        None
    };
    let left = open_count(&tx, job)?;
    tx.commit()?;
    Ok(TookBack {
        job,
        version,
        what,
        left,
        opened,
    })
}

/// 去掉句尾的句號：AI 寫的字接在別的句子中間，不去掉會印成兩個。
pub fn unstopped(text: &str) -> &str {
    text.trim_end().trim_end_matches('。')
}

/// 那天早上九點，最晚一年後：年份打錯的不會一直等著、沒人知道。
fn look_at(now: Millis, day: &str) -> Option<Millis> {
    morning(day).map(|at| at.min(now + 365 * 86_400_000))
}

/// 開成的工作什麼時候開始、說明最後多寫哪一句。都空的就是現在開始。
#[derive(Default)]
struct When {
    after: Option<JobId>,
    not_before: Option<Millis>,
    story: Option<String>,
}

/// 換日子時另外那件開不成，程式接在 AI 那句後面的。讀的時候從這裡切開（`split_note`），不會印成是 AI 說的。
const NOT_MADE: &str = "\n沒有另外排一件：";

/// 備註分成 AI 說的、程式接在後面的兩句。
pub(in crate::store) fn split_note(note: &str) -> (&str, Option<&str>) {
    match note.rfind(NOT_MADE) {
        Some(at) => (&note[..at], Some(note[at..].trim_start())),
        None => (note, None),
    }
}

/// 把一件剩下的事開成小修（現行版的 `SMALL_FIX`）、放本週直接開始，不提交、也不動那件剩下的事。
/// 開不成（沒發布、專案沒登記、沒查過）回裡面那層的原因，什麼都沒留下；資料檔本身的錯往外丟。
/// 包在存檔點裡的理由同 `open_again`：先插 `jobs` 再寫歷史，只吞錯會留下半件。
fn open_fix(
    tx: &Transaction,
    now: Millis,
    item: i64,
    by: By,
    when: When,
) -> Result<Result<JobId, String>, StoreError> {
    let Some(snapshot) = current_table(tx, SMALL_FIX)? else {
        return Ok(Err(format!("小修的步驟表（{SMALL_FIX}）尚未發布")));
    };
    let mut stream = None;
    let mut parent = 0;
    let mut new = tx.query_row(
        "SELECT l.what, l.why, l.advice, j.id, j.title, j.project, j.stream, \
                EXISTS (SELECT 1 FROM prs WHERE job_id = j.id) \
         FROM leftovers l JOIN jobs j ON j.id = l.job_id WHERE l.id = ?1",
        [item],
        |r| {
            let text = |i: usize| r.get::<_, String>(i);
            let (what, why, advice, from) = (text(0)?, text(1)?, text(2)?, r.get::<_, JobId>(3)?);
            stream = r.get::<_, Option<String>>(6)?;
            parent = from;
            // 沒有 PR 的（討論、量測、寫文件）沒有合併這回事。
            let when_left = if r.get(7)? { "合併後" } else { "做完後" };
            let mut about = format!(
                "工作 {from}「{}」{when_left}剩下的。為什麼要處理：{}。建議：{}",
                text(4)?,
                unstopped(&why),
                unstopped(&advice)
            );
            if let Some(story) = &when.story {
                about.push_str(&format!("。{story}"));
            }
            Ok(NewJob {
                project: text(5)?,
                title: one_line(&what),
                snapshot,
                given: BTreeMap::new(),
                after: when.after.into_iter().collect(),
                not_before: when.not_before,
                moved_from: None,
                opening: Opening::StartNow,
                stream: None,
                by,
                brief: Brief {
                    purpose: Words::new(&what),
                    about: Words::new(&about),
                    ..Brief::default()
                },
            })
        },
    )?;
    new.stream = mainline::inherited(tx, stream.as_deref())?;
    let leads = subproject::leads(tx, &new.snapshot.fingerprint);
    new.brief.sub = subproject::inherited(tx, parent, &new.project, leads)?;
    insert_fix(tx, now, &new)
}

/// 專案沒登記就回為什麼開不了小修。
fn unregistered(tx: &Transaction, project: &str) -> Result<Option<String>, StoreError> {
    let found = crate::store::probe::read(tx, project)?;
    Ok((found.is_none()).then(|| format!("專案 {project} 還沒登記，開不了小修")))
}

/// 開一件小修、不提交；開不成回原因，什麼都沒留下。
/// 原因會印在網頁上，那裡下不了指令：怎麼補由印的指令自己接（`cmd_job/text.rs` 的 `with_fix`）。
pub(super) fn insert_fix(
    tx: &Transaction,
    now: Millis,
    new: &NewJob,
) -> Result<Result<JobId, String>, StoreError> {
    // 沒登記的專案開了也停在第一格（不知道 repo 在哪）：留在清單上寫明原因，登記之後巡查會自己再開。
    // 拿掉 tests/leftovers_auto.rs「專案沒登記」那支會紅。
    if let Some(why) = unregistered(tx, &new.project)? {
        return Ok(Err(why));
    }
    tx.execute_batch("SAVEPOINT open_fix")?;
    match crate::store::writer::insert_job_in(tx, now, new) {
        Ok(id) => {
            tx.execute_batch("RELEASE open_fix")?;
            Ok(Ok(id))
        }
        Err(e @ (StoreError::Db(_) | StoreError::Io(_))) => Err(e),
        Err(e) => {
            tx.execute_batch("ROLLBACK TO open_fix; RELEASE open_fix")?;
            Ok(Err(e.to_string()))
        }
    }
}

/// 變成的那件工作要存在、不是來源這件、沒被放棄。
fn job_target(tx: &Transaction, item: i64, job: JobId, to: JobId) -> Result<(), StoreError> {
    let sql = "SELECT place FROM jobs WHERE id = ?1";
    let place: Option<String> = tx.query_row(sql, [to], |r| r.get(0)).optional()?;
    let place = place.ok_or(StoreError::NoSuchJob(to))?;
    let detail = if to == job {
        format!("工作 {to} 就是它自己的來源")
    } else if parse_place(&place)? == Place::Dropped {
        format!("工作 {to} 已經放棄了")
    } else {
        return Ok(());
    };
    Err(StoreError::BadLeftover { item, detail })
}

/// 停在收尾、能往下走（在本週、按過開始）、交過清單、沒有沒處理的、談定的都交代了也沒有還在談的（`wrap_up` 是 `Open(0)`）：
/// 同一筆交易由程式核准，工作結束。剩事收完、交代完（`settled.rs`）、分類改完（`sorted.rs`）都叫這支。
/// 回寫完的樣子；沒過回 `None`（什麼都沒寫）。寫法同 `grant.rs` 的 `pass_by_grant`。
/// 不在本週的先不過：做完的工作移不動，在「以後」變做完的，每週收工也管不到。
pub(in crate::store) fn pass_if_settled(
    tx: &Transaction,
    now: Millis,
    job: JobId,
) -> Result<Option<Applied>, StoreError> {
    let row = load(tx, job)?;
    let Ok(state) = parse_state(&row) else {
        return Ok(None);
    };
    let Status::WaitingYou {
        step,
        run,
        why: Why::WrapUp,
    } = state.status
    else {
        return Ok(None);
    };
    if wrap_up(tx, job)? != WrapUp::Open(0) {
        return Ok(None);
    }
    let mut computed = match walk(tx, &row, &Event::Approve { run }) {
        Ok(w) => change_of(&row, w),
        Err(e @ (StoreError::Db(_) | StoreError::Io(_))) => return Err(e),
        // 不在本週或沒按開始（`walk` 擋）、讀不出表：不過，留著。
        Err(_) => return Ok(None),
    };
    computed.notes.insert(0, Note::WrapUpPassed { step });
    checked(tx, now, job, Actor::Program, &row, Ok(computed)).map(Some)
}

/// 表裡第一個 AI 格：請 AI 先看能不能自己做的那一格。派工單與存結論都用它，兩邊看的是同一格。
pub(in crate::store) fn first_ai(table: &Table) -> Option<usize> {
    (table.steps.iter()).position(|s| matches!(s.body, Body::Ai { .. }))
}

/// 這件工作是程式從剩下的事開的（人登記、拿回來另開的不算）。
pub(in crate::store) fn opened_alone(conn: &Connection, job: JobId) -> Result<bool, StoreError> {
    let sql = "SELECT EXISTS (SELECT 1 FROM leftovers \
         WHERE became_job = ?1 AND state = 'job' AND actor = 'program')";
    Ok(conn.query_row(sql, [job], |r| r.get(0))?)
}

/// 記下 AI 動手前說能不能自己做。沒交就清掉上一次的：那是照改之前的「要改什麼」說的，不能拿來過〔開始〕。
/// `first`：第一次進那一格（沒做完、工人不見重派的還算；不過之後按再試的不算，停在〔開始〕給使用者看）。下次哪天再看只在這時、而且說不能時才存（`look_again` 靠它）：使用者按過〔修改方向〕就是要做了，不再換日子。
pub(super) fn save_check(
    tx: &Transaction,
    job: JobId,
    first: bool,
    said: Option<&StartCheck>,
) -> Result<(), StoreError> {
    let look_on = said
        .filter(|s| first && !s.go)
        .and_then(|s| s.look_on.as_ref());
    // 存成一行：程式接的那句從換行認（`split_note`），AI 自己換行寫出同一句才不會被當成程式說的。
    let why = said.map(|s| one_line(&s.why));
    tx.execute(
        "UPDATE leftovers SET go = ?1, note = ?2, look_on = ?4 \
         WHERE became_job = ?3 AND state = 'job' AND actor = 'program'",
        params![said.map(|s| s.go), why, job, look_on],
    )?;
    Ok(())
}

/// 到了那天 AI 看過、說在等的事還沒發生：另開一件排到下一個日子，這件併進去。同一筆寫入，砍在哪裡都不會兩件都在或都不在。
/// 開不成（小修沒發布、認不出主線）就不換日子，照常停在〔開始〕等人，原因接在備註後面。
pub(super) fn look_again(
    tx: &Transaction,
    now: Millis,
    job: JobId,
) -> Result<Option<Applied>, StoreError> {
    let sql = "SELECT id, look_on, coalesce(note, ''), looks + 1, kind_why FROM leftovers WHERE became_job = ?1 \
         AND kind = 'later' AND state = 'job' AND actor = 'program' AND look_on IS NOT NULL";
    let found: Option<(i64, String, String, i64, String)> = tx
        .query_row(sql, [job], |r| {
            Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?))
        })
        .optional()?;
    let Some((item, look_on, seen, looks, wait)) = found else {
        return Ok(None);
    };
    // 最早明天：寫了今天或過去的日子，會一直重看、一直花 AI。
    let tomorrow = day_start(now) + 86_400_000 + 9 * 3_600_000;
    let next = Some(look_at(now, &look_on).unwrap_or(0).max(tomorrow));
    let story = format!("看過 {looks} 次還沒到，{}看到：{seen}", day(now));
    let when = When {
        after: None,
        not_before: next,
        story: Some(format!("時候沒到，在等：{}。{story}", unstopped(&wait))),
    };
    let id = match open_fix(tx, now, item, By::Program, when)? {
        Ok(id) => id,
        Err(e) => {
            // 同一筆清掉日子：這裡每次寫入都會跑，留著的話，使用者之後按〔開始〕那一筆會把它併掉。
            let note = format!("{seen}{NOT_MADE}{e}");
            let sql = "UPDATE leftovers SET look_on = NULL, note = ?1 WHERE id = ?2";
            tx.execute(sql, params![note, item])?;
            return Ok(None);
        }
    };
    let settle = SettleAct {
        item,
        how: SettleHow::Job { id },
        said: None,
        by: By::Program,
    };
    settle_in(tx, now, &settle, "state = 'job'")?;
    let sql = "UPDATE leftovers SET looks = ?1, note = ?2 WHERE id = ?3";
    tx.execute(sql, params![looks, story, item])?;
    // 指著這件的都改指新的那件：在等它的、還沒開成工作的剩事在等它的、因為它在做而劃掉的、人登記成它的。
    // 要在併掉這件之前改：不改的話，會被當成要等的放棄了、或沒人在做了。
    // 新的那件本來就在等這件的話，變成等自己：改成單純暫停。
    tx.execute(
        "DELETE FROM waits WHERE job_id = ?1 AND on_job = ?2",
        [id, job],
    )?;
    for sql in [
        "UPDATE job_waits SET waits_for = ?1 WHERE waits_for = ?2",
        "UPDATE waits SET on_job = ?1 WHERE on_job = ?2",
        "UPDATE leftovers SET wait_job = ?1 WHERE wait_job = ?2 AND state = 'open'",
        "UPDATE leftovers SET by_job = ?1 WHERE by_job = ?2",
        "UPDATE leftovers SET became_job = ?1 WHERE became_job = ?2",
    ] {
        tx.execute(sql, [id, job])?;
    }
    attach::follow(tx, now, job, id)?;
    // 你對這件說過的話、答過的題帶過去、當成還沒送到：真的動手的是新的那件，不帶的話那句沒有 AI 會照做。
    // 答過的題變成你說過的一句，再往後排一次就跟著這裡走。
    // 抄在併進去之前：分好類的那幾句要在新的那件找得到是哪一則（`sorted.rs` 的 `follow`）。
    let mut said = said_by_you(tx, job)?;
    said.extend(answers_of(tx, job)?);
    said.sort_by_key(|(at, ..)| *at);
    let sql = "INSERT INTO chat (job_id, who, text, at, must_sort) VALUES (?1, 'you', ?2, ?3, ?4)";
    for (at, text, must_sort) in said {
        tx.execute(sql, params![id, text, at, must_sort])?;
    }
    let row = load(tx, job)?;
    let gone = plan_move(tx, now, &row, &Move::MergeInto { into: id });
    checked(tx, now, job, Actor::Program, &row, gone).map(Some)
}

/// 帶到新的那件的一句：時間、那一句、要不要有人分類。
type Along = (Millis, String, bool);

/// 你對這件說過的話，照說的先後。升級前說的到了新的那件照樣不用分。
fn said_by_you(tx: &Transaction, job: JobId) -> Result<Vec<Along>, StoreError> {
    let sql = "SELECT at, text, must_sort FROM chat WHERE job_id = ?1 AND who = 'you' ORDER BY id";
    let mut stmt = tx.prepare(sql)?;
    let rows = stmt.query_map([job], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))?;
    Ok(rows.collect::<Result<_, _>>()?)
}

/// 換日子時把選過的答案寫進〔對話〕那句的開頭與中間那段。那是程式組的字，不能當成他打的（`sorted.rs` 靠這兩段認）。
pub(in crate::store) const ANSWERED: &str = "回答過「";
pub(in crate::store) const PICKED: &str = "」：選「";

/// 這件問過、你自己選了答案的題，各寫成一句。到期或當場照預設走的不算：那不是你說的。
/// 沿用你之前選的也不算（不是你又說了一次）；沿用之後你又改選（`was` 有值）照收。
fn answers_of(tx: &Transaction, job: JobId) -> Result<Vec<Along>, StoreError> {
    let sql = "SELECT coalesce(answered_at, asked_at), question, options, answer FROM questions \
         WHERE job_id = ?1 AND answer IS NOT NULL AND coalesce(answered_as, 'chosen') = 'chosen' \
         AND (kept_from IS NULL OR was IS NOT NULL) ORDER BY id";
    let mut stmt = tx.prepare(sql)?;
    let rows = stmt.query_map([job], |r| {
        let (at, question) = (r.get(0)?, r.get::<_, String>(1)?);
        let (options, key) = (r.get::<_, Option<String>>(2)?, r.get::<_, String>(3)?);
        let picked = picked(options.as_deref(), &key);
        Ok((at, format!("{ANSWERED}{question}{PICKED}{picked}」"), false))
    })?;
    Ok(rows.collect::<Result<_, _>>()?)
}

/// 工作 `job` 放棄了（`into` 是併進哪件）：因為「它在做」而劃掉的剩事，來源還停在收尾、或結論還沒收掉的放回清單、交給使用者。
/// 來源已經結束的不動（可能就是使用者不想做），`job show` 那件會列出來。
/// 其他還沒到收尾的不放回：它可能換到沒有收尾的步驟表，放回去就結束不了。結論還沒收掉的例外：有看結論那一關的表一定有收尾
/// （`foreman-core` 的 `table.rs` 不讓沒有的發布），放回去走得完；不放回的話，它停在那裡好幾天，這件事就沒有人管。
pub(super) fn give_back(
    tx: &Transaction,
    job: JobId,
    into: Option<JobId>,
) -> Result<(), StoreError> {
    let why = match into {
        Some(into) => format!("本來工作 {job} 在做，它併進工作 {into} 了：看那件有沒有包含"),
        None => format!("本來工作 {job} 在做，它放棄了"),
    };
    let sources = format!(
        "SELECT s.id, {} FROM jobs s WHERE s.id IN \
         (SELECT job_id FROM leftovers WHERE by_job = ?1 AND {TAKEN})",
        wrapping("s")
    );
    let mut stmt = tx.prepare(&sources)?;
    let found = stmt.query_map([job], |r| Ok((r.get(0)?, r.get(1)?)))?;
    let found: Vec<(JobId, bool)> = found.collect::<Result<_, _>>()?;
    let back = format!(
        "UPDATE leftovers SET state = 'open', how = NULL, actor = NULL, settled_at = NULL, yours = 1, note = ?2 \
         WHERE by_job = ?1 AND {TAKEN} AND job_id = ?3"
    );
    for (source, wraps) in found {
        if wraps || conclusion::still_open(tx, source)? {
            tx.execute(&back, params![job, why, source])?;
        }
    }
    Ok(())
}

/// 程式因為「有人在做」劃掉的、在來源最近一次交的那份清單裡。
pub(in crate::store) const TAKEN: &str = "drop_as = 'taken' AND state = 'dropped' AND actor = 'program' \
     AND run = (SELECT max(run) FROM leftover_lists x WHERE x.job_id = leftovers.job_id)";

/// 程式從剩下的事開的小修，走到〔開始〕那一筆由程式過，不等使用者按。全部成立才過：
/// - 這一筆寫入才走到這關（`before` 是寫入前的樣子）。停著等人時的其他寫入（例如改完成條件）不能讓它開工。
/// - AI 說能自己做，而且專案設了不用等人（`projects.auto_start`）。
/// - 第一次到這關：使用者按過〔修改方向〕的，第二次起一定等他。換步驟表時關卡改了名，次數會從頭算，所以完成條件鎖過的也算來過：
///   不然程式會自己換掉鎖住的條件。
///
/// 每一條拿掉，`tests/leftovers_auto.rs` 各有一支會紅。
pub(super) fn start_by_itself(
    tx: &Transaction,
    now: Millis,
    before: &Loaded,
    job: JobId,
) -> Result<Option<Applied>, StoreError> {
    let row = load(tx, job)?;
    let gate_of = |row: &Loaded| match parse_state(row) {
        Ok(state) => match state.status {
            Status::WaitingYou {
                step,
                run,
                why: Why::Gate,
            } if state.criteria.locked.is_none() => {
                Some((step, run, state.entries.get(&step).copied()))
            }
            _ => None,
        },
        Err(_) => None,
    };
    let Some((step, run, entries)) = gate_of(&row) else {
        return Ok(None);
    };
    let was_here = gate_of(before).is_some_and(|(_, old, _)| old == run);
    if was_here || entries != Some(1) || !stopped_at(tx, &row, run, GateKind::ConfirmStart)? {
        return Ok(None);
    }
    let sql = "SELECT EXISTS (SELECT 1 FROM leftovers l JOIN jobs j ON j.id = l.became_job \
         JOIN projects p ON p.name = j.project WHERE l.became_job = ?1 AND l.state = 'job' \
         AND l.actor = 'program' AND l.go = 1 AND p.auto_start = 1)";
    if !tx.query_row(sql, [job], |r| r.get(0))? {
        return Ok(None);
    }
    let mut computed = match walk(tx, &row, &Event::Approve { run }) {
        Ok(w) => change_of(&row, w),
        Err(e @ (StoreError::Db(_) | StoreError::Io(_))) => return Err(e),
        // 不在本週或沒按開始（`walk` 擋）、讀不出表：不過，等人。
        Err(_) => return Ok(None),
    };
    computed.notes.insert(0, Note::AutoStarted { step });
    checked(tx, now, job, Actor::Program, &row, Ok(computed)).map(Some)
}
