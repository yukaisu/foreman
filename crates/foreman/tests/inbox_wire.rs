//! 指令通道一行字的長相：每種要求、每種資料檔的錯、每種拒絕原因與一份寫完的結果，轉成 JSON 跟寫死的原文逐字比，
//! 再讀回來要一樣；版本不同時讀得出「先重啟」，不是「讀不懂」。
//!
//! 邊界：只呼叫 `inbox::wire` 的讀寫，不開通道、不起程式（真的連線在 `cli_job_inbox.rs`）。
//! 逐字樣本紅了：表示通道上傳的長相改了。先把 `wire::FORMAT` 加一，再照紅的訊息更新樣本；
//! 不加一的話，舊的控制程式會把新長相當成讀不懂、不會叫人重啟。
//! 列舉種類的 `match` 不寫 `_ =>`：多一種要求或錯，這裡編不過，逼人補樣本。
//!
//! 保護不到：`Job` 裡 `Status`、`Why` 每一種沒逐一列（那兩個的長相由資料檔格式的測試釘著，改了資料檔也要升版）。
#![allow(clippy::unwrap_used, clippy::expect_used)]

use foreman::inbox::wire::{
    self, Ask, FORMAT, LoanAsk, NewAsk, NoteAsk, PressAsk, RESTART, Reply, Request,
};
use foreman::store::notes::{NoteDone, NoteRefusal};
use foreman::store::prevent_rows::{Evidence, SeenNew};
use foreman::store::sorted::{SortDone, SortLine, Taken};
use foreman::store::{
    Added, AddedHow, Applied, BlockWrite, ChoreDropped, DropTrial, Dropped, Edit, Filled,
    MainlineDone, MainlineSet, Move, NoSubWhy, NoUpgrade, Opening, OutputsMove, OutputsMoved,
    PreventDone, PreventWrite, Publish, PublishOutcome, Published, Rearrange, RearrangeWhat,
    RuleAt, SettleHow, Settled, Shelf, StoreError, SubMoved, SubRest, SubprojectDone,
    SubprojectSet, SwitchHow, TableRefusal, TookBack, UpgradeOpening, Words,
};
use foreman::store::{Gone, SettledDone, SettledGo, SettledLine};
use foreman::web::pair::PairCode;
use foreman_core::decide::{Job, Refusal, Status};
use foreman_core::place::Place;
use foreman_core::snapshot::{Snapshot, ThawError};
use foreman_core::table::{Problem, ProblemCode, Value};
use std::collections::BTreeMap;
use std::path::PathBuf;

fn words(s: &str) -> Words {
    Words::new(s).unwrap()
}

/// 每種要求各一份（`Move`、`Edit` 每一種也各一份）。
fn every_ask() -> Vec<Ask> {
    let new = NewAsk {
        project: "foreman".to_string(),
        title: "試".to_string(),
        snapshot: Snapshot {
            fingerprint: "ab".to_string(),
            body: "{}".to_string(),
        },
        given: BTreeMap::from([
            ("n".to_string(), Value::Int(3)),
            ("ok".to_string(), Value::Bool(true)),
            ("s".to_string(), Value::Str("x".to_string())),
        ]),
        after: vec![1, 2],
        not_before: Some(5),
        moved_from: Some(words("C1")),
        opening: Opening::StartNow,
        stream: Some(words("找書")),
        brief: foreman::store::Brief {
            purpose: Words::new("目標"),
            about: Words::new("說明"),
            risk_why: Words::new("理由"),
            issue: Some(412),
            know: Some("some".to_string()),
            depth: Some("deep".to_string()),
            work_type: Some("measure".to_string()),
            came_from: Some(410),
            sub: Some("後台".to_string()),
            due: Some("2027-01-08".to_string()),
        },
        under: Some(20),
    };
    let asks = vec![
        Ask::OpenJob(Box::new(new.clone())),
        Ask::OpenJob(Box::new(NewAsk {
            not_before: None,
            moved_from: None,
            opening: Opening::Undecided,
            stream: None,
            after: Vec::new(),
            given: BTreeMap::new(),
            brief: foreman::store::Brief::default(),
            under: None,
            ..new
        })),
        Ask::Move {
            job: 1,
            mv: Move::Start,
            seen: 2,
        },
        Ask::Move {
            job: 1,
            mv: Move::To(Shelf::Undecided),
            seen: 2,
        },
        Ask::Move {
            job: 1,
            mv: Move::To(Shelf::Later),
            seen: 2,
        },
        Ask::Move {
            job: 1,
            mv: Move::To(Shelf::ThisWeek),
            seen: 2,
        },
        Ask::Move {
            job: 1,
            mv: Move::To(Shelf::Paused),
            seen: 2,
        },
        Ask::Move {
            job: 1,
            mv: Move::Drop {
                reason: words("不要了"),
            },
            seen: 2,
        },
        Ask::Move {
            job: 1,
            mv: Move::MergeInto { into: 3 },
            seen: 2,
        },
        Ask::Approve {
            job: 1,
            run: 4,
            seen: 2,
        },
        Ask::Reject {
            job: 1,
            run: 4,
            note: "再看".to_string(),
            seen: 2,
        },
        Ask::Retry {
            job: 1,
            run: 4,
            seen: 2,
        },
        Ask::SendBack {
            job: 1,
            run: 4,
            note: "把去背修穩".to_string(),
            seen: 2,
        },
        Ask::Give {
            job: 1,
            run: 4,
            fact: "size".to_string(),
            value: Value::Int(5),
            seen: 2,
        },
        Ask::Edit {
            job: 1,
            edit: Edit::Title(words("新標題")),
            why: None,
            seen: 2,
        },
        Ask::Edit {
            job: 1,
            edit: Edit::Stream(Some(words("找書"))),
            why: Some(words("選錯了")),
            seen: 2,
        },
        Ask::Edit {
            job: 1,
            edit: Edit::Stream(None),
            why: None,
            seen: 2,
        },
        Ask::Edit {
            job: 1,
            edit: Edit::Type("fix".to_string()),
            why: None,
            seen: 2,
        },
        Ask::PublishTable(Publish {
            snapshot: Snapshot {
                fingerprint: "cd".to_string(),
                body: "{}".to_string(),
            },
            trial: true,
            why: words("試新版"),
        }),
        Ask::DropTrial(DropTrial {
            name: "demo".to_string(),
            why: words("不試了"),
        }),
        Ask::SwitchTable {
            job: 1,
            to: 2,
            how: SwitchHow::MoveOn,
            why: words("照新版"),
            seen: 2,
        },
        Ask::SwitchTable {
            job: 1,
            to: 2,
            how: SwitchHow::MoveBack {
                to: "mockup".to_string(),
            },
            why: words("補看"),
            seen: 2,
        },
        Ask::SwitchBack {
            job: 1,
            why: words("判錯了"),
            seen: 3,
        },
        Ask::SetCriteria {
            job: 1,
            items: vec!["甲".to_string(), "乙".to_string()],
            why: "乙寫清楚".to_string(),
            seen: 4,
        },
        Ask::Rearrange {
            job: 21,
            how: Rearrange::Detach,
            why: words("無關"),
            seen: 4,
        },
        Ask::Rearrange {
            job: 21,
            how: Rearrange::Attach { under: 30 },
            why: words("同一件事"),
            seen: 4,
        },
        Ask::Rearrange {
            job: 22,
            how: Rearrange::Wait {
                after: vec![23],
                not_after: vec![21],
            },
            why: words("23 先做才有資料"),
            seen: 1,
        },
        Ask::HoldPlan {
            job: 21,
            on: true,
            why: Some(words("會用到正式帳號")),
            seen: 3,
        },
        Ask::HoldPlan {
            job: 21,
            on: false,
            why: None,
            seen: 4,
        },
        Ask::EditBrief {
            job: 21,
            purpose: Some(words("看得到哪家店有貨")),
            about: None,
            clash: Some(words("計畫第 2 節")),
            why: words("改了主意"),
            seen: 4,
        },
        Ask::SetDue {
            job: 21,
            due: Some("2027-01-08".to_string()),
            why: words("1/8 Mac 要到手"),
            seen: 4,
        },
        Ask::SetDue {
            job: 21,
            due: None,
            why: words("不趕了"),
            seen: 5,
        },
        Ask::PickUpgrade {
            upgrade: 4,
            job: 3,
            choice: "a".to_string(),
            seen: 4,
        },
        Ask::UndoUpgrade {
            upgrade: 4,
            job: 2,
            why: words("不用補看"),
            seen: 5,
        },
        Ask::SetProject(foreman::store::Project {
            name: "demo".to_string(),
            path: "/work/demo".to_string(),
            remote: Some("https://github.com/o/demo".to_string()),
            branch: "main".to_string(),
            checks: None,
            pick: None,
            ui_paths: None,
            lessons: None,
            pr_title: None,
            keep_running: None,
            only_you: None,
            merge_behind: false,
        }),
        Ask::SetProject(foreman::store::Project {
            name: "demo".to_string(),
            path: "/work/demo".to_string(),
            remote: None,
            branch: "main".to_string(),
            checks: Some("check.sh".to_string()),
            pick: Some(vec![foreman::store::ProjectPick {
                paths: vec!["web/".to_string()],
                run: vec!["web".to_string()],
            }]),
            ui_paths: Some(vec!["web/".to_string()]),
            lessons: Some("/work/lessons.md".to_string()),
            pr_title: None,
            keep_running: Some(vec!["bin/".to_string()]),
            only_you: Some(vec!["hooks/".to_string(), "bin/wf*".to_string()]),
            merge_behind: true,
        }),
        Ask::WebPair,
        Ask::WebPairStage,
        Ask::WebOff,
        Ask::ReleaseAccount {
            account: "a@x.com".to_string(),
        },
        Ask::Settle {
            item: 31,
            how: SettleHow::Done {
                how: words("換好了"),
            },
            said: Some(words("換吧")),
        },
        Ask::Settle {
            item: 31,
            how: SettleHow::Dropped {
                why: words("過期")
            },
            said: None,
        },
        Ask::Settle {
            item: 31,
            how: SettleHow::Job { id: 14 },
            said: None,
        },
        Ask::TakeBack {
            item: 33,
            why: words("劃錯了"),
        },
        Ask::SmallDrop {
            chore: 7,
            why: words("下週就刪了"),
        },
        Ask::Block(BlockWrite::Split { item: 31 }),
        Ask::Block(BlockWrite::Talk {
            block: 5,
            note: words("先看圖"),
        }),
        Ask::Prevent {
            what: PreventWrite::Check {
                mainline: None,
                item: 3,
                rev: Some(2),
                project: Some("demo".to_string()),
            },
            said: Some(words("做成檢查")),
        },
        Ask::Prevent {
            what: PreventWrite::Rule {
                mainline: None,
                item: 3,
                rev: None,
                text: "沒跑過就寫沒跑過。".to_string(),
                at: RuleAt::All,
            },
            said: None,
        },
        Ask::Prevent {
            what: PreventWrite::Rule {
                mainline: None,
                item: 3,
                rev: None,
                text: "付款頁的字先給使用者看過再改。".to_string(),
                at: RuleAt::Project(None),
            },
            said: None,
        },
        Ask::Prevent {
            what: PreventWrite::No {
                item: 3,
                rev: None,
                why: "之後會整批換掉".to_string(),
            },
            said: None,
        },
        Ask::Prevent {
            what: PreventWrite::Back { item: 3, rev: None },
            said: None,
        },
        Ask::Prevent {
            what: PreventWrite::Merge { from: 4, into: 3 },
            said: None,
        },
        Ask::Prevent {
            what: PreventWrite::Split { seen: 9 },
            said: None,
        },
        Ask::Prevent {
            what: PreventWrite::Add {
                seen: vec![SeenNew {
                    title: "測試拿秒數判斷".to_string(),
                    happened: "機器一忙就紅".to_string(),
                    again: "新寫的測試".to_string(),
                    proposal: "寫了就紅".to_string(),
                    make: "check".to_string(),
                    scope: "project".to_string(),
                    evidence: vec![
                        Evidence::Link {
                            url: "https://github.com/a/b/pull/1".to_string(),
                            say: "PR".to_string(),
                        },
                        Evidence::Words {
                            say: "舊看板的紀錄".to_string(),
                        },
                    ],
                    same_as: None,
                    project: Some("demo".to_string()),
                    from: Some("C987".to_string()),
                    at: Some(5),
                }],
            },
            said: None,
        },
        Ask::Prevent {
            what: PreventWrite::Again { job: 12 },
            said: None,
        },
        Ask::Prevent {
            what: PreventWrite::Waive { job: 12 },
            said: None,
        },
        Ask::AutoStartOff {
            project: "demo".to_string(),
        },
        Ask::ProjectOutputs {
            project: "demo".to_string(),
            dir: Some("/work/demo-outputs".to_string()),
        },
        Ask::ProjectOutputs {
            project: "不分專案".to_string(),
            dir: None,
        },
        Ask::OutputsMove(OutputsMove {
            job: 3,
            from: "/work/out/3-舊名".to_string(),
            to: "/work/p/lines/C12-新名".to_string(),
            was: Some("/work/out/3-舊名".to_string()),
        }),
        Ask::OutputsMove(OutputsMove {
            job: 3,
            from: "/work/p/lines/C12-新名".to_string(),
            to: "/work/out/3-舊名".to_string(),
            was: None,
        }),
        Ask::SetMainline(MainlineSet {
            name: words("書店"),
            projects: vec![words("demo")],
            olds: vec![(words("P1"), words("書店主線"))],
        }),
        Ask::SetSubproject(SubprojectSet {
            project: words("demo"),
            name: words("後台"),
            scopes: vec![words("admin"), words("admin-*")],
            projects: vec![words("demo-qa")],
            rest: Some(SubRest::Ask),
        }),
        Ask::Sorted {
            job: 1,
            lines: vec![
                SortLine {
                    line: 1,
                    quote: "我再想想".to_string(),
                    kind: "talking".to_string(),
                    on: None,
                    gist: Some("沒貨的排哪".to_string()),
                },
                SortLine {
                    line: 3,
                    quote: "沒貨的就排後面吧".to_string(),
                    kind: "settled".to_string(),
                    on: Some(2),
                    gist: None,
                },
            ],
        },
        Ask::JobTalk {
            job: 1,
            note: words("談定：先做手機版"),
            seen: 2,
        },
        Ask::ConclusionSeen {
            job: 1,
            n: 2,
            said: "可以".to_string(),
        },
        Ask::Press(PressAsk {
            job: 1,
            action: "plan_approve".to_string(),
            said: "可以".to_string(),
            ticket: Some("1-4-0a1b2c3d".to_string()),
            note: None,
        }),
        Ask::Press(PressAsk {
            job: 1,
            action: "plan_return".to_string(),
            said: "首頁先不要動".to_string(),
            ticket: None,
            note: Some("他指的是第 2 節".to_string()),
        }),
        Ask::Loan(LoanAsk::Take {
            job: 1,
            switch: true,
        }),
        Ask::Loan(LoanAsk::HandBack {
            job: 1,
            note: "按鈕改成「送出」".to_string(),
        }),
        Ask::Loan(LoanAsk::DropBegin { job: 1 }),
        Ask::Loan(LoanAsk::DropEnd {
            job: 1,
            unchanged: true,
        }),
        Ask::Note(NoteAsk::Drop {
            note: 3,
            why: "已經做掉了".to_string(),
        }),
        Ask::Note(NoteAsk::Open { note: 3, job: 12 }),
        Ask::SettledTo {
            job: 1,
            lines: vec![
                SettledLine {
                    line: 1,
                    said: vec![1, 2],
                    to: SettledGo::Main {
                        topic: "搜尋結果的庫存".to_string(),
                        body: "只顯示有或沒有".to_string(),
                        replace: true,
                    },
                },
                SettledLine {
                    line: 2,
                    said: vec![3],
                    to: SettledGo::Here {
                        why: "只有這次示範用".to_string(),
                    },
                },
            ],
        },
    ];
    // 每種都要在上面：多一種這裡編不過。
    let mut seen = [false; 52];
    for a in &asks {
        let i = match a {
            Ask::OpenJob(_) => 0,
            Ask::Move { mv, .. } => match mv {
                Move::Start => 1,
                Move::To(_) => 2,
                Move::Drop { .. } => 3,
                Move::MergeInto { .. } => 4,
            },
            Ask::Approve { .. } => 5,
            Ask::Reject { .. } => 6,
            Ask::Retry { .. } => 7,
            Ask::Give { .. } => 8,
            Ask::Edit { edit, .. } => match edit {
                Edit::Title(_) => 9,
                Edit::Stream(_) => 10,
                Edit::Type(_) => 33,
            },
            Ask::PublishTable(_) => 11,
            Ask::DropTrial(_) => 12,
            Ask::SwitchTable { how, .. } => match how {
                SwitchHow::MoveOn => 13,
                SwitchHow::MoveBack { .. } => 14,
            },
            Ask::SwitchBack { .. } => 15,
            Ask::SetCriteria { .. } => 16,
            Ask::PickUpgrade { .. } => 17,
            Ask::UndoUpgrade { .. } => 18,
            Ask::WebPair => 19,
            Ask::WebOff => 20,
            Ask::SetProject(_) => 21,
            Ask::ReleaseAccount { .. } => 22,
            Ask::SendBack { .. } => 23,
            Ask::WebPairStage => 24,
            Ask::Settle { .. } => 25,
            Ask::TakeBack { .. } => 26,
            Ask::AutoStartOff { .. } => 27,
            Ask::ProjectOutputs { .. } => 41,
            Ask::OutputsMove(_) => 43,
            Ask::SetMainline(_) => 39,
            Ask::SetSubproject(_) => 42,
            Ask::Block(_) => 28,
            Ask::Prevent { .. } => 41,
            Ask::Rearrange { how, .. } => match how {
                Rearrange::Detach => 29,
                Rearrange::Wait { .. } => 30,
                Rearrange::Attach { .. } => 32,
            },
            Ask::HoldPlan { .. } => 31,
            Ask::SmallDrop { .. } => 34,
            Ask::JobTalk { .. } => 35,
            Ask::Sorted { .. } => 38,
            Ask::SettledTo { .. } => 40,
            Ask::EditBrief { .. } => 36,
            Ask::ConclusionSeen { .. } => 37,
            Ask::Press(_) => 44,
            Ask::SetDue { .. } => 45,
            Ask::Loan(l) => match l {
                LoanAsk::Take { .. } => 46,
                LoanAsk::HandBack { .. } => 47,
                LoanAsk::DropBegin { .. } => 48,
                LoanAsk::DropEnd { .. } => 49,
            },
            Ask::Note(n) => match n {
                NoteAsk::Drop { .. } => 50,
                NoteAsk::Open { .. } => 51,
            },
        };
        seen[i] = true;
    }
    assert!(seen.iter().all(|s| *s), "要求有一種沒放樣本：{seen:?}");
    asks
}

/// 記下的事每種不收的原因各一份：網頁與指令照它寫那句，改名了舊的控制程式就讀不懂。
fn every_note_refusal() -> Vec<NoteRefusal> {
    let all = vec![
        NoteRefusal::Empty,
        NoteRefusal::TooLong,
        NoteRefusal::NoProject,
        NoteRefusal::NoSuchNote,
        NoteRefusal::NotOpen,
        NoteRefusal::NotDropped,
        NoteRefusal::TooOld,
        NoteRefusal::NoSuchJob,
    ];
    let mut seen = [false; 8];
    for r in &all {
        let i = match r {
            NoteRefusal::Empty => 0,
            NoteRefusal::TooLong => 1,
            NoteRefusal::NoProject => 2,
            NoteRefusal::NoSuchNote => 3,
            NoteRefusal::NotOpen => 4,
            NoteRefusal::NotDropped => 5,
            NoteRefusal::TooOld => 6,
            NoteRefusal::NoSuchJob => 7,
        };
        seen[i] = true;
    }
    assert!(
        seen.iter().all(|s| *s),
        "不收的原因有一種沒放樣本：{seen:?}"
    );
    all
}

/// 每種拒絕原因各一份。
fn every_refusal() -> Vec<Refusal> {
    let all = vec![
        Refusal::Finished,
        Refusal::NotNow,
        Refusal::StaleRun { current: 3, got: 2 },
        Refusal::WrongFact {
            detail: "型別".to_string(),
        },
        Refusal::BadGiven {
            detail: "少了".to_string(),
        },
        Refusal::TableBroken {
            detail: "壞".to_string(),
        },
        Refusal::BadCriteria {
            detail: "要附理由".to_string(),
        },
    ];
    let mut seen = [false; 7];
    for r in &all {
        let i = match r {
            Refusal::Finished => 0,
            Refusal::NotNow => 1,
            Refusal::StaleRun { .. } => 2,
            Refusal::WrongFact { .. } => 3,
            Refusal::BadGiven { .. } => 4,
            Refusal::TableBroken { .. } => 5,
            Refusal::BadCriteria { .. } => 6,
        };
        seen[i] = true;
    }
    assert!(seen.iter().all(|s| *s), "拒絕原因有一種沒放樣本：{seen:?}");
    all
}

/// 每種資料檔的錯各一份（`ThawError` 每一種也各一份）。
fn every_error() -> Vec<StoreError> {
    let problem = Problem {
        code: ProblemCode::BadToml,
        step: Some((1, "a".to_string())),
        field: "f".to_string(),
        detail: "d".to_string(),
    };
    let all = vec![
        StoreError::Locked {
            lock_file: PathBuf::from("/x/foreman.db.lock"),
        },
        StoreError::TooNew {
            file: 10,
            program: 9,
        },
        StoreError::NotCurrent {
            file: 8,
            program: 9,
        },
        StoreError::OldTable(vec![problem.clone()]),
        StoreError::BadSnapshot(ThawError::Truncated),
        StoreError::BadSnapshot(ThawError::UnknownFormat { found: 2 }),
        StoreError::BadSnapshot(ThawError::FingerprintMismatch {
            stored: "a".to_string(),
            actual: "b".to_string(),
        }),
        StoreError::BadSnapshot(ThawError::Malformed {
            detail: "m".to_string(),
        }),
        StoreError::BadSnapshot(ThawError::BadTable(vec![
            problem.clone(),
            Problem {
                step: None,
                code: ProblemCode::UnknownAction,
                ..problem.clone()
            },
            Problem {
                code: ProblemCode::HandbookMark,
                ..problem
            },
        ])),
        StoreError::NoSuchSnapshot("ab".to_string()),
        StoreError::BadGiven("少了".to_string()),
        StoreError::NoSuchJob(7),
        StoreError::Stale {
            job: 1,
            current: 3,
            seen: 2,
        },
        StoreError::EmptyProject,
        StoreError::BadState {
            job: 1,
            detail: "壞".to_string(),
        },
        StoreError::NoSuchEffect(4),
        StoreError::BadMergeTarget {
            into: 2,
            detail: "自己".to_string(),
        },
        StoreError::Closed,
        StoreError::TidyNotSaved(3),
        StoreError::Db("db".to_string()),
        StoreError::Io("io".to_string()),
        StoreError::NoReply { job: Some(1) },
        StoreError::NoReply { job: None },
        StoreError::Inbox("不收".to_string()),
        StoreError::NotPublished {
            name: "demo".to_string(),
            this: Some(1),
            current: 2,
            trial: Some(3),
        },
        StoreError::NotPublished {
            name: "demo".to_string(),
            this: None,
            current: 2,
            trial: None,
        },
        StoreError::Table {
            name: "demo".to_string(),
            why: TableRefusal::NoCurrent,
        },
        StoreError::Table {
            name: "demo".to_string(),
            why: TableRefusal::TrialIsCurrent,
        },
        StoreError::Table {
            name: "demo".to_string(),
            why: TableRefusal::NoTrial,
        },
        StoreError::NoSuchVersion {
            name: "demo".to_string(),
            version: 3,
        },
        StoreError::SwitchRefused {
            job: 1,
            problems: vec!["不行".to_string()],
        },
        StoreError::SwitchMoved {
            job: 1,
            old: Some(1),
        },
        StoreError::NoSwitch { job: 1 },
        StoreError::UpgradeRefused {
            job: 3,
            why: "不是拿不準".to_string(),
        },
        StoreError::NoRiskWhy {
            gate: "核准計畫".to_string(),
            because: "risk 是 low".to_string(),
            child: None,
        },
        StoreError::NoRiskWhy {
            gate: "核准計畫".to_string(),
            because: "risk 是 low".to_string(),
            child: Some(2),
        },
        StoreError::BadUnder {
            under: 20,
            why: "它已經結束了".to_string(),
        },
        StoreError::RearrangeRefused {
            job: 21,
            what: RearrangeWhat::Detach,
            why: "它已經結束了".to_string(),
        },
        StoreError::RearrangeRefused {
            job: 21,
            what: RearrangeWhat::Attach,
            why: "沒有工作 30".to_string(),
        },
        StoreError::RearrangeRefused {
            job: 22,
            what: RearrangeWhat::Wait,
            why: "不可等待此工作本身".to_string(),
        },
        StoreError::WaitRefused {
            job: 21,
            why: "指定日期已過，無需等待".to_string(),
        },
        StoreError::LookRefused {
            job: 21,
            why: "它沒有標".to_string(),
        },
        StoreError::BriefRefused {
            job: 21,
            why: "跟現在的一樣".to_string(),
        },
        StoreError::LaneRefused("要做什麼還沒寫".to_string()),
        StoreError::Missing(PathBuf::from("/srv/f/foremna.db")),
        StoreError::ReportRefused {
            report: 5,
            why: "這則已經看過了".to_string(),
        },
        StoreError::MergeOnWeb { job: 3, pr: 12 },
        StoreError::StartOnWeb { job: 3 },
        StoreError::CiOnWeb { job: 3 },
        StoreError::WordsWaiting { job: 3, count: 2 },
        StoreError::LeftoversOpen { job: 3, count: 2 },
        StoreError::NoSuchLeftover(9),
        StoreError::NoSuchBlock(5),
        StoreError::LeftoverSettled(31),
        StoreError::BadLeftover {
            item: 31,
            detail: "工作 4 已經放棄了".to_string(),
        },
        StoreError::NoSuchPrevent(3),
        StoreError::PreventStale(3),
        StoreError::PreventRefused("請輸入規則內容".to_string()),
        StoreError::ChoreRefused {
            chore: 8,
            why: "不存在".to_string(),
        },
        StoreError::ProjectNotReady {
            project: "demo".to_string(),
            why: "還沒查過".to_string(),
        },
        StoreError::TalkStale {
            job: 1,
            current: 3,
            seen: 2,
        },
        StoreError::TalkTooLong {
            job: 1,
            chars: 8_001,
        },
        StoreError::ConclusionOnWeb { job: 1 },
        StoreError::ConclusionRefused {
            job: 1,
            why: "現在是第 2 版".to_string(),
        },
        StoreError::SaidRefused {
            line: 2,
            why: "：沒有 S9 這一條".to_string(),
        },
        StoreError::StillTalking("還有 1 件沒談定".to_string()),
        StoreError::SettledLeft("還有 1 件談定的事沒交代".to_string()),
        StoreError::Unsorted { job: 3, count: 2 },
        StoreError::NoMainline {
            project: "demo".to_string(),
            given: Some("找輸".to_string()),
            all: vec!["書店".to_string()],
        },
        StoreError::MainlineRefused("撞名".to_string()),
        StoreError::NoSub {
            project: "demo".to_string(),
            given: "後抬".to_string(),
            all: vec!["後台".to_string()],
            why: NoSubWhy::NotListed,
        },
        StoreError::NoSub {
            project: "demo".to_string(),
            given: "後台".to_string(),
            all: vec![],
            why: NoSubWhy::Lead,
        },
        StoreError::NoSub {
            project: "demo".to_string(),
            given: "後台".to_string(),
            all: vec![],
            why: NoSubWhy::NoneHere,
        },
        StoreError::SubprojectRefused("成圈".to_string()),
        StoreError::Lent {
            job: 3,
            taken_at: 1_798_700_000_000,
        },
        StoreError::SpokenRefused {
            job: 1,
            why: "內容變了，重講一次".to_string(),
        },
        StoreError::DueRefused {
            job: 3,
            why: "2027-02-30 這天不存在".to_string(),
        },
    ]
    .into_iter()
    .chain(every_refusal().into_iter().map(StoreError::Refused))
    .collect::<Vec<_>>();
    let mut seen = [false; 71];
    for e in &all {
        let i = match e {
            StoreError::Locked { .. } => 0,
            StoreError::TooNew { .. } => 1,
            StoreError::NotCurrent { .. } => 2,
            StoreError::BadSnapshot(t) => match t {
                ThawError::Truncated => 3,
                ThawError::UnknownFormat { .. } => 4,
                ThawError::FingerprintMismatch { .. } => 5,
                ThawError::Malformed { .. } => 6,
                ThawError::BadTable(_) => 7,
            },
            StoreError::NoSuchSnapshot(_) => 8,
            StoreError::BadGiven(_) => 9,
            StoreError::NoSuchJob(_) => 10,
            StoreError::Stale { .. } => 11,
            StoreError::Refused(_) => 12,
            StoreError::EmptyProject => 13,
            StoreError::BadState { .. } => 14,
            StoreError::NoSuchEffect(_) => 15,
            StoreError::BadMergeTarget { .. } => 16,
            StoreError::Closed => 17,
            StoreError::Db(_) => 18,
            StoreError::Io(_) => 19,
            StoreError::NoReply { .. } => 20,
            StoreError::Inbox(_) => 21,
            StoreError::NotPublished { .. } => 22,
            StoreError::Table { why, .. } => match why {
                TableRefusal::NoCurrent => 23,
                TableRefusal::TrialIsCurrent => 24,
                TableRefusal::NoTrial => 25,
            },
            StoreError::NoSuchVersion { .. } => 26,
            StoreError::SwitchRefused { .. } => 27,
            StoreError::SwitchMoved { .. } => 28,
            StoreError::NoSwitch { .. } => 29,
            StoreError::UpgradeRefused { .. } => 30,
            StoreError::NoRiskWhy { .. } => 31,
            StoreError::OldTable(_) => 32,
            StoreError::Missing(_) => 33,
            StoreError::ReportRefused { .. } => 34,
            StoreError::MergeOnWeb { .. } => 35,
            StoreError::LeftoversOpen { .. } => 36,
            StoreError::NoSuchLeftover(_) => 37,
            StoreError::LeftoverSettled(_) => 38,
            StoreError::BadLeftover { .. } => 39,
            StoreError::ProjectNotReady { .. } => 40,
            StoreError::StartOnWeb { .. } => 41,
            StoreError::NoSuchBlock(_) => 42,
            StoreError::WordsWaiting { .. } => 43,
            StoreError::CiOnWeb { .. } => 44,
            StoreError::BadUnder { .. } => 45,
            StoreError::RearrangeRefused { .. } => 46,
            StoreError::LookRefused { .. } => 47,
            StoreError::LaneRefused(_) => 48,
            StoreError::WaitRefused { .. } => 49,
            StoreError::ChoreRefused { .. } => 50,
            StoreError::TalkStale { .. } => 51,
            StoreError::TalkTooLong { .. } => 52,
            StoreError::SaidRefused { .. } => 56,
            StoreError::BriefRefused { .. } => 53,
            StoreError::ConclusionOnWeb { .. } => 54,
            StoreError::ConclusionRefused { .. } => 55,
            StoreError::StillTalking(_) => 57,
            StoreError::SettledLeft(_) => 61,
            StoreError::Unsorted { .. } => 58,
            StoreError::NoMainline { .. } => 59,
            StoreError::MainlineRefused(_) => 60,
            StoreError::Lent { .. } => 62,
            StoreError::NoSub { .. } => 63,
            StoreError::SubprojectRefused(_) => 64,
            StoreError::TidyNotSaved(_) => 65,
            StoreError::SpokenRefused { .. } => 66,
            StoreError::DueRefused { .. } => 67,
            StoreError::NoSuchPrevent(_) => 68,
            StoreError::PreventStale(_) => 69,
            StoreError::PreventRefused(_) => 70,
        };
        seen[i] = true;
    }
    assert!(
        seen.iter().all(|s| *s),
        "資料檔的錯有一種沒放樣本：{seen:?}"
    );
    all
}

/// 發布的每種結果各一份。
fn every_outcome() -> Vec<PublishOutcome> {
    let all = vec![
        PublishOutcome::Current { replaced: None },
        PublishOutcome::Current { replaced: Some(1) },
        PublishOutcome::Promoted { replaced: 1 },
        PublishOutcome::Trial {
            current: 1,
            replaced: Some(3),
        },
        PublishOutcome::SameAsCurrent,
        PublishOutcome::SameAsTrial { current: 1 },
    ];
    let mut seen = [false; 5];
    for o in &all {
        let i = match o {
            PublishOutcome::Current { .. } => 0,
            PublishOutcome::Promoted { .. } => 1,
            PublishOutcome::Trial { .. } => 2,
            PublishOutcome::SameAsCurrent => 3,
            PublishOutcome::SameAsTrial { .. } => 4,
        };
        seen[i] = true;
    }
    assert!(seen.iter().all(|s| *s), "發布結果有一種沒放樣本：{seen:?}");
    all
}

fn applied() -> Applied {
    Applied {
        version: 4,
        job: Job {
            wake: Default::default(),
            status: Status::Done,
            facts: BTreeMap::from([("n".to_string(), Value::Int(1))]),
            lists: BTreeMap::new(),
            entries: BTreeMap::from([(0, 1)]),
            backs: BTreeMap::new(),
            feedback: Vec::new(),
            last_run: 2,
            lost: BTreeMap::new(),
            stalled: BTreeMap::new(),
            criteria: Default::default(),
            conflicts: BTreeMap::from([(0, 1)]),
            looked: "ab".to_string(),
            plan_held: false,
        },
        place: Place::ThisWeek,
        started: true,
    }
}

/// 發布的回覆：每種結果配「沒換現行版」，再加每種開沒開改版工作配「成為現行版」。
fn every_published() -> Vec<Published> {
    let published = |outcome, upgrade| Published {
        name: "demo".to_string(),
        version: 2,
        outcome,
        upgrade,
    };
    let mut out: Vec<Published> = every_outcome()
        .into_iter()
        .map(|o| {
            let skip = UpgradeOpening::Skipped {
                why: NoUpgrade::NotCurrent,
            };
            published(o, skip)
        })
        .collect();
    let upgrades = [
        UpgradeOpening::Opened { job: 12, old: 3 },
        UpgradeOpening::Skipped {
            why: NoUpgrade::IsUpgrade,
        },
        UpgradeOpening::Skipped {
            why: NoUpgrade::NoOld,
        },
        UpgradeOpening::Skipped {
            why: NoUpgrade::NoUpgradeTable { old: 2 },
        },
        UpgradeOpening::Skipped {
            why: NoUpgrade::BadUpgradeTable {
                old: 2,
                detail: "少了 to".to_string(),
            },
        },
    ];
    for u in upgrades {
        out.push(published(PublishOutcome::Current { replaced: Some(1) }, u));
    }
    out
}

fn text<T: serde::Serialize>(v: &T) -> String {
    let line = wire::line(v).unwrap();
    String::from_utf8(line).unwrap().trim_end().to_string()
}

/// 要求、回覆的每一行，照固定順序。
fn all_lines() -> Vec<String> {
    let mut out = Vec::new();
    for a in every_ask() {
        out.push(text(&Request {
            format: 45,
            schema: 13,
            ask: a,
        }));
    }
    out.push(text(&Reply::Ok(7_i64)));
    out.push(text(&Reply::Ok(applied())));
    for p in every_published() {
        out.push(text(&Reply::Ok(p)));
    }
    out.push(text(&Reply::Ok(Dropped {
        name: "demo".to_string(),
        dropped: 3,
        current: 2,
    })));
    out.push(text(&Reply::Ok(PairCode {
        code: "00012345".to_string(),
        url: "http://127.0.0.1:7341/".to_string(),
    })));
    out.push(text(&Reply::Ok(Settled {
        job: 12,
        version: 9,
        what: "示意圖".to_string(),
        left: 1,
        applied: None,
    })));
    out.push(text(&Reply::Ok(TookBack {
        job: 12,
        version: 9,
        what: "示意圖".to_string(),
        left: 0,
        opened: Some(15),
    })));
    out.push(text(&Reply::Ok(ChoreDropped {
        chore: 7,
        what: "示意圖".to_string(),
        from: "工作 12".to_string(),
    })));
    out.push(text(&Reply::Ok(SortDone {
        added: 4,
        changed: 1,
        talking: 2,
        taken: Taken {
            agreed: true,
            halted: false,
        },
        done: Some(9),
        at_wrap_up: false,
    })));
    out.push(text(&Reply::Ok(SettledDone {
        main: 1,
        here: 1,
        line: Some("店內找書".to_string()),
        left: 0,
        gone: vec![Gone {
            topic: "排序".to_string(),
            body: "照書名".to_string(),
            job: "C903".to_string(),
        }],
        done: None,
        at_wrap_up: true,
    })));
    out.push(text(&Reply::Ok(MainlineDone {
        new: true,
        moved: vec![("demo".to_string(), "舊的".to_string())],
        unheard: vec!["demo-qa".to_string()],
        filled: vec![Filled {
            job: 3,
            code: Some("C3".to_string()),
            version: 5,
        }],
        skipped: vec![(4, None)],
    })));
    out.push(text(&Reply::Ok(SubprojectDone {
        new: false,
        moved: vec![
            SubMoved::Scope {
                word: "admin".to_string(),
                was: "本體".to_string(),
            },
            SubMoved::Rest {
                was: "本體".to_string(),
            },
            SubMoved::Project {
                project: "demo-qa".to_string(),
                home: "tool".to_string(),
                was: "測試".to_string(),
            },
        ],
        unheard: vec!["demo-qa".to_string()],
    })));
    out.push(text(&Reply::Ok(OutputsMoved::Done)));
    out.push(text(&Reply::Ok(OutputsMoved::Running)));
    out.push(text(&Reply::Ok(OutputsMoved::Changed {
        now: Some("/work/p/lines/C12-新名".to_string()),
    })));
    out.push(text(&Reply::Ok(OutputsMoved::Changed { now: None })));
    out.push(text(&Reply::Ok(PreventDone {
        item: Some(3),
        title: "測試拿秒數判斷".to_string(),
        opened: Some(15),
        added: vec![Added {
            item: 3,
            title: "測試拿秒數判斷".to_string(),
            how: AddedHow::Had,
        }],
    })));
    out.push(text(&Reply::Ok(NoteDone::Done(3))));
    for r in every_note_refusal() {
        out.push(text(&Reply::Ok(NoteDone::Refused(r))));
    }
    out.push(text(&Reply::<()>::Refused(RESTART.to_string())));
    for e in every_error() {
        out.push(text(&Reply::<()>::Err(e)));
    }
    out
}

/// 寫死的原文。紅了先把 `wire::FORMAT` 加一，再換成紅的訊息裡印的那份。
const SAMPLES: &str = r#"
{"format":45,"schema":13,"ask":{"open_job":{"project":"foreman","title":"試","snapshot":{"fingerprint":"ab","body":"{}"},"given":{"n":3,"ok":true,"s":"x"},"after":[1,2],"not_before":5,"moved_from":"C1","opening":"start_now","stream":"找書","brief":{"purpose":"目標","about":"說明","risk_why":"理由","issue":412,"know":"some","depth":"deep","work_type":"measure","came_from":410,"sub":"後台","due":"2027-01-08"},"under":20}}}
{"format":45,"schema":13,"ask":{"open_job":{"project":"foreman","title":"試","snapshot":{"fingerprint":"ab","body":"{}"},"given":{},"after":[],"not_before":null,"moved_from":null,"opening":"undecided","stream":null,"brief":{"purpose":null,"about":null,"risk_why":null,"issue":null,"know":null,"depth":null,"work_type":null,"came_from":null,"sub":null,"due":null},"under":null}}}
{"format":45,"schema":13,"ask":{"move":{"job":1,"mv":"start","seen":2}}}
{"format":45,"schema":13,"ask":{"move":{"job":1,"mv":{"to":"undecided"},"seen":2}}}
{"format":45,"schema":13,"ask":{"move":{"job":1,"mv":{"to":"later"},"seen":2}}}
{"format":45,"schema":13,"ask":{"move":{"job":1,"mv":{"to":"this_week"},"seen":2}}}
{"format":45,"schema":13,"ask":{"move":{"job":1,"mv":{"to":"paused"},"seen":2}}}
{"format":45,"schema":13,"ask":{"move":{"job":1,"mv":{"drop":{"reason":"不要了"}},"seen":2}}}
{"format":45,"schema":13,"ask":{"move":{"job":1,"mv":{"merge_into":{"into":3}},"seen":2}}}
{"format":45,"schema":13,"ask":{"approve":{"job":1,"run":4,"seen":2}}}
{"format":45,"schema":13,"ask":{"reject":{"job":1,"run":4,"note":"再看","seen":2}}}
{"format":45,"schema":13,"ask":{"retry":{"job":1,"run":4,"seen":2}}}
{"format":45,"schema":13,"ask":{"send_back":{"job":1,"run":4,"note":"把去背修穩","seen":2}}}
{"format":45,"schema":13,"ask":{"give":{"job":1,"run":4,"fact":"size","value":5,"seen":2}}}
{"format":45,"schema":13,"ask":{"edit":{"job":1,"edit":{"title":"新標題"},"why":null,"seen":2}}}
{"format":45,"schema":13,"ask":{"edit":{"job":1,"edit":{"stream":"找書"},"why":"選錯了","seen":2}}}
{"format":45,"schema":13,"ask":{"edit":{"job":1,"edit":{"stream":null},"why":null,"seen":2}}}
{"format":45,"schema":13,"ask":{"edit":{"job":1,"edit":{"type":"fix"},"why":null,"seen":2}}}
{"format":45,"schema":13,"ask":{"publish_table":{"snapshot":{"fingerprint":"cd","body":"{}"},"trial":true,"why":"試新版"}}}
{"format":45,"schema":13,"ask":{"drop_trial":{"name":"demo","why":"不試了"}}}
{"format":45,"schema":13,"ask":{"switch_table":{"job":1,"to":2,"how":"move_on","why":"照新版","seen":2}}}
{"format":45,"schema":13,"ask":{"switch_table":{"job":1,"to":2,"how":{"move_back":{"to":"mockup"}},"why":"補看","seen":2}}}
{"format":45,"schema":13,"ask":{"switch_back":{"job":1,"why":"判錯了","seen":3}}}
{"format":45,"schema":13,"ask":{"set_criteria":{"job":1,"items":["甲","乙"],"why":"乙寫清楚","seen":4}}}
{"format":45,"schema":13,"ask":{"rearrange":{"job":21,"how":"detach","why":"無關","seen":4}}}
{"format":45,"schema":13,"ask":{"rearrange":{"job":21,"how":{"attach":{"under":30}},"why":"同一件事","seen":4}}}
{"format":45,"schema":13,"ask":{"rearrange":{"job":22,"how":{"wait":{"after":[23],"not_after":[21]}},"why":"23 先做才有資料","seen":1}}}
{"format":45,"schema":13,"ask":{"hold_plan":{"job":21,"on":true,"why":"會用到正式帳號","seen":3}}}
{"format":45,"schema":13,"ask":{"hold_plan":{"job":21,"on":false,"why":null,"seen":4}}}
{"format":45,"schema":13,"ask":{"edit_brief":{"job":21,"purpose":"看得到哪家店有貨","about":null,"clash":"計畫第 2 節","why":"改了主意","seen":4}}}
{"format":45,"schema":13,"ask":{"set_due":{"job":21,"due":"2027-01-08","why":"1/8 Mac 要到手","seen":4}}}
{"format":45,"schema":13,"ask":{"set_due":{"job":21,"due":null,"why":"不趕了","seen":5}}}
{"format":45,"schema":13,"ask":{"pick_upgrade":{"upgrade":4,"job":3,"choice":"a","seen":4}}}
{"format":45,"schema":13,"ask":{"undo_upgrade":{"upgrade":4,"job":2,"why":"不用補看","seen":5}}}
{"format":45,"schema":13,"ask":{"set_project":{"name":"demo","path":"/work/demo","remote":"https://github.com/o/demo","branch":"main","checks":null,"pick":null,"ui_paths":null,"lessons":null,"pr_title":null,"keep_running":null,"only_you":null,"merge_behind":false}}}
{"format":45,"schema":13,"ask":{"set_project":{"name":"demo","path":"/work/demo","remote":null,"branch":"main","checks":"check.sh","pick":[{"paths":["web/"],"run":["web"]}],"ui_paths":["web/"],"lessons":"/work/lessons.md","pr_title":null,"keep_running":["bin/"],"only_you":["hooks/","bin/wf*"],"merge_behind":true}}}
{"format":45,"schema":13,"ask":"web_pair"}
{"format":45,"schema":13,"ask":"web_pair_stage"}
{"format":45,"schema":13,"ask":"web_off"}
{"format":45,"schema":13,"ask":{"release_account":{"account":"a@x.com"}}}
{"format":45,"schema":13,"ask":{"settle":{"item":31,"how":{"done":{"how":"換好了"}},"said":"換吧"}}}
{"format":45,"schema":13,"ask":{"settle":{"item":31,"how":{"dropped":{"why":"過期"}},"said":null}}}
{"format":45,"schema":13,"ask":{"settle":{"item":31,"how":{"job":{"id":14}},"said":null}}}
{"format":45,"schema":13,"ask":{"take_back":{"item":33,"why":"劃錯了"}}}
{"format":45,"schema":13,"ask":{"small_drop":{"chore":7,"why":"下週就刪了"}}}
{"format":45,"schema":13,"ask":{"block":{"split":{"item":31}}}}
{"format":45,"schema":13,"ask":{"block":{"talk":{"block":5,"note":"先看圖"}}}}
{"format":45,"schema":13,"ask":{"prevent":{"what":{"check":{"item":3,"rev":2,"project":"demo"}},"said":"做成檢查"}}}
{"format":45,"schema":13,"ask":{"prevent":{"what":{"rule":{"item":3,"rev":null,"text":"沒跑過就寫沒跑過。","at":"all"}},"said":null}}}
{"format":45,"schema":13,"ask":{"prevent":{"what":{"rule":{"item":3,"rev":null,"text":"付款頁的字先給使用者看過再改。","at":{"project":null}}},"said":null}}}
{"format":45,"schema":13,"ask":{"prevent":{"what":{"no":{"item":3,"rev":null,"why":"之後會整批換掉"}},"said":null}}}
{"format":45,"schema":13,"ask":{"prevent":{"what":{"back":{"item":3,"rev":null}},"said":null}}}
{"format":45,"schema":13,"ask":{"prevent":{"what":{"merge":{"from":4,"into":3}},"said":null}}}
{"format":45,"schema":13,"ask":{"prevent":{"what":{"split":{"seen":9}},"said":null}}}
{"format":45,"schema":13,"ask":{"prevent":{"what":{"add":{"seen":[{"title":"測試拿秒數判斷","happened":"機器一忙就紅","again":"新寫的測試","proposal":"寫了就紅","make":"check","scope":"project","evidence":[{"kind":"link","url":"https://github.com/a/b/pull/1","say":"PR"},{"kind":"words","say":"舊看板的紀錄"}],"same_as":null,"project":"demo","from":"C987","at":5}]}},"said":null}}}
{"format":45,"schema":13,"ask":{"prevent":{"what":{"again":{"job":12}},"said":null}}}
{"format":45,"schema":13,"ask":{"prevent":{"what":{"waive":{"job":12}},"said":null}}}
{"format":45,"schema":13,"ask":{"auto_start_off":{"project":"demo"}}}
{"format":45,"schema":13,"ask":{"project_outputs":{"project":"demo","dir":"/work/demo-outputs"}}}
{"format":45,"schema":13,"ask":{"project_outputs":{"project":"不分專案","dir":null}}}
{"format":45,"schema":13,"ask":{"outputs_move":{"job":3,"from":"/work/out/3-舊名","to":"/work/p/lines/C12-新名","was":"/work/out/3-舊名"}}}
{"format":45,"schema":13,"ask":{"outputs_move":{"job":3,"from":"/work/p/lines/C12-新名","to":"/work/out/3-舊名","was":null}}}
{"format":45,"schema":13,"ask":{"set_mainline":{"name":"書店","projects":["demo"],"olds":[["P1","書店主線"]]}}}
{"format":45,"schema":13,"ask":{"set_subproject":{"project":"demo","name":"後台","scopes":["admin","admin-*"],"projects":["demo-qa"],"rest":"ask"}}}
{"format":45,"schema":13,"ask":{"sorted":{"job":1,"lines":[{"line":1,"quote":"我再想想","kind":"talking","on":null,"gist":"沒貨的排哪"},{"line":3,"quote":"沒貨的就排後面吧","kind":"settled","on":2,"gist":null}]}}}
{"format":45,"schema":13,"ask":{"job_talk":{"job":1,"note":"談定：先做手機版","seen":2}}}
{"format":45,"schema":13,"ask":{"conclusion_seen":{"job":1,"n":2,"said":"可以"}}}
{"format":45,"schema":13,"ask":{"press":{"job":1,"action":"plan_approve","said":"可以","ticket":"1-4-0a1b2c3d","note":null}}}
{"format":45,"schema":13,"ask":{"press":{"job":1,"action":"plan_return","said":"首頁先不要動","ticket":null,"note":"他指的是第 2 節"}}}
{"format":45,"schema":13,"ask":{"loan":{"take":{"job":1,"switch":true}}}}
{"format":45,"schema":13,"ask":{"loan":{"hand_back":{"job":1,"note":"按鈕改成「送出」"}}}}
{"format":45,"schema":13,"ask":{"loan":{"drop_begin":{"job":1}}}}
{"format":45,"schema":13,"ask":{"loan":{"drop_end":{"job":1,"unchanged":true}}}}
{"format":45,"schema":13,"ask":{"note":{"drop":{"note":3,"why":"已經做掉了"}}}}
{"format":45,"schema":13,"ask":{"note":{"open":{"note":3,"job":12}}}}
{"format":45,"schema":13,"ask":{"settled_to":{"job":1,"lines":[{"line":1,"said":[1,2],"to":{"main":{"topic":"搜尋結果的庫存","body":"只顯示有或沒有","replace":true}}},{"line":2,"said":[3],"to":{"here":{"why":"只有這次示範用"}}}]}}}
{"ok":7}
{"ok":{"version":4,"job":{"status":{"kind":"done"},"facts":{"n":1},"lists":{},"entries":{"0":1},"backs":{},"feedback":[],"last_run":2,"conflicts":{"0":1},"looked":"ab"},"place":"this_week","started":true}}
{"ok":{"name":"demo","version":2,"outcome":{"current":{"replaced":null}},"upgrade":{"skipped":{"why":"not_current"}}}}
{"ok":{"name":"demo","version":2,"outcome":{"current":{"replaced":1}},"upgrade":{"skipped":{"why":"not_current"}}}}
{"ok":{"name":"demo","version":2,"outcome":{"promoted":{"replaced":1}},"upgrade":{"skipped":{"why":"not_current"}}}}
{"ok":{"name":"demo","version":2,"outcome":{"trial":{"current":1,"replaced":3}},"upgrade":{"skipped":{"why":"not_current"}}}}
{"ok":{"name":"demo","version":2,"outcome":"same_as_current","upgrade":{"skipped":{"why":"not_current"}}}}
{"ok":{"name":"demo","version":2,"outcome":{"same_as_trial":{"current":1}},"upgrade":{"skipped":{"why":"not_current"}}}}
{"ok":{"name":"demo","version":2,"outcome":{"current":{"replaced":1}},"upgrade":{"opened":{"job":12,"old":3}}}}
{"ok":{"name":"demo","version":2,"outcome":{"current":{"replaced":1}},"upgrade":{"skipped":{"why":"is_upgrade"}}}}
{"ok":{"name":"demo","version":2,"outcome":{"current":{"replaced":1}},"upgrade":{"skipped":{"why":"no_old"}}}}
{"ok":{"name":"demo","version":2,"outcome":{"current":{"replaced":1}},"upgrade":{"skipped":{"why":{"no_upgrade_table":{"old":2}}}}}}
{"ok":{"name":"demo","version":2,"outcome":{"current":{"replaced":1}},"upgrade":{"skipped":{"why":{"bad_upgrade_table":{"old":2,"detail":"少了 to"}}}}}}
{"ok":{"name":"demo","dropped":3,"current":2}}
{"ok":{"code":"00012345","url":"http://127.0.0.1:7341/"}}
{"ok":{"job":12,"version":9,"what":"示意圖","left":1,"applied":null}}
{"ok":{"job":12,"version":9,"what":"示意圖","left":0,"opened":15}}
{"ok":{"chore":7,"what":"示意圖","from":"工作 12"}}
{"ok":{"added":4,"changed":1,"talking":2,"taken":{"agreed":true,"halted":false},"done":9,"at_wrap_up":false}}
{"ok":{"main":1,"here":1,"line":"店內找書","left":0,"gone":[{"topic":"排序","body":"照書名","job":"C903"}],"done":null,"at_wrap_up":true}}
{"ok":{"new":true,"moved":[["demo","舊的"]],"unheard":["demo-qa"],"filled":[{"job":3,"code":"C3","version":5}],"skipped":[[4,null]]}}
{"ok":{"new":false,"moved":[{"scope":{"word":"admin","was":"本體"}},{"rest":{"was":"本體"}},{"project":{"project":"demo-qa","home":"tool","was":"測試"}}],"unheard":["demo-qa"]}}
{"ok":"done"}
{"ok":"running"}
{"ok":{"changed":{"now":"/work/p/lines/C12-新名"}}}
{"ok":{"changed":{"now":null}}}
{"ok":{"item":3,"title":"測試拿秒數判斷","opened":15,"added":[{"item":3,"title":"測試拿秒數判斷","how":"had"}]}}
{"ok":{"done":3}}
{"ok":{"refused":"empty"}}
{"ok":{"refused":"too_long"}}
{"ok":{"refused":"no_project"}}
{"ok":{"refused":"no_such_note"}}
{"ok":{"refused":"not_open"}}
{"ok":{"refused":"not_dropped"}}
{"ok":{"refused":"too_old"}}
{"ok":{"refused":"no_such_job"}}
{"refused":"控制程式的版本跟這支指令不一樣，先重啟控制程式"}
{"err":{"locked":{"lock_file":"/x/foreman.db.lock"}}}
{"err":{"too_new":{"file":10,"program":9}}}
{"err":{"not_current":{"file":8,"program":9}}}
{"err":{"old_table":[{"code":"BadToml","step":[1,"a"],"field":"f","detail":"d"}]}}
{"err":{"bad_snapshot":"truncated"}}
{"err":{"bad_snapshot":{"unknown_format":{"found":2}}}}
{"err":{"bad_snapshot":{"fingerprint_mismatch":{"stored":"a","actual":"b"}}}}
{"err":{"bad_snapshot":{"malformed":{"detail":"m"}}}}
{"err":{"bad_snapshot":{"bad_table":[{"code":"BadToml","step":[1,"a"],"field":"f","detail":"d"},{"code":"UnknownAction","step":null,"field":"f","detail":"d"},{"code":"HandbookMark","step":[1,"a"],"field":"f","detail":"d"}]}}}
{"err":{"no_such_snapshot":"ab"}}
{"err":{"bad_given":"少了"}}
{"err":{"no_such_job":7}}
{"err":{"stale":{"job":1,"current":3,"seen":2}}}
{"err":"empty_project"}
{"err":{"bad_state":{"job":1,"detail":"壞"}}}
{"err":{"no_such_effect":4}}
{"err":{"bad_merge_target":{"into":2,"detail":"自己"}}}
{"err":"closed"}
{"err":{"tidy_not_saved":3}}
{"err":{"db":"db"}}
{"err":{"io":"io"}}
{"err":{"no_reply":{"job":1}}}
{"err":{"no_reply":{"job":null}}}
{"err":{"inbox":"不收"}}
{"err":{"not_published":{"name":"demo","this":1,"current":2,"trial":3}}}
{"err":{"not_published":{"name":"demo","this":null,"current":2,"trial":null}}}
{"err":{"table":{"name":"demo","why":"no_current"}}}
{"err":{"table":{"name":"demo","why":"trial_is_current"}}}
{"err":{"table":{"name":"demo","why":"no_trial"}}}
{"err":{"no_such_version":{"name":"demo","version":3}}}
{"err":{"switch_refused":{"job":1,"problems":["不行"]}}}
{"err":{"switch_moved":{"job":1,"old":1}}}
{"err":{"no_switch":{"job":1}}}
{"err":{"upgrade_refused":{"job":3,"why":"不是拿不準"}}}
{"err":{"no_risk_why":{"gate":"核准計畫","because":"risk 是 low","child":null}}}
{"err":{"no_risk_why":{"gate":"核准計畫","because":"risk 是 low","child":2}}}
{"err":{"bad_under":{"under":20,"why":"它已經結束了"}}}
{"err":{"rearrange_refused":{"job":21,"what":"detach","why":"它已經結束了"}}}
{"err":{"rearrange_refused":{"job":21,"what":"attach","why":"沒有工作 30"}}}
{"err":{"rearrange_refused":{"job":22,"what":"wait","why":"不可等待此工作本身"}}}
{"err":{"wait_refused":{"job":21,"why":"指定日期已過，無需等待"}}}
{"err":{"look_refused":{"job":21,"why":"它沒有標"}}}
{"err":{"brief_refused":{"job":21,"why":"跟現在的一樣"}}}
{"err":{"lane_refused":"要做什麼還沒寫"}}
{"err":{"missing":"/srv/f/foremna.db"}}
{"err":{"report_refused":{"report":5,"why":"這則已經看過了"}}}
{"err":{"merge_on_web":{"job":3,"pr":12}}}
{"err":{"start_on_web":{"job":3}}}
{"err":{"ci_on_web":{"job":3}}}
{"err":{"words_waiting":{"job":3,"count":2}}}
{"err":{"leftovers_open":{"job":3,"count":2}}}
{"err":{"no_such_leftover":9}}
{"err":{"no_such_block":5}}
{"err":{"leftover_settled":31}}
{"err":{"bad_leftover":{"item":31,"detail":"工作 4 已經放棄了"}}}
{"err":{"no_such_prevent":3}}
{"err":{"prevent_stale":3}}
{"err":{"prevent_refused":"請輸入規則內容"}}
{"err":{"chore_refused":{"chore":8,"why":"不存在"}}}
{"err":{"project_not_ready":{"project":"demo","why":"還沒查過"}}}
{"err":{"talk_stale":{"job":1,"current":3,"seen":2}}}
{"err":{"talk_too_long":{"job":1,"chars":8001}}}
{"err":{"conclusion_on_web":{"job":1}}}
{"err":{"conclusion_refused":{"job":1,"why":"現在是第 2 版"}}}
{"err":{"said_refused":{"line":2,"why":"：沒有 S9 這一條"}}}
{"err":{"still_talking":"還有 1 件沒談定"}}
{"err":{"settled_left":"還有 1 件談定的事沒交代"}}
{"err":{"unsorted":{"job":3,"count":2}}}
{"err":{"no_mainline":{"project":"demo","given":"找輸","all":["書店"]}}}
{"err":{"mainline_refused":"撞名"}}
{"err":{"no_sub":{"project":"demo","given":"後抬","all":["後台"],"why":"not_listed"}}}
{"err":{"no_sub":{"project":"demo","given":"後台","all":[],"why":"lead"}}}
{"err":{"no_sub":{"project":"demo","given":"後台","all":[],"why":"none_here"}}}
{"err":{"subproject_refused":"成圈"}}
{"err":{"lent":{"job":3,"taken_at":1798700000000}}}
{"err":{"spoken_refused":{"job":1,"why":"內容變了，重講一次"}}}
{"err":{"due_refused":{"job":3,"why":"2027-02-30 這天不存在"}}}
{"err":{"refused":"finished"}}
{"err":{"refused":"not_now"}}
{"err":{"refused":{"stale_run":{"current":3,"got":2}}}}
{"err":{"refused":{"wrong_fact":{"detail":"型別"}}}}
{"err":{"refused":{"bad_given":{"detail":"少了"}}}}
{"err":{"refused":{"table_broken":{"detail":"壞"}}}}
{"err":{"refused":{"bad_criteria":{"detail":"要附理由"}}}}
"#;

#[test]
fn every_line_matches_the_frozen_sample_word_for_word() {
    let got = all_lines().join("\n");
    assert_eq!(
        got,
        SAMPLES.trim(),
        "改了通道格式：FORMAT 加一，再更新樣本。現在印出來的是：\n{got}"
    );
    // 樣本是照第 59 版寫的：格式號加一後這裡要跟著改，提醒樣本也重抄過。
    assert_eq!(FORMAT, 59, "FORMAT 改了：樣本要跟著重抄，再改這裡的數字");
}

#[test]
fn every_ask_and_error_round_trips() {
    for a in every_ask() {
        let line = wire::line(&Request::new(a.clone())).unwrap();
        let back = wire::read_request(&line[..line.len() - 1]).unwrap();
        assert_eq!(back.ask, a);
    }
    for e in every_error() {
        let line = wire::line(&Reply::<()>::Err(e.clone())).unwrap();
        let back: Reply<()> = serde_json::from_slice(&line).unwrap();
        assert_eq!(back, Reply::Err(e));
    }
    let line = wire::line(&Reply::Ok(applied())).unwrap();
    let back: Reply<Applied> = serde_json::from_slice(&line).unwrap();
    assert_eq!(back, Reply::Ok(applied()));
    for p in every_published() {
        let line = wire::line(&Reply::Ok(p.clone())).unwrap();
        let back: Reply<Published> = serde_json::from_slice(&line).unwrap();
        assert_eq!(back, Reply::Ok(p));
    }
}

/// 號碼不同就說「先重啟」，就算之後的版本改了 `ask` 的長相、頂層多了欄位、沒有 `ask`。
#[test]
fn a_different_format_or_schema_says_restart_even_when_the_rest_is_unknown() {
    let schema = wire::schema();
    let cases = [
        format!(
            r#"{{"format":{},"schema":{schema},"ask":{{"teleport":{{"job":1}}}}}}"#,
            FORMAT + 1
        ),
        format!(
            r#"{{"format":{},"schema":{schema},"pair":"abc"}}"#,
            FORMAT + 1
        ),
        format!(
            r#"{{"format":{FORMAT},"schema":{},"ask":{{"retry":{{"job":1,"run":1,"seen":1}}}}}}"#,
            schema + 1
        ),
    ];
    for c in cases {
        assert_eq!(
            wire::read_request(c.as_bytes()),
            Err(RESTART.to_string()),
            "{c}"
        );
    }
}

/// 號碼相同時嚴格讀：多的欄位、不認得的種類、沒有 `ask`、沒有號碼都是讀不懂，不是先重啟。
#[test]
fn the_same_format_is_read_strictly() {
    let schema = wire::schema();
    let cases = [
        format!(
            r#"{{"format":{FORMAT},"schema":{schema},"ask":{{"retry":{{"job":1,"run":1,"seen":1,"by":"web"}}}}}}"#
        ),
        format!(r#"{{"format":{FORMAT},"schema":{schema},"ask":{{"lost":{{"job":1,"run":1}}}}}}"#),
        format!(
            r#"{{"format":{FORMAT},"schema":{schema},"ask":{{"retry":{{"job":1,"run":1,"seen":1}}}},"pair":"x"}}"#
        ),
        format!(r#"{{"format":{FORMAT},"schema":{schema}}}"#),
        r#"{"ask":{"retry":{"job":1,"run":1,"seen":1}}}"#.to_string(),
        "不是 JSON".to_string(),
    ];
    for c in cases {
        let got = wire::read_request(c.as_bytes()).unwrap_err();
        assert!(got.starts_with("讀不懂這個要求"), "{c} → {got}");
    }
}

/// 空白的原因、主線名、標題讀不回來：通道送不進空白的字。
#[test]
fn blank_words_are_not_read_back() {
    for blank in [r#""""#, r#""  ""#, "\"\u{3000}\\n\""] {
        assert!(serde_json::from_str::<Words>(blank).is_err(), "{blank}");
    }
    assert_eq!(
        serde_json::from_str::<Words>(r#"" 好 ""#).unwrap(),
        words("好")
    );
}

/// 回覆的外殼永遠讀得懂：不管期待的是編號還是寫完的結果，「不收」都讀得出原因。
#[test]
fn a_refusal_is_read_whatever_answer_was_expected() {
    let line = r#"{"refused":"先重啟"}"#.as_bytes();
    let a: Reply<i64> = serde_json::from_slice(line).unwrap();
    let b: Reply<Applied> = serde_json::from_slice(line).unwrap();
    assert_eq!(a, Reply::Refused("先重啟".to_string()));
    assert_eq!(b, Reply::Refused("先重啟".to_string()));
}

/// 試跑結果（`UpgradeNote`）不帶格式號，長相永遠不改：新版程式試跑時送給開著的舊版控制程式，兩邊號碼多半不同。
/// 這兩行是寫死的，**不准因為 FORMAT 加一而重抄**：改了它，舊版控制程式就收不到下一版的試跑結果。
/// 一般要求不會被當成它讀（有 `format` 就不是），它也不會被當成一般要求讀。
#[test]
fn upgrade_note_shape_never_changes_and_never_looks_like_a_request() {
    use foreman::inbox::wire::{UpgradeNote, read_note};
    for (note, line) in [
        (
            Some("試跑沒過：甲；舊版照跑".to_string()),
            r#"{"upgrade_note":"試跑沒過：甲；舊版照跑"}"#,
        ),
        (None, r#"{"upgrade_note":null}"#),
    ] {
        let n = UpgradeNote { upgrade_note: note };
        assert_eq!(text(&n), line);
        assert_eq!(read_note(line.as_bytes()), Some(n));
        assert!(wire::read_request(line.as_bytes()).is_err(), "{line}");
    }
    for a in every_ask() {
        let line = wire::line(&Request::new(a)).unwrap();
        assert_eq!(read_note(&line[..line.len() - 1]), None);
    }
    for odd in [
        r#"{"upgrade_note":"甲","job":1}"#,
        r#"{"upgrade_note":3}"#,
        r#"{}"#,
    ] {
        assert_eq!(read_note(odd.as_bytes()), None, "{odd}");
    }
}
