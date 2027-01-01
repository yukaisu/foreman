//! 換掉目標、說明的寫入（`store/brief.rs`）：每種狀態都改得了、別的一個字都不動；不收的各說原因、什麼都沒寫；
//! 只看不寫的那次跟真的寫講的一樣。
//!
//! 邊界：真的資料檔與寫入的執行緒，直接從寫入那層送。指令印什麼、誰下的收不收在 `cli_job_edit.rs`；
//! 小事湊成的一批、剩下的事變來的重新開啟在 `leftovers_reopen.rs`，搬來的那件再搬一次在 `cli_board.rs`。
#![allow(clippy::unwrap_used, clippy::expect_used)]

mod store_common;
mod web_store;

use foreman::digest::WARNING;
use foreman::store::{Actor, BriefAct, BriefLook, JobId, Read, Readable, StoreError, Words};
use foreman::web::data;
use foreman_core::decide::{Note, Swap};
use serde_json::json;
use store_common::{NOW, dump, readable};
use web_store::{FLOW, World};

const NEW: &str = "看得到哪家店有貨";
const LIST: &str = "計畫第 2 節只查總倉";

/// 說看法、畫圖、寫方向、寫計畫，交完成條件：每一種照目標寫的都有地方交。
const ALL: &str = r#"format = 11
name = "all"
title = "每一種都寫"

[[step]]
id = "write"
kind = "ai"
prompt = "p/a.md"
gives = ["take", "direction", "plan"]
gives_criteria = true

[[step]]
id = "ok"
kind = "gate"
title = "核准計畫"
ask = "approve_plan"
reject_to = "write"
locks_criteria = true

[[step]]
id = "code"
kind = "ai"
prompt = "p/a.md"
"#;

fn now(w: &World, job: JobId) -> Readable {
    readable(w.reader.job(job).unwrap().unwrap())
}

fn act(w: &World, job: JobId, purpose: Option<&str>, about: Option<&str>) -> BriefAct {
    let words = |s: Option<&str>| s.map(|s| Words::new(s).unwrap());
    BriefAct {
        job,
        purpose: words(purpose),
        about: words(about),
        clash: Words::new(LIST),
        why: Words::new("他改了主意").unwrap(),
        actor: Actor::Cli {
            seen: now(w, job).row.version,
        },
        editor: true,
    }
}

fn look(w: &World, act: &BriefAct) -> BriefLook {
    let (purpose, about) = (act.purpose.as_ref(), act.about.as_ref());
    w.reader.brief_look(act.job, purpose, about).unwrap()
}

/// 不收、什麼都沒寫；回原因。
fn refused(w: &World, act: BriefAct) -> String {
    let before = dump(&w.db);
    let Err(StoreError::BriefRefused { why, .. }) = w.h.edit_brief(act) else {
        panic!("收了");
    };
    assert_eq!(dump(&w.db), before);
    why
}

fn swap(from: Option<&str>, to: &str) -> Option<Swap> {
    let from = from.map(str::to_string);
    let to = to.to_string();
    Some(Swap { from, to })
}

/// 還沒開始、停在關卡、正在做、做完、放棄的都改得了；只給一樣時另一樣不動，停在哪、去處、完成條件都不動，版本剛好加一。
#[test]
fn every_kind_of_job_changes_only_what_was_given() {
    let w = World::full("brief-full");
    let mut kinds = std::collections::BTreeSet::new();
    for (key, id) in &w.ids {
        let Read::Ok(before) = w.reader.job(*id).unwrap().unwrap() else {
            continue;
        };
        kinds.insert(serde_json::to_value(&before.row.job.status).unwrap()["kind"].to_string());
        let old = before.row.about.clone();
        let applied = w.h.edit_brief(act(&w, *id, Some(NEW), None)).unwrap();
        let mut after = now(&w, *id).row;
        assert_eq!(after.purpose.as_deref(), Some(NEW), "{key}");
        assert_eq!(after.version, before.row.version + 1, "{key}");
        assert_eq!(applied.version, after.version, "{key}");
        // 說明、狀態、完成條件、去處、開始過沒、標題：換回那兩欄之後整列一樣。
        after.purpose = before.row.purpose.clone();
        after.version = before.row.version;
        after.updated_at = before.row.updated_at;
        assert_eq!(after, before.row, "{key}");

        w.h.edit_brief(act(&w, *id, None, Some("手機先做")))
            .unwrap();
        let after = now(&w, *id).row;
        assert_eq!(after.purpose.as_deref(), Some(NEW), "{key}：目標被動到");
        assert_eq!(after.about.as_deref(), Some("手機先做"), "{key}");
        let notes = w.reader.history(*id).unwrap();
        let want = Note::BriefChanged {
            who: "editor".to_string(),
            purpose: None,
            about: swap(old.as_deref(), "手機先做"),
            why: "他改了主意".to_string(),
            clash: Some(LIST.to_string()),
        };
        assert_eq!(notes.last().unwrap().note, want, "{key}");
    }
    for want in ["pending", "running", "waiting_you", "done", "cancelled"] {
        assert!(
            kinds.contains(&format!("\"{want}\"")),
            "{want} 沒有樣本：{kinds:?}"
        );
    }
}

/// 使用者自己下的，歷史記成使用者。
#[test]
fn the_history_tells_you_from_the_editor() {
    let mut w = World::empty("brief-who");
    let job = w.open("a", "庫存", FLOW, false);
    let mine = BriefAct {
        editor: false,
        ..act(&w, job, Some(NEW), None)
    };
    w.h.edit_brief(mine).unwrap();
    let last = w.reader.history(job).unwrap().pop().unwrap().note;
    assert!(
        matches!(&last, Note::BriefChanged { who, .. } if who == "you"),
        "{last:?}"
    );
}

/// 不收的每一種：什麼都沒寫；只看的那次先講同一個原因。
#[test]
fn what_is_refused_writes_nothing_and_is_said_when_only_looking() {
    let mut w = World::empty("brief-refused");
    let set = |j: &mut foreman::store::NewJob, about: &str| {
        j.brief.purpose = Words::new("看得到有沒有貨");
        j.brief.about = Words::new(about);
    };
    let job = w.open_with("a", "庫存", FLOW, false, |j| set(j, "先做手機"));
    let program = BriefAct {
        actor: Actor::Program,
        ..act(&w, job, Some(NEW), None)
    };
    assert_eq!(refused(&w, program), "程式不能改");

    // 兩樣都跟現在一樣；只有一樣不同的，只記不同的那樣。
    let same = act(&w, job, Some("看得到有沒有貨"), Some("先做手機"));
    let said = look(&w, &same).refused.unwrap();
    assert!(said.contains("跟現在的一樣"), "{said}");
    assert_eq!(refused(&w, same), said);
    let half = act(&w, job, Some(NEW), Some("先做手機"));
    assert_eq!(look(&w, &half).about, None);
    w.h.edit_brief(half).unwrap();
    let last = w.reader.history(job).unwrap().pop().unwrap().note;
    let want = swap(Some("看得到有沒有貨"), NEW);
    assert!(
        matches!(&last, Note::BriefChanged { purpose, about: None, .. } if *purpose == want),
        "{last:?}"
    );

    // 中間有人動過：版本號是舊的。
    let mut late = act(&w, job, None, Some("改成桌機"));
    late.actor = Actor::Cli { seen: 1 };
    let before = dump(&w.db);
    let got = w.h.edit_brief(late);
    assert!(matches!(got, Err(StoreError::Stale { .. })), "{got:?}");
    assert_eq!(dump(&w.db), before);

    // 開頭那句有程式在認、或是給 AI 的警語：拿掉的不收，留著的收，只改目標的也收。
    let moved = "從舊看板搬來，舊代號 M901。";
    for (key, head) in [("moved", moved), ("digest", WARNING)] {
        let job = w.open_with(key, key, FLOW, false, |j| {
            set(j, &format!("{head}\n原本的"));
            j.moved_from = Words::new(if key == "moved" { "M901" } else { "" });
        });
        let cut = act(&w, job, None, Some("只剩新的"));
        let said = look(&w, &cut).refused.unwrap();
        assert!(said.contains(&format!("「{head}」")), "{said}");
        assert_eq!(refused(&w, cut), said);
        w.h.edit_brief(act(&w, job, Some(NEW), None)).unwrap();
        let kept = act(&w, job, None, Some(&format!("{head}\n新的")));
        assert_eq!(look(&w, &kept).refused, None);
        w.h.edit_brief(kept).unwrap();
    }
}

/// 照舊目標寫好的，一種一種來：沒附哪裡對不上的不收，只看的那次說得出是哪一份；附了就收，寫好的那份一個字都沒動。
/// 還沒有東西的、已經結束的不用附。
#[test]
fn whatever_was_written_needs_a_list_of_what_no_longer_fits() {
    let mut w = World::empty("brief-written");
    for (key, want) in [
        ("take", "AI 的看法"),
        ("direction", "方向"),
        ("plan", "計畫"),
        ("mockup", "示意圖第 3 版"),
        ("draft", "怎樣算做完的草稿"),
        ("locked", "怎樣算做完第 1 版"),
        ("none", ""),
        ("over", ""),
    ] {
        let job = w.open(key, key, ALL, true);
        match key {
            "take" | "direction" | "plan" => w.text(job, 1, key, "照舊目標寫的"),
            "mockup" => w.mockup(job, 3, ["a.png", "b.png"]),
            "draft" | "locked" => w.pass(job, web_store::criteria(&["看得到有貨"]), json!({})),
            "over" => {
                w.text(job, 1, "plan", "照舊目標寫的");
                let reason = Words::new("不做了").unwrap();
                w.mv(job, foreman::store::Move::Drop { reason });
            }
            _ => {}
        }
        if key == "locked" {
            w.approve(job);
        }
        let mut act = act(&w, job, Some(NEW), None);
        act.clash = None;
        let written = look(&w, &act).written;
        if want.is_empty() {
            assert_eq!(written, Vec::<String>::new(), "{key}");
            w.h.edit_brief(act).unwrap();
            continue;
        }
        assert_eq!(written, [want], "{key}");
        let why = refused(&w, act.clone());
        assert!(why.contains(want) && why.contains("--clash-file"), "{why}");
        let before = now(&w, job).row;
        let texts = || {
            let sql = "SELECT coalesce(group_concat(body || sha), '') FROM texts WHERE job_id = ?1";
            w.sql
                .query_row(sql, [job], |r| r.get::<_, String>(0))
                .unwrap()
        };
        let was = texts();
        act.clash = Words::new(LIST);
        w.h.edit_brief(act).unwrap();
        assert_eq!(texts(), was, "{key}");
        assert_eq!(now(&w, job).row.job, before.job, "{key}：完成條件、停在哪");
    }
}

/// 併走的那件，面板寫的是它開的時候的說明：改過兩次也一樣，沒有退成第一次改完的那份。
#[test]
fn a_merged_job_still_shows_what_it_was_opened_with() {
    let mut w = World::empty("brief-merged");
    let into = w.open("into", "搜尋頁", FLOW, false);
    let shown = |w: &World, n: usize| {
        let (_, side) = data::for_press(&w.reader, into, NOW).unwrap().unwrap();
        side.merged_in[n].about.clone()
    };
    for (n, (key, about)) in [("said", Some("開的時候")), ("silent", None)]
        .into_iter()
        .enumerate()
    {
        let job = w.open_with(key, key, FLOW, false, |j| {
            j.brief.about = about.and_then(Words::new);
        });
        for to in ["第一次", "第二次"] {
            w.h.edit_brief(act(&w, job, None, Some(to))).unwrap();
        }
        w.mv(job, foreman::store::Move::MergeInto { into });
        assert_eq!(shown(&w, n).as_deref(), about, "{key}");
    }
}

/// 重新開啟時另開的那件照抄的是換過的，所以原本那件先前換的也算；開了之後原本那件才換的不算。換好幾次看最後那次。
#[test]
fn a_reopened_job_knows_its_goal_was_changed_before() {
    use foreman::store::{ReopenAct, Reopening};
    let mut w = World::empty("brief-line");
    w.at(100);
    let publish = foreman::store::Publish {
        snapshot: store_common::snapshot_of(FLOW, "做一件事"),
        trial: false,
        why: Words::new("第一版").unwrap(),
    };
    w.h.publish_table(publish, foreman::store::By::Cli).unwrap();
    let job = w.open("a", "庫存", FLOW, true);
    // 做完、放棄了的讀出來不帶步驟表；三件用的是同一份。
    let table = now(&w, job).table.unwrap();
    let changed = |w: &World, job| w.reader.goal_changed(job, &table).unwrap();
    assert_eq!(changed(&w, job), None);
    store_common::drop_job(&w.h, job, "先不做", Actor::Program).unwrap();
    w.at(90);
    w.h.edit_brief(act(&w, job, Some(NEW), None)).unwrap();
    w.at(80);
    let seen = now(&w, job).row.version;
    let actor = Actor::Web { seen };
    let copy = match w.h.reopen(ReopenAct { job, actor }).unwrap() {
        Reopening::Done(done) => done.job,
        Reopening::Refused(why) => panic!("{why}"),
    };
    assert_ne!(copy, job, "開始過的另開一件");
    let got = changed(&w, copy).unwrap();
    assert_eq!((got.at, got.what()), (web_store::ago(90), "目標"));
    assert!(
        got.plan_old.is_none() && got.direction_old.is_none(),
        "{got:?}：還沒寫"
    );
    w.at(70);
    w.h.edit_brief(act(&w, job, None, Some("手機先做")))
        .unwrap();
    assert_eq!(changed(&w, copy).unwrap().at, web_store::ago(90));
    assert_eq!(changed(&w, job).unwrap().what(), "說明");
    w.at(60);
    w.h.edit_brief(act(&w, copy, None, Some("平板先做")))
        .unwrap();
    let got = changed(&w, copy).unwrap();
    assert_eq!((got.at, got.what()), (web_store::ago(60), "說明"));
}

/// 照舊目標寫的是哪幾份：沒有寫計畫那格的（小修），照著做的是方向（要改什麼），它舊了就算照舊的做；有那格的只看計畫，方向舊不算。
#[test]
fn a_small_fix_follows_the_direction_instead_of_a_plan() {
    let mut w = World::empty("brief-small");
    let small = ALL.replace("\"direction\", \"plan\"", "\"direction\"");
    for (key, table, plan_old) in [("small", small.as_str(), true), ("big", ALL, false)] {
        let job = w.open(key, key, table, true);
        w.text(job, 1, "direction", "照舊目標寫的");
        w.h.edit_brief(act(&w, job, Some(NEW), None)).unwrap();
        let table = now(&w, job).table.unwrap();
        let got = w.reader.goal_changed(job, &table).unwrap().unwrap();
        let old = (
            got.small,
            got.plan_old.is_some(),
            got.direction_old.is_some(),
        );
        assert_eq!(old, (plan_old, plan_old, true), "{key}");
    }
}

/// 先換目標、再換說明：計畫寫好之後的每一次都算，題目才會說計畫也是照舊目標寫的。計畫開始寫之前就換過的不算。
#[test]
fn every_change_after_the_plan_started_counts() {
    let mut w = World::empty("brief-twice");
    for (key, handed, what) in [("both", 95, "目標和說明"), ("late", 85, "說明")] {
        w.at(100);
        let job = w.open(key, key, ALL, true);
        w.text(job, 1, "plan", "寫好的");
        w.exec(
            "UPDATE effects SET done_at = ?2 WHERE job_id = ?1",
            [job, web_store::ago(handed)],
        );
        w.at(90);
        w.h.edit_brief(act(&w, job, Some(NEW), None)).unwrap();
        w.at(80);
        w.h.edit_brief(act(&w, job, None, Some("手機先做")))
            .unwrap();
        let table = now(&w, job).table.unwrap();
        let got = w.reader.goal_changed(job, &table).unwrap().unwrap();
        assert_eq!((got.what(), got.plan_old.is_some()), (what, true), "{key}");
        assert_eq!(got.at, web_store::ago(80), "{key}");
    }
}

/// 換之前退回時寫的、答的題標出來；換之後的、AI 寫的退回原因、到期照預設的不標。沒換過的一個字都不動。
#[test]
fn what_was_said_before_the_change_is_marked_in_every_part() {
    use foreman::store::said::{Answered, REPLIED};
    use foreman_core::decide::Feedback;
    let mut w = World::empty("brief-marks");
    w.at(100);
    let job = w.open("a", "庫存", ALL, true);
    let note = |minutes: i64, note: Note| {
        let sql = "INSERT INTO history (job_id, seq, at, version, actor, note) \
             SELECT ?1, max(seq) + 1, ?2, 1, 'web', ?3 FROM history WHERE job_id = ?1";
        let note = serde_json::to_string(&note).unwrap();
        (w.sql.execute(sql, (job, web_store::ago(minutes), note))).unwrap();
    };
    let sent_back = |text: &str| Note::Rejected {
        step: 1,
        to: Some(0),
        note: text.to_string(),
    };
    let answer = |text: &str, how: &str| Note::QuestionAnswered {
        question: 1,
        text: text.to_string(),
        key: "a".to_string(),
        picked: "總倉".to_string(),
        how: how.to_string(),
        was: None,
    };
    note(99, sent_back("只查總倉"));
    note(99, sent_back(REPLIED));
    note(99, answer("查哪些？", "chosen"));
    note(99, answer("要排序嗎？", "default"));
    let parts = |w: &World| {
        let feedback = [
            ("只查總倉", true),
            ("加店名", true),
            ("只查總倉", false),
            (REPLIED, true),
        ];
        let feedback = feedback.map(|(reason, by_you)| Feedback {
            from: 1,
            reason: reason.to_string(),
            by_you,
        });
        let asked = [("查哪些？", "chosen"), ("要排序嗎？", "default")];
        let mut answers = asked.map(|(text, how)| Answered {
            text: text.to_string(),
            context: None,
            key: "a".to_string(),
            picked: "總倉".to_string(),
            how: how.to_string(),
        });
        let table = now(w, job).table.unwrap();
        let changed = w.reader.goal_changed(job, &table).unwrap();
        let said = (w.reader)
            .mark_before(job, changed.as_ref(), &feedback, &mut answers)
            .unwrap();
        (said, answers.map(|a| a.text))
    };
    let plain = parts(&w);
    assert_eq!(plain.0, ["只查總倉", "加店名", "只查總倉", REPLIED]);
    w.at(90);
    w.h.edit_brief(act(&w, job, Some(NEW), None)).unwrap();
    note(80, sent_back("加店名"));
    let (said, asked) = parts(&w);
    assert_eq!(
        said,
        ["（改目標之前說的）只查總倉", "加店名", "只查總倉", REPLIED]
    );
    assert_eq!(asked, ["（改目標之前說的）查哪些？", "要排序嗎？"]);
}
