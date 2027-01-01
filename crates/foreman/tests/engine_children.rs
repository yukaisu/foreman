//! 大工作開子工作：照清單開出子工作（本週、算按過開始、直接走），子工作全結束才往下走，
//! 有被取消就停下等你；大工作放棄時子工作（連孫工作）跟著放棄。
//!
//! 邊界：真的在暫存資料夾開資料檔、起寫入的執行緒；子工作的表寫進暫存的放表資料夾。大工作照 `BIG` 走：
//! 程式格子（`fake-facts`，交回子工作清單）→ 開子工作 → 程式格子（假的對外動作）。
//! 1. 一件大工作開三件子工作：三件都是本週、按過開始、記著誰開的、專案主線跟大工作一樣；全做完後大工作走到做完。
//! 2. 在開子工作的兩種交界（開之前、資料檔開好了但巡查還沒收到結果）各從第 1 次砍到最後一次：
//!    每件大工作的子工作剛好 3 件、全部做完，流水帳沒有重複的鑰匙。
//!    「同一筆開兩次」：同一個要求送兩次，第二次回已經開過、件數不變；拿掉資料檔「這一批已經開過」的檢查這支紅。
//!    這兩支守的是「不開兩批」，守不到「整批在同一筆交易裡」：那條靠 `open_children` 是一個函式一筆交易，由程式碼審查看。
//! 3. 大工作放棄：它開的、還沒結束的子工作都變成放棄（原因寫父工作編號），做完的不動，孫工作也跟著放棄；
//!    子工作放到一半被砍，換新巡查後剩下的照樣放完、放過的不再放。
//! 4. 有一件子工作被取消：其他都結束後大工作停下等你，原因是子工作被取消；按核准往下走。
//! 5. 大工作移出本週：子工作都結束了也不往下走；整批還沒開的不開；拉回本週按開始後接著走。
//! 6. 子工作開不成（表找不到、表名帶 `../`、表檔是指到外面的連結、表名跟 `name` 不一樣、給的資料不對、標題空白、會跳過核准計畫）：
//!    大工作停下等你、一件都沒開，原因寫第幾件、表名。表找不到時把表放進來按再試，開出整批。
//! 7. 不會兩批同時在跑：這批還有沒結束的，直接送「子工作都結束了」被拒；整批開出來之後送「沒做完」被拒。
//!    拿掉 `store/apply.rs` `walk` 的擋 1 或擋 2，這支紅。
//!
//! 保護不到：真的強制砍程式（`run_kill.rs`；流水帳寫到一半在 `ledger_tail.rs`）。
#![allow(clippy::unwrap_used, clippy::expect_used)]

mod engine_common;
mod store_common;

use engine_common::{
    AI1, CHILD_POINTS, Crash, DyingOutside, DyingStore, MAX_ROUNDS, PROG2, Point, Switch, at,
    key_counts, log_path, open_effects, say, settled, status, tables_dir,
};
use foreman::engine::outside::AppendLog;
use foreman::engine::{Engine, NoHand};
use foreman::store::read::Reader;
use foreman::store::said::{Gave, Said, SaidLeftover};
use foreman::store::writer::Writer;
use foreman::store::{
    Act, Actor, By, JobId, JobRow, MainlineSet, Move, NewJob, OpenChildren, Opened, Opening, Read,
    Shelf, StoreError, Words,
};
use foreman_core::decide::{Event, Note, Refusal, Status, Why};
use foreman_core::snapshot::freeze;
use foreman_core::table::FileError;
use rusqlite::Connection;
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use store_common::{
    bring_in_and_start, drop_job, move_to, new_child, send, temp_dir, ticking_clock,
};

const P: Actor = Actor::Program;

/// 大工作：交清單的程式格子 → 開子工作 → 假的對外動作。
const BIG: &str = r#"title = "大工作"
name = "big"
format = 1

[[step]]
id = "list"
kind = "program"
action = "fake-facts"
script = "big.json"

[[step]]
id = "kids"
kind = "children"
from = "list"

[[step]]
id = "end"
kind = "program"
action = "fake-external"
"#;

/// 中間那一層：自己再開兩件 AI 的孫工作。
const MID: &str = r#"title = "中間"
name = "mid"
format = 1

[[step]]
id = "list"
kind = "program"
action = "fake-facts"
script = "mid.json"

[[step]]
id = "kids"
kind = "children"
from = "list"
"#;

/// 交計畫、風險低時跳過核准的表。
const PLANNED: &str = r#"title = "有計畫"
name = "planned"
format = 4

[facts.risk]
type = "string"
given = true

[[step]]
id = "plan"
kind = "ai"
prompt = "p/a.md"
gives = ["plan"]

[[step]]
id = "approve-plan"
kind = "gate"
title = "核准計畫"
when = [{ fact = "risk", op = "ne", value = "low" }]
"#;

/// 交接時交剩下的事、都處理完才結束的表。
const WRAP: &str = r#"title = "收尾"
name = "wrap"
format = 7

[[step]]
id = "handoff"
kind = "ai"
prompt = "p/a.md"
gives = ["leftovers"]

[[step]]
id = "wrap-up"
kind = "gate"
title = "收尾"
ask = "wrap_up"
"#;

/// 會開 PR 的表。
const PR: &str = r#"title = "開 PR"
name = "pr"
format = 7

[[step]]
id = "open"
kind = "program"
action = "open-workspace"

[[step]]
id = "branch"
kind = "program"
action = "open-branch"

[[step]]
id = "push"
kind = "program"
action = "push-branch"

[[step]]
id = "pr"
kind = "program"
action = "open-pr"
"#;

/// 子工作清單：每件（表名, 標題）。
fn list(kids: &[(&str, &str)]) -> String {
    let items: Vec<serde_json::Value> = kids
        .iter()
        .map(|(t, title)| serde_json::json!({ "table": t, "title": title, "facts": {} }))
        .collect();
    serde_json::json!({ "children": items }).to_string()
}

/// 一件照 `BIG` 走、交回 `script` 這份清單的大工作，主線「子工作測試」。
fn big(title: &str, script: &str) -> NewJob {
    let script = script.to_string();
    let read = move |path: &str| {
        if path == "big.json" {
            Ok(script.clone())
        } else {
            Err(FileError::Missing)
        }
    };
    NewJob {
        stream: Words::new("子工作測試"),
        project: "foreman".to_string(),
        title: title.to_string(),
        snapshot: freeze(BIG, &read).unwrap().0,
        given: BTreeMap::new(),
        after: Vec::new(),
        not_before: None,
        moved_from: None,
        opening: Opening::StartNow,
        by: By::Program,
        brief: Default::default(),
    }
}

/// 放表資料夾：prog2、pr、ai1（提示詞 p/a.md）、mid（清單 mid.json：兩件 ai1）。
fn write_tables(db: &Path) -> PathBuf {
    let dir = tables_dir(db);
    std::fs::create_dir_all(dir.join("p")).unwrap();
    std::fs::write(dir.join("prog2.toml"), PROG2).unwrap();
    std::fs::write(dir.join("ai1.toml"), AI1).unwrap();
    std::fs::write(dir.join("p/a.md"), "做一件事").unwrap();
    std::fs::write(dir.join("mid.toml"), MID).unwrap();
    std::fs::write(dir.join("wrap.toml"), WRAP).unwrap();
    std::fs::write(dir.join("pr.toml"), PR).unwrap();
    std::fs::write(
        dir.join("mid.json"),
        list(&[("ai1", "孫一"), ("ai1", "孫二")]),
    )
    .unwrap();
    dir
}

fn setup(name: &str) -> (PathBuf, Writer) {
    let db = temp_dir(name).join("foreman.db");
    write_tables(&db);
    let writer = Writer::open(&db, ticking_clock()).unwrap();
    (db, writer)
}

type TestEngine = Engine<DyingStore, NoHand, DyingOutside>;

/// 開一份巡查：資料檔寫入與外界包上開關 `crash`；AI 格子沒人做（一直留著）。
fn engine(db: &Path, writer: &Writer, crash: &Switch) -> TestEngine {
    let store = DyingStore {
        inner: writer.handle(),
        crash: crash.clone(),
    };
    let outside = DyingOutside {
        inner: AppendLog::new(log_path(db)),
        crash: crash.clone(),
    };
    // 一輪處理要做的事不設上限：這支測的是開子工作與放棄子工作、不是一輪上限；上限與輪流起頭由 engine_claim 第 9～11 列專門測。
    // 設了上限的話機器忙時一輪做不完、留到下一輪，「巡固定幾輪就要全部到位」的列會偶爾紅（2026-12-15 switch_forty 實測）。
    Engine::new(
        store,
        Reader::open(db).unwrap(),
        NoHand,
        outside,
        tables_dir(db),
    )
    .with_claim_budget(std::time::Duration::MAX)
}

fn live(db: &Path, writer: &Writer) -> TestEngine {
    engine(db, writer, &Crash::armed(None))
}

fn row(db: &Path, job: JobId) -> JobRow {
    match Reader::open(db).unwrap().job(job).unwrap().unwrap() {
        Read::Ok(r) => r.row,
        Read::Unreadable(u) => panic!("工作 {job} 讀不出來：{}", u.error),
    }
}

fn all_jobs(db: &Path) -> Vec<JobId> {
    Reader::open(db)
        .unwrap()
        .jobs()
        .unwrap()
        .iter()
        .map(|r| match r {
            Read::Ok(r) => r.row.id,
            Read::Unreadable(u) => u.id,
        })
        .collect()
}

/// `parent` 開的子工作，照編號排。
fn kids(db: &Path, parent: JobId) -> Vec<JobRow> {
    all_jobs(db)
        .into_iter()
        .map(|j| row(db, j))
        .filter(|r| r.parent.map(|(p, _)| p) == Some(parent))
        .collect()
}

/// 一直巡到資料檔裡每件工作都結束，回巡了幾輪。
fn run_all(e: &mut TestEngine, db: &Path, from: i64) -> i64 {
    for n in 0..MAX_ROUNDS {
        if settled(db, &all_jobs(db)) {
            return n;
        }
        e.tick(at(from + n)).unwrap();
    }
    let stuck: Vec<String> = all_jobs(db)
        .iter()
        .map(|j| format!("工作 {j}：{:?}", status(db, *j)))
        .collect();
    panic!(
        "巡了 {MAX_ROUNDS} 輪還沒結束。{stuck:?}；沒做完的要做的事：{:?}",
        open_effects(db)
    );
}

/// 停下等你、原因是沒做完的那句。
fn broken_reason(db: &Path, job: JobId) -> String {
    match status(db, job) {
        Status::WaitingYou {
            why: Why::Broken { reason, .. },
            ..
        } => reason,
        other => panic!("工作 {job} 應該停在沒做完，拿到 {other:?}"),
    }
}

/// 子工作的標題是 AI 寫的：會開 PR 的那件插「工作單」，不開 PR 的一字不變。
#[test]
fn a_child_title_that_would_close_an_issue_is_rewritten_only_when_it_opens_a_pr() {
    let (db, writer) = setup("children-closing");
    let kids_list = list(&[("pr", "Fix #12 登入"), ("prog2", "Fix #12 登入")]);
    let job = writer.handle().open_job(big("大工作", &kids_list)).unwrap();
    let mut e = live(&db, &writer);
    for round in 0..MAX_ROUNDS {
        if !kids(&db, job).is_empty() {
            break;
        }
        e.tick(at(round)).unwrap();
    }
    let titles: Vec<String> = kids(&db, job).into_iter().map(|k| k.title).collect();
    assert_eq!(titles, ["Fix 工作單 #12 登入", "Fix #12 登入"]);
}

#[test]
fn a_parent_opens_three_children_and_moves_on_when_they_finish() {
    let (db, writer) = setup("children-three");
    let h = writer.handle();
    let job = h
        .open_job(big(
            "大工作",
            &list(&[("prog2", "子一"), ("prog2", "子二"), ("prog2", "子三")]),
        ))
        .unwrap();
    let mut e = live(&db, &writer);
    let (mut opened, mut pushed) = (false, false);
    for round in 0..MAX_ROUNDS {
        if status(&db, job) == Status::Done && open_effects(&db).is_empty() {
            break;
        }
        let r = e.tick(at(round)).unwrap();
        let ks = kids(&db, job);
        if !opened && !ks.is_empty() {
            opened = true;
            let names: Vec<String> = ks
                .iter()
                .map(|k| format!("工作 {}「{}」", k.id, k.title))
                .collect();
            println!(
                "第 {} 輪：工作 {job} 開出 {} 件子工作（本週、按過開始）：{}",
                round + 1,
                ks.len(),
                names.join("、")
            );
        }
        if r.pushed > 0 {
            pushed = true;
            println!("第 {} 輪：子工作都做完了，工作 {job} 往下走", round + 1);
        }
    }
    assert!(pushed, "巡查沒推大工作往下走");
    let ks = kids(&db, job);
    println!(
        "工作 {job}：{:?}    子工作 {:?}：{:?}    資料檔裡工作 {job} 的子工作剛好 {} 件",
        status(&db, job),
        ks.iter().map(|k| k.id).collect::<Vec<_>>(),
        ks.iter().map(|k| status(&db, k.id)).collect::<Vec<_>>(),
        ks.len()
    );
    assert_eq!(status(&db, job), Status::Done);
    assert_eq!(ks.len(), 3);
    let parent = row(&db, job);
    let Some(run) = Reader::open(&db)
        .unwrap()
        .runs(job)
        .unwrap()
        .iter()
        .find(|r| r.step == 1)
        .map(|r| r.run)
    else {
        panic!("大工作沒有開子工作那一次執行");
    };
    for (i, k) in ks.iter().enumerate() {
        assert_eq!(status(&db, k.id), Status::Done, "子工作 {} 沒做完", k.id);
        assert_eq!(k.parent, Some((job, 1)), "記著誰開的、從第幾格");
        assert_eq!(k.batch, Some((run, i as u32)), "記著哪一次執行、第幾件");
        assert_eq!(k.title, ["子一", "子二", "子三"][i]);
        assert_eq!(
            (k.project.as_str(), k.stream.as_deref()),
            (parent.project.as_str(), parent.stream.as_deref()),
            "子工作的專案、主線跟大工作一樣"
        );
        let opened_with: Vec<(Note, String)> = Reader::open(&db)
            .unwrap()
            .history(k.id)
            .unwrap()
            .into_iter()
            .map(|h| (h.note, h.actor))
            .take(2)
            .collect();
        assert_eq!(
            opened_with,
            vec![
                (Note::Opened, "program".to_string()),
                (Note::Started, "program".to_string())
            ],
            "歷史第一筆是程式記的開了，第二筆開始走"
        );
        assert_eq!(
            (k.place, k.created_at <= k.place_since),
            (foreman_core::place::Place::ThisWeek, true),
            "放本週"
        );
    }
    assert!(key_counts(&db).values().all(|n| *n == 1));
}

/// 砍在開子工作的交界：三件大工作各開三件子工作。回這一輪每種交界經過幾次、開關打開了沒、結果對不對。
fn crash_scenario(
    name: &str,
    at_point: Option<(Point, usize)>,
) -> (BTreeMap<String, usize>, bool, Result<(), String>) {
    let (db, writer) = setup(name);
    let h = writer.handle();
    let three = list(&[("prog2", "子一"), ("prog2", "子二"), ("prog2", "子三")]);
    let parents: Vec<JobId> = ["一", "二", "三"]
        .iter()
        .map(|t| h.open_job(big(t, &three)).unwrap())
        .collect();
    let crash = Crash::armed(at_point);
    let mut e = engine(&db, &writer, &crash);
    let mut round = 0;
    while !crash.borrow().dead && !settled(&db, &all_jobs(&db)) && round < MAX_ROUNDS {
        e.tick(at(round)).unwrap();
        round += 1;
    }
    let passed = crash.borrow().passed.clone();
    let died = crash.borrow().dead;
    drop(e);
    drop(h);
    drop(writer);
    // 重開：新的寫入、新的巡查，從檔接著走。
    let writer = Writer::open(&db, ticking_clock()).unwrap();
    let mut e = live(&db, &writer);
    run_all(&mut e, &db, round);
    let mut wrong = Vec::new();
    for p in &parents {
        let ks = kids(&db, *p);
        if ks.len() != 3 {
            wrong.push(format!("工作 {p} 的子工作有 {} 件", ks.len()));
        }
        if status(&db, *p) != Status::Done {
            wrong.push(format!("工作 {p} 停在 {:?}", status(&db, *p)));
        }
        for k in ks {
            if status(&db, k.id) != Status::Done {
                wrong.push(format!("子工作 {} 停在 {:?}", k.id, status(&db, k.id)));
            }
        }
    }
    let twice: Vec<String> = key_counts(&db)
        .into_iter()
        .filter(|(_, n)| *n != 1)
        .map(|(k, n)| format!("{k} 做了 {n} 次"))
        .collect();
    wrong.extend(twice);
    let result = if wrong.is_empty() {
        Ok(())
    } else {
        Err(wrong.join("；"))
    };
    (passed, died, result)
}

#[test]
fn crashing_at_the_open_boundaries_never_opens_twice() {
    let (clean, _, ok) = crash_scenario("children-crash-clean", None);
    ok.unwrap();
    let mut counts = Vec::new();
    let mut rounds = 0;
    for p in CHILD_POINTS {
        let n = clean.get(&format!("{p:?}")).copied().unwrap_or(0);
        assert!(n > 0, "乾淨跑一次沒經過 {p:?}");
        counts.push(n.to_string());
        for k in 1..=n {
            let (_, died, result) =
                crash_scenario(&format!("children-crash-{p:?}-{k}"), Some((p, k)));
            assert!(died, "{p:?} 第 {k} 次沒砍到");
            if let Err(why) = result {
                panic!("砍在 {p:?} 第 {k} 次：{why}");
            }
            rounds += 1;
        }
    }
    println!(
        "砍在開子工作的交界：2 種交界（開之前、資料檔開好了但巡查還沒收到結果），各從第 1 次砍到最後一次（{} 次），共 {rounds} 輪",
        counts.join("、")
    );
    println!("  每一輪：每件大工作的子工作剛好 3 件、全部做完；大工作都做完；流水帳沒有重複的鑰匙");
}

#[test]
fn the_same_open_sent_twice_opens_once() {
    let (db, writer) = setup("children-twice");
    let h = writer.handle();
    let (job, run, effect) = store_common::to_children(&h, &db, "大工作");
    let req = || OpenChildren {
        effect,
        parent: job,
        run,
        children: vec![new_child("子一"), new_child("子二")],
    };
    assert!(matches!(h.open_children(req()).unwrap(), Opened::Opened(_)));
    assert_eq!(h.open_children(req()).unwrap(), Opened::Already);
    assert_eq!(kids(&db, job).len(), 2, "同一筆開兩次多了子工作");
    assert!(
        open_effects(&db)
            .iter()
            .all(|e| !e.contains("OpenChildren"))
    );
}

/// 認不出子工作掛哪條主線：一件都不開，大工作停下講原因，不會放著沒人知道卡在哪。
#[test]
fn children_without_a_mainline_stop_the_parent() {
    let (db, writer) = setup("children-line");
    let h = writer.handle();
    let two = list(&[("prog2", "子一"), ("prog2", "子二")]);
    let job = h.open_job(big("大工作", &two)).unwrap();
    let act = MainlineSet {
        name: Words::new("書店線").unwrap(),
        projects: Vec::new(),
        olds: Vec::new(),
    };
    h.set_mainline(act).unwrap();
    let mut e = live(&db, &writer);
    for round in 0..6 {
        say(round, &e.tick(at(round)).unwrap());
    }
    let project = row(&db, job).project;
    let want = format!("子工作開不成：專案「{project}」還沒對到主線");
    assert_eq!(broken_reason(&db, job), want);
    assert!(kids(&db, job).is_empty());
}

/// 大工作 1 開三件：prog2（很快做完）、ai1（一直在跑）、mid（再開兩件 ai1 孫工作）。巡到孫工作開出來。
fn three_levels(db: &Path, writer: &Writer) -> (JobId, Vec<JobId>) {
    let h = writer.handle();
    let job = h
        .open_job(big(
            "大工作",
            &list(&[("prog2", "會做完"), ("ai1", "在跑"), ("mid", "中間")]),
        ))
        .unwrap();
    let mut e = live(db, writer);
    for round in 0..6 {
        say(round, &e.tick(at(round)).unwrap());
    }
    let ks: Vec<JobId> = kids(db, job).iter().map(|k| k.id).collect();
    assert_eq!(ks.len(), 3);
    assert_eq!(status(db, ks[0]), Status::Done, "第一件應該已經做完");
    assert_eq!(kids(db, ks[2]).len(), 2, "中間那件應該已經開出孫工作");
    (job, ks)
}

fn dropped_reason(db: &Path, job: JobId) -> Option<String> {
    let conn = Connection::open(db).unwrap();
    conn.query_row(
        "SELECT dropped_reason FROM jobs WHERE id = ?1",
        [job],
        |r| r.get(0),
    )
    .unwrap()
}

fn drops_in_history(db: &Path, job: JobId) -> usize {
    Reader::open(db)
        .unwrap()
        .history(job)
        .unwrap()
        .iter()
        .filter(|h| matches!(h.note, Note::Dropped { .. }))
        .count()
}

#[test]
fn dropping_a_parent_drops_its_open_children_and_grandchildren() {
    let (db, writer) = setup("children-drop");
    let (job, ks) = three_levels(&db, &writer);
    let grand: Vec<JobId> = kids(&db, ks[2]).iter().map(|k| k.id).collect();
    drop_job(&writer.handle(), job, "不做了", P).unwrap();
    let mut e = live(&db, &writer);
    for round in 10..14 {
        say(round, &e.tick(at(round)).unwrap());
    }
    assert_eq!(status(&db, ks[0]), Status::Done, "做完的不動");
    assert_eq!(dropped_reason(&db, ks[0]), None);
    for k in [ks[1], ks[2]] {
        assert_eq!(status(&db, k), Status::Cancelled, "子工作 {k}");
        assert_eq!(
            dropped_reason(&db, k).as_deref(),
            Some(format!("跟著父工作 {job} 放棄").as_str())
        );
    }
    for g in &grand {
        assert_eq!(status(&db, *g), Status::Cancelled, "孫工作 {g}");
        let want = format!("跟著父工作 {} 放棄", ks[2]);
        assert_eq!(dropped_reason(&db, *g).as_deref(), Some(want.as_str()));
    }
    assert!(
        open_effects(&db).is_empty(),
        "叫停都做完了：{:?}",
        open_effects(&db)
    );
    println!(
        "放棄大工作：工作 {job} 放棄，子工作 {}、{} 變成放棄，原因「跟著父工作 {job} 放棄」；做完的 {} 不動；孫工作 {grand:?} 也放棄",
        ks[1], ks[2], ks[0]
    );
}

/// 大工作放棄時，交接沒過、還有剩下的事的子工作放不掉：其他的照樣放掉，那筆要做的事擱著、寫出是哪一件，
/// 剩下的事還在。當成暫時的錯誤的話會每輪重試、永遠不會好。
#[test]
fn a_child_with_leftovers_is_not_dropped_with_its_parent() {
    let (db, writer) = setup("children-drop-leftovers");
    let h = writer.handle();
    let kids_list = list(&[("wrap", "交接沒過"), ("ai1", "在跑")]);
    let job = h.open_job(big("大工作", &kids_list)).unwrap();
    let mut e = live(&db, &writer);
    for round in 0..3 {
        e.tick(at(round)).unwrap();
    }
    let ks: Vec<JobId> = kids(&db, job).iter().map(|k| k.id).collect();
    let run = status(&db, ks[0]).run().unwrap();
    let item = SaidLeftover {
        what: "示意圖".to_string(),
        why: "還是舊版面".to_string(),
        kind: "you".to_string(),
        kind_why: "要選".to_string(),
        advice: "重畫".to_string(),
        drop_as: None,
        by_job: None,
        wait_job: None,
        look_on: None,
        block: None,
        block_why: None,
        join_block: None,
        same_as: None,
        other_project: None,
    };
    let failed = Event::Failed {
        run,
        reason: "寫不完".to_string(),
    };
    h.apply(Act {
        said: Some(Said::Gave(Gave {
            leftovers: Some(vec![item]),
            prevent: Some(Box::new(store_common::no_lesson())),
            ..Gave::default()
        })),
        ..Act::new(ks[0], failed, P)
    })
    .unwrap();
    drop_job(&h, job, "不做了", P).unwrap();
    let errors: Vec<String> = (10..14)
        .flat_map(|round| e.tick(at(round)).unwrap().errors)
        .collect();
    assert_eq!(errors.len(), 1, "只試一次、不重試：{errors:?}");
    let want = format!("子工作 [{}] 還有剩下的事沒處理", ks[0]);
    assert!(errors[0].contains(&want), "{errors:?}");
    assert_ne!(status(&db, ks[0]), Status::Cancelled);
    assert_eq!(status(&db, ks[1]), Status::Cancelled, "別的照樣放掉");
    let left = Reader::open(&db).unwrap().leftovers(ks[0]).unwrap();
    assert_eq!(left[0].state, "open");
}

#[test]
fn crashing_halfway_through_dropping_children_finishes_later_without_redoing() {
    let (db, writer) = setup("children-drop-crash");
    let h = writer.handle();
    let job = h
        .open_job(big(
            "大工作",
            &list(&[("ai1", "一"), ("ai1", "二"), ("ai1", "三")]),
        ))
        .unwrap();
    let mut e = live(&db, &writer);
    for round in 0..3 {
        e.tick(at(round)).unwrap();
    }
    let ks: Vec<JobId> = kids(&db, job).iter().map(|k| k.id).collect();
    assert_eq!(ks.len(), 3);
    drop_job(&h, job, "不做了", P).unwrap();
    let crash = Crash::armed(Some((Point::AfterDrop, 1)));
    let mut dying = engine(&db, &writer, &crash);
    say(3, &dying.tick(at(3)).unwrap());
    assert!(crash.borrow().dead, "沒砍到");
    let cancelled = ks
        .iter()
        .filter(|k| status(&db, **k) == Status::Cancelled)
        .count();
    assert_eq!(cancelled, 1, "砍在放掉第一件之後：只放了一件");
    drop(dying);
    let mut e = live(&db, &writer);
    say(4, &e.tick(at(4)).unwrap());
    for k in &ks {
        assert_eq!(status(&db, *k), Status::Cancelled, "子工作 {k} 沒放完");
        assert_eq!(drops_in_history(&db, *k), 1, "子工作 {k} 放了不只一次");
    }
}

#[test]
fn a_cancelled_child_stops_the_parent_until_approved() {
    let (db, writer) = setup("children-cancelled");
    let h = writer.handle();
    let job = h
        .open_job(big(
            "大工作",
            &list(&[("prog2", "一"), ("prog2", "二"), ("prog2", "三")]),
        ))
        .unwrap();
    let mut e = live(&db, &writer);
    e.tick(at(0)).unwrap();
    e.tick(at(1)).unwrap();
    let ks: Vec<JobId> = kids(&db, job).iter().map(|k| k.id).collect();
    drop_job(&h, ks[1], "這件不要了", P).unwrap();
    run_all(&mut e, &db, 2);
    let Status::WaitingYou {
        run,
        why: Why::ChildCancelled { count },
        ..
    } = status(&db, job)
    else {
        panic!("應該停下等你：{:?}", status(&db, job));
    };
    println!(
        "子工作被取消：工作 {} 被放棄，子工作都結束後工作 {job} 停下等你，原因「{count} 件子工作被取消」",
        ks[1]
    );
    assert_eq!(count, 1);
    send(&h, job, Event::Approve { run }, P).unwrap();
    run_all(&mut e, &db, 20);
    assert_eq!(status(&db, job), Status::Done, "按核准後往下走");
}

#[test]
fn a_parent_out_of_this_week_waits_and_resumes() {
    let (db, writer) = setup("children-out");
    let h = writer.handle();
    let three = list(&[("prog2", "一"), ("prog2", "二"), ("prog2", "三")]);
    let opened = h.open_job(big("開過的", &three)).unwrap();
    let unopened = h.open_job(big("還沒開的", &three)).unwrap();
    let mut e = live(&db, &writer);
    e.tick(at(0)).unwrap();
    // 第 2 件已經走到開子工作那格、還沒開；第 1 件開完再移出本週。
    move_to(&h, unopened, Move::To(Shelf::Later), P).unwrap();
    e.tick(at(1)).unwrap();
    assert_eq!(kids(&db, opened).len(), 3);
    move_to(&h, opened, Move::To(Shelf::Later), P).unwrap();
    let mut pushed = 0;
    for round in 2..8 {
        let r = e.tick(at(round)).unwrap();
        pushed += r.pushed;
    }
    assert_eq!(pushed, 0, "不在本週不推");
    assert!(
        kids(&db, opened)
            .iter()
            .all(|k| status(&db, k.id) == Status::Done),
        "子工作照跑"
    );
    assert!(kids(&db, unopened).is_empty(), "整批還沒開的不開");
    for j in [opened, unopened] {
        assert!(
            matches!(status(&db, j), Status::WaitingChildren { .. }),
            "工作 {j} 還是等子工作：{:?}",
            status(&db, j)
        );
    }
    // 直接送也被拒、什麼都沒寫。
    let Status::WaitingChildren { run, .. } = status(&db, opened) else {
        unreachable!()
    };
    let before = store_common::dump(&db);
    let got = send(&h, opened, Event::ChildrenDone { run, cancelled: 0 }, P);
    assert!(
        matches!(got, Err(StoreError::Refused(Refusal::NotNow))),
        "{got:?}"
    );
    assert_eq!(store_common::dump(&db), before);

    bring_in_and_start(&h, opened);
    bring_in_and_start(&h, unopened);
    run_all(&mut e, &db, 10);
    assert_eq!(status(&db, opened), Status::Done);
    assert_eq!(status(&db, unopened), Status::Done);
    assert_eq!(kids(&db, unopened).len(), 3);
}

#[test]
fn children_that_cannot_open_stop_the_parent_and_open_none() {
    let (db, writer) = setup("children-cannot");
    let dir = tables_dir(&db);
    // 資料夾外面的表，資料夾裡放一個指過去的連結。
    let elsewhere = db.with_file_name("elsewhere.toml");
    std::fs::write(&elsewhere, PROG2.replace("\"prog2\"", "\"outside\"")).unwrap();
    std::os::unix::fs::symlink(&elsewhere, dir.join("outside.toml")).unwrap();
    // 檔名跟表裡的 name 不一樣。
    std::fs::write(dir.join("alias.toml"), PROG2).unwrap();
    let bad_given = serde_json::json!({ "children": [
        { "table": "prog2", "title": "好的", "facts": {} },
        { "table": "prog2", "title": "給錯", "facts": { "x": 1 } },
    ]})
    .to_string();
    let cases: Vec<(&str, String, &str)> = vec![
        (
            "表找不到",
            list(&[("prog2", "好的"), ("nope", "壞的")]),
            "第 2 件的表 nope 找不到",
        ),
        (
            "表名帶 ../",
            list(&[("../prog2", "壞的")]),
            "第 1 件的表名 \"../prog2\"",
        ),
        (
            "連結指到外面",
            list(&[("outside", "壞的")]),
            "第 1 件的表 outside 是指到放表資料夾外面的連結",
        ),
        (
            "name 對不上",
            list(&[("alias", "壞的")]),
            "第 1 件的表 alias 裡寫的 name 是 prog2",
        ),
        ("給的資料不對", bad_given, "第 2 件給表 prog2 的資料不對"),
        ("標題空白", list(&[("prog2", "　")]), "第 1 件的標題是空白"),
        (
            "會跳過核准計畫",
            serde_json::json!({ "children": [
                { "table": "planned", "title": "會停在核准", "facts": { "risk": "high" } },
                { "table": "planned", "title": "會跳過", "facts": { "risk": "low" } },
            ]})
            .to_string(),
            "第 2 件會跳過核准計畫（risk 是 low），子工作沒有地方寫理由",
        ),
    ];
    std::fs::write(dir.join("planned.toml"), PLANNED).unwrap();
    std::fs::create_dir_all(dir.join("p")).unwrap();
    std::fs::write(dir.join("p/a.md"), "做一件事").unwrap();
    let h = writer.handle();
    let jobs: Vec<JobId> = cases
        .iter()
        .map(|(what, script, _)| h.open_job(big(what, script)).unwrap())
        .collect();
    let mut e = live(&db, &writer);
    run_all(&mut e, &db, 0);
    for ((what, _, want), job) in cases.iter().zip(&jobs) {
        let reason = broken_reason(&db, *job);
        println!("{what}：工作 {job} 停下等你，原因「{reason}」");
        assert!(reason.starts_with("子工作開不成："), "{what}：{reason}");
        assert!(reason.contains(want), "{what}：{reason}");
        assert!(kids(&db, *job).is_empty(), "{what}：開了子工作");
    }

    // 表找不到那件：把表放進來、按再試，開出整批。
    let job = jobs[0];
    std::fs::write(
        dir.join("nope.toml"),
        PROG2.replace("\"prog2\"", "\"nope\""),
    )
    .unwrap();
    let Status::WaitingYou { run, .. } = status(&db, job) else {
        unreachable!()
    };
    send(
        &h,
        job,
        Event::Retry { run },
        Actor::Cli {
            seen: row(&db, job).version,
        },
    )
    .unwrap();
    run_all(&mut e, &db, 20);
    assert_eq!(kids(&db, job).len(), 2, "按再試後開出整批");
    assert_eq!(status(&db, job), Status::Done);
}

#[test]
fn two_batches_never_run_at_once() {
    let (db, writer) = setup("children-one-batch");
    let h = writer.handle();
    let job = h
        .open_job(big("大工作", &list(&[("ai1", "一"), ("ai1", "二")])))
        .unwrap();
    let mut e = live(&db, &writer);
    e.tick(at(0)).unwrap();
    e.tick(at(1)).unwrap();
    assert_eq!(kids(&db, job).len(), 2);
    let Status::WaitingChildren { run, .. } = status(&db, job) else {
        panic!("應該在等子工作：{:?}", status(&db, job));
    };
    let before = store_common::dump(&db);
    // 擋 1：這批還有沒結束的。
    let got = send(&h, job, Event::ChildrenDone { run, cancelled: 0 }, P);
    assert!(
        matches!(got, Err(StoreError::Refused(Refusal::NotNow))),
        "子工作還在跑卻收了：{got:?}"
    );
    // 擋 2：整批開出來之後不收沒做完（收了按再試會再開一批）。
    let got = send(
        &h,
        job,
        Event::Broken {
            run,
            reason: "測試".to_string(),
        },
        P,
    );
    assert!(
        matches!(got, Err(StoreError::Refused(Refusal::NotNow))),
        "開出來之後收了沒做完：{got:?}"
    );
    assert_eq!(store_common::dump(&db), before, "被拒卻寫了東西");
}
