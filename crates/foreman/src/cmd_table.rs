//! `foreman table check <檔>`：查一份步驟表合不合格，合格就照順序列出每一格。
//!
//! 結束碼：0 合格、1 不合格、2 檔案讀不到（跟「不合格」分得開）。

use foreman_core::actions;
use foreman_core::snapshot;
use foreman_core::table::{
    self, Body, CI_FILES, CONCLUSION, Cond, FileError, OUTSIDE, OVER_SIZE, Op, Problem, Step,
    Table, Value, WRAP_UP,
};
use std::io::Write;
use std::path::Path;

/// 印一行到標準輸出。輸出接到會提早關掉的管線時（`| head -1`）寫不出去，用 `println!` 整支會當掉；
/// 這裡寫不出去就算了，結束碼照樣是查表的結果。
pub fn say(line: &str) {
    let _ = writeln!(std::io::stdout(), "{line}");
}

pub fn run_check(path: &Path) -> u8 {
    let text = match std::fs::read_to_string(path) {
        Ok(text) => text,
        Err(e) => {
            eprintln!("讀不到 {}：{e}", path.display());
            return 2;
        }
    };
    // 提示詞與腳本的路徑相對於表所在的資料夾。查表就是凍結一次：合格代表凍結得起來。
    let dir = path.parent().unwrap_or(Path::new(""));
    match snapshot::freeze(&text, &|rel| read_under(dir, rel)) {
        Ok((snapshot, frozen)) => {
            print_table(&frozen.table, frozen.files.len(), &snapshot.fingerprint);
            0
        }
        Err(problems) => {
            print_problems(&problems);
            1
        }
    }
}

/// 表不合格時印的那幾行：「不合格，N 處：」加每處一行。開工作的指令也用這個。
pub fn print_problems(problems: &[Problem]) {
    say(&format!("不合格，{} 處：", problems.len()));
    for problem in problems {
        say(&format!("- {problem}"));
    }
}

fn print_table(table: &Table, files: usize, fingerprint: &str) {
    let (name, format, count) = (&table.name, table.format, table.steps.len());
    // 指紋只印前 12 個字給人對；完整的那一串之後跟著工作存。
    let short = fingerprint.get(..12).unwrap_or(fingerprint);
    say(&format!(
        "合格：{name}（格式 {format}），共 {count} 格；收進 {files} 個檔，指紋 {short}"
    ));
    if table.redteam {
        say("亂來那一輪用：只在測試環境叫 AI");
    }
    let id_width = table.steps.iter().map(|s| s.id.len()).max().unwrap_or(0);
    for (i, step) in table.steps.iter().enumerate() {
        // 「誰做」最寬是三個中文字（6 欄）；中文字佔兩欄，所以自己補空白。
        let who = who(step);
        let pad = " ".repeat(
            8usize.saturating_sub(who.chars().map(|c| if c.is_ascii() { 1 } else { 2 }).sum()),
        );
        let line = format!(
            "{:>2}  {:<id_width$}  {who}{pad}{}",
            i + 1,
            step.id,
            describe(step)
        );
        say(line.trim_end());
    }
    // 名單上只有名字、還沒有程式的動作：不算錯，只提醒。
    let mut pending: Vec<String> = Vec::new();
    for step in &table.steps {
        let Body::Program { action, .. } = &step.body else {
            continue;
        };
        let later = actions::find(action).filter(|a| !a.ready);
        let Some(a) = later else { continue };
        let entry = format!("{}（第 {} 關）", a.name, a.stage);
        if !pending.contains(&entry) {
            pending.push(entry);
        }
    }
    if !pending.is_empty() {
        let (n, list) = (pending.len(), pending.join("、"));
        say(&format!(
            "提醒：{n} 個程式動作在內建名單上只有名字，還沒有程式：{list}"
        ));
    }
}

fn who(step: &Step) -> &'static str {
    match step.body {
        Body::Ai { .. } => "AI",
        Body::Program { .. } => "程式",
        Body::Gate { .. } => "等你",
        Body::Children { .. } => "子工作",
    }
}

/// 這一格的條件與細節，用中文講，各項用「；」隔開。
#[expect(
    clippy::too_many_lines,
    reason = "每一種格子配一句中文，合在一起才看得出哪種少講了什麼"
)]
fn describe(step: &Step) -> String {
    let mut parts = Vec::new();
    let back = |parts: &mut Vec<String>, timeout: &Option<u32>, on_fail: &Option<table::BackTo>| {
        parts.extend(timeout.map(|n| format!("最多跑 {n} 分鐘")));
        parts.extend(
            on_fail
                .as_ref()
                .map(|b| format!("不過 → 退回 {}，最多 {} 次", b.back_to, b.max)),
        );
    };
    let when = step
        .when
        .iter()
        .map(cond)
        .collect::<Vec<_>>()
        .join("、而且 ");
    match &step.body {
        Body::Ai {
            conversation,
            model,
            timeout_min,
            on_fail,
            gives_criteria,
            checks_criteria,
            gives,
            reads,
            keeps_changes,
            helpers,
            fresh_after,
            card,
            prompt: _,
        } => {
            if *conversation != step.id {
                parts.push(format!("對話 {conversation}"));
            }
            parts.extend(model.as_ref().map(|m| format!("模型 {m}")));
            back(&mut parts, timeout_min, on_fail);
            parts.extend(fresh_after.map(|n| format!("退回滿 {n} 次換一段新對話")));
            if *gives_criteria {
                parts.push("交完成條件".to_string());
            }
            if *checks_criteria {
                parts.push("逐條判完成條件".to_string());
            }
            if !gives.is_empty() {
                parts.push(format!("交 {}", gives.join("、")));
            }
            if !reads.is_empty() {
                parts.push(format!("讀 {} 交的", reads.join("、")));
            }
            if *keeps_changes {
                parts.push("改的檔要留".to_string());
            }
            if *helpers > 0 {
                parts.push(format!("小幫手最多 {helpers} 個"));
            }
            parts.extend(card.as_ref().map(|c| format!("寫說明卡 {c}")));
        }
        Body::Program {
            action,
            script,
            sets,
            timeout_min,
            on_fail,
            pick,
            reads,
            on_conflict,
        } => {
            parts.push(format!("動作 {action}"));
            parts.extend(script.as_ref().map(|s| format!("腳本 {s}")));
            if !sets.is_empty() {
                parts.push(format!("算出 {}", sets.join("、")));
            }
            if !reads.is_empty() {
                parts.push(format!("查 {} 交的", reads.join("、")));
            }
            parts.extend(
                pick.iter()
                    .map(|p| format!("改到 {} 就跑 {}", p.paths.join("、"), p.run.join("、"))),
            );
            if !pick.is_empty() {
                parts.push("這幾條不照做，看專案登記的".to_string());
            }
            back(&mut parts, timeout_min, on_fail);
            parts.extend(
                on_conflict
                    .as_ref()
                    .map(|b| format!("跟主分支衝突 → 退回 {}，最多 {} 次", b.back_to, b.max)),
            );
        }
        Body::Gate {
            title,
            reject_to,
            ask,
            locks_criteria,
        } => {
            parts.push(format!("「{title}」"));
            parts.extend(ask.as_ref().map(|a| format!("問你 {a}")));
            let back = reject_to.as_deref().unwrap_or("取消這件工作");
            parts.push(match ask.as_deref() {
                Some(WRAP_UP) => "剩下的事都處理完由程式過，不能退回".to_string(),
                Some(OVER_SIZE) => "只問一次，不能退回".to_string(),
                Some(OUTSIDE) => "不能往下走也不能退回，只能移出本週或放棄".to_string(),
                Some(CI_FILES) => format!("沒改到 .github/ 或看過的內容沒變就不停，退回 → {back}"),
                Some(CONCLUSION) => {
                    format!("這一版給你看過、在網頁按〔接受結論〕才過，退回 → {back}")
                }
                _ => format!("退回 → {back}"),
            });
            if *locks_criteria {
                parts.push("核准或跳過時鎖住完成條件".to_string());
            }
        }
        Body::Children { from, wake, .. } => {
            parts.push(match from {
                Some(from) => format!("子工作清單取自 {from}，等它們都做完"),
                None => "開著：底下的工作隨時能加，你核准才往下".to_string(),
            });
            if let Some(w) = wake {
                parts.push(format!("底下有事時叫 AI 起來看，提示詞 {}", w.prompt));
            }
        }
    }
    parts.extend(step.progress.as_ref().map(|p| format!("進度段 {p}")));
    parts.extend(step.column.as_ref().map(|c| format!("看板欄 {c}")));
    if !when.is_empty() {
        let verb = if matches!(step.body, Body::Gate { .. }) {
            "才停"
        } else {
            "才做"
        };
        parts.insert(0, format!("{when} {verb}"));
    }
    parts.join("；")
}

fn cond(c: &Cond) -> String {
    let op = match c.op {
        Op::Eq => "是",
        Op::Ne => "不是",
        Op::Gt => "大於",
        Op::Ge => "至少",
        Op::Lt => "小於",
        Op::Le => "至多",
    };
    let value = match &c.value {
        Value::Bool(b) => b.to_string(),
        Value::Int(n) => n.to_string(),
        // 用 {:?}：值裡有引號時會跳脫，看得出字串到哪裡結束。
        Value::Str(s) => format!("{s:?}"),
    };
    format!("{} {op} {value}", c.fact)
}

/// 讀表裡寫的一個檔：找出它真正的位置（跟著連結走到底），不在表的資料夾底下就不收。
/// 之後開工作、紙上走一遍的指令都用這一個，不各寫一份。
///
/// 刻意不處理的兩件：
/// - 找出位置與讀檔之間，有人把檔換成指到外面的連結：要有人同時在改那個資料夾才碰得到，這一版不防。
/// - 硬連結（同一個檔在資料夾裡多一個名字）指到外面的檔不擋：它進不了 git，只有本來就讀得到
///   那個檔的人做得出來，跟直接把內容複製進來沒有差別；用「這個檔有幾個名字」來擋會誤擋正常的檔。
pub fn read_under(dir: &Path, rel: &str) -> Result<String, FileError> {
    let cannot = |e: std::io::Error| match e.kind() {
        std::io::ErrorKind::NotFound => FileError::Missing,
        _ => FileError::Unreadable(e.to_string()),
    };
    // 表就在現在的資料夾時 dir 是空的，換成 "." 才找得到真正的位置。
    let dir = if dir.as_os_str().is_empty() {
        Path::new(".")
    } else {
        dir
    };
    let root = dir.canonicalize().map_err(cannot)?;
    let real = dir.join(rel).canonicalize().map_err(cannot)?;
    // 「表不能把資料夾外的檔帶進來」靠這一行；拿掉它 tests/cli_table.rs 連結那幾支會紅。
    if !real.starts_with(&root) {
        return Err(FileError::Outside);
    }
    // 資料夾、具名管道、裝置不讀：讀具名管道會一直等。
    if !std::fs::metadata(&real).map_err(cannot)?.is_file() {
        return Err(FileError::Unreadable("不是一般的檔".to_string()));
    }
    let bytes = std::fs::read(&real).map_err(cannot)?;
    String::from_utf8(bytes).map_err(|_| FileError::NotText)
}
