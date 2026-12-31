//! 一輪檢查怎麼判（`foreman_core::check_run`）：判定表每一列各一例，加邊界——重跑的紅不是第一次紅的子集合、
//! 跟之前不穩過的有交集、共 0 個但結束碼 0、只有跳過、挑一部分那輪共 0 個後面接全套就看全套、只剩挑一部分那輪共 0 個也停。
//!
//! 邊界：只餵寫在這裡的回報與輸出，沒有真的跑腳本（真的跑在 `crates/foreman/tests/run_checks.rs`）。
//! 保護不到：腳本有沒有照實回報（把紅的寫成沒有，這裡看不出來）。
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::too_many_lines)]

use foreman_core::check_report::CheckReport;
use foreman_core::check_run::{
    Attempt, Before, First, Round, Verdict, first, judge, rerun, round, saved, tail,
};

fn names(list: &[&str]) -> Vec<String> {
    list.iter().map(ToString::to_string).collect()
}

fn report(total: u32, red: &[&str], skipped: &[&str]) -> CheckReport {
    CheckReport {
        format: 1,
        total,
        red: names(red),
        skipped: names(skipped),
        left: Vec::new(),
    }
}

fn attempt(code: i32, r: Result<CheckReport, &str>, output: &str) -> Attempt {
    Attempt {
        code: Some(code),
        report: r.map_err(str::to_string),
        output: output.to_string(),
    }
}

/// 一輪：第一次的回報，重跑後還紅的（`None` 沒重跑）。
fn one(r: CheckReport, still: Option<&[&str]>, full: bool) -> Round {
    round(r, still.map(names), "第一次的輸出\n紅在這", full)
}

#[test]
fn unreadable_report_goes_back_with_the_tail() {
    let out: String = (1..=30).map(|i| format!("第 {i} 行\n")).collect();
    let why = first(&attempt(101, Err("沒有回報檔"), &out)).unwrap_err();
    assert!(why.contains("沒寫出看得懂的回報（結束碼 101）"), "{why}");
    assert!(why.contains("沒有回報檔"), "{why}");
    // 只附最後 20 行。
    assert!(
        why.contains("第 30 行") && why.contains("第 11 行"),
        "{why}"
    );
    assert!(!why.contains("第 10 行\n"), "{why}");
    let killed = Attempt {
        code: None,
        report: Err("沒有回報檔".to_string()),
        output: String::new(),
    };
    assert!(first(&killed).unwrap_err().contains("沒有結束碼"));
}

/// 一行 1 MB：留頭尾、寫明截掉幾字，退回給 AI 的整段原因也短。
#[test]
fn one_endless_line_is_cut_in_the_middle() {
    let out = format!("頭{}尾", ".".repeat(1_000_000));
    let t = tail(&out);
    assert!(t.starts_with("頭...") && t.ends_with("...尾"), "{t}");
    assert!(t.contains("…（這行太長，中間截掉 999002 字）…"), "{t}");
    assert!(t.chars().count() < 1_100, "{}", t.chars().count());

    let why = first(&attempt(101, Err("沒有回報檔"), &out)).unwrap_err();
    assert!(why.chars().count() < 1_200, "{}", why.chars().count());
}

/// 20 行都很長：從最舊的整行丟、第一行寫丟了幾行，最後一行一定在。
#[test]
fn many_long_lines_drop_the_oldest() {
    let out: Vec<String> = (1..=20)
        .map(|i| format!("{i:02}{}", "字".repeat(898)))
        .collect();
    let t = tail(&out.join("\n"));
    // 8,000 字放得下 8 行 900 字的。
    let want = format!("（前面 12 行太長，沒列）\n{}", out[12..].join("\n"));
    assert_eq!(t, want);
}

/// 剛好在上限的一字不變：一行 1,000 字、共 8 行；多一個字才截。
#[test]
fn output_at_the_limits_is_unchanged() {
    let full = vec!["字".repeat(1000); 8].join("\n");
    assert_eq!(tail(&full), full);
    let line = "字".repeat(1001);
    let want = format!("{0}…（這行太長，中間截掉 1 字）…{0}", "字".repeat(500));
    assert_eq!(tail(&line), want);
    let over = format!("多\n{full}");
    assert_eq!(tail(&over), format!("（前面 1 行太長，沒列）\n{full}"));
}

#[test]
fn exit_zero_and_no_red_is_clean() {
    let a = attempt(0, Ok(report(3, &[], &["c"])), "");
    assert_eq!(first(&a).unwrap(), First::Clean);
    assert_eq!(
        judge(&[one(report(3, &[], &["c"]), None, true)], &[]),
        Verdict::Pass
    );
}

#[test]
fn red_is_rerun_alone() {
    let a = attempt(1, Ok(report(3, &["a", "b"], &[])), "");
    assert_eq!(first(&a).unwrap(), First::Rerun(names(&["a", "b"])));
    // 結束碼 0 但回報有紅的：照樣重跑（看回報不看結束碼）。
    let a = attempt(0, Ok(report(3, &["a"], &[])), "");
    assert_eq!(first(&a).unwrap(), First::Rerun(names(&["a"])));
}

#[test]
fn rerun_all_green_passes_and_records_flaky() {
    let only = names(&["a"]);
    let still = rerun(&only, &attempt(0, Ok(report(1, &[], &[])), "")).unwrap();
    assert!(still.is_empty());
    let r = round(report(3, &["a"], &[]), Some(still), "a 紅了", true);
    assert_eq!(r.flaky, names(&["a"]));
    assert_eq!(judge(std::slice::from_ref(&r), &[]), Verdict::Pass);
    let s = saved(&[r]).unwrap();
    assert_eq!(
        (s.total, s.flaky.clone(), s.red.len()),
        (3, names(&["a"]), 0)
    );
    assert_eq!(s.first_red.as_deref(), Some("a 紅了"));
}

#[test]
fn still_red_after_rerun_goes_back_and_the_rest_are_flaky() {
    let only = names(&["a", "b"]);
    let still = rerun(&only, &attempt(1, Ok(report(2, &["b"], &[])), "")).unwrap();
    assert_eq!(still, names(&["b"]));
    let r = round(report(5, &["a", "b"], &[]), Some(still), "b 爆了", true);
    assert_eq!(r.flaky, names(&["a"]));
    match judge(&[r], &[]) {
        Verdict::Fail(why) => {
            assert!(
                why.starts_with("檢查沒過：1 個紅（單獨重跑還是紅）：b"),
                "{why}"
            );
            assert!(why.contains("b 爆了"), "{why}");
        }
        v => panic!("該退回：{v:?}"),
    }
}

#[test]
fn rerun_names_not_rerun_count_as_still_red() {
    let only = names(&["a", "b", "c"]);
    // 重跑的紅不是第一次紅的子集合：多出來的 x 不看；b 在跳過裡＝沒跑到，當還紅。
    let still = rerun(&only, &attempt(1, Ok(report(4, &["a", "x"], &["b"])), "")).unwrap();
    assert_eq!(still, names(&["a", "b"]));
    // 回報說一個都沒跑：全部當還紅，不變成不穩。
    let still = rerun(&only, &attempt(0, Ok(report(0, &[], &[])), "")).unwrap();
    assert_eq!(still, only);
    // 重跑的回報讀不懂：起不來。
    assert!(rerun(&only, &attempt(2, Err("不是 JSON"), "")).is_err());
}

#[test]
fn nonzero_exit_without_red_is_unusable() {
    let why = first(&attempt(1, Ok(report(3, &[], &[])), "panic")).unwrap_err();
    assert!(
        why.contains("結束碼 1") && why.contains("回報卻沒有紅的"),
        "{why}"
    );
}

#[test]
fn zero_tests_or_all_skipped_stop_on_the_last_round() {
    // 共 0 個、結束碼 0：第一次跑算乾淨，最後一輪停下。
    assert_eq!(
        first(&attempt(0, Ok(report(0, &[], &[])), "")).unwrap(),
        First::Clean
    );
    let zero = judge(&[one(report(0, &[], &[]), None, true)], &[]);
    assert_eq!(
        zero,
        Verdict::Stop("一個測試都沒跑到（共 0 個）".to_string())
    );
    let skipped = judge(&[one(report(2, &[], &["a", "b"]), None, true)], &[]);
    assert_eq!(skipped, Verdict::Stop("2 個全部跳過".to_string()));
    // 挑一部分那輪共 0 個、後面接了全套：看全套那輪，有測試就過。
    let rounds = [
        one(report(0, &[], &[]), None, false),
        one(report(7, &[], &["z"]), None, true),
    ];
    assert_eq!(judge(&rounds, &[]), Verdict::Pass);
    // 只剩挑一部分那輪（跑檢查那格該接全套卻沒接）：共 0 個、全部跳過一樣停下，不判成過。
    assert_eq!(
        judge(&[one(report(0, &[], &[]), None, false)], &[]),
        Verdict::Stop("一個測試都沒跑到（共 0 個）".to_string())
    );
    assert_eq!(
        judge(&[one(report(3, &[], &["a", "b", "c"]), None, false)], &[]),
        Verdict::Stop("3 個全部跳過".to_string())
    );
    // 挑一部分那輪有測到東西就過，不必有全套。
    assert_eq!(
        judge(&[one(report(4, &[], &["a"]), None, false)], &[]),
        Verdict::Pass
    );
}

#[test]
fn flaky_second_time_in_this_job_stops_even_when_green() {
    let r = round(report(3, &["a"], &[]), Some(vec![]), "這次 a 紅了", true);
    let before = [Before {
        name: "a".to_string(),
        first_red: "上次 a 紅的樣子".to_string(),
    }];
    match judge(&[r], &before) {
        Verdict::Stop(why) => {
            assert!(why.starts_with("a 這件工作第二次時好時壞"), "{why}");
            // 引的是上一次不穩時第一次紅的輸出（舊工具的教訓：只留重跑那次看不出怎麼紅）。
            assert!(why.contains("上次 a 紅的樣子"), "{why}");
        }
        v => panic!("該停下：{v:?}"),
    }
    // 之前不穩過的是別的名字：照樣過。
    let r = round(report(3, &["a"], &[]), Some(vec![]), "", true);
    let other = [Before {
        name: "b".to_string(),
        first_red: String::new(),
    }];
    assert_eq!(judge(&[r], &other), Verdict::Pass);
}

#[test]
fn flaky_second_time_stops_even_when_still_red() {
    // 不管過不過：有測試第二次不穩就停下等你，不退回。
    let r = round(report(3, &["a", "b"], &[]), Some(names(&["b"])), "", true);
    let before = [Before {
        name: "a".to_string(),
        first_red: String::new(),
    }];
    assert!(matches!(judge(&[r], &before), Verdict::Stop(_)));
}

#[test]
fn same_name_flaky_in_both_rounds_of_one_step_stops() {
    let rounds = [
        round(
            report(2, &["a"], &[]),
            Some(vec![]),
            "挑一部分時 a 紅",
            false,
        ),
        round(report(9, &["a"], &[]), Some(vec![]), "全套時 a 紅", true),
    ];
    let s = saved(&rounds).unwrap();
    assert_eq!(s.flaky, names(&["a", "a"]));
    // 兩輪都有不穩：留全套那輪的輸出。
    assert_eq!(s.first_red.as_deref(), Some("全套時 a 紅"));
    match judge(&rounds, &[]) {
        Verdict::Stop(why) => assert!(why.contains("全套時 a 紅"), "{why}"),
        v => panic!("該停下：{v:?}"),
    }
}

#[test]
fn saved_takes_the_full_round_counts() {
    let rounds = [
        one(report(1, &[], &[]), None, false),
        one(report(214, &[], &["s"]), None, true),
    ];
    let s = saved(&rounds).unwrap();
    assert_eq!(
        (s.total, s.skipped.clone(), s.full),
        (214, names(&["s"]), true)
    );
    assert_eq!(s.first_red, None);
    assert!(saved(&[]).is_none());
}

#[test]
fn verdict_codes() {
    assert_eq!(Verdict::Pass.code(), "passed");
    assert_eq!(Verdict::Fail(String::new()).code(), "failed");
    assert_eq!(Verdict::Stop(String::new()).code(), "stopped");
    assert_eq!(tail("a\nb"), "a\nb");
}
