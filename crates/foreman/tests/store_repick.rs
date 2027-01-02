//! 改選一題（`QuestionWrite::Repick`）：照預設答掉的題換一個答案，工作回到問那題的那一格重做，或只換答案。
//!
//! 邊界：真的資料檔與寫入的執行緒，AI 與程式格子的結果由測試交；判斷能不能改的那支（`picks::where_to`）逐列在
//! `store_picks.rs`，這裡只走寫入。
//! 1. 回到問那題的那一格：在跑的叫停、那次收成 halted、資料檔那列與歷史兩筆；改第二次 `was` 留第一次的。
//! 2. 只記兩種：同一次執行還有別題沒答、被退回到問那題之前；都不送 `Redo`、狀態不動。
//! 3. 不收的：畫面過期、同一個答案、不在選項、別件的題、沒照預設答過、暫停中、一般入口直接送 `Redo`；什麼都沒寫。
//! 4. 選到帶去向的：回到那一格時照去向做、還沒輪到時立刻照做；照做被擋整筆不寫。
//! 5. 停在合併那關、合併那格出錯、合併那格不過：〔做到好〕收回；別的格子不收回；按過〔合併〕之後改選，那一下不算了。
//! 6. 改選過的同一題 AI 又問：照你改選的答（沿用），另一題照建議答。
//! 7. 接手看的「你說過的話」與合併前那段都收到「問「…」，答「…」」。
//! 8. 派工單「AI 先替使用者選的」那段讀到的：照建議的、改選過的；問那題那次進格的不列。
//! 9. 改選沿用你之前選的那題：給 AI 的那句與派工單那段不把你之前選的寫成 AI 的建議。
//! 10. 又問同一題還在等：較舊那列在後面的格子、工作退回前面又問同一題停著等你，舊那列不給改，答完新那題也一樣（改最新那筆）。
//!
//! 保護不到：那段印成什麼字（`prompt_parts.rs`）、真的走一遍時每一格都帶（`picks_flow.rs`）；畫面（這張還沒有，面板與〔改選〕按鈕另一張做，測試跟著放 `web/tests/`）。
#![allow(clippy::unwrap_used, clippy::expect_used)]

mod store_common;
mod web_store;

use foreman::store::said::{Gave, Goes, Said, SaidOption, SaidQuestion};
use foreman::store::{
    Act, Actor, Check, JobId, Millis, PrSaid, QuestionDone, QuestionWrite, Readable, Shelf,
    StoreError,
};
use foreman_core::criteria::Report;
use foreman_core::decide::{Effect, Event, Note, Refusal, Status, Why};
use foreman_core::place::Place;
use std::collections::BTreeMap;
use store_common::readable;
use web_store::{World, ago};

/// 寫計畫 → 實作（在這裡問）→ 推 → 審程式（不過退回寫計畫）→ 合併那關 → 合併 → 收尾。
const TABLE: &str = r#"format = 5
name = "repick"
title = "改選走一遍"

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
id = "review"
kind = "ai"
prompt = "p/a.md"
on_fail = { back_to = "plan", max = 1 }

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

const CODE: usize = 1;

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

fn option(key: &str, goes: Option<Goes>) -> SaidOption {
    SaidOption {
        key: key.to_string(),
        text: format!("選 {key}"),
        outcome: format!("做 {key}"),
        recommended: key == "a",
        goes,
    }
}

/// 退得掉、不用你動手、建議 a：交出來當場照 a 答掉。`c` 帶去向（有給的話）。
fn question(text: &str, goes: Option<Goes>) -> SaidQuestion {
    let mut options = vec![option("a", None), option("b", None)];
    if let Some(g) = goes {
        options.push(option("c", Some(g)));
    }
    SaidQuestion {
        text: text.to_string(),
        context: None,
        options,
        default: "a".to_string(),
        due_hours: 24,
        undoable: true,
        needs_you: Some(false),
        why: Some("店員每天看的就是這個".to_string()),
        redo: Some("抓榜單那段".to_string()),
    }
}

/// 同 `question`，但要你動手：交出來停著等你答。
fn yours(text: &str) -> SaidQuestion {
    SaidQuestion {
        needs_you: Some(true),
        ..question(text, None)
    }
}

/// 在網頁上選 `key` 答掉還在等的那題。
fn choose(w: &World, id: JobId, question: i64, key: &str) {
    w.h.question(QuestionWrite::Answer(foreman::store::Answer {
        job: id,
        question,
        key: key.to_string(),
        how: foreman::store::AnswerHow::Chosen(foreman::store::By::Web),
        text: None,
    }))
    .unwrap();
}

/// 在跑的那格問這幾題，回題目的編號。
fn ask(w: &World, id: JobId, questions: Vec<SaidQuestion>) -> Vec<i64> {
    let count = u32::try_from(questions.len()).unwrap();
    let run = w.run(id);
    let said = Said::Gave(Gave {
        questions,
        ..Gave::default()
    });
    w.h.apply(Act {
        said: Some(said),
        ..Act::new(id, Event::Asked { run, count }, Actor::Program)
    })
    .unwrap();
    let sql = "SELECT id FROM questions WHERE job_id = ?1 AND run = ?2 ORDER BY id";
    let mut q = w.sql.prepare(sql).unwrap();
    q.query_map((id, i64::try_from(run).unwrap()), |r| r.get(0))
        .unwrap()
        .map(Result::unwrap)
        .collect()
}

/// 期限過了，程式照建議答：時鐘撥到那題期限後一分鐘（之後的寫入都在這之後）。
fn due(w: &World, id: JobId, question: i64) -> QuestionDone {
    let sql = "SELECT due_at FROM questions WHERE id = ?1";
    let due_at: Millis = w.sql.query_row(sql, [question], |r| r.get(0)).unwrap();
    let minutes = (ago(0) - due_at) / 60_000 - 1;
    w.at(minutes);
    let now = ago(minutes);
    w.h.question(QuestionWrite::Due {
        job: id,
        question,
        now,
    })
    .unwrap()
}

fn repick(w: &World, id: JobId, question: i64, key: &str, seen: &str) -> Result<(), StoreError> {
    w.h.question(QuestionWrite::Repick {
        job: id,
        question,
        key: key.to_string(),
        now_key: seen.to_string(),
    })
    .map(|_| ())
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

/// 在跑的那格交「過」；推那格帶 PR。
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

/// 停在 Ready 的叫起來、在跑的交過，走到 `until` 那格（在跑或停著）。
fn go(w: &World, id: JobId, until: &str) {
    for _ in 0..20 {
        match status(w, id) {
            Status::Ready { .. } => w.event(id, Event::Next, Actor::Program),
            Status::Running { .. } if step(w, id) != until => pass(w, id),
            _ => return,
        }
        if step(w, id) == until && !matches!(status(w, id), Status::Ready { .. }) {
            return;
        }
    }
    panic!("走了 20 格還沒到 {until}");
}

/// 開一件、在實作那格問一題（當場照建議 a 答掉；`due` 只剩撥時鐘）、走到 `until`。
fn asked(w: &mut World, key: &'static str, goes: Option<Goes>, until: &str) -> (JobId, i64) {
    let id = w.open(key, "搜尋結果標出暢銷榜的書", TABLE, true);
    go(w, id, "code");
    let q = ask(w, id, vec![question("「暢銷」照哪一個榜算？", goes)])[0];
    due(w, id, q);
    go(w, id, until);
    (id, q)
}

type QRow = (String, String, Option<String>, Option<String>);

fn row(w: &World, q: i64) -> QRow {
    let sql = "SELECT answer, answered_as, answered_by, was FROM questions WHERE id = ?1";
    w.sql
        .query_row(sql, [q], |r| {
            Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?))
        })
        .unwrap()
}

fn notes(w: &World, id: JobId) -> Vec<Note> {
    (w.reader.history(id).unwrap().into_iter())
        .map(|h| h.note)
        .collect()
}

fn redone(w: &World, id: JobId) -> Vec<(usize, usize)> {
    (notes(w, id).into_iter())
        .filter_map(|n| match n {
            Note::Redone { step, to } => Some((step, to)),
            _ => None,
        })
        .collect()
}

fn run_result(w: &World, id: JobId, run: u64) -> Option<String> {
    let sql = "SELECT result FROM runs WHERE job_id = ?1 AND run = ?2";
    let run = i64::try_from(run).unwrap();
    w.sql.query_row(sql, (id, run), |r| r.get(0)).unwrap()
}

fn given(w: &World, id: JobId, what: &str) -> Option<bool> {
    let sql = "SELECT max(given) FROM grants WHERE job_id = ?1 AND what = ?2";
    w.sql.query_row(sql, (id, what), |r| r.get(0)).unwrap()
}

fn tick_through(w: &World, id: JobId) {
    w.exec(
        "INSERT OR REPLACE INTO grants (job_id, what, given, head, actor, at) VALUES (?1, 'through', 1, NULL, 'web', 1)",
        [id],
    );
}

/// 審程式那格在跑時改選：那次叫停、收成 halted，回到實作；寫改選的是網頁；改第二次 `was` 留 AI 原本建議的。
/// 拿掉 `decide.rs` `redo()` 的 `Note::Redone` 這支會紅。
#[test]
fn repicking_goes_back_to_the_step_that_asked_and_stops_the_running_one() {
    let mut w = World::empty("repick_back");
    let (id, q) = asked(&mut w, "審程式時改", None, "review");
    let review_run = w.run(id);
    let review = 3;
    assert_eq!(
        row(&w, q),
        (
            "a".to_string(),
            "default".to_string(),
            Some("program".to_string()),
            None
        )
    );

    repick(&w, id, q, "b", "a").unwrap();
    // 同一筆就排好下一次執行（舊的那次停完，派工那層才真的叫 AI）。
    assert!(matches!(status(&w, id), Status::Running { step: CODE, run } if run > review_run));
    assert_eq!(
        row(&w, q),
        (
            "b".to_string(),
            "chosen".to_string(),
            Some("web".to_string()),
            Some("a".to_string())
        )
    );
    assert_eq!(redone(&w, id), [(review, CODE)]);
    let answered: Vec<Note> = (notes(&w, id).into_iter())
        .filter(|n| matches!(n, Note::QuestionAnswered { how, .. } if how == "chosen"))
        .collect();
    assert_eq!(
        answered,
        [Note::QuestionAnswered {
            question: q,
            text: "「暢銷」照哪一個榜算？".to_string(),
            key: "b".to_string(),
            picked: "選 b".to_string(),
            how: "chosen".to_string(),
            was: Some("選 a".to_string()),
        }]
    );
    let stops: Vec<u64> = (w.reader.open_effects().unwrap().into_iter())
        .filter_map(|e| match e.effect {
            Ok(Effect::Stop { run, .. }) if e.job == id => Some(run),
            _ => None,
        })
        .collect();
    assert_eq!(stops, [review_run]);
    assert_eq!(run_result(&w, id, review_run).as_deref(), Some("halted"));
    // 給回到的那一格的一句：題目、改成什麼、原本是什麼、要重做哪一段。
    let feedback = now(&w, id).row.job.feedback;
    let said = (feedback.iter().find(|f| f.from == CODE))
        .map(|f| f.reason.clone())
        .unwrap_or_default();
    assert!(said.contains("「暢銷」照哪一個榜算？") && said.contains("選 b"));
    assert!(
        said.contains("選 a") && said.contains("抓榜單那段"),
        "{said}"
    );

    // 實作那格在跑時再改回 a：`was` 照留第一次的，歷史記這次改之前的字。
    repick(&w, id, q, "a", "b").unwrap();
    assert_eq!(row(&w, q).3.as_deref(), Some("a"));
    assert_eq!(row(&w, q).0, "a");
    assert!(notes(&w, id).iter().any(|n| matches!(
        n,
        Note::QuestionAnswered { was: Some(was), key, .. } if was == "選 b" && key == "a"
    )));
    assert_eq!(redone(&w, id), [(review, CODE), (CODE, CODE)]);
    // 給 AI 的那句比的是 AI 原本的建議，不是上一次改選的：改回 a 就寫改回原本的建議。
    let feedback = now(&w, id).row.job.feedback;
    let said = (feedback.iter().find(|f| f.from == CODE))
        .map(|f| f.reason.clone())
        .unwrap_or_default();
    assert!(said.contains("改回你原本建議的「選 a」"), "{said}");
    assert!(!said.contains("原本照你的建議是「選 b」"), "{said}");
}

/// 同一次執行還有別題沒答：直接換答案，不叫停、不回頭；另一題答完那次才換編號接著做。
/// 被退回到問那題之前：也只換答案，走到那一格時派工單帶。
#[test]
fn repicking_only_records_when_the_ai_has_not_used_the_answer_yet() {
    let mut w = World::empty("repick_keep");
    let id = w.open("同一次", "兩題", TABLE, true);
    go(&w, id, "code");
    let run = w.run(id);
    // 第一題當場照建議答掉，第二題要你動手、停著等。
    let qs = ask(&w, id, vec![question("第一題", None), yours("第二題")]);
    repick(&w, id, qs[0], "b", "a").unwrap();
    assert_eq!(status(&w, id), Status::Running { step: CODE, run });
    assert!(redone(&w, id).is_empty());
    assert_eq!(row(&w, qs[0]).0, "b");
    choose(&w, id, qs[1], "a");
    assert!(matches!(status(&w, id), Status::Running { step: CODE, run: r } if r > run));
    assert_eq!(row(&w, qs[0]).0, "b", "另一題答完不會蓋回預設");

    // 審程式不過退回寫計畫：現在在問那題之前。
    let (id, q) = asked(&mut w, "還沒輪到", None, "review");
    let run = w.run(id);
    let reason = "計畫漏了一段".to_string();
    w.event(id, Event::Failed { run, reason }, Actor::Program);
    go(&w, id, "plan");
    assert_eq!(step(&w, id), "plan");
    let before = status(&w, id);
    repick(&w, id, q, "b", "a").unwrap();
    assert_eq!(status(&w, id), before);
    assert!(redone(&w, id).is_empty());
    assert_eq!(row(&w, q).0, "b");
}

/// 不收的：什麼都沒寫（答案、歷史、版本號都沒變）。
#[test]
fn refused_repicks_write_nothing() {
    let mut w = World::empty("repick_refused");
    let (id, q) = asked(&mut w, "不收", None, "review");
    let other = w.open("別件", "別件", TABLE, true);
    go(&w, other, "code");
    let open = ask(&w, other, vec![yours("還沒答")])[0];
    let version = now(&w, id).row.version;
    let history = notes(&w, id).len();
    let not_now = |r: Result<(), StoreError>| {
        assert!(
            matches!(r, Err(StoreError::Refused(Refusal::NotNow))),
            "{r:?}"
        );
    };
    assert!(matches!(
        repick(&w, id, q, "b", "b"),
        Err(StoreError::Stale { .. })
    ));
    not_now(repick(&w, id, q, "a", "a"));
    not_now(repick(&w, id, q, "z", "a"));
    not_now(repick(&w, other, q, "b", "a"));
    not_now(repick(&w, other, open, "b", "a"));
    // 一般入口直接送：不經過能不能改，一律不收。
    let event = Event::Redo {
        to: CODE,
        note: "改".to_string(),
    };
    let seen = now(&w, id).row.version;
    not_now(
        w.h.apply(Act::new(id, event, Actor::Web { seen }))
            .map(|_| ()),
    );
    assert_eq!(now(&w, id).row.version, version);
    assert_eq!(notes(&w, id).len(), history);
    assert_eq!(row(&w, q).0, "a");

    // 網頁答過的（不是照預設）：沒有照建議做掉，不在這裡改。
    due(&w, other, open);
    w.exec(
        "UPDATE questions SET answered_as = 'chosen' WHERE id = ?1",
        [open],
    );
    not_now(repick(&w, other, open, "b", "a"));

    // 暫停中：先恢復再改。
    w.shelve(id, Shelf::Paused);
    not_now(repick(&w, id, q, "b", "a"));
    assert_eq!(row(&w, q).0, "a");
}

/// 選到帶去向的：回到那一格的同一筆照去向做；還沒輪到的立刻照做；照做被擋整筆不寫、答案不變。
#[test]
fn an_answer_that_carries_a_way_is_followed_in_the_same_write() {
    let mut w = World::empty("repick_goes");
    let (id, q) = asked(&mut w, "暫停", Some(Goes::Pause), "review");
    repick(&w, id, q, "c", "a").unwrap();
    assert_eq!(now(&w, id).row.place, Place::Paused);
    assert_eq!(redone(&w, id).len(), 1);

    let (id, q) = asked(&mut w, "還沒輪到就暫停", Some(Goes::Pause), "review");
    let run = w.run(id);
    let reason = "計畫漏了一段".to_string();
    w.event(id, Event::Failed { run, reason }, Actor::Program);
    repick(&w, id, q, "c", "a").unwrap();
    assert_eq!(
        now(&w, id).row.place,
        Place::Paused,
        "等走到實作就永遠不做了"
    );
    assert!(redone(&w, id).is_empty());

    let wait = w.open("等的那件", "等的那件", TABLE, false);
    let (id, q) = asked(&mut w, "等另一件", Some(Goes::Job { job: wait }), "review");
    repick(&w, id, q, "c", "a").unwrap();
    let sql = "SELECT on_job FROM waits WHERE job_id = ?1";
    let on: Option<i64> = w.sql.query_row(sql, [id], |r| r.get(0)).unwrap();
    assert_eq!(on, Some(wait));

    let date = Goes::Date {
        date: "下週找一天".to_string(),
    };
    let (id, q) = asked(&mut w, "讀不懂的日子", Some(date), "review");
    let version = now(&w, id).row.version;
    let r = repick(&w, id, q, "c", "a");
    assert!(matches!(r, Err(StoreError::WaitRefused { .. })), "{r:?}");
    assert_eq!(row(&w, q).0, "a");
    assert_eq!(now(&w, id).row.version, version);
    assert!(matches!(status(&w, id), Status::Running { .. }));
}

/// 停在合併那關、合併那格出錯、合併那格不過時改選：〔做到好〕收回，跟在合併那關退回一樣。別的格子不收回。
/// 拿掉 `grant.rs` `sent_back` 的 `Event::Redo` 那兩行這支會紅。
#[test]
fn repicking_at_the_merge_takes_back_through() {
    let mut w = World::empty("repick_through");
    let off = Note::Granted {
        what: "through".to_string(),
        on: false,
        label: None,
    };
    let stuck = |w: &World, id: JobId, how: &str| {
        let run = w.run(id);
        let reason = "GitHub 連不上".to_string();
        let event = match how {
            "broken" => Event::Broken { run, reason },
            _ => Event::Failed { run, reason },
        };
        w.event(id, event, Actor::Program);
    };
    for how in ["gate", "broken", "failed"] {
        let key: &'static str = match how {
            "gate" => "合併那關",
            "broken" => "合併那格出錯",
            _ => "合併那格不過",
        };
        let (id, q) = asked(&mut w, key, None, "merge");
        assert!(matches!(
            status(&w, id),
            Status::WaitingYou { why: Why::Gate, .. }
        ));
        if how != "gate" {
            let seen = now(&w, id).row.version;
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
            assert_eq!(step(&w, id), "land");
            stuck(&w, id, how);
        }
        tick_through(&w, id);
        repick(&w, id, q, "b", "a").unwrap();
        assert_eq!(given(&w, id, "through"), Some(false), "{how}");
        assert!(notes(&w, id).contains(&off), "{how}");
        assert_eq!(step(&w, id), "code", "{how}");
    }

    // 審程式那格在跑時改選：不是在合併，不收回。
    let (id, q) = asked(&mut w, "審程式時", None, "review");
    tick_through(&w, id);
    repick(&w, id, q, "b", "a").unwrap();
    assert_eq!(given(&w, id, "through"), Some(true));
    assert!(!notes(&w, id).contains(&off));
}

/// 按過〔合併〕之後、合併那格出錯時改選：那一下不算了，下次走到合併要再按。拿掉 `pressed_head` 的 `'redone'` 會紅。
#[test]
fn repicking_after_pressing_merge_takes_the_press_back() {
    let mut w = World::empty("repick_pressed");
    let (id, q) = asked(&mut w, "按過合併", None, "merge");
    let run = w.run(id);
    let seen = now(&w, id).row.version;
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
    assert_eq!(w.reader.pressed_head(id).unwrap().as_deref(), Some("a1"));
    let run = w.run(id);
    let reason = "GitHub 連不上".to_string();
    w.event(id, Event::Broken { run, reason }, Actor::Program);
    repick(&w, id, q, "b", "a").unwrap();
    assert_eq!(w.reader.pressed_head(id).unwrap(), None);
}

/// 改選過的同一題 AI 又一字不差問回來：照你改選的字答（沿用，記從哪一題來），另一題照建議答，AI 接著做。
/// 拿掉 `go_on` 認網頁改選過的那列（`answered_by IN ('web', 'cli')`）會紅。
#[test]
fn the_same_question_asked_again_after_a_repick_keeps_your_pick() {
    let mut w = World::empty("repick_again");
    let (id, q) = asked(&mut w, "又問", None, "review");
    repick(&w, id, q, "b", "a").unwrap();
    go(&w, id, "code");
    let run = w.run(id);
    let again = ask(
        &w,
        id,
        vec![
            question("「暢銷」照哪一個榜算？", None),
            question("別的題", None),
        ],
    );
    let got = |q: i64| -> (Option<String>, Option<i64>) {
        let sql = "SELECT answer, kept_from FROM questions WHERE id = ?1";
        w.sql
            .query_row(sql, [q], |r| Ok((r.get(0)?, r.get(1)?)))
            .unwrap()
    };
    assert_eq!(got(again[0]), (Some("b".to_string()), Some(q)));
    assert_eq!(
        got(again[1]),
        (Some("a".to_string()), None),
        "別的題照建議答"
    );
    assert!(
        matches!(status(&w, id), Status::Running { step: CODE, run: r } if r > run),
        "兩題都答掉，AI 接著做：{:?}",
        status(&w, id)
    );
}

/// 又問同一題還在等：審程式那格問的題當場答掉，之後改選實作那格的題、退回實作，AI 在那裡又問同一題、這次停著等你。
/// 舊那列在後面的格子（還沒輪到），不擋的話會放行，你一答新那題剛改的就被蓋掉；要改就改新那筆
/// （拿掉 `picks::asked_again_now` 會紅）。
#[test]
fn an_old_copy_waits_while_the_same_question_is_open_again() {
    let mut w = World::empty("repick_open_again");
    let (id, first) = asked(&mut w, "又問還在等", None, "review");
    let later = ask(&w, id, vec![question("審的時候照哪個榜", None)])[0];
    assert_eq!(row(&w, later).0, "a", "當場照建議答");
    repick(&w, id, first, "b", "a").unwrap();
    go(&w, id, "code");
    let open = ask(&w, id, vec![yours("審的時候照哪個榜")])[0];
    assert!(matches!(status(&w, id), Status::Running { step: CODE, .. }));
    let version = now(&w, id).row.version;
    let refused = repick(&w, id, later, "b", "a");
    assert!(
        matches!(refused, Err(StoreError::Refused(Refusal::NotNow))),
        "{refused:?}"
    );
    assert_eq!(row(&w, later).0, "a");
    assert_eq!(now(&w, id).row.version, version);
    // 答完新那題，新那列就是最新答了的，舊那列照樣不能改（改最新那筆）。
    choose(&w, id, open, "b");
    assert!(repick(&w, id, later, "b", "a").is_err());
}

/// 沿用你之前選的那題再改選：給 AI 的那句寫「原本沿用他之前選的」與 AI 真正的建議，派工單那段也分開寫；
/// 不把你之前選的當成 AI 的建議（拿掉 `repickable` 讀 `default_answer`、改回讀 `coalesce(was, answer)` 會紅）。
#[test]
fn repicking_a_kept_answer_does_not_call_it_the_ai_suggestion() {
    use foreman::store::said::Picked;
    let mut w = World::empty("repick_kept");
    let (id, q) = asked(&mut w, "改沿用的", None, "review");
    repick(&w, id, q, "b", "a").unwrap();
    go(&w, id, "code");
    let kept = ask(&w, id, vec![question("「暢銷」照哪一個榜算？", None)])[0];
    assert_eq!(row(&w, kept).0, "b", "沿用你改選的 b");
    // 這一格「你問過的題」那段（`answered_in`）：沿用的記 kept，改選之後記 chosen（拿掉那句 SQL 的兩支 `CASE` 會紅）。
    let how_now = |w: &World| -> Option<String> {
        let sql = "SELECT r.entry FROM runs r JOIN questions q ON q.job_id = r.job_id AND q.run = r.run WHERE q.id = ?1";
        let entry: u32 = w.sql.query_row(sql, [kept], |r| r.get(0)).unwrap();
        let answered = w.reader.answered_in(id, CODE, entry).unwrap();
        answered.last().map(|a| a.how.clone())
    };
    assert_eq!(how_now(&w).as_deref(), Some(foreman::store::HOW_KEPT));
    let said = |w: &World| -> String {
        let feedback = now(w, id).row.job.feedback;
        (feedback.iter().find(|f| f.from == CODE))
            .map(|f| f.reason.clone())
            .unwrap_or_default()
    };

    // AI 建議 a、沿用的是 b：改成 a 時，原本那個寫成沿用的 b，建議寫 a。
    repick(&w, id, kept, "a", "b").unwrap();
    let text = said(&w);
    assert!(
        text.contains("原本沿用他之前選的「選 b」，你的建議是「選 a」"),
        "{text}"
    );
    assert!(!text.contains("原本照你的建議是「選 b」"), "{text}");
    assert_eq!(how_now(&w).as_deref(), Some("chosen"));

    // 再改回 b：寫改回他之前選的，不寫改回你原本的建議。
    repick(&w, id, kept, "b", "a").unwrap();
    let text = said(&w);
    assert!(text.contains("改回他之前選的「選 b」"), "{text}");
    assert!(!text.contains("改回你原本建議的"), "{text}");

    // 走到審程式那格：派工單那段列最新那列（沿用、改選過、最後選回 b），較舊那列不列。
    go(&w, id, "review");
    let sql = "SELECT entry FROM runs WHERE job_id = ?1 AND run = ?2";
    let run = i64::try_from(w.run(id)).unwrap();
    let entry: u32 = w.sql.query_row(sql, (id, run), |r| r.get(0)).unwrap();
    let listed = w.reader.picks_for_order(id, 3, entry).unwrap();
    let expect = Picked {
        text: "「暢銷」照哪一個榜算？".to_string(),
        picked: "選 b".to_string(),
        was: Some("選 b".to_string()),
        kept: true,
    };
    assert_eq!(listed, [expect]);
}

/// 派工單「AI 先替使用者選的」那段讀的：照建議的列「還沒改」，改選過的帶原本的字；問那題的那一格同一次進格不列
/// （那幾題在「你問過的題」那段；拿掉 `picks::for_order` 排除同一次進格那句會紅）。
#[test]
fn orders_list_what_the_ai_picked() {
    use foreman::store::said::Picked;
    let mut w = World::empty("repick_order");
    let (id, q) = asked(&mut w, "派工單", None, "review");
    let entry = |w: &World, id: JobId| -> u32 {
        let sql = "SELECT entry FROM runs WHERE job_id = ?1 AND run = ?2";
        let run = i64::try_from(w.run(id)).unwrap();
        w.sql.query_row(sql, (id, run), |r| r.get(0)).unwrap()
    };
    let text = "「暢銷」照哪一個榜算？".to_string();
    let review = w.reader.picks_for_order(id, 3, entry(&w, id)).unwrap();
    let first = Picked {
        text: text.clone(),
        picked: "選 a".to_string(),
        was: None,
        kept: false,
    };
    assert_eq!(review, [first]);
    assert!(w.reader.picks_for_order(id, CODE, 1).unwrap().is_empty());
    repick(&w, id, q, "b", "a").unwrap();
    let again = w.reader.picks_for_order(id, CODE, entry(&w, id)).unwrap();
    let changed = Picked {
        text,
        picked: "選 b".to_string(),
        was: Some("選 a".to_string()),
        kept: false,
    };
    assert_eq!(again, [changed]);
}

/// 接手看的「你說過的話」收到改選那句，記成網頁按的；照預設答的那次不算。拿掉 `repick` 的 `how: "chosen"` 會紅。
/// 合併前那段（`mockup_talk`）、`sorted::pressed`、`brief` 的 `mark_before` 看的是同一個條件（歷史那筆 `how == "chosen"`、
/// 網頁送的），這裡守住那筆的樣子。
#[test]
fn what_you_said_includes_the_repick() {
    let mut w = World::empty("repick_said");
    let (id, q) = asked(&mut w, "你說過的話", None, "review");
    let before = w.reader.all_said(&now(&w, id).row).unwrap();
    assert!(before.iter().all(|s| !s.text.contains("暢銷")));
    repick(&w, id, q, "b", "a").unwrap();
    let said = w.reader.all_said(&now(&w, id).row).unwrap();
    let line = said
        .iter()
        .find(|s| s.text == "問「「暢銷」照哪一個榜算？」，答「選 b」")
        .expect("改選那句");
    assert!(!line.by_cli);
    let by = (w.reader.history(id).unwrap().into_iter())
        .find(|h| matches!(&h.note, Note::QuestionAnswered { was: Some(_), .. }))
        .map(|h| h.actor);
    assert_eq!(by.as_deref(), Some("web"));
}
