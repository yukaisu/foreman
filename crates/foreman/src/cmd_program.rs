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
    FORMAT, ProgramFinish, ProgramOrder, ProgramOutcome, RESULT_FILE, read_order, write_finish,
};
use crate::engine::program::workspace::point_origin;
use crate::engine::program::{BackgroundDone, pen, run_background, watches_itself};
use crate::guard::prints::{Keeper, joined};
use crate::worker::message::{Beat, FORMAT as BEAT_FORMAT, read_beat, write_beat};
use crate::worker::run::now_ms;
use crate::worker::{EXIT_OK, EXIT_WRITE_FAILED};
use crate::workspace::git_dir;
use foreman_core::check_run;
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
                repeats: Vec::new(),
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
    // 跑檢查那格的 git 設定在這裡整理，不在 `run_checks::run` 裡：要在補比之後（先改回來就比不出上一次動過）、
    // 記起點之前（之後才改會被當成這一次動的）。
    let done = match keeper.leftover() {
        Err(stop) => broken(&stop.reason),
        Ok(()) => match settle_checks(&order) {
            Some(why) => broken(&why),
            None => match keeper.take() {
                Ok(()) => run_background(&order, &mut |_| Ok(())),
                Err(stop) => broken(&stop.reason),
            },
        },
    };
    let _ = stop_tx.send(());
    let _ = beats.join();
    finish(dir, order.run, &keeper, done)
}

/// 跑檢查那格之前整理控制程式那份的 git 設定；別的動作自己在開頭整理，還沒有那份的由那格自己說。
fn settle_checks(order: &ProgramOrder) -> Option<String> {
    let ws = (order.workspace.as_ref())
        .filter(|w| order.action == "run-checks" && git_dir(&w.control).is_dir())?;
    point_origin(ws)
}

fn broken(reason: &str) -> BackgroundDone {
    ProgramOutcome::Broken {
        reason: reason.to_string(),
        doubt: None,
    }
    .into()
}

/// 沒過、而且這次有程式吃爆記憶體上限被系統停掉：原因前面加一句，AI 才知道先找什麼。查專案沒過也交「過」，
/// 加在缺什麼的最前面。說「多半」：腳本自己吞掉那次、後來因為別的原因紅的也會加到。
/// 盯著的檔有變的不加：那才是停下的原因（合併那格自己比，結果在 `watched`；別格在 `finish` 比，有變就走不到這裡）。
/// 檢查過了的也不加：合併那格檢查過了還會往下走，之後停下（PR 被關、要人審過）跟記憶體無關。
fn say_if_out_of_memory(mut done: BackgroundDone) -> BackgroundDone {
    let checked = (done.checks.as_ref()).is_some_and(|c| c.outcome == check_run::PASSED);
    if done.watched.changed.is_some() || checked {
        return done;
    }
    let Some(why) = out_of_memory() else {
        return done;
    };
    if let ProgramOutcome::Failed { reason, .. } | ProgramOutcome::Broken { reason, .. } =
        &mut done.outcome
    {
        *reason = format!("{why}\n{reason}");
    } else if let Some(said) = &mut done.probe
        && !said.found.missing.is_empty()
    {
        said.found.missing.insert(0, why);
    }
    done
}

/// 自己這個單位有程式吃爆上限被停掉時，給人與 AI 看的一句；沒有、讀不到都是 `None`。
/// 看的是整件那一層，檢查腳本那一組（`pen.rs`）吃滿的也算在裡面。單位每次執行都是新的，計數從 0 開始。
/// `oom` 是碰到自己的上限，`oom_kill` 是真的停了一支：只看後者會把整台記憶體用完時停掉的也算進來。
fn out_of_memory() -> Option<String> {
    let unit = pen::own_unit().ok()??;
    let events = std::fs::read_to_string(unit.join("memory.events")).ok()?;
    let count = |name: &str| {
        (events.lines())
            .filter_map(|l| l.split_once(' '))
            .find(|(k, _)| *k == name)
            .and_then(|(_, n)| n.parse::<u64>().ok())
    };
    if count("oom")? == 0 || count("oom_kill")? == 0 {
        return None;
    }
    let max = std::fs::read_to_string(unit.join("memory.max")).ok()?;
    let mb = max.trim().parse::<u64>().ok()? / 1_000_000;
    let size = if mb < 1_000 {
        format!("{mb} MB")
    } else {
        format!("{} GB", mb / 1_000)
    };
    Some(format!(
        "跑的時候用掉超過 {size} 記憶體，吃最多的那支程式被系統停掉了。多半是這次寫的程式或測試有停不下來的迴圈，先找這個。"
    ))
}

/// 寫結果。寫不進去回 1：控制程式看到的是「不在了、沒有結果」，會重派。
/// 盯著的檔在這裡比：有變改成沒做完，檢查回報與查專案的結果都不帶（測試改過東西，那份不能信）。
/// 自己比的那格已經照同樣的規矩停好，這裡把它比的結果（`done.watched`）一起寫進結果檔；沒寫 `compared` 的話，
/// 下一次會再拿同一個起點比，每次按再試都停在同一句。
fn finish(dir: &Path, run: u64, keeper: &Keeper, done: BackgroundDone) -> u8 {
    let (done, changed) = match keeper.check() {
        Ok(()) => (say_if_out_of_memory(done), None),
        Err(stop) => {
            let was = match &done.outcome {
                ProgramOutcome::Failed { reason, .. }
                | ProgramOutcome::Broken { reason, .. }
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
        ci: done.ci,
        judged: done.judged,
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
