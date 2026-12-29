//! `foreman table walk <表> [--given 名字=值]… [--set 名字=值]… [--fail 格子=次數]… [--reject 格子=次數]…`：
//! 用一件假工作照表從頭走到尾，印出每一步。寫好一份表、還沒真的開工作之前，拿來看條件與退回路線對不對。
//!
//! 只看表、不碰真的東西：不開資料檔、不起工人、不叫 AI，跑完什麼都沒留下。
//! 照表走一步用的是真工作同一個 `decide`，每行的講法是 `job show` 同一個 `text::note`，兩邊不各寫一份。
//!
//! 假工作的走法固定（同樣的參數一定印出同樣的結果，才能存成文字檔比對）：每格都過、關卡都核准
//! （改到不能改的地方那一關不收核准，走到就停）、
//! 開子工作的格子當成開了兩件、兩件都做完（開著的那種當成你核准結束）。只有點名的格子例外：`--fail 格子=N` 是那一格前 N 次都不過，
//! `--reject 格子=N` 是那個關卡前 N 次都被退回。
//!
//! 結束碼：0 走完、取消或停下等你（表的寫法造成的）；1 表不合格（印的跟 `table check` 一樣）；
//! 2 讀不到檔或參數不對；3 程式自己對不上（這支交給 `decide` 的東西跟表對不上、停在它不可能造成的狀態、
//! 走到步數上限）。數字只寫在 `exit.rs`。

use crate::cmd_job::new::typed_one;
use crate::cmd_job::text::{self, Steps};
use crate::cmd_table::{print_problems, read_under, say};
use crate::exit;
use foreman_core::criteria::{Check, Judged, Report, Verdict};
use foreman_core::decide::{self, ChildSpec, Event, Job, Status, Why};
use foreman_core::needs_you::ask_at;
use foreman_core::snapshot;
use foreman_core::table::{Body, FactSource, FactType, OUTSIDE, OVER_SIZE, Table, Value};
use std::collections::{BTreeMap, BTreeSet};
use std::ffi::OsString;
use std::path::{Path, PathBuf};

/// 照清單開子工作的格子一律當成開了幾件假的子工作。兩件就看得出「開了好幾件、全部做完才往下」；
/// 之後要模擬子工作被取消（一件取消、一件做完）時再看要不要改成可以指定。
const FAKE_CHILDREN: usize = 2;
/// 試走時交條件的格子交的那一條假條件。
const FAKE_CRITERION: &str = "（試走）這件工作走完";

/// `--fail`、`--reject` 的次數最多幾次：再多也看不出更多東西，又讓步數上限大到失去意義。
/// 表裡的 `on_fail.max` 上限是 20、關卡退回沒有上限；真的有表要試超過 100 次的退回時再放寬。
const MAX_TIMES: u32 = 100;

pub fn main(args: &[OsString], usage: &str) -> u8 {
    let parsed = match parse(args) {
        Ok(p) => p,
        Err(problems) => {
            eprintln!("{}\n{usage}", problems.join("\n"));
            return exit::BAD_INPUT;
        }
    };
    let text = match std::fs::read_to_string(&parsed.table) {
        Ok(text) => text,
        Err(e) => {
            eprintln!("讀不到 {}：{e}", parsed.table.display());
            return exit::BAD_INPUT;
        }
    };
    // 跟開真工作一樣：先凍結，之後只用讀回的那一份。
    let dir = parsed.table.parent().unwrap_or(Path::new(""));
    let snap = match snapshot::freeze(&text, &|rel| read_under(dir, rel)) {
        Ok((snap, _)) => snap,
        Err(problems) => {
            print_problems(&problems);
            return exit::TABLE_BAD;
        }
    };
    let frozen = match snapshot::thaw(&snap.fingerprint, snap.body.as_bytes()) {
        Ok(frozen) => frozen,
        Err(e) => {
            eprintln!("程式自己對不上：剛凍結的表讀不回來（{e}）");
            return exit::OUT_OF_STEP;
        }
    };
    let table = &frozen.table;
    let script = match check(table, &parsed) {
        Ok(script) => script,
        Err(problems) => {
            for p in problems {
                eprintln!("{p}");
            }
            return exit::BAD_INPUT;
        }
    };
    let short = snap.fingerprint.get(..12).unwrap_or(&snap.fingerprint);
    say(&format!(
        "{}：{} 格，收進 {} 個檔，指紋 {short}",
        table.name,
        table.steps.len(),
        frozen.files.len()
    ));
    say(&format!("假工作帶的資料：{}", carried(&script)));
    let ended = walk(table, &script, step_limit(table, &script), &mut |line| {
        say(line)
    });
    match &ended {
        Ended::Settled => {}
        Ended::OutOfStep { why } => eprintln!("程式自己對不上：{why}"),
        Ended::TooLong { steps } => eprintln!("走了 {steps} 步還沒停，可能是程式的錯"),
    }
    exit_code(&ended)
}

/// 走一遍的結果對到結束碼。對不上、走到上限都是 3：不能被當成走完（tests/cli_walk.rs 釘著）。
pub fn exit_code(ended: &Ended) -> u8 {
    match ended {
        Ended::Settled => exit::OK,
        Ended::OutOfStep { .. } | Ended::TooLong { .. } => exit::OUT_OF_STEP,
    }
}

/// 照表驗過的參數。欄位公開是讓測試能直接組一份（例如故意少給 `--set` 的值），繞過驗參數那一段。
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Script {
    /// 開工作時給的資料（`--given`）。
    pub given: BTreeMap<String, Value>,
    /// 程式格子算出的資料（`--set`），走到算它的那一格才交。
    pub set: BTreeMap<String, Value>,
    /// 格子 id → 前幾次進來回報不過（`--fail`）。
    pub fail: BTreeMap<String, u32>,
    /// 關卡 id → 前幾次被退回（`--reject`）。
    pub reject: BTreeMap<String, u32>,
}

/// 走一遍怎麼結束的。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Ended {
    /// 走完、取消，或停在表的寫法造成的「等你」（不過沒得退了、缺資料）；最後一行「結束：…」已經印了。
    Settled,
    /// 程式自己對不上：交給 `decide` 的東西跟表對不上、被拒絕，或停在這支不可能造成的狀態。
    OutOfStep { why: String },
    /// 送出的事到了上限還沒停（照參數算，正常的輸入一定在上限內）。
    TooLong { steps: usize },
}

/// 步數上限：每一次往回走都一定用掉一次 `--fail` 或 `--reject`（表裡的自動退回也是 `--fail` 觸發的），
/// 兩次往回之間最多往前走完整份表，每格最多送 3 件事（判斷、回報、子工作做完），再加開頭的開始。
/// 所以（次數合計 ＋ 1）×（格數 ＋ 1）× 4 一定夠；超過就是程式的錯，不讓它無限跑下去。
pub fn step_limit(table: &Table, script: &Script) -> usize {
    let times: usize = script
        .fail
        .values()
        .chain(script.reject.values())
        .map(|n| *n as usize)
        .sum();
    times
        .saturating_add(1)
        .saturating_mul(table.steps.len().saturating_add(1))
        .saturating_mul(4)
}

/// 用一件假工作照表走到停，每筆歷史經 `out` 印一行。送出的事超過 `limit` 就停、回 `TooLong`。
#[expect(
    clippy::too_many_lines,
    reason = "假工作的一圈：看停在哪、決定送什麼、印出來，圈裡的計數每一種停法都要用"
)]
pub fn walk(table: &Table, script: &Script, limit: usize, out: &mut dyn FnMut(&str)) -> Ended {
    let steps = Steps::new(Some(table));
    let out_of_step = |why: String| Ended::OutOfStep { why };
    let mut job = match decide::new_job(table, script.given.clone()) {
        Ok(job) => job,
        Err(refusal) => return out_of_step(format!("開不了假工作：{refusal}")),
    };
    let mut used_fail: BTreeMap<&str, u32> = BTreeMap::new();
    let mut used_reject: BTreeMap<&str, u32> = BTreeMap::new();
    let mut event = Event::Start;
    let mut sent = 0usize;
    let mut line = 0usize;
    loop {
        // 「不會無限跑下去」靠這一行；拿掉它 tests/cli_walk.rs 上限那支會紅。
        if sent >= limit {
            return Ended::TooLong { steps: sent };
        }
        sent += 1;
        let d = match decide::decide(table, &job, &event) {
            Ok(d) => d,
            Err(refusal) => return out_of_step(format!("送出的事被拒絕：{refusal}")),
        };
        for note in &d.notes {
            line += 1;
            let mut said = text::note(note, &steps);
            if let decide::Note::Entered { step, .. } = note {
                said.push_str(&doer(table, *step));
            }
            out(&format!("{line:>3}  {said}"));
        }
        job = d.job;
        event = match &job.status {
            Status::Ready { .. } => Event::Next,
            Status::Running { step, run } => {
                let Some(s) = table.steps.get(*step) else {
                    return out_of_step(format!("停在表裡沒有的第 {step} 格（從 0 算）"));
                };
                let used = used_fail.entry(s.id.as_str()).or_insert(0);
                if *used < script.fail.get(&s.id).copied().unwrap_or(0) {
                    *used += 1;
                    let reason = format!("假的不過（--fail 的第 {used} 次）");
                    Event::Failed { run: *run, reason }
                } else {
                    passed(table, script, &job, *step, *run)
                }
            }
            // 開著的格子：當成你核准結束。
            Status::WaitingChildren {
                run, open: true, ..
            } => Event::Approve { run: *run },
            Status::WaitingChildren { run, .. } => Event::ChildrenDone {
                run: *run,
                cancelled: 0,
            },
            // 改到不能改的地方那一關：核准、退回都不收，真的工作也停在這裡。
            Status::WaitingYou {
                step,
                why: Why::Gate,
                ..
            } if ask_at(table, *step) == Some(OUTSIDE) => {
                out(&format!("結束：{}（這一關不能往下走）", text::status(&job.status, &steps)));
                leftovers(script, &used_fail, &used_reject, out);
                return Ended::Settled;
            }
            Status::WaitingYou {
                step,
                run,
                why: Why::Gate,
            } => {
                let Some(s) = table.steps.get(*step) else {
                    return out_of_step(format!("停在表裡沒有的第 {step} 格（從 0 算）"));
                };
                let used = used_reject.entry(s.id.as_str()).or_insert(0);
                if *used < script.reject.get(&s.id).copied().unwrap_or(0) {
                    *used += 1;
                    let note = format!("假的退回（--reject 的第 {used} 次）");
                    Event::Reject { run: *run, note }
                } else {
                    Event::Approve { run: *run }
                }
            }
            // 收尾：當成剩下的事都處理完了。
            Status::WaitingYou {
                run,
                why: Why::WrapUp,
                ..
            } => Event::Approve { run: *run },
            // 表的寫法造成的停下：不過沒得退了、缺資料。走完、取消也在這裡收。
            Status::WaitingYou {
                why: Why::Failed { .. } | Why::MissingFact { .. },
                ..
            }
            | Status::Done
            | Status::Cancelled => {
                out(&format!("結束：{}", text::status(&job.status, &steps)));
                leftovers(script, &used_fail, &used_reject, out);
                return Ended::Settled;
            }
            // 這支從不送「沒做完」：會停在這裡只可能是交回的東西跟表對不上（`decide` 把它當沒做完）。
            // 拿掉這一條、改成當成正常停下，tests/cli_walk.rs 少給值那支會紅。
            Status::WaitingYou {
                why: Why::Broken { reason, .. },
                ..
            } => return out_of_step(format!("交回的東西跟表對不上：{reason}")),
            // 這支一律回報 0 件取消、不送等待的事，走不到這兩種。
            Status::WaitingYou {
                why: Why::ChildCancelled { .. } | Why::AfterCancelled { .. },
                ..
            }
            // 這支不送停下；送過開始之後不會回到還沒開始。
            | Status::Halted { .. }
            | Status::Pending => {
                let now = text::status(&job.status, &steps);
                return out_of_step(format!("停在這支不會造成的狀態：{now}"));
            }
        };
    }
}

/// 「開始做」那行後面補誰做。
fn doer(table: &Table, step: usize) -> String {
    match table.steps.get(step).map(|s| &s.body) {
        Some(Body::Ai { .. }) => "，由 AI 做".into(),
        Some(Body::Program { action, .. }) => format!("，由程式做（動作 {action}）"),
        Some(Body::Children { open: true, .. }) => "，底下的工作隨時能加，當成你核准結束".into(),
        Some(Body::Children { .. }) => {
            format!("，開了 {FAKE_CHILDREN} 件假的子工作，當成都做完了")
        }
        Some(Body::Gate { .. }) | None => String::new(),
    }
}

/// 這一格做完、結果是過：程式格子交它 `sets` 列的那幾筆，被開子工作那一格指到的格子交兩件假的子工作；
/// 交條件的格子交一條假的完成條件，逐條判的格子照現在鎖住的那版每條都填達到。
fn passed(table: &Table, script: &Script, job: &Job, step: usize, run: u64) -> Event {
    let Some(s) = table.steps.get(step) else {
        return Event::Passed {
            run,
            facts: BTreeMap::new(),
            children: None,
            report: Report::default(),
        };
    };
    let facts = match &s.body {
        Body::Program { sets, .. } => sets
            .iter()
            .filter_map(|name| Some((name.clone(), script.set.get(name)?.clone())))
            .collect(),
        Body::Ai { .. } | Body::Gate { .. } | Body::Children { .. } => BTreeMap::new(),
    };
    let feeds = table
        .steps
        .iter()
        .any(|o| matches!(&o.body, Body::Children { from: Some(from), .. } if *from == s.id));
    let children = feeds.then(|| {
        (1..=FAKE_CHILDREN)
            .map(|i| ChildSpec {
                table: table.name.clone(),
                title: format!("假子工作 {i}"),
                facts: BTreeMap::new(),
            })
            .collect()
    });
    let (gives, checks) = match &s.body {
        Body::Ai {
            gives_criteria,
            checks_criteria,
            ..
        } => (*gives_criteria, *checks_criteria),
        _ => (false, false),
    };
    let judged = job
        .criteria
        .locked
        .as_ref()
        .filter(|_| checks)
        .map(|l| Judged {
            version: l.version,
            checks: l
                .items
                .iter()
                .map(|_| Check {
                    verdict: Verdict::Met,
                    evidence: "（試走）".to_string(),
                    by_checks: None,
                })
                .collect(),
        });
    let report = Report {
        criteria: gives.then(|| vec![FAKE_CRITERION.to_string()]),
        judged,
    };
    Event::Passed {
        run,
        facts,
        children,
        report,
    }
}

/// 點了次數卻沒用完的，每格一行提醒：不讓人以為那條退回路線測過了。
fn leftovers(
    script: &Script,
    used_fail: &BTreeMap<&str, u32>,
    used_reject: &BTreeMap<&str, u32>,
    out: &mut dyn FnMut(&str),
) {
    for (flag, wanted, used) in [
        ("--fail", &script.fail, used_fail),
        ("--reject", &script.reject, used_reject),
    ] {
        for (id, n) in wanted {
            let got = used.get(id.as_str()).copied().unwrap_or(0);
            if got < *n {
                out(&format!(
                    "提醒：{flag} {id} 給了 {n} 次，只用到 {got} 次（那一格被跳過，或工作在用完之前就停了）"
                ));
            }
        }
    }
}

/// 頭兩行的第二行：開工作時給的、程式格子算的，哪一半沒有就不寫那一半。
fn carried(script: &Script) -> String {
    let list = |m: &BTreeMap<String, Value>| {
        m.iter()
            .map(|(k, v)| format!("{k}={}", text::value(v)))
            .collect::<Vec<_>>()
            .join("、")
    };
    let mut parts = Vec::new();
    if !script.given.is_empty() {
        parts.push(format!("開工作時給 {}", list(&script.given)));
    }
    if !script.set.is_empty() {
        parts.push(format!("程式格子算出 {}", list(&script.set)));
    }
    if parts.is_empty() {
        "沒有".into()
    } else {
        parts.join("；")
    }
}

/// 讀好、還沒照表驗的參數。值與次數都還是原文。
#[derive(Debug, Clone, Default, PartialEq, Eq)]
struct Parsed {
    table: PathBuf,
    given: Vec<(String, String)>,
    set: Vec<(String, String)>,
    fail: Vec<(String, String)>,
    reject: Vec<(String, String)>,
}

/// 讀參數：表一個，四種旗標都接 `名字=值`、可以給好幾次，位置不限。打錯的全部列出來（一筆一句），
/// 由呼叫的一方印用法。
fn parse(args: &[OsString]) -> Result<Parsed, Vec<String>> {
    let mut problems = Vec::new();
    let mut parsed = Parsed::default();
    let mut table: Option<PathBuf> = None;
    let mut it = args.iter();
    while let Some(arg) = it.next() {
        let flag = arg.to_string_lossy();
        let list = match flag.as_ref() {
            "--given" => &mut parsed.given,
            "--set" => &mut parsed.set,
            "--fail" => &mut parsed.fail,
            "--reject" => &mut parsed.reject,
            f if f.starts_with("--") => {
                // 後面接的是「名字=值」就當成它的值一起跳過，免得再被當成第二份表；不像值的留給下一圈讀。
                problems.push(format!("不認得的旗標 {f}"));
                let next = it.clone().next().map(|a| a.to_string_lossy().into_owned());
                if next.is_some_and(|v| v.contains('=') && !v.starts_with("--")) {
                    it.next();
                }
                continue;
            }
            _ => {
                match &table {
                    Some(first) => problems.push(format!(
                        "只能給一份步驟表，收到 {} 和 {}",
                        first.display(),
                        Path::new(arg).display()
                    )),
                    None => table = Some(PathBuf::from(arg)),
                }
                continue;
            }
        };
        // 下一個是另一個旗標就不拿來當值，留給下一圈讀：不然它後面的「名字=值」會被當成第二份表。
        let next_is_flag = it
            .clone()
            .next()
            .is_some_and(|a| a.to_string_lossy().starts_with("--"));
        let Some(value) = (!next_is_flag).then(|| it.next()).flatten() else {
            problems.push(format!("{flag} 後面要接 名字=值"));
            continue;
        };
        let value = value.to_string_lossy();
        match value.split_once('=') {
            Some((name, v)) if !name.is_empty() => list.push((name.to_string(), v.to_string())),
            _ => problems.push(format!("{flag} 要寫成 名字=值，收到「{value}」")),
        }
    }
    match table {
        Some(table) if problems.is_empty() => {
            parsed.table = table;
            Ok(parsed)
        }
        Some(_) => Err(problems),
        None => {
            problems.insert(0, "沒給步驟表".to_string());
            Err(problems)
        }
    }
}

/// 照表驗參數，錯的全部列出來（一筆一行）。
#[expect(
    clippy::too_many_lines,
    reason = "照表逐個旗標驗，錯的收在同一份清單一次列完"
)]
fn check(table: &Table, parsed: &Parsed) -> Result<Script, Vec<String>> {
    let mut problems = Vec::new();
    let mut script = Script::default();
    // 給過的「旗標＋名字」：前一次給錯（型別不對、次數不對）也算給過，第二次照樣說給了兩次。
    let mut seen: BTreeSet<(&str, &str)> = BTreeSet::new();
    let declared = |name: &str| table.facts.get(name).map(|f| &f.source);
    for (flag, items, given) in [
        ("--given", &parsed.given, true),
        ("--set", &parsed.set, false),
    ] {
        for (name, raw) in items {
            let target = if given {
                &mut script.given
            } else {
                &mut script.set
            };
            match declared(name) {
                None => problems.push(format!("{flag} {name}：表裡沒有宣告這筆資料")),
                Some(FactSource::SetBy(by)) if given => problems.push(format!(
                    "{flag} {name}：它是 {by} 那一格程式算的，請用 --set"
                )),
                Some(FactSource::Given) if !given => {
                    problems.push(format!("{flag} {name}：它是開工作時給的，請用 --given"))
                }
                Some(_) if !seen.insert((flag, name)) => {
                    problems.push(format!("{flag} {name} 給了兩次"))
                }
                Some(_) => {
                    // 轉不過去的 `typed_one` 原樣當字串回來；宣告成字串的一定轉得過去。
                    let value = typed_one(Some(table), name, raw);
                    let want = table.facts.get(name).map(|f| f.ty);
                    if let Some(ty) = want.filter(|ty| *ty != FactType::String)
                        && matches!(value, Value::Str(_))
                    {
                        problems.push(format!(
                            "{flag} {name}：宣告成 {}，給的「{raw}」轉不過去",
                            ty.as_str()
                        ));
                    }
                    target.insert(name.clone(), value);
                }
            }
        }
    }
    for (name, fact) in &table.facts {
        let (given, flag, whose) = match &fact.source {
            FactSource::Given => (&script.given, "--given", "開工作時給的".to_string()),
            FactSource::SetBy(by) => (&script.set, "--set", format!("{by} 那一格程式算的")),
        };
        let wrong_kind = match &fact.source {
            FactSource::Given => parsed.set.iter().any(|(n, _)| n == name),
            FactSource::SetBy(_) => parsed.given.iter().any(|(n, _)| n == name),
        };
        if !given.contains_key(name) && !wrong_kind {
            problems.push(format!(
                "少給 {name}：它是{whose}，用 {flag} {name}=值（這次會被跳過、用不到也要給）"
            ));
        }
    }
    for (flag, items, gate) in [
        ("--fail", &parsed.fail, false),
        ("--reject", &parsed.reject, true),
    ] {
        for (id, raw) in items {
            let target = if gate {
                &mut script.reject
            } else {
                &mut script.fail
            };
            // 只收半形數字：`+3`、全形數字這類 `parse` 會收或看起來像數字的，一律算不對。
            let digits = !raw.is_empty() && raw.bytes().all(|b| b.is_ascii_digit());
            let times = raw
                .parse::<u32>()
                .ok()
                .filter(|n| digits && (1..=MAX_TIMES).contains(n));
            let Some(step) = table.steps.iter().find(|s| s.id == *id) else {
                problems.push(format!("{flag} {id}：表裡沒有這一格"));
                continue;
            };
            let is_gate = matches!(step.body, Body::Gate { .. });
            let kind = match step.body {
                // 英文開頭的前面隔一格。
                Body::Ai { .. } => " AI 格子",
                Body::Program { .. } => "程式格子",
                Body::Gate { .. } => "關卡",
                Body::Children { .. } => "開子工作的格子",
            };
            if gate && !is_gate {
                problems.push(format!("{flag} {id}：只能點關卡，這一格是{kind}"));
            } else if gate
                && matches!(&step.body, Body::Gate { ask: Some(a), .. } if [OVER_SIZE, OUTSIDE].contains(&a.as_str()))
            {
                problems.push(format!("{flag} {id}：這一關不收退回"));
            } else if !gate && !matches!(step.body, Body::Ai { .. } | Body::Program { .. }) {
                problems.push(format!("{flag} {id}：只能點 AI 或程式格子，這一格是{kind}"));
            } else if !seen.insert((flag, id)) {
                problems.push(format!("{flag} {id} 給了兩次"));
            } else if let Some(n) = times {
                target.insert(id.clone(), n);
            } else {
                problems.push(format!(
                    "{flag} {id}：次數要是 1 到 {MAX_TIMES} 的整數，收到「{raw}」"
                ));
            }
        }
    }
    if problems.is_empty() {
        Ok(script)
    } else {
        Err(problems)
    }
}
