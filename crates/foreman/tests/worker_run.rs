//! 工人照派工單叫 AI 做一格：過不過只看 AI 交的第一筆結果行、不看結束碼；交了結果才關 AI 的輸入，
//! 等 AI 真的結束才寫結果、這段期間照常報平安；維持連線不算有輸出；AI 被訊號砍掉就不寫結果；
//! 同一個資料夾不做第二次、回報次數不倒退；AI 開的孫程序握著輸出也不會讓工人卡住。
//!
//! 邊界：AI 是假的（`foreman fake-ai` 或一小段 `/bin/sh`）；從工人程式開始都是真的：真的起程序、
//! 真的檔、真的訊號、真的時間（回報 50 毫秒一次）。每一列起工人最多等 10 秒，超過就砍掉、這列失敗。
//! 保護不到：經系統的服務管理起與收工人、整組收掉時工人跟 AI 一起死（之後交給系統起工人那條線）；
//! 真的 Claude Code 的輸出長相（之後叫真的 Claude Code 那條線）。
#![allow(clippy::unwrap_used, clippy::expect_used)]

mod worker_common;

use foreman::worker::message::{
    Beat, Finish, ORDER_FILE, Order, Outcome, RESULT_FILE, read_beat, read_finish, write_beat,
    write_finish,
};
use foreman_core::decide::ChildSpec;
use foreman_core::table::Value;
use std::collections::BTreeMap;
use std::path::Path;
use std::time::{Duration, Instant};
use worker_common::{
    fake_ai, order, prepared, run_worker, sh, sigterm, start_worker, temp_dir, wait_file,
    wait_worker,
};

const PASSED: &str = r#"{"type":"result","outcome":{"kind":"passed"}}"#;

/// 一列該看到的結果。
enum Want {
    Passed(Option<Vec<ChildSpec>>),
    Failed(&'static str),
    /// 沒做完，原因裡要有這段字。
    Broken(&'static str),
}

fn finish(dir: &Path) -> Finish {
    read_finish(dir)
        .unwrap()
        .unwrap_or_else(|| panic!("沒有結果檔：{}", dir.display()))
}

fn children() -> Vec<ChildSpec> {
    ["補測試", "改命名"]
        .map(|title| ChildSpec {
            table: "fix".to_string(),
            title: title.to_string(),
            facts: BTreeMap::from([("n".to_string(), Value::Int(1))]),
        })
        .to_vec()
}

/// 只看結果的那幾列：一張表跑一個迴圈。
#[test]
fn outcome_comes_from_the_result_line_only() {
    let kids = serde_json::to_string(&children()).unwrap();
    let rows: Vec<(&str, String, Vec<String>, Want)> = vec![
        // 1：收到結果行不關 AI 的輸入的話，假 AI 一直等、這列逾時。
        (
            "1 過",
            "fake: result passed".into(),
            fake_ai(),
            Want::Passed(None),
        ),
        (
            "2 不過",
            "請審查\nfake: work 30\nfake: result failed 少了測試".into(),
            fake_ai(),
            Want::Failed("少了測試"),
        ),
        (
            "3 不交、結束碼 0",
            "fake: result none".into(),
            fake_ai(),
            Want::Broken("AI 沒交結果就結束（結束碼 0）"),
        ),
        (
            "4 不交、結束碼 7",
            "fake: result none\nfake: exit 7".into(),
            fake_ai(),
            Want::Broken("結束碼 7"),
        ),
        // 5：結束碼不是 0 就判沒做完的話這列紅。
        (
            "5 交過、結束碼 1",
            "fake: result passed\nfake: exit 1".into(),
            fake_ai(),
            Want::Passed(None),
        ),
        (
            "6 交過加兩件子工作",
            format!("fake: children {kids}"),
            fake_ai(),
            Want::Passed(Some(children())),
        ),
        (
            "11 AI 指令不存在",
            "x".into(),
            vec!["/nonexistent/foreman-fake-ai".into()],
            Want::Broken("AI 起不來"),
        ),
        (
            "15 指令打錯字",
            "fake: wrok 10".into(),
            fake_ai(),
            Want::Broken("結束碼 2"),
        ),
        // 16：讀不懂的結果行也要關輸入，不然 cat 一直等、這列逾時。
        (
            "16 結果行讀不懂",
            "x".into(),
            sh(r#"read x; echo '{"type":"result","outcome":"亂寫"}'; cat >/dev/null"#),
            Want::Broken("AI 交的結果讀不懂"),
        ),
        // 17：只認第一筆結果行，記最後一筆的話這列紅。
        (
            "17 兩筆結果行",
            "x".into(),
            sh(&format!(
                r#"read x; echo '{{"type":"result","outcome":{{"kind":"failed","reason":"甲"}}}}'; echo '{PASSED}'; cat >/dev/null"#
            )),
            Want::Failed("甲"),
        ),
    ];
    for (name, prompt, argv, want) in rows {
        let dir = prepared(
            &format!("row-{}", name.split(' ').next().unwrap()),
            &order(&prompt, argv),
        );
        let ran = run_worker(&dir);
        assert_eq!(ran.code, Some(0), "{name}：{}", ran.stderr);
        assert!(
            ran.took < Duration::from_secs(5),
            "{name}：花了 {:?}",
            ran.took
        );
        let got = finish(&dir);
        assert_eq!(got.run, Some(2), "{name}");
        match (want, got.outcome) {
            (Want::Passed(w), Outcome::Passed { children }) => assert_eq!(children, w, "{name}"),
            (Want::Failed(w), Outcome::Failed { reason }) => assert_eq!(reason, w, "{name}"),
            (Want::Broken(w), Outcome::Broken { reason }) => {
                assert!(reason.contains(w), "{name}：原因是「{reason}」");
            }
            (_, other) => panic!("{name}：結果是 {other:?}"),
        }
        assert!(
            ran.stderr.contains("工人結束：工作 7、執行編號 2"),
            "{name}：{}",
            ran.stderr
        );
    }
}

/// 工人跑著時，每 10 毫秒讀一次回報，只留次數有變的那幾份。
fn watch_beats(dir: &Path) -> Vec<Beat> {
    let child = start_worker(dir);
    let mut child = Some(child);
    let mut beats: Vec<Beat> = Vec::new();
    let started = Instant::now();
    while let Some(mut c) = child.take() {
        if let Ok(Some(beat)) = read_beat(dir)
            && beats.last().is_none_or(|b| b.seq != beat.seq)
        {
            beats.push(beat);
        }
        if c.try_wait().unwrap().is_none() && started.elapsed() < Duration::from_secs(10) {
            child = Some(c);
            std::thread::sleep(Duration::from_millis(10));
        } else {
            let ran = wait_worker(c, dir);
            assert_eq!(ran.code, Some(0), "{}", ran.stderr);
        }
    }
    beats
}

fn assert_seq_rises(beats: &[Beat]) {
    assert!(beats.len() >= 3, "回報只有 {} 份", beats.len());
    assert!(
        beats.windows(2).all(|w| w[0].seq < w[1].seq),
        "次數沒有一直變大：{beats:?}"
    );
}

/// 7：維持連線不算有輸出。當成一般輸出的話「最後一次有輸出」會有值、這列紅。
#[test]
fn keep_alive_is_not_output() {
    let prompt = "fake: work 600\nfake: keep-alive-every 50\nfake: result none";
    let dir = prepared("keep-alive", &order(prompt, fake_ai()));
    let beats = watch_beats(&dir);
    assert_seq_rises(&beats);
    assert!(
        beats.iter().all(|b| b.last_output_at.is_none()),
        "{beats:?}"
    );
}

/// 7b：有一般輸出時，「最後一次有輸出」跟著往後。
#[test]
fn real_output_moves_last_output_time() {
    let prompt =
        "fake: work 600\nfake: keep-alive-every 50\nfake: output-every 100\nfake: result none";
    let dir = prepared("output", &order(prompt, fake_ai()));
    let beats = watch_beats(&dir);
    assert_seq_rises(&beats);
    assert!(
        beats.iter().any(|b| b.last_output_at.is_some()),
        "{beats:?}"
    );
    assert!(
        beats
            .windows(2)
            .all(|w| w[0].last_output_at <= w[1].last_output_at),
        "{beats:?}"
    );
}

/// 8：交了結果之後，等輸入被關、AI 真的結束才寫結果；這段期間照常報平安、寫 AI 還在。
#[test]
fn result_waits_for_ai_to_exit_and_beats_go_on() {
    let script = format!("read x; echo '{PASSED}'; touch A; cat >/dev/null; sleep 0.4; touch B");
    let dir = prepared("linger", &order("x", sh(&script)));
    let child = start_worker(&dir);
    let (mut before_a, mut after_a) = (0u64, None::<Beat>);
    let started = Instant::now();
    let mut child = Some(child);
    while let Some(mut c) = child.take() {
        let seen_a = dir.join("A").exists();
        if let Ok(Some(beat)) = read_beat(&dir) {
            if !seen_a {
                before_a = beat.seq;
            } else if beat.seq > before_a && beat.ai_alive && after_a.is_none() {
                after_a = Some(beat);
            }
        }
        if c.try_wait().unwrap().is_none() && started.elapsed() < Duration::from_secs(10) {
            child = Some(c);
            std::thread::sleep(Duration::from_millis(10));
        } else {
            let ran = wait_worker(c, &dir);
            assert_eq!(ran.code, Some(0), "{}", ran.stderr);
        }
    }
    assert_eq!(finish(&dir).outcome, Outcome::Passed { children: None });
    assert!(dir.join("A").exists());
    assert!(dir.join("B").exists(), "沒有記號 B：輸入沒被關");
    let mtime = |name: &str| {
        std::fs::metadata(dir.join(name))
            .unwrap()
            .modified()
            .unwrap()
    };
    assert!(mtime(RESULT_FILE) >= mtime("B"), "結果檔比 AI 結束還早寫");
    assert!(
        after_a.is_some(),
        "交了結果之後沒有新的回報（A 之前最後是第 {before_a} 次）"
    );
}

/// 9／9b：結果已經在就不叫 AI、結果檔一字未改；沒有結果檔時 AI 有被起（對照組）。
#[test]
fn existing_result_means_no_second_run() {
    let ai = sh("touch ran");
    let dir = prepared("done-already", &order("x", ai.clone()));
    let old = Finish {
        format: 1,
        run: Some(2),
        outcome: Outcome::Failed {
            reason: "上一次的".to_string(),
        },
    };
    write_finish(&dir, &old).unwrap();
    let before = std::fs::read(dir.join(RESULT_FILE)).unwrap();
    let ran = run_worker(&dir);
    assert_eq!(ran.code, Some(0), "{}", ran.stderr);
    assert!(!dir.join("ran").exists(), "結果已經在，AI 還是被起了");
    assert_eq!(std::fs::read(dir.join(RESULT_FILE)).unwrap(), before);

    let dir = prepared("not-done", &order("x", ai));
    run_worker(&dir);
    assert!(dir.join("ran").exists(), "對照組：沒有結果檔時 AI 該被起");
}

/// 9c：同一次執行的工人被重起時，回報次數接著舊的往下數。
#[test]
fn beat_seq_continues_from_old_beat() {
    let dir = prepared("seq", &order("fake: work 100", fake_ai()));
    let old = Beat {
        format: 1,
        seq: 40,
        at: 0,
        ai_alive: true,
        last_output_at: None,
    };
    write_beat(&dir, &old).unwrap();
    run_worker(&dir);
    let seq = read_beat(&dir).unwrap().unwrap().seq;
    assert!(seq > 40, "回報次數倒退成 {seq}");
}

/// 10：派工單讀不懂：交一筆沒做完，執行編號是空的。
#[test]
fn unreadable_order_is_broken_without_run() {
    let dir = temp_dir("bad-order").join("j7-r2");
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join(ORDER_FILE), "這不是派工單").unwrap();
    let ran = run_worker(&dir);
    assert_eq!(ran.code, Some(0), "{}", ran.stderr);
    let got = finish(&dir);
    assert_eq!(got.run, None);
    match got.outcome {
        Outcome::Broken { reason } => assert!(reason.contains("派工單讀不懂"), "{reason}"),
        other => panic!("{other:?}"),
    }
}

/// 起工人、等 AI 寫下程序編號、對它送 SIGTERM，回工人跑完的樣子。
fn kill_ai_midway(name: &str, script: &str) -> (std::path::PathBuf, worker_common::Ran) {
    let dir = prepared(name, &order("x", sh(script)));
    let child = start_worker(&dir);
    let pid = wait_file(&dir.join("pid"));
    sigterm(&pid);
    let ran = wait_worker(child, &dir);
    (dir, ran)
}

/// 12：AI 被訊號砍掉：工人結束碼 3、不寫結果。被砍也寫「沒做完」的話這列紅。
#[test]
fn killed_ai_leaves_no_result() {
    let (dir, ran) = kill_ai_midway("killed", "echo $$ > pid; exec sleep 10");
    assert_eq!(ran.code, Some(3), "{}", ran.stderr);
    assert!(!dir.join(RESULT_FILE).exists());
    assert!(
        ran.stderr.contains("沒寫結果：AI 被訊號 15 砍掉"),
        "{}",
        ran.stderr
    );
}

/// 12b：交了「過」之後才被砍也不寫：先看有沒有結果、再看是不是被砍的話這列紅。
#[test]
fn killed_after_passing_still_leaves_no_result() {
    let script = format!("read x; echo '{PASSED}'; echo $$ > pid; exec sleep 10");
    let (dir, ran) = kill_ai_midway("killed-after-pass", &script);
    assert_eq!(ran.code, Some(3), "{}", ran.stderr);
    assert!(!dir.join(RESULT_FILE).exists());
}

/// 13：AI 自己結束了，它開的孫程序還握著輸出：工人 5 秒內結束，不等孫程序。
/// 拿掉 2 秒的上限、一直等讀到結尾的話這列超過 5 秒。
#[test]
fn grandchild_holding_output_does_not_hold_worker() {
    let script = format!("read x; echo '{PASSED}'; sleep 10 & echo $! > gpid; exit 0");
    let dir = prepared("grandchild", &order("x", sh(&script)));
    let ran = run_worker(&dir);
    let gpid = wait_file(&dir.join("gpid"));
    sigterm(&gpid);
    assert_eq!(ran.code, Some(0), "{}", ran.stderr);
    assert!(ran.took < Duration::from_secs(5), "花了 {:?}", ran.took);
    assert_eq!(finish(&dir).outcome, Outcome::Passed { children: None });
}

/// 14：送給 AI 的題目＝提示詞＋退回原因逐條。
#[test]
fn prompt_carries_feedback() {
    let mut o: Order = order("請審查", sh("head -n 1 > got"));
    o.feedback = vec!["少了測試".to_string(), "命名不清".to_string()];
    let dir = prepared("feedback", &o);
    run_worker(&dir);
    let line = std::fs::read_to_string(dir.join("got")).unwrap();
    let text = foreman::worker::line::parse_prompt_line(&line).unwrap();
    assert_eq!(
        text,
        "請審查\n\n上次被退回的原因：\n- 少了測試\n- 命名不清\n"
    );
}
