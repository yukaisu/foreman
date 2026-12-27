//! `foreman table check` 整支跑起來：印什麼、結束碼是幾。
//!
//! 邊界：真的起編好的執行檔。合格的輸入是 repo 裡真的範例表；不合格的表是這裡寫進暫存資料夾的假表。
//! 預期的格子 id 由這支自己用 `parse` 從範例算，不抄在這裡。
//! 表裡寫的檔拿不到的那幾支，在暫存資料夾真的建連結、用外部指令 `mkfifo` 建具名管道，只在 Unix 跑
//! （CI 與開發機都是 Linux）；起執行檔時設 5 秒上限，讀到會一直等的檔時測試失敗、不會卡住。
//! 保護不到：每一條查錯規則本身（`crates/foreman-core/tests/table_problems.rs`）；
//! 合格時每格那一行後半的中文描述（條件、退回、子工作）只驗了幾個樣本，沒有逐格逐字驗；
//! 「沒有權限」讀不到的檔沒有測試（用 root 跑會讀得到），它跟其他讀不到的情況走同一條路；
//! 硬連結指到外面的檔刻意不擋，所以也沒有測試。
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
fn format_two_example_shows_what_each_gate_asks_and_its_progress() {
    let path = examples().join("next/demo-gates.toml");
    let (code, out, _) = foreman(&["table", "check", path.to_str().unwrap()]);
    assert_eq!(code, Some(0), "{out}");
    let lines: Vec<&str> = out.lines().collect();
    assert!(
        lines[0].starts_with("合格：demo-gates（格式 2），共 3 格"),
        "{out}"
    );
    assert!(lines[1].contains("問你 confirm_direction"), "{out}");
    assert!(lines[1].contains("進度段 plan"), "{out}");
    assert!(lines[3].contains("問你 merge"), "{out}");
}

/// 准派小幫手的格子印最多幾個；沒准的不印。
#[test]
fn a_step_that_may_send_helpers_says_how_many() {
    let dir = Path::new(env!("CARGO_TARGET_TMPDIR")).join("cli-table-helpers");
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("a.md"), "做").unwrap();
    let path = dir.join("t.toml");
    let step = |id: &str| format!("[[step]]\nid = \"{id}\"\nkind = \"ai\"\nprompt = \"a.md\"\n");
    let text = format!(
        "format = 13\nname = \"t\"\ntitle = \"x\"\n{}helpers = 4\n{}",
        step("a"),
        step("b")
    );
    std::fs::write(&path, text).unwrap();
    let (code, out, _) = foreman(&["table", "check", path.to_str().unwrap()]);
    assert_eq!(code, Some(0), "{out}");
    let lines: Vec<&str> = out.lines().collect();
    assert!(lines[1].contains("小幫手最多 4 個"), "{out}");
    assert!(!lines[2].contains("小幫手"), "{out}");
}

/// 會換人審的格子印退回幾次就換；沒寫的不印。
#[test]
fn a_review_that_changes_reviewer_says_when() {
    for (file, id, says) in [
        (
            "code-change.toml",
            "plan-review",
            Some("退回滿 4 次換一段新對話"),
        ),
        (
            "code-change.toml",
            "code-review",
            Some("退回滿 6 次換一段新對話"),
        ),
        (
            "small-fix.toml",
            "code-review",
            Some("退回滿 6 次換一段新對話"),
        ),
        ("small-fix.toml", "shots", None),
    ] {
        let path = examples().join("../../tables").join(file);
        let (code, out, _) = foreman(&["table", "check", path.to_str().unwrap()]);
        assert_eq!(code, Some(0), "{out}");
        let line = out
            .lines()
            .find(|l| l.contains(&format!("  {id} ")))
            .unwrap();
        assert_eq!(line.contains("換一段新對話"), says.is_some(), "{line}");
        assert!(says.is_none_or(|s| line.contains(s)), "{line}");
    }
}

/// 格式 4 的示範表：四個新欄位各印一句，看得出這一格交什麼、讀什麼、改的檔留不留、挑哪些檢查。
#[test]
fn format_four_example_shows_what_each_step_gives_reads_and_picks() {
    let path = examples().join("format4-demo.toml");
    let (code, out, _) = foreman(&["table", "check", path.to_str().unwrap()]);
    assert_eq!(code, Some(0), "{out}");
    let lines: Vec<&str> = out.lines().collect();
    // 第 1 格是開資料夾、第 5 格開分支、第 7 格取回（標了改的檔要留的那格後面要緊接取回）。
    assert!(lines[1].contains("動作 open-workspace"), "{out}");
    assert!(lines[2].contains("交 plan、mockup"), "{out}");
    assert!(lines[3].contains("查 plan 交的"), "{out}");
    assert!(lines[4].contains("讀 plan 交的"), "{out}");
    assert!(lines[5].contains("動作 open-branch"), "{out}");
    assert!(
        lines[6].contains("讀 plan、plan-review 交的；改的檔要留"),
        "{out}"
    );
    assert!(lines[7].contains("動作 collect-changes"), "{out}");
    assert!(
        lines[8].contains(
            "改到 web/ 就跑 web；改到 crates/、Cargo.lock 就跑 rust；這幾條不照做，看專案登記的；"
        ),
        "{out}"
    );
}

#[test]
fn valid_examples_list_every_step_in_order_and_exit_0() {
    for (name, format) in [("code-change.toml", 5), ("umbrella.toml", 1)] {
        let path = examples().join(name);
        let table = foreman_core::table::parse(&std::fs::read_to_string(&path).unwrap()).unwrap();
        let (code, out, _) = foreman(&["table", "check", path.to_str().unwrap()]);
        assert_eq!(code, Some(0), "{name}：{out}");
        let lines: Vec<&str> = out.lines().collect();
        assert!(
            lines[0].starts_with(&format!(
                "合格：{}（格式 {format}），共 {} 格",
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
        if name == "code-change.toml" {
            // 格式 5 的 on_conflict 印在合併那格。
            assert!(
                out.lines().any(|l| l.contains(" merge ")
                    && l.contains("跟主分支衝突 → 退回 implement，最多 2 次")),
                "{out}"
            );
        }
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

/// 範例表用到的動作現在都有程式（跑檢查、GitHub 那幾格都接上了），查表不再多印「提醒：」那行。
/// 名單上只有名字的動作（`ready` 是 false）會列成提醒、不算錯：現在名單裡沒有這種動作，加了再在這裡補一例。
#[test]
fn every_action_of_the_example_has_a_program_so_there_is_no_reminder() {
    let path = examples().join("code-change.toml");
    let (code, out, _) = foreman(&["table", "check", path.to_str().unwrap()]);
    assert_eq!(code, Some(0), "{out}");
    assert!(!out.contains("提醒："), "{out}");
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

/// 一份只有一格 AI 的表，提示詞寫 `prompt`。
fn one_prompt(prompt: &str) -> String {
    format!("{HEAD}[[step]]\nid = \"a\"\nkind = \"ai\"\nprompt = \"{prompt}\"\n")
}

/// 起執行檔查一份表，最多等 5 秒：讀到具名管道這類會一直等的檔時，測試要失敗，不能卡住。
fn check_within_5s(dir: &Path, table: &str) -> (Option<i32>, String) {
    let mut child = Command::new(env!("CARGO_BIN_EXE_foreman"))
        .current_dir(dir)
        .args(["table", "check", table])
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped())
        .spawn()
        .unwrap();
    let start = std::time::Instant::now();
    while child.try_wait().unwrap().is_none() {
        if start.elapsed() > std::time::Duration::from_secs(5) {
            let _ = child.kill();
            panic!("查 {table} 超過 5 秒還沒結束");
        }
        std::thread::sleep(std::time::Duration::from_millis(20));
    }
    let out = child.wait_with_output().unwrap();
    (out.status.code(), String::from_utf8(out.stdout).unwrap())
}

/// 表的資料夾 `<測試>/tables/`，旁邊另有一個資料夾 `<測試>/elsewhere/`（表的資料夾外面）。
/// 兩邊各放一個文字檔，回（表的資料夾, 外面的資料夾）。
fn inside_and_outside(test: &str) -> (PathBuf, PathBuf) {
    let base = Path::new(env!("CARGO_TARGET_TMPDIR")).join(test);
    let _ = std::fs::remove_dir_all(&base);
    let (tables, elsewhere) = (base.join("tables"), base.join("elsewhere"));
    std::fs::create_dir_all(tables.join("prompts")).unwrap();
    std::fs::create_dir_all(&elsewhere).unwrap();
    std::fs::write(tables.join("prompts/real.md"), "裡面的提示詞").unwrap();
    std::fs::write(elsewhere.join("secret.md"), "外面的檔").unwrap();
    (tables, elsewhere)
}

#[cfg(unix)] // 建連結與具名管道用的是這類系統的做法；CI 與開發機都是 Linux
#[test]
fn files_the_table_cannot_take_are_named_each_their_own_way() {
    use std::os::unix::fs::symlink;
    let (tables, elsewhere) = inside_and_outside("file-kinds");
    symlink(elsewhere.join("secret.md"), tables.join("out.md")).unwrap();
    symlink(&elsewhere, tables.join("outdir")).unwrap();
    std::fs::write(tables.join("binary.md"), [0xff, 0xfe, 0x00]).unwrap();
    std::fs::create_dir(tables.join("folder.md")).unwrap();
    let made = Command::new("mkfifo")
        .arg(tables.join("pipe.md"))
        .status()
        .unwrap();
    assert!(made.success(), "mkfifo 建不出具名管道");
    // 每一列：表裡寫的提示詞、預期的代號。
    let cases = [
        ("out.md", "FileOutside"),
        ("outdir/secret.md", "FileOutside"),
        ("binary.md", "FileNotText"),
        ("folder.md", "FileUnreadable"),
        ("pipe.md", "FileUnreadable"),
    ];
    for (prompt, code_name) in cases {
        std::fs::write(tables.join("table.toml"), one_prompt(prompt)).unwrap();
        let (code, out) = check_within_5s(&tables, "table.toml");
        assert_eq!(code, Some(1), "{prompt}：{out}");
        let lines: Vec<&str> = out.lines().collect();
        assert_eq!(lines.len(), 2, "{prompt}：{out}");
        let expected = format!("- 第 1 格 a〔{code_name}〕");
        assert!(lines[1].starts_with(&expected), "{prompt}：{out}");
    }
}

#[test]
fn first_line_names_how_many_files_went_in_and_the_fingerprint() {
    let path = scratch("fingerprint", &one_prompt("a.md"));
    let first_line = || {
        let (code, out, _) = foreman(&["table", "check", &path]);
        assert_eq!(code, Some(0), "{out}");
        out.lines().next().unwrap().to_string()
    };
    let line = first_line();
    let (head, short) = line.split_at(line.len() - 12);
    assert_eq!(
        head, "合格：t（格式 1），共 1 格；收進 1 個檔，指紋 ",
        "{line}"
    );
    assert!(
        short
            .bytes()
            .all(|b| b.is_ascii_hexdigit() && !b.is_ascii_uppercase()),
        "{line}"
    );
    assert_eq!(first_line(), line, "同一份表跑兩次要一樣");
    let prompt = Path::new(&path).with_file_name("a.md");
    std::fs::write(prompt, "示範！").unwrap();
    assert_ne!(first_line(), line, "提示詞改了一個字，指紋要變");
}

#[cfg(unix)]
#[test]
fn link_to_a_file_inside_the_table_folder_is_fine() {
    use std::os::unix::fs::symlink;
    let (tables, _) = inside_and_outside("link-inside");
    symlink("prompts/real.md", tables.join("near.md")).unwrap();
    std::fs::write(tables.join("table.toml"), one_prompt("near.md")).unwrap();
    // 用不帶資料夾的檔名跑：表就在現在的資料夾，也要找得到它真正的位置。
    let (code, out) = check_within_5s(&tables, "table.toml");
    assert_eq!(code, Some(0), "{out}");
    let (code, out) = check_within_5s(Path::new("/"), tables.join("table.toml").to_str().unwrap());
    assert_eq!(code, Some(0), "{out}");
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
        &["table", "nope", "x.toml"],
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
