//! 叫這台機器管背景程式的系統服務（使用者層 systemd，不用管理員權限）起工人、收工人、列出活著的工人。
//!
//! 什麼時候起、什麼時候收不在這裡決定，這裡只有四個動作：起、收、強制砍、列出活著的；
//! 另外有一個只問不動的：列出每個工人的主程序（控制程式重開後拿來核對是不是自己當初起的那一支）。
//! 呼叫的一方每秒巡一輪，所以每個動作都送出就回來、不等它真的停，也都不重試（下一輪再叫）。
//!
//! 判斷的方向一律是「寧可當成還活著」：問不到系統回錯誤、不回空名單；列表裡不認得的狀態算活著；
//! 呼叫的一方收到錯誤會當成可能還活著、不起新的，只會停著等，不會同一件工作多起一個 AI。
//!
//! 系統回失敗時不讀它的錯誤訊息文字（換語言、換版本會變），改成再列一次那個名字來判斷。
//!
//! 每個系統指令最多等 `ASK_LIMIT`，到了就砍掉、回錯誤，不等它死（`run_limited`）。systemd 自己有約 25 秒的逾時，
//! 但整台機器卡住時看過兩個指令共等了 870 秒，靠不住。巡查一輪裡加起來用滿 `ASK_LIMIT` 就不再叫新的，所以一輪合計最多約兩倍。
//! 逾時是「不知道」、不是「沒有」：收到一半的名單一律丟掉、回錯誤；起工人逾時的，它可能晚一點才真的起來
//! （`watch.rs` 的 `start_unit` 擋著不起第二個）。

use crate::run_limited::{self, Ran};
use crate::store::ProcId;
use std::collections::BTreeMap;
use std::ffi::OsString;
use std::fmt;
use std::process::{Child, Command, Output, Stdio};
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant};

/// 客氣地請工人結束後，等多久系統自己強制砍。10 秒：工人自己不處理訊號、馬上死；AI 收到後要收尾
/// （寫完正在寫的檔），給它幾秒；再長，卡住的工人佔位更久。
/// 呼叫的一方「請收之後多久還活著就停下」的期限要比它大。
/// 起服務時的 `TimeoutStopSec` 從這裡算（改小或拿掉的話，tests/worker_service.rs 參數那列與
/// tests/worker_systemd.rs「不理客氣結束」那列會紅）。
pub const STOP_GRACE: Duration = Duration::from_secs(10);

/// 一個系統指令最多等多久；一輪巡查裡加起來用滿這麼久也不再叫新的。
/// 10 秒：2026-12-23 普通忙的一天，正式版一輪超過 5 秒的有 5 次、超過 10 秒 1 次，最後都有回來；
/// 沒問到的那一輪不起新的 AI，所以寧可少白等幾次。
/// 什麼時候調：首頁常寫「一直做不成」、而「慢：」那行看得出系統其實有回時放寬。它的兩倍要小於 `engine::BACK_GAP`：
/// 兩輪隔超過那麼久，巡查會以為自己停過、把所有計時重算（tests/worker_service.rs 守）。
pub const ASK_LIMIT: Duration = Duration::from_secs(10);

/// 每件工作的用量上限，起的時候一起交給系統：失控的只傷到自己。AI、它跑的測試、跑檢查都算在同一件裡。
/// 每件都用這一份，不做成可以調的參數；某個專案真的不夠時改這裡。tests/worker_systemd.rs 從系統一項項讀回來。
pub const LIMITS: [&str; 7] = [
    // 整台記憶體的一成五。2026-12 量到找書整套測試最高 4.7 GB；整台可用最低 44 GB，扣掉這 20 GB 還高於
    // 記憶體看守程式（earlyoom）出手的線。放在記憶體裡的暫存檔也算：編譯放 /dev/shm 的專案接進來時再看夠不夠。
    "MemoryMax=15%",
    // 不准改用硬碟頂著：會拖慢整台。
    "MemorySwapMax=0",
    // 吃爆時只停吃最多的那支，其他留著，才交得出原因；預設會把整件收掉，變成「工人不見了」重派。
    "OOMPolicy=continue",
    // 每件一樣多。數字就是預設值，但要寫出來系統才會替這一層打開處理器的分組：不寫就照程式支數搶。
    "CPUWeight=100",
    // 控制程式那一側平常全部加起來最高 1,627。常常有工作開不出程式再調高。
    "TasksMax=4096",
    // 單一個檔。看過裝 Python 套件寫出 3.8 GB 的；一直印字約一分鐘碰到。
    "LimitFSIZE=10G",
    // 不是上限：告訴系統這一件底下的記憶體自己再分（`engine/program/pen.rs` 替 foreman 留的那份）。不寫的話，
    // 有人跑一次 `systemctl --user daemon-reload`（換版、裝服務都會），系統就把分好的收回去。
    "Delegate=memory",
];

/// 還沒結束的系統指令最多同時幾個，滿了就不叫新的、當成問不到：連強制砍都砍不死時才不會越積越多。
/// 平常是 0。一輪最多兩個逾時，8 個等於連四輪都砍不死，那時再叫也沒用。
pub const MAX_LEFT: usize = 8;

/// 起工人的指令與要帶的環境。
///
/// 系統起的服務**拿不到**呼叫者的環境：它的環境是使用者層 systemd 的那一份（`PATH` 通常沒有
/// `~/.cargo/bin`、工作資料夾是家目錄），只多 `env` 列的那幾個。所以 `argv` 的程式與執行資料夾都要給絕對路徑，
/// 工人要的環境變數放 `env`。
#[derive(Debug, Clone, Default)]
pub struct WorkerCommand {
    pub argv: Vec<OsString>,
    pub env: Vec<(OsString, OsString)>,
}

/// 起的結果。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Started {
    Started,
    /// 同名的已經在跑，這次沒有起第二個。
    AlreadyThere,
}

/// 系統問不到、或回了判斷不了的失敗。帶給人看的說明。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ServiceError(pub String);

impl fmt::Display for ServiceError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for ServiceError {}

/// 起、收、強制砍、列出活著的。正式的是 `Systemd`；測試可以換成自己的假實作。
pub trait Services {
    /// 起一個名字是 `unit` 的工人。同名的還活著時不起第二個，回 `AlreadyThere`。
    fn start(&self, unit: &str, cmd: &WorkerCommand) -> Result<Started, ServiceError>;
    /// 送出「請結束」就回來，不等它真的停。成功＝系統收下了要求，或它本來就不在。
    /// 系統先客氣地請它結束，`STOP_GRACE` 後還在就自己強制砍。停了沒要之後再列一次。
    fn stop(&self, unit: &str) -> Result<(), ServiceError>;
    /// 對整組送 SIGKILL，同樣不等。成功＝系統收下了，或它本來就不在。
    fn kill(&self, unit: &str) -> Result<(), ServiceError>;
    /// 開頭是 `prefix` 的、還活著的名字（含 `.service`），排好序。問不到回錯誤，不回空名單。
    fn alive(&self, prefix: &str) -> Result<Vec<String>, ServiceError>;
    /// 開頭是 `prefix` 的單位各自的主程序。主程序已經不在的單位（正在收）不列。問不到回錯誤，不回空的。
    fn procs(&self, prefix: &str) -> Result<BTreeMap<String, ProcId>, ServiceError>;
    /// 到現在為止叫了幾次系統指令、合計花多久（給印「慢的那一輪時間花在哪」用）。只加不減，讀的一方自己相減。
    /// 沒有在記的（測試的假實作）回 0。
    fn spent(&self) -> (u64, Duration) {
        (0, Duration::ZERO)
    }
    /// 新的一輪巡查開始：這一輪系統指令加起來用掉多久從頭算。沒叫過的不算合計。
    fn new_round(&self) {}
}

/// 用 `systemctl --user`、`systemd-run --user` 的正式實作。
#[derive(Debug, Clone)]
pub struct Systemd {
    systemctl: OsString,
    systemd_run: OsString,
    /// 叫系統指令的次數與累計奈秒（複本共用）。
    spent: Arc<(AtomicU64, AtomicU64)>,
    /// 一個指令最多等多久（`ASK_LIMIT`）。
    limit: Duration,
    /// 這一輪巡查用掉多久；沒有輪的概念的地方（升版檢查的收尾、解除安裝服務）一直是 `None`，不算合計：
    /// 不然用久了累計滿時限就全部被拒。
    round: Arc<Mutex<Option<Duration>>>,
    /// 還沒結束的系統指令有幾個（複本共用）。
    left: Left,
    /// 時限到怎麼砍。
    kill: fn(&mut Child),
}

/// 還沒結束的系統指令有幾個。每開一個拿一張 `Slot`，全部的複本丟掉（真的結束、輸出也關了）才減回來。
#[derive(Debug, Clone, Default)]
struct Left(Arc<AtomicUsize>);

#[derive(Debug)]
struct Slot(Arc<AtomicUsize>);

impl Left {
    /// 再開一個；已經有 `max` 個就不給。
    fn one_more(&self, max: usize) -> Option<Arc<Slot>> {
        self.0
            .try_update(Ordering::SeqCst, Ordering::SeqCst, |n| {
                (n < max).then_some(n + 1)
            })
            .ok()
            .map(|_| Arc::new(Slot(Arc::clone(&self.0))))
    }
}

impl Drop for Slot {
    fn drop(&mut self) {
        self.0.fetch_sub(1, Ordering::SeqCst);
    }
}

impl Default for Systemd {
    fn default() -> Self {
        Systemd::with_programs("systemctl", "systemd-run")
    }
}

impl Systemd {
    /// 指定兩個系統指令的位置（測試換成假扮的小腳本用）。
    pub fn with_programs(systemctl: impl Into<OsString>, systemd_run: impl Into<OsString>) -> Self {
        Systemd {
            systemctl: systemctl.into(),
            systemd_run: systemd_run.into(),
            spent: Arc::default(),
            limit: ASK_LIMIT,
            round: Arc::default(),
            left: Left::default(),
            kill: |child| {
                let _ = child.kill();
            },
        }
    }

    /// 換掉一個指令最多等多久（測試調短）。
    pub fn with_limit(mut self, limit: Duration) -> Self {
        self.limit = limit;
        self
    }

    /// 換掉時限到怎麼砍（測試換成什麼都不做，演砍不死的）。
    pub fn with_kill(mut self, kill: fn(&mut Child)) -> Self {
        self.kill = kill;
        self
    }

    /// 叫一個系統指令、收它的輸出，順便記次數與時間。叫不起來、`limit` 內沒回、這一輪已經用滿、
    /// 還沒結束的太多，都回錯誤。
    fn call(&self, program: &OsString, args: &[OsString]) -> Result<Output, ServiceError> {
        // 拿掉這段，一輪要停好幾個工人時會一個一個等滿（tests/worker_service.rs「用滿就不再叫」會紅）。
        if self.round_used().is_some_and(|used| used >= self.limit) {
            return Err(ServiceError("前面的指令等太久了，過幾秒再試".to_string()));
        }
        let Some(hold) = self.left.one_more(MAX_LEFT) else {
            return Err(ServiceError(format!(
                "還有 {MAX_LEFT} 個系統指令沒結束，先不叫新的"
            )));
        };
        let mut cmd = Command::new(program);
        cmd.args(args).stderr(Stdio::piped());
        let began = Instant::now();
        let ran = run_limited::run_with(cmd, None, Some(self.limit), self.kill, hold);
        self.count(began.elapsed());
        let name = program.to_string_lossy();
        match ran {
            Ok(Ran::Done(out)) => Ok(out),
            // 收到一半的不看：半份名單會把活著的工人當成不見。
            Ok(Ran::TooLong { .. }) => Err(ServiceError(format!(
                "等了 {} 秒沒有回應（{name}）",
                self.limit.as_secs()
            ))),
            Err(e) => Err(ServiceError(format!("叫不起 {name}：{e}"))),
        }
    }

    /// 這一輪用掉多久；沒叫過 `new_round` 是 `None`。
    fn round_used(&self) -> Option<Duration> {
        *self.round.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// 記一次：累計的次數與時間，還有這一輪用掉的。
    fn count(&self, took: Duration) {
        let nanos = u64::try_from(took.as_nanos()).unwrap_or(u64::MAX);
        self.spent.0.fetch_add(1, Ordering::Relaxed);
        self.spent.1.fetch_add(nanos, Ordering::Relaxed);
        let mut round = self.round.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some(used) = round.as_mut() {
            *used += took;
        }
    }

    /// 收或強制砍失敗之後：再列一次，已經不在就算成功。
    fn gone_or_error(&self, unit: &str, what: &str, failed: String) -> Result<(), ServiceError> {
        // 還在、或問不到都回錯誤（拿掉這一段改成直接回成功，tests/worker_service.rs 收與砍「還在」那兩列會紅）。
        match self.alive(unit) {
            Ok(names) if !names.iter().any(|n| n == unit) => Ok(()),
            Ok(_) => Err(ServiceError(format!(
                "{what} {unit} 失敗，它還在：{failed}"
            ))),
            Err(e) => Err(ServiceError(format!(
                "{what} {unit} 失敗：{failed}；再問一次也問不到：{e}"
            ))),
        }
    }
}

impl Services for Systemd {
    fn start(&self, unit: &str, cmd: &WorkerCommand) -> Result<Started, ServiceError> {
        let mut args: Vec<OsString> = vec![
            "--user".into(),
            format!("--unit={unit}").into(),
            // 結束（含失敗）就清掉，不留成 failed 佔著名字，同名下一次起得來。
            "--collect".into(),
            "--quiet".into(),
            "-p".into(),
            format!("TimeoutStopSec={}", STOP_GRACE.as_secs()).into(),
            // 預設值，寫出來是因為「主程序一死，系統把同一個服務裡剩下的程序（AI 和它開的背景程式）一起收掉」靠它
            // （換成 process 的話 tests/worker_systemd.rs 背景程式那列會紅）。
            // 工人執行檔不存在時 systemd-run 起之前自己會查、回失敗（systemd 255 實測），這裡回錯誤、不會回起好了。
            "-p".into(),
            "KillMode=control-group".into(),
        ];
        for limit in LIMITS {
            args.extend(["-p".into(), limit.into()]);
        }
        for (name, value) in &cmd.env {
            let mut pair = name.clone();
            pair.push("=");
            pair.push(value);
            args.push("-E".into());
            args.push(pair);
        }
        args.push("--".into());
        args.extend(cmd.argv.iter().cloned());
        let failed = match self.call(&self.systemd_run, &args) {
            Ok(out) if out.status.success() => return Ok(Started::Started),
            Ok(out) => describe(&out),
            Err(e) => e.0,
        };
        // 起不來時看同名的是不是還活著（拿掉這段改成直接回錯誤，tests/worker_service.rs 起「同名在」那列會紅）。
        match self.alive(unit) {
            Ok(names) if names.iter().any(|n| n == unit) => Ok(Started::AlreadyThere),
            Ok(_) => Err(ServiceError(format!("起 {unit} 失敗：{failed}"))),
            Err(e) => Err(ServiceError(format!(
                "起 {unit} 失敗：{failed}；再問一次也問不到：{e}"
            ))),
        }
    }

    fn stop(&self, unit: &str) -> Result<(), ServiceError> {
        let args: [OsString; 4] = [
            "--user".into(),
            "stop".into(),
            "--no-block".into(),
            unit.into(),
        ];
        match self.call(&self.systemctl, &args) {
            Ok(out) if out.status.success() => Ok(()),
            Ok(out) => self.gone_or_error(unit, "收", describe(&out)),
            Err(e) => self.gone_or_error(unit, "收", e.0),
        }
    }

    fn kill(&self, unit: &str) -> Result<(), ServiceError> {
        let args: [OsString; 4] = [
            "--user".into(),
            "kill".into(),
            "--signal=SIGKILL".into(),
            unit.into(),
        ];
        match self.call(&self.systemctl, &args) {
            Ok(out) if out.status.success() => Ok(()),
            Ok(out) => self.gone_or_error(unit, "強制砍", describe(&out)),
            Err(e) => self.gone_or_error(unit, "強制砍", e.0),
        }
    }

    fn alive(&self, prefix: &str) -> Result<Vec<String>, ServiceError> {
        let args: [OsString; 8] = [
            "--user".into(),
            "list-units".into(),
            "--type=service".into(),
            "--all".into(),
            "--no-legend".into(),
            "--plain".into(),
            "--no-pager".into(),
            format!("{prefix}*").into(),
        ];
        // 叫不起來或回非 0 都回錯誤，不當成沒有活著的（改成回空名單的話 tests/worker_service.rs 列表回 1 那列會紅）。
        let out = self.call(&self.systemctl, &args)?;
        if !out.status.success() {
            return Err(ServiceError(format!("列不出工人：{}", describe(&out))));
        }
        let listing = String::from_utf8_lossy(&out.stdout);
        let mut names = parse_alive(&listing)
            .map_err(|why| ServiceError(format!("列出來的格式認不得：{why}")))?;
        names.retain(|n| n.starts_with(prefix));
        names.sort();
        Ok(names)
    }

    fn procs(&self, prefix: &str) -> Result<BTreeMap<String, ProcId>, ServiceError> {
        // 一次問全部符合樣式的單位；沒有符合的時輸出是空的、結束碼 0（systemd 255 實測）。
        let args: [OsString; 10] = [
            "--user".into(),
            "show".into(),
            "--no-pager".into(),
            "-p".into(),
            "Id".into(),
            "-p".into(),
            "MainPID".into(),
            "-p".into(),
            "ExecMainStartTimestampMonotonic".into(),
            format!("{prefix}*").into(),
        ];
        // 叫不起來或回非 0 都回錯誤，不當成沒有主程序（改成回空表的話 tests/worker_service.rs 問主程序回非 0 那列會紅）。
        let out = self.call(&self.systemctl, &args)?;
        if !out.status.success() {
            return Err(ServiceError(format!(
                "問不到工人的主程序：{}",
                describe(&out)
            )));
        }
        parse_procs(&String::from_utf8_lossy(&out.stdout), prefix)
            .map_err(|why| ServiceError(format!("主程序的格式認不得：{why}")))
    }

    fn spent(&self) -> (u64, Duration) {
        (
            self.spent.0.load(Ordering::Relaxed),
            Duration::from_nanos(self.spent.1.load(Ordering::Relaxed)),
        )
    }

    fn new_round(&self) {
        *self.round.lock().unwrap_or_else(PoisonError::into_inner) = Some(Duration::ZERO);
    }
}

/// 讀 `systemctl show -p Id -p MainPID -p ExecMainStartTimestampMonotonic` 對好幾個單位一次問的輸出，
/// 回開頭是 `prefix` 的服務各自的主程序。
///
/// 一個單位一段、段與段之間空一行，段內每行 `名字=值`、順序不固定（systemd 255 實測 `Id` 排最後），
/// 所以照鍵找、不靠順序。不是服務的單位（`.socket` 這類）、開頭不對的略過。
/// 沒有主程序（`MainPID` 沒有或是 0：主程序已經結束、系統正在收它底下剩的程式）的不列：那時啟動時間還留著舊值，
/// 只看 `MainPID`（改成照列的話 tests/worker_service.rs 主程序是 0 那列會紅）；啟動時間是 0 或沒有的也不列。
/// 下面幾種代表輸出格式變了，整個回錯誤，不當成沒有（漏掉一個工人，它之後就永遠不核對）：某段沒有 `Id`；
/// 同一段裡同一個鍵出現兩次（段與段之間沒有空行、換行變成 `\r\n` 時，好幾個單位會黏成一段）；
/// 服務那段少了 `MainPID` 或啟動時間的鍵（systemd 對服務一定印這兩個，沒有主程序時值是 0）；數字讀不懂。
/// 空的回空表。拿掉任一種 tests/worker_service.rs 解析那列會紅。
pub fn parse_procs(text: &str, prefix: &str) -> Result<BTreeMap<String, ProcId>, String> {
    let mut found = BTreeMap::new();
    for (i, block) in text.split("\n\n").enumerate() {
        if block.trim().is_empty() {
            continue;
        }
        let mut id = None;
        let mut pid = None;
        let mut started = None;
        for line in block.lines() {
            let Some((key, value)) = line.trim().split_once('=') else {
                continue;
            };
            let slot = match key {
                "Id" => &mut id,
                "MainPID" => &mut pid,
                "ExecMainStartTimestampMonotonic" => &mut started,
                _ => continue,
            };
            if slot.replace(value).is_some() {
                return Err(format!(
                    "第 {} 段的 {key} 出現兩次：{}",
                    i + 1,
                    block.trim()
                ));
            }
        }
        let Some(id) = id else {
            return Err(format!("第 {} 段沒有 Id：{}", i + 1, block.trim()));
        };
        if !id.starts_with(prefix) || !id.ends_with(".service") {
            continue;
        }
        let number = |what: &str, v: Option<&str>| -> Result<u64, String> {
            match v {
                None => Err(format!("{id} 那段少了 {what}")),
                Some("") => Ok(0),
                Some(v) => v
                    .parse::<u64>()
                    .map_err(|_| format!("{id} 的 {what} 讀不懂：{v}")),
            }
        };
        let pid = number("MainPID", pid)?;
        let started = number("ExecMainStartTimestampMonotonic", started)?;
        if pid == 0 || started == 0 {
            continue;
        }
        let pid = u32::try_from(pid).map_err(|_| format!("{id} 的 MainPID 太大：{pid}"))?;
        found.insert(id.to_string(), ProcId { pid, started });
    }
    Ok(found)
}

/// 讀 `systemctl list-units --no-legend --plain` 的輸出，回還活著的名字。
///
/// 每行只看第 1 欄（名字）與第 3 欄（ACTIVE），不靠總欄數：正在收的那行中間會多一欄。
/// 第 3 欄是 `inactive`、`failed` 不算；其他（`active`、`activating`、`deactivating`、`reloading`，
/// 以及不認得的新狀態）都算活著（`deactivating` 改成不算的話 tests/worker_name.rs 解析那列
/// 與 tests/worker_kill.rs 劇本二會紅）。
/// 有一行不到 3 欄代表輸出格式變了，整個回錯誤；空的回空名單。
pub fn parse_alive(listing: &str) -> Result<Vec<String>, String> {
    let mut names = Vec::new();
    for (i, line) in listing.lines().enumerate() {
        // 終端機模式會在行首印圓點（`●`）或 `*`，--plain 不印；兩種都先去掉。
        let line = line.trim().trim_start_matches(['●', '*']).trim();
        if line.is_empty() {
            continue;
        }
        let cols: Vec<&str> = line.split_whitespace().collect();
        let (Some(name), Some(active)) = (cols.first(), cols.get(2)) else {
            return Err(format!("第 {} 行不到 3 欄：{line}", i + 1));
        };
        if !matches!(*active, "inactive" | "failed") {
            names.push((*name).to_string());
        }
    }
    Ok(names)
}

/// 失敗的系統指令：結束碼與錯誤輸出前 200 字。
fn describe(out: &Output) -> String {
    let stderr = String::from_utf8_lossy(&out.stderr);
    let head: String = stderr.trim().chars().take(200).collect();
    match out.status.code() {
        Some(code) => format!("結束碼 {code}：{head}"),
        None => format!("被訊號砍掉：{head}"),
    }
}
