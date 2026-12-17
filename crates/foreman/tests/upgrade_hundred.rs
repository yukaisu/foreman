//! 總驗收：步驟表 `flow` 發布第 2 版時，100 件停在不同地方的舊工作由一件改版工作（加它開的一件補判）
//! 逐件判斷、換，全部走到做完；每件最後的版本、按過的關卡、被換的次數都等於下面事先寫好的答案表。
//!
//! 邊界：真的在暫存資料夾開資料檔、起寫入的執行緒、起真的巡查（同一個行程；程式格子由巡查自己做，
//! 對外動作寫暫存的流水帳）；改版用的表用 repo 裡真的那份。AI 是假的：一般工作的 AI 格子下一輪直接交過
//! （`hold` 裡的先不交，一直「AI 正在跑」）；改版工作的 judge 照答案表寫答案檔。關卡由測試按。
//!
//! 第 1 版（格式 1）：list（程式，交子工作清單）→ look（關卡）→ draft（AI）→ check（關卡）→ ext（假對外動作，
//! 只能做一次）→ kids（開子工作）→ end。
//! 第 2 版（格式 2，多宣告一個事實 `size`，由 prep 交）：look 前面插 prep（程式）、check 改標題、最後加 final（關卡）。
//!
//! 100 件停在 look、check、等子工作、draft 被停掉（移出本週）、draft 正在跑；判法：
//! - 四種判斷各至少 5 件：照新版接著走（含停在 check 的「改動橫跨它停的位置前後」）、退回 prep 補做
//!   （含停在 check 的「走過了但要回頭補」）、照舊做完、拿不準（選退回、選照舊、沒選）。
//! - AI 第一次故意交做不到的判斷（退到後面的格子、等子工作時退回、新版沒有的格子）：check 整批退回、原因寫到那件，
//!   第二次改好；兩次都做不到的改成拿不準。
//! - 你在看 AI 怎麼判時按過 look 的 3 件（判斷後動過）、列出時 draft 正在跑的 5 件：原本那件換完時開一件補判，
//!   等它們停下再判一輪、照判斷換；補判換過去的其中 1 件用 `upgrade undo` 換回，照舊版走完。
//!
//! 查：每件最後的版本、按過的關卡（照順序）、被換幾次、在原本那件與補判裡的結果都等於答案表；
//! 全部（含子工作）做完；流水帳裡每件的 ext 剛好一行；補判剛好一件、它不再開補判。印一行摘要與跑了多久。
//!
//! 保護不到：每條換法規則（`foreman-core/tests/switch_rules.rs`）；改版每一格的細節、報告字句、被砍重開
//! （`job_upgrade.rs`）；手動換版（`switch_forty.rs`、`job_switch.rs`）。
#![allow(clippy::unwrap_used, clippy::expect_used)]

mod engine_common;
mod store_common;

use engine_common::{at, log_keys, log_path, status, tables_dir};
use foreman::engine::outside::AppendLog;
use foreman::engine::{Dispatch, Engine, Hand};
use foreman::store::read::Reader;
use foreman::store::writer::{Handle, Writer};
use foreman::store::{
    Actor, By, ItemRow, JobId, Millis, Move, NewJob, Opening, PickAct, Publish, Read, Shelf,
    StoreError, UndoAct, UpgradeOpening, Words,
};
use foreman_core::decide::{Event, Status};
use foreman_core::snapshot::{Snapshot, freeze};
use foreman_core::table::FileError;
use std::cell::RefCell;
use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::time::Instant;
use store_common::{bring_in_and_start, clock, move_to, send, temp_dir};

const P: Actor = Actor::Program;

const LIST: &str = r#"
[[step]]
id = "list"
kind = "program"
action = "fake-facts"
script = "kids.json"
"#;

const PREP: &str = r#"
[[step]]
id = "prep"
kind = "program"
action = "fake-facts"
script = "prep.json"
sets = ["size"]
"#;

const LOOK: &str = r#"
[[step]]
id = "look"
kind = "gate"
title = "先看一下"
"#;

const DRAFT: &str = r#"
[[step]]
id = "draft"
kind = "ai"
prompt = "p/a.md"
"#;

const EXT_KIDS_END: &str = r#"
[[step]]
id = "ext"
kind = "program"
action = "fake-external"

[[step]]
id = "kids"
kind = "children"
from = "list"

[[step]]
id = "end"
kind = "program"
action = "fake-facts"
"#;

const FINAL: &str = r#"
[[step]]
id = "final"
kind = "gate"
title = "最後確認"
"#;

fn check(title: &str) -> String {
    format!("\n[[step]]\nid = \"check\"\nkind = \"gate\"\ntitle = \"{title}\"\n")
}

fn v1() -> String {
    let head = "title = \"流程\"\nname = \"flow\"\nformat = 1\n";
    [head, LIST, LOOK, DRAFT, &check("多看一次"), EXT_KIDS_END].concat()
}

fn v2() -> String {
    let head = "title = \"流程\"\nname = \"flow\"\nformat = 2\n\n[facts.size]\ntype = \"int\"\nset_by = \"prep\"\n";
    [
        head,
        LIST,
        PREP,
        LOOK,
        DRAFT,
        &check("多看一次，這次看畫面"),
        EXT_KIDS_END,
        FINAL,
    ]
    .concat()
}

fn snap(table: &str) -> Snapshot {
    let read = |path: &str| match path {
        "p/a.md" => Ok("做一件事".to_string()),
        "kids.json" => Ok(r#"{"children":[{"table":"kid","title":"子","facts":{}}]}"#.to_string()),
        "prep.json" => Ok(r#"{"facts":{"size":3}}"#.to_string()),
        _ => Err(FileError::Missing),
    };
    freeze(table, &read).unwrap().0
}

/// 凍結 repo 裡真的改版用的表。
fn upgrade_snapshot() -> Snapshot {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tables");
    let text = std::fs::read_to_string(dir.join("upgrade.toml")).unwrap();
    let read = |path: &str| std::fs::read_to_string(dir.join(path)).map_err(|_| FileError::Missing);
    freeze(&text, &read).unwrap().0
}

fn words(s: &str) -> Words {
    Words::new(s).unwrap()
}

/// 發布第 2 版那一刻停在哪。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Spot {
    /// 停在 look 等你。
    Look,
    /// 停在 check 等你。
    Check,
    /// 走過 ext，等子工作。
    Kids,
    /// draft 做到一半被移出本週停掉。
    Halted,
    /// draft 的 AI 正在跑（原本那件列出時跳過）。
    Running,
}

/// 怎麼判、你怎麼處理。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum How {
    /// 照新版接著走。
    On,
    /// 退回 prep 補做。
    Back,
    /// 照舊做完。
    Keep,
    /// 第一次退到做不到的地方（look 退 check、等子工作時退 prep），第二次照新版接著走。
    BadThenOn,
    /// 第一次退到後面的 ext，第二次退回 prep。
    BadThenBack,
    /// 兩次都退到新版沒有的格子：程式改成拿不準，沒選。
    BadTwice,
    /// 拿不準，你選 a（退回 prep）。
    UnsureA,
    /// 拿不準，你選 b（照舊做完）。
    UnsureB,
    /// 拿不準，沒選。
    UnsureNone,
    /// AI 判接著走，你在看的時候按過它的 look（判斷後動過）；補判照它停在 check 判退回 prep。
    Moved,
    /// 列出時在跑；補判判退回 prep。
    AgainBack,
    /// 列出時在跑；補判判接著走。
    AgainOn,
    /// 列出時在跑；補判判接著走，換過去之後你用 `upgrade undo` 換回。
    AgainUndo,
}

/// 一組答案：（停在哪, 判法, 件數, 最後第幾版, 按過的關卡照順序, 被換幾次（換回也算一次）,
/// 在原本那件的結果, 在補判的結果（沒進補判是空的））。
type Want = (
    Spot,
    How,
    usize,
    i64,
    &'static str,
    usize,
    &'static str,
    &'static str,
);

#[rustfmt::skip]
const ANSWERS: &[Want] = &[
    (Spot::Look,    How::On,          8, 2, "look check final",      1, "applied", ""),
    (Spot::Look,    How::Keep,        5, 1, "look check",            0, "kept",    ""),
    (Spot::Look,    How::BadThenOn,   4, 2, "look check final",      1, "applied", ""),
    (Spot::Look,    How::BadTwice,    2, 1, "look check",            0, "unsure",  ""),
    (Spot::Look,    How::UnsureA,     3, 2, "look check final",      1, "applied", ""),
    (Spot::Look,    How::UnsureB,     3, 1, "look check",            0, "kept",    ""),
    (Spot::Look,    How::UnsureNone,  2, 1, "look check",            0, "unsure",  ""),
    (Spot::Look,    How::Moved,       3, 2, "look look check final", 1, "moved",   "applied"),
    (Spot::Check,   How::On,         10, 2, "look check final",      1, "applied", ""),
    (Spot::Check,   How::Back,        8, 2, "look look check final", 1, "applied", ""),
    (Spot::Check,   How::Keep,        9, 1, "look check",            0, "kept",    ""),
    (Spot::Check,   How::BadThenBack, 3, 2, "look look check final", 1, "applied", ""),
    (Spot::Check,   How::UnsureA,     2, 2, "look look check final", 1, "applied", ""),
    (Spot::Check,   How::UnsureB,     3, 1, "look check",            0, "kept",    ""),
    (Spot::Kids,    How::On,          6, 2, "look check final",      1, "applied", ""),
    (Spot::Kids,    How::Keep,        5, 1, "look check",            0, "kept",    ""),
    (Spot::Kids,    How::BadThenOn,   4, 2, "look check final",      1, "applied", ""),
    (Spot::Halted,  How::On,          5, 2, "look check final",      1, "applied", ""),
    (Spot::Halted,  How::Back,        5, 2, "look look check final", 1, "applied", ""),
    (Spot::Halted,  How::Keep,        5, 1, "look check",            0, "kept",    ""),
    (Spot::Running, How::AgainBack,   2, 2, "look look check final", 1, "running", "applied"),
    (Spot::Running, How::AgainOn,     2, 2, "look check final",      1, "running", "applied"),
    (Spot::Running, How::AgainUndo,   1, 1, "look check",            2, "running", "applied"),
];

/// 拿不準時列的兩個做法。
fn back_or_keep() -> serde_json::Value {
    serde_json::json!([
        {"key": "a", "verdict": "move_back", "back_to": "prep", "text": "退回去補做 prep"},
        {"key": "b", "verdict": "keep_old", "text": "照舊版做完"}
    ])
}

/// 一件在第 `round` 次判（0、1 是原本那件的兩次，2 是補判）時 AI 交的那一筆；不給 AI 判的是 `None`。
fn verdict(job: JobId, spot: Spot, how: How, round: usize) -> Option<serde_json::Value> {
    let again = round == 2;
    let mut v = serde_json::json!({"job": job, "reason": format!("工作 {job} 的理由")});
    let (verdict, back_to) = match (how, again) {
        (How::Moved | How::AgainBack, true) => ("move_back", Some("prep")),
        (How::AgainOn | How::AgainUndo, true) => ("move_on", None),
        (_, true) | (How::AgainBack | How::AgainOn | How::AgainUndo, false) => return None,
        (How::On | How::Moved, false) => ("move_on", None),
        (How::Back, false) => ("move_back", Some("prep")),
        (How::Keep, false) => ("keep_old", None),
        (How::BadThenOn, false) if round == 1 => ("move_on", None),
        // 等子工作時退 prep（這一批子工作還沒結束，不能退回）；停在 look 的退到後面的 check。
        (How::BadThenOn, false) if spot == Spot::Kids => ("move_back", Some("prep")),
        (How::BadThenOn, false) => ("move_back", Some("check")),
        (How::BadThenBack, false) if round == 1 => ("move_back", Some("prep")),
        (How::BadThenBack, false) => ("move_back", Some("ext")),
        (How::BadTwice, false) => ("move_back", Some("nope")),
        (How::UnsureA | How::UnsureB | How::UnsureNone, false) => {
            v["verdict"] = serde_json::json!("unsure");
            v["choices"] = back_or_keep();
            return Some(v);
        }
    };
    v["verdict"] = serde_json::json!(verdict);
    if let Some(b) = back_to {
        v["back_to"] = serde_json::json!(b);
    }
    Some(v)
}

/// 假 AI 的共用狀態。
#[derive(Default)]
struct Ai {
    /// 改版工作每叫一次 judge 寫一份答案。
    answers: VecDeque<String>,
    /// 每次叫 judge：（改版工作, 那時的退回原因）。
    judged: Vec<(JobId, Vec<String>)>,
    hold: BTreeSet<JobId>,
    started: BTreeSet<(JobId, u64)>,
    pending: BTreeSet<(JobId, u64)>,
}

struct Judge {
    ai: Rc<RefCell<Ai>>,
    h: Handle,
    db: PathBuf,
    work: PathBuf,
}

impl Hand for Judge {
    fn start(&mut self, _: Millis, job: JobId, _: usize, run: u64, _: u32) -> Dispatch {
        let mut ai = self.ai.borrow_mut();
        if !ai.started.insert((job, run)) {
            return Dispatch::Done;
        }
        let reader = Reader::open(&self.db).unwrap();
        if reader.upgrade(job).unwrap().is_some() {
            let feedback = match reader.job(job).unwrap().unwrap() {
                Read::Ok(x) => x.row.job.feedback,
                Read::Unreadable(u) => panic!("{}", u.error),
            };
            ai.judged
                .push((job, feedback.into_iter().map(|f| f.reason).collect()));
            let answer = ai.answers.pop_front().expect("答案表不夠，AI 被多叫了一次");
            let dir = self.work.join(format!("j{job}")).join("upgrade");
            std::fs::write(dir.join("answer.json"), answer).unwrap();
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
            match send(&self.h, job, event, P) {
                Ok(_) | Err(StoreError::Refused(_)) => {
                    self.ai.borrow_mut().pending.remove(&(job, run));
                }
                Err(e) => panic!("假 AI 交回工作 {job} 失敗：{e}"),
            }
        }
    }
}

struct Rig {
    db: PathBuf,
    _writer: Writer,
    h: Handle,
    engine: Engine<Handle, Judge, AppendLog>,
    round: i64,
    /// 每件舊工作按過的關卡名（照它當時用的那一版）。
    approved: BTreeMap<JobId, Vec<String>>,
}

impl Rig {
    fn tick(&mut self) {
        self.engine.tick(at(self.round)).unwrap();
        self.round += 1;
    }

    /// 巡到 `done` 成立；最多 200 輪。
    fn until(&mut self, what: &str, done: &dyn Fn(&Rig) -> bool) {
        for _ in 0..200 {
            if done(self) {
                return;
            }
            self.tick();
        }
        panic!("巡了 200 輪還沒{what}");
    }

    fn read(&self, job: JobId) -> foreman::store::Readable {
        match Reader::open(&self.db).unwrap().job(job).unwrap().unwrap() {
            Read::Ok(r) => *r,
            Read::Unreadable(u) => panic!("工作 {job} 讀不出來：{}", u.error),
        }
    }

    /// 停在名字叫 `name` 的格子等你。
    fn waits_at(&self, job: JobId, name: &str) -> bool {
        let r = self.read(job);
        matches!(r.row.job.status, Status::WaitingYou { step, .. }
            if r.table.is_some_and(|t| t.steps[step].id == name))
    }

    /// 在停著的關卡上核准，記下關卡名。
    fn approve(&mut self, job: JobId) {
        let r = self.read(job);
        let Status::WaitingYou { step, run, .. } = r.row.job.status else {
            panic!("工作 {job} 沒停著等你：{:?}", r.row.job.status);
        };
        let name = r
            .table
            .map_or("?".to_string(), |t| t.steps[step].id.clone());
        self.approved.entry(job).or_default().push(name);
        send(&self.h, job, Event::Approve { run }, P).unwrap();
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

    fn again_by(&self, upgrade: JobId) -> Option<JobId> {
        Reader::open(&self.db).unwrap().again_by(upgrade).unwrap()
    }

    fn switches(&self, job: JobId) -> usize {
        let conn = rusqlite::Connection::open(&self.db).unwrap();
        let n: i64 = conn
            .query_row(
                "SELECT count(*) FROM job_switches WHERE job_id = ?1",
                [job],
                |r| r.get(0),
            )
            .unwrap();
        usize::try_from(n).unwrap()
    }

    fn all_jobs(&self) -> Vec<JobId> {
        Reader::open(&self.db)
            .unwrap()
            .jobs()
            .unwrap()
            .iter()
            .map(|r| match r {
                Read::Ok(r) => r.row.id,
                Read::Unreadable(u) => panic!("工作 {} 讀不出來：{}", u.id, u.error),
            })
            .collect()
    }
}

#[test]
fn a_hundred_old_jobs_go_through_one_upgrade_as_written() {
    let started = Instant::now();
    let db = temp_dir("upgrade-hundred").join("foreman.db");
    let dir = tables_dir(&db);
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("kid.toml"), store_common::KID).unwrap();
    let writer = Writer::open(&db, clock()).unwrap();
    let h = writer.handle();
    let publish = |snapshot: Snapshot| {
        let p = Publish {
            snapshot,
            trial: false,
            why: words("總驗收"),
        };
        h.publish_table(p, By::Cli).unwrap()
    };
    publish(upgrade_snapshot());
    publish(snap(&v1()));
    let ai = Rc::new(RefCell::new(Ai::default()));
    let work = db.with_file_name("foreman.db-work");
    let hand = Judge {
        ai: ai.clone(),
        h: h.clone(),
        db: db.clone(),
        work: work.clone(),
    };
    // 一輪處理要做的事不設上限：這支測的是改版走完、不是一輪上限（理由同 switch_forty.rs）。
    let engine = Engine::new(
        h.clone(),
        Reader::open(&db).unwrap(),
        hand,
        AppendLog::new(log_path(&db)),
        tables_dir(&db),
    )
    .with_work(work, db.with_file_name("foreman.db-runs"))
    .with_claim_budget(std::time::Duration::MAX);
    let mut r = Rig {
        db: db.clone(),
        _writer: writer,
        h: h.clone(),
        engine,
        round: 0,
        approved: BTreeMap::new(),
    };

    // ── 開 100 件、走到各自的位置 ──
    let cases: Vec<(Spot, How, &Want)> = ANSWERS
        .iter()
        .flat_map(|w| std::iter::repeat_n((w.0, w.1, w), w.2))
        .collect();
    assert_eq!(cases.len(), 100);
    let jobs: Vec<JobId> = cases
        .iter()
        .map(|_| {
            h.open_job(NewJob {
                stream: None,
                project: "foreman".to_string(),
                title: "舊工作".to_string(),
                snapshot: snap(&v1()),
                given: BTreeMap::new(),
                after: Vec::new(),
                not_before: None,
                moved_from: None,
                by: By::Program,
                opening: Opening::StartNow,
                brief: Default::default(),
            })
            .unwrap()
        })
        .collect();
    let case = |job: JobId| cases[jobs.iter().position(|j| *j == job).unwrap()];
    let of = |spot: Spot| -> Vec<JobId> {
        jobs.iter()
            .copied()
            .filter(|j| case(*j).0 == spot)
            .collect()
    };
    r.until("都停在 look", &|r| {
        jobs.iter().all(|j| r.waits_at(*j, "look"))
    });
    // 在跑與被停掉的：先 hold 住，核准 look 後 draft 一直在跑。
    for j in of(Spot::Running).into_iter().chain(of(Spot::Halted)) {
        ai.borrow_mut().hold.insert(j);
    }
    for j in jobs.iter().filter(|j| case(**j).0 != Spot::Look) {
        r.approve(*j);
    }
    r.tick();
    for j in of(Spot::Halted) {
        move_to(&h, j, Move::To(Shelf::Paused), P).unwrap();
    }
    r.until("都走到 check", &|r| {
        jobs.iter()
            .filter(|j| matches!(case(**j).0, Spot::Check | Spot::Kids))
            .all(|j| r.waits_at(*j, "check"))
    });
    for j in of(Spot::Kids) {
        r.approve(j);
    }
    r.until("等子工作那幾件開出子工作", &|r| {
        of(Spot::Kids)
            .iter()
            .all(|j| matches!(status(&r.db, *j), Status::WaitingChildren { step: 5, .. }))
    });
    for j in &jobs {
        let s = status(&db, *j);
        let ok = match case(*j).0 {
            Spot::Look => r.waits_at(*j, "look"),
            Spot::Check => r.waits_at(*j, "check"),
            Spot::Kids => matches!(s, Status::WaitingChildren { step: 5, .. }),
            Spot::Halted => s == Status::Halted { step: 2 },
            Spot::Running => matches!(s, Status::Running { step: 2, .. }),
        };
        assert!(ok, "工作 {j}（{:?}）位置不對：{s:?}", case(*j).0);
    }

    // ── 發布第 2 版：開改版工作，AI 判兩次（第一次有做不到的，整批退回） ──
    let answer = |round: usize| {
        let items: Vec<serde_json::Value> = jobs
            .iter()
            .filter_map(|j| verdict(*j, case(*j).0, case(*j).1, round))
            .collect();
        serde_json::json!({"summary": "look 前面加 prep、check 改標題、最後加 final", "items": items})
            .to_string()
    };
    ai.borrow_mut()
        .answers
        .extend([answer(0), answer(1), answer(2)]);
    let up = match publish(snap(&v2())).upgrade {
        UpgradeOpening::Opened { job, old, .. } => {
            assert_eq!(old, 100);
            job
        }
        other => panic!("沒開改版工作：{other:?}"),
    };
    r.until("原本那件停在先看那關", &|r| {
        r.waits_at(up, "look")
    });
    let judged = ai.borrow().judged.clone();
    assert_eq!(judged.len(), 2, "原本那件判了兩次");
    let told = judged[1].1.join("\n");
    for j in &jobs {
        let how = case(*j).1;
        let bad = matches!(how, How::BadThenOn | How::BadThenBack | How::BadTwice);
        assert_eq!(
            told.contains(&format!("工作 {j}：")),
            bad,
            "工作 {j}（{how:?}）第一次不過的原因：\n{told}"
        );
    }

    // ── 你在看的時候：選拿不準的做法、按過 Moved 那幾件的 look ──
    let seen = r.read(up).row.version;
    for j in &jobs {
        let key = match case(*j).1 {
            How::UnsureA => "a",
            How::UnsureB => "b",
            _ => continue,
        };
        h.pick_upgrade(PickAct {
            upgrade: up,
            job: *j,
            choice: key.to_string(),
            seen,
            by: By::Cli,
        })
        .unwrap();
    }
    let moved: Vec<JobId> = jobs
        .iter()
        .copied()
        .filter(|j| case(*j).1 == How::Moved)
        .collect();
    for j in &moved {
        r.approve(*j);
    }
    r.until("按過 look 的走到 check", &|r| {
        moved.iter().all(|j| r.waits_at(*j, "check"))
    });
    r.approve(up);
    r.until("原本那件走完", &|r| status(&r.db, up) == Status::Done);

    // ── 補判：等在跑的停下、判、你看過、換 ──
    let up2 = r.again_by(up).expect("原本那件要開補判");
    r.tick();
    r.tick();
    assert!(
        matches!(status(&db, up2), Status::Running { step: 0, .. }),
        "還有在跑的，補判停在等的那格：{:?}",
        status(&db, up2)
    );
    for j in of(Spot::Running) {
        ai.borrow_mut().hold.remove(&j);
    }
    r.until("補判停在先看那關", &|r| r.waits_at(up2, "look"));
    assert_eq!(ai.borrow().judged.len(), 3, "補判判一次");
    r.approve(up2);
    r.until("補判走完", &|r| status(&r.db, up2) == Status::Done);
    assert_eq!(r.again_by(up2), None, "補判不再開補判");

    // ── 補判換過去的一件換回 ──
    let undo: Vec<JobId> = jobs
        .iter()
        .copied()
        .filter(|j| case(*j).1 == How::AgainUndo)
        .collect();
    for j in &undo {
        h.undo_upgrade(UndoAct {
            upgrade: up2,
            job: *j,
            why: words("判錯了"),
            seen: r.read(*j).row.version,
            by: By::Cli,
        })
        .unwrap_or_else(|e| panic!("工作 {j} 換不回：{e}"));
        assert!(r.waits_at(*j, "check"), "換回停在舊版的 check");
    }

    // ── 全部走到做完：按關卡（不按改版工作）、拉回被停掉的 ──
    for j in of(Spot::Halted) {
        ai.borrow_mut().hold.remove(&j);
        bring_in_and_start(&h, j);
    }
    let upgrades = [up, up2];
    for _ in 0..200 {
        r.tick();
        let mut all_done = true;
        for job in r.all_jobs() {
            match status(&db, job) {
                Status::Done => {}
                Status::WaitingYou { .. } if !upgrades.contains(&job) => {
                    all_done = false;
                    r.approve(job);
                }
                _ => all_done = false,
            }
        }
        if all_done {
            break;
        }
    }
    let stuck: Vec<String> = r
        .all_jobs()
        .iter()
        .map(|j| format!("{j}：{:?}", status(&db, *j)))
        .filter(|l| !l.ends_with("Done"))
        .collect();
    assert!(stuck.is_empty(), "巡了 200 輪還沒全部做完：{stuck:?}");

    // ── 對答案 ──
    let (fp1, fp2) = (snap(&v1()).fingerprint, snap(&v2()).fingerprint);
    let (items, items2) = (r.items(up), r.items(up2));
    let keys = log_keys(&db);
    for j in &jobs {
        let (spot, how, w) = case(*j);
        let (_, _, _, version, gates, switches, outcome, outcome2) = *w;
        let label = format!("工作 {j}（{spot:?}，{how:?}）");
        let fp = r.read(*j).row.fingerprint;
        assert_eq!(
            fp,
            if version == 2 { &fp2 } else { &fp1 }.clone(),
            "{label} 用錯版本"
        );
        let got = r.approved.get(j).cloned().unwrap_or_default().join(" ");
        assert_eq!(got, gates, "{label} 按過的關卡");
        assert_eq!(r.switches(*j), switches, "{label} 被換的次數");
        assert_eq!(items[j].outcome, outcome, "{label} 在原本那件的結果");
        assert_eq!(items[j].again, !outcome2.is_empty(), "{label} 要不要再判");
        match items2.get(j) {
            Some(i) => assert_eq!(i.outcome, outcome2, "{label} 在補判的結果"),
            None => assert_eq!(outcome2, "", "{label} 沒進補判"),
        }
        let ext = keys
            .iter()
            .filter(|k| k.starts_with(&format!("{j}:ext:")))
            .count();
        assert_eq!(ext, 1, "{label} 的 ext 做了 {ext} 次：{keys:?}");
    }
    assert_eq!(items2.len(), 8, "補判判 Moved 3 件、Running 5 件");
    // 四種判斷各至少 5 件（照最後記下的判斷數，補判那 8 件算補判的）。
    let mut kinds: BTreeMap<String, usize> = BTreeMap::new();
    for j in &jobs {
        let i = items2.get(j).unwrap_or(&items[j]);
        *kinds
            .entry(i.verdict.clone().unwrap_or_default())
            .or_default() += 1;
    }
    for k in ["move_on", "move_back", "keep_old", "unsure"] {
        assert!(
            kinds.get(k).copied().unwrap_or(0) >= 5,
            "{k} 不到 5 件：{kinds:?}"
        );
    }

    let count = |pick: &dyn Fn(&Want) -> bool| -> usize {
        ANSWERS.iter().filter(|w| pick(w)).map(|w| w.2).sum()
    };
    let on_v2 = count(&|w| w.3 == 2);
    println!(
        "100 件：換到第 2 版 {on_v2}、留在第 1 版 {}（其中換回 1）；改版工作 {up} 與補判 {up2} 走完，AI 判了 3 次；\
         巡了 {} 輪，{:.1} 秒",
        100 - on_v2,
        r.round,
        started.elapsed().as_secs_f64()
    );
}
