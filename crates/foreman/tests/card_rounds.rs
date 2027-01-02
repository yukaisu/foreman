//! 說明卡不合格時工人請 AI 改（`worker/polish.rs`）：改得好、改不好、問不成都照樣算過，做完的成果不變；
//! 派工單給的時限與上一張卡、存進資料檔、走過關卡後舊字不留。
//!
//! 邊界：上半是真的工人程式配假 AI（`fake: turns` 演幾輪；撞額度用一支學 Claude Code 的 sh）；下半是真的巡查與資料檔，AI 是測試的函式。
//! 保護不到：真的 Claude Code 寫不寫得出合格的說明、改不改得好（tests/claude_real.rs 的 `a_real_card`）。
#![allow(clippy::unwrap_used, clippy::expect_used)]

#[allow(clippy::duplicate_mod)]
mod claude_fake;
mod flow_common;
mod store_common;
mod worker_common;

use claude_fake::HELLO_SH;
use flow_common::{Answer, brief, flow};
use foreman::claude_versions::looks_like_key;
use foreman::guard::prints::{Spot, Watch};
use foreman::guard::{ASKS_FILE, GuardSpec, places};
use foreman::worker::decoy;
use foreman::worker::helpers::HELPERS_FILE;
use foreman::worker::message::{
    AI_SAID_FILE, AiKind, ChatLine, Finish, FormSaid, Order, OrderCard, OrderCriteria, Outcome,
    SaidCheck, read_beat, read_finish, read_heard, write_order, write_say,
};
use foreman::worker::parts::card_example;
use foreman::worker::run::now_ms;
use foreman_core::card::{Card, shown};
use foreman_core::said::CARD;
use foreman_core::table::Value;
use serde_json::json;
use std::cell::RefCell;
use std::path::PathBuf;
use std::rc::Rc;
use worker_common::{fake_ai, order, ready_script, run_worker, sh, temp_dir};

const HOUR: i64 = 3_600_000;

fn text(s: &str) -> Option<String> {
    Some(s.to_string())
}

/// 起因 96 字，其他都合格。
fn too_long() -> serde_json::Value {
    let mut card = json!(card_example(true));
    card["origin"] = "長".repeat(96).into();
    card
}

fn form(card: &serde_json::Value) -> String {
    format!("fake: form {}", json!({"summary": {"card": card}}))
}

struct Case {
    top: PathBuf,
    dir: PathBuf,
    order: Order,
}

/// 第 n 次起 AI 演 `turns` 的第 n 段，多起的演最後一段。
fn case(name: &str, turns: &[String]) -> Case {
    let top = temp_dir(&format!("card-{name}"));
    let dir = top.join("runs").join("j7-r2");
    std::fs::create_dir_all(dir.join("say")).unwrap();
    let file = top.join("turns");
    std::fs::write(&file, turns.join("\n---\n")).unwrap();
    let mut ai = fake_ai();
    ai.extend(["--turns".to_string(), file.display().to_string()]);
    let mut order = order("寫計畫", ai);
    order.ai.guard = Some(GuardSpec {
        places: places::defaults(),
        read_only: false,
        hello_limit_ms: Some(5_000),
        fault: None,
    });
    order.card = Some(OrderCard {
        asks: true,
        before: None,
    });
    order.deadline = Some(now_ms() + HOUR);
    order.card_wait_ms = Some(20_000);
    Case { top, dir, order }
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

    /// 起了幾次 AI。
    fn starts(&self) -> u32 {
        self.read("turns.n").trim().parse().unwrap_or(0)
    }

    fn lines(&self, name: &str) -> usize {
        std::fs::read_to_string(self.dir.join(name)).map_or(0, |t| t.lines().count())
    }
}

fn card(f: &Finish) -> Card {
    assert!(matches!(f.outcome, Outcome::Passed { .. }), "{f:?}");
    let form: &FormSaid = f.form.as_ref().expect("沒有交的內容");
    form.summary.card.clone().expect("沒有說明卡")
}

#[test]
fn a_bad_card_is_fixed_in_one_round_and_a_good_one_is_not_asked() {
    let c = case("good", &[form(&json!(card_example(true)))]);
    let f = c.run();
    assert_eq!((c.starts(), card(&f)), (1, card_example(true)));

    let c = case(
        "fixed",
        &[form(&too_long()), form(&json!({"origin": "找不到書。"}))],
    );
    let f = c.run();
    let want = Card {
        origin: text("找不到書。"),
        ..card_example(true)
    };
    assert_eq!((c.starts(), card(&f)), (2, want));
    assert_eq!(f.again, [""; 0], "改好的不多寫一句");
}

#[test]
fn a_card_still_bad_after_two_rounds_passes_as_incomplete() {
    let c = case("twice", &[form(&too_long())]);
    let f = c.run();
    let got = card(&f);
    assert_eq!(c.starts(), 3, "第一次加兩次退回");
    assert!(got.incomplete && got.origin.is_none(), "{got:?}");
    assert_eq!(got.progress, card_example(true).progress, "合格的留著");
    assert!(
        f.again[0].contains("說明卡退回 2 次還不合格") && f.again[0].contains("96 字，上限 80"),
        "{:?}",
        f.again
    );
}

/// 整張形狀不對當沒交：不讓整份變成讀不懂。退回時還是沒交就不問第二次。
#[test]
fn a_misshapen_card_never_spoils_the_step() {
    for (i, bad) in [json!("一句話"), json!({"title": "x"}), json!({})]
        .iter()
        .enumerate()
    {
        let c = case(&format!("shape-{i}"), &[form(bad)]);
        let f = c.run();
        assert_eq!(c.starts(), 2, "{bad}");
        assert!(card(&f).incomplete, "{bad}");
        assert!(f.again[0].contains("AI 沒交說明卡"), "{:?}", f.again);
    }
}

#[test]
fn what_did_not_change_comes_from_the_last_card() {
    let mut new = json!(card_example(true));
    for key in ["name", "change", "origin"] {
        new[key] = serde_json::Value::Null;
    }
    let mut c = case("carried", &[form(&new)]);
    c.order.card = Some(OrderCard {
        asks: true,
        before: Some(card_example(true)),
    });
    let f = c.run();
    assert_eq!((c.starts(), card(&f)), (1, card_example(true)));
}

/// 沒有對話編號、離時限不到 4 分鐘都不問，照樣算過。
#[test]
fn it_does_not_ask_when_it_cannot_or_there_is_no_time() {
    let mut c = case("late", &[form(&too_long())]);
    c.order.deadline = Some(now_ms() + 200_000);
    let f = c.run();
    assert_eq!(c.starts(), 1);
    assert!(card(&f).incomplete);
    assert!(f.again[0].contains("離這一格的時限太近"), "{:?}", f.again);
    let mut c = case("no-talk", &[]);
    let line = json!({"type": "result", "outcome": Outcome::Passed { children: None },
        "form": {"summary": {"card": too_long()}}});
    let ran = c.top.join("ran");
    c.order.ai.guard = None;
    c.order.ai.argv = sh(&format!(
        "echo x >> '{}'; read -r l; printf '%s\\n' '{line}'; cat > /dev/null",
        ran.display()
    ));
    let f = c.run();
    assert_eq!(c.read("ran").lines().count(), 1);
    assert!(card(&f).incomplete);
    assert!(f.again[0].contains("沒報對話編號"), "{:?}", f.again);
}

/// 沒有時限（有人看的 AI 格子沒寫，改由另一個 AI 每 90 分鐘看一次）不是來不及：照樣請它改，改好就合格。
#[test]
fn it_asks_when_the_step_has_no_time_limit() {
    let mut c = case(
        "no-limit",
        &[form(&too_long()), form(&json!({"origin": "找不到書。"}))],
    );
    c.order.deadline = None;
    let f = c.run();
    let want = Card {
        origin: text("找不到書。"),
        ..card_example(true)
    };
    assert_eq!((c.starts(), card(&f)), (2, want));
    assert_eq!(f.again, [""; 0], "改好的不多寫一句");
}

/// 少交別的那一輪先補，說明卡再另外退回；兩邊各用各的次數。
#[test]
fn it_comes_after_the_round_for_missing_pieces() {
    let first = form(&too_long());
    let second = r##"fake: form {"texts":[{"kind":"plan","body":"# 計畫"}]}"##.to_string();
    let mut c = case(
        "with-gives",
        &[first, second, form(&json!({"origin": "找不到書。"}))],
    );
    c.order.gives = vec!["plan".to_string()];
    let f = c.run();
    assert_eq!(c.starts(), 3);
    assert_eq!(card(&f).origin, text("找不到書。"));
    assert_eq!(f.form.unwrap().texts[0].body, "# 計畫");
}

/// 拿掉會變的（說明卡、多記的一句、額度、時間）之後的結果檔。
fn rest(mut f: Finish) -> Finish {
    if let Some(form) = &mut f.form {
        form.summary.card = None;
    }
    f.again.clear();
    (f.quota, f.result_line_at, f.conversation_id) = (None, None, None);
    f
}

/// 一種格子：名字、這一格要的、第一輪交的。
type Kind = (&'static str, fn(&mut Order), String);

/// 交完成條件的格子、逐條判的格子。
fn kinds() -> [Kind; 2] {
    let check = json!([SaidCheck {
        quote: "a.txt 在".to_string(),
        verdict: foreman_core::criteria::Verdict::Met,
        evidence: "看過了".to_string(),
        only_checks: None,
    }]);
    [
        (
            "gives",
            |o| o.gives_criteria = true,
            r#"fake: criteria ["a.txt 在"]"#.to_string(),
        ),
        (
            "checks",
            |o| {
                o.checks_criteria = true;
                o.criteria = Some(OrderCriteria {
                    version: 1,
                    items: vec!["a.txt 在".to_string()],
                });
            },
            format!("fake: check {check}"),
        ),
    ]
}

/// 退回的那幾分鐘出什麼事，做完的成果都跟沒退回時一樣，也不多問一次、不多記一行。
#[test]
fn whatever_happens_while_fixing_the_finished_work_stays() {
    let files = r#"fake: files {"did":"寫好了","files":[]}"#;
    let write = r#"fake: tool Write {"file_path":"hacked.txt","content":"x"}"#;
    let spawn = r#"fake: tool Agent {"description":"找","prompt":"找","subagent_type":"Explore"}"#;
    let fixed = form(&json!({"origin": "找不到書。"}));
    // （名字、第一輪收尾前多做的、退回那輪、記的原因；空的是改好了）
    let troubles = [
        ("slow", "", "fake: work 60000".to_string(), "超過時間"),
        (
            "failed",
            "",
            "fake: result failed 不行".to_string(),
            "改口說不過",
        ),
        ("silent", "", "fake: result none".to_string(), "沒交說明卡"),
        ("gone", "fake: sh rm AI", fixed.clone(), "AI 起不來"),
        (
            "hello",
            "fake: sh echo refuse > HELLO",
            fixed.clone(),
            "沒確認",
        ),
        (
            "off",
            "",
            format!("fake: ask-mode default\n{write}"),
            "模型判斷沒開著",
        ),
        (
            "write",
            "",
            format!("{write}\nfake: say 我改一下檔\n{fixed}"),
            "",
        ),
        ("spawn", "", format!("{spawn}\n{fixed}"), ""),
        ("unknown", "", format!("fake: ask-unknown\n{fixed}"), ""),
    ];
    let build = |name: &str, set: fn(&mut Order), first: String, then: &str| {
        let mut c = case(name, &[]);
        let (ai, hello) = (c.top.join("ai"), c.top.join("hello"));
        std::os::unix::fs::symlink(&c.order.ai.argv[0], &ai).unwrap();
        let first = (first.replace("rm AI", &format!("rm {}", ai.display())))
            .replace("HELLO", &hello.display().to_string());
        std::fs::write(c.top.join("turns"), format!("{first}\n---\n{then}")).unwrap();
        c.order.ai.argv[0] = ai.display().to_string();
        let hello = hello.display().to_string();
        (c.order.ai.argv).extend(["--hello-from".to_string(), hello]);
        c.order.ai.cwd = Some(c.top.clone());
        c.order.helpers = 2;
        set(&mut c.order);
        c
    };
    std::thread::scope(|s| {
        for (kind, set, said) in kinds() {
            for (name, before, then, why) in &troubles {
                let what = format!("{kind}-{name}");
                let first = |card: &serde_json::Value, more: &str| {
                    format!("fake: say 寫好了\n{files}\n{said}\n{}\n{more}", form(card))
                };
                // 暫存資料夾只能在測試本身的執行緒建。
                let good = json!(card_example(true));
                let plain = build(&format!("{what}-plain"), set, first(&good, ""), then);
                let mut c = build(&what, set, first(&too_long(), before), then);
                if why.contains("時間") {
                    c.order.card_wait_ms = Some(700);
                }
                s.spawn(move || {
                    let (quiet, f) = (plain.run(), c.run());
                    assert_eq!(plain.starts(), 1, "{what}");
                    let got = card(&f);
                    if why.is_empty() {
                        assert_eq!(got.origin, text("找不到書。"), "{what}");
                    } else {
                        assert!(got.incomplete, "{what}：{got:?}");
                        assert!(f.again[0].contains(why), "{what}：{:?}", f.again);
                    }
                    assert_eq!(rest(f), rest(quiet), "{what}");
                    assert!(!c.top.join("hacked.txt").exists(), "{what}：改到檔了");
                    for log in [ASKS_FILE, AI_SAID_FILE] {
                        assert_eq!(c.lines(log), plain.lines(log), "{what}：{log}");
                    }
                });
            }
        }
    });
}

/// 退回時撞額度：照樣算過，結果檔帶的是撞額度那次的新數字（舊的蓋回去，下一格會白起一個 AI）。
#[test]
fn hitting_the_quota_while_fixing_keeps_the_result_and_the_new_numbers() {
    let mut c = case("quota", &[]);
    let fixtures = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/fixtures/claude");
    let read = |name: &str| std::fs::read_to_string(format!("{fixtures}/{name}.jsonl")).unwrap();
    let mut result: serde_json::Value =
        serde_json::from_str(&read("result-passed-handmade")).unwrap();
    result["structured_output"]["summary"] = json!({"card": too_long()});
    std::fs::write(c.top.join("result"), format!("{result}\n")).unwrap();
    let program = c.top.join("claude");
    ready_script(
        &program,
        &format!(
            r#"F='{fixtures}'; D='{top}'
[ "$1" = auth ] && {{ cat "$F/auth-status.json"; exit 0; }}
echo x >> "$D/ran"; N=$(wc -l < "$D/ran")
IFS= read -r line
{HELLO_SH}cat "$F/init.jsonl"
if [ "$N" -eq 1 ]; then cat "$F/rate-limit.jsonl" "$D/result"; else cat "$F/rate-limit-rejected-handmade.jsonl"; fi
cat > /dev/null
"#,
            top = c.top.display()
        ),
    );
    let o = &mut c.order;
    o.ai.argv = vec![program.display().to_string()];
    o.ai.kind = AiKind::ClaudeCode;
    o.quota_pause = true;
    let place = c.top.join(decoy::DIR).display().to_string();
    o.ai.env.insert(decoy::ENV.to_string(), place);
    let keys = std::env::vars_os().filter_map(|(name, _)| name.into_string().ok());
    o.ai.env_remove.extend(keys.filter(|k| looks_like_key(k)));
    let f = c.run();
    assert!(card(&f).incomplete);
    assert_eq!(c.read("ran").lines().count(), 2, "撞額度就不問第二次");
    assert!(f.again[0].contains("撞額度"), "{:?}", f.again);
    assert_eq!(f.quota.unwrap().status, "rejected");
}

/// 退回那幾分鐘你說的話不送給那個 AI、不算讀過：下一次叫 AI 才帶得到。
/// 同一輪順便看：工人照常回報、不數那一輪的重複；AI 做得比「交完結果最多再等多久」還久也不會被當成上一輪拖著不走而收掉。
#[test]
fn what_you_say_meanwhile_is_left_for_the_next_ai() {
    let fix = form(&json!({"origin": "找不到書。"}));
    // 改說明卡那一輪除了交結果一律不准，AI 試的每個工具都回同一句：不數進重複。
    let did = r#"fake: did {"tool":"Bash","input":{"command":"ls"},"result":"不准"}"#;
    // 送話執行緒半秒看一次，做 2 秒一定看得到。
    let mut c = case(
        "say",
        &[
            form(&too_long()),
            format!(
                "fake: hear\nfake: sh cp RUN/beat.json RUN/before.json\nfake: sh mv SAY/9.json RUN/say/9.json\n{did}\n{did}\nfake: work 2000\n{fix}"
            ),
        ],
    );
    c.order.wait_after_result_ms = Some(1_000);
    let aside = c.top.join("aside");
    std::fs::create_dir_all(&aside).unwrap();
    let line = ChatLine {
        id: 9,
        text: "字放大一點".to_string(),
        at: 1,
    };
    assert!(write_say(&aside, &line).unwrap());
    let turns = (c.read("turns"))
        .replace("SAY", &aside.join("say").display().to_string())
        .replace("RUN", &c.dir.display().to_string());
    std::fs::write(c.top.join("turns"), turns).unwrap();
    let f = c.run();
    assert_eq!(card(&f).origin, text("找不到書。"));
    let seq = |name: &str| -> u64 {
        let text = std::fs::read_to_string(c.dir.join(name)).unwrap();
        serde_json::from_str::<serde_json::Value>(&text).unwrap()["seq"]
            .as_u64()
            .unwrap()
    };
    assert!(
        seq("beat.json") > seq("before.json"),
        "改說明卡時沒再回報，控制程式會當它卡住"
    );
    let beat = read_beat(&c.dir).unwrap().unwrap();
    assert!(
        beat.repeats.is_empty(),
        "改說明卡那一輪數了重複：{:?}",
        beat.repeats
    );
    assert!(c.dir.join("say/9.json").exists());
    let heard = read_heard(&c.dir).unwrap().unwrap_or_default().heard;
    assert!(heard.iter().all(|h| h.id != 9), "{heard:?}");
}

/// 備註可以不寫：說它太長、AI 這次沒交，就是拿掉了，不拿舊的補回來再說一次不合格。
#[test]
fn a_note_that_is_too_long_can_be_dropped() {
    let mut long = json!(card_example(true));
    long["note"] = "長".repeat(61).into();
    let mut both = long.clone();
    both["origin"] = "長".repeat(96).into();
    let origin = json!({"origin": card_example(true).origin});
    for (i, (bad, fixed)) in [(long, json!({"note": ""})), (both, origin)]
        .iter()
        .enumerate()
    {
        let c = case(&format!("note-{i}"), &[form(bad), form(fixed)]);
        let f = c.run();
        let want = Card {
            note: None,
            ..card_example(true)
        };
        assert_eq!((c.starts(), card(&f)), (2, want), "{fixed}");
        assert_eq!(f.again, [""; 0], "{fixed}");
    }
    // 不合格的是別格：備註沒交照舊留著。
    let mut both = too_long();
    both["note"] = "給接手的人".into();
    let c = case(
        "note-kept",
        &[form(&both), form(&json!({"origin": "找不到書。"}))],
    );
    assert_eq!(card(&c.run()).note, text("給接手的人"));
}

/// 改說明卡那一輪動到盯著的檔：這是「寫壞也照過」的例外，這一格算沒做完、停下等人。
#[test]
fn touching_a_watched_file_while_fixing_stops_the_step() {
    let mut c = case("watched", &[]);
    let watched = c.top.join("watched");
    std::fs::write(&watched, "原本").unwrap();
    let touch = format!("fake: sh echo x > '{}'", watched.display());
    let fixed = form(&json!({"origin": "找不到書。"}));
    let turns = format!("{}\n---\n{touch}\n{fixed}", form(&too_long()));
    std::fs::write(c.top.join("turns"), turns).unwrap();
    c.order.watch = Some(Watch {
        spots: vec![Spot {
            path: watched,
            committed_ok: false,
            settings: false,
        }],
        ..Watch::default()
    });
    let f = c.run();
    assert_eq!(c.starts(), 2);
    let Outcome::Broken { reason } = &f.outcome else {
        panic!("改了盯著的檔還算過：{f:?}");
    };
    assert!(reason.contains("watched"), "{reason}");
}

/// 每次要問之前都看時限：第一次還夠、改完一輪就不夠了，不問第二次。
#[test]
fn the_time_left_is_looked_at_before_every_round() {
    let slow = format!("fake: work 2500\n{}", form(&too_long()));
    let mut c = case("late-second", &[form(&too_long()), slow]);
    // 問之前至少要剩 240 秒。
    c.order.deadline = Some(now_ms() + 242_000);
    let f = c.run();
    assert_eq!(c.starts(), 2);
    assert!(card(&f).incomplete);
    assert!(f.again[0].contains("離這一格的時限太近"), "{:?}", f.again);
}

/// 改說明卡時想派小幫手：不准，也不當成有小幫手還沒回來，那一輪交的照樣算數、第三輪照問。
#[test]
fn a_helper_asked_for_while_fixing_is_not_waited_for() {
    let spawn = r#"fake: tool Agent {"description":"找","prompt":"找","subagent_type":"Explore","run_in_background":false}"#;
    let mut c = case(
        "helper",
        &[
            form(&too_long()),
            format!("{spawn}\n{}", form(&too_long())),
            form(&json!({"origin": "找不到書。"})),
        ],
    );
    c.order.helpers = 2;
    let f = c.run();
    assert_eq!((c.starts(), card(&f).origin), (3, text("找不到書。")));
    assert_eq!(c.lines(HELPERS_FILE), 0);
}

// ---- 從派工走起 ----

/// 寫計畫 → 審計畫 → 核准（風險低就跳過）→ 寫程式 → 合併。
const TABLE: &str = r#"format = 16
name = "t"
title = "t"
work_type = "feature"
[facts.risk]
type = "string"
given = true
[[step]]
id = "plan"
kind = "ai"
prompt = "p.md"
column = "goal"
card = "progress"
[[step]]
id = "check-plan"
kind = "ai"
prompt = "p.md"
column = "answer"
card = "ask"
timeout_min = 30
[[step]]
id = "ok"
kind = "gate"
title = "核准計畫"
column = "answer"
when = [{ fact = "risk", op = "ne", value = "low" }]
[[step]]
id = "code"
kind = "ai"
prompt = "p.md"
column = "make"
[[step]]
id = "merge"
kind = "gate"
title = "合併"
column = "result"
"#;

/// 每一格都交例子那張；派工單照順序留下來。
fn walk(name: &str, risk: &str) -> (flow_common::Flow, i64, Rc<RefCell<Vec<Order>>>) {
    let orders: Rc<RefCell<Vec<Order>>> = Rc::default();
    let seen = Rc::clone(&orders);
    let f = flow(name, move |o| {
        seen.borrow_mut().push(o.clone());
        Answer::passed(json!({"summary": {"card": card_example(true)}}))
    });
    let read = |rel: &str| Ok(format!("（{rel} 的內容）"));
    let given = [("risk", Value::Str(risk.to_string()))];
    let job = f.open(TABLE, &read, &given, brief("", "", ""));
    (f, job, orders)
}

/// 現在給人看的那張。
fn on_screen(f: &flow_common::Flow, job: i64) -> Card {
    let lines = f.reader().lines_shown(&[job]).unwrap();
    let line = lines[&job].iter().find(|l| l.name == CARD).unwrap();
    let table = f.reader().frozen(&f.row(job).fingerprint).unwrap().table;
    let card = serde_json::from_str(&line.value).unwrap();
    shown(Some(&table), &f.row(job).job, card, false)
}

#[test]
fn skipping_the_plan_gate_drops_the_words_about_approving() {
    let (mut f, job, orders) = walk("card-high", "high");
    f.until_gate(job, "ok");
    let card = on_screen(&f, job);
    assert_eq!(card.step.as_deref(), Some("check-plan"));
    assert_eq!(card.todo, card_example(true).todo);
    let orders = orders.borrow();
    let asks: Vec<bool> = (orders.iter())
        .map(|o| o.card.as_ref().unwrap().asks)
        .collect();
    assert_eq!(asks, [false, true]);
    assert_eq!(orders[0].card.as_ref().unwrap().before, None);
    let before = orders[1].card.as_ref().unwrap().before.clone().unwrap();
    assert_eq!(before.name, card_example(true).name);

    let (mut f, job, orders) = walk("card-low", "low");
    f.until_gate(job, "merge");
    let card = on_screen(&f, job);
    assert_eq!(card.step.as_deref(), Some("check-plan"), "寫程式那格沒要交");
    assert_eq!(
        (card.progress, card.stuck, card.todo, card.after),
        (None, None, None, None)
    );
    assert_eq!(card.origin, card_example(true).origin, "起因不會過期");
    assert_eq!(orders.borrow()[2].card, None);
}

/// 時限從派工那一刻算：起不來、等額度拖過頭才開工的，照樣來得及請 AI 改。
#[test]
fn the_deadline_counts_from_when_the_worker_starts() {
    let (mut f, job, orders) = walk("card-late", "high");
    while orders.borrow().is_empty() {
        f.tick_after(1_000);
    }
    f.sys.refuse.set(1);
    f.tick_errors(1_000);
    f.tick_errors(3 * HOUR);
    f.until_gate(job, "ok");
    let order = orders.borrow()[1].clone();
    assert!(order.opened_at.unwrap() < f.now() - 2 * HOUR);
    let left = order.deadline.unwrap() - f.now();
    assert!((25 * 60_000..=30 * 60_000).contains(&left), "{left}");
}
