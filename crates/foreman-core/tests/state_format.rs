//! 釘住存成 JSON 的寫法：資料檔的 `jobs.state` 存一件工作、`history.note` 存歷史的一筆（`Note`，
//! 裡面帶 `Skip`）、`effects.effect` 存要做的事（`Effect`），存的就是這裡寫死的字串。
//! 這裡寫死的字串一變，等於改了資料檔結構——已經存在資料檔裡的舊資料會讀不回來。
//!
//! 邊界：八種狀態、六種等你的原因各一件（一張表跑一個迴圈），外加一件各欄位都有值的工作；
//! `Note` 37 種、`Skip` 4 種、`Effect` 3 種各一件（另一張表）。
//! 轉成 JSON 要等於寫死的字串、轉回來要等於原本那件；多一個欄位、少一個欄位、不認得的種類都要拒絕。
//! 例外：工作的 `lost`（每一格連續幾次工人不見）與 `criteria`（完成條件）是後來加的，舊資料沒有，
//! 所以少了照樣讀得進來、空的時候不寫出來（`lost_may_be_missing_and_is_left_out_when_empty`、
//! `criteria_may_be_missing_and_is_left_out_when_empty` 釘住）。
//! 保護不到：不帶欄位的那幾種（狀態的 `pending`、`done`、`cancelled`、原因的 `gate`，
//! 歷史的 `opened`、`started`、`finished`、`cancelled`、`start_pressed`，跳過原因的 `no_children`）多了欄位照樣讀得進來——
//! `serde` 的 `deny_unknown_fields` 對內部帶種類、又沒有欄位的那幾種不生效。
//! 另外 `stream_changed` 少了 `from` 或 `to` 照樣讀得進來、讀成沒有主線（`serde` 對 `Option` 欄位缺了就給 `None`）。
//! `today_these_slip_through` 把這些缺口釘住：哪天 serde 修掉了會紅，到時把它們搬進拒絕的那張表。
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::too_many_lines)]

use foreman_core::criteria::{Criteria, Locked};
use foreman_core::decide::Swap;
use foreman_core::decide::{
    AutoFrom, AutoWhy, ChildSpec, EditorPick, Effect, Feedback, Job, MergeDoubt, Note, RecoverHow,
    ResolvedIn, Skip, Status, Wake, WakeSeen, WakeWhy, Was, Why,
};
use foreman_core::place::Place;
use foreman_core::table::Value;
use std::collections::BTreeMap;

const CHANGED: &str = "這等於改資料檔結構：加一號改版檔把舊資料轉過來，再更新這裡";

fn job(status: Status) -> Job {
    Job {
        status,
        facts: BTreeMap::new(),
        lists: BTreeMap::new(),
        entries: BTreeMap::new(),
        backs: BTreeMap::new(),
        feedback: Vec::new(),
        last_run: 0,
        lost: BTreeMap::new(),
        stalled: BTreeMap::new(),
        criteria: Default::default(),
        conflicts: BTreeMap::new(),
        looked: String::new(),
        wake: Default::default(),
        plan_held: false,
    }
}

fn wait(why: Why) -> Status {
    Status::WaitingYou {
        step: 2,
        run: 7,
        why,
    }
}

const EMPTY_TAIL: &str =
    r#""facts":{},"lists":{},"entries":{},"backs":{},"feedback":[],"last_run":0}"#;

/// （狀態, 那件工作寫出來時 `"status":` 後面那一段）
fn cases() -> Vec<(Status, &'static str)> {
    vec![
        (Status::Pending, r#"{"kind":"pending"}"#),
        (Status::Ready { step: 3 }, r#"{"kind":"ready","step":3}"#),
        (
            Status::Running { step: 1, run: 4 },
            r#"{"kind":"running","step":1,"run":4}"#,
        ),
        (
            wait(Why::Gate),
            r#"{"kind":"waiting_you","step":2,"run":7,"why":{"kind":"gate"}}"#,
        ),
        (
            wait(Why::WrapUp),
            r#"{"kind":"waiting_you","step":2,"run":7,"why":{"kind":"wrap_up"}}"#,
        ),
        (
            wait(Why::Failed {
                reason: "測試沒過".to_string(),
            }),
            r#"{"kind":"waiting_you","step":2,"run":7,"why":{"kind":"failed","reason":"測試沒過"}}"#,
        ),
        (
            wait(Why::Broken {
                reason: "逾時".to_string(),
                doubt: None,
            }),
            r#"{"kind":"waiting_you","step":2,"run":7,"why":{"kind":"broken","reason":"逾時"}}"#,
        ),
        (
            wait(Why::MissingFact {
                fact: "ui".to_string(),
            }),
            r#"{"kind":"waiting_you","step":2,"run":7,"why":{"kind":"missing_fact","fact":"ui"}}"#,
        ),
        (
            wait(Why::ChildCancelled { count: 2 }),
            r#"{"kind":"waiting_you","step":2,"run":7,"why":{"kind":"child_cancelled","count":2}}"#,
        ),
        (
            wait(Why::AfterCancelled {
                count: 1,
                was: None,
            }),
            r#"{"kind":"waiting_you","step":2,"run":7,"why":{"kind":"after_cancelled","count":1}}"#,
        ),
        (
            wait(Why::AfterCancelled {
                count: 1,
                was: Some(Was::Halted),
            }),
            r#"{"kind":"waiting_you","step":2,"run":7,"why":{"kind":"after_cancelled","count":1,"was":"halted"}}"#,
        ),
        (
            wait(Why::AfterCancelled {
                count: 1,
                was: Some(Was::Ready),
            }),
            r#"{"kind":"waiting_you","step":2,"run":7,"why":{"kind":"after_cancelled","count":1,"was":"ready"}}"#,
        ),
        (
            Status::WaitingChildren {
                step: 5,
                run: 9,
                open: false,
            },
            r#"{"kind":"waiting_children","step":5,"run":9}"#,
        ),
        (
            Status::WaitingChildren {
                step: 5,
                run: 9,
                open: true,
            },
            r#"{"kind":"waiting_children","step":5,"run":9,"open":true}"#,
        ),
        (Status::Halted { step: 2 }, r#"{"kind":"halted","step":2}"#),
        (Status::Done, r#"{"kind":"done"}"#),
        (Status::Cancelled, r#"{"kind":"cancelled"}"#),
    ]
}

fn status_index(status: &Status) -> usize {
    match status {
        Status::Pending => 0,
        Status::Ready { .. } => 1,
        Status::Running { .. } => 2,
        Status::WaitingYou { .. } => 3,
        Status::WaitingChildren { .. } => 4,
        Status::Done => 5,
        Status::Cancelled => 6,
        Status::Halted { .. } => 7,
    }
}

fn why_index(why: &Why) -> usize {
    match why {
        Why::Gate => 0,
        Why::Failed { .. } => 1,
        Why::Broken { .. } => 2,
        Why::MissingFact { .. } => 3,
        Why::ChildCancelled { .. } => 4,
        Why::AfterCancelled { .. } => 5,
        Why::WrapUp => 6,
    }
}

#[test]
fn every_status_and_reason_has_a_pinned_form() {
    let cases = cases();
    for (status, form) in &cases {
        let job = job(status.clone());
        let want = format!(r#"{{"status":{form},{EMPTY_TAIL}"#);
        let got = serde_json::to_string(&job).unwrap();
        assert_eq!(got, want, "{status:?} 寫出來的樣子變了。{CHANGED}");
        let back: Job = serde_json::from_str(&want).unwrap();
        assert_eq!(back, job, "{form} 讀回來跟原本不一樣。{CHANGED}");
    }
    // 八種狀態、七種原因都要在表裡：下面兩個 match 沒有萬用分支，多一種就編譯不過，提醒補進表。
    let mut kinds = std::collections::BTreeSet::new();
    let mut whys = std::collections::BTreeSet::new();
    for (status, _) in &cases {
        kinds.insert(status_index(status));
        if let Status::WaitingYou { why, .. } = status {
            whys.insert(why_index(why));
        }
    }
    assert_eq!(kinds.len(), 8, "表裡缺了某種狀態");
    assert_eq!(whys.len(), 7, "表裡缺了某種等你的原因");
    println!("釘住了 {} 種寫法（八種狀態、七種停下的原因）", cases.len());
}

#[test]
fn a_job_with_every_field_filled() {
    let mut facts = BTreeMap::new();
    facts.insert("lines".to_string(), Value::Int(120));
    facts.insert("name".to_string(), Value::Str("x".to_string()));
    facts.insert("ui".to_string(), Value::Bool(true));
    let child = ChildSpec {
        table: "code-change".to_string(),
        title: "子".to_string(),
        facts: facts.clone(),
    };
    let job = Job {
        status: wait(Why::Gate),
        facts,
        lists: BTreeMap::from([(1, vec![child])]),
        entries: BTreeMap::from([(0, 1), (2, 3)]),
        backs: BTreeMap::from([(2, 1)]),
        feedback: vec![Feedback {
            from: 3,
            reason: "再改".to_string(),
            by_you: true,
        }],
        last_run: 7,
        lost: BTreeMap::from([(2, 2)]),
        stalled: BTreeMap::from([(2, 3)]),
        criteria: Default::default(),
        conflicts: BTreeMap::from([(2, 1)]),
        looked: "ab".to_string(),
        wake: Wake {
            run: Some(9),
            entry: 2,
            seen: WakeSeen {
                ended: [21].into(),
                said: 4,
                ..WakeSeen::default()
            },
            fails: 1,
            why: vec![
                WakeWhy::Ended { job: 22 },
                WakeWhy::Said { upto: 5 },
                WakeWhy::AllDone,
                WakeWhy::Stuck { job: 23, run: 8 },
            ],
            tried: WakeSeen {
                ended: [21, 22].into(),
                said: 5,
                all_done: true,
                stuck: [(23, 8)].into(),
                due: None,
            },
            next_at: None,
            refused: None,
            again_at: None,
        },
        plan_held: false,
    };
    let want = concat!(
        r#"{"status":{"kind":"waiting_you","step":2,"run":7,"why":{"kind":"gate"}},"#,
        r#""facts":{"lines":120,"name":"x","ui":true},"#,
        r#""lists":{"1":[{"table":"code-change","title":"子","facts":{"lines":120,"name":"x","ui":true}}]},"#,
        r#""entries":{"0":1,"2":3},"backs":{"2":1},"#,
        r#""feedback":[{"from":3,"reason":"再改","by_you":true}],"last_run":7,"lost":{"2":2},"stalled":{"2":3},"conflicts":{"2":1},"looked":"ab","#,
        r#""wake":{"run":9,"entry":2,"seen":{"ended":[21],"said":4,"all_done":false},"fails":1,"#,
        r#""why":[{"kind":"ended","job":22},{"kind":"said","upto":5},{"kind":"all_done"},{"kind":"stuck","job":23,"run":8}],"#,
        r#""tried":{"ended":[21,22],"said":5,"all_done":true,"stuck":{"23":8}}}}"#
    );
    assert_eq!(serde_json::to_string(&job).unwrap(), want, "{CHANGED}");
    assert_eq!(serde_json::from_str::<Job>(want).unwrap(), job, "{CHANGED}");
}

#[test]
fn lost_may_be_missing_and_is_left_out_when_empty() {
    // 舊資料沒有 lost：讀得進來、讀成空的；空的寫出來也沒有這一欄（所以上面釘的字串都不用改）。
    let old = format!(r#"{{"status":{{"kind":"ready","step":3}},{EMPTY_TAIL}"#);
    let job: Job = serde_json::from_str(&old).unwrap();
    assert!(job.lost.is_empty());
    assert_eq!(serde_json::to_string(&job).unwrap(), old, "{CHANGED}");
    // 有值的 lost 多一個不認得的寫法照樣拒絕。
    let bad = old.replace(r#""last_run":0}"#, r#""last_run":0,"lost":{"0":"x"}}"#);
    assert!(serde_json::from_str::<Job>(&bad).is_err(), "{bad}");
}

#[test]
fn stalled_may_be_missing_and_is_left_out_when_empty() {
    // 舊資料沒有 stalled（卡住自動重做過）：讀得進來、讀成空的；空的寫出來也沒有這一欄。
    let old = format!(r#"{{"status":{{"kind":"ready","step":3}},{EMPTY_TAIL}"#);
    let job: Job = serde_json::from_str(&old).unwrap();
    assert!(job.stalled.is_empty());
    assert_eq!(serde_json::to_string(&job).unwrap(), old, "{CHANGED}");
    let bad = old.replace(r#""last_run":0}"#, r#""last_run":0,"stalled":{"0":"x"}}"#);
    assert!(serde_json::from_str::<Job>(&bad).is_err(), "{bad}");
}

#[test]
fn wake_may_be_missing_and_is_left_out_when_empty() {
    // 舊資料沒有 wake（叫 AI 起來看的紀錄）：讀得進來、讀成空的；空的寫出來也沒有這一欄。
    let old = format!(r#"{{"status":{{"kind":"ready","step":3}},{EMPTY_TAIL}"#);
    let job: Job = serde_json::from_str(&old).unwrap();
    assert_eq!(job.wake, Wake::default());
    assert_eq!(serde_json::to_string(&job).unwrap(), old, "{CHANGED}");
    let bad = old.replace(r#""last_run":0}"#, r#""last_run":0,"wake":{"later":1}}"#);
    assert!(serde_json::from_str::<Job>(&bad).is_err(), "{bad}");
}

/// 停太久、排下次的幾欄：有值時的寫法釘住；沒有這幾欄的舊存檔讀得進來，空的不寫出來。
#[test]
fn wake_timers_are_pinned_and_left_out_when_empty() {
    let new = concat!(
        r#"{"entry":3,"seen":{"ended":[],"said":0,"all_done":false,"stuck":{"21":5}},"fails":1,"#,
        r#""why":[{"kind":"stuck","job":22,"run":4},{"kind":"due","at":900}],"#,
        r#""tried":{"ended":[],"said":0,"all_done":false,"stuck":{"21":5,"22":4},"due":900},"next_at":900}"#
    );
    let wake = Wake {
        entry: 3,
        seen: WakeSeen {
            stuck: [(21, 5)].into(),
            ..WakeSeen::default()
        },
        fails: 1,
        why: vec![WakeWhy::Stuck { job: 22, run: 4 }, WakeWhy::Due { at: 900 }],
        tried: WakeSeen {
            stuck: [(21, 5), (22, 4)].into(),
            due: Some(900),
            ..WakeSeen::default()
        },
        next_at: Some(900),
        ..Wake::default()
    };
    assert_eq!(serde_json::to_string(&wake).unwrap(), new, "{CHANGED}");
    assert_eq!(serde_json::from_str::<Wake>(new).unwrap(), wake);
    let old = concat!(
        r#"{"entry":2,"seen":{"ended":[21],"said":4,"all_done":false},"fails":0,"#,
        r#""why":[{"kind":"all_done"}],"tried":{"ended":[21],"said":4,"all_done":true}}"#
    );
    let read: Wake = serde_json::from_str(old).unwrap();
    assert!(read.seen.stuck.is_empty() && read.next_at.is_none());
    assert_eq!(serde_json::to_string(&read).unwrap(), old, "{CHANGED}");

    let note = |next_at, next_bad: Option<&str>| Note::WakeDone {
        step: 0,
        run: 3,
        judged: "看".into(),
        memo: String::new(),
        cut: false,
        next_at,
        next_bad: next_bad.map(String::from),
    };
    let head = r#"{"kind":"wake_done","step":0,"run":3,"judged":"看","memo":"","cut":false"#;
    for (note, tail) in [
        (note(None, None), "}"),
        (note(Some(900), None), r#","next_at":900}"#),
        (note(None, Some("太近")), r#","next_bad":"太近"}"#),
    ] {
        let want = format!("{head}{tail}");
        assert_eq!(serde_json::to_string(&note).unwrap(), want, "{CHANGED}");
        assert_eq!(serde_json::from_str::<Note>(&want).unwrap(), note);
    }
}

/// 加工作的幾欄：有值時的寫法釘住；舊存檔沒有這幾欄讀得進來，空的不寫出來。
#[test]
fn wake_add_fields_are_pinned_and_left_out_when_empty() {
    let head = r#"{"entry":0,"seen":{"ended":[],"said":0,"all_done":false},"fails":0,"why":[],"tried":{"ended":[],"said":0,"all_done":false}"#;
    let wake = Wake {
        refused: Some("沒有標題".into()),
        again_at: Some(900),
        ..Wake::default()
    };
    for (wake, tail) in [
        (wake, r#","refused":"沒有標題","again_at":900}"#),
        (Wake::default(), "}"),
    ] {
        let want = format!("{head}{tail}");
        assert_eq!(serde_json::to_string(&wake).unwrap(), want, "{CHANGED}");
        assert_eq!(serde_json::from_str::<Wake>(&want).unwrap(), wake);
    }
    let why = WakeWhy::AddAgain { at: 900 };
    let want = r#"{"kind":"add_again","at":900}"#;
    assert_eq!(serde_json::to_string(&why).unwrap(), want, "{CHANGED}");
    for (note, want) in [
        (
            Note::ChildAdded {
                job: 21,
                title: "看手機".into(),
                why: Some("沒看過".into()),
            },
            r#"{"kind":"child_added","job":21,"title":"看手機","why":"沒看過"}"#,
        ),
        (
            Note::AddRefused {
                count: 1,
                changes: 0,
                reason: "沒有標題".into(),
                again_at: Some(900),
            },
            r#"{"kind":"add_refused","count":1,"reason":"沒有標題","again_at":900}"#,
        ),
    ] {
        assert_eq!(serde_json::to_string(&note).unwrap(), want, "{CHANGED}");
        assert_eq!(serde_json::from_str::<Note>(want).unwrap(), note);
    }
}

/// 誰改的、要改先後的有幾筆：AI 的才寫出來；使用者改的、只有加工作的跟以前寫的一字不差（上面釘的那幾條），舊紀錄讀得進來。
#[test]
fn waits_by_ai_is_pinned_and_left_out_otherwise() {
    for (note, want) in [
        (
            Note::WaitsChanged {
                added: vec![24],
                removed: vec![],
                gone: vec![],
                why: "先補資料".into(),
                by_ai: true,
            },
            r#"{"kind":"waits_changed","added":[24],"removed":[],"gone":[],"why":"先補資料","by_ai":true}"#,
        ),
        (
            Note::ChildWaitsChanged {
                job: 23,
                title: "匯出".into(),
                added: vec![24],
                removed: vec![],
                why: "先補資料".into(),
                by_ai: true,
            },
            r#"{"kind":"child_waits_changed","job":23,"title":"匯出","added":[24],"removed":[],"why":"先補資料","by_ai":true}"#,
        ),
        (
            Note::AddRefused {
                count: 0,
                changes: 1,
                reason: "它不在底下".into(),
                again_at: None,
            },
            r#"{"kind":"add_refused","count":0,"changes":1,"reason":"它不在底下"}"#,
        ),
    ] {
        assert_eq!(serde_json::to_string(&note).unwrap(), want, "{CHANGED}");
        assert_eq!(serde_json::from_str::<Note>(want).unwrap(), note);
        let old = want
            .replace(r#","by_ai":true"#, "")
            .replace(r#","changes":1"#, "");
        let read: Note = serde_json::from_str(&old).unwrap();
        assert_eq!(serde_json::to_string(&read).unwrap(), old, "舊紀錄");
    }
}

#[test]
fn conflicts_may_be_missing_and_is_left_out_when_empty() {
    // 舊資料沒有 conflicts（衝突退回次數）：讀得進來、讀成空的；空的寫出來也沒有這一欄（上面釘的字串都不用改）。
    let old = format!(r#"{{"status":{{"kind":"ready","step":3}},{EMPTY_TAIL}"#);
    let job: Job = serde_json::from_str(&old).unwrap();
    assert!(job.conflicts.is_empty());
    assert!(job.looked.is_empty(), "舊資料沒有 looked：當成沒看過");
    assert_eq!(serde_json::to_string(&job).unwrap(), old, "{CHANGED}");
    let bad = old.replace(r#""last_run":0}"#, r#""last_run":0,"conflicts":{"0":"x"}}"#);
    assert!(serde_json::from_str::<Job>(&bad).is_err(), "{bad}");
}

#[test]
fn criteria_may_be_missing_and_is_left_out_when_empty() {
    // 舊資料沒有 criteria：讀得進來、讀成空的；空的寫出來也沒有這一欄（所以上面釘的字串都不用改）。
    let old = format!(r#"{{"status":{{"kind":"ready","step":3}},{EMPTY_TAIL}"#);
    let job: Job = serde_json::from_str(&old).unwrap();
    assert!(job.criteria.is_empty());
    assert_eq!(serde_json::to_string(&job).unwrap(), old, "{CHANGED}");
    // 有值時的寫法：鎖住的與草稿各自沒有就不寫。
    let mut full = job;
    full.criteria = Criteria {
        locked: Some(Locked {
            version: 2,
            items: vec!["甲".into()],
        }),
        draft: Some(vec!["乙".into()]),
    };
    let want = old.replace(
        r#""last_run":0}"#,
        r#""last_run":0,"criteria":{"locked":{"version":2,"items":["甲"]},"draft":["乙"]}}"#,
    );
    assert_eq!(serde_json::to_string(&full).unwrap(), want, "{CHANGED}");
    assert_eq!(
        serde_json::from_str::<Job>(&want).unwrap(),
        full,
        "{CHANGED}"
    );
    let only_lock = old.replace(
        r#""last_run":0}"#,
        r#""last_run":0,"criteria":{"locked":{"version":1,"items":["甲"]}}}"#,
    );
    let back: Job = serde_json::from_str(&only_lock).unwrap();
    assert_eq!(
        serde_json::to_string(&back).unwrap(),
        only_lock,
        "{CHANGED}"
    );
    // 多一個不認得的欄位照樣拒絕。
    let bad = old.replace(
        r#""last_run":0}"#,
        r#""last_run":0,"criteria":{"lock":null}}"#,
    );
    assert!(serde_json::from_str::<Job>(&bad).is_err(), "{bad}");
}

/// 收尾那格停下的種類（`Why::Broken.doubt`）是後來加的，舊資料沒有：少了照樣讀得進來、再寫出去一字不差，空的時候不寫出來；
/// 有的時候寫成 `not_merged`、`unseen`，不認得的字要拒絕。
#[test]
fn doubt_is_pinned_and_left_out_when_missing() {
    let whole = |why: &str| {
        format!(r#"{{"status":{{"kind":"waiting_you","step":2,"run":7,"why":{why}}},{EMPTY_TAIL}"#)
    };
    for (doubt, why) in [
        (
            None,
            r#"{"kind":"broken","reason":"GitHub 上還沒合併：PR 還開著"}"#,
        ),
        (
            Some(MergeDoubt::NotMerged),
            r#"{"kind":"broken","reason":"GitHub 上還沒合併：PR 還開著","doubt":"not_merged"}"#,
        ),
        (
            Some(MergeDoubt::Unseen),
            r#"{"kind":"broken","reason":"GitHub 上還沒合併：PR 還開著","doubt":"unseen"}"#,
        ),
    ] {
        let text = whole(why);
        let want = job(wait(Why::Broken {
            reason: "GitHub 上還沒合併：PR 還開著".to_string(),
            doubt,
        }));
        assert_eq!(serde_json::to_string(&want).unwrap(), text, "{CHANGED}");
        let back: Job = serde_json::from_str(&text).unwrap();
        assert_eq!(back, want);
    }
    let odd = whole(r#"{"kind":"broken","reason":"x","doubt":"maybe"}"#);
    assert!(serde_json::from_str::<Job>(&odd).is_err());
}

#[test]
fn extra_missing_or_unknown_is_refused() {
    let ok = format!(r#"{{"status":{{"kind":"ready","step":3}},{EMPTY_TAIL}"#);
    assert!(serde_json::from_str::<Job>(&ok).is_ok());
    let bad = [
        // 工作本身多一個欄位
        ok.replace(r#""last_run":0}"#, r#""last_run":0,"extra":1}"#),
        // 工作本身少一個欄位
        ok.replace(r#","last_run":0"#, ""),
        // 帶欄位的狀態多一個欄位
        ok.replace(r#""step":3}"#, r#""step":3,"extra":1}"#),
        // 帶欄位的狀態少一個欄位
        ok.replace(r#","step":3"#, ""),
        // 不認得的狀態
        ok.replace("ready", "paused"),
        // 等你的原因多一個欄位、不認得的原因
        format!(
            r#"{{"status":{{"kind":"waiting_you","step":2,"run":7,"why":{{"kind":"failed","reason":"x","extra":1}}}},{EMPTY_TAIL}"#
        ),
        format!(
            r#"{{"status":{{"kind":"waiting_you","step":2,"run":7,"why":{{"kind":"lost"}}}},{EMPTY_TAIL}"#
        ),
        // 子工作與退回原因多一個欄位
        ok.replace(
            r#""lists":{}"#,
            r#""lists":{"1":[{"table":"t","title":"x","facts":{},"extra":1}]}"#,
        ),
        ok.replace(
            r#""feedback":[]"#,
            r#""feedback":[{"from":1,"reason":"x","by_you":false,"extra":1}]"#,
        ),
    ];
    for text in &bad {
        assert_ne!(text, &ok, "改寫沒生效，這一筆沒驗到東西");
        assert!(
            serde_json::from_str::<Job>(text).is_err(),
            "這串應該讀不進來：{text}"
        );
    }
}

#[test]
fn today_these_slip_through() {
    for status in [
        r#"{"kind":"pending","extra":1}"#,
        r#"{"kind":"done","extra":1}"#,
        r#"{"kind":"waiting_you","step":2,"run":7,"why":{"kind":"gate","extra":1}}"#,
    ] {
        let text = format!(r#"{{"status":{status},{EMPTY_TAIL}"#);
        assert!(
            serde_json::from_str::<Job>(&text).is_ok(),
            "serde 現在會擋這串了：把它搬進 extra_missing_or_unknown_is_refused，再改檔頭：{text}"
        );
    }
    for text in [
        r#"{"kind":"opened","extra":1}"#,
        r#"{"kind":"started","extra":1}"#,
        r#"{"kind":"finished","extra":1}"#,
        r#"{"kind":"cancelled","extra":1}"#,
        r#"{"kind":"start_pressed","extra":1}"#,
        r#"{"kind":"skipped","step":2,"why":{"kind":"no_children","extra":1}}"#,
        // 少一欄讀成沒有主線。
        r#"{"kind":"stream_changed","to":"找書"}"#,
    ] {
        assert!(
            serde_json::from_str::<Note>(text).is_ok(),
            "serde 現在會擋這串了：把它搬進 notes_and_effects_refuse_extra_or_unknown，再改檔頭：{text}"
        );
    }
}

/// 歷史的每一種（裡面帶三種跳過原因）與要做的事每一種，各一件和它在資料檔裡的寫法。
fn note_cases() -> Vec<(Note, &'static str)> {
    let skipped = |why| Note::Skipped { step: 2, why };
    vec![
        (Note::Started, r#"{"kind":"started"}"#),
        (
            skipped(Skip::CondFalse {
                fact: "ui".to_string(),
            }),
            r#"{"kind":"skipped","step":2,"why":{"kind":"cond_false","fact":"ui"}}"#,
        ),
        (
            skipped(Skip::NoChildren),
            r#"{"kind":"skipped","step":2,"why":{"kind":"no_children"}}"#,
        ),
        (
            skipped(Skip::CiFiles { seen: true }),
            r#"{"kind":"skipped","step":2,"why":{"kind":"ci_files","seen":true}}"#,
        ),
        (
            skipped(Skip::ApprovedBefore),
            r#"{"kind":"skipped","step":2,"why":{"kind":"approved_before"}}"#,
        ),
        (
            skipped(Skip::ByYou),
            r#"{"kind":"skipped","step":2,"why":{"kind":"by_you"}}"#,
        ),
        (
            Note::Entered {
                step: 0,
                run: 1,
                entry: 2,
            },
            r#"{"kind":"entered","step":0,"run":1,"entry":2}"#,
        ),
        (
            Note::Passed { step: 0, run: 1 },
            r#"{"kind":"passed","step":0,"run":1}"#,
        ),
        (
            Note::WentBack {
                step: 3,
                to: 1,
                nth: 1,
                max: 2,
                reason: "測試沒過".to_string(),
            },
            r#"{"kind":"went_back","step":3,"to":1,"nth":1,"max":2,"reason":"測試沒過"}"#,
        ),
        (
            Note::Stopped {
                step: 1,
                run: 2,
                why: Why::MissingFact {
                    fact: "m".to_string(),
                },
            },
            r#"{"kind":"stopped","step":1,"run":2,"why":{"kind":"missing_fact","fact":"m"}}"#,
        ),
        (
            Note::Approved { step: 1 },
            r#"{"kind":"approved","step":1}"#,
        ),
        (
            Note::Rejected {
                step: 1,
                to: Some(0),
                note: "再想".to_string(),
            },
            r#"{"kind":"rejected","step":1,"to":0,"note":"再想"}"#,
        ),
        (
            Note::Rejected {
                step: 1,
                to: None,
                note: "不做了".to_string(),
            },
            r#"{"kind":"rejected","step":1,"to":null,"note":"不做了"}"#,
        ),
        (
            Note::Retried { step: 4, to: 4 },
            r#"{"kind":"retried","step":4,"to":4}"#,
        ),
        (
            Note::Recovered {
                step: 4,
                to: 4,
                how: RecoverHow::Again,
            },
            r#"{"kind":"recovered","step":4,"to":4,"how":"again"}"#,
        ),
        (
            Note::Recovered {
                step: 9,
                to: 7,
                how: RecoverHow::Fix,
            },
            r#"{"kind":"recovered","step":9,"to":7,"how":"fix"}"#,
        ),
        (
            Note::FactGiven {
                step: 1,
                fact: "m".to_string(),
            },
            r#"{"kind":"fact_given","step":1,"fact":"m"}"#,
        ),
        (Note::Finished, r#"{"kind":"finished"}"#),
        (Note::Cancelled, r#"{"kind":"cancelled"}"#),
        (
            Note::Halted { step: 0, run: 3 },
            r#"{"kind":"halted","step":0,"run":3}"#,
        ),
        (
            Note::Moved { to: Place::Later },
            r#"{"kind":"moved","to":"later"}"#,
        ),
        (Note::StartPressed, r#"{"kind":"start_pressed"}"#),
        (Note::Opened, r#"{"kind":"opened"}"#),
        (
            Note::WorkerLost {
                step: 0,
                run: 4,
                nth: 2,
                max: 3,
            },
            r#"{"kind":"worker_lost","step":0,"run":4,"nth":2,"max":3}"#,
        ),
        (
            Note::QuotaHit { step: 1, run: 5 },
            r#"{"kind":"quota_hit","step":1,"run":5}"#,
        ),
        (
            Note::Stalled { step: 1, run: 6 },
            r#"{"kind":"stalled","step":1,"run":6}"#,
        ),
        (
            Note::Dropped {
                reason: "併進：找書搜尋改版".into(),
                merged_into: Some(3),
                from: Place::ThisWeek,
                was: Status::Running { step: 1, run: 4 },
            },
            r#"{"kind":"dropped","reason":"併進：找書搜尋改版","merged_into":3,"from":"this_week","was":{"kind":"running","step":1,"run":4}}"#,
        ),
        (
            Note::Dropped {
                reason: "不做了".into(),
                merged_into: None,
                from: Place::Undecided,
                was: Status::Pending,
            },
            r#"{"kind":"dropped","reason":"不做了","merged_into":null,"from":"undecided","was":{"kind":"pending"}}"#,
        ),
        (
            Note::Retitled {
                from: "搜尋結果加上庫存".into(),
                to: "搜尋結果顯示庫存".into(),
            },
            r#"{"kind":"retitled","from":"搜尋結果加上庫存","to":"搜尋結果顯示庫存"}"#,
        ),
        (
            Note::TypeChanged {
                from: None,
                to: "fix".into(),
            },
            r#"{"kind":"type_changed","to":"fix"}"#,
        ),
        (
            Note::TypeChanged {
                from: Some("topic".into()),
                to: "fix".into(),
            },
            r#"{"kind":"type_changed","from":"topic","to":"fix"}"#,
        ),
        (
            Note::StreamChanged {
                from: None,
                to: Some("找書".into()),
                why: None,
                editor: false,
            },
            r#"{"kind":"stream_changed","from":null,"to":"找書"}"#,
        ),
        (
            Note::StreamChanged {
                from: Some("找書".into()),
                to: None,
                why: None,
                editor: false,
            },
            r#"{"kind":"stream_changed","from":"找書","to":null}"#,
        ),
        (
            Note::StreamChanged {
                from: Some("找書".into()),
                to: Some("工具".into()),
                why: Some("選錯了".into()),
                editor: true,
            },
            r#"{"kind":"stream_changed","from":"找書","to":"工具","why":"選錯了","editor":true}"#,
        ),
        (
            Note::ChildAdded {
                job: 21,
                title: "派小幫手".into(),
                why: None,
            },
            r#"{"kind":"child_added","job":21,"title":"派小幫手"}"#,
        ),
        (
            Note::AddRefused {
                count: 2,
                changes: 0,
                reason: "第 2 件沒有標題".into(),
                again_at: None,
            },
            r#"{"kind":"add_refused","count":2,"reason":"第 2 件沒有標題"}"#,
        ),
        (
            Note::Reopened {
                to: Place::Later,
                from: None,
                left: None,
            },
            r#"{"kind":"reopened","to":"later"}"#,
        ),
        (
            Note::Reopened {
                to: Place::ThisWeek,
                from: Some(12),
                left: Some(30),
            },
            r#"{"kind":"reopened","to":"this_week","from":12,"left":30}"#,
        ),
        (
            Note::Attached {
                to: 30,
                title: "首頁改版".into(),
                why: "同一件事".into(),
            },
            r#"{"kind":"attached","to":30,"title":"首頁改版","why":"同一件事"}"#,
        ),
        (
            Note::ChildAttached {
                job: 21,
                title: "派小幫手".into(),
                why: "同一件事".into(),
                by_editor: false,
            },
            r#"{"kind":"child_attached","job":21,"title":"派小幫手","why":"同一件事"}"#,
        ),
        (
            Note::ChildAttached {
                job: 21,
                title: "派小幫手".into(),
                why: "同一件事".into(),
                by_editor: true,
            },
            r#"{"kind":"child_attached","job":21,"title":"派小幫手","why":"同一件事","by_editor":true}"#,
        ),
        (
            Note::Detached {
                from: 20,
                title: "統籌".into(),
                why: "無關".into(),
            },
            r#"{"kind":"detached","from":20,"title":"統籌","why":"無關"}"#,
        ),
        (
            Note::ChildDetached {
                job: 21,
                title: "派小幫手".into(),
                why: "無關".into(),
            },
            r#"{"kind":"child_detached","job":21,"title":"派小幫手","why":"無關"}"#,
        ),
        (
            Note::ChildPlanPassed {
                job: 21,
                title: "派小幫手".into(),
            },
            r#"{"kind":"child_plan_passed","job":21,"title":"派小幫手"}"#,
        ),
        (
            Note::WaitsChanged {
                added: vec![23],
                removed: vec![21],
                gone: vec![21],
                why: "改等 23".into(),
                by_ai: false,
            },
            r#"{"kind":"waits_changed","added":[23],"removed":[21],"gone":[21],"why":"改等 23"}"#,
        ),
        (
            Note::ChildWaitsChanged {
                job: 22,
                title: "換圖示".into(),
                added: vec![23],
                removed: vec![],
                why: "改等 23".into(),
                by_ai: false,
            },
            r#"{"kind":"child_waits_changed","job":22,"title":"換圖示","added":[23],"removed":[],"why":"改等 23"}"#,
        ),
        (
            Note::WaitSet {
                on: "outside".into(),
                what: Some("設備到貨".into()),
                until: None,
                job: None,
                picked: Some("延後".into()),
            },
            r#"{"kind":"wait_set","on":"outside","what":"設備到貨","picked":"延後"}"#,
        ),
        (
            Note::WaitSet {
                on: "job".into(),
                what: None,
                until: None,
                job: Some(31),
                picked: None,
            },
            r#"{"kind":"wait_set","on":"job","job":31}"#,
        ),
        (
            Note::WaitOver {
                why: "cancelled".into(),
                job: Some(31),
            },
            r#"{"kind":"wait_over","why":"cancelled","job":31}"#,
        ),
        (
            Note::TableSwitched {
                from: "aa".into(),
                to: "bb".into(),
                how: "move_back".into(),
                step: Some(1),
                why: "補看".into(),
            },
            r#"{"kind":"table_switched","from":"aa","to":"bb","how":"move_back","step":1,"why":"補看"}"#,
        ),
        (
            Note::CriteriaGiven {
                step: 0,
                run: 2,
                count: 2,
                after_lock: false,
            },
            r#"{"kind":"criteria_given","step":0,"run":2,"count":2,"after_lock":false}"#,
        ),
        (
            Note::CriteriaLocked {
                step: 1,
                version: 1,
                items: vec!["甲".into(), "乙".into()],
                approved: true,
            },
            r#"{"kind":"criteria_locked","step":1,"version":1,"items":["甲","乙"],"approved":true}"#,
        ),
        (
            Note::NoCriteria { step: 1 },
            r#"{"kind":"no_criteria","step":1}"#,
        ),
        (
            Note::CriteriaChanged {
                version: 2,
                items: vec!["甲".into()],
                why: "乙不用了".into(),
            },
            r#"{"kind":"criteria_changed","version":2,"items":["甲"],"why":"乙不用了"}"#,
        ),
        (
            Note::Judged {
                step: 3,
                run: 6,
                version: 2,
                met: 1,
                not_met: 0,
                cant_tell: 1,
                by_checks: 0,
            },
            r#"{"kind":"judged","step":3,"run":6,"version":2,"met":1,"not_met":0,"cant_tell":1}"#,
        ),
        (
            Note::Judged {
                step: 3,
                run: 6,
                version: 2,
                met: 1,
                not_met: 0,
                cant_tell: 1,
                by_checks: 1,
            },
            r#"{"kind":"judged","step":3,"run":6,"version":2,"met":1,"not_met":0,"cant_tell":1,"by_checks":1}"#,
        ),
        (
            Note::RiskSet {
                from: "low".into(),
                to: "high".into(),
            },
            r#"{"kind":"risk_set","from":"low","to":"high"}"#,
        ),
        (
            Note::PlanLookSet {
                who: "review".into(),
                why: Some("會刪資料".into()),
                risk_from: Some("low".into()),
            },
            r#"{"kind":"plan_look_set","who":"review","why":"會刪資料","risk_from":"low"}"#,
        ),
        (
            Note::BriefChanged {
                who: "editor".into(),
                purpose: Some(Swap {
                    from: None,
                    to: "看得到哪家店有貨".into(),
                }),
                about: Some(Swap {
                    from: Some("舊的".into()),
                    to: "新的".into(),
                }),
                why: "他說的".into(),
                clash: Some("計畫第 2 節".into()),
            },
            concat!(
                r#"{"kind":"brief_changed","who":"editor","purpose":{"to":"看得到哪家店有貨"},"#,
                r#""about":{"from":"舊的","to":"新的"},"why":"他說的","clash":"計畫第 2 節"}"#
            ),
        ),
        (
            Note::DigestJoined {
                key: "a".into(),
                title: "看看「外掛」值不值得用".into(),
            },
            r#"{"kind":"digest_joined","key":"a","title":"看看「外掛」值不值得用"}"#,
        ),
        (
            Note::TakenToEditor { step: 6 },
            r#"{"kind":"taken_to_editor","step":6}"#,
        ),
        (
            Note::HandedBack {
                step: 6,
                note: "按鈕字改短".into(),
            },
            r#"{"kind":"handed_back","step":6,"note":"按鈕字改短"}"#,
        ),
        (
            Note::EditorDropped { step: 6 },
            r#"{"kind":"editor_dropped","step":6}"#,
        ),
        (
            Note::PlanLookCleared { risk_to: None },
            r#"{"kind":"plan_look_cleared"}"#,
        ),
        (
            // 沒照標籤勾的（舊的歷史也是這樣）不寫 `label`，照樣讀得回來。
            Note::Granted {
                what: "merge".into(),
                on: true,
                label: None,
            },
            r#"{"kind":"granted","what":"merge","on":true}"#,
        ),
        (
            Note::Granted {
                what: "plan".into(),
                on: true,
                label: Some("gist".into()),
            },
            r#"{"kind":"granted","what":"plan","on":true,"label":"gist"}"#,
        ),
        (
            Note::GrantPassed {
                step: 6,
                what: "plan".into(),
            },
            r#"{"kind":"grant_passed","step":6,"what":"plan"}"#,
        ),
        (
            Note::AgreedPassed {
                step: 6,
                from: "a1".into(),
                main: "m2".into(),
                places: vec![ResolvedIn {
                    path: "src/a.rs".into(),
                    n: 2,
                    lines: 14,
                }],
            },
            r#"{"kind":"agreed_passed","step":6,"from":"a1","main":"m2","places":[{"path":"src/a.rs","n":2,"lines":14}]}"#,
        ),
        (
            Note::AgreedReviewed {
                step: 6,
                from: "a1".into(),
                agreed_at: 1_700_000_000_000,
            },
            r#"{"kind":"agreed_reviewed","step":6,"from":"a1","agreed_at":1700000000000}"#,
        ),
        (
            Note::AutoReturned {
                step: 6,
                to: 2,
                why: AutoWhy::WordsWaiting,
                head: "b2".into(),
                said: Some(7),
                from: AutoFrom::Gate,
            },
            r#"{"kind":"auto_returned","step":6,"to":2,"why":"words_waiting","head":"b2","said":7,"from":"gate"}"#,
        ),
        (
            // 補的話以外沒有 `said`，不寫出來。
            Note::AutoReturned {
                step: 5,
                to: 4,
                why: AutoWhy::CriteriaChanged,
                head: "b2".into(),
                said: None,
                from: AutoFrom::Running,
            },
            r#"{"kind":"auto_returned","step":5,"to":4,"why":"criteria_changed","head":"b2","from":"running"}"#,
        ),
        (
            Note::WrapUpPassed { step: 9 },
            r#"{"kind":"wrap_up_passed","step":9}"#,
        ),
        (
            Note::AutoStarted { step: 3 },
            r#"{"kind":"auto_started","step":3}"#,
        ),
        (
            Note::ByEditor { step: 4 },
            r#"{"kind":"by_editor","step":4}"#,
        ),
        (
            Note::PressedForYou {
                said: "可以".to_string(),
                said_at: 1_700_000_000_000,
            },
            r#"{"kind":"pressed_for_you","said":"可以","said_at":1700000000000}"#,
        ),
        (
            Note::EditorPicked {
                step: 4,
                picks: vec![EditorPick {
                    job: 12,
                    choice: "b".to_string(),
                    text: "照舊版做完".to_string(),
                }],
            },
            r#"{"kind":"editor_picked","step":4,"picks":[{"job":12,"choice":"b","text":"照舊版做完"}]}"#,
        ),
        (
            Note::CriteriaDraftEdited {
                items: vec!["甲".into()],
                why: "乙不用了".into(),
            },
            r#"{"kind":"criteria_draft_edited","items":["甲"],"why":"乙不用了"}"#,
        ),
        (
            Note::Asked {
                step: 2,
                run: 5,
                count: 2,
            },
            r#"{"kind":"asked","step":2,"run":5,"count":2}"#,
        ),
        (
            Note::Answered { step: 2, run: 5 },
            r#"{"kind":"answered","step":2,"run":5}"#,
        ),
        (
            Note::QuestionAnswered {
                question: 9,
                text: "匯出成哪種格式？".into(),
                key: "csv".into(),
                picked: "CSV".into(),
                how: "default".into(),
                was: None,
            },
            concat!(
                r#"{"kind":"question_answered","question":9,"text":"匯出成哪種格式？","#,
                r#""key":"csv","picked":"CSV","how":"default"}"#
            ),
        ),
        (
            Note::QuestionAnswered {
                question: 9,
                text: "匯出成哪種格式？".into(),
                key: "json".into(),
                picked: "JSON".into(),
                how: "chosen".into(),
                was: Some("CSV".into()),
            },
            concat!(
                r#"{"kind":"question_answered","question":9,"text":"匯出成哪種格式？","#,
                r#""key":"json","picked":"JSON","how":"chosen","was":"CSV"}"#
            ),
        ),
        (
            Note::Redone { step: 7, to: 3 },
            r#"{"kind":"redone","step":7,"to":3}"#,
        ),
        (
            Note::RepickedLater {
                from: 713,
                question: 9,
                text: "匯出成哪種格式？".into(),
                was: "CSV".into(),
                now: "JSON".into(),
                now_key: "json".into(),
            },
            concat!(
                r#"{"kind":"repicked_later","from":713,"question":9,"text":"匯出成哪種格式？","#,
                r#""was":"CSV","now":"JSON","now_key":"json"}"#
            ),
        ),
        (
            Note::WakeStarted {
                step: 0,
                run: 2,
                entry: 2,
                why: vec![WakeWhy::Ended { job: 21 }],
            },
            r#"{"kind":"wake_started","step":0,"run":2,"entry":2,"why":[{"kind":"ended","job":21}]}"#,
        ),
        (
            Note::WakeResumed {
                step: 0,
                run: 3,
                entry: 2,
            },
            r#"{"kind":"wake_resumed","step":0,"run":3,"entry":2}"#,
        ),
        (
            Note::WakeDone {
                step: 0,
                run: 3,
                judged: "照排的走".into(),
                memo: "等 22".into(),
                cut: false,
                next_at: None,
                next_bad: None,
            },
            r#"{"kind":"wake_done","step":0,"run":3,"judged":"照排的走","memo":"等 22","cut":false}"#,
        ),
        (
            Note::WakeFailed {
                step: 0,
                run: 3,
                nth: 1,
                reason: "逾時".into(),
            },
            r#"{"kind":"wake_failed","step":0,"run":3,"nth":1,"reason":"逾時"}"#,
        ),
    ]
}

fn effect_cases() -> Vec<(Effect, &'static str)> {
    vec![
        (
            Effect::Run {
                step: 0,
                run: 1,
                entry: 1,
            },
            r#"{"kind":"run","step":0,"run":1,"entry":1}"#,
        ),
        (
            Effect::OpenChildren {
                step: 2,
                run: 3,
                entry: 1,
                children: vec![ChildSpec {
                    table: "code-change".to_string(),
                    title: "子".to_string(),
                    facts: BTreeMap::from([("ui".to_string(), Value::Bool(true))]),
                }],
            },
            concat!(
                r#"{"kind":"open_children","step":2,"run":3,"entry":1,"#,
                r#""children":[{"table":"code-change","title":"子","facts":{"ui":true}}]}"#
            ),
        ),
        (
            Effect::Stop { step: 0, run: 1 },
            r#"{"kind":"stop","step":0,"run":1}"#,
        ),
    ]
}

fn note_index(note: &Note) -> usize {
    match note {
        Note::Started => 0,
        Note::Skipped { .. } => 1,
        Note::Entered { .. } => 2,
        Note::Passed { .. } => 3,
        Note::WentBack { .. } => 4,
        Note::Stopped { .. } => 5,
        Note::Approved { .. } => 6,
        Note::Rejected { .. } => 7,
        Note::Retried { .. } => 8,
        Note::FactGiven { .. } => 9,
        Note::Finished => 10,
        Note::Cancelled => 11,
        Note::Halted { .. } => 12,
        Note::Moved { .. } => 13,
        Note::StartPressed => 14,
        Note::WorkerLost { .. } => 15,
        Note::Dropped { .. } => 16,
        Note::Retitled { .. } => 17,
        Note::StreamChanged { .. } => 18,
        Note::Opened => 19,
        Note::TableSwitched { .. } => 20,
        Note::CriteriaGiven { .. } => 21,
        Note::CriteriaLocked { .. } => 22,
        Note::NoCriteria { .. } => 23,
        Note::CriteriaChanged { .. } => 24,
        Note::Judged { .. } => 25,
        Note::QuotaHit { .. } => 26,
        Note::RiskSet { .. } => 27,
        Note::Granted { .. } => 28,
        Note::GrantPassed { .. } => 29,
        Note::CriteriaDraftEdited { .. } => 30,
        Note::Asked { .. } => 31,
        Note::Answered { .. } => 32,
        Note::QuestionAnswered { .. } => 33,
        Note::WrapUpPassed { .. } => 34,
        Note::AutoStarted { .. } => 35,
        Note::AgreedPassed { .. } => 36,
        Note::ByEditor { .. } => 37,
        Note::EditorPicked { .. } => 38,
        Note::ChildAdded { .. } => 39,
        Note::Detached { .. } => 40,
        Note::ChildDetached { .. } => 41,
        Note::WaitsChanged { .. } => 42,
        Note::ChildWaitsChanged { .. } => 43,
        Note::PlanLookSet { .. } => 44,
        Note::PlanLookCleared { .. } => 45,
        Note::WakeStarted { .. } => 46,
        Note::WakeResumed { .. } => 47,
        Note::WakeDone { .. } => 48,
        Note::WakeFailed { .. } => 49,
        Note::ChildPlanPassed { .. } => 50,
        Note::AddRefused { .. } => 51,
        Note::Attached { .. } => 52,
        Note::ChildAttached { .. } => 53,
        Note::WaitSet { .. } => 54,
        Note::WaitOver { .. } => 55,
        Note::Reopened { .. } => 56,
        Note::TypeChanged { .. } => 57,
        Note::BriefChanged { .. } => 58,
        Note::TakenToEditor { .. } => 59,
        Note::HandedBack { .. } => 60,
        Note::EditorDropped { .. } => 61,
        Note::Recovered { .. } => 62,
        Note::PressedForYou { .. } => 63,
        Note::Stalled { .. } => 64,
        Note::Redone { .. } => 65,
        Note::RepickedLater { .. } => 66,
        Note::DigestJoined { .. } => 67,
        Note::AgreedReviewed { .. } => 68,
        Note::AutoReturned { .. } => 69,
    }
}

fn skip_index(skip: &Skip) -> usize {
    match skip {
        Skip::CondFalse { .. } => 0,
        Skip::NoChildren => 1,
        Skip::ApprovedBefore => 2,
        Skip::ByYou => 3,
        Skip::CiFiles { .. } => 4,
    }
}

fn effect_index(effect: &Effect) -> usize {
    match effect {
        Effect::Run { .. } => 0,
        Effect::OpenChildren { .. } => 1,
        Effect::Stop { .. } => 2,
    }
}

#[test]
fn every_note_and_effect_has_a_pinned_form() {
    let notes = note_cases();
    for (note, form) in &notes {
        assert_eq!(&serde_json::to_string(note).unwrap(), form, "{CHANGED}");
        assert_eq!(
            &serde_json::from_str::<Note>(form).unwrap(),
            note,
            "{CHANGED}"
        );
    }
    let effects = effect_cases();
    for (effect, form) in &effects {
        assert_eq!(&serde_json::to_string(effect).unwrap(), form, "{CHANGED}");
        assert_eq!(
            &serde_json::from_str::<Effect>(form).unwrap(),
            effect,
            "{CHANGED}"
        );
    }
    // 下面三個 match 沒有萬用分支：多一種就編譯不過，提醒補進表。
    let kinds: std::collections::BTreeSet<usize> =
        notes.iter().map(|(n, _)| note_index(n)).collect();
    let skips: std::collections::BTreeSet<usize> = notes
        .iter()
        .filter_map(|(n, _)| match n {
            Note::Skipped { why, .. } => Some(skip_index(why)),
            _ => None,
        })
        .collect();
    let effect_kinds: std::collections::BTreeSet<usize> =
        effects.iter().map(|(e, _)| effect_index(e)).collect();
    assert_eq!(kinds.len(), 70, "表裡缺了某種歷史");
    assert_eq!(skips.len(), 5, "表裡缺了某種跳過原因");
    assert_eq!(effect_kinds.len(), 3, "表裡缺了某種要做的事");
    println!(
        "釘住了 {} 種歷史寫法、{} 種要做的事寫法",
        notes.len(),
        effects.len()
    );
}

#[test]
fn notes_and_effects_refuse_extra_or_unknown() {
    // 帶欄位的每一種多一個欄位都要被拒絕；不帶欄位的那幾種見 today_these_slip_through。
    for (_, form) in note_cases() {
        if !form.contains(',') {
            continue;
        }
        let text = format!("{},\"extra\":1}}", &form[..form.len() - 1]);
        assert!(
            serde_json::from_str::<Note>(&text).is_err(),
            "這串應該讀不進來：{text}"
        );
    }
    for (_, form) in effect_cases() {
        let text = format!("{},\"extra\":1}}", &form[..form.len() - 1]);
        assert!(
            serde_json::from_str::<Effect>(&text).is_err(),
            "這串應該讀不進來：{text}"
        );
    }
    for text in [
        r#"{"kind":"paused"}"#,
        r#"{"kind":"skipped","step":2,"why":{"kind":"lost"}}"#,
        r#"{"kind":"skipped","step":2,"why":{"kind":"cond_false","fact":"ui","extra":1}}"#,
        r#"{"kind":"passed","step":0}"#,
        r#"{"kind":"moved","to":"someday"}"#,
        r#"{"kind":"retitled","from":"甲"}"#,
        r#"{"kind":"retitled","to":"乙"}"#,
    ] {
        assert!(
            serde_json::from_str::<Note>(text).is_err(),
            "這串應該讀不進來：{text}"
        );
    }
    for text in [r#"{"kind":"wait"}"#, r#"{"kind":"stop","step":0}"#] {
        assert!(
            serde_json::from_str::<Effect>(text).is_err(),
            "這串應該讀不進來：{text}"
        );
    }
}
