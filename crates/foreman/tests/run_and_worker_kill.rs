//! 真的 `foreman run` 被強制砍 20 次、工人被整組強制砍 20 次，兩種隨機穿插：每件工作做完或照規則停下；
//! 工人沒被砍過的那一格（不管控制程式被砍幾次）不重做；同一件工作從頭到尾沒有同時兩個 AI、兩個工人。
//!
//! 邊界：真的起編好的執行檔（`--every 100`）、真的 SIGKILL（`Child::kill`）、真的使用者層 systemd、
//! 真的工人與假 AI。工作由測試自己用 `Writer` 開（開完放掉寫入權，`foreman run` 才拿得到）：100 件，
//! 一格 AI 與三格 AI 各半，每格做 2～8 秒，分散在前 30 秒陸續開始（一次全開的話後半段已經沒工作在跑，
//! 砍控制程式就測不到接回）。`foreman run` 起假 AI 時不帶 `--record`，起落紀錄靠題目裡的 `fake: record <檔>`。
//! 砍工人只用整組砍（只砍工人、只砍 AI、凍住在 tests/worker_kill.rs）；挑的是借出了、還在系統名單上、
//! 問得到主程序的（正在收的不算）。控制程式停著時也可能輪到砍工人，測「控制程式停著時工人死掉」；
//! 另外固定 3 次砍完控制程式就趁它停著砍一個工人（不靠亂數剛好撞上）。
//! 每支 `foreman run` 起好之後至少跑 0.2～0.9 秒（同兩次動作的間隔）才砍，讓它來得及巡完重開後第一輪。
//! 最後一次不砍，跑到全部結束、系統名單清空後送 SIGTERM。
//!
//! 查：每次砍控制程式時它都活著、都是被 9 號訊號收掉；每件不是做完、就是工人連續不見 4 次而停下；
//! 控制程式停著時至少砍到 3 個工人；起落紀錄沒有 `clash`、每次執行最多啟動 1 次假 AI；每次動作前看系統名單，同一件工作最多一個工人；
//! 被記成「工人不見了」的執行全是測試砍過的；沒有任何一次重開印「對不上收掉」；工人沒被砍過的工作，
//! 每格剛好一次執行、假 AI 剛好啟動一次；至少 10 支重開的 `foreman run` 印了「接回工人」。
//! 把 `watch.rs` 重開後的核對改成一律對不上，這支會紅（接回 0 支、印「對不上收掉」、沒被砍卻不見）。
//! 亂數這部分不宣稱「拿掉其他某個判斷一定紅」，理由同 tests/worker_kill.rs 檔頭。
//!
//! 亂數種子印在第一行，`FOREMAN_BOTH_KILL_SEED=<種子>` 重放同一組工作長度、開始時間、動作順序與間隔
//! （真的砍在哪一刻每次還是不同）。自己一個暫存資料夾，工人名字開頭從它算；結束時（失敗也一樣）
//! 把自己開頭底下的單位全部強制砍掉。要能用 `systemctl --user`：本機登入就有；GitHub 上由 CI 的
//! 「打開使用者層 systemd」那步打開。
//!
//! 保護不到：控制程式裝成常駐服務、被系統自己重起（之後那條線）；1,000 件與換新版（第 1 關最後一條線）。
#![allow(clippy::unwrap_used, clippy::expect_used)]

mod engine_common;
mod store_common;
mod worker_common;

use engine_common::AI1;
use foreman::cmd_job;
use foreman::cmd_run::runs_dir;
use foreman::store::read::Reader;
use foreman::store::writer::Writer;
use foreman::store::{JobId, ProcId, Read};
use foreman::worker::fake_ai::{RecordEvent, read_record};
use foreman::worker::name::Names;
use foreman::worker::service::{STOP_GRACE, ServiceError, Services, Systemd};
use foreman_core::decide::{MAX_LOST, Status, Why};
use std::collections::{BTreeMap, BTreeSet};
use std::os::unix::process::ExitStatusExt;
use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};
use worker_common::{AI3, Rng, Running, signal_unit, temp_dir, wait_until};

/// 開幾件工作（一格 AI、三格 AI 交錯各半）。
const JOBS: usize = 100;
/// 砍控制程式幾次、砍工人幾次。
const RUN_KILLS: u32 = 20;
const WORKER_KILLS: u32 = 20;
/// 每格 AI 做多久（毫秒，含頭尾）。
const WORK_MS: (u64, u64) = (2_000, 8_000);
/// 每件工作在開好之後幾毫秒內開始（「幾點後才開始」由亂數在這段裡挑）。40 個動作本機約 40 秒做完（整支約 50 秒）；
/// 開始時間拉到 30 秒，最後幾件做到 50 秒以上，動作串在慢的機器上拖長也還有工人可砍。
const SPREAD_MS: u64 = 30_000;
/// 兩次動作之間隔多久（毫秒，含頭尾）。
const GAP_MS: (u64, u64) = (200, 900);
/// 控制程式被砍之後停多久再起（毫秒，含頭尾）。
const DOWN_MS: (u64, u64) = (0, 800);
/// 20 次砍控制程式裡，有幾次固定緊接著在它停著時砍一個工人（算在 20 次砍工人裡）。
/// 光靠亂數，停的時間要剛好比下一個間隔長才砍得到，整支一次都沒有的機率約 2～3%；
/// 「記了借出、控制程式被砍、工人在重開前死掉」只有這條路走得到，所以保證至少這幾次。
const DOWN_PAIRS: usize = 3;
/// 至少幾支重開的 `foreman run` 要印「接回工人」：沒接回就等於沒測到這條要測的事。
const MIN_ADOPTED: usize = 10;
/// 所有等待切成多長一小段：每段先看到了該重起控制程式的時間沒。
const SLICE: Duration = Duration::from_millis(100);
/// 挑不到可砍的工人時最多等多久（超過代表工作太早做完，要調參數不是放寬）。
const PICK_LIMIT: Duration = Duration::from_secs(30);
/// 動作做完之後，等每件工作結束最多多久。
const END_LIMIT: Duration = Duration::from_secs(120);
/// 測試自己問系統時，暫時連不上（`Transport endpoint is not connected`，10 次連跑遇過 1 次）最多重試多久。
/// 控制程式那邊問不到是下一輪再問；測試這邊問不到就停，會把測試弄紅、跟要查的事無關。
const ASK_LIMIT: Duration = Duration::from_secs(5);

/// 一種動作。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Act {
    Run,
    Worker,
    /// 砍控制程式，趁它停著砍一個工人，之後才排重起。
    RunThenWorker,
}

/// 現場：自己的資料夾、資料檔、起落紀錄檔、工人名字的開頭、在跑的那一支 `foreman run`。
struct Stage {
    dir: PathBuf,
    db: PathBuf,
    record: PathBuf,
    names: Names,
    sys: Systemd,
    reader: Reader,
    /// 現在在跑的那一支；`None` 是被砍了、還沒到重起時間。
    current: Option<Running>,
    /// 起過幾支（第 n 支的輸出寫 `run-<n>.out`）。
    started: usize,
    /// 被砍之後什麼時候該重起。
    restart_at: Option<Instant>,
    /// 在跑的那一支是什麼時候起好的。
    up_since: Instant,
}

impl Stage {
    fn new() -> Stage {
        let dir = temp_dir("both");
        let db = dir.join("foreman.db");
        let runs = runs_dir(&db);
        std::fs::create_dir_all(&runs).unwrap();
        std::fs::create_dir_all(dir.join("tables")).unwrap();
        // 名字的組法跟 `foreman run` 一樣從執行資料夾算，不自己拼。
        let names = Names::new(&runs).unwrap();
        println!("  這支測試的工人名字開頭 {}", names.all_prefix());
        // 讀的一方要資料檔已經在；開一次寫入權建好就放掉。
        drop(Writer::open(&db, cmd_job::clock()).unwrap());
        let reader = Reader::open(&db).unwrap();
        Stage {
            record: dir.join("ai.record"),
            dir,
            db,
            names,
            sys: Systemd::default(),
            reader,
            current: None,
            started: 0,
            restart_at: None,
            up_since: Instant::now(),
        }
    }

    /// 開 100 件工作：每格題目兩行，做多久與起落紀錄檔；每件「幾點後才開始」在現在＋0～20 秒。
    /// 回（工作, 幾格）。開完放掉寫入權。
    fn open_all(&self, rng: &mut Rng) -> Vec<(JobId, usize)> {
        let writer = Writer::open(&self.db, cmd_job::clock()).unwrap();
        let h = writer.handle();
        let record = self.record.to_str().unwrap();
        let mut jobs = Vec::new();
        for i in 0..JOBS {
            let (table, steps) = if i % 2 == 0 { (AI1, 1) } else { (AI3, 3) };
            let prompts: Vec<(&str, String)> = ["p/a.md", "p/b.md", "p/c.md"]
                .into_iter()
                .take(steps)
                .map(|p| {
                    let ms = rng.between(WORK_MS.0, WORK_MS.1);
                    (p, format!("fake: work {ms}\nfake: record {record}"))
                })
                .collect();
            let prompts: Vec<(&str, &str)> =
                prompts.iter().map(|(p, t)| (*p, t.as_str())).collect();
            let at = cmd_job::now() + i64::try_from(rng.below(SPREAD_MS)).unwrap();
            let new = worker_common::job(table, &prompts, "控制程式與工人一起砍", Some(at));
            jobs.push((h.open_job(new).unwrap(), steps));
        }
        jobs
    }

    /// 起下一支 `foreman run`，等它印出開場兩行（訊號接好了、真的在巡）。
    fn start_run(&mut self) {
        assert!(self.current.is_none());
        self.started += 1;
        let n = self.started;
        let out = std::fs::File::create(self.out_path(n)).unwrap();
        let err = std::fs::File::create(self.err_path(n)).unwrap();
        let child = Command::new(env!("CARGO_BIN_EXE_foreman"))
            .args(["run", "--every", "100", "--ledger"])
            .arg(self.dir.join("outside.log"))
            .arg("--tables")
            .arg(self.dir.join("tables"))
            .arg("--db")
            .arg(&self.db)
            .stdout(Stdio::from(out))
            .stderr(Stdio::from(err))
            .spawn()
            .unwrap();
        self.current = Some(Running(child));
        self.restart_at = None;
        self.up_since = Instant::now();
        wait_until(
            Duration::from_secs(10),
            "foreman run 印出開場兩行",
            || self.output(n).contains("AI 格子交給工人做"),
        );
    }

    fn out_path(&self, n: usize) -> PathBuf {
        self.dir.join(format!("run-{n}.out"))
    }

    fn err_path(&self, n: usize) -> PathBuf {
        self.dir.join(format!("run-{n}.err"))
    }

    /// 第 n 支 `foreman run` 印的全部（含錯誤輸出）。
    fn output(&self, n: usize) -> String {
        let out = std::fs::read_to_string(self.out_path(n)).unwrap_or_default();
        let err = std::fs::read_to_string(self.err_path(n)).unwrap_or_default();
        format!("{out}{err}")
    }

    /// 到了重起時間、控制程式又停著，就起下一支。
    fn restart_if_due(&mut self) {
        if self.current.is_none() && self.restart_at.is_some_and(|t| Instant::now() >= t) {
            self.start_run();
        }
    }

    /// 睡 `d`，切成 `SLICE` 一小段，每段先看該不該重起控制程式。
    fn nap(&mut self, d: Duration) {
        let end = Instant::now() + d;
        loop {
            self.restart_if_due();
            let now = Instant::now();
            if now >= end {
                return;
            }
            std::thread::sleep(SLICE.min(end - now));
        }
    }

    /// 這支測試還活著的單位（含正在收的）。
    fn alive(&self) -> BTreeSet<String> {
        ask_system("列出工人", || self.sys.alive(&self.names.all_prefix()))
            .into_iter()
            .collect()
    }

    /// 這支測試還有主程序的單位（正在收的不列）。
    fn procs(&self) -> BTreeMap<String, ProcId> {
        ask_system("問工人的主程序", || {
            self.sys.procs(&self.names.all_prefix())
        })
    }

    /// 借出了、單位在系統名單上的執行（工作, 執行編號, 單位）。
    fn lent_alive(&self, alive: &BTreeSet<String>) -> Vec<(JobId, u64, String)> {
        self.reader
            .open_runs()
            .unwrap()
            .into_iter()
            .filter(|r| r.worker.is_some())
            .map(|r| (r.job, r.run, self.names.unit(r.job, r.run)))
            .filter(|(_, _, u)| alive.contains(u))
            .collect()
    }

    fn status_line(&self, job: JobId) -> String {
        match self.reader.job(job).unwrap() {
            Some(Read::Ok(r)) => format!("工作 {job}：{:?}", r.row.job.status),
            other => format!("工作 {job} 讀不出來：{other:?}"),
        }
    }

    fn ended(&self, job: JobId) -> bool {
        match self.reader.job(job).unwrap() {
            Some(Read::Ok(r)) => matches!(
                r.row.job.status,
                Status::Done | Status::Cancelled | Status::WaitingYou { .. }
            ),
            _ => false,
        }
    }
}

impl Drop for Stage {
    fn drop(&mut self) {
        // 先收控制程式，免得它又起工人。
        drop(self.current.take());
        if let Ok(units) = self.sys.alive(&self.names.all_prefix()) {
            for unit in units {
                let _ = self.sys.kill(&unit);
            }
        }
    }
}

/// 砍的過程數到的事。
#[derive(Default)]
struct Tally {
    run_kills: u32,
    /// 砍控制程式的當下有「借出了、單位在名單上」的執行。
    run_kills_with_worker: u32,
    worker_kills: u32,
    /// 控制程式停著時砍到的工人。
    worker_kills_while_down: u32,
    /// 挑中時單位已經不在、不算的。
    skipped: u32,
    /// 砍過的（工作, 執行編號）。
    touched: BTreeSet<(JobId, u64)>,
    /// 同一時間系統名單上同一件工作有兩個以上工人（每次看到記一筆）。
    doubled: Vec<String>,
}

/// 測試自己問系統：問不到就隔 200 毫秒再問，`ASK_LIMIT` 內都問不到才讓測試失敗（訊息寫最後一次的錯）。
fn ask_system<T>(what: &str, mut ask: impl FnMut() -> Result<T, ServiceError>) -> T {
    let began = Instant::now();
    loop {
        match ask() {
            Ok(v) => return v,
            Err(e) if began.elapsed() < ASK_LIMIT => {
                println!("  （{what}暫時問不到，重試：{e}）");
                std::thread::sleep(Duration::from_millis(200));
            }
            Err(e) => panic!("{what}：{ASK_LIMIT:?} 內都問不到系統：{e}"),
        }
    }
}

fn seed() -> u64 {
    std::env::var("FOREMAN_BOTH_KILL_SEED")
        .ok()
        .and_then(|s| s.parse().ok())
        .unwrap_or_else(|| {
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_secs()
        })
}

/// 20 個砍控制程式、20 個砍工人洗牌成一串；其中 `DOWN_PAIRS` 組是「砍控制程式、趁停著砍工人」。
fn plan(rng: &mut Rng) -> Vec<Act> {
    let singles = |n: u32| n as usize - DOWN_PAIRS;
    let mut acts: Vec<Act> = std::iter::repeat_n(Act::Run, singles(RUN_KILLS))
        .chain(std::iter::repeat_n(Act::Worker, singles(WORKER_KILLS)))
        .chain(std::iter::repeat_n(Act::RunThenWorker, DOWN_PAIRS))
        .collect();
    for i in (1..acts.len()).rev() {
        let j = rng.below(i as u64 + 1) as usize;
        acts.swap(i, j);
    }
    acts
}

/// 看一次系統名單：同一件工作有兩個以上工人就記下來。
fn check_doubled(stage: &Stage, jobs: &[(JobId, usize)], tally: &mut Tally) {
    let alive = stage.alive();
    for (job, _) in jobs {
        let prefix = stage.names.job_prefix(*job);
        let units: Vec<&String> = alive.iter().filter(|u| u.starts_with(&prefix)).collect();
        if units.len() > 1 {
            tally.doubled.push(format!("工作 {job}：{units:?}"));
        }
    }
}

/// 砍控制程式：停著的話先等到重起時間、起好再砍，所以每次砍的都是活的。
/// 每支起好之後至少跑 `wait` 才砍：不然剛起來還沒巡完第一輪就被砍，那一支來不及接回工人
/// （寫的時候實測：不等的話 20 支裡常有 5～9 支只活了幾十毫秒）。
fn kill_run(stage: &mut Stage, tally: &mut Tally, wait: Duration, down: Duration) {
    while stage.current.is_none() {
        stage.nap(SLICE);
    }
    let up = stage.up_since.elapsed();
    if up < wait {
        stage.nap(wait - up);
    }
    let with_worker = !stage.lent_alive(&stage.alive()).is_empty();
    let mut running = stage.current.take().unwrap();
    assert!(
        running.0.try_wait().unwrap().is_none(),
        "第 {} 支 foreman run 砍之前就自己結束了：\n{}",
        stage.started,
        stage.output(stage.started)
    );
    let status = running.kill();
    assert_eq!(
        status.signal(),
        Some(9),
        "第 {} 支不是被 SIGKILL 收掉的：{status:?}",
        stage.started
    );
    tally.run_kills += 1;
    tally.run_kills_with_worker += u32::from(with_worker);
    stage.restart_at = Some(Instant::now() + down);
}

/// 可砍的工人：借出了、在名單上、問得到主程序（正在收的不算）。
fn candidates(stage: &Stage) -> Vec<(JobId, u64, String)> {
    let alive = stage.alive();
    let procs = stage.procs();
    stage
        .lent_alive(&alive)
        .into_iter()
        .filter(|(_, _, u)| procs.contains_key(u))
        .collect()
}

/// 砍工人：從可砍的挑一個整組強制砍。挑中時已經不在就另挑。
/// 控制程式被刻意留在停著（沒排重起）時一個都挑不到：那時不會有新工人起來，排重起、改等它起好再挑。
fn kill_worker(stage: &mut Stage, jobs: &[(JobId, usize)], tally: &mut Tally, rng: &mut Rng) {
    let began = Instant::now();
    loop {
        let lent = candidates(stage);
        if lent.is_empty() && stage.current.is_none() && stage.restart_at.is_none() {
            stage.restart_at = Some(Instant::now());
        }
        if !lent.is_empty() {
            let (job, run, unit) = &lent[rng.below(lent.len() as u64) as usize];
            match signal_unit("SIGKILL", unit) {
                Ok(()) => {
                    tally.worker_kills += 1;
                    tally.worker_kills_while_down += u32::from(stage.current.is_none());
                    tally.touched.insert((*job, *run));
                    return;
                }
                Err(why) => {
                    // 問不到系統不能被當成「已經結束」蓋掉：單位還在就讓測試失敗。
                    assert!(
                        !stage.alive().contains(unit),
                        "砍不了還在名單上的工人 {unit}：{why}"
                    );
                    tally.skipped += 1;
                    continue;
                }
            }
        }
        if began.elapsed() > PICK_LIMIT {
            let states: Vec<String> = jobs.iter().map(|(j, _)| stage.status_line(*j)).collect();
            panic!(
                "{PICK_LIMIT:?} 都沒有工人可砍（參數讓工作太早做完）：\n{}",
                states.join("\n")
            );
        }
        stage.nap(SLICE);
    }
}

/// 砍控制程式、趁它停著砍一個工人，之後才排重起。先等到有可砍的工人才砍控制程式。
fn kill_run_then_worker(
    stage: &mut Stage,
    jobs: &[(JobId, usize)],
    tally: &mut Tally,
    pick: &mut Rng,
    (wait, down): (Duration, Duration),
) {
    // 先讓控制程式跑滿 `wait`，再確認有可砍的工人，確認完馬上砍：
    // 順序反過來的話，等那 0.2～0.9 秒裡唯一可砍的工人可能剛好做完，這一組就砍不到停著那段。
    while stage.current.is_none() {
        stage.nap(SLICE);
    }
    let up = stage.up_since.elapsed();
    if up < wait {
        stage.nap(wait - up);
    }
    let began = Instant::now();
    while candidates(stage).is_empty() {
        assert!(
            began.elapsed() < PICK_LIMIT,
            "{PICK_LIMIT:?} 都沒有工人可砍（參數讓工作太早做完）"
        );
        stage.nap(SLICE);
    }
    kill_run(stage, tally, Duration::ZERO, down);
    // 不排重起：停著的這段只有砍工人。
    stage.restart_at = None;
    kill_worker(stage, jobs, tally, pick);
    if stage.current.is_none() && stage.restart_at.is_none() {
        stage.restart_at = Some(Instant::now() + down);
    }
}

#[test]
fn run_and_workers_killed_twenty_times_each() {
    let seed = seed();
    println!(
        "真的砍控制程式與工人各 {RUN_KILLS} 次（亂數種子 {seed}；FOREMAN_BOTH_KILL_SEED={seed} 重放）"
    );
    let began = Instant::now();
    let mut stage = Stage::new();
    let mut rng = Rng(seed.max(1));
    // 挑哪個工人另一串亂數：名單長短每次不同，不讓它打亂工作長度、順序與間隔。
    let mut pick_rng = Rng((seed ^ 0x9e37_79b9_7f4a_7c15).max(1));
    let jobs = stage.open_all(&mut rng);
    let acts = plan(&mut rng);
    let mut tally = Tally::default();
    stage.start_run();
    for act in acts {
        check_doubled(&stage, &jobs, &mut tally);
        match act {
            Act::Run => {
                let wait = Duration::from_millis(rng.between(GAP_MS.0, GAP_MS.1));
                let down = Duration::from_millis(rng.between(DOWN_MS.0, DOWN_MS.1));
                kill_run(&mut stage, &mut tally, wait, down);
            }
            Act::Worker => kill_worker(&mut stage, &jobs, &mut tally, &mut pick_rng),
            Act::RunThenWorker => {
                let wait = Duration::from_millis(rng.between(GAP_MS.0, GAP_MS.1));
                let down = Duration::from_millis(rng.between(DOWN_MS.0, DOWN_MS.1));
                kill_run_then_worker(&mut stage, &jobs, &mut tally, &mut pick_rng, (wait, down));
            }
        }
        let gap = Duration::from_millis(rng.between(GAP_MS.0, GAP_MS.1));
        stage.nap(gap);
    }
    // 最後一次不砍：控制程式還停著就等它重起，之後一直跑到每件都結束。
    while stage.current.is_none() {
        stage.nap(SLICE);
    }
    let ending = Instant::now();
    while !jobs.iter().all(|(j, _)| stage.ended(*j)) {
        if ending.elapsed() > END_LIMIT {
            let stuck: Vec<String> = jobs
                .iter()
                .filter(|(j, _)| !stage.ended(*j))
                .map(|(j, _)| stage.status_line(*j))
                .collect();
            panic!("砍完 {END_LIMIT:?} 還有工作沒結束：\n{}", stuck.join("\n"));
        }
        let gone = stage.current.as_mut().unwrap().0.try_wait().unwrap();
        assert!(
            gone.is_none(),
            "最後一支 foreman run 自己結束了（{gone:?}）：\n{}",
            stage.output(stage.started)
        );
        check_doubled(&stage, &jobs, &mut tally);
        stage.nap(Duration::from_millis(500));
    }
    // 被砍的工人系統 1 秒內收完；最慢是正在收的要等系統的寬限，多 5 秒給系統與巡查的延遲。
    let draining = Instant::now();
    while !stage.alive().is_empty() && draining.elapsed() < STOP_GRACE + Duration::from_secs(5) {
        stage.nap(Duration::from_millis(200));
    }
    let left = stage.alive();
    let last = stage.started;
    let status = stage.current.take().unwrap().stop();

    // 先印表，失敗時看得到數字。
    let (mut adopted_runs, mut mismatched) = (0, Vec::new());
    for n in 2..=last {
        let out = stage.output(n);
        adopted_runs += usize::from(out.contains("接回工人"));
        if out.contains("對不上收掉") {
            mismatched.push(format!("第 {n} 支：\n{out}"));
        }
    }
    let records = read_record(&stage.record).unwrap();
    let clashes: Vec<_> = records
        .iter()
        .filter(|e| e.event == RecordEvent::Clash)
        .collect();
    let mut starts: BTreeMap<(JobId, u64), usize> = BTreeMap::new();
    for e in records.iter().filter(|e| e.event == RecordEvent::Start) {
        *starts.entry((e.job, e.run)).or_default() += 1;
    }
    let started_twice: Vec<_> = starts.iter().filter(|(_, n)| **n > 1).collect();
    let start_total: usize = starts.values().sum();
    let touched_jobs: BTreeSet<JobId> = tally.touched.iter().map(|(j, _)| *j).collect();
    let (mut done, mut lost_out, mut other_stop, mut still) = (0, 0, Vec::new(), Vec::new());
    let (mut untouched_lost, mut redone) = (Vec::new(), Vec::new());
    for (job, steps) in &jobs {
        let Some(Read::Ok(r)) = stage.reader.job(*job).unwrap() else {
            panic!("工作 {job} 讀不出來");
        };
        match &r.row.job.status {
            Status::Done => done += 1,
            Status::WaitingYou {
                why: Why::Broken { .. },
                ..
            } if r.row.job.lost.values().any(|n| *n > MAX_LOST) => lost_out += 1,
            Status::Running { .. } => still.push(format!("工作 {job}：{:?}", r.row.job.status)),
            other => other_stop.push(format!("工作 {job}：{other:?}")),
        }
        let runs = stage.reader.runs(*job).unwrap();
        for run in &runs {
            if run.result.as_deref() == Some("lost") && !tally.touched.contains(&(*job, run.run)) {
                untouched_lost.push(format!("工作 {job} 執行 {}", run.run));
            }
        }
        if !touched_jobs.contains(job) {
            let ai_starts: usize = starts
                .iter()
                .filter(|((j, _), _)| j == job)
                .map(|(_, n)| n)
                .sum();
            if runs.len() != *steps || ai_starts != *steps {
                redone.push(format!(
                    "工作 {job}：{steps} 格，執行 {} 次、假 AI 啟動 {ai_starts} 次",
                    runs.len()
                ));
            }
        }
    }
    println!(
        "  開了 {} 件：一格 AI {} 件、三格 AI {} 件",
        jobs.len(),
        jobs.iter().filter(|(_, s)| *s == 1).count(),
        jobs.iter().filter(|(_, s)| *s == 3).count()
    );
    println!(
        "  砍控制程式 {} 次（當下有工人在跑 {} 次）；重開後印「接回工人」{adopted_runs} 次、「對不上收掉」{} 次",
        tally.run_kills,
        tally.run_kills_with_worker,
        mismatched.len()
    );
    println!(
        "  砍工人 {} 次（控制程式停著時砍到 {} 次）；另有 {} 次挑中時已經結束，不算、另挑",
        tally.worker_kills, tally.worker_kills_while_down, tally.skipped
    );
    println!(
        "  每件結果：做完 {done}、工人連續不見 {} 次而停下 {lost_out}、其他停下 {}、還寫著在跑 {}",
        MAX_LOST + 1,
        other_stop.len(),
        still.len()
    );
    println!(
        "  同時兩個 AI：{} 次；同時兩個工人：{} 次；結束時還活著的工人：{} 個",
        clashes.len(),
        tally.doubled.len(),
        left.len()
    );
    println!(
        "  沒被砍工人卻重做的格子：{}；沒被砍過的工作，每格假 AI 只啟動 1 次：{}",
        redone.len(),
        if redone.is_empty() { "是" } else { "否" }
    );
    println!(
        "  起了 {last} 支 foreman run；假 AI 共啟動 {start_total} 次；沒被砍卻被當成不見的執行 {} 筆；共 {} 秒",
        untouched_lost.len(),
        began.elapsed().as_secs()
    );

    assert_eq!(status.code(), Some(0), "最後一支收到 SIGTERM 沒有正常結束");
    assert_eq!(tally.run_kills, RUN_KILLS);
    assert_eq!(tally.worker_kills, WORKER_KILLS);
    assert!(
        tally.worker_kills_while_down >= DOWN_PAIRS as u32,
        "控制程式停著時只砍到 {} 個工人（至少要 {DOWN_PAIRS}）",
        tally.worker_kills_while_down
    );
    assert!(still.is_empty(), "還寫著在跑：\n{}", still.join("\n"));
    assert!(
        other_stop.is_empty(),
        "有不是「工人連續不見 {} 次」的停下：\n{}",
        MAX_LOST + 1,
        other_stop.join("\n")
    );
    assert!(clashes.is_empty(), "同一件工作同時跑了兩個 AI：{clashes:?}");
    assert!(
        started_twice.is_empty(),
        "同一次執行啟動了兩次以上假 AI：{started_twice:?}"
    );
    assert!(
        start_total >= JOBS,
        "假 AI 只啟動了 {start_total} 次，起落紀錄沒接上"
    );
    assert!(
        tally.doubled.is_empty(),
        "同一件工作同時有兩個工人：\n{}",
        tally.doubled.join("\n")
    );
    assert!(left.is_empty(), "結束時還有這支測試的工人活著：{left:?}");
    assert!(
        untouched_lost.is_empty(),
        "沒被砍的執行被當成工人不見了：{untouched_lost:?}"
    );
    assert!(
        mismatched.is_empty(),
        "重開後把自己的工人認成對不上：\n{}",
        mismatched.join("\n")
    );
    assert!(
        redone.is_empty(),
        "工人沒被砍卻重做了：\n{}",
        redone.join("\n")
    );
    assert!(
        adopted_runs >= MIN_ADOPTED,
        "只有 {adopted_runs} 支重開的 foreman run 接回工人（至少要 {MIN_ADOPTED}），沒測到接回"
    );
}
