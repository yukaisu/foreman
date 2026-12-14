//! 情境：步驟表 `flow` 發布第 2 版時，40 件停在不同地方的舊工作照預先寫好的換法逐件換，全部走到做完。
//!
//! 邊界：真的在暫存資料夾開資料檔、起寫入的執行緒、起真的巡查（同一個行程；程式格子由巡查自己做，
//! 對外動作寫暫存的流水帳；AI 格子這張表沒有）。關卡由測試按核准，被停掉的由測試拉回本週按開始。
//! 第 1 版 6 格：交子工作清單（程式）→ look（關卡）→ ext（假對外動作）→ check（關卡）→ kids（開子工作）→ end（程式）。
//! 第 2 版：look 前面插 prep（程式）、改 check 的標題、最後加 final（關卡）。
//! 40 件分別停在 look、check、等子工作、被停在 ext；換法：
//! - look：照新版接著走 5、退回 prep 補做 5（走過了但要回頭補）、退到後面的 check 2（不收）、留在舊版 3、
//!   換過去再換回 5。
//! - check：照新版接著走 4（改動橫跨它停的位置：前面多了 prep、它停的這格改了、後面多了 final）、
//!   退回 prep 3（會再做一次做過的 ext，不收）、留在舊版 3。
//! - 等子工作：照新版接著走 3、留在舊版 2。被停在 ext：照新版接著走 3、留在舊版 2。
//!
//! 查：換過去的照第 2 版走完（經過 final）、留下的與被擋的與換回的照第 1 版走完（沒有 final）、
//! 被擋的那次資料檔一列都不變、流水帳裡每件工作的 ext 剛好一行（重做會換新鑰匙，所以查每件工作、不只查每把鑰匙）。
//! 印一行摘要與跑了多久。
//!
//! 保護不到：每條換法規則（`foreman-core/tests/switch_rules.rs`）；寫入、換回、指令的細節（`job_switch.rs`）。
#![allow(clippy::unwrap_used, clippy::expect_used)]

mod engine_common;
mod store_common;

use engine_common::{at, log_keys, log_path, status, tables_dir};
use foreman::engine::outside::AppendLog;
use foreman::engine::{Engine, NoHand};
use foreman::store::read::Reader;
use foreman::store::writer::{Handle, Writer};
use foreman::store::{
    Actor, By, JobId, Move, NewJob, Opening, Publish, Read, Shelf, StoreError, SwitchAct,
    SwitchBack, SwitchHow, Words,
};
use foreman_core::decide::{Event, Status};
use foreman_core::snapshot::{Snapshot, freeze};
use foreman_core::table::FileError;
use std::collections::BTreeMap;
use std::time::Instant;
use store_common::{bring_in_and_start, clock, dump, move_to, send, temp_dir};

const P: Actor = Actor::Program;

const HEAD: &str = "title = \"流程\"\nname = \"flow\"\nformat = 1\n";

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
"#;

const LOOK: &str = r#"
[[step]]
id = "look"
kind = "gate"
title = "先看一下"
"#;

const EXT: &str = r#"
[[step]]
id = "ext"
kind = "program"
action = "fake-external"
"#;

const KIDS_END: &str = r#"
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
    [HEAD, LIST, LOOK, EXT, &check("多看一次"), KIDS_END].concat()
}

fn v2() -> String {
    [
        HEAD,
        LIST,
        PREP,
        LOOK,
        EXT,
        &check("多看一次，這次看畫面"),
        KIDS_END,
        FINAL,
    ]
    .concat()
}

const KID: &str = r#"title = "子工作"
name = "kid"
format = 1

[[step]]
id = "ok"
kind = "gate"
title = "子工作核准"
"#;

const KIDS_JSON: &str = r#"{"children":[{"table":"kid","title":"子","facts":{}}]}"#;

fn snap(table: &str) -> Snapshot {
    let read = |path: &str| match path {
        "kids.json" => Ok(KIDS_JSON.to_string()),
        _ => Err(FileError::Missing),
    };
    freeze(table, &read).unwrap().0
}

fn words(s: &str) -> Words {
    Words::new(s).unwrap()
}

/// 每件的換法。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Plan {
    /// 照新版接著走。
    On,
    /// 退回新版的 prep。
    BackPrep,
    /// 退到後面的 check：不收。
    BackLater,
    /// 退回 prep 會再做一次 ext：不收。
    RedoExt,
    /// 不換。
    Stay,
    /// 換過去再換回。
    Undo,
}

impl Plan {
    fn ends_on_v2(self) -> bool {
        matches!(self, Plan::On | Plan::BackPrep)
    }
}

/// 停在哪。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Spot {
    Look,
    Check,
    Children,
    HaltedExt,
}

/// 40 件：（停在哪, 換法）。
fn cases() -> Vec<(Spot, Plan)> {
    let mut v = Vec::new();
    let mut add = |spot, plan, n| v.extend(std::iter::repeat_n((spot, plan), n));
    add(Spot::Look, Plan::On, 5);
    add(Spot::Look, Plan::BackPrep, 5);
    add(Spot::Look, Plan::BackLater, 2);
    add(Spot::Look, Plan::Stay, 3);
    add(Spot::Look, Plan::Undo, 5);
    add(Spot::Check, Plan::On, 4);
    add(Spot::Check, Plan::RedoExt, 3);
    add(Spot::Check, Plan::Stay, 3);
    add(Spot::Children, Plan::On, 3);
    add(Spot::Children, Plan::Stay, 2);
    add(Spot::HaltedExt, Plan::On, 3);
    add(Spot::HaltedExt, Plan::Stay, 2);
    v
}

struct Rig {
    db: std::path::PathBuf,
    _writer: Writer,
    h: Handle,
    engine: Engine<Handle, NoHand, AppendLog>,
    round: i64,
    /// 每件工作按過核准的關卡名（照它當時用的那一版）。
    approved: BTreeMap<JobId, Vec<String>>,
}

impl Rig {
    fn tick(&mut self) {
        self.engine.tick(at(self.round)).unwrap();
        self.round += 1;
    }

    fn version(&self, job: JobId) -> i64 {
        match Reader::open(&self.db).unwrap().job(job).unwrap().unwrap() {
            Read::Ok(r) => r.row.version,
            Read::Unreadable(u) => panic!("工作 {job} 讀不出來：{}", u.error),
        }
    }

    fn fingerprint(&self, job: JobId) -> String {
        match Reader::open(&self.db).unwrap().job(job).unwrap().unwrap() {
            Read::Ok(r) => r.row.fingerprint,
            Read::Unreadable(u) => panic!("工作 {job} 讀不出來：{}", u.error),
        }
    }

    /// 在停著的關卡上核准，記下關卡名。
    fn approve(&mut self, job: JobId) {
        let read = Reader::open(&self.db).unwrap().job(job).unwrap().unwrap();
        let Read::Ok(r) = read else {
            panic!("工作 {job} 讀不出來");
        };
        let Status::WaitingYou { step, run, .. } = r.row.job.status else {
            panic!("工作 {job} 沒停著等你：{:?}", r.row.job.status);
        };
        let name = r
            .table
            .as_ref()
            .map_or("?".to_string(), |t| t.steps[step].id.clone());
        self.approved.entry(job).or_default().push(name);
        send(&self.h, job, Event::Approve { run }, P).unwrap();
    }

    fn switch(&self, job: JobId, how: SwitchHow) -> Result<(), StoreError> {
        self.h
            .switch_table(SwitchAct {
                job,
                to: 2,
                how,
                why: words("第 2 版"),
                seen: self.version(job),
                by: By::Program,
            })
            .map(|_| ())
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

    /// 巡查、按核准、拉回被停掉的，直到每件（含子工作）都做完。
    fn drive_to_done(&mut self) {
        for _ in 0..200 {
            self.tick();
            let mut all_done = true;
            for job in self.all_jobs() {
                match status(&self.db, job) {
                    Status::Done => {}
                    Status::WaitingYou { .. } => {
                        all_done = false;
                        self.approve(job);
                    }
                    Status::Halted { .. } => {
                        all_done = false;
                        bring_in_and_start(&self.h, job);
                    }
                    _ => all_done = false,
                }
            }
            if all_done {
                return;
            }
        }
        let stuck: Vec<String> = self
            .all_jobs()
            .iter()
            .map(|j| format!("{j}：{:?}", status(&self.db, *j)))
            .filter(|l| !l.ends_with("Done"))
            .collect();
        panic!("巡了 200 輪還沒全部做完：{stuck:?}");
    }
}

#[test]
fn forty_old_jobs_switch_as_planned_and_all_finish() {
    let started = Instant::now();
    let db = temp_dir("switch-forty").join("foreman.db");
    let dir = tables_dir(&db);
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("kid.toml"), KID).unwrap();
    let writer = Writer::open(&db, clock()).unwrap();
    let h = writer.handle();
    let publish = |text: &str| {
        let p = Publish {
            snapshot: snap(text),
            trial: false,
            why: words("情境"),
        };
        h.publish_table(p, By::Cli).unwrap().version
    };
    publish(&v1());
    let engine = Engine::new(
        h.clone(),
        Reader::open(&db).unwrap(),
        NoHand,
        AppendLog::new(log_path(&db)),
        tables_dir(&db),
    );
    let mut r = Rig {
        db: db.clone(),
        _writer: writer,
        h: h.clone(),
        engine,
        round: 0,
        approved: BTreeMap::new(),
    };

    // 開 40 件、巡到都停在 look。
    let cases = cases();
    assert_eq!(cases.len(), 40);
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
            })
            .unwrap()
        })
        .collect();
    r.tick();
    r.tick();
    let gate = |r: &Rig, job: JobId, step: usize| matches!(status(&r.db, job), Status::WaitingYou { step: s, .. } if s == step);
    assert!(jobs.iter().all(|j| gate(&r, *j, 1)), "都停在 look");

    // 走到各自的位置。被停在 ext 的：核准 look 之後、巡查還沒做 ext 之前移出本週。
    for (job, (spot, _)) in jobs.iter().zip(&cases) {
        if *spot != Spot::Look {
            r.approve(*job);
        }
        if *spot == Spot::HaltedExt {
            move_to(&h, *job, Move::To(Shelf::Paused), P).unwrap();
        }
    }
    r.tick();
    r.tick();
    for (job, (spot, _)) in jobs.iter().zip(&cases) {
        if *spot == Spot::Children {
            r.approve(*job);
        }
    }
    r.tick();
    r.tick();
    for (job, (spot, _)) in jobs.iter().zip(&cases) {
        let s = status(&db, *job);
        let ok = match spot {
            Spot::Look => gate(&r, *job, 1),
            Spot::Check => gate(&r, *job, 3),
            Spot::Children => matches!(s, Status::WaitingChildren { step: 4, .. }),
            Spot::HaltedExt => s == Status::Halted { step: 2 },
        };
        assert!(ok, "工作 {job} 應該在 {spot:?}，拿到 {s:?}");
    }

    // 發布第 2 版，逐件照換法換。
    assert_eq!(publish(&v2()), 2);
    let back_prep = || SwitchHow::MoveBack {
        to: "prep".to_string(),
    };
    let mut refused = 0;
    for (job, (spot, plan)) in jobs.iter().zip(&cases) {
        let how = match plan {
            Plan::Stay => continue,
            Plan::On | Plan::Undo => SwitchHow::MoveOn,
            Plan::BackPrep | Plan::RedoExt => back_prep(),
            Plan::BackLater => SwitchHow::MoveBack {
                to: "check".to_string(),
            },
        };
        let before = dump(&db);
        let got = r.switch(*job, how);
        if matches!(plan, Plan::BackLater | Plan::RedoExt) {
            let e = got.expect_err(&format!("工作 {job}（{spot:?}，{plan:?}）應該不收"));
            assert!(matches!(e, StoreError::SwitchRefused { .. }), "{e:?}");
            assert_eq!(dump(&db), before, "工作 {job} 不收卻寫了東西");
            refused += 1;
            continue;
        }
        got.unwrap_or_else(|e| panic!("工作 {job}（{spot:?}，{plan:?}）換不了：{e}"));
        if *plan == Plan::Undo {
            h.switch_back(SwitchBack {
                job: *job,
                why: words("換錯了"),
                seen: r.version(*job),
                by: By::Program,
            })
            .unwrap_or_else(|e| panic!("工作 {job} 換不回：{e}"));
        }
    }
    assert_eq!(refused, 5);

    r.drive_to_done();

    // 換過去的照第 2 版走完、其他照第 1 版。
    let (fp1, fp2) = (snap(&v1()).fingerprint, snap(&v2()).fingerprint);
    let keys = log_keys(&db);
    for (job, (spot, plan)) in jobs.iter().zip(&cases) {
        let on_v2 = plan.ends_on_v2();
        let fp = r.fingerprint(*job);
        assert_eq!(
            fp,
            if on_v2 { fp2.clone() } else { fp1.clone() },
            "工作 {job}（{spot:?}，{plan:?}）用錯版本"
        );
        let gates = r.approved.get(job).cloned().unwrap_or_default();
        assert_eq!(
            gates.contains(&"final".to_string()),
            on_v2,
            "工作 {job}（{spot:?}，{plan:?}）按過的關卡：{gates:?}"
        );
        let ext = keys
            .iter()
            .filter(|k| k.starts_with(&format!("{job}:ext:")))
            .count();
        assert_eq!(
            ext, 1,
            "工作 {job}（{spot:?}，{plan:?}）的 ext 做了 {ext} 次：{keys:?}"
        );
    }
    let moved = cases.iter().filter(|(_, p)| p.ends_on_v2()).count();
    println!(
        "40 件：換到第 2 版 {moved}、留在第 1 版 {}（其中被擋 {refused}、換回 5），全部做完；巡了 {} 輪，{:.1} 秒",
        40 - moved,
        r.round,
        started.elapsed().as_secs_f64()
    );
}
