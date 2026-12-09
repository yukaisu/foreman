//! 測試用的假 AI（`foreman fake-ai`）：代替真的 Claude Code，照題目裡 `fake:` 開頭的行演。
//! 是正式程式的一部分（之後的總驗收也用它），算進控制程式行數。
//!
//! 讀輸入的第一行（工人送的題目那一行，見 `line::prompt_line`），從題目挑出 `fake:` 開頭的行。
//! 照指令做完、印結果行之後，學 Claude Code 等輸入被關才往下（`linger` 從這裡開始算），再照 `exit` 結束；
//! `result none` 不印結果行，做完直接結束。
//!
//! | 指令 | 意思 | 沒寫時 |
//! |---|---|---|
//! | `fake: work <毫秒>` | 做多久 | 0 |
//! | `fake: output-every <毫秒>` | 做的期間多久印一行一般輸出 | 不印 |
//! | `fake: keep-alive-every <毫秒>` | 做的期間多久印一行維持連線 | 不印 |
//! | `fake: result passed` ／ `failed <原因>` ／ `broken <原因>` ／ `none` | 最後交什麼；`none` 是不交 | `passed` |
//! | `fake: children <JSON>` | 交「過」時一起交的子工作清單（`ChildSpec` 的陣列） | 不交 |
//! | `fake: exit <結束碼>` | 最後的結束碼 | 0 |
//! | `fake: linger <毫秒>` | 輸入被關之後再留多久才結束 | 0 |
//!
//! 第一行不是題目、`fake:` 後面不認得或數字讀不懂：錯誤輸出寫是哪一行、結束碼 2（打錯字不會默默照預設演）。

use super::line::{KEEP_ALIVE_LINE, parse_prompt_line, result_line};
use super::message::Outcome;
use foreman_core::decide::ChildSpec;
use std::io::{BufRead, Write};
use std::time::{Duration, Instant};

/// 讀不懂輸入或指令時的結束碼。
const EXIT_BAD_SCRIPT: u8 = 2;

/// 照題目演的劇本。
#[derive(Debug, Default)]
struct Script {
    work: Duration,
    output_every: Option<Duration>,
    keep_alive_every: Option<Duration>,
    /// `None` 是 `result none`。
    result: Option<Outcome>,
    children: Option<Vec<ChildSpec>>,
    exit: u8,
    linger: Duration,
}

pub fn main() -> u8 {
    let mut first = String::new();
    let stdin = std::io::stdin();
    let mut input = stdin.lock();
    if let Err(e) = input.read_line(&mut first) {
        return refuse(&format!("讀不到輸入：{e}"));
    }
    let Some(text) = parse_prompt_line(&first) else {
        return refuse(&format!("第一行不是題目：{}", first.trim_end()));
    };
    let script = match parse_script(&text) {
        Ok(script) => script,
        Err(why) => return refuse(&why),
    };
    work(&script);
    let Some(outcome) = script.result else {
        return script.exit;
    };
    let outcome = match (outcome, script.children) {
        (Outcome::Passed { .. }, Some(children)) => Outcome::Passed {
            children: Some(children),
        },
        (outcome, _) => outcome,
    };
    say(&result_line(&outcome));
    // 學 Claude Code：交了結果還不走，等輸入被關才結束。讀到結尾或讀錯都算關了。
    let _ = std::io::copy(&mut input, &mut std::io::sink());
    std::thread::sleep(script.linger);
    script.exit
}

fn parse_script(text: &str) -> Result<Script, String> {
    let mut script = Script {
        result: Some(Outcome::Passed { children: None }),
        ..Script::default()
    };
    for line in text.lines() {
        let Some(rest) = line.trim().strip_prefix("fake:") else {
            continue;
        };
        let rest = rest.trim();
        let (word, arg) = rest.split_once(' ').unwrap_or((rest, ""));
        let arg = arg.trim();
        let ms = || -> Result<Duration, String> {
            arg.parse::<u64>()
                .map(Duration::from_millis)
                .map_err(|_| format!("「{line}」的毫秒數讀不懂"))
        };
        match word {
            "work" => script.work = ms()?,
            "output-every" => script.output_every = Some(ms()?),
            "keep-alive-every" => script.keep_alive_every = Some(ms()?),
            "linger" => script.linger = ms()?,
            "exit" => {
                script.exit = arg
                    .parse::<u8>()
                    .map_err(|_| format!("「{line}」的結束碼讀不懂"))?;
            }
            "children" => {
                let children = serde_json::from_str(arg)
                    .map_err(|e| format!("「{line}」的子工作清單讀不懂：{e}"))?;
                script.children = Some(children);
            }
            "result" => script.result = parse_result(arg).ok_or(format!("「{line}」不認得"))?,
            _ => return Err(format!("不認得的指令：「{line}」")),
        }
    }
    Ok(script)
}

/// `result` 後面那段。外層 `None` 是讀不懂，內層 `None` 是 `none`（不交）。
fn parse_result(arg: &str) -> Option<Option<Outcome>> {
    let (kind, reason) = arg.split_once(' ').unwrap_or((arg, ""));
    let reason = reason.trim().to_string();
    match kind {
        "passed" => Some(Some(Outcome::Passed { children: None })),
        "failed" => Some(Some(Outcome::Failed { reason })),
        "broken" => Some(Some(Outcome::Broken { reason })),
        "none" => Some(None),
        _ => None,
    }
}

/// 做 `work` 那麼久，期間照間隔印一般輸出與維持連線。
fn work(script: &Script) {
    let start = Instant::now();
    let end = start + script.work;
    let mut next_output = script.output_every.map(|d| start + d);
    let mut next_keep = script.keep_alive_every.map(|d| start + d);
    let mut printed = 0u64;
    loop {
        let now = Instant::now();
        if next_output.is_some_and(|t| t <= now && t <= end) {
            printed += 1;
            say(&format!("做事中，第 {printed} 段"));
            next_output = next_output.zip(script.output_every).map(|(t, d)| t + d);
        }
        if next_keep.is_some_and(|t| t <= now && t <= end) {
            say(KEEP_ALIVE_LINE);
            next_keep = next_keep.zip(script.keep_alive_every).map(|(t, d)| t + d);
        }
        if now >= end {
            return;
        }
        let wake = [next_output, next_keep, Some(end)]
            .into_iter()
            .flatten()
            .filter(|t| *t > now)
            .min()
            .unwrap_or(end);
        std::thread::sleep(wake.saturating_duration_since(now));
    }
}

/// 印一行並立刻送出（輸出接到管道時不會自己送）。寫不出去（工人已經不讀了）就算了。
fn say(line: &str) {
    let mut out = std::io::stdout().lock();
    let _ = writeln!(out, "{line}");
    let _ = out.flush();
}

fn refuse(why: &str) -> u8 {
    let _ = writeln!(std::io::stderr(), "假 AI：{why}");
    EXIT_BAD_SCRIPT
}
