//! 通知到 Google Chat：什麼時候送、送什麼（`notify::Notifier`，時間由測試給），與送一則的結果怎麼分（`chat::send`）。
//!
//! 邊界：判斷那半用給定的時間、不碰檔案與時鐘；只有晚點提醒那支開真的資料檔再讀，哪些原因算全停直接問 `Gate`。
//! 送的那半叫真的 `curl`，收件端是測試自己在 127.0.0.1 開的假的，不送到 Google。
//! 保護不到：接上真的 `foreman run`（tests/cli_notify.rs）、foreman 停了那則（tests/service_install.rs）。
#![allow(clippy::unwrap_used, clippy::expect_used)]

use foreman::notify::chat::{Load, Sent, Webhook, load, send};
use foreman::notify::{Notifier, Saved, Times, Wait, waits};
use foreman::store::read::Reader;
use foreman::store::writer::Writer;
use foreman::store::{JobId, MarkAct, Millis};
use foreman::worker::gate::{Blocked, Gate, Why};
use std::collections::{BTreeMap, BTreeSet};
use std::io::{Read, Write};
use std::net::TcpListener;
use std::time::Duration;

mod engine_common;
mod store_common;

const MIN: Millis = 60_000;
const T0: Millis = 1_766_649_600_000;
const ROOM: &str = "room-a";
const PAGE: &str = "http://127.0.0.1:7341/";

fn wait(job: JobId, since: Millis) -> Wait {
    Wait {
        job,
        key: format!("approve_plan:{since}"),
        questions: BTreeSet::new(),
        since: Some(since),
        what: "等你核准計畫",
    }
}

fn failed() -> Sent {
    Sent::Failed("連不上".to_string())
}

/// 存一次、讀回來再開：重開 foreman。
fn reopen(n: &Notifier, now: Millis) -> Notifier {
    let saved: Option<Saved> = n
        .to_save()
        .map(|s| serde_json::from_str(&serde_json::to_string(s).unwrap()).unwrap());
    Notifier::open(saved, now, Some(PAGE.to_string()), Times::normal())
}

/// 已經說過「接好了」的一支，`T0` 那刻開著、`gap` 已經過了。
fn ready() -> Notifier {
    let start = T0 - 10 * MIN;
    let mut n = Notifier::open(None, start, Some(PAGE.to_string()), Times::normal());
    let hello = n.next(start, ROOM, Some(Vec::new()), None).unwrap();
    assert!(hello.starts_with("foreman 的通知接好了\n<http"), "{hello}");
    n.done(start, &Sent::Ok);
    n
}

/// 每分鐘問一次、送的都成功，收到幾則。
fn told(n: &mut Notifier, from: Millis, minutes: i64, waits: &[Wait]) -> Vec<String> {
    let mut out = Vec::new();
    for m in 0..minutes {
        let now = from + m * MIN;
        if let Some(text) = n.next(now, ROOM, Some(waits.to_vec()), None) {
            n.done(now, &Sent::Ok);
            out.push(text);
        }
    }
    out
}

#[test]
fn stops_within_a_minute_become_one_message_and_are_told_once() {
    let mut n = ready();
    let all = [wait(12, T0), wait(98, T0 + 20_000), wait(87, T0 + 50_000)];
    assert_eq!(
        n.next(T0 + 50_000, ROOM, Some(all.to_vec()), None),
        None,
        "還不滿一分鐘"
    );
    let text = n.next(T0 + MIN, ROOM, Some(all.to_vec()), None).unwrap();
    assert_eq!(
        text,
        "foreman：3 件在等你\n• #12 等你核准計畫\n• #98 等你核准計畫\n• #87 等你核准計畫\n<http://127.0.0.1:7341/|打開首頁>（要在跑 foreman 的那台電腦上開）"
    );
    n.done(T0 + MIN, &Sent::Ok);
    assert_eq!(
        told(&mut n, T0 + 2 * MIN, 600, &all),
        Vec::<String>::new(),
        "同一件又說一次"
    );
    // 重開（好好停下）也不再說。
    n.stopping(T0 + 700 * MIN);
    let mut n = reopen(&n, T0 + 701 * MIN);
    assert_eq!(told(&mut n, T0 + 701 * MIN, 60, &all), Vec::<String>::new());
    // 處理掉、之後又停下（或晚點提醒到期，鑰匙一樣）：再說一次。
    n.next(T0 + 800 * MIN, ROOM, Some(all[1..].to_vec()), None);
    let again = told(&mut n, T0 + 801 * MIN, 60, &all);
    assert_eq!(again.len(), 1, "{again:?}");
    assert!(
        again[0].starts_with("foreman：1 件在等你\n• #12 "),
        "{again:?}"
    );
}

#[test]
fn handled_within_a_minute_is_never_told_and_two_messages_keep_apart() {
    let mut n = ready();
    assert_eq!(
        n.next(T0 + 40_000, ROOM, Some(vec![wait(1, T0)]), None),
        None
    );
    assert_eq!(told(&mut n, T0 + MIN, 30, &[]), Vec::<String>::new());
    let t = T0 + 40 * MIN;
    n.next(t, ROOM, Some(vec![wait(2, t - MIN)]), None).unwrap();
    n.done(t, &Sent::Ok);
    let both = vec![wait(2, t - MIN), wait(3, t)];
    assert_eq!(
        n.next(t + 4 * MIN, ROOM, Some(both.clone()), None),
        None,
        "隔不到 5 分鐘"
    );
    // 重開之後照樣隔開。
    n.stopping(t + 4 * MIN);
    let mut n = reopen(&n, t + 4 * MIN);
    assert_eq!(
        n.next(t + 4 * MIN + 1, ROOM, Some(both.clone()), None),
        None
    );
    assert!(n.next(t + 5 * MIN, ROOM, Some(both), None).is_some());
}

#[test]
fn answering_one_of_two_questions_is_not_news() {
    let mut n = ready();
    let ask = |ids: &[i64]| Wait {
        key: format!("choose:{}", ids[0]),
        questions: ids.iter().copied().collect(),
        ..wait(5, T0)
    };
    assert_eq!(told(&mut n, T0 + MIN, 10, &[ask(&[7, 8])]).len(), 1);
    assert_eq!(told(&mut n, T0 + 20 * MIN, 10, &[ask(&[8])]).len(), 0);
    assert_eq!(
        told(&mut n, T0 + 40 * MIN, 10, &[ask(&[8, 9])]).len(),
        1,
        "新的一題要說"
    );
}

#[test]
fn more_than_ten_are_counted_not_listed() {
    let mut n = ready();
    let all: Vec<Wait> = (1..=13).map(|j| wait(j, T0)).collect();
    let text = n.next(T0 + MIN, ROOM, Some(all), None).unwrap();
    assert!(
        text.starts_with("foreman：13 件在等你\n") && text.contains("\n還有 3 件\n"),
        "{text}"
    );
    assert_eq!(text.matches('•').count(), 10);
}

#[test]
fn a_failed_message_is_tried_four_times_then_waits_for_news() {
    let mut n = ready();
    let one = vec![wait(1, T0)];
    let mut tried = Vec::new();
    for sec in 0..(6 * 3600 / 5) {
        let now = T0 + MIN + sec * 5_000;
        if n.next(now, ROOM, Some(one.clone()), None).is_some() {
            n.done(now, &failed());
            tried.push((now - T0) / MIN);
        }
    }
    assert_eq!(tried, [1, 2, 7, 37], "第一次之後隔 1、5、30 分鐘");
    // 有新的事：兩件一起送。
    let t = T0 + 400 * MIN;
    let two = vec![wait(1, T0), wait(2, t - MIN)];
    let text = n.next(t, ROOM, Some(two), None).unwrap();
    assert!(
        text.contains("#1 ") && text.contains("#2 "),
        "沒送到的那件要一起說：{text}"
    );
}

/// 每 5 秒問一次、都沒送到，回第幾分鐘送的。
fn all_failed(n: &mut Notifier, from: Millis, minutes: i64, waits: &[Wait]) -> Vec<Millis> {
    let mut tried = Vec::new();
    for tick in 0..(minutes * 12) {
        let now = from + tick * 5_000;
        if n.next(now, ROOM, Some(waits.to_vec()), None).is_some() {
            n.done(now, &failed());
            tried.push((now - from) / MIN);
        }
    }
    tried
}

#[test]
fn a_stop_that_was_not_delivered_is_tried_again_like_the_rest() {
    let crashed = || reopen(&ready(), T0);
    assert_eq!(all_failed(&mut crashed(), T0, 300, &[]), [1, 2, 7, 37]);
    // 放棄之後有新的一件：停過的一起說，不等滿一小時。
    let mut n = crashed();
    all_failed(&mut n, T0, 40, &[]);
    let t = T0 + 45 * MIN;
    let one = vec![wait(1, t - MIN)];
    let text = n.next(t, ROOM, Some(one), None).unwrap();
    assert!(
        text.starts_with("foreman 停過，") && text.contains("#1 "),
        "{text}"
    );
    // 記不進檔、沒送：寫得進去就馬上接著送。
    let mut n = crashed();
    n.next(T0 + MIN, ROOM, Some(Vec::new()), None).unwrap();
    n.cancel();
    let next = n.next(T0 + MIN + 5_000, ROOM, Some(Vec::new()), None);
    assert!(next.is_some_and(|t| t.starts_with("foreman 停過，")));
}

#[test]
fn another_matter_gets_its_own_four_tries_and_an_answer_is_not_one() {
    let mut n = ready();
    assert_eq!(all_failed(&mut n, T0 + MIN, 3, &[wait(1, T0)]), [0, 1]);
    // 那件處理掉了；隔天另一件從頭算。
    let t = T0 + 1_000 * MIN;
    assert_eq!(all_failed(&mut n, t - MIN, 1, &[]), Vec::<Millis>::new());
    let day = all_failed(&mut n, t, 300, &[wait(2, t - MIN)]);
    assert_eq!(day, [0, 1, 6, 36]);
    // 上一件還在重試時多了一件：也有自己的四次。
    let mut n = ready();
    let first = all_failed(&mut n, T0 + MIN, 10, &[wait(1, T0)]);
    assert_eq!(first, [0, 1, 6]);
    let next = all_failed(&mut n, T0 + 11 * MIN, 300, &[wait(2, T0 + 10 * MIN)]);
    assert_eq!(next.len(), 4, "{next:?}");
    // 每分鐘多一件、一直送不到：從頭算的次數不會變成每分鐘送一次。
    let mut busy = ready();
    let mut sent = 0;
    for tick in 0..(30 * 12) {
        let now = T0 + MIN + tick * 5_000;
        let all: Vec<Wait> = (0..=tick / 12).map(|m| wait(m + 1, T0 + m * MIN)).collect();
        if busy.next(now, ROOM, Some(all), None).is_some() {
            busy.done(now, &failed());
            sent += 1;
        }
    }
    assert!((4..=8).contains(&sent), "{sent}");
    // 放棄之後按晚點提醒，到期回來（鑰匙一樣）：再說一次。
    let later = T0 + 400 * MIN;
    n.next(later, ROOM, Some(Vec::new()), None);
    let back = told(&mut n, later + MIN, 60, &[wait(2, T0 + 10 * MIN)]);
    assert_eq!(back.len(), 1, "{back:?}");

    let mut n = ready();
    let ask = |ids: &[i64]| Wait {
        questions: ids.iter().copied().collect(),
        ..wait(5, T0)
    };
    assert_eq!(all_failed(&mut n, T0 + MIN, 300, &[ask(&[7, 8])]).len(), 4);
    let left = all_failed(&mut n, T0 + 400 * MIN, 300, &[ask(&[8])]);
    assert_eq!(left, Vec::<Millis>::new(), "答掉一題又送");
}

#[test]
fn a_refused_message_waits_for_another_webhook() {
    let mut n = ready();
    let one = vec![wait(1, T0)];
    n.next(T0 + MIN, ROOM, Some(one.clone()), None).unwrap();
    n.done(T0 + MIN, &Sent::Refused("回 404".to_string()));
    let more = vec![wait(1, T0), wait(2, T0 + 5 * MIN)];
    for m in 2..200 {
        assert_eq!(n.next(T0 + m * MIN, ROOM, Some(more.clone()), None), None);
    }
    // 換了網址：馬上說接好了，帶上現在在等的。
    let text = n.next(T0 + 200 * MIN, "room-b", Some(more), None).unwrap();
    assert!(
        text.starts_with("foreman 的通知接好了\nforeman：2 件在等你\n"),
        "{text}"
    );
}

#[test]
fn taking_the_webhook_away_forgets_everything() {
    let mut n = ready();
    n.off();
    assert!(n.to_save().is_none(), "沒有網址不存檔");
    let text = n.next(T0, ROOM, Some(vec![wait(1, T0)]), None).unwrap();
    assert!(
        text.starts_with("foreman 的通知接好了\nforeman：1 件"),
        "{text}"
    );
}

/// 每次活 `live` 秒就當掉、1 秒後起來，跑 `hours` 小時；在等你的那件 `T0` 起一直在。回（幾點，內容）。
fn crash_loop(live: i64, hours: i64) -> Vec<(Millis, String)> {
    let mut n = ready();
    let (mut now, mut out) = (T0, Vec::new());
    while now < T0 + hours * 60 * MIN {
        n = reopen(&n, now);
        for _ in 0..(live / 5) {
            if let Some(text) = n.next(now, ROOM, Some(vec![wait(1, T0)]), None) {
                n.done(now, &Sent::Ok);
                out.push((now - T0, text));
            }
            n.beat(now);
            now += 5_000;
        }
        now += 1_000;
    }
    out
}

#[test]
fn crashing_over_and_over_is_told_once_an_hour_and_nothing_is_lost() {
    for live in [10, 20, 50, 70, 300] {
        let got = crash_loop(live, 6);
        let stops: Vec<Millis> = (got.iter())
            .filter(|(_, t)| t.contains("停過"))
            .map(|(at, _)| *at)
            .collect();
        let jobs = got.iter().filter(|(_, t)| t.contains("• #1 ")).count();
        assert_eq!(jobs, 1, "每次活 {live} 秒：{got:?}");
        assert!((5..=7).contains(&stops.len()), "每次活 {live} 秒：{got:?}");
        assert!(
            stops[0] <= 7 * MIN,
            "每次活 {live} 秒，第一則太晚：{stops:?}"
        );
        assert!(
            stops.windows(2).all(|w| w[1] - w[0] >= 60 * MIN),
            "{stops:?}"
        );
    }
    // 活不滿一分鐘的，第 3 次起來就說。
    let first = &crash_loop(20, 1)[0];
    assert!(
        first.0 < MIN && first.1.starts_with("foreman 停過 3 次，最近一次大約 "),
        "{first:?}"
    );
}

#[test]
fn your_own_restart_is_silent_but_a_crash_right_after_counts() {
    let restart = |away: Millis| {
        let mut n = ready();
        n.stopping(T0);
        reopen(&n, T0 + away)
    };
    let mut n = restart(5 * MIN);
    assert_eq!(told(&mut n, T0 + 5 * MIN, 30, &[]), Vec::<String>::new());
    // 中間時鐘被校正往回也一樣。
    let mut n = restart(-5_000);
    assert_eq!(told(&mut n, T0, 30, &[]), Vec::<String>::new());
    let mut n = restart(11 * MIN);
    let late = told(&mut n, T0 + 11 * MIN, 30, &[]);
    assert_eq!(late.len(), 1, "超過 10 分鐘才回來要說：{late:?}");
    assert!(late[0].starts_with("foreman 停過，大約 "), "{late:?}");
    // 換版後新版馬上當掉：`stopped` 一起來就清掉了，算停過。
    let n = restart(MIN);
    let mut n = reopen(&n, T0 + MIN + 20_000);
    assert_eq!(told(&mut n, T0 + 2 * MIN, 30, &[]).len(), 1);
}

#[test]
fn stuck_is_told_once_and_not_for_a_single_glance() {
    let mut n = ready();
    let since = T0 - 3 * MIN;
    assert_eq!(
        n.next(T0, ROOM, None, Some(since)),
        None,
        "只看到一次：可能是電腦剛睡醒"
    );
    assert_eq!(n.next(T0 + 5_000, ROOM, None, None), None);
    assert_eq!(n.next(T0 + 10_000, ROOM, None, Some(since)), None);
    let text = n.next(T0 + 15_000, ROOM, None, Some(since)).unwrap();
    assert!(text.starts_with("foreman 卡住了，從 "), "{text}");
    n.done(T0 + 15_000, &Sent::Ok);
    for m in 1..300 {
        assert_eq!(
            n.next(T0 + m * MIN, ROOM, None, Some(since)),
            None,
            "停多久都只說一次"
        );
    }
}

#[test]
fn a_delivered_stop_is_not_said_again() {
    let mut n = reopen(&ready(), T0);
    let got = told(&mut n, T0, 200, &[]);
    assert_eq!(got.len(), 1, "{got:?}");
}

#[test]
fn the_stop_time_follows_the_last_time_it_was_alive() {
    let mut n = Notifier::open(None, T0, Some(PAGE.to_string()), Times::normal());
    n.next(T0, ROOM, Some(Vec::new()), None).unwrap();
    n.done(T0, &Sent::Ok);
    n.beat(T0 + 30 * MIN);
    // 沒好好停就重開。
    let mut n = reopen(&n, T0 + 31 * MIN);
    let got = told(&mut n, T0 + 31 * MIN, 10, &[]);
    assert!(
        got[0].starts_with("foreman 停過，大約 16:30 停、16:31 起來"),
        "{got:?}"
    );
}

#[test]
fn a_new_job_does_not_wait_behind_one_that_was_given_up() {
    let mut n = ready();
    let one = wait(1, T0);
    let first = all_failed(&mut n, T0 + MIN, 60, std::slice::from_ref(&one));
    assert_eq!(first.len(), 4);
    // #1 放棄了還在等；#2 試三次沒送到就處理掉。
    let t = T0 + 100 * MIN;
    let two = [one.clone(), wait(2, t - MIN)];
    assert_eq!(all_failed(&mut n, t, 7, &two), [0, 1, 6]);
    let gone = all_failed(&mut n, t + 7 * MIN, 1, std::slice::from_ref(&one));
    assert_eq!(gone, Vec::<Millis>::new());
    // #3 不必等到 #2 原本的下一次（30 分鐘後）。
    let u = t + 8 * MIN;
    let got = all_failed(&mut n, u, 60, &[one, wait(3, u - MIN)]);
    assert!(got[0] <= 5, "{got:?}");
}

#[test]
fn a_snoozed_job_is_not_waiting_for_you_until_its_day() {
    let dir = store_common::temp_dir("notify-snooze");
    let db = dir.join("foreman.db");
    let writer = Writer::open(&db, store_common::clock()).unwrap();
    let new = engine_common::started(store_common::KID, "x");
    let job = writer.handle().open_job(new).unwrap();
    let reader = Reader::open(&db).unwrap();
    let now = store_common::NOW + MIN;
    assert_eq!(waits(&reader, now).unwrap().len(), 1);
    let day = now + 24 * 60 * MIN;
    let until = Some(day);
    let snooze = MarkAct::Snooze { job, until, now };
    writer.handle().mark(snooze).unwrap();
    assert_eq!(waits(&reader, now + 1).unwrap(), Vec::new());
    assert_eq!(waits(&reader, day).unwrap().len(), 1);
}

/// 改版工作停在「先看 AI 怎麼判」那關，多半由編輯器裡的 AI 幾分鐘內處理掉：停滿 24 小時還在才說；別種停下照舊馬上說。
#[test]
fn an_upgrade_waiting_for_a_look_is_told_only_after_a_day() {
    let dir = store_common::temp_dir("notify-upgrade");
    let db = dir.join("foreman.db");
    let writer = Writer::open(&db, store_common::clock()).unwrap();
    let h = writer.handle();
    let other = (h.open_job(engine_common::started(store_common::KID, "x"))).unwrap();
    // 改版用的表換成一進來就停在 `look` 的：這裡只看停多久才說，不走前面判的那幾格。
    let look = store_common::KID
        .replace("\"kid\"", "\"upgrade\"")
        .replace("\"ok\"", "\"look\"");
    let up = h
        .open_job(engine_common::started(&look, "換步驟表"))
        .unwrap();
    let reader = Reader::open(&db).unwrap();
    let said = |now| -> BTreeMap<JobId, &'static str> {
        (waits(&reader, now).unwrap().into_iter())
            .map(|w| (w.job, w.what))
            .collect()
    };
    let hour = 60 * MIN;
    let since = waits(&reader, store_common::NOW + MIN).unwrap();
    let since = (since.iter().find(|w| w.job == up).unwrap().since).unwrap();
    let plain = said(since + 1)[&other];
    // 登記成改版工作之後才照改版報告算。
    rusqlite::Connection::open(&db)
        .unwrap()
        .execute(
            "INSERT INTO upgrades (job_id, table_name, to_version, at) VALUES (?1, 'kid', 2, 1)",
            [up],
        )
        .unwrap();
    for now in [since + 1, since + 23 * hour, since + 24 * hour - 1] {
        assert_eq!(said(now), BTreeMap::from([(other, plain)]), "{now}");
    }
    assert_eq!(
        said(since + 24 * hour),
        BTreeMap::from([(other, plain), (up, "改版停了一天沒人處理")])
    );
}

// ---- AI 停著 ----

/// 每 5 秒醒一次、送的都成功：`halted(過了幾毫秒)` 給 AI 是不是全停著。回（第幾毫秒, 內容）。
fn halting(
    n: &mut Notifier,
    from: Millis,
    len: Millis,
    halted: impl Fn(Millis) -> bool,
) -> Vec<(Millis, String)> {
    let mut out = Vec::new();
    for tick in 0..=(len / 5_000) {
        let at = tick * 5_000;
        n.ai(from + at, halted(at));
        if let Some(text) = n.next(from + at, ROOM, Some(Vec::new()), None) {
            n.done(from + at, &Sent::Ok);
            out.push((at, text));
        }
    }
    out
}

#[test]
fn ai_back_before_ten_minutes_is_never_told() {
    let got = halting(&mut ready(), T0, 60 * MIN, |at| at < 9 * MIN + 30_000);
    assert_eq!(got, Vec::<(Millis, String)>::new());
}

#[test]
fn time_while_closed_is_not_counted_as_ai_halted() {
    let mut n = ready();
    assert_eq!(halting(&mut n, T0, 2 * MIN - 5_000, |_| true), Vec::new());
    n.stopping(T0 + 2 * MIN);
    // 隔天台北 09:00。
    let day = T0 + 17 * 60 * MIN;
    let mut n = reopen(&n, day);
    let got: Vec<(Millis, String)> = (halting(&mut n, day, 30 * MIN, |_| true).into_iter())
        .filter(|(_, t)| t.contains("AI 停著"))
        .collect();
    assert_eq!(got.len(), 1, "{got:?}");
    assert_eq!(got[0].0, 10 * MIN, "{got:?}");
    assert!(got[0].1.contains("AI 停著，從 09:00 起"), "{got:?}");
}

#[test]
fn ai_halted_is_told_once_until_it_has_been_back_for_a_minute() {
    let text = "AI 停著，從 16:00 起要叫 AI 的工作都在等，原因看首頁。\n<http://127.0.0.1:7341/|打開首頁>（要在跑 foreman 的那台電腦上開）";
    let mut n = ready();
    let got = halting(&mut n, T0, 600 * MIN, |_| true);
    assert_eq!(got, [(10 * MIN, text.to_string())]);
    // 重開後不再說。
    let t = T0 + 601 * MIN;
    n.stopping(t);
    let mut n = reopen(&n, t + MIN);
    assert_eq!(halting(&mut n, t + MIN, 60 * MIN, |_| true), Vec::new());
    // 閃 30 秒、恢復不滿 1 分鐘：同一次。
    let t = T0 + 700 * MIN;
    assert_eq!(halting(&mut n, t, 60 * MIN, |at| at >= 30_000), Vec::new());
    let t = T0 + 800 * MIN;
    assert_eq!(halting(&mut n, t, 60 * MIN, |at| at >= 60_000), Vec::new());
    // 恢復滿 1 分鐘又停滿 10 分鐘：再說一次。
    let t = T0 + 900 * MIN;
    let again = halting(&mut n, t, 60 * MIN, |at| at > 60_000);
    assert_eq!(again.len(), 1, "{again:?}");
    assert_eq!(again[0].0, 11 * MIN + 5_000, "{again:?}");
}

#[test]
fn ai_halted_that_was_not_delivered_is_tried_four_times() {
    let mut n = ready();
    let mut tried = Vec::new();
    for tick in 0..(600 * 12) {
        let now = T0 + tick * 5_000;
        n.ai(now, true);
        if n.next(now, ROOM, Some(Vec::new()), None).is_some() {
            n.done(now, &failed());
            tried.push((now - T0) / MIN);
        }
    }
    assert_eq!(tried, [10, 11, 16, 46]);
}

#[test]
fn ai_halted_is_said_again_to_a_new_webhook() {
    let mut n = ready();
    assert_eq!(halting(&mut n, T0, 30 * MIN, |_| true).len(), 1);
    let now = T0 + 31 * MIN;
    n.ai(now, true);
    let text = n.next(now, "room-b", Some(Vec::new()), None).unwrap();
    assert!(
        text.starts_with("foreman 的通知接好了\nAI 停著，從 16:00 起"),
        "{text}"
    );
}

#[test]
fn ai_halted_from_before_a_restart_waits_for_the_patrol_to_confirm_it() {
    let mut n = ready();
    assert_eq!(halting(&mut n, T0, 30 * MIN, |_| true).len(), 1);
    n.stopping(T0 + 31 * MIN);
    // 關著時換了聊天室；起來第一次醒來，巡查還沒交出清單。
    let day = T0 + 17 * 60 * MIN;
    let mut n = reopen(&n, day);
    let text = n.next(day, "room-b", Some(Vec::new()), None).unwrap();
    assert!(!text.contains("AI 停著"), "{text}");
    n.done(day, &Sent::Ok);
    // 巡查說還停著：隔開之後照樣跟新聊天室說。
    let later = day + 5 * MIN;
    n.ai(later, true);
    let text = n.next(later, "room-b", Some(Vec::new()), None).unwrap();
    assert!(text.starts_with("AI 停著，從 12/25 16:00 起"), "{text}");
}

#[test]
fn one_late_list_without_the_job_after_a_restart_is_not_a_recovery() {
    let mut n = ready();
    assert_eq!(halting(&mut n, T0, 30 * MIN, |_| true).len(), 1);
    n.stopping(T0 + 31 * MIN);
    // 重開後過了一分鐘才有第一份清單，而且剛好漏掉被擋的那件；下一份就有了。
    let t = T0 + 36 * MIN;
    let mut n = reopen(&n, t);
    n.ai(t + MIN, false);
    assert_eq!(
        halting(&mut n, t + MIN + 5_000, 60 * MIN, |_| true),
        Vec::new()
    );
}

#[test]
fn ai_halted_before_the_webhook_was_pasted_keeps_its_start() {
    let mut n = Notifier::open(None, T0 - MIN, Some(PAGE.to_string()), Times::normal());
    for tick in 0..240 {
        n.ai(T0 + tick * 5_000, true);
        n.off();
    }
    let now = T0 + 20 * MIN;
    n.ai(now, true);
    let text = n.next(now, ROOM, Some(Vec::new()), None).unwrap();
    assert!(
        text.starts_with("foreman 的通知接好了\nAI 停著，從 16:00 起"),
        "{text}"
    );
}

#[test]
fn ai_halted_is_not_said_while_the_patrol_is_stuck() {
    let mut n = ready();
    halting(&mut n, T0, 8 * MIN, |_| true);
    let mut got = Vec::new();
    for tick in 0..240 {
        let now = T0 + 9 * MIN + tick * 5_000;
        if let Some(text) = n.next(now, ROOM, None, Some(T0 + 7 * MIN)) {
            n.done(now, &Sent::Ok);
            got.push(text);
        }
    }
    assert_eq!(got.len(), 1, "{got:?}");
    assert!(!got[0].contains("AI 停著"), "{got:?}");
}

#[test]
fn only_reasons_that_stop_every_ai_count_as_halted() {
    let gate = Gate::new(true);
    assert_eq!(gate.ai_halted(), None, "巡查還沒交過第一輪");
    gate.publish(BTreeMap::new());
    assert_eq!(gate.ai_halted(), Some(false));
    for (why, want) in [
        (Why::NoAgeGate, true),
        (Why::ClaudeUnverified, true),
        (Why::BadGuard, true),
        (Why::BadHandbook, true),
        (Why::BadHandbookPart, false),
        (Why::Quota, false),
        (Why::QuotaUnknown, false),
        (Why::QuotaNear, false),
        (Why::EditorOpen, false),
        (Why::Busy, false),
        (Why::Queued, false),
    ] {
        let blocked = Blocked {
            why,
            until: None,
            raw: String::new(),
        };
        gate.publish([(1, blocked)].into());
        assert_eq!(gate.ai_halted(), Some(want), "{why:?}");
    }
}

// ---- 送一則 ----

/// 假收件端：收一個請求、回 `status`（`None` 是一直不回）。回（網址, 收到的請求）。
fn receiver(status: Option<u16>) -> (Webhook, std::sync::mpsc::Receiver<String>) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!(
        "http://{}/v1/spaces/X/messages?key=k&token=t",
        listener.local_addr().unwrap()
    );
    let (tx, rx) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        let (mut s, _) = listener.accept().unwrap();
        s.set_read_timeout(Some(Duration::from_millis(500)))
            .unwrap();
        let (mut got, mut buf) = (Vec::new(), [0; 4096]);
        while let Ok(n @ 1..) = s.read(&mut buf) {
            got.extend_from_slice(&buf[..n]);
        }
        let _ = tx.send(String::from_utf8(got).unwrap());
        match status {
            Some(code) => {
                let _ = write!(
                    s,
                    "HTTP/1.1 {code} X\r\nContent-Length: 0\r\nConnection: close\r\n\r\n"
                );
            }
            None => std::thread::sleep(Duration::from_secs(25)),
        }
    });
    (Webhook::parse(&url).unwrap(), rx)
}

#[test]
fn the_text_arrives_word_for_word_and_answers_are_sorted() {
    let text = "第一行\n• #12 \"引號\" \\反斜線\\ <http://a/|字>";
    let (to, got) = receiver(Some(200));
    assert_eq!(send(&to, text), Sent::Ok);
    let got = got.recv().unwrap();
    let (head, body) = got.split_once("\r\n\r\n").unwrap();
    assert!(
        head.starts_with("POST /v1/spaces/X/messages?key=k&token=t "),
        "{head}"
    );
    let body: serde_json::Value = serde_json::from_str(body).unwrap();
    assert_eq!(body, serde_json::json!({ "text": text }));

    for (code, again) in [
        (404, false),
        (400, false),
        (302, false),
        (408, true),
        (429, true),
        (500, true),
        (503, true),
    ] {
        let (to, _got) = receiver(Some(code));
        let sent = send(&to, "x");
        assert_eq!(matches!(sent, Sent::Failed(_)), again, "{code}：{sent:?}");
        assert_eq!(matches!(sent, Sent::Refused(_)), !again, "{code}：{sent:?}");
    }
    let closed = TcpListener::bind("127.0.0.1:0")
        .unwrap()
        .local_addr()
        .unwrap();
    let to = Webhook::parse(&format!("http://{closed}/SECRET")).unwrap();
    assert_eq!(send(&to, "x"), failed());
    assert_eq!(format!("{to:?}"), "Webhook(…)", "印出來不能帶網址");
}

#[test]
fn a_receiver_that_never_answers_is_given_up_in_time() {
    let (to, _got) = receiver(None);
    let began = std::time::Instant::now();
    assert_eq!(send(&to, "x"), Sent::Failed("等太久沒有回應".to_string()));
    assert!(
        began.elapsed() < Duration::from_secs(22),
        "{:?}",
        began.elapsed()
    );
}

#[test]
fn only_one_line_of_a_known_address_is_taken() {
    let dir = store_common::temp_dir("notify-webhook");
    let file = dir.join("w");
    assert_eq!(load(&file), Load::Off, "檔不在");
    let good = "https://chat.googleapis.com/v1/spaces/A/messages?key=k&token=t";
    for (text, want) in [
        ("", "off"),
        (" \n\n", "off"),
        (good, "on"),
        (&format!("\n {good}\n\n"), "on"),
        (&format!("{good}\noutput = \"/tmp/x\""), "bad"),
        (&format!("{good} x"), "bad"),
        ("https://example.com/v1/spaces/A", "bad"),
        ("http://chat.googleapis.com/v1/spaces/A", "bad"),
        (&"a".repeat(5_000), "bad"),
        ("http://127.0.0.1:81/x", "on"),
        ("http://127.0.0.1:+81/x", "bad"),
        // `@` 前面是帳號，真的連的是後面那台。
        ("http://127.0.0.1:1@example.com/x", "bad"),
    ] {
        std::fs::write(&file, text).unwrap();
        let got = match load(&file) {
            Load::Off => "off",
            Load::On(_) => "on",
            Load::Bad(why) => {
                assert!(!why.contains("example"), "原因不能帶檔的內容：{why}");
                "bad"
            }
        };
        assert_eq!(got, want, "{text:?}");
    }
}
