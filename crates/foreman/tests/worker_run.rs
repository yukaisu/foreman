//! 工人照派工單叫 AI 做一格：過不過只看 AI 交的第一筆結果行、不看結束碼；交了結果才關 AI 的輸入，
//! 等 AI 結束才寫結果（還沒到等待上限前不砍它）、這段期間照常報平安；維持連線不算有輸出；AI 被訊號砍掉就不寫結果；
//! 同一個資料夾不做第二次、回報次數不倒退；AI 開的孫程序握著輸出也不會讓工人卡住。
//! 回報晚很多、寫不進去時在執行資料夾的 `worker-steps.log` 記一行（最多 20 行）。
//!
//! 邊界：AI 是假的（`foreman fake-ai` 或一小段 `/bin/sh`）；從工人程式開始都是真的：真的起程序、
//! 真的檔、真的訊號、真的時間（回報 50 毫秒一次）。每一列起工人最多等 10 秒，超過就砍掉、這列失敗。
//! 保護不到：經系統的服務管理起與收工人、整組收掉時工人跟 AI 一起死（tests/worker_systemd.rs）；
//! 真的 Claude Code 的輸出長相（tests/worker_claude.rs、tests/claude_real.rs）；交了結果賴著不走、過了等待上限被工人砍掉，
//! 與對話編號、AI 的資料夾、環境（tests/worker_launch.rs）；收回 AI 的改動（tests/worker_collect.rs）。
#![allow(clippy::unwrap_used, clippy::expect_used)]

mod worker_common;

use foreman::worker::account_switch;
use foreman::worker::fake_ai::{RecordEvent, read_record};
use foreman::worker::message::{
    BEAT_FILE, Beat, ChatLine, Finish, ORDER_FILE, Order, Outcome, RESULT_FILE, STEPS_FILE,
    chat_uuid, read_ai_said, read_beat, read_finish, read_heard, write_beat, write_finish,
    write_say,
};
use foreman::worker::run::prompt_text;
use foreman_core::decide::ChildSpec;
use foreman_core::table::Value;
use std::collections::BTreeMap;
use std::path::Path;
use std::time::Duration;
use worker_common::{
    fake_ai, order, prepared, run_worker, sh, sigterm, start_worker, temp_dir, wait_file,
    wait_until,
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
        // 18：題目比管道緩衝大很多、AI 先交結果才讀題目：主執行緒還卡在寫題目時，「讀輸出」就看到結果行，
        // 要請主執行緒寫完再關。這條路徑（StdinSlot 的 close_requested）只有這列守，拿掉會逾時。
        (
            "18 大題目、先交結果才讀",
            "長".repeat(1 << 20),
            sh(&format!("echo '{PASSED}'; cat >/dev/null")),
            Want::Passed(None),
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
    let mut worker = start_worker(dir);
    let mut beats: Vec<Beat> = Vec::new();
    loop {
        let done = worker.exited();
        if let Ok(Some(beat)) = read_beat(dir)
            && beats.last().is_none_or(|b| b.seq != beat.seq)
        {
            beats.push(beat);
        }
        if done {
            break;
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    let ran = worker.wait();
    assert_eq!(ran.code, Some(0), "{}", ran.stderr);
    beats
}

/// 假 AI 做 1 秒、照 `rest` 演，回這段期間看到的回報。寫回報偶爾會被磁碟拖住一秒以上，1 秒裡看到的就不夠；
/// 不到 `want` 份時改做 10 秒重來一次，第二次不管幾份都照回，由那一列自己判。只看份數、不看內容：內容錯了不重來。
/// 代價：重來時時間放長、門檻不變，回報間隔整個變慢（例如不照派工單、每 0.6 秒才一次）這兩列就抓不到；
/// 那個間隔由 9e、9f 兩列守。
fn watch_work(name: &str, rest: &str, want: usize) -> Vec<Beat> {
    let go = |ms: u32| {
        let prompt = format!("fake: work {ms}\n{rest}");
        watch_beats(&prepared(name, &order(&prompt, fake_ai())))
    };
    let beats = go(1000);
    if beats.len() >= want {
        beats
    } else {
        go(10_000)
    }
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
    let beats = watch_work(
        "keep-alive",
        "fake: keep-alive-every 50\nfake: result none",
        3,
    );
    assert_seq_rises(&beats);
    assert!(
        beats.iter().all(|b| b.last_output_at.is_none()),
        "{beats:?}"
    );
}

/// 7b：有一般輸出時，「最後一次有輸出」跟著往後。
#[test]
fn real_output_moves_last_output_time() {
    let beats = watch_work(
        "output",
        "fake: keep-alive-every 50\nfake: output-every 100\nfake: result none",
        // 每 0.05 秒一份、每 0.1 秒一行輸出：看到 10 份時一定已經有過輸出。
        10,
    );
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
/// AI 等回報檔出現才交結果（工人先起 AI、才開始回報，不等的話可能讀到空的），
/// 在輸入被關（工人讀到結果行）之後記下當時的回報次數，等到回報檔再往上 3 次才結束，
/// 並把那時的回報檔抄一份給測試看：「讀到結果行就停回報」改壞時次數不會再動，等滿 5 秒照樣結束、這列紅。
/// 等的是「回報真的又寫了 3 次」這件事、不是固定秒數：寫回報偶爾會被同一顆磁碟上別的程式的大量寫入
/// 拖住 1 秒以上（工人的 `worker-steps.log` 實測），原本固定留 0.4 秒、要讀到 3 份的寫法在機器忙時會紅。
#[test]
fn result_waits_for_ai_to_exit_and_beats_go_on() {
    let seq = r#"$(sed -n 's/.*"seq":\([0-9]*\).*/\1/p' beat.json)"#;
    let script = format!(
        "read x; while [ ! -f beat.json ]; do sleep 0.01; done; echo '{PASSED}'; touch A; cat >/dev/null; s={seq}; echo $s > seq-at-close; i=0; \
         while [ {seq} -lt $((s + 3)) ] && [ $i -lt 500 ]; do sleep 0.01; i=$((i + 1)); done; \
         cp beat.json beat-before-exit; touch B"
    );
    let dir = prepared("linger", &order("x", sh(&script)));
    let ran = run_worker(&dir);
    assert_eq!(ran.code, Some(0), "{}", ran.stderr);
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
    let at_close: u64 = std::fs::read_to_string(dir.join("seq-at-close"))
        .unwrap()
        .trim()
        .parse()
        .unwrap();
    let before_exit: Beat =
        serde_json::from_str(&std::fs::read_to_string(dir.join("beat-before-exit")).unwrap())
            .unwrap();
    assert!(
        before_exit.seq >= at_close + 3,
        "輸入被關時是第 {at_close} 次，等了 5 秒 AI 結束前還是第 {} 次：讀到結果行之後回報停了",
        before_exit.seq
    );
    assert!(
        before_exit.ai_alive,
        "AI 還沒結束，回報卻寫 AI 不在：{before_exit:?}"
    );
}

/// 9／9b：結果已經在就不叫 AI、結果檔一字未改；沒有結果檔時 AI 有被起（對照組）。
#[test]
fn existing_result_means_no_second_run() {
    let ai = sh("touch ran");
    let dir = prepared("done-already", &order("x", ai.clone()));
    let old = Finish {
        model: None,
        model_asked: None,
        format: 1,
        run: Some(2),
        outcome: Outcome::Failed {
            reason: "上一次的".to_string(),
        },
        conversation_id: None,
        ai_error: None,
        api_key_source: None,
        result_line_at: None,
        files_said: None,
        files_check: None,
        criteria_said: None,
        criteria_check: None,
        criteria_version: None,
        quote_first_gaps: Vec::new(),
        form: None,
        account: None,
        compactions: 0,
        no_model_rules: false,
        quota: None,
        mockup_files: Vec::new(),
        to_user: Vec::new(),
        prevent: None,
        changed: None,
        compared: false,
        again: Vec::new(),
        unreadable: false,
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
        model: None,
        model_asked: None,
        format: 1,
        seq: 40,
        at: 0,
        ai_alive: true,
        last_output_at: None,
        account: None,
        quota: None,
        doing: None,
        repeats: Vec::new(),
    };
    write_beat(&dir, &old).unwrap();
    run_worker(&dir);
    let seq = read_beat(&dir).unwrap().unwrap().seq;
    assert!(seq > 40, "回報次數倒退成 {seq}");
}

/// 9d：舊回報讀不懂：次數從 1 重數，並在工人的錯誤輸出留一行，紀錄查得到次數為什麼倒退。
#[test]
fn unreadable_old_beat_is_logged() {
    let dir = prepared("bad-beat", &order("fake: result passed", fake_ai()));
    std::fs::write(dir.join("beat.json"), "壞掉的回報").unwrap();
    let ran = run_worker(&dir);
    assert_eq!(ran.code, Some(0), "{}", ran.stderr);
    assert!(
        ran.stderr.contains("舊的回報讀不懂，次數從 1 重數"),
        "{}",
        ran.stderr
    );
    assert!(read_beat(&dir).unwrap().is_some(), "重數之後該寫出新的回報");
}

/// 工人自己記的各階段（`worker-steps.log`）裡，含 `what` 的那幾行。
fn steps_with(dir: &Path, what: &str) -> Vec<String> {
    std::fs::read_to_string(dir.join(STEPS_FILE))
        .unwrap()
        .lines()
        .filter(|l| l.contains(what))
        .map(str::to_string)
        .collect()
}

/// 9e：回報晚很多時（整組被凍住 0.6 秒，回報 50 毫秒一次），工人在 `worker-steps.log` 記一行晚了多久、
/// 晚在睡醒還是寫檔：控制程式收掉還活著的工人時，從這行分得出是工人卡住還是期限太短。
#[test]
fn late_beat_is_logged_in_steps() {
    let dir = prepared("late-beat", &order("fake: work 2000", fake_ai()));
    let mut worker = start_worker(&dir);
    wait_file(&dir.join("beat.json"));
    worker.signal_group("-STOP");
    std::thread::sleep(Duration::from_millis(600));
    worker.signal_group("-CONT");
    while !worker.exited() {
        std::thread::sleep(Duration::from_millis(20));
    }
    let ran = worker.wait();
    assert_eq!(ran.code, Some(0), "{}", ran.stderr);
    // 不要求剛好 1 行：機器忙時寫回報會被磁碟拖住，另外記幾行「晚在寫檔」是對的（2026-12-15 同時跑時
    // 記到 3 行，凍住那行之外兩行晚在寫檔）。要守的是凍住那段記得下來、晚得夠多；記太多行由 9f 那列的上限守。
    // 看「離上一次寫完」不看「睡醒晚」：凍住可能落在睡著時（算進睡醒晚），也可能落在寫檔中間（算進寫檔，
    // 機器忙、寫檔被拖長時更常見），只有兩段加起來的這個數不管落在哪都至少 600。
    let late = steps_with(&dir, "回報晚了");
    assert!(!late.is_empty(), "凍住 600 毫秒卻沒記「回報晚了」");
    let gap = |line: &String| -> u64 {
        line.split("離上一次寫完 ")
            .nth(1)
            .and_then(|s| s.split(' ').next())
            .and_then(|n| n.parse().ok())
            .unwrap_or_else(|| panic!("讀不出晚了多久：{line}"))
    };
    assert!(
        late.iter().any(|l| gap(l) >= 500),
        "凍住 600 毫秒，卻沒有一行離上一次寫完超過 500 毫秒：{late:?}"
    );
}

/// 9f：回報寫不進去（暫存檔的位置被一個資料夾占住）時記下原因，最多 20 行，不會一直長大；工人照樣做完。
#[test]
fn unwritable_beat_is_logged_at_most_twenty_times() {
    let dir = prepared("stuck-beat", &order("fake: work 2000", fake_ai()));
    std::fs::create_dir(dir.join(".beat.json.tmp")).unwrap();
    let ran = run_worker(&dir);
    assert_eq!(ran.code, Some(0), "{}", ran.stderr);
    assert_eq!(finish(&dir).outcome, Outcome::Passed { children: None });
    let failed = steps_with(&dir, "回報寫不進去");
    assert_eq!(failed.len(), 20, "{failed:?}");
    assert!(failed[0].contains("第 1 次回報寫不進去"), "{}", failed[0]);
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
    let worker = start_worker(&dir);
    let pid = wait_file(&dir.join("pid"));
    sigterm(&pid);
    let ran = worker.wait();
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

/// 帳號：假 AI（`foreman fake-ai`）印環境變數 `FOREMAN_FAKE_ACCOUNT` 當帳號，工人照派工單的環境讀，寫進回報與結果檔；
/// 沒設（讀不到）帳號空著、錯誤輸出印一行、AI 照樣做完。`/bin/sh` 當假 AI 的不讀帳號（不多跑一遍腳本）、不印那行。
#[test]
fn account_is_read_before_the_ai_starts() {
    let mut o = order("fake: result passed", fake_ai());
    o.ai.env.insert(
        "FOREMAN_FAKE_ACCOUNT".to_string(),
        "you@example.com".to_string(),
    );
    let dir = prepared("account", &o);
    let ran = run_worker(&dir);
    assert_eq!(ran.code, Some(0), "{}", ran.stderr);
    assert_eq!(finish(&dir).account.as_deref(), Some("you@example.com"));
    assert_eq!(
        read_beat(&dir).unwrap().unwrap().account.as_deref(),
        Some("you@example.com")
    );

    let dir = prepared("account-none", &order("fake: result passed", fake_ai()));
    let ran = run_worker(&dir);
    assert_eq!(ran.code, Some(0), "{}", ran.stderr);
    let f = finish(&dir);
    assert_eq!(f.account, None);
    assert!(matches!(f.outcome, Outcome::Passed { .. }));
    assert!(
        ran.stderr.contains("工人：讀不到這次用的帳號"),
        "{}",
        ran.stderr
    );

    let script = format!("echo ran >> count; echo '{PASSED}'; cat > /dev/null");
    let dir = prepared("account-sh", &order("x", sh(&script)));
    let ran = run_worker(&dir);
    assert_eq!(
        std::fs::read_to_string(dir.join("count")).unwrap(),
        "ran\n",
        "sh 當假 AI 時腳本被多跑了"
    );
    assert!(!ran.stderr.contains("讀不到這次用的帳號"), "{}", ran.stderr);
}

// ---- 做到一半換帳號：換成哪個、幾點記在執行資料夾 ----

const A: &str = "a@example.com";
const B: &str = "b@example.com";

/// 登入的帳號由測試隨時改的一次執行：假 AI 等到 `finish` 才做完。`every` 是多久讀一次帳號（毫秒）。
struct Login {
    dir: std::path::PathBuf,
    worker: worker_common::Worker,
}

impl Login {
    fn start(name: &str, account: &str, every: u64) -> Login {
        let home = temp_dir(&format!("{name}-login"));
        let (login, log) = (home.join("login"), home.join("reads"));
        std::fs::write(&login, account).unwrap();
        let prompt = "fake: sh while [ ! -e go ]; do sleep 0.02; done\nfake: result passed";
        let mut o = order(prompt, fake_ai());
        o.account_every_ms = Some(every);
        for (key, path) in [("FILE", &login), ("LOG", &log)] {
            let path = path.to_string_lossy().into_owned();
            o.ai.env.insert(format!("FOREMAN_FAKE_ACCOUNT_{key}"), path);
        }
        std::fs::write(home.join("prompt"), prompt_text(&o)).unwrap();
        let dir = prepared(name, &o);
        let worker = start_worker(&dir);
        let l = Login { dir, worker };
        // 有回報代表起 AI 前那次已經讀完（假 AI 先記「讀過」才讀，數次數分不出讀完沒）。
        wait_until(Duration::from_secs(20), "第一次回報", || {
            read_beat(&l.dir).is_ok_and(|b| b.is_some())
        });
        l
    }

    fn home(&self) -> std::path::PathBuf {
        let run = self.dir.parent().unwrap();
        let name = run.file_name().unwrap().to_string_lossy().into_owned();
        run.with_file_name(format!("{name}-login"))
    }

    fn reads(&self) -> usize {
        std::fs::read_to_string(self.home().join("reads")).map_or(0, |t| t.lines().count())
    }

    fn wait_reads(&self, n: usize) {
        wait_until(Duration::from_secs(20), "再讀幾次帳號", || {
            self.reads() >= n
        });
    }

    /// 換登入的帳號，等工人真的用新的讀完一次：再多兩次，第二次開始讀時前一次已經判完。
    fn switch(&self, account: &str) {
        std::fs::write(self.home().join("login"), account).unwrap();
        self.wait_reads(self.reads() + 2);
    }

    fn finish(self) -> (std::path::PathBuf, worker_common::Ran) {
        std::fs::write(self.dir.join("go"), "").unwrap();
        let ran = self.worker.wait();
        assert_eq!(ran.code, Some(0), "{}", ran.stderr);
        (self.dir, ran)
    }
}

fn switched_to(dir: &Path) -> Vec<String> {
    account_switch::read(dir)
        .into_iter()
        .map(|s| s.account)
        .collect()
}

/// 換過去、讀到之後又換回來：兩次都記，時間照順序；回報、結果的帳號仍是開始時那個；給 AI 的題目裡沒有帳號。
#[test]
fn account_switch_midway_is_written() {
    let before = foreman::cmd_job::now();
    let l = Login::start("switch-midway", A, 50);
    l.switch(B);
    assert_eq!(
        read_beat(&l.dir).unwrap().unwrap().account.as_deref(),
        Some(A)
    );
    l.switch(A);
    let prompt = std::fs::read_to_string(l.home().join("prompt")).unwrap();
    assert!(!prompt.contains("@example.com"), "{prompt}");
    let (dir, ran) = l.finish();
    assert_eq!(switched_to(&dir), [B, A], "{}", ran.stderr);
    let at: Vec<i64> = account_switch::read(&dir).iter().map(|s| s.at).collect();
    assert!(before <= at[0] && at[0] <= at[1], "{at:?}");
    assert_eq!(finish(&dir).account.as_deref(), Some(A));
}

/// 同一個帳號、中途讀不到、再讀到同一個：都不算換，沒有紀錄檔；讀不到好幾次只印一行。
#[test]
fn account_switch_not_written_when_same_or_unreadable() {
    let l = Login::start("switch-none", A, 50);
    l.wait_reads(4);
    l.switch("");
    l.wait_reads(l.reads() + 3);
    l.switch(A);
    let (dir, ran) = l.finish();
    assert!(!dir.join(account_switch::SWITCHES_FILE).exists());
    assert_eq!(ran.stderr.matches("讀不到").count(), 1, "{}", ran.stderr);
}

/// 開始時讀不到：第一次讀到的只當比較的起點，之後再換才記；讀不到那行起 AI 前印過，不再印。
#[test]
fn account_switch_starts_from_the_first_read() {
    let l = Login::start("switch-late", "", 50);
    l.wait_reads(4);
    l.switch(A);
    l.switch(B);
    let (dir, ran) = l.finish();
    assert_eq!(switched_to(&dir), [B], "{}", ran.stderr);
    assert_eq!(finish(&dir).account, None);
    assert_eq!(ran.stderr.matches("讀不到").count(), 1, "{}", ran.stderr);
}

/// 快做完才換帳號、還沒輪到下一次讀：交出結果後補讀的那次記得到。
#[test]
fn account_switch_just_before_the_end() {
    let l = Login::start("switch-end", A, 600_000);
    std::fs::write(l.home().join("login"), B).unwrap();
    let (dir, ran) = l.finish();
    assert_eq!(switched_to(&dir), [B], "{}", ran.stderr);
}

// ---- 你說的話（插話）：送進 AI 輸入、讀到才算、送了沒讀到的結果不算 ----

/// 控制程式寫一句插話（`say/<編號>.json`），跟巡查用同一支。
fn say(dir: &Path, id: i64, text: &str) {
    let line = ChatLine {
        id,
        text: text.to_string(),
        at: 1,
    };
    assert!(write_say(dir, &line).unwrap(), "同名已在");
}

fn heard_ids(dir: &Path) -> Vec<i64> {
    read_heard(dir)
        .unwrap()
        .map(|h| h.heard.iter().map(|x| x.id).collect())
        .unwrap_or_default()
}

/// 假 AI 起落紀錄裡讀到某一句幾次。
fn heard_times(record: &Path, uuid: &str) -> usize {
    read_record(record)
        .unwrap()
        .iter()
        .filter(|e| e.event == RecordEvent::Heard && e.note.as_deref() == Some(uuid))
        .count()
}

fn did(dir: &Path) -> String {
    finish(dir).files_said.map(|f| f.did).unwrap_or_default()
}

/// 做到一半送一句：AI 做完手上這步讀到，交的結果裡看得到那句；`heard.json` 記下、只讀到一次。
#[test]
fn chat_midway_is_heard_before_the_result() {
    let dir = temp_dir("chat-midway");
    let record = dir.join("record.log");
    let prompt = format!(
        "fake: hear\nfake: work 3000\nfake: record {}",
        record.display()
    );
    let run_dir = prepared("chat-midway-run", &order(&prompt, fake_ai()));
    let w = start_worker(&run_dir);
    // 題目讀到了（`prompt_at` 有值）才送：不然那句可能跟題目一起進去，驗不到「做到一半」。
    wait_until(Duration::from_secs(5), "題目讀到", || {
        read_heard(&run_dir)
            .ok()
            .flatten()
            .is_some_and(|h| h.prompt_at.is_some())
    });
    say(&run_dir, 5, "欄位順序照畫面上的");
    let ran = w.wait();
    assert_eq!(ran.code, Some(0), "{}", ran.stderr);
    assert!(matches!(finish(&run_dir).outcome, Outcome::Passed { .. }));
    assert!(
        did(&run_dir).contains("欄位順序照畫面上的"),
        "{}",
        did(&run_dir)
    );
    assert_eq!(heard_ids(&run_dir), vec![5]);
    assert_eq!(heard_times(&record, &chat_uuid(5)), 1);
}

/// 送進去了、AI 還沒讀到就交了：那筆不算、輸入不關；AI 讀到那句、再交一筆才算（結果的 `did` 是那句）。
/// 拿掉「送了的話都讀到了才算」的話第一筆就算數，`did` 是空的，這列紅。
#[test]
fn result_with_unheard_chat_does_not_count() {
    let prompt = "fake: hear-after 600\nfake: work 2000";
    let dir = prepared("chat-unheard", &order(prompt, fake_ai()));
    let w = start_worker(&dir);
    wait_until(Duration::from_secs(5), "第一次回報", || {
        dir.join(BEAT_FILE).exists()
    });
    say(&dir, 6, "日期用台北時間");
    let ran = w.wait();
    assert_eq!(ran.code, Some(0), "{}", ran.stderr);
    assert_eq!(did(&dir), "日期用台北時間");
    assert_eq!(heard_ids(&dir), vec![6]);
}

/// 交了不算的那筆就自己結束（沒再讀、沒再交）：照它最後交的那筆判，摘要註明還有話沒讀到。
#[test]
fn ai_leaving_after_an_unheard_result_is_judged_on_that_result() {
    // 讀題目、等 2 秒（送話執行緒半秒看一次，這段期間會把那句寫進去）、交過、不讀就走。
    let script = format!("read x; sleep 2; echo '{PASSED}'");
    let dir = prepared("chat-leave", &order("x", sh(&script)));
    say(&dir, 7, "先別交");
    let ran = run_worker(&dir);
    assert_eq!(ran.code, Some(0), "{}", ran.stderr);
    assert!(matches!(finish(&dir).outcome, Outcome::Passed { .. }));
    assert!(
        ran.stderr.contains("交結果時還有你說的話沒讀到"),
        "{}",
        ran.stderr
    );
    assert_eq!(heard_ids(&dir), Vec::<i64>::new());
}

/// 輸入關了之後才到的話不送，留給下一次叫 AI（`heard.json` 沒有、步驟紀錄沒有送出那行）。
#[test]
fn chat_after_the_input_closed_is_kept() {
    let dir = prepared("chat-late", &order("fake: linger 1500", fake_ai()));
    let w = start_worker(&dir);
    wait_until(Duration::from_secs(5), "交了結果", || {
        read_beat(&dir)
            .ok()
            .flatten()
            .is_some_and(|b| b.last_output_at.is_some())
    });
    std::thread::sleep(Duration::from_millis(300));
    say(&dir, 8, "太晚了");
    let ran = w.wait();
    assert_eq!(ran.code, Some(0), "{}", ran.stderr);
    assert_eq!(heard_ids(&dir), Vec::<i64>::new());
    assert!(steps_with(&dir, "送一句插話").is_empty());
}

/// 派工單帶的話：題目那行被讀到時一起算讀到；同一句的 `say/` 檔在也不再當插話送（只讀到題目那一次）。
#[test]
fn chat_carried_in_the_order_is_not_sent_again() {
    let dir = temp_dir("chat-carried");
    let record = dir.join("record.log");
    let prompt = format!(
        "fake: hear\nfake: work 1500\nfake: record {}",
        record.display()
    );
    let mut o = order(&prompt, fake_ai());
    o.chat = vec![ChatLine {
        id: 9,
        text: "用台北時間".to_string(),
        at: 1,
    }];
    let run_dir = prepared("chat-carried-run", &o);
    say(&run_dir, 9, "用台北時間");
    let ran = run_worker(&run_dir);
    assert_eq!(ran.code, Some(0), "{}", ran.stderr);
    let heard = read_heard(&run_dir).unwrap().unwrap();
    assert!(heard.prompt_at.is_some());
    assert_eq!(heard_ids(&run_dir), vec![9]);
    assert_eq!(heard_times(&record, &chat_uuid(9)), 0);
}

/// AI 說的話：每段接進 `ai-said.jsonl`（從 1 數），最後一段的第一行是回報的「在做什麼」。
#[test]
fn ai_words_go_to_the_said_file_and_doing() {
    let prompt = "fake: say 開始改匯出指令，先讀 export.py\nfake: say 測試過了\nfake: work 400";
    let dir = prepared("chat-said", &order(prompt, fake_ai()));
    let ran = run_worker(&dir);
    assert_eq!(ran.code, Some(0), "{}", ran.stderr);
    let said = read_ai_said(&dir).unwrap();
    let got: Vec<(u64, &str)> = said.iter().map(|s| (s.n, s.text.as_str())).collect();
    assert_eq!(
        got,
        vec![(1, "開始改匯出指令，先讀 export.py"), (2, "測試過了")]
    );
    assert_eq!(
        read_beat(&dir).unwrap().unwrap().doing.as_deref(),
        Some("測試過了")
    );
}

/// `fake: did` 的每一行（同一個動作、回來的內容）。
fn fake_did(command: &str, result: &str) -> String {
    let did =
        serde_json::json!({ "tool": "Bash", "input": { "command": command }, "result": result });
    format!("fake: did {did}")
}

/// 同一個動作得到同樣的結果：工人數進回報檔的 `repeats`，只差數字算同一種；內容不同的不算。
#[test]
fn the_same_move_with_the_same_result_is_counted_in_the_beat() {
    let mut lines: Vec<String> = (0..6)
        .map(|i| {
            fake_did(
                &format!("sleep {i}; cat watch.log"),
                &format!("10:0{i} 還在跑"),
            )
        })
        .collect();
    lines.push("fake: work 400".to_string());
    let dir = prepared("repeat-six", &order(&lines.join("\n"), fake_ai()));
    let ran = run_worker(&dir);
    assert_eq!(ran.code, Some(0), "{}", ran.stderr);
    let beat = read_beat(&dir).unwrap().unwrap();
    assert_eq!(beat.repeats.len(), 1, "{:?}", beat.repeats);
    assert_eq!(beat.repeats[0].times, 6);
    assert_eq!(beat.repeats[0].action, "Bash sleep 0; cat watch.log");
    assert_eq!(beat.repeats[0].result, "10:00 還在跑");

    // 5 次同樣、1 次回來的內容不同：最多是 5。
    let mut lines: Vec<String> = (0..5).map(|_| fake_did("cargo test", "1 failed")).collect();
    lines.push(fake_did("cargo test", "ok"));
    lines.push("fake: work 400".to_string());
    let dir = prepared("repeat-five", &order(&lines.join("\n"), fake_ai()));
    let ran = run_worker(&dir);
    assert_eq!(ran.code, Some(0), "{}", ran.stderr);
    let beat = read_beat(&dir).unwrap().unwrap();
    assert_eq!(
        beat.repeats.iter().map(|r| r.times).collect::<Vec<_>>(),
        [5]
    );
}

/// 只叫工具、沒說話的那行不寫進 AI 說的話、不改回報的「在做什麼」（照舊是前面說的那一句）。
#[test]
fn a_bare_tool_call_is_not_said() {
    let prompt = format!(
        "fake: say 先看紀錄\n{}\n{}\nfake: work 400",
        fake_did("cat watch.log", "還在跑"),
        fake_did("cat watch.log", "還在跑")
    );
    let dir = prepared("repeat-bare", &order(&prompt, fake_ai()));
    let ran = run_worker(&dir);
    assert_eq!(ran.code, Some(0), "{}", ran.stderr);
    let said = read_ai_said(&dir).unwrap();
    assert_eq!(
        said.iter().map(|s| s.text.as_str()).collect::<Vec<_>>(),
        ["先看紀錄"]
    );
    let beat = read_beat(&dir).unwrap().unwrap();
    assert_eq!(beat.doing.as_deref(), Some("先看紀錄"));
    assert_eq!(beat.repeats[0].times, 2);
}
