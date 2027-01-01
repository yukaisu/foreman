//! 真的砍控制程式與工人的那幾支（`run_and_worker_kill`、`swap_kill`）共用的砍法：現場（資料夾、資料檔、
//! 在跑的那一支 `foreman run`、被砍後什麼時候重起）、數到的事、砍控制程式、挑工人砍、
//! 「砍控制程式再趁它停著砍工人」、同一件工作同時兩個工人的檢查。砍的規則只有這一份，兩支一起用。
//! 每支自己的件數、表、動作串與查法留在各自的檔裡。
//! 用的一方要一起引 `store_common`、`worker_common`。
#![allow(clippy::unwrap_used, clippy::expect_used, dead_code)]

use super::worker_common::{
    ASK_LIMIT, Rng, Running, ask_system, signal_unit, temp_dir, wait_until,
};
use foreman::cmd_job;
use foreman::cmd_run::runs_dir;
use foreman::store::read::Reader;
use foreman::store::writer::Writer;
use foreman::store::{JobId, ProcId, Read};
use foreman::worker::name::Names;
use foreman::worker::service::{Services, Systemd};
use foreman_core::decide::Status;
use std::collections::{BTreeMap, BTreeSet};
use std::os::unix::process::ExitStatusExt;
use std::path::PathBuf;
use std::process::{Command, ExitStatus, Stdio};
use std::time::{Duration, Instant};

/// 所有等待切成多長一小段：每段先看到了該重起控制程式的時間沒。
pub const SLICE: Duration = Duration::from_millis(100);
/// 挑不到可砍的工人時最多等多久（超過代表工作太早做完，要調參數不是放寬）。
pub const PICK_LIMIT: Duration = Duration::from_secs(30);
/// 客氣地請控制程式停（SIGTERM）之後最多等多久。`--every` 上限 10 秒，巡一輪最長量到 10 秒內都要停得下來，
/// 所以比 `Running::stop` 的 5 秒長；換新版那一步用這個，量不到就停在這裡、印出它最後的輸出。
pub const STOP_LIMIT: Duration = Duration::from_secs(15);

/// 現場：自己的資料夾、資料檔、起落紀錄檔、工人名字的開頭、在跑的那一支 `foreman run`。
pub struct Stage {
    pub dir: PathBuf,
    pub db: PathBuf,
    pub record: PathBuf,
    pub names: Names,
    pub sys: Systemd,
    pub reader: Reader,
    /// 起控制程式用哪個執行檔；預設是測試編的這一版，換新版的測試會改成資料夾裡換得掉的那一個。
    pub bin: PathBuf,
    /// 起 `foreman run` 時多帶的環境變數（swap_kill 模擬磁碟慢時用）；預設沒有。工人經系統服務起，不帶。
    pub run_env: Vec<(String, std::ffi::OsString)>,
    /// 起 `foreman run` 時多帶的參數（stage_four_walk 帶 `--github fake --github-poll-ms`）；預設沒有。
    pub extra_args: Vec<std::ffi::OsString>,
    /// 網頁的埠：第一支給 0 隨便挑，`web()` 讀到之後記下，之後重起的每一支都用同一個（網頁接得回來、不用重新配對）。
    pub web_port: Option<u16>,
    /// 現在在跑的那一支；`None` 是被砍了、還沒到重起時間。
    pub current: Option<Running>,
    /// 起過幾支（第 n 支的輸出寫 `run-<n>.out`）。
    pub started: usize,
    /// 被砍之後什麼時候該重起。
    pub restart_at: Option<Instant>,
    /// 在跑的那一支是什麼時候起好的。
    pub up_since: Instant,
    /// 砍控制程式前，雙數支（第 2、4…支）先等它印「接回工人」再算活多久（見 `settle`）。預設關，
    /// 只有 run_and_worker_kill 打開。
    pub adopt_wait: bool,
    /// 在跑的那一支起之前，系統名單上正在跑的工人（`adopt_wait` 打開才記）。
    pub running_at_start: Vec<String>,
    /// 砍之前等到「接回工人」的是哪幾支（`kill_run_then_worker` 會對同一支叫兩次 `settle`，所以記號碼不記次數）。
    pub waited_adopt: BTreeSet<usize>,
    /// 該等接回、但起它之前在跑的工人在它接回之前就全部做完、從系統名單上消失的是哪幾支（不算等到，見 `settle`）。
    pub nothing_to_adopt: BTreeSet<usize>,
}

impl Stage {
    /// `name` 是暫存資料夾的名字（每支測試不同）。
    pub fn new(name: &str) -> Stage {
        let dir = temp_dir(name);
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
            bin: PathBuf::from(env!("CARGO_BIN_EXE_foreman")),
            run_env: Vec::new(),
            extra_args: Vec::new(),
            web_port: None,
            current: None,
            started: 0,
            restart_at: None,
            up_since: Instant::now(),
            adopt_wait: false,
            running_at_start: Vec::new(),
            waited_adopt: BTreeSet::new(),
            nothing_to_adopt: BTreeSet::new(),
        }
    }

    /// 不讓控制程式在背景補問以後怎麼防：亂砍的測試數的是自己開的那幾件，也要等到一個工人都不剩。
    /// 照正式步驟表走的那兩支（`stage_four_walk`、`stage_five_walk`）不叫這個，補問照開。
    pub fn no_asking(&mut self) {
        self.run_env
            .push(("FOREMAN_TEST_NO_ASK".to_string(), "1".into()));
    }

    /// 起下一支 `foreman run`，等它印出開場兩行（訊號接好了、真的在巡）。
    pub fn start_run(&mut self) {
        assert!(self.current.is_none());
        self.started += 1;
        let n = self.started;
        if self.adopt_wait {
            self.running_at_start = candidates(self).into_iter().map(|(_, _, u)| u).collect();
        }
        let out = std::fs::File::create(self.out_path(n)).unwrap();
        let err = std::fs::File::create(self.err_path(n)).unwrap();
        let port = self.web_port.map_or("0".to_string(), |p| p.to_string()); // 第一次 0，之後沿用
        let child = Command::new(&self.bin)
            .args(["run", "--web-port", &port, "--every", "100", "--ledger"])
            .arg(self.ledger())
            .args(&self.extra_args)
            .arg("--tables")
            .arg(self.dir.join("tables"))
            .arg("--db")
            .arg(&self.db)
            .envs(self.run_env.iter().map(|(k, v)| (k, v)))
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

    /// 等在跑的那一支印出網頁網址，回網址並記下埠（之後重起沿用）。極少數會撞到別支測試剛拿走這個埠：
    /// 綁不上時這支整支紅、寫「埠被占」，單獨重跑。
    pub fn web(&mut self) -> std::net::SocketAddr {
        let n = self.started;
        let began = Instant::now();
        loop {
            let out = self.output(n);
            let url = out.lines().find_map(|l| {
                l.strip_prefix("網頁：http://")
                    .and_then(|l| l.strip_suffix('/'))
            });
            if let Some(at) = url.and_then(|u| u.parse::<std::net::SocketAddr>().ok()) {
                self.web_port = Some(at.port());
                return at;
            }
            assert!(
                began.elapsed() < Duration::from_secs(20),
                "第 {n} 支 foreman run 沒印出網頁網址（埠被占？上一支用的是 {:?}，單獨重跑）：\n{out}",
                self.web_port
            );
            std::thread::sleep(Duration::from_millis(20));
        }
    }

    /// 假的對外動作記在哪（流水帳）。
    pub fn ledger(&self) -> PathBuf {
        self.dir.join("outside.log")
    }

    pub fn out_path(&self, n: usize) -> PathBuf {
        self.dir.join(format!("run-{n}.out"))
    }

    pub fn err_path(&self, n: usize) -> PathBuf {
        self.dir.join(format!("run-{n}.err"))
    }

    /// 第 n 支 `foreman run` 印的全部（含錯誤輸出）。
    pub fn output(&self, n: usize) -> String {
        let out = std::fs::read_to_string(self.out_path(n)).unwrap_or_default();
        let err = std::fs::read_to_string(self.err_path(n)).unwrap_or_default();
        format!("{out}{err}")
    }

    /// 到了重起時間、控制程式又停著，就起下一支。
    pub fn restart_if_due(&mut self) {
        if self.current.is_none() && self.restart_at.is_some_and(|t| Instant::now() >= t) {
            self.start_run();
        }
    }

    /// 睡 `d`，切成 `SLICE` 一小段，每段先看該不該重起控制程式。
    pub fn nap(&mut self, d: Duration) {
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
    pub fn alive(&self) -> BTreeSet<String> {
        ask_system("列出工人", || self.sys.alive(&self.names.all_prefix()))
            .into_iter()
            .collect()
    }

    /// 這支測試還有主程序的單位（正在收的不列）。
    pub fn procs(&self) -> BTreeMap<String, ProcId> {
        ask_system("問工人的主程序", || {
            self.sys.procs(&self.names.all_prefix())
        })
    }

    /// 借出了、單位在系統名單上的執行（工作, 執行編號, 單位）。
    pub fn lent_alive(&self, alive: &BTreeSet<String>) -> Vec<(JobId, u64, String)> {
        self.reader
            .open_runs()
            .unwrap()
            .into_iter()
            .filter(|r| r.worker.is_some())
            .map(|r| (r.job, r.run, self.names.unit(r.job, r.run)))
            .filter(|(_, _, u)| alive.contains(u))
            .collect()
    }

    pub fn status_line(&self, job: JobId) -> String {
        match self.reader.job(job).unwrap() {
            Some(Read::Ok(r)) => format!("工作 {job}：{:?}", r.row.job.status),
            other => format!("工作 {job} 讀不出來：{other:?}"),
        }
    }

    pub fn ended(&self, job: JobId) -> bool {
        match self.reader.job(job).unwrap() {
            Some(Read::Ok(r)) => matches!(
                r.row.job.status,
                Status::Done | Status::Cancelled | Status::WaitingYou { .. }
            ),
            _ => false,
        }
    }

    /// 客氣地請在跑的那一支停（SIGTERM，做完這一輪就停），最多等 `STOP_LIMIT`，回它怎麼結束的。
    /// 停之後不排重起。
    pub fn stop_run(&mut self) -> ExitStatus {
        let mut running = self.current.take().expect("控制程式停著，沒東西可停");
        let ok = Command::new("kill")
            .args(["-TERM", &running.0.id().to_string()])
            .status()
            .unwrap()
            .success();
        assert!(ok, "送不出 SIGTERM");
        let began = Instant::now();
        loop {
            if let Some(status) = running.0.try_wait().unwrap() {
                self.restart_at = None;
                return status;
            }
            assert!(
                began.elapsed() < STOP_LIMIT,
                "第 {} 支 foreman run 收到 SIGTERM {STOP_LIMIT:?} 還沒停：\n{}",
                self.started,
                self.output(self.started)
            );
            std::thread::sleep(Duration::from_millis(50));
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
pub struct Tally {
    pub run_kills: u32,
    /// 砍控制程式的當下有「借出了、單位在名單上」的執行。
    pub run_kills_with_worker: u32,
    pub worker_kills: u32,
    /// 控制程式停著時砍到的工人。
    pub worker_kills_while_down: u32,
    /// 挑中時單位已經不在、不算的。
    pub skipped: u32,
    /// 砍過的（工作, 執行編號）。
    pub touched: BTreeSet<(JobId, u64)>,
    /// 同一時間系統名單上同一件工作有兩個以上工人（每次看到記一筆）。
    pub doubled: Vec<String>,
}

/// 看一次系統名單：同一件工作有兩個以上工人就記下來。
pub fn check_doubled(stage: &Stage, jobs: &[JobId], tally: &mut Tally) {
    let alive = stage.alive();
    for job in jobs {
        let prefix = stage.names.job_prefix(*job);
        let units: Vec<&String> = alive.iter().filter(|u| u.starts_with(&prefix)).collect();
        if units.len() > 1 {
            tally.doubled.push(format!("工作 {job}：{units:?}"));
        }
    }
}

/// 重開後等「接回工人」最多多久：`--every 100` 時第一輪起來就核對，機器忙時一輪量過 1 秒多，10 秒留餘裕；
/// 等不到就紅、印經過，不調大。
pub const ADOPT_WAIT_LIMIT: Duration = Duration::from_secs(10);

/// 等控制程式起好，再讓它活夠 `wait` 才回（砍控制程式之前叫）。
///
/// 一般從起它那一刻算 `wait`。`adopt_wait` 打開時，雙數支若起之前就有工人在跑，先等它印「接回工人」
/// （最多 `ADOPT_WAIT_LIMIT`，等不到就紅並印經過），從印出那一刻才算 `wait`。
/// 為什麼只有一半：從起它那一刻算，機器忙時第一輪核對幾十個工人就超過 1 秒，20 支裡量過 12 支
/// 一輪沒巡完就被砍，「至少 10 支接回」湊不到；全部都先等接回，又不再測「第一輪核對到一半被砍」這個局面。
/// 所以雙數支保證測到接回、單數支照舊可能砍在第一輪中間。
///
/// 「起之前有工人在跑」是起它之前看的；機器忙時它第一輪可能很晚才跑，那些工人已經做完、結果照常收走，
/// 沒有工人可接回（2026-12-15 實測：負載 12 時起之前在跑的 14 個在它起後 3 秒內全部交完結果）。
/// 所以邊等邊看那幾個工人：全部從系統名單上消失還沒印「接回工人」，就不等了，這支記進 `nothing_to_adopt`、
/// 不算等到；只有它們還在跑、`ADOPT_WAIT_LIMIT` 都沒接回才紅。「至少 10 支接回」由呼叫的一方照舊檢查。
pub fn settle(stage: &mut Stage, wait: Duration) {
    while stage.current.is_none() {
        stage.nap(SLICE);
    }
    let n = stage.started;
    let mut from = stage.up_since;
    let settled = stage.waited_adopt.contains(&n) || stage.nothing_to_adopt.contains(&n);
    if stage.adopt_wait && n.is_multiple_of(2) && !stage.running_at_start.is_empty() && !settled {
        let began = Instant::now();
        let mut looked = Instant::now();
        loop {
            let out = stage.output(n);
            // 印「對不上收掉」就不等了：最後的檢查會指出來，訊息比逾時清楚。
            if out.contains("接回工人") || out.contains("對不上收掉") {
                stage.waited_adopt.insert(n);
                from = Instant::now();
                break;
            }
            // 問系統不用每 50 毫秒問：每 250 毫秒看一次起之前那幾個工人還在不在名單上。
            if looked.elapsed() >= Duration::from_millis(250) {
                looked = Instant::now();
                let alive = stage.alive();
                if !stage.running_at_start.iter().any(|u| alive.contains(u))
                    && !stage.output(n).contains("接回工人")
                {
                    stage.nothing_to_adopt.insert(n);
                    from = Instant::now();
                    break;
                }
            }
            if began.elapsed() > ADOPT_WAIT_LIMIT {
                let alive = stage.alive();
                let still: Vec<&String> = stage
                    .running_at_start
                    .iter()
                    .filter(|u| alive.contains(*u))
                    .collect();
                let exited = stage.current.as_mut().unwrap().0.try_wait().unwrap();
                panic!(
                    "第 {n} 支 foreman run 起了 {:?} 還沒印「接回工人」（等了 {ADOPT_WAIT_LIMIT:?}）；\
                     它自己結束了沒：{exited:?}；起它之前在跑的工人 {} 個：{:?}，現在還在名單上的 {} 個：{still:?}\n\
                     它印的全部：\n{out}",
                    stage.up_since.elapsed(),
                    stage.running_at_start.len(),
                    stage.running_at_start,
                    still.len(),
                );
            }
            std::thread::sleep(Duration::from_millis(50));
        }
    }
    let up = from.elapsed();
    if up < wait {
        stage.nap(wait - up);
    }
}

/// 砍控制程式：停著的話先等到重起時間、起好再砍，所以每次砍的都是活的。
/// 每支起好之後至少跑 `wait` 才砍（怎麼算見 `settle`）：不然剛起來還沒巡完第一輪就被砍，那一支來不及接回工人
/// （寫的時候實測：不等的話 20 支裡常有 5～9 支只活了幾十毫秒）。
pub fn kill_run(stage: &mut Stage, tally: &mut Tally, wait: Duration, down: Duration) {
    settle(stage, wait);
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
    // 鎖可能還沒放開，馬上起下一支會說「有人在寫」、起不來。
    super::store_common::wait_lock_released(&stage.db);
    tally.run_kills += 1;
    tally.run_kills_with_worker += u32::from(with_worker);
    stage.restart_at = Some(Instant::now() + down);
}

/// 可砍的工人：借出了、在名單上、問得到主程序（正在收的不算）。
pub fn candidates(stage: &Stage) -> Vec<(JobId, u64, String)> {
    let alive = stage.alive();
    let procs = stage.procs();
    stage
        .lent_alive(&alive)
        .into_iter()
        .filter(|(_, _, u)| procs.contains_key(u))
        .collect()
}

/// 系統對一次「砍」的回覆歸哪一類（`signal_unit` 用英文環境叫 `systemctl`，認得的字不會被翻譯掉）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum KillReply {
    /// 送到了。
    Sent,
    /// 系統暫時連不上（`Transport endpoint is not connected`）：不知道這次送到了沒有。
    Unreachable,
    /// 系統說沒有這個單位（`Unit … not loaded.`）。
    NotFound,
    /// 其他錯。
    Other,
}

/// 把 `signal_unit` 的結果分類。
pub fn kill_reply(r: &Result<(), String>) -> KillReply {
    match r {
        Ok(()) => KillReply::Sent,
        Err(e) if e.contains("Transport endpoint is not connected") => KillReply::Unreachable,
        Err(e) if e.contains(" not loaded") => KillReply::NotFound,
        Err(_) => KillReply::Other,
    }
}

/// 砍一次；系統回「連不上」就隔 `pause` 重送，`limit` 內為限。回 `Ok(重送幾次)` 或最後一次的錯。
///
/// 為什麼「砍」可以重送（「起」不行）：回「連不上」時不知道上一次送到了沒有。沒送到，重送補上；
/// 送到了，單位已經沒了，重送會回「沒有這個單位」——所以**只有前一次回「連不上」之後**，
/// 「沒有這個單位」才算砍成功。第一次就回「沒有這個單位」不算（照舊交給呼叫的一方：名單上不在就另挑、
/// 還在就讓測試紅），名字寫錯這類真的錯不會被蓋掉。
/// 系統回「連不上」的原因後來查到了：驗服務檔的測試起的 `systemd-analyze` 蓋掉系統的專線（#173 修掉），
/// 之後整套跑 19 輪（含 140 個測試檔一起起 2 輪）一次都沒碰到。重送留著：只有真的連不上才會走到、每次印一行看得到；
/// 拿掉的話，系統哪天又偶爾沒回應，會把跟要查的事無關的測試弄紅。
pub fn kill_resending(
    mut send: impl FnMut() -> Result<(), String>,
    limit: Duration,
    pause: Duration,
) -> Result<u32, String> {
    let began = Instant::now();
    let mut resent = 0;
    loop {
        let r = send();
        match kill_reply(&r) {
            KillReply::Sent => return Ok(resent),
            // 只會在「連不上」之後重送，所以 `resent > 0` 就是「前一次回連不上」。
            KillReply::NotFound if resent > 0 => return Ok(resent),
            KillReply::Unreachable if began.elapsed() < limit => {
                println!(
                    "  （{} 砍單位時系統暫時連不上，重送：{}）",
                    cmd_job::now(),
                    r.unwrap_err()
                );
                std::thread::sleep(pause);
                resent += 1;
            }
            _ => {
                let e = r.unwrap_err();
                return Err(if resent > 0 {
                    format!("{e}（之前因為連不上重送了 {resent} 次）")
                } else {
                    e
                });
            }
        }
    }
}

/// 砍一個指定的工人（整組強制砍）。成功記進 `tally`、回 `true`；單位已經不在回 `false`（記一筆不算）。
/// 系統回「連不上」時重送（見 `kill_resending`）；重送到 `ASK_LIMIT` 還是不行，不能被當成「已經結束」蓋掉：
/// 單位還在就讓測試失敗。
pub fn kill_unit(
    stage: &Stage,
    tally: &mut Tally,
    (job, run, unit): &(JobId, u64, String),
) -> bool {
    let sent = kill_resending(
        || signal_unit("SIGKILL", unit),
        ASK_LIMIT,
        Duration::from_millis(200),
    );
    match sent.map(|_| ()) {
        Ok(()) => {
            tally.worker_kills += 1;
            tally.worker_kills_while_down += u32::from(stage.current.is_none());
            tally.touched.insert((*job, *run));
            true
        }
        Err(why) => {
            assert!(
                !stage.alive().contains(unit),
                "砍不了還在名單上的工人 {unit}：{why}"
            );
            tally.skipped += 1;
            false
        }
    }
}

/// 砍工人：從可砍的（再經 `allow` 篩過）挑一個整組強制砍。挑中時已經不在就另挑。
/// 控制程式被刻意留在停著（沒排重起）時一個都挑不到：那時不會有新工人起來，排重起、改等它起好再挑。
pub fn kill_worker_where(
    stage: &mut Stage,
    jobs: &[JobId],
    tally: &mut Tally,
    rng: &mut Rng,
    allow: impl Fn(JobId) -> bool,
) {
    let began = Instant::now();
    loop {
        let lent: Vec<_> = candidates(stage)
            .into_iter()
            .filter(|(j, _, _)| allow(*j))
            .collect();
        if lent.is_empty() && stage.current.is_none() && stage.restart_at.is_none() {
            stage.restart_at = Some(Instant::now());
        }
        if !lent.is_empty() {
            let pick = &lent[rng.below(lent.len() as u64) as usize];
            if kill_unit(stage, tally, pick) {
                return;
            }
            continue;
        }
        if began.elapsed() > PICK_LIMIT {
            let states: Vec<String> = jobs.iter().map(|j| stage.status_line(*j)).collect();
            panic!(
                "{PICK_LIMIT:?} 都沒有工人可砍（參數讓工作太早做完）：\n{}",
                states.join("\n")
            );
        }
        stage.nap(SLICE);
    }
}

/// 砍工人：從可砍的挑一個整組強制砍（不篩）。
pub fn kill_worker(stage: &mut Stage, jobs: &[JobId], tally: &mut Tally, rng: &mut Rng) {
    kill_worker_where(stage, jobs, tally, rng, |_| true);
}

/// 砍控制程式、趁它停著砍一個工人，之後才排重起。先等到有可砍的工人才砍控制程式。
pub fn kill_run_then_worker(
    stage: &mut Stage,
    jobs: &[JobId],
    tally: &mut Tally,
    pick: &mut Rng,
    (wait, down): (Duration, Duration),
) {
    kill_run_then_worker_where(stage, jobs, tally, pick, (wait, down), |_| true);
}

/// 同 `kill_run_then_worker`，只挑 `allow` 放行的工作的工人。
pub fn kill_run_then_worker_where(
    stage: &mut Stage,
    jobs: &[JobId],
    tally: &mut Tally,
    pick: &mut Rng,
    (wait, down): (Duration, Duration),
    allow: impl Fn(JobId) -> bool,
) {
    // 先讓控制程式跑滿 `wait`，再確認有可砍的工人，確認完馬上砍：
    // 順序反過來的話，等那 0.2～0.9 秒裡唯一可砍的工人可能剛好做完，這一組就砍不到停著那段。
    settle(stage, wait);
    let began = Instant::now();
    while !candidates(stage).iter().any(|(j, _, _)| allow(*j)) {
        assert!(
            began.elapsed() < PICK_LIMIT,
            "{PICK_LIMIT:?} 都沒有工人可砍（參數讓工作太早做完）"
        );
        stage.nap(SLICE);
    }
    kill_run(stage, tally, Duration::ZERO, down);
    // 不排重起：停著的這段只有砍工人。
    stage.restart_at = None;
    kill_worker_where(stage, jobs, tally, pick, &allow);
    if stage.current.is_none() && stage.restart_at.is_none() {
        stage.restart_at = Some(Instant::now() + down);
    }
}
