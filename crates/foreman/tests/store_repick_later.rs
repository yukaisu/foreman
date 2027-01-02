//! 合併後改選另開一件（`Handle::repick_later`，規則在 `store/repick_later.rs`）：已經合併、收尾、做完的工作，
//! AI 先照建議選掉的題改選時，照原本那件另開一件、馬上開始，原本那件一個字都不改。
//!
//! 邊界：真的資料檔與寫入的執行緒，AI 與程式格子的結果由測試交；能不能改那張表（`picks::where_to`）逐列在 `store_picks.rs`，
//! 這裡只走寫入。
//! 1. 開出的新那件：專案、主線、類型、風險理由、開工作時填的資料照抄，馬上開始，`came_from` 是空的；標題、目的、說明照固定格式；
//!    新那件記一筆 `RepickedLater`；原本那件的版本、歷史、題目那一列沒變。
//! 2. 已另開：選一樣的回同一件、不多開；那件還在做時選別的不收；那件放棄後又能另開；那件放棄後被〔重新開啟〕另開的仍算同一件，
//!    巡查替它開的補答不算；那件做完後選一樣的不收、選第三個能開。
//! 3. 不收的：畫面過期、同一個答案、不在選項、別件的題、不是照建議答的、帶去向的、還沒合併、放棄而沒合併過、
//!    步驟表改版的工作、合併後收尾時併進別件的；什麼都沒寫。〔確定改選〕碰到已合併的也不收。
//!    同一題 AI 問過兩次、都照建議答的：較舊那筆不開，最新那筆照開。
//! 4. 做完、沒有 PR 的：說明寫「已經做完」、不寫「已經在 main 上」；停在收尾的寫「已經收尾」；合併前改選過的，說明與紀錄寫合併時的答案。
//! 5. 新那件的標題：太長截原標題那段；選項帶換行壓成一行、太長截選項那段，總長不超過上限。原本那件沒寫風險理由、
//!    照表會跳過核准計畫的，補「風險沿用原工作」那句。
//!
//! 保護不到：畫面那一塊與按鈕（面板還沒有「AI 替你決定的」那一塊，另一條線做）；專案不能開、步驟表多要資料的原因
//! 跟〔重新開啟〕共用同一支（`reopen.rs` 的 `given_now`），在 `store_reopen.rs` 守。統籌工作那道擋沒在這裡走：內建的統籌表
//! 沒有會問題的 AI 格子，`where_to` 碰到它回什麼在 `store_picks.rs` 逐列。
#![allow(clippy::unwrap_used, clippy::expect_used)]

mod store_common;
mod web_store;

use foreman::store::said::{Gave, Goes, Said, SaidOption, SaidQuestion};
use foreman::store::{
    Act, Actor, Check, JobId, Millis, Move, PrSaid, QuestionWrite, Readable, ReopenAct, Reopening,
    RepickLaterAct, StoreError, Words,
};
use foreman_core::criteria::Report;
use foreman_core::decide::{Event, Note, Refusal, Status, Why};
use foreman_core::table::Value as Fact;
use std::collections::BTreeMap;
use store_common::{readable, snapshot_of};
use web_store::{World, ago, left};

/// 寫計畫 → 實作（在這裡問）→ 推 → 合併那關 → 合併 → 收尾。
const TABLE: &str = r#"format = 5
name = "repick-later"
title = "合併後改選"

[[step]]
id = "plan"
kind = "ai"
prompt = "p/a.md"

[[step]]
id = "code"
kind = "ai"
prompt = "p/a.md"

[[step]]
id = "push"
kind = "program"
action = "fake-external"

[[step]]
id = "merge"
kind = "gate"
title = "合併"
ask = "merge"
reject_to = "code"

[[step]]
id = "land"
kind = "program"
action = "merge"

[[step]]
id = "wrap"
kind = "ai"
prompt = "p/a.md"
"#;

/// 沒有 PR 的：寫計畫 → 量（在這裡問）→ 寫結論。
const REPORT: &str = r#"format = 5
name = "repick-report"
title = "量一件事"

[[step]]
id = "plan"
kind = "ai"
prompt = "p/a.md"

[[step]]
id = "code"
kind = "ai"
prompt = "p/a.md"

[[step]]
id = "wrap"
kind = "ai"
prompt = "p/a.md"
"#;

/// 停在收尾那關的（沒有 PR）：寫計畫 → 量（在這裡問）→ 收尾。
const WRAPS: &str = r#"format = 7
name = "repick-wrap"
title = "量完收尾"

[[step]]
id = "plan"
kind = "ai"
prompt = "p/a.md"

[[step]]
id = "code"
kind = "ai"
prompt = "p/a.md"
gives = ["leftovers"]

[[step]]
id = "wrap-up"
kind = "gate"
title = "收尾"
ask = "wrap_up"
"#;

/// 風險低就跳過核准計畫的：另開時原本那件沒寫風險理由，要補一句才開得成。
const RISKY: &str = r#"format = 5
name = "repick-risky"
title = "風險低跳過核准"

[facts.risk]
type = "string"
given = true

[[step]]
id = "plan"
kind = "ai"
prompt = "p/a.md"
gives = ["plan"]

[[step]]
id = "ok"
kind = "gate"
title = "核准計畫"
ask = "approve_plan"
reject_to = "plan"
when = [{ fact = "risk", op = "eq", value = "high" }]

[[step]]
id = "code"
kind = "ai"
prompt = "p/a.md"

[[step]]
id = "wrap"
kind = "ai"
prompt = "p/a.md"
"#;

/// 巡查替欠答的工作開的補答（`prevent.rs` 的 `open_ask`）用的表。
const ASK_TABLE: &str = r#"format = 5
name = "prevent-ask"
title = "補問"

[[step]]
id = "ask"
kind = "ai"
prompt = "p/a.md"
"#;

const TITLE: &str = "搜尋結果標出暢銷榜的書";
const ASKED: &str = "「暢銷」照哪一個榜算？";

fn now(w: &World, id: JobId) -> Readable {
    readable(w.reader.job(id).unwrap().unwrap())
}

fn status(w: &World, id: JobId) -> Status {
    now(w, id).row.job.status
}

fn step(w: &World, id: JobId) -> String {
    let r = now(w, id);
    let at = match r.row.job.status {
        Status::Running { step, .. } | Status::WaitingYou { step, .. } | Status::Ready { step } => {
            step
        }
        other => panic!("沒停在哪一格：{other:?}"),
    };
    r.table.unwrap().steps[at].id.clone()
}

fn option(key: &str, text: &str, goes: Option<Goes>) -> SaidOption {
    SaidOption {
        key: key.to_string(),
        text: text.to_string(),
        outcome: format!("照{text}算"),
        recommended: key == "a",
        goes,
    }
}

/// 建議 a，到期照 a 做；`d` 帶去向。
fn question() -> SaidQuestion {
    SaidQuestion {
        text: ASKED.to_string(),
        context: None,
        options: vec![
            option("a", "這家門市近 30 天賣最多的", None),
            option("b", "全通路週榜", None),
            option("c", "出版社給的榜", None),
            option("d", "先不做", Some(Goes::Pause)),
        ],
        default: "a".to_string(),
        due_hours: 24,
        undoable: true,
        needs_you: Some(false),
        why: Some("店員每天看的就是這個".to_string()),
        redo: Some("抓榜單那段".to_string()),
    }
}

fn ask(w: &World, id: JobId) -> i64 {
    ask_said(w, id, question())
}

/// 在現在這格問 `q` 這一題，回題號。
fn ask_said(w: &World, id: JobId, q: SaidQuestion) -> i64 {
    let run = w.run(id);
    let said = Said::Gave(Gave {
        questions: vec![q],
        ..Gave::default()
    });
    w.h.apply(Act {
        said: Some(said),
        ..Act::new(id, Event::Asked { run, count: 1 }, Actor::Program)
    })
    .unwrap();
    let sql = "SELECT id FROM questions WHERE job_id = ?1 ORDER BY id DESC LIMIT 1";
    w.sql.query_row(sql, [id], |r| r.get(0)).unwrap()
}

/// 期限過了，程式照建議答。
fn due(w: &World, id: JobId, question: i64) {
    let sql = "SELECT due_at FROM questions WHERE id = ?1";
    let due_at: Millis = w.sql.query_row(sql, [question], |r| r.get(0)).unwrap();
    let minutes = (ago(0) - due_at) / 60_000 - 1;
    w.at(minutes);
    w.h.question(QuestionWrite::Due {
        job: id,
        question,
        now: ago(minutes),
    })
    .unwrap();
}

fn pr() -> PrSaid {
    PrSaid {
        number: 7,
        url: "https://github.com/example/shop/pull/7".to_string(),
        head: "a1".to_string(),
        state: "mergeable".to_string(),
        updated_at: None,
        carried: false,
        others: Some(Vec::new()),
        latest: true,
        local_only: false,
        resolved: None,
        only_you: None,
    }
}

fn pass(w: &World, id: JobId) {
    let event = Event::Passed {
        run: w.run(id),
        facts: BTreeMap::new(),
        children: None,
        report: Report::default(),
    };
    let pr = (step(w, id) == "push").then(pr);
    w.h.apply(Act {
        pr,
        ..Act::new(id, event, Actor::Program)
    })
    .unwrap();
}

/// 走到底：Ready 的叫起來、在跑的交過、合併那關按核准，直到結束或停在收尾。
fn finish(w: &World, id: JobId) {
    for _ in 0..30 {
        match status(w, id) {
            Status::Ready { .. } => w.event(id, Event::Next, Actor::Program),
            Status::Running { .. } => pass(w, id),
            Status::WaitingYou { why: Why::Gate, .. } => approve(w, id),
            _ => return,
        }
    }
    panic!("走了 30 格還沒結束：{:?}", status(w, id));
}

/// 走到收尾那格在跑（合併那格過了、還沒做完）。
fn to_wrap(w: &World, id: JobId) {
    for _ in 0..30 {
        match status(w, id) {
            Status::Running { .. } if step(w, id) == "wrap" => return,
            Status::Ready { .. } => w.event(id, Event::Next, Actor::Program),
            Status::Running { .. } => pass(w, id),
            Status::WaitingYou { why: Why::Gate, .. } => approve(w, id),
            other => panic!("沒走到收尾：{other:?}"),
        }
    }
    panic!("走了 30 格還沒到收尾：{:?}", status(w, id));
}

/// 合併那關按核准。
fn approve(w: &World, id: JobId) {
    let seen = now(w, id).row.version;
    let run = w.run(id);
    let check = Check::Pr {
        number: 7,
        head: Some("a1".to_string()),
        approve: true,
    };
    w.h.apply(Act {
        check: Some(check),
        ..Act::new(id, Event::Approve { run }, Actor::Web { seen })
    })
    .unwrap();
}

/// 走到實作那格在跑。
fn to_code(w: &World, id: JobId) {
    for _ in 0..10 {
        match status(w, id) {
            Status::Ready { .. } => w.event(id, Event::Next, Actor::Program),
            Status::Running { .. } if step(w, id) != "code" => pass(w, id),
            _ => return,
        }
    }
}

/// 開一件、在實作那格問一題、到期照建議 a 答掉、走到底；有 PR 的記成已合併。
fn ended(w: &mut World, key: &'static str, table: &str) -> (JobId, i64) {
    w.publish(snapshot_of(table, "做一件事"));
    let id = w.open(key, TITLE, table, true);
    to_code(w, id);
    let q = ask(w, id);
    due(w, id, q);
    finish(w, id);
    // 沒有 PR 的（量測、報告）沒有這一列。
    let sql = "UPDATE prs SET state = 'merged' WHERE job_id = ?1";
    w.sql.execute(sql, [id]).unwrap();
    (id, q)
}

fn repick_later(
    w: &World,
    id: JobId,
    question: i64,
    key: &str,
    seen: &str,
) -> Result<Reopening, StoreError> {
    w.h.repick_later(RepickLaterAct {
        job: id,
        question,
        key: key.to_string(),
        now_key: seen.to_string(),
    })
}

fn opened(r: Result<Reopening, StoreError>) -> JobId {
    match r {
        Ok(Reopening::Done(d)) => d.job,
        other => panic!("沒開成：{other:?}"),
    }
}

fn refused(r: Result<Reopening, StoreError>) -> String {
    match r {
        Ok(Reopening::Refused(why)) => why,
        other => panic!("該不收：{other:?}"),
    }
}

fn notes(w: &World, id: JobId) -> Vec<Note> {
    (w.reader.history(id).unwrap().into_iter())
        .map(|h| h.note)
        .collect()
}

fn jobs(w: &World) -> i64 {
    w.sql
        .query_row("SELECT count(*) FROM jobs", [], |r| r.get(0))
        .unwrap()
}

type QRow = (String, String, Option<String>);

fn q_row(w: &World, q: i64) -> QRow {
    let sql = "SELECT answer, answered_as, was FROM questions WHERE id = ?1";
    w.sql
        .query_row(sql, [q], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))
        .unwrap()
}

/// 原本那件不動：版本、歷史筆數、題目那一列。
fn untouched(w: &World, id: JobId, q: i64) -> impl Fn(&World) + use<> {
    let version = now(w, id).row.version;
    let history = notes(w, id).len();
    let row = q_row(w, q);
    move |w: &World| {
        assert_eq!(now(w, id).row.version, version, "原本那件的版本動了");
        assert_eq!(notes(w, id).len(), history, "原本那件多了歷史");
        assert_eq!(q_row(w, q), row, "原本那件的答案動了");
    }
}

fn drop_job(w: &World, id: JobId) {
    let seen = now(w, id).row.version;
    store_common::drop_job(&w.h, id, "不用了", Actor::Web { seen }).unwrap();
}

/// 已合併的照建議題改選：開出新那件、馬上開始，照抄原本那件該抄的，說明照固定格式；原本那件不動。
/// 拿掉 `open_in` 的 `record(…RepickedLater…)` 這支會紅。
#[test]
fn repicking_a_merged_job_opens_a_new_one_that_starts_now() {
    let mut w = World::empty("repick_later_opens");
    let (id, q) = ended(&mut w, "已合併", TABLE);
    assert!(
        matches!(status(&w, id), Status::Done),
        "{:?}",
        status(&w, id)
    );
    w.exec(
        "UPDATE jobs SET risk_why = '只改一段查詢', know = 'some', depth = 'gist', version = version + 1 \
         WHERE id = ?1",
        [id],
    );
    let same = untouched(&w, id, q);

    let new = opened(repick_later(&w, id, q, "b", "a"));
    assert_ne!(new, id);
    same(&w);
    let r = now(&w, new);
    assert!(
        matches!(r.row.job.status, Status::Running { step: 0, .. }),
        "要馬上開始：{:?}",
        r.row.job.status
    );
    assert_eq!(r.row.title, format!("{TITLE}｜改成「全通路週榜」"));
    let sql = "SELECT project, stream, risk_why, know, depth, came_from, purpose, about FROM jobs WHERE id = ?1";
    type Cols = (
        String,
        Option<String>,
        Option<String>,
        Option<String>,
        Option<String>,
        Option<i64>,
        Option<String>,
        Option<String>,
    );
    let cols = |job: JobId| -> Cols {
        w.sql
            .query_row(sql, [job], |r| {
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
            .unwrap()
    };
    let (old, got) = (cols(id), cols(new));
    assert_eq!(got.0, old.0, "專案");
    assert_eq!(got.1, old.1, "主線");
    assert_eq!(got.2.as_deref(), Some("只改一段查詢"), "風險理由");
    assert_eq!((got.3, got.4), (old.3, old.4), "要懂到多深");
    assert_eq!(got.5, None, "不記成從原本那件重新開啟的");
    assert_eq!(
        got.6.as_deref(),
        Some("把「「暢銷」照哪一個榜算？」改成照「全通路週榜」")
    );
    let want = format!(
        "工作 {id}「搜尋結果標出暢銷榜的書」已經合併。做到一半 AI 問「「暢銷」照哪一個榜算？」，\
         當時照「這家門市近 30 天賣最多的」做了；你合併後改成「全通路週榜」。要重做：抓榜單那段。\
         原本的改動已經在 main 上，這件在上面改。"
    );
    assert_eq!(got.7.as_deref(), Some(want.as_str()));
    let later: Vec<Note> = (notes(&w, new).into_iter())
        .filter(|n| matches!(n, Note::RepickedLater { .. }))
        .collect();
    assert_eq!(
        later,
        [Note::RepickedLater {
            from: id,
            question: q,
            text: ASKED.to_string(),
            was: "這家門市近 30 天賣最多的".to_string(),
            now: "全通路週榜".to_string(),
            now_key: "b".to_string(),
        }]
    );
}

/// 已另開：選一樣的回同一件；那件還在做時選別的不收；那件放棄後被〔重新開啟〕另開的仍算同一件；都放棄了又能另開。
/// 拿掉 `fixed_for` 往下找 `came_from` 那段，「重新開啟另開的仍算」那行會紅。
#[test]
fn a_question_already_fixed_elsewhere_goes_back_to_that_job() {
    let mut w = World::empty("repick_later_fixed");
    let (id, q) = ended(&mut w, "已合併", TABLE);
    let same = untouched(&w, id, q);
    let new = opened(repick_later(&w, id, q, "b", "a"));
    let count = jobs(&w);

    assert_eq!(opened(repick_later(&w, id, q, "b", "a")), new, "連按兩下");
    assert_eq!(jobs(&w), count);
    let why = refused(repick_later(&w, id, q, "c", "a"));
    assert_eq!(
        why,
        format!("{new} 仍在依「全通路週榜」修改，請待其完成或放棄後再變更")
    );
    assert_eq!(jobs(&w), count);

    // 新那件放棄、重新開啟另開一件：仍算同一件，選別的照樣不收。
    drop_job(&w, new);
    let seen = now(&w, new).row.version;
    let again = match w.h.reopen(ReopenAct {
        job: new,
        actor: Actor::Web { seen },
    }) {
        Ok(Reopening::Done(d)) => d.job,
        other => panic!("重新開啟沒開成：{other:?}"),
    };
    assert_ne!(again, new);
    assert_eq!(opened(repick_later(&w, id, q, "b", "a")), again);
    assert!(refused(repick_later(&w, id, q, "c", "a")).contains("仍在依「全通路週榜」修改"));

    // 都放棄了：原本那件又能另開。
    drop_job(&w, again);
    let third = opened(repick_later(&w, id, q, "c", "a"));
    assert!(third != new && third != again);
    same(&w);
}

/// 另開的那件做完了：選一樣的不收，選第三個照常另開。
#[test]
fn after_the_new_job_is_done_another_option_opens_again() {
    let mut w = World::empty("repick_later_done");
    let (id, q) = ended(&mut w, "已合併", TABLE);
    let new = opened(repick_later(&w, id, q, "b", "a"));
    finish(&w, new);
    assert!(matches!(status(&w, new), Status::Done));
    assert_eq!(
        refused(repick_later(&w, id, q, "b", "a")),
        "已依「全通路週榜」完成"
    );
    let third = opened(repick_later(&w, id, q, "c", "a"));
    assert_ne!(third, new);
}

/// 不收的什麼都沒寫：畫面過期、同一個、不在選項、別件的題、不是照建議答的、帶去向的、還沒合併、
/// 放棄而沒合併過、步驟表改版的工作；〔確定改選〕碰到已合併的也不收。
#[test]
fn refused_repicks_later_write_nothing() {
    let mut w = World::empty("repick_later_refused");
    let (id, q) = ended(&mut w, "已合併", TABLE);
    let same = untouched(&w, id, q);
    let count = jobs(&w);
    let not_now = |r: Result<Reopening, StoreError>| {
        assert!(
            matches!(r, Err(StoreError::Refused(Refusal::NotNow))),
            "{r:?}"
        );
    };
    assert!(matches!(
        repick_later(&w, id, q, "b", "b"),
        Err(StoreError::Stale { .. })
    ));
    not_now(repick_later(&w, id, q, "a", "a"));
    not_now(repick_later(&w, id, q, "z", "a"));
    assert_eq!(
        refused(repick_later(&w, id, q, "d", "a")),
        foreman::store::picks::GOES_LATER
    );
    // 〔確定改選〕不收已合併的：要另開一件。
    let r = w.h.question(QuestionWrite::Repick {
        job: id,
        question: q,
        key: "b".to_string(),
        now_key: "a".to_string(),
    });
    assert!(
        matches!(r, Err(StoreError::Refused(Refusal::NotNow))),
        "{r:?}"
    );

    // 還在做的：走〔確定改選〕，這裡不收；別件的題也不收。
    let going = w.open("還在做", "還在做", TABLE, true);
    to_code(&w, going);
    let open = ask(&w, going);
    due(&w, going, open);
    not_now(repick_later(&w, going, open, "b", "a"));
    not_now(repick_later(&w, going, q, "b", "a"));

    // 使用者自己答的：不是 AI 先選的。
    w.exec(
        "UPDATE questions SET answered_as = 'chosen' WHERE id = ?1",
        [open],
    );
    not_now(repick_later(&w, going, open, "b", "a"));

    // 放棄而沒合併過：要做請按〔重新開啟〕。
    let (gone, gq) = {
        let id = w.open("放棄", TITLE, TABLE, true);
        to_code(&w, id);
        let q = ask(&w, id);
        due(&w, id, q);
        drop_job(&w, id);
        (id, q)
    };
    assert_eq!(
        refused(repick_later(&w, gone, gq, "b", "a")),
        foreman::store::picks::DROPPED
    );

    // 步驟表改版的工作：跟〔重新開啟〕一樣不另開。
    w.exec(
        "INSERT INTO upgrades (job_id, table_name, to_version, at) VALUES (?1, 'repick-later', 2, 1)",
        [id],
    );
    assert_eq!(
        refused(repick_later(&w, id, q, "b", "a")),
        "此為步驟表更新工作，變更選項不會另建工作"
    );
    w.exec("DELETE FROM upgrades WHERE job_id = ?1", [id]);

    assert_eq!(jobs(&w), count + 2, "只多了測試自己開的兩件");
    same(&w);
}

/// 同一題 AI 在實作那格問過兩次、都當場照建議答掉，合併後改選：較舊那筆不開（改最新那筆），最新那筆照開
/// （拿掉 `repick_at` 擋較舊那筆那道，兩筆會各開一件，「選一樣的回那件」就失效）。
#[test]
fn only_the_latest_copy_of_a_question_opens_a_new_job() {
    let mut w = World::empty("repick_later_latest");
    w.publish(snapshot_of(TABLE, "做一件事"));
    let id = w.open("問兩次", TITLE, TABLE, true);
    to_code(&w, id);
    let old = ask(&w, id);
    let new = ask(&w, id);
    assert_ne!(old, new);
    finish(&w, id);
    w.sql
        .execute("UPDATE prs SET state = 'merged' WHERE job_id = ?1", [id])
        .unwrap();
    let count = jobs(&w);
    assert_eq!(
        refused(repick_later(&w, id, old, "b", "a")),
        foreman::store::picks::NEWER
    );
    assert_eq!(jobs(&w), count, "較舊那筆沒開");
    let opened_job = opened(repick_later(&w, id, new, "b", "a"));
    assert_ne!(opened_job, id);
    assert_eq!(jobs(&w), count + 1);
}

/// 做完、沒有 PR 的：說明寫「已經做完」、不寫「已經在 main 上」；太長的標題截原標題那段、加「…」。
#[test]
fn a_done_job_without_a_pr_says_done_and_long_titles_are_cut() {
    let mut w = World::empty("repick_later_report");
    let (id, q) = ended(&mut w, "量測", REPORT);
    assert!(matches!(status(&w, id), Status::Done));
    let new = opened(repick_later(&w, id, q, "b", "a"));
    let about: String = w
        .sql
        .query_row("SELECT about FROM jobs WHERE id = ?1", [new], |r| r.get(0))
        .unwrap();
    assert!(about.contains("已經做完。"), "{about}");
    assert!(about.contains("你之後改成「全通路週榜」"), "{about}");
    assert!(!about.contains("main"), "{about}");

    let long = "很長".repeat(60);
    let lid = w.open("很長", &long, REPORT, true);
    to_code(&w, lid);
    let lq = ask(&w, lid);
    due(&w, lid, lq);
    finish(&w, lid);
    let cut = opened(repick_later(&w, lid, lq, "b", "a"));
    let title = now(&w, cut).row.title;
    assert_eq!(title.chars().count(), 100, "{title}");
    assert!(title.ends_with("…｜改成「全通路週榜」"), "{title}");
}

fn about(w: &World, id: JobId) -> String {
    let sql = "SELECT about FROM jobs WHERE id = ?1";
    w.sql.query_row(sql, [id], |r| r.get(0)).unwrap()
}

/// 另開的那件放棄後，巡查替它開了補答（`came_from` 也指著它）：補答不是改選的重做，原本那件照樣能另開。
/// 拿掉 `fixed_for` 往下找時「只認〔重新開啟〕開的」那道，這支會紅。
#[test]
fn a_prevent_ask_on_the_dropped_one_is_not_the_redo() {
    let mut w = World::empty("repick_later_ask");
    let (id, q) = ended(&mut w, "已合併", TABLE);
    let new = opened(repick_later(&w, id, q, "b", "a"));
    drop_job(&w, new);
    let snap = snapshot_of(ASK_TABLE, "補問");
    w.publish(snap.clone());
    let ask = (w.h.open_ask(new, snap).unwrap()).expect("放棄的那件欠答，要開得出補答");
    let sql = "SELECT came_from FROM jobs WHERE id = ?1";
    let came: Option<JobId> = w.sql.query_row(sql, [ask], |r| r.get(0)).unwrap();
    assert_eq!(came, Some(new), "補答也填 came_from，這支才測得到");

    let other = opened(repick_later(&w, id, q, "c", "a"));
    assert!(other != new && other != ask, "選別的要另開，不被補答擋住");
    assert_eq!(opened(repick_later(&w, id, q, "c", "a")), other, "連按兩下");
}

/// 合併前用〔確定改選〕把 a 改成 b，合併後再改成 c：說明與紀錄寫的「當時」是合併時的 b。
#[test]
fn repicked_before_merge_then_later_starts_from_what_was_merged() {
    let mut w = World::empty("repick_later_twice");
    w.publish(snapshot_of(TABLE, "做一件事"));
    let id = w.open("已合併", TITLE, TABLE, true);
    to_code(&w, id);
    let q = ask(&w, id);
    due(&w, id, q);
    w.h.question(QuestionWrite::Repick {
        job: id,
        question: q,
        key: "b".to_string(),
        now_key: "a".to_string(),
    })
    .unwrap();
    finish(&w, id);
    w.exec("UPDATE prs SET state = 'merged' WHERE job_id = ?1", [id]);

    let new = opened(repick_later(&w, id, q, "c", "b"));
    let about = about(&w, new);
    assert!(
        about.contains("當時照「全通路週榜」做了；你合併後改成「出版社給的榜」"),
        "{about}"
    );
    let was = (notes(&w, new).into_iter()).find_map(|n| match n {
        Note::RepickedLater { was, .. } => Some(was),
        _ => None,
    });
    assert_eq!(was.as_deref(), Some("全通路週榜"));
}

/// 停在收尾那關、沒有 PR 的：說明寫「已經收尾」，不寫「已經在 main 上」。
#[test]
fn a_job_wrapping_up_says_wrapped() {
    let mut w = World::empty("repick_later_wrap");
    w.publish(snapshot_of(WRAPS, "做一件事"));
    let id = w.open("收尾", TITLE, WRAPS, true);
    to_code(&w, id);
    let q = ask(&w, id);
    due(&w, id, q);
    if let Status::Ready { .. } = status(&w, id) {
        w.event(id, Event::Next, Actor::Program);
    }
    // 交一件要使用者處理的剩事，才會停在收尾。
    let said = Said::Gave(Gave {
        leftovers: Some(vec![left("榜單說明要不要改", "you", "你看過再決定")]),
        prevent: Some(Box::new(store_common::no_lesson())),
        ..Gave::default()
    });
    let event = Event::Passed {
        run: w.run(id),
        facts: BTreeMap::new(),
        children: None,
        report: Report::default(),
    };
    w.h.apply(Act {
        said: Some(said),
        ..Act::new(id, event, Actor::Program)
    })
    .unwrap();
    if let Status::Ready { .. } = status(&w, id) {
        w.event(id, Event::Next, Actor::Program);
    }
    assert!(
        matches!(
            status(&w, id),
            Status::WaitingYou {
                why: Why::WrapUp,
                ..
            }
        ),
        "{:?}",
        status(&w, id)
    );
    let new = opened(repick_later(&w, id, q, "b", "a"));
    let about = about(&w, new);
    assert!(about.contains("已經收尾。"), "{about}");
    assert!(about.contains("你之後改成「全通路週榜」"), "{about}");
    assert!(!about.contains("main"), "{about}");
}

/// 原本那件沒寫風險理由、照那張表風險低會跳過核准計畫：新那件補一句「風險沿用原工作」才開得成。
/// 拿掉 `copy_new` 碰到 `NoRiskWhy` 時補 `risk_note` 那段，這支會紅（開不成）；改掉那句的字也會紅。
#[test]
fn a_job_without_a_risk_reason_gets_one_written() {
    let mut w = World::empty("repick_later_risk");
    w.publish(snapshot_of(RISKY, "做一件事"));
    let id = w.open_with("風險低", TITLE, RISKY, true, |job| {
        job.given
            .insert("risk".to_string(), Fact::Str("low".to_string()));
        job.brief.risk_why = Words::new("只改一段查詢");
    });
    to_code(&w, id);
    let q = ask(&w, id);
    due(&w, id, q);
    finish(&w, id);
    // 以前開的工作沒有這一格：那時的表不會跳過核准。
    w.exec(
        "UPDATE jobs SET risk_why = NULL, version = version + 1 WHERE id = ?1",
        [id],
    );

    let new = opened(repick_later(&w, id, q, "b", "a"));
    let sql = "SELECT risk_why FROM jobs WHERE id = ?1";
    let why: Option<String> = w.sql.query_row(sql, [new], |r| r.get(0)).unwrap();
    assert_eq!(
        why.as_deref(),
        Some(format!("合併後變更選項另建 #{id}，風險沿用原工作").as_str())
    );
}

/// 選項文字帶換行、很長：新標題壓成一行、選項那段截到一半長，原標題還看得到，總長不超過 100 字。
#[test]
fn option_text_with_newlines_or_too_long_keeps_the_title_one_line() {
    let cases = [
        (
            "換行",
            "全通路\n  週榜 ".to_string(),
            format!("{TITLE}｜改成「全通路 週榜」"),
        ),
        (
            "看不見的字",
            "全通路\u{200b}週榜\u{202e}".to_string(),
            format!("{TITLE}｜改成「全通路 週榜」"),
        ),
        (
            "很長",
            "長".repeat(150),
            format!("{TITLE}｜改成「{}…」", "長".repeat(49)),
        ),
    ];
    for (key, text, want) in cases {
        let mut w = World::empty(&format!("repick_later_title_{key}"));
        w.publish(snapshot_of(REPORT, "做一件事"));
        let id = w.open("量測", TITLE, REPORT, true);
        to_code(&w, id);
        let mut said = question();
        said.options[1].text = text;
        let q = ask_said(&w, id, said);
        due(&w, id, q);
        finish(&w, id);
        let title = now(&w, opened(repick_later(&w, id, q, "b", "a"))).row.title;
        assert_eq!(title, want, "{key}");
        assert!(title.chars().count() <= 100, "{key}：{title}");
    }
}

/// 合併那格過了、收尾時被併進別件：改選不另開，請他到那件改；什麼都沒寫。
/// 拿掉 `copyable` 的併進別件那道，這支會紅（會另開一件）。
#[test]
fn merged_into_another_while_wrapping_is_refused() {
    let mut w = World::empty("repick_later_merged_into");
    w.publish(snapshot_of(TABLE, "做一件事"));
    let into = w.open("留下的", "留下的那件", TABLE, false);
    let id = w.open("收尾中", TITLE, TABLE, true);
    to_code(&w, id);
    let q = ask(&w, id);
    due(&w, id, q);
    to_wrap(&w, id);
    w.exec("UPDATE prs SET state = 'merged' WHERE job_id = ?1", [id]);
    store_common::move_to(&w.h, id, Move::MergeInto { into }, Actor::Program).unwrap();
    let same = untouched(&w, id, q);
    let count = jobs(&w);
    assert_eq!(
        refused(repick_later(&w, id, q, "b", "a")),
        "此工作已併入其他工作，請至該工作修改"
    );
    assert_eq!(jobs(&w), count);
    same(&w);
}
