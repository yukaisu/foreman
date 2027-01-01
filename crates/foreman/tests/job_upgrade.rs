//! 改版工作：發布新的現行版之後開一件、照 `tables/upgrade.toml` 走。
//!
//! 邊界：直接對寫入的執行緒送（`Handle`），在暫存資料夾開真的資料檔；改版用的表用 repo 裡真的那份。
//! 1. 發布開不開：現行版、試用轉正開；試用版、跟現行一樣、沒有舊工作（沒登記版號的不算）、改版用的表沒發布、
//!    發布的就是改版用的表、改版用的表開不成工作都不開，各說原因；開了那件在本週開始、走到第一格，
//!    事實是表名與版號、記一筆 `upgrades`、發一則通知；同一張表上一件還沒結束時新的那件等它。
//! 2. 走完一件：列出、AI 判、程式檢查、有拿不準的才停下、照判斷換，選做法與換回；AI 是假的（`Judge`，照測試寫的答案交）。
//! 3. 補判：列出時在跑、判斷後動過的，原本那件換完時開一件、等它們停下再判一輪（最多 24 小時、同表有新改版就不等、
//!    只補判一次、開不成不擋換）。
//!
//! 保護不到：發布那行指令印的字（`table_versions.rs`）；真的 Claude Code 判得準不準（`upgrade_judge_real.rs`）；
//! 一百件一起走（`upgrade_hundred.rs`）。
#![allow(clippy::unwrap_used, clippy::expect_used)]

mod engine_common;
mod store_common;

use engine_common::{
    Crash, DyingStore, MAX_ROUNDS, Point, Switch, at, log_path, status, tables_dir,
};
use foreman::engine::outside::AppendLog;
use foreman::engine::{Dispatch, Engine, Hand};
use foreman::store::read::Reader;
use foreman::store::writer::{DiskHooks, Handle, Writer};
use foreman::store::{
    Act, Actor, Applied, Brief, By, Changed, CheckResult, Edit, EditAct, ItemRow, ItemVerdict,
    JobId, JobRow, KeepAct, LookAct, MainlineSet, Millis, Move, MoveAct, NewItem, NewJob,
    NoUpgrade, Opening, PickAct, Publish, PublishOutcome, Published, Read, ReportRow, Shelf,
    Skipped, StoreError, SwitchAct, SwitchHow, UndoAct, UpgradeOpening, UpgradeWrite, Words,
};
use foreman::worker::collect::base_dir;
use foreman::worker::talks::talks_path;
use foreman_core::decide::{EditorPick, Event, Feedback, Note, Status, Why};
use foreman_core::snapshot::{Snapshot, freeze};
use foreman_core::table::{FileError, Value};
use rusqlite::Connection;
use std::cell::RefCell;
use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::os::unix::fs::OpenOptionsExt;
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

/// 改版用的表把「先看 AI 怎麼判」那關改成有判到就停，不等拿不準。給要在「判完」與「換」之間動手腳的測試用
/// （平常判得出來就直接換，沒有那段空檔）；停不停的規則由 `only_an_unsure_job_stops_…` 用真的那份測。
fn always_looks() -> Snapshot {
    let dir = repo().join("tables");
    let real = std::fs::read_to_string(dir.join("upgrade.toml")).unwrap();
    let when = "when = [{ fact = \"stop\", op = \"eq\", value = true }]\n";
    let text = real.replace(
        when,
        "when = [{ fact = \"judge\", op = \"gt\", value = 0 }]\n",
    );
    assert_ne!(text, real, "改版用的表裡找不到那關的 when");
    let read = |path: &str| std::fs::read_to_string(dir.join(path)).map_err(|_| FileError::Missing);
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
    rig_with(name, DiskHooks::real())
}

/// 同 `rig`，等磁碟換成 `hooks` 的。
fn rig_with(name: &str, hooks: DiskHooks) -> Rig {
    let db = temp_dir(&format!("upgrade-{name}")).join("foreman.db");
    let writer = Writer::open_with(&db, clock(), hooks).unwrap();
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
                brief: Default::default(),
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

fn opened(p: &Published) -> (JobId, i64) {
    match p.upgrade {
        UpgradeOpening::Opened { job, old } => (job, old),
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
    let (job, old) = opened(&p);
    assert_eq!(old, 2);
    assert_eq!(r.jobs(), before + 1);
    let got: Vec<_> = changes.try_iter().collect();
    assert_eq!(
        got,
        [Changed::Job { job, version: 1 }],
        "開了改版工作要發那件的通知"
    );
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
    // 本週、開始了，走到第一格（wait，程式格子）等巡查做。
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
    let (second, old) = opened(&p);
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
    /// 巡查叫停過的（工作, 執行編號）。
    stopped: Vec<(JobId, u64)>,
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
    fn stop(&mut self, _: Millis, job: JobId, run: u64) -> Dispatch {
        self.ai.borrow_mut().stopped.push((job, run));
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

/// 拿不準的一件：a 接著走、b 照舊版做完。有這種件改版才停在先看那關。
fn torn(job: JobId) -> serde_json::Value {
    serde_json::json!({"job": job, "verdict": "unsure", "reason": "拿不準",
        "choices": [{"key": "a", "verdict": "move_on", "text": "接著走"},
                    {"key": "b", "verdict": "keep_old", "text": "照舊版做完"}]})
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
        // 一輪處理要做的事不設上限：這支測的是改版，不是一輪上限（上限由 engine_claim 第 9～11 列測）。
        // 設了上限的話機器忙時一輪做不完、叫停或交回留到下一輪，「巡一輪就要看到」的斷言會偶爾紅
        // （2026-12-16 整套平行跑時 `undoing_puts_…` 紅過一次，單獨跑都過；switch_forty 同一個原因）。
        .with_claim_budget(std::time::Duration::MAX)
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

    /// `upgrade list` 印的。
    fn list(&self) -> String {
        let out = Command::new(env!("CARGO_BIN_EXE_foreman"))
            .args(["upgrade", "list", "--db"])
            .arg(&self.db)
            .output()
            .unwrap();
        assert_eq!(out.status.code(), Some(0), "{out:?}");
        String::from_utf8(out.stdout).unwrap()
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

/// 停在「先看 AI 怎麼判」那關（改版表的第 5 格）。
fn at_look(r: &Rig, up: JobId) -> bool {
    matches!(status(&r.db, up), Status::WaitingYou { step: 4, .. })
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
    let (up, old) = opened(&p);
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
        matches!(status(&r.db, up), Status::Running { step: 2, .. })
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
            "改版工作 {up}：d 第 1、2 版 → 第 3 版「加一關」　停在第 5 格 look「先看 AI 怎麼判」等你"
        ),
        "判了兩次都做不到，改成拿不準：「換到新版、退回重做」做不到：新版沒有 nope 這一格"
            .to_string(),
        "AI：在 look 後面加了一關看示意圖".to_string(),
        format!("工作 {j2}「舊工作」停在 final → 換到新版、退回 mockup 重做：工作 {j2} 的理由"),
        format!("工作 {j7}「舊工作」停在 draft：列出時 AI 正在跑，照判斷換完之後等它停下再判一輪"),
        format!("a）退回看示意圖：foreman upgrade pick {up} {j4} a --seen"),
        format!("b）照舊版做完：foreman upgrade pick {up} {j4} b --seen"),
        format!("old）照舊版做完（不換）：foreman upgrade pick {up} {j6} old --seen"),
        "還有 2 件拿不準沒選：你自己核准的話，沒選的照舊版做完；編輯器裡的 AI 要全部選完才核得過"
            .to_string(),
        format!("照這樣換：foreman job approve {up} --seen"),
    ] {
        assert!(shown.contains(&want), "報告沒有「{want}」：\n{shown}");
    }

    // 你在看的時候：改了 j1 的標題（不算動過）、手動把 j9 換到第 3 版。
    let seen = r.row(j1).version;
    r.h.edit_job(EditAct::new(
        j1,
        Edit::Title(words("改過標題")),
        Actor::Cli { seen },
    ))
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
            "換錯了：foreman upgrade undo {up} {j2} --seen {} --why",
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
    r.publish_snap(always_looks(), false);
    let (up, _) = opened(&r.publish(&d(3), false));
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
fn only_an_unsure_job_stops_the_upgrade_even_the_first_time() {
    let r = rig("stops");
    let ai = r.ai();
    let variant = |k: u32| d(3).replace("四格", &format!("四格 {k}"));
    r.publish_snap(upgrade_snapshot(None), false);
    r.publish(&variant(0), false);
    let j = r.open(&variant(0));
    let mut stopped = Vec::new();
    let mut ups = Vec::new();
    for k in 1..=2 {
        let (up, _) = opened(&r.publish(&variant(k), false));
        ups.push(up);
        let item = if k == 2 {
            torn(j)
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
    // 第一次改版、判得出來：不停、直接換完。把「前三次先停」加回去這裡會紅。
    assert_eq!(stopped, [false, true]);
    // 沒停下的那次剛好寫一則系統通知；第二次拿不準停下、使用者自己核准的不寫。
    let n = notices(&r);
    assert_eq!(n.len(), 1, "{n:?}");
    let note = &n[0];
    assert_eq!(note.job, None, "系統通知沒有所屬工作");
    assert_eq!(note.seen_at, None);
    assert!(
        note.title.contains("第 2 版換好了：1 件換過去"),
        "{}",
        note.title
    );
    let undo = format!(
        "foreman upgrade show {}（{} 是這次改版工作的編號）",
        ups[0], ups[0]
    );
    assert!(note.body.contains(&undo), "{}", note.body);
    assert!(
        note.body.contains(&format!("- #{j} 舊工作：")),
        "{}",
        note.body
    );
    // 看過：經網頁〔標示已讀〕（B27，跟 HTTP 收到後同一個函式）記時間；再按一次、沒有這則都不收，資料檔不變。
    let seen = |id: i64| {
        let all = serde_json::json!({
            "format": 4, "button": "B27", "action": "notice_seen", "job": null, "version": null,
            "check": {"report": id}, "input": null,
        });
        foreman::web::press::once(&r.db, &r.h, &all, at(0)).0
    };
    let reply = seen(note.id);
    assert_eq!(reply["ok"], true, "{reply}");
    assert!(notices(&r)[0].seen_at.is_some());
    let before = dump(&r);
    for id in [note.id, note.id + 100] {
        let reply = seen(id);
        assert_eq!(
            (&reply["error"], &reply["reason"]),
            (&serde_json::json!("refused"), &serde_json::json!("not_now")),
            "{reply}"
        );
        assert!(matches!(
            r.h.notice_seen(id),
            Err(StoreError::ReportRefused { .. })
        ));
    }
    assert_eq!(dump(&r), before);
}

/// 全部回報，照時間新的在前。
fn notices(r: &Rig) -> Vec<ReportRow> {
    Reader::open(&r.db).unwrap().reports(0).unwrap()
}

#[test]
fn an_upgrade_whose_version_was_replaced_before_its_turn_ends_without_judging() {
    let r = rig("replaced");
    let ai = r.ai();
    r.publish_snap(always_looks(), false);
    r.publish(&d(1), false);
    let j = r.open(&d(1));
    let (first, _) = opened(&r.publish(&d(2), false));
    let (second, _) = opened(&r.publish(&d(3), false));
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

/// 小情境：三件在 look，j2 第一次判錯；`running` 時另開一件 AI 一直在跑的（不給判，換完開補判）。
/// 回（rig、AI、三件、改版工作）。
fn small(name: &str, running: bool) -> (Rig, Rc<RefCell<Ai>>, [JobId; 3], JobId) {
    let r = rig(name);
    let ai = r.ai();
    r.publish(&d(1), false);
    let [a, b, c] = old_jobs(&r, &ai, 1, &[0, 0, 0])[..] else {
        unreachable!()
    };
    if running {
        old_jobs(&r, &ai, 1, &[2]);
    }
    r.publish_snap(upgrade_snapshot(None), false);
    let (up, _) = opened(&r.publish(&d(3), false));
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
    let (r, ai, _, up) = small("crash-clean", true);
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
            let (r, ai, [a, b, c], up) = small(&format!("crash-{point:?}-{k}"), true);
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
            // 換與開補判同一筆寫入：砍在哪裡都剛好一件補判。
            let n: i64 = r
                .conn()
                .query_row(
                    "SELECT count(*) FROM upgrades WHERE again_of = ?1",
                    [up],
                    |x| x.get(0),
                )
                .unwrap();
            assert_eq!(n, 1, "補判剛好一件：{point:?} 第 {k} 次");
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
    let (up, _) = opened(&r.publish(&d(3), false));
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
            problem: None,
        });
    }
    pass_ai(&r, up); // wait 那格（一般改版一進就過）
    let list = UpgradeWrite::List {
        job: up,
        run: run_now(&r, up),
        items,
        skipped: Vec::new(),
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
    r.publish_snap(always_looks(), false);
    let (up, _) = opened(&r.publish(&d(3), false));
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
    r.publish_snap(always_looks(), false);
    let (up, _) = opened(&r.publish(&d(3), false));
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
        matches!(status(&r.db, up), Status::Running { step: 1, .. }),
        "{:?}",
        status(&r.db, up)
    );
    r.conn()
        .execute_batch("ALTER TABLE hidden RENAME TO upgrade_items")
        .unwrap();
    drop(e);
    r.drive(&ai, Crash::armed(None), &|r| at_look(r, up));
}

/// AI 交的答案檔換成管道：核對那格由巡查自己讀，不能卡住；那件停下寫原因。
/// 把 `engine/upgrade.rs` 的 `take_answer` 改回直接讀，這支會紅在「巡查卡在答案檔」。
#[test]
fn a_pipe_as_the_answer_stops_the_upgrade_job_not_the_round() {
    let r = rig("answer-pipe");
    let ai = r.ai();
    r.publish(&d(1), false);
    let old = old_jobs(&r, &ai, 1, &[0])[0];
    r.publish_snap(always_looks(), false);
    let (up, _) = opened(&r.publish(&d(3), false));
    // 先讓判斷那格的 AI 一直跑著，擺好管道才讓它交。
    ai.borrow_mut().hold.insert(up);
    r.drive(&ai, Crash::armed(None), &|_| !ai.borrow().judged.is_empty());
    let fresh = r.work().join(format!("j{up}/upgrade/answer.json"));
    let made = Command::new("mkfifo").arg(&fresh).status().unwrap();
    assert!(made.success());
    ai.borrow_mut().hold.remove(&up);
    // 10 秒還沒走完才算卡住，由這條執行緒放行（檔可能已經搬到 used/）：測試會紅、不會一直等。
    let (tx, rx) = std::sync::mpsc::channel::<()>();
    let moved = fresh.with_file_name("used").join("answer-1.json");
    let t = std::thread::spawn(move || {
        let mut stuck = false;
        let wait = |stuck| std::time::Duration::from_secs(if stuck { 1 } else { 10 });
        while rx.recv_timeout(wait(stuck)).is_err() {
            stuck = true;
            for at in [&fresh, &moved] {
                let mut open = std::fs::OpenOptions::new();
                let _ = open.write(true).custom_flags(libc::O_NONBLOCK).open(at);
            }
        }
        stuck
    });
    r.drive(&ai, Crash::armed(None), &|r| {
        matches!(status(&r.db, up), Status::WaitingYou { .. })
    });
    tx.send(()).unwrap();
    assert!(!t.join().unwrap(), "巡查卡在答案檔");
    let Status::WaitingYou {
        step: 3,
        run,
        why: Why::Broken { reason, .. },
    } = status(&r.db, up)
    else {
        panic!("{:?}", status(&r.db, up));
    };
    assert!(reason.contains("不是一般的檔"), "{reason}");
    // 請 AI 重寫一份好的再按重試：讀新的那份、往下走，不會又停在壞的那份。
    let good = answer(vec![one(old, "move_on", None)]).unwrap();
    std::fs::write(r.work().join(format!("j{up}/upgrade/answer.json")), good).unwrap();
    send(&r.h, up, Event::Retry { run }, Actor::Program).unwrap();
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
    assert_eq!(run(&["upgrade", "nope", "--db", &db]).0, Some(2));
    assert_eq!(run(&["upgrade", "list", "1", "--db", &db]).0, Some(2));
    assert_eq!(
        run(&["upgrade", "pick", "1", "2", "a", "--db", &db]).0,
        Some(2)
    );
    assert_eq!(
        run(&["upgrade", "undo", "1", "2", "--seen", "3", "--db", &db]).0,
        Some(2)
    );
    assert_eq!(
        run(&["upgrade", "show", "1", "--why", "x", "--db", &db]).0,
        Some(2)
    );
    assert_eq!(
        run(&["upgrade", "list", "--db", &db]),
        (Some(0), "還沒有改版工作\n".to_string())
    );
    assert_eq!(run(&["upgrade", "show", "0", "--db", &db]).0, Some(2));
    assert_eq!(run(&["upgrade", "show", "1", "2", "--db", &db]).0, Some(2));
    let (code, out) = run(&["upgrade", "show", "--db", &db, &j.to_string()]);
    assert_eq!(code, Some(1));
    assert!(out.contains(&format!("工作 {j} 不是改版工作")), "{out}");
}

// ───────────── 選做法、換回：直接對寫入端送三格的結果（不經巡查與 AI 檢查） ─────────────

/// 整份資料檔攤成字（每張表每列）：不收的時候比前後一樣。
fn dump(r: &Rig) -> String {
    let c = r.conn();
    let tables: Vec<String> = c
        .prepare("SELECT name FROM sqlite_master WHERE type = 'table' ORDER BY name")
        .unwrap()
        .query_map([], |x| x.get(0))
        .unwrap()
        .collect::<Result<_, _>>()
        .unwrap();
    let mut out = String::new();
    for t in tables {
        let mut st = c.prepare(&format!("SELECT * FROM \"{t}\"")).unwrap();
        let n = st.column_count();
        let mut rows = st.query([]).unwrap();
        while let Some(row) = rows.next().unwrap() {
            let cells: Vec<String> = (0..n)
                .map(|i| format!("{:?}", row.get_ref(i).unwrap()))
                .collect();
            out.push_str(&format!("{t}: {}\n", cells.join(" | ")));
        }
    }
    out
}

/// AI 那格交過。
fn pass_ai(r: &Rig, job: JobId) {
    let Status::Running { run, .. } = status(&r.db, job) else {
        panic!("工作 {job} 沒在跑：{:?}", status(&r.db, job));
    };
    let event = Event::Passed {
        run,
        facts: BTreeMap::new(),
        children: None,
        report: Default::default(),
    };
    send(&r.h, job, event, Actor::Program).unwrap();
}

/// 停的格子序號；做完、取消是 `None`。
fn step_of(s: &Status) -> Option<usize> {
    match s {
        Status::Ready { step }
        | Status::Running { step, .. }
        | Status::WaitingYou { step, .. }
        | Status::WaitingChildren { step, .. }
        | Status::Halted { step } => Some(*step),
        _ => None,
    }
}

/// 照 `table` 開一件，關卡就核准、AI 就交過，走到第 `stop` 格停著（AI 格停在在跑）。
fn walk_to(r: &Rig, table: &str, stop: usize) -> JobId {
    let j = r.open(table);
    for _ in 0..20 {
        let s = status(&r.db, j);
        if step_of(&s) == Some(stop) {
            return j;
        }
        match s {
            Status::WaitingYou { .. } => r.approve(j),
            Status::Running { .. } => pass_ai(r, j),
            other => panic!("工作 {j} 走不到第 {stop} 格：{other:?}"),
        }
    }
    panic!("工作 {j} 走不到第 {stop} 格");
}

/// 一件的判斷：工作、代號、退回哪格、做法。
struct V {
    job: JobId,
    verdict: &'static str,
    back_to: Option<&'static str>,
    choices: Option<serde_json::Value>,
}

fn v(job: JobId, verdict: &'static str, back_to: Option<&'static str>) -> V {
    V {
        job,
        verdict,
        back_to,
        choices: None,
    }
}

fn unsure(job: JobId, choices: serde_json::Value) -> V {
    V {
        job,
        verdict: "unsure",
        back_to: None,
        choices: Some(choices),
    }
}

/// 改版工作現在那一格第幾次進格。
fn entry_now(r: &Rig, up: JobId) -> u32 {
    let job = r.row(up).job;
    job.entries[&step_of(&job.status).unwrap()]
}

/// 送一次 check 的結果：每件照 `verdicts` 判過；`stop` 就停在先看那關。
fn check_now(r: &Rig, up: JobId, verdicts: &[V], stop: bool) {
    let check = UpgradeWrite::Check {
        job: up,
        run: run_now(r, up),
        entry: entry_now(r, up),
        failed: Vec::new(),
        verdicts: verdicts
            .iter()
            .map(|x| ItemVerdict {
                target: x.job,
                verdict: x.verdict,
                back_to: x.back_to.map(str::to_string),
                reason: format!("工作 {} 的理由", x.job),
                choices: x.choices.as_ref().map(ToString::to_string),
                problem: None,
            })
            .collect(),
        summary: None,
        result: CheckResult::Pass { stop },
    };
    r.h.upgrade(check).unwrap();
}

/// 改版工作 list、judge 交過，check 照 `verdicts` 判。列出時每件停的格子名照 `table` 寫。
fn judged_now(r: &Rig, up: JobId, verdicts: &[V], stop: bool) {
    let items = verdicts
        .iter()
        .map(|x| {
            let row = r.row(x.job);
            let cell = row.job.status.clone();
            NewItem {
                target: x.job,
                from_version: 1,
                from_fp: row.fingerprint,
                cell: step_of(&cell).map(|s| ["look", "check", "draft", "final"][s].to_string()),
                listed: row.job,
                running: false,
                problem: None,
            }
        })
        .collect();
    pass_ai(r, up); // wait 那格（一般改版一進就過）
    let list = UpgradeWrite::List {
        job: up,
        run: run_now(r, up),
        items,
        skipped: Vec::new(),
        summary: None,
        judge: i64::try_from(verdicts.len()).unwrap(),
    };
    r.h.upgrade(list).unwrap();
    pass_ai(r, up);
    check_now(r, up, verdicts, stop);
}

/// 停在先看那關就核准，再送 apply 那格。
fn apply_now(r: &Rig, up: JobId) {
    if at_look(r, up) {
        r.approve(up);
    }
    r.h.upgrade(UpgradeWrite::Apply {
        job: up,
        run: run_now(r, up),
    })
    .unwrap();
    assert!(finished(r, up));
}

fn pick(r: &Rig, up: JobId, job: JobId, key: &str, seen: i64) -> Result<Applied, StoreError> {
    r.h.pick_upgrade(PickAct {
        upgrade: up,
        job,
        choice: key.to_string(),
        seen,
        by: By::Cli,
        editor: false,
    })
}

fn undo(r: &Rig, up: JobId, job: JobId) -> Result<Applied, StoreError> {
    r.h.undo_upgrade(UndoAct {
        upgrade: up,
        job,
        why: words("判錯了"),
        seen: r.row(job).version,
        by: By::Cli,
    })
}

/// 不收的原因；收了或別種錯就紅。
fn refused_why<T: std::fmt::Debug>(got: Result<T, StoreError>) -> String {
    match got {
        Err(StoreError::UpgradeRefused { why, .. }) => why,
        other => panic!("該回 UpgradeRefused：{other:?}"),
    }
}

/// 兩個做法：退回補看示意圖、照舊版做完。
fn back_or_keep() -> serde_json::Value {
    serde_json::json!([
        {"key": "a", "verdict": "move_back", "back_to": "mockup", "text": "退回去補看示意圖"},
        {"key": "b", "verdict": "keep_old", "text": "照舊版做完"}
    ])
}

#[test]
fn picking_a_way_waits_for_approval_can_be_changed_and_refuses_what_it_cannot_do() {
    let r = rig("pick");
    r.publish_snap(upgrade_snapshot(None), false);
    r.publish(&d(1), false);
    let a = walk_to(&r, &d(1), 0);
    let b = walk_to(&r, &d(1), 3);
    let c = walk_to(&r, &d(1), 3);
    let e = walk_to(&r, &d(1), 1);
    let f = walk_to(&r, &d(1), 3);
    let (up, _) = opened(&r.publish(&d(3), false));
    let on_or_keep = serde_json::json!([
        {"key": "x", "verdict": "move_on", "text": "接著走"},
        {"key": "old", "verdict": "keep_old", "text": "照舊版做完（不換）"}
    ]);
    judged_now(
        &r,
        up,
        &[
            v(a, "move_on", None),
            unsure(b, back_or_keep()),
            unsure(c, back_or_keep()),
            unsure(e, on_or_keep),
            unsure(f, back_or_keep()),
        ],
        true,
    );
    assert!(at_look(&r, up));
    let seen = r.row(up).version;
    assert!(
        r.show(up)
            .contains("還有 4 件拿不準沒選：你自己核准的話，沒選的照舊版做完；編輯器裡的 AI 要全部選完才核得過"),
        "{}",
        r.show(up)
    );

    // 不收的：說得出原因，資料檔整份不變。
    let before = dump(&r);
    for (upgrade, job, key, want) in [
        (up, a, "a", "無需選擇處理方式"),
        (up, b, "zz", "沒有代號 zz"),
        (up, 9999, "a", "沒有列出這件"),
        (a, b, "a", "不是改版工作"),
    ] {
        let seen = if upgrade == up {
            seen
        } else {
            r.row(a).version
        };
        let why = refused_why(pick(&r, upgrade, job, key, seen));
        assert!(why.contains(want), "選 {job} {key}：{why}");
        assert_eq!(dump(&r), before, "選 {job} {key} 不收時資料檔不變");
    }
    assert!(matches!(
        pick(&r, up, b, "a", seen + 1),
        Err(StoreError::Stale { .. })
    ));
    assert_eq!(dump(&r), before);
    // 判斷之後 e 往前走了：換的做法不收，照舊做完照收。
    r.approve(e);
    let before = dump(&r);
    let why = refused_why(pick(&r, up, e, "x", seen));
    assert!(why.contains("判定後已有變更"), "{why}");
    assert_eq!(dump(&r), before);
    pick(&r, up, e, "old", seen).unwrap();

    // 選、改選：用同一個修改次數，舊工作一列都不變、改版工作的修改次數不加。
    let rows = |j: JobId| {
        let x = r.row(j);
        (x.version, x.fingerprint, x.job)
    };
    let b_before = rows(b);
    for key in ["b", "a", "b", "a"] {
        let got = pick(&r, up, b, key, seen).unwrap();
        assert_eq!(got.version, seen, "選了不加修改次數");
        assert_eq!(r.items(up)[&b].picked.as_deref(), Some(key));
        assert_eq!(rows(b), b_before, "選的當下那件不動");
    }
    assert_eq!(r.row(up).version, seen);
    // c 選了 b（照舊）；f 的選擇被改成答案裡沒有的代號（直接改資料檔），核准時記「對不上」不默默當成沒選。
    pick(&r, up, c, "b", seen).unwrap();
    pick(&r, up, f, "a", seen).unwrap();
    r.conn()
        .execute(
            "UPDATE upgrade_items SET picked = 'zz' WHERE upgrade = ?1 AND target = ?2",
            [up, f],
        )
        .unwrap();
    let shown = r.show(up);
    for want in [
        format!(
            "工作 {b}「舊工作」停在 final → 拿不準：工作 {b} 的理由；你選了 a）退回去補看示意圖"
        ),
        "a）退回去補看示意圖：你選了這個".to_string(),
        format!("b）照舊版做完：foreman upgrade pick {up} {b} b --seen {seen}"),
    ] {
        assert!(shown.contains(&want), "報告沒有「{want}」：\n{shown}");
    }
    assert!(!shown.contains("件拿不準沒選"), "{shown}");
    // 停在先看那關：判過了、還沒換，不寫成「還沒判完」。
    let listed = r.list();
    assert!(listed.contains("　5 件：還沒換 5\n"), "{listed}");

    apply_now(&r, up);
    let items = r.items(up);
    let got: Vec<&str> = [a, b, c, e, f]
        .iter()
        .map(|j| items[j].outcome.as_str())
        .collect();
    assert_eq!(got, ["applied", "applied", "kept", "kept", "moved"]);
    assert_eq!(
        items[&f].problem.as_deref(),
        Some("選的做法對不上 AI 的答案，沒換")
    );
    assert!(
        matches!(status(&r.db, b), Status::WaitingYou { step: 1, .. }),
        "b 照選的做法退回 mockup：{:?}",
        status(&r.db, b)
    );
    let why: String = r
        .conn()
        .query_row("SELECT why FROM job_switches WHERE job_id = ?1", [b], |x| {
            x.get(0)
        })
        .unwrap();
    assert_eq!(
        why,
        format!("改版工作 {up}：AI 拿不準，你選了「退回去補看示意圖」")
    );
    for j in [c, e, f] {
        assert_eq!(r.switched_by(j), Vec::<String>::new(), "工作 {j} 照舊版");
    }
    let shown = r.show(up);
    let want = format!(
        "工作 {b}「舊工作」停在 final：拿不準，你選了 a）退回去補看示意圖；已換到第 2 版，退回 mockup"
    );
    assert!(shown.contains(&want), "報告沒有「{want}」：\n{shown}");
    // 走完了：不在先看那關，不收。
    let seen = r.row(up).version;
    let why = refused_why(pick(&r, up, c, "a", seen));
    assert!(why.contains("沒停在"), "{why}");
}

/// 改版工作的兩種人按的要求（選做法、換回）：網頁、指令送的，回覆前等過磁碟；程式送的不等、但算寫過。
/// 其他八種人按的要求在 `tests/store_flush.rs` 的 `a_person_is_answered_after_the_disk`。
#[test]
fn picking_and_undoing_answer_a_person_after_the_disk() {
    use std::sync::Arc;
    use std::sync::atomic::{AtomicUsize, Ordering};
    let waits = Arc::new(AtomicUsize::new(0));
    let w = Arc::clone(&waits);
    let hooks = DiskHooks {
        // 先睡 50 毫秒才記次數：先回覆再等的寫法，收到回覆時次數還沒加。
        sync: Box::new(move |_| {
            std::thread::sleep(std::time::Duration::from_millis(50));
            w.fetch_add(1, Ordering::SeqCst);
            Ok(())
        }),
        checkpoint: DiskHooks::real().checkpoint,
    };
    let r = rig_with("pick-undo-disk", hooks);
    r.publish_snap(upgrade_snapshot(None), false);
    r.publish(&d(1), false);
    let picked = walk_to(&r, &d(1), 3);
    let moved: Vec<JobId> = (0..3).map(|_| walk_to(&r, &d(1), 0)).collect();
    let (up, _) = opened(&r.publish(&d(3), false));
    let mut verdicts = vec![unsure(picked, back_or_keep())];
    verdicts.extend(moved.iter().map(|&j| v(j, "move_on", None)));
    judged_now(&r, up, &verdicts, true);
    assert!(at_look(&r, up));
    let check = |what: &str, by: By, before: usize| {
        let waited = waits.load(Ordering::SeqCst) - before;
        if by == By::Program {
            assert_eq!(waited, 0, "{what}：程式送的不等磁碟");
            r.h.flush().unwrap();
            assert_eq!(
                waits.load(Ordering::SeqCst) - before,
                1,
                "{what}：程式送的算寫過"
            );
        } else {
            assert_eq!(waited, 1, "{what}（{by:?}）：回覆前要等過磁碟");
        }
    };
    let seen = r.row(up).version;
    for (by, key) in By::ALL.into_iter().zip(["a", "b", "a"]) {
        r.h.flush().unwrap();
        let before = waits.load(Ordering::SeqCst);
        let got = r.h.pick_upgrade(PickAct {
            upgrade: up,
            job: picked,
            choice: key.to_string(),
            seen,
            by,
            editor: false,
        });
        assert!(got.is_ok(), "選做法（{by:?}）該成功：{got:?}");
        check("選做法", by, before);
    }
    apply_now(&r, up);
    for (by, job) in By::ALL.into_iter().zip(moved) {
        r.h.flush().unwrap();
        let before = waits.load(Ordering::SeqCst);
        let got = r.h.undo_upgrade(UndoAct {
            upgrade: up,
            job,
            why: words("判錯了"),
            seen: r.row(job).version,
            by,
        });
        assert!(got.is_ok(), "換回（{by:?}）該成功：{got:?}");
        check("換回", by, before);
    }
}

#[test]
fn rejecting_for_a_new_judgment_forgets_what_you_picked() {
    let r = rig("pick-reject");
    r.publish_snap(upgrade_snapshot(None), false);
    r.publish(&d(1), false);
    let b = walk_to(&r, &d(1), 3);
    let (up, _) = opened(&r.publish(&d(3), false));
    judged_now(&r, up, &[unsure(b, back_or_keep())], true);
    pick(&r, up, b, "a", r.row(up).version).unwrap();
    let Status::WaitingYou { run, .. } = status(&r.db, up) else {
        unreachable!()
    };
    send(
        &r.h,
        up,
        Event::Reject {
            run,
            note: "再想想".to_string(),
        },
        Actor::Program,
    )
    .unwrap();
    pass_ai(&r, up);
    check_now(&r, up, &[unsure(b, back_or_keep())], true);
    assert_eq!(r.items(up)[&b].picked, None, "重判後之前選的清掉");
    apply_now(&r, up);
    assert_eq!(r.items(up)[&b].outcome, "unsure");
    assert_eq!(r.switched_by(b), Vec::<String>::new());
}

/// 一次執行的（編號, 格子序號, 第幾次進格, 結果, 原因）。
type RunRow = (i64, i64, i64, Option<String>, Option<String>);

/// 這件每次執行，照編號排。
fn runs_of(r: &Rig, job: JobId) -> Vec<RunRow> {
    r.conn()
        .prepare("SELECT run, step, entry, result, reason FROM runs WHERE job_id = ?1 ORDER BY run")
        .unwrap()
        .query_map([job], |x| {
            Ok((x.get(0)?, x.get(1)?, x.get(2)?, x.get(3)?, x.get(4)?))
        })
        .unwrap()
        .collect::<Result<_, _>>()
        .unwrap()
}

/// 換之前的狀態（那件改版換的那一筆換版紀錄存的）。
fn state_before(r: &Rig, up: JobId, job: JobId) -> foreman_core::decide::Job {
    let id = r.items(up)[&job].switch_id.unwrap();
    let text: String = r
        .conn()
        .query_row(
            "SELECT from_state FROM job_switches WHERE id = ?1",
            [id],
            |x| x.get(0),
        )
        .unwrap();
    serde_json::from_str(&text).unwrap()
}

/// 有沒有一筆還沒做的叫停（給這次執行）。
fn stop_pending(r: &Rig, job: JobId, run: u64) -> bool {
    let all: Vec<String> = r
        .conn()
        .prepare("SELECT effect FROM effects WHERE job_id = ?1 AND done_at IS NULL")
        .unwrap()
        .query_map([job], |x| x.get(0))
        .unwrap()
        .collect::<Result<_, _>>()
        .unwrap();
    all.iter().any(|e| {
        matches!(serde_json::from_str(e), Ok(foreman_core::decide::Effect::Stop { run: r, .. }) if r == run)
    })
}

fn move_job(r: &Rig, job: JobId, mv: Move) {
    let seen = r.row(job).version;
    r.h.move_job(MoveAct {
        job,
        mv,
        actor: Actor::Cli { seen },
        grasp: None,
    })
    .unwrap();
}

/// 走到做完：關卡核准、AI 交過。
fn finish(r: &Rig, job: JobId) {
    for _ in 0..20 {
        match status(&r.db, job) {
            Status::Done => return,
            Status::WaitingYou { .. } => r.approve(job),
            Status::Running { .. } => pass_ai(r, job),
            other => panic!("工作 {job} 走不完：{other:?}"),
        }
    }
    panic!("工作 {job} 走不完");
}

#[test]
fn undoing_puts_a_job_back_where_it_was_stops_its_ai_and_refuses_what_it_cannot_undo() {
    let r = rig("undo");
    let ai = r.ai();
    r.publish_snap(upgrade_snapshot(None), false);
    r.publish(&d(1), false);
    // d 第 1 版：look 0、check 1、draft 2（AI）、final 3；第 2 版（d(3)）在 look 後面插 mockup，之後的序號各加一。
    let running = walk_to(&r, &d(1), 3);
    let gate = walk_to(&r, &d(1), 3);
    let still = walk_to(&r, &d(1), 0);
    let halted = walk_to(&r, &d(1), 2);
    move_job(&r, halted, Move::To(Shelf::Later));
    assert!(matches!(status(&r.db, halted), Status::Halted { step: 2 }));
    let kept = walk_to(&r, &d(1), 0);
    let done = walk_to(&r, &d(1), 0);
    let again = walk_to(&r, &d(1), 0);
    let (up, _) = opened(&r.publish(&d(3), false));
    judged_now(
        &r,
        up,
        &[
            v(running, "move_back", Some("draft")),
            v(gate, "move_back", Some("mockup")),
            v(still, "move_on", None),
            v(halted, "move_on", None),
            v(kept, "keep_old", None),
            v(done, "move_on", None),
            v(again, "move_on", None),
        ],
        false,
    );
    apply_now(&r, up);
    let before: BTreeMap<JobId, foreman_core::decide::Job> = [running, gate, still, halted]
        .iter()
        .map(|j| (*j, state_before(&r, up, *j)))
        .collect();
    let v1 = r.row(kept).fingerprint;
    // 換過去之後：running 的 AI 在新版的 draft 跑；gate 在新版走過 mockup、check、draft 停在 final；
    // halted 回本週按開始，AI 在新版的 draft 跑；done 在新版走完；again 又被手動換回第 1 版。
    let Status::Running { run: new_run, .. } = status(&r.db, running) else {
        panic!("{:?}", status(&r.db, running));
    };
    for _ in 0..3 {
        if let Status::WaitingYou { .. } = status(&r.db, gate) {
            r.approve(gate);
        } else {
            pass_ai(&r, gate);
        }
    }
    assert!(matches!(
        status(&r.db, gate),
        Status::WaitingYou { step: 4, .. }
    ));
    move_job(&r, halted, Move::To(Shelf::ThisWeek));
    move_job(&r, halted, Move::Start);
    let Status::Running {
        run: halted_run, ..
    } = status(&r.db, halted)
    else {
        panic!("{:?}", status(&r.db, halted));
    };
    finish(&r, done);
    r.h.switch_table(SwitchAct {
        job: again,
        to: 1,
        how: SwitchHow::MoveOn,
        why: words("手動換回第 1 版"),
        seen: r.row(again).version,
        by: By::Cli,
    })
    .unwrap();

    // 不收的六種與修改次數過期：說得出原因，資料檔整份不變。
    let snapshot = dump(&r);
    for (job, want) in [(kept, "沒換過這件"), (done, "做完"), (again, "又換過別版")] {
        let why = refused_why(undo(&r, up, job));
        assert!(why.contains(want), "工作 {job}：{why}");
        assert_eq!(dump(&r), snapshot, "工作 {job} 不收時資料檔不變");
    }
    let why = refused_why(undo(&r, up, again));
    assert!(why.contains(&format!("job switch {again} --to 1")), "{why}");
    let stale = r.h.undo_upgrade(UndoAct {
        upgrade: up,
        job: still,
        why: words("判錯了"),
        seen: r.row(still).version + 1,
        by: By::Cli,
    });
    assert!(matches!(stale, Err(StoreError::Stale { .. })), "{stale:?}");
    assert_eq!(dump(&r), snapshot);

    // AI 在跑：叫停、那次收尾成取消（不是停下）、回到換之前停的 final，晚到的結果不收，接著照舊版走完。
    undo(&r, up, running).unwrap();
    let now = r.row(running);
    assert_eq!(now.fingerprint, v1);
    assert_eq!(now.job.status, before[&running].status);
    assert!(now.job.last_run >= new_run, "編號不往回");
    assert!(stop_pending(&r, running, new_run), "要叫停新版的 AI");
    let last = runs_of(&r, running).pop().unwrap();
    assert_eq!(
        last,
        (
            i64::try_from(new_run).unwrap(),
            2,
            2,
            Some("cancelled".to_string()),
            Some("換回舊版".to_string())
        ),
        "新版 draft（序號 3）改回舊版序號 2、收尾成取消"
    );
    let late = send(
        &r.h,
        running,
        Event::Passed {
            run: new_run,
            facts: BTreeMap::new(),
            children: None,
            report: Default::default(),
        },
        Actor::Program,
    );
    assert!(matches!(late, Err(StoreError::Refused(_))), "{late:?}");
    let why = refused_why(undo(&r, up, running));
    assert!(why.contains("已經換回"), "{why}");

    // 換回之後換一支新的巡查（控制程式被砍掉重開）：叫停照樣送到。halted 的 AI 不讓假 AI 交回。
    ai.borrow_mut().hold.insert(halted);
    let mut e = r.engine(&ai, Crash::armed(None));
    e.tick(at(0)).unwrap();
    assert!(
        ai.borrow().stopped.contains(&(running, new_run)),
        "{:?}",
        ai.borrow().stopped
    );
    drop(e);
    finish(&r, running);

    // AI 做完、走到後面的關卡也換得回：進格次數照名字取大的，新版才有的 mockup 記進換回紀錄。
    undo(&r, up, gate).unwrap();
    let now = r.row(gate);
    assert_eq!(now.job.status, before[&gate].status);
    assert_eq!(now.job.entries.get(&1), Some(&2), "check 進過兩次");
    assert_eq!(now.job.entries.get(&2), Some(&2), "draft 進過兩次");
    let rows: String = r
        .conn()
        .query_row(
            "SELECT rows FROM job_switches WHERE job_id = ?1 AND how = 'undo'",
            [gate],
            |x| x.get(0),
        )
        .unwrap();
    let rows: serde_json::Value = serde_json::from_str(&rows).unwrap();
    assert_eq!(rows["entries"], serde_json::json!({"mockup": 1}));
    finish(&r, gate);

    // 還沒動過的：原樣回去。
    undo(&r, up, still).unwrap();
    assert_eq!(r.row(still).job.status, before[&still].status);
    finish(&r, still);

    // 換之前被停掉、之後在新版按過開始：回到舊版 draft 重新開始跑（新的編號），新版那次叫停。
    undo(&r, up, halted).unwrap();
    let now = r.row(halted).job;
    let Status::Running { step: 2, run } = now.status else {
        panic!("{:?}", now.status);
    };
    assert!(run > halted_run);
    assert_eq!(
        waiting_since(&r, halted),
        None,
        "連走到 AI 在跑，不算在等你"
    );
    assert!(stop_pending(&r, halted, halted_run));
    finish(&r, halted);

    let shown = r.show(up);
    for want in [
        format!(
            "工作 {gate}「舊工作」停在 final：已換到第 2 版，退回 mockup（工作 {gate} 的理由）；你換回第 1 版了（原因：判錯了）"
        ),
        format!(
            "工作 {again}「舊工作」停在 look：已換到第 2 版，接著走（工作 {again} 的理由）；你手動換過，現在用第 1 版"
        ),
    ] {
        assert!(shown.contains(&want), "報告沒有「{want}」：\n{shown}");
    }
    assert!(
        !shown.contains(&format!("undo {up} {gate}")),
        "換回過的不再印換回：\n{shown}"
    );
    assert_eq!(
        r.list(),
        format!(
            "改版工作 {up}：d 第 1 版 → 第 2 版「加一關」　走完了　7 件：換了 6，其中 4 件後來換回、照舊做完 1\n"
        )
    );
}

/// 舊版：look、draft（AI）、final。新版在中間插一格 AI sketch。
const SK1: &str = r#"title = "插一格"
name = "sk"
format = 1

[[step]]
id = "look"
kind = "gate"
title = "先看一下"

[[step]]
id = "draft"
kind = "ai"
prompt = "p/a.md"

[[step]]
id = "final"
kind = "gate"
title = "最後確認"
"#;

fn sk2() -> String {
    SK1.replace(
        "[[step]]\nid = \"draft\"",
        "[[step]]\nid = \"sketch\"\nkind = \"ai\"\nprompt = \"p/a.md\"\n\n[[step]]\nid = \"draft\"",
    )
}

/// 這件「第 `step` 格第 `entry` 次進格」的執行有幾列（`worker/watch.rs` 的 `seen` 用同一個條件找上一次）。
fn same_entry(r: &Rig, job: JobId, step: i64, entry: i64) -> Vec<Option<String>> {
    runs_of(r, job)
        .into_iter()
        .filter(|(_, s, e, _, _)| *s == step && *e == entry)
        .map(|(_, _, _, result, _)| result)
        .collect()
}

#[test]
fn an_ai_step_only_the_new_version_has_does_not_collide_after_undo_and_keeps_counting() {
    let r = rig("undo-insert");
    r.publish_snap(upgrade_snapshot(None), false);
    r.publish(SK1, false);
    let (j, k) = (r.open(SK1), r.open(SK1));
    let (up, _) = opened(&r.publish(&sk2(), false));
    judged_now(
        &r,
        up,
        &[v(j, "move_on", None), v(k, "move_on", None)],
        false,
    );
    apply_now(&r, up);

    // j：新版的 sketch（序號 1）跑到一半換回；舊版的 draft 也是序號 1。
    r.approve(j);
    assert!(matches!(status(&r.db, j), Status::Running { step: 1, .. }));
    undo(&r, up, j).unwrap();
    r.approve(j);
    assert!(matches!(status(&r.db, j), Status::Running { step: 1, .. }));
    assert_eq!(
        same_entry(&r, j, 1, 1),
        [None],
        "舊版 draft 找不到「同序號、同第幾次進格」的上一列"
    );
    assert_eq!(
        same_entry(&r, j, 10_001, 1),
        [Some("cancelled".to_string())],
        "新版的 sketch 改成 10000 加序號"
    );
    // 再換過去、退回 sketch：那格接著算，是第 2 次進格。
    pass_ai(&r, j);
    r.h.switch_table(SwitchAct {
        job: j,
        to: 2,
        how: SwitchHow::MoveBack {
            to: "sketch".to_string(),
        },
        why: words("還是要先畫"),
        seen: r.row(j).version,
        by: By::Cli,
    })
    .unwrap();
    let now = r.row(j).job;
    assert!(
        matches!(now.status, Status::Running { step: 1, .. }),
        "{now:?}"
    );
    assert_eq!(now.entries.get(&1), Some(&2), "sketch 是第 2 次進格");

    // k：sketch 在跑時移出本週（收尾成停下），再換回、回本週按開始走到舊版 draft。
    r.approve(k);
    move_job(&r, k, Move::To(Shelf::Later));
    undo(&r, up, k).unwrap();
    move_job(&r, k, Move::To(Shelf::ThisWeek));
    move_job(&r, k, Move::Start);
    r.approve(k);
    assert!(matches!(status(&r.db, k), Status::Running { step: 1, .. }));
    assert_eq!(
        same_entry(&r, k, 1, 1),
        [None],
        "不會被當成「上一次做到一半」"
    );
    assert_eq!(same_entry(&r, k, 10_001, 1), [Some("halted".to_string())]);
}

/// 舊版：plan（AI）、look。新版在 look 後面加一格只能做一次的對外動作 send 與開子工作的 kids。
const CH1: &str = r#"title = "會開子工作"
name = "ch"
format = 1

[[step]]
id = "plan"
kind = "ai"
prompt = "p/a.md"

[[step]]
id = "look"
kind = "gate"
title = "先看一下"
"#;

fn ch2() -> String {
    format!(
        "{CH1}\n[[step]]\nid = \"send\"\nkind = \"program\"\naction = \"fake-external\"\n\n\
         [[step]]\nid = \"kids\"\nkind = \"children\"\nfrom = \"plan\"\n"
    )
}

#[test]
fn undo_refuses_after_an_outside_action_or_children_in_the_new_version() {
    let r = rig("undo-outside");
    r.publish_snap(upgrade_snapshot(None), false);
    r.publish(CH1, false);
    let (a, b) = (walk_to(&r, CH1, 1), walk_to(&r, CH1, 1));
    let (up, _) = opened(&r.publish(&ch2(), false));
    judged_now(
        &r,
        up,
        &[v(a, "move_on", None), v(b, "move_on", None)],
        false,
    );
    apply_now(&r, up);
    // a 在新版核准 look，走進 send（開了一列執行）。
    r.approve(a);
    assert!(matches!(status(&r.db, a), Status::Running { step: 2, .. }));
    // b：開子工作那格也一定先開一列執行；這裡直接在資料檔放一列「換過去之後在 kids 開的」。
    let last = r.row(b).job.last_run;
    r.conn()
        .execute(
            "INSERT INTO runs (job_id, run, step, entry, started_at) VALUES (?1, ?2, 3, 1, 0)",
            [b, i64::try_from(last).unwrap() + 1],
        )
        .unwrap();
    let snapshot = dump(&r);
    let why = refused_why(undo(&r, up, a));
    assert!(why.contains("send（fake-external）"), "{why}");
    let why = refused_why(undo(&r, up, b));
    assert!(why.contains("kids 開過子工作"), "{why}");
    assert_eq!(dump(&r), snapshot);
}

/// 停在開著的子工作格的那件這一版還不能換：AI 說要換會被檢查退回重判，說照舊版走就走完，不卡住整次改版。
#[test]
fn a_job_on_an_open_children_step_stays_on_the_old_version() {
    let open = |title: &str| {
        format!(
            "format = 12\nname = \"u\"\ntitle = \"{title}\"\n\n[[step]]\nid = \"kids\"\nkind = \"children\"\nopen = true\n"
        )
    };
    let r = rig("upgrade-open-children");
    let ai = r.ai();
    r.publish_snap(upgrade_snapshot(None), false);
    r.publish(&open("第一版"), false);
    let job = r.open(&open("第一版"));
    let before = r.row(job).job;
    assert!(
        matches!(before.status, Status::WaitingChildren { open: true, .. }),
        "{:?}",
        before.status
    );
    let (up, _) = opened(&r.publish(&open("第二版"), false));
    ai.borrow_mut().answers.extend([
        answer(vec![one(job, "move_on", None)]),
        answer(vec![one(job, "keep_old", None)]),
    ]);
    through(&r, &ai, up);
    assert!(finished(&r, up));
    assert!(ai.borrow().answers.is_empty(), "要換的那份沒被退回重判");
    let input = input_of(&ai, up);
    assert!(
        input.contains("管著底下的工作，離開這格之前不能換版"),
        "題目沒說它為什麼只剩照舊版走：{input}"
    );
    assert_eq!(r.row(job).job, before, "那件一動也沒動");
    assert_eq!(version_now(&r, job), 1);
}

/// 這件現在「從何時開始等你」。
fn waiting_since(r: &Rig, job: JobId) -> Option<i64> {
    r.conn()
        .query_row("SELECT waiting_since FROM jobs WHERE id = ?1", [job], |x| {
            x.get(0)
        })
        .unwrap()
}

#[test]
fn undo_that_walks_on_into_a_gate_starts_waiting_from_now() {
    let r = rig("undo-wait");
    r.publish_snap(upgrade_snapshot(None), false);
    r.publish(&d(1), false);
    // 移出本週時核准 look：停在「該走下一格」，不往下走。
    let j = walk_to(&r, &d(1), 0);
    move_job(&r, j, Move::To(Shelf::Later));
    r.approve(j);
    assert!(
        matches!(status(&r.db, j), Status::Ready { step: 1 }),
        "{:?}",
        status(&r.db, j)
    );
    assert_eq!(waiting_since(&r, j), None);
    let (up, _) = opened(&r.publish(&d(3), false));
    judged_now(&r, up, &[v(j, "move_on", None)], false);
    apply_now(&r, up);
    move_job(&r, j, Move::To(Shelf::ThisWeek));
    move_job(&r, j, Move::Start);
    // 換回：底是「該走下一格」、現在在本週按過開始，照舊版走到 check 關卡，從現在開始等你（換之前沒在等）。
    undo(&r, up, j).unwrap();
    assert!(
        matches!(status(&r.db, j), Status::WaitingYou { step: 1, .. }),
        "{:?}",
        status(&r.db, j)
    );
    assert!(waiting_since(&r, j).is_some(), "走進關卡就從現在開始等你");
}

// ───────────── 補判：列出時在跑、判斷後動過的，停下之後再判一輪 ─────────────

/// 補 `up` 的那件補判；沒開是 `None`。
fn again_by(r: &Rig, up: JobId) -> Option<JobId> {
    Reader::open(&r.db).unwrap().again_by(up).unwrap()
}

/// 補判一定開了，回它的編號。
fn follow_up(r: &Rig, up: JobId) -> JobId {
    again_by(r, up).unwrap_or_else(|| panic!("改版工作 {up} 沒開補判"))
}

/// 改版工作停在等它們停下那格（改版表的第 1 格）。
fn at_wait(r: &Rig, up: JobId) -> bool {
    matches!(status(&r.db, up), Status::Running { step: 0, .. })
}

/// 報告裡那件工作的那一行。
fn line_of(shown: &str, job: JobId) -> String {
    let head = format!("工作 {job}「");
    let line = shown.lines().find(|l| l.contains(&head));
    line.unwrap_or_else(|| panic!("報告沒有工作 {job}：{shown}"))
        .to_string()
}

/// 用同一支巡查巡 `n` 輪（時間照 `at`），不管巡到哪。
fn rounds(r: &Rig, ai: &Rc<RefCell<Ai>>, n: i64) {
    let mut e = r.engine(ai, Crash::armed(None));
    for round in 0..n {
        e.tick(at(round)).unwrap();
    }
}

/// 一般改版走完：停在先看那關就核准。
fn through(r: &Rig, ai: &Rc<RefCell<Ai>>, up: JobId) {
    run_through(r, ai, up, Crash::armed(None));
}

/// 那件現在用第幾版（d 表）。
fn version_now(r: &Rig, job: JobId) -> i64 {
    Reader::open(&r.db)
        .unwrap()
        .version_of(&r.row(job).fingerprint)
        .unwrap()
        .unwrap()
        .1
}

/// 改版工作 `up` 叫 AI 時的題目檔（最後一次）。
fn input_of(ai: &Rc<RefCell<Ai>>, up: JobId) -> String {
    ai.borrow()
        .judged
        .iter()
        .rfind(|(j, ..)| *j == up)
        .map(|(_, _, input, _)| input.clone())
        .unwrap_or_else(|| panic!("改版工作 {up} 沒叫過 AI"))
}

#[test]
fn running_items_are_judged_again_once_they_stop() {
    let r = rig("again-running");
    let ai = r.ai();
    r.publish(&d(1), false);
    // a 在 look；j6、k 的 AI 正在跑（hold 住）。
    let [a, j6, k] = old_jobs(&r, &ai, 1, &[0, 2, 2])[..] else {
        unreachable!()
    };
    r.publish_snap(always_looks(), false);
    let (up, _) = opened(&r.publish(&d(3), false));
    ai.borrow_mut()
        .answers
        .push_back(answer(vec![one(a, "move_on", None)]));
    r.drive(&ai, Crash::armed(None), &|r| at_look(r, up));
    let shown = r.show(up);
    let before =
        format!("工作 {j6}「舊工作」停在 draft：列出時 AI 正在跑，照判斷換完之後等它停下再判一輪");
    assert!(shown.contains(&before), "{shown}");
    r.approve(up);
    r.drive(&ai, Crash::armed(None), &|r| finished(r, up));

    // 換的那一筆寫入同時記要再判、開補判。
    let items = r.items(up);
    assert_eq!(items[&a].outcome, "applied");
    assert!(!items[&a].again);
    for j in [j6, k] {
        assert_eq!(
            (items[&j].outcome.as_str(), items[&j].again),
            ("running", true)
        );
    }
    let up2 = follow_up(&r, up);
    let row = Reader::open(&r.db).unwrap().upgrade(up2).unwrap().unwrap();
    assert_eq!(row.again_of, Some(up));
    assert_eq!(
        r.row(up2).title,
        format!("改版補判：d 第 2 版（改版工作 {up} 留下的 2 件）")
    );
    // 兩件都還在跑：補判停在等的那格，不叫 AI。
    rounds(&r, &ai, 5);
    assert!(at_wait(&r, up2), "{:?}", status(&r.db, up2));
    let shown = r.show(up);
    let want = format!(
        "工作 {j6}「舊工作」停在 draft：列出時 AI 正在跑，等它停下由改版工作 {up2} 再判一輪"
    );
    assert!(shown.contains(&want), "{shown}");
    let shown = r.show(up2);
    let head = format!(
        "改版工作 {up2}：補判改版工作 {up} 留下的 2 件（d → 第 2 版）　第 1 格 wait 正在做"
    );
    assert!(shown.contains(&head), "{shown}");
    assert!(shown.contains("還有 2 件在跑"), "{shown}");
    assert!(r.list().contains("等再判 2"), "{}", r.list());

    // k 寫完停在 final，再被移出本週、核准 final 前先退回：停在「該走下一格」也算停下。
    ai.borrow_mut().hold.remove(&k);
    rounds(&r, &ai, 3);
    assert!(matches!(
        status(&r.db, k),
        Status::WaitingYou { step: 3, .. }
    ));
    assert!(at_wait(&r, up2), "j6 還在跑：照等");
    move_job(&r, k, Move::To(Shelf::Later));
    let Status::WaitingYou { run, .. } = status(&r.db, k) else {
        unreachable!()
    };
    let reject = Event::Reject {
        run,
        note: "重看一次".to_string(),
    };
    send(&r.h, k, reject, Actor::Program).unwrap();
    assert!(
        matches!(status(&r.db, k), Status::Ready { step: 0 }),
        "{:?}",
        status(&r.db, k)
    );
    // j6 寫完停在 final：兩件都停了，不到 24 小時補判就往下走、判到兩件。
    ai.borrow_mut().hold.remove(&j6);
    ai.borrow_mut().answers.push_back(answer(vec![
        one(j6, "move_back", Some("mockup")),
        one(k, "move_on", None),
    ]));
    r.drive(&ai, Crash::armed(None), &|r| at_look(r, up2));
    let input = input_of(&ai, up2);
    for want in [
        format!("#### 工作 {j6}「舊工作」"),
        format!("#### 工作 {k}「舊工作」"),
        format!(
            "- 上一輪：改版工作 {up} 列出時 AI 正在做它，沒判（只當參考，照它現在停的位置重判）"
        ),
    ] {
        assert!(input.contains(&want), "題目檔沒有「{want}」：\n{input}");
    }
    assert!(!input.contains(&format!("#### 工作 {a}「")), "換過的不再判");
    r.approve(up2);
    r.drive(&ai, Crash::armed(None), &|r| finished(r, up2));
    let items2 = r.items(up2);
    assert_eq!(items2.keys().copied().collect::<Vec<_>>(), [j6, k]);
    for j in [j6, k] {
        assert_eq!(items2[&j].outcome, "applied");
        assert_eq!(version_now(&r, j), 2);
        assert_eq!(r.switched_by(j), ["program"]);
    }
    assert!(
        matches!(status(&r.db, j6), Status::WaitingYou { step: 1, .. }),
        "j6 退回 mockup：{:?}",
        status(&r.db, j6)
    );
    assert_eq!(again_by(&r, up2), None, "補判不再開補判");
    let shown = r.show(up);
    let want = format!("列出時 AI 正在跑，改版工作 {up2} 再判後換到第 2 版");
    assert!(shown.contains(&want), "{shown}");
    assert!(
        !shown.contains("你手動換過"),
        "補判換的不算你手動換：\n{shown}"
    );
    let list = r.list();
    assert!(
        list.contains(&format!("改版工作 {up2}：補判改版工作 {up} 留下的 2 件")),
        "{list}"
    );
    assert!(list.contains("換了 2"), "{list}");

    // 換過去的照新版走到做完。
    move_job(&r, k, Move::To(Shelf::ThisWeek));
    move_job(&r, k, Move::Start);
    r.drive(&ai, Crash::armed(None), &|r| {
        for j in [j6, k] {
            if let Status::WaitingYou { .. } = status(&r.db, j) {
                r.approve(j);
            }
        }
        [j6, k].iter().all(|j| status(&r.db, *j) == Status::Done)
    });
    assert!(
        r.row(j6).job.entries.get(&1).copied().unwrap_or(0) > 0,
        "j6 照新版走過 mockup"
    );
}

#[test]
fn a_lone_running_job_still_gets_a_follow_up() {
    let r = rig("again-lone");
    let ai = r.ai();
    r.publish(&d(1), false);
    let [j] = old_jobs(&r, &ai, 1, &[2])[..] else {
        unreachable!()
    };
    r.publish_snap(upgrade_snapshot(None), false);
    let (up, _) = opened(&r.publish(&d(3), false));
    // 沒東西可判：不叫 AI、不停下，apply 照走、開補判。
    r.drive(&ai, Crash::armed(None), &|r| finished(r, up));
    assert!(ai.borrow().judged.is_empty());
    // 一件都沒判、也沒跳過：不寫通知（等它停下再判的那一次才算）。
    assert!(notices(&r).is_empty());
    let item = &r.items(up)[&j];
    assert_eq!((item.outcome.as_str(), item.again), ("running", true));
    let up2 = follow_up(&r, up);
    let shown = r.show(up);
    let want = format!("列出時 AI 正在跑，等它停下由改版工作 {up2} 再判一輪");
    assert!(shown.contains(&want), "{shown}");
    assert!(r.list().contains("等再判 1"), "{}", r.list());

    ai.borrow_mut().hold.remove(&j);
    ai.borrow_mut()
        .answers
        .push_back(answer(vec![one(j, "move_back", Some("mockup"))]));
    through(&r, &ai, up2);
    assert_eq!(r.items(up2)[&j].outcome, "applied");
    assert!(matches!(
        status(&r.db, j),
        Status::WaitingYou { step: 1, .. }
    ));
}

/// 補判也要有主線：foreman 專案對到哪條就掛哪條；認不出來不開，報告寫原因，換過的照樣算數。
#[test]
fn a_follow_up_needs_a_mainline_too() {
    for project in [Some("foreman"), None] {
        let r = rig(&format!("again-line-{}", project.is_some()));
        let ai = r.ai();
        r.publish(&d(1), false);
        old_jobs(&r, &ai, 1, &[2]);
        r.publish_snap(upgrade_snapshot(None), false);
        let (up, _) = opened(&r.publish(&d(3), false));
        // 改版工作開好之後才登記主線。
        let act = MainlineSet {
            name: words("工具線"),
            projects: project.into_iter().map(words).collect(),
            olds: Vec::new(),
        };
        r.h.set_mainline(act).unwrap();
        r.drive(&ai, Crash::armed(None), &|r| finished(r, up));
        if project.is_some() {
            let up2 = follow_up(&r, up);
            assert_eq!(r.row(up2).stream.as_deref(), Some("工具線"));
        } else {
            assert_eq!(again_by(&r, up), None);
            assert_eq!(r.jobs(), 2, "說沒開卻多了一件");
            let shown = r.show(up);
            let want = "專案「foreman」尚未對應主線，未建立補判";
            assert!(shown.contains(want), "{shown}");
        }
    }
}

#[test]
fn moved_items_are_judged_again_where_they_are_now() {
    let r = rig("again-moved");
    let ai = r.ai();
    r.publish(&d(1), false);
    let [j7] = old_jobs(&r, &ai, 1, &[0])[..] else {
        unreachable!()
    };
    r.publish_snap(always_looks(), false);
    let (up, _) = opened(&r.publish(&d(3), false));
    ai.borrow_mut()
        .answers
        .push_back(answer(vec![one(j7, "move_on", None)]));
    r.drive(&ai, Crash::armed(None), &|r| at_look(r, up));
    // 判完、你核准之前，j7 被按過 look。
    r.approve(j7);
    r.approve(up);
    r.drive(&ai, Crash::armed(None), &|r| finished(r, up));
    let item = &r.items(up)[&j7];
    assert_eq!((item.outcome.as_str(), item.again), ("moved", true));
    let up2 = follow_up(&r, up);
    // j7 停在 check（關卡）：已經停了，補判不等，照它現在的位置判。
    ai.borrow_mut()
        .answers
        .push_back(answer(vec![one(j7, "move_back", Some("mockup"))]));
    r.drive(&ai, Crash::armed(None), &|r| at_look(r, up2));
    let input = input_of(&ai, up2);
    for want in [
        "- 現在：停在 check 等人：關卡".to_string(),
        format!(
            "- 上一輪：改版工作 {up} 判 move_on：工作 {j7} 的理由；之後它動過了（往前走、被退回或補了資料），沒換"
        ),
    ] {
        assert!(input.contains(&want), "題目檔沒有「{want}」：\n{input}");
    }
    let listed: Status =
        serde_json::from_str::<foreman_core::decide::Job>(&r.items(up2)[&j7].listed)
            .unwrap()
            .status;
    assert!(
        matches!(listed, Status::WaitingYou { step: 1, .. }),
        "照現在停的位置列：{listed:?}"
    );
    r.approve(up2);
    r.drive(&ai, Crash::armed(None), &|r| finished(r, up2));
    assert_eq!(r.items(up2)[&j7].outcome, "applied");
    assert!(
        matches!(status(&r.db, j7), Status::WaitingYou { step: 1, .. }),
        "退回 mockup"
    );
    let shown = r.show(up);
    let want = format!(
        "工作 {j7}「舊工作」停在 look：判斷後動過，沒換；AI 原本判 換到新版接著走：工作 {j7} 的理由；改版工作 {up2} 再判後換到第 2 版"
    );
    assert!(shown.contains(&want), "{shown}");
}

#[test]
fn waiting_gives_up_after_a_day() {
    use foreman::store::AGAIN_WAIT;
    let r = rig("again-day");
    let ai = r.ai();
    r.publish(&d(1), false);
    // j6 一直在跑；m 在 look、判完後被按過去（等一下停下之後又開始跑）。
    let [j6, m] = old_jobs(&r, &ai, 1, &[2, 0])[..] else {
        unreachable!()
    };
    r.publish_snap(always_looks(), false);
    let (up, _) = opened(&r.publish(&d(3), false));
    ai.borrow_mut()
        .answers
        .push_back(answer(vec![one(m, "move_on", None)]));
    r.drive(&ai, Crash::armed(None), &|r| at_look(r, up));
    r.approve(m);
    r.approve(up);
    r.drive(&ai, Crash::armed(None), &|r| finished(r, up));
    let up2 = follow_up(&r, up);
    let opened_at = Reader::open(&r.db)
        .unwrap()
        .upgrade(up2)
        .unwrap()
        .unwrap()
        .at;
    let mut e = r.engine(&ai, Crash::armed(None));
    for t in [opened_at + 60_000, opened_at + AGAIN_WAIT - 60_000] {
        e.tick(t).unwrap();
        assert!(
            at_wait(&r, up2),
            "差一分鐘滿 24 小時還在等：{:?}",
            status(&r.db, up2)
        );
    }
    // 滿 24 小時：往下走；j6 還在跑照舊版，m 停在 check 照判。
    ai.borrow_mut()
        .answers
        .push_back(answer(vec![one(m, "move_on", None)]));
    for k in 0..20 {
        if at_look(&r, up2) {
            break;
        }
        e.tick(opened_at + AGAIN_WAIT + k * 1_000).unwrap();
    }
    assert!(at_look(&r, up2), "{:?}", status(&r.db, up2));
    r.approve(up2);
    for k in 20..40 {
        e.tick(opened_at + AGAIN_WAIT + k * 1_000).unwrap();
    }
    assert!(finished(&r, up2));
    let items = r.items(up2);
    assert_eq!(items[&j6].outcome, "running");
    assert_eq!(
        items[&j6].problem.as_deref(),
        Some("等滿 24 小時還在跑，照舊版")
    );
    assert_eq!(items[&m].outcome, "applied");
    assert!(
        items.values().all(|i| !i.again),
        "只補判一輪：補判留下的不記要再判"
    );
    assert_eq!(again_by(&r, up2), None);
    assert_eq!(version_now(&r, j6), 1, "j6 照舊版");
    let shown = r.show(up2);
    let want = format!("工作 {j6}「舊工作」停在 draft：等滿 24 小時還在跑，照舊版");
    assert!(shown.contains(&want), "{shown}");
    // 它停下之後報告附手動換的指令。
    ai.borrow_mut().hold.remove(&j6);
    rounds(&r, &ai, 3);
    let shown = r.show(up2);
    assert!(
        shown.contains(&format!("換到新版接著走：foreman job switch {j6} --seen")),
        "{shown}"
    );
}

#[test]
fn a_follow_up_listing_a_job_that_started_again_keeps_it_old() {
    let r = rig("again-again");
    let ai = r.ai();
    r.publish(&d(1), false);
    let [m] = old_jobs(&r, &ai, 1, &[0])[..] else {
        unreachable!()
    };
    r.publish_snap(always_looks(), false);
    let (up, _) = opened(&r.publish(&d(3), false));
    ai.borrow_mut()
        .answers
        .push_back(answer(vec![one(m, "move_on", None)]));
    r.drive(&ai, Crash::armed(None), &|r| at_look(r, up));
    r.approve(m);
    r.approve(up);
    r.drive(&ai, Crash::armed(None), &|r| finished(r, up));
    let up2 = follow_up(&r, up);
    // 一輪一輪巡：m 停在 check，wait 一過就核准 check、AI 開始跑（hold 住），list 列到它又在跑。
    let mut e = r.engine(&ai, Crash::armed(None));
    let mut round = 0;
    while at_wait(&r, up2) {
        e.tick(at(round)).unwrap();
        round += 1;
        assert!(round < 10, "補判一直沒過等的那格");
    }
    ai.borrow_mut().hold.insert(m);
    r.approve(m);
    for _ in 0..10 {
        e.tick(at(round)).unwrap();
        round += 1;
    }
    assert!(
        finished(&r, up2),
        "沒東西可判就直接走完：{:?}",
        status(&r.db, up2)
    );
    let item = &r.items(up2)[&m];
    assert_eq!(item.outcome, "running");
    assert_eq!(item.problem.as_deref(), Some("補判列出時又在跑，照舊版"));
    assert!(!item.again);
    assert_eq!(again_by(&r, up2), None);
}

#[test]
fn a_newer_upgrade_ends_the_wait() {
    let r = rig("again-newer");
    let ai = r.ai();
    r.publish(&d(1), false);
    let [j6] = old_jobs(&r, &ai, 1, &[2])[..] else {
        unreachable!()
    };
    r.publish_snap(always_looks(), false);
    let (up, _) = opened(&r.publish(&d(3), false));
    r.drive(&ai, Crash::armed(None), &|r| finished(r, up));
    let up2 = follow_up(&r, up);
    rounds(&r, &ai, 3);
    assert!(at_wait(&r, up2));
    // 補判在等時發布第 3 版：補判不等、不判，第 3 版的改版把 j6 當一般舊工作列（還在跑就記在跑）。
    let (up3, _) = opened(&r.publish(&d(3).replace("四格", "四格 4"), false));
    r.drive(&ai, Crash::armed(None), &|r| {
        finished(r, up2) && finished(r, up3)
    });
    assert!(r.items(up2).is_empty(), "補判沒列、沒判");
    let row = Reader::open(&r.db).unwrap().upgrade(up2).unwrap().unwrap();
    assert!(row.summary.unwrap().contains("第 2 版已經被第 3 版取代"));
    let item = &r.items(up3)[&j6];
    assert_eq!((item.outcome.as_str(), item.from_version), ("running", 1));
    assert!(ai.borrow().judged.is_empty());
    // 原本那件的報告：補判已經結束、沒判它，交給第 3 版那件，不再說「等它停下由補判再判」。
    let shown = r.show(up);
    let want = format!("列出時 AI 正在跑，後面有第 3 版的改版（改版工作 {up3}），交給它");
    assert!(shown.contains(&want), "{shown}");
    assert!(!shown.contains("再判一輪"), "{shown}");
    // j6 停下後，第 3 版那件改版開的補判把它換過去：原本那件的報告寫是哪件改版換的，不寫你手動換過。
    let up4 = follow_up(&r, up3);
    ai.borrow_mut()
        .answers
        .push_back(answer(vec![one(j6, "move_on", None)]));
    ai.borrow_mut().hold.remove(&j6);
    through(&r, &ai, up4);
    assert_eq!(r.items(up4)[&j6].outcome, "applied");
    let line = line_of(&r.show(up), j6);
    let want = format!("改版工作 {up4} 換過，現在用第 3 版");
    assert!(line.contains(&want) && !line.contains("手動換過"), "{line}");

    // 原本那件換之前已經發布新版：不開補判，報告寫交給後面那件。
    let r = rig("again-newer-before");
    let ai = r.ai();
    r.publish(&d(1), false);
    let [a, j6, f] = old_jobs(&r, &ai, 1, &[0, 2, 2])[..] else {
        unreachable!()
    };
    r.publish_snap(always_looks(), false);
    let (up, _) = opened(&r.publish(&d(3), false));
    ai.borrow_mut()
        .answers
        .push_back(answer(vec![one(a, "move_on", None)]));
    r.drive(&ai, Crash::armed(None), &|r| at_look(r, up));
    // f 在你核准之前做完。
    ai.borrow_mut().hold.remove(&f);
    r.drive(&ai, Crash::armed(None), &|r| {
        if let Status::WaitingYou { .. } = status(&r.db, f) {
            r.approve(f);
        }
        status(&r.db, f) == Status::Done
    });
    let (up3, _) = opened(&r.publish(&d(3).replace("四格", "四格 4"), false));
    r.approve(up);
    r.drive(&ai, Crash::armed(None), &|r| finished(r, up));
    assert!(r.items(up)[&j6].again, "要再判照記");
    assert_eq!(again_by(&r, up), None, "有新改版在排：不開補判");
    let shown = r.show(up);
    let want = format!("列出時 AI 正在跑，後面有第 3 版的改版（改版工作 {up3}），交給它");
    assert!(shown.contains(&want), "{shown}");
    // 做完的那件不交給新改版（它不會列做完的），照「已經結束」寫。
    let want =
        format!("工作 {f}「舊工作」停在 draft：列出時 AI 正在跑，換完時它已經結束，不用再判");
    assert!(shown.contains(&want), "{shown}");
    // 沒開補判：沒有人會補判，upgrade list 不算「等再判」，照列出時在跑算。
    let list = r.list();
    assert!(list.contains("換了 1、列出時在跑 2"), "{list}");
    assert!(!list.contains("等再判"), "{list}");

    // 沒開補判、新改版把它換掉：報告寫交給新改版，不寫你手動換過。
    let r = rig("again-newer-switches");
    let ai = r.ai();
    r.publish(&d(1), false);
    let [a, j6] = old_jobs(&r, &ai, 1, &[0, 2])[..] else {
        unreachable!()
    };
    r.publish_snap(always_looks(), false);
    let (up, _) = opened(&r.publish(&d(3), false));
    ai.borrow_mut()
        .answers
        .push_back(answer(vec![one(a, "move_on", None)]));
    r.drive(&ai, Crash::armed(None), &|r| at_look(r, up));
    ai.borrow_mut().hold.remove(&j6);
    r.drive(&ai, Crash::armed(None), &|r| {
        matches!(status(&r.db, j6), Status::WaitingYou { step: 3, .. })
    });
    let (up3, _) = opened(&r.publish(&d(3).replace("四格", "四格 4"), false));
    r.approve(up);
    r.drive(&ai, Crash::armed(None), &|r| finished(r, up));
    assert_eq!(again_by(&r, up), None);
    ai.borrow_mut().answers.push_back(answer(vec![
        one(a, "move_on", None),
        one(j6, "move_on", None),
    ]));
    through(&r, &ai, up3);
    assert_eq!(r.items(up3)[&j6].outcome, "applied");
    let shown = r.show(up);
    let want = format!("列出時 AI 正在跑，後面有第 3 版的改版（改版工作 {up3}），交給它");
    assert!(shown.contains(&want), "{shown}");
    let want = format!("改版工作 {up3} 換過，現在用第 3 版");
    let line = line_of(&shown, j6);
    assert!(line.contains(&want) && !line.contains("手動換過"), "{line}");
    // 這次改版換過去的，後來又被新改版換走：一樣寫是哪件改版換的。
    let line = line_of(&shown, a);
    assert!(
        line.contains("已換到第 2 版") && line.contains(&want),
        "{line}"
    );
    assert!(!line.contains("手動換過"), "{line}");
}

#[test]
fn items_switched_by_hand_are_not_waited_for() {
    let r = rig("again-by-hand");
    let ai = r.ai();
    r.publish(&d(1), false);
    let [j6, k] = old_jobs(&r, &ai, 1, &[2, 2])[..] else {
        unreachable!()
    };
    r.publish_snap(always_looks(), false);
    let (up, _) = opened(&r.publish(&d(3), false));
    r.drive(&ai, Crash::armed(None), &|r| finished(r, up));
    let up2 = follow_up(&r, up);
    // j6 寫完停在 final，你手動把它換到第 2 版，之後它照新版又跑到 AI 格（hold 住）。
    ai.borrow_mut().hold.remove(&j6);
    rounds(&r, &ai, 3);
    r.h.switch_table(SwitchAct {
        job: j6,
        to: 2,
        how: SwitchHow::MoveBack {
            to: "check".to_string(),
        },
        why: words("我先換"),
        seen: r.row(j6).version,
        by: By::Cli,
    })
    .unwrap();
    ai.borrow_mut().hold.insert(j6);
    r.approve(j6);
    rounds(&r, &ai, 3);
    assert!(matches!(status(&r.db, j6), Status::Running { step: 3, .. }));
    assert!(at_wait(&r, up2), "k 還在跑");
    // k 停下：j6 雖然在跑，但已經被手動換掉，不等它、也不判它。
    ai.borrow_mut().hold.remove(&k);
    ai.borrow_mut()
        .answers
        .push_back(answer(vec![one(k, "move_on", None)]));
    through(&r, &ai, up2);
    let items = r.items(up2);
    assert_eq!(items.keys().copied().collect::<Vec<_>>(), [k]);
    assert_eq!(items[&k].outcome, "applied");
    assert!(!input_of(&ai, up2).contains(&format!("#### 工作 {j6}「")));
    let shown = r.show(up);
    let want = format!(
        "工作 {j6}「舊工作」停在 draft：列出時 AI 正在跑，改版工作 {up2} 不再判它；你手動換過，現在用第 2 版"
    );
    assert!(shown.contains(&want), "{shown}");

    // 要再判的換完時都已經做完：不開空的補判。
    let r = rig("again-all-done");
    let ai = r.ai();
    r.publish(&d(1), false);
    let [a, j] = old_jobs(&r, &ai, 1, &[0, 2])[..] else {
        unreachable!()
    };
    r.publish_snap(always_looks(), false);
    let (up, _) = opened(&r.publish(&d(3), false));
    ai.borrow_mut()
        .answers
        .push_back(answer(vec![one(a, "move_on", None)]));
    r.drive(&ai, Crash::armed(None), &|r| at_look(r, up));
    ai.borrow_mut().hold.remove(&j);
    r.drive(&ai, Crash::armed(None), &|r| {
        if let Status::WaitingYou { .. } = status(&r.db, j) {
            r.approve(j);
        }
        status(&r.db, j) == Status::Done
    });
    let jobs = r.jobs();
    r.approve(up);
    r.drive(&ai, Crash::armed(None), &|r| finished(r, up));
    assert_eq!(again_by(&r, up), None);
    assert_eq!(r.jobs(), jobs);
    let shown = r.show(up);
    assert!(shown.contains("換完時它已經結束，不用再判"), "{shown}");
}

#[test]
fn follow_up_reports_count_and_word_what_really_happened() {
    // 列出時 j、k 在跑；j 在你核准前做完：補判標題、報告第一行都是 1 件，upgrade list 的「等再判」只算 k，
    // j 照原本的結果算進「列出時在跑」。拿掉 `again_counted` 或報告第一行改回數全部 again，這段紅。
    let r = rig("again-count");
    let ai = r.ai();
    r.publish(&d(1), false);
    let [a, j, k] = old_jobs(&r, &ai, 1, &[0, 2, 2])[..] else {
        unreachable!()
    };
    r.publish_snap(always_looks(), false);
    let (up, _) = opened(&r.publish(&d(3), false));
    ai.borrow_mut()
        .answers
        .push_back(answer(vec![one(a, "move_on", None)]));
    r.drive(&ai, Crash::armed(None), &|r| at_look(r, up));
    ai.borrow_mut().hold.remove(&j);
    r.drive(&ai, Crash::armed(None), &|r| {
        if let Status::WaitingYou { .. } = status(&r.db, j) {
            r.approve(j);
        }
        status(&r.db, j) == Status::Done
    });
    r.approve(up);
    r.drive(&ai, Crash::armed(None), &|r| finished(r, up));
    let up2 = follow_up(&r, up);
    rounds(&r, &ai, 3);
    assert!(at_wait(&r, up2));
    assert_eq!(
        r.row(up2).title,
        format!("改版補判：d 第 2 版（改版工作 {up} 留下的 1 件）")
    );
    assert!(
        r.show(up2)
            .contains(&format!("補判改版工作 {up} 留下的 1 件")),
        "{}",
        r.show(up2)
    );
    let list = r.list();
    assert!(list.contains("換了 1、列出時在跑 1、等再判 1"), "{list}");

    // 補判在等時被你放棄：原本那件的報告不再說「等它停下由補判再判」。
    move_job(
        &r,
        up2,
        Move::Drop {
            reason: words("不補判了"),
        },
    );
    let shown = r.show(up);
    let want = format!(
        "工作 {k}「舊工作」停在 draft：列出時 AI 正在跑，改版工作 {up2} 沒判它就結束了，照舊版走"
    );
    assert!(shown.contains(&want), "{shown}");
    // 補判被放棄了：沒有人會再判，upgrade list 不算「等再判」。
    let list = r.list();
    assert!(list.contains("換了 1、列出時在跑 2"), "{list}");
    assert!(!list.contains("等再判"), "{list}");

    // 補判換過去之後你又換回：原本那件的報告照現在寫，不只說換到新版。
    let r = rig("again-undo");
    let ai = r.ai();
    r.publish(&d(1), false);
    let [a, k] = old_jobs(&r, &ai, 1, &[0, 2])[..] else {
        unreachable!()
    };
    r.publish_snap(always_looks(), false);
    let (up, _) = opened(&r.publish(&d(3), false));
    ai.borrow_mut()
        .answers
        .push_back(answer(vec![one(a, "move_on", None)]));
    through(&r, &ai, up);
    let up2 = follow_up(&r, up);
    ai.borrow_mut().hold.remove(&k);
    ai.borrow_mut()
        .answers
        .push_back(answer(vec![one(k, "move_on", None)]));
    through(&r, &ai, up2);
    assert_eq!(version_now(&r, k), 2);
    undo(&r, up2, k).unwrap();
    assert_eq!(version_now(&r, k), 1);
    let shown = r.show(up);
    let want = format!(
        "工作 {k}「舊工作」停在 draft：列出時 AI 正在跑，改版工作 {up2} 再判後換到第 2 版，你又換回第 1 版了（原因：判錯了）"
    );
    assert!(shown.contains(&want), "{shown}");
    assert!(!shown.contains("你手動換過"), "{shown}");
}

#[test]
fn a_second_look_does_not_open_a_third() {
    let r = rig("again-once");
    let ai = r.ai();
    r.publish(&d(1), false);
    let [j7] = old_jobs(&r, &ai, 1, &[0])[..] else {
        unreachable!()
    };
    r.publish_snap(always_looks(), false);
    let (up, _) = opened(&r.publish(&d(3), false));
    ai.borrow_mut()
        .answers
        .push_back(answer(vec![one(j7, "move_on", None)]));
    r.drive(&ai, Crash::armed(None), &|r| at_look(r, up));
    r.approve(j7);
    r.approve(up);
    r.drive(&ai, Crash::armed(None), &|r| finished(r, up));
    let up2 = follow_up(&r, up);
    ai.borrow_mut()
        .answers
        .push_back(answer(vec![one(j7, "move_on", None)]));
    r.drive(&ai, Crash::armed(None), &|r| at_look(r, up2));
    // 補判判完、核准之前，j7 又被按過 check。
    r.approve(j7);
    r.approve(up2);
    r.drive(&ai, Crash::armed(None), &|r| finished(r, up2));
    let item = &r.items(up2)[&j7];
    assert_eq!((item.outcome.as_str(), item.again), ("moved", false));
    assert_eq!(again_by(&r, up2), None, "只補判一次");
    let n: i64 = r
        .conn()
        .query_row("SELECT count(*) FROM upgrades", [], |x| x.get(0))
        .unwrap();
    assert_eq!(n, 2);
    let shown = r.show(up2);
    let want = format!("工作 {j7}「舊工作」停在 check：判斷後動過，沒換");
    assert!(shown.contains(&want), "{shown}");
    assert!(
        shown.contains(&format!("foreman job switch {j7} --seen")),
        "附手動換的指令：\n{shown}"
    );
}

#[test]
fn a_follow_up_that_cannot_open_does_not_block_switching() {
    // 改版用的表重發成開不成工作的一版：換照常，報告寫沒開補判的原因。
    let setup = |name: &str| {
        let r = rig(name);
        let ai = r.ai();
        r.publish(&d(1), false);
        let [a, j] = old_jobs(&r, &ai, 1, &[0, 2])[..] else {
            unreachable!()
        };
        r.publish_snap(always_looks(), false);
        let (up, _) = opened(&r.publish(&d(3), false));
        ai.borrow_mut()
            .answers
            .push_back(answer(vec![one(a, "move_on", None)]));
        r.drive(&ai, Crash::armed(None), &|r| at_look(r, up));
        (r, ai, a, j, up)
    };
    let (r, ai, a, j, up) = setup("again-bad-table");
    let bad = G1.replace("name = \"g\"", "name = \"upgrade\"");
    r.publish(&bad, false);
    let jobs = r.jobs();
    r.approve(up);
    r.drive(&ai, Crash::armed(None), &|r| finished(r, up));
    assert_eq!(r.items(up)[&a].outcome, "applied");
    assert!(r.items(up)[&j].again);
    assert_eq!(again_by(&r, up), None);
    assert_eq!(r.jobs(), jobs, "開不成就一件都沒開");
    let summary = Reader::open(&r.db)
        .unwrap()
        .upgrade(up)
        .unwrap()
        .unwrap()
        .summary
        .unwrap();
    assert!(summary.contains("改版用的表無法建立補判"), "{summary}");
    let shown = r.show(up);
    assert!(shown.contains("改版用的表無法建立補判"), "{shown}");
    assert!(
        shown.contains(&format!(
            "工作 {j}「舊工作」停在 draft：列出時 AI 正在跑，沒開補判"
        )),
        "{shown}"
    );

    // 開補判那一刻資料檔寫入出錯：換與補判都沒寫，下一輪整筆重來後兩樣都有。
    let (r, ai, a, _, up) = setup("again-db-error");
    r.conn()
        .execute_batch(
            "CREATE TRIGGER no_upgrade BEFORE INSERT ON upgrades BEGIN SELECT RAISE(ABORT, '寫不進去'); END;",
        )
        .unwrap();
    let before = r.row(a).fingerprint;
    r.approve(up);
    rounds(&r, &ai, 5);
    assert!(
        matches!(status(&r.db, up), Status::Running { step: 5, .. }),
        "apply 那格下一輪再來：{:?}",
        status(&r.db, up)
    );
    assert_eq!(r.row(a).fingerprint, before, "換也沒寫");
    assert!(
        r.items(up)
            .values()
            .all(|i| i.outcome != "applied" && !i.again)
    );
    assert_eq!(again_by(&r, up), None);
    r.conn().execute_batch("DROP TRIGGER no_upgrade").unwrap();
    r.drive(&ai, Crash::armed(None), &|r| finished(r, up));
    assert_eq!(r.items(up)[&a].outcome, "applied");
    assert_eq!(r.switched_by(a), ["program"]);
    follow_up(&r, up);
}

/// 把這件存的狀態弄壞（讀不出來），修改次數加一。
fn spoil(r: &Rig, job: JobId) {
    r.conn()
        .execute(
            r#"UPDATE jobs SET state = '{"x":1}', version = version + 1 WHERE id = ?1"#,
            [job],
        )
        .unwrap();
}

#[test]
fn an_unreadable_old_job_is_skipped_and_listed_in_the_report() {
    let r = rig("skip-unreadable");
    let ai = r.ai();
    r.publish(&d(1), false);
    let [a, b] = old_jobs(&r, &ai, 1, &[0, 0])[..] else {
        unreachable!()
    };
    let b_fp = r
        .conn()
        .query_row("SELECT fingerprint FROM jobs WHERE id = ?1", [b], |x| {
            x.get::<_, String>(0)
        })
        .unwrap();
    spoil(&r, b);
    r.publish_snap(upgrade_snapshot(None), false);
    let (up, _) = opened(&r.publish(&d(3), false));
    ai.borrow_mut().answers.push_back(answer(vec![torn(a)]));
    r.drive(&ai, Crash::armed(None), &|r| at_look(r, up));
    // 不給 AI 判、記進改版紀錄，其他件照判。
    let (_, _, input, _) = ai.borrow().judged[0].clone();
    assert!(!input.contains(&format!("工作 {b}「")), "{input}");
    assert_eq!(r.items(up).keys().copied().collect::<Vec<_>>(), [a]);
    let row = Reader::open(&r.db).unwrap().upgrade(up).unwrap().unwrap();
    let [Skipped { job, title, raw }] = &row.skipped[..] else {
        panic!("{:?}", row.skipped)
    };
    assert_eq!((*job, title.as_str()), (b, "舊工作"));
    assert!(raw.contains("存的狀態讀不回來"), "{raw}");
    let shown = r.show(up);
    let want = format!("  工作 {b} 讀不出來，這次跳過：{raw}");
    assert!(shown.contains(&want), "{shown}");
    // 核准：不換它；你自己核准的，不另寫通知。
    r.approve(up);
    r.drive(&ai, Crash::armed(None), &|r| finished(r, up));
    let now_fp: String = r
        .conn()
        .query_row("SELECT fingerprint FROM jobs WHERE id = ?1", [b], |x| {
            x.get(0)
        })
        .unwrap();
    assert_eq!(now_fp, b_fp, "讀不出來的那件不換");
    assert!(r.show(up).contains(&want), "走完了報告還列著");
    assert!(notices(&r).is_empty());
}

#[test]
fn an_upgrade_with_only_unreadable_jobs_does_not_stop_and_says_which_were_skipped() {
    let r = rig("skip-only");
    let ai = r.ai();
    r.publish(&d(1), false);
    let [b] = old_jobs(&r, &ai, 1, &[0])[..] else {
        unreachable!()
    };
    spoil(&r, b);
    r.publish_snap(upgrade_snapshot(None), false);
    let (up, _) = opened(&r.publish(&d(3), false));
    // 沒東西可判：不叫 AI、不停下。
    r.drive(&ai, Crash::armed(None), &|r| finished(r, up));
    assert!(ai.borrow().judged.is_empty());
    let n = notices(&r);
    assert_eq!(n.len(), 1, "{n:?}");
    assert!(n[0].title.ends_with("1 件讀不出來、跳過"), "{}", n[0].title);
    assert!(
        n[0].body
            .contains(&format!("- #{b} 舊工作：存的狀態讀不回來（原文：")),
        "{}",
        n[0].body
    );
    assert!(
        !n[0].body.contains("foreman upgrade show"),
        "沒有換過去的，不教怎麼換回"
    );
}

#[test]
fn keeping_one_on_the_old_version_before_approving_is_never_switched() {
    let r = rig("keep");
    r.publish_snap(upgrade_snapshot(None), false);
    r.publish(&d(1), false);
    let a = walk_to(&r, &d(1), 0);
    let b = walk_to(&r, &d(1), 3);
    let c = walk_to(&r, &d(1), 3);
    let e = walk_to(&r, &d(1), 1);
    let g = walk_to(&r, &d(1), 0);
    let (up, _) = opened(&r.publish(&d(3), false));
    judged_now(
        &r,
        up,
        &[
            v(a, "move_on", None),
            v(b, "move_back", Some("mockup")),
            v(c, "keep_old", None),
            unsure(e, back_or_keep()),
            v(g, "move_on", None),
        ],
        true,
    );
    let seen = r.row(up).version;
    let keep = |job: JobId, seen: i64| {
        r.h.keep_upgrade(KeepAct {
            upgrade: up,
            job,
            seen,
            by: By::Web,
        })
    };
    // 不收的：說得出原因，資料檔整份不變。
    let before = dump(&r);
    for (job, want) in [
        (c, "無需保留"),
        (e, "請選擇處理方式"),
        (9999, "沒有列出這件"),
    ] {
        let why = refused_why(keep(job, seen));
        assert!(why.contains(want), "留 {job}：{why}");
        assert_eq!(dump(&r), before);
    }
    assert!(matches!(keep(a, seen + 1), Err(StoreError::Stale { .. })));
    assert_eq!(dump(&r), before);
    // 留：不加修改次數、那件不動；再留一次不收。
    let got = keep(b, seen).unwrap();
    assert_eq!(got.version, seen);
    assert!(r.items(up)[&b].kept_by_you);
    assert!(refused_why(keep(b, seen)).contains("此工作已保留舊版"));
    keep(g, seen).unwrap();
    let shown = r.show(up);
    assert!(shown.contains("；你留在舊版，核准時不換"), "{shown}");
    // 留下的在 AI 重判後還留著（那是你的決定）：b 重判仍要換也不換；g 重判成拿不準也不算沒選。
    let Status::WaitingYou { run, .. } = status(&r.db, up) else {
        unreachable!()
    };
    send(
        &r.h,
        up,
        Event::Reject {
            run,
            note: "再想想".to_string(),
        },
        Actor::Program,
    )
    .unwrap();
    pass_ai(&r, up);
    check_now(
        &r,
        up,
        &[
            v(a, "move_on", None),
            v(b, "move_on", None),
            v(c, "keep_old", None),
            unsure(e, back_or_keep()),
            unsure(g, back_or_keep()),
        ],
        true,
    );
    assert!(r.items(up)[&b].kept_by_you && r.items(up)[&g].kept_by_you);
    let undecided = |r: &Rig| Reader::open(&r.db).unwrap().undecided(up).unwrap();
    assert_eq!(undecided(&r), 1, "只算 e：g 你留下了");
    pick(&r, up, e, "b", r.row(up).version).unwrap();
    assert_eq!(undecided(&r), 0);
    assert!(refused_why(pick(&r, up, g, "a", r.row(up).version)).contains("此工作已保留舊版"));
    apply_now(&r, up);
    let items = r.items(up);
    for j in [b, g] {
        assert_eq!(items[&j].outcome, "kept", "工作 {j}");
        assert_eq!(items[&j].problem.as_deref(), Some("你在核准前留在舊版"));
        assert!(!items[&j].again);
        assert_eq!(r.switched_by(j), Vec::<String>::new(), "工作 {j} 不換");
    }
    assert_eq!(r.switched_by(a), ["program"]);
    // 核准後指令那行寫你留的，並印換過去的指令（網頁沒有〔取消退回〕）。
    let shown = r.show(up);
    let line = shown
        .lines()
        .find(|l| l.contains(&format!("工作 {b}「")))
        .unwrap();
    assert!(
        line.contains("：你在核准前留在舊版（AI 原本判 換到新版接著走"),
        "{shown}"
    );
    assert!(
        shown.contains(&format!("foreman job switch {b} --seen")),
        "{shown}"
    );
}

#[test]
fn the_notice_lists_each_job_by_its_shown_cell_names() {
    let r = rig("notice-words");
    r.publish_snap(upgrade_snapshot(None), false);
    r.publish(&d(1), false);
    let a = walk_to(&r, &d(1), 0);
    let b = walk_to(&r, &d(1), 3);
    let c = walk_to(&r, &d(1), 3);
    let (up, _) = opened(&r.publish(&d(3), false));
    // 沒停下給你看（`stop` 是 false）：換完寫一則。
    judged_now(
        &r,
        up,
        &[
            v(a, "move_on", None),
            v(b, "move_back", Some("mockup")),
            v(c, "keep_old", None),
        ],
        false,
    );
    apply_now(&r, up);
    let n = notices(&r);
    assert_eq!(n.len(), 1);
    let body = &n[0].body;
    for want in [
        "步驟表「四格」（d）換到第 2 版".to_string(),
        "換到新版的 2 件".to_string(),
        format!("- #{a} 舊工作：舊版「先看一下」→ 新版「先看一下」。工作 {a} 的理由。"),
        format!("- #{b} 舊工作：舊版「最後確認」→ 新版「看示意圖」。工作 {b} 的理由。"),
        "照舊版做完的 1 件".to_string(),
        format!("- #{c} 舊工作：停在「最後確認」。工作 {c} 的理由。"),
        format!("foreman upgrade show {up}"),
    ] {
        assert!(body.contains(&want), "沒有「{want}」：\n{body}");
    }
    assert_eq!(
        n[0].title,
        "步驟表「四格」第 2 版換好了：2 件換過去、1 件照舊版"
    );
}

/// 換過去就停在收尾、又沒有剩下的事：當場做完，通知寫「走完了」，不寫「不在任何一格」。
#[test]
fn the_notice_says_a_job_finished_on_the_switch() {
    let step = |id: &str, rest: &str| format!("[[step]]\nid = \"{id}\"\n{rest}\n");
    let head = "format = 7\nname = \"w\"\ntitle = \"收尾表\"\n";
    let handoff = step(
        "handoff",
        "kind = \"ai\"\nprompt = \"p/a.md\"\ngives = [\"leftovers\"]",
    );
    let look = step("look", "kind = \"gate\"\ntitle = \"先看\"");
    let wrap = step(
        "wrap-up",
        "kind = \"gate\"\ntitle = \"收尾\"\nask = \"wrap_up\"",
    );
    let old = format!("{head}{handoff}{look}{wrap}");
    let r = rig("notice-finished");
    r.publish_snap(upgrade_snapshot(None), false);
    r.publish(&old, false);
    let j = walk_to(&r, &old, 1);
    // 這裡的假 AI 不交清單，補一筆「交過空的」。
    r.conn()
        .execute(
            "INSERT INTO leftover_lists (job_id, run, at) VALUES (?1, 1, 1)",
            [j],
        )
        .unwrap();
    let (up, _) = opened(&r.publish(&format!("{head}{handoff}{wrap}"), false));
    judged_now(&r, up, &[v(j, "move_back", Some("wrap-up"))], false);
    apply_now(&r, up);
    assert_eq!(status(&r.db, j), Status::Done);
    let body = &notices(&r)[0].body;
    assert!(body.contains("→ 新版「走完了」"), "{body}");
}

#[test]
fn killing_while_writing_an_upgrade_that_did_not_stop_still_leaves_exactly_one_notice() {
    for point in [Point::BeforeUpgrade, Point::AfterUpgrade] {
        // list、check、apply 三筆改版寫入，各砍一次。
        for k in 1..=3 {
            let r = rig(&format!("notice-crash-{point:?}-{k}"));
            let ai = r.ai();
            r.publish_snap(upgrade_snapshot(None), false);
            r.publish(&d(1), false);
            let j = r.open(&d(1));
            let (up, _) = opened(&r.publish(&d(3), false));
            ai.borrow_mut()
                .answers
                .push_back(answer(vec![one(j, "move_on", None)]));
            let restarts = run_through(&r, &ai, up, Crash::armed(Some((point, k))));
            assert_eq!(restarts, 1, "{point:?} 第 {k} 次");
            assert_eq!(notices(&r).len(), 1, "{point:?} 第 {k} 次");
        }
    }
}

/// 編輯器裡的 AI 代選。
fn pick_for_you(r: &Rig, up: JobId, job: JobId, key: &str) -> Result<Applied, StoreError> {
    r.h.pick_upgrade(PickAct {
        upgrade: up,
        job,
        choice: key.to_string(),
        seen: r.row(up).version,
        by: By::Cli,
        editor: true,
    })
}

/// 在關卡上按一次；`editor` 是編輯器裡的 AI 按的，`note` 有給就是退回。
fn press(r: &Rig, job: JobId, editor: bool, note: Option<&str>) -> Result<Applied, StoreError> {
    let Status::WaitingYou { run, .. } = status(&r.db, job) else {
        panic!("工作 {job} 沒停著：{:?}", status(&r.db, job));
    };
    let event = match note {
        None => Event::Approve { run },
        Some(n) => Event::Reject {
            run,
            note: n.to_string(),
        },
    };
    let seen = r.row(job).version;
    r.h.apply(Act {
        editor,
        ..Act::new(job, event, Actor::Cli { seen })
    })
}

/// 回「不收：…」的原因，而且資料檔一個字都沒變。
fn not_allowed(r: &Rig, act: impl Fn() -> Result<Applied, StoreError>) -> String {
    let before = dump(r);
    let got = act();
    assert_eq!(dump(r), before, "不收就什麼都不寫");
    match got {
        Err(StoreError::Inbox(why)) if why.starts_with("不收：") => why,
        other => panic!("該不收：{other:?}"),
    }
}

/// 這件歷史裡跟編輯器裡的 AI 有關的。
fn editor_notes(r: &Rig, job: JobId) -> Vec<Note> {
    let reader = Reader::open(&r.db).unwrap();
    (reader.history(job).unwrap().into_iter())
        .map(|h| h.note)
        .filter(|n| matches!(n, Note::ByEditor { .. } | Note::EditorPicked { .. }))
        .collect()
}

/// 兩件停在 look 的舊工作都判拿不準（x 接著走、b 照舊版做完），改版停在先看那關。
fn two_unsure(name: &str) -> (Rig, JobId, JobId, JobId) {
    let r = rig(name);
    r.publish_snap(upgrade_snapshot(None), false);
    r.publish(&d(1), false);
    let (a, b) = (walk_to(&r, &d(1), 0), walk_to(&r, &d(1), 0));
    let (up, _) = opened(&r.publish(&d(3), false));
    judged_now(
        &r,
        up,
        &[unsure(a, on_or_keep()), unsure(b, on_or_keep())],
        true,
    );
    (r, up, a, b)
}

fn on_or_keep() -> serde_json::Value {
    serde_json::json!([
        {"key": "x", "verdict": "move_on", "text": "接著走"},
        {"key": "b", "verdict": "keep_old", "text": "照舊版做完"}
    ])
}

#[test]
fn the_editor_ai_picks_and_approves_for_you_and_you_are_told_after() {
    let (r, up, a, b) = two_unsure("editor");
    // 代核別的工作（停在普通關卡）：不收。
    let why = not_allowed(&r, || press(&r, a, true, None));
    assert!(
        why.contains("只在改版工作停在「先看 AI 怎麼判」那關時"),
        "{why}"
    );
    // 還有沒選的：不收，說還有幾件。
    pick_for_you(&r, up, a, "x").unwrap();
    let why = not_allowed(&r, || press(&r, up, true, None));
    assert!(why.contains("還有 1 件拿不準的沒選"), "{why}");
    pick_for_you(&r, up, b, "b").unwrap();
    assert!(
        r.show(up).contains("編輯器裡的 AI 選了 x）接著走"),
        "{}",
        r.show(up)
    );
    press(&r, up, true, None).unwrap();
    let pick = |job, choice: &str, text: &str| EditorPick {
        job,
        choice: choice.to_string(),
        text: text.to_string(),
    };
    let picks = vec![pick(a, "x", "接著走"), pick(b, "b", "照舊版做完")];
    assert_eq!(
        editor_notes(&r, up),
        [
            Note::ByEditor { step: 4 },
            Note::EditorPicked { step: 4, picks }
        ]
    );
    apply_now(&r, up);
    assert_eq!((version_now(&r, a), version_now(&r, b)), (2, 1));
    let why: String = r
        .conn()
        .query_row("SELECT why FROM job_switches WHERE job_id = ?1", [a], |x| {
            x.get(0)
        })
        .unwrap();
    assert!(
        why.contains("AI 拿不準，編輯器裡的 AI 替你選了「接著走」"),
        "換版原因：{why}"
    );
    let n = notices(&r);
    assert_eq!(n.len(), 1, "{n:?}");
    for want in [
        "這次停下過，由編輯器裡的 AI 替你看過才換",
        "AI 拿不準，編輯器裡的 AI 替你選了「接著走」",
        "AI 拿不準，編輯器裡的 AI 替你選了「照舊版做完」",
        "不同意留在舊版、那件也還沒做完的",
    ] {
        assert!(
            n[0].body.contains(want),
            "通知沒有「{want}」：{}",
            n[0].body
        );
    }
    let shown = r.show(up);
    assert!(
        shown.contains(&format!("foreman job switch {b} --seen")),
        "{shown}"
    );
}

#[test]
fn the_editor_ai_cannot_touch_what_you_picked_yourself() {
    let (r, up, a, b) = two_unsure("editor-yours");
    pick(&r, up, a, "x", r.row(up).version).unwrap();
    let before = dump(&r);
    let why = refused_why(pick_for_you(&r, up, a, "b"));
    assert!(why.contains("使用者自己選過"), "{why}");
    assert_eq!(dump(&r), before);
    let why = not_allowed(&r, || press(&r, up, true, Some("重判")));
    assert!(why.contains(&format!("工作 {a} ")), "{why}");
    // 代選過的使用者改選，就變成使用者選的，編輯器裡的 AI 之後也不能改。
    pick_for_you(&r, up, b, "b").unwrap();
    assert!(r.items(up)[&b].picked_by_editor);
    pick(&r, up, b, "x", r.row(up).version).unwrap();
    assert!(!r.items(up)[&b].picked_by_editor);
    assert!(refused_why(pick_for_you(&r, up, b, "b")).contains("使用者自己選過"));
    // 報告的退回那行說只有你自己退得了。
    let shown = r.show(up);
    assert!(shown.contains("（你自己才退得了：有你選過的）"), "{shown}");
}

/// 編輯器裡的 AI 代選、使用者自己核准：歷史查得到代選了什麼，不寫成代按；使用者剛看過，不另寫通知。
#[test]
fn approving_yourself_what_the_editor_ai_picked_keeps_who_picked() {
    let (r, up, a, b) = two_unsure("editor-you");
    pick(&r, up, a, "x", r.row(up).version).unwrap();
    pick_for_you(&r, up, b, "b").unwrap();
    press(&r, up, false, None).unwrap();
    assert!(
        matches!(&editor_notes(&r, up)[..],
            [Note::EditorPicked { picks, .. }] if picks.len() == 1 && picks[0].job == b),
        "{:?}",
        editor_notes(&r, up)
    );
    apply_now(&r, up);
    assert!(notices(&r).is_empty());
}

#[test]
fn an_upgrade_parked_by_the_old_first_three_rule_can_be_approved_by_the_editor_ai() {
    let r = rig("editor-old");
    r.publish_snap(upgrade_snapshot(None), false);
    r.publish(&d(1), false);
    let j = walk_to(&r, &d(1), 0);
    let (up, _) = opened(&r.publish(&d(3), false));
    // 舊程式留下的樣子：每件都判得出來，`stop` 卻是真的、`preview` 是 1。
    judged_now(&r, up, &[v(j, "move_on", None)], true);
    r.conn()
        .execute("UPDATE upgrades SET preview = 1", [])
        .unwrap();
    press(&r, up, true, None).unwrap();
    apply_now(&r, up);
    let n = notices(&r);
    assert_eq!(n.len(), 1);
    assert!(
        n[0].body.contains("由編輯器裡的 AI 替你看過才換"),
        "{}",
        n[0].body
    );
    assert!(!n[0].body.contains("拿不準"), "{}", n[0].body);
}

/// 編輯器裡的 AI 退回叫 AI 重判：之前代選的清掉；重判全判得出來就直接換，通知照樣說停下過、它看過。
#[test]
fn an_upgrade_the_editor_ai_sent_back_and_then_judged_clean_says_it_looked() {
    let (r, up, a, b) = two_unsure("editor-back");
    pick_for_you(&r, up, a, "b").unwrap();
    press(&r, up, true, Some("再想想")).unwrap();
    assert_eq!(editor_notes(&r, up), [Note::ByEditor { step: 4 }]);
    pass_ai(&r, up);
    check_now(
        &r,
        up,
        &[v(a, "move_on", None), v(b, "keep_old", None)],
        false,
    );
    let items = r.items(up);
    assert_eq!(items[&a].picked, None);
    assert!(!items[&a].picked_by_editor, "重判後不再算代選");
    assert!(!at_look(&r, up), "全判得出來就不停");
    apply_now(&r, up);
    assert_eq!((version_now(&r, a), version_now(&r, b)), (2, 1));
    let n = notices(&r);
    assert_eq!(n.len(), 1, "{n:?}");
    assert!(
        n[0].body
            .contains("這次停下過，由編輯器裡的 AI 替你看過才換"),
        "{}",
        n[0].body
    );
    assert!(!n[0].body.contains("替你選了"), "{}", n[0].body);
}

/// 使用者自己退回、AI 重判後全判得出來：通知說停下過、是你退回的，不說「沒停下」，也不說編輯器裡的 AI 看過。
#[test]
fn an_upgrade_you_sent_back_and_then_judged_clean_does_not_say_it_never_stopped() {
    let (r, up, a, b) = two_unsure("you-back");
    press(&r, up, false, Some("再想想")).unwrap();
    pass_ai(&r, up);
    let clean = [v(a, "move_on", None), v(b, "keep_old", None)];
    check_now(&r, up, &clean, false);
    apply_now(&r, up);
    let n = notices(&r);
    assert_eq!(n.len(), 1, "{n:?}");
    let (gist, body) = (n[0].gist.as_deref().unwrap(), &n[0].body);
    assert!(gist.contains("你退回後 AI 重判、直接換了"), "{gist}");
    assert!(body.contains("這次停下過，你退回後 AI 重判"), "{body}");
    for wrong in ["沒停下", "編輯器裡的 AI", "沒有 AI 拿不準的"] {
        assert!(
            !gist.contains(wrong) && !body.contains(wrong),
            "{gist}\n{body}"
        );
    }
}

/// 沒做完的程式格子送回去修也記一筆退回：那不是停在先看那關，通知照舊說沒停下。
#[test]
fn a_program_step_you_sent_back_is_not_taken_as_a_stop_at_look() {
    let (r, up, a, b) = two_unsure("sent-back");
    press(&r, up, false, Some("再想想")).unwrap();
    // 把那筆退回改成別格的（check 那格，第 3 格）：跟 `send_back` 記的一樣。
    let sql = "UPDATE history SET note = replace(note, '\"step\":4', '\"step\":3') \
               WHERE job_id = ?1 AND note LIKE '%\"rejected\"%'";
    assert_eq!(r.conn().execute(sql, [up]).unwrap(), 1);
    pass_ai(&r, up);
    let clean = [v(a, "move_on", None), v(b, "keep_old", None)];
    check_now(&r, up, &clean, false);
    apply_now(&r, up);
    let n = notices(&r);
    let gist = n[0].gist.as_deref().unwrap();
    assert!(gist.contains("沒停下等你"), "{gist}");
}

/// 退回之後，這件改版工作自己換到「先看」那關位置不同的表：歷史裡的格子照當時那版表認，照樣說是你退回的。
#[test]
fn sending_back_is_still_known_after_the_upgrade_job_switched_tables() {
    let (r, up, a, b) = two_unsure("back-switched");
    press(&r, up, false, Some("再想想")).unwrap();
    pass_ai(&r, up);
    let ways = [unsure(a, on_or_keep()), unsure(b, on_or_keep())];
    check_now(&r, up, &ways, true);
    let dir = repo().join("tables");
    let real = std::fs::read_to_string(dir.join("upgrade.toml")).unwrap();
    let look = "[[step]]\nid = \"look\"";
    let more = "[[step]]\nid = \"more\"\nkind = \"gate\"\ntitle = \"多一關\"\n\
                when = [{ fact = \"stop\", op = \"eq\", value = true }]\n\n";
    let text = real.replace(look, &format!("{more}{look}"));
    assert_ne!(text, real);
    let read = |path: &str| std::fs::read_to_string(dir.join(path)).map_err(|_| FileError::Missing);
    r.publish_snap(freeze(&text, &read).unwrap().0, false);
    r.h.switch_table(SwitchAct {
        job: up,
        to: 2,
        how: SwitchHow::MoveBack {
            to: "judge".to_string(),
        },
        why: words("換到新的改版表"),
        seen: r.row(up).version,
        by: By::Cli,
    })
    .unwrap();
    pass_ai(&r, up);
    let clean = [v(a, "move_on", None), v(b, "keep_old", None)];
    check_now(&r, up, &clean, false);
    apply_now(&r, up);
    let n = notices(&r);
    let gist = n[0].gist.as_deref().unwrap();
    assert!(gist.contains("你退回後 AI 重判"), "{gist}");
}

/// 沒停過就換完、還有在跑的：報告最後一行說補判是哪一件、要看到它走完；補判走完就不印了。
#[test]
fn the_report_ends_with_the_follow_up_until_it_is_done() {
    let r = rig("again-line");
    let ai = r.ai();
    r.publish(&d(1), false);
    let [a, busy] = old_jobs(&r, &ai, 1, &[0, 2])[..] else {
        unreachable!()
    };
    r.publish_snap(upgrade_snapshot(None), false);
    let (up, _) = opened(&r.publish(&d(3), false));
    (ai.borrow_mut().answers).push_back(answer(vec![one(a, "move_on", None)]));
    r.drive(&ai, Crash::armed(None), &|r| finished(r, up));
    let up2 = follow_up(&r, up);
    let last = |r: &Rig| r.show(up).lines().last().unwrap().to_string();
    let line = format!("補判是改版工作 {up2}，也要看到它走完");
    assert_eq!(last(&r), line);
    ai.borrow_mut().hold.remove(&busy);
    (ai.borrow_mut().answers).push_back(answer(vec![one(busy, "move_on", None)]));
    r.drive(&ai, Crash::armed(None), &|r| finished(r, up2));
    assert!(!r.show(up).contains(&line), "{}", r.show(up));
}

/// 改版換過去之後才標「計畫要使用者本人看」的，換回舊版時風險不跟著變回低：變回低會整關跳過，標了卻沒停。
/// 拿掉 `undo_upgrade` 的 `keep_high` 會紅。
#[test]
fn undoing_an_upgrade_keeps_a_marked_plan_stopping() {
    let table = |title: &str| {
        format!(
            r#"title = "要不要看計畫"
name = "risky"
format = 4

[facts.risk]
type = "string"
given = true

[[step]]
id = "look"
kind = "gate"
title = "{title}"

[[step]]
id = "draft"
kind = "ai"
prompt = "p/a.md"
gives = ["plan"]

[[step]]
id = "ok"
kind = "gate"
title = "核准計畫"
ask = "approve_plan"
reject_to = "draft"
when = [{{ fact = "risk", op = "ne", value = "low" }}]

[[step]]
id = "final"
kind = "gate"
title = "最後確認"
"#
        )
    };
    let r = rig("undo-marked");
    r.publish_snap(upgrade_snapshot(None), false);
    r.publish(&table("先看"), false);
    let open = |marked: bool| {
        let id =
            r.h.open_job(NewJob {
                snapshot: snapshot_of(&table("先看"), "做一件事"),
                given: BTreeMap::from([("risk".to_string(), Value::Str("low".to_string()))]),
                opening: Opening::StartNow,
                brief: Brief {
                    risk_why: Words::new("改字而已"),
                    ..Brief::default()
                },
                ..store_common::new_job("舊工作")
            })
            .unwrap();
        (id, marked)
    };
    let jobs = [open(true), open(false)];
    let (up, _) = opened(&r.publish(&table("先看（改）"), false));
    judged_now(&r, up, &jobs.map(|(j, _)| v(j, "move_on", None)), false);
    apply_now(&r, up);
    for (job, marked) in jobs {
        if marked {
            r.h.look(LookAct {
                job,
                on: true,
                why: Some(words("會刪資料")),
                actor: Actor::Cli {
                    seen: r.row(job).version,
                },
                editor: false,
            })
            .unwrap();
        }
        undo(&r, up, job).unwrap();
        r.approve(job);
        pass_ai(&r, job);
        // 標了的停在核准計畫；沒標的照低風險跳過。
        let want = if marked { 2 } else { 3 };
        assert_eq!(step_of(&status(&r.db, job)), Some(want), "標了：{marked}");
        // 換回的狀態是標之前存的：風險補回高，`job show` 不把標低的理由當成現在的（拿掉 `keep_high` 會紅）。
        let risk = &r.row(job).job.facts["risk"];
        let want = if marked { "high" } else { "low" };
        assert_eq!(risk, &Value::Str(want.to_string()), "標了：{marked}");
        let out = Command::new(env!("CARGO_BIN_EXE_foreman"))
            .args(["job", "show", &job.to_string(), "--db"])
            .arg(&r.db)
            .output()
            .unwrap();
        let shown = String::from_utf8(out.stdout).unwrap();
        let line = shown.lines().find(|l| l.contains("風險"));
        let line = line.unwrap_or_else(|| panic!("沒寫風險：{shown}"));
        assert_eq!(line.contains("改字而已"), !marked, "{line}");
    }
}
