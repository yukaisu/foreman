//! `foreman table check` 整支跑起來：印什麼、結束碼是幾。
//!
//! 邊界：真的起編好的執行檔。合格的輸入是 repo 裡真的範例表；不合格的表是這裡寫進暫存資料夾的假表。
//! 預期的格子 id 由這支自己用 `parse` 從範例算，不抄在這裡。
//! 保護不到：每一條查錯規則本身（`crates/foreman-core/tests/table_problems.rs`）；
//! 合格時每格那一行後半的中文描述（條件、退回、子工作）只驗了幾個樣本，沒有逐格逐字驗。
#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::path::{Path, PathBuf};
use std::process::{Command, Output};

fn foreman(args: &[&str]) -> (Option<i32>, String, String) {
    let Output {
        status,
        stdout,
        stderr,
    } = Command::new(env!("CARGO_BIN_EXE_foreman"))
        .args(args)
        .output()
        .unwrap();
    (
        status.code(),
        String::from_utf8(stdout).unwrap(),
        String::from_utf8(stderr).unwrap(),
    )
}

fn examples() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples/tables")
}

/// 在這支測試自己的暫存資料夾寫一份表，回它的路徑。開頭先清掉上一輪留下的。
fn scratch(test: &str, text: &str) -> String {
    let dir = Path::new(env!("CARGO_TARGET_TMPDIR")).join(test);
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("a.md"), "示範").unwrap();
    let path = dir.join("table.toml");
    std::fs::write(&path, text).unwrap();
    path.to_str().unwrap().to_string()
}

const HEAD: &str = "format = 1\nname = \"t\"\ntitle = \"示範\"\n";

#[test]
fn valid_examples_list_every_step_in_order_and_exit_0() {
    for name in ["code-change.toml", "umbrella.toml"] {
        let path = examples().join(name);
        let table = foreman_core::table::parse(&std::fs::read_to_string(&path).unwrap()).unwrap();
        let (code, out, _) = foreman(&["table", "check", path.to_str().unwrap()]);
        assert_eq!(code, Some(0), "{name}：{out}");
        let lines: Vec<&str> = out.lines().collect();
        assert!(
            lines[0].starts_with(&format!(
                "合格：{}（格式 1），共 {} 格",
                table.name,
                table.steps.len()
            )),
            "{out}"
        );
        assert!(
            table.steps.len() >= 4,
            "{name} 只有 {} 格，不對勁",
            table.steps.len()
        );
        for (i, step) in table.steps.iter().enumerate() {
            let row: Vec<&str> = lines[i + 1].split_whitespace().collect();
            assert_eq!(
                row[..2],
                [(i + 1).to_string().as_str(), step.id.as_str()],
                "{out}"
            );
        }
    }
}

#[test]
fn actions_without_a_program_yet_are_a_reminder_not_a_failure() {
    let path = examples().join("code-change.toml");
    let (code, out, _) = foreman(&["table", "check", path.to_str().unwrap()]);
    assert_eq!(code, Some(0), "{out}");
    let reminder = out.lines().last().unwrap();
    assert!(
        reminder.starts_with("提醒：") && reminder.contains("open-pr"),
        "{out}"
    );
}

#[test]
fn step_lines_say_what_happens_and_only_unbuilt_actions_are_reminded() {
    // p 用的動作已經有程式（不該被提醒）；g 沒寫 reject_to，條件的值裡有引號。
    let text = format!(
        "{HEAD}[facts.s]\ntype = \"string\"\ngiven = true\n\
         [[step]]\nid = \"p\"\nkind = \"program\"\naction = \"fake-external\"\n\
         [[step]]\nid = \"g\"\nkind = \"gate\"\ntitle = \"核准\"\n\
         when = [{{ fact = \"s\", op = \"ne\", value = 'say \"hi\"' }}]\n"
    );
    let (code, out, _) = foreman(&["table", "check", &scratch("lines", &text)]);
    assert_eq!(code, Some(0), "{out}");
    let lines: Vec<&str> = out.lines().collect();
    assert_eq!(lines.len(), 3, "只該有標題與兩格，不該有提醒：\n{out}");
    assert!(lines[1].ends_with("動作 fake-external"), "{out}");
    let gate = r#"s 不是 "say \"hi\"" 才停；「核准」；退回 → 取消這件工作"#;
    assert!(lines[2].ends_with(gate), "{out}");
}

#[test]
fn broken_table_lists_each_problem_and_exits_1() {
    let text = format!(
        "{HEAD}[[step]]\nid = \"a\"\nkind = \"ai\"\nprompt = \"a.md\"\non_fail = {{ back_to = \"plna\", max = 3 }}\n\
         [[step]]\nid = \"g\"\nkind = \"gate\"\ntitle = \"核准\"\nreject_to = \"nowhere\"\n"
    );
    let (code, out, _) = foreman(&["table", "check", &scratch("broken", &text)]);
    assert_eq!(code, Some(1), "{out}");
    let lines: Vec<&str> = out.lines().collect();
    assert_eq!(lines.len(), 3, "{out}");
    assert_eq!(lines[0], "不合格，2 處：");
    assert!(
        lines[1].starts_with("- 第 1 格 a〔BackToUnknown〕"),
        "{out}"
    );
    assert!(
        lines[2].starts_with("- 第 2 格 g〔RejectToUnknown〕"),
        "{out}"
    );
}

#[test]
fn prompt_file_is_looked_up_next_to_the_table() {
    // a.md 在表旁邊（scratch 會建），b.md 不在：只該報 b.md 那一格。
    let text = format!(
        "{HEAD}[[step]]\nid = \"a\"\nkind = \"ai\"\nprompt = \"a.md\"\n\
         [[step]]\nid = \"b\"\nkind = \"ai\"\nprompt = \"b.md\"\n"
    );
    let (code, out, _) = foreman(&["table", "check", &scratch("missing-file", &text)]);
    assert_eq!(code, Some(1), "{out}");
    let lines: Vec<&str> = out.lines().collect();
    assert_eq!(lines.len(), 2, "{out}");
    assert!(lines[1].starts_with("- 第 2 格 b〔MissingFile〕"), "{out}");
}

#[cfg(unix)] // 不是 UTF-8 的檔名只有這類系統建得出來；CI 與開發機都是 Linux
#[test]
fn table_whose_file_name_is_not_utf8_is_still_read() {
    use std::os::unix::ffi::OsStrExt;
    let dir = Path::new(&scratch("odd-name", HEAD))
        .parent()
        .unwrap()
        .to_path_buf();
    let path = dir.join(std::ffi::OsStr::from_bytes(b"t\xff.toml"));
    let text = format!("{HEAD}[[step]]\nid = \"a\"\nkind = \"ai\"\nprompt = \"a.md\"\n");
    std::fs::write(&path, text).unwrap();
    let out = Command::new(env!("CARGO_BIN_EXE_foreman"))
        .arg("table")
        .arg("check")
        .arg(&path)
        .output()
        .unwrap();
    assert_eq!(
        out.status.code(),
        Some(0),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
}

#[test]
fn unreadable_file_and_wrong_usage_exit_2() {
    let missing = scratch("unreadable", HEAD).replace("table.toml", "no-such.toml");
    let cases: [&[&str]; 6] = [
        &["table", "check", &missing],
        &["table", "check", ""],
        &["table", "check"],
        &["table"],
        &["table", "walk", "x.toml"],
        &[],
    ];
    for args in cases {
        let (code, out, err) = foreman(args);
        assert_eq!(code, Some(2), "{args:?}：{out}{err}");
        assert!(
            out.is_empty() && !err.is_empty(),
            "{args:?}：說明要印在 stderr\n{out}{err}"
        );
    }
}

#[test]
fn output_into_a_closed_pipe_still_exits_with_the_check_result() {
    // 讀的那一頭先關掉（像 `| head -1` 讀完第一行就走），指令寫不出去：不能當掉，結束碼照查表的結果。
    // 關掉是在指令起來之後、它開始印之前做的；萬一它先印完了，這支會照樣綠（測不到），不會誤紅。
    let bad = scratch(
        "closed_pipe",
        &format!("{HEAD}[[step]]\nid = \"a\"\nkind = \"human\"\n"),
    );
    let good = examples().join("code-change.toml");
    for (path, expected) in [(good.to_str().unwrap(), 0), (bad.as_str(), 1)] {
        let mut child = Command::new(env!("CARGO_BIN_EXE_foreman"))
            .args(["table", "check", path])
            .stdout(std::process::Stdio::piped())
            .stderr(std::process::Stdio::piped())
            .spawn()
            .unwrap();
        drop(child.stdout.take());
        let out = child.wait_with_output().unwrap();
        let err = String::from_utf8_lossy(&out.stderr);
        assert_eq!(out.status.code(), Some(expected), "{path}：{err}");
        assert!(!err.contains("panicked"), "{path}：{err}");
    }
}
