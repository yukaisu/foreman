//! 步驟表的查錯規則：每一種查得出的錯，各有一份只錯那一處的表。
//!
//! 邊界：輸入全是寫在這裡的假表，直接餵給 `parse_with_files`；讀檔用一個假的回答
//! （路徑的檔名照開頭回四種拿不到的原因、有手冊記號的內容，其餘回空內容），沒有真的讀檔。驗的是問題的代號與是哪一格，不比訊息的字；
//! 只有事實來源不對那幾種共用一個代號，另有一支比訊息裡的關鍵字。
//! 保護不到：`foreman table check` 印出來的樣子與結束碼（`crates/foreman/tests/cli_table.rs`）、
//! 範例表本身合不合格（`examples.rs`）。
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::too_many_lines)]

use foreman_core::actions::ACTIONS;
use foreman_core::snapshot::freeze;
use foreman_core::table::{
    ASKS, Body, CONCLUSION, FileError, PROGRESS_TOPIC, PROGRESS_WORK, Problem, ProblemCode,
    ProblemCode::*, Table, WakeSpec, parse_with_files,
};
use std::collections::BTreeSet;

/// 照新開工作的查法：凍結（`parse_with_files` 的那些，加上只查新表的 `check_new` 與手冊記號）。
fn check(text: &str) -> Result<Table, Vec<Problem>> {
    freeze(text, &read).map(|(_, frozen)| frozen.table)
}

/// 只照讀回舊工作的查法（`thaw` 用的那一套，不含 `check_new`）。
fn parse(text: &str) -> Result<Table, Vec<Problem>> {
    parse_with_files(text, &read)
}

fn read(path: &str) -> Result<String, FileError> {
    match path.split('.').next() {
        Some("missing") => Err(FileError::Missing),
        Some("outside") => Err(FileError::Outside),
        Some("binary") => Err(FileError::NotText),
        Some("locked") => Err(FileError::Unreadable("沒有權限".to_string())),
        Some("mark") => Ok("# 題目\n<!-- 手冊 review/code -->\n".to_string()),
        Some("bad-mark") => Ok("# 題目\n\n<!-- 手冊 review -->\n".to_string()),
        _ => Ok(String::new()),
    }
}

/// 格式 4 的一格程式動作。
fn act4(id: &str, action: &str) -> String {
    format!("[[step]]\nid = \"{id}\"\nkind = \"program\"\naction = \"{action}\"\n")
}

/// 改的檔要留的那一格。
fn keeps4(id: &str) -> String {
    ai3(id, "keeps_changes = true\n")
}

/// 合格的表頭，後面接各列自己的 `[facts]` 與 `[[step]]`。
fn t(rest: &str) -> String {
    format!("format = 1\nname = \"t\"\ntitle = \"示範\"\n{rest}")
}

/// 格式 2 的表頭。
fn t2(rest: &str) -> String {
    format!("format = 2\nname = \"t\"\ntitle = \"示範\"\n{rest}")
}

/// 格式 3 的表頭。
fn t3(rest: &str) -> String {
    format!("format = 3\nname = \"t\"\ntitle = \"示範\"\n{rest}")
}

/// 格式 4 的表頭。
fn t4(rest: &str) -> String {
    format!("format = 4\nname = \"t\"\ntitle = \"示範\"\n{rest}")
}

/// 格式 5 的表頭。
fn t5(rest: &str) -> String {
    format!("format = 5\nname = \"t\"\ntitle = \"示範\"\n{rest}")
}

/// 格式 7 的表頭。
fn t7(rest: &str) -> String {
    format!("format = 7\nname = \"t\"\ntitle = \"示範\"\n{rest}")
}

/// 格式 11、不收 AI 改的檔的表頭。
fn t11(rest: &str) -> String {
    format!("format = 11\nname = \"t\"\ntitle = \"示範\"\nno_changes = true\n{rest}")
}

/// 格式 13 的表頭。
fn t13(rest: &str) -> String {
    format!("format = 13\nname = \"t\"\ntitle = \"示範\"\n{rest}")
}

/// 格式 14 的表頭。
fn t14(rest: &str) -> String {
    format!("format = 14\nname = \"t\"\ntitle = \"示範\"\n{rest}")
}

/// 會換人的審查格：`fresh_after` 之外的都對，最多退回 3 次。
fn fresh14(id: &str, extra: &str) -> String {
    ai3(
        id,
        &format!("gives = [\"review\"]\non_fail = {{ back_to = \"{id}\", max = 3 }}\n{extra}"),
    )
}

/// 格式 `format` 的表頭，接一格開子工作的；`keys` 是那一格的其他欄位。
fn kids(format: u32, before: &str, keys: &str) -> String {
    format!(
        "format = {format}\nname = \"t\"\ntitle = \"示範\"\n{before}[[step]]\nid = \"c\"\nkind = \"children\"\n{keys}"
    )
}

/// 交剩下的事的一格，`extra` 接在後面。
fn left7(id: &str, extra: &str) -> String {
    ai3(id, &format!("gives = [\"leftovers\"]\n{extra}"))
}

/// 收尾關卡，`extra` 接在後面。
fn wrap7(extra: &str) -> String {
    format!("[[step]]\nid = \"w\"\nkind = \"gate\"\ntitle = \"收尾\"\nask = \"wrap_up\"\n{extra}")
}

/// 格式 17 的表。
fn t17(rest: &str) -> String {
    format!("format = 17\nname = \"t\"\ntitle = \"示範\"\n{rest}")
}

/// 格式 18 的表。
fn t18(rest: &str) -> String {
    format!("format = 18\nname = \"t\"\ntitle = \"示範\"\n{rest}")
}

/// 提示詞是 `prompt` 那份的一格。
fn mark18(prompt: &str) -> String {
    format!("[[step]]\nid = \"a\"\nkind = \"ai\"\nprompt = \"{prompt}\"\n")
}

/// 交結論的一格，`extra` 接在後面。
fn hand17(id: &str, extra: &str) -> String {
    ai3(id, &format!("gives = [\"handoff\"]\n{extra}"))
}

/// 看結論的關卡，`extra` 接在後面。
fn see17(extra: &str) -> String {
    format!(
        "[[step]]\nid = \"s\"\nkind = \"gate\"\ntitle = \"看結論\"\nask = \"conclusion\"\n{extra}"
    )
}

/// 一格跑檢查的程式步驟，`extra` 接在後面。
fn checks4(extra: &str) -> String {
    format!("[[step]]\nid = \"c\"\nkind = \"program\"\naction = \"run-checks\"\n{extra}")
}

/// 交計畫的一格，後面接一格查詞的（`extra` 是那一格的其他欄位）。
fn words4(extra: &str) -> String {
    let plan = ai3("a", "gives = [\"plan\"]\n");
    format!("{plan}[[step]]\nid = \"w\"\nkind = \"program\"\naction = \"check-words\"\n{extra}")
}

/// 一條 `pick`，照原文放進去。
fn pick4(item: &str) -> String {
    checks4(&format!("pick = [{item}]\n"))
}

/// 格式 3 的 AI 格子，`extra` 接在後面（完成條件那幾個欄位）。
fn ai3(id: &str, extra: &str) -> String {
    format!("[[step]]\nid = \"{id}\"\nkind = \"ai\"\nprompt = \"a.md\"\n{extra}")
}

/// 鎖完成條件的關卡。
fn lock3(id: &str) -> String {
    format!("[[step]]\nid = \"{id}\"\nkind = \"gate\"\ntitle = \"核准\"\nlocks_criteria = true\n")
}

const GIVES: &str = "gives_criteria = true\n";
const CHECKS: &str = "checks_criteria = true\n";

const A: &str = "[[step]]\nid = \"a\"\nkind = \"ai\"\nprompt = \"a.md\"\n";
const G: &str = "[[step]]\nid = \"g\"\nkind = \"gate\"\ntitle = \"核准\"\n";
/// 一格程式步驟，會算出事實 n。
const P: &str =
    "[[step]]\nid = \"p\"\nkind = \"program\"\naction = \"fake-facts\"\nsets = [\"n\"]\n";
/// 一格合併（做了就回不去），自己不過退回 a 照收。
const MERGE: &str = "[[step]]\nid = \"m\"\nkind = \"program\"\naction = \"merge\"\non_fail = { back_to = \"a\", max = 1 }\n";
const N: &str = "[facts.n]\ntype = \"int\"\nset_by = \"p\"\n";
const GIVEN: &str = "[facts.s]\ntype = \"string\"\ngiven = true\n";

/// 每一列：一份只錯一處的表、預期的代號、預期是第幾格（從 1 算；`None` 是表頭）。
/// 一個案例一列，不讓排版工具拆成多行。
#[rustfmt::skip]
fn cases() -> Vec<(String, ProblemCode, Option<usize>)> {
    let when = |cond: &str| format!("{A}when = [{cond}]\n");
    let head = |lines: &str| format!("{lines}{A}");
    vec![
        (t("[[step]\n"), BadToml, None),
        (head("name = \"t\"\ntitle = \"x\"\n"), UnsupportedFormat, None),
        (head("format = 19\nname = \"t\"\ntitle = \"x\"\n"), UnsupportedFormat, None),
        (head("format = 0\nname = \"t\"\ntitle = \"x\"\n"), UnsupportedFormat, None),
        (head("format = -1\nname = \"t\"\ntitle = \"x\"\n"), UnsupportedFormat, None),
        (head("format = \"1\"\nname = \"t\"\ntitle = \"x\"\n"), UnsupportedFormat, None),
        (t(&format!("owner = \"me\"\n{A}")), UnknownField, None),
        (t(&format!("{A}on_fial = {{ back_to = \"a\", max = 1 }}\n")), UnknownField, Some(1)),
        (t(&format!("{A}on_fail = {{ back_to = \"a\", max = 1, wait = 3 }}\n")), UnknownField, Some(1)),
        (t(&format!("{GIVEN}{}", when("{ fact = \"s\", op = \"eq\", value = \"x\", not = true }"))), UnknownField, Some(1)),
        (t(&format!("[facts.s]\ntype = \"string\"\ngiven = true\ndefault = \"x\"\n{A}")), UnknownField, None),
        (head("format = 1\nname = \"t\"\n"), MissingField, None),
        (t("[[step]]\nid = \"a\"\nkind = \"ai\"\n"), MissingField, Some(1)),
        (t(&format!("{A}[[step]]\nkind = \"gate\"\ntitle = \"x\"\n")), MissingField, Some(2)),
        (t("[[step]]\nid = \"a\"\nprompt = \"a.md\"\n"), MissingField, Some(1)),
        (t(&format!("{A}on_fail = {{ back_to = \"a\" }}\n")), MissingField, Some(1)),
        (t(&format!("{GIVEN}{}", when("{ fact = \"s\", op = \"eq\" }"))), MissingField, Some(1)),
        (t(&format!("{G}prompt = \"a.md\"\n")), FieldNotAllowed, Some(1)),
        (t(&format!("{A}{G}timeout_min = 5\n")), FieldNotAllowed, Some(2)),
        (t(&format!("{A}title = 3\n")), FieldNotAllowed, Some(1)),
        // 格式 2 才有的欄位寫在格式 1 的表裡。
        (t(&format!("{G}ask = \"merge\"\n")), FieldNotAllowed, Some(1)),
        (t(&format!("{A}progress = \"plan\"\n")), FieldNotAllowed, Some(1)),
        // ask 只有關卡能寫。
        (t2(&format!("{A}ask = \"merge\"\n")), FieldNotAllowed, Some(1)),
        (t2(&format!("{G}ask = \"looks-good\"\n")), BadValue, Some(1)),
        (t2(&format!("{G}ask = 3\n")), BadValue, Some(1)),
        (t2(&format!("{A}progress = \"testing\"\n")), BadValue, Some(1)),
        // 一般工作與討論類的進度段混用：報在表頭。
        (t2(&format!("{A}progress = \"plan\"\n{G}progress = \"conclude\"\n")), BadValue, None),
        // 格式 3 才有的完成條件欄位寫在格式 1、2 的表裡；寫在不對的格子；值不是 true／false。
        (t2(&ai3("a", GIVES)), FieldNotAllowed, Some(1)),
        (t(&lock3("g")), FieldNotAllowed, Some(1)),
        (t3(&format!("{G}{GIVES}")), FieldNotAllowed, Some(1)),
        (t3(&ai3("a", "locks_criteria = true\n")), FieldNotAllowed, Some(1)),
        (t3(&format!("[[step]]\nid = \"p\"\nkind = \"program\"\naction = \"fake-external\"\n{CHECKS}")), FieldNotAllowed, Some(1)),
        (t3(&ai3("a", "gives_criteria = \"yes\"\n")), BadValue, Some(1)),
        // 完成條件擺的位置：同一格又交又判、鎖的關卡兩個、鎖的關卡前面沒人交、判的格子在鎖之前、沒有鎖、交了沒人鎖。
        (t3(&format!("{}{}", ai3("a", &format!("{GIVES}{CHECKS}")), lock3("g"))), CriteriaStepsInvalid, Some(1)),
        (t3(&format!("{}{}{}", ai3("a", GIVES), lock3("g"), lock3("h"))), CriteriaStepsInvalid, Some(3)),
        (t3(&format!("{}{}", lock3("g"), ai3("a", GIVES))), CriteriaStepsInvalid, Some(1)),
        (t3(&format!("{}{}{}", ai3("a", GIVES), ai3("b", CHECKS), lock3("g"))), CriteriaStepsInvalid, Some(2)),
        (t3(&ai3("b", CHECKS)), CriteriaStepsInvalid, Some(1)),
        (t3(&ai3("a", GIVES)), CriteriaStepsInvalid, Some(1)),
        // 格式 4 才有的欄位寫在格式 3 的表裡；寫在不對的格子；值不對。
        (t3(&ai3("a", "gives = [\"plan\"]\n")), FieldNotAllowed, Some(1)),
        (t3(&format!("{}{}", ai3("a", ""), ai3("b", "reads = [\"a\"]\n"))), FieldNotAllowed, Some(2)),
        (t3(&ai3("a", "keeps_changes = true\n")), FieldNotAllowed, Some(1)),
        (t3(&pick4("{ paths = [\"web/\"], run = [\"web\"] }")), FieldNotAllowed, Some(1)),
        (t4(&format!("{G}gives = [\"plan\"]\n")), FieldNotAllowed, Some(1)),
        (t4(&checks4("keeps_changes = true\n")), FieldNotAllowed, Some(1)),
        (t4(&ai3("a", "pick = []\n")), FieldNotAllowed, Some(1)),
        (t4(&ai3("a", "gives = [\"poem\"]\n")), BadValue, Some(1)),
        (t4(&ai3("a", "gives = [\"plan\", \"plan\"]\n")), BadValue, Some(1)),
        (t4(&ai3("a", "gives = \"plan\"\n")), BadValue, Some(1)),
        (t4(&ai3("a", "keeps_changes = \"yes\"\n")), BadValue, Some(1)),
        (t4(&ai3("a", "reads = [3]\n")), BadValue, Some(1)),
        // 給人看的格子名：格式 3 不能寫、空白不收、不是字串不收。
        (t3(&ai3("a", "label = \"寫計畫\"\n")), FieldNotAllowed, Some(1)),
        (t4(&ai3("a", "label = \"  \"\n")), BadValue, Some(1)),
        (t4(&ai3("a", "label = 3\n")), BadValue, Some(1)),
        // 要讀的那一格：沒有、是自己、在後面、沒寫 gives、寫了兩次。
        (t4(&ai3("a", "reads = [\"nowhere\"]\n")), ReadsInvalid, Some(1)),
        (t4(&ai3("a", "gives = [\"plan\"]\nreads = [\"a\"]\n")), ReadsInvalid, Some(1)),
        (t4(&format!("{}{}", ai3("a", "reads = [\"b\"]\n"), ai3("b", "gives = [\"plan\"]\n"))), ReadsInvalid, Some(1)),
        (t4(&format!("{A}{}", ai3("b", "reads = [\"a\"]\n"))), ReadsInvalid, Some(2)),
        (t4(&format!("{G}{}", ai3("b", "reads = [\"g\"]\n"))), ReadsInvalid, Some(2)),
        (t4(&format!("{}{}", ai3("a", "gives = [\"plan\"]\n"), ai3("b", "reads = [\"a\", \"a\"]\n"))), ReadsInvalid, Some(2)),
        // 那一格的 gives 自己寫錯：只報那一格，讀它的不再多報。
        (t4(&format!("{}{}", ai3("a", "gives = \"plan\"\n"), ai3("b", "reads = [\"a\"]\n"))), BadValue, Some(1)),
        // 查詞的格子：少詞表、少要查的格子、寫了條件；別的動作寫了 reads；要查的格子沒交文字。
        (t4(&words4("reads = [\"a\"]\n")), CheckWordsInvalid, Some(2)),
        (t4(&words4("script = \"w.txt\"\n")), CheckWordsInvalid, Some(2)),
        (t4(&format!("{GIVEN}{}", words4("script = \"w.txt\"\nreads = [\"a\"]\nwhen = [{ fact = \"s\", op = \"eq\", value = \"x\" }]\n"))), CheckWordsInvalid, Some(2)),
        (t4(&format!("{}{}", ai3("a", "gives = [\"plan\"]\n"), checks4("reads = [\"a\"]\n"))), CheckWordsInvalid, Some(2)),
        (t4(&format!("{A}{}", words4("script = \"w.txt\"\nreads = [\"a\"]\n").split_once("gives = [\"plan\"]\n").unwrap().1)), ReadsInvalid, Some(2)),
        (t3(&format!("{A}{}", words4("reads = [\"a\"]\n").split_once("gives = [\"plan\"]\n").unwrap().1)), FieldNotAllowed, Some(2)),
        // 寫作風格檔：格式太舊、找不到。
        (t3(&format!("style = \"s.md\"\n{A}")), FieldNotAllowed, None),
        (t4(&format!("style = \"missing\"\n{A}")), MissingFile, None),
        // 挑檢查：動作不對、路徑與名字不合格、空的。
        (t4("[[step]]\nid = \"p\"\nkind = \"program\"\naction = \"merge\"\npick = []\n"), PickInvalid, Some(1)),
        (t4(&pick4("{ paths = [\"/web/\"], run = [\"web\"] }")), PickInvalid, Some(1)),
        (t4(&pick4("{ paths = [\"../web/\"], run = [\"web\"] }")), PickInvalid, Some(1)),
        (t4(&pick4("{ paths = [\"./web/\"], run = [\"web\"] }")), PickInvalid, Some(1)),
        (t4(&pick4("{ paths = [\"web/*.js\"], run = [\"web\"] }")), PickInvalid, Some(1)),
        (t4(&pick4("{ paths = [\"/\"], run = [\"web\"] }")), PickInvalid, Some(1)),
        (t4(&pick4("{ paths = [\" web/\"], run = [\"web\"] }")), PickInvalid, Some(1)),
        (t4(&pick4("{ paths = [\"~/web/\"], run = [\"web\"] }")), PickInvalid, Some(1)),
        (t4(&pick4("{ paths = [\"C:/web/\"], run = [\"web\"] }")), PickInvalid, Some(1)),
        (t4(&pick4("{ paths = [], run = [\"web\"] }")), PickInvalid, Some(1)),
        (t4(&pick4("{ paths = [\"web/\"], run = [] }")), PickInvalid, Some(1)),
        (t4(&pick4("{ paths = [\"web/\"], run = [\"Web Check\"] }")), PickInvalid, Some(1)),
        (t4(&pick4("{ paths = [\"web/\"] }")), MissingField, Some(1)),
        (t4(&pick4("{ paths = [\"web/\"], run = [\"web\"], always = true }")), UnknownField, Some(1)),
        (t4(&pick4("{ paths = \"web/\", run = [\"web\"] }")), BadValue, Some(1)),
        (t4(&pick4("\"web\"")), BadValue, Some(1)),
        // 跟主分支衝突退回哪裡（格式 5）：寫在格式 4 的表、寫在不會衝突的動作上；指向檢查同 on_fail。
        (t4(&format!("{A}{}on_conflict = {{ back_to = \"a\", max = 1 }}\n", act4("m", "merge"))), FieldNotAllowed, Some(2)),
        (t5(&format!("{A}{}on_conflict = {{ back_to = \"a\", max = 1 }}\n", act4("p", "push-branch"))), ConflictNotPossible, Some(2)),
        (t5(&format!("{A}{}on_conflict = {{ back_to = \"z\", max = 1 }}\n", act4("m", "merge"))), BackToUnknown, Some(2)),
        (t5(&format!("{}{A}", act4("m", "merge") + "on_conflict = { back_to = \"a\", max = 1 }\n")), BackToLater, Some(1)),
        (t5(&format!("{A}{}on_conflict = {{ back_to = \"a\", max = 0 }}\n", act4("m", "merge"))), BadMax, Some(2)),
        (t5(&format!("{A}{}on_conflict = {{ back_to = \"a\" }}\n", act4("m", "merge"))), MissingField, Some(2)),
        (t5(&format!("{A}{}{}on_conflict = {{ back_to = \"x\", max = 1 }}\n", act4("m", "merge"), act4("x", "fake-external"))), ConflictNotPossible, Some(3)),
        (t("[[step]]\nid = \"a\"\nkind = \"ai\"\nprompt = 3\n"), BadValue, Some(1)),
        (t(&format!("{A}when = \"always\"\n")), BadValue, Some(1)),
        (t(&format!("{GIVEN}{}", when("{ fact = \"s\", op = \"contains\", value = \"x\" }"))), BadValue, Some(1)),
        (t(&format!("{GIVEN}{}", when("{ fact = \"s\", op = \"eq\", value = 1.5 }"))), BadValue, Some(1)),
        (t(&format!("[facts.s]\ntype = \"float\"\ngiven = true\n{A}")), BadValue, None),
        (t(&format!("[facts.s]\ntype = \"string\"\ngiven = \"yes\"\n{A}")), BadValue, None),
        (t("[step]\nid = \"a\"\n"), BadValue, None),
        (t("step = [1]\n"), BadValue, Some(1)),
        (t(&format!("{A}when = [\"x\"]\n")), BadValue, Some(1)),
        (t(&format!("[facts]\ns = 3\n{A}")), BadValue, None),
        (t("[[step]]\nid = \"p\"\nkind = \"program\"\naction = \"fake-facts\"\nsets = [3]\n"), BadValue, Some(1)),
        // 字串欄位寫成空字串：名字、按鈕上的字、路徑、對話名都不收。
        (head("format = 1\nname = \"\"\ntitle = \"x\"\n"), BadValue, None),
        (head("format = 1\nname = \"t\"\ntitle = \"\"\n"), BadValue, None),
        (t("[[step]]\nid = \"g\"\nkind = \"gate\"\ntitle = \"\"\n"), BadValue, Some(1)),
        (t("[[step]]\nid = \"a\"\nkind = \"ai\"\nprompt = \"\"\n"), BadValue, Some(1)),
        (t(&format!("{A}conversation = \"\"\n")), BadValue, Some(1)),
        // 一處寫錯只報一筆：那一格自己報了，指到它的事實宣告不再多報。
        (t(&format!("{N}[[step]]\nid = \"p\"\nkind = \"program\"\naction = \"fake-facts\"\nsets = \"n\"\n")), BadValue, Some(1)),
        (t(&format!("{N}[[step]]\nid = \"p\"\nkind = \"programm\"\naction = \"fake-facts\"\nsets = [\"n\"]\n")), UnknownKind, Some(1)),
        (t(&format!("{N}[[step]]\nkind = \"program\"\naction = \"fake-facts\"\nsets = [\"n\"]\n")), MissingField, Some(1)),
        // 前面有一格的 id 讀不出來（不是字串、空的、有不准的字）：指不到的那個名字可能就是它，不再多報。
        (t(&format!("[[step]]\nid = 3\nkind = \"gate\"\ntitle = \"x\"\n{A}on_fail = {{ back_to = \"g\", max = 1 }}\n")), BadValue, Some(1)),
        (t(&format!("[[step]]\nid = \"\"\nkind = \"gate\"\ntitle = \"x\"\n{A}on_fail = {{ back_to = \"g\", max = 1 }}\n")), BadValue, Some(1)),
        (t("[[step]]\nid = \"Plan\"\nkind = \"ai\"\nprompt = \"a.md\"\non_fail = { back_to = \"plan\", max = 1 }\n"), BadName, Some(1)),
        (t(&format!("{N}[[step]]\nid = \"P\"\nkind = \"program\"\naction = \"fake-facts\"\nsets = [\"n\"]\n")), BadName, Some(1)),
        (t(&format!("[[step]]\nkind = \"ai\"\nprompt = \"a.md\"\n{G}reject_to = \"a\"\n")), MissingField, Some(1)),
        (t("[[step]]\nkind = \"ai\"\nprompt = \"a.md\"\n[[step]]\nid = \"c\"\nkind = \"children\"\nfrom = \"a\"\n"), MissingField, Some(1)),
        (t("[[step]]\nid = \"g\"\nkind = \"gate\"\ntitle = \" \"\n"), BadValue, Some(1)),
        (t("[[step]]\nid = \"g\"\nkind = \"gate\"\ntitle = \"\u{3000}\"\n"), BadValue, Some(1)),
        (t("[[step]]\nid = \"a\"\nkind = \"human\"\n"), UnknownKind, Some(1)),
        (t(""), NoSteps, None),
        (t("step = []\n"), NoSteps, None),
        (head("format = 1\nname = \"my table\"\ntitle = \"x\"\n"), BadName, None),
        (t("[[step]]\nid = \"Plan\"\nkind = \"gate\"\ntitle = \"x\"\n"), BadName, Some(1)),
        (t("[[step]]\nid = \"plan_review\"\nkind = \"gate\"\ntitle = \"x\"\n"), BadName, Some(1)),
        (t(&format!("{A}{G}{A}")), DuplicateStepId, Some(3)),
        (t("[[step]]\nid = \"a\"\nkind = \"ai\"\nprompt = \"/etc/passwd\"\n"), BadPath, Some(1)),
        (t("[[step]]\nid = \"a\"\nkind = \"ai\"\nprompt = \"../other/a.md\"\n"), BadPath, Some(1)),
        (t("[[step]]\nid = \"p\"\nkind = \"program\"\naction = \"fake-external\"\nscript = \"x/../../y.sh\"\n"), BadPath, Some(1)),
        (t("[[step]]\nid = \"a\"\nkind = \"ai\"\nprompt = \"missing.md\"\n"), MissingFile, Some(1)),
        (t(&format!("{A}[[step]]\nid = \"p\"\nkind = \"program\"\naction = \"fake-external\"\nscript = \"missing.sh\"\n")), MissingFile, Some(2)),
        (t("[[step]]\nid = \"a\"\nkind = \"ai\"\nprompt = \"outside.md\"\n"), FileOutside, Some(1)),
        (t(&format!("{A}[[step]]\nid = \"p\"\nkind = \"program\"\naction = \"fake-external\"\nscript = \"binary.sh\"\n")), FileNotText, Some(2)),
        (t("[[step]]\nid = \"a\"\nkind = \"ai\"\nprompt = \"locked.md\"\n"), FileUnreadable, Some(1)),
        (t(&format!("{A}on_fail = {{ back_to = \"plna\", max = 3 }}\n")), BackToUnknown, Some(1)),
        (t(&format!("{A}on_fail = {{ back_to = \"g\", max = 3 }}\n{G}")), BackToLater, Some(1)),
        (t(&format!("{A}on_fail = {{ back_to = \"a\", max = 0 }}\n")), BadMax, Some(1)),
        (t(&format!("{A}on_fail = {{ back_to = \"a\", max = 21 }}\n")), BadMax, Some(1)),
        (t(&format!("{A}timeout_min = 0\n")), BadTimeout, Some(1)),
        (t(&format!("{A}timeout_min = -5\n")), BadTimeout, Some(1)),
        (t13(&format!("{A}helpers = 0\n")), BadHelpers, Some(1)),
        (t13(&format!("{A}helpers = 7\n")), BadHelpers, Some(1)),
        (t13(&format!("{A}helpers = \"4\"\n")), BadValue, Some(1)),
        (
            t13(&format!("redteam = true\n{A}helpers = 1\n")),
            BadHelpers,
            Some(1),
        ),
        // 格式 14 才有的：退回幾次就換一個 AI 審。超出次數、沒有退回、不是審查、對話跟別格共用、別格占了換人要用的名字。
        (t13(&fresh14("a", "fresh_after = 2\n")), FieldNotAllowed, Some(1)),
        (t14(&fresh14("a", "fresh_after = 0\n")), BadFreshAfter, Some(1)),
        (t14(&fresh14("a", "fresh_after = 4\n")), BadFreshAfter, Some(1)),
        (t14(&fresh14("a", "fresh_after = \"2\"\n")), BadValue, Some(1)),
        (t14(&ai3("a", "gives = [\"review\"]\nfresh_after = 1\n")), BadFreshAfter, Some(1)),
        (t14(&ai3("a", "gives = [\"plan\"]\non_fail = { back_to = \"a\", max = 3 }\nfresh_after = 1\n")), BadFreshAfter, Some(1)),
        (t14(&format!("{}{}", ai3("b", "conversation = \"a\"\n"), fresh14("a", "fresh_after = 2\n"))), BadFreshAfter, Some(2)),
        (t14(&format!("{}{}", fresh14("a", "fresh_after = 2\n"), ai3("b", "conversation = \"a#2\"\n"))), BadFreshAfter, Some(1)),
        (t(&format!("{A}{G}reject_to = \"nowhere\"\n")), RejectToUnknown, Some(2)),
        (t(&format!("{G}reject_to = \"g\"\n{A}")), RejectToNotEarlier, Some(1)),
        (t(&format!("{G}reject_to = \"a\"\n{A}")), RejectToNotEarlier, Some(1)),
        // 合併後面的格子退回到合併那格或它前面：合併做了就退不回來。合併自己退回前面照收。
        (t(&format!("{A}{MERGE}[[step]]\nid = \"h\"\nkind = \"ai\"\nprompt = \"a.md\"\non_fail = {{ back_to = \"a\", max = 1 }}\n")), BackPastOneWay, Some(3)),
        (t(&format!("{A}{MERGE}{G}reject_to = \"m\"\n")), BackPastOneWay, Some(3)),
        (t(&format!("[facts.s]\ntype = \"string\"\n{A}")), FactSourceInvalid, None),
        (t(&format!("[facts.n]\ntype = \"int\"\ngiven = true\nset_by = \"p\"\n{P}")), FactSourceInvalid, None),
        (t(&format!("[facts.n]\ntype = \"int\"\nset_by = \"nowhere\"\n{A}")), FactSourceInvalid, None),
        // set_by 打錯字，而真的那一格有列這個事實：只報宣告那一筆。
        (t(&format!("[facts.n]\ntype = \"int\"\nset_by = \"pp\"\n{P}")), FactSourceInvalid, None),
        (t(&format!("[facts.n]\ntype = \"int\"\nset_by = \"a\"\n{A}")), FactSourceInvalid, None),
        (t(&format!("{N}[[step]]\nid = \"p\"\nkind = \"program\"\naction = \"fake-facts\"\n")), FactSourceInvalid, None),
        // 事實宣告成開工作時給，卻又有格子說要算它。
        (t(&format!("[facts.n]\ntype = \"int\"\ngiven = true\n{P}")), FactSourceInvalid, Some(1)),
        // 兩格都說要算同一個事實。
        (t(&format!("{N}{P}[[step]]\nid = \"q\"\nkind = \"program\"\naction = \"fake-facts\"\nsets = [\"n\"]\n")), FactSourceInvalid, Some(2)),
        (t(P), SetsUndeclared, Some(1)),
        (t(&when("{ fact = \"changed\", op = \"eq\", value = 1 }")), UnknownFact, Some(1)),
        (t(&format!("{N}{}{P}", when("{ fact = \"n\", op = \"gt\", value = 50 }"))), FactNotYetKnown, Some(1)),
        // 算出事實的那一格自己的條件也還用不到它。
        (t(&format!("{N}{P}when = [{{ fact = \"n\", op = \"gt\", value = 50 }}]\n")), FactNotYetKnown, Some(1)),
        (t(&format!("{GIVEN}{}", when("{ fact = \"s\", op = \"gt\", value = \"low\" }"))), OpTypeMismatch, Some(1)),
        (t(&format!("{GIVEN}{}", when("{ fact = \"s\", op = \"eq\", value = 3 }"))), OpTypeMismatch, Some(1)),
        (t(&format!("{N}{P}{}", when("{ fact = \"n\", op = \"eq\", value = true }"))), OpTypeMismatch, Some(2)),
        (t(&format!("{A}[[step]]\nid = \"c\"\nkind = \"children\"\nfrom = \"nowhere\"\n")), ChildrenFromInvalid, Some(2)),
        (t(&format!("[[step]]\nid = \"c\"\nkind = \"children\"\nfrom = \"a\"\n{A}")), ChildrenFromInvalid, Some(1)),
        (t(&format!("{G}[[step]]\nid = \"c\"\nkind = \"children\"\nfrom = \"g\"\n")), ChildrenFromInvalid, Some(2)),
        (t(&format!("{A}[[step]]\nid = \"c\"\nkind = \"children\"\nfrom = \"a\"\n[[step]]\nid = \"d\"\nkind = \"children\"\nfrom = \"c\"\n")), ChildrenFromInvalid, Some(3)),
        (t(&format!("{A}[[step]]\nid = \"c\"\nkind = \"children\"\nfrom = \"c\"\n")), ChildrenFromInvalid, Some(2)),
        (t("[[step]]\nid = \"p\"\nkind = \"program\"\naction = \"rm-rf\"\n"), UnknownAction, Some(1)),
        // 剩下的事與收尾關卡（格式 7）：要成對、照順序，兩格都不能被跳過，收尾是最後一格、不能退回。
        (t4(&left7("a", "")), FieldNotAllowed, Some(1)),
        (t5(&wrap7("")), FieldNotAllowed, Some(1)),
        (t7(&left7("a", "")), LeftoversInvalid, Some(1)),
        (t7(&wrap7("")), LeftoversInvalid, Some(1)),
        // 格式 8 才有的三種關卡。
        (t7(&G.replace("核准\"", "開始\"\nask = \"confirm_start\"")), FieldNotAllowed, Some(1)),
        (t7(&G.replace("核准\"", "改太多\"\nask = \"over_size\"")), FieldNotAllowed, Some(1)),
        (t7(&G.replace("核准\"", "改到別處\"\nask = \"outside\"")), FieldNotAllowed, Some(1)),
        // 格式 10 才有的關卡：寫在格式 9 會被指出要換新格式。
        (t7(&G.replace("核准\"", "看一眼\"\nask = \"ci_files\"")).replace("format = 7", "format = 9"), FieldNotAllowed, Some(1)),
        (t7(&format!("{}{}{}", left7("a", ""), left7("b", ""), wrap7(""))), LeftoversInvalid, Some(2)),
        (t7(&format!("{}{}{G}", left7("a", ""), wrap7(""))), LeftoversInvalid, Some(2)),
        (t7(&format!("{}{}", left7("a", ""), wrap7("reject_to = \"a\"\n"))), LeftoversInvalid, Some(2)),
        (t7(&format!("{GIVEN}{}{}", left7("a", ""), wrap7("when = [{ fact = \"s\", op = \"eq\", value = \"x\" }]\n"))), LeftoversInvalid, Some(2)),
        (t7(&format!("{GIVEN}{}{}", left7("a", "when = [{ fact = \"s\", op = \"eq\", value = \"x\" }]\n"), wrap7(""))), LeftoversInvalid, Some(1)),
        (t7(&format!("{}{}{}", ai3("p", GIVES), left7("a", ""), wrap7("locks_criteria = true\n"))), LeftoversInvalid, Some(3)),
        // 看結論的關卡（格式 17）：緊接在一定會做的交結論那格後面、退回就是那一格、自己不能被跳過。
        (t17(&format!("{}{}", hand17("a", ""), see17("reject_to = \"a\"\n"))).replace("format = 17", "format = 16"), FieldNotAllowed, Some(2)),
        (t17(&see17("")), ConclusionInvalid, Some(1)),
        (t17(&format!("{A}{}", see17("reject_to = \"a\"\n"))), ConclusionInvalid, Some(2)),
        (t17(&format!("{}{}{}", hand17("a", ""), ai3("b", ""), see17("reject_to = \"a\"\n"))), ConclusionInvalid, Some(3)),
        (t17(&format!("{GIVEN}{}{}", hand17("a", "when = [{ fact = \"s\", op = \"eq\", value = \"x\" }]\n"), see17("reject_to = \"a\"\n"))), ConclusionInvalid, Some(2)),
        (t17(&format!("{}{}", hand17("a", ""), see17(""))), ConclusionInvalid, Some(2)),
        (t17(&format!("{}{}{}", ai3("b", ""), hand17("a", ""), see17("reject_to = \"b\"\n"))), ConclusionInvalid, Some(3)),
        (t17(&format!("{GIVEN}{}{}", hand17("a", ""), see17("reject_to = \"a\"\nwhen = [{ fact = \"s\", op = \"eq\", value = \"x\" }]\n"))), ConclusionInvalid, Some(2)),
        // 指不到的退回、讀不出來的 gives 只由它們自己那條報，不多報一筆。
        (t17(&format!("{}{}", hand17("a", ""), see17("reject_to = \"nowhere\"\n"))), RejectToUnknown, Some(2)),
        (t17(&format!("{}{}", ai3("a", "gives = \"handoff\"\n"), see17("reject_to = \"a\"\n"))), BadValue, Some(1)),
        // 手冊記號（格式 18，只查新表）：寫錯的、舊格式用的、寫在寫作風格檔裡的。叫醒 AI 那格的提示詞一樣查。
        (t18(&mark18("bad-mark.md")), HandbookMark, Some(1)),
        (t18(&mark18("mark.md")).replace("format = 18", "format = 17"), HandbookMark, Some(1)),
        (t18(&format!("style = \"mark.md\"\n{A}")), HandbookMark, None),
        (kids(18, "", "open = true\nprompt = \"bad-mark.md\"\n"), HandbookMark, Some(1)),
        // 兩格用同一份：只報一筆。
        (t18(&format!("{}{}", mark18("bad-mark.md"), mark18("bad-mark.md").replace("\"a\"", "\"b\""))), HandbookMark, Some(1)),
        // 格式 11 才有的：看法、不收改檔；不收改檔的表不能開程式碼的資料夾、不能有要留改動的格子，值只收 true／false。
        (t11(A).replace("format = 11", "format = 10"), FieldNotAllowed, None),
        (t7(&ai3("a", "gives = [\"take\"]\n")).replace("format = 7", "format = 10"), FieldNotAllowed, Some(1)),
        (t11(A).replace("= true", "= \"yes\""), BadValue, None),
        (t11(&format!("{A}{}", act4("o", "open-workspace"))), CollectFlowInvalid, Some(2)),
        (t11(&keeps4("i")), CollectFlowInvalid, Some(1)),
        // 取回的順序（只查新表）：改的檔要留的那格後面緊接取回；取回前面要有不帶 when 的開分支。
        (t4(&format!("{}{}{G}", act4("b", "open-branch"), keeps4("i"))), CollectFlowInvalid, Some(2)),
        (t4(&format!("{}{}{}", act4("b", "open-branch"), keeps4("i"), act4("x", "fake-wait"))), CollectFlowInvalid, Some(2)),
        (t4(&format!("{}{}", keeps4("i"), act4("c", "collect-changes"))), CollectFlowInvalid, Some(2)),
        (t4(&format!("{}{}{}", act4("c", "collect-changes"), act4("b", "open-branch"), A)), CollectFlowInvalid, Some(1)),
        (t4(&format!("{GIVEN}{}when = [{{ fact = \"s\", op = \"eq\", value = \"x\" }}]\n{}{}", act4("b", "open-branch"), keeps4("i"), act4("c", "collect-changes"))), CollectFlowInvalid, Some(3)),
        (t4(&format!("{GIVEN}{}{}{}when = [{{ fact = \"s\", op = \"eq\", value = \"x\" }}]\n", act4("b", "open-branch"), keeps4("i"), act4("c", "collect-changes"))), CollectFlowInvalid, Some(2)),
    ]
}

#[test]
fn each_broken_table_reports_exactly_its_one_problem() {
    for (text, code, step) in cases() {
        let problems = check(&text).expect_err(&text);
        let found: Vec<_> = problems
            .iter()
            .map(|p| (p.code, p.step.as_ref().map(|s| s.0)))
            .collect();
        assert_eq!(found, vec![(code, step)], "{text}\n{problems:#?}");
    }
}

#[test]
fn every_problem_code_has_a_broken_table() {
    let covered: BTreeSet<ProblemCode> = cases().into_iter().map(|c| c.1).collect();
    let all: BTreeSet<ProblemCode> = ProblemCode::ALL.iter().copied().collect();
    assert!(all.len() > 20, "代號清單只有 {} 個，不對勁", all.len());
    let missing: Vec<_> = all.difference(&covered).collect();
    assert!(
        missing.is_empty(),
        "這些代號還沒有只錯那一處的表：{missing:?}"
    );
}

/// 訊息要指得出是哪個檔第幾行；寫對的記號、格式 18，照收。
#[test]
fn a_handbook_mark_problem_names_the_file_and_the_line() {
    let said = |text: &str| check(text).expect_err(text)[0].detail.clone();
    let bad = said(&t18(&mark18("bad-mark.md")));
    assert!(bad.starts_with("bad-mark.md 第 3 行"), "{bad}");
    let old = said(&t18(&mark18("mark.md")).replace("format = 18", "format = 17"));
    assert!(
        old.starts_with("mark.md 第 2 行") && old.contains("把 format 改成 18"),
        "{old}"
    );
    assert!(check(&t18(&mark18("mark.md"))).is_ok());
}

#[test]
fn three_problems_are_all_reported_at_once() {
    let text = t(&format!(
        "{A}on_fail = {{ back_to = \"plna\", max = 3 }}\n{G}reject_to = \"nowhere\"\n\
         [[step]]\nid = \"p\"\nkind = \"program\"\naction = \"rm-rf\"\n"
    ));
    let problems = check(&text).expect_err("三處錯");
    let found: Vec<_> = problems.iter().map(|p| (p.code, p.step.clone())).collect();
    let at = |n: usize, id: &str| Some((n, id.to_string()));
    let expected = vec![
        (BackToUnknown, at(1, "a")),
        (RejectToUnknown, at(2, "g")),
        (UnknownAction, at(3, "p")),
    ];
    assert_eq!(found, expected, "{problems:#?}");
}

#[test]
fn a_broken_step_does_not_hide_unrelated_problems() {
    // 「一處寫錯只報一筆」不能變成吞掉別處的錯：每一列是一份有好幾處錯的表、預期的每一筆（代號, 第幾格）。
    let s_typo = "[facts.s]\ntype = \"string\"\nset_by = \"pp\"\n";
    let gt = |fact: &str, value: &str| {
        format!("{A}when = [{{ fact = \"{fact}\", op = \"gt\", value = {value} }}]\n")
    };
    let no_id = "[[step]]\nkind = \"gate\"\ntitle = \"x\"\n";
    // 名字不合格（大寫）的格子；別處照抄同一個字去指它。
    let named = |id: &str, rest: &str| format!("[[step]]\nid = \"{id}\"\n{rest}");
    let later = named("Later", "kind = \"ai\"\nprompt = \"a.md\"\n");
    let n_by_plan = "[facts.n]\ntype = \"int\"\nset_by = \"Plan\"\n";
    let cases = [
        // 缺 id 的格子在後面，不可能是 back_to、reject_to、from 要指的那一格。
        (
            t(&format!(
                "{A}on_fail = {{ back_to = \"plna\", max = 1 }}\n{no_id}"
            )),
            vec![(BackToUnknown, Some(1)), (MissingField, Some(2))],
        ),
        (
            t(&format!(
                "{A}{G}reject_to = \"nowhere\"\n[[step]]\nid = \"c\"\nkind = \"children\"\nfrom = \"zzz\"\n{no_id}"
            )),
            vec![
                (RejectToUnknown, Some(2)),
                (ChildrenFromInvalid, Some(3)),
                (MissingField, Some(4)),
            ],
        ),
        // 缺 id 的是等你的格子，不可能是 set_by 要指的程式格子。
        (
            t(&format!("{s_typo}{A}{no_id}")),
            vec![(FactSourceInvalid, None), (MissingField, Some(2))],
        ),
        // 事實的來源寫錯，型別照樣拿來查用到它的條件。
        (
            t(&format!("{s_typo}{}", gt("s", "\"a\""))),
            vec![(FactSourceInvalid, None), (OpTypeMismatch, Some(1))],
        ),
        (
            t(&format!(
                "[facts.n]\ntype = \"int\"\n{}",
                gt("n", "\"many\"")
            )),
            vec![(FactSourceInvalid, None), (OpTypeMismatch, Some(1))],
        ),
        // 算出事實的那一格 kind 打錯：條件用得太早、型別不合照樣報。
        (
            t(&format!(
                "{N}{}[[step]]\nid = \"p\"\nkind = \"programm\"\nsets = [\"n\"]\n",
                gt("n", "true")
            )),
            vec![
                (FactNotYetKnown, Some(1)),
                (OpTypeMismatch, Some(1)),
                (UnknownKind, Some(2)),
            ],
        ),
        // 沒寫 id、kind 也讀不出來的格子可能就是 set_by 要指的程式格子：宣告那邊不多報。
        (
            t(&format!(
                "{N}[[step]]\nkind = \"programm\"\naction = \"fake-facts\"\nsets = [\"n\"]\n"
            )),
            vec![(MissingField, Some(1)), (UnknownKind, Some(1))],
        ),
        // 自己那一格沒寫 id：reject_to、from 只能指前面的格，不可能是指自己，找不到照樣報。
        (
            t("[[step]]\nkind = \"gate\"\ntitle = \"x\"\nreject_to = \"nowhere\"\n"),
            vec![(MissingField, Some(1)), (RejectToUnknown, Some(1))],
        ),
        (
            t(&format!(
                "{A}[[step]]\nkind = \"children\"\nfrom = \"zzz\"\n"
            )),
            vec![(MissingField, Some(2)), (ChildrenFromInvalid, Some(2))],
        ),
        // 格子的名字不合格，別處照抄同一個字去指它：照樣找得到那一格，位置、種類、sets 照查。
        (
            t(&format!(
                "{}[[step]]\nid = \"c\"\nkind = \"children\"\nfrom = \"Plan\"\n",
                named("Plan", "kind = \"gate\"\ntitle = \"x\"\n")
            )),
            vec![(BadName, Some(1)), (ChildrenFromInvalid, Some(2))],
        ),
        (
            t(&format!("{G}reject_to = \"Later\"\n{later}")),
            vec![(RejectToNotEarlier, Some(1)), (BadName, Some(2))],
        ),
        (
            t(&format!(
                "{A}on_fail = {{ back_to = \"Later\", max = 1 }}\n{later}"
            )),
            vec![(BackToLater, Some(1)), (BadName, Some(2))],
        ),
        (
            t(&format!(
                "{n_by_plan}{}",
                named("Plan", "kind = \"program\"\naction = \"fake-facts\"\n")
            )),
            vec![(FactSourceInvalid, None), (BadName, Some(1))],
        ),
        (
            t(&format!(
                "{n_by_plan}{}{}",
                gt("n", "50"),
                named(
                    "Plan",
                    "kind = \"program\"\naction = \"fake-facts\"\nsets = [\"n\"]\n"
                )
            )),
            vec![(FactNotYetKnown, Some(1)), (BadName, Some(2))],
        ),
    ];
    // 進度段混用：別格有錯（第 2 格少 title）也一起報，不用修完才冒出來。
    let mixed = t2(&format!(
        "{A}progress = \"plan\"\n[[step]]\nid = \"g\"\nkind = \"gate\"\nprogress = \"conclude\"\n"
    ));
    type Case = (String, Vec<(ProblemCode, Option<usize>)>);
    let cases: Vec<Case> = cases
        .into_iter()
        .chain([(mixed, vec![(MissingField, Some(2)), (BadValue, None)])])
        .collect();
    for (text, expected) in cases {
        let problems = check(&text).expect_err(&text);
        let found: Vec<_> = problems
            .iter()
            .map(|p| (p.code, p.step.as_ref().map(|s| s.0)))
            .collect();
        assert_eq!(found, expected, "{text}\n{problems:#?}");
    }
}

#[test]
fn set_by_problem_says_which_rule_was_broken() {
    // 來源不對的幾種情況共用同一個代號，只有訊息分得出是哪一種，所以這裡比訊息裡的那幾個字。
    let by = |step: &str| format!("[facts.n]\ntype = \"int\"\nset_by = \"{step}\"\n");
    let gate = "[[step]]\nid = \"Plan\"\nkind = \"gate\"\ntitle = \"x\"\n";
    let cases = [
        (t(&format!("{}{A}", by("nowhere"))), "表裡沒有這一格"),
        (t(&format!("{}{A}", by("a"))), "不是程式格子"),
        // 那一格的名字不合格，照抄同一個字去指它：說的還是「不是程式格子」，不是「沒有這一格」。
        (t(&format!("{}{gate}", by("Plan"))), "不是程式格子"),
        (
            t(&format!(
                "{}[[step]]\nid = \"p\"\nkind = \"program\"\naction = \"fake-facts\"\n",
                by("p")
            )),
            "sets 沒列 n",
        ),
    ];
    for (text, words) in cases {
        let problems = check(&text).expect_err(&text);
        let details: Vec<_> = problems
            .iter()
            .filter(|p| p.code == FactSourceInvalid)
            .map(|p| p.detail.as_str())
            .collect();
        assert_eq!(details.len(), 1, "{text}\n{problems:#?}");
        assert!(details[0].contains(words), "{text}\n{problems:#?}");
    }
}

#[test]
fn edge_cases_that_are_allowed_are_not_reported() {
    // 每一列都是合格的表，擋的是規則寫過頭。
    let fine = [
        ("表只有一格 gate", t(G)),
        (
            "改的檔要留的那格是最後一格（沒有下一格要還原）",
            t4(&keeps4("i")),
        ),
        (
            "開分支、改的檔要留、緊接取回、取回不過退回實作",
            t4(&format!(
                "{}{}{}on_fail = {{ back_to = \"i\", max = 2 }}\n{G}",
                act4("b", "open-branch"),
                keeps4("i"),
                act4("c", "collect-changes")
            )),
        ),
        (
            "back_to 指自己",
            t(&format!("{A}on_fail = {{ back_to = \"a\", max = 1 }}\n")),
        ),
        (
            "max 在上限",
            t(&format!("{A}on_fail = {{ back_to = \"a\", max = 20 }}\n")),
        ),
        ("when 是空清單", t(&format!("{A}when = []\n"))),
        ("timeout_min 是 1", t(&format!("{A}timeout_min = 1\n"))),
        ("宣告了沒人用的事實", t(&format!("{GIVEN}{A}"))),
        (
            "事實算出來之後才用",
            t(&format!(
                "{N}{P}{}",
                "[[step]]\nid = \"b\"\nkind = \"gate\"\ntitle = \"x\"\nwhen = [{ fact = \"n\", op = \"le\", value = 50 }]\n"
            )),
        ),
        (
            "children 取自前面的 ai",
            t(&format!(
                "{A}[[step]]\nid = \"c\"\nkind = \"children\"\nfrom = \"a\"\n"
            )),
        ),
        (
            "路徑在子資料夾",
            t("[[step]]\nid = \"a\"\nkind = \"ai\"\nprompt = \"prompts/a..b.md\"\n"),
        ),
    ];
    let fine2 = [
        ("格式 2 不寫新欄位", t2(&format!("{A}{G}"))),
        (
            "格式 2 關卡標種類、每格標進度段",
            t2(&format!(
                "{A}progress = \"plan\"\n{G}ask = \"approve_plan\"\nprogress = \"approve\"\n"
            )),
        ),
        (
            "格式 2 只有幾格標進度段",
            t2(&format!("{A}progress = \"research\"\n{G}")),
        ),
    ];
    let fine3 = [
        ("格式 3 不寫新欄位", t3(&format!("{A}{G}"))),
        (
            "交、鎖、判各一，鎖之後還能再交（要再核准才換上）",
            t3(&format!(
                "{}{}{}{}{}",
                ai3("a", GIVES),
                lock3("g"),
                ai3("b", "gives_criteria = false\n"),
                ai3("c", CHECKS),
                ai3("d", GIVES)
            )),
        ),
        (
            "鎖的關卡前面有兩格交",
            t3(&format!(
                "{}{}{}",
                ai3("a", GIVES),
                ai3("b", GIVES),
                lock3("g")
            )),
        ),
    ];
    let fine4 = [
        ("格式 4 不寫新欄位", t4(&format!("{A}{G}"))),
        (
            "空的清單等於沒寫",
            t4(&format!(
                "{}{}",
                ai3("a", "gives = []\nreads = []\nkeeps_changes = false\n"),
                checks4("pick = []\n")
            )),
        ),
        (
            "格式 3 的欄位照樣能寫",
            t4(&format!(
                "{}{}{}",
                ai3("a", GIVES),
                lock3("g"),
                ai3("c", CHECKS)
            )),
        ),
    ];
    for (what, text) in fine.into_iter().chain(fine2).chain(fine3).chain(fine4) {
        let table = check(&text).unwrap_or_else(|problems| panic!("{what}：{problems:#?}"));
        assert!(!table.steps.is_empty(), "{what}");
    }
}

#[test]
fn problem_line_names_the_step_and_the_code() {
    let text = t(&format!("{A}on_fail = {{ back_to = \"plna\", max = 3 }}\n"));
    let line = check(&text).expect_err("寫錯的表")[0].to_string();
    assert!(line.starts_with("第 1 格 a〔BackToUnknown〕："), "{line}");
}

#[test]
fn action_names_are_unique() {
    let names: BTreeSet<&str> = ACTIONS.iter().map(|a| a.name).collect();
    assert!(names.len() > 5, "動作名單只有 {} 個，不對勁", names.len());
    assert_eq!(names.len(), ACTIONS.len(), "內建動作名單有重複的名字");
}

#[test]
fn format_two_fields_are_read_into_the_table() {
    let text = t2(&format!(
        "{A}progress = \"implement\"\n{G}ask = \"merge\"\nprogress = \"merge\"\n"
    ));
    let table = check(&text).expect("合格的格式 2 表");
    assert_eq!(table.format, 2);
    assert_eq!(table.steps[0].progress.as_deref(), Some("implement"));
    let foreman_core::table::Body::Gate { ask, .. } = &table.steps[1].body else {
        panic!("第 2 格應該是關卡");
    };
    assert_eq!(ask.as_deref(), Some("merge"));
    // 格式 1 的表兩個欄位一律是空的。
    let old = check(&t(&format!("{A}{G}"))).expect("合格的格式 1 表");
    assert_eq!(old.format, 1);
    assert!(old.steps.iter().all(|s| s.progress.is_none()));
}

#[test]
fn mixed_progress_names_steps_by_number() {
    // 第 1 格沒寫 id、兩格同名都要指得出是哪一格。
    let no_id = t2(
        "[[step]]\nkind = \"gate\"\ntitle = \"x\"\nprogress = \"plan\"\n[[step]]\nid = \"b\"\nkind = \"gate\"\ntitle = \"x\"\nprogress = \"research\"\n",
    );
    let same = t2(&format!(
        "{G}progress = \"plan\"\n{G}progress = \"research\"\n"
    ));
    for (text, words) in [
        (no_id, "第 1 格 寫 plan（一般工作），第 2 格 b 寫 research"),
        (same, "第 1 格 g 寫 plan（一般工作），第 2 格 g 寫 research"),
    ] {
        let problems = check(&text).expect_err(&text);
        let mixed: Vec<_> = problems.iter().filter(|p| p.field == "progress").collect();
        assert_eq!(mixed.len(), 1, "{problems:#?}");
        assert!(mixed[0].detail.contains(words), "{:#?}", mixed[0]);
    }
}

#[test]
fn newer_field_says_which_format_to_switch_to() {
    // 格式 2 的欄位寫在格式 1 說改成 2；格式 3 的寫在格式 1、2 都說改成 3。
    for (text, words) in [
        (t(&format!("{G}ask = \"merge\"\n")), "format 改成 2"),
        (t(&lock3("g")), "format 改成 3"),
        (t2(&ai3("a", CHECKS)), "format 改成 3"),
        (t3(&ai3("a", "keeps_changes = true\n")), "format 改成 4"),
    ] {
        let problems = check(&text).expect_err(&text);
        assert!(problems[0].detail.contains(words), "{problems:#?}");
    }
}

#[test]
fn criteria_flags_are_read_into_the_table() {
    let text = t3(&format!(
        "{}{}{}",
        ai3("a", GIVES),
        lock3("g"),
        ai3("c", CHECKS)
    ));
    let table = check(&text).unwrap();
    let flags: Vec<(bool, bool, bool)> = table
        .steps
        .iter()
        .map(|st| match &st.body {
            foreman_core::table::Body::Ai {
                gives_criteria,
                checks_criteria,
                ..
            } => (*gives_criteria, *checks_criteria, false),
            foreman_core::table::Body::Gate { locks_criteria, .. } => {
                (false, false, *locks_criteria)
            }
            _ => (false, false, false),
        })
        .collect();
    assert_eq!(
        flags,
        [
            (true, false, false),
            (false, false, true),
            (false, true, false)
        ]
    );
}

/// 退回幾次就換人審：寫了照寫的（1 到 `on_fail.max` 都收），沒寫是不換；早一號的表寫了要說改成 14。
#[test]
fn when_to_change_the_reviewer_is_read_into_the_table() {
    let text = t14(&format!(
        "{}{}{}",
        fresh14("a", "fresh_after = 1\n"),
        fresh14("b", "fresh_after = 3\n"),
        fresh14("c", "")
    ));
    let table = check(&text).unwrap();
    let got: Vec<Option<u32>> = table
        .steps
        .iter()
        .map(foreman_core::table::Step::fresh_after)
        .collect();
    assert_eq!(got, [Some(1), Some(3), None]);
    let problems = check(&text.replace("format = 14", "format = 13")).unwrap_err();
    assert!(
        problems[0].detail.contains("把 format 改成 14"),
        "{problems:#?}"
    );
}

/// 准派幾個小幫手：寫了照寫的，沒寫是 0（不准派）；別種格子不能寫。
#[test]
fn helpers_are_read_into_the_table() {
    use foreman_core::table::Body;
    let text = t13(&format!("{}{}", ai3("a", "helpers = 4\n"), ai3("b", "")));
    let table = check(&text).unwrap();
    let got: Vec<u32> = (table.steps.iter())
        .map(|s| match &s.body {
            Body::Ai { helpers, .. } => *helpers,
            other => panic!("應該是 AI：{other:?}"),
        })
        .collect();
    assert_eq!(got, [4, 0]);
    let gate = "[[step]]\nid = \"g\"\nkind = \"gate\"\ntitle = \"核准\"\nhelpers = 4\n";
    let problems = check(&t13(gate)).unwrap_err();
    assert_eq!(problems[0].detail, "gate 這種格子不能寫 helpers");
    // 早一號的表寫了要說改成 13，不能當合格、又默默當成不准派。
    let early = text.replace("format = 13", "format = 12");
    let problems = check(&early).unwrap_err();
    assert_eq!(
        problems[0].code,
        ProblemCode::FieldNotAllowed,
        "{problems:#?}"
    );
    assert!(
        problems[0].detail.contains("把 format 改成 13"),
        "{problems:#?}"
    );
}

#[test]
fn format_four_fields_are_read_into_the_table() {
    use foreman_core::table::{Body, Pick};
    let text = t4(&format!(
        "{}{}{}",
        ai3("a", "gives = [\"plan\", \"mockup\"]\n"),
        ai3("b", "reads = [\"a\"]\nkeeps_changes = true\n"),
        pick4("{ paths = [\"web/\", \"Cargo.lock\"], run = [\"web\", \"rust\"] }"),
    ));
    // 改的檔要留的那格後面沒緊接取回：新表開不了，舊工作照樣讀得回來（這支只看欄位讀進來沒）。
    assert!(check(&text).is_err());
    let table = parse(&text).unwrap();
    let ai = |n: usize| match &table.steps[n].body {
        Body::Ai {
            gives,
            reads,
            keeps_changes,
            ..
        } => (gives.clone(), reads.clone(), *keeps_changes),
        other => panic!("第 {} 格應該是 AI：{other:?}", n + 1),
    };
    let words = |list: &[&str]| list.iter().map(ToString::to_string).collect::<Vec<_>>();
    assert_eq!(ai(0), (words(&["plan", "mockup"]), Vec::new(), false));
    assert_eq!(ai(1), (Vec::new(), words(&["a"]), true));
    let Body::Program { pick, .. } = &table.steps[2].body else {
        panic!("第 3 格應該是程式");
    };
    assert_eq!(
        pick,
        &[Pick {
            paths: words(&["web/", "Cargo.lock"]),
            run: words(&["web", "rust"])
        }]
    );
    // 每一種文字與示意圖都收（字的正本在 `said`）。
    for word in foreman_core::said::TEXT_KINDS
        .iter()
        .chain([&foreman_core::said::MOCKUP])
    {
        let one = ai3("a", &format!("gives = [\"{word}\"]\n"));
        check(&t4(&one).replace("format = 4", "format = 11")).unwrap();
    }
}

/// 講解不是步驟表叫得動的：寫進 `gives` 要擋（要不要交由程式看工作標了什麼決定）。
#[test]
fn a_table_cannot_ask_for_the_explanation() {
    let one = ai3("a", "gives = [\"review\", \"explain\"]\n");
    let problems = check(&t4(&one).replace("format = 4", "format = 11")).unwrap_err();
    assert_eq!(problems.len(), 1, "{problems:#?}");
    assert_eq!(problems[0].field, "gives[1]");
}

/// 改完的畫面（`shots`）格式 9 才收；跟示意圖同一格不收（圖都列在同一欄，分不出哪張是哪種），拆成兩格就行。
#[test]
fn ui_shots_need_format_nine_and_their_own_step() {
    let t9 = |rest: &str| t4(rest).replace("format = 4", "format = 9");
    let shots = ai3("a", "gives = [\"shots\"]\n");
    let two = ai3("b", "gives = [\"mockup\"]\n");
    check(&t9(&format!("{shots}{two}"))).unwrap();
    let same = t9(&ai3("a", "gives = [\"mockup\", \"shots\"]\n"));
    let old = t4(&shots).replace("format = 4", "format = 8");
    for (text, field, says) in [(old, "gives[0]", "9"), (same, "gives", "拆成兩格")] {
        let problems = check(&text).unwrap_err();
        assert_eq!(problems.len(), 1, "{problems:#?}");
        assert_eq!(problems[0].field, field);
        assert!(problems[0].detail.contains(says), "{problems:#?}");
    }
}

/// 清單裡前面有一個型別就不對：後面的照樣用表裡的位置報，不重新編號。
#[test]
fn list_problems_keep_their_place_in_the_list() {
    let text = t4(&format!(
        "{}{}",
        ai3("a", "gives = [3, \"poem\"]\n"),
        ai3("b", "reads = [3, \"nowhere\"]\n")
    ));
    let fields: Vec<String> = check(&text)
        .unwrap_err()
        .into_iter()
        .map(|p| p.field)
        .collect();
    assert_eq!(fields, ["gives[0]", "gives[1]", "reads[0]", "reads[1]"]);
}

#[test]
fn an_open_children_step_takes_no_list_and_needs_format_12() {
    let codes = |text: String| -> Vec<(ProblemCode, String)> {
        let problems = check(&text).unwrap_err();
        problems.into_iter().map(|p| (p.code, p.field)).collect()
    };
    let body = |text: String| check(&text).unwrap().steps.pop().unwrap().body;
    let open = Body::Children {
        from: None,
        open: true,
        wake: None,
    };
    assert_eq!(body(kids(12, "", "open = true\n")), open);
    let listed = Body::Children {
        from: Some("a".into()),
        open: false,
        wake: None,
    };
    assert_eq!(body(kids(12, A, "from = \"a\"\n")), listed);
    assert_eq!(body(kids(12, A, "from = \"a\"\nopen = false\n")), listed);
    // 格式 11 只報要改格式，不叫人補 from。
    let old = check(&kids(11, "", "open = true\n")).unwrap_err();
    assert_eq!(old.len(), 1, "{old:#?}");
    assert_eq!(old[0].code, FieldNotAllowed);
    assert!(old[0].detail.contains("把 format 改成 12"), "{old:#?}");
    // 開著又寫清單。
    let both = vec![(ChildrenFromInvalid, "from".to_string())];
    assert_eq!(codes(kids(12, A, "from = \"a\"\nopen = true\n")), both);
    // 沒開著、也沒寫清單：照舊缺 from。
    let none = vec![(MissingField, "from".to_string())];
    assert_eq!(codes(kids(12, "", "")), none);
    assert_eq!(codes(kids(12, "", "open = false\n")), none);
    // 寫在別種格子上、寫成字。
    let on_ai = t(A).replace("format = 1\n", "format = 12\n") + "open = true\n";
    assert_eq!(codes(on_ai), vec![(FieldNotAllowed, "open".to_string())]);
    let word = codes(kids(12, "", "open = \"yes\"\n"));
    assert!(word.iter().any(|(_, f)| f == "open"), "{word:?}");
}

#[test]
fn an_open_children_step_may_name_a_prompt_from_format_15() {
    let codes = |text: String| -> Vec<(ProblemCode, String)> {
        let problems = check(&text).unwrap_err();
        problems.into_iter().map(|p| (p.code, p.field)).collect()
    };
    let wake = |text: String| match check(&text).unwrap().steps.pop().unwrap().body {
        Body::Children { wake, .. } => wake,
        other => panic!("{other:?}"),
    };
    let full = "open = true\nprompt = \"a.md\"\nmodel = \"opus\"\ntimeout_min = 30\n";
    let spec = WakeSpec {
        prompt: "a.md".into(),
        model: Some("opus".into()),
        timeout_min: Some(30),
    };
    assert_eq!(wake(kids(15, "", full)), Some(spec));
    // 沒寫提示詞是不叫，不算錯。
    assert_eq!(wake(kids(15, "", "open = true\n")), None);
    // 只寫了另外兩個：沒有提示詞可用，報出來。
    let alone = codes(kids(15, "", "open = true\ntimeout_min = 30\n"));
    assert_eq!(alone, [(MissingField, "prompt".to_string())]);
    // 照清單開的格子不收。
    let listed = codes(kids(15, A, "from = \"a\"\nprompt = \"a.md\"\n"));
    assert_eq!(listed, [(FieldNotAllowed, "prompt".to_string())]);
    // 格式 14 只報要改格式。
    let old = check(&kids(14, "", "open = true\nprompt = \"a.md\"\n")).unwrap_err();
    assert_eq!(old.len(), 1, "{old:#?}");
    assert!(old[0].detail.contains("把 format 改成 15"), "{old:#?}");
}

/// 看板要的三個欄位：格式 16 才收，字只有固定那幾個，說明卡只有 AI 格子能寫。
#[test]
fn board_fields_are_from_format_16() {
    let table = |format: u32, head: &str, step: &str| {
        format!("format = {format}\nname = \"t\"\ntitle = \"x\"\n{head}{A}{step}")
    };
    let codes = |text: String| -> Vec<(ProblemCode, String)> {
        let problems = check(&text).unwrap_err();
        problems.into_iter().map(|p| (p.code, p.field)).collect()
    };
    let (kind, marks) = (
        "work_type = \"fix\"\n",
        "column = \"make\"\ncard = \"ask\"\n",
    );
    let t = check(&table(16, kind, marks)).unwrap();
    assert_eq!(t.work_type.as_deref(), Some("fix"));
    assert_eq!(t.steps[0].column.as_deref(), Some("make"));
    assert_eq!(t.steps[0].card(), Some("ask"));
    let bare = check(&table(16, "", "")).unwrap();
    assert_eq!(
        (bare.work_type.as_ref(), bare.steps[0].card()),
        (None, None)
    );

    let old = check(&table(15, kind, marks)).unwrap_err();
    assert_eq!(old.len(), 3, "{old:#?}");
    for p in &old {
        assert_eq!(p.code, FieldNotAllowed);
        assert!(p.detail.contains("把 format 改成 16"), "{p:?}");
    }
    let words = "column = \"todo\"\ncard = \"yes\"\n";
    let wrong = codes(table(16, "work_type = \"bug\"\n", words));
    let want = ["work_type", "column", "card"].map(|f| (BadValue, f.to_string()));
    assert_eq!(wrong, want);
    let gate = "\n[[step]]\nid = \"g\"\nkind = \"gate\"\ntitle = \"看\"\ncolumn = \"make\"\ncard = \"ask\"\n";
    let on_gate = codes(table(16, "", gate));
    assert_eq!(on_gate, [(FieldNotAllowed, "card".to_string())]);
}

#[test]
fn unknown_format_says_which_formats_are_known() {
    let problems = check(&format!("format = 19\nname = \"t\"\ntitle = \"x\"\n{A}")).unwrap_err();
    assert!(
        problems[0]
            .detail
            .contains("只讀得懂格式 1、2、3、4、5、6、7、8、9、10、11、12、13、14、15、16、17、18"),
        "{problems:#?}"
    );
}

/// 網頁格式的說明檔：`ask` 與 `progress` 准寫的字跟它講好，那份是另一邊的正本。
fn web_format() -> String {
    let path = concat!(env!("CARGO_MANIFEST_DIR"), "/../../web/format/README.md");
    std::fs::read_to_string(path).unwrap()
}

#[test]
fn asks_match_the_gate_rows_of_the_web_format() {
    // 「等你」對照表裡「關卡標…」那幾列，一列一種關卡；有 you.kind 的那幾列，字要跟 ASKS 的一樣。
    let rows: Vec<String> = web_format()
        .lines()
        .filter(|l| l.starts_with("| `waiting_you`＋") && l.contains("，關卡標"))
        .map(str::to_string)
        .collect();
    assert_eq!(
        rows.len(),
        ASKS.len(),
        "網頁格式的關卡種類有 {} 列，ASKS 有 {} 個：{rows:#?}",
        rows.len(),
        ASKS.len()
    );
    let (mut kinds, mut scopes) = (0, 0);
    for row in &rows {
        let cells: Vec<&str> = row.split('|').map(str::trim).collect();
        // 第 0 格是開頭的 |，往後依序是 內部、place、state、you.kind。
        let kind = cells[4];
        if kind == "—" {
            continue;
        }
        kinds += 1;
        // 改太多行、改到不能改的地方兩種關卡在畫面上是同一類。
        if kind == "scope" {
            scopes += 1;
            continue;
        }
        assert!(
            ASKS.contains(&kind),
            "網頁格式的 you.kind {kind} 不在 ASKS：{row}"
        );
    }
    // 只有「等你按開始」「收尾」那兩列沒有 you.kind。
    assert_eq!((kinds, scopes), (ASKS.len() - 2, 2), "{rows:#?}");
}

#[test]
fn progress_words_match_the_web_format_in_order() {
    let text = web_format();
    let line = text
        .lines()
        .find(|l| l.starts_with("`{track, at}`"))
        .expect("網頁格式的 progress 那一節");
    let between = |open: &str| -> Vec<String> {
        let start = line.find(open).unwrap() + open.len();
        let end = start + line[start..].find('）').unwrap();
        line[start..end].split('・').map(str::to_string).collect()
    };
    // 網頁格式寫中文，這裡把中文對到表裡寫的字，再跟常數比個數與順序。
    let words = |cn: Vec<String>| -> Vec<&'static str> {
        cn.iter()
            .map(|w| match w.as_str() {
                "計畫" => "plan",
                "核准" => "approve",
                "實作" => "implement",
                "審查" => "review",
                "合併" => "merge",
                "查資料" => "research",
                "初步看法" => "first_take",
                "定結論" => "conclude",
                other => panic!("網頁格式多了一段 {other}，對照與常數要一起加"),
            })
            .collect()
    };
    assert_eq!(words(between("一般工作五格：")), PROGRESS_WORK);
    assert_eq!(words(between("討論線三格：")), PROGRESS_TOPIC);
}

/// 擺對的看結論關卡讀得進來，`ask` 與退回到哪一格都在。
#[test]
fn a_conclusion_gate_right_after_the_conclusion_is_read() {
    let t = check(&t17(&format!(
        "{A}{}{}",
        hand17("c", ""),
        see17("reject_to = \"c\"\n")
    )))
    .unwrap();
    assert!(
        matches!(&t.steps[2].body, Body::Gate { ask: Some(a), reject_to: Some(r), .. } if a == CONCLUSION && r == "c"),
        "{:?}",
        t.steps[2]
    );
}

/// 寫作風格檔跟提示詞、詞表一起收進凍結的檔；格子讀得出要查哪幾格。
#[test]
fn style_and_word_list_are_collected_with_the_table() {
    let text = t4(&format!(
        "style = \"s.md\"\n{}",
        words4("script = \"w.txt\"\nreads = [\"a\"]\n")
    ));
    let read = |rel: &str| Ok(format!("{rel} 的內容"));
    let (_, frozen) = foreman_core::snapshot::freeze(&text, &read).unwrap();
    assert_eq!(frozen.table.style.as_deref(), Some("s.md"));
    let files: Vec<&str> = frozen.files.keys().map(String::as_str).collect();
    assert_eq!(files, ["a.md", "s.md", "w.txt"]);
    let foreman_core::table::Body::Program { reads, .. } = &frozen.table.steps[1].body else {
        panic!("第 2 格應該是程式");
    };
    assert_eq!(reads, &["a"]);
}

#[test]
fn shown_names_use_the_label_then_the_gate_title_then_the_id() {
    let table = check(&t4(&format!(
        "{}{}[[step]]\nid = \"g\"\nkind = \"gate\"\ntitle = \"核准計畫\"\n[[step]]\nid = \"h\"\nkind = \"gate\"\ntitle = \"合併\"\nlabel = \"等你同意合併\"\n",
        ai3("a", "label = \"寫計畫\"\n"),
        ai3("b", "")
    )))
    .unwrap();
    let names: Vec<&str> = table
        .steps
        .iter()
        .map(foreman_core::table::Step::shown_name)
        .collect();
    assert_eq!(names, ["寫計畫", "b", "核准計畫", "等你同意合併"]);
    assert_eq!(table.short_title(), "示範");
    let mut long = table.clone();
    long.title = "改一段程式：確認方向、寫計畫".to_string();
    assert_eq!(long.short_title(), "改一段程式");
}
