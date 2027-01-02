//! 授權：人先替還沒走到的關卡打勾，走到時程式照勾直接過。`write_grant` 寫勾，`pass_by_grant` 照勾過關。
//! 接四格：〔計畫審過就直接做〕（`plan`）、〔檢查過了就自己合〕（`merge`）、〔做到好〕（`through`）、統籌工作的〔子線計畫審過就直接做〕
//! （`children_plan`）。是 `apply.rs` 的子模組，
//! 用它讀出、照表算、比版本號寫入那幾支，只收它開好的交易。
//!
//! 刻意這樣，改之前先讀：
//! - 判斷跟過關寫在同一個函式、同一筆交易（`pass_by_grant`）：從哪個入口寫進來都經過同一個判斷，
//!   拿掉判斷 `tests/store_grant_pass.rs`「沒勾 → 停」會紅。
//! - 呼叫點四處：`apply_in` 結尾（寫 PR 那一版之後，比的是這一筆剛交回的那一版）、`move_job` 寫完、`write_grant` 寫完、
//!   `look.rs` 拿掉標記之後。
//!   換版（`switch_table`、`switch_back`）、升級那幾支不叫：換版後停在關卡的照停著等你按，不會誤過；授權在這種少見情況沒作用。
//! - 「計畫審過」只認勾了之後才交、才審過的計畫：歷史裡最後一筆勾上 plan（G）、交 `plan` 那格最後一次過（P）、
//!   交 `review` 那格最後一次過（R），要 G < P < R。比歷史的筆數不比時間（同一筆寫入的時間一樣）；
//!   哪一筆「過」屬於哪一格，用它帶的執行編號去 `runs` 查（換版會重編 `runs.step`、不改歷史裡的序號）。
//!   表裡沒有交 `review` 的格、審計畫被跳過、停在核准頁才勾，都不過。
//! - 合併只認勾的那一版：`prs.head` 等於勾的 `head`、PR 可合。不認 `carried_head`：程式自己併主分支發生在合併那格裡、
//!   過關之後，過關不需要認它；認了的話「勾 A → 推 B → 你按合併 → 併成 C → C 的 CI 紅退回再綠」會照過期的勾過關。
//!   合併那格照舊用 `approved_heads` 再擋一次。
//! - 例外：解衝突。同意過（按過〔合併〕、或勾過〔檢查過了就自己合〕）之後只因為跟主分支衝突而換了一版，審過、檢查過就照先前的同意過
//!   （`conflict_agreed`）：從同意的那一版起只多了主分支的內容與解衝突的那幾處，而且同意之後你沒再按過、說過什麼（`agreed`）。
//!   比不上解衝突的，AI 又改過、另一個 AI 審過、沒有別人推的提交也照過（`reviewed_agreed`）。
//! - 開著〔做到好〕停在合併、原因只剩沒再審、改了完成條件、補的話沒讀到：程式自己退回寫程式那格（`return_by_through`），
//!   同一版同一原因只退一次、每件最多 `MOST_AUTO` 次（`auto_blocked`）。
//!   過了之後、還沒合掉時也看同一支：暫停再開始時由 `Reader::approved_heads` 擋；改完成條件、取消勾，正在跑的合併當場停下。
//! - 〔子線計畫審過就直接做〕勾在統籌工作上，底下的停在核准計畫時才看（`lead_plan`）：只看計畫審過沒有，不管勾的時間；
//!   審計畫的 AI 沒被問過「要不要先給使用者看」、或審過之後又換過步驟表、有人用指令改過完成條件草稿的，不代過：審的人看的不是現在這份。
//!   計畫開始寫之後才換過目標、說明的也不代過（`brief.rs` 的 `plan_older`）；這件自己的勾、〔做到好〕不看這個，換之前先問過使用者。
//!   那件自己的勾過得了就算它自己的；由統籌過的，同一筆在統籌的歷史記一筆。
//!   編輯器裡的 AI 收進來的（`attach.rs`），要使用者之後又勾過一次才代過。
//!   勾上的同一筆也看底下已經停著的（`pass_waiting_children`），只推得動「停在核准計畫、只有統籌這個勾過得了」的：
//!   那件自己開著〔做到好〕、換過步驟表而停在合併的，不會因為你勾了計畫的框就合進去。
//! - 標了「計畫要使用者本人看」（`look.rs`）的，核准計畫那關哪一種授權都不過；示意圖、合併照舊。
//! - 計畫重寫後完成條件跟核准過的不同（`decide::replaces_locked`）：做到好、〔計畫審過就直接做〕都不過，停著等你親手核准。
//! - 做到好開著時：示意圖、等你按〔開始寫程式〕直接過；計畫最後一次審過晚於最後一次交就過（不看按的時間）；
//!   合併只看 `through_stop` 的十三種停下，不看 `merge` 那格：看了的話，兩個都勾著時十三種停下會整個被跳過，
//!   審程式的題目問過「有沒有把檢查或權限放鬆」、之後沒換過步驟表的（`asked_loosened`），十三種裡改到檢查設定、改到指定的檔兩種不看
//!   （`by_lists`），改看審的人有沒有說放鬆了、多做了（`look_first`，也收「不用：動到…」）；
//!   而且做到好開著時那個勾在畫面上是藏起來的。過的同一筆把 PR 那一版寫進它的 `head`。方向、小修的〔開始〕、推上去前看一眼（`.github/`）照停。
//! - 一筆最多過一關：過了之後連走又停進另一關，不再判（下一次寫入會判到）。做到好開著時例外，接著判到停住為止：
//!   後面那關等不到下一次寫入。
//! - 讀不出表或狀態、照表不收：不過、照停著等你，不讓整筆寫入失敗；資料庫、讀寫檔出錯照原樣回。
//! - 〔停〕（做到好收回）同一筆收回三種合併的同意：做到好、〔檢查過了就自己合〕、按過的〔合併〕（`prs.approved_head`）。
//!   只收一種的話，另外兩種在畫面上看不到卻還在，按了停仍然會自己合。〔計畫審過就直接做〕不動。
//!   在合併那關按〔退回去修〕也關掉做到好與〔檢查過了就自己合〕；沒開做到好、只勾後者的，任何一格的〔送回去修〕也關掉它
//!   （`sent_back`，寫入在 `apply_in`）。
//! - 十三種停下只在過關那一刻判。過了之後還可能變的三種：PR 換了一版（別人又推、分支被倒回舊版），合併那格比版本時擋，
//!   退回等檢查、回到這一關重判；改完成條件，由 `apply_in` 叫 `criteria_changed` 收回那一版的同意；還沒談定的事由 `withdraw` 收回全部的同意。
//! - 照標籤放行（現在關著，見 `look.rs` 的 `PASSING_DEPTHS`）打開時，標「不用管」「抓重點」的，網頁按〔方向對〕時帶了 `plan_pass`（卡上畫了那行字才帶）就同一筆勾上 plan（`tick_by_label`）：
//!   之後照一般的 plan 勾走，停下條件不另寫。判斷問 `look::label_pass`，跟畫面同一支；帶了卻不該勾的整筆不收。
//!   不在後端看到標籤就勾：後端分不出按的人有沒有看到那行字（舊分頁、指令、代按），結果是多停一次，不會誤放行。
//! - 取消勾 merge 的同一筆清掉 `prs.carried_head`（`migrations/015_stage_four.sql` 的 `prs` 註解）：
//!   不清的話，併過主分支之後收回同意會沒有用。

use super::brief::plan_older;
use super::{
    Change, GONE_STEP, Loaded, change_of, checked, frozen, load, look, note_on_lead, parse_state,
    plan_move, rearrange::lead_of, seen_same, stopped_at, thaw, unchanged, walk,
};
use crate::engine::program::github::{MERGE, MERGED, NOT_PRESSED};
use crate::engine::program::workspace::collect::{GUARDED, OUTSIDE, UI_CHANGED};
use crate::store::sorted::{Entry, Taken, just_settled, still_talking, unsorted_read};
use crate::store::{
    Act, Actor, Applied, By, GrantAct, GrantWhat, JobId, Millis, Move, OnlyYou, OtherCommit,
    Resolved, StoreError, WhichPlan, WillStop, chat, grant_head_current, read::listed_child,
    snap::Side,
};
use foreman_core::decide::{
    AutoFrom, AutoWhy, Event, Job, Note, Recover, Refusal, Status, Why, replaces_locked,
};
use foreman_core::needs_you::{GateAsk, GateKind, ask_at, gate_ask, merge_ahead};
use foreman_core::place::Place;
use foreman_core::said::{LOOK_FIRST, LOOSENED, look_no, look_tail};
use foreman_core::snapshot::Frozen;
use foreman_core::table::{Body, Table, Value};
use rusqlite::{Connection, OptionalExtension, Transaction, TransactionBehavior, params};

impl Side {
    /// 合併那格是誰同意才跑的，給畫面寫：那格只在你按過〔合併〕、勾著〔檢查過了就自己合〕、或〔做到好〕自己過了合併那關時跑
    /// （`engine/program/github/merge.rs`）。做到好自己過的就是 PR 現在那一版、你沒按過那一版的〔合併〕算 `job_through`；
    /// 勾的那一版就是 PR 現在那一版算勾的（`pr_merge_agree`）；否則按過〔合併〕（`approved_head` 有值）算按的（`pr_merge`）；都不是是 `None`。
    /// `approved_head` 按過就不清，所以排最後：先在舊的一版按〔合併〕、PR 換版後改勾或自己過的，不算按的。
    pub fn merge_by(&self) -> Option<&'static str> {
        let pr_head = self.pr.as_ref().map(|p| p.head.as_str());
        let current = |what: &str| {
            (self.grants.iter()).any(|g| {
                g.what == what && g.given && grant_head_current(g.head.as_deref(), pr_head)
            })
        };
        let pressed = self.pr.as_ref().and_then(|p| p.approved_head.as_deref());
        if current("through") && pressed != pr_head {
            Some("job_through")
        } else if current("merge") {
            Some("pr_merge_agree")
        } else if pressed.is_some() {
            Some("pr_merge")
        } else {
            None
        }
    }
}

/// 勾或取消勾一格授權：讀出 → 准不准 → 比版本號寫入（版本號加一、記歷史）→ 寫 `grants` → 照勾過關，一筆交易。
pub(in crate::store) fn write_grant(
    conn: &mut Connection,
    now: Millis,
    act: &GrantAct,
) -> Result<Applied, StoreError> {
    let tx = conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
    let row = load(&tx, act.job)?;
    let computed = plan_grant(&tx, now, &row, act);
    let mut applied = checked(&tx, now, act.job, act.actor, &row, computed)?;
    let head = match act.what {
        GrantWhat::Merge if act.on => act.head.as_deref(),
        _ => None,
    };
    tx.execute(
        "INSERT OR REPLACE INTO grants (job_id, what, given, head, actor, at) VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
        params![
            act.job,
            act.what.as_str(),
            act.on,
            head,
            act.actor.by().as_str(),
            now
        ],
    )?;
    if let Some(head) = head {
        agree(&tx, act.job, head)?;
    }
    if act.what == GrantWhat::Merge && !act.on {
        // 照先前的同意過了關的，正在跑的合併手上還帶著那次同意：當場停下。
        if passed_by_agreement(&tx, act.job)? {
            let row = load(&tx, act.job)?;
            let why = "你取消勾了〔檢查過了就自己合〕";
            if let Some(halted) = halt_merge(&tx, &row, &parse_state(&row)?, why)? {
                applied = checked(&tx, now, act.job, Actor::Program, &row, Ok(halted))?;
            }
        }
        tx.execute(
            "UPDATE prs SET carried_head = NULL WHERE job_id = ?1",
            [act.job],
        )?;
    }
    if act.what == GrantWhat::Through && !act.on {
        // 〔停〕收回三種合併的同意（見檔頭）；`plan` 那格不動。
        tx.execute(
            "UPDATE grants SET given = 0, head = NULL, actor = ?2, at = ?3 WHERE job_id = ?1 AND what = 'merge'",
            params![act.job, act.actor.by().as_str(), now],
        )?;
        tx.execute(
            "UPDATE prs SET approved_head = NULL, approved_at = NULL, carried_head = NULL WHERE job_id = ?1",
            [act.job],
        )?;
    }
    let mut applied = pass_by_grant(&tx, now, act.job)?.unwrap_or(applied);
    if act.what == GrantWhat::ChildrenPlan && act.on {
        pass_waiting_children(&tx, now, act.job)?;
        // 每過一件在統籌記一筆、版本加一；回最後的版本號，接著按才不會說畫面過期。
        applied.version = load(&tx, act.job)?.version;
    }
    tx.commit()?;
    Ok(applied)
}

/// 剛勾上〔子線計畫審過就直接做〕：底下已經停在核准計畫、照這個勾過得了的，同一筆往下走。別的關卡、靠自己的勾才過得了的都不動。
fn pass_waiting_children(tx: &Transaction, now: Millis, lead: JobId) -> Result<(), StoreError> {
    let sql = "SELECT c.id FROM jobs p JOIN jobs c ON c.parent_job = p.id AND c.parent_run = p.run \
         WHERE p.id = ?1 AND c.status = 'waiting_you' ORDER BY c.id";
    let waiting = tx
        .prepare(sql)?
        .query_map([lead], |r| r.get(0))?
        .collect::<Result<Vec<JobId>, _>>()?;
    for job in waiting {
        pass_one(tx, now, job, Some(GrantWhat::ChildrenPlan))?;
    }
    Ok(())
}

/// 准不准勾：人送的、比對值對得上、工作沒結束；merge 要有沒合沒關的 PR、勾時帶的是 PR 現在那一版；
/// 跟現在一樣的不收（plan 比給了沒，merge 比給了沒與那一版：AI 推新版後再勾送的是新的那一版，要收）。
/// 做到好另有一套（`plan_through`）。
fn plan_grant(
    tx: &Transaction,
    now: Millis,
    row: &Loaded,
    act: &GrantAct,
) -> Result<Change, StoreError> {
    let not_now = || Err(StoreError::Refused(Refusal::NotNow));
    // 授權只有人給（015 的 `grants.actor` 註解）。
    if act.actor == Actor::Program {
        return not_now();
    }
    if let Some(check) = &act.check
        && !seen_same(tx, act.job, check)?
    {
        return Err(StoreError::Stale {
            job: act.job,
            current: row.version,
            seen: act.actor.seen().unwrap_or(row.version),
        });
    }
    let job = parse_state(row)?;
    if matches!(job.status, Status::Done | Status::Cancelled) || row.place == Place::Dropped {
        return Err(StoreError::Refused(Refusal::Finished));
    }
    let head = match act.what {
        GrantWhat::Through => return plan_through(tx, now, row, &job, act),
        GrantWhat::Plan => None,
        // 只收網頁按的（指令不收，免得 AI 替使用者答應一整批），而且要是停在開著的那一格的統籌工作。
        GrantWhat::ChildrenPlan => {
            let web = matches!(act.actor, Actor::Web { .. });
            if !web || !matches!(job.status, Status::WaitingChildren { open: true, .. }) {
                return not_now();
            }
            None
        }
        GrantWhat::Merge => {
            let pr: Option<(String, String)> = tx
                .query_row(
                    "SELECT head, state FROM prs WHERE job_id = ?1",
                    [act.job],
                    |r| Ok((r.get(0)?, r.get(1)?)),
                )
                .optional()?;
            let Some((now_head, state)) = pr else {
                return not_now();
            };
            if state == "merged" || state == "closed" {
                return not_now();
            }
            match (&act.head, act.on) {
                (Some(h), true) if *h == now_head => Some(h.clone()),
                (_, true) => return not_now(),
                (_, false) => None,
            }
        }
    };
    let before: Option<(bool, Option<String>)> = tx
        .query_row(
            "SELECT given, head FROM grants WHERE job_id = ?1 AND what = ?2",
            params![act.job, act.what.as_str()],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .optional()?;
    let (given, had) = before.unwrap_or((false, None));
    let same = match act.what {
        GrantWhat::Merge => (given, had) == (act.on, head),
        GrantWhat::Plan | GrantWhat::Through | GrantWhat::ChildrenPlan => given == act.on,
    };
    if same {
        return not_now();
    }
    Ok(only_note(row, act))
}

/// 狀態、去處都不動，只記一筆勾了或取消了。
fn only_note(row: &Loaded, act: &GrantAct) -> Change {
    unchanged(row, granted(act.what, act.on))
}

pub(super) fn granted(what: GrantWhat, on: bool) -> Note {
    Note::Granted {
        what: what.as_str().to_string(),
        on,
        label: None,
    }
}

/// 網頁按〔方向對〕帶了 `plan_pass`：照標籤替他勾上〔計畫審過就直接做〕，回要記在核准前面的那筆歷史。沒帶回 `None`。
/// 要在算下一步之前叫（走過方向那關就判不出來），寫 `grants` 也在這裡；後面被拒時整筆交易丟掉。
/// 不收回 `NotNow`，交給 `checked` 先比版本號。只收網頁按的核准：指令、程式（以後的代按也一樣）帶了都不收。
/// 卡上沒畫那行字、卻本來就不會停的（畫面開著時上面的統籌工作剛勾上，版本號不變）：略過記號照常核准，跟他看到的一樣不停。
/// 拿掉判斷 `tests/store_look.rs` 的 `a_light_label_does_not_pass_the_plan_while_switched_off`（硬送記號）會紅。
pub(super) fn tick_by_label(
    tx: &Transaction,
    now: Millis,
    row: &Loaded,
    act: &Act,
) -> Result<Option<Note>, StoreError> {
    if !act.plan_pass {
        return Ok(None);
    }
    let not_now = || Err(StoreError::Refused(Refusal::NotNow));
    if !matches!(
        (act.actor, &act.event),
        (Actor::Web { .. }, Event::Approve { .. })
    ) {
        return not_now();
    }
    let (frozen, state) = match (frozen(tx, &row.fingerprint), parse_state(row)) {
        (Ok(f), Ok(s)) => (f, s),
        (Err(e @ (StoreError::Db(_) | StoreError::Io(_))), _) => return Err(e),
        _ => return not_now(),
    };
    let Some(label) = look::label_pass(tx, row.id, &frozen, &state)? else {
        let passes = look::at_direction(&frozen.table, &state)
            && look::plan_will_stop(tx, row.id, &frozen, &state, WhichPlan::Now)?
                == WillStop::Passes;
        return if passes { Ok(None) } else { not_now() };
    };
    tx.execute(
        "INSERT OR REPLACE INTO grants (job_id, what, given, head, actor, at) VALUES (?1, ?2, 1, NULL, ?3, ?4)",
        params![row.id, GrantWhat::Plan.as_str(), act.actor.by().as_str(), now],
    )?;
    Ok(Some(Note::Granted {
        what: GrantWhat::Plan.as_str().to_string(),
        on: true,
        label: Some(label.to_string()),
    }))
}

/// 按〔做到好〕：只收網頁按的（指令不收，免得工作裡的 AI 替使用者答應）。要在本週、不是照清單開出來的子工作（`listed_child`）、
/// 合併那關還在前面、沒開著；已經停在合併那關的按〔合併〕，那顆會比他看到的是哪一版。
/// 還沒按過開始的，同一筆一起開始。收回是〔停〕（`plan_stop`）。首頁那顆畫不畫是 `web/press/table.rs` 的 `through_shows`。
fn plan_through(
    tx: &Transaction,
    now: Millis,
    row: &Loaded,
    job: &Job,
    act: &GrantAct,
) -> Result<Change, StoreError> {
    let not_now = || Err(StoreError::Refused(Refusal::NotNow));
    if !matches!(act.actor, Actor::Web { .. }) {
        return not_now();
    }
    if !act.on {
        return plan_stop(tx, row, job, act);
    }
    if row.place != Place::ThisWeek {
        return not_now();
    }
    let listed: bool = tx.query_row(
        &format!("SELECT {} FROM jobs j WHERE j.id = ?1", listed_child("j")),
        [act.job],
        |r| r.get(0),
    )?;
    if listed || through_on(tx, act.job)? {
        return not_now();
    }
    let (table, _) = thaw(tx, row)?;
    if !merge_ahead(&table, &job.status) {
        return not_now();
    }
    let note = only_note(row, act);
    if row.started {
        return Ok(note);
    }
    let mut start = plan_move(tx, now, row, &Move::Start)?;
    start.notes.extend(note.notes);
    Ok(start)
}

/// 按〔停〕：開著、PR 還沒合掉就收，停在哪一格、放在哪個去處都收。合掉了再收，會清掉他按過〔合併〕的紀錄。
/// 正在跑合併那格的，同一筆停在那格等他按〔合併〕，並叫系統收掉那次執行：它手上的派工單還帶著收回前的同意，
/// 不收掉就照樣合進去（拿掉 `tests/github_flow.rs`「在等檢查時按〔停〕」會紅）。
fn plan_stop(
    tx: &Transaction,
    row: &Loaded,
    job: &Job,
    act: &GrantAct,
) -> Result<Change, StoreError> {
    let merged: bool = tx.query_row(
        "SELECT EXISTS (SELECT 1 FROM prs WHERE job_id = ?1 AND state = 'merged')",
        [act.job],
        |r| r.get(0),
    )?;
    if merged || !through_on(tx, act.job)? {
        return Err(StoreError::Refused(Refusal::NotNow));
    }
    let note = only_note(row, act);
    Ok(match halt_merge(tx, row, job, "你按了〔停〕")? {
        Some(mut halted) => {
            halted.notes.splice(0..0, note.notes);
            halted
        }
        None => note,
    })
}

/// 正在跑合併那格時要寫的：停在那格等人按〔合併〕，並叫系統收掉那次執行。沒在跑那格回 `None`。
fn halt_merge(
    tx: &Transaction,
    row: &Loaded,
    job: &Job,
    why: &str,
) -> Result<Option<Change>, StoreError> {
    let Status::Running { step, run } = job.status else {
        return Ok(None);
    };
    let (table, _) = thaw(tx, row)?;
    let body = table.steps.get(step).map(|s| &s.body);
    if !matches!(body, Some(Body::Program { action, .. }) if action == MERGE) {
        return Ok(None);
    }
    let reason = format!("{NOT_PRESSED}：{why}。剛好已經合掉的話，按〔合併〕會接著收尾");
    let halted = walk(tx, row, &Event::Broken { run, reason })?;
    Ok(Some(change_of(row, halted)))
}

/// 剛改了完成條件：做到好、或先前的同意（`conflict_agreed`）已經自己過了合併那關、還沒合掉的，審的人看的是舊的那份，
/// 沒有人看過這一版按〔合併〕。收回那一版的同意（〔檢查過了就自己合〕也一起，理由同十三種停下），正在跑的合併停下等人按。那一版你自己按過〔合併〕的不動。
/// 做到好還開著，它的時間不動：畫面寫的「幾點起」是他按下去那時。做到好自己過的，停下之後同一筆自動退回等檢查（不停在「看過再按」）。
pub(super) fn criteria_changed(
    tx: &Transaction,
    now: Millis,
    job: JobId,
) -> Result<Option<Applied>, StoreError> {
    let by_itself: bool = tx.query_row(
        "SELECT EXISTS (SELECT 1 FROM grants g JOIN prs p USING (job_id) WHERE g.job_id = ?1 AND g.what = 'through' \
         AND g.given = 1 AND g.head = p.head AND p.state <> 'merged' AND p.approved_head IS NOT p.head)",
        [job],
        |r| r.get(0),
    )?;
    if !by_itself && !passed_by_agreement(tx, job)? {
        return Ok(None);
    }
    tx.execute(
        "UPDATE grants SET head = NULL, given = CASE what WHEN 'merge' THEN 0 ELSE given END, \
         at = CASE what WHEN 'merge' THEN ?2 ELSE at END \
         WHERE job_id = ?1 AND what IN ('merge', 'through')",
        params![job, now],
    )?;
    tx.execute(
        "UPDATE prs SET carried_head = NULL WHERE job_id = ?1",
        [job],
    )?;
    let row = load(tx, job)?;
    let why = "審過之後你改了完成條件，看過再按";
    let Some(halted) = halt_merge(tx, &row, &parse_state(&row)?, why)? else {
        return Ok(None);
    };
    let applied = checked(tx, now, job, Actor::Program, &row, Ok(halted))?;
    if !by_itself {
        return Ok(Some(applied));
    }
    // 〔做到好〕自己過的：不停在「看過再按」，退回等檢查（合併那格的 `on_fail.back_to`）。合併可能已經在 GitHub 上完成，
    // 等檢查那格會先發現已合、走已合的收尾；沒合的話綠了回到合併關卡，由 `return_by_through` 照「改了完成條件」再退回寫程式那格。
    let row = load(tx, job)?;
    let (Status::WaitingYou { run, .. }, Some(head)) =
        (parse_state(&row)?.status, pr_head(tx, job)?)
    else {
        return Ok(Some(applied));
    };
    let event = Event::AutoReturn {
        run,
        why: AutoWhy::CriteriaChanged,
        head,
        said: None,
    };
    match walk(tx, &row, &event) {
        Ok(w) => checked(tx, now, job, Actor::Program, &row, Ok(change_of(&row, w))).map(Some),
        Err(e) => soft(e).map(|_: Option<()>| Some(applied)),
    }
}

/// PR 現在那一版；沒有 PR 是 `None`。
fn pr_head(conn: &Connection, job: JobId) -> Result<Option<String>, StoreError> {
    let sql = "SELECT head FROM prs WHERE job_id = ?1";
    Ok(conn.query_row(sql, [job], |r| r.get(0)).optional()?)
}

/// 還沒談定的事動了（寫進還在談，或改了現在、曾經是還在談的那一條）：先前答應的合併全部收回，正在合的當場停下，`why` 是原因。
/// PR 已經合掉的不動。只由 `store/sorted.rs` 在寫分類的同一筆交易裡叫。
///
/// - 談定時也收：還在談的時候勾的，勾了也不會合，留著會像勾了沒用。
/// - 停在合併那格的也收：不收的話，談定後 `job retry` 會靠舊的同意合進去。
/// - 〔做到好〕開關與它的時間不動，只收它過了合併那關的那一版：別的關卡照舊自己過。
pub(in crate::store) fn withdraw(
    tx: &Transaction,
    now: Millis,
    job: JobId,
    why: &str,
) -> Result<Taken, StoreError> {
    if super::pr_state(tx, job)?.as_deref() == Some(MERGED) {
        return Ok(Taken::default());
    }
    let grants = tx.execute(
        "UPDATE grants SET head = NULL, given = CASE what WHEN 'merge' THEN 0 ELSE given END, \
         at = CASE what WHEN 'merge' THEN ?2 ELSE at END \
         WHERE job_id = ?1 AND ((what = 'merge' AND given = 1) OR (what = 'through' AND head IS NOT NULL))",
        params![job, now],
    )?;
    let prs = tx.execute(
        "UPDATE prs SET approved_head = NULL, approved_at = NULL, carried_head = NULL, agreed_head = NULL, \
         agreed_seq = NULL, agreed_chat = NULL, agreed_passed = NULL, resolved = NULL \
         WHERE job_id = ?1 AND coalesce(approved_head, carried_head, agreed_head, agreed_passed) IS NOT NULL",
        [job],
    )?;
    let row = load(tx, job)?;
    // 狀態讀不出來的不會有東西在跑。
    let halted = match parse_state(&row) {
        Ok(state) => halt_merge(tx, &row, &state, why)?,
        Err(e) => soft(e)?,
    };
    let taken = Taken {
        agreed: grants + prs > 0,
        halted: halted.is_some(),
    };
    if let Some(halted) = halted {
        checked(tx, now, job, Actor::Program, &row, Ok(halted))?;
    }
    Ok(taken)
}

/// 他按了要修，回要關掉哪一格同意（沒有要關的是 `None`），由 `apply_in` 跟這一筆一起寫（`take_back`）：改完要再問他一次。
/// 不關的話，AI 這次沒改到程式時 PR 還是勾的那一版，檢查一過就照勾合進去。
///
/// - 做到好開著：只有在合併那關退回才關。別種關卡的退回、合併那格出錯時的〔送回去修〕不關：後者是程式卡住，不是他不滿意。
///   你說過的話還沒有 AI 照做時例外：那一下當成在合併那關退回（`apply.rs` 的 `returned_at_gate`），所以會關。
/// - 沒開、勾著〔檢查過了就自己合〕：合併那關的退回、哪一格的〔送回去修〕都關；程式照查到的原因退回去修（`Recover::Fix`）
///   跟〔送回去修〕同一組，做到好開著時也不關。
pub(super) fn sent_back(
    tx: &Transaction,
    row: &Loaded,
    event: &Event,
) -> Result<Option<GrantWhat>, StoreError> {
    let fix = matches!(
        event,
        Event::SendBack { .. }
            | Event::Recover {
                how: Recover::Fix { .. },
                ..
            }
    );
    let at_gate = match event {
        Event::Reject { run, .. } => stopped_at(tx, row, *run, GateKind::Merge)?,
        // 改選：停在合併那關、或停在合併那格沒做完時，跟在合併那關退回一樣關（`at_merge_step`）；別的格子不關。
        Event::Redo { .. } if at_merge_step(tx, row)? => true,
        Event::Redo { .. } => return Ok(None),
        _ if fix => false,
        _ => return Ok(None),
    };
    if through_on(tx, row.id)? {
        return Ok(at_gate.then_some(GrantWhat::Through));
    }
    let asks_again = at_gate || fix;
    Ok((asks_again && merge_on(tx, row.id)?).then_some(GrantWhat::Merge))
}

/// 停在合併那關（`ask = "merge"` 的關卡），或停在合併那格（`action = "merge"`）而且不是在跑：沒做完、不過次數用完、剛要進那格。
/// 在跑的時候改選由 `picks::where_to` 擋（正在合併）。讀不出表或狀態當成不是，照其他格子走（不關）。
fn at_merge_step(tx: &Transaction, row: &Loaded) -> Result<bool, StoreError> {
    let (table, job) = match thaw(tx, row) {
        Ok(both) => both,
        Err(e @ (StoreError::Db(_) | StoreError::Io(_))) => return Err(e),
        Err(_) => return Ok(false),
    };
    let is_merge = |step: usize| {
        matches!(table.steps.get(step).map(|s| &s.body),
            Some(Body::Program { action, .. }) if action == foreman_core::table::MERGE)
    };
    Ok(match job.status {
        Status::WaitingYou {
            step,
            why: Why::Gate,
            ..
        } => gate_ask(ask_at(&table, step)) == GateAsk::Kind(GateKind::Merge),
        Status::WaitingYou {
            step,
            why: Why::Broken { .. } | Why::Failed { .. },
            ..
        }
        | Status::Ready { step } => is_merge(step),
        _ => false,
    })
}

/// 關掉 `sent_back` 說的那一格。做到好連〔檢查過了就自己合〕一起關（做到好開著時那個勾在畫面上是藏起來的）。
/// 退回的可能是程式自己併主分支那版，它的同意也清掉。
pub(super) fn take_back(
    tx: &Transaction,
    now: Millis,
    job: JobId,
    actor: Actor,
    what: GrantWhat,
) -> Result<(), StoreError> {
    tx.execute(
        "UPDATE grants SET given = 0, head = NULL, actor = ?2, at = ?3 WHERE job_id = ?1 AND what IN ('merge', ?4)",
        params![job, actor.by().as_str(), now, what.as_str()],
    )?;
    tx.execute(
        "UPDATE prs SET carried_head = NULL WHERE job_id = ?1",
        [job],
    )?;
    Ok(())
}

/// 這件停在授權管的關卡、照勾過得了：同一筆交易再寫一次核准（記成程式照授權過），連走到要等外面。
/// 回寫完的樣子；沒過回 `None`（什麼都沒寫）。做到好開著時過完又停進關卡就再判，最多判表的格數那麼多次；
/// 停在合併關卡過不了的，再看程式要不要自己退回（`return_by_through`）。
pub(in crate::store) fn pass_by_grant(
    tx: &Transaction,
    now: Millis,
    job: JobId,
) -> Result<Option<Applied>, StoreError> {
    let (mut last, mut passed) = (None, 0);
    while let Some((applied, most)) = pass_one(tx, now, job, None)? {
        last = Some(applied);
        passed += 1;
        if passed >= most {
            break;
        }
    }
    if let Some(returned) = return_by_through(tx, now, job)? {
        last = Some(returned);
    }
    Ok(last)
}

/// 過一關，回寫完的樣子與這一筆最多過幾關。判斷跟寫入在這一個函式（見檔頭）。
/// `only` 有值時，只有照那一格授權過得了的才過。
#[expect(
    clippy::too_many_lines,
    reason = "答應過的關能不能自己過，條件一條一條擋，判斷跟寫入要在同一處"
)]
pub(super) fn pass_one(
    tx: &Transaction,
    now: Millis,
    job: JobId,
    only: Option<GrantWhat>,
) -> Result<Option<(Applied, usize)>, StoreError> {
    let row = load(tx, job)?;
    // 拿到編輯器改、還沒交還：照勾也不過（回沒過，不回錯：不然勾也存不進去）。交還、不改了先關列才叫這裡。
    // 拿掉 tests/code_loan.rs「停在合併時打勾還停在那關」會紅。
    if super::loan::lent(tx, job)? {
        return Ok(None);
    }
    // 先看停在哪：大多數寫入不是停在關卡，不必解凍整張表。
    let state = match parse_state(&row) {
        Ok(s) => s,
        Err(e) => return soft(e),
    };
    let Status::WaitingYou {
        step,
        run,
        why: Why::Gate,
    } = state.status
    else {
        return Ok(None);
    };
    let frozen = match frozen(tx, &row.fingerprint) {
        Ok(f) => f,
        Err(e) => return soft(e),
    };
    let table = &frozen.table;
    // 核准過的完成條件變了：哪一種授權都不能代人換掉它。拿掉 `tests/criteria_again.rs` 兩種授權的列會紅。
    if replaces_locked(table, &state, step) {
        return Ok(None);
    }
    let on = through_on(tx, job)?;
    let ask = gate_ask(ask_at(table, step));
    // 標了要使用者本人看：哪一種授權都不能代他過。拿掉 tests/store_look.rs 會紅。
    if ask == GateAsk::Kind(GateKind::ApprovePlan) && look::marked(tx, job)? {
        return Ok(None);
    }
    // 沒開做到好、勾的也不是這一版時，才看先前的同意蓋不蓋得到它。
    let resolved = match &ask {
        GateAsk::Kind(GateKind::Merge) if !on && !merge_agreed(tx, job)? => {
            conflict_agreed(tx, job, table, &state)?
        }
        _ => None,
    };
    // 種類逐一寫：之後多一種關卡，這裡編不過，要先決定它自己過不過。
    let what = match ask {
        GateAsk::Kind(GateKind::ApprovePlan) => match plan_would_pass(tx, job, &frozen, &state)? {
            Some(what) => what,
            None => return Ok(None),
        },
        // 做到好開著時只看它的十三種停下，不看舊的勾（看了會整個跳過，見檔頭）。
        GateAsk::Kind(GateKind::Merge) if on && through_may_merge(tx, job, table, &state)? => {
            GrantWhat::Through
        }
        GateAsk::Kind(GateKind::Merge) if resolved.is_some() => GrantWhat::Merge,
        GateAsk::Kind(GateKind::Merge) if !on && merge_agreed(tx, job)? => GrantWhat::Merge,
        GateAsk::Kind(GateKind::Mockup) | GateAsk::Start if on => GrantWhat::Through,
        GateAsk::Kind(
            GateKind::Merge
            | GateKind::Mockup
            | GateKind::ConfirmDirection
            | GateKind::ConfirmStart
            | GateKind::FirstTake
            | GateKind::OverSize
            | GateKind::Outside
            | GateKind::CiFiles
            // 每一版結論都要本人看過才收，先給的同意一律過不了。
            | GateKind::Conclusion,
        )
        | GateAsk::Start
        | GateAsk::WrapUp
        | GateAsk::Unknown => return Ok(None),
    };
    if only.is_some_and(|o| o != what) {
        return Ok(None);
    }
    let computed = match walk(tx, &row, &Event::Approve { run }) {
        Ok(w) => {
            let mut c = change_of(&row, w);
            let by = match &resolved {
                Some(Agreed::Resolved(r)) => Note::AgreedPassed {
                    step,
                    from: r.from.clone(),
                    main: r.main.clone(),
                    places: r.places.clone(),
                },
                Some(Agreed::Reviewed { from, at }) => Note::AgreedReviewed {
                    step,
                    from: from.clone(),
                    agreed_at: *at,
                },
                None => Note::GrantPassed {
                    step,
                    what: what.as_str().to_string(),
                },
            };
            c.notes.insert(0, by);
            c
        }
        Err(e) => return soft(e),
    };
    let applied = checked(tx, now, job, Actor::Program, &row, Ok(computed))?;
    if what == GrantWhat::Through && gate_ask(ask_at(table, step)) == GateAsk::Kind(GateKind::Merge)
    {
        // 合併那格只合這一版（`Reader::approved_heads`）。
        tx.execute(
            "UPDATE grants SET head = (SELECT head FROM prs WHERE job_id = ?1) \
             WHERE job_id = ?1 AND what = 'through'",
            [job],
        )?;
    }
    if what == GrantWhat::ChildrenPlan
        && let Some(lead) = lead_ticked(tx, job)?
    {
        let title = row.title;
        note_on_lead(
            tx,
            now,
            lead,
            Note::ChildPlanPassed { job, title },
            By::Program,
        )?;
    }
    if resolved.is_some() {
        // 合併那格只合這一版，而且派工那一刻同意還要算數（`Reader::approved_heads`）。
        tx.execute(
            "UPDATE prs SET agreed_passed = head WHERE job_id = ?1",
            [job],
        )?;
    }
    Ok(Some((applied, if on { table.steps.len() } else { 1 })))
}

/// 記下你剛同意合的是哪一版，與歷史、對話各寫到第幾筆（`agreed` 比之後有沒有新的）。要在你按的那筆歷史寫完之後叫。
pub(super) fn agree(tx: &Transaction, job: JobId, head: &str) -> Result<(), StoreError> {
    tx.execute(
        "UPDATE prs SET agreed_head = ?2, \
         agreed_seq = (SELECT max(seq) FROM history WHERE job_id = ?1), \
         agreed_chat = (SELECT coalesce(max(id), 0) FROM chat WHERE job_id = ?1), \
         resolved = NULL, agreed_passed = NULL WHERE job_id = ?1",
        params![job, head],
    )?;
    Ok(())
}

/// 你最近一次同意合的是哪一版（按〔合併〕、勾〔檢查過了就自己合〕）；同意之後有人又按過任何會記進歷史的鈕、
/// 換過步驟表、你在〔對話〕說過任何一句，就不算，回 `None`。同意還算不算數只問這一支。
///
/// 不靠每個按鈕自己記得來清：之後多一種按鈕，沒處理到的結果是多停一次，不是照舊的同意合進去。
/// 說過的那句 AI 讀過了也一樣：它可能就是「先不要合」。
/// 只放過收到統籌工作底下、從底下拿出來那兩筆（`attached`、`detached`），與標上、拿掉「計畫要使用者本人看」那兩筆（`look.rs`，只管計畫那一關）：
/// 都不改內容，也不是收回同意。
/// `retry_ok`：過關之後才用，多放過〔放行重跑〕那一次寫入（合併那格出錯時按它是叫它接著合，不是收回）。
pub(in crate::store) fn agreed(
    conn: &Connection,
    job: JobId,
    retry_ok: bool,
) -> Result<Option<String>, StoreError> {
    let sql = "SELECT p.agreed_head FROM prs p WHERE p.job_id = ?1 AND p.agreed_head IS NOT NULL \
         AND NOT EXISTS (SELECT 1 FROM chat c WHERE c.job_id = ?1 AND c.who = 'you' AND c.id > p.agreed_chat) \
         AND NOT EXISTS (SELECT 1 FROM history h WHERE h.job_id = ?1 AND h.seq > p.agreed_seq \
           AND (h.actor <> 'program' OR json_extract(h.note, '$.kind') = 'table_switched') \
           AND json_extract(h.note, '$.kind') NOT IN ('attached', 'detached', 'plan_look_set', 'plan_look_cleared') \
           AND NOT (?2 AND json_extract(h.note, '$.kind') IN ('retried', 'entered') \
             AND EXISTS (SELECT 1 FROM history r WHERE r.job_id = ?1 AND r.version = h.version \
               AND json_extract(r.note, '$.kind') = 'retried')))";
    Ok(conn
        .query_row(sql, params![job, retry_ok], |r| r.get(0))
        .optional()?)
}

/// 先前的同意是怎麼蓋到停在合併關卡的這一版的（`conflict_agreed`），`pass_one` 照它記哪一種歷史。
enum Agreed {
    /// 從同意的那一版起只多了主分支的內容與解衝突的那幾處（`Note::AgreedPassed`）。
    Resolved(Resolved),
    /// 同意之後 AI 又改過、另一個 AI 審過（`Note::AgreedReviewed`）：`from` 是同意的那一版，`at` 是同意的時間。
    Reviewed { from: String, at: Millis },
}

/// 停在合併那關的這一版，先前的同意蓋得到它：那次同意還算數，而且做到好的十三種停下一種都沒中，再加下面其中一種。蓋不到回 `None`，照停著等你按。
/// - 從那一版起只多了主分支的內容與解衝突的那幾處（`prs.resolved`，`github/since_agreed.rs` 算的）。
/// - 比不上的，AI 又改過、另一個 AI 審過（`reviewed_agreed`）。
fn conflict_agreed(
    tx: &Transaction,
    job: JobId,
    table: &Table,
    state: &Job,
) -> Result<Option<Agreed>, StoreError> {
    let Some(agreed) = agreed(tx, job, false)? else {
        return Ok(None);
    };
    let (head, resolved): (String, Option<String>) = tx.query_row(
        "SELECT head, resolved FROM prs WHERE job_id = ?1",
        [job],
        |r| Ok((r.get(0)?, r.get(1)?)),
    )?;
    // 讀不懂當成認不出來。兩個版本號再比一次：算的時候比的不是這兩版就不算。
    let resolved = resolved
        .and_then(|text| serde_json::from_str::<Resolved>(&text).ok())
        .filter(|r| r.from == agreed && r.at == head);
    Ok(match resolved {
        Some(r) if through_may_merge(tx, job, table, state)? => Some(Agreed::Resolved(r)),
        Some(_) => None,
        None => reviewed_agreed(tx, job, &agreed, &head, table, state)?,
    })
}

/// 你同意過合併（按過〔合併〕，或只勾〔檢查過了就自己合〕：使用者 01-01 選兩種都算）之後 AI 又改了程式，停在合併的這一版照那次同意過：
/// 同意還算數（`agreed`：之後你沒再按過、說過什麼）、PR 現在不是同意的那一版、PR 裡沒有任何別人推的提交（有就照舊等你按），
/// 而且十三種停下一種都沒中（`through_may_merge`）。沒開〔做到好〕時 `by_lists` 一定是真：改到指定的檔、檢查腳本照停，
/// 審的 AI 只收剛好「不用」（「不用：動到…」也停）。
fn reviewed_agreed(
    tx: &Transaction,
    job: JobId,
    agreed: &str,
    head: &str,
    table: &Table,
    state: &Job,
) -> Result<Option<Agreed>, StoreError> {
    if agreed == head {
        return Ok(None);
    }
    let sql = "SELECT p.others, h.at FROM prs p JOIN history h ON h.job_id = p.job_id AND h.seq = p.agreed_seq \
         WHERE p.job_id = ?1";
    let row: Option<(String, Millis)> = tx
        .query_row(sql, [job], |r| Ok((r.get(0)?, r.get(1)?)))
        .optional()?;
    let Some((others, at)) = row else {
        return Ok(None);
    };
    // 讀不懂當成有別人推的。
    let none = serde_json::from_str::<Vec<OtherCommit>>(&others).is_ok_and(|l| l.is_empty());
    if !none || !through_may_merge(tx, job, table, state)? {
        return Ok(None);
    }
    Ok(Some(Agreed::Reviewed {
        from: agreed.to_string(),
        at,
    }))
}

/// 這件照先前的同意自己過了合併那關、之後你沒再同意過、還沒合掉。
fn passed_by_agreement(conn: &Connection, job: JobId) -> Result<bool, StoreError> {
    let sql = "SELECT EXISTS (SELECT 1 FROM prs WHERE job_id = ?1 AND state <> 'merged' AND agreed_passed IS NOT NULL)";
    Ok(conn.query_row(sql, [job], |r| r.get(0))?)
}

/// 讀不出表、狀態，照表不收：不過（`None`）。資料庫、讀寫檔出錯照原樣回。
fn soft<T>(e: StoreError) -> Result<Option<T>, StoreError> {
    match e {
        StoreError::Db(_) | StoreError::Io(_) => Err(e),
        _ => Ok(None),
    }
}

/// 停在核准計畫這一關時，照授權過得了的是哪一種；過不了是 `None`。不看標記（`look.rs`）：
/// 過關那裡先擋，畫面要問的是「拿掉標記之後會不會過」。
pub(super) fn plan_would_pass(
    conn: &Connection,
    job: JobId,
    frozen: &Frozen,
    state: &Job,
) -> Result<Option<GrantWhat>, StoreError> {
    let table = &frozen.table;
    let Status::WaitingYou { step, .. } = state.status else {
        return Ok(None);
    };
    if replaces_locked(table, state, step) {
        return Ok(None);
    }
    if plan_reviewed(conn, job, table)? {
        return Ok(Some(GrantWhat::Plan));
    }
    if !plan_after_review(conn, job, table)? {
        return Ok(None);
    }
    if through_on(conn, job)? {
        return Ok(Some(GrantWhat::Through));
    }
    let by_lead = lead_plan(conn, job, frozen)?
        && reviewed_as_is(conn, job, table)?
        && !plan_older(conn, job, table, &state.status, false)?;
    Ok(by_lead.then_some(GrantWhat::ChildrenPlan))
}

/// 管著這件的統籌工作勾著〔子線計畫審過就直接做〕時，是哪一件。統籌放棄了、走過那一格了、這件拿出去了都是 `None`；
/// 讀不懂統籌的狀態也是，不讓這件的寫入跟著失敗。
/// 勾上之後才由編輯器裡的 AI 收進來的也是 `None`：不然它換個位置就等於替使用者核准計畫。
fn lead_ticked(conn: &Connection, job: JobId) -> Result<Option<JobId>, StoreError> {
    let lead = match lead_of(conn, job) {
        Ok(lead) => lead,
        Err(e) => return soft(e),
    };
    Ok(match lead {
        Some(lead)
            if given(conn, lead, GrantWhat::ChildrenPlan)? && !editor_put_in(conn, lead, job)? =>
        {
            Some(lead)
        }
        _ => None,
    })
}

/// 這件最後一次收進 `lead` 是編輯器裡的 AI 收的，而且使用者那之後沒再勾過。再勾一次就算使用者看過底下有誰。
/// 比歷史的筆數，不比時間。
pub(super) fn editor_put_in(
    conn: &Connection,
    lead: JobId,
    job: JobId,
) -> Result<bool, StoreError> {
    let sql = "SELECT coalesce((SELECT json_extract(note, '$.by_editor') = 1 AND seq > \
           (SELECT coalesce(max(seq), 0) FROM history WHERE job_id = ?1 AND kind = 'granted' \
             AND json_extract(note, '$.what') = 'children_plan' AND json_extract(note, '$.on') = 1) \
         FROM history WHERE job_id = ?1 AND kind = 'child_attached' AND json_extract(note, '$.job') = ?2 \
         ORDER BY seq DESC LIMIT 1), 0)";
    Ok(conn.query_row(sql, [lead, job], |r| r.get(0))?)
}

/// 統籌工作的勾管得到這件的計畫：勾著，而且審計畫的 AI 每一格都被問過「要不要先給使用者看」。
pub(in crate::store) fn lead_plan(
    conn: &Connection,
    job: JobId,
    frozen: &Frozen,
) -> Result<bool, StoreError> {
    Ok(look::every_review_asks(frozen) && lead_ticked(conn, job)?.is_some())
}

/// 最後一次審過計畫的就是現在這份：之後沒換過步驟表（換過的話，凍結的題目是新版的，審的人看到的卻是舊版），
/// 也沒有人用指令改過完成條件的草稿（可能是編輯器裡的 AI 改的，審的人與使用者都沒看過）。使用者在網頁改的是他自己看著寫的，不算。
fn reviewed_as_is(conn: &Connection, job: JobId, table: &Table) -> Result<bool, StoreError> {
    let reviewed = last_passed(conn, job, &reviews_plan(table))?;
    let changed: Option<i64> = conn.query_row(
        "SELECT max(seq) FROM history WHERE job_id = ?1 AND (json_extract(note, '$.kind') = 'table_switched' \
         OR (json_extract(note, '$.kind') = 'criteria_draft_edited' AND actor <> 'web'))",
        [job],
        |r| r.get(0),
    )?;
    Ok(reviewed.is_some_and(|r| changed.is_none_or(|c| c < r)))
}

/// 還沒走到核准計畫時：審過之後會有授權代使用者過那一關，這件自己的或統籌工作的。
pub(in crate::store) fn plan_will_pass(
    conn: &Connection,
    job: JobId,
    frozen: &Frozen,
) -> Result<bool, StoreError> {
    Ok(plan_agreed(conn, job, &frozen.table)? || lead_plan(conn, job, frozen)?)
}

/// 還沒走到核准計畫時：這件自己有授權等著代使用者過那一關（`plan`、`through` 有一個開著，而且表裡有審計畫的格子）。
pub(in crate::store) fn plan_agreed(
    conn: &Connection,
    job: JobId,
    table: &Table,
) -> Result<bool, StoreError> {
    Ok(!reviews_plan(table).is_empty()
        && (given(conn, job, GrantWhat::Plan)? || through_on(conn, job)?))
}

/// 還沒走到核准計畫時：眼前這份審過之後，由哪一種授權代過；沒有是 `None`。這件自己的過得了就是自己的，跟 `plan_would_pass` 同一個先後。
/// 統籌工作的勾不看計畫是勾之前還之後交的。看現在在第幾格：審過了、還沒走到核准計畫的，那次審查還要算數（`reviewed_as_is`）；
/// 還沒走過審計畫的（包括退回重問方向的）之後會再審一次，不看上一次。`suppose`：假設現在就換目標（`plan_older`）。
pub(super) fn plan_passes_by(
    conn: &Connection,
    job: JobId,
    frozen: &Frozen,
    status: &Status,
    suppose: bool,
) -> Result<Option<GrantWhat>, StoreError> {
    let (table, at) = (&frozen.table, look::step_of(status));
    let last = reviews_plan(table).into_iter().max();
    if last.is_some() {
        if given(conn, job, GrantWhat::Plan)? && !agreed_after_plan(conn, job, table, at)? {
            return Ok(Some(GrantWhat::Plan));
        }
        if through_on(conn, job)? {
            return Ok(Some(GrantWhat::Through));
        }
    }
    let reviewed = at.zip(last).is_some_and(|(at, review)| at > review);
    let by_lead = lead_plan(conn, job, frozen)?
        && (!reviewed || reviewed_as_is(conn, job, table)?)
        && !plan_older(conn, job, table, status, suppose)?;
    Ok(by_lead.then_some(GrantWhat::ChildrenPlan))
}

/// 統籌工作的勾本來會代過，因為眼前這份是照舊目標寫的才停下（`plan_older`）；退回重寫的那份照過。別種授權過得了的不算。
/// 只在還沒過核准計畫、統籌的勾管得到時問（`cmd_job/act.rs`）。
pub(in crate::store) fn stops_for_old_goal(
    conn: &Connection,
    job: JobId,
    frozen: &Frozen,
    state: &Job,
) -> Result<bool, StoreError> {
    let status = &state.status;
    Ok(plan_older(conn, job, &frozen.table, status, false)?
        && plan_passes_by(conn, job, frozen, status, false)?.is_none())
}

/// 眼前這份計畫交了才勾〔計畫審過就直接做〕：這個勾過不了這份，退回重寫的才會自己過。
/// `at` 是現在在第幾格：還沒走過交計畫的格子時，之後會再交一份，不算。
fn agreed_after_plan(
    conn: &Connection,
    job: JobId,
    table: &Table,
    at: Option<usize>,
) -> Result<bool, StoreError> {
    let steps = gives(table, "plan");
    let past = (at.zip(steps.iter().max())).is_some_and(|(at, plan)| at > *plan);
    if !past {
        return Ok(false);
    }
    let plan = last_passed(conn, job, &steps)?;
    Ok(matches!((plan_granted(conn, job)?, plan), (Some(g), Some(p)) if p < g))
}

/// 勾著 plan，而且勾了之後交 `plan` 的格子過了、之後交 `review` 的格子也過了（G < P < R，見檔頭）。
fn plan_reviewed(tx: &Connection, job: JobId, table: &Table) -> Result<bool, StoreError> {
    let Some(g) = plan_granted(tx, job)? else {
        return Ok(false);
    };
    let plan = last_passed(tx, job, &gives(table, "plan"))?;
    Ok(plan.is_some_and(|p| g < p) && plan_after_review(tx, job, table)?)
}

/// 勾著 plan 時，最後一次勾上是歷史裡第幾筆；沒勾著是 `None`。
fn plan_granted(conn: &Connection, job: JobId) -> Result<Option<i64>, StoreError> {
    if !given(conn, job, GrantWhat::Plan)? {
        return Ok(None);
    }
    Ok(conn.query_row(
        "SELECT max(seq) FROM history WHERE job_id = ?1 \
         AND json_extract(note, '$.kind') = 'granted' AND json_extract(note, '$.what') = 'plan' \
         AND json_extract(note, '$.on') = 1",
        [job],
        |r| r.get(0),
    )?)
}

/// 最後一次審過晚於最後一次交計畫（P < R）；兩邊有一邊沒有過都不算。
fn plan_after_review(tx: &Connection, job: JobId, table: &Table) -> Result<bool, StoreError> {
    let plan = last_passed(tx, job, &gives(table, "plan"))?;
    let review = last_passed(tx, job, &gives(table, "review"))?;
    Ok(matches!((plan, review), (Some(p), Some(r)) if p < r))
}

/// 交 `kind` 那種文字的格子。
fn gives(table: &Table, kind: &str) -> Vec<usize> {
    steps_where(
        table,
        |b| matches!(b, Body::Ai { gives, .. } if gives.iter().any(|k| k == kind)),
    )
}

fn steps_where(table: &Table, is: impl Fn(&Body) -> bool) -> Vec<usize> {
    (table.steps.iter().enumerate())
        .filter(|(_, s)| is(&s.body))
        .map(|(i, _)| i)
        .collect()
}

/// 這幾格最後一次過，是歷史裡第幾筆；一次都沒過過是 `None`。哪一格照執行編號去 `runs` 查（見檔頭）。
fn last_passed(conn: &Connection, job: JobId, steps: &[usize]) -> Result<Option<i64>, StoreError> {
    let last = last_note(conn, job, "passed", steps)?;
    Ok(last.map(|(seq, _)| seq))
}

/// 這幾格最後一筆 `kind` 的歷史：（第幾筆, 裡面的 `version`）。
fn last_note(
    conn: &Connection,
    job: JobId,
    kind: &str,
    steps: &[usize],
) -> Result<Option<(i64, Option<i64>)>, StoreError> {
    let mut stmt = conn.prepare(
        "SELECT r.step, h.seq, json_extract(h.note, '$.version') FROM history h \
         JOIN runs r ON r.job_id = h.job_id AND r.run = json_extract(h.note, '$.run') \
         WHERE h.job_id = ?1 AND json_extract(h.note, '$.kind') = ?2 ORDER BY h.seq",
    )?;
    let rows = stmt
        .query_map(params![job, kind], |r| {
            Ok((r.get::<_, i64>(0)?, (r.get(1)?, r.get(2)?)))
        })?
        .collect::<Result<Vec<_>, _>>()?;
    let ours = |s: i64| usize::try_from(s).is_ok_and(|s| steps.contains(&s));
    Ok(rows.into_iter().rev().find(|(s, _)| ours(*s)).map(|r| r.1))
}

/// 做到好開著沒。
pub(in crate::store) fn through_on(conn: &Connection, job: JobId) -> Result<bool, StoreError> {
    given(conn, job, GrantWhat::Through)
}

/// 〔檢查過了就自己合〕勾著（不看勾的是哪一版）。
fn merge_on(conn: &Connection, job: JobId) -> Result<bool, StoreError> {
    given(conn, job, GrantWhat::Merge)
}

fn given(conn: &Connection, job: JobId, what: GrantWhat) -> Result<bool, StoreError> {
    let sql = "SELECT given FROM grants WHERE job_id = ?1 AND what = ?2";
    let on = conn.query_row(sql, params![job, what.as_str()], |r| r.get(0));
    Ok(on.optional()? == Some(true))
}

/// 做到好開著，停在合併那關時照樣停下等你的原因。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ThroughStop {
    /// 他說過、還沒談定的事（`store/sorted.rs`）：一行一件。
    StillTalking(String),
    /// PR 上的不是控制程式自己最後做出來的那一版（分支被倒回更早推的），或還沒確認過。
    NotLatest,
    /// 最後一次改完之後沒有再審過。開著〔做到好〕時程式會自己退回（`return_by_through`），還停著是因為 `AutoBlocked`。
    NotReviewed(Option<AutoBlocked>),
    /// 審完之後「怎樣算做完」又改了。自己退回同 `NotReviewed`。
    CriteriaChanged(Option<AutoBlocked>),
    /// 舊的步驟表，判不了有沒有改到檢查設定。
    OldTable,
    /// 改到自動檢查的設定或登記的檢查腳本；是哪個檔，只知道有改到時是空的。
    Guarded(String),
    /// 有一輪審程式沒說「不用先給使用者看」：那一輪的原話，沒答是空的。
    LookFirst(String),
    /// 改到畫面，開工前卻說不用畫示意圖：使用者答應時卡上沒說要動版面，到這裡一眼都沒看過。
    UiNotSeen,
    /// PR 裡有不是控制程式推的提交，而且有一個還沒審過（`OtherCommit::seen`）；讀不懂也算。
    Others,
    /// 改到專案指定要使用者本人按〔合併〕的檔，而且本人按過的那一下蓋不到這一版。檔名在卡片「指定的檔」那一列。
    OnlyYou,
    /// 剛談定，程式可能還沒照著改（`sorted::just_settled`）：一行一件。
    JustSettled(String),
    /// 使用者在〔對話〕說的話還沒有 AI 讀到（審查的格子不收，見 `foreman_core::said::reviews`）。自己退回同 `NotReviewed`。
    WordsWaiting(Option<AutoBlocked>),
    /// AI 讀過、卻沒有人分過談定了沒的話（`sorted::unsorted_read`）。
    Unsorted,
}

impl ThroughStop {
    /// 給畫面的代號（格式說明「`through`」）與接在後面的原文。種類逐一寫：多一種時這裡編不過，要先想好畫面寫什麼。
    pub fn code(&self) -> (&'static str, Option<&String>) {
        match self {
            ThroughStop::StillTalking(gists) => ("still_talking", Some(gists)),
            ThroughStop::NotLatest => ("not_latest", None),
            ThroughStop::NotReviewed(_) => ("not_reviewed", None),
            ThroughStop::CriteriaChanged(_) => ("criteria_changed", None),
            ThroughStop::OldTable => ("old_table", None),
            ThroughStop::Guarded(file) => ("guarded", Some(file)),
            ThroughStop::LookFirst(said) => ("look_first", Some(said)),
            ThroughStop::UiNotSeen => ("ui_not_seen", None),
            ThroughStop::Others => ("others", None),
            ThroughStop::OnlyYou => ("only_you", None),
            ThroughStop::JustSettled(gists) => ("just_settled", Some(gists)),
            ThroughStop::WordsWaiting(_) => ("words_waiting", None),
            ThroughStop::Unsorted => ("unsorted", None),
        }
    }

    /// 程式會自己退回的那三種，卻沒有退、停在這裡的原因（格式說明「`through`」的 `blocked`）；其他種與沒擋的是 `None`。
    pub fn blocked(&self) -> Option<AutoBlocked> {
        match self {
            ThroughStop::NotReviewed(b)
            | ThroughStop::CriteriaChanged(b)
            | ThroughStop::WordsWaiting(b) => *b,
            _ => None,
        }
    }

    /// 程式會自己退回的那三種是哪一種、擋下了沒；其他種是 `None`。
    fn auto(&self) -> Option<(AutoWhy, Option<AutoBlocked>)> {
        match self {
            ThroughStop::NotReviewed(b) => Some((AutoWhy::NotReviewed, *b)),
            ThroughStop::CriteriaChanged(b) => Some((AutoWhy::CriteriaChanged, *b)),
            ThroughStop::WordsWaiting(b) => Some((AutoWhy::WordsWaiting, *b)),
            _ => None,
        }
    }
}

/// 開著〔做到好〕停在合併、本來程式會自己退回，卻照舊停下的原因（防繞圈，`auto_blocked`）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AutoBlocked {
    /// 同一版（補的話那種：同一句話）為同一個原因已經從合併關卡自動退回過一次。
    SameRound,
    /// 這件已經從合併關卡自動退回 `MOST_AUTO` 次。
    TooMany,
}

impl AutoBlocked {
    /// 給畫面的代號（格式說明「`through`」的 `blocked`）。
    pub fn code(self) -> &'static str {
        match self {
            AutoBlocked::SameRound => "same_round",
            AutoBlocked::TooMany => "too_many",
        }
    }
}

/// 每件最多從合併關卡自動退回幾次；到了第 `MOST_AUTO + 1` 次停下等你，免得 AI 每次改出新版本、一直繞。
/// 為什麼是 3：三種原因各退一次就夠走完（補一句話、照新條件補、重審各一輪）；再多多半是 AI 一直改不到位，繞下去只燒額度。
/// 什麼時候放寬：工作紀錄裡常見退滿 3 次後你按〔退回去修〕、第 4 輪就過，才調大。
/// 改這個數要一起改寫死「3 次」的地方：README「程式自己退回的三種」那段、`web/format/README.md` 的 `too_many`、`web/js/text.js` 的 `THROUGH_BLOCKED.too_many`。
pub const MOST_AUTO: usize = 3;

/// PR 可合、十三種停下一種都沒中。
fn through_may_merge(
    tx: &Transaction,
    job: JobId,
    table: &Table,
    state: &Job,
) -> Result<bool, StoreError> {
    Ok(mergeable(tx, job)?.is_some() && through_stop(tx, job, table, state)?.is_none())
}

/// 可合的 PR：不是控制程式推的提交（`prs.others` 原文）、是不是最新那一版（`prs.latest`）；沒有 PR、不是可合是 `None`。
fn mergeable(conn: &Connection, job: JobId) -> Result<Option<(String, bool)>, StoreError> {
    let sql = "SELECT others, latest FROM prs WHERE job_id = ?1 AND state = 'mergeable'";
    Ok(conn
        .query_row(sql, [job], |r| Ok((r.get(0)?, r.get(1)?)))
        .optional()?)
}

/// 會改程式的格子：改的檔算進這件的，或交 PR 說明的（有的表只寫其中一個）。
pub(in crate::store) fn changes_code(table: &Table) -> Vec<usize> {
    steps_where(
        table,
        |b| matches!(b, Body::Ai { gives, keeps_changes, .. } if *keeps_changes || gives.iter().any(|k| k == "pr")),
    )
}

/// 審程式的格子：第一個會改程式的格子後面交審查的；前面的是審計畫（`reviews_plan`）。
pub(in crate::store) fn reviews_code(table: &Table) -> Vec<usize> {
    reviews(table).1
}

/// 第 `step` 格是審計畫的。
pub fn is_plan_review(table: &Table, step: usize) -> bool {
    reviews_plan(table).contains(&step)
}

/// 審計畫的格子。
pub(super) fn reviews_plan(table: &Table) -> Vec<usize> {
    reviews(table).0
}

/// 交審查的格子照第一個會改程式的格子分成（前面的, 後面的）。
fn reviews(table: &Table) -> (Vec<usize>, Vec<usize>) {
    let first = changes_code(table).first().copied().unwrap_or(usize::MAX);
    let all = gives(table, "review").into_iter().filter(|s| *s != first);
    all.partition(|s| *s < first)
}

/// 審程式審到哪了。〔做到好〕（`through_stop`）與合併卡「審程式」那列（`store/facts.rs`）都問 `code_reviewed`，不各寫一套比法。
pub(in crate::store) struct CodeReview {
    pub reviews: Vec<usize>,
    /// 最後一次改完之後審過、而且過了：〔做到好〕只認這個。
    pub fresh: bool,
    /// 交回過或不過幾次。
    pub times: u32,
    /// 最後那次交回的是不是過。
    pub last: Option<bool>,
    /// 最後一次改晚於最後一次交回（過不過都算）；一次都沒交回過是假的。
    pub stale: bool,
}

pub(in crate::store) fn code_reviewed(
    conn: &Connection,
    job: JobId,
    table: &Table,
) -> Result<CodeReview, StoreError> {
    let changes = changes_code(table);
    let reviews = reviews_code(table);
    let changed = last_passed(conn, job, &changes)?;
    let reviewed = last_passed(conn, job, &reviews)?;
    // 使用者在編輯器改完交還，等於又改過一次：交還那筆歷史（第幾筆）與當時最大的執行編號，都要早於審的那次才算新。
    let handed_seq: Option<i64> = conn.query_row(
        "SELECT max(seq) FROM history WHERE job_id = ?1 AND json_extract(note, '$.kind') = 'handed_back'",
        [job],
        |r| r.get(0),
    )?;
    let handed_run = (super::loan::all(conn, job)?.iter().rev())
        .find(|l| l.how == Some(super::loan::LoanEnd::HandedBack))
        .and_then(|l| l.handed_run)
        .and_then(|h| i64::try_from(h).ok());
    let fresh = matches!((changed, reviewed), (Some(c), Some(r)) if c < r)
        && reviewed.is_some_and(|r| handed_seq.is_none_or(|h| h < r));
    // 不過的那次在歷史裡是退回或停下，不帶執行編號，所以從 `runs` 數；同一件的執行編號只會變大，比編號就是比先後。
    let mut stmt = conn.prepare(
        "SELECT step, run, result = 'passed' FROM runs \
         WHERE job_id = ?1 AND result IN ('passed', 'failed') ORDER BY run",
    )?;
    let runs = stmt
        .query_map([job], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))?
        .collect::<Result<Vec<(i64, i64, bool)>, _>>()?;
    let of = |steps: &[usize], s: i64| usize::try_from(s).is_ok_and(|s| steps.contains(&s));
    let returned: Vec<_> = runs.iter().filter(|(s, ..)| of(&reviews, *s)).collect();
    let changed = (runs.iter().rev()).find(|(s, _, passed)| *passed && of(&changes, *s));
    let last = returned.last();
    Ok(CodeReview {
        fresh,
        times: u32::try_from(returned.len()).unwrap_or(u32::MAX),
        last: last.map(|(_, _, passed)| *passed),
        stale: last.is_some_and(|r| {
            changed.is_some_and(|c| c.1 > r.1) || handed_run.is_some_and(|h| h >= r.1)
        }),
        reviews,
    })
}

/// 做到好照樣停下的十三種，依序看，第一個中的就是原因；認不出來、沒交、讀不懂都算中。
/// PR 不是可合（還在檢查、被合掉、被關掉）時不回原因，但也不會過（`through_may_merge`）。
/// 畫面寫「停在合併是因為什麼」讀的也是這一支。拿掉還在談、剛談定這兩種，`tests/store_still_talking.rs` 會紅；沒有人分過的是 `tests/store_unsorted.rs`；其他十種是 `tests/store_through.rs`。
/// 開著〔做到好〕、第一個中的是程式會自己退回的三種之一，而後面還有別的原因時，回那個別的原因：
/// 真正擋住自動退回、要你處理的是它，只寫「沒再審」你會以為等一下就自己好。
pub fn through_stop(
    conn: &Connection,
    job: JobId,
    table: &Table,
    state: &Job,
) -> Result<Option<ThroughStop>, StoreError> {
    let first = stop_as(conn, job, table, state, false)?;
    if first.as_ref().is_some_and(|s| s.auto().is_some())
        && through_on(conn, job)?
        && let Some(other) = stop_as(conn, job, table, state, true)?
    {
        return Ok(Some(other));
    }
    Ok(first)
}

/// `through_stop` 的本體。`auto` 是真時，程式會自己退回的三種（沒再審、改了完成條件、補的話沒讀到）跳過不回，
/// 其他照原順序：`return_by_through` 問它「除了那三種還有沒有別的原因要停」。
/// 那三種在 `auto` 是假時帶 `auto_blocked`：開著〔做到好〕才算（沒開的不會自己退回，不帶）。
fn stop_as(
    conn: &Connection,
    job: JobId,
    table: &Table,
    state: &Job,
    auto: bool,
) -> Result<Option<ThroughStop>, StoreError> {
    let Some((others, latest)) = mergeable(conn, job)? else {
        return Ok(None);
    };
    let gists = |list: &[Entry]| {
        let all: Vec<&str> = list.iter().map(|e| e.gist.as_str()).collect();
        all.join("\n")
    };
    // 排最前面：這一種按〔合併〕也不收，先講別的他會白按一次。
    if let Some(left) = still_talking(conn, job)? {
        return Ok(Some(ThroughStop::StillTalking(gists(&left.list))));
    }
    // 沒有別人的提交，或每個都收進來審過了。
    let clean =
        serde_json::from_str::<Vec<OtherCommit>>(&others).is_ok_and(|l| l.iter().all(|c| c.seen));
    // 排在別的原因前面：先講別的，你會照那句去看，按下去合到的卻是舊版。有沒審過的別人的提交時走到最後回 `Others`。
    if clean && !latest {
        return Ok(Some(ThroughStop::NotLatest));
    }
    let blocked = |why: AutoWhy| -> Result<Option<AutoBlocked>, StoreError> {
        Ok(match through_on(conn, job)? {
            true => auto_blocked(conn, job, why)?,
            false => None,
        })
    };
    let CodeReview { reviews, fresh, .. } = code_reviewed(conn, job, table)?;
    if !fresh && !auto {
        return Ok(Some(ThroughStop::NotReviewed(blocked(
            AutoWhy::NotReviewed,
        )?)));
    }
    // 沒逐條判過的表不比。
    let locked = state.criteria.locked.as_ref().map(|l| i64::from(l.version));
    if !auto
        && let Some((_, judged)) = last_note(conn, job, "judged", &reviews)?
        && judged != locked
    {
        let b = blocked(AutoWhy::CriteriaChanged)?;
        return Ok(Some(ThroughStop::CriteriaChanged(b)));
    }
    // 用新題目審過的，改到哪個檔不停，放鬆了才停（審的人答的那句，`look_first`）；其他照舊看兩份清單。
    let by_lists = !through_on(conn, job)? || !asked_loosened(conn, job)?;
    match (state.facts.get(GUARDED), state.facts.get(OUTSIDE)) {
        (None, None) => return Ok(Some(ThroughStop::OldTable)),
        (Some(Value::Str(file)), _) if file.is_empty() || !by_lists => {}
        (Some(Value::Str(file)), _) => return Ok(Some(ThroughStop::Guarded(file.clone()))),
        (None, Some(Value::Bool(false))) => {}
        _ => return Ok(Some(ThroughStop::Guarded(String::new()))),
    }
    if let Some(said) = look_first(conn, job, &reviews, !by_lists)? {
        return Ok(Some(ThroughStop::LookFirst(said)));
    }
    if ui_not_seen(conn, job, state)? {
        return Ok(Some(ThroughStop::UiNotSeen));
    }
    if !clean {
        return Ok(Some(ThroughStop::Others));
    }
    // 排在別的原因後面：別的卡上沒有別處寫，這個有「指定的檔」那一列。
    if by_lists && waits_for_your_press(conn, job)? {
        return Ok(Some(ThroughStop::OnlyYou));
    }
    let settled = just_settled(conn, job)?;
    if !settled.is_empty() {
        return Ok(Some(ThroughStop::JustSettled(gists(&settled))));
    }
    // 排最後：排前面的話，一句「謝謝」會蓋掉審的人說的「先給你看」。
    if !auto && !chat::unsent(conn, job)?.is_empty() {
        let b = blocked(AutoWhy::WordsWaiting)?;
        return Ok(Some(ThroughStop::WordsWaiting(b)));
    }
    let unsorted = !unsorted_read(conn, job)?.is_empty();
    Ok(unsorted.then_some(ThroughStop::Unsorted))
}

/// 這件審程式的題目問的是「有沒有把檢查或權限放鬆」，而且最後一次審過是用它審的：至少一格審程式、每一格凍結的題目都有
/// `LOOSENED`、最後一次審程式過晚於最後一次換步驟表（同 `reviewed_as_is` 的比法）。凍結的是現在這一版表的題目，換版時不重審，
/// 只看題目的話，舊題目審的「不用」會被當成答過新題。讀不出凍結內容、讀不出這件當成沒問過（照舊看清單，多停一次）。
/// 真的時開著〔做到好〕的不再看兩份清單（`through_stop`），合併那格也照它認〔做到好〕那一版（`through_head`）。
pub(in crate::store) fn asked_loosened(conn: &Connection, job: JobId) -> Result<bool, StoreError> {
    let fingerprint: Option<String> = conn
        .query_row("SELECT fingerprint FROM jobs WHERE id = ?1", [job], |r| {
            r.get(0)
        })
        .optional()?;
    let Some(Ok(frozen)) = fingerprint.map(|f| frozen(conn, &f)) else {
        return Ok(false);
    };
    let reviews = reviews_code(&frozen.table);
    if reviews.is_empty() || !reviews.iter().all(|s| look::asked(&frozen, *s, LOOSENED)) {
        return Ok(false);
    }
    let reviewed = last_passed(conn, job, &reviews)?;
    let switched: Option<i64> = conn.query_row(
        "SELECT max(seq) FROM history WHERE job_id = ?1 AND json_extract(note, '$.kind') = 'table_switched'",
        [job],
        |r| r.get(0),
    )?;
    Ok(reviewed.is_some_and(|r| switched.is_none_or(|s| s < r)))
}

/// 程式照 `why` 自己退回，這次該不該擋下（防繞圈）：只算從合併關卡退出去的（`from = gate`）；正在合時改完成條件退到等檢查那一筆不算，
/// 不然回到合併關卡時會被它擋下、不再退回寫程式那格。`return_by_through` 與畫面（`through_stop` 帶的）都問這一支。
/// - 同一版為同一個原因退過一次：`SameRound`。補的話那種改比最後一句的編號（`Note::AutoReturned` 的 `said`）：中間又說了新的一句算新的一次。
/// - 已經退過 `MOST_AUTO` 次：`TooMany`。
pub(in crate::store) fn auto_blocked(
    conn: &Connection,
    job: JobId,
    why: AutoWhy,
) -> Result<Option<AutoBlocked>, StoreError> {
    let (head, said) = auto_key(conn, job, why)?;
    let mut stmt = conn.prepare(
        "SELECT note FROM history WHERE job_id = ?1 AND kind = 'auto_returned' ORDER BY seq",
    )?;
    let notes = stmt
        .query_map([job], |r| r.get::<_, String>(0))?
        .collect::<Result<Vec<_>, _>>()?;
    let mut times = 0;
    for text in notes {
        // 讀不懂的也算退過一次：寧可多停。
        let Ok(Note::AutoReturned {
            why: was,
            head: h,
            said: s,
            from,
            ..
        }) = serde_json::from_str::<Note>(&text)
        else {
            times += 1;
            continue;
        };
        if from != AutoFrom::Gate {
            continue;
        }
        times += 1;
        let same = match why {
            AutoWhy::WordsWaiting => s == said,
            AutoWhy::CriteriaChanged | AutoWhy::NotReviewed => Some(h) == head,
        };
        if was == why && same {
            return Ok(Some(AutoBlocked::SameRound));
        }
    }
    Ok((times >= MOST_AUTO).then_some(AutoBlocked::TooMany))
}

/// 自己退回時記下的（PR 現在那一版, 補的話那種：還沒讀到的最後一句的編號）。
fn auto_key(
    conn: &Connection,
    job: JobId,
    why: AutoWhy,
) -> Result<(Option<String>, Option<i64>), StoreError> {
    let head = conn
        .query_row("SELECT head FROM prs WHERE job_id = ?1", [job], |r| {
            r.get(0)
        })
        .optional()?;
    let said = match why {
        AutoWhy::WordsWaiting => chat::unsent(conn, job)?.last().map(|l| l.id),
        AutoWhy::CriteriaChanged | AutoWhy::NotReviewed => None,
    };
    Ok((head, said))
}

/// 開著〔做到好〕停在合併關卡，停下的原因只剩程式會自己退回的三種之一（`ThroughStop::auto`）、沒被 `auto_blocked` 擋下：
/// 同一筆交易退回那一關的 `reject_to`（寫程式那格），〔做到好〕與〔檢查過了就自己合〕都不關（不叫 `sent_back`），退回次數接著算。
/// 判斷與寫入在這一個函式（見檔頭）。叫的地方：`pass_by_grant` 過不了之後、〔對話〕送一句那筆（`writer.rs` 的 `mark`）。
/// 回寫完的樣子；沒退回 `None`（什麼都沒寫）。拿掉判斷 `tests/store_through.rs` 自動退回那幾列會紅。
pub(in crate::store) fn return_by_through(
    tx: &Transaction,
    now: Millis,
    job: JobId,
) -> Result<Option<Applied>, StoreError> {
    let row = load(tx, job)?;
    if super::loan::lent(tx, job)? || !through_on(tx, job)? {
        return Ok(None);
    }
    let state = match parse_state(&row) {
        Ok(s) => s,
        Err(e) => return soft(e),
    };
    let Status::WaitingYou {
        step,
        run,
        why: Why::Gate,
    } = state.status
    else {
        return Ok(None);
    };
    let frozen = match frozen(tx, &row.fingerprint) {
        Ok(f) => f,
        Err(e) => return soft(e),
    };
    let table = &frozen.table;
    if gate_ask(ask_at(table, step)) != GateAsk::Kind(GateKind::Merge)
        || replaces_locked(table, &state, step)
        || mergeable(tx, job)?.is_none()
        || stop_as(tx, job, table, &state, true)?.is_some()
    {
        return Ok(None);
    }
    let Some((why, None)) = stop_as(tx, job, table, &state, false)?.and_then(|s| s.auto()) else {
        return Ok(None);
    };
    let (Some(head), said) = auto_key(tx, job, why)? else {
        return Ok(None);
    };
    let event = Event::AutoReturn {
        run,
        why,
        head,
        said,
    };
    match walk(tx, &row, &event) {
        Ok(w) => checked(tx, now, job, Actor::Program, &row, Ok(change_of(&row, w))).map(Some),
        Err(e) => soft(e),
    }
}

/// 〔做到好〕過合併那關時的那一版（`grants` 裡 through 的 `head`），開著、而且用問「有沒有放鬆」的題目審過才回（`asked_loosened`）。
/// 派工單的 `through` 讀這支：舊題目的工作過了合併那關之後才登記清單的，合併那格照舊停。按〔停〕會清掉 `head`。
pub(in crate::store) fn through_head(
    conn: &Connection,
    job: JobId,
) -> Result<Option<String>, StoreError> {
    let head: Option<Option<String>> = conn
        .query_row(
            "SELECT head FROM grants WHERE job_id = ?1 AND what = 'through' AND given = 1",
            [job],
            |r| r.get(0),
        )
        .optional()?;
    match head.flatten() {
        Some(h) if asked_loosened(conn, job)? => Ok(Some(h)),
        _ => Ok(None),
    }
}

/// PR 現在那一版改到專案指定的檔，要停下等使用者本人按〔合併〕（`prs.only_you`，等檢查那格判綠時算的）。
/// 存的只有其他把關檔、沒有指定的檔時不停（`OnlyYou::watched` 只給合併後列出來）。
/// 本人按過、蓋得到這一版就不用再停；按的就是這一版時，存的可能是按之前算的，所以直接比。跟現在的 `pressed_head` 再比一次：算完之後還可能按〔停〕或退回。讀不懂當成要停。
/// 這裡停是為了早一步講清楚；真的不准合是合併那格自己再算一次（`github/merge.rs` 檔頭第 5 點）。
pub(in crate::store) fn waits_for_your_press(
    conn: &Connection,
    job: JobId,
) -> Result<bool, StoreError> {
    let sql = "SELECT head, only_you FROM prs WHERE job_id = ?1 AND only_you IS NOT NULL";
    let row: Option<(String, String)> = conn
        .query_row(sql, [job], |r| Ok((r.get(0)?, r.get(1)?)))
        .optional()?;
    let Some((head, text)) = row else {
        return Ok(false);
    };
    let Ok(kept) = serde_json::from_str::<OnlyYou>(&text) else {
        return Ok(true);
    };
    // 只改到檢查腳本、`.github/` 這類把關檔、沒有指定的檔：記著是為了合併後列出來，不停。
    if kept.files.is_empty() {
        return Ok(false);
    }
    let Some(pressed) = pressed_head(conn, job)? else {
        return Ok(true);
    };
    Ok(pressed != head && kept.pressed != Some(pressed))
}

/// `Reader::pressed_head` 的查法；`waits_for_your_press` 在寫入的交易裡也要問，兩邊同一句。
pub(in crate::store) fn pressed_head(
    conn: &Connection,
    job: JobId,
) -> Result<Option<String>, StoreError> {
    let head = conn
        .query_row(
            "SELECT approved_head FROM prs WHERE job_id = ?1 AND NOT EXISTS (
               SELECT 1 FROM history h WHERE h.job_id = prs.job_id AND h.kind IN ('rejected', 'redone')
                 AND h.actor <> 'program' AND h.at >= prs.approved_at)",
            [job],
            |r| r.get(0),
        )
        .optional()?;
    Ok(head.flatten())
}

/// 改到畫面（收回改動那格算的 `ui_changed`），而且這件從頭到尾沒畫過示意圖。畫過的照使用者 12-18 的決定自己合。
/// 沒有 `ui_changed` 的表（加拍圖那格之前開的工作）不看。
fn ui_not_seen(conn: &Connection, job: JobId, state: &Job) -> Result<bool, StoreError> {
    if state.facts.get(UI_CHANGED) != Some(&Value::Bool(true)) {
        return Ok(false);
    }
    let sql = "SELECT NOT EXISTS (SELECT 1 FROM mockups WHERE job_id = ?1 AND kind = 'mockup')";
    Ok(conn.query_row(sql, [job], |r| r.get(0))?)
}

/// 審程式那幾格交回過或不過的每一輪都要答「不用」；第一輪沒這樣答的回它的原話（沒答是空的；`不用：` 開頭的拿掉這三個字，
/// 卡上才不會寫「說要先給你看——不用：…」）。`with_tail` 時「不用：動到…」也算不用（`said::look_no`）：只有用新題目審過、
/// 開著〔做到好〕的才給真（`through_stop` 的 `by_lists`），解完衝突照先前同意過關的、舊題目的，看到它照停。
/// 使用者按過〔合併〕的只看之後那幾輪：之前的他看過了。比時間不比歷史筆數：換版會重編 `runs.step`、
/// 不改歷史裡的格子序號。同一毫秒算之後，寧可多停。換版拿掉或改名的格子（`GONE_STEP` 以後）認不出是不是審程式，
/// 答過這句的才算：不然改個格名，之前說的「要」就不見了。
fn look_first(
    conn: &Connection,
    job: JobId,
    reviews: &[usize],
    with_tail: bool,
) -> Result<Option<String>, StoreError> {
    let mut stmt = conn.prepare(
        "SELECT r.step, l.value FROM runs r \
         LEFT JOIN lines l ON l.job_id = r.job_id AND l.run = r.run AND l.name = ?2 \
         WHERE r.job_id = ?1 AND r.result IN ('passed', 'failed') \
         AND r.ended_at >= coalesce((SELECT approved_at FROM prs WHERE job_id = ?1), r.ended_at) \
         ORDER BY r.run",
    )?;
    let rows = stmt
        .query_map(params![job, LOOK_FIRST], |r| Ok((r.get(0)?, r.get(1)?)))?
        .collect::<Result<Vec<(i64, Option<String>)>, _>>()?;
    let ours = |s: i64| usize::try_from(s).is_ok_and(|s| reviews.contains(&s));
    let gone = |s: i64| usize::try_from(s).is_ok_and(|s| s >= GONE_STEP);
    for (_, value) in (rows.into_iter()).filter(|(s, v)| ours(*s) || (gone(*s) && v.is_some())) {
        // 存的是 JSON 字串；不是字串的照原文當成沒答「不用」。
        let value = value.unwrap_or_default();
        let said = serde_json::from_str::<String>(&value).unwrap_or(value);
        if !look_no(&said, with_tail) {
            let shown = look_tail(&said).unwrap_or(said.trim());
            return Ok(Some(shown.to_string()));
        }
    }
    Ok(None)
}

/// 勾著 merge、PR 可合、PR 現在那一版就是勾的那一版（不認程式自己併主分支那版，見檔頭），
/// 沒改到要本人按的檔（同 `ThroughStop::OnlyYou`：先答應過的不代替那一下），
/// 沒有還沒談定的事，而且使用者在〔對話〕說的話都有 AI 讀到、也有人分過（同 `ThroughStop::WordsWaiting`、`Unsorted`）。
/// 剛談定的不必問：曾經是還在談的那一條每次改都收回這個勾（`withdraw`），還勾著的是最後一次改之後才勾的。
fn merge_agreed(tx: &Transaction, job: JobId) -> Result<bool, StoreError> {
    let grant: Option<(bool, Option<String>)> = tx
        .query_row(
            "SELECT given, head FROM grants WHERE job_id = ?1 AND what = 'merge'",
            [job],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .optional()?;
    let pr: Option<(String, String)> = tx
        .query_row(
            "SELECT head, state FROM prs WHERE job_id = ?1",
            [job],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .optional()?;
    let (Some((true, head)), Some((pr_head, state))) = (grant, pr) else {
        return Ok(false);
    };
    Ok(state == "mergeable"
        && grant_head_current(head.as_deref(), Some(&pr_head))
        && !waits_for_your_press(tx, job)?
        && still_talking(tx, job)?.is_none()
        && chat::unsent(tx, job)?.is_empty()
        && unsorted_read(tx, job)?.is_empty())
}
