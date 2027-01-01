//! 真的 `foreman run` 被強制砍 20 次、工人被整組強制砍 20 次，兩種隨機穿插：每件工作做完或照規則停下；
//! 工人沒被砍過的那一格（不管控制程式被砍幾次）不重做；同一件工作從頭到尾沒有同時兩個 AI、兩個工人。
//!
//! 邊界：真的起編好的執行檔（`--every 100`）、真的 SIGKILL（`Child::kill`）、真的使用者層 systemd、
//! 真的工人與假 AI。工作由測試自己用 `Writer` 開（開完放掉寫入權，`foreman run` 才拿得到）：112 件。
//! 100 件一格 AI 與三格 AI 各半，每格做 2～8 秒，分散在前 30 秒陸續開始（一次全開的話後半段已經沒工作在跑，
//! 砍控制程式就測不到接回）。另外 12 件一格 AI「一直在做」：題目先等一個放行檔不見才往下做，整串動作
//! （砍 40 次）全做完才刪放行檔。前 100 件照手錶時間做完，機器忙時動作被拖到 90～190 秒，後半段就沒有工人在跑，
//! 砍工人挑不到、重開也沒東西可接回；這 12 件保證不管動作被拖多慢都還有工人。其中 4 件的工人不砍，
//! 每支重開都有工人可接回；其餘 8 件照常可砍（一件工作的工人連續不見 4 次就停下，8 件吃得下 32 次，夠 20 次用）。
//! 開始砍之前先等這 12 件都起了工人。`foreman run` 起假 AI 時不帶 `--record`，起落紀錄靠題目裡的 `fake: record <檔>`。
//! 砍工人只用整組砍（只砍工人、只砍 AI、凍住在 tests/worker_kill.rs）；挑的是借出了、還在系統名單上、
//! 問得到主程序的（正在收的不算）。控制程式停著時也可能輪到砍工人，測「控制程式停著時工人死掉」；
//! 另外固定 3 次砍完控制程式就趁它停著砍一個工人（不靠亂數剛好撞上）。
//! 每支 `foreman run` 起好之後至少跑 0.2～0.9 秒（同兩次動作的間隔）才砍。雙數支若起之前就有工人在跑，
//! 先等它印「接回工人」（那些工人還在跑、10 秒都沒接回就紅；它們在接回前全部做完、從名單上消失就不等，
//! 這支不算等到）才開始算這 0.2～0.9 秒，保證測得到接回；單數支照舊從起它那一刻算，
//! 機器忙時會被砍在重開後第一輪核對到一半，這個局面也留著測（為什麼分兩半見 kill_common 的 `settle`）。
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
//! （真的砍在哪一刻每次還是不同）。
//!
//! 模擬機器忙：`FOREMAN_BOTH_KILL_SLOW_MS=<毫秒>` 讓每個動作照原本的間隔等完之後再多等這麼久
//! （設 1000 整支約 70～150 秒，看機器本來多忙）。把 `HELD` 改成 0、設 3000 跑會紅（後半段沒工人可砍），
//! 這是一直在做那 12 件在防的事；設 1000 時改前只是偶爾紅。CI 不跑這個模式（每次多一兩分鐘）：
//! 改這支測試的件數、動作數，或改 kill_common 的砍法時，在本機手動跑一次。
//!
//! 自己一個暫存資料夾，工人名字開頭從它算；結束時（失敗也一樣）
//! 把自己開頭底下的單位全部強制砍掉。要能用 `systemctl --user`：本機登入就有；GitHub 上由 CI 的
//! 「打開使用者層 systemd」那步打開。
//!
//! 保護不到：控制程式裝成常駐服務、被系統自己重起（小劇本在 tests/service_install.rs）；1,000 件與換新版（tests/swap_kill.rs）。
#![allow(clippy::unwrap_used, clippy::expect_used)]

mod engine_common;
mod kill_common;
mod store_common;
mod worker_common;

use engine_common::AI1;
use foreman::cmd_job;
use foreman::store::writer::Writer;
use foreman::store::{JobId, PaceWrite, Read};
use foreman::worker::fake_ai::{RecordEvent, read_record};
use foreman::worker::service::STOP_GRACE;
use foreman_core::decide::{MAX_LOST, Status, Why};
use kill_common::{
    KillReply, PICK_LIMIT, SLICE, Stage, Tally, candidates, check_doubled, kill_reply,
    kill_resending, kill_run, kill_run_then_worker_where, kill_worker_where,
};
use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;
use std::time::{Duration, Instant};
use worker_common::{AI3, ASK_LIMIT, Rng, signal_unit};

/// 照時間表做的工作開幾件（一格 AI、三格 AI 交錯各半）；另外還有 `HELD` 件一直在做的。
const JOBS: usize = 100;
/// 砍控制程式幾次、砍工人幾次。
const RUN_KILLS: u32 = 20;
const WORKER_KILLS: u32 = 20;
/// 每格 AI 做多久（毫秒，含頭尾）。
const WORK_MS: (u64, u64) = (2_000, 8_000);
/// 每件工作在開好之後幾毫秒內開始（「幾點後才開始」由亂數在這段裡挑）。整串動作（砍 40 次）本機約 40 秒做完（整支約 50 秒）；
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
/// 一直在做的工作幾件（一格 AI）：題目先等放行檔不見才往下做，整串動作做完才刪放行檔。
/// 為什麼：照時間表的 `JOBS` 件在 30 秒內陸續開始、每格做 2～8 秒，機器忙時動作串被拖到 90～190 秒，
/// 後半段已經沒有工人在跑：砍工人挑不到（「都沒有工人可砍」）、重開也沒東西可接回（湊不到 `MIN_ADOPTED`）。
const HELD: usize = 12;
/// 一直在做的那幾件裡，前幾件不砍它們的工人：保證每支重開的都有工人可接回（1 件就夠；多留幾件，
/// 「控制程式被砍 20 次、工人沒被砍，每格 AI 只啟動 1 次」那條檢查就有幾件一定測得到的樣本）。
/// 其餘 `HELD - HELD_KEEP` 件照常可砍，保證砍工人時一定挑得到：一件工作的工人連續不見 `MAX_LOST + 1`（4）次
/// 就停下，要撐住 `WORKER_KILLS`（20）次至少 5 件；留 8 件（吃得下 32 次）是給被砍停下之後還有得挑的餘裕。
/// 改 `WORKER_KILLS`、`MAX_LOST` 或這兩個數時，下面那行在編譯時就查可砍的夠不夠。
const HELD_KEEP: usize = 4;
const _: () = assert!(
    HELD == 0 || (HELD - HELD_KEEP) * (MAX_LOST as usize + 1) >= WORKER_KILLS as usize,
    "可砍的一直在做的工作太少，撐不住砍工人的次數"
);
/// 放行之後一直在做的那幾件再做多久（毫秒）。
const HELD_WORK_MS: u64 = 500;
/// 模擬機器忙：每個動作照原本的間隔等完後再多等幾毫秒（沒設是 0）。
const SLOW_ENV: &str = "FOREMAN_BOTH_KILL_SLOW_MS";
/// 動作做完之後，等每件工作結束最多多久。
const END_LIMIT: Duration = Duration::from_secs(120);

/// 一種動作。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Act {
    Run,
    Worker,
    /// 砍控制程式，趁它停著砍一個工人，之後才排重起。
    RunThenWorker,
}

/// 開 100 件工作：每格題目兩行，做多久與起落紀錄檔；每件「幾點後才開始」在現在＋0～`SPREAD_MS`。
/// 回（工作, 幾格）。開完放掉寫入權。
fn open_all(stage: &Stage, rng: &mut Rng) -> Vec<(JobId, usize)> {
    let writer = Writer::open(&stage.db, cmd_job::clock()).unwrap();
    let h = writer.handle();
    // 這裡驗的是砍不壞，不是額度：不管每天額度，等到條件的才會自己開始。
    h.pace(PaceWrite::IgnorePace(true)).unwrap();
    let record = stage.record.to_str().unwrap();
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
        let prompts: Vec<(&str, &str)> = prompts.iter().map(|(p, t)| (*p, t.as_str())).collect();
        let at = cmd_job::now() + i64::try_from(rng.below(SPREAD_MS)).unwrap();
        let new = worker_common::job(table, &prompts, "控制程式與工人一起砍", Some(at));
        jobs.push((h.open_job(new).unwrap(), steps));
    }
    jobs
}

/// 開 `HELD` 件一直在做的一格 AI：「幾點後才開始」是現在，題目先等放行檔 `gate` 不見才往下做。
/// 12 支一起輪詢，每 0.5 秒看一次（放行最多晚 0.5 秒）。回工作編號。開完放掉寫入權。
fn open_held(stage: &Stage, gate: &Path) -> Vec<JobId> {
    let writer = Writer::open(&stage.db, cmd_job::clock()).unwrap();
    let h = writer.handle();
    // 這裡驗的是砍不壞，不是額度：不管每天額度，等到條件的才會自己開始。
    h.pace(PaceWrite::IgnorePace(true)).unwrap();
    let prompt = format!(
        "fake: sh while [ -e '{}' ]; do sleep 0.5; done\nfake: work {HELD_WORK_MS}\nfake: record {}",
        gate.display(),
        stage.record.display()
    );
    (0..HELD)
        .map(|_| {
            let new = worker_common::job(
                AI1,
                &[("p/a.md", prompt.as_str())],
                "一直在做",
                Some(cmd_job::now()),
            );
            h.open_job(new).unwrap()
        })
        .collect()
}

/// 等一直在做的那幾件都有可砍的工人（最多 `PICK_LIMIT`），回等了多久。
/// 第一支 `foreman run` 活不到它們起來就被砍的話，第 2 支起來時沒東西可接回。
fn wait_held_up(stage: &mut Stage, held: &[JobId]) -> Duration {
    let began = Instant::now();
    loop {
        let up: BTreeSet<JobId> = candidates(stage).into_iter().map(|(j, _, _)| j).collect();
        if held.iter().all(|j| up.contains(j)) {
            return began.elapsed();
        }
        if began.elapsed() > PICK_LIMIT {
            let states: Vec<String> = held.iter().map(|j| stage.status_line(*j)).collect();
            panic!(
                "{PICK_LIMIT:?} 一直在做的 {HELD} 件還沒都起工人：\n{}",
                states.join("\n")
            );
        }
        stage.nap(SLICE);
    }
}

/// `SLOW_ENV` 設的毫秒數，沒設是 0；讀不懂就紅，不默默當 0。
fn slow() -> Duration {
    match std::env::var(SLOW_ENV) {
        Ok(s) => Duration::from_millis(
            s.parse()
                .unwrap_or_else(|_| panic!("{SLOW_ENV}={s:?} 不是毫秒數")),
        ),
        Err(_) => Duration::ZERO,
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

#[test]
fn run_and_workers_killed_twenty_times_each() {
    let seed = seed();
    println!(
        "真的砍控制程式與工人各 {RUN_KILLS} 次（亂數種子 {seed}；FOREMAN_BOTH_KILL_SEED={seed} 重放）"
    );
    let slow = slow();
    if !slow.is_zero() {
        println!(
            "模擬機器忙：每個動作後多等 {} 毫秒（{SLOW_ENV}）",
            slow.as_millis()
        );
    }
    let began = Instant::now();
    let mut stage = Stage::new("both");
    stage.no_asking();
    stage.adopt_wait = true;
    let mut rng = Rng(seed.max(1));
    // 挑哪個工人另一串亂數：名單長短每次不同，不讓它打亂工作長度、順序與間隔。
    let mut pick_rng = Rng((seed ^ 0x9e37_79b9_7f4a_7c15).max(1));
    let mut jobs = open_all(&stage, &mut rng);
    let gate = stage.dir.join("held.gate");
    std::fs::write(&gate, "").unwrap();
    let held = open_held(&stage, &gate);
    jobs.extend(held.iter().map(|j| (*j, 1)));
    let ids: Vec<JobId> = jobs.iter().map(|(j, _)| *j).collect();
    let keep: BTreeSet<JobId> = held.iter().take(HELD_KEEP).copied().collect();
    let killable = |j: JobId| !keep.contains(&j);
    let acts = plan(&mut rng);
    let mut tally = Tally::default();
    stage.start_run();
    let held_up = wait_held_up(&mut stage, &held);
    for act in acts {
        check_doubled(&stage, &ids, &mut tally);
        match act {
            Act::Run => {
                let wait = Duration::from_millis(rng.between(GAP_MS.0, GAP_MS.1));
                let down = Duration::from_millis(rng.between(DOWN_MS.0, DOWN_MS.1));
                kill_run(&mut stage, &mut tally, wait, down);
            }
            Act::Worker => {
                kill_worker_where(&mut stage, &ids, &mut tally, &mut pick_rng, killable);
            }
            Act::RunThenWorker => {
                let wait = Duration::from_millis(rng.between(GAP_MS.0, GAP_MS.1));
                let down = Duration::from_millis(rng.between(DOWN_MS.0, DOWN_MS.1));
                kill_run_then_worker_where(
                    &mut stage,
                    &ids,
                    &mut tally,
                    &mut pick_rng,
                    (wait, down),
                    killable,
                );
            }
        }
        let gap = Duration::from_millis(rng.between(GAP_MS.0, GAP_MS.1));
        stage.nap(gap);
        stage.nap(slow);
    }
    // 動作全做完才放行一直在做的那幾件。
    std::fs::remove_file(&gate).unwrap();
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
        check_doubled(&stage, &ids, &mut tally);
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
    let (mut held_done, mut keep_once) = (0, true);
    for (job, steps) in &jobs {
        let Some(Read::Ok(r)) = stage.reader.job(*job).unwrap() else {
            panic!("工作 {job} 讀不出來");
        };
        if held.contains(job) && r.row.job.status == Status::Done {
            held_done += 1;
        }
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
        // 不砍的那幾件一定沒被砍過，跟其他沒被砍過的一樣在 `redone` 那條檢查裡。
        keep_once &= !touched_jobs.contains(job) || !keep.contains(job);
        if !touched_jobs.contains(job) {
            let ai_starts: usize = starts
                .iter()
                .filter(|((j, _), _)| j == job)
                .map(|(_, n)| n)
                .sum();
            if runs.len() != *steps || ai_starts != *steps {
                keep_once &= !keep.contains(job);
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
        "  一直在做的 {HELD} 件（其中 {HELD_KEEP} 件不砍工人，等了 {} 毫秒才都起好）：做完 {held_done}；不砍的 {HELD_KEEP} 件每格只做 1 次：{}",
        held_up.as_millis(),
        if keep_once { "是" } else { "否" }
    );
    println!(
        "  砍控制程式 {} 次（當下有工人在跑 {} 次）；重開後印「接回工人」{adopted_runs} 次、「對不上收掉」{} 次",
        tally.run_kills,
        tally.run_kills_with_worker,
        mismatched.len()
    );
    println!(
        "  砍之前先等到「接回工人」的 {} 支：{:?}；起之前的工人先做完、沒得接回：{} 支 {:?}；其餘從起它那一刻算",
        stage.waited_adopt.len(),
        stage.waited_adopt,
        stage.nothing_to_adopt.len(),
        stage.nothing_to_adopt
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
        start_total >= JOBS + HELD,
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

/// 砍手的重送規則（`kill_resending`）：照劇本一句一句回，不碰系統。回（結果, 送了幾次）。
/// 劇本最後一句一直重複。
fn resend_with(replies: &[Result<(), &str>], limit: Duration) -> (Result<u32, String>, usize) {
    let mut sent = 0;
    let r = kill_resending(
        || {
            let reply = replies[sent.min(replies.len() - 1)];
            sent += 1;
            reply.map_err(str::to_string)
        },
        limit,
        Duration::from_millis(10),
    );
    (r, sent)
}

const GONE: &str = "Failed to kill unit x.service: Unit x.service not loaded.";
const UNREACHABLE: &str = "Failed to kill unit x.service: Transport endpoint is not connected";

/// 第一次就回「沒有這個單位」不算砍成功、不重送；只有前一次回「連不上」之後才算。
/// 把 `kill_resending` 改成「沒有這個單位」一律算成功，第一句會紅。
#[test]
fn kill_counts_missing_unit_only_after_unreachable() {
    let long = Duration::from_secs(5);
    let (r, sent) = resend_with(&[Err(GONE)], long);
    assert_eq!(
        (r.is_err(), sent),
        (true, 1),
        "第一次就回沒有這個單位卻算砍成功：{r:?}"
    );
    assert_eq!(
        resend_with(&[Err(UNREACHABLE), Err(GONE)], long),
        (Ok(1), 2)
    );
    assert_eq!(
        resend_with(&[Err(UNREACHABLE), Err(UNREACHABLE), Ok(())], long),
        (Ok(2), 3)
    );
    assert_eq!(resend_with(&[Ok(())], long), (Ok(0), 1));
    // 其他錯不重送。
    let (r, sent) = resend_with(&[Err("Failed to kill unit x.service: Access denied")], long);
    assert_eq!((r.is_err(), sent), (true, 1));
    // 一直連不上：時限到了就照錯回，訊息寫重送過幾次。
    let (r, sent) = resend_with(&[Err(UNREACHABLE)], Duration::from_millis(50));
    assert!(sent > 1, "連不上沒有重送");
    let e = r.unwrap_err();
    assert!(
        e.contains("Transport endpoint") && e.contains("重送了"),
        "{e}"
    );
}

/// 真的系統：砍一個沒有的單位，回的那句要認得出是「沒有這個單位」，而且不算砍成功。
/// 系統改了那句的寫法時這列紅（認不出就不會在連不上之後算成功，砍手又會偶爾紅）。
#[test]
fn real_system_missing_unit_is_recognized_and_not_a_kill() {
    let unit = "foreman-no-such-unit-for-kill-test.service";
    let r = signal_unit("SIGKILL", unit);
    assert_eq!(kill_reply(&r), KillReply::NotFound, "系統回：{r:?}");
    let sent = kill_resending(
        || signal_unit("SIGKILL", unit),
        ASK_LIMIT,
        Duration::from_millis(200),
    );
    assert!(sent.is_err(), "砍沒有的單位被當成砍成功：{sent:?}");
}
