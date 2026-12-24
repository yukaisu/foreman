//! `foreman program <執行資料夾>`：背景做一格程式動作的那支程式（動作名單標 `background` 的）。控制程式起它的方式、
//! 看它的方式跟起工人一樣（`worker/watch.rs` 的 `start_worker`）：期限、回報、被砍掉重開接得回。
//!
//! 讀 `program-order.json` → 每隔一段時間（派工單沒寫是 10 秒）整檔換掉 `beat.json`（跟工人同一種回報）→
//! 照 `engine::program::BACKGROUND` 挑函式做 → 寫 `program-result.json`。結果已經在就不做（同一次執行被重起）。
//! 派工單有 `watch` 的（跑檢查、查專案）前後各看一次盯著的檔，有變就算沒做完（`guard::prints`）。
//! 合併那格也有 `watch`，但它自己比（`engine::program::watches_itself`），這裡只把它比的結果寫進結果檔。
//! 做到一半出錯寫「沒做完」，工作停下等你；被砍掉不寫結果，控制程式判「工人不見了」換執行編號重派，
//! 那個動作自己認得做到哪（見各動作的檔頭）。
//!
//! 只給控制程式起：工作裡的 AI 下的不做、回 2，什麼都不寫（`who::not_from_a_job`）。

use crate::engine::program::message::{
    FORMAT, ProgramFinish, ProgramOutcome, RESULT_FILE, read_order, write_finish,
};
use crate::engine::program::{BackgroundDone, run_background, watches_itself};
use crate::guard::prints::{Keeper, joined};
use crate::worker::message::{Beat, FORMAT as BEAT_FORMAT, read_beat, write_beat};
use crate::worker::run::now_ms;
use crate::worker::{EXIT_OK, EXIT_WRITE_FAILED};
use std::path::Path;
use std::sync::mpsc::{self, RecvTimeoutError};
use std::time::Duration;

/// 回報間隔的預設與下限。
const BEAT_EVERY: Duration = Duration::from_secs(10);
const MIN_BEAT: Duration = Duration::from_millis(10);

pub fn main(dir: &Path) -> u8 {
    if let Err(why) =
        crate::who::not_from_a_job(std::process::id(), &crate::who::Roots::real(), &|name| {
            std::env::var_os(name)
        })
    {
        eprintln!("{why}");
        return crate::exit::BAD_INPUT;
    }
    work(dir)
}

/// 真的做事那段，不查是誰叫的：測試在自己的程式裡直接叫這個（測試常由工作裡的 AI 跑，環境有工作記號）。
pub fn work(dir: &Path) -> u8 {
    if dir.join(RESULT_FILE).exists() {
        return EXIT_OK;
    }
    let mut order = match read_order(dir) {
        Ok(Some(o)) => o,
        Ok(None) => {
            return finish(
                dir,
                0,
                &Keeper::idle(),
                broken("派工單讀不懂：沒有 program-order.json"),
            );
        }
        Err(e) => {
            return finish(
                dir,
                0,
                &Keeper::idle(),
                broken(&format!("派工單讀不懂：{e}")),
            );
        }
    };
    order.dir = Some(dir.to_path_buf());
    let every = order
        .beat_every_ms
        .map_or(BEAT_EVERY, Duration::from_millis)
        .max(MIN_BEAT);
    let (stop_tx, stop_rx) = mpsc::channel::<()>();
    let beat_dir = dir.to_path_buf();
    let beats = std::thread::spawn(move || {
        // 次數接著資料夾裡舊的回報往下數（同一次執行被重起時次數不倒退，控制程式靠「次數變大」判有新回報）。
        let mut seq = read_beat(&beat_dir).ok().flatten().map_or(0, |b| b.seq);
        loop {
            seq += 1;
            let beat = Beat {
                format: BEAT_FORMAT,
                seq,
                at: now_ms(),
                ai_alive: true,
                last_output_at: None,
                account: None,
                quota: None,
                doing: None,
                model: None,
                model_asked: None,
            };
            // 寫不進去：這一次跳過，下一次再寫。
            let _ = write_beat(&beat_dir, &beat);
            match stop_rx.recv_timeout(every) {
                Err(RecvTimeoutError::Timeout) => {}
                Ok(()) | Err(RecvTimeoutError::Disconnected) => return,
            }
        }
    });
    // 有 `watch`（跑的是 AI 寫的測試）：先補比被砍的那次、記起點，跑完在 `finish` 比。自己比的那格這裡什麼都不比。
    let keeper = Keeper::of(&order, !watches_itself(&order.action));
    let done = match keeper.leftover().and_then(|()| keeper.take()) {
        Ok(()) => run_background(&order, &mut |_| Ok(())),
        Err(stop) => broken(&stop.reason),
    };
    let _ = stop_tx.send(());
    let _ = beats.join();
    finish(dir, order.run, &keeper, done)
}

fn broken(reason: &str) -> BackgroundDone {
    ProgramOutcome::Broken {
        reason: reason.to_string(),
    }
    .into()
}

/// 寫結果。寫不進去回 1：控制程式看到的是「不在了、沒有結果」，會重派。
/// 盯著的檔在這裡比：有變改成沒做完，檢查回報與查專案的結果都不帶（測試改過東西，那份不能信）。
/// 自己比的那格已經照同樣的規矩停好，這裡把它比的結果（`done.watched`）一起寫進結果檔；沒寫 `compared` 的話，
/// 下一次會再拿同一個起點比，每次按再試都停在同一句。
fn finish(dir: &Path, run: u64, keeper: &Keeper, done: BackgroundDone) -> u8 {
    let (done, changed) = match keeper.check() {
        Ok(()) => (done, None),
        Err(stop) => {
            let was = match &done.outcome {
                ProgramOutcome::Failed { reason, .. }
                | ProgramOutcome::Broken { reason }
                | ProgramOutcome::Conflict { reason, .. } => reason.as_str(),
                ProgramOutcome::Passed { .. } => "",
            };
            (broken(&joined(&stop.reason, was)), stop.alert)
        }
    };
    let result = ProgramFinish {
        format: FORMAT,
        run,
        outcome: done.outcome,
        report: done.report,
        checks: done.checks,
        probe: done.probe,
        changed: changed.or(done.watched.changed),
        compared: keeper.compared() || done.watched.compared,
    };
    match write_finish(dir, &result) {
        Ok(()) => EXIT_OK,
        Err(e) => {
            eprintln!("結果寫不進 {}：{e}", dir.display());
            EXIT_WRITE_FAILED
        }
    }
}
