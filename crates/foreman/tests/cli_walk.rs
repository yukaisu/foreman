//! `foreman table walk` 整支跑起來：印什麼、結束碼是幾；加上走的那段（`cmd_walk::walk`）兩道保險。
//!
//! 邊界：大部分真的起編好的執行檔，表用 repo 裡的範例表；不合格的表寫進這支自己的暫存資料夾。
//! `examples/walks/` 的結果文字檔每次重新產生、逐字比對：第一行寫著產生它的參數，第二行起是輸出。
//! 兩道保險（交回的東西跟表對不上、走到上限）只能從程式庫直接呼叫 `walk` 測：正常參數走不到。
//! 保護不到：每一筆歷史的講法本身（`job_text.rs` 驗 `text::note`）；照表走一步對不對（`foreman-core` 的
//! `decide_scenarios.rs`、`decide_random.rs`）。
#![allow(clippy::unwrap_used, clippy::expect_used)]

use foreman::cmd_table::read_under;
use foreman::cmd_walk::{Ended, Script, exit_code, step_limit, walk};
use foreman_core::snapshot;
use foreman_core::table::{Body, Table, Value};
use std::path::{Path, PathBuf};
use std::process::{Command, Output};

fn root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
}

/// 在 repo 根目錄起執行檔（範例結果檔裡的路徑相對於那裡）。
fn foreman(args: &[&str]) -> (Option<i32>, String, String) {
    let Output {
        status,
        stdout,
        stderr,
    } = Command::new(env!("CARGO_BIN_EXE_foreman"))
        .args(args)
        .current_dir(root())
        .output()
        .unwrap();
    (
        status.code(),
        String::from_utf8(stdout).unwrap(),
        String::from_utf8(stderr).unwrap(),
    )
}

const CODE_CHANGE: &str = "examples/tables/code-change.toml";

/// `code-change` 每一筆資料都給、全部合法的那組參數，後面接 `extra`。
fn code_change(extra: &[&'static str]) -> Vec<&'static str> {
    let mut args = vec![
        "table",
        "walk",
        CODE_CHANGE,
        "--given",
        "touches_ui=false",
        "--given",
        "risk=low",
        "--set",
        "changed_lines=30",
    ];
    args.extend_from_slice(extra);
    args
}

fn last_line(out: &str) -> &str {
    out.lines().last().unwrap_or("")
}

#[test]
fn saved_walks_match_a_fresh_run_line_by_line() {
    let dir = root().join("examples/walks");
    let mut names: Vec<String> = std::fs::read_dir(&dir)
        .unwrap()
        .map(|e| e.unwrap().file_name().into_string().unwrap())
        .collect();
    names.sort();
    // 多一份、少一份都紅：加了新的結果檔要在這裡登記。
    assert_eq!(
        names,
        [
            "code-change-all-pass.txt",
            "code-change-back-and-skip.txt",
            "real-code-change-all-pass.txt",
            "real-code-change-back-and-skip.txt",
        ],
        "examples/walks/ 裡的檔"
    );
    for name in names {
        let saved = std::fs::read_to_string(dir.join(&name)).unwrap();
        let (head, body) = saved.split_once('\n').unwrap();
        let params = head
            .strip_prefix("# foreman table walk ")
            .unwrap_or_else(|| panic!("{name} 第一行要是「# foreman table walk <參數>」：{head}"));
        let mut args = vec!["table", "walk"];
        args.extend(params.split(' '));
        let (code, out, err) = foreman(&args);
        assert_eq!(code, Some(0), "{name}：{err}");
        if out != body {
            let first = out
                .lines()
                .zip(body.lines())
                .position(|(a, b)| a != b)
                .unwrap_or_else(|| out.lines().count().min(body.lines().count()));
            let (now, was) = (out.lines().nth(first), body.lines().nth(first));
            panic!(
                "examples/walks/{name} 跟重新跑的不一樣，第 {} 行（不算檔頭）：\n  檔裡：{was:?}\n  現在：{now:?}\n\
                 表或提示詞改了的話，在 repo 根目錄重新產生：\n  \
                 cargo run -q --locked -p foreman -- table walk {params} | sed '1i # foreman table walk {params}' > examples/walks/{name}",
                first + 1
            );
        }
    }
}

#[test]
fn umbrella_opens_two_fake_children_and_finishes() {
    let (code, out, err) = foreman(&["table", "walk", "examples/tables/umbrella.toml"]);
    assert_eq!(code, Some(0), "{err}");
    assert!(out.lines().nth(1) == Some("假工作帶的資料：沒有"), "{out}");
    let opened = out
        .lines()
        .find(|l| l.contains("run-children 開始做"))
        .unwrap_or_else(|| panic!("{out}"));
    assert!(
        opened.ends_with("，開了 2 件假的子工作，當成都做完了"),
        "{opened}"
    );
    assert_eq!(last_line(&out), "結束：走完了", "{out}");
}

#[test]
fn an_open_children_step_is_walked_as_approved() {
    let path = "examples/tables/open-children.toml";
    let (code, out, err) = foreman(&["table", "walk", path]);
    assert_eq!(code, Some(0), "{err}");
    let entered = out
        .lines()
        .find(|l| l.contains("run 開始做"))
        .unwrap_or_else(|| panic!("{out}"));
    let (_, checked, _) = foreman(&["table", "check", path]);
    assert!(
        checked.contains("開著：底下的工作隨時能加，你核准才往下"),
        "{checked}"
    );
    // 正式的統籌表寫了提示詞：列得出會叫 AI；範例那份沒寫就不列。
    let wakes = "底下有事時叫 AI 起來看，提示詞 prompts/lead-wake.md";
    let (_, lead, _) = foreman(&["table", "check", "tables/lead.toml"]);
    assert!(
        lead.contains(wakes) && !checked.contains("叫 AI 起來看"),
        "{lead}"
    );
    assert!(
        entered.ends_with("，底下的工作隨時能加，當成你核准結束"),
        "{entered}"
    );
    assert_eq!(last_line(&out), "結束：走完了", "{out}");
}

#[test]
fn criteria_demo_locks_and_checks_then_finishes() {
    // 核准計畫那關停下核准、或風險低被跳過，都鎖住；審查與交接照鎖住的那版逐條判，全達到走完。
    for (risk, locked) in [
        ("risk=high", "approve-plan 核准時鎖住完成條件第 1 版"),
        (
            "risk=low",
            "approve-plan 沒經過核准，照表鎖住完成條件第 1 版",
        ),
    ] {
        let path = "examples/tables/criteria-demo.toml";
        let (code, out, err) = foreman(&["table", "walk", path, "--given", risk]);
        assert_eq!(code, Some(0), "{err}");
        assert!(out.contains("plan 交了完成條件 1 條"), "{out}");
        assert!(out.contains(locked), "{out}");
        for step in ["review", "handoff"] {
            let judged = format!("{step} 照完成條件第 1 版逐條判：達到 1 條");
            assert!(out.contains(&judged), "{out}");
        }
        assert_eq!(last_line(&out), "結束：走完了", "{out}");
    }
}

#[test]
fn demo_gates_skips_the_middle_gate_and_demo_program_finishes() {
    let (code, out, err) = foreman(&[
        "table",
        "walk",
        "examples/tables/demo-gates.toml",
        "--given",
        "extra=false",
    ]);
    assert_eq!(code, Some(0), "{err}");
    assert!(
        out.contains("第 2 格 extra-check 跳過：條件不成立（extra）"),
        "{out}"
    );
    assert_eq!(last_line(&out), "結束：走完了", "{out}");

    let (code, out, err) = foreman(&["table", "walk", "examples/tables/demo-program.toml"]);
    assert_eq!(code, Some(0), "{err}");
    assert!(
        out.contains(
            "第 1 格 first 開始做（第 1 次進這一格，執行編號 1），由程式做（動作 fake-external）"
        ),
        "{out}"
    );
    assert_eq!(last_line(&out), "結束：走完了", "{out}");
}

#[test]
fn failing_past_the_back_limit_stops_and_waits_for_you() {
    // plan-review 寫最多退回 3 次：第 4 次不過就停下等你。表的寫法造成的停下，結束碼 0。
    let (code, out, err) = foreman(&code_change(&["--fail", "plan-review=4"]));
    assert_eq!(code, Some(0), "{err}");
    assert_eq!(
        last_line(&out),
        "結束：停在第 9 格 plan-review 等你：不過，沒得退了：假的不過（--fail 的第 4 次）",
        "{out}"
    );
    assert!(
        out.contains("第 9 格 plan-review 不過，退回第 7 格 plan（第 3 次，最多 3 次）"),
        "{out}"
    );
}

#[test]
fn rejecting_a_gate_without_reject_to_cancels_the_job() {
    // demo-gates 的第一關 look 沒寫 reject_to（code-change 每一關都寫了）。
    let (code, out, err) = foreman(&[
        "table",
        "walk",
        "examples/tables/demo-gates.toml",
        "--given",
        "extra=false",
        "--reject",
        "look=1",
    ]);
    assert_eq!(code, Some(0), "{err}");
    assert!(
        out.contains("第 1 格 look 退回，取消這件工作：假的退回（--reject 的第 1 次）"),
        "{out}"
    );
    assert_eq!(last_line(&out), "結束：取消了", "{out}");
}

/// 正式的小修步驟表：開工作不用給資料；改太多行只停一次、審程式退回再改不再停；改到不能改的地方停住、不往下走；
/// 這兩關點 `--reject` 不收。
#[test]
fn small_fix_stops_once_when_too_big_and_for_good_when_outside() {
    let walk = |lines: &str, outside: &str, more: &[&str]| {
        let (lines, outside) = (
            format!("changed_lines={lines}"),
            format!("outside={outside}"),
        );
        let mut args = vec!["table", "walk", "tables/small-fix.toml"];
        args.extend(["--set", "scope_note=x", "--set", &lines, "--set", &outside]);
        args.extend(["--set", "needs_mockup=false", "--set", "ui_changed=false"]);
        args.extend(more);
        foreman(&args)
    };
    let again = ["--fail", "code-review=1"];
    let (code, out, err) = walk("151", "false", &again);
    assert_eq!(code, Some(0), "{err}");
    assert_eq!(out.matches("over-size 停下等你").count(), 1, "{out}");
    assert_eq!(
        out.matches("over-size 跳過：先前核准過，不再問").count(),
        1,
        "{out}"
    );
    assert_eq!(last_line(&out), "結束：走完了");
    let (code, out, _) = walk("150", "false", &again);
    assert_eq!(code, Some(0));
    assert!(!out.contains("over-size 停下等你"), "{out}");
    let (code, out, _) = walk("151", "true", &[]);
    assert_eq!(code, Some(0));
    assert!(last_line(&out).contains("不能往下走"), "{out}");
    for after in ["over-size", "checks", "push"] {
        assert!(!out.contains(after), "停住之後還走到 {after}：{out}");
    }
    for gate in ["over-size", "outside"] {
        let (code, _, err) = walk("1", "false", &["--reject", &format!("{gate}=1")]);
        assert_eq!(code, Some(2));
        assert!(
            err.contains(&format!("--reject {gate}：這一關不收退回")),
            "{err}"
        );
    }
}

#[test]
fn unused_fail_times_get_a_reminder_after_the_end() {
    // touches_ui=false：mockup 被跳過，點它的 --fail 一次都沒用到。
    let (code, out, err) = foreman(&code_change(&["--fail", "mockup=1"]));
    assert_eq!(code, Some(0), "{err}");
    let lines: Vec<&str> = out.lines().collect();
    assert_eq!(lines[lines.len() - 2], "結束：走完了", "{out}");
    assert!(
        lines[lines.len() - 1].starts_with("提醒：--fail mockup 給了 1 次，只用到 0 次"),
        "{out}"
    );
}

#[test]
fn wrong_arguments_exit_2_and_say_which() {
    let missing = root().join("no-such.toml");
    let missing = missing.to_str().unwrap();
    let cases: Vec<(Vec<&str>, &str)> = vec![
        (vec!["table", "walk"], "沒給步驟表"),
        (vec!["table", "walk", missing], "讀不到"),
        (
            vec!["table", "walk", CODE_CHANGE, "x.toml"],
            "只能給一份步驟表",
        ),
        (code_change(&["--bogus", "a=1"]), "不認得的旗標 --bogus"),
        (code_change(&["--fail"]), "--fail 後面要接 名字=值"),
        (code_change(&["--fail", "plan"]), "--fail 要寫成 名字=值"),
        (
            vec![
                "table",
                "walk",
                CODE_CHANGE,
                "--given",
                "touches_ui=false",
                "--given",
                "risk=low",
            ],
            "少給 changed_lines",
        ),
        (
            code_change(&["--given", "nope=1"]),
            "--given nope：表裡沒有宣告這筆資料",
        ),
        (
            vec![
                "table",
                "walk",
                CODE_CHANGE,
                "--given",
                "touches_ui=false",
                "--set",
                "risk=low",
                "--set",
                "changed_lines=3",
            ],
            "--set risk：它是開工作時給的，請用 --given",
        ),
        (
            vec![
                "table",
                "walk",
                CODE_CHANGE,
                "--given",
                "touches_ui=false",
                "--given",
                "risk=low",
                "--given",
                "changed_lines=3",
            ],
            "--given changed_lines：它是 collect 那一格程式算的，請用 --set",
        ),
        (
            vec![
                "table",
                "walk",
                CODE_CHANGE,
                "--given",
                "touches_ui=maybe",
                "--given",
                "risk=low",
                "--set",
                "changed_lines=3",
            ],
            "--given touches_ui：宣告成 bool，給的「maybe」轉不過去",
        ),
        (
            vec![
                "table",
                "walk",
                CODE_CHANGE,
                "--given",
                "touches_ui=false",
                "--given",
                "risk=low",
                "--set",
                "changed_lines=many",
            ],
            "--set changed_lines：宣告成 int，給的「many」轉不過去",
        ),
        (
            code_change(&["--fail", "nope=1"]),
            "--fail nope：表裡沒有這一格",
        ),
        (
            code_change(&["--fail", "confirm-ok=1"]),
            "--fail confirm-ok：只能點 AI 或程式格子，這一格是關卡",
        ),
        (
            code_change(&["--reject", "confirm=1"]),
            "--reject confirm：只能點關卡，這一格是 AI 格子",
        ),
        (
            code_change(&["--fail", "plan=0"]),
            "--fail plan：次數要是 1 到 100 的整數，收到「0」",
        ),
        (code_change(&["--fail", "plan=101"]), "收到「101」"),
        (code_change(&["--reject", "confirm-ok=x"]), "收到「x」"),
        (code_change(&["--fail", "plan=+3"]), "收到「+3」"),
        (
            code_change(&["--given", "risk=high"]),
            "--given risk 給了兩次",
        ),
        (
            code_change(&["--fail", "plan=1", "--fail", "plan=2"]),
            "--fail plan 給了兩次",
        ),
    ];
    for (args, want) in cases {
        let (code, out, err) = foreman(&args);
        assert_eq!(code, Some(2), "{args:?}：{out}{err}");
        assert!(out.is_empty(), "{args:?}：說明要印在 stderr\n{out}");
        assert!(err.contains(want), "{args:?}：要說「{want}」\n{err}");
    }
}

#[test]
fn several_wrong_arguments_are_all_listed_at_once() {
    let (code, out, err) = foreman(&[
        "table",
        "walk",
        CODE_CHANGE,
        "--given",
        "touches_ui=maybe",
        "--set",
        "risk=low",
        "--fail",
        "nope=1",
        "--reject",
        "confirm=1",
    ]);
    assert_eq!(code, Some(2), "{out}{err}");
    assert!(out.is_empty(), "{out}");
    for want in [
        "--given touches_ui：宣告成 bool",
        "--set risk：它是開工作時給的",
        "少給 changed_lines",
        "--fail nope：表裡沒有這一格",
        "--reject confirm：只能點關卡",
    ] {
        assert!(err.contains(want), "要說「{want}」\n{err}");
    }
    assert_eq!(err.lines().count(), 5, "一筆一行\n{err}");
}

#[test]
fn a_bad_table_prints_the_same_as_table_check_and_exits_1() {
    let dir = Path::new(env!("CARGO_TARGET_TMPDIR")).join("walk_bad_table");
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("table.toml");
    std::fs::write(
        &path,
        "format = 1\nname = \"t\"\ntitle = \"示範\"\n[[step]]\nid = \"a\"\nkind = \"human\"\n",
    )
    .unwrap();
    let path = path.to_str().unwrap();
    let (code, out, err) = foreman(&["table", "walk", path]);
    assert_eq!(code, Some(1), "{out}{err}");
    let (check_code, check_out, _) = foreman(&["table", "check", path]);
    assert_eq!(check_code, Some(1));
    assert!(out.starts_with("不合格，"), "{out}");
    assert_eq!(out, check_out);
}

#[test]
fn output_into_a_closed_pipe_does_not_crash() {
    // 讀的那一頭先關掉（像 `| head -1`）：寫不出去不能當掉，結束碼照走一遍的結果。
    let args = code_change(&[]);
    let mut child = Command::new(env!("CARGO_BIN_EXE_foreman"))
        .args(&args)
        .current_dir(root())
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped())
        .spawn()
        .unwrap();
    drop(child.stdout.take());
    let out = child.wait_with_output().unwrap();
    let err = String::from_utf8_lossy(&out.stderr);
    assert_eq!(out.status.code(), Some(0), "{err}");
    assert!(!err.contains("panicked"), "{err}");
}

/// 凍結再讀回 `code-change`，跟指令走的是同一份。
fn code_change_table() -> Table {
    let path = root().join(CODE_CHANGE);
    let text = std::fs::read_to_string(&path).unwrap();
    let dir = path.parent().unwrap().to_path_buf();
    let (snap, _) = snapshot::freeze(&text, &|rel| read_under(&dir, rel)).unwrap();
    snapshot::thaw(&snap.fingerprint, snap.body.as_bytes())
        .unwrap()
        .table
}

fn legal_script() -> Script {
    let mut script = Script::default();
    script.given.insert("touches_ui".into(), Value::Bool(false));
    script.given.insert("risk".into(), Value::Str("low".into()));
    script.set.insert("changed_lines".into(), Value::Int(30));
    script
}

#[test]
fn a_report_that_does_not_match_the_table_is_out_of_step() {
    // 繞過驗參數：少了 collect 該交的 changed_lines，decide 會把它當沒做完。不能假裝走完。
    let table = code_change_table();
    let mut script = legal_script();
    script.set.clear();
    let mut lines = Vec::new();
    let ended = walk(&table, &script, step_limit(&table, &script), &mut |l| {
        lines.push(l.to_string())
    });
    let Ended::OutOfStep { why } = ended else {
        panic!("要回程式自己對不上，回的是 {ended:?}\n{}", lines.join("\n"));
    };
    assert!(why.contains("changed_lines"), "{why}");
    assert!(
        !lines.iter().any(|l| l.starts_with("結束：")),
        "不能印結束\n{}",
        lines.join("\n")
    );
}

#[test]
fn hitting_the_step_limit_stops_instead_of_running_forever() {
    let table = code_change_table();
    let script = legal_script();
    let ended = walk(&table, &script, 3, &mut |_| {});
    assert_eq!(ended, Ended::TooLong { steps: 3 });
}

#[test]
fn the_worst_legal_arguments_stay_within_the_step_limit() {
    // 每個關卡退回 100 次、每個 AI／程式格子不過 100 次：正常的輸入一定在上限內走到停。
    let table = code_change_table();
    let mut script = legal_script();
    for step in &table.steps {
        let target = match step.body {
            Body::Gate { .. } => &mut script.reject,
            Body::Ai { .. } | Body::Program { .. } => &mut script.fail,
            Body::Children { .. } => continue,
        };
        target.insert(step.id.clone(), 100);
    }
    let ended = walk(&table, &script, step_limit(&table, &script), &mut |_| {});
    assert_eq!(ended, Ended::Settled);
    // 只有關卡退回：confirm-ok 退 100 次再核准，走到 approve-merge 再退回實作 100 次，最後核准走完。
    let mut gates_only = legal_script();
    gates_only.reject = script.reject.clone();
    let mut lines = Vec::new();
    let ended = walk(
        &table,
        &gates_only,
        step_limit(&table, &gates_only),
        &mut |l| lines.push(l.to_string()),
    );
    assert_eq!(ended, Ended::Settled);
    // 結束之後還有 approve-mockup、approve-plan 被跳過、次數沒用到的提醒。
    assert!(
        lines.iter().any(|l| l == "結束：走完了"),
        "{}",
        lines.join("\n")
    );
    assert!(
        lines.iter().any(|l| l.contains(
            "第 19 格 approve-merge 退回第 12 格 implement：假的退回（--reject 的第 100 次）"
        )),
        "{}",
        lines.join("\n")
    );
    assert!(
        lines.iter().any(|l| l
            .contains("第 4 格 confirm-ok 退回第 2 格 confirm：假的退回（--reject 的第 100 次）")),
        "{}",
        lines.join("\n")
    );
}

#[test]
fn out_of_step_and_too_long_exit_3_never_0() {
    // 兩道保險擋下時不能被當成走完：對到 3，只有正常停下是 0。
    let why = "x".to_string();
    assert_eq!(exit_code(&Ended::OutOfStep { why }), 3);
    assert_eq!(exit_code(&Ended::TooLong { steps: 9 }), 3);
    assert_eq!(exit_code(&Ended::Settled), 0);
}

#[test]
fn a_hundred_times_is_accepted_and_used_up() {
    // 次數上限 100 收、101 不收（101 在參數錯誤那支）。
    let (code, out, err) = foreman(&code_change(&["--reject", "confirm-ok=100"]));
    assert_eq!(code, Some(0), "{err}");
    assert!(out.contains("假的退回（--reject 的第 100 次）"), "{out}");
    assert!(!out.contains("提醒："), "{out}");
}

#[test]
fn wrong_flags_are_listed_together_with_the_usage() {
    // 旗標寫錯的幾種一次列完，不必改一個跑一次；接著印用法。
    let (code, out, err) = foreman(&["table", "walk", "--bogus", "a=1", "--fail", "plan", "--set"]);
    assert_eq!(code, Some(2), "{out}{err}");
    assert!(out.is_empty(), "{out}");
    let head: Vec<&str> = err.lines().take(4).collect();
    assert_eq!(
        head,
        [
            "沒給步驟表",
            "不認得的旗標 --bogus",
            "--fail 要寫成 名字=值，收到「plan」",
            "--set 後面要接 名字=值",
        ],
        "{err}"
    );
    assert_eq!(err.lines().nth(4), Some("用法："), "{err}");
}

#[test]
fn a_flag_without_its_value_does_not_swallow_the_next_flag() {
    // --fail 後面直接接 --given：只報 --fail 缺值，--given risk=low 照常讀，不會被當成第二份表。
    let (code, out, err) = foreman(&code_change(&["--fail", "--given", "risk=high"]));
    assert_eq!(code, Some(2), "{out}{err}");
    let head: Vec<&str> = err.lines().take_while(|l| *l != "用法：").collect();
    assert_eq!(head, ["--fail 後面要接 名字=值"], "{err}");
}
