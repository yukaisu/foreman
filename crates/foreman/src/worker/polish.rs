//! 說明卡不合格時請 AI 改：算過的那一格，在寫結果之前做。這裡只決定要不要問、問什麼、收哪一張；怎麼叫 AI 是 `run.rs` 給的。
//!
//! 說明卡是給人看的摘要，寫壞不值得重做一格，所以不併進 `run.rs` 的補正那一輪（那邊補完還少會算不過）：
//! 1. 做完的成果先存好才問，之後只從回答拿說明卡，別的一律不看。
//! 2. 最多問 `ROUNDS` 次，每次之前都看離這一格的時限還夠不夠；問不成、問完還是不合格，都照過，標成不完整。
//! 3. 回答裡讀得到說明卡就用，不管那次怎麼結束；AI 撞額度、起不來、超過時間、改口說不過這類（`Reply::stop`）就不再問。

use super::message::Order;
use super::run::now_ms;
use crate::store::Millis;
use foreman_core::card::{Card, check};
use std::time::Duration;

/// 最多請它改幾次。
const ROUNDS: u32 = 2;

/// 一次最多等多久，從叫 AI 那一刻算。只改幾句字，正常不到一分鐘；測試用派工單的 `card_wait_ms` 調短。
pub(super) const WAIT: Duration = Duration::from_secs(180);

/// 離這一格的時限至少還有這麼久才問：等滿一次，再留一分鐘寫結果。少了會被控制程式當成逾時，做完的也不算。
const ROOM: Millis = 240_000;

/// 問一次的結果。
pub(super) struct Reply {
    /// 回答裡的說明卡。
    pub card: Option<Card>,
    /// 不該再問的原因；沒有是空的。
    pub stop: Option<String>,
}

/// 查 `written`、需要時請 AI 改，留下要存的那一張。派工單沒要說明卡就什麼都不做。`ask` 送一段題目、等它答完；
/// `talk`：AI 報過對話編號，接得回去。最後還是不合格才回一句，記進結果檔的 `again`。
pub(super) fn card(
    order: &Order,
    talk: bool,
    written: &mut Option<Card>,
    mut ask: impl FnMut(&str) -> Reply,
) -> Option<String> {
    let want = order.card.as_ref()?;
    let before = want.before.as_ref();
    let mut card = written.take().unwrap_or_default().tidy(want.asks, before);
    let mut bad = check(&card, want.asks, &order.avoid);
    let mut asked = 0;
    let mut stop = None;
    while !bad.is_empty() && asked < ROUNDS && stop.is_none() {
        stop = cannot_ask(order, talk);
        if stop.is_some() {
            break;
        }
        asked += 1;
        let reply = ask(&prompt(&bad));
        if let Some(newer) = reply.card {
            card = card.patched(newer, want.asks);
            bad = check(&card, want.asks, &order.avoid);
        }
        stop = reply.stop;
    }
    let note = (!bad.is_empty()).then(|| {
        let why: Vec<&str> = bad.iter().map(|(_, why)| why.as_str()).collect();
        let stop = stop.map(|s| format!("（{s}）")).unwrap_or_default();
        let how = match asked {
            0 => "說明卡不合格，沒請 AI 改".to_string(),
            n => format!("說明卡退回 {n} 次還不合格"),
        };
        format!("{how}{stop}：{}", why.join("；"))
    });
    *written = Some(if note.is_some() {
        card.keep_good(before, want.asks, &order.avoid)
    } else {
        card
    });
    note
}

/// 為什麼不能問；可以問是空的。
fn cannot_ask(order: &Order, talk: bool) -> Option<String> {
    if !talk {
        return Some("AI 沒報對話編號，接不回去".to_string());
    }
    let left = order.deadline.map(|at| at - now_ms());
    let enough = left.is_some_and(|left| left >= ROOM);
    (!enough).then(|| "離這一格的時限太近".to_string())
}

fn prompt(bad: &[(&'static str, String)]) -> String {
    let mut text = "只限這一次：只重交說明卡，不要做別的動作，用別的工具會被擋下。這一格做完的都算數，不用重做；之後的步驟照常。\n\
         說明卡（summary 的 card）有這幾處不合格：\n"
        .to_string();
    for (key, why) in bad {
        text.push_str(&format!("- {why}（欄位 {key}）\n"));
    }
    text.push_str(
        "card 只寫上面這幾格，其他的程式會沿用。表格別的欄照這樣填：outcome 填 passed、did 寫「改說明卡」、files 給空陣列。\n",
    );
    text
}
