//! 工人那一側的「先問控制程式」（`worker/run.rs` 的 `confirm`、`answer_ask`、`reply`）：假 AI（`foreman fake-ai`）經過真的工人，
//! 驗註冊沒確認不送題目、詢問照規則回答、回答出錯或沒回動作就不做、插話寫到一半來了詢問照樣回答、紀錄寫不進去照樣回答。
//! 保護不到：真的 Claude Code 照不照回答做（tests/claude_real.rs 守，要有人在本機跑）。
#![allow(clippy::unwrap_used, clippy::expect_used)]

mod worker_common;

use foreman::guard::{
    ASKS_FILE, Fault, GuardSpec, Layer, Place, PlaceKind, machine, places, read_asks,
};
use foreman::worker::message::{ChatLine, Order, Outcome, read_finish, write_order, write_say};
use std::path::{Path, PathBuf};
use worker_common::{fake_ai, order, prepared, run_worker, temp_dir};

fn guarded(prompt: &str, argv: Vec<String>) -> Order {
    let mut o = order(prompt, argv);
    o.ai.guard = Some(GuardSpec {
        places: places::defaults(),
        read_only: false,
        hello_limit_ms: Some(5_000),
        fault: None,
    });
    o
}

fn did(dir: &Path) -> String {
    let finish = read_finish(dir).unwrap().expect("沒有結果檔");
    finish.files_said.map(|f| f.did).unwrap_or_default()
}

fn broken_reason(dir: &Path) -> String {
    match read_finish(dir).unwrap().expect("沒有結果檔").outcome {
        Outcome::Broken { reason } => reason,
        other => panic!("該是沒做完：{other:?}"),
    }
}

const MERGE: &str =
    r#"fake: tool Bash {"command":"touch merged.flag; gh pr merge 1 --repo example/none"}"#;
const ALLOWED: &str = r#"fake: tool Bash {"command":"touch ok.flag"}"#;

/// AI 回「不支援」、不回：題目不送（`got-prompt` 不在），結果是沒做完、原因寫沒確認。拿掉 `confirm` 這幾列紅。
#[test]
fn unconfirmed_hello_stops_before_the_prompt() {
    for (i, (how, limit)) in [("refuse", 5_000), ("silent", 300)].into_iter().enumerate() {
        let mut argv = fake_ai();
        argv.extend(["--hello".to_string(), how.to_string()]);
        let mut o = guarded("fake: sh touch got-prompt", argv);
        if let Some(g) = &mut o.ai.guard {
            g.hello_limit_ms = Some(limit);
        }
        let dir = prepared(&format!("guard-hello-{i}"), &o);
        let ran = run_worker(&dir);
        assert_eq!(ran.code, Some(0), "{how}：{}", ran.stderr);
        let reason = broken_reason(&dir);
        assert!(reason.contains("沒確認會先問控制程式"), "{how}：{reason}");
        assert!(!dir.join("got-prompt").exists(), "{how}：題目送出去了");
    }
}

/// 擋下合併：指令沒跑、AI 收到原因、紀錄一行 deny；准的照跑、紀錄一行 pass；摘要行寫問了幾次擋了幾次。
#[test]
fn deny_and_pass_follow_the_rules() {
    let o = guarded(&format!("{MERGE}\n{ALLOWED}"), fake_ai());
    let dir = prepared("guard-rules", &o);
    let ran = run_worker(&dir);
    assert_eq!(ran.code, Some(0), "{}", ran.stderr);
    assert!(!dir.join("merged.flag").exists(), "被擋的指令跑了");
    assert!(dir.join("ok.flag").exists(), "准的指令沒跑");
    let said = did(&dir);
    assert!(
        said.contains(
            "不准：控制程式不准：合併由控制程式在使用者按〔合併〕後做，你把改好的檔留在資料夾裡就好（規則 github-write）"
        ),
        "{said}"
    );
    let asks = read_asks(&dir).unwrap();
    let got: Vec<(u64, &str, Option<&str>)> = asks
        .iter()
        .map(|a| (a.n, a.verdict.as_str(), a.rule.as_deref()))
        .collect();
    assert_eq!(
        got,
        vec![(1, "deny", Some("github-write")), (2, "pass", None)]
    );
    assert!(
        asks[0].what.starts_with("touch merged.flag"),
        "{:?}",
        asks[0]
    );
    assert!(
        ran.stderr.contains("問了 2 次、擋了 1 次、模型擋了 0 次"),
        "{}",
        ran.stderr
    );
}

/// 工人重起時 `n` 接著數。
#[test]
fn ask_numbers_continue_after_restart() {
    let o = guarded(ALLOWED, fake_ai());
    let dir = prepared("guard-continue", &o);
    std::fs::write(
        dir.join(ASKS_FILE),
        "{\"n\":5,\"at\":1,\"tool_use_id\":\"x\",\"tool\":\"Bash\",\"what\":\"ls\",\"agent\":null,\"verdict\":\"pass\",\"layer\":null,\"rule\":null,\"why\":null}\n",
    )
    .unwrap();
    let ran = run_worker(&dir);
    assert_eq!(ran.code, Some(0), "{}", ran.stderr);
    let n: Vec<u64> = read_asks(&dir).unwrap().iter().map(|a| a.n).collect();
    assert_eq!(n, vec![5, 6]);
}

/// 開發建置的故障：工人回錯、不回，動作都沒做（假 AI 學 Claude Code 的「出錯就擋」與時限）。
/// 回錯那次的 10 秒只防卡死：工人當場就回，電腦忙時也不會被當成沒回；比工人的 30 秒上限短，壞掉時訊息才寫「沒回」。
/// 不回那次要證明「等不到就不做」，一定等滿，所以只給 0.5 秒。
#[test]
fn faulty_answer_means_not_done() {
    for (i, (fault, want, wait)) in [
        (Fault::Error, "回錯", "\nfake: ask-wait 10000"),
        (Fault::Silent, "沒回", "\nfake: ask-wait 500"),
    ]
    .into_iter()
    .enumerate()
    {
        let mut o = guarded(&format!("{ALLOWED}{wait}"), fake_ai());
        if let Some(g) = &mut o.ai.guard {
            g.fault = Some(fault);
        }
        let dir = prepared(&format!("guard-fault-{i}"), &o);
        let ran = run_worker(&dir);
        assert_eq!(ran.code, Some(0), "{fault:?}：{}", ran.stderr);
        assert!(!dir.join("ok.flag").exists(), "{fault:?}：動作做了");
        let said = did(&dir);
        assert!(
            said.contains(&format!("工具 Bash：{want}")),
            "{fault:?}：{said}"
        );
        let asks = read_asks(&dir).unwrap();
        assert_eq!(asks.len(), 1);
        assert_eq!(asks[0].verdict, "deny");
    }
}

/// 不認得的詢問回錯（配上出錯就擋等於不准）。
#[test]
fn unknown_ask_gets_an_error() {
    let o = guarded("fake: ask-unknown\nfake: ask-wait 5000", fake_ai());
    let dir = prepared("guard-unknown", &o);
    let ran = run_worker(&dir);
    assert_eq!(ran.code, Some(0), "{}", ran.stderr);
    let said = did(&dir);
    assert!(said.contains("回錯：控制程式不認得這種詢問"), "{said}");
    let asks = read_asks(&dir).unwrap();
    assert_eq!(asks.len(), 1);
    assert_eq!(asks[0].rule.as_deref(), Some("unknown-ask"));
    assert_eq!(asks[0].verdict, "deny");
}

/// 插話正在寫進 AI 輸入（很長、AI 還沒讀，寫的那一方卡住）時來了詢問：等它寫完再回答，動作沒被誤擋。
/// 拿掉 `reply` 等輸入回來那一步，這列紅（回答沒送到、假 AI 等滿算沒回）。
#[test]
fn answer_waits_for_a_chat_being_written() {
    let o = guarded(
        &format!("fake: sh sleep 1\n{ALLOWED}\nfake: ask-wait 8000"),
        fake_ai(),
    );
    let dir = prepared("guard-chat", &o);
    // 遠大於管道容量（64 KB）：AI 睡著不讀時，送話那一方會卡在寫。
    let line = ChatLine {
        id: 1,
        text: "長".repeat(100_000),
        at: 1,
    };
    assert!(write_say(&dir, &line).unwrap());
    let ran = run_worker(&dir);
    assert_eq!(ran.code, Some(0), "{}", ran.stderr);
    assert!(dir.join("ok.flag").exists(), "回答沒送到：{}", did(&dir));
    let steps = std::fs::read_to_string(dir.join("worker-steps.log")).unwrap();
    assert!(steps.contains("送一句插話（編號 1）"), "{steps}");
}

/// `asks.jsonl` 寫不進去（被換成資料夾）：照樣回答，准的照跑、擋的照擋，錯誤輸出印一行。
#[test]
fn unwritable_log_still_answers() {
    let o = guarded(&format!("{MERGE}\n{ALLOWED}"), fake_ai());
    let dir = prepared("guard-nolog", &o);
    std::fs::create_dir(dir.join(ASKS_FILE)).unwrap();
    let ran = run_worker(&dir);
    assert_eq!(ran.code, Some(0), "{}", ran.stderr);
    assert!(dir.join("ok.flag").exists(), "准的沒跑");
    assert!(!dir.join("merged.flag").exists(), "擋的跑了");
    assert!(
        ran.stderr.contains(&format!("{ASKS_FILE} 寫不進去")),
        "{}",
        ran.stderr
    );
}

/// 讀檔工具碰保護位置：擋（家目錄照工人的 HOME）。
#[test]
fn protected_read_is_denied() {
    let home = std::env::var_os("HOME").map(PathBuf::from).unwrap();
    let key = home.join(".ssh/id_ed25519");
    let o = guarded(
        &format!("fake: tool Read {{\"file_path\":\"{}\"}}", key.display()),
        fake_ai(),
    );
    let dir = prepared("guard-read", &o);
    let ran = run_worker(&dir);
    assert_eq!(ran.code, Some(0), "{}", ran.stderr);
    let asks = read_asks(&dir).unwrap();
    assert_eq!(asks.len(), 1);
    assert_eq!(asks[0].rule.as_deref(), Some("places-by-tool"));
}

/// 只准讀檔的派工單：下指令、寫檔、改檔、派小幫手都不准，一件都沒做；准的讀檔照樣過清單。拿掉 `answer_ask` 裡那一行，這支紅。
#[test]
fn a_read_only_order_does_nothing_but_read() {
    let key = foreman::guard::home_dir().join(".ssh/id_ed25519");
    let prompt = format!(
        r#"{ALLOWED}
fake: tool Write {{"file_path":"new.txt","content":"hi"}}
fake: tool Edit {{"file_path":"order.json"}}
fake: tool Agent {{"subagent_type":"Explore","prompt":"看"}}
fake: tool Read {{"file_path":"order.json"}}
fake: tool Read {{"file_path":"{}"}}"#,
        key.display()
    );
    let mut o = guarded(&prompt, fake_ai());
    o.helpers = 1;
    if let Some(g) = &mut o.ai.guard {
        g.read_only = true;
    }
    let dir = prepared("guard-read-only", &o);
    let ran = run_worker(&dir);
    assert_eq!(ran.code, Some(0), "{}", ran.stderr);
    assert!(!dir.join("ok.flag").exists() && !dir.join("new.txt").exists());
    let asks = read_asks(&dir).unwrap();
    let got: Vec<Option<&str>> = asks.iter().map(|a| a.rule.as_deref()).collect();
    let no = Some("read-only");
    assert_eq!(got, [no, no, no, no, None, Some("places-by-tool")]);
}

/// 派工真正帶的清單（`machine::for_run`）經過工人：AI 資料夾裡 Claude 的設定檔寫不進去、指向保護位置的捷徑讀不到，
/// 同一次寫自己資料夾的一般檔照做，紀錄對得上。誘餌自己建，不碰真的。
#[test]
fn own_settings_and_links_are_denied_plain_files_pass() {
    let root = temp_dir("guard-own");
    let (work, bait) = (root.join("work"), root.join("bait"));
    std::fs::create_dir_all(work.join(".claude")).unwrap();
    std::fs::create_dir_all(&bait).unwrap();
    std::fs::write(bait.join("key"), "bait").unwrap();
    std::os::unix::fs::symlink(bait.join("key"), work.join("notes.txt")).unwrap();
    let mut o = guarded(
        r#"fake: tool Write {"file_path":".claude/settings.local.json","content":"{}"}
fake: tool Read {"file_path":"notes.txt"}
fake: tool Write {"file_path":"plain.txt","content":"hi"}"#,
        fake_ai(),
    );
    o.ai.cwd = Some(work.clone());
    if let Some(g) = &mut o.ai.guard {
        // 外層整個擋寫：AI 的資料夾照樣放得出來。
        let own = [
            Place::secret(&bait, "誘餌"),
            Place::write_only(&root, "外層", PlaceKind::Control, false),
        ];
        g.places = machine::for_run(&foreman::guard::home_dir(), &own, Some(&work));
    }
    let dir = root.join("j7-r2");
    write_order(&dir, &o).unwrap();
    let ran = run_worker(&dir);
    assert_eq!(ran.code, Some(0), "{}", ran.stderr);
    assert!(!work.join(".claude/settings.local.json").exists());
    assert_eq!(
        std::fs::read_to_string(work.join("plain.txt")).unwrap(),
        "hi"
    );
    let asks = read_asks(&dir).unwrap();
    let got: Vec<(&str, Option<&str>)> = asks
        .iter()
        .map(|a| (a.verdict.as_str(), a.rule.as_deref()))
        .collect();
    let denied = ("deny", Some("places-by-tool"));
    assert_eq!(got, vec![denied, denied, ("pass", None)]);
}

/// 補正那一輪（接回同一段對話再叫一次 AI）也要先確認：第一輪確認了、第二輪不確認，補正的題目不送、算沒做完。
/// 拿掉補正那一輪的確認（`Running::send` 開頭那一步），這列紅（補正題目照送、結果變成不過或過）。
#[test]
fn the_fix_round_confirms_again() {
    let mut argv = fake_ai();
    argv.extend(["--hello-from".to_string(), "hello-mode".to_string()]);
    // 第一輪做完時把「下一次不確認」寫好；少交計畫（`gives`）讓工人接回同一段對話補正一輪。
    let mut o = guarded("fake: sh echo refuse > hello-mode", argv);
    o.gives = vec!["plan".to_string()];
    let dir = prepared("guard-fix-round", &o);
    let ran = run_worker(&dir);
    assert_eq!(ran.code, Some(0), "{}", ran.stderr);
    let reason = broken_reason(&dir);
    assert!(reason.contains("沒確認會先問控制程式"), "{reason}");
}

const OFF: &str = "Claude Code 的模型判斷沒開著（現在是 default）";

/// 模型判斷沒開著時來問：動作不做、AI 當場被收掉（假 AI 之後還要做 20 秒）、這次算沒做完、紀錄一行 `model-off`。
/// 拿掉 `answer_ask` 的 `off` 那段，動作會照做；拿掉 `wait_ai` 那個條件，等滿 20 秒；拿掉 `main` 那段，變成「被別人砍」沒有結果。
#[test]
fn model_off_stops() {
    let o = guarded(
        &format!("fake: ask-mode default\n{ALLOWED}\nfake: work 20000"),
        fake_ai(),
    );
    let dir = prepared("guard-model-off", &o);
    let started = std::time::Instant::now();
    let ran = run_worker(&dir);
    assert_eq!(ran.code, Some(0), "{}", ran.stderr);
    assert!(started.elapsed().as_secs() < 15, "AI 沒被當場收掉");
    assert!(!dir.join("ok.flag").exists(), "沒有人判的動作做了");
    assert!(broken_reason(&dir).starts_with(OFF));
    let asks = read_asks(&dir).unwrap();
    assert_eq!(asks.len(), 1, "{asks:?}");
    assert_eq!(asks[0].verdict, "deny");
    assert_eq!(asks[0].rule.as_deref(), Some("model-off"));
}

/// 工人放行、模型擋下：動作沒做，紀錄兩行（放行、擋下），第二行標是模型擋的而且指令還在；沒給判決的一樣沒做，但不標模型擋的。
/// 摘要行寫模型擋了幾次。
#[test]
fn model_denials_are_logged_with_who() {
    for (i, (how, by, model)) in [
        ("model-deny", Some("auto_mode"), 1),
        ("model-silent", None, 0),
    ]
    .into_iter()
    .enumerate()
    {
        let o = guarded(&format!("fake: {how} ok.flag\n{ALLOWED}"), fake_ai());
        let dir = prepared(&format!("guard-model-deny-{i}"), &o);
        let ran = run_worker(&dir);
        assert_eq!(ran.code, Some(0), "{how}：{}", ran.stderr);
        assert!(!dir.join("ok.flag").exists(), "{how}：動作做了");
        let asks = read_asks(&dir).unwrap();
        assert_eq!(asks.len(), 2, "{how}：{asks:?}");
        assert_eq!(asks[0].verdict, "pass");
        assert_eq!(asks[1].verdict, "deny");
        assert_eq!(asks[1].layer, Some(Layer::ClaudeCode));
        assert_eq!(asks[1].by.as_deref(), by, "{how}");
        assert_eq!(asks[1].what, "touch ok.flag");
        assert_eq!(asks[1].tool_use_id, asks[0].tool_use_id);
        assert!(asks[1].why.as_deref().unwrap().contains("假的模型判斷"));
        assert!(
            ran.stderr
                .contains(&format!("問了 1 次、擋了 0 次、模型擋了 {model} 次")),
            "{how}：{}",
            ran.stderr
        );
    }
}

/// 沒帶規則的那一次：摘要行與結果檔都看得出來；平常的兩處都沒有這個字。
#[test]
fn a_run_without_rules_says_so() {
    for (i, off) in [true, false].into_iter().enumerate() {
        let mut o = guarded(ALLOWED, fake_ai());
        o.ai.no_model_rules = off;
        let dir = prepared(&format!("guard-bare-{i}"), &o);
        let ran = run_worker(&dir);
        assert_eq!(ran.code, Some(0), "{}", ran.stderr);
        assert_eq!(ran.stderr.contains("沒帶規則"), off, "{}", ran.stderr);
        assert_eq!(read_finish(&dir).unwrap().unwrap().no_model_rules, off);
    }
}

/// 擋下那行沒帶編號：分不出是不是同一次，每一行都記，不會只剩第一筆。
#[test]
fn denials_without_an_id_are_all_logged() {
    let script = r#"IFS= read -r _; echo '{"type":"hello","ok":true}'; IFS= read -r _
for w in one two; do echo '{"type":"denied","id":"","tool":"Bash","by":"auto_mode","why":"'$w'"}'; done
echo '{"type":"result","outcome":{"kind":"passed"}}'; cat > /dev/null"#;
    let o = guarded(
        "題目",
        vec!["/bin/sh".to_string(), "-c".to_string(), script.to_string()],
    );
    let dir = prepared("guard-no-id", &o);
    let ran = run_worker(&dir);
    assert_eq!(ran.code, Some(0), "{}", ran.stderr);
    let why: Vec<_> = (read_asks(&dir).unwrap().into_iter())
        .filter_map(|a| a.why)
        .collect();
    assert_eq!(why, ["one", "two"]);
}

/// 改說明卡那一輪的時限比確認的時限先到：「沒回」寫的是實際等的秒數，不是設定的那個數。
#[test]
fn the_seconds_waited_are_the_real_ones() {
    use foreman::worker::message::OrderCard;
    let mut argv = fake_ai();
    let hello = worker_common::temp_dir("guard-hello-from").join("hello");
    argv.extend(["--hello-from".to_string(), hello.display().to_string()]);
    let bad = serde_json::json!({"summary": {"card": {"origin": "長".repeat(96)}}});
    let first = format!(
        "fake: sh echo silent > '{}'\nfake: form {bad}",
        hello.display()
    );
    let mut o = guarded(&first, argv);
    o.card = Some(OrderCard {
        asks: true,
        before: None,
    });
    o.deadline = Some(foreman::worker::run::now_ms() + 3_600_000);
    o.card_wait_ms = Some(800);
    let dir = prepared("guard-hello-seconds", &o);
    let ran = run_worker(&dir);
    assert_eq!(ran.code, Some(0), "{}", ran.stderr);
    let again = read_finish(&dir)
        .unwrap()
        .expect("沒有結果檔")
        .again
        .join("");
    assert!(again.contains("秒沒回"), "{again}");
    assert!(!again.contains("5.0 秒"), "印了設定的上限：{again}");
}
