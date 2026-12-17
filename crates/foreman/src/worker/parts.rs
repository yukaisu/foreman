//! 題目在提示詞後面多的幾段：這件工作（有示意圖時多一句它在哪）、前面的格子交的、repo 的 `CLAUDE.md`、寫作風格、風險、
//! 給使用者看的檔（設了產出資料夾才有）、這一格要交的。
//! 只把派工單裡的東西排成文字，不讀檔；讀檔與算的在控制程式組派工單時（`watch.rs` 的 `order`）。
//! 派工單沒有的段不印，所以舊版控制程式寫的派工單組出來的題目跟以前一字不差。
//!
//! repo 的說明檔為什麼由這裡放進題目：AI 開著 `--safe-mode`（`claude.rs` 的 `FIXED`），自己不讀任何規則檔；
//! 關掉它會連使用者家目錄的規則一起讀進來。放棄的是 AI 自己找子資料夾裡的說明檔。

use super::message::{Order, OrderBrief, OrderRead};
use super::outputs::MOCKUPS;
use super::{FROM_USER, TO_USER};
use foreman_core::said::{MOCKUP, label};

pub fn push(text: &mut String, order: &Order) {
    if let Some(b) = &order.brief {
        push_goal(text, b, order.gives.iter().any(|g| g == MOCKUP));
    }
    push_reads(text, &order.reads);
    if let Some(b) = &order.brief {
        text.push_str("\n\n## 這個 repo 的 CLAUDE.md\n");
        text.push_str(
            (b.repo_notes.as_deref()).unwrap_or("沒有：目前所在的資料夾最上層沒有這個檔。\n"),
        );
        for (title, body) in [
            ("寫作風格", &b.style),
            ("風險", &b.risk),
            ("最近一次檢查", &b.checks),
        ] {
            if let Some(body) = body {
                text.push_str(&format!("\n\n## {title}\n{body}"));
            }
        }
    }
    push_gives(text, order);
}

fn push_goal(text: &mut String, b: &OrderBrief, draws: bool) {
    let purpose = b.purpose.as_deref().unwrap_or("開工作時沒寫目標");
    text.push_str(&format!(
        "\n\n## 這件工作\n標題：{}\n目標：{purpose}\n",
        b.title
    ));
    if let Some(about) = &b.about {
        text.push_str(&format!("說明：{about}\n"));
    }
    // 最新一版示意圖（工人起 AI 前複製進來，`run.rs` 的 `before_ai`；放不成時派工單的 `mockup` 已經拿掉）。
    // 要交示意圖的格子再進來就是被退回重畫，不寫「照它做」。
    if let Some(m) = &b.mockup {
        let at = format!("{FROM_USER}/{MOCKUPS}/");
        text.push_str(&if draws {
            format!("上一版（第 {} 版）在 {at}，被退回了，照退回的意見改\n", m.n)
        } else {
            format!("示意圖最新一版（第 {} 版）在 {at}，畫面照它做\n", m.n)
        });
    }
}

fn push_reads(text: &mut String, reads: &[OrderRead]) {
    if reads.is_empty() {
        return;
    }
    text.push_str("\n\n## 前面的格子交的\n");
    for r in reads {
        if let Some(why) = &r.missing {
            text.push_str(&format!("### {} 那格\n{why}\n", r.step));
        }
        for t in &r.texts {
            text.push_str(&format!(
                "### {} 那格交的{}（第 {} 次寫的那份）\n{}\n",
                r.step,
                label(&t.kind),
                r.entry,
                t.body
            ));
        }
        if !r.mockups.is_empty() {
            text.push_str(&format!(
                "### {} 那格交的示意圖\n{}\n",
                r.step,
                r.mockups.join("、")
            ));
        }
    }
}

fn push_gives(text: &mut String, order: &Order) {
    // 設了產出資料夾（派工單有暫存處）才收 `foreman-to-user/`，沒設就不提。
    if order.staging.is_some() {
        text.push_str(&format!(
            "\n\n## 給使用者看的檔\n截圖、報告這類要給使用者看的檔，放進目前所在資料夾最上層的 {TO_USER}/（只放檔，不放資料夾），不用列進改檔清單。\n"
        ));
    }
    if order.gives.is_empty() {
        return;
    }
    text.push_str("\n\n## 這一格要交的\n說「過」時要交齊，少了會請你補。\n");
    for kind in &order.gives {
        text.push_str(&if kind == MOCKUP {
            format!("- 示意圖：PNG 檔，放在目前所在的資料夾裡（不要放進 {TO_USER}/），每張的路徑列進 mockups，檔名不能重複\n")
        } else {
            format!("- {}全文：放進 texts，kind 寫 {kind}\n", label(kind))
        });
    }
    if !order.lines.is_empty() {
        let lines: Vec<String> = (order.lines.iter())
            .map(|l| format!("{}（{l}）", label(l)))
            .collect();
        text.push_str(&format!(
            "- 給使用者看的短句，放進 summary：{}\n",
            lines.join("、")
        ));
    }
    if !order.avoid.is_empty() {
        text.push_str(&format!(
            "交的文字、短句與 did 裡不能用下面這些沒人看得懂的詞，寫成「白話（詞）」也算用了，用了會退回重寫：{}\n",
            order.avoid.join("、")
        ));
    }
}
