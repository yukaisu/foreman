//! 查停下原因的 AI：工作停下後，把那次執行的紀錄整理成一包檔（`gather`），派一個只准讀那一包的 AI 去查（`order`），
//! 讀回它的判斷、查到的原因與建議（`answer`）。說明在 `checkup.md`。
//!
//! 只做到「叫得動、讀得回來」：現在只有測試與考試（`tests/claude_real.rs` 的 `checkup_exam`）會叫，巡查、資料檔、畫面都不碰。
//! 整理 AI 格子那幾份（`ai_parts`）、派工單（`order_with`）、讀答案（`answer_with`）跟看有沒有卡住的那份（`stall.rs`）共用。
//!
//! 規矩：
//! - 執行資料夾的檔 AI 改得到：一律走 `read_regular`，不跟捷徑，免得把那一包以外的東西帶進來。
//! - 每一份都遮過字才寫（`guard::mask`），先遮再截：先截的話，切成兩半的金鑰認不出來。
//! - 某一份讀不到就在那一份寫「讀不到：原因」，其他照給。缺了什麼要讓查的 AI 知道，不然它會當成沒發生。
//! - 答案讀不懂算沒查出來，不猜一個。

use super::message::{
    AI_SAID_FILE, AiError, CollectKind, FORMAT, Finish, Launch, ORDER_FILE, Order, Outcome,
    RESULT_FILE, STDERR_FILE, run_dir,
};
use crate::guard::prints::CHANGED;
use crate::guard::{ASKS_FILE, AskLine, GuardSpec, Place, WHAT_CHARS, mask, read_asks_each};
use crate::read_file::{RUN_FILE_MAX, read_regular};
use crate::run_limited::{self, Ran};
use crate::store::chat::AiSaid;
use crate::store::read::Reader;
use crate::store::{JobId, Millis, Read, RunRow};
use crate::taipei;
use foreman_core::said::TAKE;
use serde_json::Value;
use std::collections::BTreeSet;
use std::os::unix::fs::MetadataExt;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::Duration;

/// 給 AI 的說明；有哪些檔由 `order` 接在後面。改了要重考（`checkup_exam`）。
pub const NOTE: &str = include_str!("checkup.md");

/// 一份最多幾個字，超過留最後面：出錯的地方多半在尾巴。
const PART_MAX: usize = 60_000;
/// 「前幾次」「同時停下的」每次的原因留開頭幾個字。
const BEFORE_CHARS: usize = 600;
const BESIDE_CHARS: usize = 200;
/// 結束前多久內停下的別件算「同時」。
const BESIDE: Millis = 30 * 60_000;
/// 服務紀錄取檔案變動前後各多久、最多幾行。
const AROUND: Millis = 60_000;
const SERVICE_LINES: usize = 60;
/// 讀服務紀錄最多等多久。
const JOURNAL_LIMIT: Duration = Duration::from_secs(10);

/// 讀一個服務從幾點到幾點的紀錄，一行一筆、開頭是帶時區的時刻。給多了沒關係，`gather` 自己再篩。
pub type Journal<'a> = &'a dyn Fn(&str, Millis, Millis) -> Result<String, String>;

/// 真的去問系統紀錄的那一支。
pub fn journal(service: &str, from: Millis, to: Millis) -> Result<String, String> {
    let mut cmd = Command::new("journalctl");
    cmd.args(["--user", "--no-pager", "--quiet", "-o", "short-iso", "-u"])
        .arg(service)
        .arg(format!("--since=@{}", from.div_euclid(1_000)))
        .arg(format!("--until=@{}", to.div_euclid(1_000) + 1));
    match run_limited::run(cmd, None, Some(JOURNAL_LIMIT)) {
        Ok(Ran::Done(out)) if out.status.success() => {
            Ok(String::from_utf8_lossy(&out.stdout).into_owned())
        }
        Ok(Ran::Done(out)) => Err(format!("journalctl 出錯（{}）", out.status)),
        Ok(Ran::TooLong { .. }) => Err("journalctl 太久沒回來".to_string()),
        Err(e) => Err(format!("journalctl 起不來：{e}")),
    }
}

/// 把第 `job` 件第 `run` 次執行的紀錄整理成一包檔，放進還不存在的資料夾 `into`；回檔名，照名字排。
/// `db` 是資料檔、`runs` 是放執行資料夾的地方，兩邊都只讀。`run` 要是真的跑過的那次：停下時另發的新編號沒有執行資料夾。
pub fn gather(
    db: &Path,
    runs: &Path,
    (job, run): (JobId, u64),
    journal: Journal,
    into: &Path,
) -> Result<Vec<String>, String> {
    let reader = Reader::open(db).map_err(|e| e.to_string())?;
    let all = reader.runs(job).map_err(|e| e.to_string())?;
    let this = (all.iter().find(|r| r.run == run))
        .ok_or_else(|| format!("第 {job} 件沒有第 {run} 次執行"))?;
    std::fs::create_dir(into).map_err(|e| format!("{} 建不起來：{e}", into.display()))?;
    let mut pack = Pack {
        into,
        names: Vec::new(),
    };
    let ended = this.ended_at.unwrap_or(Millis::MAX);
    pack.put("停下原因.md", Ok(why_text(&reader, this)))?;
    let before = (all.iter())
        .filter(|r| r.step == this.step && r.run < run)
        .map(|r| {
            let why = head(r.reason.as_deref(), BEFORE_CHARS);
            format!("第 {} 次 {} {} {why}", r.run, when(r.ended_at), result(r))
        });
    pack.put("前幾次.md", Ok(lines(before)))?;
    let said = reader.chat_of(job).map(|chat| {
        let yours = chat.iter().filter(|c| c.who == "you" && c.at <= ended);
        lines(yours.map(|c| format!("{}：{}", when(Some(c.at)), c.text)))
    });
    pack.put("使用者說過的話.md", said.map_err(|e| e.to_string()))?;
    let beside = (this.ended_at.ok_or("這次還沒結束".to_string())).and_then(|end| {
        let near = reader.stopped_beside(job, end - BESIDE, end);
        near.map_err(|e| e.to_string())
    });
    let beside = beside.map(|near| {
        lines(near.iter().map(|r| {
            let why = head(r.reason.as_deref(), BESIDE_CHARS);
            format!("第 {} 件 {} {}：{why}", r.job, when(r.ended_at), result(r))
        }))
    });
    pack.put("同時停下的.md", beside)?;

    let dir = run_dir(runs, job, run);
    let asks = if dir.join(ORDER_FILE).exists() {
        Some(ai_parts(&mut pack, &dir, None)?)
    } else {
        program_parts(&mut pack, &dir)?;
        None
    };
    let reason = this.reason.as_deref().unwrap_or_default();
    if reason.contains(CHANGED) {
        let text = changed_text(db, reason, asks.as_ref(), journal);
        pack.put("變了的檔.md", Ok(text))?;
    }
    pack.names.sort();
    Ok(pack.names)
}

/// 正在寫的那一包。
pub(super) struct Pack<'a> {
    pub(super) into: &'a Path,
    pub(super) names: Vec<String>,
}

impl Pack<'_> {
    /// 寫一份：遮字、太長砍前面；讀不到的寫原因。
    pub(super) fn put(&mut self, name: &str, text: Result<String, String>) -> Result<(), String> {
        let text = mask(&text.unwrap_or_else(|why| format!("讀不到：{why}")));
        let over = text.chars().count().saturating_sub(PART_MAX);
        let text = if over > 0 {
            let kept: String = text.chars().skip(over).collect();
            format!("（前面砍掉 {over} 字）\n{kept}")
        } else {
            text
        };
        std::fs::write(self.into.join(name), text).map_err(|e| format!("{name} 寫不進去：{e}"))?;
        self.names.push(name.to_string());
        Ok(())
    }
}

/// 「12-28 17:37:27」：同一分鐘裡誰先誰後要看得出來。
pub(crate) fn when(at: Option<Millis>) -> String {
    at.map_or_else(
        || "（沒有時間）".to_string(),
        |at| {
            let sec = at.div_euclid(1_000).rem_euclid(60);
            format!("{}:{sec:02}", taipei::date_clock(at))
        },
    )
}

fn result(r: &RunRow) -> &str {
    r.result.as_deref().unwrap_or("還沒結束")
}

/// 開頭幾個字，先遮再截。
fn head(text: Option<&str>, max: usize) -> String {
    mask(text.unwrap_or_default()).chars().take(max).collect()
}

/// 一行一筆；一筆都沒有寫「沒有」。
pub(super) fn lines(rows: impl Iterator<Item = String>) -> String {
    let all: Vec<String> = rows.collect();
    if all.is_empty() {
        "沒有".to_string()
    } else {
        all.join("\n")
    }
}

/// 執行資料夾裡一個檔的全文。
pub(super) fn text_of(dir: &Path, name: &str) -> Result<String, String> {
    match read_regular(&dir.join(name), RUN_FILE_MAX) {
        Ok((bytes, _)) => Ok(String::from_utf8_lossy(&bytes).into_owned()),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Err(format!("沒有 {name} 這個檔")),
        Err(e) => Err(format!("{name}：{e}")),
    }
}

fn json_of(dir: &Path, name: &str) -> Result<Value, String> {
    serde_json::from_str(&text_of(dir, name)?).map_err(|e| format!("{name} 不是 JSON：{e}"))
}

/// 停下原因：這件工作是什麼、哪一格、幾點到幾點、原因全文。
fn why_text(reader: &Reader, this: &RunRow) -> String {
    let (about, step) = job_text(reader, this);
    format!(
        "{about}\n\n停在{step}，{} 開始、{} 結束，結果 {}\n\n原因全文：\n{}\n",
        when(Some(this.started_at)),
        when(this.ended_at),
        result(this),
        this.reason.as_deref().unwrap_or("沒寫")
    )
}

/// 這件工作是什麼（工作、目標、完成條件，讀不到的寫原因）與「「<id>」這一格」；讀的是工作現在的樣子。
pub(super) fn job_text(reader: &Reader, this: &RunRow) -> (String, String) {
    let mut step = format!("第 {} 格", this.step);
    let about = match reader.job(this.job) {
        Ok(Some(Read::Ok(r))) => {
            if let Ok(frozen) = reader.frozen(&r.row.fingerprint)
                && let Some(s) = frozen.table.steps.get(this.step)
            {
                step = format!("「{}」這一格", s.id);
            }
            let locked = r.row.job.criteria.locked.as_ref();
            let criteria = locked.map_or_else(
                || "還沒定".to_string(),
                |l| {
                    let each = l.items.iter().zip(1..).map(|(c, n)| format!("\n{n}. {c}"));
                    each.collect()
                },
            );
            let purpose = r.row.purpose.as_deref().unwrap_or("沒寫");
            format!(
                "工作：{}\n目標：{purpose}\n完成條件：{criteria}",
                r.row.title
            )
        }
        Ok(Some(Read::Unreadable(u))) => format!("工作：{}\n其他讀不到：這件讀不出來", u.title),
        Ok(None) => "工作：讀不到：資料檔裡沒有這件".to_string(),
        Err(e) => format!("工作：讀不到：{e}"),
    };
    (about, step)
}

/// AI 做的那種：題目、說過的、做過的動作、交的結果、錯誤輸出。回做過的動作，給「變了的檔」數。
/// `upto` 給了：只留那一刻以前的行，沒有逐行時間的不給（拿跑完的執行考試時，不能讓它看到後來的事）。
/// 截的判斷放在讀每一份的地方，不另外事後過濾：漏截一份就洩題。
pub(super) fn ai_parts(
    pack: &mut Pack,
    dir: &Path,
    upto: Option<Millis>,
) -> Result<Result<Vec<AskLine>, String>, String> {
    let before = |at: Millis| upto.is_none_or(|u| at <= u);
    let order = json_of(dir, ORDER_FILE).map(|o| {
        let back = o["feedback"].as_array().into_iter().flatten();
        let back = lines(back.filter_map(Value::as_str).map(str::to_string));
        let prompt = o["prompt"].as_str().unwrap_or("讀不到：派工單沒有題目");
        format!("{prompt}\n\n之前被退回的原因：\n{back}\n")
    });
    pack.put("題目.md", order)?;
    // 一行一段；讀不懂的行照原樣留著。截在某一刻時丟掉：讀不出時刻就不知道在不在那一刻以前。
    let said = text_of(dir, AI_SAID_FILE).map(|t| {
        lines(
            t.lines()
                .filter_map(|l| match serde_json::from_str::<AiSaid>(l) {
                    Ok(s) => before(s.at).then(|| format!("{}：{}", when(Some(s.at)), s.text)),
                    Err(_) => upto.is_none().then(|| l.to_string()),
                }),
        )
    });
    pack.put("說過的.md", said)?;
    // 紀錄有一行讀不懂就不能說「都沒提到」：照樣列讀得懂的，另外講明少了幾行。
    let asks = if dir.join(ASKS_FILE).exists() {
        read_asks_each(dir)
    } else {
        Err(format!("沒有 {ASKS_FILE} 這個檔"))
    };
    let (text, asks) = match asks {
        Ok(each) => {
            let good = (each.good.into_iter().map(|(_, a)| a)).filter(|a| before(a.at));
            let good = last_of_each(good.collect());
            let mut text = lines(good.iter().map(|a| {
                let cut = if cut(a) { "（只留了開頭）" } else { "" };
                let at = when(Some(a.at));
                format!("{at} {} {} {}{cut}", a.tool, a.verdict, a.what)
            }));
            if each.bad > 0 {
                text.push_str(&format!("\n另有 {} 行讀不懂，沒列出來", each.bad));
            }
            let all = (each.bad == 0).then_some(good);
            (Ok(text), all.ok_or("動作紀錄有幾行讀不懂".to_string()))
        }
        Err(e) => (Err(e.clone()), Err(e)),
    };
    pack.put("做過的動作.md", text)?;
    let result = match upto {
        None => json_of(dir, RESULT_FILE).and_then(|mut v| {
            if let Some(o) = v.as_object_mut() {
                o.remove("account");
            }
            serde_json::to_string_pretty(&v).map_err(|e| e.to_string())
        }),
        // 跟真的還在跑、還沒有這個檔時一字不差。
        Some(_) => Err(format!("沒有 {RESULT_FILE} 這個檔")),
    };
    pack.put("交的結果.json", result)?;
    let stderr = match upto {
        None => text_of(dir, STDERR_FILE),
        Some(_) => Err("沒有逐行時間，截在某一刻時不給".to_string()),
    };
    pack.put("錯誤輸出.txt", stderr)?;
    Ok(asks)
}

/// 同一個動作寫了好幾行時只留最後一行（我們放行、Claude Code 再擋下會有兩行）；沒有編號的各算各的。
fn last_of_each(asks: Vec<AskLine>) -> Vec<AskLine> {
    let mut seen = BTreeSet::new();
    let mut kept: Vec<AskLine> = (asks.into_iter().rev())
        .filter(|a| a.tool_use_id.is_empty() || seen.insert(a.tool_use_id.clone()))
        .collect();
    kept.reverse();
    kept
}

/// 這個動作只留了開頭（`AskLine::what` 的上限）。
fn cut(a: &AskLine) -> bool {
    a.what.chars().count() >= WHAT_CHARS
}

/// 程式做的那種：派工單、結果、每次的輸出與報告，照原名。
fn program_parts(pack: &mut Pack, dir: &Path) -> Result<(), String> {
    let wanted = |n: &str| {
        let numbered = |a: &str, b: &str| n.starts_with(a) && n.ends_with(b);
        ["program-order.json", "program-result.json", "retry.json"].contains(&n)
            || numbered("output-", ".txt")
            || numbered("report-", ".json")
    };
    let found = std::fs::read_dir(dir).map(|all| {
        let names = all
            .flatten()
            .filter_map(|e| e.file_name().into_string().ok());
        let mut names: Vec<String> = names.filter(|n| wanted(n)).collect();
        names.sort();
        names
    });
    match found {
        Ok(names) if !names.is_empty() => {
            for name in names {
                pack.put(&name, text_of(dir, &name))?;
            }
            Ok(())
        }
        Ok(_) => pack.put("執行紀錄.md", Err("執行資料夾裡沒有紀錄".to_string())),
        Err(e) => pack.put("執行紀錄.md", Err(format!("執行資料夾：{e}"))),
    }
}

/// 不該動的檔變了：每個檔何時變的、最近一次換版是幾點、做過的動作有幾個提到它；變的是服務檔時附變動前後的服務紀錄。
/// `asks` 是 `None` 表示這一格是程式做的。
fn changed_text(
    db: &Path,
    reason: &str,
    asks: Option<&Result<Vec<AskLine>, String>>,
    journal: Journal,
) -> String {
    let modified = |p: &Path| {
        let m = std::fs::symlink_metadata(p).map_err(|e| e.to_string())?;
        let at = m.mtime() * 1_000 + m.mtime_nsec() / 1_000_000;
        Ok::<_, String>((at, m.uid()))
    };
    let mine = modified(db).ok().map(|(_, uid)| uid);
    let mut out = String::new();
    // 一行一個：「- 路徑（怎麼變的）」；「另有 N 處」那行沒有括號。只看緊接在那一句後面的：
    // 後面可能接著這一格本來沒過的原因（`prints::joined`），那裡的清單不是變了的檔。
    let list = (reason.lines().skip_while(|l| !l.contains(CHANGED)).skip(1))
        .map_while(|l| l.strip_prefix("- "));
    for line in list {
        let Some((path, how)) = line.rsplit_once('（') else {
            out.push_str(&format!("{line}（原因裡沒寫是哪幾個）\n\n"));
            continue;
        };
        out.push_str(&format!("## {path}（{how}\n"));
        if !path.starts_with('/') || path.contains('〔') {
            out.push_str("變動時間讀不到：原因裡的路徑被縮短或遮過\n\n");
            continue;
        }
        let path = Path::new(path);
        let changed = modified(path);
        match &changed {
            Ok((at, uid)) => out.push_str(&format!(
                "現在這份是 {} 改的，擁有者{}\n",
                when(Some(*at)),
                if mine == Some(*uid) {
                    "跟 foreman 同一個帳號（AI、使用者、換版都用它）"
                } else {
                    "是別的帳號"
                }
            )),
            Err(e) => out.push_str(&format!("變動時間讀不到：{e}\n")),
        }
        let name = path.file_name().unwrap_or_default().to_string_lossy();
        let service = (name.strip_suffix(".service"))
            .filter(|_| path.parent().is_some_and(|p| p.ends_with("systemd/user")));
        // 光寫「foreman」這種檔名幾乎每個指令都有，連上一層一起找；服務下指令時只寫名字。
        let mention = match (service, path.parent().and_then(Path::file_name)) {
            (Some(s), _) => s.to_string(),
            (None, Some(up)) => format!("{}/{name}", up.to_string_lossy()),
            (None, None) => name.to_string(),
        };
        out.push_str(&match asks {
            None => "這一格是程式做的，沒有動作紀錄\n".to_string(),
            Some(Err(e)) => format!("有沒有動作提到它，讀不到：{e}\n"),
            Some(Ok(asks)) => format!(
                "看得到的 {} 個動作裡，提到「{mention}」的 {} 個；其中 {} 個動作只留了開頭 {WHAT_CHARS} 字，\
                 後面寫了什麼看不到；叫別的程式去改的也看不出來\n",
                asks.len(),
                asks.iter().filter(|a| a.what.contains(&mention)).count(),
                asks.iter().filter(|a| cut(a)).count()
            ),
        });
        if let (Some(service), Ok((at, _))) = (service, &changed) {
            out.push_str("這個服務在檔案變動前後各 1 分鐘的系統紀錄：\n");
            out.push_str(&match journal(service, at - AROUND, at + AROUND) {
                Ok(text) => lines(around(&text, *at).into_iter()),
                Err(e) => format!("讀不到：{e}"),
            });
            out.push('\n');
        }
        out.push('\n');
    }
    let installed = modified(&db.with_file_name("installed-commit"));
    out.push_str(&match installed {
        Ok((at, _)) => format!("foreman 最近一次換版：{}\n", when(Some(at))),
        Err(e) => format!("foreman 最近一次換版的時間讀不到：{e}\n"),
    });
    out
}

/// 服務紀錄裡離 `at` 不超過 `AROUND` 的那幾行；太多時留離 `at` 最近的，順序照舊。沒寫時刻的行跟著上一行。
fn around(text: &str, at: Millis) -> Vec<String> {
    let mut last = None;
    let mut near: Vec<(Millis, usize, &str)> = Vec::new();
    for (n, line) in text.lines().enumerate() {
        last = line.split(' ').next().and_then(taipei::instant).or(last);
        if let Some(away) = last.map(|t| (t - at).abs()).filter(|a| *a <= AROUND) {
            near.push((away, n, line));
        }
    }
    near.sort_unstable();
    near.truncate(SERVICE_LINES);
    near.sort_unstable_by_key(|(_, n, _)| *n);
    near.into_iter().map(|(_, _, l)| l.to_string()).collect()
}

/// 派工單：在那一包（`pack`，裡面有 `files`）裡讀、只准讀檔、連不上就算沒查出來。
/// 程式、環境變數由叫的人放在 `ai`，受保護的位置放在 `places`；工作資料夾與「只准讀檔」在這裡定，叫的人改不到。
pub fn order(
    at: (JobId, u64),
    pack: PathBuf,
    files: &[String],
    places: Vec<Place>,
    ai: Launch,
) -> Order {
    order_with(("查停下的原因", NOTE), at, pack, files, places, ai)
}

/// 同上，步驟名與說明由叫的人給（看有沒有卡住的那份用）。只准讀檔與工作資料夾照樣在這裡定。
pub fn order_with(
    (step_name, note): (&str, &str),
    (job, run): (JobId, u64),
    pack: PathBuf,
    files: &[String],
    places: Vec<Place>,
    ai: Launch,
) -> Order {
    Order {
        format: FORMAT,
        job,
        run,
        step: 0,
        step_name: step_name.to_string(),
        entry: 1,
        prompt: format!("{note}\n目前的資料夾有：{}。\n", files.join("、")),
        feedback: Vec::new(),
        model: Some("opus".to_string()),
        conversation: None,
        beat_every_ms: 10_000,
        ai: Launch {
            cwd: Some(pack),
            guard: Some(GuardSpec {
                places,
                read_only: true,
                hello_limit_ms: None,
                #[cfg(debug_assertions)]
                fault: None,
            }),
            ..ai
        },
        opened_at: None,
        interrupted: false,
        wait_after_result_ms: None,
        outage_wait_ms: Some(0),
        account_limit_ms: None,
        account_every_ms: None,
        collect: CollectKind::Off,
        check_files: false,
        retried: false,
        control: None,
        restore: false,
        criteria: None,
        gives_criteria: false,
        checks_criteria: false,
        only_checks: None,
        answered: Vec::new(),
        brief: None,
        reads: Vec::new(),
        gives: vec![TAKE.to_string()],
        lines: Vec::new(),
        avoid: Vec::new(),
        staging: None,
        quota_pause: false,
        answers: Vec::new(),
        picks: Vec::new(),
        may_ask: false,
        chat: Vec::new(),
        waiting_words: Vec::new(),
        rules_note: false,
        asking: None,
        sorted: Vec::new(),
        to_sort: Vec::new(),
        code: None,
        check_first: false,
        explain: false,
        opinion: false,
        asked: Vec::new(),
        helpers: 0,
        watch: None,
        pr_title: None,
        took_over: None,
        lead: None,
        card: None,
        deadline: None,
        limit_min: None,
        card_wait_ms: None,
        // 查停下原因不是工作的一格：不問以後怎麼防，也不附規則。
        prevent: None,
        must_criteria: Vec::new(),
        shared_rules: Vec::new(),
    }
}

/// 停下的原因屬於哪一種。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Verdict {
    /// 碰巧：再跑一次多半會過。
    Again,
    /// 修得了：做事的 AI 自己改得了。
    Fixable,
    /// 等使用者。
    You,
}

impl Verdict {
    pub const ALL: [(Verdict, &'static str); 3] = [
        (Verdict::Again, "碰巧"),
        (Verdict::Fixable, "修得了"),
        (Verdict::You, "等使用者"),
    ];
}

/// 查到的。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Found {
    pub verdict: Verdict,
    /// 查到的原因。
    pub found: String,
    /// 建議使用者怎麼做。
    pub advice: String,
}

/// 沒查出來：為什麼；它寫過的原因照樣帶著，有就能給人看。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NotFound {
    pub why: String,
    pub did: Option<String>,
}

/// 查的 AI 這次失敗是不是等一下多半會好：只認撞額度（巡查派的單開著 `quota_pause` 才有）與連不上伺服器（`AiError::outage`），
/// 回給人看的一句。Claude Code 起不來、沒登入也會讓 `ai_error` 有值，那兩種等幾分鐘不會好，不能寫成 `ai_error.is_some()`：
/// 放寬了 tests/checkup_flow.rs 起不來那支紅（會派第二次）。
pub fn temporary(finish: &Finish) -> Option<String> {
    if matches!(finish.outcome, Outcome::QuotaHit) {
        return Some("撞到額度".to_string());
    }
    let what = finish.ai_error.as_ref().and_then(AiError::outage)?;
    Some(format!("連不上 AI 伺服器（{what}）"))
}

/// 讀查的 AI 交的結果。判斷只收那三種字，其他一律沒查出來。
pub fn answer(finish: &Finish) -> Result<Found, NotFound> {
    let (verdict, found, advice) = answer_with(finish, &Verdict::ALL)?;
    Ok(Found {
        verdict,
        found,
        advice,
    })
}

/// 讀查的 AI 交的結果，判斷只收 `words` 裡的字：回（判斷、查到的、建議）。其他一律沒查出來。
pub fn answer_with<V: Copy>(
    finish: &Finish,
    words: &[(V, &str)],
) -> Result<(V, String, String), NotFound> {
    let did = (finish.files_said.as_ref())
        .map(|f| f.did.trim().to_string())
        .filter(|d| !d.is_empty());
    let read = || {
        match &finish.outcome {
            Outcome::Passed { .. } => {}
            Outcome::Failed { reason } => return Err(format!("它說沒查完：{reason}")),
            Outcome::Broken { reason } => return Err(format!("沒做完：{reason}")),
            Outcome::QuotaHit => return Err("撞到額度".to_string()),
            Outcome::Asking => return Err("它反問了問題".to_string()),
        }
        let texts = finish.form.iter().flat_map(|f| &f.texts);
        let take = { texts }.find(|t| t.kind == TAKE).ok_or("沒交判斷")?;
        let (first, advice) = take.body.trim().split_once('\n').ok_or("沒寫建議")?;
        // 冒號打成半形照收：字是對的，不算猜。
        let said = (first.trim().strip_prefix("判斷"))
            .and_then(|s| s.strip_prefix(['：', ':']))
            .map(str::trim);
        let (verdict, _) = (words.iter())
            .find(|(_, word)| said == Some(*word))
            .ok_or_else(|| format!("看不懂它的判斷：{}", head(Some(first), 100)))?;
        Ok((
            *verdict,
            did.clone().ok_or("沒寫查到的原因")?,
            advice.trim().to_string(),
        ))
    };
    read().map_err(|why: String| NotFound {
        why,
        did: did.clone(),
    })
}
