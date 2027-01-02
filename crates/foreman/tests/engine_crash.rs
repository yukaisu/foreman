//! 在任何兩個步驟中間被砍掉再重開，工作都接著走，同一件對外的事最多做一次。
//!
//! 邊界：砍掉在程式裡模擬，不真的砍。三件工作各走同一份六格的表（程式、AI、背景程式、程式、程式、AI；
//! AI 與背景做的程式格子由假工人做）。資料檔的寫入與外界各包一層，共用一個「死了」的開關：第 k 次經過交界時打開，
//! 之後每個動作都失敗。那一輪跑完後丟掉巡查、寫入的執行緒與假工人，只留檔，重開一份一直巡到全部結束。
//! 三種交界：
//! 1. 要做的事記了、還沒做（`Outside::done` 被叫之前）；
//! 2. 外面做了、資料檔還沒記（`Outside::record` 寫進去之後）；
//! 3. 資料檔記了結果、還沒標做完（`Store::apply` 寫進去之後；假工人交回結果也算）。
//!
//! 每種交界從第 1 次砍到乾淨跑一次經過的最後一次。每一輪都查：三件都做完、流水帳每把鑰匙剛好一行、
//! 要做的事全部標做完。拿掉 `program/mod.rs` 的「先查」那一行，第 2 種交界會紅。
//!
//! 另一支 `held_crash`：網頁上按了〔併入〕、先等 10 秒的那一筆（`held`）。三種砍法：按下後、到時前整支砍掉；
//! 到時、送出前砍（`Store::held` 被叫、還沒寫）；送出寫進去、巡查還沒收到結果時砍。每種都重開、時鐘跳過 10 秒，
//! 查那件剛好被併進一次（歷史裡放棄那筆只有一筆）、那筆標 sent。把 `store/apply.rs` 的 `held` 裡送出與標 sent
//! 拆成兩筆交易，第三種會紅（送出了、沒標，重開後再送一次被拒，標成 refused）。
//!
//! 再一支 `question_crash`：AI 問的一題。到期照預設答、等 10 秒的〔選項〕到時送出，各在送出前、寫進去後砍，
//! 再加一種「問了題之後整支砍掉」。重開巡到全部收下，查那題剛好答一次（歷史裡答題那筆只有一筆）、
//! 「答完」只有一筆、AI 只被叫起一次（答完那次執行只開一列、假工人只起一次）。
//!
//! 保護不到：真的強制砍（`run_kill.rs` 真的 `kill -9`）；流水帳寫到一半的那一行在 `ledger_tail.rs`。
#![allow(clippy::unwrap_used, clippy::expect_used)]

mod engine_common;
mod store_common;

use engine_common::{
    CRASH6, Crash, DyingOutside, DyingStore, FakeWorker, MAX_ROUNDS, POINTS, Point, at, key_counts,
    log_path, open_effects, settle, settled, started, status,
};
use foreman::engine::Engine;
use foreman::engine::outside::AppendLog;
use foreman::store::JobId;
use foreman::store::read::Reader;
use foreman::store::writer::Writer;
use foreman_core::decide::Status;
use std::collections::BTreeMap;
use std::path::Path;
use store_common::{temp_dir, ticking_clock};

fn describe(p: Point) -> &'static str {
    match p {
        Point::BeforeCheck => "第 1 種交界（要做的事記了、還沒做）",
        Point::AfterRecord => "第 2 種交界（外面做了、資料檔還沒記）",
        Point::AfterApply => "第 3 種交界（資料檔記了結果、還沒標做完）",
        Point::BeforeOpen
        | Point::AfterOpen
        | Point::AfterDrop
        | Point::BeforeUpgrade
        | Point::AfterUpgrade => {
            unreachable!("開子工作的交界在 engine_children")
        }
        Point::BeforeFire | Point::AfterFire => unreachable!("等 10 秒的交界在 held_crash"),
        Point::BeforeDue | Point::AfterDue => unreachable!("題目到期的交界在 question_crash"),
        Point::BeforeWait | Point::AfterWait => unreachable!("放著等的交界在 engine_waits"),
        Point::BeforeLeftover | Point::AfterLeftover => {
            unreachable!("開成工作的交界在 leftovers_auto")
        }
    }
}

/// 開一份巡查：資料檔寫入、假工人、外界都包上開關 `crash`。
fn engine(
    db: &Path,
    writer: &Writer,
    crash: &engine_common::Switch,
) -> Engine<DyingStore, FakeWorker, DyingOutside> {
    let store = DyingStore {
        inner: writer.handle(),
        crash: crash.clone(),
    };
    let worker = FakeWorker::open(store.clone(), db.with_file_name("worker.log"));
    let outside = DyingOutside {
        inner: AppendLog::new(log_path(db)),
        crash: crash.clone(),
    };
    Engine::new(
        store,
        Reader::open(db).unwrap(),
        worker,
        outside,
        engine_common::tables_dir(db),
    )
}

/// 跑一輪：帶開關巡到死（沒設就巡到結束），丟掉重開、巡到全部結束，再查結果。
/// 回這一輪每種交界經過幾次、開關真的打開了沒；結果不對回 `Err` 寫哪裡不對。
fn scenario(
    name: &str,
    at_point: Option<(Point, usize)>,
) -> (BTreeMap<String, usize>, bool, Result<(), String>) {
    let db = temp_dir(name).join("foreman.db");
    let writer = Writer::open(&db, ticking_clock()).unwrap();
    let h = writer.handle();
    let jobs: Vec<JobId> = ["一", "二", "三"]
        .iter()
        .map(|t| h.open_job(started(CRASH6, t)).unwrap())
        .collect();

    let crash = Crash::armed(at_point);
    let mut e = engine(&db, &writer, &crash);
    let mut round = 0;
    while !crash.borrow().dead && !settled(&db, &jobs) && round < MAX_ROUNDS {
        e.tick(at(round)).unwrap();
        round += 1;
    }
    // 程式死了：丟掉巡查、寫入的執行緒、假工人，只留檔。
    drop(e);
    drop(writer);
    let passed = crash.borrow().passed.clone();
    let died = crash.borrow().dead;

    let writer = Writer::open(&db, ticking_clock()).unwrap();
    let alive = Crash::armed(None);
    let mut e = engine(&db, &writer, &alive);
    settle(&mut e, &db, &jobs, round + 1);
    (passed, died, check(&db, &jobs))
}

fn check(db: &Path, jobs: &[JobId]) -> Result<(), String> {
    for j in jobs {
        let s = status(db, *j);
        if s != Status::Done {
            return Err(format!("工作 {j} 沒做完：{s:?}"));
        }
    }
    let counts = key_counts(db);
    if let Some((key, n)) = counts.iter().find(|(_, n)| **n != 1) {
        return Err(format!("鑰匙 {key} 在流水帳出現 {n} 次"));
    }
    if counts.len() != 9 {
        return Err(format!(
            "流水帳應該有 9 把鑰匙，有 {}：{counts:?}",
            counts.len()
        ));
    }
    let open = open_effects(db);
    if !open.is_empty() {
        return Err(format!("還有沒標做完的要做的事：{open:?}"));
    }
    Ok(())
}

#[test]
fn crash_at_every_boundary_and_resume() {
    let (clean, _, ok) = scenario("crash-clean", None);
    ok.unwrap();
    let count = |p: Point| clean.get(&format!("{p:?}")).copied().unwrap_or(0);

    let mut failures = Vec::new();
    let mut runs = 0;
    for p in POINTS {
        for k in 1..=count(p) {
            let (_, died, result) = scenario(&format!("crash-{p:?}-{k}"), Some((p, k)));
            // 開關沒打開就等於沒砍：包裝層接錯時這支不能安靜地綠。
            if !died {
                failures.push(format!("{}第 {k} 次：沒砍到", describe(p)));
                continue;
            }
            runs += 1;
            if let Err(why) = result {
                failures.push(format!("{}第 {k} 次：{why}", describe(p)));
            }
        }
    }
    assert!(failures.is_empty(), "{}", failures.join("\n"));
    let counts: Vec<usize> = POINTS.iter().map(|p| count(*p)).collect();
    assert_eq!(
        counts,
        vec![9, 9, 18],
        "乾淨跑一次經過三種交界的次數：三件各三格巡查裡當場做的程式；每一格交回結果記一次（三件各六格，背景那格也是交回）"
    );
    println!(
        "砍在交界：3 種交界，各從第 1 次砍到最後一次（{}、{}、{} 次），真的砍到 {runs} 輪",
        counts[0], counts[1], counts[2]
    );
    println!("  每一輪：3 件工作都走到做完；流水帳 9 行、9 把鑰匙各一行；要做的事全部標做完");
}

/// 按下〔併入〕記一筆、砍掉（`at_point` 有值時先巡到那個交界才砍），重開巡到送出，查剛好一次。
fn held_scenario(name: &str, at_point: Option<(Point, usize)>) -> Result<(), String> {
    use foreman::store::{HeldWrite, Read};
    let db = temp_dir(name).join("foreman.db");
    let writer = Writer::open(&db, ticking_clock()).unwrap();
    let h = writer.handle();
    let job = h.open_job(store_common::new_job("要併掉的")).unwrap();
    let into = h.open_job(store_common::new_job("留下的")).unwrap();
    let press = serde_json::json!({
        "button": "B31", "action": "job_merge_into", "job": job, "version": 1, "check": null,
        "input": {"into": into, "know": "some", "depth": "gist"},
    });
    let due = at(5);
    h.held(HeldWrite::Hold {
        job,
        seen: 1,
        slot: format!("merge:{job}"),
        press: press.to_string(),
        now: at(0),
        due_at: due,
        into: Some(into),
    })
    .map_err(|e| e.to_string())?;
    if let Some(p) = at_point {
        let crash = Crash::armed(Some(p));
        let mut e = engine(&db, &writer, &crash);
        let mut round = 0;
        while !crash.borrow().dead && round < 20 {
            let _ = e.tick(at(round));
            round += 1;
        }
        if !crash.borrow().dead {
            return Err("沒砍到".to_string());
        }
    }
    // 程式死了（或按下之後就被砍）：丟掉一切，只留檔，重開跳過 10 秒再巡幾輪。
    drop(writer);
    let writer = Writer::open(&db, ticking_clock()).unwrap();
    let alive = Crash::armed(None);
    let mut e = engine(&db, &writer, &alive);
    for round in 20..25 {
        e.tick(at(round)).map_err(|e| e.to_string())?;
    }
    let r = Reader::open(&db).unwrap();
    let Some(Read::Ok(row)) = r.job(job).unwrap() else {
        return Err("那件讀不出來".to_string());
    };
    if row.row.merged_into != Some(into) {
        return Err(format!("沒併進：{:?}", row.row.merged_into));
    }
    let drops = r
        .history(job)
        .unwrap()
        .iter()
        .filter(|h| matches!(h.note, foreman_core::decide::Note::Dropped { .. }))
        .count();
    if drops != 1 {
        return Err(format!("放棄那筆有 {drops} 筆"));
    }
    let conn = rusqlite::Connection::open(&db).unwrap();
    let ended: String = conn
        .query_row("SELECT ended FROM held", [], |r| r.get(0))
        .unwrap();
    if ended != "sent" {
        return Err(format!("那筆標成 {ended}"));
    }
    Ok(())
}

#[test]
fn held_crash() {
    let cases: [(&str, Option<(Point, usize)>); 3] = [
        ("按下後、到時前整支砍掉", None),
        ("到時、送出前砍", Some((Point::BeforeFire, 1))),
        (
            "送出寫進去、巡查還沒收到結果時砍",
            Some((Point::AfterFire, 1)),
        ),
    ];
    let failures: Vec<String> = cases
        .iter()
        .enumerate()
        .filter_map(|(i, (what, p))| {
            held_scenario(&format!("held-crash-{i}"), *p)
                .err()
                .map(|why| format!("{what}：{why}"))
        })
        .collect();
    assert!(failures.is_empty(), "{}", failures.join("\n"));
}

/// AI 問一題（退得掉、期限 12 小時），`chosen` 時再按〔選項〕；砍在 `at_point`（沒有就是問完整支砍掉），
/// 重開巡到收下，查剛好答一次、AI 只被叫起一次。
fn question_scenario(
    name: &str,
    at_point: Option<(Point, usize)>,
    chosen: bool,
) -> Result<(), String> {
    use foreman::store::said::{Gave, Said, SaidOption, SaidQuestion};
    use foreman::store::{Act, Actor, HeldWrite};
    use foreman_core::decide::{Effect, Event, Note};
    let db = temp_dir(name).join("foreman.db");
    let writer = Writer::open(&db, ticking_clock()).unwrap();
    let h = writer.handle();
    let job = h
        .open_job(store_common::started_walk_job("問了題", true))
        .unwrap();
    // 第 1 次執行由這裡演 AI 交題目：那一筆要做的事先標做完，巡查不另起假工人。
    let first = Reader::open(&db)
        .unwrap()
        .open_effects()
        .unwrap()
        .into_iter()
        .find(|e| e.job == job && matches!(e.effect, Ok(Effect::Run { run: 1, .. })))
        .ok_or("沒有第 1 次執行那筆")?;
    h.mark_done(first.id).map_err(|e| e.to_string())?;
    let option = |key: &str, text: &str| SaidOption {
        key: key.to_string(),
        text: text.to_string(),
        outcome: format!("做成 {text}"),
        recommended: key == "csv",
        goes: None,
    };
    let text = "待辦清單要匯出成哪種格式？";
    let said = Said::Gave(Gave {
        questions: vec![SaidQuestion {
            text: text.to_string(),
            context: None,
            options: vec![option("csv", "CSV"), option("xlsx", "Excel")],
            default: "csv".to_string(),
            due_hours: 12,
            undoable: true,
            // 標要動手讓它停著，交完改回升級前的樣子：測的是到期照預設、按〔選項〕那兩條路（不用動手的題交出來就當場答掉）。
            needs_you: Some(true),
            why: None,
            redo: None,
        }],
        ..Gave::default()
    });
    h.apply(Act {
        said: Some(said),
        ..Act::new(job, Event::Asked { run: 1, count: 1 }, Actor::Program)
    })
    .map_err(|e| e.to_string())?;
    store_common::questions_as_before(&db, job, 1);
    // 照預設那幾種：巡查的時間跳過期限；選項那幾種：期限還早，只等 10 秒。
    let late = if chosen { 0 } else { 13 * 3_600_000 };
    let when = |round: i64| at(round) + late;
    if chosen {
        let press = serde_json::json!({
            "button": "B12", "action": "question_answer", "job": job, "version": 2,
            "check": {"question": 1, "text": text}, "input": {"key": "xlsx"},
        });
        h.held(HeldWrite::Hold {
            job,
            seen: 2,
            slot: "question:1".to_string(),
            press: press.to_string(),
            now: at(0),
            due_at: at(5),
            into: None,
        })
        .map_err(|e| e.to_string())?;
    }
    if let Some(p) = at_point {
        let crash = Crash::armed(Some(p));
        let mut e = engine(&db, &writer, &crash);
        let mut round = 0;
        while !crash.borrow().dead && round < 20 {
            let _ = e.tick(when(round));
            round += 1;
        }
        if !crash.borrow().dead {
            return Err("沒砍到".to_string());
        }
    }
    drop(writer);
    let writer = Writer::open(&db, ticking_clock()).unwrap();
    let alive = Crash::armed(None);
    let mut e = engine(&db, &writer, &alive);
    for round in 20..26 {
        e.tick(when(round)).map_err(|e| e.to_string())?;
    }
    let notes: Vec<Note> = Reader::open(&db)
        .unwrap()
        .history(job)
        .unwrap()
        .into_iter()
        .map(|h| h.note)
        .collect();
    let how = if chosen { "chosen" } else { "default" };
    let answered = notes
        .iter()
        .filter(|n| matches!(n, Note::QuestionAnswered { how: got, .. } if got == how))
        .count();
    if answered != 1 {
        return Err(format!("答題（{how}）那筆有 {answered} 筆：{notes:?}"));
    }
    let done = (notes.iter())
        .filter(|n| matches!(n, Note::Answered { .. }))
        .count();
    if done != 1 {
        return Err(format!("答完那筆有 {done} 筆"));
    }
    let conn = rusqlite::Connection::open(&db).unwrap();
    let second: i64 = conn
        .query_row(
            "SELECT count(*) FROM runs WHERE job_id = ?1 AND run = 2",
            [job],
            |r| r.get(0),
        )
        .unwrap();
    if second != 1 {
        return Err(format!("答完那次執行開了 {second} 列"));
    }
    let log = std::fs::read_to_string(db.with_file_name("worker.log")).unwrap_or_default();
    let starts = log
        .lines()
        .filter(|l| *l == format!("start {job} 2"))
        .count();
    if starts != 1 {
        return Err(format!("答完後假工人起了 {starts} 次"));
    }
    Ok(())
}

/// （怎麼砍, 砍在哪個交界, 是不是按〔選項〕的那種）。
type QuestionCase = (&'static str, Option<(Point, usize)>, bool);

#[test]
fn question_crash() {
    let cases: [QuestionCase; 5] = [
        ("問完整支砍掉，重開後到期", None, false),
        ("到期、照預設答之前砍", Some((Point::BeforeDue, 1)), false),
        (
            "照預設答寫進去、巡查還沒收到結果時砍",
            Some((Point::AfterDue, 1)),
            false,
        ),
        ("選項到時、送出前砍", Some((Point::BeforeFire, 1)), true),
        (
            "選項送出寫進去、巡查還沒收到結果時砍",
            Some((Point::AfterFire, 1)),
            true,
        ),
    ];
    let failures: Vec<String> = cases
        .iter()
        .enumerate()
        .filter_map(|(i, (what, p, chosen))| {
            question_scenario(&format!("question-crash-{i}"), *p, *chosen)
                .err()
                .map(|why| format!("{what}：{why}"))
        })
        .collect();
    assert!(failures.is_empty(), "{}", failures.join("\n"));
}
