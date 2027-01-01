//! 真的強制砍 `foreman run` 60 次再重起：工作照樣走完、同一件對外的事不做兩次。
//!
//! 邊界：真的起編好的執行檔（`--every 200`）、隨機等 0～400 毫秒、真的 SIGKILL（`Child::kill`）；
//! 最後一次不砍、跑到全部結束後送真的 SIGTERM（叫系統的 `kill`）。步驟表與開工作在測試裡寫：
//! 一批 100 件，50 件四格程式格子（`line4`）、20 件同樣的表但要等前 50 件裡的一件做完（`after`）、
//! 10 件程式格子接關卡（`gate2`）、20 件大工作（`big`：交 3 件 `line4` 子工作的清單 → 開子工作 → 程式格子）。
//! 每次重起前全部都結束了就再開一批，保證每次都砍在還有事做的時候。
//! 查：每次都是被 SIGKILL 收掉的；至少 30 次那一段有往前走；至少 1 次砍在「外面做了、資料檔還沒記」那一刻；每件不是做完、就是照表停在關卡；
//! 流水帳每把鑰匙剛好一行、總數照工作組成算得出來；要做的事全部標做完。
//! 拿掉 `program/mod.rs` 的「先查」那一行，這支會紅（砍在「外面做了、資料檔還沒記」那一刻的會做第二次）。
//! 亂數種子印在第一行，`FOREMAN_KILL_SEED=<種子>` 重放同一組等待時間（砍到哪一行還是會不同）。
//!
//! 保護不到：AI 格子與工人（tests/run_and_worker_kill.rs、tests/swap_kill.rs）；換新版（tests/swap_kill.rs）；斷電時磁碟快取沒寫進去
//! （`sync_data` 之後的事，靠 SQLite 與作業系統）；流水帳寫到一半（幾乎砍不到，`ledger_tail.rs` 用造好的檔測）。
#![allow(clippy::unwrap_used, clippy::expect_used)]

mod store_common;
mod worker_common;

use foreman::cmd_table::read_under;
use foreman::engine::outside::AppendLog;
use foreman::store::read::Reader;
use foreman::store::writer::Writer;
use foreman::store::{By, JobId, NewJob, Opening, PaceWrite, Read};
use foreman_core::decide::{Effect, Status, Why};
use foreman_core::snapshot::{Snapshot, freeze};
use std::collections::{BTreeMap, BTreeSet};
use std::os::unix::process::ExitStatusExt;
use std::path::PathBuf;
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};
use worker_common::Rng;

const KILLS: usize = 60;
const MAX_WAIT_MS: u64 = 400;
const MIN_PROGRESS: usize = 30;
/// 一批各種幾件，與每件寫幾把鑰匙。
const LINE: usize = 50;
const AFTER: usize = 20;
const GATE: usize = 10;
const BIG: usize = 20;
const KIDS: usize = 3;
const KEYS_PER_BATCH: usize = (LINE + AFTER + BIG * KIDS) * 4 + GATE + BIG;

const LINE4: &str = r#"title = "四格程式"
name = "line4"
format = 1

[[step]]
id = "a"
kind = "program"
action = "fake-external"

[[step]]
id = "b"
kind = "program"
action = "fake-external"

[[step]]
id = "c"
kind = "program"
action = "fake-external"

[[step]]
id = "d"
kind = "program"
action = "fake-external"
"#;

const GATE2: &str = r#"title = "程式接關卡"
name = "gate2"
format = 1

[[step]]
id = "a"
kind = "program"
action = "fake-external"

[[step]]
id = "ok"
kind = "gate"
title = "看一下"
"#;

const BIG_TABLE: &str = r#"title = "大工作"
name = "big"
format = 1

[[step]]
id = "q"
kind = "program"
action = "fake-facts"
script = "big.json"

[[step]]
id = "kids"
kind = "children"
from = "q"

[[step]]
id = "end"
kind = "program"
action = "fake-external"
"#;

const BIG_SCRIPT: &str = r#"{"children": [
    {"table": "line4", "title": "子一", "facts": {}},
    {"table": "line4", "title": "子二", "facts": {}},
    {"table": "line4", "title": "子三", "facts": {}}
]}"#;

struct Place {
    dir: PathBuf,
    db: PathBuf,
    ledger: PathBuf,
    tables: PathBuf,
}

fn place() -> Place {
    let dir = worker_common::temp_dir("run-kill");
    let tables = dir.join("tables");
    std::fs::create_dir_all(&tables).unwrap();
    for (name, text) in [
        ("line4.toml", LINE4),
        ("gate2.toml", GATE2),
        ("big.toml", BIG_TABLE),
        ("big.json", BIG_SCRIPT),
    ] {
        std::fs::write(tables.join(name), text).unwrap();
    }
    Place {
        db: dir.join("foreman.db"),
        ledger: dir.join("outside.log"),
        tables,
        dir,
    }
}

fn snapshot(p: &Place, text: &str) -> Snapshot {
    freeze(text, &|rel: &str| read_under(&p.tables, rel))
        .unwrap()
        .0
}

fn new_job(snapshot: &Snapshot, title: String, after: Vec<JobId>) -> NewJob {
    NewJob {
        stream: None,
        project: "foreman".to_string(),
        title,
        snapshot: snapshot.clone(),
        given: BTreeMap::new(),
        after,
        not_before: None,
        moved_from: None,
        by: By::Program,
        opening: Opening::StartNow,
        brief: Default::default(),
    }
}

/// 開一批 100 件（測試行程自己的寫入，開完放掉，下一次 `foreman run` 才拿得到寫入權）。
fn open_batch(p: &Place, batch: usize) {
    let writer = Writer::open(&p.db, foreman::cmd_job::clock()).unwrap();
    let h = writer.handle();
    // 這裡驗的是砍不壞，不是額度：不管每天額度，等到條件的才會自己開始。
    h.pace(PaceWrite::IgnorePace(true)).unwrap();
    let (line, gate, big) = (
        snapshot(p, LINE4),
        snapshot(p, GATE2),
        snapshot(p, BIG_TABLE),
    );
    let mut lines = Vec::new();
    for i in 0..LINE {
        lines.push(
            h.open_job(new_job(&line, format!("線{batch}-{i}"), vec![]))
                .unwrap(),
        );
    }
    for i in 0..AFTER {
        let wait = lines[(i * 7) % LINE];
        h.open_job(new_job(&line, format!("等{batch}-{i}"), vec![wait]))
            .unwrap();
    }
    for i in 0..GATE {
        h.open_job(new_job(&gate, format!("閘{batch}-{i}"), vec![]))
            .unwrap();
    }
    for i in 0..BIG {
        h.open_job(new_job(&big, format!("大{batch}-{i}"), vec![]))
            .unwrap();
    }
}

/// 每件工作（含子工作）：標題、狀態、版本號。
fn jobs(p: &Place) -> Vec<(JobId, String, Status, i64)> {
    Reader::open(&p.db)
        .unwrap()
        .jobs()
        .unwrap()
        .into_iter()
        .map(|r| match r {
            Read::Ok(r) => (r.row.id, r.row.title, r.row.job.status, r.row.version),
            Read::Unreadable(u) => panic!("工作 {} 讀不出來：{}", u.id, u.error),
        })
        .collect()
}

fn ended(s: &Status) -> bool {
    matches!(
        s,
        Status::Done | Status::Cancelled | Status::WaitingYou { .. }
    )
}

fn all_ended(p: &Place) -> bool {
    jobs(p).iter().all(|(_, _, s, _)| ended(s)) && open_effects(p).is_empty()
}

fn open_effects(p: &Place) -> Vec<(JobId, Effect)> {
    Reader::open(&p.db)
        .unwrap()
        .open_effects()
        .unwrap()
        .into_iter()
        .filter_map(|r| r.effect.ok().map(|e| (r.job, e)))
        .collect()
}

fn ledger_keys(p: &Place) -> Vec<String> {
    AppendLog::new(p.ledger.clone()).keys().unwrap()
}

/// 「往前走」用的量：流水帳行數與全部版本號加總。
fn progress_mark(p: &Place) -> (usize, i64) {
    let versions = jobs(p).iter().map(|(.., v)| v).sum();
    (ledger_keys(p).len(), versions)
}

/// 砍下去那一刻：流水帳有了、資料檔還沒記這一格過了（工作還在做那一格）的件數。
fn done_outside_not_recorded(p: &Place) -> usize {
    let keys: BTreeSet<String> = ledger_keys(p).into_iter().collect();
    let status: BTreeMap<JobId, Status> =
        jobs(p).into_iter().map(|(id, _, s, _)| (id, s)).collect();
    let reader = Reader::open(&p.db).unwrap();
    // 鑰匙用格子名：照這件工作凍結的表把序號換成名字。
    let name = |job: JobId, step: usize| match reader.job(job).unwrap() {
        Some(Read::Ok(r)) => r.table.map(|t| t.steps[step].id.clone()),
        _ => None,
    };
    open_effects(p)
        .iter()
        .filter(|(job, e)| match e {
            Effect::Run { step, run, entry } => {
                name(*job, *step).is_some_and(|id| keys.contains(&format!("{job}:{id}:{entry}")))
                    && status.get(job)
                        == Some(&Status::Running {
                            step: *step,
                            run: *run,
                        })
            }
            _ => false,
        })
        .count()
}

/// 起好的 `foreman run`；測試中途丟例外時也一定收掉，不留每 200 毫秒巡一輪、握著寫入權的孤兒行程。
struct Reaped(Child);

impl Drop for Reaped {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

fn spawn_run(p: &Place, n: usize) -> Reaped {
    let out = std::fs::File::create(p.dir.join(format!("run-{n}.out"))).unwrap();
    let err = std::fs::File::create(p.dir.join(format!("run-{n}.err"))).unwrap();
    Command::new(env!("CARGO_BIN_EXE_foreman"))
        .args(["run", "--web-port", "0", "--every", "200", "--ledger"])
        .arg(&p.ledger)
        .arg("--tables")
        .arg(&p.tables)
        .arg("--db")
        .arg(&p.db)
        .env("HOME", &p.dir)
        .env_remove("XDG_DATA_HOME")
        // 這支數的是自己開的那幾批，不讓控制程式多開補答（補答由 tests/prevent_owed.rs 驗）。
        .env("FOREMAN_TEST_NO_ASK", "1")
        .stdout(Stdio::from(out))
        .stderr(Stdio::from(err))
        .spawn()
        .map(Reaped)
        .unwrap()
}

/// 那一次標準輸出的最後一行。
fn summary_line(p: &Place, n: usize) -> String {
    std::fs::read_to_string(p.dir.join(format!("run-{n}.out")))
        .unwrap()
        .lines()
        .last()
        .unwrap_or("")
        .to_string()
}

#[test]
fn killed_sixty_times_every_job_ends_and_nothing_is_done_twice() {
    let seed = std::env::var("FOREMAN_KILL_SEED")
        .ok()
        .and_then(|s| s.parse().ok())
        .unwrap_or_else(|| {
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_secs()
        });
    println!(
        "真的強制砍：起 foreman run、隨機等 0～{MAX_WAIT_MS} 毫秒、kill -9，共 {KILLS} 次（亂數種子 {seed}；FOREMAN_KILL_SEED={seed} 重放同一組間隔）"
    );
    let mut rng = Rng(seed.max(1));
    let p = place();
    let mut batches = 1;
    open_batch(&p, 0);
    let (mut progressed, mut reopened, mut gap_hits) = (0, 0, 0);
    for n in 0..KILLS {
        if all_ended(&p) {
            open_batch(&p, batches);
            batches += 1;
            reopened += 1;
        }
        let before = progress_mark(&p);
        let mut run = spawn_run(&p, n);
        let child = &mut run.0;
        std::thread::sleep(Duration::from_millis(rng.below(MAX_WAIT_MS + 1)));
        child.kill().unwrap();
        let status = child.wait().unwrap();
        assert_eq!(
            status.signal(),
            Some(9),
            "第 {n} 次不是被 kill -9 收掉的（{status}），它自己結束了：{}",
            std::fs::read_to_string(p.dir.join(format!("run-{n}.err"))).unwrap()
        );
        if progress_mark(&p) != before {
            progressed += 1;
        }
        gap_hits += done_outside_not_recorded(&p);
        store_common::wait_lock_released(&p.db);
    }
    println!(
        "  {KILLS} 次都是被 kill -9 收掉的；其中 {progressed} 次那一段有往前走；中途補開過 {reopened} 批；砍在「外面做了、資料檔還沒記」的 {gap_hits} 次"
    );

    // 最後一次不砍：跑到全部結束，再等 3 輪，送 SIGTERM。
    let mut run = spawn_run(&p, KILLS);
    let child = &mut run.0;
    let began = Instant::now();
    while !all_ended(&p) {
        if began.elapsed() > Duration::from_secs(120) {
            let stuck: Vec<String> = jobs(&p)
                .iter()
                .filter(|(_, _, s, _)| !ended(s))
                .map(|(id, t, s, _)| format!("工作 {id}「{t}」：{s:?}"))
                .collect();
            panic!(
                "120 秒還沒全部結束：{stuck:#?}；沒做完的要做的事：{:?}",
                open_effects(&p)
            );
        }
        std::thread::sleep(Duration::from_millis(200));
    }
    let settle = began.elapsed();
    // 固定等：全部結束之後再讓它巡幾輪，證明不會把做完的事重做，等的是不該發生的事，沒有訊號可以等到。
    // 600 毫秒是巡查間隔（--every 200）的 3 倍。機器慢時巡得少，只會看得比較鬆，不會冤枉變紅。
    std::thread::sleep(Duration::from_millis(600));
    let sent = Command::new("kill")
        .args(["-TERM", &child.id().to_string()])
        .status()
        .unwrap();
    assert!(sent.success());
    let until = Instant::now() + Duration::from_secs(5);
    let status = loop {
        if let Some(s) = child.try_wait().unwrap() {
            break s;
        }
        if Instant::now() > until {
            panic!("送 SIGTERM 5 秒還沒結束");
        }
        std::thread::sleep(Duration::from_millis(50));
    };
    let last = summary_line(&p, KILLS);
    assert_eq!(
        status.code(),
        Some(0),
        "最後一次 SIGTERM 要做完那一輪停：{status}"
    );
    assert!(last.starts_with("停了："), "最後一行要是總結：{last}");
    println!(
        "  最後一次不砍、跑到沒事做花 {:.1} 秒，再送 SIGTERM，做完那一輪就停（結束碼 0）；{}",
        settle.as_secs_f64(),
        last.split('；').nth(1).unwrap_or(&last)
    );

    // 每件工作：不是做完，就是照表停在關卡（閘那幾件停在第 2 格）；沒有其他狀態。
    let all = jobs(&p);
    let (mut done, mut gated, mut kids) = (0, 0, 0);
    let mut wrong = Vec::new();
    for (id, title, status, _) in &all {
        if title.starts_with('子') {
            kids += 1;
        }
        match status {
            Status::Done if !title.starts_with('閘') => done += 1,
            Status::WaitingYou {
                step: 1,
                why: Why::Gate,
                ..
            } if title.starts_with('閘') => gated += 1,
            other => wrong.push(format!("工作 {id}「{title}」：{other:?}")),
        }
    }
    println!(
        "  開了 {} 件、子工作 {kids} 件：該做完的 {done} 件都做完、{gated} 件照表停在關卡等你、{} 件因為被砍而停下",
        all.len() - kids,
        wrong.len()
    );
    assert!(wrong.is_empty(), "沒安排要停卻停下的：{wrong:#?}");
    assert_eq!(kids, batches * BIG * KIDS, "每件大工作開 3 件子工作");
    assert_eq!(gated, batches * GATE);
    assert_eq!(done, batches * (LINE + AFTER + BIG + BIG * KIDS));

    // 流水帳每把鑰匙剛好一行；要做的事全部標做完。
    let keys = ledger_keys(&p);
    let mut counts: BTreeMap<&String, usize> = BTreeMap::new();
    for k in &keys {
        *counts.entry(k).or_insert(0) += 1;
    }
    let twice: Vec<_> = counts.iter().filter(|(_, n)| **n != 1).collect();
    assert!(twice.is_empty(), "同一件對外的事做了不只一次：{twice:?}");
    assert_eq!(
        keys.len(),
        batches * KEYS_PER_BATCH,
        "流水帳行數要等於照工作組成算的（{batches} 批 × {KEYS_PER_BATCH}）"
    );
    assert!(open_effects(&p).is_empty(), "還有沒標做完的要做的事");
    println!(
        "  流水帳 {} 行、{} 把鑰匙各一行；要做的事全部標做完",
        keys.len(),
        counts.len()
    );
    // 這支測試守「不做兩次」靠的就是砍在這個縫：一次都沒砍到等於沒驗到。
    // 暫存資料夾放記憶體之後程式跑得快、這個縫變短：本機每 60 次砍裡砍中 5～11 次（6 輪量的；30 次時 3～7 次，
    // 約每百輪一輪是 0 而紅，所以砍 60 次）。
    assert!(
        gap_hits >= 1,
        "{KILLS} 次都沒砍在「外面做了、資料檔還沒記」那一刻，驗不到不做兩次（種子 {seed}）"
    );
    assert!(
        progressed >= MIN_PROGRESS,
        "{KILLS} 次裡只有 {progressed} 次往前走，少於 {MIN_PROGRESS}：砍得太快，驗不到東西（種子 {seed}）"
    );
}
