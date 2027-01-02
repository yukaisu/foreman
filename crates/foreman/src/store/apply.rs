//! 一件事發生時的寫入：讀出工作、照凍結的步驟表算、連走到要等外面、比對版本號、一次寫進去。
//! 改去處、按〔開始〕、放棄、併進（`move_job`）也在這裡，走同一個比版本號的 `write`。
//! 改標題、主線（`edit_job`）也走同一個 `write`；改成跟現在一樣的不收（`tests/store_edit.rs` 測試 3 守）。
//!
//! 只收 `writer.rs` 開好的連線，自己不開（`tests/store_single_writer.rs` 守）。
//!
//! 刻意這樣，改之前先讀：
//! - 比對版本號只有一處：`write` 裡 UPDATE 的條件。比對和它保護的寫入放同一個函式，
//!   拿掉條件 `tests/store_apply.rs` 的「人帶舊版本號、照表會收」那列會紅。
//! - 版本號對不上、照表也不收，兩種同時成立時回 `Stale`：重新整理後他才看得到真正該按什麼。
//! - 能往下走（`place::may_go`：本週、而且這次進本週後按過開始）時，連走在同一筆交易裡做完：
//!   程式在任何一刻被砍掉，工作不是「這件事發生前」就是「走到要等外面」，存下來的狀態不會是「該走下一格」。
//!   不能往下走時停在「該走下一格」，等按開始；會讓 AI 開始做的結果（重試這類）整個不收。
//!   兩處都在 `walk`，拿掉 `tests/store_place.rs` 測試 4 會紅。
//! - 外面送不了下一格、停下：下一格只由連走送，停下只由移出本週送（`tests/store_place.rs` 測試 1 守）。
//!   人送的開始也不收：人要開始只走〔開始〕或開工作時的「馬上開始」。程式（巡查）送的開始、
//!   「要等的被取消」只在等開始、能往下走、`start::gate` 說可以（被取消的件數也要一樣）時收；
//!   判斷跟寫入在同一個函式同一筆交易，時間用寫入執行緒的時鐘（`program_gate`）。
//!   拿掉這次驗證 `tests/store_start.rs` 的「程式直接送、條件不到」那支會紅。
//! - 按〔開始〕、開工作就要開始時還要等（要等的沒做完、時間沒到、有被取消的）：只記按過開始，狀態不動，
//!   由巡查等到了再送開始或停下。工人不見了只收程式送的（巡查確認工人停了才送；
//!   重派不叫停舊的，人按錯會讓兩個工人同時做同一格），`tests/store_runs.rs` 測試 9 守。
//! - 外面也送不了取消：取消只走放棄、併進（`Move::Drop`／`Move::MergeInto`），一定帶原因，
//!   原因、去處、狀態同一次寫入（`tests/store_drop.rs` 測試 4 守）。關卡退回、表沒寫退回哪一步而變取消的，
//!   去處一樣是放棄、原因留空（退回時打的那句在歷史裡）。
//! - 每次都讀回凍結的表、不快取（先量，慢了再另開線）。讀不回來的工作送什麼都拒絕、什麼都不寫，
//!   其他工作照常；「讀不出來、等你處理」由讀的那一邊現算，這裡不另存錯誤原文。
//!   放棄、併進例外：取消不用看表（`decide::cancel`），讀不回表的工作也放得掉；
//!   存的狀態讀不回來的放不掉（寫不出新狀態），回 `BadState`。
//! - 程式送的事（`Actor::Program`）不比版本號：版本號會因為跟那次回報無關的事變動，帶了會被誤擋；
//!   它靠事件裡的執行編號擋。把人按的事標成程式送進來擋不到，靠呼叫的那一邊。
//! - 去處、按過開始、狀態三樣不能對不上（例如 AI 在跑卻不在本週），資料檔的觸發器擋（003）；
//!   這裡寫錯會被拒絕成 `Db`，不會存進去。
//! - 每次執行那張表（`runs`）跟往下走同一筆交易：每個 `Note::Entered` 開一列
//!   （叫統籌工作的 AI 起來看的 `WakeStarted`、`WakeResumed` 也開一列，這時同一件同時開著兩列）；離開在跑或等子工作時
//!   收尾舊的那一列（`closing`）。凡是呼叫 `decide` 而且舊狀態可能是在跑、等子工作的地方都要算收尾：
//!   現在是 `walk` 與 `plan_move` 移出本週那處；連走的 `walk_on` 只從該走下一格走，不會收尾。
//!   收尾改到 0 列不算錯：升級補列之前就結束的舊工作、有人手改過資料檔都會這樣。
//! - 換版（`switch_table`、`switch_back`）也走同一個 `write`：多改凍結內容的指紋，「從何時開始等你」照原樣留
//!   （換回時寫回換之前的）。換法要過 `foreman_core::switch::plan` 才寫，檢查與寫入同一個函式同一筆交易，
//!   拿掉檢查 `tests/job_switch.rs` 的「不收時資料檔不變」會紅。
//! - 開著的子工作格（狀態的 `open`）：核准才往下，`walk` 裡另有兩個擋（不能往下走、底下還有沒結束的都不收）。
//! - 等子工作：`walk` 裡三個擋，跟寫入同一筆交易。(1) 這一批還有沒結束的子工作，不收「子工作都結束了」；
//!   (2) 這一批已經開出子工作，不收「沒做完」（按再試會照同一份清單再開一批，跟還在跑的舊批同時跑）；
//!   (3) 不能往下走（不在本週或沒按過開始）時不收「子工作都結束了」。所以不會兩批同時在跑。
//!   三個各有一支拿掉會紅的測試（`tests/store_place.rs`、`tests/engine_children.rs`）。
//! - 改完成條件（`Event::SetCriteria`）只收人送的（網頁、指令）：程式送的一律拒絕，檢查在 `apply` 這個函式、
//!   跟寫入同一筆交易。控制程式自己與 AI 交的結果都改不了條件；拿掉 `tests/job_criteria.rs` 程式送那列會紅。
//!   改條件不動狀態，所以不收尾在跑的那一次執行。
//! - 合併那關的核准一定要帶你看到的是 PR 哪一版（`unseen_merge`）：只有網頁〔合併〕帶，指令核准回 `MergeOnWeb`、
//!   什麼都不寫。檢查在 `apply_in`、跟寫入同一筆交易，指令自己寫或交給控制程式寫都經過；拿掉 `tests/merge_on_web.rs` 會紅。
//! - 看結論那關的核准，除了帶你看到的是哪一份，那一版還要記過給你看過（`conclusion.rs`）；拿掉 `tests/conclusion.rs` 會紅。
//! - 按了就會合進去的核准與重試，你說過、還沒有 AI 照做的話，與 AI 讀過、沒有人分過的話要先看過（`words_left`）：
//!   帶你看到的最後一句是哪一句，那句與更早的收掉，還有剩就不收。會不會合進去只問 `github::merges_next`，畫面列不列也問它。
//!   照勾過關（`grant.rs`）不經過這裡，它自己看 `unsent`。拿掉 `tests/store_words.rs` 會紅。

#[path = "attach.rs"]
mod attach;
#[path = "brief.rs"]
pub(super) mod brief;
#[path = "chore_home.rs"]
pub(super) mod chore_home;
#[path = "chores.rs"]
pub(super) mod chores;
#[path = "conclusion.rs"]
pub(super) mod conclusion;
#[path = "digest.rs"]
pub(super) mod digest;
#[path = "due.rs"]
pub(super) mod due;
#[path = "grant.rs"]
pub(super) mod grant;
#[path = "lane.rs"]
pub(super) mod lane;
#[path = "lead_add.rs"]
pub(super) mod lead_add;
#[path = "lead_waits.rs"]
pub(super) mod lead_waits;
#[path = "leftovers.rs"]
pub(super) mod leftovers;
#[path = "loan.rs"]
pub(super) mod loan;
#[path = "look.rs"]
pub(super) mod look;
#[path = "mainline.rs"]
pub(super) mod mainline;
#[path = "pace.rs"]
pub(super) mod pace;
#[path = "prevent.rs"]
pub(super) mod prevent;
#[path = "rearrange.rs"]
pub(super) mod rearrange;
#[path = "reopen.rs"]
pub(super) mod reopen;
#[path = "repick_later.rs"]
pub(super) mod repick_later;
#[path = "settle_wait.rs"]
pub(super) mod settle_wait;
#[path = "settled.rs"]
pub(super) mod settled;
#[path = "settled_pull.rs"]
pub(super) mod settled_pull;
#[path = "subproject.rs"]
pub(super) mod subproject;
#[path = "waits.rs"]
pub(super) mod waits;

use super::checkup;
use super::picks;
use super::said::{Goes, Said, SaidOption, checks_words_of};
use super::wake;
use super::writer::Parent;
use super::{
    ALERT_GUARD_CHANGED, ALERT_HELD_REFUSED, ALERT_PUT_BACK, Act, Actor, Answer, AnswerHow,
    Applied, BLANK, Brief, By, Changed, Check, CheckResult, Edit, EditAct, EffectId, FireAct,
    Grasp, HeldDone, HeldWrite, ITEM_OUTCOMES, JobId, KeepAct, Millis, Move, MoveAct, NewJob,
    Opening, PickAct, QuestionDone, QuestionWrite, RECHOOSE_MS, SWITCH_HOWS, StoreError, SwitchAct,
    SwitchBack, SwitchHow, UPGRADE_TABLE, UndoAct, UpgradeDone, UpgradeWrite, WaitOn, Words,
};
use crate::engine::program::github::{fix_from_merge, merges_next};
use foreman_core::card::WORK_TYPES;
use foreman_core::criteria::{Judged, Report};
use foreman_core::decide::{
    self, Decision, EditorPick, Effect, Event, Job, Note, Recover, Refusal, Status, Why,
};
use foreman_core::needs_you::{GateAsk, GateKind, OpenQuestion, ask_at, gate_ask, needs_you};
use foreman_core::place::{self, Place};
use foreman_core::said::{
    CI_FILES, CI_LOG, EXPLAIN, HANDOFF, LINE_NAMES, MOCKUP, OPINION, SHOTS, TAKE, TEXT_KINDS,
};
use foreman_core::snapshot::{self, Frozen, Snapshot};
use foreman_core::start::{self, Gate, Waited};
use foreman_core::switch::{self, How};
use foreman_core::table::{Table, Value};
use foreman_core::upgrade::{self, Ended, Looked, NoticeItem, NoticeOf, NoticeSkip, Verdict};
use rusqlite::{Connection, OptionalExtension, Transaction, TransactionBehavior, params};
use std::collections::{BTreeMap, BTreeSet};

/// 從資料檔讀出來、還沒照表算的一件工作。
pub(super) struct Loaded {
    pub(super) id: JobId,
    version: i64,
    pub(super) fingerprint: String,
    state: String,
    pub(super) place: Place,
    place_since: Millis,
    pub(super) started: bool,
    title: String,
    stream: Option<String>,
    waiting_since: Option<Millis>,
    /// 標了「計畫要使用者本人看」（`look.rs`）；`parse_state` 填進 `Job::plan_held`。
    held: bool,
}

/// 這次要寫進工作那一列的東西。`state` 是 `None` 表示狀態沒變（只改去處、只記按過開始），
/// 這時 `state` 與 `waiting_since` 原封不動。`dropped_reason`、`merged_into`、`title` 是 `None` 表示不改；
/// `stream` 外層 `None` 不改，`Some(None)` 是改成沒有主線。
struct Change {
    state: Option<Job>,
    place: Place,
    place_since: Millis,
    started: bool,
    dropped_reason: Option<String>,
    merged_into: Option<JobId>,
    title: Option<String>,
    stream: Option<Option<String>>,
    /// 目標、說明；`None` 是那樣不改。
    brief: Option<(Option<String>, Option<String>)>,
    notes: Vec<Note>,
    effects: Vec<Effect>,
    /// 這次要收尾的執行；多半是空的或一次，統籌工作正在看時被放棄、核准才有兩次。
    close: Vec<Close>,
    /// 換版時改成的凍結內容指紋；`None` 不改。
    fingerprint: Option<String>,
    work_type: Option<NewType>,
    /// 換版時「從何時開始等你」照給的寫；`None` 照狀態算（停下等你寫現在，其他清掉）。
    waiting_since: Option<Option<Millis>>,
    /// 懂多少、要懂到多深；`None` 不改。
    grasp: Option<Grasp>,
    /// 掛在誰底下。只有 `rearrange.rs`、`attach.rs` 會改。
    seat: Seat,
}

/// 工作類型怎麼寫。分兩種：換版帶來的只能補空的，不能蓋掉使用者講過的。
enum NewType {
    /// 換到的那一版寫的：還沒有類型才補上。
    Fill(String),
    /// 使用者改的。
    Set(String),
}

/// 四個 `parent_` 欄這次怎麼寫：不動、清空（拿出來）、寫成這一件底下（收進來）。
enum Seat {
    Keep,
    Out,
    Under(Parent),
}

/// 收尾一次執行要寫的東西。
pub(super) struct Close {
    run: u64,
    /// 跟 `runs.result` 的 CHECK 是兩份：`tests/store_runs.rs` 每一種都真的寫一次，少一個會紅。
    result: &'static str,
    reason: Option<String>,
    returned: Option<String>,
}

impl Close {
    /// 收尾哪一次執行、收成哪一種。
    pub(super) fn ended(&self) -> (u64, &'static str) {
        (self.run, self.result)
    }
}

/// 這次寫入要記的歷史、要做的事、要收尾的執行。`apply`、`move_job`、開工作三處都經 `record` 寫。
pub(super) struct Trail<'a> {
    pub(super) notes: &'a [Note],
    pub(super) effects: &'a [Effect],
    pub(super) close: &'a [Close],
}

/// 照順序：開交易 → 讀出這件工作 → 讀回凍結的表、decide、連走 → 比對版本號並寫入 → 提交。
/// 任何一步不過，交易整筆丟掉，什麼都沒寫。
pub(super) fn apply(conn: &mut Connection, now: Millis, act: &Act) -> Result<Applied, StoreError> {
    let tx = conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
    let applied = apply_in(&tx, now, act)?;
    tx.commit()?;
    Ok(applied)
}

/// `apply` 寫進外面開好的交易、不提交：改版工作的寫入把格子的結果跟它要記的東西放同一筆。
#[expect(
    clippy::too_many_lines,
    reason = "一筆寫入裡先擋、再算、再寫附帶的東西，同一筆交易裡的先後不能換"
)]
pub(super) fn apply_in(tx: &Transaction, now: Millis, act: &Act) -> Result<Applied, StoreError> {
    let mut row = load(tx, act.job)?;
    // 拿到編輯器改、還沒交還：人送的核准、退回、重試、送回、跳過、補資料都不收，不然 AI 會被派出去、兩邊同時改。
    // 改完成條件、留話照收。跟寫入同一筆交易；拿掉 tests/code_loan.rs「拿走期間不動」會紅。
    if act.actor != Actor::Program
        && matches!(
            act.event,
            Event::Approve { .. }
                | Event::Reject { .. }
                | Event::Retry { .. }
                | Event::SendBack { .. }
                | Event::SkipAfterMerge { .. }
                | Event::GiveFact { .. }
        )
    {
        loan::not_lent(tx, act.job)?;
    }
    // 人看到的那一份（計畫、示意圖、PR 那一版）跟現在的不一樣：他同意的不是現在這份，什麼都不寫。
    // 跟寫入同一筆交易比，中間那一瞬間 AI 交了新版也擋得到。拿掉 tests/store_press_check.rs「版本號一樣、指紋不同」會紅。
    if let Some(check) = &act.check
        && !seen_same(tx, act.job, check)?
    {
        return Err(StoreError::Stale {
            job: act.job,
            current: row.version,
            seen: act.actor.seen().unwrap_or(row.version),
        });
    }
    // 編輯器裡的 AI 只按得過改版那關。拿掉 tests/job_upgrade.rs「代核別的工作」會紅。
    let for_you = for_you_at_look(tx, &row, act)?;
    // 停在合併那格、你說過的話還沒有 AI 照做：〔送回去修〕當成在前面那道合併關卡退回，直接交給寫程式的 AI。
    // 以下看的都是換過的那件事與狀態。拿掉 tests/store_words.rs「送回去修」會紅。
    let event = match returned_at_gate(tx, &row, act)? {
        Some((state, event)) => {
            row.state = state;
            event
        }
        None => act.event.clone(),
    };
    // 審計畫的 AI 說要先給使用者看：算下一步之前就要當成標了，不然低風險會跳過核准計畫那一關。
    // 拿掉 tests/store_look.rs「風險低、答要」會紅。
    let looked = look::from_review(tx, &row, act)?;
    if let Some((state, ..)) = &looked {
        row.held = true;
        row.state.clone_from(state);
    }
    // 按〔方向對〕時照標籤替他勾〔計畫審過就直接做〕：走過方向那關就判不出來，要在算下一步之前。不收的整筆不寫。
    // 拿掉判斷 tests/store_look.rs `a_light_label_passes_the_plan_after_direction_ok_on_the_card` 會紅。
    let (ticked, tick_refused) = match grant::tick_by_label(tx, now, &row, act) {
        Ok(note) => (note, None),
        Err(e) => (None, Some(e)),
    };
    // 停在看結論那一關按〔收掉〕：收下後狀態就換了，要先問是哪一次執行交的結論（`conclusion::closing`）。
    let closing = conclusion::closing(tx, &row, act)?;
    // 合併那關：核准一定要帶你看到的是 PR 哪一版（只有網頁〔合併〕帶），不然走到合併那格會停住。
    // 拿掉這道 tests/merge_on_web.rs 會紅。
    let computed = if let Some(e) = tick_refused {
        Err(e)
    } else if let Some(pr) = unseen_merge(tx, &row, act)? {
        Err(StoreError::MergeOnWeb { job: act.job, pr })
    } else if unseen_ci(tx, &row, act)? {
        // 推上去前看一眼：沒帶看到的是哪一份就不收。拿掉 tests/small_fix_flow.rs「指令核准不收」會紅。
        Err(StoreError::CiOnWeb { job: act.job })
    } else if unseen_start(tx, &row, act)? {
        // 小修的〔開始〕同理：沒帶看到的是哪一份就不收。拿掉 tests/small_fix_flow.rs「指令按〔開始〕」會紅。
        // 替使用者按的另回代按不收：請他到網頁按也一樣，但原因要跟名單那一道講的同一句。
        Err(match act.actor {
            Actor::Spoken { .. } => StoreError::SpokenRefused {
                job: act.job,
                why: super::spoken::NOT_LISTED.to_string(),
            },
            _ => StoreError::StartOnWeb { job: act.job },
        })
    } else if let Some(e) = conclusion::unseen(tx, &row, act)? {
        // 看結論那關：沒帶看到的是哪一份、或那一版還沒給他看過就不收。拿掉 tests/conclusion.rs 會紅。
        Err(e)
    } else if let Some(e) = talks_left(tx, &row, act)? {
        // 他說過、還沒談定的。排在「還沒有 AI 照做」前面：不收時整筆丟掉，按鈕帶的「這幾句不用了」也不算。
        // 拿掉 tests/store_still_talking.rs 按〔合併〕、重試那幾例會紅。
        Err(e)
    } else if let Some(e) = words_left(tx, now, &row, act)? {
        // 按了就會合進去，你說過的話卻還有沒有 AI 照做、你也沒看過的。拿掉 tests/store_words.rs 會紅。
        Err(e)
    } else {
        match event {
            // 巡查送的開始：等開始、能往下走、要等的都好了才收；檢查跟寫入同一筆交易。
            Event::Start if act.actor == Actor::Program => {
                program_gate(tx, &row, now).and_then(|gate| match gate {
                    // 等到條件、由程式自己開始的：開關、每天額度准了才收。拿掉 tests/engine_waits.rs「開關關著」會紅。
                    Gate::Go => match pace::may_start(tx, now)? {
                        Ok(()) => walk(tx, &row, &event).map(|w| change_of(&row, w)),
                        Err(_) => Err(StoreError::Refused(Refusal::NotNow)),
                    },
                    Gate::Wait | Gate::Cancelled { .. } => {
                        Err(StoreError::Refused(Refusal::NotNow))
                    }
                })
            }
            // 巡查送的「要等的被取消」：現在算出來的被取消件數要一樣才收。
            Event::AfterCancelled { count } if act.actor == Actor::Program => {
                program_gate(tx, &row, now).and_then(|gate| match gate {
                    Gate::Cancelled { count: n } if n == count => {
                        walk(tx, &row, &event).map(|w| change_of(&row, w))
                    }
                    _ => Err(StoreError::Refused(Refusal::NotNow)),
                })
            }
            // 人送的開始只走〔開始〕與開工作時的馬上開始、下一格只由連走送、停下只由移出本週送；
            // 取消只走放棄、併進（一定帶原因）。
            Event::Start
            | Event::Next
            | Event::Halt
            | Event::Cancel
            | Event::AfterCancelled { .. } => Err(StoreError::Refused(Refusal::NotNow)),
            // 完成條件只准人改：程式（巡查、工人回報）送的一律不收。
            Event::SetCriteria { .. } if act.actor == Actor::Program => {
                Err(StoreError::Refused(Refusal::BadCriteria {
                    detail: "完成條件只准人改，程式送的不收".to_string(),
                }))
            }
            // 跳過合併後的格子只收網頁按的：跳過的那一步沒做完，留不留要你本人看過（指令與程式都有辦法被 AI 借用）。
            // 拿掉 tests/store_leftovers.rs「指令、程式送的跳過不收」會紅。
            Event::SkipAfterMerge { .. } if act.actor.by() != By::Web => {
                Err(StoreError::Refused(Refusal::NotNow))
            }
            // 工人不見了、撞額度、問了題、照查到的答案重跑、看到卡住只收巡查（程式）送的。
            // 看到卡住那句拿掉 tests/stall_act_flow.rs `stalled_from_web_or_cli_is_refused` 會紅。
            Event::Lost { .. }
            | Event::QuotaHit { .. }
            | Event::Asked { .. }
            | Event::Recover { .. }
            | Event::Stalled { .. }
                if act.actor != Actor::Program =>
            {
                Err(StoreError::Refused(Refusal::NotNow))
            }
            // 叫 AI 起來看、它看完了只收程式送的；為什麼叫在這筆交易重算，不用巡查帶的（列出之後可能變了）。
            // 拿掉第一句 tests/lead_wake.rs `only_the_program_may_wake_it_or_say_it_looked` 會紅。
            Event::Wake { .. } | Event::WakeDone { .. } if act.actor != Actor::Program => {
                Err(StoreError::Refused(Refusal::NotNow))
            }
            Event::Wake { .. } => wake::now_due(tx, now, &row)
                .and_then(|why| walk(tx, &row, &Event::Wake { why }).map(|w| change_of(&row, w))),
            // 題答完只由寫答案那筆交易自己送（`answer`），一般入口一律不收：不然沒答題就能叫起 AI。
            // 拿掉這句 tests/store_questions.rs「從一般入口送答完被拒」會紅。
            Event::Answered { .. } => Err(StoreError::Refused(Refusal::NotNow)),
            // 交還同理，只由交還那筆交易自己送（`loan.rs`）：不然沒拿走也能叫 AI 從取回那格走。
            // 拿掉這句 tests/code_loan.rs `hand_back_from_the_general_entry_is_refused` 會紅。
            Event::HandBack { .. } => Err(StoreError::Refused(Refusal::NotNow)),
            // 改選同理，只由改選那筆交易自己送（`repick`）：不然不經過「能不能改」就能把工作退回去。
            Event::Redo { .. } => Err(StoreError::Refused(Refusal::NotNow)),
            // 程式自己退回同理，只由判斷它的那筆交易自己送（`grant.rs` 的 `return_by_through`）：不然不經過那幾條條件就能退。
            Event::AutoReturn { .. } => Err(StoreError::Refused(Refusal::NotNow)),
            // 問了題要帶題目、件數對得上：沒題目的話那一格停著等、卻沒有題可答，永遠卡住。
            Event::Asked { count, .. } if !asks_match(act, count) => {
                Err(StoreError::Refused(Refusal::NotNow))
            }
            // 結果類的事指到已經收尾的那次執行，而工作還停在同一個編號（問了題那次已經收成 asked，工作照樣在跑）：不收。
            // 工作已經放棄、做完或換了編號的不在這裡擋，照 `decide` 回「已結束」「編號對不上」（tests/store_drop.rs 守）。
            // 跟寫入同一筆交易判；拿掉 tests/store_questions.rs「asked 之後同編號送過被拒」會紅，
            // 放寬成不看在跑（例如等子工作也擋）`an_ended_run_is_only_refused_while_the_job_still_runs_it` 會紅。
            Event::Passed { run, .. }
            | Event::Failed { run, .. }
            | Event::Broken { run, .. }
            | Event::Unmerged { run, .. }
            | Event::Conflicted { run, .. }
            | Event::Lost { run }
            | Event::QuotaHit { run }
            | Event::Stalled { run, .. }
            | Event::Asked { run, .. }
                if parse_state(&row).is_ok_and(
                    |j| matches!(j.status, Status::Running { run: r, .. } if r == run),
                ) && run_ended(tx, act.job, run)? =>
            {
                Err(StoreError::Refused(Refusal::NotNow))
            }
            // 改完成條件不動狀態：停在關卡上「從什麼時候開始等你」照留，不因為改了一次條件就重算。
            Event::SetCriteria { .. } => walk(tx, &row, &event).map(|w| Change {
                waiting_since: Some(row.waiting_since),
                ..change_of(&row, w)
            }),
            _ => walk(tx, &row, &event).map(|w| change_of(&row, w)),
        }
    };
    // 他按了要修：先前答應自己合的那格同一筆關掉（`grant.rs`）。要在照勾過關之前，不然改完審過又自己合。
    let sent_back = grant::sent_back(tx, &row, &event)?;
    let computed = computed.map(|mut c| {
        c.notes
            .extend(sent_back.map(|what| grant::granted(what, false)));
        c.notes.splice(0..0, for_you);
        c.notes.splice(0..0, looked.iter().map(|(.., n)| n.clone()));
        // 勾上的那筆排在核准前面：`grant.rs` 的 `plan_reviewed` 比筆數，勾要早於之後交的計畫。
        c.notes.splice(0..0, ticked);
        c
    });
    let closed = (computed.as_ref().ok())
        .and_then(|c| c.close.first())
        .map(|c| (c.run, c.result));
    let applied = checked(tx, now, act.job, act.actor, &row, computed)?;
    // 按〔收掉〕收下了：同一筆把結論那格交的去處寫進主線。要在 `pass_if_settled` 之前，不然收尾會先被判成還有沒交代的；
    // 放在這裡、不緊貼它，之後有人在中間插會讓工作結束的也不會搶在寫入前面。
    // 拿掉 tests/store_settled.rs `settle_at_close_` 那幾支會紅。
    if let Some(run) = closing {
        settle_wait::apply(tx, now, act.job, run)?;
    }
    if let Some((_, mark, _)) = &looked {
        look::save(tx, now, act.job, mark)?;
    }
    if let Some(what) = sent_back {
        grant::take_back(tx, now, act.job, act.actor, what)?;
    }
    let mut applied = match &event {
        Event::SetCriteria { .. } => grant::criteria_changed(tx, now, act.job)?.unwrap_or(applied),
        // 統籌工作的 AI 看完、要在底下加工作或改先後：同一筆做，不合規矩只記原因。
        Event::WakeDone { add, may_add, .. } if !add.is_empty() => {
            lead_add::take(tx, now, &row, add, *may_add)?
        }
        _ => applied,
    };
    if let (Some(said), Some(closed)) = (&act.said, closed) {
        write_said(tx, now, (act.job, &row.fingerprint), closed, said)?;
        // 審查分出還在談的，可能把剛走到的合併叫停、版本又加一次（`sorted::from_review`）：重讀才是現在的樣子。
        let row = load(tx, act.job)?;
        if row.version != applied.version {
            applied = Applied {
                version: row.version,
                job: parse_state(&row)?,
                place: row.place,
                started: row.started,
            };
        }
    }
    if let (Some(pr), Some(_)) = (&act.pr, closed) {
        write_pr(tx, now, act.job, pr)?;
    }
    if matches!(event, Event::Conflicted { .. }) {
        tx.execute("UPDATE prs SET agreed_hit = 1 WHERE job_id = ?1", [act.job])?;
    }
    if let (Some(said), Some(_)) = (&act.probed, closed) {
        super::probe::write(tx, now, said)?;
    }
    if let Some(text) = &act.you_said {
        write_you(tx, act.job, text, now)?;
    }
    if let Some(c) = &act.chat {
        write_run(tx, act.job, c)?;
    }
    // 排在 AI 這次說的話（上面那句）之後：〔對話〕照寫入先後排，看法是它最後說的。
    if let (Some(Said::Gave(gave)), Some((run, "passed" | "failed"))) = (&act.said, closed) {
        write_take(tx, now, act.job, run, gave)?;
    }
    if let Some(raw) = &act.changed {
        super::writer::set_alert(tx, ALERT_GUARD_CHANGED, &act.job.to_string(), raw, now)?;
        // 停下要查原因的那一列記下「不該動的檔變了」：不管查到什麼都等使用者（`checkup::act`）。
        // 不靠提醒還開著判：提醒能被人按掉。
        if let Status::WaitingYou { run, .. } = applied.job.status {
            checkup::hold_tools(tx, act.job, run)?;
        }
    }
    if let (Some(text), Some((run, _))) = (&act.put_back, closed) {
        let raw = format!(
            "工作 #{}「{}」：檢查動過 foreman 手上那份程式碼，那裡多出來的提交沒有算進這件工作，先另外存了。\
             是你自己存的、要留，就在工作收掉之前抓回去（收掉時會一起刪）。{text}",
            act.job, row.title
        );
        let subject = format!("{}|{run}", act.job);
        super::writer::set_alert(tx, ALERT_PUT_BACK, &subject, &raw, now)?;
    }
    // 跳過合併後的格子：同一筆留一件要人決定的剩事。要在 `pass_if_settled` 之前，不然工作會自己結束。
    if matches!(event, Event::SkipAfterMerge { .. }) {
        leftovers::skipped(tx, now, &row)?;
    }
    // 按〔合併〕收下了：同一筆記下你同意的是哪一版，之後又推新的就不照這次的同意合
    // （拿掉 tests/store_press_check.rs「合併後記下的那一版」會紅）。
    if let Some(Check::Pr {
        head: Some(head),
        approve: true,
        ..
    }) = &act.check
    {
        tx.execute(
            "UPDATE prs SET approved_head = ?1, approved_at = ?2 WHERE job_id = ?3",
            params![head, now, act.job],
        )?;
        grant::agree(tx, act.job, head)?;
    }
    // 走到授權管的關卡、照勾過得了就同一筆過（`grant.rs`）。放在寫 PR 之後：比的是這一筆剛交回的那一版，
    // 不是推之前的舊版（拿掉順序 tests/store_grant_pass.rs「走進合併關卡那一筆帶新的一版」會紅）。
    let applied = grant::pass_by_grant(tx, now, act.job)?.unwrap_or(applied);
    // 真的開始做了才算用掉這份讀數（`pace.rs`）。
    if event == Event::Start && pace::begins(&Status::Pending, &applied.job.status) {
        pace::took(tx)?;
    }
    // 走到收尾、剩下的事都處理完了就同一筆過。放在存清單（`write_said`）之後：看的是這一筆剛存的那份。
    let applied = leftovers::pass_if_settled(tx, now, act.job)?.unwrap_or(applied);
    // 補答的那件停下等人：同一筆記成補不到、收掉它。拿掉 tests/prevent_owed.rs「補答兩次都不合格」會紅。
    if let Some(gone) = prevent::ask_stuck(tx, now, act.job)? {
        return Ok(gone);
    }
    // 時候還沒到的換到下一個日子：要在 `write_said` 之後，同下。
    if let Some(gone) = leftovers::look_again(tx, now, act.job)? {
        return Ok(gone);
    }
    // 這一筆才走到小修的〔開始〕、不用等人的，同一筆過。要在 `write_said` 之後：看的是 AI 這一筆剛交的結論。
    Ok(leftovers::start_by_itself(tx, now, &row, act.job)?.unwrap_or(applied))
}

/// 停在合併那關、有 PR，核准卻沒帶「你看到的是哪一版」：回那張 PR 的號碼，其他回 `None`。
/// 看的是帶了什麼，不是從哪裡來的：之後多一個入口也要經過這裡。沒有 PR 的沒有東西可合，照收。
/// 狀態或表讀不回來時回 `None`：後面的 `walk` 用同一份資料讀，照樣拒絕、什麼都不寫。
fn unseen_merge(tx: &Transaction, row: &Loaded, act: &Act) -> Result<Option<i64>, StoreError> {
    let Event::Approve { run } = act.event else {
        return Ok(None);
    };
    if let Some(Check::Pr {
        head: Some(_),
        approve: true,
        ..
    }) = &act.check
    {
        return Ok(None);
    }
    if !stopped_at(tx, row, run, GateKind::Merge)? {
        return Ok(None);
    }
    Ok(tx
        .query_row("SELECT number FROM prs WHERE job_id = ?1", [act.job], |r| {
            r.get(0)
        })
        .optional()?)
}

/// 停在小修的〔開始〕，核准卻沒帶「你看到的是哪一份要改什麼」：只有網頁〔開始〕帶，指令（連你本人在終端機下的）都不收。
/// 編輯器裡的 AI 有辦法裝成你下指令，而小修之後沒有別的地方再對方向。看的是帶了什麼，理由同 `unseen_merge`。
fn unseen_start(tx: &Transaction, row: &Loaded, act: &Act) -> Result<bool, StoreError> {
    let Event::Approve { run } = act.event else {
        return Ok(false);
    };
    // 替使用者按的也不收：小修的〔開始〕還不能代按（`spoken::BUTTONS` 是第一道）。
    // 拿掉 tests/spoken_press.rs「小修的〔開始〕」會紅。
    if let Some(Check::Texts(seen)) = &act.check
        && (seen.iter()).any(|(kind, sha)| kind == "direction" && sha.is_some())
        && !matches!(act.actor, Actor::Spoken { .. })
    {
        return Ok(false);
    }
    stopped_at(tx, row, run, GateKind::ConfirmStart)
}

/// 停在「推上去前看一眼」，核准卻沒帶「你看到的是哪一份改動」：只有網頁〔看過了，推上去〕帶，指令一律不收，理由同 `unseen_start`。
fn unseen_ci(tx: &Transaction, row: &Loaded, act: &Act) -> Result<bool, StoreError> {
    let Event::Approve { run } = act.event else {
        return Ok(false);
    };
    if let Some(Check::Texts(seen)) = &act.check
        && (seen.iter()).any(|(kind, sha)| kind == CI_FILES && sha.is_some())
    {
        return Ok(false);
    }
    stopped_at(tx, row, run, GateKind::CiFiles)
}

/// 這一下會合進去（`merges_next`）、卻還有沒談定的事：回要回的錯。
fn talks_left(tx: &Transaction, row: &Loaded, act: &Act) -> Result<Option<StoreError>, StoreError> {
    if !sends_on(&act.event) || !merging(tx, row)? {
        return Ok(None);
    }
    let left = super::sorted::still_talking(tx, act.job)?;
    Ok(left.map(|t| StoreError::StillTalking(t.why())))
}

/// 這一下會合進去（`merges_next`）時：先把你看過的那幾句（`act.words_seen` 與更早的）收成「不用了」，再看還有沒有剩，
/// 有剩就回要回的錯。那幾句是還沒有 AI 照做的，加上 AI 讀過、沒有人分過的（`sorted::to_look_at`），跟卡上列的同一批。
///
/// 收掉與查放同一支：分開的話，之後多一個入口會只收掉、沒有查。
/// 編號不是這件裡你說的一句就當成沒帶：隨便給一個大的編號，不能把你沒看過的也收掉。
/// 回錯時整筆交易丟掉，收掉的也不算。
fn words_left(
    tx: &Transaction,
    now: Millis,
    row: &Loaded,
    act: &Act,
) -> Result<Option<StoreError>, StoreError> {
    if !sends_on(&act.event) || !merging(tx, row)? {
        return Ok(None);
    }
    let mut left = super::sorted::to_look_at(tx, act.job)?;
    if let Some(seen) = act.words_seen {
        let sql = "SELECT 1 FROM chat WHERE id = ?1 AND job_id = ?2 AND who = 'you'";
        let yours = (tx.query_row(sql, [seen, act.job], |_| Ok(())).optional()?).is_some();
        for w in left.iter().filter(|w| yours && w.line.id <= seen) {
            let sql = "UPDATE chat SET settled_at = ?1 WHERE id = ?2";
            tx.execute(sql, params![now, w.line.id])?;
        }
        left.retain(|w| !yours || w.line.id > seen);
    }
    if left.is_empty() {
        return Ok(None);
    }
    let unread = left.iter().filter(|w| !w.read).count();
    Ok(Some(match act.actor {
        // 畫面重抓，看得到新的那句。
        Actor::Web { seen } => StoreError::Stale {
            job: act.job,
            current: row.version,
            seen,
        },
        _ if unread > 0 => StoreError::WordsWaiting {
            job: act.job,
            count: unread,
        },
        _ => StoreError::Unsorted {
            job: act.job,
            count: left.len(),
        },
    }))
}

/// 停在合併那格收到〔送回去修〕、你說過的話還沒有 AI 照做時：回換成「停在前面那道合併關卡」的狀態，與在那一關退回那件事。
/// 之後照原路走：退到那一關寫的 `reject_to`、退回次數重算、做到好一起關掉（`grant::sent_back`）。其他回 `None`。
/// 那幾句不在這裡收掉：寫程式的 AI 的派工單本來就帶 `unsent`。
fn returned_at_gate(
    tx: &Transaction,
    row: &Loaded,
    act: &Act,
) -> Result<Option<(String, Event)>, StoreError> {
    let Event::SendBack { run, note } = &act.event else {
        return Ok(None);
    };
    if super::chat::unsent(tx, act.job)?.is_empty() {
        return Ok(None);
    }
    let (table, mut job) = match thaw(tx, row) {
        Ok(both) => both,
        Err(e @ (StoreError::Db(_) | StoreError::Io(_))) => return Err(e),
        Err(_) => return Ok(None),
    };
    let pr = pr_state(tx, row.id)?;
    let Some((gate, _)) = fix_from_merge(&job.status, &table, pr.as_deref()) else {
        return Ok(None);
    };
    let Status::WaitingYou { step, run: at, .. } = job.status else {
        return Ok(None);
    };
    // 跟〔送回去修〕一樣，合併那格「工人不見」的次數重新算：不清的話，下次不見一次就停。
    job.lost.remove(&step);
    job.status = Status::WaitingYou {
        step: gate,
        run: at,
        why: Why::Gate,
    };
    let state = serde_json::to_string(&job).map_err(|e| StoreError::BadState {
        job: row.id,
        detail: e.to_string(),
    })?;
    let (run, note) = (*run, note.clone());
    Ok(Some((state, Event::Reject { run, note })))
}

/// 停在合併那格時，這件事會讓它往下走：你按的核准、重試，程式照查到的答案重跑（拿掉 `Recover` 那支 recover_flow 紅）。
/// 程式帶著原因退回去修不算：退回寫程式那格不會合進去，你說過、還沒人照做的話寫程式的 AI 照常讀得到。
fn sends_on(event: &Event) -> bool {
    matches!(
        event,
        Event::Approve { .. }
            | Event::Retry { .. }
            | Event::Recover {
                how: Recover::Again,
                ..
            }
    )
}

/// 這件現在按核准或重試會不會直接合進去（`merges_next`）。狀態或表讀不回來回 `false`（理由見 `unseen_merge`）。
fn merging(tx: &Transaction, row: &Loaded) -> Result<bool, StoreError> {
    let (table, job) = match thaw(tx, row) {
        Ok(both) => both,
        Err(e @ (StoreError::Db(_) | StoreError::Io(_))) => return Err(e),
        Err(_) => return Ok(false),
    };
    let pr = pr_state(tx, row.id)?;
    Ok(merges_next(&job.status, &table, pr.as_deref()))
}

/// 這件的 PR 現在怎樣（`prs.state`）；沒有 PR 是 `None`。
fn pr_state(tx: &Transaction, job: JobId) -> Result<Option<String>, StoreError> {
    let sql = "SELECT state FROM prs WHERE job_id = ?1";
    Ok(tx.query_row(sql, [job], |r| r.get(0)).optional()?)
}

/// 停在 `kind` 那種關卡、而且就是第 `run` 次執行。狀態或表讀不回來回 `false`（理由見 `unseen_merge`）。
fn stopped_at(
    tx: &Transaction,
    row: &Loaded,
    run: u64,
    kind: GateKind,
) -> Result<bool, StoreError> {
    let (table, job) = match thaw(tx, row) {
        Ok(both) => both,
        Err(e @ (StoreError::Db(_) | StoreError::Io(_))) => return Err(e),
        Err(_) => return Ok(false),
    };
    Ok(matches!(
        job.status,
        Status::WaitingYou { step, run: at, why: Why::Gate }
            if at == run && gate_ask(ask_at(&table, step)) == GateAsk::Kind(kind)
    ))
}

/// GitHub 那幾格交回的 PR 寫進 `prs`：沒有那列就新增，有就只改號碼、網址、這一版、狀態、時間、是不是最新那一版、檢查是不是靠這台電腦判的與改到哪幾個要本人按的檔，
/// 不動你同意過的那幾版（`approved_head`、`approved_at`、`carried_head`）。跟收下事件同一筆，事件被拒就不寫。
/// 改到哪些要本人按的檔（`only_you`）每次整個換掉；交回已合併、又沒帶它的留著原本的：合併那格自己併主分支不改 PR 改到哪些檔，
/// 等檢查那格算的就是對的，合併後「剛做完」那行要列它（`Snap::handed_over`）。
fn write_pr(
    tx: &Transaction,
    now: Millis,
    job: JobId,
    pr: &super::PrSaid,
) -> Result<(), StoreError> {
    let resolved = (pr.resolved.as_ref())
        .map(serde_json::to_string)
        .transpose()
        .map_err(|e| StoreError::Db(e.to_string()))?;
    let only_you = (pr.only_you.as_ref())
        .map(serde_json::to_string)
        .transpose()
        .map_err(|e| StoreError::Db(e.to_string()))?;
    tx.execute(
        "INSERT INTO prs (job_id, number, url, head, state, updated_at, latest, local_only, resolved, only_you) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10)
         ON CONFLICT (job_id) DO UPDATE SET number = excluded.number, url = excluded.url,
           head = excluded.head, state = excluded.state, updated_at = excluded.updated_at, latest = excluded.latest,
           local_only = excluded.local_only, resolved = excluded.resolved,
           only_you = CASE WHEN excluded.state = 'merged' AND excluded.only_you IS NULL THEN prs.only_you ELSE excluded.only_you END",
        params![job, pr.number, pr.url, pr.head, pr.state, now, pr.latest, pr.local_only, resolved, only_you],
    )?;
    // 程式自己併主分支做出的那一版：合併那格交回時才有。照 015 的 `prs` 註解，只在併之前那一版是你同意的才寫（合併那格查過）。
    if pr.carried {
        tx.execute(
            "UPDATE prs SET carried_head = ?2 WHERE job_id = ?1",
            params![job, pr.head],
        )?;
    }
    // 不是控制程式推的提交：`Some` 整份換掉（算的一方已經把舊清單併進去），`None` 不動。
    if let Some(others) = &pr.others {
        let text = serde_json::to_string(others).map_err(|e| StoreError::Db(e.to_string()))?;
        tx.execute(
            "UPDATE prs SET others = ?2 WHERE job_id = ?1",
            params![job, text],
        )?;
    }
    Ok(())
}

/// 人看到的那一份跟資料檔現在的一樣嗎。文字照網頁看得到的那份比（`read::shown_shas`，跟面板同一句 SQL）。
fn seen_same(tx: &Transaction, job: JobId, check: &Check) -> Result<bool, StoreError> {
    Ok(match check {
        Check::Texts(seen) => {
            let now = super::read::shown_shas(tx, &[job])?
                .remove(&job)
                .unwrap_or_default();
            seen.iter().all(|(kind, sha)| now.get(kind) == sha.as_ref())
        }
        Check::Mockup { n, sha } => {
            let last: Option<(i64, String)> = tx
                .query_row(
                    "SELECT n, sha FROM mockups WHERE job_id = ?1 AND kind = 'mockup' ORDER BY n DESC LIMIT 1",
                    [job],
                    |r| Ok((r.get(0)?, r.get(1)?)),
                )
                .optional()?;
            last.is_some_and(|(m, s)| m == *n && s == *sha)
        }
        Check::Pr { number, head, .. } => {
            let pr: Option<(i64, String)> = tx
                .query_row(
                    "SELECT number, head FROM prs WHERE job_id = ?1",
                    [job],
                    |r| Ok((r.get(0)?, r.get(1)?)),
                )
                .optional()?;
            pr.is_some_and(|(m, h)| m == *number && head.as_ref().is_none_or(|want| *want == h))
        }
    })
}

/// `apply` 收下的事寫回原本的去處與按過開始（照表走不改去處）。
fn change_of(row: &Loaded, (d, close): (Decision, Vec<Close>)) -> Change {
    Change {
        state: Some(d.job),
        place: row.place,
        place_since: row.place_since,
        started: row.started,
        dropped_reason: None,
        merged_into: None,
        title: None,
        stream: None,
        brief: None,
        notes: d.notes,
        effects: d.effects,
        close,
        fingerprint: None,
        work_type: None,
        waiting_since: None,
        grasp: None,
        seat: Seat::Keep,
    }
}

/// 問了題那件事帶的題目跟件數對得上（至少一題）。拿掉比件數 tests/store_questions.rs 的 `only_the_answer_write_may_send_answered_and_only_program_may_send_asked` 會紅。
fn asks_match(act: &Act, count: u32) -> bool {
    match &act.said {
        Some(Said::Gave(g)) => !g.questions.is_empty() && g.questions.len() == count as usize,
        _ => false,
    }
}

/// 那次執行的列在、而且已經收尾了。列不在照舊放過：升級補列之前的舊工作、手改過的資料檔（檔頭「收尾改到 0 列不算錯」）。
fn run_ended(tx: &Transaction, job: JobId, run: u64) -> Result<bool, StoreError> {
    let ended: Option<Option<Millis>> = tx
        .query_row(
            "SELECT ended_at FROM runs WHERE job_id = ?1 AND run = ?2",
            params![job, sql_int(run)?],
            |r| r.get(0),
        )
        .optional()?;
    Ok(matches!(ended, Some(Some(_))))
}

/// 這件工作開始前要等的各自怎樣、最早時間，交給 `start::gate`。只讀。
/// 要等的那件狀態讀不出來（`status` 是空的）算還沒結束。
fn start_gate(tx: &Transaction, job: JobId, now: Millis) -> Result<Gate, StoreError> {
    let waits = super::read::waits_of(tx, job)?;
    let not_before: Option<Millis> =
        tx.query_row("SELECT not_before FROM jobs WHERE id = ?1", [job], |r| {
            r.get(0)
        })?;
    Ok(start::gate(&waits, not_before, now))
}

/// 巡查送的開始、停下收不收：等開始、能往下走（本週、按過開始）才問 `start_gate`，其餘一律還要等。
fn program_gate(tx: &Transaction, row: &Loaded, now: Millis) -> Result<Gate, StoreError> {
    let job = parse_state(row)?;
    if job.status != Status::Pending || !place::may_go(row.place, row.started) {
        return Ok(Gate::Wait);
    }
    start_gate(tx, row.id, now)
}

/// 改去處、按〔開始〕、放棄、併進。跟 `apply` 一樣：讀出 → 算 → 比版本號 → 寫，一筆交易。
pub(super) fn move_job(
    conn: &mut Connection,
    now: Millis,
    act: &MoveAct,
) -> Result<Applied, StoreError> {
    let tx = conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
    let row = load(&tx, act.job)?;
    // 懂多少、要懂到多深跟去處同一筆寫（只存，不影響怎麼走）。
    let computed = plan_move(&tx, now, &row, &act.mv).map(|c| Change {
        grasp: act.grasp.clone(),
        ..c
    });
    let applied = checked(&tx, now, act.job, act.actor, &row, computed)?;
    // 按〔開始〕連走可能停進授權管的關卡：照勾過得了就同一筆過（`grant.rs`）。
    let applied = grant::pass_by_grant(&tx, now, act.job)?.unwrap_or(applied);
    // 不在本週時處理完最後一件的，拉回本週按開始這一刻才結束。
    let applied = leftovers::pass_if_settled(&tx, now, act.job)?.unwrap_or(applied);
    tx.commit()?;
    Ok(applied)
}

/// 改標題、主線、類型。跟 `move_job` 一樣：讀出 → 算 → 比版本號 → 寫，一筆交易；狀態讀不回來的在 `commit` 回 `BadState`。
pub(super) fn edit_job(
    conn: &mut Connection,
    now: Millis,
    act: &EditAct,
) -> Result<Applied, StoreError> {
    let tx = conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
    let row = load(&tx, act.job)?;
    let computed = plan_edit(&tx, &row, &act.edit, act.why.as_ref(), act.editor);
    commit(tx, now, act.job, act.actor, &row, computed)
}

/// 改成跟現在一樣的不收（白白加版本號會讓別人的畫面過期）。標題、主線不讀表、不看狀態：做完、放棄了的都改得了。
/// `why`、`editor`（為什麼改、是不是編輯器裡的 AI 下的）只記進改主線那筆歷史。
fn plan_edit(
    tx: &Transaction,
    row: &Loaded,
    edit: &Edit,
    why: Option<&Words>,
    editor: bool,
) -> Result<Change, StoreError> {
    let (title, stream, note) = match edit {
        Edit::Title(to) => {
            if to.as_str() == row.title {
                return Err(StoreError::Refused(Refusal::NotNow));
            }
            let note = Note::Retitled {
                from: row.title.clone(),
                to: to.as_str().to_string(),
            };
            (Some(to.as_str().to_string()), None, note)
        }
        Edit::Stream(to) => {
            // 登記過主線之後不能改成空的、沒登記的；舊名字存成現在那條。拿掉 tests/store_edit.rs 會紅。
            let sql = "SELECT project FROM jobs WHERE id = ?1";
            let project: String = tx.query_row(sql, [row.id], |r| r.get(0))?;
            let to = mainline::edited(tx, &project, to.as_ref().map(Words::as_str))?;
            if to == row.stream {
                return Err(StoreError::Refused(Refusal::NotNow));
            }
            let note = Note::StreamChanged {
                from: row.stream.clone(),
                to: to.clone(),
                why: why.map(|w| w.as_str().to_string()),
                editor,
            };
            (None, Some(to), note)
        }
        Edit::Type(to) => return plan_type(tx, row, to),
    };
    Ok(Change {
        state: None,
        place: row.place,
        place_since: row.place_since,
        started: row.started,
        dropped_reason: None,
        merged_into: None,
        title,
        stream,
        brief: None,
        notes: vec![note],
        effects: Vec::new(),
        close: Vec::new(),
        fingerprint: None,
        work_type: None,
        waiting_since: None,
        grasp: None,
        seat: Seat::Keep,
    })
}

/// 改類型：只收還沒結束、不是統籌工作的（統籌工作在看板上不分類型）。
fn plan_type(tx: &Transaction, row: &Loaded, to: &str) -> Result<Change, StoreError> {
    if !WORK_TYPES.iter().any(|(code, _)| *code == to) {
        return Err(StoreError::BadGiven(format!("工作類型「{to}」不認得")));
    }
    let (table, job) = thaw(tx, row)?;
    if matches!(job.status, Status::Done | Status::Cancelled) {
        return Err(StoreError::Refused(Refusal::Finished));
    }
    let sql = "SELECT work_type FROM jobs WHERE id = ?1";
    let from: Option<String> = tx.query_row(sql, [row.id], |r| r.get(0))?;
    if table.leads() || from.as_deref() == Some(to) {
        return Err(StoreError::Refused(Refusal::NotNow));
    }
    let note = Note::TypeChanged {
        from,
        to: to.to_string(),
    };
    Ok(Change {
        work_type: Some(NewType::Set(to.to_string())),
        ..unchanged(row, note)
    })
}

/// 換掉狀態、記一筆歷史，還停在同一處：「從何時開始等你」照原樣留。
fn change_state(row: &Loaded, state: Job, note: Note) -> Change {
    Change {
        state: Some(state),
        waiting_since: Some(row.waiting_since),
        ..unchanged(row, note)
    }
}

/// 只記歷史、其他照原樣的一次寫入。
fn unchanged(row: &Loaded, note: Note) -> Change {
    Change {
        state: None,
        place: row.place,
        place_since: row.place_since,
        started: row.started,
        dropped_reason: None,
        merged_into: None,
        title: None,
        stream: None,
        brief: None,
        notes: vec![note],
        effects: Vec::new(),
        close: Vec::new(),
        fingerprint: None,
        work_type: None,
        waiting_since: None,
        grasp: None,
        seat: Seat::Keep,
    }
}

/// 在統籌工作 `lead` 記一筆底下的事（加了一件、收進來一件、拿出去一件、照它的勾過了一件）：版本加一，回新的版本號。
/// 不提交，跟底下那件同一筆交易。能不能做由呼叫的一方查過了，這裡只記。
pub(super) fn note_on_lead(
    tx: &Transaction,
    now: Millis,
    lead: JobId,
    note: Note,
    by: By,
) -> Result<i64, StoreError> {
    let row = load(tx, lead)?;
    let actor = actor_of(by, row.version);
    let change = unchanged(&row, note);
    Ok(checked(tx, now, lead, actor, &row, Ok(change))?.version)
}

/// 底下多了一件（新開的、收進來的）：記一筆，同 `note_on_lead`。
/// 先前「底下全部結束」時按的晚點提醒到此為止：留著的話，再次全部結束時會被它蓋住，不列也不通知。
pub(super) fn more_under(
    tx: &Transaction,
    now: Millis,
    lead: JobId,
    note: Note,
    by: By,
) -> Result<i64, StoreError> {
    let version = note_on_lead(tx, now, lead, note, by)?;
    tx.execute("DELETE FROM snoozes WHERE job_id = ?1", [lead])?;
    Ok(version)
}

/// 改一件要等誰：拿掉 `remove`、加上 `add`。不提交，跟那件的改動同一筆交易；收不收由 `rearrange.rs` 查過了。
fn write_waits(
    tx: &Transaction,
    job: JobId,
    add: &[JobId],
    remove: &[JobId],
) -> Result<(), StoreError> {
    for id in remove {
        let sql = "DELETE FROM job_waits WHERE job_id = ?1 AND waits_for = ?2";
        tx.execute(sql, [job, *id])?;
    }
    for id in add {
        let sql = "INSERT INTO job_waits (job_id, waits_for) VALUES (?1, ?2)";
        tx.execute(sql, [job, *id])?;
    }
    Ok(())
}

/// 算好的結果比版本號、寫入、提交。照表不收又帶舊版本號時先回 `Stale`。
fn commit(
    tx: Transaction,
    now: Millis,
    job: JobId,
    actor: Actor,
    row: &Loaded,
    computed: Result<Change, StoreError>,
) -> Result<Applied, StoreError> {
    let applied = checked(&tx, now, job, actor, row, computed)?;
    tx.commit()?;
    Ok(applied)
}

/// `commit` 不提交的那一段：比版本號、寫入。
fn checked(
    tx: &Transaction,
    now: Millis,
    job: JobId,
    actor: Actor,
    row: &Loaded,
    computed: Result<Change, StoreError>,
) -> Result<Applied, StoreError> {
    let expected = actor.seen().unwrap_or(row.version);
    let stale = StoreError::Stale {
        job,
        current: row.version,
        seen: expected,
    };
    let change = match computed {
        // 資料庫、讀寫檔出錯照原樣回：那是後端壞了，重新整理也沒用，不能說成畫面過期。
        Err(e @ (StoreError::Db(_) | StoreError::Io(_))) => return Err(e),
        // 他看到的已經是舊的：照表收不收都先叫他重新整理。這裡只挑回哪一種錯，擋寫入的是 write 裡的條件。
        Err(_) if expected != row.version => return Err(stale),
        other => other?,
    };
    let job_now = match &change.state {
        Some(j) => j.clone(),
        // 改標題、主線不讀狀態，要到這裡才發現狀態壞了：先回畫面過期，跟其他寫入同一個先後。
        None if expected != row.version => return Err(stale),
        None => parse_state(row)?,
    };
    let (version, place, started) = write(tx, now, job, expected, actor, change)?.ok_or(stale)?;
    Ok(Applied {
        version,
        job: job_now,
        place,
        started,
    })
}

pub(super) fn load(conn: &Connection, id: JobId) -> Result<Loaded, StoreError> {
    let row = conn
        .query_row(
            "SELECT version, fingerprint, state, place, place_since, started, title, stream, \
             waiting_since FROM jobs WHERE id = ?1",
            [id],
            |r| {
                Ok((
                    (
                        r.get::<_, i64>(0)?,
                        r.get::<_, String>(1)?,
                        r.get::<_, String>(2)?,
                    ),
                    (
                        r.get::<_, String>(3)?,
                        r.get::<_, i64>(4)?,
                        r.get::<_, i64>(5)?,
                    ),
                    (
                        r.get::<_, String>(6)?,
                        r.get::<_, Option<String>>(7)?,
                        r.get::<_, Option<Millis>>(8)?,
                    ),
                ))
            },
        )
        .optional()?;
    let (
        (version, fingerprint, state),
        (place, place_since, started),
        (title, stream, waiting_since),
    ) = row.ok_or(StoreError::NoSuchJob(id))?;
    Ok(Loaded {
        id,
        version,
        fingerprint,
        state,
        place: parse_place(&place)?,
        place_since,
        started: started == 1,
        title,
        stream,
        waiting_since,
        held: look::marked(conn, id)?,
    })
}

/// 資料檔的 CHECK 只收六個代號，讀到別的是檔被繞過程式改壞了。
pub(super) fn parse_place(s: &str) -> Result<Place, StoreError> {
    Place::parse(s).ok_or_else(|| StoreError::Db(format!("資料檔裡有不認得的去處 {s}")))
}

pub(super) fn parse_state(row: &Loaded) -> Result<Job, StoreError> {
    let mut job: Job = serde_json::from_str(&row.state).map_err(|e| StoreError::BadState {
        job: row.id,
        detail: e.to_string(),
    })?;
    job.plan_held = row.held;
    Ok(job)
}

/// 讀回凍結的表與存的狀態。只讀。
fn thaw(tx: &Connection, row: &Loaded) -> Result<(Table, Job), StoreError> {
    Ok((frozen(tx, &row.fingerprint)?.table, parse_state(row)?))
}

/// 讀回一份凍結內容。只讀。
pub(super) fn frozen(tx: &Connection, fingerprint: &str) -> Result<Frozen, StoreError> {
    let body: Option<Vec<u8>> = tx
        .query_row(
            "SELECT body FROM snapshots WHERE fingerprint = ?1",
            [fingerprint],
            |r| r.get(0),
        )
        .optional()?;
    let body = body.ok_or_else(|| StoreError::NoSuchSnapshot(fingerprint.to_string()))?;
    snapshot::thaw(fingerprint, &body).map_err(StoreError::BadSnapshot)
}

/// 讀回凍結的表、照表算；能往下走就連走到要等外面。回算好的結果與要收尾的執行。只讀。
fn walk(
    tx: &Transaction,
    row: &Loaded,
    event: &Event,
) -> Result<(Decision, Vec<Close>), StoreError> {
    let (table, job) = thaw(tx, row)?;
    let go = place::may_go(row.place, row.started);
    let d = decide::decide(&table, &job, event).map_err(StoreError::Refused)?;
    // 收尾是最後一格，核准就直接做完：不能往下走時不收，不然會在本週外變成做完，之後移不動、每週收工也管不到。
    // 還有沒處理的由 `write` 擋。
    let at_wrap_up = matches!(
        job.status,
        Status::WaitingYou {
            why: Why::WrapUp,
            ..
        }
    );
    if at_wrap_up && !go && matches!(event, Event::Approve { .. }) {
        return Err(StoreError::Refused(Refusal::NotNow));
    }
    // 等子工作時的三個擋，跟寫入同一筆交易（見檔頭「等子工作」）。
    // 只管編號等於狀態裡那個的事：叫起來看的那次帶的是自己的編號，擋 2 擋到它的話 `wake.run` 永遠不清、之後不再叫
    // （拿掉編號那半句 tests/lead_wake.rs `a_failed_look_leaves_the_lead_alone_and_tries_again_later` 會紅）。
    if let Status::WaitingChildren { run, .. } = job.status
        && event.run() == Some(run)
    {
        let not_now = Err(StoreError::Refused(Refusal::NotNow));
        match event {
            // 擋 3：不能往下走時不收（開子工作是最後一格時，收下就會在本週外直接變成做完）。
            Event::ChildrenDone { .. } if !go => return not_now,
            // 擋 1：這一批還有沒結束的不收。不要求件數 > 0：沒開過子工作的（測試直接送）照收。
            Event::ChildrenDone { .. } if batch(tx, row.id, run, true)? > 0 => return not_now,
            // 擋 2：這一批開出來之後不收沒做完（按再試會照同一份清單再開一批，跟舊批同時跑）。
            Event::Broken { .. } | Event::Unmerged { .. } if batch(tx, row.id, run, false)? > 0 => {
                return not_now;
            }
            // 開著的格子用核准結束（別的等子工作的格子 `decide` 不收核准）：同擋 3，不能往下走時不收。
            Event::Approve { .. } if !go => return not_now,
            // 同擋 1，這一批還有沒結束的不收：收下的話底下還在做，統籌工作卻已經走完。
            Event::Approve { .. } if batch(tx, row.id, run, true)? > 0 => return not_now,
            _ => {}
        }
    }
    let mut close = closing(&job, event, &d)?;
    // 核准結束開著的格子：那次執行照樣記底下被放棄了幾件。
    if let (Status::WaitingChildren { run, .. }, Event::Approve { .. }) = (&job.status, event)
        && let Some(c) = close.iter_mut().find(|c| c.run == *run)
    {
        let cancelled = cancelled_in(tx, row.id, *run)?;
        c.returned = Some(serde_json::json!({ "cancelled": cancelled }).to_string());
    }
    // 不能往下走時，會讓 AI 開始做的結果不收（重試這類分支不經過該走下一格，連走的 go 擋不到）。
    let starts_work = |e: &Effect| matches!(e, Effect::Run { .. } | Effect::OpenChildren { .. });
    if !go && d.effects.iter().any(starts_work) {
        return Err(StoreError::Refused(Refusal::NotNow));
    }
    Ok((walk_on(&table, d, go)?, close))
}

/// 工作 `job` 第 `run` 次執行開的子工作有幾件；`open` 只數還沒結束的（條件跟讀的那邊同一句）。
fn batch(tx: &Transaction, job: JobId, run: u64, open: bool) -> Result<i64, StoreError> {
    let only_open = if open {
        format!(" AND {}", super::read::child_busy("jobs"))
    } else {
        String::new()
    };
    let sql =
        format!("SELECT count(*) FROM jobs WHERE parent_job = ?1 AND parent_run = ?2{only_open}");
    Ok(tx.query_row(&sql, params![job, sql_int(run)?], |r| r.get(0))?)
}

/// 工作 `job` 第 `run` 次執行底下的工作有幾件被放棄。
fn cancelled_in(tx: &Transaction, job: JobId, run: u64) -> Result<i64, StoreError> {
    Ok(tx.query_row(
        "SELECT count(*) FROM jobs WHERE parent_job = ?1 AND parent_run = ?2 \
         AND status = 'cancelled'",
        params![job, sql_int(run)?],
        |r| r.get(0),
    )?)
}

/// 這件事被收下後，要收尾哪幾次執行。統籌工作叫 AI 起來看時同時開著兩列：等子工作那列與正在看那列。
/// - 帶的編號是正在看的那次：只收那一列，等子工作那列不碰。
/// - 移出本週：只收正在看的（狀態照舊是等子工作）。放棄、核准：兩列都收。
fn closing(job: &Job, event: &Event, d: &Decision) -> Result<Vec<Close>, StoreError> {
    let Some(run) = job.wake.run else {
        return Ok(closing_own(&job.status, event, d)?.into_iter().collect());
    };
    let close = |result, reason: Option<String>| Close {
        run,
        result,
        reason,
        returned: None,
    };
    if event.run() == Some(run) {
        let why = d.notes.iter().find_map(|n| match n {
            Note::WakeFailed { reason, .. } => Some(reason.clone()),
            _ => None,
        });
        let result = match event {
            Event::WakeDone { .. } => "passed",
            Event::Lost { .. } => "lost",
            Event::QuotaHit { .. } => "limited",
            _ => "broken",
        };
        return Ok(vec![close(result, why)]);
    }
    let mut all = Vec::new();
    match event {
        Event::Halt => return Ok(vec![close("halted", None)]),
        Event::Cancel | Event::Approve { .. } => all.push(close("cancelled", None)),
        _ => {}
    }
    all.extend(closing_own(&job.status, event, d)?);
    Ok(all)
}

/// 狀態裡那個編號的執行怎麼收尾。舊狀態不是在跑、等子工作就沒有要收的。
/// 只在 `decide` 收下之後呼叫，所以「在等子工作卻收到不過」這類照表會被拒絕的組合走不到。
fn closing_own(old: &Status, event: &Event, d: &Decision) -> Result<Option<Close>, StoreError> {
    let run = match old {
        Status::Running { run, .. } | Status::WaitingChildren { run, .. } => *run,
        _ => return Ok(None),
    };
    let close = |result, reason: Option<&str>, returned| Close {
        run,
        result,
        reason: reason.map(str::to_string),
        returned,
    };
    // 不寫萬用分支：之後加新的事，這裡編譯不過，逼著想清楚它要不要收尾。
    let c = match event {
        Event::Passed {
            facts,
            children,
            report,
            ..
        } => {
            let took = d
                .notes
                .iter()
                .any(|n| matches!(n, Note::Passed { run: r, .. } if *r == run));
            // 逐條結果沒全達到：照表退回或停下等你，算這一次不過，原因照 decide 寫的。
            let not_met = d.notes.iter().find_map(|n| match n {
                Note::WentBack { reason, .. }
                | Note::Stopped {
                    why: Why::Failed { reason },
                    ..
                } => Some(reason.as_str()),
                _ => None,
            });
            if took || not_met.is_some() {
                // 交回的資料與子工作清單：`{"facts":…,"children":…}`；有交完成條件或逐條結果時
                // 後面多 `"criteria"`、`"judged"`，沒有時跟加這兩欄之前一字不差。
                let mut returned = format!(
                    r#"{{"facts":{},"children":{}"#,
                    serde_json::to_string(facts).map_err(json_error)?,
                    serde_json::to_string(children).map_err(json_error)?
                );
                if let Some(items) = &report.criteria {
                    let items = serde_json::to_string(items).map_err(json_error)?;
                    returned.push_str(&format!(r#","criteria":{items}"#));
                }
                if let Some(j) = &report.judged {
                    let judged = judged_json(j);
                    returned.push_str(&format!(r#","judged":{judged}"#));
                }
                returned.push('}');
                match not_met {
                    Some(reason) if !took => close("failed", Some(reason), Some(returned)),
                    _ => close("passed", None, Some(returned)),
                }
            } else {
                // 交回的東西跟表對不上，被判成沒做完：原因取停下那一筆的。
                let reason = d.notes.iter().find_map(|n| match n {
                    Note::Stopped {
                        why: Why::Broken { reason, .. },
                        ..
                    } => Some(reason.as_str()),
                    _ => None,
                });
                close("broken", reason, None)
            }
        }
        Event::Failed { reason, .. } => close("failed", Some(reason), None),
        Event::Broken { reason, .. } | Event::Unmerged { reason, .. } => {
            close("broken", Some(reason), None)
        }
        // 跟主分支衝突：結果字照不過記（`runs.result` 的 CHECK 不另開一個字）；原因是給 AI 的那句（列衝突的檔）。
        Event::Conflicted { reason, .. } => close("failed", Some(reason), None),
        Event::ChildrenDone { cancelled, .. } => {
            let returned = serde_json::json!({ "cancelled": cancelled }).to_string();
            close("children_done", None, Some(returned))
        }
        // 開著的子工作格由你核准結束；被放棄幾件由 `walk` 補上（要查資料檔）。
        Event::Approve { .. } => close("children_done", None, None),
        Event::Cancel => close("cancelled", None, None),
        Event::Lost { .. } => close("lost", None, None),
        // 撞額度：不算失敗、不算不見（`015_stage_four.sql` 的 `limited`）。
        Event::QuotaHit { .. } => close("limited", None, None),
        // 看到卡住：那次被叫停，結果字照沒做完記（CHECK 不另開一個字），原因是看的 AI 查到的。
        Event::Stalled { found, .. } => close("broken", Some(found), None),
        // 問了題：那次執行結束，工作還在那一格等你（`015_stage_four.sql` 的 `asked`）。
        Event::Asked { .. } => close("asked", None, None),
        // 改選叫停在跑的那次（只有在跑時有要收的）：同移出本週。
        Event::Halt | Event::Redo { .. } => close("halted", None, None),
        // 題答完：問題那次早在交題目時就收尾成 asked 了，這裡沒有要收的。
        Event::Answered { .. }
        | Event::Wake { .. }
        | Event::WakeDone { .. }
        | Event::Start
        | Event::Next
        | Event::Reject { .. }
        | Event::Retry { .. }
        | Event::Recover { .. }
        | Event::SendBack { .. }
        | Event::AutoReturn { .. }
        | Event::SkipAfterMerge { .. }
        | Event::GiveFact { .. }
        | Event::AfterCancelled { .. }
        | Event::SetCriteria { .. }
        // 交還只從被停掉、該走下一格、停著等你走，沒有在跑的那一次。
        | Event::HandBack { .. } => return Ok(None),
    };
    Ok(Some(c))
}

/// 連走到要等外面；不能往下走（不在本週或沒按過開始）時停在該走下一格。開工作與按開始共用。
pub(super) fn walk_on(table: &Table, mut d: Decision, go: bool) -> Result<Decision, StoreError> {
    // 每送一次 Next 不是往後一格就是停下，所以最多送「格數＋1」次；超過代表表跟工作對不上。
    let limit = table.steps.len() + 1;
    let mut sent = 0;
    while go && matches!(d.job.status, Status::Ready { .. }) {
        if sent == limit {
            return Err(StoreError::Refused(Refusal::TableBroken {
                detail: format!("連走送了 {limit} 次「下一格」還停在該走下一格"),
            }));
        }
        sent += 1;
        let next = decide::decide(table, &d.job, &Event::Next).map_err(StoreError::Refused)?;
        d.job = next.job;
        d.notes.extend(next.notes);
        d.effects.extend(next.effects);
    }
    Ok(d)
}

/// 改去處、按開始、放棄、併進要寫什麼。只讀。
fn plan_move(tx: &Transaction, now: Millis, row: &Loaded, mv: &Move) -> Result<Change, StoreError> {
    let job = parse_state(row)?;
    // 做完的留在本週、按過開始，等每週回顧收工寫做完；取消的已經是放棄。兩種都不能再移、再放棄。
    if matches!(job.status, Status::Done | Status::Cancelled) {
        return Err(StoreError::Refused(Refusal::Finished));
    }
    let not_now = || Err(StoreError::Refused(Refusal::NotNow));
    match mv {
        // 放棄、併進都不讀表，只看存的狀態：讀不回表的工作也放得掉。
        Move::Drop { reason } => drop_change(now, row, &job, reason.as_str().to_string(), None),
        Move::MergeInto { into } => {
            let title = merge_target(tx, row.id, *into)?;
            let title = title.trim_matches(BLANK);
            drop_change(now, row, &job, format!("併進：{title}"), Some(*into))
        }
        Move::To(shelf) => {
            let to = shelf.place();
            if to == row.place {
                return not_now();
            }
            let mut notes = vec![Note::Moved { to }];
            let mut change = Change {
                state: None,
                place: to,
                place_since: now,
                // 移出本週清掉；移進本週要再按一次開始；其他移動本來就是 0。
                started: false,
                dropped_reason: None,
                merged_into: None,
                title: None,
                stream: None,
                brief: None,
                notes: Vec::new(),
                effects: Vec::new(),
                close: Vec::new(),
                fingerprint: None,
                work_type: None,
                waiting_since: None,
                grasp: None,
                seat: Seat::Keep,
            };
            // 移出本週等於停下：在跑的 AI 叫停，狀態記成被停掉，那一次執行收尾成被移出本週。
            // 統籌工作正在看時也送：狀態不變，只叫停那個 AI。
            let busy = matches!(job.status, Status::Running { .. }) || job.wake.run.is_some();
            if row.place == Place::ThisWeek && busy {
                let (table, job) = thaw(tx, row)?;
                let d = decide::decide(&table, &job, &Event::Halt).map_err(StoreError::Refused)?;
                change.close = closing(&job, &Event::Halt, &d)?;
                notes.extend(d.notes);
                change.state = Some(d.job);
                change.effects = d.effects;
            }
            change.notes = notes;
            Ok(change)
        }
        Move::Start => {
            if row.place != Place::ThisWeek || row.started {
                return not_now();
            }
            let mut change = Change {
                state: None,
                place: row.place,
                place_since: row.place_since,
                started: true,
                dropped_reason: None,
                merged_into: None,
                title: None,
                stream: None,
                brief: None,
                notes: vec![Note::StartPressed],
                effects: Vec::new(),
                // 開始只從等開始、被停掉、該走下一格走，都沒有還沒結束的執行。
                close: Vec::new(),
                fingerprint: None,
                work_type: None,
                waiting_since: None,
                grasp: None,
                seat: Seat::Keep,
            };
            // 拿到編輯器改、還沒交還：不收，不然兩邊同時改。跟寫入同一筆交易；拿掉 tests/code_loan.rs「拿走期間不動」會紅。
            loan::not_lent(tx, row.id)?;
            if let Some(d) = start_from(tx, now, row, &job)? {
                change.notes.extend(d.notes);
                change.effects = d.effects;
                change.state = Some(d.job);
            }
            Ok(change)
        }
    }
}

/// 〔開始〕按在各種狀態上做什麼（web/format/README.md「〔開始〕（B33）按了各狀態會怎樣」）：`None` 是只記按過開始、狀態不動。
/// 不改了（`loan.rs` 的 `end_drop`）放回拿走前在走的樣子也用它，兩邊走法才不會兩套。
fn start_from(
    tx: &Transaction,
    now: Millis,
    row: &Loaded,
    job: &Job,
) -> Result<Option<Decision>, StoreError> {
    Ok(match job.status {
        // 還要等（要等的沒做完、時間沒到、有被取消的）：只記按過開始，巡查等到了再送開始或停下。
        Status::Pending if start_gate(tx, row.id, now)? != Gate::Go => None,
        Status::Pending | Status::Halted { .. } => {
            let (table, job) = thaw(tx, row)?;
            let d = decide::decide(&table, &job, &Event::Start).map_err(StoreError::Refused)?;
            Some(walk_on(&table, d, true)?)
        }
        Status::Ready { .. } => {
            let (table, job) = thaw(tx, row)?;
            let d = Decision {
                job,
                notes: Vec::new(),
                effects: Vec::new(),
            };
            Some(walk_on(&table, d, true)?)
        }
        // 停著等你、等子工作：只記按過開始，狀態與從何時開始等你都不動（要等的被取消而停下的也是）。
        Status::WaitingYou { .. } | Status::WaitingChildren { .. } => None,
        // 在跑的一定在本週而且按過開始（資料檔擋），走不到這裡。
        Status::Running { .. } | Status::Done | Status::Cancelled => {
            return Err(StoreError::Refused(Refusal::NotNow));
        }
    })
}

/// 放棄、併進要寫的：照 `decide::cancel` 算新狀態（在跑、等子工作的多一筆叫停、那一次執行收尾成取消），
/// 去處放棄、原因、被併進哪件放進同一份 `Change`，`write` 一句寫完。
/// 歷史先記放棄（帶放棄前的去處與狀態，給之後的〔復原〕），再接取消。
fn drop_change(
    now: Millis,
    row: &Loaded,
    job: &Job,
    reason: String,
    merged_into: Option<JobId>,
) -> Result<Change, StoreError> {
    let d = decide::cancel(job).map_err(StoreError::Refused)?;
    // 在跑、等子工作的那一次執行在同一筆寫入收尾成取消。
    let close = closing(job, &Event::Cancel, &d)?;
    let mut notes = vec![Note::Dropped {
        reason: reason.clone(),
        merged_into,
        from: row.place,
        was: job.status.clone(),
    }];
    notes.extend(d.notes);
    Ok(Change {
        state: Some(d.job),
        place: Place::Dropped,
        place_since: now,
        started: false,
        dropped_reason: Some(reason),
        merged_into,
        title: None,
        stream: None,
        brief: None,
        notes,
        effects: d.effects,
        close,
        fingerprint: None,
        work_type: None,
        waiting_since: None,
        grasp: None,
        seat: Seat::Keep,
    })
}

/// 併進的對象：要是別件、存在、還沒被放棄（做完的可以）。回它現在的標題。
/// 不看對象的狀態：狀態讀不出來的對象也併得進去。併過去之後分好類的話會接到它後面，還在談的會收回它的同意（`sorted.rs` 的 `follow`）。
/// 查和寫在同一筆 IMMEDIATE 交易、寫入只有一條執行緒，中間不會被改掉。
fn merge_target(tx: &Transaction, id: JobId, into: JobId) -> Result<String, StoreError> {
    let bad = |detail: &str| StoreError::BadMergeTarget {
        into,
        detail: detail.to_string(),
    };
    if into == id {
        return Err(bad("不能併進自己"));
    }
    let target: Option<(String, String)> = tx
        .query_row("SELECT title, place FROM jobs WHERE id = ?1", [into], |r| {
            Ok((r.get(0)?, r.get(1)?))
        })
        .optional()?;
    let (title, place) = target.ok_or(StoreError::NoSuchJob(into))?;
    if parse_place(&place)? == Place::Dropped {
        return Err(bad("那件已經放棄了"));
    }
    Ok(title)
}

/// 比對版本號和它保護的寫入放在同一個函式：UPDATE 的條件就是比對，改到的不是剛好 1 列就什麼都不寫、回 `None`。
/// 成功回寫完後的版本號、去處、按過開始沒。新狀態是取消時一律改成放棄（放棄、併進、關卡退回取消都會走到）。
#[expect(
    clippy::too_many_lines,
    reason = "比對版本號與它保護的每一句寫入要放在一起，拆開就可能有人繞過比對"
)]
fn write(
    tx: &Transaction,
    now: Millis,
    job: JobId,
    expected: i64,
    actor: Actor,
    mut c: Change,
) -> Result<Option<(i64, Place, bool)>, StoreError> {
    // 替使用者按的：核對過他那句話的那一列要在、沒用過、是這件、剛記的，同一筆用掉、歷史寫原話。
    // 走到這裡的每一種寫入都經過，之後多一個入口也擋得到。拿掉 tests/spoken_press.rs 會紅。
    if let Actor::Spoken { id, .. } = actor {
        c.notes.insert(0, super::spoken::take(tx, now, job, id)?);
    }
    if c.state
        .as_ref()
        .is_some_and(|j| matches!(j.status, Status::Cancelled))
    {
        c.place = Place::Dropped;
        c.place_since = now;
        c.started = false;
    }
    // 還有剩下的事沒處理，工作不能結束：改狀態的每條路（照表走、放棄、換版、換回）都經過這裡。
    // 拿掉 tests/store_leftovers.rs 會紅。
    // 例外只有兩個，都是放棄（或併進別件、跟著上層一起放棄），工作寫好之後同一筆把剩事記成不用做（`leftovers::drop_unmerged`），
    // 不然那張卡沒有出口：
    // - 停在「GitHub 上還沒合併」：剩事是照「已經合併」列的，沒合併就不成立。
    // - 結論還沒收掉（`unread`）：剩事也還沒給他看過。跟上一種分開記：那種還會讓一批小事「說做完的不算數」（`chores::given_up`）。
    let unmerged = c.notes.iter().any(|n| {
        matches!(n, Note::Dropped { was, .. }
            if decide::merge_doubt(was) == Some(decide::MergeDoubt::NotMerged))
    });
    let mut unread = false;
    if !unmerged
        && (c.state.as_ref()).is_some_and(|j| matches!(j.status, Status::Done | Status::Cancelled))
    {
        let count = leftovers::open_count(tx, job)?;
        // 拿掉 tests/conclusion.rs 會紅。
        unread = count > 0 && conclusion::dropped_before(tx, job, &c.notes)?;
        if count > 0 && !unread {
            return Err(StoreError::LeftoversOpen { job, count });
        }
        // 談定的事沒交代去處，不能結束；放棄不擋。拿掉 tests/store_settled.rs 會紅。
        // 程式自己核准的（`pass_if_settled`）先問過 `wrap_up`，會走到這裡但不會被擋；沒先問的撞到會把整筆交易退掉。
        let done = (c.state.as_ref()).is_some_and(|j| matches!(j.status, Status::Done));
        if done && let Some(refused) = settled::holds(tx, job)? {
            return Err(refused);
        }
    }
    let state = c
        .state
        .as_ref()
        .map(serde_json::to_string)
        .transpose()
        .map_err(json_error)?;
    // 停下等你那次寫入寫上時間；每次停下都換新的執行編號，沒有「同一次等待被再寫一次」，所以不留保留原值那一支。
    // 狀態沒變（只改去處、只記按過開始）就不碰 state 與 waiting_since。
    // 原因、被併進哪件、標題、主線跟狀態同一句寫進去；沒給的原樣留著。
    // 主線可以改成沒有，所以不用 coalesce，另帶一個「要不要改」（bool 綁成 0／1）。
    let waiting_since = c.waiting_since.unwrap_or_else(|| {
        c.state
            .as_ref()
            .and_then(|j| matches!(j.status, Status::WaitingYou { .. }).then_some(now))
    });
    // 指紋只在換版時放進 SET：欄位一出現在 SET，SQLite 就查外鍵，凍結內容不見的工作會放不掉。
    // 不換版時 ?14 是空的，放在條件裡只為了參數個數對得上。
    let (set_fp, no_fp) = if c.fingerprint.is_some() {
        ("fingerprint = ?14, ", "")
    } else {
        ("", " AND ?14 IS NULL")
    };
    // 跟比版本號、版本加一同一句：資料檔的觸發器要求每次寫入版本剛好加一，另下一句會被擋。
    // 收進來的四個都是整數，直接寫進句子，後面的參數編號不用重排。
    let set_seat = match &c.seat {
        Seat::Keep => String::new(),
        Seat::Out => {
            "parent_job = NULL, parent_step = NULL, parent_run = NULL, parent_index = NULL, "
                .to_string()
        }
        Seat::Under(p) => format!(
            "parent_job = {}, parent_step = {}, parent_run = {}, parent_index = {}, ",
            p.job, p.step, p.run, p.index
        ),
    };
    let sql = format!(
        "UPDATE jobs SET state = coalesce(?1, state), {set_fp}\
         waiting_since = CASE WHEN ?1 IS NULL THEN waiting_since ELSE ?2 END, \
         place = ?3, place_since = ?4, started = ?5, version = version + 1, updated_at = ?6, \
         dropped_reason = coalesce(?9, dropped_reason), merged_into = coalesce(?10, merged_into), \
         title = coalesce(?11, title), stream = CASE WHEN ?12 THEN ?13 ELSE stream END, \
         purpose = coalesce(?19, purpose), about = coalesce(?20, about), \
         {set_seat}know = coalesce(?15, know), depth = coalesce(?16, depth), \
         work_type = CASE WHEN ?18 THEN ?17 ELSE coalesce(work_type, ?17) END \
         WHERE id = ?7 AND version = ?8{no_fp}"
    );
    let (purpose, about) = c.brief.unzip();
    // 舊去處：從別的去處變成放棄的那一筆才排進收尾（下面）。不用 `c.place` 判：對已經放棄的工作改標題，它也是放棄。
    let was = seat_of(tx, job)?;
    let changed = tx.execute(
        &sql,
        params![
            state,
            waiting_since,
            c.place.as_str(),
            c.place_since,
            c.started,
            now,
            job,
            expected,
            c.dropped_reason,
            c.merged_into,
            c.title,
            c.stream.is_some(),
            c.stream.flatten(),
            c.fingerprint,
            c.grasp.as_ref().map(Grasp::know),
            c.grasp.as_ref().map(Grasp::depth),
            c.work_type.as_ref().map(|t| match t {
                NewType::Fill(t) | NewType::Set(t) => t,
            }),
            matches!(c.work_type, Some(NewType::Set(_))),
            purpose.flatten(),
            about.flatten()
        ],
    )?;
    if changed != 1 {
        return Ok(None);
    }
    // 不再放著了就不再等：離開「暫停」，或停著等你答題的往下走了。每條改去處、改狀態的路都經過這裡，不必各自記得。
    // 拿掉 tests/store_waits.rs「離開暫停就沒有那一列」會紅。
    let here = seat_of(tx, job)?;
    let paused = |s: &Option<Seat3>| s.as_ref().is_some_and(|s| s.0 == Place::Paused.as_str());
    if here != was && !(paused(&was) && paused(&here)) {
        tx.execute("DELETE FROM waits WHERE job_id = ?1", [job])?;
    }
    if unmerged {
        leftovers::drop_unmerged(tx, now, job, actor.by(), leftovers::UNMERGED)?;
    }
    if unread {
        leftovers::drop_unmerged(tx, now, job, actor.by(), leftovers::UNREAD)?;
    }
    // 小事湊成的一批做完了：沒交代的放回清單。拿掉 tests/leftovers_list.rs「跳過交接」那支會紅。
    if (c.state.as_ref()).is_some_and(|j| matches!(j.status, Status::Done)) {
        chores::ended(tx, now, job)?;
    }
    // 放棄（放棄、併進、關卡退回變取消、上層放棄時子工作跟著取消都走這裡）同一筆排進收尾：巡查下一輪關 PR、存沒存的，
    // 留一天才刪兩份資料夾（`worker/watch.rs` 的 `tidy_round`）。排進收尾跟改去處放在一起，拿掉這句 `store_drop` 紅。
    // 重新放棄的從第一段走起：存好的那句、幾點刪一起清掉。
    if c.place == Place::Dropped && was.is_some_and(|s| s.0 != Place::Dropped.as_str()) {
        tx.execute(
            "INSERT INTO tidies (job_id, state, at) VALUES (?1, 'todo', ?2) \
             ON CONFLICT(job_id) DO UPDATE SET state = 'todo', detail = NULL, at = ?2, \
             tries = 0, failing_since = NULL, next_at = NULL, saved = NULL, delete_at = NULL",
            params![job, now],
        )?;
        leftovers::give_back(tx, job, c.merged_into)?;
        // 拿到編輯器改的同一筆關掉：不然工作沒了，紀錄還寫「在編輯器手上」。拿掉 tests/code_loan.rs「上層放棄」會紅。
        loan::job_ended(tx, now, job)?;
        if let Some(into) = c.merged_into {
            super::sorted::follow(tx, now, job, into)?;
        }
        chores::given_up(tx, now, job, c.merged_into, unmerged)?;
        // 選了選項、還在等 10 秒：工作放棄了，那個選擇一起取消，不然到時送不出去、頁頂跳一則提醒。
        // 只收選項那種：到時的〔併進〕自己就走這裡變成放棄，收掉的話標不成「送出」。
        tx.execute(
            "UPDATE held SET ended = 'undone', ended_at = ?2 \
             WHERE job_id = ?1 AND ended IS NULL AND slot LIKE 'question:%'",
            params![job, now],
        )?;
    }
    // 這一筆真的停下了（有 `Note::Stopped`，而且是出錯的那種）：同一筆排進「要查原因」（`worker/watch/checkup_round.rs`）。
    // 看 notes 不看狀態：改完成條件、換版也會把同樣的停下狀態再寫一次，那不是新的停下。拿掉 checkup_flow 紅。
    // 解表失敗照排：停下本身一定要寫得進去，多查一件無害。
    if let Some(stop) = checkup::stopped(&c.notes) {
        let table = checkup::fingerprint_of(tx, job).and_then(|fp| frozen(tx, &fp));
        if table.ok().is_none_or(|f| checkup::wants(&f.table)) {
            checkup::queue(tx, now, job, stop)?;
        }
    }
    // 這件動過了：它之前等 10 秒、送不出去的提醒同一筆收掉（使用者看到這件已經換了樣子，提醒過時了）。
    tx.execute(
        "UPDATE alerts SET cleared_at = ?3 WHERE kind = ?1 AND cleared_at IS NULL \
         AND subject IN (SELECT 'held:' || id FROM held WHERE job_id = ?2)",
        params![ALERT_HELD_REFUSED, job, now],
    )?;
    // 「盯著的檔變了」那則：離開停下等你（再試、送回去修、放棄）才算看過；改標題（沒帶狀態）、改完成條件（還在等你）不收。
    if (c.state.as_ref()).is_some_and(|j| !matches!(j.status, Status::WaitingYou { .. })) {
        tx.execute(
            "UPDATE alerts SET cleared_at = ?3 WHERE kind = ?1 AND cleared_at IS NULL AND subject = ?2",
            params![ALERT_GUARD_CHANGED, job.to_string(), now],
        )?;
    }
    let version = expected + 1;
    let trail = Trail {
        notes: &c.notes,
        effects: &c.effects,
        close: &c.close,
    };
    record(tx, job, version, now, actor.by(), &trail)?;
    // 你親手停掉有人看的 AI 格子、做了 15 分鐘以上、沒被判過卡住：同一筆記一筆可能漏抓（條件全在 `note_miss`）。
    // 跟停掉同一筆：寫入被拒（版本號對不上）就一起不算。
    super::stall::note_miss(tx, now, job, actor, &trail)?;
    // 工作結束了：記它答過以後怎麼防沒有、結掉從「避免再犯」開成的那一筆。每條會結束的路都經過這裡。
    // 拿掉 tests/prevent_owed.rs 會紅。
    if let Some(state) =
        (c.state.as_ref()).filter(|j| matches!(j.status, Status::Done | Status::Cancelled))
    {
        prevent::ended(tx, now, job, state, c.merged_into)?;
    }
    Ok(Some((version, c.place, c.started)))
}

/// 去處、狀態種類、執行編號：分得出「真的往下走了」與「只改了標題、完成條件」。
type Seat3 = (String, Option<String>, Option<i64>);

fn seat_of(tx: &Transaction, job: JobId) -> Result<Option<Seat3>, StoreError> {
    let sql = "SELECT place, status, run FROM jobs WHERE id = ?1";
    let row = tx.query_row(sql, [job], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)));
    Ok(row.optional()?)
}

/// 把這次寫入的歷史、要做的事、每次執行的開列與收尾寫進去。`apply`、`move_job`、開工作三處共用。
pub(super) fn record(
    tx: &Transaction,
    job: JobId,
    version: i64,
    now: Millis,
    by: By,
    trail: &Trail,
) -> Result<(), StoreError> {
    let (notes, effects, close) = (trail.notes, trail.effects, trail.close);
    let last: i64 = tx.query_row(
        "SELECT coalesce(max(seq), 0) FROM history WHERE job_id = ?1",
        [job],
        |r| r.get(0),
    )?;
    for (seq, note) in (last + 1..).zip(notes) {
        tx.execute(
            "INSERT INTO history (job_id, seq, at, version, actor, note) \
             VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
            params![
                job,
                seq,
                now,
                version,
                by.as_str(),
                serde_json::to_string(note).map_err(json_error)?
            ],
        )?;
    }
    // 先收舊的那一列、再開新的（重派時同一格接著開下一個編號）。
    for c in close {
        // 改到 0 列不算錯：升級補列之前就結束的舊工作、有人手改過資料檔。
        tx.execute(
            "UPDATE runs SET ended_at = ?1, result = ?2, reason = ?3, returned = ?4 \
             WHERE job_id = ?5 AND run = ?6 AND ended_at IS NULL",
            params![now, c.result, c.reason, c.returned, job, sql_int(c.run)?],
        )?;
    }
    for note in notes {
        // 關卡停下也發編號，但不發 Entered：那不是一次執行，不開列。
        if let Note::Entered { step, run, entry }
        | Note::WakeStarted {
            step, run, entry, ..
        }
        | Note::WakeResumed { step, run, entry } = note
        {
            tx.execute(
                "INSERT INTO runs (job_id, run, step, entry, started_at) VALUES (?1, ?2, ?3, ?4, ?5)",
                params![job, sql_int(*run)?, sql_int(*step)?, entry, now],
            )?;
        }
    }
    for effect in effects {
        tx.execute(
            "INSERT INTO effects (job_id, effect, created_at) VALUES (?1, ?2, ?3)",
            params![job, serde_json::to_string(effect).map_err(json_error)?, now],
        )?;
    }
    Ok(())
}

/// 一格檢查寫成 `checks` 一列；同一次執行、同一個地方再寫一次就覆蓋。
fn write_checks(
    tx: &Transaction,
    now: Millis,
    job: JobId,
    run: u64,
    c: &super::said::CheckSaid,
) -> Result<(), StoreError> {
    let list = |v: &Vec<String>| serde_json::to_string(v).map_err(json_error);
    tx.execute(
        "INSERT OR REPLACE INTO checks \
         (job_id, run, place, total, red, skipped, flaky, at, head, full, script_changed, first_red, outcome, left_to) \
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14)",
        params![
            job,
            sql_int(run)?,
            c.place,
            c.total,
            list(&c.red)?,
            list(&c.skipped)?,
            list(&c.flaky)?,
            now,
            c.head,
            c.full,
            c.script_changed,
            c.first_red,
            c.outcome,
            c.left_to.as_ref().map(list).transpose()?,
        ],
    )?;
    Ok(())
}

/// 逐條結果寫進 `runs.returned` 的樣子。
fn judged_json(j: &Judged) -> serde_json::Value {
    let checks: Vec<_> = (j.checks.iter())
        .map(|c| {
            let mut one = serde_json::json!({"verdict": c.verdict, "evidence": c.evidence});
            // 沒有就不寫這一欄，跟加它之前存的一字不差。
            if let Some(b) = &c.by_checks {
                one["by_checks"] = serde_json::json!(b);
            }
            one
        })
        .collect();
    serde_json::json!({"version": j.version, "checks": checks})
}

/// AI 說不過的那次，逐條結果也留下來：停在那裡等你時，卡上看得到它判哪條沒過。
/// 版號或條數跟鎖住的不一樣就不寫（判的是舊的那份條件）。多一個 `said_failed`：停下的原因是它說不過，
/// 不是看不出來（`web/data/job.rs` 的 `stopped`）。歷史不記，〔做到好〕認的還是「過」那次的。
fn write_failed_judged(
    tx: &Transaction,
    job: JobId,
    run: i64,
    j: &Judged,
) -> Result<(), StoreError> {
    let state = parse_state(&load(tx, job)?)?;
    let same = (state.criteria.locked.as_ref())
        .is_some_and(|l| l.version == j.version && l.items.len() == j.checks.len());
    if !same {
        return Ok(());
    }
    let mut judged = judged_json(j);
    judged["said_failed"] = true.into();
    tx.execute(
        "UPDATE runs SET returned = ?1 WHERE job_id = ?2 AND run = ?3 AND returned IS NULL",
        params![
            serde_json::json!({ "judged": judged }).to_string(),
            job,
            run
        ],
    )?;
    Ok(())
}

/// 把一起交的文字、短句、示意圖寫進去。`run`、`result` 是這次收尾的那次執行與它算什麼（`closing`）。
///
/// - 事件被拒（編號換了、取消了）就什麼都不寫：`apply_in` 收下之後才叫這裡，同一筆交易。
/// - 那次執行算「過」或「不過」才寫（審查說不過時，全文也要留著給寫的那格看）；算「沒做完」不寫。
///   看收尾寫的結果、不看 AI 交的：交回的東西跟表對不上時，`decide` 會把「過」改判成沒做完。
/// - 講解（`EXPLAIN`）只有「過」才寫：AI 說過、逐條判定沒全達到的那次在這裡已經算不過。
/// - 示意圖與改完的畫面只有「過」才寫，不過的那次不佔版號；是哪一種照步驟表那一格的 `gives`，不看 AI 說的。
/// - 各種東西拆成一支一支寫（`write_ci_text`、`settle_at_end`、`write_texts`、`write_mockups`），先後照這裡的註解排。
fn write_said(
    tx: &Transaction,
    now: Millis,
    (job, fingerprint): (JobId, &str),
    (run, result): (u64, &str),
    said: &Said,
) -> Result<(), StoreError> {
    // 檢查結果排在「只存過與不過」那道之前：停下（broken）的兩種（第二次不穩、沒測到東西）最需要給人看那一列。
    // 拿掉這個順序 tests/run_checks.rs「第二次不穩停下看得到不穩清單」那列會紅。
    if let Said::Checks(c) = said {
        return write_checks(tx, now, job, run, c);
    }
    if result == "asked" {
        return match said {
            Said::Gave(gave) => write_asked(tx, now, (job, fingerprint), run, gave),
            Said::Words { .. } | Said::Checks(_) | Said::CiFiles(_) | Said::CiLog(_) => Ok(()),
        };
    }
    if !matches!(result, "passed" | "failed") {
        return Ok(());
    }
    let gave = match said {
        Said::Gave(gave) => Some(gave),
        Said::Words { runs } => return write_words(tx, job, runs),
        Said::Checks(_) => return Ok(()),
        Said::CiFiles(_) | Said::CiLog(_) => None,
    };
    let run = sql_int(run)?;
    let at: Option<(i64, i64)> = tx
        .query_row(
            "SELECT step, entry FROM runs WHERE job_id = ?1 AND run = ?2",
            params![job, run],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .optional()?;
    // 沒有那一列：升級補列之前就開始的、有人手改過資料檔。跟收尾改到 0 列一樣不算錯。
    let Some((step, entry)) = at else {
        return Ok(());
    };
    let table = frozen(tx, fingerprint)?.table;
    let at = usize::try_from(step)
        .ok()
        .and_then(|s| table.steps.get(s))
        .ok_or_else(|| StoreError::Db(format!("步驟表沒有第 {step} 格")))?;
    let id = at.id.as_str();
    let Some(gave) = gave else {
        return write_ci_text(tx, now, (job, run, id, entry), said, result);
    };
    if let ("failed", Some(j)) = (result, &gave.judged) {
        write_failed_judged(tx, job, run, j)?;
    }
    // 不過的也存：他說過的話跟程式改得對不對無關。要在 `pass_by_grant` 之前，這一筆分成還在談的才擋得到緊接著的自動過關。
    let kept = super::sorted::from_review(tx, now, job, &gave.sorted)?;
    // 不過的也存：合併之後才交接，不過的那次列的剩事一樣是真的。
    if at.gives_leftovers() {
        leftovers::save(tx, now, (job, run), result == "passed", gave)?;
    }
    if result == "passed" && prevent::asks_here(&table, at) {
        prevent::save(tx, now, (job, run), &table, gave.prevent.as_deref())?;
    }
    let settle = settle_at_end(tx, now, (job, run), (result, gave, &kept), &table)?;
    if result == "passed" && leftovers::first_ai(&table) == usize::try_from(step).ok() {
        leftovers::save_check(tx, job, entry == 1, gave.start_check.as_ref())?;
    }
    write_texts(
        tx,
        now,
        (job, run, id, entry),
        (result, gave),
        (&table, settle.as_ref()),
    )?;
    if result == "passed" && !gave.mockups.is_empty() {
        let kind = if at.gives_shots() { SHOTS } else { MOCKUP };
        write_mockups(tx, now, (job, run), gave, kind)?;
    }
    Ok(())
}

/// 沒有 AI 交件的收尾：卡上「程式算的改動」與檢查的紀錄。種類字不在 `TEXT_KINDS`：AI 交的走不到這裡，
/// 卡上「程式算的改動」只會是程式寫的。改動內容過了才寫，檢查的紀錄不過才寫。
fn write_ci_text(
    tx: &Transaction,
    now: Millis,
    (job, run, id, entry): (JobId, i64, &str, i64),
    said: &Said,
    result: &str,
) -> Result<(), StoreError> {
    let row = match (said, result) {
        (Said::CiFiles(body), "passed") => Some((CI_FILES, body)),
        (Said::CiLog(body), "failed") => Some((CI_LOG, body)),
        _ => None,
    };
    if let Some((kind, body)) = row {
        tx.execute(
            "INSERT INTO texts (job_id, run, kind, step, entry, body, sha, at) \
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)",
            params![job, run, kind, id, entry, body, sha256(body), now],
        )?;
    }
    Ok(())
}

/// 最後一格交的去處：先記一列；沒有看結論那一關的當場寫進去，有的等按〔收掉〕才寫（`apply_in`）。
/// 交接全文最後接一段寫去了哪裡（`write_texts`）。
/// 存不進去只記原因、不退整筆（`settle_wait.rs` 檔頭）。沒過、沒交去處回 `None`。
fn settle_at_end(
    tx: &Transaction,
    now: Millis,
    (job, run): (JobId, i64),
    (result, gave, kept): (&str, &super::said::Gave, &BTreeMap<usize, i64>),
    table: &Table,
) -> Result<Option<settle_wait::SettleDoneAtEnd>, StoreError> {
    if result != "passed" || gave.settled.is_empty() {
        return Ok(None);
    }
    let lost = settle_wait::wait(tx, now, (job, run), &gave.settled, (&gave.sorted, kept))?;
    let mut done = if conclusion::has_gate(table) {
        // 還沒寫：全文那段列收掉時會寫的行；這一格開始後編輯器先動過的，現在就標「沒寫」。按〔收掉〕才寫（`apply_in`）。
        let (written, skipped) = settle_wait::judge(tx, job, run)?.unwrap_or_default();
        settle_wait::SettleDoneAtEnd {
            written,
            skipped,
            refused: None,
        }
    } else {
        settle_wait::apply(tx, now, job, run)?
    };
    done.skipped.extend(lost);
    Ok(Some(done))
}

/// AI 交的文字與短句各寫一列。後面有查詞的格子要查這一格：先記「還沒查」，查過才給網頁。
fn write_texts(
    tx: &Transaction,
    now: Millis,
    (job, run, id, entry): (JobId, i64, &str, i64),
    (result, gave): (&str, &super::said::Gave),
    (table, settle): (&Table, Option<&settle_wait::SettleDoneAtEnd>),
) -> Result<(), StoreError> {
    // 資料檔對這兩種字不寫 CHECK，由這裡擋（`foreman_core::said` 檔頭）。
    let known = |list: &[&str], word: &str| {
        if list.contains(&word) {
            return Ok(());
        }
        Err(StoreError::Db(format!("不認得的文字或短句代號 {word}")))
    };
    let words = checks_words_of(table, id).next().map(|_| "waiting");
    for (kind, body) in &gave.texts {
        if kind == EXPLAIN || kind == OPINION {
            // 審不過的不留：退回重改後會再審、再寫一份。看法的題目同樣只有「過」才算交了。
            if result != "passed" {
                continue;
            }
        } else {
            known(TEXT_KINDS, kind)?;
        }
        let body = handoff_with_settle(tx, job, (kind, body), (table, settle))?;
        tx.execute(
            "INSERT INTO texts (job_id, run, kind, step, entry, body, sha, at, words) \
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)",
            params![job, run, kind, id, entry, body, sha256(&body), now, words],
        )?;
    }
    for (name, value) in &gave.lines {
        known(LINE_NAMES, name)?;
        tx.execute(
            "INSERT INTO lines (job_id, run, name, value, at, words) VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
            params![job, run, name, value.to_string(), now, words],
        )?;
    }
    Ok(())
}

/// 交接全文最後接「談定的事去了哪裡」：同一筆寫的，全文寫的跟實際一致；記的指紋是接好之後的。
/// 有看結論那一關的列的是 AI 交的、還沒寫進去（按〔收掉〕才寫），標題照說；其他種類的文字照原樣。
fn handoff_with_settle(
    tx: &Transaction,
    job: JobId,
    (kind, body): (&str, &str),
    (table, settle): (&Table, Option<&settle_wait::SettleDoneAtEnd>),
) -> Result<String, StoreError> {
    match settle {
        Some(done) if kind == HANDOFF => {
            let line = settled::line_of(tx, job)?;
            let title = if conclusion::has_gate(table) {
                "（你按〔收掉〕才算數）"
            } else {
                "（已經寫進去）"
            };
            Ok(format!(
                "{body}{}",
                settle_wait::section(done, line.as_deref(), title)
            ))
        }
        _ => Ok(body.to_owned()),
    }
}

/// 示意圖或截圖記一版。整版的指紋：每張的指紋照順序接起來再算一次（015 改版檔寫的算法）。
fn write_mockups(
    tx: &Transaction,
    now: Millis,
    (job, run): (JobId, i64),
    gave: &super::said::Gave,
    kind: &str,
) -> Result<(), StoreError> {
    let all: String = gave.mockups.iter().map(|m| m.sha.as_str()).collect();
    let images = serde_json::to_string(&gave.mockups).map_err(json_error)?;
    // 圖已經放在 mockups/<n>/（巡查先放檔再記帳）：版號對不上就整筆拒絕，不記一版找不到圖的。
    // 拿掉這個比對 tests/store_apply.rs「示意圖版號不對整筆拒絕」那列會紅。
    let next: i64 = tx.query_row(
        "SELECT coalesce(max(n), 0) + 1 FROM mockups WHERE job_id = ?1",
        [job],
        |r| r.get(0),
    )?;
    if let Some(n) = gave.mockup_n.filter(|n| *n != next) {
        return Err(StoreError::Db(format!(
            "示意圖放在第 {n} 版的位置，資料檔的下一版是第 {next} 版：不記"
        )));
    }
    tx.execute(
        "INSERT INTO mockups (job_id, n, run, images, sha, at, kind) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
        params![job, next, run, images, sha256(&all), now, kind],
    )?;
    Ok(())
}

/// AI 最短、最長給你多久回（小時）。AI 寫的期限夾在這中間（交回指揮線的第 1 題照甲先做）。
pub const DUE_MIN_HOURS: u32 = 12;
pub const DUE_MAX_HOURS: u32 = 168;

/// 收尾成 `asked` 的那次執行交的：題目各寫一列，短句只寫「在問什麼」「做了什麼」兩句。
/// 文字、示意圖不寫（AI 還沒交完）；刪掉的測試不寫（答完那次再交會列兩次，`read.rs` 逐次執行撈它）。
/// 兩句不標「還沒查黑話」：查詞那格在這一格後面，等你答題的期間走不到它，標了你就看不到它在問什麼。
/// 三步，順序不能換：
/// 1. 每題先全部判完、還沒寫任何一列：`picks::held_why` 有原因的一直等你（拿掉 `tests/store_picks.rs`「要你動手的題期限過了也不替你答」會紅）；
///    沒原因的再問 `picks::go_on`：照建議答、沿用你之前選的、或停下等你。先判完，數「這一步當場答過幾次」時才不會數到這次剛寫的列。
/// 2. 全部寫完（還沒答）。
/// 3. 能當場答的逐題走 `answer`（同一支答題入口）：`answer` 數「這次執行還剩幾題沒答」，邊寫邊答會在第一題就把 AI 叫起來、
///    第二題寫進一個已經換掉的執行（拿掉「先全寫完」`tests/store_picks.rs`「一題當場答一題等你」會紅）。
///
/// 讀不到這次執行或步驟表時不擋交題目，認不出在哪一格的一律等。
fn write_asked(
    tx: &Transaction,
    now: Millis,
    (job, fingerprint): (JobId, &str),
    run: u64,
    gave: &super::said::Gave,
) -> Result<(), StoreError> {
    let run = sql_int(run)?;
    let at = asked_at(tx, (job, fingerprint), run)?;
    for (name, value) in gave.lines.iter().filter(|(n, _)| n == "asks" || n == "did") {
        tx.execute(
            "INSERT INTO lines (job_id, run, name, value, at, words) VALUES (?1, ?2, ?3, ?4, ?5, NULL)",
            params![job, run, name, value.to_string(), now],
        )?;
    }
    let mut judged = Vec::with_capacity(gave.questions.len());
    for q in &gave.questions {
        let held = picks::held_why(at.as_ref().map(|(t, s, _)| (t, *s)), q);
        let go = match (held, &at) {
            (None, Some((_, step, entry))) => {
                picks::go_on(tx, job, run, (sql_int(*step)?, *entry), q)?
            }
            _ => picks::Go::Hold,
        };
        judged.push((held, go));
    }
    let mut written = Vec::with_capacity(judged.len());
    for (q, (held, go)) in gave.questions.iter().zip(judged) {
        let hours = q.due_hours.clamp(DUE_MIN_HOURS, DUE_MAX_HOURS);
        let due_at = now.saturating_add(i64::from(hours) * 3_600_000);
        let options = serde_json::to_string(&q.options).map_err(json_error)?;
        // `go_on` 判停下的（問太多次、你上次選的這次對不上或會動工作去向）`held_why` 存空的、`undoable` 存 0：
        // 不為這幾種加原因（CHECK 寫死七種），卡片只看 `undoable`。
        tx.execute(
            "INSERT INTO questions (job_id, run, question, default_answer, undoable, due_at, asked_at, options, context, \
             needs_you, held_why, why, redo) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13)",
            params![
                job,
                run,
                q.text,
                q.default,
                q.undoable && held.is_none() && go != picks::Go::Hold,
                due_at,
                now,
                options,
                q.context,
                q.needs_you,
                held.map(picks::Held::as_str),
                q.why,
                q.redo
            ],
        )?;
        written.push((tx.last_insert_rowid(), q, go));
    }
    for (id, q, go) in written {
        let (how, key) = match go {
            picks::Go::Hold => continue,
            picks::Go::Auto => (AnswerHow::Auto, q.default.clone()),
            picks::Go::Kept { key, from } => (AnswerHow::Kept { from }, key),
        };
        let a = Answer {
            job,
            question: id,
            key,
            how,
            text: None,
        };
        match record_answer(tx, now, &a) {
            Ok(_) => {}
            // 被拒（例如選到帶去向的選項）時什麼都沒寫：這題改成一直等你，交題目照收（工人收到拒絕不會重送，整筆失敗題目會丟）。
            // 只在那一列還沒答時改：答案已經寫進去才出錯的照樣往外丟，不留答了卻沒人叫 AI 的題。
            Err(StoreError::Refused(_)) if still_open(tx, id)? => {
                tx.execute("UPDATE questions SET undoable = 0 WHERE id = ?1", [id])?;
            }
            Err(e) => return Err(e),
        }
    }
    Ok(())
}

fn still_open(tx: &Transaction, id: i64) -> Result<bool, StoreError> {
    Ok(tx.query_row(
        "SELECT answer IS NULL FROM questions WHERE id = ?1",
        [id],
        |r| r.get(0),
    )?)
}

/// 交題目那次執行的步驟表、第幾格、第幾次進這一格。沒有那一列 `runs`（升級補列前的舊工作）、表讀不出來或沒有那一格給 `None`：
/// 交題目照收，由 `held_why` 當成認不出、一直等。
fn asked_at(
    tx: &Transaction,
    (job, fingerprint): (JobId, &str),
    run: i64,
) -> Result<Option<(Table, usize, i64)>, StoreError> {
    let at: Option<(i64, i64)> = tx
        .query_row(
            "SELECT step, entry FROM runs WHERE job_id = ?1 AND run = ?2",
            params![job, run],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .optional()?;
    let Some((step, entry)) = at.and_then(|(s, e)| Some((usize::try_from(s).ok()?, e))) else {
        return Ok(None);
    };
    // 只有表讀不回來算認不出；資料檔本身出錯照樣往上丟。
    let frozen = match frozen(tx, fingerprint) {
        Ok(f) => f,
        Err(StoreError::NoSuchSnapshot(_) | StoreError::BadSnapshot(_)) => return Ok(None),
        Err(e) => return Err(e),
    };
    Ok((step < frozen.table.steps.len()).then_some((frozen.table, step, entry)))
}

/// 資料檔裡的一題（寫答案前讀的那幾欄）。
struct QuestionAt {
    job: JobId,
    run: u64,
    text: String,
    options: String,
    default: String,
    undoable: bool,
    due_at: Option<Millis>,
    answered: bool,
    rediscuss: bool,
}

fn question_at(tx: &Transaction, id: i64) -> Result<Option<QuestionAt>, StoreError> {
    let row = tx
        .query_row(
            "SELECT job_id, run, question, coalesce(options, '[]'), default_answer, undoable, due_at, \
             answer IS NOT NULL, rediscuss_at IS NOT NULL FROM questions WHERE id = ?1",
            [id],
            |r| {
                Ok(QuestionAt {
                    job: r.get(0)?,
                    run: u64::try_from(r.get::<_, i64>(1)?).unwrap_or(0),
                    text: r.get(2)?,
                    options: r.get(3)?,
                    default: r.get(4)?,
                    undoable: r.get(5)?,
                    due_at: r.get(6)?,
                    answered: r.get(7)?,
                    rediscuss: r.get(8)?,
                })
            },
        )
        .optional()?;
    Ok(row)
}

/// 題目是這件工作現在這次執行問的、還沒答：工作在跑、編號一樣（移出本週、放棄後編號就對不上，舊題作廢）。
fn open_now(tx: &Transaction, job: JobId, id: i64) -> Result<(QuestionAt, Loaded), StoreError> {
    let not_now = || StoreError::Refused(Refusal::NotNow);
    let q = question_at(tx, id)?
        .filter(|q| q.job == job)
        .ok_or_else(not_now)?;
    let row = load(tx, job)?;
    let state = parse_state(&row)?;
    match state.status {
        Status::Running { run, .. } if run == q.run && !q.answered => Ok((q, row)),
        _ => Err(not_now()),
    }
}

/// 答一題。網頁〔選項〕到時送出、巡查到期照預設、命令列、測試直接答都走這裡；交題目當下程式答（`write_asked`）走 `record_answer`，
/// 驗與寫是同一套（在 `record_answer`）；先驗後寫在同一筆交易。
/// 驗：還沒答、是這件現在這次執行問的、`key` 在選項裡、（人按的）題目原文沒變。
/// 寫：答案、怎麼答的、誰、何時；版本號加一、歷史一筆 `QuestionAnswered`。這次執行的題全答完，
/// 同一筆送 `Event::Answered`（同一格換編號、叫 AI 接著做）——「全答完才叫 AI」只在這裡判，
/// 從哪個入口答都一樣（拿掉判斷 tests/store_questions.rs「答一題不叫 AI」會紅）。
fn answer(tx: &Transaction, now: Millis, a: &Answer) -> Result<Applied, StoreError> {
    // 交題目當下由程式答的兩種只由 `write_asked` 送（它叫 `record_answer`）：從別的入口送進來的不收，
    // `auto_at` 才只標真的當場答掉的題。擋在這裡，網頁 10 秒〔選項〕到時送出、巡查到期、命令列都經過。
    if matches!(a.how, AnswerHow::Auto | AnswerHow::Kept { .. }) {
        return Err(StoreError::Refused(Refusal::NotNow));
    }
    record_answer(tx, now, a)
}

/// `answer` 的本體，不擋怎麼答的：只有 `write_asked`（交題目當下程式答）直接叫，其他入口都走 `answer`。
fn record_answer(tx: &Transaction, now: Millis, a: &Answer) -> Result<Applied, StoreError> {
    let not_now = || StoreError::Refused(Refusal::NotNow);
    let (q, row) = open_now(tx, a.job, a.question)?;
    if a.text.as_ref().is_some_and(|t| *t != q.text) {
        return Err(not_now());
    }
    let option = options_of(&q.options)?
        .into_iter()
        .find(|o| o.key == a.key)
        .ok_or_else(not_now)?;
    // 程式替你答的（交題目當下照建議、沿用你之前選的）不替你暫停、等別件、不做：選到帶去向的不收，什麼都不寫。
    // `picks::go_on` 已先排除，這裡是答題本身守住（拿掉 `tests/store_picks.rs`「程式答的不選帶去向的」會紅）。
    let (auto_at, kept_from) = match a.how {
        AnswerHow::Auto => (Some(now), None),
        AnswerHow::Kept { from } => (Some(now), Some(from)),
        AnswerHow::Chosen(_) | AnswerHow::Default => (None, None),
    };
    if auto_at.is_some() && option.goes.is_some() {
        return Err(not_now());
    }
    let picked = option.text;
    let by = a.how.by();
    let changed = tx.execute(
        "UPDATE questions SET answer = ?2, answered_as = ?3, answered_by = ?4, answered_at = ?5, auto_at = ?6, \
         kept_from = ?7 WHERE id = ?1 AND answer IS NULL",
        params![
            a.question,
            a.key,
            a.how.column(),
            by.as_str(),
            now,
            auto_at,
            kept_from
        ],
    )?;
    if changed != 1 {
        return Err(not_now());
    }
    // 只數這次執行的題：上一次執行沒答的（移出本週前問的）不算，不然永遠剩一題、AI 叫不起來
    // （拿掉 `run = ?2` tests/store_questions.rs 的 `a_new_run_only_waits_for_its_own_questions` 會紅）。
    let left: i64 = tx.query_row(
        "SELECT count(*) FROM questions WHERE job_id = ?1 AND run = ?2 AND answer IS NULL",
        params![a.job, sql_int(q.run)?],
        |r| r.get(0),
    )?;
    let note = Note::QuestionAnswered {
        question: a.question,
        text: q.text,
        key: a.key.clone(),
        picked,
        how: a.how.history().to_string(),
        was: None,
    };
    // 不比版本號（帶現在的）：連答兩題時第一題送出就讓版本號加一；題目有沒有變上面已經比過原文。
    let actor = match by {
        By::Web => Actor::Web { seen: row.version },
        By::Cli => Actor::Cli { seen: row.version },
        By::Program => Actor::Program,
    };
    let computed = if left == 0 {
        walk(tx, &row, &Event::Answered { run: q.run }).map(|w| {
            let mut c = change_of(&row, w);
            c.notes.insert(0, note);
            c
        })
    } else {
        Ok(keep_change(&row, note))
    };
    let applied = checked(tx, now, a.job, actor, &row, computed)?;
    if left > 0 {
        // 還有題沒答，去向先不做；做不成的現在就不收。留到最後一題才說，那時這題已經改不了。
        let picked = (options_of(&q.options)?.into_iter()).find(|o| o.key == a.key);
        if let Some(goes) = picked.and_then(|o| o.goes)
            && let Some(on) = wait_on(a.job, goes)?
        {
            waits::possible(tx, a.job, &on)?;
        }
        return Ok(applied);
    }
    go_where(tx, now, (a.job, q.run, a.question), applied)
}

/// 改選要讀的那一題：程式答過（到期或當場照預設、沿用你之前選的，`answered_by = 'program'`）或改選過（`was` 有值）的才讀得到。
struct Repickable {
    run: u64,
    text: String,
    options: Vec<SaidOption>,
    answer: String,
    redo: Option<String>,
    /// AI 原本建議的 key（`default_answer`）：沿用你之前選的那題，原本的答案不是 AI 的建議，不能拿 `was` 或答案當。
    ai: String,
    /// 這列原本的答案：改選過的是 `was`，還沒改過的就是現在的答案。
    first: String,
    /// 這列原本是沿用你之前選的（`kept_from` 有值；改選過也照樣是）。
    kept: bool,
}

fn repickable(tx: &Transaction, job: JobId, id: i64) -> Result<Option<Repickable>, StoreError> {
    let row = tx
        .query_row(
            "SELECT run, question, coalesce(options, '[]'), answer, redo, default_answer, coalesce(was, answer), \
             kept_from IS NOT NULL FROM questions \
             WHERE id = ?1 AND job_id = ?2 AND answer IS NOT NULL \
             AND (answered_by = 'program' OR was IS NOT NULL)",
            params![id, job],
            |r| {
                Ok((
                    r.get::<_, i64>(0)?,
                    r.get::<_, String>(1)?,
                    r.get::<_, String>(2)?,
                    r.get::<_, String>(3)?,
                    r.get::<_, Option<String>>(4)?,
                    r.get::<_, String>(5)?,
                    r.get::<_, String>(6)?,
                    r.get::<_, bool>(7)?,
                ))
            },
        )
        .optional()?;
    let Some((run, text, options, answer, redo, ai, first, kept)) = row else {
        return Ok(None);
    };
    Ok(Some(Repickable {
        run: u64::try_from(run).unwrap_or(0),
        text,
        options: options_of(&options)?,
        answer,
        redo,
        ai,
        first,
        kept,
    }))
}

/// 改選那題時 `picks::where_to` 要的：工作現在的樣子、問那題那次執行在哪一格。只讀。
/// 同一句題目 AI 後來又問了一次、也答了的，較舊那列先擋掉（`picks::superseded`）：改了也沒人讀。
/// 後來又問、現在這次執行還在等你答的，也擋掉（`picks::asked_again_now`）：答了新那筆之後舊那筆照樣不能改，原因一樣寫改最新那筆。
/// `fixed`、`no_copy` 只有合併後改選另開（`repick_later.rs`）會查、會給；〔確定改選〕碰到另開那兩種一律不收，給 `None` 就好。
pub(super) fn repick_at(
    conn: &Connection,
    row: &Loaded,
    (q_id, q_run): (i64, u64),
    (job, table): (&Job, &Table),
    fixed: Option<&picks::Fixed>,
    no_copy: Option<&'static str>,
) -> Result<(picks::Can, bool), StoreError> {
    let merged: bool = conn.query_row(
        "SELECT EXISTS (SELECT 1 FROM prs WHERE job_id = ?1 AND state = 'merged')",
        [row.id],
        |r| r.get(0),
    )?;
    let q_step: Option<i64> = conn
        .query_row(
            "SELECT step FROM runs WHERE job_id = ?1 AND run = ?2",
            params![row.id, sql_int(q_run)?],
            |r| r.get(0),
        )
        .optional()?;
    // 沒有那一列（升級補列前的舊工作）當成步驟換過：認不出在哪一格就不給改。
    let q_step = q_step
        .and_then(|s| usize::try_from(s).ok())
        .unwrap_or(GONE_STEP);
    let left_now: i64 = match job.status {
        Status::Running { run, .. } => conn.query_row(
            "SELECT count(*) FROM questions WHERE job_id = ?1 AND run = ?2 AND answer IS NULL",
            params![row.id, sql_int(run)?],
            |r| r.get(0),
        )?,
        _ => 0,
    };
    // 合併過的也要擋：合併後改選另開（`repick_later.rs`）同一題問過兩次時，兩筆各自能另開一件
    // （拿掉 `superseded` 那道 `tests/store_repick_later.rs`「同一題問兩次」會紅；`asked_again_now` 那道合併過的情況沒有測試，
    // 它沒合併時的守法在 `tests/store_repick.rs`）。〔確定改選〕碰到合併過的本來就不收，原因不影響它。
    if picks::superseded(conn, row.id, q_id)? {
        return Ok((picks::Can::Not(picks::NEWER), merged));
    }
    if picks::asked_again_now(conn, row.id, q_id, job)? {
        return Ok((picks::Can::Not(picks::NEWER), merged));
    }
    let now = picks::Now {
        table,
        job,
        place: row.place,
        started: row.started,
        merged,
        left_now,
        fixed,
        no_copy,
    };
    Ok((picks::where_to(&now, q_step, q_run), merged))
}

impl Repickable {
    /// 選項 `key` 的字；選項裡沒有的（舊資料）照 key 原樣。
    fn text_of(&self, key: &str) -> String {
        (self.options.iter())
            .find(|o| o.key == key)
            .map_or_else(|| key.to_string(), |o| o.text.clone())
    }
}

/// 改選後要回到那一格重做時，給 AI 的那句。歷史的 `was` 寫這次改之前的答案（`was_text`）；這句比的是 AI 原本的建議
/// （改第二次以上時兩者不同）。沿用的那題原本是你之前選的、不是 AI 的建議，分開寫
/// （拿掉 `tests/store_repick.rs`「改選沿用的題」會紅）。
fn redo_note(q: &Repickable, key: &str, picked: &str, was_text: &str) -> String {
    let redo = (q.redo.as_deref())
        .map(|r| format!("，照這個重做{r}"))
        .unwrap_or_default();
    let text = &q.text;
    if q.kept && key == q.first {
        format!(
            "使用者把「{text}」這題改回他之前選的「{picked}」（中間改選過「{was_text}」）{redo}。"
        )
    } else if q.kept {
        let (first, ai) = (q.text_of(&q.first), q.text_of(&q.ai));
        format!(
            "使用者把「{text}」這題改成「{picked}」（原本沿用他之前選的「{first}」，你的建議是「{ai}」）{redo}。"
        )
    } else if key == q.ai {
        format!(
            "使用者把「{text}」這題改回你原本建議的「{picked}」（中間改選過「{was_text}」）{redo}。"
        )
    } else {
        let ai = q.text_of(&q.ai);
        format!("使用者把「{text}」這題改成「{picked}」（原本照你的建議是「{ai}」）{redo}。")
    }
}

/// 改選一題（網頁〔確定改選〕）：先驗後寫在同一筆交易，任何一步不過整筆不寫。
/// 驗：題是這件的、照預設答過或改選過、畫面看到的答案跟資料檔一樣（不一樣回畫面過期）、`key` 在選項裡且不同、
/// `picks::where_to` 說能改（不能改回 `NotNow`，原因只給畫面）。
/// 寫：答案換成 `key`（`answered_as` 改成 `chosen`、`was` 只在第一次改時寫原本的）、歷史一筆 `QuestionAnswered`（`how` 是 `chosen`，
/// 帶 `was`），讀「使用者說過什麼」的幾處照現在的條件就收得到。要回到那一格的同一筆送 `Event::Redo`（在跑的叫停）；
/// 停在合併那關或合併那格沒做完的，照 `apply_in` 的順序收回〔做到好〕／〔合併〕同意（`grant::sent_back`）。
/// 選到帶去向的：回到那一格或還沒輪到的，同一筆照去向做（做不成整筆退掉，答案也不改）；同一次執行的等那次最後一題答完（`go_where`）。
fn repick(
    tx: &Transaction,
    now: Millis,
    (job, id): (JobId, i64),
    key: &str,
    now_key: &str,
) -> Result<Applied, StoreError> {
    let not_now = || StoreError::Refused(Refusal::NotNow);
    let q = repickable(tx, job, id)?.ok_or_else(not_now)?;
    let row = load(tx, job)?;
    if q.answer != now_key {
        return Err(StoreError::Stale {
            job,
            current: row.version,
            seen: row.version,
        });
    }
    let picked = (q.options.iter())
        .find(|o| o.key == key)
        .ok_or_else(not_now)?;
    if key == q.answer {
        return Err(not_now());
    }
    let was_text = q.text_of(&q.answer);
    let (table, state) = thaw(tx, &row)?;
    let (can, _) = repick_at(tx, &row, (id, q.run), (&state, &table), None, None)?;
    let changed = tx.execute(
        "UPDATE questions SET answer = ?2, answered_as = 'chosen', answered_by = 'web', answered_at = ?3, \
         was = coalesce(was, answer) WHERE id = ?1 AND answer = ?4",
        params![id, key, now, now_key],
    )?;
    if changed != 1 {
        return Err(not_now());
    }
    let note = Note::QuestionAnswered {
        question: id,
        text: q.text.clone(),
        key: key.to_string(),
        picked: picked.text.clone(),
        how: "chosen".to_string(),
        was: Some(was_text.clone()),
    };
    let actor = Actor::Web { seen: row.version };
    let (computed, sent_back) = match &can {
        // 合併、收尾、做完的改選另開一件，走 `repick_later.rs`，這裡不收。
        picks::Can::Not(_) | picks::Can::Elsewhere(_) | picks::Can::Fixed(_) => {
            return Err(not_now());
        }
        picks::Can::Redo(to) => {
            let event = Event::Redo {
                to: *to,
                note: redo_note(&q, key, &picked.text, &was_text),
            };
            let sent_back = grant::sent_back(tx, &row, &event)?;
            let computed = walk(tx, &row, &event).map(|w| {
                let mut c = change_of(&row, w);
                c.notes.insert(0, note);
                c.notes
                    .extend(sent_back.map(|what| grant::granted(what, false)));
                c
            });
            (computed, sent_back)
        }
        picks::Can::Keep(_) => (Ok(keep_change(&row, note)), None),
    };
    let applied = checked(tx, now, job, actor, &row, computed)?;
    if let Some(what) = sent_back {
        grant::take_back(tx, now, job, actor, what)?;
    }
    let Some(goes) = picked.goes.clone() else {
        return Ok(applied);
    };
    match can {
        // 同一次執行：那次最後一題答完 `go_where` 會看到它；做不成的現在就不收（同 `answer`）。
        picks::Can::Keep(picks::Keep::SameRun) => {
            if let Some(on) = wait_on(job, goes)? {
                waits::possible(tx, job, &on)?;
            }
            Ok(applied)
        }
        _ => go(
            tx,
            now,
            (job, id, false),
            (goes, &picked.text, "web"),
            applied,
        ),
    }
}

/// 只記歷史、不動狀態的那種寫入（答一題還有別題沒答、改選只換答案）。
fn keep_change(row: &Loaded, note: Note) -> Change {
    Change {
        state: None,
        place: row.place,
        place_since: row.place_since,
        started: row.started,
        dropped_reason: None,
        merged_into: None,
        title: None,
        stream: None,
        brief: None,
        notes: vec![note],
        effects: Vec::new(),
        close: Vec::new(),
        fingerprint: None,
        work_type: None,
        waiting_since: None,
        grasp: None,
        seat: Seat::Keep,
    }
}

/// 去向是等待的，換成在等什麼；暫停、不做是 `None`。
fn wait_on(job: JobId, goes: Goes) -> Result<Option<WaitOn>, StoreError> {
    Ok(Some(match goes {
        Goes::End | Goes::Pause => return Ok(None),
        Goes::Outside { what } => WaitOn::Outside(what),
        Goes::Notice { what } => WaitOn::Notice(what),
        Goes::Job { job } => WaitOn::Job(job),
        Goes::Date { date } => match crate::taipei::midnight(&date) {
            Some(at) => WaitOn::Date(at),
            None => {
                let why = format!("日期「{date}」讀不懂");
                return Err(StoreError::WaitRefused { job, why });
            }
        },
    }))
}

fn options_of(json: &str) -> Result<Vec<SaidOption>, StoreError> {
    serde_json::from_str(json).map_err(json_error)
}

/// 這次執行的題都答完了（`last` 是剛答的那題）：選的選項寫了去向（等待、暫停、不做）就照做，跟寫答案同一筆；做不成整筆退掉，答案也不存。
/// 好幾題都寫了：不做先於暫停、暫停先於等待，同一種取先問的那題。都沒寫就照 `applied` 交回 AI。
/// 剛排好的那次叫 AI 不用收：停下之後執行編號對不上，巡查會丟掉。
fn go_where(
    tx: &Transaction,
    now: Millis,
    (job, run, last): (JobId, u64, i64),
    applied: Applied,
) -> Result<Applied, StoreError> {
    let sql = "SELECT id, coalesce(options, '[]'), answer, answered_by FROM questions \
         WHERE job_id = ?1 AND run = ?2 AND answer IS NOT NULL ORDER BY id";
    let mut stmt = tx.prepare_cached(sql)?;
    let rows = stmt.query_map(params![job, sql_int(run)?], |r| {
        Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?))
    })?;
    let mut all = Vec::new();
    for row in rows {
        let (id, options, key, by): (i64, String, String, String) = row?;
        let picked = options_of(&options)?.into_iter().find(|o| o.key == key);
        if let Some((goes, text)) = picked.and_then(|o| Some((o.goes?, o.text))) {
            all.push((id, goes, text, by));
        }
    }
    let first = all.into_iter().min_by_key(|(_, goes, ..)| match goes {
        Goes::End => 0,
        Goes::Pause => 1,
        Goes::Outside { .. } | Goes::Notice { .. } | Goes::Date { .. } | Goes::Job { .. } => 2,
    });
    let Some((question, goes, picked, by)) = first else {
        return Ok(applied);
    };
    go(
        tx,
        now,
        (job, question, question != last),
        (goes, &picked, &by),
        applied,
    )
}

/// 照一個去向做（暫停、不做、等待）。`lenient` 是早先答的那題：收下之後才變成等不了的交回 AI，不拒收。
/// 最後一題答完（`go_where`）與改選（`repick`）共用。
fn go(
    tx: &Transaction,
    now: Millis,
    (job, question, lenient): (JobId, i64, bool),
    (goes, picked, by): (Goes, &str, &str),
    applied: Applied,
) -> Result<Applied, StoreError> {
    let picked = picked.to_string();
    let row = load(tx, job)?;
    // 記成選那個答案的人做的：最後一題可能是到期由程式照預設答的。
    let actor = actor_of(By::parse(by).unwrap_or(By::Program), row.version);
    match goes {
        Goes::End => {
            // 先標成送出：放棄會把還在等 10 秒的選擇記成被復原，可是這個就是照它做的。
            tx.execute(
                "UPDATE held SET ended = 'sent', ended_at = ?2 WHERE slot = ?1 AND ended IS NULL",
                params![format!("question:{question}"), now],
            )?;
            let change = drop_change(now, &row, &parse_state(&row)?, picked, None);
            return checked(tx, now, job, actor, &row, change);
        }
        Goes::Pause => {
            let change = plan_move(tx, now, &row, &Move::To(super::Shelf::Paused));
            return checked(tx, now, job, actor, &row, change);
        }
        _ => {}
    }
    let Some(on) = wait_on(job, goes)? else {
        return Ok(applied);
    };
    // 他選之前條件就到了：不用等，交回 AI。
    if waits::met(tx, now, &on)? == Waited::Done {
        return Ok(applied);
    }
    match waits::set(tx, now, job, actor, &on, Some(&picked)) {
        // 早先答的那題收下之後才變成等不了（例如等的那件被放棄）：它改不了了，拒收最後這題會永遠卡著，交回 AI。
        Err(StoreError::WaitRefused { .. }) if lenient => Ok(applied),
        other => other,
    }
}

/// 這題有沒有還在等 10 秒的〔選項〕，或剛被〔復原〕、送不出去（給人改選的那 1 分鐘內）。
fn held_on(tx: &Transaction, question: i64, now: Millis) -> Result<bool, StoreError> {
    let n: i64 = tx.query_row(
        "SELECT count(*) FROM held WHERE slot = ?1 AND (ended IS NULL \
         OR (ended IN ('undone', 'refused') AND ended_at > ?2))",
        params![
            format!("question:{question}"),
            now.saturating_sub(RECHOOSE_MS)
        ],
        |r| r.get(0),
    )?;
    Ok(n > 0)
}

/// AI 問的題的寫入：開交易 → 驗 → 寫 → 提交。
pub(super) fn question(
    conn: &mut Connection,
    now: Millis,
    w: &QuestionWrite,
) -> Result<QuestionDone, StoreError> {
    let tx = conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
    let done = match w {
        QuestionWrite::Answer(a) => QuestionDone::Answered(Box::new(answer(&tx, now, a)?)),
        QuestionWrite::Rediscuss { job, question, on } => {
            let (_, row) = open_now(&tx, *job, *question)?;
            // 還在等 10 秒送出的題：那個選擇幾秒內就會送出，這時再討論沒有意義，回畫面過期。
            let waiting: i64 = tx.query_row(
                "SELECT count(*) FROM held WHERE slot = ?1 AND ended IS NULL",
                [format!("question:{question}")],
                |r| r.get(0),
            )?;
            if waiting > 0 {
                return Err(StoreError::Stale {
                    job: *job,
                    current: row.version,
                    seen: row.version,
                });
            }
            let at = on.then_some(now);
            tx.execute(
                "UPDATE questions SET rediscuss_at = ?2 WHERE id = ?1",
                params![question, at],
            )?;
            QuestionDone::Kept {
                version: row.version,
            }
        }
        QuestionWrite::Repick {
            job,
            question,
            key,
            now_key,
        } => QuestionDone::Answered(Box::new(repick(&tx, now, (*job, *question), key, now_key)?)),
        QuestionWrite::Due { job, question, now } => {
            let now = *now;
            let Ok((q, row)) = open_now(&tx, *job, *question) else {
                return Ok(QuestionDone::Nothing);
            };
            // 放著等的時候期限不走：回來時才往後推（`waits.rs`）。
            let waiting = waits::wait_of(&tx, *job)?.is_some();
            // 預設的選項寫了去向：沒人按，不能自己結束或收起來，留著等人（AI 交題時就會退，這裡擋手改的）。
            let moves =
                (options_of(&q.options)?.iter()).any(|o| o.key == q.default && o.goes.is_some());
            let due = q.due_at.is_some_and(|at| at <= now) && !q.rediscuss && !waiting && !moves;
            if !due {
                QuestionDone::Nothing
            } else if q.undoable {
                if held_on(&tx, *question, now)? {
                    QuestionDone::Nothing
                } else {
                    let a = Answer {
                        job: *job,
                        question: *question,
                        key: q.default,
                        how: AnswerHow::Default,
                        text: None,
                    };
                    QuestionDone::Answered(Box::new(answer(&tx, now, &a)?))
                }
            } else {
                // 退不掉的到期：晚點提醒是在期限之前按的就清掉（卡回到等你清單），只清一次——
                // 之後再按，按的時間在期限之後，不會再被清（交回指揮線的第 3 題照甲先做）。
                let cleared = tx.execute(
                    "DELETE FROM snoozes WHERE job_id = ?1 AND pressed_at < ?2",
                    params![job, q.due_at],
                )?;
                if cleared == 1 {
                    QuestionDone::Kept {
                        version: row.version,
                    }
                } else {
                    QuestionDone::Nothing
                }
            }
        }
    };
    tx.commit()?;
    Ok(done)
}

/// 查詞的結論：每次執行交的文字與短句各自改，不用查的（空的）不動。
fn write_words(tx: &Transaction, job: JobId, runs: &[(u64, bool)]) -> Result<(), StoreError> {
    for (run, passed) in runs {
        let words = if *passed { "passed" } else { "failed" };
        let run = sql_int(*run)?;
        tx.execute(
            "UPDATE texts SET words = ?1 WHERE job_id = ?2 AND run = ?3 AND words IS NOT NULL",
            params![words, job, run],
        )?;
        tx.execute(
            "UPDATE lines SET words = ?1 WHERE job_id = ?2 AND run = ?3 AND words IS NOT NULL",
            params![words, job, run],
        )?;
    }
    Ok(())
}

pub(super) fn sha256(text: &str) -> String {
    foreman_core::snapshot::fingerprint(text.as_bytes())
}

/// 編號、格子序號存成 SQLite 的整數。超過範圍只會是手改過的工作，當資料檔的錯回出去。
pub(super) fn sql_int<T: TryInto<i64> + Copy + std::fmt::Display>(n: T) -> Result<i64, StoreError> {
    n.try_into()
        .map_err(|_| StoreError::Db(format!("{n} 超過資料檔整數的範圍")))
}

/// 標一筆要做的事做完。只改 effects：jobs 不動，版本號不加。已經標過的不改時間、照樣回 Ok。
pub(super) fn mark_done(conn: &Connection, now: Millis, id: EffectId) -> Result<(), StoreError> {
    let n = conn.execute(
        "UPDATE effects SET done_at = coalesce(done_at, ?1) WHERE id = ?2",
        params![now, id],
    )?;
    if n == 1 {
        Ok(())
    } else {
        Err(StoreError::NoSuchEffect(id))
    }
}

/// 轉 JSON 失敗只會是程式自己的型別寫錯，當資料檔的錯回出去。
pub(super) fn json_error(e: serde_json::Error) -> StoreError {
    StoreError::Db(e.to_string())
}

/// 換版的一列 `job_switches` 要寫的東西（換過去與換回共用）。
struct SwitchRow<'a> {
    job: JobId,
    to_fp: &'a str,
    seen_after: i64,
    rows: &'a str,
    how: &'static str,
    back_to: Option<&'a str>,
    why: &'a str,
    by: By,
}

/// 記一筆換版紀錄，回它的編號。`from_*`、`seen_before` 取換之前那一列。
fn record_switch(
    tx: &Transaction,
    now: Millis,
    row: &Loaded,
    w: &SwitchRow,
) -> Result<i64, StoreError> {
    tx.execute(
        "INSERT INTO job_switches (job_id, from_fp, to_fp, seen_before, seen_after, from_state, \
         from_waiting_since, rows, how, back_to, why, actor, at) \
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13)",
        params![
            w.job,
            row.fingerprint,
            w.to_fp,
            row.version,
            w.seen_after,
            row.state,
            row.waiting_since,
            w.rows,
            w.how,
            w.back_to,
            w.why,
            w.by.as_str(),
            now
        ],
    )?;
    Ok(tx.last_insert_rowid())
}

/// 寫入只看 `by`；人按的版本號已經在換版那一層比過。
fn actor_of(by: By, seen: i64) -> Actor {
    match by {
        By::Web => Actor::Web { seen },
        By::Cli => Actor::Cli { seen },
        By::Program => Actor::Program,
    }
}

/// 換到同一張表的另一版。照順序：讀出 → 比修改次數（程式送的也比）→ 讀兩份表 → 巡查還沒開完的子工作不收
/// → `switch::plan`（做不到就不收，什麼都不寫）→ 退回的連走 → 改每次執行與子工作的格子序號 → 寫 → 記紀錄。
pub(super) fn switch_table(
    conn: &mut Connection,
    now: Millis,
    act: &SwitchAct,
) -> Result<Applied, StoreError> {
    let tx = conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
    let (applied, _) = switch_in(&tx, now, act)?;
    tx.commit()?;
    Ok(applied)
}

/// `switch_table` 寫進外面開好的交易、不提交，另回這筆換版紀錄的編號（改版工作記在它換的那件上）。
/// 回錯時不保證交易裡什麼都沒寫（改每次執行的序號在比修改次數之後）：外面要丟掉整筆或退回存檔點。
#[expect(
    clippy::too_many_lines,
    reason = "換步驟表的檢查與寫入在同一筆交易，照順序看才知道哪一步之後不能回頭"
)]
fn switch_in(tx: &Transaction, now: Millis, act: &SwitchAct) -> Result<(Applied, i64), StoreError> {
    let row = load(tx, act.job)?;
    let stale = StoreError::Stale {
        job: act.job,
        current: row.version,
        seen: act.seen,
    };
    if act.seen != row.version {
        return Err(stale);
    }
    // 拿到編輯器改的不換：改版逐件換（`apply_items`）也經過這裡，換不過去照記「換不過去：原因」。
    loan::not_lent(tx, act.job)?;
    let old = frozen(tx, &row.fingerprint)?;
    let job = parse_state(&row)?;
    let name = old.table.name.clone();
    let to_fp: Option<String> = tx
        .query_row(
            "SELECT fingerprint FROM table_versions WHERE name = ?1 AND version = ?2",
            params![name, act.to],
            |r| r.get(0),
        )
        .optional()?;
    let to_fp = to_fp.ok_or(StoreError::NoSuchVersion {
        name,
        version: act.to,
    })?;
    let new = frozen(tx, &to_fp)?;
    let refuse = |problems: Vec<String>| StoreError::SwitchRefused {
        job: act.job,
        problems,
    };
    if let Some(count) = leftovers::stuck_on(tx, act.job, &new.table)? {
        return Err(refuse(vec![no_wrap_up(count)]));
    }
    // 巡查還沒開完的這一批子工作：那筆要做的事帶的是舊序號，換了就對不上、再也開不出來。
    if let Status::WaitingChildren { run, .. } = job.status
        && pending_children(tx, act.job, run)?
    {
        return Err(refuse(vec![
            "巡查還沒開完這一批子工作，等它開好再換".to_string(),
        ]));
    }
    let (how, how_name, back_to) = match &act.how {
        SwitchHow::MoveOn => (How::MoveOn, SWITCH_HOWS[0], None),
        SwitchHow::MoveBack { to } => (
            How::MoveBack {
                to: to.clone(),
                why: act.why.as_str().to_string(),
            },
            SWITCH_HOWS[1],
            Some(to.as_str()),
        ),
    };
    // 「換法要能執行才寫」靠這一段，跟寫入同一個函式、同一筆交易。
    let mut plan = switch::plan(&job, &old, &new, &how)
        .map_err(|p| refuse(p.iter().map(ToString::to_string).collect()))?;
    // 換回過的格子做過幾次接著算（換回紀錄 `rows` 的 `entries`）。一定在連走之前：退回那格時「第幾次進格」
    // 是連走那一步加一並寫進「叫 AI 做」那筆要做的事，補在後面就沒用。
    for (name, n) in undone_entries(tx, act.job)? {
        if let Some(i) = new.table.steps.iter().position(|s| s.id == name) {
            let e = plan.job.entries.entry(i).or_default();
            *e = (*e).max(n);
        }
    }
    let step = back_to.and_then(|t| new.table.steps.iter().position(|s| s.id == t));
    let mut d = Decision {
        job: plan.job,
        notes: vec![Note::TableSwitched {
            from: row.fingerprint.clone(),
            to: to_fp.clone(),
            how: how_name.to_string(),
            step,
            why: act.why.as_str().to_string(),
        }],
        effects: Vec::new(),
    };
    // 退回的跟關卡退回一樣，能往下走就連走（退回關卡停在那關，退回 AI 格開始跑）；照新版接著走狀態不動。
    let keep_waiting = match act.how {
        SwitchHow::MoveOn => Some(row.waiting_since),
        SwitchHow::MoveBack { .. } => {
            d = walk_on(&new.table, d, place::may_go(row.place, row.started))?;
            None
        }
    };
    let rows = renumber(tx, now, act.job, &plan.steps, None)?;
    let change = Change {
        state: Some(d.job.clone()),
        place: row.place,
        place_since: row.place_since,
        started: row.started,
        dropped_reason: None,
        merged_into: None,
        title: None,
        stream: None,
        brief: None,
        notes: d.notes,
        effects: d.effects,
        close: Vec::new(),
        fingerprint: Some(to_fp.clone()),
        work_type: new.table.work_type.map(NewType::Fill),
        waiting_since: keep_waiting,
        grasp: None,
        seat: Seat::Keep,
    };
    let actor = actor_of(act.by, act.seen);
    let (version, place, started) =
        write(tx, now, act.job, row.version, actor, change)?.ok_or(stale)?;
    let w = SwitchRow {
        job: act.job,
        to_fp: &to_fp,
        seen_after: version,
        rows: &rows,
        how: how_name,
        back_to,
        why: act.why.as_str(),
        by: act.by,
    };
    let id = record_switch(tx, now, &row, &w)?;
    let applied = Applied {
        version,
        job: d.job,
        place,
        started,
    };
    // 換過去就停在收尾、剩下的事都處理完了：同一筆過，不然沒有別的事會再推它。
    let passed = leftovers::pass_if_settled(tx, now, act.job)?;
    Ok((passed.unwrap_or(applied), id))
}

/// 換版、換回時還有剩下的事沒處理，那一版卻沒有收尾關卡。
fn no_wrap_up(count: i64) -> String {
    format!("還有 {count} 件剩下的事沒處理，那一版沒有收尾關卡，換過去就結束不了")
}

/// 這一次執行的「開子工作」那筆要做的事還沒做完。
fn pending_children(tx: &Transaction, job: JobId, run: u64) -> Result<bool, StoreError> {
    let mut stmt =
        tx.prepare("SELECT effect FROM effects WHERE job_id = ?1 AND done_at IS NULL")?;
    let open = stmt
        .query_map([job], |r| r.get::<_, String>(0))?
        .collect::<Result<Vec<_>, _>>()?;
    Ok(open.iter().any(
        |e| matches!(serde_json::from_str(e), Ok(Effect::OpenChildren { run: r, .. }) if r == run),
    ))
}

/// 換版時另一版沒有的格子（換過去時舊版才有、換回時新版才有），執行那一列的序號改成這個數加原序號：
/// 不跟另一版同序號的另一格撞（`worker/watch.rs` 的 `seen` 用相等比，撞了那格的 AI 會收到「上一次做到一半」的提醒）。
/// `runs.step` 沒有上限檢查；讀它的地方超出範圍都照「第 N 格」印，不會壞。README「每次執行」寫明。
pub(super) const GONE_STEP: usize = 10_000;

/// 照「舊序號→新序號」改這件的每次執行與它開過的子工作。回改了哪些（`rows` 那一欄）。
/// 每次執行：對不到的格子改成 `GONE_STEP` 加原序號（已經讓開過的不再動），換過去、換回同一條規則。
/// 換過去（`undo_after` 是 `None`）：改全部執行與子工作；子工作的 `parent_step` 對不到的不改（目前沒有畫面用到它）。
/// 換回（`Some(after)`）：只改編號大於 `after` 的執行（換過去之後新開的），子工作不碰（換過去之後開過子工作的不收）。
/// 子工作那一列改了就要加修改次數（資料檔擋）；刻意只通知大工作，不另通知子工作。
fn renumber(
    tx: &Transaction,
    now: Millis,
    job: JobId,
    map: &BTreeMap<usize, usize>,
    undo_after: Option<u64>,
) -> Result<String, StoreError> {
    let moved = |step: i64| {
        let old = usize::try_from(step).ok()?;
        let new = match map.get(&old) {
            Some(n) => *n,
            // 已經讓開過的不再動。
            None if old >= GONE_STEP => return None,
            // 另一版沒有這格：讓開，不跟另一版同序號的格子撞。
            None => GONE_STEP + old,
        };
        (new != old).then_some(sql_int(new)).transpose().ok()?
    };
    // 子工作的 `parent_step` 對不到的照舊不改（README「每次執行」寫明）。
    let moved_child = |step: i64| {
        let old = usize::try_from(step).ok()?;
        let new = *map.get(&old)?;
        (new != old).then_some(sql_int(new)).transpose().ok()?
    };
    let mut runs = Vec::new();
    let mut stmt = tx.prepare("SELECT run, step FROM runs WHERE job_id = ?1 AND run > ?2")?;
    let after = sql_int(undo_after.unwrap_or(0))?;
    let all = stmt
        .query_map(params![job, after], |r| {
            Ok((r.get::<_, i64>(0)?, r.get::<_, i64>(1)?))
        })?
        .collect::<Result<Vec<_>, _>>()?;
    for (run, step) in all {
        if let Some(new) = moved(step) {
            tx.execute(
                "UPDATE runs SET step = ?1 WHERE job_id = ?2 AND run = ?3",
                params![new, job, run],
            )?;
            runs.push([run, step, new]);
        }
    }
    let mut children = Vec::new();
    if undo_after.is_some() {
        return Ok(serde_json::json!({ "runs": runs, "children": children }).to_string());
    }
    let mut stmt = tx.prepare(
        "SELECT id, parent_step FROM jobs WHERE parent_job = ?1 AND parent_step IS NOT NULL",
    )?;
    let all = stmt
        .query_map([job], |r| Ok((r.get::<_, i64>(0)?, r.get::<_, i64>(1)?)))?
        .collect::<Result<Vec<_>, _>>()?;
    for (child, step) in all {
        if let Some(new) = moved_child(step) {
            set_parent_step(tx, now, child, new)?;
            children.push([child, step, new]);
        }
    }
    Ok(serde_json::json!({ "runs": runs, "children": children }).to_string())
}

fn set_parent_step(
    tx: &Transaction,
    now: Millis,
    child: JobId,
    step: i64,
) -> Result<(), StoreError> {
    tx.execute(
        "UPDATE jobs SET parent_step = ?1, version = version + 1, updated_at = ?2 WHERE id = ?3",
        params![step, now, child],
    )?;
    Ok(())
}

/// 換回最後那次換版。照順序：讀出 → 比修改次數 → 找最後一筆換版紀錄（已經換回、或它本身就是換回的不收）
/// → 換過去之後沒動過（修改次數等於那筆的 `seen_after`，而且沒有編號比換之前大的執行與子工作）
/// → 每次執行與子工作的格子序號改回 → 寫回換之前的指紋、狀態、從何時開始等你 → 記一筆換回並標原紀錄。
pub(super) fn switch_back(
    conn: &mut Connection,
    now: Millis,
    act: &SwitchBack,
) -> Result<Applied, StoreError> {
    let tx = conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
    let row = load(&tx, act.job)?;
    let stale = StoreError::Stale {
        job: act.job,
        current: row.version,
        seen: act.seen,
    };
    if act.seen != row.version {
        return Err(stale);
    }
    loan::not_lent(&tx, act.job)?;
    type Last = (
        i64,
        String,
        i64,
        String,
        Option<Millis>,
        String,
        String,
        Option<i64>,
    );
    let last: Option<Last> = tx
        .query_row(
            "SELECT id, from_fp, seen_after, from_state, from_waiting_since, rows, how, undone_by \
             FROM job_switches WHERE job_id = ?1 ORDER BY id DESC LIMIT 1",
            [act.job],
            |r| Last::try_from(r),
        )
        .optional()?;
    let no = StoreError::NoSwitch { job: act.job };
    let (id, from_fp, seen_after, from_state, from_waiting, rows, how, undone) =
        last.ok_or(no.clone())?;
    if how == SWITCH_HOWS[2] || undone.is_some() {
        return Err(no);
    }
    let bad = |detail: String| StoreError::BadState {
        job: act.job,
        detail,
    };
    let mut before: Job = serde_json::from_str(&from_state).map_err(|e| bad(e.to_string()))?;
    before.plan_held = row.held;
    // 換過去之後開始做過任何一格就不收：在新版做過的事抹不乾淨。叫 AI、跑程式、開子工作
    // 那格一進去就開一列執行，所以只查 runs，不另查子工作與對外動作紀錄。
    let last_run = sql_int(before.last_run)?;
    let since: i64 = tx.query_row(
        "SELECT count(*) FROM runs WHERE job_id = ?1 AND run > ?2",
        params![act.job, last_run],
        |r| r.get(0),
    )?;
    if row.version != seen_after || since > 0 {
        let old: Option<i64> = tx
            .query_row(
                "SELECT version FROM table_versions WHERE fingerprint = ?1 LIMIT 1",
                [&from_fp],
                |r| r.get(0),
            )
            .optional()?;
        return Err(StoreError::SwitchMoved { job: act.job, old });
    }
    let d = Decision {
        job: before,
        notes: Vec::new(),
        effects: Vec::new(),
    };
    let p = PutBack {
        id,
        from_fp: &from_fp,
        rows: &rows,
        record_rows: &rows,
        d,
        close: Vec::new(),
        waiting_since: from_waiting,
        why: act.why.as_str(),
        by: act.by,
        seen: act.seen,
    };
    let applied = put_back(&tx, now, &row, p)?;
    tx.commit()?;
    Ok(applied)
}

/// 換回要寫的東西（`switch_back` 與 `undo_upgrade` 共用 `put_back`）。
struct PutBack<'a> {
    /// 被換回的那筆換版紀錄。
    id: i64,
    /// 換之前那份凍結內容的指紋。
    from_fp: &'a str,
    /// 被換回那筆的 `rows`：換過去時改過序號的每次執行與子工作，照它改回。
    rows: &'a str,
    /// 這筆換回紀錄自己要記的 `rows`。
    record_rows: &'a str,
    /// 換回之後的狀態，與要記的歷史（`TableSwitched` 由 `put_back` 加在最前面）、要做的事。
    d: Decision,
    close: Vec<Close>,
    waiting_since: Option<Millis>,
    why: &'a str,
    by: By,
    seen: i64,
}

/// 換回不准退到合併前：現在已經走過做了就回不去的格子（`switch::passed_one_way`），換回後的位置照舊版卻不在它後面，
/// 不收；停在合併那格等你、但 GitHub 上其實合了（`prs.state` 是已合併）也算走過。跟寫入放同一個函式，
/// `job switch-back` 與 `upgrade undo` 都經過（拿掉時 tests/github_flow.rs「用指令核准合併」那支在 `prs` 記著已合併時換回會紅）。
/// 刻意不管的：合併那格跑到一半被停掉（`Halted`）或結果沒送回來就判逾時，GitHub 上其實已經合了、`prs` 還沒記到。
/// 這時換回照收；之後重走到開 PR、等 CI、合併三格都會先查 GitHub，合的就是這一版照實記成已合併，
/// 換回退到實作又改了東西的，開 PR 那格查到「已合併、合的不是這一版」就停下說要另開一件，不會再合一次。
fn one_way_back(tx: &Transaction, row: &Loaded, p: &PutBack) -> Result<(), StoreError> {
    let now_table = frozen(tx, &row.fingerprint)?.table;
    let merged: bool = tx
        .query_row(
            "SELECT state = 'merged' FROM prs WHERE job_id = ?1",
            [row.id],
            |r| r.get(0),
        )
        .optional()?
        .unwrap_or(false);
    let job: Job = serde_json::from_str(&row.state).map_err(|e| StoreError::BadState {
        job: row.id,
        detail: e.to_string(),
    })?;
    let passed = switch::passed_one_way(&job, &now_table).map(str::to_string);
    let waiting_merged = match (&job.status, merged) {
        (&Status::WaitingYou { step, .. }, true) => (now_table.steps.get(step))
            .filter(|s| {
                matches!(&s.body, foreman_core::table::Body::Program { action, .. }
                if foreman_core::actions::find(action.as_str()).is_some_and(|a| a.one_way))
            })
            .map(|s| s.id.clone()),
        _ => None,
    };
    let Some(step) = passed.or(waiting_merged) else {
        return Ok(());
    };
    let old_table = frozen(tx, p.from_fp)?.table;
    if switch::passed_one_way(&p.d.job, &old_table).is_some() {
        return Ok(());
    }
    Err(StoreError::SwitchRefused {
        job: row.id,
        problems: vec![switch::SwitchProblem::PastOneWay { step }.to_string()],
    })
}

/// 換回的寫入：換過去時改過序號的每次執行與子工作改回 → 寫回舊版指紋、狀態、從何時開始等你 → 記一筆換回、
/// 原紀錄的 `undone_by` 指過去。檢查都在呼叫的那一邊做完；交易由呼叫的那一邊提交。
fn put_back(
    tx: &Transaction,
    now: Millis,
    row: &Loaded,
    p: PutBack,
) -> Result<Applied, StoreError> {
    one_way_back(tx, row, &p)?;
    if let Some(count) = leftovers::stuck_on(tx, row.id, &frozen(tx, p.from_fp)?.table)? {
        return Err(StoreError::SwitchRefused {
            job: row.id,
            problems: vec![no_wrap_up(count)],
        });
    }
    let bad = |detail: String| StoreError::BadState {
        job: row.id,
        detail,
    };
    let parsed: serde_json::Value = serde_json::from_str(p.rows).map_err(|e| bad(e.to_string()))?;
    let triples = |key: &str| -> Vec<(i64, i64, i64)> {
        parsed[key]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|t| Some((t[0].as_i64()?, t[1].as_i64()?, t[2].as_i64()?)))
            .collect()
    };
    for (run, old, new) in triples("runs") {
        tx.execute(
            "UPDATE runs SET step = ?1 WHERE job_id = ?2 AND run = ?3 AND step = ?4",
            params![old, row.id, run, new],
        )?;
    }
    for (child, old, _) in triples("children") {
        set_parent_step(tx, now, child, old)?;
    }
    let mut notes = vec![Note::TableSwitched {
        from: row.fingerprint.clone(),
        to: p.from_fp.to_string(),
        how: SWITCH_HOWS[2].to_string(),
        step: None,
        why: p.why.to_string(),
    }];
    notes.extend(p.d.notes);
    let change = Change {
        state: Some(p.d.job.clone()),
        place: row.place,
        place_since: row.place_since,
        started: row.started,
        dropped_reason: None,
        merged_into: None,
        title: None,
        stream: None,
        brief: None,
        notes,
        effects: p.d.effects,
        close: p.close,
        fingerprint: Some(p.from_fp.to_string()),
        // 換版時補上的類型刻意留著：工作是哪一種不會因為換回舊版而變，只有看板看它。
        work_type: None,
        waiting_since: Some(p.waiting_since),
        grasp: None,
        seat: Seat::Keep,
    };
    let stale = StoreError::Stale {
        job: row.id,
        current: row.version,
        seen: p.seen,
    };
    let actor = actor_of(p.by, p.seen);
    let (version, place, started) =
        write(tx, now, row.id, row.version, actor, change)?.ok_or(stale)?;
    let w = SwitchRow {
        job: row.id,
        to_fp: p.from_fp,
        seen_after: version,
        rows: p.record_rows,
        how: SWITCH_HOWS[2],
        back_to: None,
        why: p.why,
        by: p.by,
    };
    let undo = record_switch(tx, now, row, &w)?;
    tx.execute(
        "UPDATE job_switches SET undone_by = ?1 WHERE id = ?2",
        params![undo, p.id],
    )?;
    let applied = Applied {
        version,
        job: p.d.job,
        place,
        started,
    };
    // 換回也一樣：換過去那段時間剩下的事可能都處理完了。
    Ok(leftovers::pass_if_settled(tx, now, row.id)?.unwrap_or(applied))
}

/// 這件工作每筆換回紀錄記下的「新版才有的格子→做過幾次」，同名取大的。
fn undone_entries(tx: &Transaction, job: JobId) -> Result<BTreeMap<String, u32>, StoreError> {
    let mut stmt = tx.prepare("SELECT rows FROM job_switches WHERE job_id = ?1 AND how = ?2")?;
    let all = stmt
        .query_map(params![job, SWITCH_HOWS[2]], |r| r.get::<_, String>(0))?
        .collect::<Result<Vec<_>, _>>()?;
    let mut out: BTreeMap<String, u32> = BTreeMap::new();
    for rows in all {
        let parsed: serde_json::Value =
            serde_json::from_str(&rows).map_err(|e| StoreError::BadState {
                job,
                detail: format!("換回紀錄的 rows：{e}"),
            })?;
        for (name, n) in parsed["entries"].as_object().into_iter().flatten() {
            let n = n.as_u64().and_then(|n| u32::try_from(n).ok()).unwrap_or(0);
            let e = out.entry(name.clone()).or_default();
            *e = (*e).max(n);
        }
    }
    Ok(out)
}

/// 改版工作三格程式動作的寫入，同一筆交易：先記那一格要記的東西，再把格子的結果（過、不過）送給改版工作那件
/// （`apply_in`，比執行編號）；改版工作換了執行編號、已經結束、不在本週，整筆丟掉、回 `Refused`。
/// 換別件（apply）走 `switch_in`，每件包在自己的存檔點裡：被拒絕就退回那件的存檔點、記成沒換，其他件照常；
/// 資料檔本身的錯整筆丟掉。
#[expect(
    clippy::too_many_lines,
    reason = "改版的每一種寫入各記什麼，記完接同一段把結果送給工作"
)]
pub(super) fn upgrade(
    conn: &mut Connection,
    now: Millis,
    w: &UpgradeWrite,
) -> Result<UpgradeDone, StoreError> {
    let tx = conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
    let mut switched = Vec::new();
    let (job, event) = match w {
        UpgradeWrite::List {
            job,
            run,
            items,
            skipped,
            summary,
            judge,
        } => {
            for it in items {
                let outcome = if it.running {
                    ITEM_OUTCOMES[1]
                } else {
                    ITEM_OUTCOMES[0]
                };
                let listed = serde_json::to_string(&it.listed).map_err(json_error)?;
                tx.execute(
                    "INSERT OR IGNORE INTO upgrade_items \
                     (upgrade, target, from_version, from_fp, listed, cell, outcome, problem) \
                     VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)",
                    params![
                        job,
                        it.target,
                        it.from_version,
                        it.from_fp,
                        listed,
                        it.cell,
                        outcome,
                        it.problem
                    ],
                )?;
            }
            let skipped = serde_json::to_string(skipped).map_err(json_error)?;
            tx.execute(
                "UPDATE upgrades SET preview = coalesce(preview, 0), \
                 summary = coalesce(?2, summary), skipped = coalesce(skipped, ?3) WHERE job_id = ?1",
                params![job, summary, skipped],
            )?;
            let facts = BTreeMap::from([("judge".to_string(), Value::Int(*judge))]);
            let event = Event::Passed {
                run: *run,
                facts,
                children: None,
                report: Report::default(),
            };
            (*job, event)
        }
        UpgradeWrite::Check {
            job,
            run,
            entry,
            failed,
            verdicts,
            summary,
            result,
        } => {
            // 同一次進格被砍重做時，這次已經記過就不再記：判錯次數不多算。
            for (target, problem) in failed {
                tx.execute(
                    "UPDATE upgrade_items SET problem = ?3, failed_at = CASE \
                     WHEN EXISTS (SELECT 1 FROM json_each(failed_at) WHERE value = ?4) THEN failed_at \
                     ELSE json_insert(failed_at, '$[#]', ?4) END \
                     WHERE upgrade = ?1 AND target = ?2",
                    params![job, target, problem, entry],
                )?;
            }
            for v in verdicts {
                tx.execute(
                    "UPDATE upgrade_items SET verdict = ?3, back_to = ?4, reason = ?5, choices = ?6, \
                     problem = ?7, picked = NULL, picked_by_editor = 0 WHERE upgrade = ?1 AND target = ?2",
                    params![
                        job, v.target, v.verdict, v.back_to, v.reason, v.choices, v.problem
                    ],
                )?;
            }
            if summary.is_some() {
                tx.execute(
                    "UPDATE upgrades SET summary = ?2 WHERE job_id = ?1",
                    params![job, summary],
                )?;
            }
            let event = match result {
                CheckResult::Pass { stop } => Event::Passed {
                    run: *run,
                    facts: BTreeMap::from([("stop".to_string(), Value::Bool(*stop))]),
                    children: None,
                    report: Report::default(),
                },
                CheckResult::Fail { reason } => Event::Failed {
                    run: *run,
                    reason: reason.clone(),
                },
            };
            (*job, event)
        }
        UpgradeWrite::Apply { job, run } => {
            switched = apply_items(&tx, now, *job)?;
            write_notice(&tx, now, *job)?;
            let event = Event::Passed {
                run: *run,
                facts: BTreeMap::new(),
                children: None,
                report: Report::default(),
            };
            (*job, event)
        }
    };
    let act = Act::new(job, event, Actor::Program);
    let applied = apply_in(&tx, now, &act)?;
    tx.commit()?;
    Ok(UpgradeDone { applied, switched })
}

/// 你在核准前留在舊版的那件，apply 記在 `problem` 的一句（`kept` 加這句＝你留的，不是 AI 判的）。
pub const KEPT_BY_YOU: &str = "你在核准前留在舊版";

/// apply：你在核准前留在舊版的（`kept_by_you`）先處理，記 `kept`、不換、不記要再判。
/// 其餘逐件照判斷換。每件先看它現在用的還是不是列出那一刻的版本：不是（你在看判斷時手動換過）記
/// `switched_by_hand`；判照舊、拿不準的記 `kept`、`unsure`；要換的，現在的狀態跟列出那一刻比
/// （步驟狀態、進格次數、資料、退回原因；改標題、主線、去處不算動過）一樣才換，不一樣或換不過去記 `moved`。
/// 已經有結果的跳過：被砍重來不換兩次。換不過去（`switch_in` 被拒）只退回那件的存檔點、記 `moved`，同一批其他件照換。
///
/// 再判一輪（只一輪）：自己不是補判時，列出時 AI 正在跑的（`running`）與判斷後動過、沒換的記 `again = 1`，
/// 同一筆寫入開一件補判（`open_again`）等它們停下再判；換不過去、選的做法對不上、被手動換過的不記。
/// 補判自己留下的在跑、動過的不記、不再開，照舊版走，要換用 `job switch`。回被換的每件，最後附開出的補判。
#[expect(
    clippy::too_many_lines,
    reason = "每一件舊工作依判斷換、不換或記成動過，各種結果排在一起才看得出沒漏"
)]
fn apply_items(tx: &Transaction, now: Millis, job: JobId) -> Result<Vec<Changed>, StoreError> {
    let (to, again_of): (i64, Option<JobId>) = tx.query_row(
        "SELECT to_version, again_of FROM upgrades WHERE job_id = ?1",
        [job],
        |r| Ok((r.get(0)?, r.get(1)?)),
    )?;
    let is_again = again_of.is_some();
    type Pending = (
        JobId,
        String,
        String,
        Option<String>,
        Option<String>,
        Option<String>,
        Option<String>,
        Option<String>,
        bool,
        bool,
    );
    let mut stmt = tx.prepare(
        "SELECT target, from_fp, listed, verdict, back_to, reason, picked, choices, kept_by_you = 1, \
         picked_by_editor = 1 \
         FROM upgrade_items WHERE upgrade = ?1 AND outcome = ?2 ORDER BY target",
    )?;
    let pending = stmt
        .query_map(params![job, ITEM_OUTCOMES[0]], |r| Pending::try_from(r))?
        .collect::<Result<Vec<_>, _>>()?;
    let [_, _, applied, kept, unsure, moved, by_hand] = ITEM_OUTCOMES;
    let mut switched = Vec::new();
    for (
        target,
        from_fp,
        listed,
        verdict,
        back_to,
        reason,
        picked,
        choices,
        kept_by_you,
        by_editor,
    ) in pending
    {
        let mark = |outcome: &str, problem: Option<String>, switch_id: Option<i64>| {
            tx.execute(
                "UPDATE upgrade_items SET outcome = ?3, problem = coalesce(?4, problem), switch_id = ?5 \
                 WHERE upgrade = ?1 AND target = ?2",
                params![job, target, outcome, problem, switch_id],
            )
        };
        // 你在核准前留在舊版的：不管 AI 怎麼判都不換，也不等補判（那是你的決定，不是 AI 的）。
        if kept_by_you {
            mark(kept, Some(KEPT_BY_YOU.to_string()), None)?;
            continue;
        }
        let row = load(tx, target)?;
        if row.fingerprint != from_fp {
            mark(by_hand, None, None)?;
            continue;
        }
        // 拿不準：選過的照選的做法當判斷；選了卻對不回做法的記「動過」，不默默當成沒選；沒選的照舊版。
        let parsed = verdict.as_deref().and_then(Verdict::parse);
        let (verdict, back_to, reason) = match (parsed, picked.as_deref()) {
            (Some(Verdict::Unsure), Some(key)) => match upgrade::choice(choices.as_deref(), key) {
                Some(c) => (
                    Some(c.verdict),
                    c.back_to,
                    upgrade::picked_words(&c.text, by_editor),
                ),
                None => {
                    mark(
                        moved,
                        Some("選的做法對不上 AI 的答案，沒換".to_string()),
                        None,
                    )?;
                    continue;
                }
            },
            (v, _) => (v, back_to, reason.unwrap_or_default()),
        };
        let how = match verdict {
            Some(Verdict::MoveOn) => SwitchHow::MoveOn,
            Some(Verdict::MoveBack) => match back_to {
                Some(to) => SwitchHow::MoveBack { to },
                None => {
                    mark(unsure, Some("判斷沒寫退回哪一格".to_string()), None)?;
                    continue;
                }
            },
            Some(Verdict::KeepOld) => {
                mark(kept, None, None)?;
                continue;
            }
            Some(Verdict::Unsure) | None => {
                mark(unsure, None, None)?;
                continue;
            }
        };
        if !unmoved(&row, job, &from_fp, &listed)? {
            mark(moved, Some("判斷後動過，沒換".to_string()), None)?;
            if !is_again {
                // 等它停下由補判再判一輪（只一輪：補判自己的不記）。
                tx.execute(
                    "UPDATE upgrade_items SET again = 1 WHERE upgrade = ?1 AND target = ?2",
                    params![job, target],
                )?;
            }
            continue;
        }
        let why = format!("改版工作 {job}：{reason}");
        let act = SwitchAct {
            job: target,
            to,
            how,
            why: Words::new(&why).unwrap_or_else(|| Words(format!("改版工作 {job}"))),
            seen: row.version,
            by: By::Program,
        };
        tx.execute_batch("SAVEPOINT upgrade_one")?;
        match switch_in(tx, now, &act) {
            Ok((a, id)) => {
                tx.execute_batch("RELEASE upgrade_one")?;
                mark(applied, None, Some(id))?;
                switched.push(Changed::Job {
                    job: target,
                    version: a.version,
                });
            }
            Err(e @ (StoreError::Db(_) | StoreError::Io(_))) => return Err(e),
            Err(e) => {
                tx.execute_batch("ROLLBACK TO upgrade_one; RELEASE upgrade_one")?;
                mark(moved, Some(format!("換不過去：{e}")), None)?;
            }
        }
    }
    if !is_again {
        tx.execute(
            "UPDATE upgrade_items SET again = 1 WHERE upgrade = ?1 AND outcome = ?2",
            params![job, ITEM_OUTCOMES[1]],
        )?;
        if let Some(opened) = open_again(tx, now, job)? {
            switched.push(Changed::Job {
                job: opened,
                version: 1,
            });
        }
    }
    Ok(switched)
}

/// 一張表登記的現行版；沒發布過回 `None`。
fn current_table(tx: &Connection, name: &str) -> Result<Option<Snapshot>, StoreError> {
    let table: Option<(String, Vec<u8>)> = tx
        .query_row(
            "SELECT v.fingerprint, s.body FROM tables t \
             JOIN table_versions v ON v.name = t.name AND v.version = t.current \
             JOIN snapshots s ON s.fingerprint = v.fingerprint WHERE t.name = ?1",
            [name],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .optional()?;
    let Some((fingerprint, body)) = table else {
        return Ok(None);
    };
    let body = String::from_utf8(body).map_err(|e| StoreError::Db(e.to_string()))?;
    Ok(Some(Snapshot { fingerprint, body }))
}

/// apply 記完要再判的之後，在同一筆交易開補判，回它的編號。照順序判斷開不開：
/// 1. 要再判的（`read::again_targets`）全都做完或被手動換掉：不開。
/// 2. 同一張表有編號比自己大、還沒結束的改版工作（新改版在排）：不開，交給它（報告寫）。
/// 3. 改版用的表沒發布過、開不成工作（`BadGiven`）、foreman 專案認不出主線：不開，`summary` 後面補一句原因，換照樣算數。
/// 4. 開：照 `open_upgrade` 的樣子（專案 foreman、事實 `table`、`to`、本週並開始、程式開的、改版用的表用現行版），
///    `upgrades` 寫 `again_of`。
///
/// 開工作那一步包在存檔點裡：`write_job` 先插 `jobs` 再寫歷史，只吞錯會留下半件。資料檔本身的錯（`Db`、`Io`）
/// 與存的改版用的表壞掉（`BadSnapshot`）往外丟，整筆（含換）退回，巡查下一輪重做 apply（換過的不再換）。
fn open_again(tx: &Transaction, now: Millis, job: JobId) -> Result<Option<JobId>, StoreError> {
    let targets = super::read::again_targets(tx, job)?;
    if targets.is_empty() || super::read::newer_upgrade(tx, job)?.is_some() {
        return Ok(None);
    }
    let (name, to): (String, i64) = tx.query_row(
        "SELECT table_name, to_version FROM upgrades WHERE job_id = ?1",
        [job],
        |r| Ok((r.get(0)?, r.get(1)?)),
    )?;
    let note = |why: String| {
        tx.execute(
            "UPDATE upgrades SET summary = coalesce(summary || '；' || ?2, ?2) WHERE job_id = ?1",
            params![job, why],
        )
    };
    let Some(snapshot) = current_table(tx, UPGRADE_TABLE)? else {
        note("改版用的表沒發布過，沒開補判".to_string())?;
        return Ok(None);
    };
    let new = NewJob {
        project: "foreman".to_string(),
        title: format!(
            "改版補判：{name} 第 {to} 版（改版工作 {job} 留下的 {} 件）",
            targets.len()
        ),
        snapshot,
        given: BTreeMap::from([
            ("table".to_string(), Value::Str(name.clone())),
            ("to".to_string(), Value::Int(to)),
        ]),
        after: Vec::new(),
        not_before: None,
        moved_from: None,
        opening: Opening::StartNow,
        stream: None,
        by: By::Program,
        brief: Brief::default(),
    };
    tx.execute_batch("SAVEPOINT open_again")?;
    let again = match super::writer::insert_job_in(tx, now, &new) {
        Ok(again) => again,
        Err(StoreError::BadGiven(detail)) => {
            tx.execute_batch("ROLLBACK TO open_again; RELEASE open_again")?;
            note(format!("改版用的表開不成補判（{detail}），沒開補判"))?;
            return Ok(None);
        }
        Err(e @ StoreError::NoMainline { .. }) => {
            tx.execute_batch("ROLLBACK TO open_again; RELEASE open_again")?;
            note(format!("{e}，沒開補判"))?;
            return Ok(None);
        }
        Err(e) => return Err(e),
    };
    tx.execute_batch("RELEASE open_again")?;
    tx.execute(
        "INSERT INTO upgrades (job_id, table_name, to_version, at, again_of) \
         VALUES (?1, ?2, ?3, ?4, ?5)",
        params![again, name, to, now, job],
    )?;
    Ok(Some(again))
}

/// 這件舊工作從列出那一刻到現在沒動過：還用列出時那份表（指紋），而且步驟狀態、進格次數、資料、退回原因都一樣
/// （改標題、主線、去處不算動過）。換的那一步（`apply_items`）與選做法（`pick_upgrade`）共用這一段比法。
fn unmoved(row: &Loaded, upgrade: JobId, from_fp: &str, listed: &str) -> Result<bool, StoreError> {
    if row.fingerprint != from_fp {
        return Ok(false);
    }
    let then: Job = serde_json::from_str(listed).map_err(|e| StoreError::BadState {
        job: upgrade,
        detail: format!("改版的工作 {} 列出時的狀態：{e}", row.id),
    })?;
    let now_job = parse_state(row)?;
    Ok(now_job.status == then.status
        && now_job.entries == then.entries
        && now_job.facts == then.facts
        && now_job.feedback == then.feedback)
}

/// 替改版工作裡一件拿不準的舊工作選做法。照順序：讀改版工作、比修改次數 → 是改版工作、停在「先看 AI 怎麼判」那關
/// → 那件列出了、還沒結果、判成拿不準、有這個代號 → 選的不是「照舊做完」時，那件從列出到現在沒動過 → 記下代號。
/// 檢查與寫入同一個函式、同一筆交易；任一不過回 `UpgradeRefused`（修改次數不同回 `Stale`），什麼都不寫。
/// 編輯器裡的 AI 代選（`act.editor`）時，那件使用者自己選過就不收。
/// 不改 `jobs`、不加修改次數、不記歷史（網頁格式 B67）：選的是什麼記在 `picked`、是不是代選的記在 `picked_by_editor`，
/// 核准後換版紀錄的原因也寫；代選的核准時記進歷史（`for_you_at_look`）。
///
/// 刻意不處理：使用者看完報告、還沒按時，編輯器裡的 AI 剛好代選、或改掉先前代選的，使用者的核准照樣收、換的是後來那個，
/// 也不另寫通知。只在看報告到核准之間那段才碰得到，換了什麼查得到（歷史與換版原因）、也換得回來；加修改次數會讓使用者每選一件就得重看一次。
pub(super) fn pick_upgrade(conn: &mut Connection, act: &PickAct) -> Result<Applied, StoreError> {
    let tx = conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
    let (me, state) = at_look(&tx, act.upgrade, act.job, act.seen, "選")?;
    let refuse = |why: String| StoreError::UpgradeRefused { job: act.job, why };
    type Item = (
        String,
        String,
        String,
        Option<String>,
        Option<String>,
        bool,
        bool,
    );
    let item: Option<Item> = tx
        .query_row(
            "SELECT from_fp, listed, outcome, verdict, choices, kept_by_you = 1, \
             picked IS NOT NULL AND picked_by_editor = 0 FROM upgrade_items \
             WHERE upgrade = ?1 AND target = ?2",
            params![act.upgrade, act.job],
            |r| Item::try_from(r),
        )
        .optional()?;
    let Some((from_fp, listed, outcome, verdict, choices, kept, yours)) = item else {
        return Err(refuse(format!("改版工作 {} 沒有列出這件", act.upgrade)));
    };
    if outcome != ITEM_OUTCOMES[0] {
        return Err(refuse(
            "這件已經有結果（或列出時 AI 正在跑），不能選".to_string(),
        ));
    }
    if verdict.as_deref() != Some(Verdict::Unsure.as_str()) {
        return Err(refuse("這件不是拿不準，沒有做法可選".to_string()));
    }
    if kept {
        return Err(refuse(
            "你已經把這件留在舊版，核准時不換；不用再選做法".to_string(),
        ));
    }
    // 使用者自己選過的，編輯器裡的 AI 不能改。
    if act.editor && yours {
        return Err(refuse(
            "使用者自己選過這件的做法，編輯器裡的 AI 不能改".to_string(),
        ));
    }
    let Some(c) = upgrade::choice(choices.as_deref(), &act.choice) else {
        return Err(refuse(format!("沒有代號 {} 這個做法", act.choice)));
    };
    if c.verdict != Verdict::KeepOld {
        let row = load(&tx, act.job)?;
        if !unmoved(&row, act.upgrade, &from_fp, &listed)? {
            return Err(refuse(
                "這件在判斷之後動過，換不了；要換用 job switch".to_string(),
            ));
        }
    }
    tx.execute(
        "UPDATE upgrade_items SET picked = ?3, picked_by_editor = ?4 WHERE upgrade = ?1 AND target = ?2",
        params![act.upgrade, act.job, act.choice, act.editor],
    )?;
    tx.commit()?;
    Ok(Applied {
        version: me.version,
        job: state,
        place: me.place,
        started: me.started,
    })
}

fn is_upgrade(tx: &Connection, job: JobId) -> Result<bool, StoreError> {
    let sql = "SELECT EXISTS (SELECT 1 FROM upgrades WHERE job_id = ?1)";
    Ok(tx.query_row(sql, [job], |r| r.get(0))?)
}

/// 核准、退回時跟編輯器裡的 AI 有關的那一段，跟寫入同一筆交易：
/// - 編輯器裡的 AI 下的（`act.editor`）只准在改版工作停在「先看 AI 怎麼判」那關時下；核准要拿不準的都選完，
///   退回時不能有使用者自己選過的（退回會叫 AI 重判、把選過的清掉）。不收回 `Inbox(不收：…)`，什麼都不寫。
///   指令與控制程式那兩道（`Door`、`serve`）漏了，這裡還擋得到。看到的已經舊了的不在這裡擋，後面照樣回 `Stale`。
/// - 回要記在歷史裡、排在核准或退回前面的：誰代按的；核准時代選了哪幾件（不管這次是誰核准的）。
fn for_you_at_look(tx: &Transaction, row: &Loaded, act: &Act) -> Result<Vec<Note>, StoreError> {
    let approve = match act.event {
        Event::Approve { .. } => true,
        Event::Reject { .. } => false,
        _ => return Ok(Vec::new()),
    };
    if act.actor.seen().is_some_and(|seen| seen != row.version) {
        return Ok(Vec::new());
    }
    let no = |why: String| Err(StoreError::Inbox(format!("{}{why}", crate::who::REFUSED)));
    let step = if is_upgrade(tx, row.id)? {
        let (table, job) = thaw(tx, row)?;
        match job.status {
            Status::WaitingYou { step, .. } if super::upgrade_look(&table, &job.status) => {
                Some(step)
            }
            _ => None,
        }
    } else {
        None
    };
    let Some(step) = step else {
        if act.editor {
            return no(
                "編輯器裡的 AI 只在改版工作停在「先看 AI 怎麼判」那關時能核准、退回，其他只收你本人"
                    .to_string(),
            );
        }
        return Ok(Vec::new());
    };
    type Picked = (JobId, String, Option<String>, bool);
    let picked: Vec<Picked> = tx
        .prepare(
            "SELECT target, picked, choices, picked_by_editor = 1 FROM upgrade_items \
             WHERE upgrade = ?1 AND outcome = ?2 AND picked IS NOT NULL ORDER BY target",
        )?
        .query_map(params![row.id, ITEM_OUTCOMES[0]], |r| Picked::try_from(r))?
        .collect::<Result<_, _>>()?;
    if act.editor && approve {
        let open = super::read::undecided(tx, row.id)?;
        if open > 0 {
            return no(format!(
                "還有 {open} 件拿不準的沒選做法；編輯器裡的 AI 要全部選完才核得過"
            ));
        }
    }
    if act.editor && !approve {
        let yours: Vec<String> = (picked.iter())
            .filter(|(.., by_editor)| !by_editor)
            .map(|(job, ..)| job.to_string())
            .collect();
        if !yours.is_empty() {
            return no(format!(
                "使用者自己選過工作 {} 的做法，退回重判會清掉；編輯器裡的 AI 不能退回",
                yours.join("、")
            ));
        }
    }
    let mut notes = Vec::new();
    if act.editor {
        notes.push(Note::ByEditor { step });
    }
    let picks: Vec<EditorPick> = (picked.into_iter())
        .filter(|(.., by_editor)| approve && *by_editor)
        .map(|(job, choice, choices, _)| EditorPick {
            text: upgrade::choice(choices.as_deref(), &choice).map_or(choice.clone(), |c| c.text),
            job,
            choice,
        })
        .collect();
    if !picks.is_empty() {
        notes.push(Note::EditorPicked { step, picks });
    }
    Ok(notes)
}

/// 選做法、留在舊版共用的前三步：讀改版工作、比修改次數（不同回 `Stale`）→ 是改版工作 → 停在「先看 AI 怎麼判」
/// 那關。不過回 `UpgradeRefused`（`job` 是那件舊工作，`doing` 是「選」「留」，寫進原因）。回改版工作那列與它的狀態。
fn at_look(
    tx: &Transaction,
    up: JobId,
    job: JobId,
    seen: i64,
    doing: &str,
) -> Result<(Loaded, Job), StoreError> {
    let me = load(tx, up)?;
    if seen != me.version {
        return Err(StoreError::Stale {
            job: up,
            current: me.version,
            seen,
        });
    }
    let refuse = |why: String| StoreError::UpgradeRefused { job, why };
    if !is_upgrade(tx, up)? {
        return Err(refuse(format!("工作 {up} 不是改版工作")));
    }
    let (table, state) = thaw(tx, &me)?;
    if !super::upgrade_look(&table, &state.status) {
        return Err(refuse(format!(
            "改版工作 {up} 沒停在「先看 AI 怎麼判」那關，只有那時能{doing}"
        )));
    }
    Ok((me, state))
}

/// 核准前把一件留在舊版（網頁 B61〔判錯了，退回〕）。照順序：`at_look` 那三步 → 那件列出了 →
/// `keepable`（結果還是列出、判換新版接著走或退回重做、還沒留過）→ 記 `kept_by_you = 1`。
/// 檢查與寫入同一個函式、同一筆交易；任一不過回 `UpgradeRefused`（修改次數不同回 `Stale`），什麼都不寫。
/// 不加修改次數、不記歷史（跟選做法 B67 同）；核准時 `apply_items` 跳過它。
pub(super) fn keep_upgrade(conn: &mut Connection, act: &KeepAct) -> Result<Applied, StoreError> {
    let tx = conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
    let (me, state) = at_look(&tx, act.upgrade, act.job, act.seen, "留")?;
    let refuse = |why: String| StoreError::UpgradeRefused { job: act.job, why };
    type Item = (String, Option<String>, bool);
    let item: Option<Item> = tx
        .query_row(
            "SELECT outcome, verdict, kept_by_you = 1 FROM upgrade_items \
             WHERE upgrade = ?1 AND target = ?2",
            params![act.upgrade, act.job],
            |r| Item::try_from(r),
        )
        .optional()?;
    let Some((outcome, verdict, kept)) = item else {
        return Err(refuse(format!("改版工作 {} 沒有列出這件", act.upgrade)));
    };
    super::keepable(&outcome, verdict.as_deref(), kept).map_err(|why| refuse(why.to_string()))?;
    tx.execute(
        "UPDATE upgrade_items SET kept_by_you = 1 WHERE upgrade = ?1 AND target = ?2",
        params![act.upgrade, act.job],
    )?;
    tx.commit()?;
    Ok(Applied {
        version: me.version,
        job: state,
        place: me.place,
        started: me.started,
    })
}

/// 改版那關是誰看過的：（最後一次核准是編輯器裡的 AI 代按的, 停下過沒有、誰看的）。
/// 代按的那次寫入裡有 `ByEditor`，跟核准同一個版本號。退回只認那關的：沒做完的程式格子送回去也記 `Rejected`。
/// 歷史裡的格子是序號，照當時那版表認（這件自己可能換過表）；讀不出來的那版當成不是那關，不因此換不了。
fn who_looked(tx: &Transaction, me: &Loaded) -> Result<(bool, Looked), StoreError> {
    let rows: Vec<(i64, String)> = tx
        .prepare("SELECT version, note FROM history WHERE job_id = ?1 ORDER BY seq")?
        .query_map([me.id], |r| Ok((r.get(0)?, r.get(1)?)))?
        .collect::<Result<_, _>>()?;
    let notes = (rows.into_iter())
        .map(|(version, text)| Ok((version, serde_json::from_str(&text).map_err(json_error)?)))
        .collect::<Result<Vec<(i64, Note)>, StoreError>>()?;
    let look_of = |fp: &str| {
        let steps = frozen(tx, fp).ok()?.table.steps;
        steps.iter().position(|s| s.id == super::UPGRADE_LOOK)
    };
    let first = notes.iter().find_map(|(_, n)| match n {
        Note::TableSwitched { from, .. } => Some(from.as_str()),
        _ => None,
    });
    let mut look = look_of(first.unwrap_or(&me.fingerprint));
    let (mut by, mut approved, mut sent_back) = (BTreeSet::new(), None, false);
    for (version, note) in &notes {
        match note {
            Note::ByEditor { .. } => {
                by.insert(*version);
            }
            Note::Approved { .. } => approved = Some(*version),
            Note::TableSwitched { to, .. } => look = look_of(to),
            Note::Rejected { step, .. } if Some(*step) == look => sent_back = true,
            _ => {}
        }
    }
    let looked = match (by.is_empty(), sent_back) {
        (false, _) => Looked::Editor,
        (true, true) => Looked::You,
        (true, false) => Looked::No,
    };
    Ok((approved.is_some_and(|v| by.contains(&v)), looked))
}

/// apply 換完之後、同一筆交易：這次使用者自己沒看過——沒停下（改版工作的事實 `stop` 是 false），或最後是編輯器裡的
/// AI 代核的——而且有判過（`verdict` 有值）或跳過的件，才寫一則系統通知（`reports`，`job_id` 空）。使用者自己核准的不寫。
///
/// 只看 `stop` 不夠：check 在沒有要判的件時直接交 `stop = false`（舊工作全在跑），所以要第二樣；
/// 一件可判的都沒有、但有跳過的件也寫（不然只剩終端機看得到）。在先看那關被你退回、AI 重判後全判得出來（`stop` 變 false）也寫：最後換的那份你沒看過。
/// 補判照同一條。字由 `foreman_core::upgrade::notice` 組。
#[expect(
    clippy::too_many_lines,
    reason = "湊通知要用的資料一樣一樣查齊，最後一次交給寫字的那支"
)]
fn write_notice(tx: &Transaction, now: Millis, job: JobId) -> Result<(), StoreError> {
    let me = load(tx, job)?;
    let state = parse_state(&me)?;
    let (approved_by_editor, looked) = who_looked(tx, &me)?;
    if state.facts.get("stop") != Some(&Value::Bool(false)) && !approved_by_editor {
        return Ok(());
    }
    type Up = (String, i64, Option<String>, Option<String>);
    let (name, to, summary, skipped): Up = tx.query_row(
        "SELECT table_name, to_version, summary, skipped FROM upgrades WHERE job_id = ?1",
        [job],
        |r| Up::try_from(r),
    )?;
    let skipped: Vec<super::Skipped> = match skipped {
        Some(text) => serde_json::from_str(&text).map_err(json_error)?,
        None => Vec::new(),
    };
    type It = (
        JobId,
        String,
        Option<String>,
        Option<String>,
        Option<String>,
        Option<String>,
        String,
        bool,
        String,
        Option<String>,
        Option<String>,
        bool,
    );
    let mut stmt = tx.prepare(
        "SELECT i.target, i.from_fp, i.cell, i.verdict, i.reason, i.problem, i.outcome, i.again = 1, \
         j.title, i.picked, i.choices, i.picked_by_editor = 1 FROM upgrade_items i JOIN jobs j ON j.id = i.target WHERE i.upgrade = ?1 ORDER BY i.target",
    )?;
    let rows = stmt
        .query_map([job], |r| It::try_from(r))?
        .collect::<Result<Vec<_>, _>>()?;
    drop(stmt);
    if skipped.is_empty() && rows.iter().all(|r| r.3.is_none()) {
        return Ok(());
    }
    let new_fp: String = tx.query_row(
        "SELECT fingerprint FROM table_versions WHERE name = ?1 AND version = ?2",
        params![name, to],
        |r| r.get(0),
    )?;
    let new = frozen(tx, &new_fp)?;
    let mut olds: BTreeMap<String, Option<Frozen>> = BTreeMap::new();
    let [_, running, applied, kept, unsure, moved, by_hand] = ITEM_OUTCOMES;
    let mut items = Vec::new();
    for row in rows {
        let (target, from_fp, cell, _verdict, reason, problem, outcome, again, title, ..) = row;
        let (.., picked, choices, picked_by_editor) = row;
        // 選過做法的寫選了什麼、誰選的，不寫 AI 為什麼拿不準。
        let reason = (picked.as_deref())
            .and_then(|key| upgrade::choice(choices.as_deref(), key))
            .map(|c| upgrade::picked_words(&c.text, picked_by_editor))
            .or(reason);
        let old = olds
            .entry(from_fp.clone())
            .or_insert_with(|| frozen(tx, &from_fp).ok());
        let old_cell = cell.as_deref().map(|c| {
            old.as_ref()
                .and_then(|o| o.table.steps.iter().find(|s| s.id == c))
                .map_or(c.to_string(), |s| s.shown_name().to_string())
        });
        let (ended, why) = match outcome.as_str() {
            o if o == applied => (Ended::Applied, reason),
            o if o == kept && problem.as_deref() == Some(KEPT_BY_YOU) => (Ended::KeptByYou, None),
            o if o == kept => (Ended::Kept, reason),
            o if o == unsure => (Ended::Unsure, problem.or(reason)),
            o if o == moved || o == by_hand => (
                Ended::Moved,
                problem.or_else(|| (o == by_hand).then(|| "你在判斷期間手動換過版".to_string())),
            ),
            o if o == running => (Ended::Running { again }, problem),
            // apply 之後不會還是 listed（`ITEM_OUTCOMES[0]`）；真的遇到不列。
            _ => continue,
        };
        let new_cell = if ended == Ended::Applied {
            let now = parse_state(&load(tx, target)?)?.status;
            // 換過去就停在收尾、剩下的事都處理完了的，當場就做完了。
            let done = (now == Status::Done).then(|| "走完了".to_string());
            cell_now(&now)
                .and_then(|i| new.table.steps.get(i))
                .map(|s| s.shown_name().to_string())
                .or(done)
        } else {
            None
        };
        items.push(NoticeItem {
            job: target,
            title,
            ended,
            old_cell,
            new_cell,
            reason: why,
            picked_by_editor,
        });
    }
    let skips: Vec<NoticeSkip> = skipped
        .into_iter()
        .map(|k| NoticeSkip {
            job: k.job,
            title: k.title,
            raw: k.raw,
        })
        .collect();
    let n = upgrade::notice(&NoticeOf {
        table: &name,
        short: new.table.short_title(),
        to,
        summary: summary.as_deref(),
        upgrade: job,
        items: &items,
        skipped: &skips,
        looked,
    });
    tx.execute(
        "INSERT INTO reports (job_id, title, gist, body, at) VALUES (NULL, ?1, ?2, ?3, ?4)",
        params![n.title, n.gist, n.body, now],
    )?;
    Ok(())
}

/// 狀態停的那一格序號；做完、取消、還沒開始是 `None`。
fn cell_now(status: &Status) -> Option<usize> {
    match status {
        Status::Ready { step }
        | Status::Running { step, .. }
        | Status::WaitingYou { step, .. }
        | Status::WaitingChildren { step, .. }
        | Status::Halted { step } => Some(*step),
        Status::Pending | Status::Done | Status::Cancelled => None,
    }
}

/// 系統通知標看過（網頁 B27 `notice_seen`）：那則存在、沒有所屬工作、還沒看過才寫 `seen_at`；
/// 不然回 `ReportRefused`，什麼都不寫。同一則再按一次回不收（不重做）。
pub(super) fn notice_seen(conn: &Connection, now: Millis, report: i64) -> Result<(), StoreError> {
    let refuse = |why: &str| StoreError::ReportRefused {
        report,
        why: why.to_string(),
    };
    let row: Option<(Option<JobId>, Option<Millis>)> = conn
        .query_row(
            "SELECT job_id, seen_at FROM reports WHERE id = ?1",
            [report],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .optional()?;
    match row {
        None => Err(refuse("沒有這則回報")),
        Some((Some(_), _)) => Err(refuse("這則有所屬工作，不是系統通知")),
        Some((None, Some(_))) => Err(refuse("這則已經看過了")),
        Some((None, None)) => {
            conn.execute(
                "UPDATE reports SET seen_at = ?2 WHERE id = ?1 AND seen_at IS NULL",
                params![report, now],
            )?;
            Ok(())
        }
    }
}

/// 〔收尾〕裡一件做完的結果標看過（`Handle::result_seen`）：那件要在 `Snap::results` 的範圍（起點以後交接、結論收掉了），
/// 範圍用同一支 `handed_over_in` 判，不在 SQL 另寫一份。已經看過照樣回 Ok。
pub(super) fn result_seen(
    conn: &Connection,
    now: Millis,
    job: JobId,
    by: By,
) -> Result<(), StoreError> {
    let start = super::snap::results_start_in(conn)?;
    let seen_too = super::snap::Unseen::AlsoSeen;
    if super::snap::handed_over_in(conn, start, Some(job), seen_too)?.is_empty() {
        let there: bool = conn.query_row(
            "SELECT EXISTS (SELECT 1 FROM jobs WHERE id = ?1)",
            [job],
            |r| r.get(0),
        )?;
        return Err(if there {
            StoreError::Refused(Refusal::NotNow)
        } else {
            StoreError::NoSuchJob(job)
        });
    }
    conn.execute(
        "INSERT OR IGNORE INTO results_seen (job_id, at, actor) VALUES (?1, ?2, ?3)",
        params![job, now, by.as_str()],
    )?;
    Ok(())
}

/// 把改版工作換過的一件換回去：照那件改版紀錄記的換版那一筆（不是最後一次換版），回到換之前停的那一格、
/// 照舊版接著走；AI 正在跑就叫停。照順序（檢查與寫入同一個函式、同一筆交易，任一不過回 `UpgradeRefused`、
/// 修改次數不同回 `Stale`，什麼都不寫）：
/// 1. 讀那件、比修改次數；這次改版換過它（`upgrade_items.switch_id`）。
/// 2. 那筆還沒換回；這件「還沒被換回、也不是換回本身」的最後一筆換版就是它（之後又換過別版的不收）。
/// 3. 還沒做完、沒取消。
/// 4. 換過去之後新開的每次執行（編號大於換之前的 `last_run`），在新版不是開子工作的格子、不是只能做一次的對外動作
///    （子工作不跟著換回；再走一次舊版會在外面做出第二份）。子工作與這類動作都一定先開一列執行，所以只查這一處。
/// 5. AI 或程式在跑：送 `Effect::Stop`，那次執行收尾成 `cancelled`（不是 `halted`：舊版的 AI 不能收到「上一次做到一半」）。
///    等子工作而且是換之前就開的那批，不叫停。
/// 6. 狀態用 `switch::undo` 算；新版才有的格子做過幾次記進換回紀錄的 `rows`（`entries`）。
/// 7. 照現在的去處接著走：該走下一格就連走；被停掉而現在在本週、按過開始，先送開始再連走（資料檔不准這兩種
///    狀態跟「本週、按過開始」並存）；其他不動。
/// 8. 換過去之後新開的執行改回舊版序號（舊版沒有的改成 `GONE_STEP` 加序號），之前的照原紀錄改回。
/// 9. 寫（`put_back`）：有連走時「從何時開始等你」照新狀態算，沒有寫換之前的。
#[expect(
    clippy::too_many_lines,
    reason = "換回去的檢查與寫入照說明編號一步一步做，任一步不過就整筆不寫"
)]
pub(super) fn undo_upgrade(
    conn: &mut Connection,
    now: Millis,
    act: &UndoAct,
) -> Result<Applied, StoreError> {
    let tx = conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
    let row = load(&tx, act.job)?;
    if act.seen != row.version {
        return Err(StoreError::Stale {
            job: act.job,
            current: row.version,
            seen: act.seen,
        });
    }
    // 拿到編輯器改期間不換回。拿掉 tests/code_loan.rs `undoing_an_upgrade_is_refused_while_lent` 會紅。
    loan::not_lent(&tx, act.job)?;
    let refuse = |why: String| StoreError::UpgradeRefused { job: act.job, why };
    // 1.
    let sid: Option<Option<i64>> = tx
        .query_row(
            "SELECT switch_id FROM upgrade_items WHERE upgrade = ?1 AND target = ?2",
            params![act.upgrade, act.job],
            |r| r.get(0),
        )
        .optional()?;
    let Some(Some(id)) = sid else {
        return Err(refuse(format!(
            "改版工作 {} 沒換過這件，沒有可以換回的",
            act.upgrade
        )));
    };
    // 2.
    type Sw = (String, String, String, Option<Millis>, String, Option<i64>);
    let (from_fp, to_fp, from_state, from_waiting, rows, undone): Sw = tx.query_row(
        "SELECT from_fp, to_fp, from_state, from_waiting_since, rows, undone_by \
         FROM job_switches WHERE id = ?1",
        [id],
        |r| Sw::try_from(r),
    )?;
    if undone.is_some() {
        return Err(refuse("這次改版換的那一筆已經換回了".to_string()));
    }
    let last: Option<i64> = tx
        .query_row(
            "SELECT id FROM job_switches WHERE job_id = ?1 AND how <> ?2 AND undone_by IS NULL \
             ORDER BY id DESC LIMIT 1",
            params![act.job, SWITCH_HOWS[2]],
            |r| r.get(0),
        )
        .optional()?;
    if last != Some(id) || row.fingerprint != to_fp {
        let old: Option<i64> = tx
            .query_row(
                "SELECT version FROM table_versions WHERE fingerprint = ?1 LIMIT 1",
                [&from_fp],
                |r| r.get(0),
            )
            .optional()?;
        let to = old.map_or("<舊版號>".to_string(), |v| v.to_string());
        return Err(refuse(format!(
            "這件在這次改版之後又換過別版；先換回後面那次（job switch-back），\
             或用 job switch {} --to {to} 照舊版接著走",
            act.job
        )));
    }
    // 3.
    let job = parse_state(&row)?;
    if matches!(job.status, Status::Done | Status::Cancelled) {
        return Err(refuse("工作已經做完或取消".to_string()));
    }
    let bad = |detail: String| StoreError::BadState {
        job: act.job,
        detail,
    };
    let before: Job = serde_json::from_str(&from_state).map_err(|e| bad(e.to_string()))?;
    let old = frozen(&tx, &from_fp)?;
    let new = frozen(&tx, &to_fp)?;
    // 4.
    let mut stmt =
        tx.prepare("SELECT step FROM runs WHERE job_id = ?1 AND run > ?2 ORDER BY run")?;
    let since = stmt
        .query_map(params![act.job, sql_int(before.last_run)?], |r| {
            r.get::<_, i64>(0)
        })?
        .collect::<Result<Vec<_>, _>>()?;
    drop(stmt);
    for step in since {
        let Some(st) = usize::try_from(step)
            .ok()
            .and_then(|i| new.table.steps.get(i))
        else {
            continue;
        };
        if matches!(st.body, foreman_core::table::Body::Children { .. }) {
            return Err(refuse(format!(
                "換過去之後在新版的 {} 開過子工作，子工作不跟著換回",
                st.id
            )));
        }
        if let Some(action) = switch::unsafe_action(st) {
            return Err(refuse(format!(
                "換過去之後做過 {}（{action}），這個動作只能做一次，再走一次舊版會在外面多做一份",
                st.id
            )));
        }
    }
    // 5.
    let (effects, close) = match job.status {
        Status::Running { .. } => {
            let d = decide::cancel(&job).map_err(StoreError::Refused)?;
            let mut close = closing(&job, &Event::Cancel, &d)?;
            for c in &mut close {
                c.reason = Some("換回舊版".to_string());
            }
            let stop: Vec<Effect> = d
                .effects
                .into_iter()
                .filter(|e| matches!(e, Effect::Stop { .. }))
                .collect();
            (stop, close)
        }
        _ => (Vec::new(), Vec::new()),
    };
    // 6.
    let (mut base, only_new) = switch::undo(&before, &job, &old.table, &new.table);
    look::keep_high(&tx, act.job, &mut base)?;
    let mut d = Decision {
        job: base,
        notes: Vec::new(),
        effects,
    };
    // 7.
    let go = place::may_go(row.place, row.started);
    let walked = match d.job.status {
        Status::Ready { .. } => go,
        Status::Halted { .. } if go => {
            let started =
                decide::decide(&old.table, &d.job, &Event::Start).map_err(StoreError::Refused)?;
            d.job = started.job;
            d.notes.extend(started.notes);
            d.effects.extend(started.effects);
            true
        }
        _ => false,
    };
    if walked {
        d = walk_on(&old.table, d, go)?;
    }
    // 8.
    let back: BTreeMap<usize, usize> = new
        .table
        .steps
        .iter()
        .enumerate()
        .filter_map(|(j, s)| {
            old.table
                .steps
                .iter()
                .position(|o| o.id == s.id)
                .map(|i| (j, i))
        })
        .collect();
    let renumbered = renumber(&tx, now, act.job, &back, Some(before.last_run))?;
    let mut record: serde_json::Value = serde_json::from_str(&renumbered).map_err(json_error)?;
    record["entries"] = serde_json::json!(only_new);
    let record = record.to_string();
    // 9.
    let waiting_since = if walked {
        matches!(d.job.status, Status::WaitingYou { .. }).then_some(now)
    } else {
        from_waiting
    };
    let p = PutBack {
        id,
        from_fp: &from_fp,
        rows: &rows,
        record_rows: &record,
        d,
        close,
        waiting_since,
        why: act.why.as_str(),
        by: act.by,
        seen: act.seen,
    };
    let applied = put_back(&tx, now, &row, p)?;
    tx.commit()?;
    Ok(applied)
}

/// 等 10 秒的選擇（`held` 表）。按下、復原、到時送出各一筆交易；判斷與寫入同一筆，從哪個入口送都一樣。
/// - 按下：那件版本號要等於 `seen`（不讓版本號加一，所以按下那刻就要比）；〔併進〕先驗對象。
/// - 到時送出：照存的動作走 `plan_move`＋`checked`（跟網頁直接按同一條路，所以照樣比版本號），
///   送出與標 `sent` 同一筆；被拒（版本號變了、對象被放棄）標 `refused` 並開一則提醒，也同一筆。
///   資料庫出錯整筆丟掉、那筆還開著，下一輪再送。拿掉「先看還沒結束」那句，`tests/store_held.rs` 的「同一筆送兩次」會紅。
#[expect(
    clippy::too_many_lines,
    reason = "按下、復原、到時送出三種寫入擺在一起，才看得出判斷是同一套"
)]
pub(super) fn held(
    conn: &mut Connection,
    now: Millis,
    w: &HeldWrite,
) -> Result<HeldDone, StoreError> {
    let tx = conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
    let done = match w {
        HeldWrite::Hold {
            job,
            seen,
            slot,
            press,
            now,
            due_at,
            into,
        } => {
            let row = load(&tx, *job)?;
            if row.version != *seen {
                return Err(StoreError::Stale {
                    job: *job,
                    current: row.version,
                    seen: *seen,
                });
            }
            if let Some(into) = into {
                merge_target(&tx, *job, *into)?;
            }
            tx.execute(
                "UPDATE held SET ended = 'replaced', ended_at = ?2 WHERE slot = ?1 AND ended IS NULL",
                params![slot, now],
            )?;
            tx.execute(
                "INSERT INTO held (job_id, slot, press, at, due_at) VALUES (?1, ?2, ?3, ?4, ?5)",
                params![job, slot, press, now, due_at],
            )?;
            HeldDone::Kept {
                version: row.version,
            }
        }
        HeldWrite::Undo {
            job,
            slot,
            now,
            held,
        } => {
            let undone = tx.execute(
                "UPDATE held SET ended = 'undone', ended_at = ?3 \
                 WHERE job_id = ?1 AND slot = ?2 AND ended IS NULL AND due_at > ?3 \
                 AND (?4 IS NULL OR id = ?4)",
                params![job, slot, now, held],
            )?;
            if undone != 1 {
                return Err(StoreError::Refused(Refusal::NotNow));
            }
            HeldDone::Kept {
                version: load(&tx, *job)?.version,
            }
        }
        HeldWrite::Fire { held, act, say } => {
            let open: Option<Option<String>> = tx
                .query_row("SELECT ended FROM held WHERE id = ?1", [held], |r| r.get(0))
                .optional()?;
            if !matches!(open, Some(None)) {
                return Ok(HeldDone::Gone);
            }
            let job = act.job();
            // 被拒時這一段寫過的要整段退掉：答題那種是先寫答案、後算叫 AI，後面那步失敗
            // （凍結表、狀態讀不回來）若照樣提交，答案留著卻沒有新的執行，工作就卡住。
            // 退回這個 savepoint 後只記 refused 與提醒（拿掉 tests/store_questions.rs 的 `a_held_choice_that_cannot_resume_the_ai_leaves_no_answer` 會紅）。
            tx.execute_batch("SAVEPOINT fire")?;
            let sent = match act {
                FireAct::Move(act) => load(&tx, act.job).and_then(|row| {
                    let computed = plan_move(&tx, now, &row, &act.mv).map(|c| Change {
                        grasp: act.grasp.clone(),
                        ..c
                    });
                    checked(&tx, now, act.job, act.actor, &row, computed)
                }),
                // 答題那種被拒（`Refused`）的原因：這 10 秒內題目已經答了、換了，或那一格已經不在問；
                // 其他錯（凍結表、狀態讀不回來）照錯誤原文寫進提醒。
                FireAct::Answer(a) => answer(&tx, now, a),
            };
            match sent {
                Ok(applied) => {
                    tx.execute_batch("RELEASE fire")?;
                    end_held(&tx, *held, "sent", now)?;
                    HeldDone::Sent(Box::new(applied))
                }
                Err(e @ (StoreError::Db(_) | StoreError::Io(_))) => return Err(e),
                Err(e) => {
                    tx.execute_batch("ROLLBACK TO fire; RELEASE fire")?;
                    end_held(&tx, *held, "refused", now)?;
                    let why = match (e, act) {
                        (StoreError::Refused(_) | StoreError::Stale { .. }, FireAct::Answer(_)) => {
                            "這 10 秒內這題已經答了、換了，或那一格已經不在問，沒照你選的送出".to_string()
                        }
                        (StoreError::Stale { .. }, _) => {
                            "這 10 秒內這件被別的按鈕或 AI 動過，沒照舊的意思做".to_string()
                        }
                        (other, _) => other.to_string(),
                    };
                    // 寫是哪一件：兩筆同時被拒時，頁頂兩則分得出來，〔收起〕也不會一次收兩則。
                    let title: Option<String> = tx
                        .query_row("SELECT title FROM jobs WHERE id = ?1", [job], |r| r.get(0))
                        .optional()?;
                    let which = title.map_or(format!("工作 {job}"), |t| format!("「{t}」"));
                    let raw = format!("{say}沒送出（{which}）：{why}");
                    let subject = format!("held:{held}");
                    super::writer::set_alert(&tx, ALERT_HELD_REFUSED, &subject, &raw, now)?;
                    let version = tx
                        .query_row("SELECT version FROM jobs WHERE id = ?1", [job], |r| r.get(0))
                        .optional()?;
                    HeldDone::Refused { version, why }
                }
            }
        }
        HeldWrite::Sweep { before } => HeldDone::Swept(tx.execute(
            "UPDATE alerts SET cleared_at = ?3 WHERE kind = ?1 AND cleared_at IS NULL AND since < ?2",
            params![ALERT_HELD_REFUSED, before, now],
        )?),
    };
    tx.commit()?;
    Ok(done)
}

fn end_held(tx: &Transaction, id: i64, how: &str, now: Millis) -> Result<(), StoreError> {
    tx.execute(
        "UPDATE held SET ended = ?2, ended_at = ?3 WHERE id = ?1 AND ended IS NULL",
        params![id, how, now],
    )?;
    Ok(())
}

/// 晚點提醒的規則：這件要停著等你（在本週、按過開始、照表要你出手）；選「有新動靜再說」時，
/// 那件事不能是擋住 AI 的（AI 停著等你，不會自己有動靜，選了就永遠不回來）。放在寫入那一筆交易裡，
/// 從哪個入口送都擋（拿掉 `tests/store_web_marks.rs` 從寫入層直接送那幾列會紅）。
pub(super) fn may_snooze(tx: &Transaction, job: JobId, on_news: bool) -> Result<(), StoreError> {
    let row = load(tx, job)?;
    let not_now = Err(StoreError::Refused(Refusal::NotNow));
    if row.place != Place::ThisWeek || !row.started {
        return not_now;
    }
    let (table, state) = thaw(tx, &row)?;
    let mut stmt =
        tx.prepare("SELECT id, run FROM questions WHERE job_id = ?1 AND answer IS NULL")?;
    let open = stmt
        .query_map([job], |r| Ok((r.get::<_, i64>(0)?, r.get::<_, i64>(1)?)))?
        .collect::<Result<Vec<_>, _>>()?
        .into_iter()
        .filter_map(|(id, run)| {
            Some(OpenQuestion {
                id,
                run: u64::try_from(run).ok()?,
            })
        })
        .collect::<Vec<_>>();
    let all_done = wake::all_done_since(tx, job, &state)?.is_some();
    match needs_you(&table, &state, &open, all_done) {
        Some(need) if !(on_news && need.blocks_ai()) => Ok(()),
        _ => not_now,
    }
}

/// 標優先的規則：做完、取消、放棄的不收（不會再排電腦，標了也沒用）。放在寫入那一筆交易裡，從哪個入口送都擋
/// （拿掉 `tests/store_web_marks.rs` 從寫入層直接送做完那件會紅）。
pub(super) fn may_prioritize(tx: &Transaction, job: JobId) -> Result<(), StoreError> {
    let row = load(tx, job)?;
    let state = parse_state(&row)?;
    if matches!(state.status, Status::Done | Status::Cancelled) || row.place == Place::Dropped {
        return Err(StoreError::Refused(Refusal::Finished));
    }
    Ok(())
}

/// 存你說的一句（〔對話〕的〔送出〕），回它的編號。型別與讀的那幾支在 `chat.rs`；寫入照規矩放這裡。空白的不收（表的 CHECK 也擋，這裡先擋成「現在不收」）。
pub(super) fn write_you(
    conn: &Connection,
    job: JobId,
    text: &str,
    now: Millis,
) -> Result<i64, StoreError> {
    if text.trim().is_empty() {
        return Err(StoreError::Refused(foreman_core::decide::Refusal::NotNow));
    }
    conn.execute(
        "INSERT INTO chat (job_id, who, text, at) VALUES (?1, 'you', ?2, ?3)",
        params![job, text, now],
    )?;
    Ok(conn.last_insert_rowid())
}

/// 看法（`take`）也在〔對話〕留一列，不然那裡只看得到使用者說的那一半。`seq` 空的：不是工人數的那幾段。
fn write_take(
    tx: &Transaction,
    now: Millis,
    job: JobId,
    run: u64,
    gave: &super::said::Gave,
) -> Result<(), StoreError> {
    let takes = (gave.texts.iter()).filter(|(kind, body)| kind == TAKE && !body.trim().is_empty());
    for (_, body) in takes {
        tx.execute(
            "INSERT INTO chat (job_id, who, text, at, run) VALUES (?1, 'ai', ?2, ?3, ?4)",
            params![job, body, now, sql_int(run)?],
        )?;
    }
    Ok(())
}

/// 寫一個小幫手；已經有那一列就只補結束：還沒有結束，或原本的不是結束行（`line`）、這次是。
/// 跟 `helpers::merge` 是同一套規則，改一邊要改另一邊。
fn write_helper(
    conn: &Connection,
    job: JobId,
    run: i64,
    n: &super::helpers::HelperNote,
) -> Result<(), StoreError> {
    let end = n.end.as_ref();
    conn.execute(
        "INSERT INTO helpers \
         (job_id, run, nth, kind, what, started_at, ended_at, end_from, status, reported, tools, ms) \
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12) \
         ON CONFLICT (job_id, run, nth) DO UPDATE SET \
         ended_at = excluded.ended_at, end_from = excluded.end_from, status = excluded.status, \
         reported = excluded.reported, tools = excluded.tools, ms = excluded.ms \
         WHERE excluded.ended_at IS NOT NULL AND (helpers.ended_at IS NULL \
         OR (helpers.end_from <> 'line' AND excluded.end_from = 'line'))",
        params![
            job,
            run,
            n.nth,
            n.kind,
            n.what,
            n.started_at,
            end.map(|e| e.at),
            end.map(|e| &e.from),
            end.and_then(|e| e.status.as_ref()),
            end.and_then(|e| e.reported),
            end.and_then(|e| e.tools),
            end.and_then(|e| e.ms),
        ],
    )?;
    Ok(())
}

/// 記一次執行讀到的、AI 說的、在做什麼、被擋下的（同一行只寫一次）、派的小幫手。讀到只填還沒送到、是這件工作你說的那幾句
/// （填過的、你說不用了的不動：先到的算數）；
/// AI 說的同一段只寫一次；在做什麼只寫還沒結束、跟上次不同的那一列。都不碰 `jobs`。
pub(super) fn write_run(
    conn: &Connection,
    job: JobId,
    c: &super::chat::RunChat,
) -> Result<(), StoreError> {
    let run = sql_int(c.run)?;
    for h in &c.heard {
        conn.execute(
            "UPDATE chat SET run = ?1, delivered_at = ?2 \
             WHERE id = ?3 AND job_id = ?4 AND who = 'you' AND delivered_at IS NULL AND settled_at IS NULL",
            params![run, h.at, h.id, job],
        )?;
    }
    for s in &c.said {
        if s.text.trim().is_empty() {
            continue;
        }
        let seq = sql_int(s.n)?;
        conn.execute(
            "INSERT OR IGNORE INTO chat (job_id, who, text, at, run, seq) VALUES (?1, 'ai', ?2, ?3, ?4, ?5)",
            params![job, s.text, s.at, run, seq],
        )?;
    }
    if let Some(doing) = &c.doing {
        conn.execute(
            "UPDATE runs SET doing = ?1 WHERE job_id = ?2 AND run = ?3 AND ended_at IS NULL \
             AND doing IS NOT ?1",
            params![doing, job, run],
        )?;
    }
    for d in &c.denied {
        conn.execute(
            "INSERT OR IGNORE INTO denials (job_id, run, n, at, tool, what, layer, by, rule, why, agent) \
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11)",
            params![
                job,
                run,
                sql_int(d.n)?,
                d.at,
                d.tool,
                d.what,
                d.layer,
                d.by,
                d.rule,
                d.why,
                d.agent
            ],
        )?;
    }
    for h in &c.helpers {
        write_helper(conn, job, run, h)?;
    }
    Ok(())
}
