//! 自動檢查沒過時抄下來的紀錄（`engine/program/github/ci_log.rs`）：真的跑等檢查那格，GitHub 是假的，看退回那句與 `ci-log.json`。
//!
//! 樣本 `tests/fixtures/gh/ci-log-*.txt` 從這個 repo 自己公開的紀錄剪短；Node 新格式與 pytest 是 2026-12-30 真的跑出來的，改短。
//! 保護不到：真的 `gh` 的參數（`tests/github_api_args.rs`）、真的 gitleaks、GitHub 之後換紀錄的長相。
#![allow(clippy::unwrap_used, clippy::expect_used)]

mod workspace_common;

use foreman::engine::program::github::ci_log::{LogLine, RedCheck, RedLog};
use foreman::engine::program::message::ProgramOrder;
use foreman::github::fake;
use serde_json::{Value, json};
use std::collections::BTreeMap;
use workspace_common::fake_gitleaks::{self, BLOCK, BLOCK_END, MARK};
use workspace_common::no_machine::{Desk, RUN, Scene, desk, fixture};
use workspace_common::{act_with, failed, now_ms, write_exec};

fn logs(job: usize) -> String {
    format!("actions/jobs/{job}/logs")
}

fn row(name: &str, conclusion: &str, job: usize) -> Value {
    json!({"__typename": "CheckRun", "name": name, "workflowName": "CI", "status": "COMPLETED", "conclusion": conclusion,
           "detailsUrl": format!("https://github.com/fake/demo/actions/runs/7001/job/{job}")})
}

/// 每關一份紀錄（關號從 901 起），都是真的跑過而紅的。
fn scene(answers: &[(&str, Vec<Value>)]) -> Scene {
    let mut api: BTreeMap<String, Vec<Value>> =
        [(RUN.to_string(), vec![json!({"total_count": 0, "jobs": []})])].into();
    let mut rows = Vec::new();
    for (i, (name, answer)) in answers.iter().enumerate() {
        rows.push(row(name, "FAILURE", 901 + i));
        api.insert(logs(901 + i), answer.clone());
    }
    Scene { rows, api }
}

/// 跑一次等檢查，回（退回那句, 抄下來的）。`change` 改派工單。
fn red_with(d: &mut Desk, s: &Scene, change: impl FnOnce(&mut ProgramOrder)) -> (String, RedLog) {
    d.show(s);
    let mut order = d.order("wait-ci", false);
    change(&mut order);
    let why = failed(act_with(&order, &mut |_| Ok(())).unwrap());
    (why, d.red_log())
}

fn red(d: &mut Desk, s: &Scene) -> (String, RedLog) {
    red_with(d, s, |_| {})
}

fn one(d: &mut Desk, text: &str) -> (String, RedCheck) {
    let (why, log) = red(d, &scene(&[("test", vec![json!(text)])]));
    (why, log.checks[0].clone())
}

fn text(c: &RedCheck) -> String {
    let lines = c.lines.iter().map(|l| match l {
        LogLine::Skipped(n) => format!("（略過 {n} 行）\n"),
        LogLine::Text(t) => format!("{t}\n"),
    });
    lines.collect()
}

/// 抄來的字合計，照印出來的樣子算。
fn size(log: &RedLog) -> usize {
    let names = log
        .checks
        .iter()
        .flat_map(|c| &c.tests)
        .map(|t| t.chars().count() + 3);
    let lines = log.checks.iter().flat_map(|c| &c.lines).map(|l| match l {
        LogLine::Skipped(n) => format!("（略過 {n} 行）\n").chars().count(),
        LogLine::Text(t) => t.chars().count() + 3,
    });
    names.chain(lines).sum()
}

fn stamped(text: &str) -> String {
    let lines = text
        .lines()
        .map(|l| format!("2026-12-28T16:04:22.9731669Z {l}\n"));
    lines.collect()
}

const KILLED: &str = "run_kill::killed_sixty_times_every_job_ends_and_nothing_is_done_twice";

/// 後面那 25 行清理訊息：退路改成「最後 60 行」會把它們帶進來。
fn cleanup() -> String {
    let lines = (0..25).map(|i| format!("Post job cleanup {i}\n"));
    lines.collect()
}

/// 只留最後幾行、拿掉合計上限，都會紅。
#[test]
fn the_failed_test_is_found_in_two_hundred_thousand_lines() {
    let mut d = desk("rl-long");
    let noise = |n: usize, what: &str| -> String {
        (0..n)
            .map(|i| format!("test {what}::t{i} ... ok\n"))
            .collect()
    };
    let rust = fixture("ci-log-rust.txt");
    let (before, after) = rust.split_once("2026-12-28T16:04:50").unwrap();
    // 失敗的測試自己也印了很多。
    let own: String = (0..3_000).map(|i| format!("它自己印的 {i}\n")).collect();
    let before = before.replacen("留著給查", &format!("{own}留著給查"), 1);
    assert!(before.contains("它自己印的"), "樣本換過，沒塞進去");
    let whole = format!(
        "{}{before}{}2026-12-28T16:04:50{after}",
        noise(100_000, "前面"),
        noise(100_000, "後面")
    );
    let (why, log) = red(&mut d, &scene(&[("test", vec![json!(whole)])]));
    assert_eq!(
        why,
        format!(
            "PR #1 版本 {} 的檢查沒過：test。從紀錄抄來的測試名字：「{KILLED}」",
            &d.head()[..7]
        )
    );
    let c = &log.checks[0];
    assert_eq!(
        (c.name.as_str(), c.tests.as_slice()),
        ("test", &[KILLED.to_string()][..])
    );
    let said = text(c);
    for part in [
        "60 次裡只有 28 次往前走，少於 30",
        "真的強制砍：起 foreman run",
        "（略過 100",
    ] {
        assert!(said.contains(part), "少了「{part}」：{said}");
    }
    assert!(!said.contains("後面::t"), "{said}");
    assert!(size(&log) <= 16_000, "{}", size(&log));
    assert!(size(&log) > 12_000, "放得下卻沒放：{}", size(&log));
}

const SPEC: &str = "\
✖ 外層 (3.873496ms)
node:internal/modules/esm/resolve:271
Error [ERR_MODULE_NOT_FOUND]: Cannot find module '/w/nope.mjs' imported from /w/x.mjs
Node.js v24.18.0
✖ b.test.mjs (54.655101ms)
ℹ fail 3

✖ failing tests:

test at a.test.mjs:2:35
✖ 內層 會壞 (2.46655ms)
  AssertionError [ERR_ASSERTION]: 一不等於二

  1 !== 2

test at a.test.mjs:4:1
⚠ 以後再做 (0.090566ms) # TODO
  Error: 還沒做

test at b.test.mjs:1:1
✖ b.test.mjs (54.655101ms)
  'test failed'
==== 下一步：別的輸出
別的步驟印的很多字
test x::rust_red ... FAILED
---- x::rust_red stdout ----
thread 'x::rust_red' panicked at x.rs:1:1:
Rust 那句錯誤
failures:
    x::rust_red
##[error]Process completed with exit code 1.
";

const TAP_FILE: &str = "\
# Error [ERR_MODULE_NOT_FOUND]: Cannot find module '/w/nope.mjs' imported from /w/x.mjs
# Node.js v24.18.0
# Subtest: b.test.mjs
not ok 2 - b.test.mjs
  ---
  exitCode: 1
  error: 'test failed'
  code: 'ERR_TEST_FAILURE'
  ...
# Subtest: 外層
    # Subtest: 內層 \\#3
    not ok 1 - 內層 \\#3
      ---
      error: |-
        一不等於二

      ...
    1..1
not ok 3 - 外層
  ---
  failureType: 'subtestsFailed'
  error: '1 subtest failed'
  ...
not ok 4 - 以後再做 # TODO
  ---
  error: '還沒做'
  ...
1..4
";

const PYTEST: &str = "\
FE   [100%]
==================== ERRORS ====================
__________ ERROR collecting test_c.py __________
E   ModuleNotFoundError: No module named 'nope_mod'
=================== FAILURES ===================
_ TestLong.test_name_that_fills_the_whole_line_and_then_some_more[二 - 樓] _
E       名字很長的那支的錯
________________ test_a[a b] ________________
>       assert x == 'c', '不一樣'
E       AssertionError: 不一樣
_______ coverage: platform linux _______
算測到幾成那段
=========== short test summary info ============
FAILED test_a.py::test_a[a b] - AssertionError: 不一樣
FAILED test_a.py::TestLong::test_name[二 - 樓] - AssertionError: x
FAILED test_a.py::test_last[三 - 樓]
FAILED test_a.py::test_in[x - [1] - y] - AssertionError: 差 [1] - [2]
FAILED test_a.py::test_odd[[ - x] - AssertionError: z
FAILED test_a.py::test_one[[x] - ValueError: expected ]
ERROR test_c.py
ERROR 這行不是 pytest 印的
FAILED 別的工具印的
";

/// 每種測試工具認得出哪支、附得到錯誤訊息；拿掉任一種寫法，那一列會紅。
#[test]
fn every_way_of_failing_is_recognised() {
    let mut d = desk("rl-kinds");
    let unknown = format!(
        "{}make: *** 腳本自己壞了\n##[error]Process completed with exit code 2.\n{}",
        "前面\n".repeat(100),
        cleanup()
    );
    let bare = format!("{}最後一句話\n", "前面\n".repeat(100));
    let tap = fixture("ci-log-node-tap.txt");
    // 一支測試裡一層一層的呼叫，中間用分隔線隔開：算同一段，最後那層的錯看得到。
    let layers: String = (0..30)
        .map(|i| format!("第 {i} 層\n{}\n", "_ ".repeat(30).trim_end()))
        .collect();
    let layers = format!(
        "=== FAILURES ===\n____ test_deep ____\n{layers}E  最裡面的錯\n=== info ===\nFAILED t.py::test_deep\n"
    );
    // `✖` 落在別的工具那段錯裡面；真正的錯在它前面，不在結尾那份清單前面。
    let early = format!(
        "Cannot find module 'x'\nerror: 別的工具的錯\n✖ b.test.mjs (5.1ms)\nℹ fail 1\n\n{}✖ failing tests:\n\ntest at b.test.mjs:1:1\n✖ b.test.mjs (5.1ms)\n  'test failed'\n",
        "隔開\n".repeat(60)
    );
    type Case<'a> = (
        &'a str,
        &'a str,
        &'a [&'a str],
        &'a [&'a str],
        &'a [&'a str],
    );
    let cases: &[Case] = &[
        (
            "Node 舊格式",
            &tap,
            &["現在的測試與檢查腳本沒有新的秒數判斷"],
            &["有 3 處新的秒數判斷"],
            &["ok 426", "Post job"],
        ),
        (
            "Node 舊格式：整個檔載入失敗、外層、以後再做",
            TAP_FILE,
            &["b.test.mjs", "內層 #3"],
            &["Cannot find module", "一不等於二"],
            &["1 subtest failed", "還沒做"],
        ),
        (
            "Node 新格式，後面接別的",
            SPEC,
            &["內層 會壞", "b.test.mjs", "x::rust_red"],
            &["一不等於二", "Cannot find module", "Rust 那句錯誤"],
            &["還沒做", "別的步驟印的很多字"],
        ),
        (
            "pytest",
            PYTEST,
            &[
                "test_a.py::test_a[a b]",
                "test_a.py::TestLong::test_name[二 - 樓]",
                "test_a.py::test_last[三 - 樓]",
                "test_a.py::test_in[x - [1] - y]",
                "test_a.py::test_odd[[ - x]",
                "test_a.py::test_one[[x]",
                "test_c.py",
            ],
            &[
                "AssertionError: 不一樣",
                "No module named 'nope_mod'",
                "名字很長的那支的錯",
            ],
            &["算測到幾成"],
        ),
        (
            "pytest 一層一層的",
            &layers,
            &["t.py::test_deep"],
            &["第 0 層", "最裡面的錯"],
            &[],
        ),
        (
            "Rust 該 panic 卻沒有",
            "test x::a - should panic ... FAILED\n---- x::a stdout ----\n沒有 panic\nfailures:\n",
            &["x::a"],
            &["沒有 panic"],
            &[],
        ),
        (
            "Rust 文件裡只編不跑的範例",
            "test src/lib.rs - a (line 1) - compile fail ... FAILED\ntest src/lib.rs - b (line 5) - compile ... FAILED\n---- src/lib.rs - a (line 1) stdout ----\n竟然編得過\n---- src/lib.rs - b (line 5) stdout ----\n編不過\nfailures:\n",
            &["src/lib.rs - a (line 1)", "src/lib.rs - b (line 5)"],
            &["竟然編得過", "編不過"],
            &[],
        ),
        (
            "底線框著的字不是 pytest 的標題",
            "_ 註 _\n別的\ntest x::a ... FAILED\n---- x::a stdout ----\n一不等於二\nfailures:\n",
            &["x::a"],
            &["一不等於二"],
            &["別的"],
        ),
        (
            "Node 整個檔載入失敗，前面緊接別的錯",
            &early,
            &["b.test.mjs"],
            &["Cannot find module", "別的工具的錯"],
            &[],
        ),
        (
            "編譯沒過",
            "Compiling x\nerror[E0425]: cannot find value `y`\n --> src/lib.rs:3\n\n別的\n##[error]x\n",
            &[],
            &["cannot find value `y`", "src/lib.rs:3"],
            &["別的"],
        ),
        (
            "lint 沒過",
            "error: redundant closure\n --> src/lib.rs:9\n\n別的\n",
            &[],
            &["redundant closure"],
            &["別的"],
        ),
        (
            "排版",
            "Diff in /w/a.rs:1:\n-a\n+b\n\n別的\n",
            &[],
            &["Diff in /w/a.rs:1:", "+b"],
            &["別的"],
        ),
        (
            "認不出",
            &unknown,
            &[],
            &["腳本自己壞了", "##[error]Process", "（略過 41 行）"],
            &["Post job"],
        ),
        ("連錯誤那行都沒有", &bare, &[], &["最後一句話"], &[]),
    ];
    for (case, log, names, has, not) in cases {
        // 抄自真的紀錄的樣本本來就有時間。
        let stamped = match log.starts_with('\u{feff}') {
            true => log.to_string(),
            false => stamped(log),
        };
        for log in [log.to_string(), stamped] {
            let (_, c) = one(&mut d, &log);
            assert_eq!(c.tests, *names, "{case}");
            assert_eq!(c.why, None, "{case}");
            let said = text(&c);
            for part in *has {
                assert!(said.contains(part), "{case} 少了「{part}」：{said}");
            }
            for part in *not {
                assert!(!said.contains(part), "{case} 多了「{part}」：{said}");
            }
            assert!(!said.contains("2026-12-28T"), "{case} 時間沒拿掉：{said}");
        }
    }
}

#[test]
fn a_long_first_check_leaves_room_for_the_others() {
    let mut d = desk("rl-room");
    let long = |what: &str| {
        let own: String = (0..5_000).map(|i| format!("{what} 印的 {i}\n")).collect();
        json!(format!(
            "---- {what}::t stdout ----\n{own}panicked at {what}\nfailures:\n"
        ))
    };
    let (why, log) = red(
        &mut d,
        &scene(&[
            ("甲", vec![long("a")]),
            ("乙", vec![long("b")]),
            ("丙", vec![json!("error: 丙的錯\n")]),
            ("丁", vec![long("d")]),
        ]),
    );
    assert!(why.contains("的檢查沒過：甲、乙、丙、丁。"), "{why}");
    let names: Vec<&str> = log.checks.iter().map(|c| c.name.as_str()).collect();
    assert_eq!((names, log.left_out), (vec!["甲", "乙", "丙"], 1));
    for (c, part) in log
        .checks
        .iter()
        .zip(["panicked at a", "panicked at b", "丙的錯"])
    {
        assert!(text(c).contains(part), "{}：{}", c.name, text(c));
    }
    assert!(size(&log) <= 16_000, "{}", size(&log));

    // 一行最多 400 字。
    let (_, c) = one(&mut d, &format!("error: {}\n", "長".repeat(1_000)));
    assert_eq!(text(&c).trim_end().chars().count(), 400);

    // 一般的錯一段最多 30 行。
    let own: String = (0..99).map(|i| format!("錯的第 {i} 行\n")).collect();
    let (_, c) = one(&mut d, &format!("error: 很長的錯\n{own}"));
    let said = text(&c);
    assert!(
        said.contains("錯的第 28 行") && !said.contains("錯的第 29 行"),
        "{said}"
    );

    // 沒過的測試很多、每段都長：前面幾段看得懂，放不下的段不放。
    let crowd: String = (0..30)
        .map(|i| {
            let own = format!("第 {i} 段的一行\n").repeat(300);
            format!("---- t{i} stdout ----\n{own}panicked at 第 {i} 段\n")
        })
        .collect();
    let (_, log) = red(&mut d, &scene(&[("test", vec![json!(crowd)])]));
    let said = text(&log.checks[0]);
    assert!(said.contains("panicked at 第 0 段"), "{said}");
    assert!(!said.contains("第 29 段"), "{said}");
    assert!(size(&log) <= 16_000, "{}", size(&log));

    // 沒過的測試很多：名字列 20 個、其餘寫幾個；退回那句最多 5 個，每個有框、不超過 100 字。
    let many: String = (0..30)
        .map(|i| format!("test 「t{i}」{} ... FAILED\n", "長".repeat(200)))
        .collect();
    let (why, c) = one(&mut d, &many);
    assert_eq!((c.tests.len(), c.more_tests), (20, 10));
    let (_, said) = why.split_once("測試名字：").unwrap();
    assert!(said.ends_with("，還有 25 個"), "{said}");
    let framed: Vec<&str> = said.trim_end_matches("，還有 25 個").split('、').collect();
    assert_eq!(framed.len(), 5);
    for f in framed {
        let name = f
            .strip_prefix('「')
            .and_then(|f| f.strip_suffix('」'))
            .unwrap();
        assert!(
            !name.contains(['「', '」']) && name.chars().count() <= 100,
            "{name}"
        );
    }
}

/// 照真的那樣切批的假 gitleaks：在空行切，超過 25,000 個位元組都沒有空行也切；一把沒被切到才找得到。
const BATCHES: &str = r##"#!/bin/sh
out=$(awk '{ sum += length($0) + 1 } /^$/ || sum > 25000 { from = 0; sum = 0 } /FOREMAN-DECOYS-BEGIN/ { from = NR } /FOREMAN-DECOYS-END/ && from { printf "%s{\"RuleID\":\"private-key\",\"StartLine\":%d,\"EndLine\":%d,\"Secret\":\"REDACTED\"}", (n++ ? "," : ""), from, NR; from = 0 }')
[ -n "$out" ] || exit 0
printf '[%s]' "$out"
exit 42
"##;

/// 先挑再查、沒查完照附、行號差一行、好幾行的只拿第一行，都會紅。
#[test]
fn a_line_that_looks_like_a_key_never_leaves() {
    let mut d = desk("rl-keys");
    let key = format!("{MARK}abc123");
    let body = |inside: &str| {
        format!(
            "test x::a ... FAILED\n---- x::a stdout ----\n前一行\n{inside}\n後一行\nfailures:\n"
        )
    };
    let block = format!("{BLOCK}\n私鑰第一行\n私鑰第二行\n{BLOCK_END}");
    let split = key.replace("abc", "\u{200b}a\u{1b}[31mbc");
    let cases = [
        ("第一行", format!("{key}\n{}", body("中間"))),
        ("中間", body(&key)),
        ("最後一行", format!("{}{key}", body("中間"))),
        ("以 MZ 開頭", format!("MZ\n{}", body(&key))),
        ("好幾行", body(&block)),
        ("夾著看不見的字", body(&split)),
        (
            "在測試名字裡",
            format!("test {key} ... FAILED\n{}", body("中間")),
        ),
    ];
    for (case, log) in &cases {
        let (why, c) = one(&mut d, log);
        assert_eq!(c.tests, ["x::a"], "{case}");
        let all = format!("{why}{}", text(&c));
        for no in ["DECOY", "abc123", "私鑰第"] {
            assert!(!all.contains(no), "{case} 漏了 {no}：{all}");
        }
        assert!(
            all.contains("前一行") && all.contains("後一行"),
            "{case}：{all}"
        );
    }

    // gitleaks 一批一批查、在空行切：不管這把落在哪裡、自己中間有沒有空行，都整把拿掉。
    // 少查任一遍、兩遍切在一樣或太近的地方、一批太大、紀錄自己的空行照送，都會紅。
    let cutting = d.site.dir.join("batches");
    write_exec(&cutting, BATCHES);
    let own = "私鑰第幾行".repeat(5);
    let own = format!("{own}\n").repeat(25);
    let block = format!("{BLOCK}\n{own}\n{own}{BLOCK_END}");
    assert!((3_800..4_200).contains(&block.len()), "{}", block.len());
    let line = format!("{}\n", "x".repeat(99));
    // 後面還很長、只剩幾行（最後一批很短）、緊接很長的一行（它前面那批很短）。
    let long = format!("{}\n{}", "x".repeat(19_800), line.repeat(300));
    let ends = [line.repeat(300), line.repeat(8), line.repeat(20), long];
    for (before, end) in (40..=240)
        .step_by(10)
        .flat_map(|n| ends.iter().map(move |e| (n, e)))
    {
        let log = format!("{}{}{end}", line.repeat(before), body(&block));
        let (_, log) = red_with(&mut d, &scene(&[("test", vec![json!(log)])]), |o| {
            o.outbound = Some(fake_gitleaks::spec(&cutting));
        });
        let all = text(&log.checks[0]);
        assert!(
            all.contains("前一行\n（這裡像金鑰，程式拿掉了）\n後一行"),
            "前面 {before} 行、後面 {} 個位元組：{all}",
            end.len()
        );
    }

    // 沒查完：紀錄與測試名字都不附，照樣退回。
    type Change = fn(&mut ProgramOrder, &Desk);
    let broken: [(&str, Change); 5] = [
        ("命中的行對不回去", |o, d| {
            let hit = r#"[{"RuleID":"x","StartLine":1,"EndLine":3,"Secret":"REDACTED"}]"#;
            let said = format!("#!/bin/sh\ncat > /dev/null\necho '{hit}'\nexit 42\n");
            write_exec(&d.site.dir.join("first"), &said);
            o.outbound = Some(fake_gitleaks::spec(&d.site.dir.join("first")));
        }),
        ("沒給工具", |o, _| o.outbound = None),
        ("結束碼不對", |o, d| {
            write_exec(&d.site.dir.join("bad"), fake_gitleaks::CODE1);
            o.outbound = Some(fake_gitleaks::spec(&d.site.dir.join("bad")));
        }),
        ("太久", |o, d| {
            write_exec(&d.site.dir.join("slow"), fake_gitleaks::SLEEP);
            let mut spec = fake_gitleaks::spec(&d.site.dir.join("slow"));
            spec.timeout_ms = Some(200);
            o.outbound = Some(spec);
        }),
        ("讀不懂", |o, d| {
            write_exec(&d.site.dir.join("garbage"), fake_gitleaks::GARBAGE);
            o.outbound = Some(fake_gitleaks::spec(&d.site.dir.join("garbage")));
        }),
    ];
    for (case, change) in broken {
        let scene = scene(&[("test", vec![json!(body("中間"))])]);
        d.show(&scene);
        let mut order = d.order("wait-ci", false);
        change(&mut order, &d);
        let why = failed(act_with(&order, &mut |_| Ok(())).unwrap());
        assert!(why.ends_with("的檢查沒過：test"), "{case}：{why}");
        let c = d.red_log().checks.remove(0);
        assert!(
            c.why.as_ref().is_some_and(|w| w.contains("查金鑰沒查完")),
            "{case}：{c:?}"
        );
        assert!(c.tests.is_empty() && c.lines.is_empty(), "{case}：{c:?}");
    }
}

#[test]
fn control_characters_never_get_in() {
    let mut d = desk("rl-control");
    let log = "\u{feff}2026-12-28T16:04:22.97Z \u{1b}[1;31mtest x::first\u{1b}[0m ... FAILED\r\n\
               ---- x::a stdout ----\n\u{1b}]0;標題\u{7}甲\u{202e}乙\u{1b}(B\t丙\u{9b}2K\u{8}\nfailures:\n";
    let (_, c) = one(&mut d, log);
    assert_eq!(c.tests, ["x::first", "x::a"]);
    assert!(text(&c).contains("\n甲乙 丙\n"), "{:?}", text(&c));
}

/// 清理與挑段只走一遍：來回找的寫法，這兩份要跑好幾分鐘到幾小時，整支會被測試的上限停掉。
#[test]
fn odd_big_logs_are_read_in_one_pass() {
    let mut d = desk("rl-big");
    let open = "\u{1b}]8;;x".repeat(1 << 20);
    let closed = "\u{1b}]8;;x\u{7}字".repeat(1 << 18);
    let many: String = (0..200_000)
        .map(|i| format!("test t{i} ... FAILED\n"))
        .collect();
    let (_, c) = one(&mut d, &format!("{open}\n{closed}\n{many}"));
    assert_eq!((c.tests.len(), c.more_tests), (20, 199_980));
}

/// 抓不到的每一種：照樣退回、寫原因、問幾次。改走 `retrying` 的話會變成停下或重問，紅。
#[test]
fn a_log_that_cannot_be_read_still_goes_back() {
    let mut d = desk("rl-missing");
    let err = |s: &str| json!({ "error": s });
    let late = "Get \"https://x.blob.core.windows.net/a?sig=SECRET\": dial tcp: i/o timeout";
    let cases = [
        (
            "過期",
            vec![err("gh: Server Error (HTTP 410)")],
            1,
            "紀錄不在了（可能過期）",
        ),
        (
            "沒權限",
            vec![err("gh: Must have admin rights (HTTP 403)")],
            1,
            "不讓看紀錄",
        ),
        (
            "旗標不認得",
            vec![err("unknown flag: --allow-escape-sequences")],
            1,
            "unknown flag",
        ),
        ("太久", vec![err(fake::SLOW)], 1, "最多等 60 秒"),
        (
            "很長的 403",
            vec![err(&format!("gh: {}(HTTP 403)", "x ".repeat(200)))],
            1,
            "不讓看紀錄",
        ),
        ("太大", vec![json!("長".repeat(7 << 20))], 1, "太大"),
        ("找不到", vec![err("gh: HTTP 404")], 3, "找不到紀錄"),
        ("斷線", vec![Value::Null], 3, "error connecting"),
        ("斷線帶網址", vec![err(late)], 3, "（網址）"),
        ("GitHub 壞掉", vec![err("gh: HTTP 502")], 3, "HTTP 502"),
    ];
    for (case, answer, times, part) in cases {
        let (why, log) = red_with(&mut d, &scene(&[("test", answer)]), |o| {
            o.deadline = Some(now_ms() + 600_000);
        });
        assert!(why.ends_with("的檢查沒過：test"), "{case}：{why}");
        let c = &log.checks[0];
        let said = c.why.as_deref().unwrap();
        assert!(
            said.contains(part) && !said.contains("SECRET"),
            "{case}：{said}"
        );
        assert!(c.lines.is_empty() && c.tests.is_empty(), "{case}：{c:?}");
        let asked = d.site.hub_state().asked;
        assert_eq!(
            asked.iter().filter(|p| **p == logs(901)).count(),
            times,
            "{case}"
        );
    }

    // 斷線一次就接回來：附得到。
    let ok = vec![Value::Null, json!("error: 接回來了\n")];
    let (_, log) = red(&mut d, &scene(&[("test", ok)]));
    assert!(text(&log.checks[0]).contains("接回來了"));

    // 離時限不到 1 分鐘：不抓。
    let s = scene(&[("test", vec![json!("error: x\n")])]);
    let (_, log) = red_with(&mut d, &s, |o| o.deadline = Some(now_ms() + 40_000));
    assert!(
        log.checks[0]
            .why
            .as_ref()
            .unwrap()
            .contains("快到這一格的時限")
    );
    assert!(!d.site.hub_state().asked.contains(&logs(901)));

    // 剩不到 60 秒時，抓與查金鑰都只給剩下的時間減 1 分鐘。
    let soon = |o: &mut ProgramOrder| o.deadline = Some(now_ms() + 90_000);
    red_with(&mut d, &s, soon);
    let limits = d.site.hub_state().log_limits;
    let last = *limits.last().unwrap();
    assert!(last > 0 && last <= 30_000, "{limits:?}");
    assert_eq!(limits[0], 60_000, "剩很多時間時一份最多 60 秒");
    let slow = d.site.dir.join("slow-keys");
    write_exec(&slow, fake_gitleaks::SLEEP);
    let (_, log) = red_with(&mut d, &s, |o| {
        o.deadline = Some(now_ms() + 63_000);
        o.outbound = Some(fake_gitleaks::spec(&slow));
    });
    let why = log.checks[0].why.clone().unwrap();
    let over = (why.split_once("跑超過 "))
        .and_then(|(_, w)| w.split_once(" 秒"))
        .and_then(|(n, _)| n.parse::<u64>().ok());
    match over {
        Some(n) => assert!(n <= 3, "{why}"),
        None => assert!(why.contains("快到這一格的時限"), "{why}"),
    }

    // 沒有紀錄可抓的狀態、別人的檢查：一次都不問。
    for (case, part) in [
        ("CANCELLED", "「CANCELLED」"),
        ("新的字", "「新的字」"),
        ("別人的", "不是這個專案"),
        ("別的專案的", "不是這個專案"),
    ] {
        let mut s = scene(&[("test", vec![json!("error: x\n")])]);
        match case {
            "別人的" => s.rows[0]["detailsUrl"] = json!("https://ci.example.com/1"),
            "別的專案的" => {
                s.rows[0]["detailsUrl"] =
                    json!("https://github.com/fake/other/actions/runs/7001/job/901");
            }
            _ => s.rows[0]["conclusion"] = json!(case),
        }
        let (_, log) = red(&mut d, &s);
        let said = log.checks[0].why.clone().unwrap();
        assert!(said.contains(part), "{case}：{said}");
        assert!(!d.site.hub_state().asked.contains(&logs(901)), "{case}");
    }
}

/// 沒開機器的一關與真的紅的一關同時在：只抓真的紅的那份；逾時的也抓。
#[test]
fn only_checks_that_really_ran_are_copied() {
    let mut d = desk("rl-no-machine");
    let mut s = Scene::whole(&d.head());
    s.job(104)["steps"] = json!([{"name": "第一步"}]);
    s.api.insert(logs(104), vec![json!("error: 甲的錯\n")]);
    // 沒有紀錄可抓的列在最前面：排到後面，不佔掉 3 個的位子。
    for name in ["取消一", "取消二"] {
        s.rows.insert(0, row(name, "ACTION_REQUIRED", 991));
    }
    s.rows.push(row("逾時的", "TIMED_OUT", 990));
    s.api.insert(logs(990), vec![json!("最後一句\n")]);
    let (_, log) = red(&mut d, &s);
    let names: Vec<&str> = log.checks.iter().map(|c| c.name.as_str()).collect();
    assert_eq!(
        (names, log.left_out),
        (vec!["檢查甲", "逾時的", "取消二"], 1)
    );
    let mut asked = d.site.hub_state().asked;
    asked.retain(|p| p.ends_with("/logs"));
    assert_eq!(asked, [logs(104), logs(990)]);

    // 被取消、已經有較新一輪的那一列不算沒過，也不列。
    let mut s = scene(&[("test", vec![json!("error: 新的那輪\n")])]);
    let mut old = row("test", "CANCELLED", 991);
    old["detailsUrl"] = json!("https://github.com/fake/demo/actions/runs/6001/job/991");
    s.rows.insert(0, old);
    s.flow(6001, 1);
    s.flow(7001, 1);
    let (_, log) = red(&mut d, &s);
    assert_eq!(log.checks.len(), 1, "{log:?}");
    assert!(text(&log.checks[0]).contains("新的那輪"));
}
