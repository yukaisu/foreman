//! 點開一件工作的面板。欄位照格式說明「面板的欄位」「面板的摘要」兩張表。

use super::Miss;
use super::extra::{Extra, Image};
use crate::cmd_job::text::plain;
use crate::engine::program::workspace::ci::stored;
use crate::engine::program::workspace::collect::{SCOPE_NOTE, UI_CHANGED};
use crate::paused_work::Asked;
use crate::store::facts::{MergeFacts, ReturnedBy, explain_shown, with_swaps};
use crate::store::risk;
use crate::store::said::TextRow;
use crate::store::snap::{Side, Snap};
use crate::store::{HistoryRow, JobId, Millis, Read, Readable, StoreError};
use crate::web::files::encode;
use foreman_core::decide::{Note, Status, Why, locks_criteria, shown_criteria};
use foreman_core::needs_you::{GateAsk, GateKind, ask_at, gate_ask};
use foreman_core::said::{HANDOFF, TAKE};
use foreman_core::table::{Body, CI_FILES, Value as Fact};
use serde_json::{Value, json};

/// 一件工作的面板（`outputs`、`paused_work` 先空著）、它的產出資料夾、暫停中的話做到一半的程式要怎麼算。
#[allow(clippy::type_complexity)]
pub fn read(
    s: &Snap,
    id: JobId,
    now: Millis,
) -> Result<Result<(Value, Option<String>, Option<Asked>), Miss>, StoreError> {
    let r = match s.job(id)? {
        None => return Ok(Err(Miss::NotFound(format!("沒有工作 {id}")))),
        Some(Read::Unreadable(u)) => return Ok(Err(Miss::Server(u.error.to_string()))),
        Some(Read::Ok(r)) => r,
    };
    let side = s.sides(&[id], now)?.remove(&id).unwrap_or_default();
    // 讀壞的那幾格頁頂已經有提醒（組整包時記的），這裡只空著。
    let extra = Extra::new(id, &side, &mut Vec::new());
    let texts = s.texts(id)?;
    let text = |kind: &str| {
        let t = texts.iter().find(|t| t.kind == kind)?;
        Some(json!({"text": t.body, "sha": t.sha}))
    };
    let (table, walked) = (s.panel_table(&r)?, s.walked(&r)?);
    let review = (table.as_ref().zip(walked.as_ref())).and_then(|(t, w)| w.review_shown(t, &texts));
    // 面板放的那份審查是換過人才審出來的：（滿幾次就換, 換過幾次）。
    let swapped = (table.as_ref().zip(walked.as_ref()).zip(review)).and_then(|((t, w), v)| {
        let step = t.steps.get(v.step)?;
        let swaps = w.turn(&step.id).reviewed();
        let after = step.fresh_after()?;
        (swaps > 0).then_some((after, swaps))
    });
    let merge = s.merge_facts(&r, table.as_ref(), walked.as_ref())?;
    let pictures = |(n, images): &(i64, Vec<Image>)| {
        let images: Vec<Value> = images
            .iter()
            .map(|i| {
                let name = encode(&i.name);
                let url = format!("api/file?job={id}&mockup={n}&name={name}&raw=1");
                json!({"name": i.name, "url": url, "w": i.w, "h": i.h})
            })
            .collect();
        json!({"n": n, "images": images})
    };
    // 後來改成不碰畫面的，先前拍的圖不是現在這一版，不給。
    let on_screen = r.row.job.facts.get(UI_CHANGED) == Some(&Fact::Bool(true));
    let shots = extra.shots.as_ref().filter(|_| on_screen).map(pictures);
    let panel = json!({
        "summary": summary(&r, &side, &extra, review.map(|v| v.text.run), swapped, &texts, s.deleted_tests(id, table.as_ref())?),
        "about": r.row.about,
        "direction": text("direction"),
        "plan": text("plan"),
        "review": review.map(|v| json!({
            "of": if v.of_code { "code" } else { "plan" }, "text": v.text.body, "sha": v.text.sha,
        })),
        "explain": explain_shown(&r.row, review, merge.as_ref(), &texts).map(|t| json!({"text": t})),
        "facts": merge.as_ref().map(facts),
        "mockup": extra.mockup.as_ref().map(pictures),
        "shots": shots,
        "outputs": null,
        // 對話：你說的與 AI 說的，舊的在上；還沒講過話是空陣列（分頁照樣出現）。
        "chat": chat(s, id)?,
        "criteria": criteria(&r, &extra),
        "tests": tests(&side, &extra),
        "risk": risk(s, &r, &side)?,
        "judged": s.judged(now, &r)?,
        "denied": denied(s, id)?,
        "stall": s.stall_panel(&r)?,
        CI_FILES: ci(&r, &texts),
        "paused_work": null,
    });
    Ok(Ok((panel, side.output_dir, Asked::of(s, &r)?)))
}

/// 合併卡「控制程式量到的」那一塊（格式說明「面板的欄位」`facts`）。不收 `Extra`：那裡面是 AI 寫的句子。
fn facts(f: &MergeFacts) -> Value {
    let returned: Vec<Value> = (f.returned.iter())
        .map(|(by, n)| {
            let by = match by {
                ReturnedBy::You => "you",
                ReturnedBy::Retry => "retry",
                ReturnedBy::Program => "program",
                ReturnedBy::Step(name) => name,
            };
            json!({"by": by, "n": n})
        })
        .collect();
    let defaulted: Vec<Value> = (f.defaulted.iter())
        .map(|(q, a)| json!({"q": q, "a": a}))
        .collect();
    let last = |passed| if passed { "passed" } else { "failed" };
    json!({
        "changed_lines": f.changed_lines,
        "review": f.review.map(|r| json!({"times": r.times, "last": r.last.map(last), "stale": r.stale, "latest": r.latest})),
        "returned": returned,
        "defaulted": defaulted,
        "only_you": f.only_you,
    })
}

/// `{who, at, text, read, settled}`：`read` 你說的那句 AI 讀到了才是 true，AI 說的一律 true；`settled` 是你說這句不用了（格式說明「面板的欄位」`chat`）。
fn chat(s: &Snap, id: JobId) -> Result<Value, StoreError> {
    let rows: Vec<Value> = s
        .chat(id)?
        .into_iter()
        .map(|c| {
            let read = c.who != "you" || c.delivered_at.is_some();
            json!({"who": c.who, "at": c.at, "text": c.text, "read": read, "settled": c.waived()})
        })
        .collect();
    Ok(Value::Array(rows))
}

/// 面板列最近幾次擋下；更早的用 `foreman job show` 看。
const DENIED_RECENT: u32 = 5;

/// AI 被擋下的動作 `{total, recent}`，一次都沒有是 null（格式說明「面板的欄位」`denied`）。
/// 給原始值，「誰擋的」「想做什麼」由畫面組句子。字是 AI 與工人寫的：先過 `plain`，不轉義，畫面只當文字放。
fn denied(s: &Snap, id: JobId) -> Result<Value, StoreError> {
    let (total, rows) = s.denials_recent(id, DENIED_RECENT)?;
    if total == 0 {
        return Ok(Value::Null);
    }
    let part = |v: &Option<String>| v.as_deref().map(plain).filter(|v| !v.is_empty());
    let recent: Vec<Value> = rows
        .iter()
        .map(|r| {
            let d = &r.denied;
            json!({
                "at": d.at, "tool": plain(&d.tool), "what": plain(&d.what), "layer": plain(&d.layer),
                "by": part(&d.by), "rule": part(&d.rule), "why": part(&d.why),
            })
        })
        .collect();
    Ok(json!({"total": total, "recent": recent}))
}

/// 停在哪一種關卡、那一關的標題；沒停在關卡、讀不出步驟表、沒標種類是 `None`。
/// 不看去處：移到「暫停」之後卡上還要看得到。
fn stopped_gate(r: &Readable) -> Option<(GateKind, &str)> {
    let Status::WaitingYou {
        step,
        why: Why::Gate,
        ..
    } = r.row.job.status
    else {
        return None;
    };
    let table = r.table.as_ref()?;
    let GateAsk::Kind(kind) = gate_ask(ask_at(table, step)) else {
        return None;
    };
    let title = match table.steps.get(step).map(|s| &s.body) {
        Some(Body::Gate { title, .. }) => title.as_str(),
        _ => "",
    };
    Some((kind, title))
}

/// 停在推上去前看一眼時：程式算的 `.github/` 改動（`engine/program/workspace/ci.rs` 的 `CiNote`）加那一份的指紋 `sha`，
/// 跟〔看過了，推上去〕帶的比對值同一個。不是停在那關、讀不懂存的那份是 null（畫面不讓按）。
/// 原文是 AI 寫的：一行一行過 `plain`（整份過會黏成一行），行首的空白另外留著，看得出縮排。
fn ci(r: &Readable, texts: &[TextRow]) -> Value {
    if !matches!(stopped_gate(r), Some((GateKind::CiFiles, _))) {
        return Value::Null;
    }
    let Some((t, mut note)) = stored(texts) else {
        return Value::Null;
    };
    for f in &mut note.files {
        f.path = plain(&f.path);
    }
    for h in &mut note.hot {
        h.path = plain(&h.path);
        h.text = plain(&h.text);
    }
    let diff: Vec<String> = note.diff.split_terminator('\n').map(plain_line).collect();
    json!({
        "sha": t.sha, "files": note.files, "hot": note.hot, "hot_more": note.hot_more,
        "diff": diff.join("\n"), "cut_lines": note.cut_lines,
    })
}

/// 改動的一行過 `plain`，開頭的 `+`／`-`／空白與縮排留著。
fn plain_line(l: &str) -> String {
    let (mark, rest) = l.split_at(usize::from(l.starts_with(['+', '-', ' '])));
    let lead = rest.len() - rest.trim_start_matches([' ', '\t']).len();
    format!("{mark}{}{}", &rest[..lead], plain(rest))
}

/// 停在超出小修範圍那兩關時：`{gate, why, at, fetch}`（關卡標題、為什麼停、程式在哪、抓回你的 repo 的指令）。
fn scope(r: &Readable) -> Value {
    let Some((GateKind::OverSize | GateKind::Outside, gate)) = stopped_gate(r) else {
        return Value::Null;
    };
    let note = match r.row.job.facts.get(SCOPE_NOTE) {
        Some(Fact::Str(n)) => n.as_str(),
        _ => "",
    };
    let mut lines = note.splitn(3, '\n').filter(|l| !l.is_empty());
    json!({"gate": gate, "why": lines.next(), "at": lines.next(), "fetch": lines.next()})
}

/// `review_run` 是面板放的那份審查是第幾次執行交的，`swapped` 是它換過人沒，`deleted` 是 AI 說刪掉的測試（舊的在前）。
fn summary(
    r: &Readable,
    side: &Side,
    extra: &Extra,
    review_run: Option<i64>,
    swapped: Option<(u32, u32)>,
    texts: &[TextRow],
    mut deleted: Vec<(String, String)>,
) -> Value {
    // 跟全文同一次交的才給：不然審程式的全文旁邊寫的是審計畫那一句。
    let note_run = (side.lines.iter())
        .find(|l| l.name == "review_note")
        .map(|l| l.run);
    let review_note = (extra.said("review_note")).filter(|_| note_run == review_run);
    let review_note = with_swaps(review_note, swapped);
    // 同一個測試說過好幾次的，只留最後一次說的理由。
    let mut seen = std::collections::BTreeSet::new();
    deleted.reverse();
    deleted.retain(|(test, _)| seen.insert(test.clone()));
    deleted.reverse();
    let deleted: Vec<Value> = (deleted.iter())
        .map(|(test, why)| json!({"test": test, "why": why}))
        .collect();
    let cancelled: Vec<Value> = side
        .children
        .iter()
        .filter(|c| c.cancelled)
        .map(|c| {
            let by = if c.by.as_deref() == Some("program") {
                "ai"
            } else {
                "you"
            };
            let reason = c.reason.as_deref().unwrap_or("沒有寫原因");
            json!({"id": c.id, "title": c.title, "at": c.place_since, "by": by, "reason": reason})
        })
        .collect();
    let rest = side.children.iter().filter(|c| !c.cancelled);
    let text = |kind: &str| Some(texts.iter().find(|t| t.kind == kind)?.body.as_str());
    let at_conclusion = matches!(stopped_gate(r), Some((GateKind::Conclusion, _)));
    let (done, total) = (rest.clone().filter(|c| c.done).count(), rest.count());
    json!({
        "want": extra.said("want"),
        "how": extra.how,
        "not_doing": extra.said("not_doing"),
        "review_note": review_note,
        "outcome": extra.said("outcome"),
        "changes": extra.said("changes"),
        "deleted": deleted,
        // 回報還沒有來源；合併後本機沒更新寫在頁頂的提醒（`local_repo/`），不放這裡。
        "take": text(TAKE),
        // 討論的一句結論與題目：只給跟這份看法同一次交的（`store/opinion.rs`）。
        "opinion": crate::store::opinion::latest(texts),
        "conclusion": text(HANDOFF).filter(|_| at_conclusion),
        "report": null,
        "steps": null,
        "cancelled": (!cancelled.is_empty()).then_some(cancelled),
        "others": (!side.children.is_empty()).then(|| json!({"done": done, "total": total})),
        "did": extra.said("did"),
        "scope": scope(r),
    })
}

/// 完成條件：鎖住的照版號，還沒鎖的給草稿、標第 0 版（核准時看得到自己同意了哪幾條，使用者選的）。
/// 停在按核准會換條件的那一關也給草稿，`replaces` 說換掉第幾版、哪幾條是新的、哪幾條拿掉。
/// 逐條結果只認照這一版判的：條件改過之後，舊版判的不算數。停在鎖條件的關卡時程式還沒照這份計畫寫，更早那次判的也不給。
fn criteria(r: &Readable, extra: &Extra) -> Value {
    let Some(shown) = shown_criteria(r.table.as_ref(), &r.row.job) else {
        return Value::Null;
    };
    let (version, items) = (shown.version, shown.items);
    let replaces = shown
        .replaces
        .map(|old| json!({"version": old.version, "added": shown.added(), "gone": shown.gone()}));
    let unbuilt = match &r.row.job.status {
        Status::WaitingYou {
            step,
            why: Why::Gate,
            ..
        } => r.table.as_ref().is_some_and(|t| locks_criteria(t, *step)),
        _ => false,
    };
    let last = extra.judged.as_ref().filter(|_| !unbuilt);
    let judged = last.filter(|j| j.version == version && j.checks.len() == items.len());
    let items: Vec<Value> = items
        .iter()
        .enumerate()
        .map(|(i, text)| {
            let check = judged.and_then(|j| j.checks.get(i));
            json!({
                "text": text,
                "verdict": check.map(|c| c.verdict),
                "evidence": check.map(|c| &c.evidence),
            })
        })
        .collect();
    // 最後一次逐條判是照第幾版（沒判過、停在鎖條件的關卡是 null）：跟 `version` 不同時畫面說「上次是照第 N 版判的」。
    json!({"version": version, "items": items, "judged_version": last.map(|j| j.version), "replaces": replaces})
}

fn tests(side: &Side, extra: &Extra) -> Value {
    match (&side.check, &extra.tests) {
        (Some(c), Some(t)) => json!({
            "total": c.total, "red": t.red, "skipped": t.skipped, "flaky": once_each(&t.flaky),
            "skipped_before": c.skipped_before, "at": c.at,
            "full": c.full, "script_changed": c.script_changed, "outcome": c.outcome,
            "left": left_of(c.left_to.as_deref()),
        }),
        _ => Value::Null,
    }
}

/// 那次檢查留給 GitHub 跑的關名（`checks.left_to` 的 JSON 字串陣列）；空的、讀不懂都當成沒留（畫面照舊句）。
fn left_of(raw: Option<&str>) -> Vec<String> {
    raw.and_then(|r| serde_json::from_str(r).ok())
        .unwrap_or_default()
}

/// 同一個測試在挑一部分與全套兩輪都不穩時名單有兩個同名（那種會停下）；畫面數幾個、列幾行，只留一次，跟 `job show` 一樣。
fn once_each(names: &[String]) -> Vec<&String> {
    let mut seen = std::collections::BTreeSet::new();
    names.iter().filter(|n| seen.insert(n.as_str())).collect()
}

fn risk(s: &Snap, r: &Readable, side: &Side) -> Result<Value, StoreError> {
    let Some(value) = risk::value(&r.row.job) else {
        return Ok(Value::Null);
    };
    let history = match s.history(r.row.id) {
        Ok(h) => h,
        Err(StoreError::BadState { .. }) => return Ok(Value::Null),
        Err(e) => return Err(e),
    };
    let Some(shown) = plan_shown(s, r, &history)? else {
        return Ok(Value::Null);
    };
    // 照步驟表真算會不會停（算不出來是 null），畫面照它寫，不看 `value` 猜。
    let will_stop = (r.table.as_ref()).and_then(|t| risk::will_stop(t, &r.row.job));
    let o = risk::origin(&history, &r.row.job);
    Ok(json!({
        "value": value, "why": side.risk_why, "first": o.first, "plan_shown": shown,
        "will_stop": will_stop, "by_you": o.by_you,
    }))
}

/// 計畫停下來給你看過沒：歷史裡有沒有停在標「核准計畫」的關卡。歷史只記第幾格，格子要照那時候的步驟表認，
/// 所以換過版的從第一份表開始跟著換。哪一份表讀不回來時回 `None`（不知道）。
fn plan_shown(s: &Snap, r: &Readable, history: &[HistoryRow]) -> Result<Option<bool>, StoreError> {
    let first = history.iter().find_map(|h| match &h.note {
        Note::TableSwitched { from, .. } => Some(from),
        _ => None,
    });
    let table = |fp: &str| match s.frozen(fp) {
        Ok(f) => Ok(Some(f.table)),
        Err(StoreError::BadSnapshot(_) | StoreError::NoSuchSnapshot(_)) => Ok(None),
        Err(e) => Err(e),
    };
    let Some(mut now) = table(first.unwrap_or(&r.row.fingerprint))? else {
        return Ok(None);
    };
    for h in history {
        match &h.note {
            Note::TableSwitched { to, .. } => {
                let Some(next) = table(to)? else {
                    return Ok(None);
                };
                now = next;
            }
            Note::Stopped {
                step,
                why: Why::Gate,
                ..
            } if gate_ask(ask_at(&now, *step)) == GateAsk::Kind(GateKind::ApprovePlan) => {
                return Ok(Some(true));
            }
            _ => {}
        }
    }
    Ok(Some(false))
}
