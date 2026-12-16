//! 改版工作：發布新的現行版之後開一件、照 `tables/upgrade.toml` 走。
//!
//! 邊界：直接對寫入的執行緒送（`Handle`），在暫存資料夾開真的資料檔；改版用的表用 repo 裡真的那份。
//! 1. 發布開不開：現行版、試用轉正開；試用版、跟現行一樣、沒有舊工作（沒登記版號的不算）、改版用的表沒發布、
//!    發布的就是改版用的表、改版用的表開不成工作都不開，各說原因；開了那件在本週開始、走到第一格，
//!    事實是表名與版號、記一筆 `upgrades`、發一則通知；同一張表上一件還沒結束時新的那件等它。
//!
//! 保護不到：發布那行指令印的字（`table_versions.rs`）。
#![allow(clippy::unwrap_used, clippy::expect_used)]

mod engine_common;
mod store_common;

use engine_common::{
    Crash, DyingStore, MAX_ROUNDS, Point, Switch, at, log_path, status, tables_dir,
};
use foreman::engine::outside::AppendLog;
use foreman::engine::{Dispatch, Engine, Hand};
use foreman::store::read::Reader;
use foreman::store::writer::{Handle, Writer};
use foreman::store::{
    Actor, By, CheckResult, Edit, EditAct, ItemRow, ItemVerdict, JobId, JobRow, Millis, NewItem,
    NewJob, NoUpgrade, Opening, Publish, PublishOutcome, Published, Read, StoreError, SwitchAct,
    SwitchHow, UpgradeOpening, UpgradeWrite, Words,
};
use foreman::worker::collect::base_dir;
use foreman::worker::talks::talks_path;
use foreman_core::decide::{Event, Feedback, Status};
use foreman_core::snapshot::{Snapshot, freeze};
use foreman_core::table::{FileError, Value};
use rusqlite::Connection;
use std::cell::RefCell;
use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::rc::Rc;
use store_common::{clock, send, snapshot_of, temp_dir};

/// 三個關卡。
const G1: &str = r#"title = "三關"
name = "g"
format = 1

[[step]]
id = "look"
kind = "gate"
title = "先看一下"

[[step]]
id = "check"
kind = "gate"
title = "多看一次"

[[step]]
id = "final"
kind = "gate"
title = "最後確認"
reject_to = "look"
"#;

/// repo 的根。
fn repo() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
}

/// 凍結 repo 裡真的改版用的表；`prompt` 有給就換掉提示詞（測試用假 AI 的劇本）。
pub fn upgrade_snapshot(prompt: Option<&str>) -> Snapshot {
    let dir = repo().join("tables");
    let text = std::fs::read_to_string(dir.join("upgrade.toml")).unwrap();
    let read = |path: &str| match (path, prompt) {
        ("prompts/upgrade-judge.md", Some(p)) => Ok(p.to_string()),
        _ => std::fs::read_to_string(dir.join(path)).map_err(|_| FileError::Missing),
    };
    freeze(&text, &read).unwrap().0
}

/// G1 改標題當成另一版（內容不同就是另一份凍結）。
fn g(version: u32) -> String {
    G1.replace("三關", &format!("三關第 {version} 版"))
}

fn words(s: &str) -> Words {
    Words::new(s).unwrap()
}

struct Rig {
    db: PathBuf,
    _writer: Writer,
    h: Handle,
}

fn rig(name: &str) -> Rig {
    let db = temp_dir(&format!("upgrade-{name}")).join("foreman.db");
    let writer = Writer::open(&db, clock()).unwrap();
    let h = writer.handle();
    Rig {
        db,
        _writer: writer,
        h,
    }
}

impl Rig {
    fn publish_snap(&self, snapshot: Snapshot, trial: bool) -> Published {
        let p = Publish {
            snapshot,
            trial,
            why: words("加一關"),
        };
        self.h.publish_table(p, By::Cli).unwrap()
    }

    fn publish(&self, table: &str, trial: bool) -> Published {
        self.publish_snap(snapshot_of(table, "做一件事"), trial)
    }

    /// 開一件、直接在本週開始走（停在第一關）。
    fn open(&self, table: &str) -> JobId {
        self.h
            .open_job(NewJob {
                stream: None,
                project: "foreman".to_string(),
                title: "舊工作".to_string(),
                snapshot: snapshot_of(table, "做一件事"),
                given: BTreeMap::new(),
                after: Vec::new(),
                not_before: None,
                moved_from: None,
                by: By::Cli,
                opening: Opening::StartNow,
            })
            .unwrap()
    }

    fn conn(&self) -> Connection {
        Connection::open(&self.db).unwrap()
    }

    fn jobs(&self) -> i64 {
        self.conn()
            .query_row("SELECT count(*) FROM jobs", [], |r| r.get(0))
            .unwrap()
    }
}

fn opened(p: &Published) -> (JobId, i64, i64) {
    match p.upgrade {
        UpgradeOpening::Opened {
            job,
            old,
            done_before,
        } => (job, old, done_before),
        ref other => panic!("沒開改版工作：{other:?}"),
    }
}

fn skipped(p: &Published) -> NoUpgrade {
    match &p.upgrade {
        UpgradeOpening::Skipped { why } => why.clone(),
        other => panic!("開了改版工作：{other:?}"),
    }
}

#[test]
fn publishing_a_current_version_opens_an_upgrade_job_only_when_there_is_work() {
    let r = rig("open");
    let changes = r.h.subscribe().unwrap();
    // 發布之前開的（沒登記版號）不算舊工作。
    let unregistered = r.open(&g(0));
    assert_eq!(skipped(&r.publish(&g(1), false)), NoUpgrade::NoOld);
    let (a, b) = (r.open(&g(1)), r.open(&g(1)));
    // 改版用的表還沒發布：不開，說有幾件舊工作。
    assert_eq!(
        skipped(&r.publish(&g(2), false)),
        NoUpgrade::NoUpgradeTable { old: 2 }
    );
    // 發布改版用的表本身：不開。
    let up = r.publish_snap(upgrade_snapshot(None), false);
    assert_eq!(skipped(&up), NoUpgrade::IsUpgrade);
    let before = r.jobs();
    while changes.try_recv().is_ok() {}

    // 第 3 版：用第 1、2 版的舊工作都算（第 2 版這時沒有工作，a、b 在第 1 版）。
    let p = r.publish(&g(3), false);
    assert_eq!(p.outcome, PublishOutcome::Current { replaced: Some(2) });
    let (job, old, done_before) = opened(&p);
    assert_eq!((old, done_before), (2, 0));
    assert_eq!(r.jobs(), before + 1);
    let got: Vec<_> = changes.try_iter().map(|c| (c.job, c.version)).collect();
    assert_eq!(got, [(job, 1)], "開了改版工作要發那件的通知");
    let row = match Reader::open(&r.db).unwrap().job(job).unwrap().unwrap() {
        Read::Ok(x) => x.row,
        Read::Unreadable(u) => panic!("{}", u.error),
    };
    assert_eq!(row.title, "改版：g 第 1 版 → 第 3 版");
    assert_eq!(row.project, "foreman");
    assert_eq!(
        row.job.facts,
        BTreeMap::from([
            ("table".to_string(), Value::Str("g".to_string())),
            ("to".to_string(), Value::Int(3)),
        ])
    );
    // 本週、開始了，走到第一格（list，程式格子）等巡查做。
    assert!(row.started);
    assert!(matches!(row.job.status, Status::Running { step: 0, .. }));
    let (table, to): (String, i64) = r
        .conn()
        .query_row(
            "SELECT table_name, to_version FROM upgrades WHERE job_id = ?1",
            [job],
            |x| Ok((x.get(0)?, x.get(1)?)),
        )
        .unwrap();
    assert_eq!((table.as_str(), to), ("g", 3));
    // 舊工作本身沒被動。
    for j in [a, b, unregistered] {
        assert!(matches!(
            status(&r.db, j),
            Status::WaitingYou { step: 0, .. }
        ));
    }

    // 試用版、跟現行一樣：不開。
    let jobs = r.jobs();
    assert_eq!(skipped(&r.publish(&g(4), true)), NoUpgrade::NotCurrent);
    assert_eq!(skipped(&r.publish(&g(3), false)), NoUpgrade::NotCurrent);
    assert_eq!(r.jobs(), jobs);
    // 試用版轉正：開，等上一件改版做完才開始。
    let p = r.publish(&g(4), false);
    assert_eq!(p.outcome, PublishOutcome::Promoted { replaced: 3 });
    let (second, old, _) = opened(&p);
    assert_eq!(old, 2);
    assert_eq!(status(&r.db, second), Status::Pending);
    let waits: Vec<JobId> = r
        .conn()
        .prepare("SELECT waits_for FROM job_waits WHERE job_id = ?1")
        .unwrap()
        .query_map([second], |x| x.get(0))
        .unwrap()
        .collect::<Result<_, _>>()
        .unwrap();
    assert_eq!(waits, [job]);
    // 改版用的表發布新版：它自己的工作不開改版工作。
    let up2 = r.publish_snap(upgrade_snapshot(Some("另一份提示詞")), false);
    assert_eq!(skipped(&up2), NoUpgrade::IsUpgrade);
}

#[test]
fn an_upgrade_table_that_cannot_open_a_job_does_not_block_publishing() {
    let r = rig("bad-upgrade-table");
    // 名字叫 upgrade、卻沒宣告 table 與 to 的表。
    let bad = G1.replace("name = \"g\"", "name = \"upgrade\"");
    r.publish(&bad, false);
    r.publish(&g(1), false);
    r.open(&g(1));
    let jobs = r.jobs();
    let p = r.publish(&g(2), false);
    assert_eq!(p.outcome, PublishOutcome::Current { replaced: Some(1) });
    match skipped(&p) {
        NoUpgrade::BadUpgradeTable { old: 1, detail } => assert!(!detail.is_empty()),
        other => panic!("{other:?}"),
    }
    assert_eq!(r.jobs(), jobs, "開不成就一件都沒開");
    let current: i64 = r
        .conn()
        .query_row("SELECT current FROM tables WHERE name = 'g'", [], |x| {
            x.get(0)
        })
        .unwrap();
    assert_eq!(current, 2, "發布照樣算數");
}

// ───────────── 2～6：改版工作照表走完（巡查＋假 AI） ─────────────

/// 舊版：兩個關卡、一格 AI、最後一關（退回 look）。第 2 版只改 check 的標題；第 3 版在 look 後面加一關 mockup。
fn d(version: u32) -> String {
    let check = if version >= 2 {
        "多看一次（改）"
    } else {
        "多看一次"
    };
    let mockup = if version >= 3 {
        "[[step]]\nid = \"mockup\"\nkind = \"gate\"\ntitle = \"看示意圖\"\n\n"
    } else {
        ""
    };
    format!(
        r#"title = "四格"
name = "d"
format = 1

[[step]]
id = "look"
kind = "gate"
title = "先看一下"

{mockup}[[step]]
id = "check"
kind = "gate"
title = "{check}"

[[step]]
id = "draft"
kind = "ai"
prompt = "p/a.md"

[[step]]
id = "final"
kind = "gate"
title = "最後確認"
reject_to = "look"
"#
    )
}

/// 假 AI 的共用狀態：改版工作的 judge 每叫一次寫一份答案（`None` 就不寫），記下題目檔與當時的退回原因；
/// 一般工作的 AI 格子直接交過，`hold` 裡的先不交（一直「AI 正在跑」，拿掉後下一輪交）。
#[derive(Default)]
struct Ai {
    answers: VecDeque<Option<String>>,
    /// 每次叫 judge：（改版工作, 第幾次進格, 題目檔全文, 那時的退回原因）。
    judged: Vec<(JobId, u32, String, Vec<Feedback>)>,
    hold: BTreeSet<JobId>,
    started: BTreeSet<(JobId, u64)>,
    pending: BTreeSet<(JobId, u64)>,
}

#[derive(Clone)]
struct Judge {
    ai: Rc<RefCell<Ai>>,
    h: Handle,
    db: PathBuf,
    work: PathBuf,
}

impl Hand for Judge {
    fn start(&mut self, _: Millis, job: JobId, _: usize, run: u64, entry: u32) -> Dispatch {
        let mut ai = self.ai.borrow_mut();
        // 同一個執行編號再交一次（被砍重來）：不寫第二份答案。
        if !ai.started.insert((job, run)) {
            return Dispatch::Done;
        }
        let reader = Reader::open(&self.db).unwrap();
        if reader.upgrade(job).unwrap().is_some() {
            let dir = self.work.join(format!("j{job}")).join("upgrade");
            let input =
                std::fs::read_to_string(dir.join("input.md")).expect("叫 AI 判之前題目檔要寫好");
            let feedback = match reader.job(job).unwrap().unwrap() {
                Read::Ok(x) => x.row.job.feedback,
                Read::Unreadable(u) => panic!("{}", u.error),
            };
            ai.judged.push((job, entry, input, feedback));
            if let Some(Some(answer)) = ai.answers.pop_front() {
                std::fs::write(dir.join("answer.json"), answer).unwrap();
            }
        }
        ai.pending.insert((job, run));
        Dispatch::Done
    }
    fn stop(&mut self, _: Millis, _: JobId, _: u64) -> Dispatch {
        Dispatch::Done
    }
    fn tick(&mut self, _: Millis) {
        let ai = self.ai.borrow();
        let pending: Vec<(JobId, u64)> = ai
            .pending
            .iter()
            .filter(|(j, _)| !ai.hold.contains(j))
            .copied()
            .collect();
        drop(ai);
        for (job, run) in pending {
            let event = Event::Passed {
                run,
                facts: BTreeMap::new(),
                children: None,
                report: Default::default(),
            };
            match send(&self.h, job, event, Actor::Program) {
                Ok(_) | Err(StoreError::Refused(_)) => {
                    self.ai.borrow_mut().pending.remove(&(job, run));
                }
                Err(e) => panic!("假 AI 交回工作 {job} 失敗：{e}"),
            }
        }
    }
}

type TestEngine = Engine<DyingStore, Judge, AppendLog>;

/// 一件的判斷寫成答案檔的一筆。
fn one(job: JobId, verdict: &str, back_to: Option<&str>) -> serde_json::Value {
    let mut v =
        serde_json::json!({"job": job, "verdict": verdict, "reason": format!("工作 {job} 的理由")});
    if let Some(b) = back_to {
        v["back_to"] = serde_json::json!(b);
    }
    v
}

fn answer(items: Vec<serde_json::Value>) -> Option<String> {
    Some(serde_json::json!({"summary": "在 look 後面加了一關看示意圖", "items": items}).to_string())
}

impl Rig {
    fn ai(&self) -> Rc<RefCell<Ai>> {
        Rc::new(RefCell::new(Ai::default()))
    }

    fn work(&self) -> PathBuf {
        self.db.with_file_name("foreman.db-work")
    }

    /// 工人的執行資料夾（對話編號紀錄檔與底放這裡）；這支測試的 AI 是假的，只用來看搬開。
    fn runs(&self) -> PathBuf {
        self.db.with_file_name("foreman.db-runs")
    }

    /// 起一支巡查；`crash` 是「死了」的開關。
    fn engine(&self, ai: &Rc<RefCell<Ai>>, crash: Switch) -> TestEngine {
        let hand = Judge {
            ai: ai.clone(),
            h: self.h.clone(),
            db: self.db.clone(),
            work: self.work(),
        };
        let store = DyingStore {
            inner: self.h.clone(),
            crash,
        };
        Engine::new(
            store,
            Reader::open(&self.db).unwrap(),
            hand,
            AppendLog::new(log_path(&self.db)),
            tables_dir(&self.db),
        )
        .with_work(self.work(), self.runs())
    }

    /// 巡到 `done` 成立；巡查死了就換一支新的接著巡（`crash` 只裝在第一支）。回換過幾支。
    fn drive(&self, ai: &Rc<RefCell<Ai>>, crash: Switch, done: &dyn Fn(&Rig) -> bool) -> u32 {
        let mut sw = crash;
        let mut e = self.engine(ai, sw.clone());
        let mut restarts = 0;
        for round in 0..MAX_ROUNDS {
            if done(self) {
                return restarts;
            }
            e.tick(at(round)).unwrap();
            if sw.borrow().dead {
                sw = Crash::armed(None);
                e = self.engine(ai, sw.clone());
                restarts += 1;
            }
        }
        panic!("巡了 {MAX_ROUNDS} 輪還沒到");
    }

    fn row(&self, job: JobId) -> JobRow {
        match Reader::open(&self.db).unwrap().job(job).unwrap().unwrap() {
            Read::Ok(x) => x.row,
            Read::Unreadable(u) => panic!("{}", u.error),
        }
    }

    fn approve(&self, job: JobId) {
        let Status::WaitingYou { run, .. } = status(&self.db, job) else {
            panic!("工作 {job} 沒停著等你：{:?}", status(&self.db, job));
        };
        send(&self.h, job, Event::Approve { run }, Actor::Program).unwrap();
    }

    fn items(&self, upgrade: JobId) -> BTreeMap<JobId, ItemRow> {
        Reader::open(&self.db)
            .unwrap()
            .upgrade_items(upgrade)
            .unwrap()
            .into_iter()
            .map(|i| (i.target, i))
            .collect()
    }

    /// 這件被換過幾次（誰換的）。
    fn switched_by(&self, job: JobId) -> Vec<String> {
        self.conn()
            .prepare("SELECT actor FROM job_switches WHERE job_id = ?1 ORDER BY id")
            .unwrap()
            .query_map([job], |x| x.get(0))
            .unwrap()
            .collect::<Result<_, _>>()
            .unwrap()
    }

    fn show(&self, job: JobId) -> String {
        let out = Command::new(env!("CARGO_BIN_EXE_foreman"))
            .args(["upgrade", "show", &job.to_string(), "--db"])
            .arg(&self.db)
            .output()
            .unwrap();
        assert_eq!(out.status.code(), Some(0), "{out:?}");
        String::from_utf8(out.stdout).unwrap()
    }
}

/// 停在「先看 AI 怎麼判」那關（改版表的第 4 格）。
fn at_look(r: &Rig, up: JobId) -> bool {
    matches!(status(&r.db, up), Status::WaitingYou { step: 3, .. })
}

fn finished(r: &Rig, up: JobId) -> bool {
    status(&r.db, up) == Status::Done
}

/// 照 `d(1)` 發布、開 `n` 件，各自往前按到 `stops[i]` 那格（0 look、1 check、3 final；2 是 AI 格，`hold` 住）。
fn old_jobs(r: &Rig, ai: &Rc<RefCell<Ai>>, version: u32, stops: &[usize]) -> Vec<JobId> {
    let jobs: Vec<JobId> = stops.iter().map(|_| r.open(&d(version))).collect();
    for (j, stop) in jobs.iter().zip(stops) {
        for _ in 0..(*stop).min(2) {
            r.approve(*j);
        }
        if *stop == 2 {
            ai.borrow_mut().hold.insert(*j);
        }
    }
    let want: Vec<(JobId, usize)> = jobs.iter().copied().zip(stops.iter().copied()).collect();
    r.drive(ai, Crash::armed(None), &|r| {
        want.iter().all(|(j, s)| match status(&r.db, *j) {
            Status::WaitingYou { step, .. } | Status::Running { step, .. } => step == *s,
            _ => false,
        })
    });
    jobs
}

#[test]
fn an_upgrade_job_judges_rechecks_stops_for_you_and_switches_only_what_did_not_move() {
    let r = rig("walk");
    let ai = r.ai();
    r.publish(&d(1), false);
    // 第 1 版：j1、j5 在 look，j2、j3 在 final，j7 的 AI 正在跑，j8 在 check。
    let v1 = old_jobs(&r, &ai, 1, &[0, 3, 3, 0, 2, 1]);
    let [j1, j2, j3, j5, j7, j8] = v1[..] else {
        unreachable!()
    };
    r.publish(&d(2), false);
    // 第 2 版：j4 在 check，j6、j9 在 look。
    let v2 = old_jobs(&r, &ai, 2, &[1, 0, 0]);
    let [j4, j6, j9] = v2[..] else { unreachable!() };
    r.publish_snap(upgrade_snapshot(None), false);
    let all: Vec<JobId> = v1.iter().chain(&v2).copied().collect();
    let before: BTreeMap<JobId, String> = all.iter().map(|j| (*j, r.row(*j).fingerprint)).collect();

    let p = r.publish(&d(3), false);
    let (up, old, _) = opened(&p);
    assert_eq!(old, 9);
    let unsure = serde_json::json!({"job": j4, "verdict": "unsure", "reason": "看不出計畫還有沒有用",
        "choices": [{"key": "a", "verdict": "move_back", "back_to": "mockup", "text": "退回看示意圖"},
                    {"key": "b", "verdict": "keep_old", "text": "照舊版做完"}]});
    let round = |j5_how: serde_json::Value| {
        answer(vec![
            one(j1, "move_on", None),
            one(j2, "move_back", Some("mockup")),
            one(j3, "keep_old", None),
            unsure.clone(),
            j5_how,
            one(j6, "move_back", Some("nope")),
            one(j8, "move_on", None),
            one(j9, "move_on", None),
        ])
    };
    ai.borrow_mut().answers.extend([
        round(one(j5, "move_back", Some("final"))),
        round(one(j5, "move_on", None)),
    ]);
    // AI 判的時候 j8 被核准、走進 AI 格：判斷照列出那一刻檢查，不算 AI 判錯。
    r.drive(&ai, Crash::armed(None), &|r| {
        matches!(status(&r.db, up), Status::Running { step: 1, .. })
    });
    ai.borrow_mut().hold.insert(j8);
    r.approve(j8);
    r.drive(&ai, Crash::armed(None), &|r| at_look(r, up));

    // 第一次 j5、j6 做不到：整批退回、原因寫給 AI；第二次 j5 改好，j6 還錯就改成拿不準。
    let judged = ai.borrow().judged.clone();
    assert_eq!(judged.len(), 2, "判了兩次");
    let input = &judged[0].2;
    for want in [
        "## 第 1 版 → 第 3 版",
        "## 第 2 版 → 第 3 版",
        "- 第 2 版：加一關",
        "- mockup：新加",
        "- check：改了",
        &format!("#### 工作 {j1}「舊工作」"),
        "move_back 到 look",
        "答案檔格式",
    ] {
        assert!(input.contains(want), "題目檔沒有「{want}」：\n{input}");
    }
    assert!(
        !input.contains(&format!("#### 工作 {j7}")),
        "AI 在跑的不給判"
    );
    assert!(judged[0].3.is_empty());
    let told: Vec<&str> = judged[1].3.iter().map(|f| f.reason.as_str()).collect();
    assert!(
        told.iter()
            .any(|t| t.contains(&format!("工作 {j5}")) && t.contains(&format!("工作 {j6}"))),
        "{told:?}"
    );
    let items = r.items(up);
    let verdict = |j: JobId| items[&j].verdict.clone();
    assert_eq!(verdict(j5).as_deref(), Some("move_on"));
    assert_eq!(items[&j5].failed_at.len(), 1);
    assert_eq!(verdict(j6).as_deref(), Some("unsure"));
    assert_eq!(items[&j6].failed_at.len(), 2);
    assert!(items[&j6].problem.as_deref().unwrap().contains("nope"));
    assert_eq!(verdict(j8).as_deref(), Some("move_on"));
    assert_eq!(items[&j2].back_to.as_deref(), Some("mockup"));
    assert_eq!(
        (items[&j7].outcome.as_str(), verdict(j7)),
        ("running", None)
    );
    let choices: serde_json::Value =
        serde_json::from_str(items[&j4].choices.as_deref().unwrap()).unwrap();
    assert_eq!(choices.as_array().unwrap().len(), 2);
    for j in &all {
        assert_eq!(
            r.row(*j).fingerprint,
            before[j],
            "判完還沒核准，工作 {j} 不換"
        );
    }
    let shown = r.show(up);
    for want in [
        format!(
            "改版工作 {up}：d 第 1、2 版 → 第 3 版「加一關」　停在第 4 格 look「先看 AI 怎麼判」等你"
        ),
        "判了兩次都做不到，改成拿不準：「換到新版、退回重做」做不到：新版沒有 nope 這一格"
            .to_string(),
        "AI：在 look 後面加了一關看示意圖".to_string(),
        format!("工作 {j2}「舊工作」停在 final → 換到新版、退回 mockup 重做：工作 {j2} 的理由"),
        format!("工作 {j7}「舊工作」停在 draft：列出時 AI 正在跑，照舊版走"),
        "a）退回看示意圖：foreman job switch".to_string(),
        "b）照舊版做完：不用動".to_string(),
        format!("照這樣換：foreman job approve {up} --seen"),
    ] {
        assert!(shown.contains(&want), "報告沒有「{want}」：\n{shown}");
    }

    // 你在看的時候：改了 j1 的標題（不算動過）、手動把 j9 換到第 3 版。
    let seen = r.row(j1).version;
    r.h.edit_job(EditAct {
        job: j1,
        edit: Edit::Title(words("改過標題")),
        actor: Actor::Cli { seen },
    })
    .unwrap();
    r.h.switch_table(SwitchAct {
        job: j9,
        to: 3,
        how: SwitchHow::MoveOn,
        why: words("我先換"),
        seen: r.row(j9).version,
        by: By::Cli,
    })
    .unwrap();
    r.approve(up);
    r.drive(&ai, Crash::armed(None), &|r| finished(r, up));

    let items = r.items(up);
    let outcome = |j: JobId| items[&j].outcome.clone();
    let got: Vec<String> = [j1, j2, j3, j4, j5, j6, j7, j8, j9]
        .iter()
        .map(|j| outcome(*j))
        .collect();
    assert_eq!(
        got,
        [
            "applied",
            "applied",
            "kept",
            "unsure",
            "applied",
            "unsure",
            "running",
            "moved",
            "switched_by_hand"
        ]
    );
    for j in [j1, j2, j5] {
        assert_eq!(r.switched_by(j), ["program"], "工作 {j} 由改版工作換一次");
        assert!(items[&j].switch_id.is_some());
    }
    assert_eq!(r.switched_by(j9), ["cli"]);
    for j in [j3, j4, j6, j7, j8] {
        assert_eq!(r.switched_by(j), Vec::<String>::new());
        assert_eq!(r.row(j).fingerprint, before[&j], "工作 {j} 照舊版");
    }
    assert!(
        matches!(status(&r.db, j2), Status::WaitingYou { step: 1, .. }),
        "j2 退回 mockup"
    );
    let shown = r.show(up);
    for want in [
        format!("工作 {j2}「舊工作」停在 final：已換到第 3 版，退回 mockup"),
        format!(
            "換錯了：foreman job switch-back {j2} --seen {} --why",
            r.row(j2).version
        ),
        format!("工作 {j1}「改過標題」停在 look：已換到第 3 版，接著走"),
        "：拿不準，照舊版做完".to_string(),
        format!(
            "a）退回看示意圖：foreman job switch {j4} --seen {}",
            r.row(j4).version
        ),
        "b）照舊版做完：不用動".to_string(),
        "--to 3 --back-to mockup --why <原因>".to_string(),
        format!("工作 {j8}「舊工作」停在 check：判斷後動過，沒換"),
        format!("工作 {j9}「舊工作」停在 look：你手動換過，現在用第 3 版"),
    ] {
        assert!(shown.contains(&want), "報告沒有「{want}」：\n{shown}");
    }
    assert!(!shown.contains("照這樣換"), "走完了不印核准");

    // 全部放行走到做完：換過去的照新版經過 mockup，照舊的沒有。
    ai.borrow_mut().hold.clear();
    r.drive(&ai, Crash::armed(None), &|r| {
        for j in &all {
            if let Status::WaitingYou { .. } = status(&r.db, *j) {
                r.approve(*j);
            }
        }
        all.iter().all(|j| status(&r.db, *j) == Status::Done)
    });
    for j in [j1, j2, j5, j9] {
        assert!(
            r.row(j).job.entries.get(&1).copied().unwrap_or(0) > 0,
            "工作 {j} 照新版走過 mockup"
        );
    }
    for j in [j3, j4, j6, j7, j8] {
        assert_eq!(r.row(j).fingerprint, before[&j]);
    }
}

#[test]
fn rejecting_at_look_reruns_the_ai_with_your_note_and_counts_mistakes_afresh() {
    let r = rig("reject");
    let ai = r.ai();
    r.publish(&d(1), false);
    let [j] = old_jobs(&r, &ai, 1, &[3])[..] else {
        unreachable!()
    };
    r.publish_snap(upgrade_snapshot(None), false);
    let (up, _, _) = opened(&r.publish(&d(3), false));
    ai.borrow_mut().answers.extend([
        answer(vec![one(j, "move_back", Some("nope"))]),
        answer(vec![one(j, "move_on", None)]),
        // 退回之後：沒寫新的答案檔，再來才改好。
        None,
        answer(vec![one(j, "move_back", Some("look"))]),
    ]);
    r.drive(&ai, Crash::armed(None), &|r| at_look(r, up));
    assert_eq!(r.items(up)[&j].verdict.as_deref(), Some("move_on"));
    let Status::WaitingYou { run, .. } = status(&r.db, up) else {
        unreachable!()
    };
    let note = "它沒看過示意圖，退回 look 重來";
    send(
        &r.h,
        up,
        Event::Reject {
            run,
            note: note.to_string(),
        },
        Actor::Program,
    )
    .unwrap();
    r.drive(&ai, Crash::armed(None), &|r| at_look(r, up));

    let judged = ai.borrow().judged.clone();
    assert_eq!(judged.len(), 4);
    assert!(
        judged[2].3.iter().any(|f| f.by_you && f.reason == note),
        "{:?}",
        judged[2].3
    );
    assert!(
        judged[3].3.iter().any(|f| f.reason.contains("沒交答案檔")),
        "退回後沒交答案檔算第一次不過、再判一次：{:?}",
        judged[3].3
    );
    let item = &r.items(up)[&j];
    assert_eq!(
        (item.verdict.as_deref(), item.back_to.as_deref()),
        (Some("move_back"), Some("look"))
    );
    assert_eq!(item.failed_at.len(), 2);
    r.approve(up);
    r.drive(&ai, Crash::armed(None), &|r| finished(r, up));
    assert_eq!(r.items(up)[&j].outcome, "applied");
    assert!(matches!(
        status(&r.db, j),
        Status::WaitingYou { step: 0, .. }
    ));
}

#[test]
fn the_first_three_upgrades_stop_for_you_later_ones_only_when_unsure() {
    let r = rig("preview");
    let ai = r.ai();
    let variant = |k: u32| d(3).replace("四格", &format!("四格 {k}"));
    r.publish_snap(upgrade_snapshot(None), false);
    r.publish(&variant(0), false);
    let j = r.open(&variant(0));
    let mut stopped = Vec::new();
    for k in 1..=5 {
        let (up, _, done_before) = opened(&r.publish(&variant(k), false));
        assert_eq!(done_before, i64::from(k) - 1);
        let item = if k == 5 {
            serde_json::json!({"job": j, "verdict": "unsure", "reason": "拿不準",
                "choices": [{"key": "a", "verdict": "move_on", "text": "接著走"},
                            {"key": "b", "verdict": "keep_old", "text": "照舊"}]})
        } else {
            one(j, "move_on", None)
        };
        ai.borrow_mut().answers.push_back(answer(vec![item]));
        r.drive(&ai, Crash::armed(None), &|r| {
            at_look(r, up) || finished(r, up)
        });
        stopped.push(at_look(&r, up));
        if at_look(&r, up) {
            r.approve(up);
            r.drive(&ai, Crash::armed(None), &|r| finished(r, up));
        }
    }
    assert_eq!(stopped, [true, true, true, false, true]);
}

#[test]
fn an_upgrade_whose_version_was_replaced_before_its_turn_ends_without_judging() {
    let r = rig("replaced");
    let ai = r.ai();
    r.publish_snap(upgrade_snapshot(None), false);
    r.publish(&d(1), false);
    let j = r.open(&d(1));
    let (first, _, _) = opened(&r.publish(&d(2), false));
    let (second, _, _) = opened(&r.publish(&d(3), false));
    ai.borrow_mut()
        .answers
        .push_back(answer(vec![one(j, "move_on", None)]));
    r.drive(&ai, Crash::armed(None), &|r| at_look(r, second));
    assert!(finished(&r, first));
    let up = Reader::open(&r.db)
        .unwrap()
        .upgrade(first)
        .unwrap()
        .unwrap();
    assert!(up.summary.unwrap().contains("被第 3 版取代"));
    assert!(r.items(first).is_empty());
    assert_eq!(ai.borrow().judged.len(), 1, "被取代的那件不叫 AI");
    r.approve(second);
    r.drive(&ai, Crash::armed(None), &|r| finished(r, second));
    assert_eq!(r.items(second)[&j].outcome, "applied");
}

/// 小情境：三件在 look，j2 第一次判錯。回（rig、AI、三件、改版工作）。
fn small(name: &str) -> (Rig, Rc<RefCell<Ai>>, [JobId; 3], JobId) {
    let r = rig(name);
    let ai = r.ai();
    r.publish(&d(1), false);
    let [a, b, c] = old_jobs(&r, &ai, 1, &[0, 0, 0])[..] else {
        unreachable!()
    };
    r.publish_snap(upgrade_snapshot(None), false);
    let (up, _, _) = opened(&r.publish(&d(3), false));
    ai.borrow_mut().answers.extend([
        answer(vec![
            one(a, "move_on", None),
            one(b, "move_back", Some("final")),
            one(c, "keep_old", None),
        ]),
        answer(vec![
            one(a, "move_on", None),
            one(b, "move_on", None),
            one(c, "keep_old", None),
        ]),
    ]);
    (r, ai, [a, b, c], up)
}

/// 走完：停在 look 就核准。
fn run_through(r: &Rig, ai: &Rc<RefCell<Ai>>, up: JobId, crash: Switch) -> u32 {
    r.drive(ai, crash, &|r| {
        if at_look(r, up) {
            r.approve(up);
        }
        finished(r, up)
    })
}

#[test]
fn killing_the_control_program_at_any_upgrade_write_never_switches_twice_or_miscounts() {
    let (r, ai, _, up) = small("crash-clean");
    let crash = Crash::armed(None);
    run_through(&r, &ai, up, crash.clone());
    let passes = crash.borrow().passed.clone();
    let clean = (r.items(up), ai.borrow().judged.len());
    assert_eq!(clean.1, 2);
    let mut tried = 0;
    for point in [Point::BeforeUpgrade, Point::AfterUpgrade] {
        let n = passes[&format!("{point:?}")];
        assert!(n >= 4, "list、兩次 check、apply 都經過：{passes:?}");
        for k in 1..=n {
            let (r, ai, [a, b, c], up) = small(&format!("crash-{point:?}-{k}"));
            let restarts = run_through(&r, &ai, up, Crash::armed(Some((point, k))));
            assert_eq!(restarts, 1, "{point:?} 第 {k} 次");
            let items = r.items(up);
            let outcomes: Vec<&str> = [a, b, c]
                .iter()
                .map(|j| items[j].outcome.as_str())
                .collect();
            assert_eq!(
                outcomes,
                ["applied", "applied", "kept"],
                "{point:?} 第 {k} 次"
            );
            assert_eq!(r.switched_by(a), ["program"], "{point:?} 第 {k} 次");
            assert_eq!(r.switched_by(b), ["program"], "{point:?} 第 {k} 次");
            assert_eq!(
                items[&b].failed_at.len(),
                1,
                "判錯不多算：{point:?} 第 {k} 次"
            );
            assert_eq!(
                ai.borrow().judged.len(),
                2,
                "不白退一次：{point:?} 第 {k} 次"
            );
            tried += 1;
        }
    }
    println!("砍了 {tried} 次");
}

/// 改版工作現在那一格的執行編號（在跑才有）。
fn run_now(r: &Rig, up: JobId) -> u64 {
    match status(&r.db, up) {
        Status::Running { run, .. } => run,
        other => panic!("改版工作 {up} 沒在跑：{other:?}"),
    }
}

#[test]
fn applying_skips_items_that_moved_in_any_way_and_keeps_going_past_a_refused_one() {
    // 直接對寫入端送三格的結果（不經巡查與 AI 檢查），把「列出那一刻」的狀態逐欄改一項，
    // 模擬判斷之後那件只動了那一欄：每一欄都要擋下；換不過去的那件不拖住同一批後面的。
    let r = rig("apply-fields");
    r.publish_snap(upgrade_snapshot(None), false);
    r.publish(&d(1), false);
    let jobs: Vec<JobId> = (0..6).map(|_| r.open(&d(1))).collect();
    let (up, _, _) = opened(&r.publish(&d(3), false));
    let fp = r.row(jobs[0]).fingerprint;
    let mut items = Vec::new();
    for (k, j) in jobs.iter().enumerate() {
        let mut listed = r.row(*j).job;
        match k {
            1 => listed.status = Status::Pending,
            2 => {
                listed.facts.insert("extra".to_string(), Value::Bool(true));
            }
            3 => listed.feedback.push(Feedback {
                from: 0,
                reason: "之前的退回".to_string(),
                by_you: true,
            }),
            4 => {
                listed.entries.insert(0, 9);
            }
            _ => {}
        }
        items.push(NewItem {
            target: *j,
            from_version: 1,
            from_fp: fp.clone(),
            listed,
            cell: Some("look".to_string()),
            running: false,
        });
    }
    let list = UpgradeWrite::List {
        job: up,
        run: run_now(&r, up),
        items,
        preview: false,
        summary: None,
        judge: 6,
    };
    r.h.upgrade(list).unwrap();
    let event = Event::Passed {
        run: run_now(&r, up),
        facts: BTreeMap::new(),
        children: None,
        report: Default::default(),
    };
    send(&r.h, up, event, Actor::Program).unwrap();
    // 第 0 件（實際排第一）退回一格新版沒有的：檢查那層繞過了，換的時候才被擋。
    let verdict = |k: usize, j: JobId| ItemVerdict {
        target: j,
        verdict: if k == 0 { "move_back" } else { "move_on" },
        back_to: (k == 0).then(|| "zzz".to_string()),
        reason: "理由".to_string(),
        choices: None,
        problem: None,
    };
    let check = UpgradeWrite::Check {
        job: up,
        run: run_now(&r, up),
        entry: 1,
        failed: Vec::new(),
        verdicts: jobs
            .iter()
            .enumerate()
            .map(|(k, j)| verdict(k, *j))
            .collect(),
        summary: None,
        result: CheckResult::Pass { stop: false },
    };
    r.h.upgrade(check).unwrap();
    r.h.upgrade(UpgradeWrite::Apply {
        job: up,
        run: run_now(&r, up),
    })
    .unwrap();
    assert!(finished(&r, up));
    let items = r.items(up);
    let got: Vec<&str> = jobs.iter().map(|j| items[j].outcome.as_str()).collect();
    assert_eq!(
        got,
        ["moved", "moved", "moved", "moved", "moved", "applied"]
    );
    assert!(
        items[&jobs[0]]
            .problem
            .as_deref()
            .unwrap()
            .contains("換不過去"),
        "{:?}",
        items[&jobs[0]].problem
    );
    for j in &jobs[..5] {
        assert_eq!(r.switched_by(*j), Vec::<String>::new());
        assert_eq!(r.row(*j).fingerprint, fp);
    }
    assert_eq!(r.switched_by(jobs[5]), ["program"]);
}

#[test]
fn a_work_folder_left_by_another_database_is_moved_aside_not_reused() {
    let r = rig("stale-work");
    let ai = r.ai();
    r.publish(&d(1), false);
    let [j] = old_jobs(&r, &ai, 1, &[0])[..] else {
        unreachable!()
    };
    r.publish_snap(upgrade_snapshot(None), false);
    let (up, _, _) = opened(&r.publish(&d(3), false));
    // 資料檔重建、編號重來：AI 資料夾裡還留著別件的記號與用過的答案。
    let dir = r.work().join(format!("j{up}")).join("upgrade").join("used");
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(
        r.work().join(format!("j{up}.owner")),
        r#"{"format":1,"created_at":1}"#,
    )
    .unwrap();
    std::fs::write(
        dir.join("answer-1.json"),
        answer(vec![one(j, "keep_old", None)]).unwrap(),
    )
    .unwrap();
    // 執行資料夾那邊也留著別件的對話編號紀錄檔與底：正式派工認記號，這裡寫上記號後就不會再搬，要在這裡一起搬。
    let talks = talks_path(&r.runs(), up);
    let base = base_dir(&r.runs(), up);
    std::fs::create_dir_all(&base).unwrap();
    std::fs::write(&talks, "別件的對話").unwrap();
    ai.borrow_mut()
        .answers
        .push_back(answer(vec![one(j, "move_on", None)]));
    r.drive(&ai, Crash::armed(None), &|r| at_look(r, up));
    assert_eq!(
        r.items(up)[&j].verdict.as_deref(),
        Some("move_on"),
        "用的是這次交的答案"
    );
    let moved_aside = std::fs::read_dir(r.work())
        .unwrap()
        .filter(|e| {
            e.as_ref()
                .unwrap()
                .file_name()
                .to_string_lossy()
                .starts_with(&format!("j{up}.old-"))
        })
        .count();
    assert_eq!(moved_aside, 1);
    assert!(!talks.exists(), "別件的對話編號紀錄檔搬開了");
    assert!(!base.exists(), "別件的底搬開了");
}

#[test]
fn a_database_read_error_is_retried_next_round_not_parked() {
    let r = rig("db-error");
    let ai = r.ai();
    r.publish(&d(1), false);
    let [j] = old_jobs(&r, &ai, 1, &[0])[..] else {
        unreachable!()
    };
    r.publish_snap(upgrade_snapshot(None), false);
    let (up, _, _) = opened(&r.publish(&d(3), false));
    ai.borrow_mut()
        .answers
        .push_back(answer(vec![one(j, "move_on", None)]));
    // list 那格讀改版的件時資料檔出錯：巡查下一輪再來，不停下等人。
    r.conn()
        .execute_batch("ALTER TABLE upgrade_items RENAME TO hidden")
        .unwrap();
    let mut e = r.engine(&ai, Crash::armed(None));
    for round in 0..3 {
        e.tick(at(round)).unwrap();
    }
    assert!(
        matches!(status(&r.db, up), Status::Running { step: 0, .. }),
        "{:?}",
        status(&r.db, up)
    );
    r.conn()
        .execute_batch("ALTER TABLE hidden RENAME TO upgrade_items")
        .unwrap();
    drop(e);
    r.drive(&ai, Crash::armed(None), &|r| at_look(r, up));
}

#[test]
fn upgrade_show_says_what_is_wrong_with_its_arguments() {
    let r = rig("show-args");
    r.publish(&d(1), false);
    let j = r.open(&d(1));
    let run = |args: &[&str]| {
        let out = Command::new(env!("CARGO_BIN_EXE_foreman"))
            .args(args)
            .output()
            .unwrap();
        (
            out.status.code(),
            String::from_utf8_lossy(&out.stdout).into_owned(),
        )
    };
    let db = r.db.to_string_lossy().into_owned();
    assert_eq!(run(&["upgrade", "show"]).0, Some(2));
    assert_eq!(run(&["upgrade", "list", "--db", &db]).0, Some(2));
    assert_eq!(run(&["upgrade", "show", "0", "--db", &db]).0, Some(2));
    assert_eq!(run(&["upgrade", "show", "1", "2", "--db", &db]).0, Some(2));
    let (code, out) = run(&["upgrade", "show", "--db", &db, &j.to_string()]);
    assert_eq!(code, Some(1));
    assert!(out.contains(&format!("工作 {j} 不是改版工作")), "{out}");
}
