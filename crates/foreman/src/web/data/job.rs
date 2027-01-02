//! 一件工作 → 整包 `jobs` 裡的一筆。欄位照格式說明「一件工作」那張表。

use super::extra::Extra;
use super::sort;
use crate::engine::program::github::{MERGE, MERGED, needs_merge_press};
use crate::engine::program::message::RetryNote;
use crate::store::facts;
use crate::store::read::ai_of;
use crate::store::snap::{Head, Side};
use crate::store::sorted::short_quote;
use crate::store::{
    AiNow, JobId, Millis, OtherCommit, Read, Readable, ThroughStop, Unreadable, WrapUp, You,
    grant_head_current, skip_kind,
};
use crate::web::press::held;
use crate::web::press::table::{self, Seen};
use crate::worker::gate::{self, Blocked};
use foreman_core::criteria::Verdict;
use foreman_core::decide::{MergeDoubt, Status, Why, can_skip, merge_doubt};
use foreman_core::needs_you::{Waiting, YouKind, YouNeed, touches_ui};
use foreman_core::place::Place;
use foreman_core::table::{Body, CONCLUSION, FactType, Step, Table};
use serde_json::{Value, json};
use std::collections::BTreeMap;

/// 讀不讀得出來都有的那幾欄（直接存在 `jobs` 表上）。
struct Stored<'a> {
    id: JobId,
    code: &'a Option<String>,
    version: i64,
    title: &'a str,
    project: &'a str,
    stream: &'a Option<String>,
    moved_from: &'a Option<String>,
    parent: Option<JobId>,
    created_at: Millis,
    place: &'a str,
    place_since: Millis,
    dropped_reason: &'a Option<String>,
    merged_into: Option<JobId>,
}

impl<'a> Stored<'a> {
    fn new(read: &'a Read) -> Stored<'a> {
        match read {
            Read::Ok(r) => {
                let r = &r.row;
                Stored {
                    id: r.id,
                    code: &r.code,
                    version: r.version,
                    title: &r.title,
                    project: &r.project,
                    stream: &r.stream,
                    moved_from: &r.moved_from,
                    parent: r.parent.map(|(id, _)| id),
                    created_at: r.created_at,
                    place: r.place.as_str(),
                    place_since: r.place_since,
                    dropped_reason: &r.dropped_reason,
                    merged_into: r.merged_into,
                }
            }
            Read::Unreadable(u) => Stored {
                id: u.id,
                code: &u.code,
                version: u.version,
                title: &u.title,
                project: &u.project,
                stream: &u.stream,
                moved_from: &u.moved_from,
                parent: u.parent_job,
                created_at: u.created_at,
                place: &u.place,
                place_since: u.place_since,
                dropped_reason: &u.dropped_reason,
                merged_into: u.merged_into,
            },
        }
    }
}

/// 要從工作狀態算的那幾欄；讀不出來的那件照格式說明給固定的值。
struct Live {
    changed_at: Millis,
    state: Option<&'static str>,
    you: Value,
    waits_for: Value,
    ai: Value,
    snooze: Value,
    progress: Value,
    touches_ui: Option<bool>,
    waiting_start: bool,
    buttons: Value,
}

pub fn one(
    read: &Read,
    side: &Side,
    extra: &Extra,
    heads: &BTreeMap<JobId, Head>,
    now: Millis,
    blocked: Option<&Blocked>,
    stop: Option<&ThroughStop>,
) -> Value {
    let s = Stored::new(read);
    let live = match read {
        Read::Ok(r) => readable(read, r, side, extra, heads, now, blocked),
        Read::Unreadable(u) => unreadable(read, u, side, now),
    };
    let grant = |what: &str| side.grants.iter().find(|g| g.what == what);
    // merge 那格：勾的那一版已經不是 PR 現在那一版就給沒勾（AI 推了新的一版，再勾一次才算同意新那版）。
    // 例外是解衝突換的新版：先前勾的還算數、解完會照它自己合，所以還是勾著；停在合併等你按時才變回沒勾。
    let merge = grant("merge").map(|g| {
        let (head, pr) = (g.head.as_deref(), side.pr.as_ref());
        g.given
            && (grant_head_current(head, pr.map(|p| p.head.as_str()))
                || (grant_head_current(head, pr.and_then(|p| p.agreed.as_deref()))
                    && !seen(read, side, now).stopped_at_merge()))
    });
    let merged_in: Vec<Value> = side
        .merged_in
        .iter()
        .map(|m| {
            let title = m.first_title.as_ref().unwrap_or(&m.title);
            let original = match &m.about {
                Some(about) => format!("{title}：{about}"),
                None => title.clone(),
            };
            json!({"id": m.id, "title": m.title, "at": m.at, "original": original})
        })
        .collect();
    // 統籌工作（管著底下好幾件、隨時能加）。結束後讀出來不帶表，照一般工作給；畫面只在沒結束時用它。
    let leads = matches!(read, Read::Ok(r) if r.table.as_ref().is_some_and(Table::leads));
    let children = (leads || !side.children.is_empty()).then(|| {
        let count = |f: fn(&crate::store::snap::ChildRow) -> bool| {
            side.children.iter().filter(|c| f(c)).count()
        };
        json!({
            "done": count(|c| c.done),
            "cancelled": count(|c| c.cancelled),
            "total": side.children.len(),
        })
    });
    let merged_into = s.merged_into.and_then(|id| {
        let head = heads.get(&id)?;
        Some(json!({"id": id, "code": head.code, "title": head.title, "at": s.place_since}))
    });
    let mut one = json!({
        "id": s.id,
        "code": s.code,
        "version": s.version,
        "changed_at": live.changed_at,
        "title": s.title,
        "project": s.project,
        "stream": s.stream,
        "moved_from": s.moved_from,
        "kind": if leads { "umbrella" } else { "work" },
        "parent": s.parent.and_then(|id| named(id, heads)),
        "children": children,
        "created_at": s.created_at,
        "place": s.place,
        "place_since": s.place_since,
        "state": live.state,
        "you": live.you,
        "waits_for": live.waits_for,
        "ai": live.ai,
        "snooze": live.snooze,
        "progress": live.progress,
        "card": crate::card_view::of(read, side, extra.card.as_ref(), live.state, heads),
        "pr": side.pr.as_ref().map(|p| {
            // 讀不懂（只有手改的資料）給空的：合併那格讀同一欄會停下，不會因此漏查就合。
            let others: Vec<OtherCommit> = serde_json::from_str(&p.others).unwrap_or_default();
            // `files`、`cut` 只給題目用，不送。
            let others: Vec<_> = (others.iter())
                .map(|c| json!({"sha": c.sha, "title": c.title, "seen": c.seen}))
                .collect();
            json!({"number": p.number, "state": p.state, "url": p.url, "others": others, "local_only": p.local_only})
        }),
        // 後兩格只有統籌工作有值；〔子線審過就自己合〕還沒做。
        "grants": {
            "plan": grant("plan").map(|g| g.given),
            "merge": merge,
            "children_plan": leads.then(|| grant("children_plan").is_some_and(|g| g.given)),
            "children_merge": null,
        },
        // 〔做到好〕：開著從幾點起、停在合併是為什麼；沒開、合掉了是 null。
        "through": through(&seen(read, side, now), stop),
        // 計畫標了要你本人看：誰標的、為什麼、拿掉會怎樣（`store/look.rs`）；沒標是 null。
        "look": side.look,
        // 上面的統籌工作勾著〔子線計畫審過就直接做〕，而且管得到這件（`grant.rs` 的 `lead_plan`）。
        "lead_plan": side.lead_plan,
        "label_pass": side.label_pass, // 按〔方向對〕會照標籤一起勾上〔計畫審過就直接做〕的標籤（`look.rs`，現在關著）；其他是 null
        // 你說過、還沒有 AI 照做的話，與 AI 讀過、沒有人分過的（`read` 真）：只有按了就會合進去的卡才有，跟按鈕的 `check.said` 同一份（`Seen::words`）。
        "words": seen(read, side, now).words().iter()
            .map(|w| json!({"at": w.line.at, "text": w.line.text, "read": w.read})).collect::<Vec<_>>(),
        // 你說過、還沒談定的事，有這些按〔合併〕不收：什麼時候給跟 `words` 一樣。
        "talking": seen(read, side, now).talking().iter()
            .map(|e| json!({"n": e.n, "gist": e.gist, "quote": short_quote(&e.quote), "at": e.said_at})).collect::<Vec<_>>(),
        // 按了先等 10 秒的選擇（`web/press/held.rs`）；畫面照它畫倒數與〔復原〕。
        "held": held::listed(&side.held),
        "intended": extra.said("intended"),
        "delivered": extra.said("delivered"),
        "dropped_reason": s.dropped_reason,
        "seen_at": side.seen_at,
        "touches_ui": live.touches_ui,
        "approved_waiting_start": live.waiting_start,
        "merged_into": merged_into, // 先在外面算：這個 `json!` 到了巨集展開上限
        "merged_in": merged_in,
        "goal": null,
        "review_pick": null,
        "buttons": live.buttons,
    });
    // 〔工具自己合〕管到、還沒合（同 `through` 的格式）；其他是 null。另外放：上面那個 `json!` 到了巨集展開上限。
    one["own"] = own(&seen(read, side, now), stop);
    one
}

/// 〔做到好〕那一欄（格式說明「`through`」）。結束了、PR 已經合掉的是 null：剩下的只是收尾。
/// `stop` 是停在合併時查到的原因（`Snap::through_stop`）；沒查出來的寫 `other`，不留空讓人以為還在走。
fn through(s: &Seen, stop: Option<&ThroughStop>) -> Value {
    let merged = s.side.pr.as_ref().is_some_and(|p| p.state == MERGED);
    let Some(on) = s.through().filter(|_| !s.finished() && !merged) else {
        return Value::Null;
    };
    json!({"at": on.at, "stopped": stop_why(s, stop)})
}

/// 〔工具自己合〕那一欄（格式說明「`own`」）：管得到（`Side::own`）、沒開做到好、還沒結束、PR 還沒合掉的是 `{stopped}`，其他是 null。
fn own(s: &Seen, stop: Option<&ThroughStop>) -> Value {
    let merged = s.side.pr.as_ref().is_some_and(|p| p.state == MERGED);
    let on = s.side.own && s.through().is_none() && !s.finished() && !merged;
    if on {
        json!({"stopped": stop_why(s, stop)})
    } else {
        Value::Null
    }
}

/// 停在合併時的原因 `{why, raw}`（沒查出來的寫 `other`）；沒停在合併是 null。
fn stop_why(s: &Seen, stop: Option<&ThroughStop>) -> Value {
    let (why, raw) = stop.map_or(("other", None), ThroughStop::code);
    let raw = raw.filter(|r| !r.is_empty());
    (s.stopped_at_merge())
        .then(|| json!({"why": why, "raw": raw}))
        .into()
}

pub fn named(id: JobId, heads: &BTreeMap<JobId, Head>) -> Option<Value> {
    let head = heads.get(&id)?;
    Some(json!({"id": id, "code": head.code, "title": head.title}))
}

fn snooze(side: &Side, changed_at: Millis, now: Millis) -> Value {
    match &side.snooze {
        Some(z) if sort::snoozing(z, changed_at, now) => {
            json!({"until": z.until, "on_news": z.on_news})
        }
        _ => Value::Null,
    }
}

/// 按鈕判斷時看的這件：畫面落在哪一組、看得到的等你，跟組這一筆同一份算法（按鈕送出那邊也用它）。
pub fn seen<'a>(read: &'a Read, side: &'a Side, now: Millis) -> Seen<'a> {
    match read {
        Read::Ok(r) => {
            let v = view(r, side, now);
            Seen {
                read,
                side,
                state: v.state,
                you: v.you,
                now,
            }
        }
        Read::Unreadable(_) => Seen {
            read,
            side,
            state: Some("failed"),
            you: None,
            now,
        },
    }
}

/// 讀得出來的一件從狀態算的那幾樣。
struct View<'a> {
    ai: AiNow,
    changed_at: Millis,
    snooze: Value,
    state: Option<&'static str>,
    you: Option<&'a You>,
}

fn view<'a>(r: &'a Readable, side: &Side, now: Millis) -> View<'a> {
    let ai = ai_of(r, side.open_run.as_ref(), now);
    // 藏過、現在列出來了的那一刻也算變過（查完判等你、沒查出來記在查原因那列的 `acted_at`，過了最晚算最晚那刻；都不寫工作那列）。
    let listed_at = r.you.as_ref().and_then(|y| y.listed_at(now));
    let changed_at = (r.row.updated_at)
        .max(ai.since.unwrap_or(0))
        .max(listed_at.unwrap_or(0));
    let snooze = snooze(side, changed_at, now);
    let state = sort::state(
        r,
        ai.running,
        !snooze.is_null(),
        side.parked().is_some(),
        now,
    );
    // 另一個 AI 在查的期間照樣留著：點開照樣有失敗卡與按鈕。
    let you = r
        .you
        .as_ref()
        .filter(|_| matches!(state, Some("needs_you" | "snoozed" | "failed" | "checking")));
    View {
        ai,
        changed_at,
        snooze,
        state,
        you,
    }
}

/// 背景程式正在重試的那一格寫給畫面的樣子（`ai.retry`，格式說明「ai」那節）；沒在重試是 null。
/// `after_you`：合併那格是誰同意才跑的（`Side::merge_by`）；其他動作是 null。
fn retry_of(note: Option<&RetryNote>, side: &Side) -> Value {
    let Some(n) = note else {
        return Value::Null;
    };
    let after_you = (n.action == MERGE).then(|| side.merge_by()).flatten();
    json!({
        // 格式說明的代號只用底線：後端存的 `push-branch` 給畫面時寫 `push_branch`。
        "action": n.action.replace('-', "_"),
        "after_you": after_you,
        "attempt": n.attempt,
        "since": n.since,
        "next_at": n.next_at,
        "give_up_at": n.give_up_at,
        "raw": n.raw,
    })
}

/// 現在停在哪種步驟（格式說明「ai」那節的 `step`）：面板靠它分 AI 在做、控制程式自己在做、等底下的工作、
/// 照理說馬上要開始、停在收尾等你談完。狀態與格子都逐種寫、不寫 `_`：多一種時這裡編不過，逼著想清楚面板要怎麼寫。
/// `since` 只有 `start` 有：要等的都到了的那刻（`Side::start_due`）；面板從它與 `changed_at` 較晚的那個算停了多久。
fn step_of(r: &Readable, side: &Side) -> Value {
    let step = match r.row.job.status {
        Status::Running { step, .. }
        | Status::Ready { step }
        | Status::WaitingChildren { step, .. } => step,
        // 按過開始、要等的都到了、還沒開始（沒按開始、還在等的 `start_due` 是空的）。
        Status::Pending => {
            return side.start_due.map_or(
                Value::Null,
                |at| json!({"kind": "start", "action": null, "since": Some(at).filter(|a| *a > 0)}),
            );
        }
        // 停在收尾：剩下的事集中在〔收尾〕那區談，沒有 `you`；清單收完、還有話沒談定時細節在 `waits_for.settled`，
        // 這裡標出它在等你談完，不然會當成沒人在動。剩事都處理完（`Open(0)`）的照理在收掉最後一件的
        // 同一筆寫入就結束收尾，還留著就是漏接，不算在等你：給 null，照停多久標異常。
        Status::WaitingYou {
            why: Why::WrapUp, ..
        } => {
            return if matches!(r.wrap_up, Some(WrapUp::Open(0)) | None) {
                Value::Null
            } else {
                json!({"kind": "wrap_up", "action": null, "since": null})
            };
        }
        Status::WaitingYou { .. } | Status::Halted { .. } | Status::Done | Status::Cancelled => {
            return Value::Null;
        }
    };
    match r
        .table
        .as_ref()
        .and_then(|t| t.steps.get(step))
        .map(|s| &s.body)
    {
        Some(Body::Ai { .. }) => json!({"kind": "ai", "action": null, "since": null}),
        // 格式說明的代號只用底線，跟 `retry.action` 一樣。
        Some(Body::Program { action, .. }) => {
            json!({"kind": "program", "action": action.replace('-', "_"), "since": null})
        }
        Some(Body::Children { .. }) => json!({"kind": "children", "action": null, "since": null}),
        Some(Body::Gate { .. }) | None => Value::Null,
    }
}

fn unreadable(read: &Read, u: &Unreadable, side: &Side, now: Millis) -> Live {
    Live {
        changed_at: u.updated_at,
        state: Some("failed"),
        you: json!({
            "kind": "unreadable", "blocks_ai": null, "since": u.waiting_since, "asks": null,
            "other": null, "more": [], "detail": {"raw": u.error.to_string()},
        }),
        waits_for: Value::Null,
        ai: json!({
            "running": null, "last_output_at": null, "run_started_at": null, "doing": null,
            "blocked": null, "chat_mode": null, "retry": null, "step": null,
        }),
        snooze: snooze(side, u.updated_at, now),
        progress: Value::Null,
        touches_ui: None,
        waiting_start: false,
        // 能不能按照按鈕處理表算，跟按下去走同一個判斷。
        buttons: table::buttons(&seen(read, side, now)),
    }
}

fn readable(
    read: &Read,
    r: &Readable,
    side: &Side,
    extra: &Extra,
    heads: &BTreeMap<JobId, Head>,
    now: Millis,
    blocked: Option<&Blocked>,
) -> Live {
    let View {
        ai,
        changed_at,
        snooze,
        state,
        you,
    } = view(r, side, now);
    let blocked = blocked
        .filter(|_| gate::holds(&r.row.job.status, ai.running, side.open_run.as_ref()))
        .map_or(
            Value::Null,
            |b| json!({"why": b.why.code(), "until": b.until, "raw": b.raw}),
        );
    // 能不能按照按鈕處理表算，跟按下去走同一個判斷；〔對話〕送出會怎樣（`chat_mode`）也是。
    let seen = Seen {
        read,
        side,
        state,
        you,
        now,
    };
    let mut buttons = table::buttons(&seen);
    let chat_mode = seen.chat_mode().map(table::ChatMode::code);
    // 〔看摘要〕〔⋯〕只在畫面上動，格式說明規定照樣列、can 一律 true；讀不出來的打不開面板，兩顆都不給。
    buttons["B10"] = json!({"can": true});
    buttons["B36"] = json!({"can": true});
    Live {
        changed_at,
        state,
        you: you.map_or(Value::Null, |y| {
            json!({
                "kind": y.need.kind().code(),
                "blocks_ai": y.need.blocks_ai(),
                "since": y.since,
                "asks": asks(&y.need, r, side, extra),
                "other": y.need.other(),
                "more": [],
                "detail": detail(&y.need, &seen, r, extra),
            })
        }),
        waits_for: waits_for(r, side, heads, now),
        ai: json!({
            // 排隊中的程式格子算在跑，被擋就不寫在跑。
            "running": ai.running.filter(|on| blocked.is_null() || !on),
            "last_output_at": side.last_output_at,
            "run_started_at": side.open_run.as_ref().map(|o| o.started_at),
            "doing": side.doing,
            "blocked": blocked,
            "chat_mode": chat_mode,
            "retry": retry_of(extra.retry.as_ref(), side),
            "step": step_of(r, side),
        }),
        snooze,
        progress: r.progress.as_ref().map_or(
            Value::Null,
            |p| json!({"track": p.track.code(), "at": p.at}),
        ),
        touches_ui: touches_ui(&r.row.job),
        waiting_start: r.waiting_start && r.row.place == Place::ThisWeek,
        buttons,
    }
}

/// 它在問什麼。資料檔留著每句最後一次交的，停在這裡時它可能是上一關問的、已經過了：
/// 失敗了、在問你題目只認那次執行交的；其他的要你上次回應之後交的，而且寫它的那次執行開始之後
/// 沒有關卡被條件跳過（問句問的是它後面第一個關卡；那關跳過了，就沒問你就往下走了）。
/// 跳過和交件寫在同一次寫入、時間一樣，所以比歷史第幾筆。都不是就給空的，畫面寫「沒寫原因」。
fn asks<'a>(need: &YouNeed, r: &Readable, side: &Side, extra: &'a Extra) -> Option<&'a str> {
    // 超出小修範圍、推上去前看一眼是程式算出來停的，AI 最後那句問的是別的事；為什麼停在面板的 `scope`、`ci_files`。
    if matches!(need.kind(), YouKind::Scope | YouKind::CiFiles) {
        return None;
    }
    let row = side.lines.iter().find(|l| l.name == "asks")?;
    let current = match need.waiting {
        // 問題目的那次執行交出題目就收尾成 asked、之後沒有新的執行，跟失敗一樣是最後一次。
        Waiting::Failed { .. } | Waiting::Choose { .. } => Some(row.run) == side.last_run,
        _ => {
            let gate = |step: usize| {
                let body = r
                    .table
                    .as_ref()
                    .and_then(|t| t.steps.get(step))
                    .map(|s| &s.body);
                matches!(body, Some(Body::Gate { .. }))
            };
            // 接手審的 AI 說不過時寫的「卡在哪」：之後審過了、停在別的關卡，就不是現在的事。查不到那次執行的照舊給。
            if row.result.as_deref() == Some("failed") {
                return None;
            }
            // 找不到那次執行開始那筆（只有手改的資料），當成最前面，之後跳過的關卡都算。
            let from = side.entered.get(&row.run).copied().unwrap_or(0);
            side.answered_at.is_none_or(|at| row.at >= at)
                && !side
                    .skipped
                    .iter()
                    .any(|(step, seq)| *seq > from && gate(*step))
        }
    };
    extra.said("asks").filter(|_| current)
}

fn detail(need: &YouNeed, seen: &Seen, r: &Readable, extra: &Extra) -> Value {
    let side = seen.side;
    match &need.waiting {
        Waiting::Choose { questions } => {
            let list: Vec<Value> = side
                .questions
                .iter()
                .filter(|q| questions.contains(&q.id))
                .map(|q| {
                    let choices = extra.choices.get(&q.id).map_or(&[][..], Vec::as_slice);
                    let options: Vec<Value> = choices
                        .iter()
                        .map(|c| {
                            json!({
                                "key": c.key, "text": c.text, "outcome": c.outcome,
                                "recommended": c.recommended, "goes": c.goes,
                            })
                        })
                        .collect();
                    // 選項讀壞時期限也不給：`due.default` 指不到任何選項。
                    let due = q.due_at.filter(|_| !choices.is_empty()).map(
                        |at| json!({"at": at, "default": q.default_answer, "undoable": q.undoable}),
                    );
                    json!({
                        "id": q.id, "text": q.question, "context": q.context, "options": options,
                        "due": due,
                    })
                })
                .collect();
            json!({ "questions": list })
        }
        Waiting::MissingFact { fact, ty } => {
            json!({"fact": fact, "type": ty.map(FactType::as_str), "why": null})
        }
        Waiting::ChildCancelled { count } => json!({ "count": count }),
        Waiting::Failed { how, raw } => {
            let draft = side.pr.as_ref().filter(|p| p.state == "draft");
            let s = stopped(r, side, extra).unwrap_or_default();
            json!({
                "how": how.code(), "raw": facts::with_ways(raw, r, s.why == Some(USED_UP), extra.swaps), "pr_draft": draft.map(|p| p.number),
                "send_back_to": send_back_name(seen, r),
                "at_merge": at_merge(r),
                "why_stopped": s.why, "step": s.step, "retry_from": s.retry_from,
                "count": s.count, "skip": s.skip, "judged": s.judged,
                "merge_doubt": merge_doubt(&r.row.job.status).map(|d| match d {
                    MergeDoubt::NotMerged => "not_merged",
                    MergeDoubt::Unseen => "unseen",
                }),
                "checkup": extra.checkup.as_ref().map(crate::store::checkup::AtStop::json),
            })
        }
        Waiting::Gate { .. } if need.kind() == YouKind::Conclusion => {
            json!(side.conclusion.as_ref().map(|c| json!({
                "n": c.n,
                "seen": c.seen.as_ref().map(|(said, at)| json!({"at": at, "said": said})),
            })))
        }
        // 按了之後會不會再停下給你看結論：按鈕旁邊那句照它寫。
        Waiting::Gate { .. } if need.kind() == YouKind::FirstTake => {
            json!({"shows_conclusion": seen.gate_ahead(CONCLUSION)})
        }
        Waiting::Gate { .. }
        | Waiting::GateUnknown
        | Waiting::AllDone
        | Waiting::AfterCancelled { .. } => Value::Null,
    }
}

/// 失敗停下的真正原因、停在哪格、〔重試〕從哪格重來（格式說明 `failed` 那列）；步驟表讀不出來時全空。
#[derive(Default)]
struct Stopped<'a> {
    why: Option<&'static str>,
    step: Option<&'a str>,
    retry_from: Option<&'a str>,
    count: Option<u32>,
    skip: Option<&'static str>,
    /// 停下的那次執行有沒有交逐條結果；沒有的話，面板 `criteria` 帶的是更早那次的。
    judged: Option<bool>,
}

/// `why_stopped`：退回次數用完了。
const USED_UP: &str = "used_up";

/// 「看不出來」不比原因那段字：最後一次執行交過逐條結果、沒有沒達到、有看不出來才算；
/// AI 自己說不過的那次也有逐條結果（`said_failed`），停下是因為它說不過，不算看不出來。
fn stopped<'a>(r: &'a Readable, side: &Side, extra: &Extra) -> Option<Stopped<'a>> {
    let Status::WaitingYou { step: at, why, .. } = &r.row.job.status else {
        return None;
    };
    let table = r.table.as_ref()?;
    let step = table.steps.get(*at)?;
    let to = foreman_core::decide::retry_to(table, *at, why).ok()?;
    let on_fail = matches!(
        step.body,
        Body::Ai {
            on_fail: Some(_),
            ..
        } | Body::Program {
            on_fail: Some(_),
            ..
        }
    );
    let judged = (extra.judged.as_ref())
        .filter(|_| side.judged.as_ref().map(|(_, _, run)| *run) == side.last_run)
        .map(|j| {
            let n = |v: Verdict| j.checks.iter().filter(|c| c.verdict == v).count();
            (j.said_failed, n(Verdict::NotMet), n(Verdict::CantTell))
        });
    let fresh = judged.is_some();
    let pr = side.pr.as_ref().map(|p| p.state.as_str());
    let (why, count) = match (why, judged) {
        (Why::Failed { .. }, Some((false, 0, n @ 1..))) => ("cant_tell", u32::try_from(n).ok()),
        (Why::Failed { .. }, _) if on_fail => (USED_UP, r.row.job.backs.get(at).copied()),
        (Why::Failed { .. }, _) => ("no_way_back", None),
        _ if needs_merge_press(&r.row.job.status, Some(table), pr) => ("not_pressed", None),
        _ => ("not_finished", None),
    };
    Some(Stopped {
        why: Some(why),
        step: Some(step.shown_name()),
        retry_from: table.steps.get(to).map(Step::shown_name),
        count,
        skip: can_skip(table, &r.row.job).then(|| skip_kind(step)),
        judged: Some(fresh),
    })
}

/// 停在合併那格：PR 裡又有別人推的提交時，畫面照它、`why_stopped` 與 `seen` 換按鈕主次與說明（格式說明 `failed` 那列）。
fn at_merge(r: &Readable) -> bool {
    let Status::WaitingYou { step, .. } = &r.row.job.status else {
        return false;
    };
    let step = r.table.as_ref().and_then(|t| t.steps.get(*step));
    matches!(step.map(|s| &s.body), Some(Body::Program { action, .. }) if action == MERGE)
}

/// 能〔送回去修〕時退到哪一格（「第 3 格 code」）；跟按鈕處理表 B77 同一個判斷（`Seen::send_back_to`）。
fn send_back_name(s: &Seen, r: &Readable) -> Option<String> {
    let to = s.send_back_to()?;
    Some(format!(
        "第 {} 格 {}",
        to + 1,
        r.table.as_ref()?.steps.get(to)?.id
    ))
}

/// 在等什麼：只有還沒開始走的才算在等（按過〔照樣開始〕的就不等了，等的那幾件可能還沒結束）。
/// 停在收尾的寫剩下的事還有幾件（沒交過清單是 -1），都處理完還差交代或還在談的寫 `settled`（`WrapUp::waits`）；
/// 都處理完還停著的不在本週或沒按開始，那兩組有自己的字。
/// 放著等日期、等別件的照那一筆寫；等外部、等通知的字在 `card.wait`，這裡是空的。
fn waits_for(r: &Readable, side: &Side, heads: &BTreeMap<JobId, Head>, now: Millis) -> Value {
    if let Some(w) = side.parked() {
        let (_, until, job) = w.on.parts();
        return waiting_on(job.as_slice(), until, heads, now);
    }
    if let Some(w) = r.wrap_up.as_ref().and_then(WrapUp::waits) {
        return w;
    }
    let before_start = matches!(
        r.row.job.status,
        Status::Pending
            | Status::WaitingYou {
                why: Why::AfterCancelled { was: None, .. },
                ..
            }
    );
    if !before_start {
        return Value::Null;
    }
    waiting_on(&r.row.waits, r.row.not_before, heads, now)
}

/// 只列還沒結束的那幾件、還沒到的時間；都到了是 null。
fn waiting_on(
    jobs: &[JobId],
    until: Option<Millis>,
    heads: &BTreeMap<JobId, Head>,
    now: Millis,
) -> Value {
    let jobs: Vec<Value> = jobs
        .iter()
        .filter(|id| heads.get(id).is_some_and(|h| h.open))
        .filter_map(|id| named(*id, heads))
        .collect();
    let until = until.filter(|at| *at > now);
    if jobs.is_empty() && until.is_none() {
        return Value::Null;
    }
    json!({"jobs": jobs, "until": until, "leftovers": null, "settled": null})
}
