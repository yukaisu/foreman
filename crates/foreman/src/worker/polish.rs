//! 說明卡不合格時請 AI 改：算過的那一格，在寫結果之前做。這裡只決定要不要問、問什麼、收哪一張；怎麼叫 AI 是 `run.rs` 給的。
//!
//! 說明卡是給人看的摘要，寫壞不值得重做一格，所以不併進 `run.rs` 的補正那一輪（那邊補完還少會算不過）：
//! 1. 做完的成果先存好才問，之後只從回答拿說明卡，別的一律不看。
//! 2. 最多問 `ROUNDS` 次，每次之前都看離這一格的時限還夠不夠（沒有時限就不用看）；問不成、問完還是不合格，都照過，標成不完整。
//! 3. 回答裡讀得到說明卡就用，不管那次怎麼結束；AI 撞額度、起不來、超過時間、改口說不過這類（`Reply::stop`）就不再問。
//!
//! 「說明卡寫壞不重做這一格」有兩個例外，都不是這裡決定的：改到一半工人被砍掉，結果還沒寫出去，整格重做；
//! 改的時候動到盯著的檔，這一格算沒做完，停下等人（`run.rs` 的 `resume`）。

use super::message::Order;
use super::run::now_ms;
use crate::store::Millis;
use foreman_core::card::{Card, check};
use std::time::Duration;

/// 最多請它改幾次。兩次沒有量過：第一次多半是沒看懂哪裡不合格，再給一次；還不行就是題目講不清楚，多問只多花時間。
/// 什麼時候改：結果檔常出現「說明卡退回 2 次還不合格」、看起來再一次就會好。
const ROUNDS: u32 = 2;

/// 一次最多等多久，從叫 AI 那一刻算。只改幾句字，正常不到一分鐘，留三倍給機器忙的時候（沒有量過）；測試用派工單的
/// `card_wait_ms` 調短。什麼時候放寬：常常等滿了 AI 還在寫。放寬要連 `ROOM` 一起加。
pub(super) const WAIT: Duration = Duration::from_secs(180);

/// 離這一格的時限至少還有這麼久才問：等滿一次，再留一分鐘寫結果。少了會被控制程式當成逾時，做完的也不算。
const ROOM: Millis = 240_000;

/// 備註那一格在 `card::check` 回的欄位名。
const NOTE: &str = "note";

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
            let gone = newer.note.as_deref().is_none_or(|n| n.trim().is_empty());
            card = card.patched(newer, want.asks);
            // 備註可以不寫：說它不合格、這次沒交，就是拿掉了，不補舊的回來。
            if gone && bad.iter().any(|(key, _)| *key == NOTE) {
                card.note = None;
            }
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
    // 沒有時限（有人看的 AI 格子沒寫）就不會被當成逾時，照樣問。拿掉 tests/card_rounds.rs「沒有時限照問」那支會紅。
    let enough = left.is_none_or(|left| left >= ROOM);
    (!enough).then(|| "離這一格的時限太近".to_string())
}

fn prompt(bad: &[(&'static str, String)]) -> String {
    let mut text = "只限這一次：只重交說明卡，不要做別的動作，用別的工具會被擋下。這一格做完的都算數，不用重做；之後的步驟照常。\n\
         說明卡（summary 的 card）有這幾處不合格：\n"
        .to_string();
    for (key, why) in bad {
        text.push_str(&format!("- {why}（欄位 {key}）\n"));
    }
    if bad.iter().any(|(key, _)| *key == NOTE) {
        text.push_str("備註可以不寫：想拿掉就把 note 交成空字串。\n");
    }
    text.push_str(
        "card 只寫上面這幾格，其他的程式會沿用。表格別的欄照這樣填：outcome 填 passed、did 寫「改說明卡」、files 給空陣列。\n",
    );
    text
}
