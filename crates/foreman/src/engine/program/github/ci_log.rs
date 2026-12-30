//! 自動檢查沒過、要退回給 AI 時，把沒過那幾關的紀錄抄下來：抓 → 清掉控制字元 → 查金鑰 → 挑出沒過的那幾段。
//! `wait_ci.rs` 在確定回「不過」的那一刻叫 `keep`；寫成執行資料夾的 `ci-log.json`，巡查收結果時存進資料檔（`texts` 的 `ci_log`），
//! 回到寫程式那格時放進派工單（`OrderCi`）、排進題目（`worker/parts.rs` 的 `push_ci`）。
//!
//! 刻意這樣，改之前先讀：
//! - 抓不到一律照樣退回，只寫原因（`RedCheck::why`），不走 `retrying`：走了 GitHub 一壞，本來該退回的就變成停下等你。
//! - 先查金鑰再挑段：先挑的話，好幾行的私鑰會被切掉開頭而認不出來。沒查完就整份不附，測試名字也不附。
//! - 控制字元直接拿掉、不換成空白：換成空白會把一把金鑰拆成兩段，查不出來。
//! - 每一步都趕在這一格的時限前 1 分鐘（`MARGIN`）：巡查先判逾時的話，這一格連「不過」都交不出去。
//! - `gh` 的原話裡的網址拿掉：抓紀錄時 GitHub 會轉到一個帶簽章的網址，斷線時 `gh` 會把整串印出來。
//!
//! 只讀 GitHub。每一條規則由 `tests/github_red_log.rs` 守。

use super::no_machine::Known;
use super::wait_ci::{name, place, word};
use super::{Ctx, MARGIN, ms, short};
use crate::github::gh::{NOT_INSTALLED, NOT_LOGGED_IN};
use crate::outbound::gitleaks::{Scan, Show, scan};
use crate::store::PrSaid;
use crate::worker::message::{ReadError, read_json, write_json};
use crate::worker::run::now_ms;
use foreman_core::said::odd_char;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::ops::Range;
use std::path::Path;
use std::time::Duration;

const FORMAT: u32 = 1;
/// 跟結果檔同一個執行資料夾。
pub const CI_LOG_FILE: &str = "ci-log.json";

/// 最多附幾個檢查。
const MOST_CHECKS: usize = 3;
/// 抄來的字（測試名字、紀錄、略過幾行那幾句）合計最多幾個字。
const ROOM: usize = 16_000;
/// 一行最多幾個字。
const LINE: usize = 400;
/// 一個檢查最多列幾個測試名字、一個名字最多幾個字。
const NAMES: usize = 20;
const NAME: usize = 100;
/// 退回那句最多寫幾個名字。
const NAMES_IN_REASON: usize = 5;
/// 一段至少分到這麼多字才放：沒過的測試很多時，寧可前面幾段看得懂。
const LEAST: usize = 1_000;
/// 「（略過 N 行）」那一句算幾個字；印出來時一行多「| 」與換行。
const SKIPPED: usize = 20;
const EDGE: usize = 3;
/// 認不出哪支測試時，附 GitHub 標出錯誤那行往前幾行；Node 整個檔載入失敗時，附檔名那行往前幾行。
const BEFORE_ERROR: usize = 60;
const BEFORE_FILE: usize = 40;
/// 一般的錯（`error:` 開頭）一段最多幾行。
const ERROR_LINES: usize = 30;

/// 一份紀錄最多抓多久、多大、試幾次。2026-12-30 量 15 份：約 2 秒、34～372 KB。
const EACH: Duration = Duration::from_secs(60);
const BIGGEST: usize = 20 << 20;
const TRIES: u32 = 3;
/// 查金鑰最多跑多久（正常 0.3 秒）。
const SCAN: Duration = Duration::from_secs(30);

/// 這一版沒過的檢查。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RedLog {
    pub format: u32,
    /// PR 號碼與哪一版。
    pub number: i64,
    pub head: String,
    #[serde(default)]
    pub checks: Vec<RedCheck>,
    /// 還有幾個沒過的沒附。
    #[serde(default)]
    pub left_out: usize,
    /// 沒過的是這台電腦、沒有 GitHub 紀錄可抓時的那一句。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub here: Option<String>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct RedCheck {
    pub name: String,
    #[serde(default)]
    pub tests: Vec<String>,
    #[serde(default)]
    pub more_tests: usize,
    #[serde(default)]
    pub lines: Vec<LogLine>,
    /// 紀錄沒附上的原因。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub why: Option<String>,
}

/// 紀錄的一行，或在這裡略過了幾行。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum LogLine {
    Skipped(usize),
    Text(String),
}

/// 這次的紅是從哪一條路來的。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum RedFrom {
    Github,
    /// GitHub 沒跑這一版，同樣的內容在這台電腦沒過。
    NotRun,
    /// GitHub 過了，同樣的內容在這台電腦沒過。
    GithubGreen,
}

/// 派工單帶的：退回原因說的是哪一版沒過、現在最後推上去的是哪一版、那一版的紀錄（沒存下來是空的）。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct OrderCi {
    /// 退回原因寫的那一版（短號）。
    pub said: String,
    /// 最後推上去的那一版（短號）。
    pub head: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub log: Option<RedLog>,
}

impl OrderCi {
    /// 退回原因裡沒有「檢查沒過」那句就是 `None`：別的原因退回的，舊的失敗不附，免得看成現在的。
    pub fn of(feedback: &[String], pr: &PrSaid, log: Option<RedLog>) -> Option<OrderCi> {
        let said = (feedback.iter().rev()).find_map(|f| version_in(f, pr.number))?;
        Some(OrderCi {
            log: log.filter(|l| l.number == pr.number && short(&l.head) == said),
            said: said.to_string(),
            head: short(&pr.head).to_string(),
        })
    }
}

/// 退回那句的開頭。寫的（`keep`）與認的（`version_in`）都用這一份字。
fn opening(number: i64, version: &str) -> String {
    format!("PR #{number} 版本 {version} 的檢查沒過：")
}

/// 退回原因說的是哪一版沒過；不是那句回 `None`。
fn version_in(reason: &str, number: i64) -> Option<&str> {
    let whole = opening(number, "\n");
    let (before, after) = whole.split_once('\n')?;
    let (_, rest) = reason.split_once(before)?;
    let (version, _) = rest.split_once(after)?;
    version
        .chars()
        .all(|c| c.is_ascii_hexdigit())
        .then_some(version)
}

/// 讀這次執行抄下來的；沒有是 `None`。
pub fn read(dir: &Path) -> Result<Option<RedLog>, ReadError> {
    read_json(dir, CI_LOG_FILE, FORMAT)
}

/// 抄下來、寫進執行資料夾，回退回那句。不回錯：抓不到、寫不進去都照樣退回。
pub(super) fn keep(
    ctx: &Ctx,
    number: i64,
    at: &str,
    names: &[String],
    from: RedFrom,
    rows: &[Value],
    known: &Known,
) -> String {
    let mut log = RedLog {
        format: FORMAT,
        number,
        head: at.to_string(),
        checks: Vec::new(),
        left_out: 0,
        here: None,
    };
    match from {
        RedFrom::Github => copy_red(ctx, at, rows, known, &mut log),
        RedFrom::NotRun => {
            log.here = Some("沒過的是這台電腦的檢查，GitHub 沒有跑這一版。".to_string());
        }
        RedFrom::GithubGreen => {
            log.here = Some("沒過的是這台電腦的檢查，GitHub 那邊過了。".to_string());
        }
    }
    if let Some(dir) = ctx.dir
        && let Err(e) = write_json(dir, CI_LOG_FILE, &log)
    {
        eprintln!("沒過的檢查的紀錄寫不進 {}：{e}", dir.display());
    }
    format!(
        "{}{}{}",
        opening(number, short(at)),
        names.join("、"),
        names_text(&log.checks)
    )
}

/// 接在退回那句後面的測試名字。這句也會上看板、又不在「| 」的框裡，所以每個名字自己帶框、限長。
fn names_text(checks: &[RedCheck]) -> String {
    let mut all: Vec<String> = Vec::new();
    for t in checks.iter().flat_map(|c| &c.tests) {
        let t: String = t.chars().filter(|c| !matches!(c, '「' | '」')).collect();
        if !all.contains(&t) {
            all.push(t);
        }
    }
    if all.is_empty() {
        return String::new();
    }
    let shown: Vec<String> = (all.iter().take(NAMES_IN_REASON))
        .map(|t| format!("「{}」", cut(t, NAME)))
        .collect();
    let more = all.len() - shown.len() + checks.iter().map(|c| c.more_tests).sum::<usize>();
    let more = match more {
        0 => String::new(),
        n => format!("，還有 {n} 個"),
    };
    format!("。從紀錄抄來的測試名字：{}{more}", shown.join("、"))
}

fn copy_red(ctx: &Ctx, at: &str, rows: &[Value], known: &Known, log: &mut RedLog) {
    let mut red: Vec<(&Value, Result<u64, String>)> = (rows.iter())
        .filter(|r| known.is_red(ctx.gh.repo(), rows, r, at))
        .map(|r| (r, job_of(ctx.gh.repo(), r)))
        .collect();
    // 有紀錄可抓的排前面，同一種的照清單的順序。
    red.sort_by_key(|(_, job)| job.is_err());
    log.left_out = red.len().saturating_sub(MOST_CHECKS);
    red.truncate(MOST_CHECKS);
    let got: Vec<(String, Result<Vec<String>, String>)> = red
        .into_iter()
        .map(|(r, job)| {
            let lines = job
                .and_then(|job| fetch(ctx, job))
                .and_then(|raw| drop_keys(ctx, clean(&raw)));
            (cut(&clean_line(&name(r)), NAME), lines)
        })
        .collect();
    // 先平均分，前面用不完的讓給後面的。
    let (mut left, count) = (ROOM, got.len());
    for (i, (name, lines)) in got.into_iter().enumerate() {
        let mut check = match lines {
            Ok(lines) => pick(&lines, left / (count - i)),
            Err(why) => RedCheck {
                why: Some(why),
                ..RedCheck::default()
            },
        };
        left = left.saturating_sub(check.size());
        check.name = name;
        log.checks.push(check);
    }
}

/// 這一列抓得到紀錄的是哪一關；抓不到的回原因。
fn job_of(repo: &str, r: &Value) -> Result<u64, String> {
    let state = word(r);
    if !matches!(state, "FAILURE" | "TIMED_OUT") {
        return Err(format!(
            "GitHub 標的是「{}」，這種沒有紀錄可抓",
            cut(&clean_line(state), NAME)
        ));
    }
    match place(r) {
        Some((on, _, job)) if on.eq_ignore_ascii_case(repo) => Ok(job),
        _ => Err("它不是這個專案的 GitHub Actions 檢查，程式抓不到".to_string()),
    }
}

/// 離這一格時限前 1 分鐘還有多久。
fn left(ctx: &Ctx) -> Duration {
    let left = ctx.deadline - ms(MARGIN) - now_ms();
    Duration::from_millis(u64::try_from(left).unwrap_or(0))
}

/// 抓一關的紀錄。找不到、斷線、GitHub 自己壞掉的隔一下再試；過期、沒權限、太久、太大的再試也一樣，不試。
fn fetch(ctx: &Ctx, job: u64) -> Result<String, String> {
    let mut before = None;
    for n in 1..=TRIES {
        let left = left(ctx);
        if left.is_zero() {
            return Err(before.unwrap_or_else(|| "快到這一格的時限，來不及抓".to_string()));
        }
        let out = ctx.gh.job_log(job, left.min(EACH), BIGGEST).map_err(|e| {
            let most = left.min(EACH).as_secs();
            format!("抓的時候沒做完，最多等 {most} 秒（{}）", words(&e))
        })?;
        if out.stdout.len() > BIGGEST {
            return Err(format!("紀錄太大（超過 {} MB）", BIGGEST >> 20));
        }
        if out.code == 0 {
            return Ok(out.stdout);
        }
        // 結束碼不是 0 時標準輸出是 GitHub 回的錯誤頁，不是紀錄。
        let said = words(&out.first_error());
        let has = |s: &str| said.contains(s);
        let why = match out.code {
            NOT_LOGGED_IN => return Err("gh 沒登入".to_string()),
            NOT_INSTALLED => return Err("這台機器找不到 gh".to_string()),
            _ if has("HTTP 410") => {
                return Err("GitHub 說紀錄不在了（可能過期）".to_string());
            }
            _ if has("HTTP 401") || has("HTTP 403") => {
                return Err(format!("GitHub 不讓看紀錄（{said}）"));
            }
            _ if has("unknown flag") => {
                return Err(format!("這台的 gh 不認得抓紀錄的參數（{said}）"));
            }
            _ if has("HTTP 404") => "GitHub 說找不到紀錄（可能過期，或還沒準備好）".to_string(),
            _ => format!("GitHub 一直回錯（{said}）"),
        };
        if n < TRIES && self::left(ctx) > ctx.poll {
            std::thread::sleep(ctx.poll);
        } else {
            return Err(why);
        }
        before = Some(why);
    }
    Err(before.unwrap_or_default())
}

/// `gh` 的原話：清掉控制字元與網址（見檔頭）、限長。
fn words(text: &str) -> String {
    let clean = clean_line(text);
    let words: Vec<&str> = (clean.split(' '))
        .map(|w| if w.contains("://") { "（網址）" } else { w })
        .collect();
    cut(&words.join(" "), 200)
}

fn cut(text: &str, most: usize) -> String {
    if text.chars().count() <= most {
        return text.to_string();
    }
    let mut out: String = text.chars().take(most - 1).collect();
    out.push('…');
    out
}

/// 一份紀錄拆成行、每行清乾淨。
fn clean(raw: &str) -> Vec<String> {
    let raw = raw.trim_start_matches('\u{feff}');
    raw.lines().map(|l| clean_line(after_time(l))).collect()
}

/// 拿掉 GitHub 加在行首的時間（`2026-12-28T15:44:38.9656072Z `）。
fn after_time(line: &str) -> &str {
    let Some((time, rest)) = line.split_once('Z') else {
        return line;
    };
    let shape: String = (time.chars())
        .map(|c| if c.is_ascii_digit() { '0' } else { c })
        .collect();
    match shape.strip_prefix("0000-00-00T00:00:00.") {
        Some(rest_of) if rest_of.chars().all(|c| c == '0') => {
            rest.strip_prefix(' ').unwrap_or(rest)
        }
        _ => line,
    }
}

/// 整串顏色碼、控制字元、看不見的字元都拿掉；tab 換成空白。
fn clean_line(line: &str) -> String {
    let mut out = String::with_capacity(line.len());
    let mut chars = line.chars().peekable();
    while let Some(c) = chars.next() {
        let next = (c == '\u{1b}').then(|| chars.peek().copied()).flatten();
        match (c, next) {
            // `ESC [ 參數 結尾字`：顏色、移動游標。
            ('\u{9b}', _) | (_, Some('[')) => {
                if c == '\u{1b}' {
                    chars.next();
                }
                while chars.next_if(|c| matches!(c, ' '..='?')).is_some() {}
                chars.next_if(|c| matches!(c, '@'..='~'));
            }
            // `ESC ] … BEL`、`ESC ] … ESC \`：標題、連結。沒有結尾的只拿掉開頭，字留著。
            (_, Some(']')) => {
                chars.next();
                let rest: String = chars.clone().collect();
                let ends = [("\u{7}", 1), ("\u{1b}\\", 2)];
                let end = ends.iter().filter_map(|(mark, n)| {
                    let at = rest.find(mark)?;
                    Some(rest[..at].chars().count() + n)
                });
                if let Some(n) = end.min() {
                    chars.nth(n - 1);
                }
            }
            // `ESC ( B` 這類換字集的。
            (_, Some(' '..='/')) => {
                while chars.next_if(|c| matches!(c, ' '..='/')).is_some() {}
                chars.next();
            }
            ('\t', _) => out.push(' '),
            _ if odd_char(c) => {}
            _ => out.push(c),
        }
    }
    out
}

/// 像金鑰的整行拿掉（好幾行的一把整把拿掉）。沒查完回原因，一行都不附。
fn drop_keys(ctx: &Ctx, lines: Vec<String>) -> Result<Vec<String>, String> {
    let no = |why: &str| Err(format!("查金鑰沒查完（{why}），怕附到金鑰，整份不附"));
    let Some(spec) = ctx.outbound else {
        return no("啟動時沒給 --gitleaks");
    };
    let mut spec = spec.clone();
    let most = left(ctx)
        .min(SCAN)
        .min(spec.timeout_ms.map_or(SCAN, Duration::from_millis));
    spec.timeout_ms = Some(u64::try_from(most.as_millis()).unwrap_or(0));
    // 最前面補一行固定的字：內容以 `MZ` 這類開頭時 gitleaks 當成執行檔、整份跳過。
    let text = format!("GitHub 檢查的紀錄\n{}", lines.join("\n"));
    let hits = match scan(&spec, text.as_bytes(), lines.len() + 1, Show::Redacted) {
        Scan::Clean => return Ok(lines),
        Scan::Error { why, .. } => return no(&words(&why)),
        Scan::Hits(hits) => hits,
    };
    if hits.iter().any(|h| h.first < 2) {
        return no("行號對不回去");
    }
    // 行號從 1 起算、前面多了一行，所以第 n 行是 `lines[n - 2]`。
    let hit = |i: usize| hits.iter().find(|h| (h.first..=h.last).contains(&(i + 2)));
    Ok((lines.into_iter().enumerate())
        .filter_map(|(i, line)| match hit(i) {
            None => Some(line),
            Some(h) if h.first == i + 2 => Some("（這裡像金鑰，程式拿掉了）".to_string()),
            Some(_) => None,
        })
        .collect())
}

/// 認出來的：測試名字、沒過的測試那幾段、一般的錯那幾段。
#[derive(Default)]
struct Found {
    names: Vec<String>,
    tests: Vec<Range<usize>>,
    errors: Vec<Range<usize>>,
}

/// 挑出沒過的那幾段，合計最多 `room` 個字。
fn pick(lines: &[String], room: usize) -> RedCheck {
    let found = find(lines);
    let mut check = RedCheck {
        tests: (found.names.iter().take(NAMES))
            .map(|n| cut(n, NAME))
            .collect(),
        more_tests: found.names.len().saturating_sub(NAMES),
        ..RedCheck::default()
    };
    let mut keep = vec![false; lines.len()];
    let left = room.saturating_sub(check.size());
    if found.tests.is_empty() && found.errors.is_empty() {
        let end =
            (lines.iter().position(|l| l.starts_with("##[error]"))).map_or(lines.len(), |i| i + 1);
        fit(
            lines,
            &[end.saturating_sub(BEFORE_ERROR + 1)..end],
            &mut keep,
            left,
        );
    } else {
        let left = fit(lines, &found.tests, &mut keep, left);
        fit(lines, &found.errors, &mut keep, left);
    }
    let mut skipped = 0;
    for (line, keep) in lines.iter().zip(keep) {
        if !keep {
            skipped += 1;
            continue;
        }
        if skipped > 0 {
            check
                .lines
                .push(LogLine::Skipped(std::mem::take(&mut skipped)));
        }
        check.lines.push(LogLine::Text(cut(line, LINE)));
    }
    if skipped > 0 {
        check.lines.push(LogLine::Skipped(skipped));
    }
    check
}

impl RedCheck {
    /// 印出來占幾個字（只算抄來的）。
    fn size(&self) -> usize {
        let names = self.tests.iter().map(|t| t.chars().count() + EDGE);
        let lines = self.lines.iter().map(|l| match l {
            LogLine::Skipped(_) => SKIPPED,
            LogLine::Text(t) => t.chars().count() + EDGE,
        });
        names.chain(lines).sum()
    }
}

/// 這幾段放進 `room` 個字，回剩幾個字。小段整段放，用不完的讓給大段；放不下的那段留開頭六成、結尾四成。
fn fit(lines: &[String], parts: &[Range<usize>], keep: &mut [bool], room: usize) -> usize {
    let cost = |i: usize| lines[i].chars().count().min(LINE) + EDGE;
    let most = (room / LEAST).max(1);
    let mut parts: Vec<(usize, &Range<usize>)> = (parts.iter().take(most))
        .map(|r| (r.clone().map(cost).sum(), r))
        .collect();
    parts.sort_by_key(|(size, _)| *size);
    let (mut left, count) = (room, parts.len());
    for (k, (size, part)) in parts.into_iter().enumerate() {
        // 前後與中間各可能多一句「略過幾行」。
        let share = (left / (count - k)).saturating_sub(3 * SKIPPED);
        if size <= share {
            keep[part.clone()].fill(true);
            left = left.saturating_sub(size + 2 * SKIPPED);
            continue;
        }
        let mut used = 0;
        let mut take = |i: usize, most: usize| {
            let fits = used + cost(i) <= most;
            if fits {
                used += cost(i);
                keep[i] = true;
            }
            fits
        };
        let head = (part.clone())
            .take_while(|i| take(*i, share * 6 / 10))
            .count();
        let rest = part.start + head..part.end;
        let _ = rest.rev().take_while(|i| take(*i, share)).count();
        left = left.saturating_sub(used + 3 * SKIPPED);
    }
    left
}

fn between<'a>(line: &'a str, before: &str, after: &str) -> Option<&'a str> {
    let name = line.strip_prefix(before)?.strip_suffix(after)?.trim();
    (!name.is_empty()).then_some(name)
}

fn indent(line: &str) -> usize {
    line.len() - line.trim_start_matches(' ').len()
}

fn is_error(line: &str) -> bool {
    ["error:", "error[E", "Diff in "]
        .iter()
        .any(|s| line.starts_with(s))
}

fn find(lines: &[String]) -> Found {
    let mut f = Found::default();
    // 從 `from` 起到第一個 `stop` 的行之前。
    let until = |from: usize, stop: &dyn Fn(&str) -> bool| {
        (from..lines.len())
            .find(|i| stop(&lines[*i]))
            .unwrap_or(lines.len())
    };
    let rust = |l: &str| between(l, "---- ", " stdout ----").map(str::to_string);
    // 進了 Node 新格式結尾那份「failing tests」沒有：前面那份清單的 `✖` 會混進外層，不看。
    let mut failing = false;
    let mut i = 0;
    while i < lines.len() {
        let l = lines[i].as_str();
        let mut next = i + 1;
        if let Some(name) = between(l, "test ", " ... FAILED") {
            f.name(name);
        } else if let Some(name) = rust(l) {
            f.name(&name);
            next = until(i + 1, &|l| {
                rust(l).is_some() || l == "failures:" || l.starts_with("test result:")
            });
            f.tests.push(i..next);
        } else if let Some(name) = node_tap(l) {
            next = until(i + 1, &|x| !x.trim().is_empty() && indent(x) <= indent(l));
            let part = &lines[i + 1..next];
            // 外層只是因為裡面有沒過的，不算。
            if !part.iter().any(|x| x.contains("subtestsFailed")) {
                f.name(&name);
                if part.iter().any(|x| x.trim() == "error: 'test failed'") {
                    f.tests.push(i.saturating_sub(BEFORE_FILE)..i);
                }
                f.tests.push(i..next);
            }
        } else if l.starts_with("✖ failing tests:") {
            failing = true;
        } else if failing && l.starts_with("test at ") {
            next = until((i + 2).min(lines.len()), &|x| {
                !x.trim().is_empty() && indent(x) == 0
            });
            if let Some(name) = lines.get(i + 1).and_then(|l| node_spec(l)) {
                f.name(name);
                let mut said = lines[i + 2..next]
                    .iter()
                    .map(|x| x.trim())
                    .filter(|x| !x.is_empty());
                if said.next() == Some("'test failed'") && said.next().is_none() {
                    let first = lines
                        .iter()
                        .position(|l| node_spec(l) == Some(name))
                        .unwrap_or(i);
                    f.tests.push(first.saturating_sub(BEFORE_FILE)..first + 1);
                }
                f.tests.push(i..next);
            }
        } else if pytest_title(l).is_some_and(|t| !t.starts_with("coverage")) {
            // 算測到幾成的那段不是測試。
            next = until(i + 1, &|x| {
                pytest_title(x).is_some() || x.starts_with("===")
            });
            f.tests.push(i..next);
        } else if let Some(name) = pytest_name(l) {
            f.name(name);
        } else if is_error(l) {
            next = until(i + 1, &|x| x.trim().is_empty() || is_error(x)).min(i + ERROR_LINES);
            f.errors.push(i..next);
        }
        i = next;
    }
    f
}

impl Found {
    fn name(&mut self, name: &str) {
        if !self.names.iter().any(|n| n == name) {
            self.names.push(name.to_string());
        }
    }
}

/// Node 舊格式：`not ok 3 - 名字`。標了 `# TODO`、`# SKIP` 的不算沒過。
fn node_tap(line: &str) -> Option<String> {
    let rest = line.trim_start().strip_prefix("not ok ")?;
    let (n, name) = rest.split_once(" - ")?;
    let skipped = name.contains(" # TODO") || name.contains(" # SKIP");
    (n.bytes().all(|b| b.is_ascii_digit()) && !skipped).then(|| name.trim().replace("\\#", "#"))
}

/// Node 新格式：`✖ 名字 (0.40561ms)`。
fn node_spec(line: &str) -> Option<&str> {
    let (name, took) = line.strip_prefix("✖ ")?.rsplit_once(" (")?;
    took.strip_suffix("ms)")?.parse::<f64>().ok()?;
    Some(name)
}

/// pytest 一段的標題：`____ test_a ____`。
fn pytest_title(line: &str) -> Option<&str> {
    let title = line.strip_prefix("___")?.strip_suffix("___")?;
    title.trim_matches('_').strip_prefix(' ')
}

/// pytest 結尾那份清單：`FAILED 檔.py::名 - 訊息`、`ERROR 檔.py::名`、`ERROR 檔.py`（整個檔載入失敗）。
fn pytest_name(line: &str) -> Option<&str> {
    let rest = (line.strip_prefix("FAILED ")).or_else(|| line.strip_prefix("ERROR "))?;
    let name = rest.split_once(" - ").map_or(rest, |(name, _)| name).trim();
    let file = name.split_once("::").map_or(name, |(file, _)| file);
    (file.ends_with(".py") && !file.contains(' ')).then_some(name)
}
