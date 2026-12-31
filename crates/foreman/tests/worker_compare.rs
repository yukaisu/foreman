//! AI 說「過」時，工人拿它交的改檔清單（「做了什麼、改了哪些檔」）對自己取回的清單：
//! 上半是對照本身的每一條規則（`compare.rs` 檔頭 1～7），下半是工人整段流程：對上照舊過；
//! 對不上、或結果表讀不懂時接回同一段對話補正一輪，補正後對上算過，還是對不上、補正那輪說不過、沒交就結束各有一列；補正那輪被砍不寫結果，
//! 重派後題目請 AI 把前面幾次改的也列進來。
//!
//! 邊界：上半直接叫 `compare`／`judge`，清單是手組的；下半 AI 是一小段 `/bin/sh`（照題目是不是補正那一句決定演哪一輪），
//! 派工單是測試手寫的，工人程式、檔、訊號、時間都是真的。另有一列用真的假 AI（`foreman fake-ai`）走 `fake: files`。
//! 用 git 取回時「AI 列了被 .gitignore 略過的檔」上下半各一列（下半的控制程式那份照 tests/workspace_common 造）。
//! 保護不到：控制程式怎麼填 `check_files`、`retried`（tests/watch_tick.rs）；Claude Code 交的表格（tests/worker_claude.rs）。
#![allow(clippy::unwrap_used, clippy::expect_used)]

mod worker_common;
mod workspace_common;

use foreman::worker::collect::{Collected, Counts, GotRow};
use foreman::worker::compare::{MAX_GAPS, compare, judge};
use foreman::worker::message::{
    BEAT_FILE, Change, ChatLine, CollectKind, FilesCheck, FilesSaid, Finish, Order, Outcome,
    SaidFile, Verdict, chat_uuid, read_beat, read_finish, read_heard, write_order, write_say,
};
use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use worker_common::{fake_ai, order, ready_script, run_worker, sh, temp_dir};

// ---- 上半：對照的規則 ----

const AI_DIR: &str = "/srv/work/j7";
const GIVEN: &str = "/home/me/work/./j7";

fn got(rows: &[(&str, Change)]) -> Collected {
    Collected {
        counts: Counts::default(),
        rows: rows
            .iter()
            .map(|(p, c)| GotRow {
                path: (*p).to_string(),
                not_utf8: false,
                change: *c,
            })
            .collect(),
        ai_dir: PathBuf::from(AI_DIR),
        ai_dir_given: PathBuf::from(GIVEN),
        ignored: BTreeSet::new(),
    }
}

fn said(files: &[(&str, Change)], bulk: &[&str]) -> FilesSaid {
    FilesSaid {
        did: "改了幾個檔".to_string(),
        files: files
            .iter()
            .map(|(p, c)| SaidFile {
                path: (*p).to_string(),
                change: *c,
            })
            .collect(),
        bulk_dirs: bulk.iter().map(|b| (*b).to_string()).collect(),
    }
}

use Change::{Added, Deleted, Modified};

/// 全對：算對上。
#[test]
fn all_listed_matches() {
    let c = compare(
        &said(
            &[
                ("a.txt", Added),
                ("src/b.rs", Modified),
                ("old.txt", Deleted),
            ],
            &[],
        ),
        &got(&[
            ("a.txt", Added),
            ("old.txt", Deleted),
            ("src/b.rs", Modified),
        ]),
    );
    assert_eq!(c.verdict, Verdict::Matched, "{c:?}");
    assert_eq!(c.gap_count, 0);
    assert_eq!(c.rounds, 1);
}

/// 規則 3：說了、清單沒有（多報）。說新增或改過是「實際內容沒變」，說刪掉是「實際沒有這個改動」。
#[test]
fn said_but_not_changed_is_a_gap() {
    let c = compare(
        &said(
            &[
                ("README.md", Modified),
                ("gone.txt", Deleted),
                ("new.txt", Added),
            ],
            &[],
        ),
        &got(&[]),
    );
    assert_eq!(c.verdict, Verdict::Gaps);
    assert_eq!(
        c.gaps,
        // 照路徑的位元組排序：大寫在小寫前面。
        vec![
            "說改過 README.md，實際內容沒變",
            "說刪掉 gone.txt，實際沒有這個改動",
            "說新增 new.txt，實際內容沒變",
        ]
    );
}

/// 規則 3：說了、清單沒有，而且是被 `.gitignore` 略過的（用 git 取回時工人先查好放進 `ignored`）：
/// 寫帶不走、請它改 `.gitignore` 或別列，不寫「實際內容沒變」。
#[test]
fn listing_an_ignored_file_says_it_cannot_be_carried() {
    let mut g = got(&[("a.txt", Added)]);
    g.ignored.insert("target/out.bin".to_string());
    let c = compare(
        &said(&[("a.txt", Added), ("target/out.bin", Added)], &[]),
        &g,
    );
    assert_eq!(c.verdict, Verdict::Gaps, "{c:?}");
    assert_eq!(
        c.gaps,
        vec!["target/out.bin 被 .gitignore 略過、帶不走：要帶走就改 .gitignore，不用帶走就別列"]
    );
}

/// 規則 5：清單有、沒說（漏報）。
#[test]
fn changed_but_not_listed_is_a_gap() {
    let c = compare(
        &said(&[("a.txt", Added)], &[]),
        &got(&[("a.txt", Added), ("notes.txt", Added), ("x.txt", Deleted)]),
    );
    assert_eq!(c.verdict, Verdict::Gaps);
    assert_eq!(
        c.gaps,
        vec!["新增了 notes.txt，沒列出來", "刪掉了 x.txt，沒列出來"]
    );
}

/// 規則 4：兩邊都有、種類不同。
#[test]
fn different_kind_is_a_gap() {
    let c = compare(
        &said(&[("a.txt", Added)], &[]),
        &got(&[("a.txt", Modified)]),
    );
    assert_eq!(c.gaps, vec!["a.txt 說是新增，實際是改過"]);
}

/// 規則 5：`bulk_dirs` 底下的不必一個個列；照路徑段比，`build/` 不蓋 `build2/`。
#[test]
fn bulk_dirs_cover_by_whole_segments() {
    let c = compare(
        &said(&[("a.txt", Added)], &["build/", "./cache"]),
        &got(&[
            ("a.txt", Added),
            ("build/out/x.o", Added),
            ("build2/y.o", Added),
            ("cache/z", Modified),
        ]),
    );
    assert_eq!(c.gaps, vec!["新增了 build2/y.o，沒列出來"]);
    assert_eq!(c.bulk_covered, vec!["build/out/x.o", "cache/z"]);
    assert!(c.bulk_unused.is_empty());
}

/// 規則 6：`bulk_dirs` 底下沒有改動只記、不算對不上。
#[test]
fn unused_bulk_dir_is_only_noted() {
    let c = compare(
        &said(&[("a.txt", Added)], &["target/"]),
        &got(&[("a.txt", Added)]),
    );
    assert_eq!(c.verdict, Verdict::Matched, "{c:?}");
    assert_eq!(c.bulk_unused, vec!["target/"]);
}

/// 規則 1：`bulk_dirs` 寫整個資料夾（各種寫法）算對不上。
#[test]
fn whole_dir_as_bulk_is_a_gap() {
    for whole in ["./", ".", "/srv/work/j7/", "/home/me/work/j7"] {
        let c = compare(
            &said(&[("a.txt", Added)], &[whole]),
            &got(&[("a.txt", Added)]),
        );
        assert_eq!(c.verdict, Verdict::Gaps, "{whole}：{c:?}");
        assert_eq!(
            c.gaps,
            vec![format!(
                "不能把整個資料夾當成整批產生的（bulk_dirs 寫了「{whole}」）"
            )],
            "{whole}"
        );
        assert!(c.bulk_covered.is_empty(), "{whole}");
    }
}

/// 規則 1：資料夾外、`..`、任一層 `.git` 底下的路徑看不到實際有沒有改，記「對不了」、不算對不上。
#[test]
fn outside_and_git_paths_are_unverifiable() {
    let outside = [
        "/etc/hosts",
        "../other/x",
        "a/../../b",
        ".git/config",
        "sub/.git/HEAD",
    ];
    let files: Vec<(&str, Change)> = outside.iter().map(|p| (*p, Modified)).collect();
    let c = compare(&said(&files, &[]), &got(&[]));
    assert_eq!(c.verdict, Verdict::Matched, "{c:?}");
    assert_eq!(c.unverifiable, outside.to_vec());
}

/// 規則 1：最上層的 `foreman-to-user/`、`foreman-from-user/` 不取回（不進提交），列了記「對不了」；
/// 不在最上層的同名資料夾照常對。
#[test]
fn the_two_hand_over_folders_are_unverifiable_only_at_the_top() {
    let top = [
        "foreman-to-user/report.md",
        "foreman-from-user/mockups/a.png",
    ];
    let mut files: Vec<(&str, Change)> = top.iter().map(|p| (*p, Added)).collect();
    files.push(("sub/foreman-to-user/x.md", Added));
    let c = compare(&said(&files, &[]), &got(&[]));
    assert_eq!(c.verdict, Verdict::Gaps, "不在最上層的照常對：{c:?}");
    assert_eq!(c.unverifiable, top.to_vec());
    let c = compare(
        &said(&files, &[]),
        &got(&[("sub/foreman-to-user/x.md", Added)]),
    );
    assert_eq!(c.verdict, Verdict::Matched, "{c:?}");
}

/// 規則 1：`./` 開頭、連續的 `/`、AI 資料夾底下的絕對路徑（轉過的或派工單原寫法）都整理成同一個。
#[test]
fn paths_are_tidied_before_compare() {
    let c = compare(
        &said(
            &[
                ("./a.txt", Added),
                ("src//b.rs", Modified),
                ("/srv/work/j7/c.txt", Added),
                ("/home/me/work/j7/d.txt", Deleted),
            ],
            &[],
        ),
        &got(&[
            ("a.txt", Added),
            ("c.txt", Added),
            ("d.txt", Deleted),
            ("src/b.rs", Modified),
        ]),
    );
    assert_eq!(c.verdict, Verdict::Matched, "{c:?}");
    assert!(c.unverifiable.is_empty());
}

/// 規則 2：同一路徑列兩次，種類一樣當一筆；不一樣算一處對不上。
#[test]
fn listed_twice() {
    let c = compare(
        &said(&[("a.txt", Added), ("./a.txt", Added)], &[]),
        &got(&[("a.txt", Added)]),
    );
    assert_eq!(c.verdict, Verdict::Matched, "{c:?}");

    let c = compare(
        &said(&[("a.txt", Added), ("a.txt", Modified)], &[]),
        &got(&[("a.txt", Added)]),
    );
    assert_eq!(c.gaps, vec!["同一個檔 a.txt 列了兩種（新增、改過）"]);
}

/// 規則 1：取回的清單上路徑不是 UTF-8 的，AI 寫不出一樣的路徑：沒被說到時記「對不了」、不算漏報。
#[test]
fn not_utf8_rows_are_unverifiable() {
    let mut g = got(&[("a.txt", Added)]);
    g.rows.push(GotRow {
        path: "b\u{fffd}.txt".to_string(),
        not_utf8: true,
        change: Added,
    });
    let c = compare(&said(&[("a.txt", Added)], &[]), &g);
    assert_eq!(c.verdict, Verdict::Matched, "{c:?}");
    assert_eq!(c.unverifiable, vec!["b\u{fffd}.txt"]);
}

/// 規則 7：照路徑排序，最多列 20 條，多的寫「還有 N 處」；總數另記。
#[test]
fn many_gaps_are_capped() {
    let names: Vec<String> = (0..25).rev().map(|i| format!("f{i:02}.txt")).collect();
    let rows: Vec<(&str, Change)> = names.iter().map(|n| (n.as_str(), Added)).collect();
    let c = compare(&said(&[], &[]), &got(&rows));
    assert_eq!(c.gap_count, 25);
    assert_eq!(c.gaps.len(), MAX_GAPS + 1);
    assert_eq!(c.gaps[0], "新增了 f00.txt，沒列出來");
    assert_eq!(c.gaps[MAX_GAPS - 1], "新增了 f19.txt，沒列出來");
    assert_eq!(c.gaps[MAX_GAPS], "還有 5 處");
    assert_eq!(c.why, "改檔清單對不上 25 處");
}

/// 只在派工單要對、AI 說過、有交清單時才對。
#[test]
fn judge_only_checks_passed_with_a_list() {
    let s = said(&[], &[]);
    let g = got(&[("a.txt", Added)]);
    let passed = Outcome::Passed { children: None };
    let failed = Outcome::Failed {
        reason: "沒過".to_string(),
    };
    assert_eq!(judge(&passed, Some(&s), true, &g).verdict, Verdict::Gaps);
    for (outcome, said, check) in [
        (&passed, Some(&s), false),
        (&failed, Some(&s), true),
        (&passed, None, true),
    ] {
        assert_eq!(
            judge(outcome, said, check, &g).verdict,
            Verdict::NotChecked,
            "{outcome:?} {check}"
        );
    }
}

// ---- 下半：工人整段流程 ----

/// 補正那一輪的題目開頭（工人寫的），AI 照它分辨現在是哪一輪。
const FIX_HEAD: &str = "你說這一格過了";
/// 請 AI 重交讀不懂的結果表時，題目的開頭。
const UNREAD_HEAD: &str = "你交的結果讀不懂";

struct Case {
    work: PathBuf,
    runs: PathBuf,
}

fn case(name: &str) -> Case {
    let top = temp_dir(&format!("compare-{name}"));
    let work = top.join("work").join("j7");
    let runs = top.join("runs");
    std::fs::create_dir_all(&work).unwrap();
    std::fs::create_dir_all(&runs).unwrap();
    Case { work, runs }
}

/// 結果行：交「過」與一份改檔清單（`files` 是 JSON 陣列原文）。
fn passed_with(files: &str) -> String {
    format!(
        r#"{{"type":"result","outcome":{{"kind":"passed"}},"files_said":{{"did":"照題目改了檔","files":{files}}}}}"#
    )
}

impl Case {
    /// 執行編號 `run` 的派工單（第 1 格第 1 次進格、要取回、要對清單）。AI 先報對話、讀題目，
    /// 第一輪演 `first`、補正那一輪演 `fix`；每一輪收到的題目照輪次存進執行資料夾的 `prompt-1`、`prompt-2`。
    fn order(&self, run: u64, first: &str, fix: &str) -> (PathBuf, Order) {
        let dir = self.runs.join(format!("j7-r{run}"));
        std::fs::create_dir_all(&dir).unwrap();
        let p = dir.display();
        let script = format!(
            r#"P='{p}'; printf '{{"type":"session","id":"%s"}}\n' "$1"; IFS= read -r line;
case "$line" in
  *{FIX_HEAD}*|*{UNREAD_HEAD}*) printf '%s' "$line" > "$P/prompt-2"; {fix} ;;
  *) printf '%s' "$line" > "$P/prompt-1"; {first} ;;
esac"#
        );
        let mut o = order("請改檔", sh(&script));
        o.run = run;
        o.ai.cwd = Some(self.work.clone());
        o.collect = CollectKind::Copy;
        o.check_files = true;
        write_order(&dir, &o).unwrap();
        (dir, o)
    }
}

/// AI 照 `body` 改完檔、印 `result`，等輸入被關才結束。
fn act(body: &str, result: &str) -> String {
    format!("{body}; echo '{result}'; cat > /dev/null")
}

fn finish(dir: &Path) -> Finish {
    read_finish(dir).unwrap().unwrap()
}

fn check(dir: &Path) -> FilesCheck {
    finish(dir).files_check.unwrap()
}

fn prompt(dir: &Path, round: u32) -> String {
    std::fs::read_to_string(dir.join(format!("prompt-{round}"))).unwrap_or_default()
}

const LIST_A: &str = r#"[{"path":"a.txt","change":"added"}]"#;
const LIST_AB: &str = r#"[{"path":"a.txt","change":"added"},{"path":"b.txt","change":"added"}]"#;

/// 交對：照舊過，結果檔記 AI 的說法與「對上了」，沒有補正那一輪。題目最後那句請 AI 只列這次改的。
#[test]
fn correct_list_passes_in_one_round() {
    let c = case("ok");
    let (dir, _) = c.order(2, &act("echo a > a.txt", &passed_with(LIST_A)), "exit 9");
    let ran = run_worker(&dir);
    assert_eq!(ran.code, Some(0), "{}", ran.stderr);
    let f = finish(&dir);
    assert!(matches!(f.outcome, Outcome::Passed { .. }), "{f:?}");
    assert_eq!(f.files_said.unwrap().files.len(), 1);
    let ck = f.files_check.unwrap();
    assert_eq!((ck.verdict, ck.rounds), (Verdict::Matched, 1), "{ck:?}");
    assert!(prompt(&dir, 1).contains("files 只列收到這段題目之後你改的檔"));
    assert_eq!(prompt(&dir, 2), "");
    assert!(ran.stderr.contains("改檔清單對上了"), "{}", ran.stderr);
}

/// 交錯（漏列 b.txt），補正時交累計清單：過，`rounds = 2`，第一輪差在哪記著；補正的題目逐條寫差在哪。
#[test]
fn fixed_list_passes_in_round_two() {
    let c = case("fixed");
    let (dir, _) = c.order(
        2,
        &act("echo a > a.txt; echo b > b.txt", &passed_with(LIST_A)),
        &act("true", &passed_with(LIST_AB)),
    );
    let ran = run_worker(&dir);
    assert_eq!(ran.code, Some(0), "{}", ran.stderr);
    let f = finish(&dir);
    assert!(matches!(f.outcome, Outcome::Passed { .. }), "{f:?}");
    let ck = f.files_check.unwrap();
    assert_eq!((ck.verdict, ck.rounds), (Verdict::Matched, 2), "{ck:?}");
    assert_eq!(ck.first_gaps, vec!["新增了 b.txt，沒列出來"]);
    assert_eq!(ck.why, "補正後改檔清單對上了");
    let fix = prompt(&dir, 2);
    assert!(fix.contains("對不上（1 處）"), "{fix}");
    assert!(fix.contains("- 新增了 b.txt，沒列出來"), "{fix}");
    assert!(fix.contains("包含你上一輪改的"), "{fix}");
}

/// 印一筆結果，帶 `form`。
fn with_form(list: &str, form: &str) -> String {
    let line = passed_with(list);
    let line = line.strip_suffix('}').unwrap();
    format!("{line},\"form\":{form}}}")
}

/// 補正那一輪多半只重交改檔清單：第一輪交的沿用。文字一種一種看、短句一句一句看、刪掉的測試一個一個看；
/// 補正那輪有再交的以新的為準；交空的清單、空白的字當沒交。
#[test]
fn what_round_one_said_survives_the_fix_round() {
    let c = case("form-kept");
    let first = r#"{"texts":[{"kind":"plan","body":"plan-1"},{"kind":"review","body":"review-1"}],
        "summary":{"asks":"s1","want":"s2","intended":"s3","how":["s4"],"not_doing":"s5","review_note":"s6","outcome":"s7","changes":"s8","checks":"s9","delivered":"s10"},
        "mockups":["m1.png"],"deleted_tests":[{"test":"t1","why":"w1"},{"test":"t2","why":"w2"}]}"#
        .replace('\n', "");
    let fix = r#"{"texts":[{"kind":"review","body":"review-2"}],"summary":{"want":" ","how":[],"outcome":"new"},"mockups":[],"deleted_tests":[{"test":"t2","why":"new"}]}"#;
    let (dir, _) = c.order(
        2,
        &act("echo a > a.txt; echo b > b.txt", &with_form(LIST_A, &first)),
        &act("true", &with_form(LIST_AB, fix)),
    );
    let ran = run_worker(&dir);
    assert_eq!(ran.code, Some(0), "{}", ran.stderr);
    let f = finish(&dir);
    assert_eq!(f.files_check.as_ref().map(|c| c.rounds), Some(2), "{f:?}");
    let got = serde_json::to_value(f.form.expect("第一輪交的不見了")).unwrap();
    let want = serde_json::json!({
        "texts": [{"kind": "plan", "body": "plan-1"}, {"kind": "review", "body": "review-2"}],
        "summary": {"asks": "s1", "want": "s2", "intended": "s3", "how": ["s4"], "not_doing": "s5",
            "review_note": "s6", "outcome": "new", "changes": "s8", "checks": "s9", "delivered": "s10"},
        "mockups": ["m1.png"],
        "deleted_tests": [{"test": "t1", "why": "w1"}, {"test": "t2", "why": "new"}],
    });
    assert_eq!(got, want);
}

/// 結果表有一格填壞：接回同一段對話請 AI 重交，題目寫哪一格、為什麼。只補那一格也過：第一次填對的都還在。
#[test]
fn a_bad_field_is_handed_in_again_and_the_rest_survives() {
    let c = case("form-bad");
    let first = r#"{"texts":[{"kind":"plan","body":"plan-1"}],"summary":{"asks":"s1"},"deleted_tests":[{"test":"t1","why":"w1"},{"test":"t2","why":" "},{"test":"t3","why":"w3"}]}"#;
    let first = with_form(LIST_A, first).replacen(
        r#""form""#,
        r#""criteria":["c1"],"criteria_check":[{"quote":"q","verdict":"met","evidence":"e"}],"form""#,
        1,
    );
    let fix = r#"{"deleted_tests":[{"test":"t2","why":"w2"}]}"#;
    let (dir, _) = c.order(
        2,
        &act("echo a > a.txt", &first),
        &act("true", &with_form(LIST_A, fix)),
    );
    let ran = run_worker(&dir);
    assert_eq!(ran.code, Some(0), "{}", ran.stderr);
    let asked = prompt(&dir, 2);
    assert!(
        asked.contains("- deleted_tests 第 2 筆的 why 是空的"),
        "{asked}"
    );
    assert!(asked.contains("每一欄都要填，包括上次填對的"), "{asked}");
    assert!(!asked.contains("請改檔"), "不重送原本的題目：{asked}");
    let f = finish(&dir);
    assert!(matches!(f.outcome, Outcome::Passed { .. }), "{f:?}");
    assert_eq!(f.files_check.unwrap().verdict, Verdict::Matched);
    assert_eq!(f.criteria_said, Some(vec!["c1".to_string()]));
    assert_eq!(f.criteria_check.unwrap().len(), 1);
    let form = serde_json::to_value(f.form.unwrap()).unwrap();
    assert_eq!(form["texts"][0]["body"], "plan-1");
    assert_eq!(form["summary"]["asks"], "s1");
    assert_eq!(
        form["deleted_tests"],
        serde_json::json!([{"test": "t1", "why": "w1"}, {"test": "t3", "why": "w3"}, {"test": "t2", "why": "w2"}])
    );
    assert_eq!(
        f.again,
        vec!["結果讀不懂，請 AI 重交：deleted_tests 第 2 筆的 why 是空的"]
    );
}

/// 兩次都填壞：停下，原因寫第二次壞在哪一格，AI 不會再被叫第三次。
#[test]
fn a_bad_form_twice_stops_with_the_field() {
    let c = case("form-bad-twice");
    let bad = |why: &str| {
        let form = format!(r#"{{"deleted_tests":[{{"test":"{why}","why":""}}]}}"#);
        act("echo x >> n.txt", &with_form("[]", &form))
    };
    let (dir, _) = c.order(2, &bad("t1"), &bad(""));
    run_worker(&dir);
    let f = finish(&dir);
    let Outcome::Broken { reason } = &f.outcome else {
        panic!("應該停下：{f:?}");
    };
    assert_eq!(
        reason,
        "AI 交的結果讀不懂，請它重交過一次還是不行：\n- deleted_tests 第 1 筆的 test 是空的"
    );
    assert!(f.unreadable, "沒記下交的結果讀不懂：{f:?}");
    assert_eq!(f.again.len(), 1);
    assert!(f.files_said.is_none(), "讀不懂的不能看起來像交好了：{f:?}");
    let rounds = std::fs::read_to_string(c.work.join("n.txt")).unwrap();
    assert_eq!(rounds, "x\nx\n", "AI 一共起兩次");
}

/// 填壞、又收不回改動：重交了也收不回來，不再叫 AI；原因兩件都寫，不說成沒報對話編號。
#[test]
fn a_bad_form_is_not_handed_in_again_when_changes_cannot_be_collected() {
    let c = case("form-bad-uncollectable");
    let bad = with_form(LIST_A, r#"{"deleted_tests":[{"test":"t","why":""}]}"#);
    let (dir, _) = c.order(2, &act("echo a > a.txt", &bad), "exit 9");
    std::fs::create_dir(dir.join("changes.json")).unwrap();
    run_worker(&dir);
    let f = finish(&dir);
    let Outcome::Broken { reason } = &f.outcome else {
        panic!("應該停下：{f:?}");
    };
    assert!(
        reason.starts_with("AI 交的結果讀不懂：\n- deleted_tests 第 1 筆的 why 是空的"),
        "{reason}"
    );
    assert!(reason.contains("改動也取不回來"), "{reason}");
    assert!(!f.unreadable, "改動也取不回來的不算只是讀不懂：{f:?}");
    assert_eq!(prompt(&dir, 2), "", "又叫了一次 AI");
    assert!(f.again.is_empty() && f.files_said.is_none(), "{f:?}");
}

/// 第一次說要問你（別的欄填壞）、重交時改說過：第一次的題目不留在結果檔。
#[test]
fn questions_are_dropped_when_the_second_answer_is_passed() {
    let c = case("form-bad-asking");
    let form = r#"{"summary":3,"questions":[{"text":"哪個？","options":[{"key":"a","text":"t","outcome":"o","recommended":true},{"key":"b","text":"t","outcome":"o","recommended":false}],"default":"a","due_hours":24,"undoable":true}]}"#;
    let first = with_form("[]", form).replace(r#""kind":"passed""#, r#""kind":"asking""#);
    let (dir, _) = c.order(2, &act("true", &first), &act("true", &passed_with("[]")));
    run_worker(&dir);
    let f = finish(&dir);
    assert!(matches!(f.outcome, Outcome::Passed { .. }), "{f:?}");
    assert_eq!(f.again.len(), 1);
    assert!(f.form.is_none(), "{f:?}");
}

/// 重交過了、換成改檔清單對不上：唯一一次已經用掉，停下。
#[test]
fn a_bad_form_uses_up_the_only_fix_round() {
    let c = case("form-bad-then-gaps");
    let (dir, _) = c.order(
        2,
        &act("echo a > a.txt", &with_form(LIST_A, r#"{"summary":3}"#)),
        &act("echo x >> n.txt", &passed_with(LIST_A)),
    );
    run_worker(&dir);
    let Outcome::Broken { reason } = finish(&dir).outcome else {
        panic!("應該停下");
    };
    assert!(
        reason.contains("改檔清單跟實際改動對不上（1 處）："),
        "{reason}"
    );
    assert!(reason.ends_with("- 新增了 n.txt，沒列出來"), "{reason}");
}

/// 補正那一輪 AI 起不來（第一輪把自己刪了）：沒做完，第一輪交的文字還在結果檔。
#[test]
fn what_round_one_said_survives_when_the_fix_round_cannot_start() {
    let c = case("form-no-fix");
    let form = r#"{"texts":[{"kind":"plan","body":"plan-1"}]}"#;
    let (dir, mut o) = c.order(
        2,
        &act(
            "rm -- \"$0\"; echo a > a.txt; echo b > b.txt",
            &with_form(LIST_A, form),
        ),
        "exit 9",
    );
    // 整段腳本寫成一支檔當 AI，`$0` 就是那支檔；原本 `sh -c` 多占的位置用 `shift` 對齊。
    let script = dir.join("ai.sh");
    ready_script(&script, &format!("shift\n{}\n", o.ai.argv[2]));
    o.ai.argv = vec![script.display().to_string()];
    write_order(&dir, &o).unwrap();
    let ran = run_worker(&dir);
    let f = finish(&dir);
    let Outcome::Broken { reason } = &f.outcome else {
        panic!("應該停下：{f:?}（{}）", ran.stderr);
    };
    assert!(reason.contains("補正時 AI 起不來"), "{reason}");
    assert_eq!(
        f.form.expect("第一輪交的文字不見了").texts[0].body,
        "plan-1"
    );
}

/// 補正那一輪接在同一次執行裡：起 AI 前讀到的帳號不丟（結果檔與回報都還在）。假 AI 寫成
/// `<腳本> fake-ai`，工人才會先跑一次 `<腳本> fake-ai account` 讀帳號。
/// 補正前把整份 `said` 重設（例如 `Seen` 換新的）這列會紅。
#[test]
fn account_survives_the_fix_round() {
    let c = case("account-fix");
    let (dir, mut o) = c.order(
        2,
        &act("echo a > a.txt; echo b > b.txt", &passed_with(LIST_A)),
        &act("true", &passed_with(LIST_AB)),
    );
    // 跟 `sh -c <腳本>` 的參數位置對齊：這裡多了 `fake-ai` 與 `--session-id`，移掉兩個後 `$1` 一樣是對話編號。
    let script = dir.join("ai.sh");
    worker_common::exec_file::write(
        &script,
        &format!(
            "#!/bin/sh\n[ \"$2\" = account ] && {{ echo you@example.com; exit 0; }}\nshift 2\n{}\n",
            o.ai.argv[2]
        ),
    );
    o.ai.argv = vec![script.display().to_string(), "fake-ai".to_string()];
    write_order(&dir, &o).unwrap();
    let ran = run_worker(&dir);
    assert_eq!(ran.code, Some(0), "{}", ran.stderr);
    let f = finish(&dir);
    assert_eq!(f.files_check.as_ref().map(|c| c.rounds), Some(2), "{f:?}");
    assert_eq!(f.account.as_deref(), Some("you@example.com"), "{f:?}");
    assert_eq!(
        read_beat(&dir).unwrap().unwrap().account.as_deref(),
        Some("you@example.com")
    );
}

/// 兩輪都錯：停下（沒做完），原因逐條寫差在哪。
#[test]
fn wrong_twice_stops_with_reasons() {
    let c = case("twice");
    let wrong = passed_with(r#"[{"path":"README.md","change":"modified"}]"#);
    let (dir, _) = c.order(2, &act("echo a > a.txt", &wrong), &act("true", &wrong));
    let ran = run_worker(&dir);
    assert_eq!(ran.code, Some(0), "{}", ran.stderr);
    let f = finish(&dir);
    let Outcome::Broken { reason } = &f.outcome else {
        panic!("應該停下，卻是 {f:?}");
    };
    assert_eq!(
        reason,
        "AI 說這格過了，但它交的改檔清單跟實際改動對不上（2 處）：\n- 說改過 README.md，實際內容沒變\n- 新增了 a.txt，沒列出來"
    );
    let ck = f.files_check.unwrap();
    assert_eq!(
        (ck.verdict, ck.rounds, ck.first_gaps.len()),
        (Verdict::Gaps, 2, 2)
    );
}

/// 補正那一輪說不過：照它說的（不過，照步驟表走）。
#[test]
fn round_two_failed_is_failed() {
    let c = case("failed");
    let (dir, _) = c.order(
        2,
        &act("echo a > a.txt", &passed_with("[]")),
        &act(
            "true",
            r#"{"type":"result","outcome":{"kind":"failed","reason":"其實沒做完"}}"#,
        ),
    );
    run_worker(&dir);
    let f = finish(&dir);
    assert_eq!(
        f.outcome,
        Outcome::Failed {
            reason: "其實沒做完".to_string()
        }
    );
    let ck = f.files_check.unwrap();
    assert_eq!((ck.verdict, ck.rounds), (Verdict::NotChecked, 2));
}

/// 補正那一輪沒交結果就結束、交了「過」卻沒交清單：都停下。
#[test]
fn round_two_without_result_or_list_stops() {
    let c = case("none");
    let (dir, _) = c.order(2, &act("echo a > a.txt", &passed_with("[]")), "exit 0");
    run_worker(&dir);
    let Outcome::Broken { reason } = finish(&dir).outcome else {
        panic!("應該停下");
    };
    assert!(reason.starts_with("AI 沒交結果就結束"), "{reason}");

    let c = case("no-list");
    let (dir, _) = c.order(
        2,
        &act("echo a > a.txt", &passed_with("[]")),
        &act("true", r#"{"type":"result","outcome":{"kind":"passed"}}"#),
    );
    run_worker(&dir);
    let Outcome::Broken { reason } = finish(&dir).outcome else {
        panic!("應該停下");
    };
    assert_eq!(reason, "補正那一輪 AI 說過了，但沒交改檔清單");
}

/// 補正那一輪拖過好幾個回報週期：回報照常往下數，AI 在。
#[test]
fn beats_go_on_during_round_two() {
    let c = case("beats");
    let (dir, _) = c.order(
        2,
        &act("echo a > a.txt", &passed_with("[]")),
        &act(
            // 先等回報再往上 2 次才抄：第 1 次可能是補正開始之前就在寫的，抄到它看不出補正那輪 AI 在不在。
            // 抄完再等往上 3 次才交。等的是回報真的又寫了，不是固定秒數；每段最多試 500 次。
            r#"n() { sed -n 's/.*"seq":\([0-9]*\).*/\1/p' "$P/beat.json"; }
            more() { s=$(n); i=0; while [ "$(n)" -lt $((s + $1)) ] && [ $i -lt 500 ]; do sleep 0.01; i=$((i + 1)); done; }
            i=0; while [ ! -f "$P/beat.json" ] && [ $i -lt 500 ]; do sleep 0.01; i=$((i + 1)); done
            more 2; cp "$P/beat.json" "$P/beat-r2.json"; more 3"#,
            &passed_with(LIST_A),
        ),
    );
    run_worker(&dir);
    assert!(matches!(finish(&dir).outcome, Outcome::Passed { .. }));
    let mid: foreman::worker::message::Beat =
        serde_json::from_slice(&std::fs::read(dir.join("beat-r2.json")).unwrap()).unwrap();
    assert!(mid.ai_alive, "{mid:?}");
    let last = read_beat(&dir).unwrap().unwrap();
    assert!(
        last.seq >= mid.seq + 3,
        "補正那一輪回報沒往下數：{mid:?} → {last:?}"
    );
    assert!(dir.join(BEAT_FILE).exists());
}

/// 補正那一輪做得比「交了結果後最多再等多久」還久：不會被上一輪交結果的時間算成賴著不走、被工人砍掉。
/// 補正前沒把上一輪交結果的時間清掉（`Seen::next_round`），這列會紅（補正那輪被砍、沒交結果）。
#[test]
fn round_two_is_not_cut_by_round_one_clock() {
    let c = case("clock");
    let (dir, mut o) = c.order(
        2,
        &act("echo a > a.txt", &passed_with("[]")),
        &act("sleep 0.8", &passed_with(LIST_A)),
    );
    o.wait_after_result_ms = Some(300);
    write_order(&dir, &o).unwrap();
    let ran = run_worker(&dir);
    let f = finish(&dir);
    assert!(
        matches!(f.outcome, Outcome::Passed { .. }),
        "{f:?}\n{}",
        ran.stderr
    );
    assert_eq!(f.files_check.unwrap().rounds, 2);
}

/// AI 沒報對話編號：接不回對話、沒法補正，第一輪對不上就停下。
#[test]
fn no_session_cannot_fix() {
    let c = case("no-session");
    let dir = c.runs.join("j7-r2");
    std::fs::create_dir_all(&dir).unwrap();
    let mut o = order(
        "請改檔",
        sh(&format!(
            "IFS= read -r line; {}",
            act("echo a > a.txt", &passed_with("[]"))
        )),
    );
    o.ai.cwd = Some(c.work);
    o.collect = CollectKind::Copy;
    o.check_files = true;
    write_order(&dir, &o).unwrap();
    run_worker(&dir);
    let Outcome::Broken { reason } = finish(&dir).outcome else {
        panic!("應該停下");
    };
    assert!(reason.contains("AI 沒報對話編號、沒法補正"), "{reason}");
    assert!(reason.ends_with("- 新增了 a.txt，沒列出來"), "{reason}");
}

/// AI 沒報對話編號、結果表又讀不懂：沒法請它重交，直接停下、寫哪一格。
#[test]
fn no_session_cannot_hand_in_again() {
    let c = case("form-bad-no-session");
    let dir = c.runs.join("j7-r2");
    std::fs::create_dir_all(&dir).unwrap();
    let bad = act("echo x >> n.txt", r#"{"type":"result"}"#);
    let mut o = order("請改檔", sh(&format!("IFS= read -r line; {bad}")));
    o.ai.cwd = Some(c.work.clone());
    write_order(&dir, &o).unwrap();
    run_worker(&dir);
    let f = finish(&dir);
    assert_eq!(
        f.outcome,
        Outcome::Broken {
            reason: "AI 交的結果讀不懂，AI 沒報對話編號、沒法請它重交：\n- outcome 沒填"
                .to_string()
        }
    );
    assert!(f.again.is_empty(), "{f:?}");
    assert_eq!(
        std::fs::read_to_string(c.work.join("n.txt")).unwrap(),
        "x\n"
    );
}

/// 派工單沒要對：清單錯也照 AI 說的過，對照記成沒對。
#[test]
fn not_asked_is_not_checked() {
    let c = case("off");
    let (dir, mut o) = c.order(2, &act("echo a > a.txt", &passed_with("[]")), "exit 9");
    o.check_files = false;
    write_order(&dir, &o).unwrap();
    run_worker(&dir);
    let f = finish(&dir);
    assert!(matches!(f.outcome, Outcome::Passed { .. }), "{f:?}");
    assert_eq!(f.files_check.unwrap().verdict, Verdict::NotChecked);
    assert!(!prompt(&dir, 1).contains("files"));
}

/// 補正那一輪被砍：不寫結果（控制程式重派）。重派的那一次（`retried`）題目請 AI 把前面幾次改的也列，
/// 清單是累計的（a.txt 是被砍那次寫的），列齊就對上。
#[test]
fn killed_in_round_two_then_retried() {
    let c = case("killed");
    let (dir, _) = c.order(
        2,
        &act("echo a > a.txt", &passed_with("[]")),
        "kill -KILL $$",
    );
    let ran = run_worker(&dir);
    assert_eq!(ran.code, Some(3), "{}", ran.stderr);
    assert!(read_finish(&dir).unwrap().is_none());

    let (dir, mut o) = c.order(3, &act("echo b > b.txt", &passed_with(LIST_AB)), "exit 9");
    o.interrupted = true;
    o.retried = true;
    write_order(&dir, &o).unwrap();
    let ran = run_worker(&dir);
    assert_eq!(ran.code, Some(0), "{}", ran.stderr);
    let ck = check(&dir);
    assert_eq!((ck.verdict, ck.rounds), (Verdict::Matched, 1), "{ck:?}");
    assert!(prompt(&dir, 1).contains("files 要包含前面那幾次改的檔"));
}

/// 真的假 AI：`fake: files` 交的清單照樣對；補正那一輪的題目沒有 `fake:` 指令，假 AI 交「過」但沒交清單 → 停下。
#[test]
fn fake_ai_files() {
    let c = case("fake");
    let dir = c.runs.join("j7-r2");
    std::fs::create_dir_all(&dir).unwrap();
    let mut o = order(
        &format!("fake: sh echo a > a.txt\nfake: files {{\"did\":\"寫 a\",\"files\":{LIST_A}}}"),
        fake_ai(),
    );
    o.ai.cwd = Some(c.work);
    o.collect = CollectKind::Copy;
    o.check_files = true;
    write_order(&dir, &o).unwrap();
    run_worker(&dir);
    let f = finish(&dir);
    assert!(matches!(f.outcome, Outcome::Passed { .. }), "{f:?}");
    assert_eq!(f.files_check.unwrap().verdict, Verdict::Matched);

    let c = case("fake-wrong");
    let dir = c.runs.join("j7-r2");
    std::fs::create_dir_all(&dir).unwrap();
    o.prompt = "fake: sh echo a > a.txt\nfake: files {\"did\":\"沒寫\",\"files\":[]}".to_string();
    o.ai.cwd = Some(c.work);
    write_order(&dir, &o).unwrap();
    run_worker(&dir);
    let Outcome::Broken { reason } = finish(&dir).outcome else {
        panic!("應該停下");
    };
    assert_eq!(reason, "補正那一輪 AI 說過了，但沒交改檔清單");
}

/// 用 git 取回（`CollectKind::Git`，派工單帶控制程式那份）：AI 列了被 `.gitignore` 略過的檔，工人查出來、
/// 補正那一輪的題目寫帶不走；AI 從清單拿掉之後算對上。
#[test]
fn an_ignored_file_on_the_list_is_sent_back_when_collecting_with_git() {
    let s = workspace_common::site("compare-ignored");
    s.opened(1);
    let c = case("ignored");
    let listed =
        r#"[{"path":"b.txt","change":"added"},{"path":"target/out.bin","change":"added"}]"#;
    let fixed = r#"[{"path":"b.txt","change":"added"}]"#;
    let (dir, mut o) = c.order(
        2,
        &act(
            "mkdir -p target; echo x > target/out.bin; echo b > b.txt",
            &passed_with(listed),
        ),
        &act("true", &passed_with(fixed)),
    );
    o.ai.cwd = Some(s.ai(1));
    o.collect = CollectKind::Git;
    o.control = Some(s.control(1));
    write_order(&dir, &o).unwrap();
    let ran = run_worker(&dir);
    assert_eq!(ran.code, Some(0), "{}", ran.stderr);
    let f = finish(&dir);
    assert!(matches!(f.outcome, Outcome::Passed { .. }), "{f:?}");
    let ck = f.files_check.unwrap();
    assert_eq!((ck.verdict, ck.rounds), (Verdict::Matched, 2), "{ck:?}");
    let text = "target/out.bin 被 .gitignore 略過、帶不走：要帶走就改 .gitignore，不用帶走就別列";
    assert_eq!(ck.first_gaps, vec![text]);
    assert!(prompt(&dir, 2).contains(text), "{}", prompt(&dir, 2));
}

/// AI 做事時把控制程式那份 `.git` 的設定換成管道：工人到時限就停下說原因，不會一直「正在做」。
#[test]
fn a_pipe_in_the_control_git_config_ends_the_step_with_a_reason() {
    let s = workspace_common::site("compare-git-pipe");
    s.opened(1);
    let c = case("git-pipe");
    let config = s.control(1).join(".git/config");
    let (dir, mut o) = c.order(
        2,
        &act(
            &format!("rm '{0}'; mkfifo '{0}'", config.display()),
            &passed_with("[]"),
        ),
        &act("true", &passed_with("[]")),
    );
    o.ai.cwd = Some(s.ai(1));
    o.collect = CollectKind::Git;
    o.control = Some(s.control(1));
    write_order(&dir, &o).unwrap();
    let began = std::time::Instant::now();
    run_worker(&dir);
    assert!(began.elapsed() < std::time::Duration::from_secs(40));
    match finish(&dir).outcome {
        Outcome::Broken { reason } => assert!(reason.contains(".git"), "{reason}"),
        other => panic!("{other:?}"),
    }
}

/// 補正那一輪照送照收：第一輪送了、AI 沒讀到就交了（那筆不算）又自己結束，那句當成沒送過、在補正那一輪重送；
/// 補正那一輪讀到、回報讀到，`heard.json` 記下。
#[test]
fn chat_unheard_in_round_one_is_sent_again_in_the_fix_round() {
    let c = case("chat-fix");
    let uuid = chat_uuid(3);
    let first = format!(
        "echo a > a.txt; echo b > b.txt; sleep 2; echo '{}'",
        passed_with(LIST_A)
    );
    let fix = format!(
        r#"IFS= read -r said; printf '%s' "$said" > "$P/said-2"; echo '{{"type":"heard","id":"{uuid}"}}'; echo '{}'; cat > /dev/null"#,
        passed_with(LIST_AB)
    );
    let (dir, _) = c.order(2, &first, &fix);
    let line = ChatLine {
        id: 3,
        text: "b.txt 也要列".to_string(),
        at: 1,
    };
    write_say(&dir, &line).unwrap();
    let ran = run_worker(&dir);
    assert_eq!(ran.code, Some(0), "{}", ran.stderr);
    let f = finish(&dir);
    assert!(matches!(f.outcome, Outcome::Passed { .. }), "{f:?}");
    assert_eq!(f.files_check.map(|c| c.rounds), Some(2));
    let said = std::fs::read_to_string(dir.join("said-2")).unwrap();
    assert!(
        said.contains("b.txt 也要列") && said.contains(&uuid),
        "{said}"
    );
    let heard: Vec<i64> = (read_heard(&dir).unwrap().unwrap().heard.iter())
        .map(|h| h.id)
        .collect();
    assert_eq!(heard, vec![3]);
}
