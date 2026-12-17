//! 100 件停住的舊工作，步驟表改版（格式 1 → 格式 2、中間多一格）之後照開工那一版走完；
//! 新版先只給點名的試用工作，轉正後才給新工作；存的表是這支程式不認得的格式的那件，明確停下並說原因。
//!
//! 邊界：真的在暫存資料夾開資料檔、在同一個行程跑巡查（`Engine`），程式格子是假的對外動作、AI 格子不用。
//! 表 `stuck` 第 1 版五格：程式（交子工作清單）→ 關卡 → 開子工作 → 關卡 → 程式；子工作的表 `leaf`
//! 第 1 版一格關卡（子工作停在這裡，測試核准才做完）。兩張表開工前先發布。
//! 1. 開 100 件：50 件停在第一個關卡、50 件停在等子工作（它們的子工作停在關卡）；另留 10 件停在第一個關卡備用、
//!    1 件停在等子工作給格式 5 用（都不算在 100 件裡）。
//! 2. 發布 `stuck` 第 2 版（格式 2，關卡標種類、每格標進度段、第一個關卡後多一格程式 `extra`）為試用版；
//!    放表資料夾裡的 `leaf.toml` 換成第 2 版內容（關卡後多一格 `leaf-extra`）但不發布。
//! 3. 開 5 件試用、5 件不帶，核准一路推到做完：100 件與不帶的 5 件走過的格子依序等於第 1 版、沒有 `extra`，
//!    它們的子工作沒有 `leaf-extra`（拿掉巡查「先用現行版」這裡紅）；試用的 5 件有 `extra`。
//! 4. 轉正後新開 5 件走第 2 版；備用的 10 件核准後仍走第 1 版。
//! 5. 放行之前把格式 5 的凍結內容（指紋算對）塞給留給格式 5 的那件，再核准它的子工作：讀的時候它讀不回來、
//!    原因寫「只讀得懂格式 1、2、3、4」；巡查的報告列它讀不回來；其他工作照走；換版前的試跑（`selfcheck`）回沒過並點名它。
//!
//! 保護不到：真的叫 AI、真的砍程式（`run_kill.rs`、`selfcheck_kill.rs`）；
//! 改版時把舊工作換到新版（還沒做）。
#![allow(clippy::unwrap_used, clippy::expect_used)]

mod engine_common;
mod store_common;

use engine_common::{at, log_path, tables_dir};
use foreman::engine::outside::AppendLog;
use foreman::engine::{Engine, NoHand};
use foreman::store::read::Reader;
use foreman::store::writer::{Handle, Writer};
use foreman::store::{Act, Actor, By, JobId, NewJob, Opening, Publish, Read, StoreError, Words};
use foreman_core::decide::{Event, Note, Status, Why};
use foreman_core::snapshot::{Snapshot, fingerprint, freeze};
use foreman_core::table::FileError;
use rusqlite::Connection;
use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;
use std::process::Command;
use std::time::Instant;
use store_common::{temp_dir, ticking_clock};

const STUCK1: &str = r#"title = "停住的工作"
name = "stuck"
format = 1

[[step]]
id = "list"
kind = "program"
action = "fake-facts"
script = "list.json"

[[step]]
id = "first"
kind = "gate"
title = "第一關"

[[step]]
id = "kids"
kind = "children"
from = "list"

[[step]]
id = "second"
kind = "gate"
title = "第二關"

[[step]]
id = "end"
kind = "program"
action = "fake-external"
"#;

/// 第 2 版：格式 2，關卡標種類、每格標進度段，第一個關卡後多一格 `extra`。
const STUCK2: &str = r#"title = "停住的工作"
name = "stuck"
format = 2

[[step]]
id = "list"
kind = "program"
action = "fake-facts"
script = "list.json"
progress = "plan"

[[step]]
id = "first"
kind = "gate"
title = "第一關"
ask = "approve_plan"
progress = "approve"

[[step]]
id = "extra"
kind = "program"
action = "fake-external"
progress = "implement"

[[step]]
id = "kids"
kind = "children"
from = "list"
progress = "implement"

[[step]]
id = "second"
kind = "gate"
title = "第二關"
ask = "merge"
progress = "merge"

[[step]]
id = "end"
kind = "program"
action = "fake-external"
progress = "merge"
"#;

const LEAF1: &str = r#"title = "葉"
name = "leaf"
format = 1

[[step]]
id = "leaf-gate"
kind = "gate"
title = "葉的關卡"
"#;

const LEAF2: &str = r#"title = "葉"
name = "leaf"
format = 2

[[step]]
id = "leaf-gate"
kind = "gate"
title = "葉的關卡"
ask = "merge"

[[step]]
id = "leaf-extra"
kind = "program"
action = "fake-external"
"#;

const V1: [&str; 5] = ["list", "first", "kids", "second", "end"];
const V2: [&str; 6] = ["list", "first", "extra", "kids", "second", "end"];
const LEAF_V1: [&str; 1] = ["leaf-gate"];

fn frozen(table: &str) -> Snapshot {
    let list = r#"{"children":[{"table":"leaf","title":"葉","facts":{}}]}"#;
    let read = move |path: &str| {
        if path == "list.json" {
            Ok(list.to_string())
        } else {
            Err(FileError::Missing)
        }
    };
    freeze(table, &read).unwrap().0
}

fn publish(h: &Handle, table: &str, trial: bool) {
    h.publish_table(
        Publish {
            snapshot: frozen(table),
            trial,
            why: Words::new("測試").unwrap(),
        },
        By::Cli,
    )
    .unwrap();
}

/// 用登記的現行版（`trial` 時是試用版）開一件、直接開始。
fn open(h: &Handle, db: &Path, trial: bool) -> JobId {
    let (snapshot, _, _) = Reader::open(db)
        .unwrap()
        .published("stuck", trial)
        .unwrap()
        .unwrap();
    h.open_job(NewJob {
        stream: None,
        project: "foreman".to_string(),
        title: "停住的工作".to_string(),
        snapshot,
        given: BTreeMap::new(),
        after: Vec::new(),
        not_before: None,
        moved_from: None,
        opening: Opening::StartNow,
        by: By::Program,
        brief: Default::default(),
    })
    .unwrap()
}

/// 每件工作現在的狀態；讀不回來的是 `None`。
fn statuses(db: &Path) -> BTreeMap<JobId, Option<Status>> {
    Reader::open(db)
        .unwrap()
        .jobs()
        .unwrap()
        .into_iter()
        .map(|r| match r {
            Read::Ok(r) => (r.row.id, Some(r.row.job.status)),
            Read::Unreadable(u) => (u.id, None),
        })
        .collect()
}

struct Run {
    db: std::path::PathBuf,
    writer: Writer,
    engine: Engine<Handle, NoHand, AppendLog>,
    round: i64,
    unreadable: BTreeSet<JobId>,
}

impl Run {
    fn h(&self) -> Handle {
        self.writer.handle()
    }

    /// 巡到沒有要做的事（最多 50 輪）。
    fn settle(&mut self) {
        for _ in 0..50 {
            let report = self.engine.tick(at(self.round)).unwrap();
            self.round += 1;
            self.unreadable.extend(report.unreadable.iter().copied());
            assert!(report.errors.is_empty(), "巡查出錯：{:?}", report.errors);
            let open = Reader::open(&self.db).unwrap().open_effects().unwrap();
            if open.is_empty() && report.done == 0 && report.pushed == 0 {
                return;
            }
        }
        panic!("巡了 50 輪還有事沒做完");
    }

    /// 核准 `jobs` 裡停在關卡的每一件，巡到沒事；重複到它們都沒停在關卡。
    fn approve_all(&mut self, jobs: &BTreeSet<JobId>) {
        loop {
            let at_gate: Vec<(JobId, u64)> = statuses(&self.db)
                .into_iter()
                .filter(|(id, _)| jobs.contains(id))
                .filter_map(|(id, s)| match s {
                    Some(Status::WaitingYou {
                        run,
                        why: Why::Gate,
                        ..
                    }) => Some((id, run)),
                    _ => None,
                })
                .collect();
            if at_gate.is_empty() {
                return;
            }
            for (job, run) in at_gate {
                self.h()
                    .apply(Act {
                        job,
                        event: Event::Approve { run },
                        actor: Actor::Program,
                    })
                    .unwrap();
            }
            self.settle();
        }
    }

    /// 工作走過的格子 id，照第一次走到的順序（從歷史裡帶格子的幾種紀錄收）。
    fn walked(&self, job: JobId) -> Vec<String> {
        let reader = Reader::open(&self.db).unwrap();
        let read = reader.job(job).unwrap().unwrap();
        let Read::Ok(r) = read else {
            panic!("工作 {job} 讀不回來");
        };
        let table = reader.frozen(&r.row.fingerprint).unwrap().table;
        let mut seen: Vec<usize> = Vec::new();
        for h in reader.history(job).unwrap() {
            let step = match h.note {
                Note::Entered { step, .. }
                | Note::Passed { step, .. }
                | Note::Stopped { step, .. }
                | Note::Approved { step } => step,
                _ => continue,
            };
            if !seen.contains(&step) {
                seen.push(step);
            }
        }
        seen.iter().map(|i| table.steps[*i].id.clone()).collect()
    }

    /// `parent` 開的子工作。
    fn kids(&self, parent: JobId) -> Vec<JobId> {
        Reader::open(&self.db)
            .unwrap()
            .jobs()
            .unwrap()
            .into_iter()
            .filter_map(|r| match r {
                Read::Ok(r) if r.row.parent.map(|(p, _)| p) == Some(parent) => Some(r.row.id),
                _ => None,
            })
            .collect()
    }

    fn done(&self, job: JobId) -> bool {
        statuses(&self.db).get(&job) == Some(&Some(Status::Done))
    }
}

/// 塞一份格式 5 的凍結內容給 `job`（內容是它現在那份把 `format` 改成 5，指紋照新內容算對）。
fn make_format_three(db: &Path, job: JobId) {
    let conn = Connection::open(db).unwrap();
    let body: Vec<u8> = conn
        .query_row(
            "SELECT s.body FROM jobs j JOIN snapshots s ON s.fingerprint = j.fingerprint WHERE j.id = ?1",
            [job],
            |r| r.get(0),
        )
        .unwrap();
    let text = String::from_utf8(body).unwrap();
    assert!(text.contains("\"format\":1"), "{text}");
    let new = text.replacen("\"format\":1", "\"format\":5", 1);
    let fp = fingerprint(new.as_bytes());
    conn.execute(
        "INSERT INTO snapshots (fingerprint, body, created_at) VALUES (?1, ?2, 0)",
        rusqlite::params![fp, new.as_bytes()],
    )
    .unwrap();
    conn.execute(
        "UPDATE jobs SET fingerprint = ?1, version = version + 1 WHERE id = ?2",
        rusqlite::params![fp, job],
    )
    .unwrap();
}

#[test]
fn a_hundred_stuck_jobs_finish_on_the_version_they_started_with() {
    let started = Instant::now();
    let dir = temp_dir("stuck-hundred");
    let db = dir.join("foreman.db");
    std::fs::create_dir_all(tables_dir(&db)).unwrap();
    std::fs::write(tables_dir(&db).join("leaf.toml"), LEAF1).unwrap();
    let writer = Writer::open(&db, ticking_clock()).unwrap();
    // 一輪處理要做的事不設上限：這支測的是改版後舊工作照開工那一版走完、不是一輪上限；上限與輪流起頭由 engine_claim 第 9～11 列專門測。
    // 設了上限的話機器忙時一輪做不完、留到下一輪，「巡固定幾輪就要全部到位」的列會偶爾紅（2026-12-15 switch_forty 實測）。
    let engine = Engine::new(
        writer.handle(),
        Reader::open(&db).unwrap(),
        NoHand,
        AppendLog::new(log_path(&db)),
        tables_dir(&db),
    )
    .with_claim_budget(std::time::Duration::MAX);
    let mut run = Run {
        db: db.clone(),
        writer,
        engine,
        round: 0,
        unreadable: BTreeSet::new(),
    };
    let h = run.h();
    publish(&h, STUCK1, false);
    publish(&h, LEAF1, false);

    // 1. 開 100 件加備用 10 件、格式 5 用 1 件，全部推到第一個關卡。
    let ids: Vec<JobId> = (0..111).map(|_| open(&h, &db, false)).collect();
    run.settle();
    let at_first = &ids[..50];
    let reserve: BTreeSet<JobId> = ids[50..60].iter().copied().collect();
    let at_kids = &ids[60..110];
    let three = ids[110];
    // 50 件加格式 5 那件核准第一關 → 開出子工作（子工作停在葉的關卡），自己停在等子工作。
    let push: BTreeSet<JobId> = at_kids.iter().copied().chain([three]).collect();
    for job in &push {
        let Some(Some(Status::WaitingYou { run: r, .. })) = statuses(&db).get(job).cloned() else {
            panic!("工作 {job} 沒停在第一關");
        };
        h.apply(Act {
            job: *job,
            event: Event::Approve { run: r },
            actor: Actor::Program,
        })
        .unwrap();
    }
    run.settle();
    let now = statuses(&db);
    for job in at_first.iter().chain(reserve.iter()) {
        assert!(
            matches!(now[job], Some(Status::WaitingYou { step: 1, .. })),
            "工作 {job}：{:?}",
            now[job]
        );
    }
    for job in &push {
        assert!(
            matches!(now[job], Some(Status::WaitingChildren { .. })),
            "工作 {job}：{:?}",
            now[job]
        );
    }

    // 2. 第 2 版發布成試用版；資料夾的葉換成第 2 版內容但不發布。
    publish(&h, STUCK2, true);
    std::fs::write(tables_dir(&db).join("leaf.toml"), LEAF2).unwrap();

    // 3. 開 5 件試用、5 件不帶。
    let trial: Vec<JobId> = (0..5).map(|_| open(&h, &db, true)).collect();
    let plain: Vec<JobId> = (0..5).map(|_| open(&h, &db, false)).collect();
    run.settle();

    // 5.（放行之前）格式 5 那件的凍結內容換成這支程式不認得的。
    make_format_three(&db, three);

    // 放行：100 件、新開的 10 件、全部的子工作（含格式 5 那件的子工作）。
    let mut go: BTreeSet<JobId> = ids[..50].iter().chain(at_kids).copied().collect();
    go.extend(trial.iter().chain(&plain));
    let all_kids = |run: &Run| -> BTreeSet<JobId> {
        ids.iter()
            .chain(&trial)
            .chain(&plain)
            .flat_map(|p| run.kids(*p))
            .collect()
    };
    loop {
        let before = statuses(&db);
        let mut targets = go.clone();
        targets.extend(all_kids(&run));
        run.approve_all(&targets);
        if statuses(&db) == before {
            break;
        }
    }

    for job in at_first.iter().chain(at_kids).chain(&plain) {
        assert!(run.done(*job), "工作 {job} 沒做完");
        assert_eq!(run.walked(*job), V1, "工作 {job} 沒照第 1 版走");
        for kid in run.kids(*job) {
            assert!(run.done(kid), "工作 {job} 的子工作 {kid} 沒做完");
            assert_eq!(
                run.walked(kid),
                LEAF_V1,
                "工作 {job} 的子工作 {kid} 沒照葉的第 1 版走"
            );
        }
    }
    for job in &trial {
        assert!(run.done(*job), "試用的工作 {job} 沒做完");
        assert_eq!(run.walked(*job), V2, "試用的工作 {job} 沒照第 2 版走");
    }

    // 4. 轉正：新開 5 件走第 2 版；備用的 10 件仍走第 1 版。
    publish(&h, STUCK2, false);
    let after: Vec<JobId> = (0..5).map(|_| open(&h, &db, false)).collect();
    run.settle();
    let mut go: BTreeSet<JobId> = reserve.clone();
    go.extend(&after);
    loop {
        let before = statuses(&db);
        let mut targets = go.clone();
        targets.extend(go.iter().flat_map(|p| run.kids(*p)));
        run.approve_all(&targets);
        if statuses(&db) == before {
            break;
        }
    }
    for job in &after {
        assert!(run.done(*job), "轉正後的工作 {job} 沒做完");
        assert_eq!(run.walked(*job), V2, "轉正後的工作 {job} 沒照第 2 版走");
    }
    for job in &reserve {
        assert!(run.done(*job), "備用的工作 {job} 沒做完");
        assert_eq!(run.walked(*job), V1, "備用的工作 {job} 轉正後沒照第 1 版走");
    }

    // 5. 格式 5 那件：讀不回來、原因寫認得的格式；巡查列它；其他工作都做完了。
    let reader = Reader::open(&db).unwrap();
    let mut unreadable = Vec::new();
    for read in reader.jobs().unwrap() {
        match read {
            Read::Unreadable(u) => {
                assert!(
                    matches!(u.error, StoreError::BadSnapshot(_)),
                    "{:?}",
                    u.error
                );
                assert!(
                    u.error.to_string().contains("只讀得懂格式 1、2、3、4"),
                    "{}",
                    u.error
                );
                unreadable.push(u.id);
            }
            Read::Ok(r) => assert_eq!(r.row.job.status, Status::Done, "工作 {}", r.row.id),
        }
    }
    assert_eq!(unreadable, [three]);
    assert!(
        run.unreadable.contains(&three),
        "巡查沒列出讀不回來的那件：{:?}",
        run.unreadable
    );
    drop(run);
    let o = Command::new(env!("CARGO_BIN_EXE_foreman"))
        .args(["selfcheck", "--db"])
        .arg(&db)
        .env("HOME", &dir)
        .output()
        .unwrap();
    let out = String::from_utf8_lossy(&o.stdout);
    assert_eq!(o.status.code(), Some(1), "{out}");
    assert!(out.contains(&format!("工作 #{three}")), "{out}");
    assert!(out.contains("只讀得懂格式 1、2、3、4"), "{out}");

    println!(
        "100 件舊工作照表第 1 版走完；試用 5 件走第 2 版；轉正後新開 5 件走第 2 版、備用 10 件仍走第 1 版；\
         格式 5 那件讀不回來並列給你（跑了 {:.1} 秒）",
        started.elapsed().as_secs_f64()
    );
}
