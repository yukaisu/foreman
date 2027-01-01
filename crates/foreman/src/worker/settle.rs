//! 最後一格（交剩下的事那格）的 AI 交代談定的事去了哪裡（派工單的 `settle`，交在 `settled`）：交齊了沒、合不合規矩、換成存檔用的。
//!
//! 規矩寫在題目裡（`parts.rs` 的 `settle_text`），改一邊要改兩邊。寫得對不對程式看不出來，只查得出漏了、引錯、主題撞了。
//! 查法照分類（`sort.rs`）：漏了、錯了由 `run.rs` 併進同一輪補正；補過還錯算沒做完、停在那一格，不算不過。
//!
//! 刻意這樣，改之前先讀：
//! - 分類有錯時只判不靠分類的（寫法、同主題兩行）：分類補好之前，不知道這次分成「定了」的是哪幾筆。
//! - 要交代的＝還沒交代的每一條，扣掉這次改成不是「定了」的，加上這次分成「定了」的每一條（新開的、改既有一條的）；
//!   用 `change_row` 串起來的幾筆存成同一條，算同一條。每條剛好交代一次：同一份引兩次 store 會整份不收。
//! - 引到已經有去處、不在要交代那幾條裡的 S 不收：重寫已交代的是編輯器那條路的事（`job settled`）。
//! - 同主題、換掉、早晚的判斷跟 store 共用 `judge_cover`，不各寫一份。這裡比的是派工當下的快照，
//!   寫入時 store 再查一次為準，不一致就走「存不進去」那條路（`store/settle_wait.rs`）。
//!   拿掉任一道 `tests/worker_sort.rs` 的 `settle_at_end_` 那幾格會紅。

use super::message::{FormSaid, Order, SaidSettled};
use super::sort;
use crate::store::said::GaveSettled;
use crate::store::{Cover, Millis, OrderSettle, SettledGo, SettledLine, judge_cover, topic_key};
use foreman_core::said::{CASUAL, SETTLED, sort_name};
use std::collections::{BTreeMap, BTreeSet};

/// 停下時最多列幾處。
const SHOWN: usize = 3;

/// 哪一條：分好的 S 幾，或這次分類第幾筆開的新的一條（從 1 算）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum Key {
    Old(i64),
    New(usize),
}

impl Key {
    fn name(self) -> String {
        match self {
            Key::Old(n) => format!("S{n}"),
            Key::New(k) => format!("said_sorted 第 {k} 筆"),
        }
    }
}

/// 這次分類走完：每一筆寫的是哪一條、每一條最後是哪一種、最晚說的時間。
#[derive(Default)]
struct Sorted {
    row: Vec<Option<Key>>,
    kind: BTreeMap<Key, String>,
    at: BTreeMap<Key, Millis>,
}

impl Sorted {
    /// 分類已經查過沒錯（`sort::gaps` 是空的）才叫：這裡不再查規矩。
    fn of(order: &Order, form: &FormSaid) -> Sorted {
        let mut out = Sorted::default();
        for (k, row) in (1..).zip(form.said_sorted.as_deref().unwrap_or_default()) {
            let words = sort::words_of(order, row).unwrap_or_default();
            let key = if words.is_empty() || sort::dropped(&words, row) {
                None
            } else {
                match (row.change, row.change_row) {
                    (Some(n), _) => Some(Key::Old(n)),
                    (None, Some(r)) => r
                        .checked_sub(1)
                        .and_then(|i| out.row.get(i))
                        .copied()
                        .flatten(),
                    (None, None) if row.kind == CASUAL => None,
                    (None, None) => Some(Key::New(k)),
                }
            };
            out.row.push(key);
            if let Some(key) = key {
                out.kind.insert(key, row.kind.clone());
                let last = words.iter().map(|w| w.at).max().unwrap_or_default();
                out.at.insert(key, last);
            }
        }
        out
    }
}

/// 交代得不對的每一處，寫給 AI 照著改；不用交代、都交代好了是空的。
/// 分類有錯時只回不靠分類也查得出的那幾處（`shape`）：補正只有一輪，能先講的一起講。
pub fn gaps(order: &Order, form: &FormSaid) -> Vec<String> {
    let Some(settle) = order.brief.as_ref().and_then(|b| b.settle.as_ref()) else {
        return Vec::new();
    };
    if let Some(why) = &form.settled_bad {
        return vec![why.clone()];
    }
    let (mut out, misshapen) = shape(form.settled.as_deref().unwrap_or_default());
    if !sort::gaps(order, form).is_empty() {
        return by_line(out);
    }
    let sorted = Sorted::of(order, form);
    let need = need(settle, &sorted);
    let Some(lines) = &form.settled else {
        if need.is_empty() {
            return Vec::new();
        }
        let all: Vec<String> = need.keys().map(|k| k.name()).collect();
        return vec![format!("沒交 settled：{} 要交代", all.join("、"))];
    };
    let mut seen: BTreeMap<Key, usize> = BTreeMap::new();
    for (k, l) in (1..).zip(lines) {
        let mut bad = |why: String| out.push((k, format!("settled 第 {k} 行{why}")));
        if l.said.is_empty() && l.rows.is_empty() {
            continue;
        }
        let cited = match cited(l, &sorted, &need) {
            Ok(cited) => cited,
            Err(why) => {
                bad(why);
                continue;
            }
        };
        for key in &cited {
            // 同一行重複引同一條不算：存的時候會去重（`store/settle_wait.rs` 的 `wait`），說「在第 1 行交代過了」指回自己看不懂。
            if let Some(before) = seen.insert(*key, k).filter(|before| *before != k) {
                bad(format!(
                    "：{} 在第 {before} 行交代過了，一條只交代一次",
                    key.name()
                ));
            }
        }
        if misshapen.contains(&k) {
            continue;
        }
        let Ok(SettledGo::Main { topic, replace, .. }) = l.to() else {
            continue;
        };
        let key = topic_key(&topic);
        let said = cited
            .iter()
            .filter_map(|c| need.get(c))
            .copied()
            .max()
            .unwrap_or_default();
        let now = settle.topics.iter().find(|t| t.key == key);
        match judge_cover(replace, said, now.map(|t| t.at), settle.had(&key)) {
            Some(Cover::NeedsReplace) => bad(format!(
                "：主線已經有「{topic}」（{}）；要換掉就寫 replace: true，不是同一件事就換個主題",
                now.map_or("", |t| t.shown.as_str())
            )),
            Some(Cover::Older) => bad(format!(
                "：「{topic}」現在那份（{}）比這幾條晚說，不能拿比較早說的換掉",
                now.map_or("", |t| t.shown.as_str())
            )),
            Some(Cover::NoSuchTopic) => bad(format!(
                "：沒有「{topic}」這個主題，不用寫 replace；多半是主題打錯"
            )),
            None => {}
        }
    }
    let missing: Vec<String> = need
        .keys()
        .filter(|k| !seen.contains_key(k))
        .map(|k| k.name())
        .collect();
    let mut out = by_line(out);
    if !missing.is_empty() {
        out.push(format!("{} 沒交代", missing.join("、")));
    }
    out
}

/// 照行號排（同一行照查到的先後）：停下時只列前幾處（`SHOWN`），排法不跟著哪一道先查而變。
fn by_line(mut all: Vec<(usize, String)>) -> Vec<String> {
    all.sort_by_key(|(k, _)| *k);
    all.into_iter().map(|(_, why)| why).collect()
}

/// 不靠分類查得出的錯：沒寫引哪幾條、去處的寫法（`SettledLine::trouble`）、兩行同一個主題。
/// 回要講的每一處（帶行號）與寫法錯了的行號（從 1 算；那幾行不再比主線的主題）。
fn shape(lines: &[SaidSettled]) -> (Vec<(usize, String)>, BTreeSet<usize>) {
    let mut out = Vec::new();
    let mut misshapen = BTreeSet::new();
    let mut topics: BTreeMap<String, usize> = BTreeMap::new();
    for (k, l) in (1..).zip(lines) {
        let mut bad = |why: String| {
            out.push((k, format!("settled 第 {k} 行{why}")));
            misshapen.insert(k);
        };
        if l.said.is_empty() && l.rows.is_empty() {
            bad("：要寫交代的是哪幾條（said 寫 S 編號，這次新分的寫 rows）".to_string());
        }
        let Ok(to) = l.to() else { continue };
        // 先借一個編號問寫法：S 編號這時還沒全部換好，是不是空的上面已經查過。
        if let Some(why) = (SettledLine {
            line: k,
            said: vec![0],
            to: to.clone(),
        })
        .trouble()
        {
            bad(why);
            continue;
        }
        let SettledGo::Main { topic, .. } = &to else {
            continue;
        };
        if let Some(other) = topics.insert(topic_key(topic), k) {
            bad(format!("：跟第 {other} 行是同一個主題，寫成同一行"));
        }
    }
    (out, misshapen)
}

/// 要交代的每一條與它最晚說的時間（檔頭）。
fn need(settle: &OrderSettle, sorted: &Sorted) -> BTreeMap<Key, Millis> {
    let mut need = BTreeMap::new();
    for l in &settle.left {
        let key = Key::Old(l.n);
        if sorted.kind.get(&key).is_none_or(|k| k == SETTLED) {
            need.insert(key, sorted.at.get(&key).copied().unwrap_or(l.at));
        }
    }
    for (key, kind) in &sorted.kind {
        if kind == SETTLED {
            need.insert(*key, sorted.at.get(key).copied().unwrap_or_default());
        }
    }
    need
}

/// 一行引的每一條；引錯的回原因。
fn cited(
    l: &SaidSettled,
    sorted: &Sorted,
    need: &BTreeMap<Key, Millis>,
) -> Result<Vec<Key>, String> {
    let mut out = Vec::new();
    for &n in &l.said {
        let key = Key::Old(n);
        if let Some(kind) = sorted.kind.get(&key).filter(|k| *k != SETTLED) {
            return Err(format!(
                "：S{n} 這次改成{}，不用交代，從這一行拿掉",
                sort_name(kind)
            ));
        }
        if !need.contains_key(&key) {
            return Err(format!(
                "：S{n} 不在要交代的那幾條裡（已經交代過的要改去處，請使用者在編輯器說）"
            ));
        }
        out.push(key);
    }
    for &r in &l.rows {
        let Some(key) = r.checked_sub(1).and_then(|i| sorted.row.get(i)) else {
            return Err(format!("：rows 寫第 {r} 筆，said_sorted 沒有這一筆"));
        };
        let Some(key) = *key else {
            return Err(format!(
                "：said_sorted 第 {r} 筆沒有存成一條（隨口、可以不分的），不用交代，從這一行拿掉"
            ));
        };
        let kind = sorted.kind.get(&key).map_or("", String::as_str);
        if kind != SETTLED {
            return Err(format!(
                "：said_sorted 第 {r} 筆最後是{}，只有定了的要交代",
                sort_name(kind)
            ));
        }
        out.push(key);
    }
    Ok(out)
}

/// 換成存檔用的：`rows` 換成存的那份的位置（`place`，`sort::placed` 回的），`said` 帶上派工單記的最後一列。
/// 交代得不對（`gaps` 不空）、這一格沒有要交代的回空的。
pub fn gave(order: &Order, form: &FormSaid, place: &[Option<usize>]) -> Vec<GaveSettled> {
    let Some(settle) = order.brief.as_ref().and_then(|b| b.settle.as_ref()) else {
        return Vec::new();
    };
    if !gaps(order, form).is_empty() {
        return Vec::new();
    }
    let seq = |n: i64| settle.left.iter().find(|l| l.n == n).map_or(0, |l| l.seq);
    let mut out = Vec::new();
    for l in form.settled.as_deref().unwrap_or_default() {
        let Ok(to) = l.to() else { continue };
        out.push(GaveSettled {
            said: l.said.iter().map(|&n| (n, seq(n))).collect(),
            rows: (l.rows.iter())
                .filter_map(|r| *place.get(r.checked_sub(1)?)?)
                .collect(),
            to,
        });
    }
    out
}

/// 還是交代得不對、停在這一格時給使用者看的原因。`again` 是請 AI 補過一次。
pub fn still_wrong(gaps: &[String], order: &Order, again: bool) -> String {
    let how = if again {
        "請 AI 補過一次"
    } else {
        "AI 沒報對話編號、沒法請它補"
    };
    let more = if gaps.len() > SHOWN { "等" } else { "" };
    let some = gaps[..gaps.len().min(SHOWN)].join("；");
    let name = order.code.as_deref().unwrap_or("這件的編號");
    format!(
        "{how}，談定的事交代得還是不對（{} 處）：{some}{more}。按〔重試〕再做一次，或在編輯器打「接手 {name}」自己交代，交代好再按〔重試〕",
        gaps.len()
    )
}

/// 補正那一輪的題目裡，去處哪裡要改；都對是空的。
pub fn prompt(gaps: &[String]) -> String {
    if gaps.is_empty() {
        return String::new();
    }
    let all: String = gaps.iter().map(|g| format!("- {g}\n")).collect();
    format!(
        "你交的 settled（談定的事去了哪裡）有 {} 處要改：\n{all}\
         照題目「談定的事要交代去處」那段改好，settled 整份重交。重交 said_sorted 時 settled 也要整份重交：rows 指的是第幾筆，沒重交的不沿用。\n",
        gaps.len()
    )
}
