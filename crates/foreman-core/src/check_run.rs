//! 一輪檢查怎麼判：檢查腳本跑完一次（或紅了再單獨重跑一次）之後，算這一格是過、不過（退回給 AI）還是停下等你。
//! 跑腳本、讀回報檔由背景動作做（`crates/foreman/src/engine/program/run_checks.rs`），這裡只看它交進來的結果。
//!
//! 一輪分兩小段：第一次跑（`first`），有紅的就只把紅的那幾個單獨再跑一次（`rerun`）。重跑就過的記成「不穩」，
//! 這一輪照樣算過；同一個測試在這件工作裡第二次不穩就停下等你（`judge`）。你按重試放行、或查停下原因的 AI
//! 判「再跑一次多半會過」由程式重跑之後，從頭數。
//! 步驟表照改了哪些路徑只挑一部分檢查時，那部分過了就交出去、不跑全套（全套由專案在主分支上自己跑）；
//! 挑到的那部分一個都沒測到（`ran_nothing`）才接著跑全套，所以一格可能有兩輪；`judge` 看全部幾輪一起判。
//!
//! 判的先後（`judge`）：第二次不穩（不管過不過都停）→ 重跑後還紅（不過）→ 最後一輪共 0 個或全部跳過（停，不管是不是全套）→ 過。
//! 腳本起不來（沒寫回報、回報讀不懂、結束碼不是 0 卻沒有紅的）在 `first`、`rerun` 就回原因，背景動作照它退回給 AI。

use crate::check_report::CheckReport;
use std::collections::BTreeMap;

/// 原因裡附幾行輸出。
pub const TAIL_LINES: usize = 20;

/// 附的輸出一行最多幾個字，超過留頭尾各一半（頭尾最常寫著錯在哪）。這段會進給 AI 的題目，腳本一直印字不換行時
/// 一行可以有 1 MB。平常最長一行不到 200 字；收到「截掉看不懂」的回報再調大。
pub const LINE_CHARS: usize = 1000;

/// 附的輸出整段最多幾個字（截掉說明那幾個字、換行不算），超過從最舊的整行丟。平常整段約 1,500 字，
/// 8,000 是它的五倍，題目也不會被它撐大；收到「前面被丟掉的才是原因」的回報再調大。
pub const TAIL_CHARS: usize = 8000;

/// 腳本跑一次的樣子：結束碼（被訊號砍掉、起不來是 `None`）、回報（沒寫或讀不懂是原因）、輸出（標準輸出與標準錯誤）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Attempt {
    pub code: Option<i32>,
    pub report: Result<CheckReport, String>,
    pub output: String,
}

/// 第一次跑完怎麼辦。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum First {
    /// 沒有紅的：這一輪過（零個測試、全部跳過留給 `judge` 看是不是全套那輪）。
    Clean,
    /// 這幾個紅了，單獨再跑一次。
    Rerun(Vec<String>),
}

/// 一輪跑完的樣子（`first` 加上重跑的結果）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Round {
    /// 第一次跑的回報：共幾個、跳過哪幾個照它。
    pub report: CheckReport,
    /// 重跑之後還紅的。
    pub red: Vec<String>,
    /// 紅了、單獨重跑就過的（還紅那幾個以外、重跑過的那幾個）。
    pub flaky: Vec<String>,
    /// 第一次跑輸出的最後幾行：有不穩時停下的原因要引它（舊工具只留重跑那次的輸出，看不到第一次怎麼紅）。
    pub first_tail: String,
    /// 這輪是不是全套（沒挑）。
    pub full: bool,
}

/// 這件工作之前不穩過的一個測試：名字與那次第一次紅的最後幾行。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Before {
    pub name: String,
    pub first_red: String,
}

/// 這一格的結論。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Verdict {
    Pass,
    /// 不過：照步驟表退回給 AI；原因給 AI 看。
    Fail(String),
    /// 停下等你；原因給你看。
    Stop(String),
}

impl Verdict {
    /// 資料檔 `checks.outcome` 的寫法。
    pub fn code(&self) -> &'static str {
        match self {
            Verdict::Pass => PASSED,
            Verdict::Fail(_) => FAILED,
            Verdict::Stop(_) => STOPPED,
        }
    }
}

/// `checks.outcome` 的三種值。
pub const PASSED: &str = "passed";
pub const FAILED: &str = "failed";
pub const STOPPED: &str = "stopped";

/// 好幾輪併成存進資料檔的一份（見 `saved`）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Saved {
    pub total: u32,
    pub red: Vec<String>,
    pub skipped: Vec<String>,
    /// 每一輪的不穩接起來：同一個名字兩輪都不穩算兩次。
    pub flaky: Vec<String>,
    /// 不穩那輪第一次跑的最後幾行；兩輪都有不穩取後面那輪（全套）。沒有不穩是 `None`。
    pub first_red: Option<String>,
    pub full: bool,
}

/// 輸出的最後 `TAIL_LINES` 行。每行、整段各有上限，截掉的地方寫明截了多少；沒超過的一字不變。
pub fn tail(output: &str) -> String {
    let lines: Vec<&str> = output.lines().collect();
    let from = lines.len().saturating_sub(TAIL_LINES);
    let mut kept: Vec<String> = Vec::new();
    let mut size = 0;
    // 從最新的往回收，收到放不下為止。一行的上限比整段小，至少留得到最後一行。
    for line in lines[from..].iter().rev() {
        let (line, chars) = short(line);
        if size + chars > TAIL_CHARS {
            break;
        }
        size += chars;
        kept.push(line);
    }
    let left = lines.len() - from - kept.len();
    if left > 0 {
        kept.push(format!("（前面 {left} 行太長，沒列）"));
    }
    kept.reverse();
    kept.join("\n")
}

/// 一行超過 `LINE_CHARS` 時留頭尾各一半、中間寫截掉幾字。回那一行與留下的原文字數。照字數切，不會切在字中間。
fn short(line: &str) -> (String, usize) {
    let chars = line.chars().count();
    if chars <= LINE_CHARS {
        return (line.to_string(), chars);
    }
    let half = LINE_CHARS / 2;
    let head: String = line.chars().take(half).collect();
    let end: String = line.chars().skip(chars - half).collect();
    let cut = chars - 2 * half;
    (
        format!("{head}…（這行太長，中間截掉 {cut} 字）…{end}"),
        2 * half,
    )
}

/// 腳本起不來的原因（給 AI 看：多半是改到編譯不過）。
fn unusable(a: &Attempt, why: &str) -> String {
    let code = match a.code {
        Some(c) => format!("結束碼 {c}"),
        None => "沒有結束碼".to_string(),
    };
    format!(
        "檢查腳本沒寫出看得懂的回報（{code}）：{why}。最後 {TAIL_LINES} 行輸出：\n{}",
        tail(&a.output)
    )
}

/// 第一次跑完：回要不要重跑；起不來回原因。
pub fn first(a: &Attempt) -> Result<First, String> {
    let report = a.report.as_ref().map_err(|why| unusable(a, why))?;
    if !report.red.is_empty() {
        return Ok(First::Rerun(report.red.clone()));
    }
    if a.code != Some(0) {
        return Err(unusable(a, "結束碼表示不過，回報卻沒有紅的"));
    }
    Ok(First::Clean)
}

/// 單獨重跑 `only` 之後還紅的那幾個；回報讀不懂回原因。
///
/// 只看 `only` 裡的名字：在 `red` 的還紅；在 `skipped` 的沒重跑到，照樣當還紅（不讓「沒跑到」變成不穩）；
/// 回報說一個都沒跑（共 0 個）時全部當還紅。`red` 裡多了名單外的不看（測試工具用「名字含這段字」挑，可能多跑到相近的），
/// 結束碼與 `total` 不比。回報只列紅的與跳過的，過了的不列，所以沒出現在兩個清單裡的就算重跑過了。
pub fn rerun(only: &[String], again: &Attempt) -> Result<Vec<String>, String> {
    let report = again.report.as_ref().map_err(|why| unusable(again, why))?;
    if report.total == 0 {
        return Ok(only.to_vec());
    }
    Ok(only
        .iter()
        .filter(|n| report.red.contains(n) || report.skipped.contains(n))
        .cloned()
        .collect())
}

/// 一輪：第一次跑的回報、重跑後還紅的（沒重跑傳 `None`）、第一次的輸出。
pub fn round(
    report: CheckReport,
    still_red: Option<Vec<String>>,
    output: &str,
    full: bool,
) -> Round {
    let (red, flaky) = match still_red {
        None => (Vec::new(), Vec::new()),
        Some(still) => {
            let flaky = (report.red.iter())
                .filter(|n| !still.contains(n))
                .cloned()
                .collect();
            (still, flaky)
        }
    };
    Round {
        report,
        red,
        flaky,
        first_tail: tail(output),
        full,
    }
}

/// 好幾輪併成一份：總數、跳過照最後一輪（挑的那部分沒測到東西、接著跑了全套的，就是全套那輪）的第一次跑；還紅的照最後一輪；不穩每輪接起來。
pub fn saved(rounds: &[Round]) -> Option<Saved> {
    let last = rounds.last()?;
    let flaky: Vec<String> = rounds.iter().flat_map(|r| r.flaky.clone()).collect();
    let first_red = (rounds.iter().rev())
        .find(|r| !r.flaky.is_empty())
        .map(|r| r.first_tail.clone());
    Some(Saved {
        total: last.report.total,
        red: last.red.clone(),
        skipped: last.report.skipped.clone(),
        flaky,
        first_red,
        full: last.full,
    })
}

/// 這一格的結論（見檔頭的先後）。`before` 是這件工作之前不穩過、還算數的（你放行或程式照查到的答案重跑之後的才算）。
pub fn judge(rounds: &[Round], before: &[Before]) -> Verdict {
    let Some(s) = saved(rounds) else {
        return Verdict::Fail("檢查一次都沒跑".to_string());
    };
    if let Some(stop) = flaky_again(&s, before) {
        return Verdict::Stop(stop);
    }
    if !s.red.is_empty() {
        let last_tail = rounds.last().map_or("", |r| r.first_tail.as_str());
        return Verdict::Fail(format!(
            "檢查沒過：{} 個紅（單獨重跑還是紅）：{}。第一次跑最後 {TAIL_LINES} 行輸出：\n{last_tail}",
            s.red.len(),
            s.red.join("、")
        ));
    }
    // 最後一輪不管是不是全套都看：挑出來的那輪沒測到東西時跑檢查那格會接全套，走到這裡還是沒測到就是沒測。
    if let Some(why) = ran_nothing(s.total, s.skipped.len()) {
        return Verdict::Stop(why);
    }
    Verdict::Pass
}

/// 一輪有沒有真的測到東西：共 0 個、或全部跳過回原因，其他回 `None`。
/// 判過不過（`judge`）與跑檢查那格決定要不要接著跑全套都叫這支，條件只寫一份。
pub fn ran_nothing(total: u32, skipped: usize) -> Option<String> {
    if total == 0 {
        return Some("一個測試都沒跑到（共 0 個）".to_string());
    }
    if usize::try_from(total).is_ok_and(|t| t == skipped) {
        return Some(format!("{total} 個全部跳過"));
    }
    None
}

/// 有沒有測試第二次不穩：跟之前的有交集，或這一格裡同一個名字不穩兩次。有就回停下的原因。
fn flaky_again(s: &Saved, before: &[Before]) -> Option<String> {
    let mut count: BTreeMap<&str, usize> = BTreeMap::new();
    for name in &s.flaky {
        *count.entry(name.as_str()).or_default() += 1;
    }
    let mut again: Vec<(&str, &str)> = Vec::new();
    for (name, n) in &count {
        if let Some(b) = before.iter().rev().find(|b| b.name == *name) {
            again.push((name, b.first_red.as_str()));
        } else if *n >= 2 {
            again.push((name, s.first_red.as_deref().unwrap_or("")));
        }
    }
    let (_, lines) = *again.first()?;
    let names: Vec<&str> = again.iter().map(|(n, _)| *n).collect();
    Some(format!(
        "{} 這件工作第二次時好時壞（紅了單獨重跑才過）。上一次不穩時第一次紅的最後幾行：\n{lines}",
        names.join("、")
    ))
}
