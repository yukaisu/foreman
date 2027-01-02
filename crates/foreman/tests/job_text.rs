//! 指令印的中文、資料檔放哪、結束碼怎麼分，以及「人下的指令送出時帶的是他看到的版本號」。
//!
//! 邊界：直接叫 `cmd_job` 的函式，不起執行檔。每種歷史、停下原因、狀態、去處各造一個，比開頭的字；
//! 「造全了沒有」由各自的 `kind` 函式守：那幾個 `match` 不寫 `_ =>`，`foreman-core` 多一種時這支編譯不過，
//! 要補一個樣本才會綠。
//! 保護不到：句子後半的細節（只比開頭）；執行檔接上這些函式的那一段（`cli_job.rs`）。
#![allow(clippy::unwrap_used, clippy::expect_used)]

mod store_common;

use foreman::cmd_job::text::{self, Aside, DeniedItem, StallItem, Steps};
use foreman::cmd_job::{act, code, db_path};
use foreman::guard::model::OFF_RULE;
use foreman::guard::{BY_AUTO_MODE, Layer};
use foreman::inbox::door::Door;
use foreman::store::denials::{Denied, DeniedRow};
use foreman::store::helpers::{HelperEnd, HelperNote, HelperRow, LINE, REPLY, ROUND, RunPlace};
use foreman::store::read::Reader;
use foreman::store::stall::{self, Key, Ring, StallCheck, State};
use foreman::store::writer::Writer;
use foreman::store::{
    Actor, By, Move, MoveAct, NewJob, Opening, Read, SettledPending, Shelf, StoreError, WrapUp,
};
use foreman::worker::stall::Look;
use foreman_core::decide::Swap;
use foreman_core::decide::{
    AutoFrom, AutoWhy, EditorPick, Event, Note, RecoverHow, Refusal, ResolvedIn, Skip, Status,
    WakeWhy, Why,
};
use foreman_core::place::Place;
use foreman_core::table::{Table, parse};
use std::collections::BTreeSet;
use std::ffi::OsString;
use std::path::{Path, PathBuf};
use store_common::{clock, new_job, readable, temp_dir};

fn demo_table() -> Table {
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples/tables/demo-gates.toml");
    parse(&std::fs::read_to_string(path).unwrap()).unwrap()
}

fn note_kind(n: &Note) -> &'static str {
    match n {
        Note::Opened => "opened",
        Note::Started => "started",
        Note::Skipped { .. } => "skipped",
        Note::Entered { .. } => "entered",
        Note::Passed { .. } => "passed",
        Note::WentBack { .. } => "went_back",
        Note::Stopped { .. } => "stopped",
        Note::Approved { .. } => "approved",
        Note::Rejected { .. } => "rejected",
        Note::Retried { .. } => "retried",
        Note::Redone { .. } => "redone",
        Note::RepickedLater { .. } => "repicked_later",
        // 重跑與退回去修各寫一句，各要一個樣本。
        Note::Recovered {
            how: RecoverHow::Again,
            ..
        } => "recovered",
        Note::Recovered {
            how: RecoverHow::Fix,
            ..
        } => "recovered_fix",
        Note::FactGiven { .. } => "fact_given",
        Note::Finished => "finished",
        Note::Cancelled => "cancelled",
        Note::Halted { .. } => "halted",
        Note::Moved { .. } => "moved",
        Note::StartPressed => "start_pressed",
        Note::WorkerLost { .. } => "worker_lost",
        Note::Dropped { .. } => "dropped",
        Note::Reopened { .. } => "reopened",
        Note::Retitled { .. } => "retitled",
        Note::StreamChanged { .. } => "stream_changed",
        Note::TypeChanged { .. } => "type_changed",
        Note::BriefChanged { .. } => "brief_changed",
        Note::DigestJoined { .. } => "digest_joined",
        Note::ChildAdded { .. } => "child_added",
        Note::AddRefused { .. } => "add_refused",
        Note::Attached { .. } => "attached",
        Note::ChildAttached { .. } => "child_attached",
        Note::Detached { .. } => "detached",
        Note::ChildDetached { .. } => "child_detached",
        Note::WaitsChanged { .. } => "waits_changed",
        Note::ChildWaitsChanged { .. } => "child_waits_changed",
        Note::WaitSet { .. } => "wait_set",
        Note::WaitOver { .. } => "wait_over",
        Note::ChildPlanPassed { .. } => "child_plan_passed",
        Note::TableSwitched { .. } => "table_switched",
        Note::CriteriaGiven { .. } => "criteria_given",
        Note::CriteriaLocked { .. } => "criteria_locked",
        Note::NoCriteria { .. } => "no_criteria",
        Note::CriteriaChanged { .. } => "criteria_changed",
        Note::Judged { .. } => "judged",
        Note::QuotaHit { .. } => "quota_hit",
        Note::Stalled { .. } => "stalled",
        Note::RiskSet { .. } => "risk_set",
        Note::PlanLookSet { .. } => "plan_look_set",
        Note::PlanLookCleared { .. } => "plan_look_cleared",
        Note::Granted { .. } => "granted",
        Note::GrantPassed { .. } => "grant_passed",
        Note::AgreedPassed { .. } => "agreed_passed",
        Note::AgreedReviewed { .. } => "agreed_reviewed",
        Note::AutoReturned { .. } => "auto_returned",
        Note::WrapUpPassed { .. } => "wrap_up_passed",
        Note::AutoStarted { .. } => "auto_started",
        Note::ByEditor { .. } => "by_editor",
        Note::EditorPicked { .. } => "editor_picked",
        Note::PressedForYou { .. } => "pressed_for_you",
        Note::CriteriaDraftEdited { .. } => "criteria_draft_edited",
        Note::Asked { .. } => "asked",
        Note::Answered { .. } => "answered",
        Note::QuestionAnswered { .. } => "question_answered",
        Note::WakeStarted { .. } => "wake_started",
        Note::WakeResumed { .. } => "wake_resumed",
        Note::WakeDone { .. } => "wake_done",
        Note::WakeFailed { .. } => "wake_failed",
        Note::TakenToEditor { .. } => "taken_to_editor",
        Note::HandedBack { .. } => "handed_back",
        Note::EditorDropped { .. } => "editor_dropped",
    }
}

fn why_kind(w: &Why) -> &'static str {
    match w {
        Why::Gate => "gate",
        Why::WrapUp => "wrap_up",
        Why::Failed { .. } => "failed",
        Why::Broken { .. } => "broken",
        Why::MissingFact { .. } => "missing_fact",
        Why::ChildCancelled { .. } => "child_cancelled",
        Why::AfterCancelled { .. } => "after_cancelled",
    }
}

fn status_kind(s: &Status) -> &'static str {
    match s {
        Status::Pending => "pending",
        Status::Ready { .. } => "ready",
        Status::Running { .. } => "running",
        Status::WaitingYou { .. } => "waiting_you",
        Status::WaitingChildren { open: false, .. } => "waiting_children",
        Status::WaitingChildren { open: true, .. } => "open_children",
        Status::Halted { .. } => "halted",
        Status::Done => "done",
        Status::Cancelled => "cancelled",
    }
}

fn skip_kind(s: &Skip) -> &'static str {
    match s {
        Skip::CondFalse { .. } => "cond_false",
        Skip::NoChildren => "no_children",
        Skip::ApprovedBefore => "approved_before",
        Skip::CiFiles { seen: true } => "ci_files_seen",
        Skip::CiFiles { seen: false } => "ci_files_none",
        Skip::ByYou => "by_you",
    }
}

/// 一組樣本每一種都要有、不能重複。
fn covers<T>(samples: &[(T, &str)], kind: fn(&T) -> &'static str, total: usize) {
    let kinds: BTreeSet<&str> = samples.iter().map(|(s, _)| kind(s)).collect();
    assert_eq!(kinds.len(), samples.len(), "樣本有重複的種類");
    assert_eq!(kinds.len(), total, "樣本沒造全：{kinds:?}");
}

fn reason() -> String {
    "測試沒過".to_string()
}

/// 退回滿那麼多次的那一筆才寫下一次換人；前後幾次、不換人的格子不寫。
#[test]
fn the_return_that_changes_the_reviewer_says_so() {
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tables/small-fix.toml");
    let table = parse(&std::fs::read_to_string(path).unwrap()).unwrap();
    let at = |id: &str| table.steps.iter().position(|s| s.id == id).unwrap();
    let line = |id: &str, nth: u32| {
        let (step, to) = (at(id), at("implement"));
        let note_ = Note::WentBack {
            step,
            to,
            nth,
            max: 9,
            reason: reason(),
        };
        text::note(&note_, &Steps::new(Some(&table)))
    };
    let told = "（第 6 次，最多 9 次；下一次換一個沒參與的 AI 審）：測試沒過";
    assert!(line("code-review", 6).ends_with(told));
    for (id, nth) in [("code-review", 5), ("code-review", 7), ("checks", 6)] {
        assert!(!line(id, nth).contains("換一個"), "{id} 第 {nth} 次");
    }
}

#[test]
fn a_look_says_which_one_is_stuck_or_that_the_time_came() {
    let why = [WakeWhy::Stuck { job: 21, run: 3 }, WakeWhy::Due { at: 1 }];
    let want = "工作 21 停下等使用者超過 4 小時、排的時間到了";
    assert_eq!(text::wake_why(&why), want);
}

#[test]
fn every_history_note_reads_as_a_chinese_line() {
    let table = demo_table();
    let steps = Steps::new(Some(&table));
    let samples: Vec<(Note, &str)> = vec![
        (Note::Opened, "開了"),
        (Note::Started, "開始走"),
        (
            Note::Skipped {
                step: 1,
                why: Skip::CondFalse {
                    fact: "extra".into(),
                },
            },
            "第 2 格 extra-check 跳過：條件不成立（extra）",
        ),
        (
            Note::Entered {
                step: 0,
                run: 4,
                entry: 2,
            },
            "第 1 格 look 開始做（第 2 次進這一格",
        ),
        (Note::Passed { step: 0, run: 1 }, "第 1 格 look 過了"),
        (
            Note::WentBack {
                step: 2,
                to: 0,
                nth: 1,
                max: 3,
                reason: reason(),
            },
            "第 3 格 final 不過，退回第 1 格 look（第 1 次，最多 3 次）：測試沒過",
        ),
        (
            Note::Stopped {
                step: 0,
                run: 1,
                why: Why::Gate,
            },
            "第 1 格 look 停下等你：關卡",
        ),
        (Note::Approved { step: 0 }, "第 1 格 look 核准了"),
        (
            Note::Rejected {
                step: 2,
                to: Some(0),
                note: "重看".into(),
            },
            "第 3 格 final 退回第 1 格 look：重看",
        ),
        (
            Note::Retried { step: 2, to: 0 },
            "第 3 格 final 再試，從第 1 格 look 重做",
        ),
        (
            Note::Recovered {
                step: 1,
                to: 1,
                how: RecoverHow::Again,
            },
            "第 2 格 extra-check 查原因的 AI 判「再跑一次多半會過」，程式自己重跑第 2 格 extra-check",
        ),
        (
            Note::Recovered {
                step: 2,
                to: 0,
                how: RecoverHow::Fix,
            },
            "第 3 格 final 查原因的 AI 判「做事的 AI 改得了」，程式帶著查到的原因從第 1 格 look 重做",
        ),
        (
            Note::FactGiven {
                step: 1,
                fact: "extra".into(),
            },
            "第 2 格 extra-check 補上資料 extra",
        ),
        (Note::Finished, "走完了"),
        (Note::Cancelled, "取消了"),
        (
            Note::Halted { step: 0, run: 2 },
            "第 1 格 look 做到一半被停掉",
        ),
        (
            Note::Moved {
                to: Place::ThisWeek,
            },
            "移到本週",
        ),
        (Note::StartPressed, "按了開始"),
        (
            Note::WorkerLost {
                step: 0,
                run: 2,
                nth: 1,
                max: 3,
            },
            "第 1 格 look 的工人不見了（連續第 1 次，最多重派 3 次）",
        ),
        (
            Note::QuotaHit { step: 0, run: 2 },
            "第 1 格 look 的 AI 撞到額度、先收掉，帳號放開後接著做（不算失敗）",
        ),
        (
            Note::Stalled { step: 0, run: 2 },
            "第 1 格 look 另一個 AI 看過，判定卡住了：停掉重做",
        ),
        (
            Note::Dropped {
                reason: "重複了".into(),
                merged_into: Some(7),
                from: Place::ThisWeek,
                was: Status::Pending,
            },
            "放棄了，併進工作 7：重複了",
        ),
        (
            Note::Reopened {
                to: Place::Later,
                from: None,
                left: None,
            },
            "重新開啟，放回「以後」",
        ),
        (
            Note::Retitled {
                from: "搜尋結果加上庫存".into(),
                to: "搜尋結果顯示庫存".into(),
            },
            "標題從「搜尋結果加上庫存」改成「搜尋結果顯示庫存」",
        ),
        (
            Note::DigestJoined {
                key: "a".into(),
                title: "看看「外掛\n商店」值不值得用".into(),
            },
            "每日整理那天又按了一則〔現在就想試〕，加進這件：看看「外掛 商店」值不值得用",
        ),
        (
            Note::TypeChanged {
                from: Some("topic".into()),
                to: "measure".into(),
            },
            "類型從「討論與選型」改成「量測與實驗」",
        ),
        (
            Note::StreamChanged {
                from: None,
                to: Some("找書".into()),
                why: None,
                editor: false,
            },
            "設了主線「找書」",
        ),
        (
            Note::ChildAdded {
                job: 21,
                title: "派小幫手".into(),
                why: None,
            },
            "底下加了工作 21「派小幫手」",
        ),
        (
            Note::AddRefused {
                count: 2,
                changes: 0,
                reason: "第 2 件要等工作 9，它不在底下".into(),
                again_at: Some(1),
            },
            "AI 要加的 2 件都沒有加：第 2 件要等工作 9，它不在底下。10 分鐘後再叫它看一次",
        ),
        (
            Note::Attached {
                to: 30,
                title: "首頁改版".into(),
                why: "跟首頁改版是同一件事".into(),
            },
            "收到工作 30「首頁改版」底下：跟首頁改版是同一件事",
        ),
        (
            Note::ChildAttached {
                job: 21,
                title: "派小幫手".into(),
                why: "同一件事".into(),
                by_editor: false,
            },
            "把工作 21「派小幫手」收到底下：同一件事",
        ),
        (
            Note::Detached {
                from: 20,
                title: "把基礎功能補齊".into(),
                why: "這件跟這批無關".into(),
            },
            "從工作 20「把基礎功能補齊」底下拿出來：這件跟這批無關",
        ),
        (
            Note::ChildDetached {
                job: 21,
                title: "派小幫手".into(),
                why: "這件跟這批無關".into(),
            },
            "底下的工作 21「派小幫手」拿出去了：這件跟這批無關",
        ),
        (
            Note::ChildPlanPassed {
                job: 21,
                title: "派小幫手".into(),
            },
            "底下的工作 21「派小幫手」計畫審過，照〔子線計畫審過就直接做〕由程式過了",
        ),
        (
            Note::WaitsChanged {
                added: vec![23],
                removed: vec![21],
                gone: vec![],
                why: "23 先做才有資料".into(),
                by_ai: false,
            },
            "改了先後，多等工作 23、不等工作 21：23 先做才有資料",
        ),
        (
            Note::ChildWaitsChanged {
                job: 22,
                title: "換圖示".into(),
                added: vec![23],
                removed: vec![21],
                why: "23 先做才有資料".into(),
                by_ai: false,
            },
            "底下的工作 22「換圖示」改了先後，多等工作 23、不等工作 21：23 先做才有資料",
        ),
        (
            Note::TableSwitched {
                from: "aa".into(),
                to: "bb".into(),
                how: "move_back".into(),
                step: Some(0),
                why: "補看".into(),
            },
            "換到 另一版（原本 另一版），退回第 1 格 look 重做：補看",
        ),
        (
            Note::CriteriaGiven {
                step: 0,
                run: 2,
                count: 2,
                after_lock: false,
            },
            "第 1 格 look 交了完成條件 2 條（草稿，核准時鎖住）",
        ),
        (
            Note::CriteriaLocked {
                step: 1,
                version: 1,
                items: vec!["甲".into(), "乙".into()],
                approved: false,
            },
            "第 2 格 extra-check 沒經過核准，照表鎖住完成條件第 1 版（2 條）：1. 甲　2. 乙",
        ),
        (
            Note::NoCriteria { step: 1 },
            "第 2 格 extra-check 要鎖完成條件，但沒有格子交過",
        ),
        (
            Note::CriteriaChanged {
                version: 2,
                items: vec!["甲".into()],
                why: "乙不用了".into(),
            },
            "完成條件改成第 2 版（1 條），理由：乙不用了：1. 甲",
        ),
        (
            Note::Judged {
                step: 2,
                run: 6,
                version: 2,
                met: 1,
                not_met: 0,
                cant_tell: 1,
                by_checks: 0,
            },
            "第 3 格 final 照完成條件第 2 版逐條判：達到 1 條、沒達到 0 條、看不出來 1 條",
        ),
        (
            Note::RiskSet {
                from: "low".into(),
                to: "high".into(),
            },
            "風險從低改成高",
        ),
        (
            Note::PlanLookSet {
                who: "review".into(),
                why: Some("會刪資料".into()),
                risk_from: Some("low".into()),
            },
            "審計畫的 AI 標了，計畫要使用者本人看：會刪資料（風險從低改成高）",
        ),
        (
            Note::BriefChanged {
                who: "editor".into(),
                purpose: Some(Swap {
                    from: None,
                    to: "新目標".into(),
                }),
                about: None,
                why: "他說改成\n看哪家店".into(),
                clash: None,
            },
            "編輯器裡的 AI 改了目標，原因：「他說改成 看哪家店」",
        ),
        (
            Note::PlanLookCleared {
                risk_to: Some("low".into()),
            },
            "拿掉了「計畫要使用者本人看」，風險改成低",
        ),
        (
            Note::Granted {
                what: "plan".into(),
                on: true,
                label: None,
            },
            "勾了〔計畫審過就直接做〕",
        ),
        (
            Note::GrantPassed {
                step: 2,
                what: "merge".into(),
            },
            "第 3 格 final 照〔檢查過了就自己合〕由程式過了",
        ),
        (
            Note::AgreedPassed {
                step: 2,
                from: "3f2a91c5d0".into(),
                main: "8be0d47aa1".into(),
                places: vec![
                    ResolvedIn {
                        path: "src/a.rs".into(),
                        n: 2,
                        lines: 14,
                    },
                    ResolvedIn {
                        path: "b\nc".into(),
                        n: 1,
                        lines: 0,
                    },
                ],
            },
            "第 3 格 final 照你先前同意的那一版（3f2a91c）由程式過了：之後只多了主分支的內容（到 8be0d47）與解衝突的地方：\
             src/a.rs 2 處（共 14 行）、b c 1 處（共 0 行）",
        ),
        (
            Note::AgreedReviewed {
                step: 2,
                from: "3f2a91c5d0".into(),
                agreed_at: 0,
            },
            "第 3 格 final 你 1/1 08:00 按過合併的是 3f2a91c；之後 AI 改過、另一個 AI 審過，照你先前的同意合",
        ),
        (
            Note::AutoReturned {
                step: 2,
                to: 0,
                why: AutoWhy::WordsWaiting,
                head: "3f2a91c5d0".into(),
                said: Some(4),
                from: AutoFrom::Gate,
            },
            "第 3 格 final 你在〔對話〕說的話還沒有 AI 讀到，自動退回第 1 格 look（〔做到好〕還開著）",
        ),
        (
            Note::WrapUpPassed { step: 2 },
            "第 3 格 final 剩下的事都處理完，由程式過了",
        ),
        (
            Note::AutoStarted { step: 1 },
            "第 2 格 extra-check 由程式過了：AI 看過說能自己做，這個專案設成不用等你按",
        ),
        (
            Note::ByEditor { step: 1 },
            "第 2 格 extra-check 由編輯器裡的 AI 代按",
        ),
        (
            Note::PressedForYou {
                said: "可以".to_string(),
                said_at: 0,
            },
            "由編輯器裡的 AI 代按，你 1/1 08:00 說「可以」",
        ),
        (
            Note::EditorPicked {
                step: 1,
                picks: vec![EditorPick {
                    job: 12,
                    choice: "b".to_string(),
                    text: "照舊版做完".to_string(),
                }],
            },
            "第 2 格 extra-check 編輯器裡的 AI 代選：工作 12 選「照舊版做完」",
        ),
        (
            Note::CriteriaDraftEdited {
                items: vec!["甲".into()],
                why: "乙不用了".into(),
            },
            "完成條件草稿改了（1 條），理由：乙不用了：1. 甲",
        ),
        (
            Note::Asked {
                step: 1,
                run: 4,
                count: 2,
            },
            "第 2 格 extra-check 的 AI 問了你 2 題",
        ),
        (
            Note::Answered { step: 1, run: 4 },
            "第 2 格 extra-check 問的題都答完了，AI 接回同一段對話接著做",
        ),
        (
            Note::QuestionAnswered {
                question: 3,
                text: "匯出成哪種格式？".into(),
                key: "csv".into(),
                picked: "CSV".into(),
                how: "default".into(),
                was: None,
            },
            "「匯出成哪種格式？」沒回，照預設選了 CSV",
        ),
        (
            Note::Redone { step: 1, to: 0 },
            "第 2 格 extra-check 因為改選，回到第 1 格 look 重做",
        ),
        (
            Note::RepickedLater {
                from: 713,
                question: 3,
                text: "匯出成哪種格式？".into(),
                was: "CSV".into(),
                now: "Excel".into(),
                now_key: "xlsx".into(),
            },
            "從工作 713 改選另開：「匯出成哪種格式？」當時選「CSV」，改成「Excel」",
        ),
        (
            Note::TakenToEditor { step: 1 },
            "第 2 格 extra-check 拿到編輯器改",
        ),
        (
            Note::HandedBack {
                step: 1,
                note: "按鈕字\n改短".into(),
            },
            "第 2 格 extra-check 從編輯器交還，編輯器的 AI 記的改了什麼：按鈕字 改短",
        ),
        (
            Note::EditorDropped { step: 1 },
            "第 2 格 extra-check 在編輯器說不改了",
        ),
    ];
    covers(&samples, note_kind, 65);
    for (n, want) in &samples {
        let got = text::note(n, &steps);
        assert!(
            got.starts_with(want),
            "{n:?} 印成「{got}」，要以「{want}」開頭"
        );
    }
    let dropped = Note::Dropped {
        reason: "不做了".into(),
        merged_into: None,
        from: Place::Later,
        was: Status::Pending,
    };
    assert_eq!(text::note(&dropped, &steps), "放棄了：不做了");
    // 重新開啟：從上面那件底下拿掉、另開的，各有自己的說法。
    let reopened = |from, left| Note::Reopened {
        to: Place::ThisWeek,
        from,
        left,
    };
    assert_eq!(
        text::note(&reopened(None, Some(30)), &steps),
        "重新開啟，放回「本週」；工作 30 已經不管它了，從那件底下拿掉"
    );
    assert_eq!(
        text::note(&reopened(Some(12), None), &steps),
        "從工作 12 重新開啟，另開的這件，按〔開始〕才會動"
    );
    // 答題是人選的、照預設到期、當場照建議、沿用，各有自己的說法。
    let chosen = Note::QuestionAnswered {
        question: 3,
        text: "匯出成哪種格式？".into(),
        key: "xlsx".into(),
        picked: "Excel".into(),
        how: "chosen".into(),
        was: None,
    };
    assert_eq!(
        text::note(&chosen, &steps),
        "「匯出成哪種格式？」你選了 Excel"
    );
    // 交題目當下程式照建議答的、沿用你之前選的：不寫成「沒回」，也不寫成你又選了一次。
    for (how, want) in [
        (
            "auto",
            "「匯出成哪種格式？」AI 先照建議選了 Excel，你還能改",
        ),
        ("kept", "「匯出成哪種格式？」沿用你之前選的 Excel"),
    ] {
        let n = Note::QuestionAnswered {
            question: 3,
            text: "匯出成哪種格式？".into(),
            key: "xlsx".into(),
            picked: "Excel".into(),
            how: how.into(),
            was: None,
        };
        assert_eq!(text::note(&n, &steps), want);
    }
    // Asked 那句不寫停不停：當場答掉的緊接著就是答了。
    let asked = Note::Asked {
        step: 1,
        run: 4,
        count: 1,
    };
    assert!(!text::note(&asked, &steps).contains("停著"));
    // 改選：寫出從哪個改成哪個。
    let repicked = Note::QuestionAnswered {
        question: 3,
        text: "匯出成哪種格式？".into(),
        key: "xlsx".into(),
        picked: "Excel".into(),
        how: "chosen".into(),
        was: Some("CSV".into()),
    };
    assert_eq!(
        text::note(&repicked, &steps),
        "改選「匯出成哪種格式？」：從「CSV」改成「Excel」"
    );
    // 關卡退回到「取消這件工作」、移回還沒決定，各有自己的說法。
    let cancel = Note::Rejected {
        step: 0,
        to: None,
        note: "不做了".into(),
    };
    assert_eq!(
        text::note(&cancel, &steps),
        "第 1 格 look 退回，取消這件工作：不做了"
    );
    let back = Note::Moved {
        to: Place::Undecided,
    };
    assert_eq!(text::note(&back, &steps), "改回還沒決定哪週做");
    // 看不出來的只差檢查結果、往下走了：要說得出誰會去查。
    let judged = Note::Judged {
        step: 2,
        run: 6,
        version: 2,
        met: 0,
        not_met: 0,
        cant_tell: 2,
        by_checks: 2,
    };
    assert!(
        text::note(&judged, &steps)
            .ends_with("看不出來 2 條（其中 2 條只差檢查結果，等自動檢查跑完由程式查）")
    );
    // 〔做到好〕是按鈕：不說「勾了」。
    let through = |on| Note::Granted {
        what: "through".into(),
        on,
        label: None,
    };
    assert_eq!(text::note(&through(true), &steps), "按了〔做到好〕");
    assert_eq!(text::note(&through(false), &steps), "〔做到好〕停了");
    let by = Note::GrantPassed {
        step: 2,
        what: "through".into(),
    };
    let want = "第 3 格 final 照〔做到好〕由程式過了";
    assert_eq!(text::note(&by, &steps), want);
    // 鎖之後才交的、核准時鎖住的，各有自己的說法。
    let late = Note::CriteriaGiven {
        step: 0,
        run: 3,
        count: 1,
        after_lock: true,
    };
    assert!(text::note(&late, &steps).contains("跟鎖住的不同時要你核准才換上"));
    let approved = Note::CriteriaLocked {
        step: 1,
        version: 1,
        items: vec!["甲".into()],
        approved: true,
    };
    assert!(
        text::note(&approved, &steps).starts_with("第 2 格 extra-check 核准時鎖住完成條件第 1 版")
    );
    // 主線改動四種組合各一句（資料檔那層不會寫「沒有改成沒有」，照樣印得出來）。
    let stream = |from: Option<&str>, to: Option<&str>| Note::StreamChanged {
        from: from.map(str::to_string),
        to: to.map(str::to_string),
        why: None,
        editor: false,
    };
    let lines = [
        (stream(None, Some("找書")), "設了主線「找書」"),
        (stream(Some("找書"), None), "拿掉主線「找書」"),
        (
            stream(Some("找書"), Some("vfa")),
            "主線從「找書」改成「vfa」",
        ),
        (stream(None, None), "主線改成沒有"),
        // `job edit --stream` 記的原因與誰下的接在後面。
        (
            Note::StreamChanged {
                from: Some("找書".into()),
                to: Some("vfa".into()),
                why: Some("選錯了".into()),
                editor: true,
            },
            "編輯器裡的 AI 改的：主線從「找書」改成「vfa」，原因：「選錯了」",
        ),
        (
            Note::TypeChanged {
                from: None,
                to: "fix".into(),
            },
            "類型設成「修正錯誤」",
        ),
    ];
    for (n, want) in &lines {
        assert_eq!(text::note(n, &steps), *want);
    }
}

/// 停在收尾那行照剩幾件、能不能往下走寫；沒交過清單又不在本週的，要先說拉回本週，直接核准不收。
#[test]
fn wrap_up_says_what_to_do_next() {
    let steps = Steps::new(None);
    let at = Status::WaitingYou {
        step: 2,
        run: 3,
        why: Why::WrapUp,
    };
    let no_list = "程式已合併，沒有交過剩下的事清單，";
    let pull = format!("{no_list}拉回本週按開始，看過再核准");
    for (wrap_up, place, started, want) in [
        (
            WrapUp::Open(2),
            Place::ThisWeek,
            true,
            "程式已合併，還有 2 件剩下的事沒處理",
        ),
        (
            WrapUp::Open(0),
            Place::Later,
            false,
            "剩下的事都處理完了，拉回本週按開始就結束",
        ),
        (
            WrapUp::NoList,
            Place::ThisWeek,
            true,
            &format!("{no_list}看過再核准"),
        ),
        (WrapUp::NoList, Place::Later, false, &pull),
        (WrapUp::NoList, Place::ThisWeek, false, &pull),
        // 談定的事還差交代：寫幾件、第一條；只剩還在談的寫還在談幾件。補完會怎樣由 job show、接手另外印。
        (
            WrapUp::Settled(SettledPending {
                left: 2,
                talking: 1,
                first: "庫存只顯示有或沒有".to_string(),
            }),
            Place::ThisWeek,
            true,
            "程式已合併，談定的 2 件還沒交代（庫存只顯示有或沒有）",
        ),
        (
            WrapUp::Settled(SettledPending {
                left: 0,
                talking: 1,
                first: "沒貨的書要不要排後面".to_string(),
            }),
            Place::Later,
            false,
            "程式已合併，還有 1 件還在談（沒貨的書要不要排後面）",
        ),
    ] {
        let got = text::row_status(&at, Some(&wrap_up), place, started, &steps);
        assert_eq!(got, want);
        // 不收改檔的表（討論、量測、寫文件）沒有合併：同一句換成結論寫好了，其他不變。
        let mut table = demo_table();
        table.no_changes = true;
        let steps = Steps::new(Some(&table));
        let got = text::row_status(&at, Some(&wrap_up), place, started, &steps);
        assert_eq!(got, want.replace("程式已合併", "結論寫好了"));
    }
}

#[test]
fn every_status_why_skip_and_place_reads_as_chinese() {
    let table = demo_table();
    let steps = Steps::new(Some(&table));
    let whys: Vec<(Why, &str)> = vec![
        (Why::Gate, "關卡"),
        (Why::WrapUp, "等剩下的事處理完"),
        (Why::Failed { reason: reason() }, "不過，沒得退了：測試沒過"),
        (
            Why::Broken {
                reason: "逾時".into(),
                doubt: None,
            },
            "沒做完：逾時",
        ),
        (Why::MissingFact { fact: "m".into() }, "缺資料 m"),
        (Why::ChildCancelled { count: 2 }, "2 件子工作被取消"),
        (
            Why::AfterCancelled {
                count: 1,
                was: None,
            },
            "要等的工作有 1 件被取消",
        ),
    ];
    covers(&whys, why_kind, 7);
    for (w, want) in &whys {
        assert_eq!(text::why_text(w), *want);
    }

    let statuses: Vec<(Status, &str)> = vec![
        (Status::Pending, "還沒開始"),
        (
            Status::Ready { step: 1 },
            "準備判斷第 2 格 extra-check 做不做",
        ),
        (
            Status::Running { step: 0, run: 3 },
            "第 1 格 look 正在做（執行編號 3）",
        ),
        (
            Status::WaitingYou {
                step: 0,
                run: 1,
                why: Why::Gate,
            },
            "停在第 1 格 look「先看一下」等你：關卡",
        ),
        (
            Status::WaitingChildren {
                step: 2,
                run: 1,
                open: false,
            },
            "第 3 格 final 在等子工作做完",
        ),
        (
            Status::WaitingChildren {
                step: 2,
                run: 1,
                open: true,
            },
            "第 3 格 final 管著底下的工作",
        ),
        (Status::Halted { step: 0 }, "第 1 格 look 做到一半被停掉"),
        (Status::Done, "走完了"),
        (Status::Cancelled, "取消了"),
    ];
    covers(&statuses, status_kind, 9);
    for (s, want) in &statuses {
        let got = text::status(s, &steps);
        assert!(got.starts_with(want), "{s:?} 印成「{got}」");
    }

    let skips: Vec<(Skip, &str)> = vec![
        (
            Skip::CondFalse {
                fact: "extra".into(),
            },
            "條件不成立（extra）",
        ),
        (Skip::NoChildren, "沒有子工作可開"),
        (Skip::ApprovedBefore, "先前核准過，不再問"),
        (
            Skip::CiFiles { seen: true },
            "你看過了，.github/ 的內容沒再變",
        ),
        (Skip::CiFiles { seen: false }, "沒改到 .github/"),
        (Skip::ByYou, "你按了跳過"),
    ];
    covers(&skips, skip_kind, 6);
    for (s, want) in &skips {
        assert_eq!(text::skip(s), *want);
    }

    let places: Vec<&str> = Place::ALL.iter().map(|p| text::place(*p)).collect();
    assert_eq!(
        places,
        ["還沒決定哪週做", "以後", "本週", "暫停", "做完", "放棄"]
    );
    let names: BTreeSet<&str> = places.iter().copied().collect();
    assert_eq!(names.len(), Place::ALL.len(), "兩個去處印成同一句");

    // 每種「誰」各一句固定的中文（照 `By::ALL` 的順序），不認得的原樣印。
    let actors: Vec<&str> = By::ALL.iter().map(|b| text::actor(b.as_str())).collect();
    assert_eq!(actors, ["網頁", "指令", "程式"]);
    assert_eq!(text::actor("x"), "x");
}

/// `job new --now` 開好後那句：讀得回來印停在哪與版本號；讀不回來（讀不出來、找不到、讀的時候出錯）
/// 照樣說開好了，括號裡寫原因與照抄的 show 指令。
#[test]
fn opened_now_says_it_opened_even_when_reading_back_fails() {
    let dir = temp_dir("text-opened-now");
    let db = dir.join("foreman.db");
    let writer = Writer::open(&db, clock()).unwrap();
    let id = writer
        .handle()
        .open_job(NewJob {
            opening: Opening::StartNow,
            ..new_job("t")
        })
        .unwrap();
    drop(writer);
    let show = "foreman job show 1";
    let read = || Reader::open(&db).unwrap().job(id);

    let line = text::opened_now(id, "t", None, None, read(), None, show);
    assert!(
        line.starts_with("開好了：工作 1「t」，在本週開始了，現在"),
        "{line}"
    );
    assert!(line.ends_with("（第 1 版）"), "{line}");

    rusqlite::Connection::open(&db)
        .unwrap()
        .execute_batch(r#"UPDATE jobs SET state = '{"x":1}', version = version + 1 WHERE id = 1;"#)
        .unwrap();
    let back = read();
    let Ok(Some(Read::Unreadable(u))) = &back else {
        panic!("改壞的那件要讀成讀不出來：{back:?}");
    };
    let why = u.error.to_string();
    assert!(why.starts_with("工作 1 存的狀態讀不回來"), "{why}");
    assert_eq!(
        text::opened_now(id, "t", None, None, back, None, show),
        format!(
            "開好了：工作 1「t」，在本週開始了（讀不回現在停在哪：{why}；用 foreman job show 1 看）"
        )
    );
    assert_eq!(
        text::opened_now(id, "t", None, None, Ok(None), None, show),
        "開好了：工作 1「t」，在本週開始了（讀不回現在停在哪：資料檔裡找不到這件；用 foreman job show 1 看）"
    );
    assert_eq!(
        text::opened_now(id, "t", None, None, Err(StoreError::Closed), None, show),
        format!(
            "開好了：工作 1「t」，在本週開始了（讀不回現在停在哪：{}；用 foreman job show 1 看）",
            StoreError::Closed
        )
    );
}

#[test]
fn steps_fall_back_to_the_number_when_the_table_cannot_be_read() {
    let steps = Steps::new(None);
    assert_eq!(steps.titled(0), "第 1 格");
    let waiting = Status::WaitingYou {
        step: 0,
        run: 1,
        why: Why::Gate,
    };
    assert_eq!(text::status(&waiting, &steps), "停在第 1 格 等你：關卡");
    let table = demo_table();
    let steps = Steps::new(Some(&table));
    assert_eq!(steps.titled(2), "第 3 格 final「最後確認」");
    assert_eq!(steps.name(2), "第 3 格 final");
    assert_eq!(steps.titled(9), "第 10 格", "表裡沒有那一格就只印序號");
}

#[test]
fn ago_rounds_down_at_each_boundary() {
    let now = 10_000_000_000;
    let cases = [
        (59_999, "剛剛"),
        (60_000, "1 分鐘前"),
        (3_599_999, "59 分鐘前"),
        (3_600_000, "1 小時前"),
        (86_399_999, "23 小時前"),
        (86_400_000, "1 天前"),
        (-5_000, "剛剛"),
    ];
    for (diff, want) in cases {
        assert_eq!(text::ago(now, now - diff), want, "差 {diff} 毫秒");
    }
}

/// 人下的指令送出時，版本號用的是「讀出來給人看的那一列」：那一列讀出來之後工作被改了，就要被擋下。
/// `send` 自己重讀一次再送的話，這裡會變成照做，測試紅。
#[test]
fn send_uses_the_version_from_the_row_shown_and_a_changed_job_is_stale() {
    let dir = temp_dir("job-text-send");
    let db = dir.join("foreman.db");
    let w = Writer::open(&db, clock()).unwrap();
    let h = w.handle();
    let door = Door::Own(w);
    let job = h.open_job(new_job("t")).unwrap();
    let shown = readable(Reader::open(&db).unwrap().job(job).unwrap().unwrap()).row;
    // 給人看過之後，別的地方把它移到以後。
    let act = MoveAct {
        job,
        mv: Move::To(Shelf::Later),
        actor: Actor::Program,
        grasp: None,
    };
    h.move_job(act).unwrap();

    let got = act::send(&door, job, shown.version, Move::To(Shelf::ThisWeek));
    assert_eq!(
        got,
        Err(StoreError::Stale {
            job,
            current: 2,
            seen: 1
        })
    );
    let now = readable(Reader::open(&db).unwrap().job(job).unwrap().unwrap()).row;
    assert_eq!(
        (now.version, now.place),
        (2, Place::Later),
        "被擋下的不能寫進去"
    );
    let actors: Vec<String> = Reader::open(&db)
        .unwrap()
        .history(job)
        .unwrap()
        .into_iter()
        .map(|h| h.actor)
        .collect();
    // 開了、移到以後各一筆；被擋下的不多出一筆。
    assert_eq!(actors, ["program", "program"]);

    // 用剛讀到的版本號送就照做，歷史記成指令。
    let applied = act::send(&door, job, 2, Move::To(Shelf::ThisWeek)).unwrap();
    assert_eq!((applied.version, applied.place), (3, Place::ThisWeek));
    let last = Reader::open(&db)
        .unwrap()
        .history(job)
        .unwrap()
        .pop()
        .unwrap();
    assert_eq!(last.actor, "cli");
}

/// 核准、退回跟 `send` 同一套：版本號用讀出來給人看的那一列，之後工作被改了就擋下、什麼都不寫。
/// `send_event` 自己重讀一次再送的話，這裡會變成照表判斷（回「不收」），測試紅。
#[test]
fn send_event_uses_the_version_from_the_row_shown_and_a_changed_job_is_stale() {
    let dir = temp_dir("job-text-send-event");
    let db = dir.join("foreman.db");
    let w = Writer::open(&db, clock()).unwrap();
    let h = w.handle();
    let door = Door::Own(w);
    let job = h.open_job(new_job("t")).unwrap();
    let shown = readable(Reader::open(&db).unwrap().job(job).unwrap().unwrap()).row;
    let act = MoveAct {
        job,
        mv: Move::To(Shelf::Later),
        actor: Actor::Program,
        grasp: None,
    };
    h.move_job(act).unwrap();

    let got = act::send_event(&door, job, shown.version, Event::Approve { run: 0 });
    assert_eq!(
        got,
        Err(StoreError::Stale {
            job,
            current: 2,
            seen: 1
        })
    );
    let now = readable(Reader::open(&db).unwrap().job(job).unwrap().unwrap()).row;
    assert_eq!(now.version, 2, "被擋下的不能寫進去");

    // 帶現在的版本號就輪到照表判斷：還沒開始的工作不收核准。
    let got = act::send_event(&door, job, 2, Event::Approve { run: 0 });
    assert_eq!(got, Err(StoreError::Refused(Refusal::NotNow)));
}

#[test]
fn db_path_prefers_the_flag_then_xdg_then_home() {
    let os = |s: &str| Some(OsString::from(s));
    let flag = PathBuf::from("my.db");
    assert_eq!(db_path(Some(&flag), os("/x"), os("/h")), Some(flag.clone()));
    assert_eq!(
        db_path(None, os("/x"), os("/h")),
        Some(PathBuf::from("/x/foreman/foreman.db"))
    );
    let home = Some(PathBuf::from("/h/.local/share/foreman/foreman.db"));
    assert_eq!(
        db_path(None, os(""), os("/h")),
        home,
        "空的 XDG_DATA_HOME 當沒設"
    );
    assert_eq!(
        db_path(None, os("rel"), os("/h")),
        home,
        "相對路徑的 XDG_DATA_HOME 當沒設"
    );
    assert_eq!(db_path(None, None, os("/h")), home);
    assert_eq!(db_path(None, None, os("")), None);
    assert_eq!(db_path(None, None, None), None);
}

#[test]
fn exit_codes_split_refused_broken_and_locked() {
    let one = [
        StoreError::Refused(Refusal::NotNow),
        StoreError::Stale {
            job: 1,
            current: 2,
            seen: 1,
        },
        StoreError::NoSuchJob(1),
        StoreError::BadGiven(String::new()),
        StoreError::EmptyProject,
        StoreError::BadMergeTarget {
            into: 1,
            detail: String::new(),
        },
    ];
    for e in &one {
        assert_eq!(code(e), 1, "{e:?}");
    }
    let two = [
        StoreError::TooNew {
            file: 9,
            program: 4,
        },
        StoreError::Db(String::new()),
        StoreError::Io(String::new()),
        StoreError::Closed,
        StoreError::Inbox(String::new()),
    ];
    for e in &two {
        assert_eq!(code(e), 2, "{e:?}");
    }
    assert_eq!(
        code(&StoreError::Locked {
            lock_file: PathBuf::new()
        }),
        3
    );
    // 送給控制程式了、沒等到回覆：不知道寫了沒，跟確定沒寫的 3 分開。
    assert_eq!(code(&StoreError::NoReply { job: Some(1) }), 4);
}

/// 格子序號是從資料檔讀出來的；被手改成極大的值時照樣印得出一句，不會溢位當掉。
#[test]
fn a_huge_step_number_does_not_overflow() {
    let n = Note::WorkerLost {
        step: usize::MAX,
        run: u64::MAX,
        nth: u32::MAX,
        max: u32::MAX,
    };
    let got = text::note(&n, &Steps::new(None));
    assert!(
        got.starts_with(&format!("第 {} 格 的工人不見了", usize::MAX)),
        "{got}"
    );
}

/// 「還有多久」：分鐘無條件捨去，不到一分鐘、已經到了各有一句；天、小時、分只印不是 0 的。
#[test]
fn later_rounds_down_to_minutes_and_skips_zero_parts() {
    let now = 1_000_000_000;
    let min = 60_000;
    let cases = [
        (now - 1, "時間已經到了"),
        (now, "時間已經到了"),
        (now + 1, "不到 1 分鐘後"),
        (now + min - 1, "不到 1 分鐘後"),
        (now + min, "1 分後"),
        (now + 2 * 60 * min - 1, "1 小時 59 分後"),
        (now + 2 * 60 * min, "2 小時後"),
        (now + 24 * 60 * min, "1 天後"),
        (now + 27 * 60 * min + 5 * min, "1 天 3 小時 5 分後"),
        (now + 24 * 60 * min + 5 * min, "1 天 5 分後"),
    ];
    for (at, want) in cases {
        assert_eq!(text::later(now, at), want, "差 {} 毫秒", at - now);
    }
    assert_eq!(text::earliest(now, now), "最早時間已經到了");
    assert_eq!(text::earliest(now, now + 2 * 60 * min), "最早 2 小時後");
}

#[test]
fn waits_line_lists_each_job_then_the_earliest_time() {
    use foreman_core::start::Waited;
    let now = 1_000_000_000;
    let waits = [
        (1, Waited::NotYet),
        (3, Waited::Done),
        (4, Waited::Cancelled),
    ];
    assert_eq!(
        text::waits_line(&waits, Some(now + 3_600_000), now),
        "開始前要等：工作 1（還沒做完）、工作 3（做完了）、工作 4（被取消了）；最早 1 小時後"
    );
    assert_eq!(
        text::waits_line(&[], Some(now), now),
        "開始前要等：最早時間已經到了"
    );
    assert_eq!(
        text::waits_line(&waits[..1], None, now),
        "開始前要等：工作 1（還沒做完）"
    );
}

/// 放棄後收尾那一行：六種狀態各一個，`skipped` 不印；卡住那句的換行縮兩格。
#[test]
fn every_tidy_state_reads_as_one_line_or_none() {
    use foreman::store::{Tidy, TidyState};
    let tidy = |state: TidyState, detail: Option<&str>| Tidy {
        job: 12,
        state,
        detail: detail.map(str::to_string),
        at: 1,
        dropped: true,
        project: "p".to_string(),
        title: "t".to_string(),
        created_at: 1,
        tries: 0,
        failing_since: None,
        next_at: None,
        saved: None,
        delete_at: None,
        since: 1,
    };
    let cases = [
        (TidyState::Todo, None, Some("放棄後收尾：等下一輪收")),
        (TidyState::Running, None, Some("放棄後收尾：正在收")),
        (
            TidyState::Retry,
            Some("gh 沒登入，在這台機器跑 gh auth login，登入後 5 分鐘內自己接著收"),
            Some("放棄後收尾：gh 沒登入，在這台機器跑 gh auth login，登入後 5 分鐘內自己接著收"),
        ),
        (
            TidyState::Done,
            Some("已關掉 PR #7；兩份資料夾已刪"),
            Some("放棄後收尾：已關掉 PR #7；兩份資料夾已刪"),
        ),
        (
            TidyState::Stuck,
            Some(
                "分支 foreman/1217-12 還有 2 個提交不在你的 repo 裡，資料夾先不刪。\n要留：git fetch",
            ),
            Some(
                "放棄後收尾卡住：分支 foreman/1217-12 還有 2 個提交不在你的 repo 裡，資料夾先不刪。\n  要留：git fetch",
            ),
        ),
        (TidyState::Skipped, None, None),
    ];
    assert_eq!(cases.len(), TidyState::ALL.len(), "六種狀態要各有一個樣本");
    for (state, detail, want) in cases {
        assert_eq!(
            text::tidy_line(&tidy(state, detail)).as_deref(),
            want,
            "{state:?}"
        );
    }
}

fn denied_row(run: u64, n: u64, d: Denied) -> DeniedRow {
    let denied = Denied { n, ..d };
    DeniedRow {
        run,
        step: Some(1),
        denied,
    }
}

/// 擋下的兩行：想做什麼照工具換字；誰擋的分得開（清單、Claude Code、模型判斷、模型判斷沒開著）；不認得的照原字印。
#[test]
fn denied_lines_say_what_and_who() {
    let table = demo_table();
    let steps = Steps::new(Some(&table));
    let d = |tool: &str, what: &str| Denied {
        tool: tool.to_string(),
        what: what.to_string(),
        layer: "list".to_string(),
        ..Denied::default()
    };
    let first = |d: Denied| text::denied_lines(&denied_row(2, 1, d), &steps)[0].clone();
    let place = format!("{}（執行編號 2）", steps.name(1));
    for (tool, what, want) in [
        ("Bash", "gh pr merge 4", "想下指令：gh pr merge 4"),
        ("Read", "/a", "想讀：/a"),
        ("Write", "/a", "想寫：/a"),
        ("Edit", "/a", "想改：/a"),
        ("WebFetch", "", "想用 WebFetch"),
        ("", "", "想做一件控制程式不認得的事"),
        // AI 寫的字不能動到終端機：換行、Esc、改變文字方向的字換成空白。
        (
            "Bash",
            "a\nb\u{1b}[2J\u{202e}c\u{61c}d",
            "想下指令：a b [2J c d",
        ),
    ] {
        assert_eq!(first(d(tool, what)), format!("{place}{want}"));
    }
    let lost = DeniedRow {
        step: None,
        ..denied_row(3, 1, d("Read", "/a"))
    };
    assert_eq!(
        text::denied_lines(&lost, &steps)[0],
        "（執行編號 3）想讀：/a"
    );
    // 小幫手下的寫得出是小幫手，其他字不變。
    let helper = Denied {
        agent: Some("a1b2".to_string()),
        ..d("Bash", "gh pr merge 4")
    };
    assert_eq!(
        first(helper),
        format!("{place}小幫手想下指令：gh pr merge 4")
    );
    let second = |layer: &str, by: Option<&str>, rule: Option<&str>, why: Option<&str>| {
        let row = Denied {
            layer: layer.to_string(),
            by: by.map(str::to_string),
            rule: rule.map(str::to_string),
            why: why.map(str::to_string),
            ..d("Bash", "x")
        };
        text::denied_lines(&denied_row(2, 1, row), &steps)[1].clone()
    };
    for (got, want) in [
        (
            second("list", None, Some("demo-merge"), Some("合併由控制程式做")),
            "控制程式的清單擋的：合併由控制程式做（規則 demo-merge）",
        ),
        (
            second("claude_code", None, None, None),
            "Claude Code 自己擋的",
        ),
        (
            second("claude_code", Some("auto_mode"), None, Some("會改到別處")),
            "模型判斷擋的：會改到別處",
        ),
        (
            second("list", None, Some("model-off"), None),
            "模型判斷沒開著（規則 model-off）",
        ),
        (second("claude_code", Some("新的"), None, None), "新的 擋的"),
        (second("別層", None, None, None), "別層 擋的"),
        (
            second("claude_code", Some(""), None, None),
            "Claude Code 自己擋的",
        ),
        (second("", None, None, None), "沒記到是誰擋的"),
    ] {
        assert_eq!(got, want);
    }
}

/// 終端機與網頁各組一次「想做什麼」「誰擋的」，兩邊都照同一張表比（另一邊在 web/tests/text.test.mjs）：
/// 改了一邊的字、或多一種擋法沒補表，就會紅。
#[test]
fn denied_lines_match_the_table_shared_with_the_web_page() {
    let shared: serde_json::Value =
        serde_json::from_str(include_str!("fixtures/denied-said.json")).unwrap();
    let shared = shared.as_array().unwrap();
    let steps = Steps::new(None);
    let word = |row: &serde_json::Value, key: &str| row[key].as_str().map(str::to_string);
    for row in shared {
        let d = Denied {
            tool: word(row, "tool").unwrap(),
            layer: word(row, "layer").unwrap(),
            by: word(row, "by"),
            rule: word(row, "rule"),
            ..Denied::default()
        };
        // 終端機後面多印規則名，網頁不印。
        let rule = (d.rule.as_ref()).map_or(String::new(), |r| format!("（規則 {r}）"));
        let lost = DeniedRow {
            step: None,
            ..denied_row(1, 1, d)
        };
        let want = [
            format!("（執行編號 1）{}", row["act"].as_str().unwrap()),
            format!("{}{rule}", row["who"].as_str().unwrap()),
        ];
        assert_eq!(text::denied_lines(&lost, &steps), want, "{row}");
    }
    // 不寫 `_ =>`：多一種時這裡編譯不過，下面那行與共同對照表都要補。
    let listed = |l: Layer| match l {
        Layer::List | Layer::ClaudeCode => l.word(),
    };
    for layer in [Layer::List, Layer::ClaudeCode].map(listed) {
        assert!(
            shared.iter().any(|r| r["layer"] == layer),
            "表裡沒有 {layer}"
        );
    }
    assert!(shared.iter().any(|r| r["by"] == BY_AUTO_MODE));
    assert!(shared.iter().any(|r| r["rule"] == OFF_RULE));
}

/// 「開始做」後面接的模型：有就印（終端機的控制字元換掉）；AI 的格子結束了還沒有、或早到沒有那一列才寫沒寫；
/// 還在跑、程式做的格子不印。
#[test]
fn model_tail_only_says_missing_when_an_ai_run_is_over() {
    let db = temp_dir("model-tail").join("foreman.db");
    let w = Writer::open(&db, clock()).unwrap();
    let id = w
        .handle()
        .open_job(store_common::started_walk_job("模型", true))
        .unwrap();
    let mut run = Reader::open(&db).unwrap().runs(id).unwrap().remove(0);
    assert!(run.ended_at.is_none() && run.model.is_none(), "{run:?}");
    assert_eq!(text::model_tail(true, Some(&run)), "", "還在跑");
    run.ended_at = Some(run.started_at);
    assert_eq!(text::model_tail(true, Some(&run)), "，模型沒寫");
    assert_eq!(text::model_tail(false, Some(&run)), "", "程式做的格子");
    assert_eq!(text::model_tail(true, None), "，模型沒寫");
    run.model = Some("claude-opus-5-6\u{1b}".to_string());
    for is_ai in [true, false] {
        assert_eq!(
            text::model_tail(is_ai, Some(&run)),
            "，模型 claude-opus-5-6"
        );
    }
}

/// 每次執行只印最早的 20 筆，其餘合成一項跟在那次最後一筆後面；不同次執行照時間排在一起。
#[test]
fn denied_items_are_cut_per_run_and_sorted_by_time() {
    let at = |run: u64, n: u64, at: i64| {
        let d = Denied {
            at,
            ..Denied::default()
        };
        denied_row(run, n, d)
    };
    let mut rows: Vec<DeniedRow> = (1..=23).map(|n| at(1, n, n as i64)).collect();
    rows.push(at(2, 1, 5));
    rows.push(at(2, 2, 100));
    let got: Vec<(i64, String)> = text::denied_items(rows)
        .into_iter()
        .map(|(at, item)| match item {
            DeniedItem::One(r) => (at, format!("{}-{}", r.run, r.denied.n)),
            DeniedItem::More { run, left } => (at, format!("{run} 還有 {left}")),
        })
        .collect();
    let mut want: Vec<(i64, String)> = (1..=20).map(|n| (n, format!("1-{n}"))).collect();
    want.insert(5, (5, "2-1".to_string()));
    want.push((20, "1 還有 3".to_string()));
    want.push((100, "2-2".to_string()));
    assert_eq!(got, want);
}

/// 第 2 格的執行編號 3 派的第 1 個，1 分鐘的時候開始；`result` 是那次執行的結果，空的是還在跑。
fn helper(end: Option<HelperEnd>, result: Option<&str>) -> HelperRow {
    HelperRow {
        run: 3,
        helper: HelperNote {
            nth: 1,
            kind: "Explore".to_string(),
            what: "找誰用到匯出指令".to_string(),
            started_at: Some(60_000),
            end,
        },
        place: Some(RunPlace {
            step: 1,
            // 控制程式過了 9 小時才發現：不能拿來當小幫手做了多久。
            ended_at: result.map(|_| 60_000 + 9 * 3_600_000),
            result: result.map(str::to_string),
        }),
    }
}

/// 結束行：1 分 8 秒的時候結束，寫著花 192 秒、用了 14 次工具。
fn helper_end(from: &str, status: Option<&str>, reported: Option<bool>) -> HelperEnd {
    let line = from == LINE;
    HelperEnd {
        at: 68_000,
        from: from.to_string(),
        status: status.map(str::to_string),
        reported,
        tools: line.then_some(14),
        ms: line.then_some(192_000),
    }
}

/// 小幫手的第二行，每一種結果一列。
#[test]
fn helper_lines_say_how_each_one_ended() {
    let table = demo_table();
    let steps = Steps::new(Some(&table));
    let now = 60_000 + 125_000;
    let lines = |row: &HelperRow| text::helper_lines(row, &steps, now);
    let done = |status, reported| Some(helper_end(LINE, status, reported));
    let completed = Some("completed");
    for (end, result, want) in [
        (
            Some(helper_end(ROUND, None, None)),
            Some("passed"),
            "沒做完：AI 中途重起，它跟著停了；停之前做了 8 秒",
        ),
        (
            done(Some("failed"), None),
            None,
            "沒做完：它自己出錯；花 3 分 12 秒、用了 14 次工具",
        ),
        (
            done(Some("killed\n\u{1b}[2J"), None),
            None,
            "沒做完：Claude Code 寫「killed  [2J」；花 3 分 12 秒、用了 14 次工具",
        ),
        (done(None, Some(false)), None, "沒記到它做完沒有"),
        (done(Some(" "), None), None, "沒記到它做完沒有"),
        (
            done(completed, Some(false)),
            None,
            "做完了但沒交回報，AI 拿不到它查到的東西；花 3 分 12 秒、用了 14 次工具",
        ),
        (
            done(completed, Some(true)),
            None,
            "做完了；花 3 分 12 秒、用了 14 次工具",
        ),
        // 只看到主 AI 收到回報：沒有次數，時間用結束減開始。
        (
            Some(helper_end(REPLY, completed, None)),
            Some("broken"),
            "做完了；花 8 秒",
        ),
        (None, None, "還在做，已經 2 分 5 秒"),
        (None, Some("passed"), "沒記到它做完沒有"),
        (None, Some("failed"), "沒記到它做完沒有"),
        (None, Some("asked"), "沒記到它做完沒有"),
        (None, Some("broken"), "沒做完：跟著 AI 一起停了"),
        (None, Some("lost"), "沒做完：跟著 AI 一起停了"),
        (None, Some("halted"), "沒做完：跟著 AI 一起停了"),
        (None, Some("limited"), "沒做完：跟著 AI 一起停了"),
        (None, Some("cancelled"), "沒做完：跟著 AI 一起停了"),
    ] {
        let [first, second] = lines(&helper(end.clone(), result));
        assert_eq!(second, want, "{end:?} {result:?}");
        let place = steps.name(1);
        assert_eq!(
            first,
            format!("{place}（執行編號 3）第 1 個：找誰用到匯出指令")
        );
    }
    // 找不到那次執行、沒寫做什麼。
    let mut lost = helper(None, None);
    lost.place = None;
    lost.helper.what = "\n".to_string();
    assert_eq!(
        lines(&lost),
        ["（執行編號 3）第 1 個", "沒記到它做完沒有"].map(str::to_string)
    );
    lost.helper.what = "a\nb\u{1b}c".to_string();
    assert_eq!(lines(&lost)[0], "（執行編號 3）第 1 個：a b c");
}

/// 時間的三種寫法；開始的時間 AI 改得到，極大極小都不會爆掉，沒有就不印。
#[test]
fn helper_times_are_short_and_never_overflow() {
    let steps = Steps::new(None);
    let said = |ms: Option<i64>, started_at: Option<i64>| {
        let mut row = helper(Some(helper_end(REPLY, Some("completed"), None)), None);
        row.helper.started_at = started_at;
        row.helper.end.as_mut().unwrap().ms = ms;
        text::helper_lines(&row, &steps, 0)[1].clone()
    };
    for (ms, want) in [
        (0, "0 秒"),
        (59_999, "59 秒"),
        (60_000, "1 分 0 秒"),
        (3_599_999, "59 分 59 秒"),
        (3_900_000, "1 小時 5 分"),
        (-5_000, "0 秒"),
    ] {
        assert_eq!(said(Some(ms), None), format!("做完了；花 {want}"));
    }
    assert_eq!(said(None, None), "做完了");
    assert_eq!(said(None, Some(i64::MAX)), "做完了；花 0 秒");
    assert!(said(None, Some(i64::MIN)).starts_with("做完了；花 "));
    let mut open = helper(None, None);
    open.helper.started_at = None;
    assert_eq!(text::helper_lines(&open, &steps, 0)[1], "還在做");
    open.helper.started_at = Some(i64::MIN);
    let forever = &text::helper_lines(&open, &steps, i64::MAX)[1];
    assert!(forever.starts_with("還在做，已經 "), "{forever}");
}

/// 擋下與小幫手照時間排在一起：小幫手放在開始的時間，沒記到開始的放在結束；同一時間小幫手先。
#[test]
fn asides_mix_denied_and_helpers_by_time() {
    let at = |n: u64, at: i64| {
        let d = Denied {
            at,
            ..Denied::default()
        };
        denied_row(1, n, d)
    };
    let end = || Some(helper_end(LINE, None, None));
    let mut only_end = helper(end(), None);
    only_end.helper.started_at = None;
    let started = helper(end(), None);
    let rows = vec![at(1, 59_000), at(2, 60_000), at(3, 67_000), at(4, 69_000)];
    let mut looked = stall_item(State::Done, 60_000);
    looked.live = false;
    let stalls = vec![looked, stall_item(State::Todo, 50_000)];
    let got: Vec<(i64, &str)> = (text::asides(rows, vec![only_end, started], stalls).iter())
        .map(|(at, a)| match a {
            Aside::Helper(_) => (*at, "小幫手"),
            Aside::Denied(_) => (*at, "擋下"),
            Aside::Stall(_) => (*at, "看卡住"),
        })
        .collect();
    let want = [
        (50_000, "看卡住"),
        (59_000, "擋下"),
        (60_000, "小幫手"),
        (60_000, "擋下"),
        (60_000, "看卡住"),
        (67_000, "擋下"),
        (68_000, "小幫手"),
        (69_000, "擋下"),
    ];
    assert_eq!(got, want);
}

/// 看卡住的一列：第 1 件第 12 次執行在第 0 格，10:00 起安靜、10:15:04 響。
fn stall_item(state: State, at: i64) -> StallItem {
    let row = StallCheck {
        detail: None,
        key: Key {
            job: 1,
            run: 12,
            ring: Ring::Quiet,
            mark: at - 904_000,
        },
        state,
        look: None,
        found: None,
        advice: None,
        why: None,
        action: None,
        no_fault: false,
        at,
        started_at: None,
        ended_at: None,
    };
    StallItem {
        step: Some(0),
        shown: stall::shown(&row).expect("skipped 不給人看"),
        row,
        live: true,
    }
}

/// 歷史裡一筆看卡住：五種給人看的樣子、三種判斷、三種原因、還沒結果的只在這次執行還在跑時寫最晚幾點、
/// 過了預計時間、查的 AI 寫的多行字與控制字元。拿掉 `plain`、拿掉切行、改字都紅。
#[test]
fn stall_lines_cover_every_state() {
    let table = demo_table();
    let steps = Steps::new(Some(&table));
    let place = format!("{}（執行編號 12）", steps.name(0));
    let now = 1_000_000;
    let lines = |item: &StallItem, now: i64| text::stall_lines(item, &steps, now);
    let first = format!("{place}另一個 AI 看有沒有卡住：15 分 4 秒沒有新動作");

    // 還沒派出去：最晚＝響的時刻＋30 分鐘＋20 分鐘。
    let waiting = stall_item(State::Todo, now);
    assert_eq!(
        lines(&waiting, now),
        [first.clone(), "還沒派出去，最晚 50 分後有結果".into()]
    );
    let late = now + 50 * 60_000;
    assert_eq!(
        lines(&waiting, late)[1],
        "還沒派出去，已經過了預計時間，還沒有結果"
    );
    let mut old = waiting;
    old.live = false;
    assert_eq!(lines(&old, now)[1], "還沒派出去");

    // 正在看：最晚＝開始看＋20 分鐘。
    let mut looking = stall_item(State::Running, now);
    looking.row.started_at = Some(now + 2 * 60_000);
    assert_eq!(lines(&looking, now)[1], "正在看，最晚 22 分後有結果");
    assert_eq!(
        lines(&looking, now + 22 * 60_000)[1],
        "正在看，已經過了預計時間，還沒有結果"
    );

    // 看完：三種判斷各一，字直接用 `Look::ALL`；查到、建議照換行分行、洗掉控制字元。
    for (look, word) in Look::ALL {
        let mut seen = stall_item(State::Done, now);
        seen.row.look = Some(look);
        seen.row.started_at = Some(now);
        seen.row.ended_at = Some(now + 133_000);
        seen.row.found = Some("最後是 flock\u{1b}[31m\n之後沒輸出\u{202e}".into());
        seen.row.advice = Some("停掉重做".into());
        assert_eq!(
            lines(&seen, now),
            [
                first.clone(),
                format!("看完（花 2 分 13 秒），判斷：{word}（這是它的看法）"),
                "查到：最後是 flock [31m".into(),
                "  之後沒輸出".into(),
                "建議：停掉重做".into(),
            ]
        );
    }
    let mut blank = stall_item(State::Done, now);
    blank.row.advice = Some(" \u{7} ".into());
    assert_eq!(
        lines(&blank, now)[1..],
        ["看完，判斷：（判斷讀不出來）（這是它的看法）".to_string()]
    );

    // 沒看成：原因照記的那句，有看到一半寫下的接一行；沒寫原因寫「（沒寫原因）」。
    let mut gave = stall_item(State::GaveUp, now);
    gave.row.why = Some("看超過 20 分鐘".into());
    assert_eq!(
        lines(&gave, now)[1..],
        ["沒看成：看超過 20 分鐘".to_string()]
    );
    gave.row.found = Some("它在等鎖".into());
    assert_eq!(lines(&gave, now)[2], "看到一半寫下的：它在等鎖");
    gave.row.why = None;
    assert_eq!(lines(&gave, now)[1], "沒看成：（沒寫原因）");

    // 滿 3 次。
    let capped = stall_item(State::Capped, now);
    assert_eq!(
        lines(&capped, now)[1..],
        ["這次執行已經看過 3 次，又安靜下來也不再派它去看".to_string()]
    );

    // 另外兩種原因的字照 `Ring::words`。
    for ring in [Ring::Long, Ring::Repeat] {
        let mut other = stall_item(State::Todo, now);
        other.row.key.ring = ring;
        let want = format!("{place}另一個 AI 看有沒有卡住：{}", ring.words());
        assert_eq!(lines(&other, now)[0], want);
    }

    // 重複那種存了細節就用細節：動作與回來的開頭是做事的 AI 的，洗過控制字元、接成一行。
    // 只有空白的細節照 `Ring::words`；安靜那種就算帶了細節也照算安靜多久。
    let mut repeat = stall_item(State::Todo, now);
    repeat.row.key.ring = Ring::Repeat;
    repeat.row.detail = Some(
        "同一個動作、同樣的結果出現了 6 次，最近一次在 10:15:00。\n動作：Bash make\u{1b}[2J。回來的開頭：「flock: failed」"
            .to_string(),
    );
    assert_eq!(
        lines(&repeat, now)[0],
        format!(
            "{place}另一個 AI 看有沒有卡住：同一個動作、同樣的結果出現了 6 次，最近一次在 10:15:00。 動作：Bash make [2J。回來的開頭：「flock: failed」"
        )
    );
    repeat.row.detail = Some(" \n ".to_string());
    assert_eq!(
        lines(&repeat, now)[0],
        format!("{place}另一個 AI 看有沒有卡住：{}", Ring::Repeat.words())
    );
    let mut quiet = stall_item(State::Todo, now);
    quiet.row.detail = Some("不該印".to_string());
    assert_eq!(lines(&quiet, now)[0], first);
}

#[test]
fn joined_pictures_stay_whole_and_hidden_letters_still_go() {
    use foreman::cmd_job::text::plain;
    for whole in [
        "👨\u{200d}👩\u{200d}👧",
        "🏳\u{fe0f}\u{200d}🌈",
        "👩🏽\u{200d}💻 好",
    ] {
        assert_eq!(plain(whole), whole);
    }
    for (bad, want) in [
        ("a\u{200d}b", "a b"),
        ("👩\u{200d}b", "👩 b"),
        ("a\u{200d}👩", "a 👩"),
        ("甲\u{202e}乙", "甲 乙"),
        ("👩\u{200b}👧", "👩 👧"),
    ] {
        assert_eq!(plain(bad), want);
    }
}

/// 統籌工作的 AI 改的先後，跟使用者自己改的分得開；沒做成的寫明是加的還是改的。
#[test]
fn what_the_lead_ai_rearranged_is_told_apart_from_yours() {
    let steps = Steps::new(None);
    for (n, want) in [
        (
            Note::AddRefused {
                count: 0,
                changes: 1,
                reason: "改先後第 1 筆（工作 23）：它不在底下".into(),
                again_at: None,
            },
            "AI 要改先後的 1 筆沒有做：改先後第 1 筆（工作 23）：它不在底下。先不自動再叫，等有新的事",
        ),
        (
            Note::AddRefused {
                count: 1,
                changes: 2,
                reason: "第 1 件沒有標題".into(),
                again_at: Some(1),
            },
            "AI 要加的 1 件、要改先後的 2 筆都沒有做：第 1 件沒有標題。10 分鐘後再叫它看一次",
        ),
        (
            Note::WaitsChanged {
                added: vec![23],
                removed: vec![],
                gone: vec![],
                why: "23 先做才有資料".into(),
                by_ai: true,
            },
            "統籌工作的 AI 改了先後，多等工作 23：23 先做才有資料",
        ),
        (
            Note::ChildWaitsChanged {
                job: 22,
                title: "換圖示".into(),
                added: vec![],
                removed: vec![21],
                why: "跟 21 無關".into(),
                by_ai: true,
            },
            "AI 改了底下的工作 22「換圖示」的先後，不等工作 21：跟 21 無關",
        ),
    ] {
        assert_eq!(text::note(&n, &steps), want);
    }
}

/// 放棄後存好了（`saved` 有值）：那句印在最前面，後面接現在的狀態——在等刪寫留到幾點（有原因用括號接）、
/// 第二段再試、刪完、動過停下。
#[test]
fn a_saved_tidy_says_where_the_work_is_before_what_happens_next() {
    use foreman::store::{Tidy, TidyState};
    const SAVED: &str = "已關掉 PR #7；還沒推的 2 個提交推到分支 foreman/1217-12（c4d5e6f），要找回就 git fetch origin foreman/1217-12";
    // 2027-01-01 09:10（台北）。
    const AT: i64 = 1_798_765_800_000;
    let tidy = |state: TidyState, detail: Option<&str>, delete_at: Option<i64>| Tidy {
        job: 12,
        state,
        detail: detail.map(str::to_string),
        at: 1,
        dropped: true,
        project: "p".to_string(),
        title: "t".to_string(),
        created_at: 1,
        tries: 0,
        failing_since: None,
        next_at: None,
        saved: Some(SAVED.to_string()),
        delete_at,
        since: 1,
    };
    let cases = [
        (
            "在等刪",
            tidy(TidyState::Todo, None, Some(AT)),
            format!("放棄後收尾：{SAVED}；兩份資料夾留到 1/1 09:10"),
        ),
        (
            "有程式在用",
            tidy(
                TidyState::Todo,
                Some("有程式在資料夾裡跑，先不刪"),
                Some(AT),
            ),
            format!("放棄後收尾：{SAVED}；兩份資料夾留到 1/1 09:10（有程式在資料夾裡跑，先不刪）"),
        ),
        (
            "第二段再試",
            tidy(TidyState::Retry, Some("收尾工人沒交結果就不在了"), Some(AT)),
            format!("放棄後收尾：{SAVED}；收尾工人沒交結果就不在了"),
        ),
        (
            "刪完",
            tidy(TidyState::Done, Some("兩份資料夾已刪"), Some(AT)),
            format!("放棄後收尾：{SAVED}；兩份資料夾已刪"),
        ),
        (
            "動過停下",
            tidy(
                TidyState::Stuck,
                Some(
                    "放棄之後資料夾裡又有變動，先不刪：AI 那份改了 src/main.rs\n確定不要了就自己刪：rm -rf x",
                ),
                Some(AT),
            ),
            format!(
                "放棄後收尾卡住：{SAVED}；放棄之後資料夾裡又有變動，先不刪：AI 那份改了 src/main.rs\n  確定不要了就自己刪：rm -rf x"
            ),
        ),
    ];
    for (case, t, want) in cases {
        assert_eq!(
            text::tidy_line(&t).as_deref(),
            Some(want.as_str()),
            "{case}"
        );
    }
}

/// 另一個 AI 查這次停下的原因：給人看的五種、三種判斷、過了預計時間、多行與控制字元。
/// `shown`、`due_at` 用真的那兩支算，數字照 `LIMIT`、`WAIT`、`MOST`。
#[test]
fn every_checkup_state_reads_as_its_lines() {
    use foreman::store::checkup::{AtStop, Checkup, MOST, Shown, State, due_at, shown};
    use foreman::worker::checkup::Verdict;
    let (min, stop) = (60_000, 1_000_000_000);
    let row = |state: State| Checkup {
        job: 3,
        run: 4,
        ran: Some(3),
        state,
        verdict: None,
        found: None,
        advice: None,
        why: None,
        at: stop,
        started_at: (state == State::Running).then_some(stop + 10 * min),
        next_at: None,
        tries: 0,
        fault: None,
        action: None,
        action_why: None,
        acted_at: None,
    };
    let lines = |c: Checkup, running: usize, now: i64| -> Vec<String> {
        let shown = shown(&c, running).expect("略過的才不給人看");
        let due = due_at(&c);
        text::checkup_lines(&AtStop { row: c, shown, due }, now)
    };
    let one = |s: &str| vec![s.to_string()];

    // 還沒結果的三種：最晚是停下後 30＋20 分、開始查後 20 分；過了換成「已經過了預計時間」。
    let now = stop + min;
    assert_eq!(due_at(&row(State::Todo)), Some(stop + 50 * min));
    assert_eq!(due_at(&row(State::Running)), Some(stop + 30 * min));
    assert_eq!(
        lines(row(State::Todo), MOST - 1, now),
        one("另一個 AI：等著查原因，最晚 49 分後有結果")
    );
    // 等著再派（上一次連不上、帶著原因與再派時間）：原因不印，照樣是等著查。
    let retrying = Checkup {
        why: Some("連不上 AI 伺服器（連線斷了）".to_string()),
        next_at: Some(stop + 5 * min),
        tries: 1,
        ..row(State::Todo)
    };
    assert_eq!(
        lines(retrying, MOST - 1, now),
        one("另一個 AI：等著查原因，最晚 49 分後有結果")
    );
    assert_eq!(
        lines(row(State::Todo), MOST, now),
        one(&format!(
            "另一個 AI：排隊等著查原因（查的 AI 同時最多 {MOST} 支），最晚 49 分後有結果"
        ))
    );
    assert_eq!(
        lines(row(State::Running), 1, stop + 12 * min),
        one("另一個 AI：正在查原因，最晚 18 分後有結果")
    );
    assert_eq!(
        lines(row(State::Running), 1, stop + 30 * min),
        one("另一個 AI：正在查原因，已經過了預計時間，還沒有結果")
    );
    assert_eq!(
        lines(row(State::Todo), 0, stop + 51 * min),
        one("另一個 AI：等著查原因，已經過了預計時間，還沒有結果")
    );

    // 查完：三種判斷各一，判斷讀不出來另寫；查的 AI 寫的字照換行分行、洗掉控制字元與改方向的字、第二行起多縮兩格。
    let found = |verdict: Option<Verdict>| Checkup {
        verdict,
        found: Some("紅的是凍住的工人\n\u{1b}[31m同一支這週也紅過\u{202e}\n\n".to_string()),
        advice: Some("按〔重試〕".to_string()),
        ..row(State::Done)
    };
    let cases = [
        (Some(Verdict::Again), "再跑一次多半會過"),
        (Some(Verdict::Fixable), "做事的 AI 改得了"),
        (Some(Verdict::You), "要你決定"),
        (None, "（判斷讀不出來）"),
    ];
    assert_eq!(
        cases.len(),
        Verdict::ALL.len() + 1,
        "三種判斷要各有一個樣本"
    );
    for (verdict, said) in cases {
        assert_eq!(
            lines(found(verdict), 0, now),
            [
                "另一個 AI 查到（這是它的看法，原本的原因照舊在上面）".to_string(),
                format!("  判斷：{said}"),
                "  查到：紅的是凍住的工人".to_string(),
                "    [31m同一支這週也紅過".to_string(),
                "  建議：按〔重試〕".to_string(),
            ],
            "{verdict:?}"
        );
    }
    // 沒寫查到、建議的那兩行不印。
    assert_eq!(
        lines(
            Checkup {
                verdict: Some(Verdict::You),
                ..row(State::Done)
            },
            0,
            now
        ),
        [
            "另一個 AI 查到（這是它的看法，原本的原因照舊在上面）",
            "  判斷：要你決定"
        ]
    );

    // 程式判成等你：最後一行寫為什麼沒自己動手（代號轉成中文、送出去被拒另一句）；程式動了手的不印。
    use foreman::store::checkup::{Action, REFUSED};
    use foreman_core::recover::Hold;
    let acted = |action: Action, why: Option<&str>| Checkup {
        verdict: Some(Verdict::Again),
        action: Some(action),
        action_why: why.map(str::to_string),
        ..row(State::Done)
    };
    let head = [
        "另一個 AI 查到（這是它的看法，原本的原因照舊在上面）",
        "  判斷：再跑一次多半會過",
    ];
    assert_eq!(
        lines(acted(Action::Wait, Some(Hold::DoneOnce.code())), 0, now),
        [
            head[0],
            head[1],
            "  程式沒自己動手：這一格已經自動處理過一次，你之後還沒處理過"
        ]
    );
    assert_eq!(
        lines(acted(Action::Wait, Some(REFUSED)), 0, now)[2],
        "  程式沒自己動手：程式要動手時被拒（多半是你正在處理，或工作已經換了樣子）"
    );
    assert_eq!(lines(acted(Action::Fix, None), 0, now), head);

    // 沒查出來：原因照存的印；有查到一半寫下的接在下一行；沒寫原因另寫。
    let gave_up = |why: Option<&str>, found: Option<&str>| Checkup {
        why: why.map(str::to_string),
        found: found.map(str::to_string),
        ..row(State::GaveUp)
    };
    assert_eq!(
        lines(gave_up(Some("查超過 20 分鐘"), None), 0, now),
        one("另一個 AI 沒查出來：查超過 20 分鐘")
    );
    assert_eq!(
        lines(
            gave_up(
                Some("查超過 20 分鐘"),
                Some("看了測試紀錄\n還沒看到工人那段")
            ),
            0,
            now
        ),
        [
            "另一個 AI 沒查出來：查超過 20 分鐘",
            "  查到一半寫下的：看了測試紀錄",
            "    還沒看到工人那段"
        ]
    );
    assert_eq!(
        lines(gave_up(None, None), 0, now),
        one("另一個 AI 沒查出來：（沒寫原因）")
    );

    // 五種狀態給人看的樣子，與略過的不給人看。
    let all: Vec<Option<Shown>> = State::ALL.iter().map(|s| shown(&row(*s), 0)).collect();
    assert_eq!(
        all,
        [
            Some(Shown::Waiting),
            Some(Shown::Checking),
            Some(Shown::Found),
            Some(Shown::NotFound),
            None
        ]
    );
    assert_eq!(due_at(&row(State::Done)), None);
    assert_eq!(due_at(&row(State::GaveUp)), None);
}
