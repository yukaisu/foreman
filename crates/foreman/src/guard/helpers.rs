//! 工人的 AI 派小幫手（Claude Code 的 `Agent` 工具）准不准：這一格准幾個、同時幾個、怎麼派才行。
//! `rules::RULES` 照舊不認得這兩種工具，只有工人的 `answer_ask` 在 `mine` 時改問這裡；別的呼叫者忘了接，結果是擋，不是放。
//! 小幫手自己下指令、讀寫檔不歸這裡：跟主 AI 一樣走 `rules::RULES`。
//! 數量由工人數（`worker/helpers.rs`），這裡只照給的數字判。每一條由 tests/helpers.rs 的 `each_rule_denies` 守，拿掉那條那列紅。

use super::{Ask, Layer, Verdict};
use serde_json::Value;

/// 擋下時記的規則名。
pub const RULE: &str = "helpers";

/// 派小幫手的工具。
pub const SPAWN: &str = "Agent";

/// 小幫手把回報交給主 AI 用的工具（auto 模式下才有，2026-12-27 用 2.1.358 實測）；擋了主 AI 就拿不到任何內容。
pub const HANDBACK: &str = "SubagentHandback";

/// 准派的種類：什麼都能做的、只找東西的。別種多半上網抓頁或替主 AI 規劃，用不到就不開。
pub const KINDS: &[&str] = &["general-purpose", "Explore"];

/// 准指定的模型（只收簡稱）；不寫就跟主 AI 一樣。
pub const MODELS: &[&str] = &["haiku", "sonnet", "opus"];

/// 同時最多幾個：讓一個挑毛病的、一個試讀的能一起跑。Claude Code 自己的上限（`claude::HELPER_ENV`）要是同一個數。
pub const AT_ONCE: usize = 2;

/// 准帶的參數。其他一律不准：`isolation` 會另開一份專案副本，以後新加的也先擋。
const FIELDS: &[&str] = &[
    "description",
    "prompt",
    "subagent_type",
    "model",
    "run_in_background",
];

/// 這次執行現在派到哪：准幾個、用掉幾個、幾個還沒回來。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Room {
    pub max: usize,
    pub used: usize,
    pub running: usize,
    /// 這次派工的編號已經放行過一次。
    pub seen: bool,
    /// 先前派過幾個的紀錄讀不懂。
    pub lost: bool,
}

/// 這次詢問歸這裡判嗎：派小幫手、小幫手交回報，或小幫手（不是主 AI）要交結果表。
pub fn mine(ask: &Ask) -> bool {
    match ask.tool.as_str() {
        SPAWN | HANDBACK => true,
        "StructuredOutput" => ask.agent.is_some(),
        _ => false,
    }
}

/// 由上往下，先符合的算。只給 `mine` 的詢問。
pub fn answer(ask: &Ask, room: &Room) -> Verdict {
    match refuse(ask, room) {
        None => Verdict::Pass,
        Some(why) => Verdict::Deny {
            layer: Layer::List,
            rule: RULE.to_string(),
            why,
        },
    }
}

fn refuse(ask: &Ask, room: &Room) -> Option<String> {
    let by_helper = ask.agent.is_some();
    match ask.tool.as_str() {
        HANDBACK if by_helper => return None,
        HANDBACK => return Some("這是小幫手交回報用的，你不是小幫手".to_string()),
        SPAWN => {}
        // 現在小幫手沒有這個工具；防以後多給。
        _ => return Some("交結果由派你的 AI 做，你把回報交給它就好".to_string()),
    }
    if room.max == 0 {
        return Some("這一格不准派小幫手，自己做".to_string());
    }
    if by_helper {
        return Some("小幫手不能再派小幫手，自己做".to_string());
    }
    let Some(input) = ask.input.as_object() else {
        return Some("派小幫手的參數讀不懂".to_string());
    };
    if let Some(odd) = input.keys().find(|k| !FIELDS.contains(&k.as_str())) {
        return Some(format!("派小幫手不能帶 {odd}，拿掉再派"));
    }
    if input.get("run_in_background") != Some(&Value::Bool(false)) {
        return Some("派小幫手要寫 run_in_background: false，等它回來再往下做".to_string());
    }
    let word = |name: &str| input.get(name).and_then(Value::as_str);
    if !word("subagent_type").is_some_and(|k| KINDS.contains(&k)) {
        return Some(format!("subagent_type 只能是 {}", KINDS.join("、")));
    }
    if input.contains_key("model") && !word("model").is_some_and(|m| MODELS.contains(&m)) {
        return Some(format!(
            "model 只能是 {}，或不寫（跟你用一樣的）",
            MODELS.join("、")
        ));
    }
    // 沒有編號、或跟前面的同一個編號，就對不到它開始與結束：數不準，還會一直等它回來。
    if ask.tool_use_id.is_empty() || room.seen {
        return Some("這次派工沒有自己的編號，數不到它，再派一次".to_string());
    }
    if room.lost {
        return Some("先前派過幾個小幫手的紀錄讀不懂，這次不再派；剩下的自己做".to_string());
    }
    if room.running >= AT_ONCE {
        return Some(format!("小幫手同時最多 {AT_ONCE} 個，等前面的回來再派"));
    }
    if room.used >= room.max {
        return Some(format!(
            "這一格最多派 {} 個小幫手，都派出去了；剩下的自己做",
            room.max
        ));
    }
    None
}
