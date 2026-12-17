//! 真的經過系統亂砍、凍住工人：每件工作照樣做完或照規則停下，同一件工作從頭到尾沒有同時跑兩個 AI。
//! 另外兩個固定劇本守最容易出事的兩個時機：換了執行編號、舊工人還在收；工人卡住被請收、系統還在收的那 10 秒。
//!
//! 邊界：系統（使用者層 systemd）、工人程式、假 AI（`foreman fake-ai --record`）、資料檔、正式的巡查（`Engine`
//! 裡的 `Watcher<Systemd>`）、時鐘、訊號都是真的；巡查由測試每 50 毫秒叫一輪（不是另寫一份假的）。
//! 時間縮短：回報 100 毫秒一次、3.2 秒沒回報算卡住、兩輪隔 2.56 秒算補課（為什麼是這兩個數見 `Rig::new`）；「請收之後多久還活著就強制砍」
//! 留正式的 30 秒，要比系統自己的 `STOP_GRACE` 長，劇本二測的才是「正在收算活著」。
//! 工人資料夾（回報檔放的地方）放在記憶體檔案系統（`$XDG_RUNTIME_DIR` 底下），回報不碰磁碟：機器上別的程式大量寫磁碟時，
//! 寫一次回報可能卡十幾秒，3.2 秒期限一定撐不住；資料檔、AI 做事的資料夾照舊在磁碟。過了就刪，沒過留著，位置開場印。
//! 每支測試自己一個暫存資料夾，工人名字開頭從它算，三支同時跑不撞名；亂砍與收尾都只碰自己開頭的，
//! 結束時（失敗也一樣）把自己開頭底下的全部強制砍掉。按 Ctrl-C 中斷時收不到，見 README「工人」一節。
//! 要能用 `systemctl --user`：本機登入就有；GitHub 上由 CI 的「打開使用者層 systemd」那步打開。
//!
//! 亂砍的種子印在第一行，`FOREMAN_WORKER_KILL_SEED=<種子>` 重放同一組選擇與間隔（真的撞在哪一刻每次不同）。
//! 亂砍不宣稱「拿掉某個判斷會紅」：被強制殺掉的工人系統 1 秒內就整組收完，剛好撞上的機會太小；
//! 拿掉判斷一定紅的是兩個劇本（拿掉 `watch.rs` `try_start` 第 4 步劇本一紅；`service.rs` `parse_alive`
//! 把 `deactivating` 改成不算活著劇本二紅）。
//!
//! 保護不到：控制程式自己被砍、重啟後接回還在跑的工人（固定劇本在 tests/run_restart.rs，
//! 跟砍工人混著隨機砍在 tests/run_and_worker_kill.rs）；
//! AI 自己用系統指令另開、跑到工人外面的程序。
#![allow(clippy::unwrap_used, clippy::expect_used)]

mod engine_common;
mod store_common;
mod worker_common;

use engine_common::AI1;
use foreman::cmd_job;
use foreman::engine::Engine;
use foreman::engine::outside::AppendLog;
use foreman::store::read::Reader;
use foreman::store::writer::{Handle, Writer};
use foreman::store::{Actor, JobId, Millis, NewJob, Read, RunRow};
use foreman::worker::fake_ai::{RecordEntry, RecordEvent, read_record};
use foreman::worker::message::{STEPS_FILE, read_beat, run_dir};
use foreman::worker::name::Names;
use foreman::worker::service::{STOP_GRACE, Services, Systemd};
use foreman::worker::watch::{self, Config, Watcher};
use foreman_core::decide::{Event, MAX_LOST, Status, Why};
use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};
use store_common::{send, temp_dir};
use worker_common::{AI3, Rng, ask_system, signal_unit};

/// 巡查一輪最少隔多久。正式是每秒一輪；縮到 50 毫秒，回報 100 毫秒才看得出差別。
/// 要比補課門檻（2.56 秒）短很多，不然每一輪都是補課、永遠不判過期。
const ROUND: Duration = Duration::from_millis(50);
/// 亂砍：一批幾件、砍幾次、凍住幾次。
const JOBS: usize = 30;
const KILLS: u32 = 30;
const FREEZES: u32 = 10;
/// 砍手兩次動作之間隔多久（毫秒，含頭尾）。比一格 AI 最短的 100 毫秒短，砍得到做到一半的；
/// 40 次動作本機約 2 秒做完。間隔放長只會讓測試變慢，不影響查的東西。
const GAP_MS: (u64, u64) = (20, 80);

/// 劇本用的題目：不理客氣的結束要求、做 60 秒（短了 AI 會在 `STOP_GRACE` 內自己交完走掉）。
const STUBBORN: &str = "fake: ignore-term\nfake: work 60000";

/// 一件開出來就開始走的工作；`prompts` 是每個題目檔的內容。
fn job(table: &str, prompts: &[(&str, &str)]) -> NewJob {
    worker_common::job(table, prompts, "真的砍工人", None)
}

/// 一支測試的現場：自己的資料夾、資料檔、正式的巡查（裡面是看著真系統的 `Watcher`）。
/// 結束時（失敗也一樣）把自己名字開頭底下的單位全部強制砍掉。
struct Rig {
    db: PathBuf,
    runs: PathBuf,
    /// 工人資料夾所在的記憶體資料夾；測試過了就刪，沒過留著（開場印了 `runs` 的位置）。
    mem: PathBuf,
    record: PathBuf,
    names: Names,
    sys: Systemd,
    _writer: Writer,
    h: Handle,
    engine: Engine<Handle, Watcher<Systemd>, AppendLog>,
    /// 每一輪 `Watcher` 報告加起來。
    total: watch::Report,
    /// 巡查遇到的錯（同一句只留一次）。
    errors: BTreeSet<String>,
    /// 每一輪報告裡的借出、判過期、判不見，照順序接起來（誤收時印經過用）。
    lent: Vec<watch::Mark>,
    expired: Vec<watch::Mark>,
    gone: Vec<watch::Mark>,
    rounds: u32,
    longest: Duration,
    spent: Duration,
}

impl Rig {
    fn new(name: &str) -> Rig {
        // 工人資料夾放記憶體：回報檔不碰磁碟（原因見下面租約那段）。資料檔留在磁碟，控制程式被拖慢時的補課照樣考得到。
        // 先建記憶體這份：環境不對在這裡就紅，不會先在磁碟留一個空資料夾。
        let mem = mem_dir(&format!("worker-kill-{name}"));
        let dir = temp_dir(&format!("worker-kill-{name}"));
        let (db, runs) = (dir.join("foreman.db"), mem.join("runs"));
        std::fs::create_dir_all(&runs).unwrap();
        let record = dir.join("record.txt");
        let exe = env!("CARGO_BIN_EXE_foreman");
        let mut config = Config::new(
            runs.clone(),
            dir.join("work"),
            vec![exe.into(), "worker".into()],
            vec![
                exe.to_string(),
                "fake-ai".to_string(),
                "--record".to_string(),
                record.to_string_lossy().into_owned(),
            ],
        );
        config.beat_every = Duration::from_millis(100);
        // 租約（多久沒回報算卡住）3.2 秒。原本 0.5 秒，機器忙時會把還在做事的工人誤收：
        // 同一顆磁碟上別的程式大量寫入時，工人寫回報檔會被檔案系統拖住，期間一次都寫不出來。
        // 量法：整套測試限 2 核連跑 10 輪、同時另外一直單跑三支砍工人的測試（負載 7～29），
        // 共 21 次、收到 21 行工人自己記的「回報晚了」（`worker-steps.log`），全部晚在寫檔、沒有晚在睡醒，
        // 最長 1.57 秒；旁邊反覆寫 3 GB 大檔時，寫一次回報最長被拖 0.80 秒。
        // 照「量到的最長 × 2」是 3.14 秒，取 3.2 秒。這超過寫這支測試時定的 2 秒上限，有人看過同意放寬；
        // 機器更忙還紅時不要再往上加，先看失敗訊息印的經過，是不是又一種原因。
        // 正式是 60 秒，3.2 秒照樣驗得到「工人卡住會被收掉」；代價是這支測試從約 10.7 秒變約 13.4 秒。
        // 3.2 秒還是扛不住整台磁碟塞住：旁邊寫 4 GB 大檔時，工人寫一次回報（寫暫存檔、`sync_all`、改名）
        // 最久卡 12.3 秒（不 `sync_all` 也卡 5.8 秒，所以只拿掉 `sync_all` 不夠）；寫在記憶體檔案系統最久 1 毫秒。
        // 所以工人資料夾（回報檔放的地方）放記憶體、期限不再加；這支測試因此不考「工人遇到磁碟卡住撐不撐得過期限」，
        // 那一段正式靠 60 秒期限扛。還紅時先看失敗訊息裡「寫到一半的暫存檔」那行：有，工人是卡在寫回報。
        config.lease = Duration::from_millis(3200);
        // 補課門檻跟著放到租約的 0.8 倍（原本 0.4 / 0.5）：某一輪拖慢時只續期、不判過期。
        config.away_grace = Duration::from_millis(2560);
        // 「請收之後多久還活著就強制砍」不縮：要比系統自己的寬限長，系統才一定先收完。
        assert!(config.stop_deadline > STOP_GRACE);
        // 補課的門檻要比租約短，某一輪拖慢時才只續期、不把健康的工人判過期。
        assert!(config.away_grace < config.lease);
        let writer = Writer::open(&db, cmd_job::clock()).unwrap();
        let h = writer.handle();
        let sys = Systemd::default();
        let watcher =
            Watcher::new(h.clone(), Reader::open(&db).unwrap(), sys.clone(), config).unwrap();
        let names = watcher.names().clone();
        println!(
            "{name}：這支測試的工人名字開頭 {}；工人資料夾 {}（沒過時留著）",
            names.all_prefix(),
            runs.display()
        );
        let engine = Engine::new(
            h.clone(),
            Reader::open(&db).unwrap(),
            watcher,
            AppendLog::new(dir.join("outside.log")),
            dir.join("tables"),
        );
        Rig {
            db,
            runs,
            mem,
            record,
            names,
            sys,
            _writer: writer,
            h,
            engine,
            total: watch::Report::default(),
            errors: BTreeSet::new(),
            lent: Vec::new(),
            expired: Vec::new(),
            gone: Vec::new(),
            rounds: 0,
            longest: Duration::ZERO,
            spent: Duration::ZERO,
        }
    }

    fn open(&self, new: NewJob) -> JobId {
        self.h.open_job(new).unwrap()
    }

    /// 巡一輪（正式的巡查，用真的時間），把這一輪的報告加進累計，之後補睡到 `ROUND`。
    fn round(&mut self) {
        let began = Instant::now();
        self.engine.tick(cmd_job::now()).unwrap();
        let took = began.elapsed();
        let last = self.engine.hand().last().clone();
        add(&mut self.total, &last);
        self.lent.extend(last.lent);
        self.expired.extend(last.expired);
        self.gone.extend(last.gone);
        self.errors.extend(last.errors);
        self.rounds += 1;
        self.spent += took;
        self.longest = self.longest.max(took);
        std::thread::sleep(ROUND.saturating_sub(took));
    }

    /// 這支測試還活著的單位（含正在收的）。
    fn alive(&self) -> Vec<String> {
        ask_system("列出工人", || self.sys.alive(&self.names.all_prefix()))
    }

    fn unit(&self, job: JobId, run: u64) -> String {
        self.names.unit(job, run)
    }

    fn records(&self) -> Vec<RecordEntry> {
        read_record(&self.record).unwrap()
    }

    /// 紀錄裡這次執行 `start` 那一行。
    fn started(&self, job: JobId, run: u64) -> Option<RecordEntry> {
        started_in(&self.records(), job, run)
    }

    fn clashes(&self) -> Vec<RecordEntry> {
        self.records()
            .into_iter()
            .filter(|e| e.event == RecordEvent::Clash)
            .collect()
    }

    fn status(&self, job: JobId) -> Status {
        match Reader::open(&self.db).unwrap().job(job).unwrap().unwrap() {
            Read::Ok(r) => r.row.job.status,
            Read::Unreadable(u) => panic!("工作 {job} 讀不出來：{}", u.error),
        }
    }

    /// 現在在跑的執行編號。
    fn running(&self, job: JobId) -> u64 {
        match self.status(job) {
            Status::Running { run, .. } => run,
            other => panic!("工作 {job} 應該在跑：{other:?}"),
        }
    }

    /// 一直巡到 `check` 成立；`limit` 內不成立就失敗，訊息寫等的是什麼。
    fn round_until(&mut self, limit: Duration, what: &str, mut check: impl FnMut(&Rig) -> bool) {
        let began = Instant::now();
        while !check(self) {
            assert!(began.elapsed() < limit, "巡了 {limit:?} 還沒等到：{what}");
            self.round();
        }
    }
}

impl Drop for Rig {
    fn drop(&mut self) {
        if let Ok(units) = self.sys.alive(&self.names.all_prefix()) {
            for unit in units {
                let _ = self.sys.kill(&unit);
            }
        }
        // 過了就刪，不在記憶體裡越積越多；沒過留著查（開場那行印了位置）。
        // 劇本結束時工人可能還在寫最後一筆，刪不乾淨就隔 0.2 秒再刪一次。
        if !std::thread::panicking() && std::fs::remove_dir_all(&self.mem).is_err() {
            std::thread::sleep(Duration::from_millis(200));
            let _ = std::fs::remove_dir_all(&self.mem);
        }
    }
}

/// 放工人資料夾的記憶體資料夾，在 `$XDG_RUNTIME_DIR` 底下（使用者層 systemd 本來就要它，CI 那步也設了）。
/// 不在記憶體檔案系統上就直接紅：退回磁碟的話，回報又會被磁碟拖住、健康的工人被誤收。
fn mem_dir(test: &str) -> PathBuf {
    let root = PathBuf::from(std::env::var_os("XDG_RUNTIME_DIR").expect(
        "沒設 XDG_RUNTIME_DIR：找不到記憶體檔案系統放工人資料夾；本機要用登入的使用者跑（會有 /run/user/<編號>），\
         GitHub 上由 CI 那步設好",
    ));
    let fs = fs_type(&root);
    assert_eq!(
        fs.as_deref(),
        Some("tmpfs"),
        "XDG_RUNTIME_DIR {} 不是記憶體檔案系統（是 {fs:?}）：工人資料夾放在磁碟上，磁碟被別的程式塞住時\
         回報寫不出去、健康的工人會被誤收；請改指到 tmpfs（例如 /run/user/<編號>）",
        root.display()
    );
    let dir = root.join(format!("foreman-{}-{test}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

/// `path` 所在檔案系統的種類（`/proc/self/mounts` 第三欄），找不到回 `None`。
/// 先 `canonicalize`，再挑掛載點是它上層的、路徑最長的那個；用 `Path::starts_with` 一層層比，不照字串比
/// （`/run/user/1000` 不算在 `/run/user/10` 底下）。掛載點裡的空白在這個檔裡寫成 `\040`；只解空白，tab、反斜線等其他轉義不解（會退到上層掛載的類型，結果是誤紅、不會誤過）。
fn fs_type(path: &Path) -> Option<String> {
    let path = path.canonicalize().ok()?;
    let mounts = std::fs::read_to_string("/proc/self/mounts").ok()?;
    let mut best: Option<(usize, String)> = None;
    for line in mounts.lines() {
        let mut cols = line.split_whitespace();
        let (Some(_dev), Some(point), Some(kind)) = (cols.next(), cols.next(), cols.next()) else {
            continue;
        };
        let point = PathBuf::from(point.replace("\\040", " "));
        if path.starts_with(&point) {
            let depth = point.components().count();
            if best.as_ref().is_none_or(|(d, _)| depth >= *d) {
                best = Some((depth, kind.to_string()));
            }
        }
    }
    best.map(|(_, kind)| kind)
}

/// 報告的數字欄位加起來。
fn add(total: &mut watch::Report, r: &watch::Report) {
    total.results += r.results;
    total.beats += r.beats;
    total.lost += r.lost;
    total.started += r.started;
    total.not_yet += r.not_yet;
    total.stop_asked += r.stop_asked;
    total.killed += r.killed;
    total.stuck += r.stuck;
    total.lease_expired_alive += r.lease_expired_alive;
    total.rejected_open += r.rejected_open;
    total.unreachable |= r.unreachable;
    for j in &r.unreadable {
        if !total.unreadable.contains(j) {
            total.unreadable.push(*j);
        }
    }
}

fn started_in(records: &[RecordEntry], job: JobId, run: u64) -> Option<RecordEntry> {
    records
        .iter()
        .find(|e| e.event == RecordEvent::Start && e.job == job && e.run == run)
        .cloned()
}

/// 這個程序現在屬於這個單位：`/proc/<pid>/cgroup` 最後一段是單位名。讀不到（程序已經不在）算否。
/// 對程序送任何訊號之前都先過它，不會砍錯人。
fn owns(pid: u32, unit: &str) -> bool {
    std::fs::read_to_string(format!("/proc/{pid}/cgroup"))
        .is_ok_and(|text| text.lines().any(|l| l.rsplit('/').next() == Some(unit)))
}

/// 工人主程序的程序編號；單位不在時系統印 0，問不到也回 0。
fn main_pid(unit: &str) -> u32 {
    Command::new("systemctl")
        .args(["--user", "show", "-p", "MainPID", "--value", unit])
        .stderr(Stdio::null())
        .output()
        .ok()
        .and_then(|o| String::from_utf8_lossy(&o.stdout).trim().parse().ok())
        .unwrap_or(0)
}

/// 叫系統的 `kill` 對一個程序送訊號（repo 不寫 `unsafe`、不為此加套件）。送成功回真。
/// 0、1 這種會打到一整組或 init 的編號一律不送。
fn signal(sig: &str, pid: u32) -> bool {
    if pid <= 1 {
        return false;
    }
    Command::new("kill")
        .args([sig, &pid.to_string()])
        .stderr(Stdio::null())
        .status()
        .is_ok_and(|s| s.success())
}

fn seed() -> u64 {
    std::env::var("FOREMAN_WORKER_KILL_SEED")
        .ok()
        .and_then(|s| s.parse().ok())
        .unwrap_or_else(|| {
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_secs()
        })
}

/// 砍手做過的事。
#[derive(Default)]
struct Tally {
    /// 整組砍、只砍工人、只砍 AI。
    kills: [u32; 3],
    freezes: u32,
    /// 挑中時已經結束、沒送或送了沒成的。
    skipped: u32,
    /// 送出去算數的（工作, 執行編號）。
    touched: BTreeSet<(JobId, u64)>,
    /// 砍手對每一筆真的送出去過的（不管系統回成功還是失敗）：送了什麼、系統怎麼回、送之前與送完單位在不在名單上。
    /// 挑中時已經不在名單上、沒送的不記。誤收時印出來，分得出「砍手其實砍到、卻沒記成碰過」。
    tried: BTreeMap<(JobId, u64), Vec<String>>,
}

impl Tally {
    fn killed(&self) -> u32 {
        self.kills.iter().sum()
    }

    fn full(&self) -> bool {
        self.killed() >= KILLS && self.freezes >= FREEZES
    }
}

/// 主執行緒不管怎麼離開（含 panic）都先舉起停止旗標，砍手看到就收手，`thread::scope` 才等得到它。
struct RaiseOnDrop<'a>(&'a AtomicBool);

impl Drop for RaiseOnDrop<'_> {
    fn drop(&mut self) {
        self.0.store(true, Ordering::SeqCst);
    }
}

/// 砍手：每隔亂數間隔，從「借出了、單位還在名單上」的執行挑一筆，凍住或砍掉，直到砍滿、凍滿或被叫停。
fn hit_man(
    db: &Path,
    names: &Names,
    record: &Path,
    seed: u64,
    tally: &Mutex<Tally>,
    stop: &AtomicBool,
) {
    let reader = Reader::open(db).unwrap();
    let sys = Systemd::default();
    let mut rng = Rng(seed.max(1));
    while !stop.load(Ordering::SeqCst) && !tally.lock().unwrap().full() {
        let gap = GAP_MS.0 + rng.below(GAP_MS.1 - GAP_MS.0 + 1);
        std::thread::sleep(Duration::from_millis(gap));
        let alive: BTreeSet<String> = ask_system("列出工人", || sys.alive(&names.all_prefix()))
            .into_iter()
            .collect();
        let lent: Vec<(JobId, u64, String)> = reader
            .open_runs()
            .unwrap()
            .into_iter()
            .filter(|r| r.worker.is_some())
            .map(|r| (r.job, r.run, names.unit(r.job, r.run)))
            .filter(|(_, _, u)| alive.contains(u))
            .collect();
        if lent.is_empty() {
            continue;
        }
        let pick = rng.below(lent.len() as u64) as usize;
        let (job, run, unit) = &lent[pick];
        let (kills_left, freezes_left) = {
            let t = tally.lock().unwrap();
            (
                KILLS.saturating_sub(t.killed()),
                FREEZES.saturating_sub(t.freezes),
            )
        };
        let freeze = rng.below(u64::from(kills_left + freezes_left)) < u64::from(freezes_left);
        let how = rng.below(3) as usize;
        let at = cmd_job::now();
        // 回：送出去算數了沒、算哪一種（凍住是 None）、這次真的送出去時記一句（沒送是 None）。
        let unit_signal = |sig: &str| match signal_unit(sig, unit) {
            Ok(()) => (true, Some(format!("整組送 {sig}：成功"))),
            Err(e) => (false, Some(format!("整組送 {sig}：系統回失敗（{e}）"))),
        };
        let pid_signal = |who: &str, pid: u32| {
            if pid == 0 || !owns(pid, unit) {
                return (false, None);
            }
            let ok = signal("-KILL", pid);
            let said = if ok { "成功" } else { "kill 回失敗" };
            (ok, Some(format!("對{who}（程序 {pid}）送 SIGKILL：{said}")))
        };
        let ((sent, note), kind) = if freeze {
            (unit_signal("SIGSTOP"), None)
        } else {
            match how {
                1 => (pid_signal("工人", main_pid(unit)), Some(1)),
                2 => match started_in(&read_record(record).unwrap(), *job, *run) {
                    Some(e) => (pid_signal(" AI", e.pid), Some(2)),
                    // AI 還沒開始：改成整組砍。
                    None => (unit_signal("SIGKILL"), Some(0)),
                },
                _ => (unit_signal("SIGKILL"), Some(0)),
            }
        };
        let after = sys
            .alive(&names.all_prefix())
            .map(|a| {
                if a.contains(unit) {
                    "還在"
                } else {
                    "不在了"
                }
            })
            .unwrap_or("問不到");
        let mut t = tally.lock().unwrap();
        if let Some(note) = note {
            t.tried
                .entry((*job, *run))
                .or_default()
                .push(format!("{at} {note}；送完名單上{after}"));
        }
        if !sent {
            t.skipped += 1;
            continue;
        }
        match kind {
            None => t.freezes += 1,
            Some(k) => t.kills[k] += 1,
        }
        t.touched.insert((*job, *run));
    }
}

#[test]
fn random_kills_never_run_two_ais() {
    let seed = seed();
    println!(
        "真的亂砍工人（亂數種子 {seed}；FOREMAN_WORKER_KILL_SEED={seed} 重放同一組選擇與間隔）"
    );
    let mut rig = Rig::new("random");
    let prompts = [
        ("p/a.md", "fake: work 100"),
        ("p/b.md", "fake: work 200"),
        ("p/c.md", "fake: work 300"),
    ];
    let mut jobs: Vec<JobId> = Vec::new();
    let mut batches = 0;
    let mut open_batch = |rig: &Rig, jobs: &mut Vec<JobId>| {
        for _ in 0..JOBS {
            jobs.push(rig.open(job(AI3, &prompts)));
        }
        batches += 1;
    };
    open_batch(&rig, &mut jobs);
    let tally = Mutex::new(Tally::default());
    let stop = AtomicBool::new(false);
    let (db, names, record) = (rig.db.clone(), rig.names.clone(), rig.record.clone());
    std::thread::scope(|s| {
        let man = s.spawn(|| hit_man(&db, &names, &record, seed, &tally, &stop));
        // 守衛建在閉包裡：panic 時先舉旗、scope 才等得到砍手。
        let _raise = RaiseOnDrop(&stop);
        let began = Instant::now();
        while !man.is_finished() {
            // 本機約 2 秒就砍滿；120 秒只是卡住時停得下來（例如工人一直起不來、挑不到可砍的）。
            assert!(
                began.elapsed() < Duration::from_secs(120),
                "120 秒還沒砍滿 {KILLS} 次、凍滿 {FREEZES} 次"
            );
            rig.round();
            if jobs.iter().all(|j| ended(&rig.status(*j))) {
                open_batch(&rig, &mut jobs);
            }
        }
    });
    // 砍滿之後繼續巡：每件都結束，再等到系統裡這支測試的工人都收完。
    let began = Instant::now();
    while !jobs.iter().all(|j| ended(&rig.status(*j))) {
        // 砍完後剩下的工作每件最多三格、每格 0.3 秒內做完；120 秒只是卡住時停得下來、印出卡在哪。
        if began.elapsed() > Duration::from_secs(120) {
            let stuck: Vec<String> = jobs
                .iter()
                .map(|j| (j, rig.status(*j)))
                .filter(|(_, s)| !ended(s))
                .map(|(j, s)| format!("工作 {j}：{s:?}"))
                .collect();
            panic!("砍完 120 秒還有工作沒結束：\n{}", stuck.join("\n"));
        }
        rig.round();
    }
    // 凍住後被請收的單位，最慢要系統的寬限 `STOP_GRACE` 才收完；多 5 秒給系統與巡查的延遲。
    let began = Instant::now();
    while !rig.alive().is_empty() && began.elapsed() < STOP_GRACE + Duration::from_secs(5) {
        rig.round();
    }
    let left = rig.alive();

    // 先印表，失敗時看得到數字。
    let reader = Reader::open(&rig.db).unwrap();
    let (mut done, mut lost_out, mut other_stop, mut still) = (0, 0, Vec::new(), Vec::new());
    let mut untouched_lost = Vec::new();
    let t = tally.into_inner().unwrap();
    for j in &jobs {
        let Read::Ok(r) = reader.job(*j).unwrap().unwrap() else {
            panic!("工作 {j} 讀不出來");
        };
        match &r.row.job.status {
            Status::Done => done += 1,
            Status::WaitingYou {
                why: Why::Broken { .. },
                ..
            } if r.row.job.lost.values().any(|n| *n > MAX_LOST) => lost_out += 1,
            Status::Running { .. } => still.push(format!("工作 {j}：{:?}", r.row.job.status)),
            other => other_stop.push(format!("工作 {j}：{other:?}")),
        }
        for run in reader.runs(*j).unwrap() {
            if run.result.as_deref() == Some("lost") && !t.touched.contains(&(*j, run.run)) {
                untouched_lost.push(explain_lost(&rig, &t, *j, &run));
            }
        }
    }
    let clashes = rig.clashes();
    let w = &rig.total;
    let avg = rig.spent.as_millis() / u128::from(rig.rounds.max(1));
    println!(
        "  開了 {} 件、每件 3 格 AI；中途補開 {} 批",
        jobs.len(),
        batches - 1
    );
    println!(
        "  砍了 {} 次（整組 {}、只砍工人 {}、只砍 AI {}）、凍住 {} 次、挑中時已經結束而跳過 {} 次",
        t.killed(),
        t.kills[0],
        t.kills[1],
        t.kills[2],
        t.freezes,
        t.skipped
    );
    println!(
        "  每件結果：做完 {done}、工人連續不見 {} 次而停下 {lost_out}、其他停下 {}、還寫著在跑 {}",
        MAX_LOST + 1,
        other_stop.len(),
        still.len()
    );
    println!(
        "  同時兩個 AI：{} 次；結束時還活著的工人：{} 個；沒被砍也沒被凍住卻不見的執行：{} 筆",
        clashes.len(),
        left.len(),
        untouched_lost.len()
    );
    println!(
        "  巡查加總：起了工人 {}、收了結果 {}、工人不見 {}、租約過期時還活著 {}、請收 {}、強制砍 {}、收不掉 {}、\
         還不行 {}、續期 {}、結果被拒絕卻還開著 {}、問不到系統過 {}",
        w.started,
        w.results,
        w.lost,
        w.lease_expired_alive,
        w.stop_asked,
        w.killed,
        w.stuck,
        w.not_yet,
        w.beats,
        w.rejected_open,
        if w.unreachable { "是" } else { "否" }
    );
    println!(
        "  一輪最長 {} 毫秒、平均 {avg} 毫秒（共 {} 輪）",
        rig.longest.as_millis(),
        rig.rounds
    );
    for e in &rig.errors {
        println!("  巡查遇到的錯：{e}");
    }

    assert!(t.full(), "砍手沒做滿");
    assert!(still.is_empty(), "還寫著在跑：\n{}", still.join("\n"));
    assert!(
        other_stop.is_empty(),
        "有不是「工人連續不見 {} 次」的停下：\n{}",
        MAX_LOST + 1,
        other_stop.join("\n")
    );
    assert!(w.lost > 0, "一次「工人不見了」都沒有，砍的沒打到");
    assert_eq!(w.stuck, 0, "有工人收不掉");
    assert_eq!(w.rejected_open, 0, "有結果被拒絕、那次執行卻還開著");
    assert!(clashes.is_empty(), "同一件工作同時跑了兩個 AI：{clashes:?}");
    assert!(left.is_empty(), "結束時還有這支測試的工人活著：{left:?}");
    assert!(
        untouched_lost.is_empty(),
        "沒被砍也沒被凍住的執行被當成不見了（健康的工人被誤收）：\n{}",
        untouched_lost.join("\n")
    );
}

/// 一筆被誤收的執行的經過：借出、最後一次回報、租約期限、判過期與判不見的時間（都是巡查那一輪開始的時間）、
/// 工人自己記的各階段時間（`worker-steps.log`）、砍手對它送過什麼。時間都是 1970 起算的毫秒，
/// 另印跟借出那一輪差幾毫秒，一眼看得出是哪一段拖久了。
fn explain_lost(rig: &Rig, t: &Tally, job: JobId, run: &RunRow) -> String {
    let key = (job, run.run);
    let marks = |list: &[watch::Mark]| -> Vec<watch::Mark> {
        list.iter()
            .filter(|m| (m.job, m.run) == key)
            .cloned()
            .collect()
    };
    let lent = marks(&rig.lent);
    let base: Option<Millis> = lent.first().map(|m| m.at);
    let rel = |at: Millis| match base {
        Some(b) => format!("{at}（借出後 {:+} 毫秒）", at - b),
        None => format!("{at}"),
    };
    let show = |what: &str, list: Vec<watch::Mark>| -> String {
        if list.is_empty() {
            return format!("{what}：沒有");
        }
        let each: Vec<String> = list
            .iter()
            .map(|m| {
                let lease = m.lease_until.map_or("沒有".to_string(), &rel);
                format!("{}，當時期限 {lease}", rel(m.at))
            })
            .collect();
        format!("{what}：{}", each.join("；"))
    };
    let dir = run_dir(&rig.runs, job, run.run);
    let beat = match read_beat(&dir) {
        Ok(Some(b)) => format!("第 {} 次、{}", b.seq, rel(b.at)),
        Ok(None) => "一次都沒有".to_string(),
        Err(e) => format!("讀不懂：{e}"),
    };
    // 寫到一半的暫存檔（`.` 開頭，如 `.beat.json.tmp`）：內容寫好了還沒改名，代表工人卡在寫回報。
    let pending = {
        let mut names: Vec<String> = std::fs::read_dir(&dir)
            .into_iter()
            .flatten()
            .flatten()
            .map(|e| e.file_name().to_string_lossy().into_owned())
            .filter(|n| n.starts_with('.'))
            .collect();
        names.sort();
        if names.is_empty() {
            "沒有".to_string()
        } else {
            names.join("、")
        }
    };
    let steps = std::fs::read_to_string(dir.join(STEPS_FILE)).map_or_else(
        |e| format!("讀不到：{e}"),
        |text| {
            text.lines()
                .map(|l| match l.split_once(' ') {
                    Some((at, what)) => match at.parse::<Millis>() {
                        Ok(at) => format!("{what} {}", rel(at)),
                        Err(_) => l.to_string(),
                    },
                    None => l.to_string(),
                })
                .collect::<Vec<_>>()
                .join("、")
        },
    );
    let tried = t.tried.get(&key).map_or_else(
        || "0 次".to_string(),
        |v| format!("{} 次：{}", v.len(), v.join("；")),
    );
    format!(
        "  工作 {job} 執行 {}：資料檔記的期限 {}、最後回報（資料檔）{}、結束於 {}\n    {}\n    {}\n    {}\n    \
         回報檔：{beat}\n    寫到一半的暫存檔：{pending}\n    工人各階段：{steps}\n    砍手試過 {tried}",
        run.run,
        run.lease_until.map_or("沒有".to_string(), &rel),
        run.beat_at.map_or("沒有".to_string(), &rel),
        run.ended_at.map_or("沒有".to_string(), &rel),
        show("借出", lent),
        show("判租約過期", marks(&rig.expired)),
        show("判工人不見", marks(&rig.gone)),
    )
}

/// 結束了：做完、取消、停下等你。
fn ended(s: &Status) -> bool {
    matches!(
        s,
        Status::Done | Status::Cancelled | Status::WaitingYou { .. }
    )
}

/// 開一件 `STUBBORN` 的工作，巡到它的 AI 開始、單位在名單上。回（工作, 執行編號, 單位）。
fn stubborn_running(rig: &mut Rig) -> (JobId, u64, String) {
    let job = rig.open(job(AI1, &[("p/a.md", STUBBORN)]));
    // 起一個工人加 AI 開始，本機一兩百毫秒；10 秒只是起不來時停得下來。
    rig.round_until(
        Duration::from_secs(10),
        "第一次執行的 AI 開始",
        |r| {
            let run = r.running(job);
            r.started(job, run).is_some() && r.alive().contains(&r.unit(job, run))
        },
    );
    let run = rig.running(job);
    let unit = rig.unit(job, run);
    (job, run, unit)
}

/// 劇本一：控制程式以為 1 號不見了、換成 2 號，1 號其實還在系統裡收尾（假 AI 不理客氣的結束要求，
/// 要等系統 `STOP_GRACE` 後強制砍）。1 號還在名單上的每一輪，2 號都不能起。
#[test]
fn new_run_waits_until_old_worker_is_gone() {
    let mut rig = Rig::new("old-worker");
    let (job, first, old) = stubborn_running(&mut rig);
    // 跟控制程式以為 1 號不見了一樣：資料檔換成下一個編號在跑（`Lost` 不發叫停）。
    send(&rig.h, job, Event::Lost { run: first }, Actor::Program).unwrap();
    let second = rig.running(job);
    assert_ne!(second, first);
    assert!(
        rig.alive().contains(&old),
        "沒擺出該擋的局面：換編號時 1 號已經不在名單上"
    );
    // 1 號的 AI 不理客氣的結束要求，要等系統的寬限 `STOP_GRACE` 才被強制砍，之後 2 號才起；
    // 多 10 秒給系統收單位與起新工人（CI 機器慢）。
    let began = Instant::now();
    loop {
        assert!(
            began.elapsed() < STOP_GRACE + Duration::from_secs(10),
            "等了 {:?} 2 號還沒起",
            STOP_GRACE + Duration::from_secs(10)
        );
        rig.round();
        // 巡完之後 1 號還在名單上，代表巡的時候它也在（不在了就不會再出現）。
        let old_listed = rig.alive().contains(&old);
        let second_started = rig.started(job, second).is_some();
        assert!(
            !(old_listed && second_started),
            "1 號還在系統的名單上（正在收），2 號就起了"
        );
        if second_started {
            break;
        }
    }
    let w = &rig.total;
    assert!(w.not_yet > 0, "2 號沒被擋過（「還不行」0 次）");
    assert!(w.stop_asked > 0, "1 號沒被請收過");
    let clashes = rig.clashes();
    assert!(clashes.is_empty(), "同一件工作同時跑了兩個 AI：{clashes:?}");
}

/// 劇本二：工人卡住（凍住）、租約過期被請收；工人死了，它的 AI 不理客氣的結束要求、還在單位裡，
/// 系統要到 `STOP_GRACE` 才強制砍。那 10 秒單位正在收、算活著：不能判工人不見了、不能起新的。
#[test]
fn stopping_worker_counts_as_alive() {
    let mut rig = Rig::new("stopping");
    let (job, first, unit) = stubborn_running(&mut rig);
    let worker = main_pid(&unit);
    assert!(
        worker != 0 && owns(worker, &unit),
        "沒擺出該擋的局面：找不到 1 號的工人主程序（{worker}）"
    );
    let ai = rig.started(job, first).unwrap().pid;
    assert!(
        owns(ai, &unit),
        "沒擺出該擋的局面：1 號的 AI（{ai}）不在它的單位裡"
    );
    // 只凍工人，AI 照做。
    assert!(signal("-STOP", worker), "凍不住工人 {worker}");
    // 「AI 1 還活著」直接看那個程序，不經過控制程式問系統的那份名單（名單的判斷就是要被改壞的那一段）。
    let ai_alive = || owns(ai, &unit);
    let mut asked_at: Option<Instant> = None;
    let mut staged = false;
    let began = Instant::now();
    loop {
        // 同劇本一：AI 1 要等系統的寬限才被砍，多 10 秒給系統與 CI 的延遲。
        let limit = STOP_GRACE + Duration::from_secs(10);
        assert!(began.elapsed() < limit, "等了 {limit:?} 2 號還沒起");
        let lost_before = rig.total.lost;
        let alive_before = ai_alive();
        rig.round();
        // 這一輪巡之前與巡之後 AI 1 都活著，巡的時候它就一定活著。
        if alive_before && ai_alive() {
            assert_eq!(
                rig.total.lost, lost_before,
                "AI 1 還沒被系統收掉，就判工人不見了"
            );
        }
        let second = match rig.status(job) {
            Status::Running { run, .. } if run != first => Some(run),
            _ => None,
        };
        let second_started = second.is_some_and(|r| rig.started(job, r).is_some());
        if ai_alive() {
            assert!(!second_started, "AI 1 還沒被系統收掉，就起了 2 號");
        }
        if rig.total.stop_asked > 0 && asked_at.is_none() {
            asked_at = Some(Instant::now());
        }
        if let Some(at) = asked_at
            && !staged
        {
            // 請收之後工人（凍住的會先被解凍）收到結束要求馬上死，寫計畫時實測 0.5 秒內；給 2 秒。
            staged = !owns(worker, &unit) && ai_alive();
            assert!(
                staged || at.elapsed() < Duration::from_secs(2),
                "沒擺出該擋的局面：請收之後 AI 沒有留在正在收的單位裡"
            );
        }
        if second_started {
            break;
        }
    }
    assert!(staged, "沒擺出該擋的局面：還沒看到請收就起了 2 號");
    let w = &rig.total;
    assert!(w.lease_expired_alive >= 1, "凍住的工人沒被判過期");
    assert!(w.stop_asked >= 1, "凍住的工人沒被請收");
    assert_eq!(w.killed, 0, "30 秒沒到，不該是控制程式自己強制砍的");
    assert_eq!(w.lost, 1, "「工人不見了」應該剛好 1 次");
    let clashes = rig.clashes();
    assert!(clashes.is_empty(), "同一件工作同時跑了兩個 AI：{clashes:?}");
}
