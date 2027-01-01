//! 停下後另一個 AI 還在查、查完可能由程式自己處理的，先不列給使用者（`store/checkup.rs` 的 `hidden_until`）：
//! 網頁放在做組（`checking`）、通知不算、`job list` 不說等你，按鈕照樣按得動；查完判等你、沒查出來、過了最晚才列給你，
//! 而且算成新的（查的期間看過也一樣）。查完三種答案都會等你的停下，停下那一刻就列給你。
//!
//! 邊界：用 `checkup_flow.rs` 的 `Rig`（假的系統、時間、查的工人；真的資料檔、寫入、`Watcher`）。
//! 判「三種答案代進判斷表」每一列的例子在 `foreman-core/tests/recover_rules.rs` 的 `may_act_each_row`。
//! 拿掉 `hidden_until` 裡任一道（代進判斷表、最晚、沒查出來就列、查完程式還沒判也藏），下面至少一支紅。

#![allow(clippy::unwrap_used, clippy::expect_used)]

use crate::checkup_flow::{AI1, MERGE1, Rig, quick, rig};
use foreman::cmd_job::text::{Steps, where_at};
use foreman::store::checkup::{CheckupWrite, Fault, LIMIT, To, WAIT};
use foreman::store::read::Reader;
use foreman::store::{Act, Actor, JobId, Millis, Read, Readable};
use foreman_core::decide::{Event, Status};
use serde_json::Value;
use store_common::send;

mod store_common;

const AGAIN: &str = "判斷：碰巧\n重跑";
const ASK: &str = "判斷：等使用者\n看一下";

impl Rig {
    /// 讓第 `run` 次沒做完停下；`changed` 是那一格跑的時候不該動的檔變了。回停下那次的編號。
    fn stop_broken(&self, job: JobId, run: u64, changed: bool) -> u64 {
        let reason = "逾時".to_string();
        let mut act = Act::new(job, Event::Broken { run, reason }, Actor::Program);
        act.changed = changed.then(|| "盯著的檔變了".to_string());
        self.h.apply(act).unwrap();
        self.stop_run(job)
    }

    fn readable(&self, job: JobId) -> Readable {
        match Reader::open(&self.db).unwrap().job(job).unwrap().unwrap() {
            Read::Ok(r) => *r,
            Read::Unreadable(u) => panic!("{}", u.error),
        }
    }

    /// 網頁上這一件（`now` 是組資料的時間）。
    fn card(&self, job: JobId, now: Millis) -> Value {
        let home = foreman::web::data::home(&Reader::open(&self.db).unwrap(), now).unwrap();
        let jobs = home["jobs"].as_array().unwrap();
        jobs.iter().find(|j| j["id"] == job).unwrap().clone()
    }

    fn web_state(&self, job: JobId, now: Millis) -> String {
        self.card(job, now)["state"].as_str().unwrap().to_string()
    }

    /// 通知那邊算它在等你沒。
    fn notified(&self, job: JobId, now: Millis) -> bool {
        let waits = foreman::notify::waits(&Reader::open(&self.db).unwrap(), now).unwrap();
        waits.iter().any(|w| w.job == job)
    }

    /// `job list` 那一行。
    fn listed_line(&self, job: JobId, now: Millis) -> String {
        let r = self.readable(job);
        where_at(&r, None, &Steps::new(r.table.as_ref()), now)
    }

    /// 巡查寫沒查出來（巡查收掉那一列走的同一支）。
    fn give_up(&self, job: JobId, run: u64, now: Millis) {
        let w = CheckupWrite {
            job,
            run,
            to: To::GaveUp(Fault::Own),
            verdict: None,
            found: None,
            advice: None,
            why: Some("查的 AI 沒交出能用的答案".to_string()),
            now,
        };
        assert!(self.h.checkup(w).unwrap(), "那一列應該還沒查完");
    }

    /// 查的 AI 交判斷、巡一輪。
    fn answered(&mut self, job: JobId, run: u64, take: &str) {
        self.until_running(job, run);
        self.found(job, run, take);
        self.tick();
    }
}

/// 藏的期間：網頁放在做組、點開照樣有失敗卡與〔重試〕、通知不算、`job list` 不說等你；按〔重試〕照樣收。
#[test]
fn while_checking_it_is_not_listed() {
    let r = rig("hide-while", quick);
    let job = r.open_with(AI1);
    let run = r.stop_broken(job, 1, false);
    let now = r.t;
    let card = r.card(job, now);
    assert_eq!(card["state"], "checking");
    assert_eq!(card["you"]["kind"], "failed", "點開照樣畫失敗卡");
    assert_eq!(card["you"]["detail"]["checkup"]["state"], "waiting");
    assert_eq!(card["buttons"]["B21"]["can"], true, "〔重試〕照樣按得動");
    assert!(!r.notified(job, now), "藏的期間不送通知");
    let line = r.listed_line(job, now);
    assert!(line.contains("另一個 AI 在查原因"), "{line}");
    assert!(!line.contains("等你："), "{line}");

    let seen = r.status(job).1;
    send(&r.h, job, Event::Retry { run }, Actor::Cli { seen }).unwrap();
    assert!(matches!(r.status(job).0, Status::Running { .. }));
}

/// 查完判「再跑一次多半會過」、程式自己重跑：從停下到重跑，通知那邊一次都沒算它。
/// 拿掉「查完、程式還沒判也藏」或「代進判斷表」，查完那一刻會被算進等你。
#[test]
fn again_is_never_listed() {
    let mut r = rig("hide-again", quick);
    let job = r.open_with(AI1);
    let run = r.stop_broken(job, 1, false);
    assert!(!r.notified(job, r.t));
    r.until_running(job, run);
    assert!(!r.notified(job, r.t));
    assert_eq!(r.web_state(job, r.t), "checking");
    r.found(job, run, AGAIN);
    // 查完、巡查還沒照答案判的那一刻也不算。
    r.sql("UPDATE checkups SET state = 'done', verdict = 'again' WHERE job_id = 1");
    assert!(!r.notified(job, r.t), "查完還沒判也還在藏");
    assert_eq!(r.web_state(job, r.t), "checking");
    r.sql("UPDATE checkups SET state = 'running', verdict = NULL WHERE job_id = 1");
    r.tick();
    assert!(
        matches!(r.status(job).0, Status::Running { .. }),
        "程式自己重跑"
    );
    assert!(!r.notified(job, r.t));
}

/// 查完判「要你決定」、沒查出來：馬上列給你、送通知，而且算成新的——網頁的 `changed_at` 就是列出來那刻，
/// 查的期間看過（B78 記的時間早於它）也照樣是新的；查的期間按的「有新動靜再說」也被叫回來。
#[test]
fn wait_and_gave_up_are_listed_as_new() {
    for (name, gave_up) in [("要你決定", false), ("沒查出來", true)] {
        let mut r = rig(&format!("hide-listed-{gave_up}"), quick);
        let job = r.open_with(AI1);
        let run = r.stop_broken(job, 1, false);
        let during = r.t;
        let before = r.card(job, during)["changed_at"].as_i64().unwrap();
        r.sql(&format!(
            "INSERT INTO snoozes (job_id, until, on_news, pressed_at) VALUES (1, NULL, 1, {during})"
        ));
        assert_eq!(
            r.web_state(job, during),
            "checking",
            "{name}：查的期間排在晚點提醒前面"
        );
        r.tick_after(60_000);
        let listed = r.t;
        if gave_up {
            r.give_up(job, run, listed);
        } else {
            r.answered(job, run, ASK);
        }
        let now = r.t;
        let card = r.card(job, now);
        assert_eq!(card["state"], "failed", "{name}");
        let changed = card["changed_at"].as_i64().unwrap();
        assert!(
            changed > before && changed > during,
            "{name}：列出來要算成新的"
        );
        assert!(
            changed >= listed && changed <= now,
            "{name}：新的從列出來那刻算"
        );
        assert!(r.notified(job, now), "{name}：列出來要送通知");
        let line = r.listed_line(job, now);
        assert!(line.contains("等你："), "{name}：{line}");
    }
}

/// 一直沒結果：過了最晚就列給你（不用誰寫入，讀的那層照時間算）；列出來那刻算最晚那刻，
/// 之後再收成沒查出來不會又變新的一次。拿掉「最晚」這條會一直藏著。
#[test]
fn past_due_is_listed_once() {
    let r = rig("hide-due", quick);
    let job = r.open_with(AI1);
    let run = r.stop_broken(job, 1, false);
    let row = r.row(job, run).unwrap();
    let ms = |d: std::time::Duration| Millis::try_from(d.as_millis()).unwrap();
    let due = row.at + ms(WAIT) + ms(LIMIT);
    assert_eq!(r.web_state(job, due - 1), "checking");
    assert!(!r.notified(job, due - 1));
    let card = r.card(job, due);
    assert_eq!(card["state"], "failed", "過了最晚就列給你");
    assert_eq!(card["changed_at"].as_i64().unwrap(), due);
    assert!(r.notified(job, due));
    r.give_up(job, run, due + 60_000);
    let card = r.card(job, due + 120_000);
    assert_eq!(card["state"], "failed");
    assert_eq!(
        card["changed_at"].as_i64().unwrap(),
        due,
        "已經列出來過，收成沒查出來不再變新的"
    );
}

/// 查完一定等你的停下，停下那一刻就列給你；查完判等你也不算新動靜（按過「有新動靜再說」的不被叫回來）。
/// 拿掉「代進判斷表」這道，這幾列會被藏起來。
#[test]
fn always_waiting_stops_are_listed_at_once() {
    let no_tests = "INSERT INTO checks (job_id, run, place, total, red, skipped, flaky, at, outcome, full) \
                    VALUES (1, 1, 'local', 0, '[]', '[]', '[]', 0, 'stopped', 1)";
    let no_pr = "INSERT INTO prs (job_id, number, url, head, state, approved_head, approved_at, updated_at) \
                 VALUES (1, 1, 'https://github.com/o/p/pull/1', 'abc', 'checking', NULL, NULL, 0)";
    let rows: [(&str, &str, bool, Option<&str>); 3] = [
        ("不該動的檔變了", AI1, true, None),
        ("一個測試都沒跑到", AI1, false, Some(no_tests)),
        (
            "合併那格沒按過、合併那格沒寫退回處",
            MERGE1,
            false,
            Some(no_pr),
        ),
    ];
    for (i, (name, table, changed, sql)) in rows.into_iter().enumerate() {
        let mut r = rig(&format!("hide-never-{i}"), quick);
        let job = r.open_with(table);
        let run = r.stop_broken(job, 1, changed);
        if let Some(sql) = sql {
            r.sql(sql);
        }
        let now = r.t;
        assert_eq!(r.web_state(job, now), "failed", "{name}");
        assert!(r.notified(job, now), "{name}");
        assert!(r.readable(job).you.unwrap().hidden.is_none(), "{name}");
        let before = r.card(job, now)["changed_at"].as_i64().unwrap();
        r.sql(&format!(
            "INSERT INTO snoozes (job_id, until, on_news, pressed_at) VALUES (1, NULL, 1, {now})"
        ));
        r.answered(job, run, AGAIN);
        let card = r.card(job, r.t);
        assert_eq!(card["state"], "snoozed", "{name}：查完不算新動靜");
        assert_eq!(card["changed_at"].as_i64().unwrap(), before, "{name}");
    }
}

/// 藏不藏讀壞（讀不到 PR 狀態）：照常列給你，那件工作照樣讀得出來。
#[test]
fn unreadable_means_listed() {
    let r = rig("hide-broken-read", quick);
    let job = r.open_with(AI1);
    r.stop_broken(job, 1, false);
    assert!(r.readable(job).you.unwrap().hidden.is_some());
    r.sql("ALTER TABLE prs RENAME TO prs_gone");
    let you = r.readable(job).you.expect("照樣讀得出來、照樣等你");
    assert!(you.hidden.is_none(), "讀壞當不藏");
    assert!(!you.checking(r.t));
}
