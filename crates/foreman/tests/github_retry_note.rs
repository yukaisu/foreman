//! GitHub 那四格重試時寫的「卡在哪」（執行資料夾的 `retry.json`，`engine/program/github/mod.rs` 的 `retrying`）：
//! 連續回錯第 2 次起才寫、每次的第幾次與錯的原文對得上那一次、「從幾點起」是這一串第一次失敗的時間；
//! GitHub 回「還在跑」從頭數；接回、停下、被叫停都刪掉。
//!
//! 怎麼看：在傳進去的 `mark` 裡、收到 `github:again` 那一下讀檔。`retrying` 寫完檔、睡完才叫它，所以那時的檔一定是
//! 剛寫的那一次，不另開執行緒輪詢、不等固定秒數。
//! 邊界：動作與假 GitHub 都是正式程式、git 是真的；巡查讀檔寫進資料檔在 tests/watch_tick.rs，網頁那段在 tests/web_data.rs。
#![allow(clippy::unwrap_used, clippy::expect_used)]

mod workspace_common;

use foreman::engine::program::message::{PrSaid, ProgramOrder, RETRY_FILE, RetryNote};
use foreman::github::fake::Ci as FakeCi;
use std::path::{Path, PathBuf};
use workspace_common::{Site, act_with, assert_passed, broken, now_ms, pr_of, site};

/// 這次執行的資料夾（正式是背景程式讀派工單後填的）。
fn with_dir(s: &Site, mut order: ProgramOrder) -> (ProgramOrder, PathBuf) {
    let dir = s.dir.join(format!("run-{}", order.run));
    std::fs::create_dir_all(&dir).unwrap();
    order.dir = Some(dir.clone());
    (order, dir)
}

fn note_in(dir: &Path) -> Option<RetryNote> {
    let text = std::fs::read_to_string(dir.join(RETRY_FILE)).ok()?;
    Some(serde_json::from_str(&text).unwrap())
}

/// 推上去、開好 PR：回那一列。
fn opened_pr(s: &Site) -> PrSaid {
    assert_passed(s.gh_act(&s.gh_order(1, 4, "push-branch", None, &[])));
    let o = s.gh_act(&s.gh_order(1, 5, "open-pr", None, &[]));
    PrSaid {
        updated_at: Some(now_ms()),
        ..pr_of(&o)
    }
}

/// 每次 `github:again` 那一下：（那時的時間, 那時的檔）。
type Seen = Vec<(i64, Option<RetryNote>)>;

#[test]
fn each_failure_from_the_second_writes_its_own_count_and_error_then_success_clears_it() {
    let s = site("gh-note-three");
    s.coded(1, "pub fn a() { 1; }\n");
    assert_passed(s.gh_act(&s.gh_order(1, 4, "push-branch", None, &[])));
    s.hub_set(|st| {
        st.faults.fail_with = vec!["錯一".into(), "錯二".into(), "錯三".into()];
    });
    let (order, dir) = with_dir(&s, s.gh_order(1, 5, "open-pr", None, &[]));
    // 上一次留下的舊檔：開頭就刪掉，不會被當成這次的。
    std::fs::write(dir.join(RETRY_FILE), "{\"舊的\":1}").unwrap();
    let began = now_ms();
    let mut seen: Seen = Vec::new();
    let o = act_with(&order, &mut |m| {
        if m == "github:again" {
            seen.push((now_ms(), note_in(&dir)));
        }
        Ok(())
    })
    .unwrap();
    assert_eq!(pr_of(&o).number, 1, "第 4 次成功");
    assert_eq!(seen.len(), 3, "{seen:?}");
    assert!(seen[0].1.is_none(), "第 1 次失敗後不寫：{:?}", seen[0].1);
    let deadline = order.deadline.unwrap();
    for (i, want) in [(1, "錯二"), (2, "錯三")] {
        let n = seen[i]
            .1
            .clone()
            .unwrap_or_else(|| panic!("第 {} 次失敗後該有檔", i + 1));
        assert_eq!(n.action, "open-pr");
        assert_eq!(n.attempt, u32::try_from(i + 1).unwrap(), "{n:?}");
        assert!(n.raw.contains(want), "第 {} 次的錯：{n:?}", i + 1);
        // 從幾點起是第 1 次失敗的時間：在開始之後、第 1 次 again 之前。
        assert!(n.since >= began && n.since <= seen[0].0, "{n:?}");
        assert!(n.next_at >= n.since, "{n:?}");
        assert_eq!(n.give_up_at, deadline - 60_000, "{n:?}");
    }
    assert_eq!(
        seen[1].1.as_ref().unwrap().since,
        seen[2].1.as_ref().unwrap().since
    );
    assert!(note_in(&dir).is_none(), "接回後檔不在");
    assert!(!dir.join(RETRY_FILE).exists());
}

#[test]
fn still_running_starts_the_count_over() {
    let s = site("gh-note-wait");
    s.coded(1, "pub fn a() { 1; }\n");
    let pr = opened_pr(&s);
    s.hub_set(|st| {
        st.faults.ci_default = FakeCi::Running;
        st.faults.fail_with = vec!["錯一".into(), "錯二".into()];
    });
    let (order, dir) = with_dir(&s, s.gh_order(1, 6, "wait-ci", Some(pr), &[]));
    let mut seen: Seen = Vec::new();
    let o = act_with(&order, &mut |m| {
        if m == "github:again" {
            seen.push((now_ms(), note_in(&dir)));
            match seen.len() {
                // 「還在跑」之後再連錯兩次。
                3 => s.hub_set(|st| st.faults.fail_with = vec!["錯三".into(), "錯四".into()]),
                // 第二串寫完，讓 CI 綠了收尾。
                5 => s.hub_set(|st| st.faults.ci_default = FakeCi::Green),
                _ => {}
            }
        }
        Ok(())
    })
    .unwrap();
    assert_passed(o);
    let files: Vec<Option<(u32, String, i64)>> = seen
        .iter()
        .map(|(_, n)| n.as_ref().map(|n| (n.attempt, n.raw.clone(), n.since)))
        .collect();
    assert_eq!(seen.len(), 5, "{files:?}");
    assert!(
        files[0].is_none() && files[2].is_none() && files[3].is_none(),
        "{files:?}"
    );
    let (a, raw, first) = files[1].clone().unwrap();
    assert!(a == 2 && raw.contains("錯二"), "{files:?}");
    let (a, raw, second) = files[4].clone().unwrap();
    assert!(
        a == 2 && raw.contains("錯四"),
        "還在跑之後從頭數：{files:?}"
    );
    assert!(
        second > first && second >= seen[2].0,
        "從幾點起換成新那串：{files:?}"
    );
    assert!(note_in(&dir).is_none());
}

#[test]
fn erroring_until_the_deadline_stops_with_the_same_error_and_no_file() {
    let s = site("gh-note-deadline");
    s.coded(1, "pub fn a() { 1; }\n");
    let pr = opened_pr(&s);
    s.hub_set(|st| st.faults.fail_next = 10_000);
    let (mut order, dir) = with_dir(&s, s.gh_order(1, 6, "wait-ci", Some(pr), &[]));
    // 時限前 1 分鐘再多 3 秒：每 10 毫秒起算、最長隔 40 毫秒，正常會試幾十次；機器很忙、一次要好幾百毫秒時也試得到兩次以上。
    order.deadline = Some(now_ms() + 60_000 + 3_000);
    let mut files = 0u32;
    let mut last: Option<RetryNote> = None;
    let o = act_with(&order, &mut |m| {
        if m == "github:again"
            && let Some(n) = note_in(&dir)
        {
            files += 1;
            last = Some(n);
        }
        Ok(())
    })
    .unwrap();
    let why = broken(o);
    let last = last.expect("一直回錯中途要看得到檔");
    // 停下原因的次數 = 收到的檔數 + 2：第 1 次不寫、最後判到時限那次也不寫。
    let n = files + 2;
    assert!(
        why.contains(&format!("分鐘、{n} 次）")) && why.contains(&last.raw),
        "收到 {files} 份、最後一份 {last:?}：{why}"
    );
    assert_eq!(last.attempt, n - 1);
    assert!(note_in(&dir).is_none(), "停下後檔不在");
}

#[test]
fn logged_out_never_writes_and_being_stopped_clears_it() {
    let s = site("gh-note-out");
    s.coded(1, "pub fn a() { 1; }\n");
    let pr = opened_pr(&s);

    // 沒登入：馬上停下，從頭到尾沒有檔。
    s.hub_set(|st| st.faults.logged_out = true);
    let (order, dir) = with_dir(&s, s.gh_order(1, 6, "wait-ci", Some(pr.clone()), &[]));
    let mut ever = false;
    let o = act_with(&order, &mut |_| {
        ever |= dir.join(RETRY_FILE).exists();
        Ok(())
    })
    .unwrap();
    assert!(broken(o).contains("gh auth login"));
    assert!(!ever && !dir.join(RETRY_FILE).exists());

    // 中途被叫停（`mark` 回錯）：檔也刪掉。
    s.hub_set(|st| {
        st.faults.logged_out = false;
        st.faults.fail_next = 10_000;
    });
    let (order, dir) = with_dir(&s, s.gh_order(1, 7, "wait-ci", Some(pr), &[]));
    let mut had = false;
    let r = act_with(&order, &mut |m| {
        if m == "github:again" && note_in(&dir).is_some() {
            had = true;
            return Err("叫停".to_string());
        }
        Ok(())
    });
    assert_eq!(r.unwrap_err(), "叫停");
    assert!(had, "叫停前看得到檔");
    assert!(!dir.join(RETRY_FILE).exists(), "叫停後檔不在");
}

/// 時限還有三小時，GitHub 一直回錯：照「連續回錯多久」停，寫給網頁的「最晚幾點停」就是那一刻；
/// 中間正常回過一次就重算。
#[test]
fn errors_stop_on_their_own_clock_long_before_the_deadline() {
    let s = site("gh-note-errors");
    s.coded(1, "pub fn a() { 1; }\n");
    let pr = opened_pr(&s);
    s.hub_set(|st| {
        st.faults.ci_default = FakeCi::Running;
        st.faults.fail_with = vec!["錯一".into(), "錯二".into()];
    });
    let (mut order, dir) = with_dir(&s, s.gh_order(1, 6, "wait-ci", Some(pr), &[]));
    order.deadline = Some(now_ms() + 60_000 + 20_000);
    let limit = 3_000;
    order
        .workspace
        .as_mut()
        .unwrap()
        .github
        .as_mut()
        .unwrap()
        .errors_ms = Some(limit);
    let mut notes: Vec<RetryNote> = Vec::new();
    let mut calm = 0;
    let why = broken(
        act_with(&order, &mut |m| {
            if m == "github:again" {
                match note_in(&dir) {
                    Some(n) => notes.push(n),
                    None => calm += 1,
                }
                if calm == 4 {
                    s.hub_set(|st| st.faults.fail_next = 10_000);
                }
            }
            Ok(())
        })
        .unwrap(),
    );
    let end = now_ms();
    assert!(why.contains("一直回錯"), "{why}");
    let last = notes.last().unwrap();
    assert!(last.since > notes[0].since, "正常回過一次要重算：{notes:?}");
    for n in &notes {
        assert_eq!(
            n.give_up_at,
            n.since + i64::try_from(limit).unwrap(),
            "{n:?}"
        );
    }
    // 停的那一刻不晚於寫給網頁的時間（最後一次等待最長 40 毫秒，機器忙時那一次查可能拖久，留 5 秒）。
    assert!(end <= last.give_up_at + 5_000, "{end} {last:?}");
}

/// 正式的數字：沒寫 `errors_ms` 時，時限還有三小時也只寫 28 分鐘後停；時限比較近就照時限。
#[test]
fn the_real_error_limit_is_28_minutes_or_the_deadline_whichever_is_first() {
    for (left, want_errors) in [(3 * 3_600_000, true), (20 * 60_000, false)] {
        let s = site(&format!("gh-note-real-{want_errors}"));
        s.coded(1, "pub fn a() { 1; }\n");
        let pr = opened_pr(&s);
        s.hub_set(|st| st.faults.fail_next = 10_000);
        let (mut order, dir) = with_dir(&s, s.gh_order(1, 6, "merge", Some(pr), &["x"]));
        let deadline = now_ms() + left;
        order.deadline = Some(deadline);
        let mut got = None;
        let _ = act_with(&order, &mut |m| {
            if m == "github:again"
                && let Some(n) = note_in(&dir)
            {
                got = Some(n);
                return Err("看到了".to_string());
            }
            Ok(())
        });
        let n = got.unwrap();
        let want = if want_errors {
            n.since + 28 * 60_000
        } else {
            deadline - 60_000
        };
        assert_eq!(n.give_up_at, want, "{n:?}");
    }
}
