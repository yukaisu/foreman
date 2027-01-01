//! 工作裡的 AI 派小幫手：准不准派（`guard/helpers.rs`）、數得對不對（`worker/helpers.rs`）、還沒回來就交的結果不算
//! （`worker/run.rs` 的 `read_output`）、記進 `helpers.jsonl` 的長相。
//!
//! 邊界：工人程式、檔都是真的；Claude Code 是一支 sh 腳本，印的行照 2026-12-27 用 2.1.358 錄到的長相（只留讀得到的欄位）。
//! 保護不到：真的 Claude Code 照不照回答做、行名有沒有改：升版檢查第 16 項每次換版時驗，tests/claude_real.rs 的 `helper_` 四支在本機驗。
#![allow(clippy::unwrap_used, clippy::expect_used)]

#[allow(clippy::duplicate_mod)]
mod claude_fake;
mod worker_common;

use claude_fake::HELLO_SH;
use foreman::claude_versions::looks_like_key;
use foreman::cmd_table::read_under;
use foreman::guard::helpers::{AT_ONCE, KINDS, MODELS, Room, answer, mine};
use foreman::guard::{Ask, GuardSpec, Verdict, places, read_asks};
use foreman::worker::claude::{ClaudeCode, HELPER_ENV};
use foreman::worker::decoy;
use foreman::worker::helpers::{EndFrom, HELPERS_FILE, HelperLine, ToolBack, read_helpers};
use foreman::worker::launch::Launcher;
use foreman::worker::line::Line;
use foreman::worker::message::{
    AiKind, Finish, Order, Outcome, read_ai_said, read_beat, read_finish, write_order,
};
use foreman::worker::parts::HELPERS_TITLE;
use foreman::worker::run::prompt_text;
use foreman_core::snapshot::freeze;
use foreman_core::table::Body;
use serde_json::{Value, json};
use std::path::{Path, PathBuf};
use std::time::Duration;
use worker_common::{order, ready_script, run_worker, start_worker, temp_dir, wait_until};

const FIXTURES: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/fixtures/claude");

/// 派得成的那種參數。
fn good() -> Value {
    json!({"description": "找東西", "prompt": "x", "subagent_type": "Explore", "run_in_background": false})
}

fn with(name: &str, value: Value) -> Value {
    let mut v = good();
    v[name] = value;
    v
}

fn ask(tool: &str, input: Value, agent: Option<&str>) -> Ask {
    Ask {
        tool: tool.to_string(),
        input,
        agent: agent.map(str::to_string),
        cwd: PathBuf::from("/w"),
        tool_use_id: "t1".to_string(),
    }
}

/// 每一條擋法一列：拿掉那一條，那一列紅。
#[test]
fn each_rule_denies() {
    let free = Room {
        max: 4,
        used: 0,
        running: 0,
        seen: false,
        lost: false,
    };
    let main = |input: Value| ask("Agent", input, None);
    let rows: Vec<(Ask, Room, &str)> = vec![
        (
            ask("StructuredOutput", json!({}), Some("h")),
            free,
            "交結果由派你的 AI 做",
        ),
        (
            ask("SubagentHandback", json!({}), None),
            free,
            "你不是小幫手",
        ),
        (main(good()), Room { max: 0, ..free }, "這一格不准派小幫手"),
        (
            ask("Agent", good(), Some("h")),
            free,
            "小幫手不能再派小幫手",
        ),
        (main(json!("x")), free, "參數讀不懂"),
        (
            main(with("isolation", json!("worktree"))),
            free,
            "不能帶 isolation",
        ),
        (
            main(with("run_in_background", json!(true))),
            free,
            "run_in_background: false",
        ),
        (
            main(with("run_in_background", Value::Null)),
            free,
            "run_in_background: false",
        ),
        (
            main(with("subagent_type", json!("web-fetch"))),
            free,
            "general-purpose、Explore",
        ),
        (
            main(with("subagent_type", Value::Null)),
            free,
            "general-purpose、Explore",
        ),
        (
            main(with("model", json!("claude-opus-4"))),
            free,
            "haiku、sonnet、opus",
        ),
        (
            Ask {
                tool_use_id: String::new(),
                ..main(good())
            },
            free,
            "沒有自己的編號",
        ),
        (main(good()), Room { seen: true, ..free }, "沒有自己的編號"),
        (main(good()), Room { lost: true, ..free }, "紀錄讀不懂"),
        (
            main(good()),
            Room {
                used: 2,
                running: 2,
                ..free
            },
            "同時最多 2 個",
        ),
        (main(good()), Room { used: 4, ..free }, "最多派 4 個小幫手"),
    ];
    for (a, room, words) in rows {
        assert!(mine(&a), "{a:?}");
        match answer(&a, &room) {
            Verdict::Deny { rule, why, .. } => {
                assert_eq!(rule, "helpers");
                assert!(why.contains(words), "要有「{words}」：{why}");
            }
            Verdict::Pass => panic!("該擋：{a:?}（{room:?}）"),
        }
    }
    // 准的：派工（寫不寫模型都行、最後一個名額）、小幫手交回報。
    let last = Room {
        max: 4,
        used: 3,
        running: 1,
        ..free
    };
    for a in [main(good()), main(with("model", json!("haiku")))] {
        assert_eq!(answer(&a, &last), Verdict::Pass);
    }
    let back = ask("SubagentHandback", json!({"message": "x"}), Some("h"));
    assert_eq!(answer(&back, &free), Verdict::Pass);
    // 主 AI 交結果表、小幫手自己下指令都不歸這裡，走原本的規則。
    assert!(!mine(&ask("StructuredOutput", json!({}), None)));
    assert!(!mine(&ask("Bash", json!({"command": "ls"}), Some("h"))));
}

/// 工人數的上限跟 Claude Code 自己的上限是同一個數。
#[test]
fn both_limits_are_the_same_number() {
    let set = |name: &str| HELPER_ENV.iter().find(|(n, _)| *n == name).unwrap().1;
    assert_eq!(
        set("CLAUDE_CODE_MAX_CONCURRENT_SUBAGENTS"),
        AT_ONCE.to_string()
    );
}

/// 准派的格子，題目才多〈可以派小幫手〉；裡面教的參數照著填派得出去，種類與模型一個都沒少寫。
#[test]
fn the_prompt_teaches_what_is_allowed() {
    let mut o = order("請做事", vec![]);
    assert!(!prompt_text(&o).contains(HELPERS_TITLE), "沒准派也寫了");
    o.helpers = 3;
    let text = prompt_text(&o);
    let part = &text[text.find(HELPERS_TITLE).unwrap()..];
    let most = format!("派 3 個小幫手，同時最多 {AT_ONCE} 個");
    for w in [
        most.as_str(),
        "run_in_background: false",
        "背景那段不是給你的，只做下面這件",
        "目標",
        "驗收條件",
        "回報格式",
        "小幫手不能再派小幫手",
        "要列進 files",
        "自己核對過再用",
    ] {
        assert!(part.contains(w), "少了「{w}」：{part}");
    }
    for kind in KINDS {
        assert!(part.contains(kind), "沒寫種類 {kind}：{part}");
    }
    for model in ["haiku", "sonnet"] {
        assert!(MODELS.contains(&model) && part.contains(model), "{model}");
    }
}

/// 正式的步驟表准派的就是這六格，各 4 個；其他格與其他表都不准。
#[test]
fn six_steps_may_send_helpers() {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tables");
    let mut found = Vec::new();
    for entry in std::fs::read_dir(&dir).unwrap() {
        let path = entry.unwrap().path();
        if path.extension().is_none_or(|e| e != "toml") {
            continue;
        }
        let text = std::fs::read_to_string(&path).unwrap();
        let (_, frozen) = freeze(&text, &|rel| read_under(&dir, rel)).unwrap();
        for step in frozen.table.steps {
            if let Body::Ai { helpers, .. } = step.body
                && helpers > 0
            {
                let table = path.file_stem().unwrap().to_str().unwrap();
                found.push(format!("{table}/{} {helpers}", step.id));
            }
        }
    }
    found.sort();
    assert_eq!(
        found,
        [
            "code-change/code-review 4",
            "code-change/implement 4",
            "code-change/plan 4",
            "code-change/plan-review 4",
            "report/do 4",
            "topic/talk 4",
        ]
    );
}

fn started(id: &str) -> String {
    json!({"type":"system","subtype":"task_started","task_type":"local_agent","tool_use_id":id})
        .to_string()
}

fn ended(id: &str) -> String {
    ended_as(id, "")
}

/// 結束行；`handback` 是主 AI 拿不拿得到回報，空的是沒寫。
fn ended_as(id: &str, handback: &str) -> String {
    let mut v = json!({"type":"system","subtype":"task_notification","status":"completed","tool_use_id":id,
        "usage":{"tool_uses":3,"duration_ms":4200}});
    if !handback.is_empty() {
        v["handback"] = json!(handback);
    }
    v.to_string()
}

/// 主 AI 收到那次派工的結果；`status` 空的是出錯。
fn back(id: &str, status: &str) -> String {
    let mut v = json!({"type":"user","parent_tool_use_id":null,"message":{"role":"user","content":[
        {"type":"tool_result","tool_use_id":id,"is_error":status.is_empty()}]}});
    if !status.is_empty() {
        v["tool_use_result"] = json!({"status": status});
    }
    v.to_string()
}

/// 各種行怎麼判。小幫手的行（`parent_tool_use_id` 有值）一律不當成主 AI 的。
#[test]
fn lines_are_classified() {
    let got = |v: &str| ClaudeCode.classify(v);
    assert_eq!(got(&started("A")), Line::HelperStarted("A".into()));
    // AI 自己丟到背景的指令也印開始行，種類不同。
    assert_eq!(
        got(&started("A").replace("local_agent", "local_bash")),
        Line::Output
    );
    // 沒寫有沒有交回報、或寫了不認得的字：不知道，不猜。
    for (handback, reported) in [
        ("", None),
        ("send", Some(true)),
        ("withheld", Some(false)),
        ("later", None),
    ] {
        assert_eq!(
            got(&ended_as("A", handback)),
            Line::HelperEnded {
                id: "A".into(),
                status: Some("completed".into()),
                tools: Some(3),
                ms: Some(4200),
                reported,
            },
            "{handback}"
        );
    }
    let done = |is_error: bool, status: Option<&str>| {
        Line::ToolDone(vec![ToolBack {
            id: "A".into(),
            is_error,
            status: status.map(str::to_string),
            content: serde_json::Value::Null,
        }])
    };
    assert_eq!(got(&back("A", "completed")), done(false, Some("completed")));
    assert_eq!(got(&back("A", "")), done(true, None));
    // 一般工具的結果：`tool_use_result` 是一段字也讀得過。
    let plain = r#"{"type":"user","message":{"content":[{"type":"tool_result","tool_use_id":"A"}]},"tool_use_result":"ok"}"#;
    assert_eq!(got(plain), done(false, None));
    for line in [
        r#"{"type":"user","parent_tool_use_id":"A","message":{"content":[{"type":"tool_result","tool_use_id":"B"}]}}"#,
        r#"{"type":"assistant","parent_tool_use_id":"A","message":{"content":[{"type":"text","text":"小幫手說的"}]}}"#,
        r#"{"type":"assistant","parent_tool_use_id":"A","message":{"content":[{"type":"tool_use","input":{"description":"小幫手做的"}}]}}"#,
    ] {
        assert_eq!(got(line), Line::Output, "{line}");
    }
    // 小幫手的回報以「原樣回報一行」送進主 AI：帶的 uuid 不是我們給的，工人的 `note_heard` 不認。
    let handed = r#"{"type":"user","isReplay":true,"uuid":"790e5387-1bf0-4ad2-9c73-5520ce1a73e1","message":{"content":"x"}}"#;
    assert_eq!(
        got(handed),
        Line::Heard("790e5387-1bf0-4ad2-9c73-5520ce1a73e1".into())
    );
}

struct Case {
    top: PathBuf,
    dir: PathBuf,
    order: Order,
}

/// 假 Claude Code 第 n 次被起來就演 `acts` 的第 n 段。每次詢問收到的回答接在 `answers`。
/// 可以用：`init`（開場那行）、`line <樣本>`、`pass`（交「過」）；演完等輸入關了才結束，要先結束就寫 `exit 0`。
fn case(name: &str, helpers: u32, acts: &[String]) -> Case {
    let top = temp_dir(&format!("helpers-{name}"));
    let dir = top.join("runs").join("j7-r2");
    let work = top.join("work");
    std::fs::create_dir_all(&work).unwrap();
    std::fs::create_dir_all(&dir).unwrap();
    let program = top.join("claude");
    let last = acts.len();
    let acts: String = (1..)
        .zip(acts)
        .map(|(i, a)| match i == last {
            true => format!("*) {a};;\n"),
            false => format!("{i}) {a};;\n"),
        })
        .collect();
    let script = format!(
        r#"F='{FIXTURES}'; D='{top}'
[ "$1" = auth ] && {{ cat "$F/auth-status.json"; exit 0; }}
N=$(( $(cat "$D/n" 2>/dev/null || echo 0) + 1 )); echo $N > "$D/n"
while [ $# -gt 0 ]; do case "$1" in --session-id|--resume) ID="$2";; esac; shift; done
IFS= read -r line
{HELLO_SH}
init() {{ sed "s/8e60fbca-86ac-430e-8f3e-a0ee721af3c3/$ID/" "$F/init.jsonl"; }}
line() {{ cat "$F/$1.jsonl"; }}
say() {{ printf '%s\n' "$1"; }}
ask() {{ printf '%s\n' "$1"; IFS= read -r a; printf '%s\n' "$a" >> "$D/answers"; }}
pass() {{ cat "$F/result-passed-handmade.jsonl"; }}
case $N in
{acts}esac
cat > /dev/null
"#,
        top = top.display()
    );
    ready_script(&program, &script);
    let mut o = order("請做事", vec![program.to_str().unwrap().to_string()]);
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
    o.outage_wait_ms = Some(50);
    o.helpers = helpers;
    Case { top, dir, order: o }
}

struct Ran {
    finish: Finish,
    stderr: String,
    /// 每次詢問的回答：准是空的，不准是那一句。
    answers: Vec<String>,
    lines: Vec<HelperLine>,
    starts: String,
}

impl Case {
    fn run(&self) -> Ran {
        write_order(&self.dir, &self.order).unwrap();
        let ran = run_worker(&self.dir);
        assert_eq!(ran.code, Some(0), "{}", ran.stderr);
        let read = |name: &str| std::fs::read_to_string(self.top.join(name)).unwrap_or_default();
        let why = "/response/response/hookSpecificOutput/permissionDecisionReason";
        Ran {
            finish: read_finish(&self.dir).unwrap().unwrap(),
            stderr: ran.stderr,
            answers: (read("answers").lines())
                .map(|l| {
                    let v: Value = serde_json::from_str(l).unwrap();
                    (v.pointer(why).and_then(Value::as_str))
                        .unwrap_or("")
                        .to_string()
                })
                .collect(),
            lines: read_helpers(&self.dir).unwrap(),
            starts: read("n").trim().to_string(),
        }
    }
}

impl Ran {
    fn passed(&self) {
        let outcome = &self.finish.outcome;
        assert!(matches!(outcome, Outcome::Passed { .. }), "{outcome:?}");
    }

    fn reason(&self) -> &str {
        match &self.finish.outcome {
            Outcome::Broken { reason } => reason,
            other => panic!("應該是沒做完：{other:?}"),
        }
    }

    /// 准了幾次、不准幾次。
    fn allowed(&self) -> (usize, usize) {
        let yes = self.answers.iter().filter(|a| a.is_empty()).count();
        (yes, self.answers.len() - yes)
    }

    /// 摘要行寫派了幾個；沒寫是 0。
    fn count(&self) -> usize {
        self.stderr
            .split("派了小幫手 ")
            .nth(1)
            .map_or(0, |t| t.split(' ').next().unwrap().parse().unwrap())
    }

    /// 每一筆：第幾個、結束是從哪裡看到的（開始是空的）。
    fn log(&self) -> Vec<(usize, Option<EndFrom>)> {
        let from = |l: &HelperLine| l.end.as_ref().map(|e| e.from);
        self.lines.iter().map(|l| (l.nth, from(l))).collect()
    }
}

fn request(id: &str, tool: &str, input: &Value, agent: Option<&str>) -> String {
    let mut v = json!({"type":"control_request","request_id":format!("r-{id}"),"request":{
        "subtype":"hook_callback","callback_id":"foreman-guard","tool_use_id":id,"input":{
            "hook_event_name":"PreToolUse","tool_name":tool,"tool_input":input,"cwd":"/tmp",
            "permission_mode":"auto"}}});
    if let Some(a) = agent {
        v["request"]["input"]["agent_id"] = json!(a);
    }
    format!("ask '{v}'")
}

/// 主 AI 派一個小幫手。
fn send(id: &str) -> String {
    request(
        id,
        "Agent",
        &with("description", json!(format!("找 {id}"))),
        None,
    )
}

fn say(line: &str) -> String {
    format!("say '{line}'")
}

/// 派一個、開始、結束、主 AI 收到結果。
fn whole(id: &str) -> String {
    let rest = [started(id), ended(id), back(id, "completed")];
    format!("{}; {}", send(id), rest.map(|l| say(&l)).join("; "))
}

fn acts(parts: &[&str]) -> String {
    format!("init; {}", parts.join("; "))
}

fn go(name: &str, act: &[&str]) -> Ran {
    case(name, 4, &[acts(act)]).run()
}

/// 派一個、等它回來、交結果：算數；紀錄一筆開始一筆結束；摘要寫 1 個。沒准派的格子派不出去，主 AI 照樣交得出結果。
#[test]
fn one_helper_comes_back_and_the_result_counts() {
    let handback = request(
        "H",
        "SubagentHandback",
        &json!({"message": "x"}),
        Some("h1"),
    );
    let form = request("S", "StructuredOutput", &json!({}), None);
    let quiet = whole("A").replace(&ended("A"), &ended_as("A", "withheld"));
    let act = [quiet, handback, form, "pass".to_string()];
    let act = acts(&act.each_ref().map(String::as_str));
    let ran = case("one", 4, std::slice::from_ref(&act)).run();
    ran.passed();
    assert_eq!(ran.allowed(), (3, 0), "{:?}", ran.answers);
    assert_eq!(ran.count(), 1);
    assert_eq!(ran.log(), [(1, None), (1, Some(EndFrom::Line))]);
    let l = &ran.lines[1];
    assert_eq!((l.id.as_str(), l.kind.as_str()), ("A", "Explore"));
    assert_eq!(l.what, "找 A");
    let end = l.end.as_ref().unwrap();
    assert_eq!((end.tools, end.ms), (Some(3), Some(4200)));
    assert_eq!(end.status.as_deref(), Some("completed"));
    assert_eq!(end.reported, Some(false), "沒交回報要記下來");

    let ran = case("none", 0, &[act]).run();
    ran.passed();
    assert!(ran.answers[0].contains("這一格不准派小幫手"));
    assert_eq!(ran.allowed(), (2, 1), "{:?}", ran.answers);
    assert!(!ran.stderr.contains("小幫手"), "{}", ran.stderr);
    assert_eq!(ran.lines, []);
}

/// 同一則訊息連派三個：只過兩個。前後共派五個：只過四個。
#[test]
fn limits_hold_within_one_message_and_over_the_run() {
    let ends = |ids: &[&str]| -> String {
        let all = ids.iter().flat_map(|i| [started(i), ended(i)]);
        all.map(|l| say(&l)).collect::<Vec<_>>().join("; ")
    };
    let three = [send("A"), send("B"), send("C")].join("; ");
    let ran = go("three", &[&three, &ends(&["A", "B"]), "pass"]);
    ran.passed();
    assert_eq!(ran.allowed(), (2, 1));
    assert!(
        ran.answers[2].contains("同時最多 2 個"),
        "{:?}",
        ran.answers
    );

    let five: Vec<String> = ["A", "B", "C", "D"].map(whole).into();
    let five = five.join("; ");
    // 同一個編號問兩次：第二次不准，不會留下一個永遠等不到的。
    let ran = go("twice", &[&send("A"), &whole("A"), "pass"]);
    ran.passed();
    assert_eq!((ran.allowed(), ran.count()), ((1, 1), 1));

    let ran = go("five", &[&five, &send("E"), "pass"]);
    ran.passed();
    assert_eq!(ran.allowed(), (4, 1));
    assert!(ran.answers[4].contains("最多派 4 個"), "{:?}", ran.answers);
    assert_eq!(ran.count(), 4);
}

/// 少印一種行照樣數得對、照樣收得到結果；沒真的開始的不算用掉。
#[test]
fn counting_survives_a_missing_line() {
    let done = say(&back("A", "completed"));
    // 結束行沒來：靠主 AI 收到的結果。
    let ran = go("no-end", &[&send("A"), &say(&started("A")), &done, "pass"]);
    ran.passed();
    assert_eq!(ran.count(), 1);
    assert_eq!(ran.log(), [(1, None), (1, Some(EndFrom::Reply))]);
    // 開始行沒來。
    let ran = go("no-start", &[&send("A"), &done, "pass"]);
    ran.passed();
    assert_eq!((ran.count(), ran.lines.len()), (1, 1));
    // 開始行沒來、只有結束行：也算用掉。
    let ran = go("only-end", &[&send("A"), &say(&ended("A")), "pass"]);
    ran.passed();
    assert_eq!(ran.count(), 1);
    // 結束行比結果晚到：多補一筆，不多算。
    let late = say(&ended("A"));
    let ran = go(
        "end-late",
        &[&send("A"), &say(&started("A")), &done, &late, "pass"],
    );
    ran.passed();
    assert_eq!(ran.count(), 1);
    let want = [
        (1, None),
        (1, Some(EndFrom::Reply)),
        (1, Some(EndFrom::Line)),
    ];
    assert_eq!(ran.log(), want);
    // 放行後沒開始就出錯（同時太多、模型判斷擋掉）：不算用掉，名額還在。
    let error = say(&back("A", ""));
    let more: Vec<String> = ["B", "C", "D", "E"].map(whole).into();
    let ran = go(
        "not-started",
        &[&send("A"), &error, &more.join("; "), "pass"],
    );
    ran.passed();
    assert_eq!((ran.count(), ran.allowed()), (4, (5, 0)));
    assert_eq!(ran.lines.iter().map(|l| l.nth).max(), Some(4));
    // 小幫手自己跑的指令也印結束行：編號對不到派工的，不理它。
    let other = say(&ended("somebody-else"));
    let ran = go("other", &[&other, &whole("A"), "pass"]);
    ran.passed();
    assert_eq!((ran.count(), ran.lines.len()), (1, 2));
}

/// 小幫手還沒回來就交的不算：它回來後再交的那份才算；之後沒再交就結束，判沒做完、寫為什麼。
#[test]
fn a_result_before_the_helper_is_back_does_not_count() {
    let bg = say(&back("A", "async_launched"));
    let (send, start, end) = (send("A"), say(&started("A")), say(&ended("A")));
    let early = r#"sed 's/"outcome": *"passed"/"outcome":"failed","reason":"早交的"/' "$F/result-passed-handmade.jsonl""#;
    let ran = go("early", &[&send, &start, &bg, early, &end, "pass"]);
    ran.passed();
    let ran = go("never", &[&send, &start, &bg, "pass", "exit 0"]);
    assert_eq!(ran.reason(), "交結果時派出去的小幫手還沒回來，之後沒再交");
}

/// 小幫手在跑時 Claude Code 報連不上：照算，接回同一段對話做完；上一輪沒回來的不卡住下一輪，用掉的接著算。
#[test]
fn an_outage_while_a_helper_runs_is_picked_up() {
    let first = acts(&[&send("A"), &say(&started("A")), "line result-api-500"]);
    let rest: Vec<String> = ["B", "C", "D"].map(whole).into();
    let second = acts(&[&rest.join("; "), &send("E"), "pass"]);
    let mut c = case(
        "outage",
        4,
        &[first, format!("date +%s%3N > \"$D/again\"; {second}")],
    );
    c.order.outage_wait_ms = Some(3_000);
    let ran = c.run();
    ran.passed();
    assert_eq!(ran.starts, "2");
    assert_eq!((ran.count(), ran.allowed()), (4, (4, 1)));
    assert_eq!(ran.log()[..2], [(1, None), (1, Some(EndFrom::Round))]);
    // 結束的時間是 AI 斷線那時，不是等完、接回那時。
    let again = std::fs::read_to_string(c.top.join("again")).unwrap();
    let again: i64 = again.trim().parse().unwrap();
    let gap = again - ran.lines[1].at;
    assert!(gap >= 3_000, "多算了等待的時間：只差 {gap} 毫秒");
}

/// 請 AI 重交那一輪是同一次執行：上一輪用掉的接著算，不會多出名額。
#[test]
fn the_fix_round_keeps_counting() {
    let first = acts(&[&whole("A"), "line result-no-form-handmade"]);
    let second = acts(&[&whole("B"), "pass"]);
    let ran = case("fix", 4, &[first, second]).run();
    ran.passed();
    assert_eq!((ran.starts.as_str(), ran.count()), ("2", 2));
}

/// 同一次執行的工人重起：從紀錄接著數，不會多出名額；紀錄壞了就不准再派。
#[test]
fn a_restarted_worker_keeps_counting() {
    let line = |nth: usize| {
        json!({"at":1,"id":format!("old-{nth}"),"nth":nth,"kind":"Explore","what":"x"}).to_string()
    };
    let act = acts(&[&whole("A"), &send("B"), "pass"]);
    let c = case("restart", 4, std::slice::from_ref(&act));
    let old = format!("{}\n{}\n{}\n", line(1), line(2), line(3));
    std::fs::write(c.dir.join(HELPERS_FILE), old).unwrap();
    let ran = c.run();
    ran.passed();
    assert_eq!((ran.count(), ran.allowed()), (4, (1, 1)));
    assert_eq!(ran.lines.last().unwrap().nth, 4);

    let c = case("restart-bad", 4, &[act]);
    std::fs::write(c.dir.join(HELPERS_FILE), "壞了\n").unwrap();
    write_order(&c.dir, &c.order).unwrap();
    let ran = run_worker(&c.dir);
    assert!(ran.stderr.contains("不再派小幫手"), "{}", ran.stderr);
    assert!(!ran.stderr.contains("派了小幫手"), "{}", ran.stderr);
    let answers = std::fs::read_to_string(c.top.join("answers")).unwrap();
    assert!(!answers.contains(r#""response":{}"#), "{answers}");
}

/// 有小幫手在跑時「在做什麼」寫等小幫手（AI 說過話也一樣）；回來後 AI 的下一個動作就蓋掉。小幫手說的話不進「AI 說的話」。
#[test]
fn the_beat_says_waiting_for_the_helper() {
    let talk = |parent: Value, block: Value| {
        let v =
            json!({"type":"assistant","parent_tool_use_id":parent,"message":{"content":[block]}});
        say(&v.to_string())
    };
    let text = |t: &str| json!({"type":"text","text":t});
    let tool = |d: &str| json!({"type":"tool_use","input":{"description":d}});
    let hold = |name: &str| format!(r#"while [ ! -e "$D/{name}" ]; do sleep 0.02; done"#);
    let act = acts(&[
        &talk(Value::Null, text("我先找人看")),
        &request(
            "A",
            "Agent",
            &with("description", json!("找 A\n第二行")),
            None,
        ),
        &say(&started("A")),
        &talk(json!("A"), text("小幫手說的")),
        &talk(json!("A"), tool("小幫手做的")),
        &hold("go-1"),
        &say(&ended("A")),
        &say(&back("A", "completed")),
        &talk(Value::Null, tool("改檔")),
        &hold("go-2"),
        "pass",
    ]);
    let c = case("beat", 4, &[act]);
    write_order(&c.dir, &c.order).unwrap();
    let worker = start_worker(&c.dir);
    let doing = || {
        let beat = read_beat(&c.dir).ok().flatten();
        beat.and_then(|b| b.doing).unwrap_or_default()
    };
    let limit = Duration::from_secs(20);
    wait_until(limit, "寫等小幫手", || doing() == "等小幫手：找 A");
    std::fs::write(c.top.join("go-1"), "").unwrap();
    wait_until(limit, "回來後換掉", || doing() == "改檔");
    std::fs::write(c.top.join("go-2"), "").unwrap();
    let ran = worker.wait();
    assert_eq!(ran.code, Some(0), "{}", ran.stderr);
    let said: Vec<String> = (read_ai_said(&c.dir).unwrap().into_iter())
        .map(|s| s.text)
        .collect();
    assert_eq!(said, ["我先找人看"]);
}

/// 小幫手下被禁的指令：照同一套規則擋、紀錄寫得出是小幫手；它的一般指令照過。
/// Claude Code 自己擋下它、只在結果行寫時，補記的那行也帶得出是哪個小幫手。
#[test]
fn a_helper_is_held_to_the_same_rules_and_named_in_the_log() {
    let bash = |id: &str, cmd: &str| request(id, "Bash", &json!({"command": cmd}), Some("h1"));
    let denied = r#"sed 's/"permission_denials": *\[\]/"permission_denials":[{"tool_name":"Bash","tool_use_id":"X3","tool_input":{"command":"ls c"}}]/' "$F/result-passed-handmade.jsonl""#;
    let ran = case(
        "same-rules",
        4,
        &[acts(&[
            &send("A"),
            &say(&started("A")),
            &bash("X1", "git push origin main"),
            &bash("X2", "ls b"),
            &bash("X3", "ls c"),
            &say(&ended("A")),
            denied,
        ])],
    );
    let dir = ran.dir.clone();
    let ran = ran.run();
    ran.passed();
    assert!(
        ran.answers[1].starts_with("控制程式不准：") && ran.answers[1].contains("git-remote-write"),
        "{:?}",
        ran.answers
    );
    assert_eq!(ran.allowed(), (3, 1));
    let asks = read_asks(&dir).unwrap();
    let got: Vec<(&str, &str, Option<&str>)> = (asks.iter())
        .map(|a| {
            (
                a.tool_use_id.as_str(),
                a.verdict.as_str(),
                a.agent.as_deref(),
            )
        })
        .collect();
    assert_eq!(
        got,
        [
            ("A", "pass", None),
            ("X1", "deny", Some("h1")),
            ("X2", "pass", Some("h1")),
            ("X3", "pass", Some("h1")),
            ("X3", "deny", Some("h1")),
        ]
    );
}

/// 小幫手撞到用量上限（那行帶 `parent_tool_use_id`）：照樣當成這個帳號撞額度。
#[test]
fn a_helper_hitting_the_quota_stops_the_account() {
    let hit = json!({"type":"assistant","parent_tool_use_id":"A","error":"rate_limit",
        "message":{"content":[{"type":"text","text":"limit"}]}});
    let mut c = case(
        "quota",
        4,
        &[acts(&[
            &send("A"),
            &say(&started("A")),
            &say(&hit.to_string()),
        ])],
    );
    c.order.quota_pause = true;
    let ran = c.run();
    assert_eq!(ran.finish.outcome, Outcome::QuotaHit);
}
