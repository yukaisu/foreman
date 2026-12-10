//! 工人本體：`foreman worker <執行資料夾>`。照派工單起 AI、把題目交給它、看著它、定時報平安，
//! AI 結束後把結果寫回同一個資料夾。
//!
//! 刻意不做的：
//! - 不處理任何訊號：系統收工人時對整組送訊號，工人與 AI 一起結束；檔都是改名寫入，死在哪一刻都不會留下半個結果。
//! - 沒有時限：AI 卡住不交結果，由控制程式照步驟表那一格的時限把工人收掉。
//! - 不重試：起 AI 失敗、寫結果失敗都交給控制程式重派。
//! - 不清舊的執行資料夾、不存 AI 每一行輸出的全文（之後清資料夾與看輸出全文的功能各自處理）。
//! - 不擋同一個資料夾同時有兩個工人：交給系統起時，同一次執行只會有一個同名的單位在跑（`service.rs` 的 `Services::start` 同名回 `AlreadyThere`），
//!   所以檔不加鎖、暫存檔名固定。
//! - AI 的一行輸出不設長度上限：假 AI 與 Claude Code 每行都有換行；之後叫真的 Claude Code 那條線再看要不要設。

use super::line::{Line, classify, prompt_line};
use super::message::{
    Beat, FORMAT, Finish, ORDER_FILE, Order, Outcome, RESULT_FILE, STDERR_FILE, head, read_beat,
    read_order, write_beat, write_finish,
};
use super::{EXIT_KILLED, EXIT_OK, EXIT_WRITE_FAILED};
use crate::store::Millis;
use std::io::{BufRead, BufReader, Write};
use std::os::unix::process::ExitStatusExt;
use std::path::Path;
use std::process::{Child, ChildStdin, ChildStdout, Command, ExitStatus, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::thread;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

/// AI 結束後，等「讀輸出」讀到結尾最多多久。AI 開的孫程序可能還握著輸出管道，不能一直等它。
/// 每一行在讀到當下就記下來，所以沒等到結尾也不會漏掉已經讀到的結果行；
/// 會漏的只有兩種：孫程序握著管道、結果行又沒換行結尾（假 AI 與 Claude Code 都會換行）；
/// AI 結束超過 2 秒後才印出來的結果行（AI 已經結束了，那行只可能是孫程序印的，不算 AI 交的）。
/// 拿掉這個上限、一直等讀到結尾的話，tests/worker_run.rs 第 13 列會紅。
const DRAIN_GRACE: Duration = Duration::from_secs(2);

/// 回報間隔的下限：派工單寫 0 時不會整支忙著寫檔。
const MIN_BEAT: Duration = Duration::from_millis(10);

/// 「讀輸出」記下的事，回報與最後的判斷都讀這一份。
#[derive(Default)]
struct Seen {
    last_output_at: Option<Millis>,
    /// 第一筆結果行（`Line::Result` 或 `Line::BadResult`）；之後的結果行當一般輸出。
    result: Option<Line>,
}

/// AI 的輸入由誰關。主執行緒寫題目時輸入握在自己手上（不在這裡）；寫完才放進來。
/// 「讀輸出」看到結果行時：輸入在這裡就拿出來丟掉（關），不在就設 `close_requested`，
/// 主執行緒寫完題目看到它就直接丟掉。兩邊都在鎖裡判斷，不會漏關、也不會在題目寫到一半時關。
#[derive(Default)]
struct StdinSlot {
    stdin: Option<ChildStdin>,
    close_requested: bool,
}

pub fn main(dir: &Path) -> u8 {
    let started = Instant::now();
    // 同一個資料夾不做第二次：結果已經在就不叫 AI。拿掉它 tests/worker_run.rs 第 9 列會紅。
    if dir.join(RESULT_FILE).exists() {
        summary(None, "結果本來就在、沒叫 AI", started);
        return EXIT_OK;
    }
    let order = match read_order(dir) {
        Ok(Some(order)) => order,
        Ok(None) => {
            let why = format!("派工單讀不懂：沒有 {ORDER_FILE}");
            return deliver(
                dir,
                None,
                Outcome::Broken { reason: why },
                "AI 沒起",
                started,
            );
        }
        Err(e) => {
            let why = format!("派工單讀不懂：{e}");
            return deliver(
                dir,
                None,
                Outcome::Broken { reason: why },
                "AI 沒起",
                started,
            );
        }
    };
    let mut child = match spawn_ai(dir, &order) {
        Ok(child) => child,
        Err(why) => {
            let why = format!("AI 起不來：{why}");
            return deliver(
                dir,
                Some(&order),
                Outcome::Broken { reason: why },
                "AI 沒起",
                started,
            );
        }
    };

    let seen = Arc::new(Mutex::new(Seen::default()));
    let slot = Arc::new(Mutex::new(StdinSlot::default()));
    let alive = Arc::new(AtomicBool::new(true));
    // 先開兩條執行緒再送題目：題目很長時，AI 一邊讀題目一邊印東西也不會互等。
    let (drained_tx, drained_rx) = mpsc::channel();
    if let Some(stdout) = child.stdout.take() {
        let (seen, slot) = (Arc::clone(&seen), Arc::clone(&slot));
        thread::spawn(move || read_output(stdout, &seen, &slot, &drained_tx));
    }
    let (stop_tx, stop_rx) = mpsc::channel();
    let beats = {
        let (dir, seen, alive) = (dir.to_path_buf(), Arc::clone(&seen), Arc::clone(&alive));
        let every = Duration::from_millis(order.beat_every_ms).max(MIN_BEAT);
        // 次數接著資料夾裡舊的回報往下數：同一次執行的工人被重起時，次數不會倒退，
        // 控制程式那一側靠「次數變大」判斷有新回報。從 1 開始數的話 tests/worker_run.rs 第 9c 列會紅。
        let first = match read_beat(&dir) {
            Ok(Some(old)) => old.seq,
            Ok(None) => 0,
            // 讀不懂就從 1 重數；這時次數會倒退，印一行讓紀錄查得到。tests/worker_run.rs 第 9d 列守這一行。
            Err(e) => {
                let _ = writeln!(
                    std::io::stderr(),
                    "工人：舊的回報讀不懂，次數從 1 重數：{e}"
                );
                0
            }
        };
        thread::spawn(move || beat_loop(&dir, every, first, &alive, &seen, &stop_rx))
    };

    send_prompt(&mut child, &prompt_text(&order), &slot);
    let status = child.wait();
    alive.store(false, Ordering::SeqCst);
    // AI 沒交結果就自己結束時，輸入還在這裡，跟著收掉。
    drop(lock(&slot).stdin.take());
    // 被訊號砍掉的也照樣等：交了結果之後才被砍的，要讀到那筆結果行才分得出「先看被砍」這條規則有沒有守住（第 12b 列）。
    let _ = drained_rx.recv_timeout(DRAIN_GRACE);
    let _ = stop_tx.send(());
    let _ = beats.join();

    let status = match status {
        Ok(status) => status,
        Err(e) => {
            let why = format!("等不到 AI 結束：{e}");
            return deliver(
                dir,
                Some(&order),
                Outcome::Broken { reason: why },
                "AI 結束碼不明",
                started,
            );
        }
    };
    // AI 是被訊號砍掉的（多半是系統在收整個工人）：不交結果，讓控制程式當成「不見了」重派。
    // 先看這個、再看有沒有結果：交了「過」之後才被砍的也不寫，寧可重做一次，
    // 不收一個不確定 AI 有沒有做完收尾的結果。拿掉它 tests/worker_run.rs 第 12 列會紅；
    // 跟下面對調順序第 12b 列會紅。
    if let Some(signal) = status.signal() {
        summary(
            Some(&order),
            &format!("沒寫結果：AI 被訊號 {signal} 砍掉"),
            started,
        );
        return EXIT_KILLED;
    }
    let ai = format!("AI 結束碼 {}", code_text(status));
    // 過不過只看 AI 交的那一筆，不看結束碼（Claude Code 做完了也可能是 1）。第 5 列守。
    let outcome = match lock(&seen).result.take() {
        Some(Line::Result(outcome)) => outcome,
        Some(Line::BadResult(raw)) => Outcome::Broken {
            reason: format!("AI 交的結果讀不懂：{}", head(&raw)),
        },
        _ => Outcome::Broken {
            reason: format!("AI 沒交結果就結束（結束碼 {}）", code_text(status)),
        },
    };
    deliver(dir, Some(&order), outcome, &ai, started)
}

/// 起 AI：工作資料夾就是執行資料夾（之後叫真的 Claude Code 那條線改成要改的程式碼所在的資料夾）。
/// 錯誤輸出接在 `ai-stderr.log` 後面，同一次執行的工人被重起時不蓋掉前一次的。
fn spawn_ai(dir: &Path, order: &Order) -> Result<Child, String> {
    let Some((program, args)) = order.ai.argv.split_first() else {
        return Err("指令是空的".to_string());
    };
    let stderr = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(dir.join(STDERR_FILE))
        .map_err(|e| format!("開不了 {STDERR_FILE}：{e}"))?;
    Command::new(program)
        .args(args)
        .current_dir(dir)
        .env("FOREMAN_JOB", order.job.to_string())
        .env("FOREMAN_RUN", order.run.to_string())
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::from(stderr))
        .spawn()
        .map_err(|e| format!("{program}：{e}"))
}

/// 題目＝提示詞全文；有退回原因時後面接一段「上次被退回的原因：」逐條列。
fn prompt_text(order: &Order) -> String {
    let mut text = order.prompt.clone();
    if !order.feedback.is_empty() {
        text.push_str("\n\n上次被退回的原因：\n");
        for reason in &order.feedback {
            text.push_str(&format!("- {reason}\n"));
        }
    }
    text
}

/// 把題目當成一行寫進 AI 的輸入，不關：AI 要等輸入關了才會結束，關的時機是看到結果行（見 `StdinSlot`）。
/// 寫不進去（AI 已經結束）不算錯，照樣等它結束、照它交了什麼判。
fn send_prompt(child: &mut Child, text: &str, slot: &Mutex<StdinSlot>) {
    let Some(mut stdin) = child.stdin.take() else {
        return;
    };
    let _ = stdin.write_all(format!("{}\n", prompt_line(text)).as_bytes());
    let _ = stdin.flush();
    let mut slot = lock(slot);
    // 寫題目的期間「讀輸出」已經看到結果行：這裡關。拿掉的話 tests/worker_run.rs 第 18 列逾時。
    if slot.close_requested {
        drop(stdin);
    } else {
        slot.stdin = Some(stdin);
    }
}

/// 「讀輸出」：一行一行讀到結尾，讀到時就記進 `seen`；讀到第一筆結果行就關 AI 的輸入。
/// 讀完（或讀錯）送一個記號給主執行緒。
fn read_output(
    stdout: ChildStdout,
    seen: &Mutex<Seen>,
    slot: &Mutex<StdinSlot>,
    drained: &Sender<()>,
) {
    let mut reader = BufReader::new(stdout);
    let mut buf = Vec::new();
    loop {
        buf.clear();
        match reader.read_until(b'\n', &mut buf) {
            Ok(0) | Err(_) => break,
            Ok(_) => {}
        }
        let line = classify(&String::from_utf8_lossy(&buf));
        let first_result = {
            let mut seen = lock(seen);
            // 維持連線不算有在動。當成一般輸出的話 tests/worker_run.rs 第 7 列會紅。
            if line != Line::KeepAlive {
                seen.last_output_at = Some(now_ms());
            }
            // 只記第一筆結果行，記最後一筆的話第 17 列會紅。
            let first =
                matches!(line, Line::Result(_) | Line::BadResult(_)) && seen.result.is_none();
            if first {
                seen.result = Some(line);
            }
            first
        };
        // 交了結果（讀得懂、讀不懂都算）就關輸入，AI 才會結束。不關的話第 1、8、16 列會逾時。
        if first_result {
            let mut slot = lock(slot);
            match slot.stdin.take() {
                Some(stdin) => drop(stdin),
                // 主執行緒還在寫題目：請它寫完就關。不設的話 tests/worker_run.rs 第 18 列逾時。
                None => slot.close_requested = true,
            }
        }
    }
    let _ = drained.send(());
}

/// 「回報」：立刻寫一次，之後每 `every` 寫一次，主執行緒說停才停。
/// 交了結果之後照常寫，直到 AI 真的結束；讀到結果行就停的話 tests/worker_run.rs 第 8 列會紅。
fn beat_loop(
    dir: &Path,
    every: Duration,
    mut seq: u64,
    alive: &AtomicBool,
    seen: &Mutex<Seen>,
    stop: &Receiver<()>,
) {
    loop {
        seq += 1;
        let beat = Beat {
            format: FORMAT,
            seq,
            at: now_ms(),
            ai_alive: alive.load(Ordering::SeqCst),
            last_output_at: lock(seen).last_output_at,
        };
        // 寫不進去：這一次跳過、下一次再寫。控制程式看的是回報有沒有在一段時間內變新，偶爾少一次不會誤判。
        let _ = write_beat(dir, &beat);
        match stop.recv_timeout(every) {
            Err(RecvTimeoutError::Timeout) => {}
            Ok(()) | Err(RecvTimeoutError::Disconnected) => return,
        }
    }
}

/// 寫結果、印摘要。寫不進去回 1：控制程式看到的是「工人不在了、沒有結果」，會重派。
fn deliver(dir: &Path, order: Option<&Order>, outcome: Outcome, ai: &str, started: Instant) -> u8 {
    let kind = kind(&outcome);
    let finish = Finish {
        format: FORMAT,
        run: order.map(|o| o.run),
        outcome,
        conversation_id: None,
    };
    match write_finish(dir, &finish) {
        Ok(()) => {
            summary(order, &format!("結果 {kind}、{ai}"), started);
            EXIT_OK
        }
        Err(e) => {
            summary(order, &format!("結果 {kind} 寫不進去：{e}、{ai}"), started);
            EXIT_WRITE_FAILED
        }
    }
}

/// 每個出口在工人的錯誤輸出印一行摘要。交給系統起時，這一行會進系統的紀錄，查得到每一次工人怎麼結束。
fn summary(order: Option<&Order>, what: &str, started: Instant) {
    let who = match order {
        Some(o) => format!("工作 {}、執行編號 {}", o.job, o.run),
        None => "沒讀派工單".to_string(),
    };
    let secs = started.elapsed().as_secs_f64();
    let _ = writeln!(
        std::io::stderr(),
        "工人結束：{who}、{what}、花了 {secs:.1} 秒"
    );
}

fn kind(outcome: &Outcome) -> &'static str {
    match outcome {
        Outcome::Passed { .. } => "passed",
        Outcome::Failed { .. } => "failed",
        Outcome::Broken { .. } => "broken",
    }
}

fn code_text(status: ExitStatus) -> String {
    status
        .code()
        .map_or_else(|| "不明".to_string(), |c| c.to_string())
}

/// 鎖被別條執行緒 panic 弄髒時照樣拿：裡面只是幾個時間與一筆結果，沒有寫一半會壞的狀態。
fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(PoisonError::into_inner)
}

/// 現在幾點（從 1970 起算的毫秒，跟資料檔同一種）。系統時鐘早於 1970 時回 0。
pub(super) fn now_ms() -> Millis {
    SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| {
        Millis::try_from(d.as_millis()).unwrap_or(Millis::MAX)
    })
}
