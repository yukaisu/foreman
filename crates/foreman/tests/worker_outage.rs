//! AI 做到一半連不上伺服器：工人隔一下、接回同一段對話請它接著做，一次執行只一次；再斷才停下，原因寫連不上。
//! 做過的不重做、兩次改的檔都收得回來；再試也不會好的（沒登入、400、401、429、接不回對話、沒見過的）不試。
//! 跟「結果表填壞請它重交」先後發生時各用各的一次，AI 最多起三次。
//!
//! 邊界：工人程式、檔、時間都是真的；Claude Code 是一支 sh 腳本，印的結果行是 tests/fixtures/claude/ 錄到的。
//! 保護不到：真的 Claude Code 斷線時印什麼（樣本是 2026-12-24 錄的）、接回後 AI 會不會真的不重做（只驗題目有寫）。
#![allow(clippy::unwrap_used, clippy::expect_used)]

#[allow(clippy::duplicate_mod)]
mod claude_fake;
mod worker_common;

use claude_fake::HELLO_SH;
use foreman::claude_versions::looks_like_key;
use foreman::guard::GuardSpec;
use foreman::guard::places;
use foreman::worker::decoy;
use foreman::worker::message::{
    AiKind, ChatLine, CollectKind, Finish, Order, Outcome, Verdict, chat_uuid, read_beat,
    read_finish, read_heard, write_order, write_say,
};
use std::path::PathBuf;
use std::time::Duration;
use worker_common::{order, ready_script, run_worker, start_worker, temp_dir, wait_until};

const FIXTURES: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/fixtures/claude");
const LIST_A: &str = r#"[{"path":"a.txt","change":"added"}]"#;
const LIST_AB: &str = r#"[{"path":"a.txt","change":"added"},{"path":"b.txt","change":"added"}]"#;
const BROKE_500: &str = "init; line result-api-500";

struct Case {
    top: PathBuf,
    dir: PathBuf,
    order: Order,
}

/// 假 Claude Code 第 n 次被起來就演 `acts` 的第 n 段，多起的演最後一段。每次收到的題目、參數存成 `prompt-n`、`args-n`。
/// 可以用：`init`（開場那行，帶對話編號）、`line <樣本>`、`pass <改檔清單>`；演完等輸入關了才結束。
fn case(name: &str, acts: &[&str]) -> Case {
    let top = temp_dir(&format!("outage-{name}"));
    let dir = top.join("runs").join("j7-r2");
    let work = top.join("work");
    std::fs::create_dir_all(&work).unwrap();
    std::fs::create_dir_all(&dir).unwrap();
    let program = top.join("claude");
    let acts: String = (acts.iter().enumerate())
        .map(|(i, a)| match i + 1 == acts.len() {
            true => format!("*) {a};;\n"),
            false => format!("{}) {a};;\n", i + 1),
        })
        .collect();
    let script = format!(
        r#"F='{FIXTURES}'; D='{top}'
[ "$1" = auth ] && {{ cat "$F/auth-status.json"; exit 0; }}
N=$(( $(cat "$D/n" 2>/dev/null || echo 0) + 1 )); echo $N > "$D/n"
printf '%s ' "$@" > "$D/args-$N"
while [ $# -gt 0 ]; do case "$1" in --session-id|--resume) ID="$2";; esac; shift; done
IFS= read -r line
{HELLO_SH}printf '%s' "$line" > "$D/prompt-$N"
init() {{ sed "s/8e60fbca-86ac-430e-8f3e-a0ee721af3c3/$ID/" "$F/init.jsonl"; }}
line() {{ cat "$F/$1.jsonl"; }}
pass() {{ sed "s|\"files\": \[\]|\"files\": $1|" "$F/result-passed-handmade.jsonl"; }}
case $N in
{acts}esac
cat > /dev/null
"#,
        top = top.display()
    );
    ready_script(&program, &script);
    let mut o = order("請改檔", vec![program.to_str().unwrap().to_string()]);
    o.ai.kind = AiKind::ClaudeCode;
    o.ai.guard = Some(GuardSpec {
        places: places::defaults(),
        read_only: false,
        hello_limit_ms: Some(5_000),
        fault: None,
    });
    let place = top.join(decoy::DIR).to_str().unwrap().to_string();
    o.ai.env.insert(decoy::ENV.to_string(), place);
    let keys = std::env::vars_os().filter_map(|(name, _)| name.into_string().ok());
    o.ai.env_remove.extend(keys.filter(|k| looks_like_key(k)));
    o.ai.cwd = Some(work);
    o.collect = CollectKind::Copy;
    o.check_files = true;
    o.outage_wait_ms = Some(100);
    Case { top, dir, order: o }
}

impl Case {
    fn run(&self) -> Finish {
        write_order(&self.dir, &self.order).unwrap();
        let ran = run_worker(&self.dir);
        assert_eq!(ran.code, Some(0), "{}", ran.stderr);
        read_finish(&self.dir).unwrap().unwrap()
    }

    fn read(&self, name: &str) -> String {
        std::fs::read_to_string(self.top.join(name)).unwrap_or_default()
    }

    /// AI 被起了幾次。
    fn starts(&self) -> String {
        self.read("n").trim().to_string()
    }

    fn doing(&self) -> String {
        let beat = read_beat(&self.dir).ok().flatten();
        beat.and_then(|b| b.doing).unwrap_or_default()
    }
}

fn reason(f: &Finish) -> &str {
    match &f.outcome {
        Outcome::Broken { reason } => reason,
        other => panic!("應該停下：{other:?}"),
    }
}

fn passed(f: &Finish) {
    assert!(matches!(f.outcome, Outcome::Passed { .. }), "{f:?}");
}

/// 斷線後接同一段對話做完：不重送題目、請它別重做，兩次改的檔一起收回，結果檔留一筆。三種錄到的斷線都一樣。
#[test]
fn an_outage_is_picked_up_in_the_same_conversation() {
    for (broke, what) in [
        ("result-api-500", "API 500"),
        ("result-connection-refused", "連線斷了"),
        ("result-cut-midway", "連線斷了"),
    ] {
        let first = format!("echo a >> a.txt; init; line {broke}");
        let second = format!("echo b >> b.txt; init; pass '{LIST_AB}'");
        let c = case(broke, &[&first, &second]);
        let f = c.run();
        passed(&f);
        assert_eq!(c.starts(), "2", "{broke}");
        let id = f.conversation_id.clone().unwrap();
        assert!(c.read("args-1").contains(&format!("--session-id {id}")));
        assert!(c.read("args-2").contains(&format!("--resume {id}")));
        let asked = c.read("prompt-2");
        assert!(asked.contains("做過的不要再做一次"), "{asked}");
        assert!(!asked.contains("請改檔"), "不重送原本的題目：{asked}");
        let a = std::fs::read_to_string(c.top.join("work/a.txt")).unwrap();
        assert_eq!(a, "a\n");
        let check = f.files_check.unwrap();
        assert_eq!((check.verdict, check.rounds), (Verdict::Matched, 1));
        assert_eq!(
            f.again,
            vec![format!("連不上 Claude 的伺服器（{what}），隔 1 分鐘接著做")]
        );
        assert_eq!(f.ai_error, None, "接回來做完了，不算出錯");
    }
}

/// 連斷兩次：停下，AI 只起兩次；原因寫連不上與試過一次，原值附在後面。
#[test]
fn a_second_outage_stops_with_a_plain_reason() {
    let c = case("twice", &[BROKE_500]);
    let f = c.run();
    let text = reason(&f);
    assert!(
        text.starts_with("連不上 Claude 的伺服器（API 500）：隔 1 分鐘接著做過一次，還是不行。伺服器好了之後按重試，會接著同一段對話做。\nClaude Code 回報出錯："),
        "{text}"
    );
    assert_eq!((c.starts().as_str(), f.again.len()), ("2", 1));
}

/// 再試也不會好的、沒見過的、關掉的、沒有對話可接的：AI 只起一次。
#[test]
fn everything_else_stops_at_once() {
    let status = |s: u32| {
        format!(
            r#"init; line result-api-500 | sed 's/"api_error_status":500/"api_error_status":{s}/'"#
        )
    };
    let unknown = "init; line result-connection-refused | sed s/connection_failed/something_new/";
    let raw = "Claude Code 回報出錯";
    let judge_off = r#"init; line result-api-500 | sed 's/"permission_denials":\[\]/"permission_denials":[{"tool_name":"Bash","auto_mode_unchecked":"no_check_in_session"}]/'"#;
    let rows: [(&str, String, &str); 9] = [
        ("judge-off", judge_off.into(), raw),
        ("logged-out", "init; line result-logged-out".into(), raw),
        ("s401", status(401), raw),
        ("s400", status(400), raw),
        ("s429", status(429), raw),
        ("unknown", unknown.into(), raw),
        (
            "no-talk",
            "init; line result-resume-missing".into(),
            "接不回原本的對話",
        ),
        ("off", BROKE_500.into(), raw),
        (
            "no-session",
            "line result-api-500".into(),
            "連不上 Claude 的伺服器（API 500），AI 還沒開始就斷了。伺服器好了之後按重試。\nClaude Code 回報出錯",
        ),
    ];
    for (name, act, want) in rows {
        let mut c = case(name, &[&act]);
        if name == "off" {
            c.order.outage_wait_ms = Some(0);
        }
        let f = c.run();
        assert!(reason(&f).starts_with(want), "{name}：{}", reason(&f));
        assert_eq!(c.starts(), "1", "{name}");
        assert!(f.again.is_empty(), "{name}：{f:?}");
    }
}

/// 斷線與結果表填壞先後發生：各處理一次，哪個先都做得完，AI 一共三次。
#[test]
fn an_outage_and_a_bad_form_each_get_one_try() {
    let bad = "init; line result-form-retries";
    let good = format!("echo a > a.txt; init; pass '{LIST_A}'");
    for (name, acts, order) in [
        ("then-bad", [BROKE_500, bad, &good], ["連不上", "讀不懂"]),
        ("bad-then", [bad, BROKE_500, &good], ["讀不懂", "連不上"]),
    ] {
        let c = case(name, &acts);
        let f = c.run();
        passed(&f);
        assert_eq!(c.starts(), "3", "{name}");
        assert_eq!(f.again.len(), 2, "{name}：{f:?}");
        for (got, want) in f.again.iter().zip(order) {
            assert!(got.contains(want), "{name}：{got}");
        }
    }
    // 兩種各用掉一次之後再出事就停，不會一直起 AI。
    for (name, last, want) in [
        ("used-up-bad", bad, "AI 交的結果讀不懂，請它重交過一次"),
        ("used-up-broke", BROKE_500, "連不上 Claude 的伺服器"),
    ] {
        let c = case(name, &[bad, BROKE_500, last]);
        let f = c.run();
        assert!(reason(&f).starts_with(want), "{name}：{}", reason(&f));
        assert_eq!(c.starts(), "3", "{name}");
    }
}

/// 等的時候：回報照常送、寫得出在等什麼；你這時說的話接回後送得到；接回後 AI 還沒開口，就已經不寫連不上。
#[test]
fn waiting_is_visible_and_what_you_say_is_delivered() {
    let uuid = chat_uuid(3);
    let second = format!(
        r#"init; while [ ! -e "$D/go" ]; do sleep 0.05; done; line assistant-tool-use
while [ ! -e "$D/go2" ]; do sleep 0.05; done; IFS= read -r said; printf '%s' "$said" > "$D/said"
printf '{{"type":"user","isReplay":true,"uuid":"{uuid}"}}\n'; echo a > a.txt; pass '{LIST_A}'"#
    );
    let first = "init; line assistant-text-handmade; line result-api-500";
    let mut c = case("say", &[first, &second]);
    c.order.outage_wait_ms = Some(1_500);
    write_order(&c.dir, &c.order).unwrap();
    let worker = start_worker(&c.dir);
    let limit = Duration::from_secs(10);
    let waiting = "連不上 Claude 的伺服器，1 分鐘後自己接著做";
    wait_until(limit, "回報寫在等", || c.doing() == waiting);
    let line = ChatLine {
        id: 3,
        text: "順便看 README".to_string(),
        at: 1,
    };
    write_say(&c.dir, &line).unwrap();
    wait_until(limit, "接回後換掉", || c.doing() == "接著做");
    // 第一次說過話的，接回後還是看得到新的動作。
    std::fs::write(c.top.join("go"), "").unwrap();
    let action = "Check whether a.txt already exists";
    wait_until(limit, "寫 AI 在做的動作", || c.doing() == action);
    std::fs::write(c.top.join("go2"), "").unwrap();
    let ran = worker.wait();
    assert_eq!(ran.code, Some(0), "{}", ran.stderr);
    passed(&read_finish(&c.dir).unwrap().unwrap());
    assert!(c.read("said").contains("順便看 README"));
    let heard = read_heard(&c.dir).unwrap().unwrap().heard;
    assert_eq!(heard.iter().map(|h| h.id).collect::<Vec<_>>(), vec![3]);
}

/// 斷線那一筆還有你的話沒讀到（不算數），AI 讀到之後又交了過：照它交的，不當成斷線再起一次。
#[test]
fn an_answer_after_the_error_wins() {
    let uuid = chat_uuid(3);
    let act = format!(
        r#"init; IFS= read -r said; line result-api-500
printf '{{"type":"user","isReplay":true,"uuid":"{uuid}"}}\n'; echo a > a.txt; pass '{LIST_A}'"#
    );
    let c = case("late", &[&act]);
    let line = ChatLine {
        id: 3,
        text: "再看一次".to_string(),
        at: 1,
    };
    write_say(&c.dir, &line).unwrap();
    let f = c.run();
    passed(&f);
    assert_eq!((c.starts().as_str(), &f.ai_error), ("1", &None));
}

/// 接回時 AI 起不來（斷線那次把自己刪了）：停下，原因說是接回時；更早那次交的文字還在。
#[test]
fn failing_to_start_again_says_so() {
    let bad =
        r#"init; line result-form-full-handmade | sed 's/"why": "那個功能拿掉了"/"why": ""/'"#;
    let c = case("gone", &[bad, &format!(r#"rm "$D/claude"; {BROKE_500}"#)]);
    let f = c.run();
    let text = reason(&f);
    assert!(text.starts_with("斷線後接回時 AI 起不來："), "{text}");
    assert_eq!(c.starts(), "2");
    assert!(f.form.unwrap().texts[0].body.contains("加匯出指令"));
    assert_eq!(f.criteria_check.unwrap().len(), 1);
}
