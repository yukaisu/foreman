//! `foreman table check <檔>`：查一份步驟表合不合格，合格就照順序列出每一格。
//!
//! 結束碼：0 合格、1 不合格、2 檔案讀不到（跟「不合格」分得開）。

use foreman_core::actions::{self, CURRENT_STAGE};
use foreman_core::table::{self, Body, Cond, Op, Step, Table, Value};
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
    // 提示詞與腳本的路徑相對於表所在的資料夾。
    let dir = path.parent().unwrap_or(Path::new(""));
    match table::parse_with_files(&text, &|rel| dir.join(rel).is_file()) {
        Ok(table) => {
            print_table(&table);
            0
        }
        Err(problems) => {
            say(&format!("不合格，{} 處：", problems.len()));
            for problem in &problems {
                say(&format!("- {problem}"));
            }
            1
        }
    }
}

fn print_table(table: &Table) {
    let (name, format, count) = (&table.name, table.format, table.steps.len());
    say(&format!("合格：{name}（格式 {format}），共 {count} 格"));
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
        let later = actions::find(action).filter(|a| a.stage > CURRENT_STAGE);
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
            ..
        } => {
            if *conversation != step.id {
                parts.push(format!("對話 {conversation}"));
            }
            parts.extend(model.as_ref().map(|m| format!("模型 {m}")));
            back(&mut parts, timeout_min, on_fail);
        }
        Body::Program {
            action,
            script,
            sets,
            timeout_min,
            on_fail,
        } => {
            parts.push(format!("動作 {action}"));
            parts.extend(script.as_ref().map(|s| format!("腳本 {s}")));
            if !sets.is_empty() {
                parts.push(format!("算出 {}", sets.join("、")));
            }
            back(&mut parts, timeout_min, on_fail);
        }
        Body::Gate { title, reject_to } => {
            parts.push(format!("「{title}」"));
            let back = reject_to.as_deref().unwrap_or("取消這件工作");
            parts.push(format!("退回 → {back}"));
        }
        Body::Children { from } => parts.push(format!("子工作清單取自 {from}，等它們都做完")),
    }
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
