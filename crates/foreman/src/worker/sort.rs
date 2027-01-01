//! 審查的 AI 把使用者說過的話分類（派工單的 `to_sort`，交在 `said_sorted`）：分齊了沒、分得合不合規矩、換回是哪一句。
//!
//! 規矩寫在題目裡（`parts.rs` 的 `push_to_sort`），改一邊要改兩邊。分得對不對程式看不出來，只查得出漏了、指錯、拿更早的話改。
//! 漏了由 `run.rs` 請它補一輪；補過還漏算沒做完、停下等人，不算不過：算不過會退回去把沒錯的程式重做一輪。
//! 「不過」的那次不請它補：分齊、沒有錯才留（`rows`），不然整份丟掉，那幾句下一次審查再列。

use super::message::{FormSaid, Order, SaidSorted, ToSort};
use crate::store::sorted::{GIST_MAX, Old, Reviewed, Sentence, may_change, short, short_quote};
use foreman_core::said::{CASUAL, DEEP, DROPPED, KNOWN, TALKING, plain, sort_name};
use std::collections::{BTreeMap, BTreeSet};

/// 停下時最多列幾句原話。
const SHOWN: usize = 3;

/// 哪裡沒分好。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Gap {
    /// 給 AI 照著改的一句，寫編號。
    pub say: String,
    /// 是哪幾句，給使用者看時換成原話。
    words: Vec<usize>,
    /// 漏了沒分；不是的話是分了、但不合規矩。
    missing: bool,
}

/// 沒分好的每一處；沒有要分的、都分好了是空的。
pub fn gaps(order: &Order, form: &FormSaid) -> Vec<Gap> {
    let all = &order.to_sort;
    let must = || all.iter().filter(|s| !s.optional).map(|s| s.no);
    if all.is_empty() {
        return Vec::new();
    }
    if let Some(why) = &form.said_sorted_bad {
        return vec![Gap {
            say: why.clone(),
            words: must().collect(),
            missing: false,
        }];
    }
    let rows = form.said_sorted.as_deref().unwrap_or_default();
    let mut out = Vec::new();
    let mut seen = BTreeSet::new();
    let mut walk = Walk::default();
    for (k, row) in (1..).zip(rows) {
        seen.extend(row.words.iter().copied());
        let checked = walk.one(order, rows, k, row);
        walk.keys.push(checked.as_ref().ok().copied().flatten());
        if let Err(why) = checked {
            out.push(Gap {
                say: format!("第 {k} 筆{why}"),
                words: row.words.clone(),
                missing: false,
            });
        }
    }
    let missing = must().filter(|n| !seen.contains(n)).map(|n| Gap {
        say: format!("第 {n} 句沒分"),
        words: vec![n],
        missing: true,
    });
    out.extend(missing);
    out
}

/// 哪一條：分好的 S 幾，或這一份裡第幾筆開的新的一條。
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum Key {
    Old(i64),
    New(usize),
}

/// 那一條走到這一筆時的樣子。
struct Now {
    kind: String,
    /// 這一份裡最後改它的那一筆，引到編號最大的那句。
    last: usize,
}

#[derive(Default)]
struct Walk {
    now: BTreeMap<Key, Now>,
    /// 前面每一筆寫的是哪一條；隨口的、當沒交的、不合規矩的沒有。
    keys: Vec<Option<Key>>,
}

impl Walk {
    /// 第 `k` 筆（從 1 算）合不合規矩；合的回它寫的是哪一條。
    fn one(
        &mut self,
        order: &Order,
        rows: &[SaidSorted],
        k: usize,
        row: &SaidSorted,
    ) -> Result<Option<Key>, String> {
        let words = words_of(order, row)?;
        let (Some(first), Some(last)) = (words.first(), words.last()) else {
            return Err("沒寫是第幾句（words）".to_string());
        };
        if dropped(&words, row) {
            return Ok(None);
        }
        let to = sort_name(&row.kind);
        let gist = row.gist.as_deref().map(plain);
        if let Some(n) = gist.as_ref().map(|g| g.chars().count())
            && row.kind != CASUAL
        {
            if n == 0 {
                return Err("的 gist 是空的".to_string());
            }
            if n > GIST_MAX {
                return Err(format!("的 gist 最多 {GIST_MAX} 字，現在 {n} 字"));
            }
        }
        let key = match (row.change, row.change_row) {
            (Some(_), Some(_)) => {
                return Err("的 change 跟 change_row 只能填一個".to_string());
            }
            (None, None) => {
                if row.kind == DROPPED {
                    return Err(format!(
                        "填了{to}，卻沒寫是哪一條不要了（change 或 change_row）"
                    ));
                }
                if row.kind == CASUAL {
                    return Ok(None);
                }
                if words.iter().all(|w| short(&w.text)) && row.kind != TALKING {
                    return Err(format!(
                        "引的句子太短，看不出是{to}：只能填還在談或隨口，或寫 change 拿去改別條"
                    ));
                }
                if gist.is_none() && !fills_gist(&words, row) {
                    return Err(format!("填了{to}，要寫 gist（白話一句）"));
                }
                Key::New(k)
            }
            (Some(n), None) => {
                let old = (order.sorted.iter().find(|s| s.n == n))
                    .ok_or_else(|| format!("的 change 寫 S{n}，題目分好的那幾條裡沒有"))?;
                let key = Key::Old(n);
                let kind = self.now.get(&key).map_or(&old.kind, |now| &now.kind);
                let was = Old {
                    n,
                    kind,
                    said_at: old.said_at,
                };
                if row.kind == CASUAL {
                    return Err(format!("填了{to}，不能拿來改 S{n}"));
                }
                // `may_change` 也擋，那句教的是編輯器的寫法。
                if *kind == row.kind && gist.is_none() {
                    return Err(format!(
                        "的 change 寫 S{n}，它本來就是{to}；要換內容就寫 gist"
                    ));
                }
                may_change(was, &row.kind, gist.is_some(), first.at)?;
                key
            }
            (None, Some(r)) => {
                let target = (r.checked_sub(1)).and_then(|i| rows.get(i));
                let Some(target) = target.filter(|_| r < k) else {
                    return Err(format!("的 change_row 寫第 {r} 筆，要是排在它前面的一筆"));
                };
                let key = self.keys.get(r - 1).copied().flatten();
                let (true, None, Some(key)) = (target.kind == TALKING, target.change_row, key)
                else {
                    return Err(format!(
                        "的 change_row 寫第 {r} 筆，那一筆要是開一條還在談、而且本身沒有不合規矩"
                    ));
                };
                if [CASUAL, KNOWN, DEEP].contains(&row.kind.as_str()) {
                    return Err(format!(
                        "填了{to}：改前面那筆還在談，只能填定了、還在談或不要了"
                    ));
                }
                let kind = self.now.get(&key).map(|now| now.kind.as_str());
                if kind == Some(DROPPED) {
                    return Err(format!("改的第 {r} 筆前面已經改成不要了"));
                }
                if kind == Some(&row.kind) && gist.is_none() {
                    return Err(format!("改的第 {r} 筆本來就是{to}；要換內容就寫 gist"));
                }
                key
            }
        };
        // 一條改兩次時，後一筆的每一句都要比較晚說：不然他先說定、又說再想想的，最後會停在定了。
        if (self.now.get(&key)).is_some_and(|now| first.no <= now.last) {
            return Err("引的句子要全部比它改的那一筆引的晚".to_string());
        }
        let now = Now {
            kind: row.kind.clone(),
            last: last.no,
        };
        self.now.insert(key, now);
        Ok(Some(key))
    }
}

/// 這一筆引的句子，照編號、不重複。
pub(super) fn words_of<'a>(order: &'a Order, row: &SaidSorted) -> Result<Vec<&'a ToSort>, String> {
    let nos: BTreeSet<usize> = row.words.iter().copied().collect();
    let find = |n: usize| {
        (order.to_sort.iter().find(|s| s.no == n))
            .ok_or_else(|| format!("的 words 寫第 {n} 句，題目裡沒有這一句"))
    };
    nos.into_iter().map(find).collect()
}

/// 全是〔可以不分〕的、又沒說要改哪條：當沒交，不請它補也不存（「謝謝」填隨口就是這種）。
/// 填還在談的照收：只會多擋。
pub(super) fn dropped(words: &[&ToSort], row: &SaidSorted) -> bool {
    let alone = row.change.is_none() && row.change_row.is_none();
    alone && row.kind != TALKING && words.iter().all(|w| w.optional)
}

/// 〔可以不分〕的填了還在談、沒寫白話：拿他那句原話當白話，不為它請 AI 補。
fn fills_gist(words: &[&ToSort], row: &SaidSorted) -> bool {
    row.kind == TALKING && words.iter().all(|w| w.optional)
}

/// 換成要存的：編號換回是哪一句，`change_row` 換成指到哪一筆，當沒交的拿掉。沒分好的整份不留。
/// 先照原來的位置記每一筆換到哪，再拿掉當沒交的：順序反了會指錯筆。
pub fn rows(order: &Order, form: &FormSaid) -> Vec<Reviewed> {
    placed(order, form).0
}

/// 同 `rows`，另回 AI 交的每一筆（`said_sorted` 的位置，從 0 算）換成存的第幾筆；當沒交的是 `None`。
/// 最後一格交代去處時引的是 AI 交的第幾筆，存的時候要換成存的那份的位置（`watch.rs` 的 `said_of`）。
pub fn placed(order: &Order, form: &FormSaid) -> (Vec<Reviewed>, Vec<Option<usize>>) {
    let said = form.said_sorted.as_deref().unwrap_or_default();
    if order.to_sort.is_empty() || !gaps(order, form).is_empty() {
        return (Vec::new(), Vec::new());
    }
    let mut out: Vec<Reviewed> = Vec::new();
    let mut place = Vec::new();
    for row in said {
        let words = words_of(order, row).unwrap_or_default();
        if words.is_empty() || dropped(&words, row) {
            place.push(None);
            continue;
        }
        let own: String = (words.iter().take(1))
            .flat_map(|w| w.text.chars().take(GIST_MAX))
            .collect();
        let gist = row.gist.clone().filter(|_| row.kind != CASUAL);
        let alone = row.change.is_none() && row.change_row.is_none();
        let gist = gist.or((alone && fills_gist(&words, row)).then_some(own));
        let from = row.change_row.and_then(|r| *place.get(r.checked_sub(1)?)?);
        let sentence = |w: &&ToSort| Sentence {
            src: w.src.clone(),
            at: w.at,
            text: w.text.clone(),
        };
        place.push(Some(out.len()));
        out.push(Reviewed {
            words: words.iter().map(sentence).collect(),
            kind: row.kind.clone(),
            gist,
            change: row.change,
            from,
        });
    }
    (out, place)
}

/// 補正那一輪沒重交、讀不懂、交了空的：用上一輪那份，這一輪讀不懂的原因一起丟掉。有交就整份換掉，不一句一句合：
/// 一句分成兩筆的只重交一筆時，另一筆會不見。`fixing`：這一輪就是為了分類補的。
/// 全是〔可以不分〕、又是為分類補的，交空的算收回填錯的。
/// 最後一格交代的去處（`settled`）一起在這裡合：這一輪有交就整份換掉；這一輪重交了分類卻沒重交去處，不沿用上一輪的
/// （`rows` 指的是第幾筆，可能已經指到別筆），當成沒交，由 `settle.rs` 算進這一格沒做完。
pub fn keep_last(form: &mut FormSaid, before: &mut FormSaid, order: &Order, fixing: bool) {
    let last_settle = (before.settled.take(), before.settled_bad.take());
    let resorted = form.said_sorted.is_some() || form.said_sorted_bad.is_some();
    if form.settled.is_none() && form.settled_bad.is_none() && !resorted {
        (form.settled, form.settled_bad) = last_settle;
    }
    let last = (before.said_sorted.take(), before.said_sorted_bad.take());
    let empty = form.said_sorted.as_ref().is_some_and(Vec::is_empty);
    let given = form.said_sorted.is_some() && !empty;
    let took_back = empty && fixing && order.to_sort.iter().all(|s| s.optional);
    if given || took_back || last == (None, None) {
        return;
    }
    if form.said_sorted_bad.is_some() && last.0.is_none() {
        return;
    }
    (form.said_sorted, form.said_sorted_bad) = last;
}

/// 還是沒分好、停在這一格時給使用者看的原因。`again` 是請 AI 補過一次。
pub fn still_short(gaps: &[Gap], order: &Order, again: bool) -> String {
    let how = if again {
        "請 AI 補過一次"
    } else {
        "AI 沒報對話編號、沒法請它補"
    };
    let nos: BTreeSet<usize> = gaps.iter().flat_map(|g| g.words.iter().copied()).collect();
    let words: Vec<String> = (order.to_sort.iter().filter(|s| nos.contains(&s.no)))
        .map(|s| format!("「{}」", short_quote(&s.text)))
        .collect();
    let left = if gaps.iter().all(|g| g.missing) {
        "沒分"
    } else {
        "沒分好"
    };
    let which = match words.len() {
        0 => format!("你說過的話還是{left}"),
        n => {
            let more = if n > SHOWN { "等" } else { "" };
            let some = words[..n.min(SHOWN)].concat();
            format!("你說過的話還有 {n} 句{left}：{some}{more}")
        }
    };
    let name = order.code.as_deref().unwrap_or("這件的編號");
    format!(
        "{how}，{which}。按〔重試〕再審一次，或在編輯器打「接手 {name}」自己分，分好再按〔重試〕"
    )
}
