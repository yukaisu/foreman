//! 看 AI 有沒有卡住的 AI 看完之後，巡查照答案動手（`store/stall.rs` 的 `act`）：判卡住就叫停、同一格換一次執行重做，
//! 同一次進格第二次就停下等你；看不出來、沒看成、看過 3 次又響停下等你；判沒卡住、看的 AI 沒派出去或自己撞額度、
//! 看的時候它又動了都不打斷（重複同一動作、做滿 90 分鐘那兩種照樣動手）；做滿 90 分鐘那種連續 3 回沒派出去停下等你；
//! 工作已經不在那次執行記「已經往下走」，每一列只動手一次。
//!
//! 邊界：用 `stall_flow.rs` 的 `Rig`（假的系統、時間、做事與看的工人；真的資料檔、寫入、`Watcher`）。
//! 狀態機收不收、第幾次停的每一格在 `foreman-core/tests/decide_scenarios.rs`，這裡只演資料檔那層判得對、送得到、記得下。
//! 保護不到：資料檔暫時寫不進去、下一輪再判那條路（要讓寫入那支中途出錯，這套假的做不到；靠 `act` 整筆交易與
//! `action IS NULL` 才寫）；做事那支不在時回「下一輪再判」那道（同一輪前面的「工人不見就重派」已經先換了執行，演不出來）。
#![allow(clippy::unwrap_used, clippy::expect_used)]

use crate::stall_flow::{AI1, MIN, Rig, SEC, long_key, quiet_key, rig};
use foreman::engine::Dispatch;
use foreman::store::read::Reader;
use foreman::store::stall::{Action, Key, Ring, StallCheck, State};
use foreman::store::{Actor, JobId, Read, StoreError};
use foreman::worker::message::{read_order, run_dir};
use foreman::worker::stall::{LONG_MIN, long_words};
use foreman_core::decide::{Event, Refusal, Status, Why};
use serde_json::{Value, json};
use store_common::send;

mod store_common;

const STUCK: &str = "判斷：卡住了\n小幫手太久沒回就自己查";

impl Rig {
    /// 第 `run` 次請看的 AI 看一次、交 `outcome`（判斷那段 `take`），巡一輪（收答案、照答案動手）；回那一列。
    fn look_as(&mut self, job: JobId, run: u64, outcome: Value, take: &str) -> StallCheck {
        let key = quiet_key(job, run, 1);
        self.looking(key);
        self.answer(key, outcome, take);
        self.tick_after(SEC);
        self.rows(job, run)
            .into_iter()
            .find(|c| c.key == key)
            .unwrap()
    }

    fn look(&mut self, job: JobId, run: u64, take: &str) -> StallCheck {
        self.look_as(job, run, json!({"kind": "passed"}), take)
    }

    /// 停下等你的原因（沒停下就失敗）。
    fn stopped(&self, job: JobId) -> (u64, String) {
        match self.status(job) {
            Status::WaitingYou {
                run,
                why: Why::Broken { reason, .. },
                ..
            } => (run, reason),
            other => panic!("應該沒做完停下，拿到 {other:?}"),
        }
    }

    /// 起第 `run` 次的工人（舊的還在就等它收），標交給工人了。
    fn start_new(&mut self, job: JobId, run: u64) {
        for _ in 0..3 {
            if self.start(job, run) == Dispatch::Done {
                self.sql(&format!(
                    "UPDATE effects SET done_at = {} WHERE job_id = {job} AND done_at IS NULL",
                    self.t
                ));
                return;
            }
        }
        panic!("第 {run} 次起不來");
    }

    /// 直接寫一列看完判卡住、還沒動手的（演看完到動手之間）。
    fn looked_stuck(&self, job: JobId, run: u64, mark: i64) {
        self.put(quiet_key(job, run, mark), State::Done);
        self.sql(&format!(
            "UPDATE stall_checks SET look = 'stuck', found = '在等鎖' WHERE job_id = {job} AND mark = {mark}"
        ));
    }
}

/// 判卡住：叫停舊的、換一次執行重做，新的題目帶查到的與建議，同時活著的做事工人只有一支。
/// 同一次進格又判卡住：停下等你、原因寫重做過一次，查停下原因那列記不用查。按重試之後再判卡住：又自動重做一次。
#[test]
fn stuck_reruns_once_then_waits_for_you() {
    let mut r = rig("act-stuck");
    let (job, run) = r.handed(AI1);
    let c = r.look(job, run, STUCK);
    assert_eq!(c.action, Some(Action::Again));
    let (_, new) = r.running(job);
    assert_ne!(new, run, "沒換一次執行");
    r.start_new(job, new);
    {
        let w = r.sys.w();
        assert!(w.stops.contains(&r.worker(job, run)), "舊的沒叫停");
        assert!(!w.alive.contains(&r.worker(job, run)), "兩支同時在做");
    }
    let order = read_order(&run_dir(&r.runs, job, new)).unwrap().unwrap();
    let said = order.feedback.join("\n");
    assert!(
        said.contains("卡住了，被停掉重做") && said.contains("在等鎖") && said.contains("自己查"),
        "{said}"
    );

    let c = r.look(job, new, STUCK);
    assert_eq!(c.action, Some(Action::Stop));
    let (stop, reason) = r.stopped(job);
    assert!(reason.contains("已經因為卡住重做過一次"), "{reason}");
    let checkup = Reader::open(&r.db).unwrap().checkup(job, stop).unwrap();
    assert_eq!(
        checkup.map(|c| c.state),
        Some(foreman::store::checkup::State::Skipped)
    );

    r.sys.w().alive.remove(&r.worker(job, new));
    send(&r.h, job, Event::Retry { run: stop }, Actor::Program).unwrap();
    let (_, third) = r.running(job);
    r.start_new(job, third);
    assert_eq!(r.look(job, third, STUCK).action, Some(Action::Again));
}

/// 每一種答案照表動手：沒卡住不打斷、同一次接著做；看不出來、看的 AI 起來了卻沒看成停下等你，原因寫是哪一種。
#[test]
fn each_answer_acts_as_the_table_says() {
    let mut r = rig("act-table");
    let cases: [(&str, Value, &str, Option<&str>); 4] = [
        (
            "沒卡住",
            json!({"kind": "passed"}),
            "判斷：沒卡住\n再等等",
            None,
        ),
        (
            "看不出來",
            json!({"kind": "passed"}),
            "判斷：看不出來\n看不到小幫手",
            Some("看不出來（叫它去看的原因：15 分鐘內沒有新動作）"),
        ),
        (
            "出錯",
            json!({"kind": "broken", "reason": "當掉"}),
            "",
            Some("沒看成：沒做完：當掉"),
        ),
        (
            "答案讀不懂",
            json!({"kind": "passed"}),
            "也許",
            Some("沒看成：沒寫建議"),
        ),
    ];
    for (what, outcome, take, want) in cases {
        let (job, run) = r.handed(AI1);
        let c = r.look_as(job, run, outcome, take);
        match want {
            None => {
                assert_eq!(c.action, Some(Action::None), "{what}");
                assert_eq!(r.running(job).1, run, "{what}：打斷了");
            }
            Some(want) => {
                assert_eq!(c.action, Some(Action::Stop), "{what}");
                let (_, reason) = r.stopped(job);
                assert!(reason.contains(want), "{what}：{reason}");
            }
        }
    }
}

/// 看的 AI 自己撞額度、排了 30 分鐘沒派出去：額度的事，記沒看見、不打斷，同一次接著做。
#[test]
fn a_looker_out_of_quota_or_never_sent_interrupts_nothing() {
    let mut r = rig("act-unseen");
    r.cfg.stalls.as_mut().unwrap().limit = std::time::Duration::from_secs(3 * 60 * 60);
    r.restart();
    let (job, run) = r.handed(AI1);
    let c = r.look_as(job, run, json!({"kind": "quota_hit"}), "");
    assert_eq!((c.state, c.action), (State::GaveUp, Some(Action::Unseen)));
    assert_eq!(r.running(job).1, run);

    let (other, orun) = r.handed(AI1);
    r.looking(quiet_key(other, orun, 1));
    let key = quiet_key(other, orun, r.t);
    r.quiet(&[(other, orun)], 45 * MIN, None);
    let c = r.rows(other, orun).into_iter().find(|c| c.key == key);
    let c = c.expect("沒排第二列");
    assert_eq!((c.state, c.action), (State::GaveUp, Some(Action::Unseen)));
    assert_eq!(r.running(other).1, orun);
}

/// 看的時候它又動了：不打斷。做事那支的工人不在：交給「工人不見就重派」，只換一次執行，這一列記已經往下走。
/// 看完時工作已經停下：記已經往下走，不重做、停下的原因不變。
#[test]
fn a_changed_run_is_left_alone() {
    let mut r = rig("act-moved");
    let (job, run) = r.handed(AI1);
    let key = quiet_key(job, run, 1);
    r.looking(key);
    r.ticks(&[(job, run)], 1, Some(r.t));
    r.answer(key, json!({"kind": "passed"}), STUCK);
    r.tick_after(SEC);
    assert_eq!(r.rows(job, run)[0].action, Some(Action::Resumed));
    assert_eq!(r.running(job).1, run);

    let (gone, grun) = r.handed(AI1);
    r.looked_stuck(gone, grun, 1);
    r.sys.w().alive.remove(&r.worker(gone, grun));
    r.ticks(&[], 2, None);
    assert_eq!(r.rows(gone, grun)[0].action, Some(Action::Moved));
    assert_eq!(r.running(gone).1, grun + 1, "重做了兩次");

    let (done, drun) = r.handed(AI1);
    r.looked_stuck(done, drun, 1);
    let reason = "交了結果".to_string();
    send(
        &r.h,
        done,
        Event::Failed { run: drun, reason },
        Actor::Program,
    )
    .unwrap();
    r.tick_after(SEC);
    assert_eq!(r.rows(done, drun)[0].action, Some(Action::Moved));
    assert!(matches!(
        r.status(done),
        Status::WaitingYou { why: Why::Failed { ref reason }, .. } if reason == "交了結果"
    ));
}

/// 一直重複同一動作那種：響的時候它本來就一直在動，看的時候又動了也照答案動手；判卡住就停掉重做，只重做一次。
/// 把它歸進「安靜」那種、照又動了判（`store/stall.rs` 的 `judge`），這裡會記成不打斷而紅。
#[test]
fn a_repeat_ring_acts_even_while_it_keeps_moving() {
    let mut r = rig("act-repeat");
    let (job, run) = r.handed(AI1);
    let key = Key {
        job,
        run,
        ring: Ring::Repeat,
        mark: 1,
    };
    r.looking(key);
    r.ticks(&[(job, run)], 1, Some(r.t));
    r.answer(key, json!({"kind": "passed"}), STUCK);
    r.tick_after(SEC);
    let c = r.rows(job, run).into_iter().find(|c| c.key == key).unwrap();
    assert_eq!(c.action, Some(Action::Again));
    let (_, new) = r.running(job);
    assert_ne!(new, run, "沒換一次執行");
    r.ticks(&[], 2, None);
    assert_eq!(r.running(job).1, new, "同一列重做了兩次");
}

/// 同一次執行已經看完 3 次又響：停下等你，原因附前 3 次。
#[test]
fn a_fourth_ring_waits_for_you_with_the_three_looks() {
    let mut r = rig("act-capped");
    let (job, run) = r.handed(AI1);
    for mark in 1..=3 {
        r.put(quiet_key(job, run, mark), State::Done);
    }
    r.quiet(&[(job, run)], 15 * MIN, None);
    r.until("滿 3 次沒停下", |r| {
        matches!(r.status(job), Status::WaitingYou { .. })
    });
    let capped = r.rows(job, run).into_iter().last().unwrap();
    assert_eq!(
        (capped.state, capped.action),
        (State::Capped, Some(Action::Stop))
    );
    let (_, reason) = r.stopped(job);
    assert!(reason.contains("已經請另一個 AI 看過 3 次"), "{reason}");
    assert_eq!(reason.matches("判斷：沒卡住").count(), 3, "{reason}");
}

/// 看完到動手之間控制程式重開：重開後照樣補做。同一輪兩列都判卡住：只重做一次，另一列記已經往下走。
/// 這一版之前就看完的列（資料檔補記 before）不動手。
#[test]
fn every_row_is_acted_on_once() {
    let mut r = rig("act-once");
    let (old, orun) = r.handed(AI1);
    r.looked_stuck(old, orun, 1);
    r.sql("UPDATE stall_checks SET action = 'before'");
    let (job, run) = r.handed(AI1);
    r.looked_stuck(job, run, 1);
    r.looked_stuck(job, run, 2);
    r.restart();
    r.tick_after(SEC);
    let got: Vec<_> = r.rows(job, run).iter().map(|c| c.action).collect();
    assert_eq!(got, [Some(Action::Again), Some(Action::Moved)]);
    assert_ne!(r.running(job).1, run);
    assert_eq!(r.running(old).1, orun, "上線前看完的動手了");
}

/// 「看到卡住」只收程式送的：從網頁、指令送都被拒，工作不動。
#[test]
fn only_the_program_may_say_stalled() {
    let r = rig("act-door");
    let job = r.open_with(AI1);
    let (_, run) = r.running(job);
    let seen = match Reader::open(&r.db).unwrap().job(job).unwrap().unwrap() {
        Read::Ok(j) => j.row.version,
        Read::Unreadable(u) => panic!("{}", u.error),
    };
    for actor in [Actor::Web { seen }, Actor::Cli { seen }] {
        let found = "卡住了".to_string();
        let got = send(&r.h, job, Event::Stalled { run, found }, actor);
        assert!(
            matches!(got, Err(StoreError::Refused(Refusal::NotNow))),
            "{got:?}"
        );
    }
    assert_eq!(r.running(job).1, run);
}

/// 做滿 90 分鐘那種：響的時候它可能一直在動，看的時候又動了也照答案動手；判卡住就停掉重做。
/// 把它歸進「安靜」那種、照又動了判（`store/stall.rs` 的 `judge`），這裡會記成不打斷而紅。
#[test]
fn a_long_ring_acts_even_while_it_keeps_moving() {
    let mut r = rig("act-long");
    let (job, run) = r.handed(AI1);
    let key = long_key(job, run, 1);
    r.looking(key);
    r.ticks(&[(job, run)], 1, Some(r.t));
    r.answer(key, json!({"kind": "passed"}), STUCK);
    r.tick_after(SEC);
    let c = r.rows(job, run).into_iter().find(|c| c.key == key).unwrap();
    assert_eq!(c.action, Some(Action::Again));
    assert_ne!(r.running(job).1, run, "沒換一次執行");
}

/// 做滿 90 分鐘那種看完 3 次都說沒卡住、第 4 回（360 分鐘）又響：停下等你，原因寫做滿 360 分鐘與前 3 次。
#[test]
fn a_fourth_long_ring_waits_for_you_with_how_long() {
    let mut r = rig("act-long-capped");
    let (job, run) = r.handed(AI1);
    let handed = r.t;
    for k in 1..=3 {
        r.put(long_key(job, run, k), State::Done);
    }
    r.busy(&[(job, run)], 4 * LONG_MIN * MIN);
    r.until("第 4 回沒停下", |r| {
        matches!(r.status(job), Status::WaitingYou { .. })
    });
    let capped = r
        .rows(job, run)
        .into_iter()
        .find(|c| c.key == long_key(job, run, 4));
    let capped = capped.expect("沒排第 4 回");
    assert_eq!(
        (capped.state, capped.action),
        (State::Capped, Some(Action::Stop))
    );
    let (_, reason) = r.stopped(job);
    let words = long_words(4);
    assert!(
        reason.contains(&format!("已經請另一個 AI 看過 3 次，又響了（{words}）")),
        "{reason}"
    );
    assert_eq!(words, format!("這一格做滿 {} 分鐘", 4 * LONG_MIN));
    assert_eq!(reason.matches("判斷：沒卡住").count(), 3, "{reason}");
    assert!(r.t >= handed + 4 * LONG_MIN * MIN);
}

/// 做滿 90 分鐘那種連續 3 回都沒派出去（排不到、看的 AI 撞額度）：派不出去等於看不出來，停下等你。
/// 前兩回照舊不打斷；中間有一回看成了不算連續；安靜那種連續沒派出去照舊不打斷。拿掉 `unseen_in_a_row` 這裡紅。
#[test]
fn three_unseen_long_rounds_in_a_row_wait_for_you() {
    let mut r = rig("act-long-unseen");
    let (job, run) = r.handed(AI1);
    for k in 1..=3 {
        r.put(long_key(job, run, k), State::GaveUp);
    }
    r.sql(&format!(
        "UPDATE stall_checks SET why = '排了 30 分鐘還沒派出去', detail = '{}' WHERE job_id = {job} AND mark = 3",
        long_words(3)
    ));
    r.tick_after(SEC);
    let got: Vec<_> = r.rows(job, run).iter().map(|c| c.action).collect();
    assert_eq!(
        got,
        [
            Some(Action::Unseen),
            Some(Action::Unseen),
            Some(Action::Stop)
        ]
    );
    let (_, reason) = r.stopped(job);
    assert!(
        reason.contains("連續 3 回都沒能去看")
            && reason.contains("這一格做滿 270 分鐘")
            && reason.contains("排了 30 分鐘還沒派出去"),
        "{reason}"
    );

    let (seen, srun) = r.handed(AI1);
    r.put(long_key(seen, srun, 1), State::GaveUp);
    r.put(long_key(seen, srun, 2), State::Done);
    r.put(long_key(seen, srun, 3), State::GaveUp);
    r.put(long_key(seen, srun, 4), State::GaveUp);
    let (quiet, qrun) = r.handed(AI1);
    for mark in 1..=3 {
        r.put(quiet_key(quiet, qrun, mark), State::GaveUp);
    }
    // 第 1 回看成、之後連續 3 回沒派出去：算的是最近 3 回，照樣停下。
    let (later, lrun) = r.handed(AI1);
    r.put(long_key(later, lrun, 1), State::Done);
    for k in 2..=4 {
        r.put(long_key(later, lrun, k), State::GaveUp);
    }
    r.tick_after(SEC);
    assert!(
        matches!(r.status(later), Status::WaitingYou { .. }),
        "第 1 回看成過，之後連續 3 回沒派出去卻沒停下"
    );
    assert_eq!(r.running(seen).1, srun, "中間看成過一回還停下");
    assert_eq!(r.running(quiet).1, qrun, "安靜那種連續沒派出去就停下");
}
