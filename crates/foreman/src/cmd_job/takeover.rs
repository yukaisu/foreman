//! `foreman job takeover <編號>`：編輯器裡的 AI 接手一件工作時讀這一份，印完就能帶使用者談。只讀，正在做的 AI 不會停。
//!
//! 輸出長的話編輯器會整份收進檔案、AI 只看到開頭，所以最要緊的排最前面，最後一行固定是 `END`。
//! 說明的正本是 `takeover.md`：第一段每次都印，其餘用 `---- 名字` 分段、照這件的狀態挑（`parts`）。
//! 存下一份的指令與存了有沒有 AI 照做在 `talk.rs`。
//! 刻意不處理：不另外記誰接手過；`job show` 印的每一步經過這裡不重印。

use super::discuss::{exe, lines_plain, made};
use super::show::{finished_table, first_line, unreadable_line, unreadable_rest};
use super::talk::{self, LoanNow, Panel, SettledGuide};
use super::text::{self, Steps, plain};
use super::{Ctx, no_db, open_reader, report, shell_word};
use super::{said, settled};
use crate::cmd_table::say;
use crate::engine::program::github::{CHECKING, MERGED, needs_merge_press};
use crate::store::codes::label;
use crate::store::opinion::{self, Opinion};
use crate::store::read::Reader;
use crate::store::said::SaidOption;
use crate::store::snap::QuestionRow;
use crate::store::sorted::{Entry, short_quote};
use crate::store::{
    By, JobId, LeftoverRow, Millis, Read, Readable, StoreError, Unreadable, WhichPlan, WillStop,
    WrapUp,
};
use crate::taipei::{day_clock, month_day};
use crate::typed::Talk;
use foreman_core::decide::{Note, Status, Why, locks_criteria, shown_criteria};
use foreman_core::needs_you::{
    GateAsk, GateKind, YouKind, ask_at, gate_ahead, gate_ask, touches_ui,
};
use foreman_core::place::{Place, may_go};
use foreman_core::said::{HANDOFF, PLAN, SETTLED};
use foreman_core::table::{Body, CONCLUSION, Table};

const GUIDE: &str = include_str!("takeover.md");

/// 最後一行。沒看到就是輸出被收進檔案、或中途斷了。
pub const END: &str = "（接手內容到這裡結束）";
const READ_ALL: &str = "沒看到最後一行「（接手內容到這裡結束）」，就先把存下來的檔讀完再開口。";

pub fn run(ctx: &Ctx, job: JobId) -> u8 {
    let reader = match open_reader(&ctx.db) {
        Ok(Some(r)) => r,
        Ok(None) => return no_db(job),
        Err(e) => return report(ctx, &e),
    };
    // 同一次讀取：控制程式剛好在寫，也不會前半是舊的、後半是新的。
    let made = reader.one_read(|snap| match reader.job(job)? {
        None => Err(StoreError::NoSuchJob(job)),
        Some(read) => {
            let side = snap.sides(&[job], super::now())?.remove(&job);
            let side = side.unwrap_or_default();
            let mut panel = Panel::of(&read, &side);
            match read {
                Read::Unreadable(u) => Ok(Err(u)),
                Read::Ok(r) => {
                    panel.settled = settled_guide(&reader, &r)?;
                    panel.loan = loan_now(&reader, job)?;
                    panel.close_pending =
                        (reader.settle_at_close(job)?).is_some_and(|c| !c.write.is_empty());
                    readable(ctx, &reader, &r, &side.questions, &panel).map(Ok)
                }
            }
        }
    });
    match made {
        Ok(Ok(lines)) => {
            lines.iter().for_each(|l| say(l));
            0
        }
        Ok(Err(u)) => unreadable(ctx, &reader, &u).unwrap_or_else(|e| report(ctx, &e)),
        Err(e) => report(ctx, &e),
    }
}

/// 這件的程式在不在編輯器手上、拿不拿得走；同分頁比這支指令自己的對話編號。
fn loan_now(reader: &Reader, job: JobId) -> Result<LoanNow, StoreError> {
    if let Some(l) = reader
        .loans(job)?
        .into_iter()
        .find(|l| l.ended_at.is_none())
    {
        let here = crate::typed::my_talk().as_deref() == Some(l.talk.as_str());
        return Ok(LoanNow::Lent {
            taken_at: l.taken_at,
            here,
        });
    }
    Ok(match reader.can_take(job)? {
        None => LoanNow::CanTake,
        Some(_) => LoanNow::No,
    })
}

/// 談定的事還差交代時要印的那段：停在收尾、`wrap_up` 是 `Settled`（沒交代的與還在談的都列），
/// 或統籌工作還有沒交代的（只列沒交代的：按〔結束這件〕不看還在談）。其他是 `None`。
fn settled_guide(reader: &Reader, r: &Readable) -> Result<Option<SettledGuide>, StoreError> {
    let job = r.row.id;
    let talking = match &r.wrap_up {
        Some(WrapUp::Settled(_)) => reader.settled_talking(job)?,
        _ if is_lead(r.table.as_ref()) && !talk::ended(r) => Vec::new(),
        _ => return Ok(None),
    };
    let left = reader.settled_left(job)?;
    if left.is_empty() && talking.is_empty() {
        return Ok(None);
    }
    let each = |what: &str, e: &Entry| {
        let (at, quote) = (month_day(e.said_at), short_quote(&e.quote));
        format!("  - {what}：S{} {}（{at}「{quote}」）", e.n, plain(&e.gist))
    };
    let mut lines: Vec<String> = left.iter().map(|e| each("沒交代", e)).collect();
    lines.extend(talking.iter().map(|e| each("還在談", e)));
    Ok(Some(SettledGuide {
        lines,
        then: plain(&reader.settled_then(job)?),
    }))
}

/// 狀態讀不出來的：只印得出存著的那幾欄，結束碼 1。
fn unreadable(ctx: &Ctx, reader: &Reader, u: &Unreadable) -> Result<u8, StoreError> {
    // 不知道在哪一格，也就不知道是不是正在重寫計畫：不比。
    let talk = last_talk(ctx, reader, u.id, &label(u.id, u.code.as_deref()), None)?;
    say(&plain(&format!("接手{}", unreadable_line(u))));
    talk.iter().for_each(|l| say(l));
    say("\n## 怎麼帶使用者談\n這件的狀態讀不出來，請他到面板處理。\n\n## 這件工作");
    let code = unreadable_rest(ctx, reader, u);
    say(END);
    Ok(code)
}

/// 現在這份計畫的題目何時交給 AI；正在寫、題目已經交出去的，看這一次的。還沒交過、查不到時間是 `None`。
fn plan_asked_at(reader: &Reader, r: &Readable) -> Result<Option<Millis>, StoreError> {
    if let (Status::Running { step, run }, Some(table)) = (&r.row.job.status, &r.table)
        && gives_plan(table, *step)
        && let Some(at) = reader.handed_times()?.get(&(r.row.id, *run))
    {
        return Ok(Some(*at));
    }
    reader.text_handed_at(r.row.id, PLAN)
}

fn gives_plan(table: &Table, step: usize) -> bool {
    let body = table.steps.get(step).map(|s| &s.body);
    matches!(body, Some(Body::Ai { gives, .. }) if gives.iter().any(|g| g == PLAN))
}

/// 讀完再開口、存下一份的整行指令（`--seen` 填好）、他說過的分成哪幾種（`said.rs`，沒有就整節不印）、談定的去了哪裡（有「定了」才印，`settled.rs` 的 `list`）、上次談到哪。`plan_at` 是現在這份計畫的題目何時交給 AI（`plan_asked_at`）。筆記每行縮排，抄了哪一行都不會被當成這份自己的。
fn last_talk(
    ctx: &Ctx,
    reader: &Reader,
    job: JobId,
    name: &str,
    plan_at: Option<Millis>,
) -> Result<Vec<String>, StoreError> {
    let talk = reader.job_talk(job)?;
    let seen = talk.as_ref().map_or(0, |t| t.n);
    let save = format!("talk --job {name} --note-file 談到哪.md --seen {seen}");
    let mut out = vec![
        READ_ALL.to_string(),
        format!("存下一份：{}", command(ctx, &save)),
    ];
    // 編輯器那邊還沒分的不列：接手的人才剛開一段新對話。
    let loose = reader.unsorted(job, &Talk::default(), &[])?;
    let entries = reader.sorted(job)?;
    let sorted = said::list(&entries, &loose, false);
    if !sorted.is_empty() {
        out.push("\n## 他說過的，分好類".to_string());
        out.extend(sorted);
    }
    // 沒有「定了」就整節不印：沒談定的工作接手內容不多東西。
    if entries.iter().any(|e| e.kind == SETTLED) {
        out.push("\n## 談定的去了哪裡".to_string());
        let view = reader.settled_of(job)?;
        let (cmd, main_cmd) = (
            |r: &str| command(ctx, r),
            |r: &str| mainline_command(ctx, r),
        );
        out.extend(settled::list(&view, name, cmd, main_cmd));
    }
    out.push("\n## 上次談到哪".to_string());
    match talk {
        None => out.push("還沒有人在編輯器裡談過這件。".to_string()),
        Some(t) => {
            if plan_at.is_some_and(|at| t.at >= at) {
                out.push("現在這份計畫寫的時候還沒有這份筆記。".to_string());
            }
            out.push(format!(
                "第 {} 份，{} 在編輯器裡談的時候由 AI 記的。不是使用者的原話，也不算核准：",
                t.n,
                day_clock(t.at)
            ));
            out.extend(lines_plain(&t.note));
        }
    }
    Ok(out)
}

#[expect(
    clippy::too_many_lines,
    reason = "接手要讀的每一段照固定順序排，集中才看得出先後"
)]
fn readable(
    ctx: &Ctx,
    reader: &Reader,
    r: &Readable,
    questions: &[QuestionRow],
    panel: &Panel,
) -> Result<Vec<String>, StoreError> {
    let (row, job) = (&r.row, r.row.id);
    let (finished, _) = finished_table(reader, r)?;
    let table = r.table.as_ref().or(finished.as_ref());
    let steps = Steps::new(table);
    let waiting = super::waiting(&ctx.db, reader, &[r]);
    let status = text::where_at(r, waiting.get(&job), &steps, super::now());
    let ai = reader.ai(job, super::now())?;
    let running = !waiting.contains_key(&job) && ai.is_some_and(|(a, _)| a.running == Some(true));

    let mut out = vec![plain(&format!("接手{}", first_line(row, &status)))];
    if running {
        out.push("AI 正在做，不會因為接手停下。".to_string());
    }
    out.extend(last_talk(
        ctx,
        reader,
        job,
        &label(job, row.code.as_deref()),
        plan_asked_at(reader, r)?,
    )?);
    let mut section = |title: &str, lines: Vec<String>| {
        if !lines.is_empty() {
            out.push(format!("\n## {title}"));
            out.extend(lines);
        }
    };
    let pr = reader.pr_row(job)?;
    let state = pr.as_ref().map(|p| p.state.as_str());
    let now = (!questions.is_empty(), running);
    let plan = plan_note(reader, r)?;
    let mut how = guide(ctx, r, table, state, now, plan, panel);
    how.extend(talk::unheeded(reader, r, panel)?.map(|l| format!("- {}。", plain(&l))));
    section("怎麼帶使用者談", how);
    let texts = reader.texts_shown(&[job])?.remove(&job).unwrap_or_default();
    let full = |kind: &str| {
        let found = texts.iter().find(|t| t.kind == kind);
        found.map_or_else(Vec::new, |t| lines_plain(&t.body))
    };
    if let Some(c) = &panel.conclusion {
        section(&format!("結論全文（第 {} 版）", c.n), full(HANDOFF));
        section("這份結論列的剩下的事", listed(reader, job, &row.project)?);
    }

    let mut about = vec![format!("專案：{}", plain(&row.project))];
    about.extend((row.purpose.iter()).map(|p| format!("目標：{}", plain(p))));
    if let Some(a) = &row.about {
        about.push("說明：".to_string());
        about.extend(lines_plain(a));
    }
    about.extend(pr.iter().map(text::pr_line));
    if let Some((parent, _)) = row.parent {
        about.push(plain(&format!("在{}底下", named(reader, parent)?)));
    }
    if let Some(into) = row.merged_into {
        about.push(plain(&format!("併進{}", named(reader, into)?)));
    }
    if let Status::WaitingYou { why, .. } = &row.job.status
        && !matches!(why, Why::Gate)
    {
        about.push("停下的原因：".to_string());
        about.extend(lines_plain(&text::why_text(why)));
    }
    for q in questions {
        about.push(format!("AI 在問：{}", plain(&q.question)));
        about.extend((q.context.iter()).map(|c| format!("  背景：{}", plain(c))));
        let options = q.options.as_deref().unwrap_or("[]");
        for o in serde_json::from_str::<Vec<SaidOption>>(options).unwrap_or_default() {
            let pick = if o.recommended { "（AI 建議）" } else { "" };
            let (what, then) = (plain(&o.text), plain(&o.outcome));
            about.push(format!("  - {what}{pick}：{then}"));
        }
    }
    if talk::ended(r) {
        about.extend(made(reader, job)?);
    }
    about.push(format!(
        "每一步的經過：`{}`",
        command(ctx, &format!("show {job}"))
    ));
    section("這件工作", about);

    if is_lead(table) {
        let facts = reader.wake_facts(super::now(), row)?;
        let mut under = Vec::new();
        for id in facts.under {
            under.push(child(reader, id)?);
        }
        if under.is_empty() {
            under.push("還沒有。".to_string());
        }
        section("底下的工作", under);
        let mut last = Vec::new();
        for (name, body) in [
            ("判斷", facts.ai_said.last()),
            ("備忘", facts.memo.as_ref()),
        ] {
            if let Some(body) = body {
                last.push(format!("{name}："));
                last.extend(lines_plain(body));
            }
        }
        section("它的 AI 上次的判斷與備忘", last);
    }

    let said = reader.all_said(row)?;
    let list = |by_cli: bool| -> Vec<String> {
        let mine = said.iter().filter(|s| s.by_cli == by_cli);
        mine.flat_map(|s| {
            let mark = match (s.unsent, s.settled) {
                (true, _) => "（還沒有 AI 讀到）",
                (_, true) => "（他按過不用了）",
                _ => "",
            };
            let mut lines = vec![format!("- {}{mark}", month_day(s.at))];
            lines.extend(lines_plain(&s.text));
            lines
        })
        .collect()
    };
    let (mut words, by_cli) = (list(false), list(true));
    if words.is_empty() {
        words.push("還沒說過。".to_string());
    }
    if !by_cli.is_empty() {
        words.push("### 用指令下的（可能是編輯器裡的 AI 代下）".to_string());
        words.extend(by_cli);
    }
    section("使用者說過的話", words);

    if let Some(shown) = shown_criteria(table, &row.job) {
        let numbered = |items: &[String]| -> Vec<String> {
            let lines = items.iter().zip(1..);
            lines.map(|(i, n)| format!("{n}. {}", plain(i))).collect()
        };
        let mut lines = Vec::new();
        if shown.version == 0 {
            lines.push(match shown.replaces {
                Some(old) => format!("新交的，還沒核准；按〔核准〕會換掉第 {} 版：", old.version),
                None => "草稿，還沒核准：".to_string(),
            });
            lines.extend(numbered(shown.items));
        }
        // 停在按核准會換條件的那一關，舊的那版也印：他要比得出換了哪幾條。
        if let Some(l) = &row.job.criteria.locked {
            // 風險低跳過、使用者先前授權代過的由程式鎖：不能跟他說「你核准過」。
            let history = reader.history(job)?;
            let last = history.iter().rev().find(|h| {
                matches!(
                    h.note,
                    Note::CriteriaLocked { .. } | Note::CriteriaChanged { .. }
                )
            });
            let who = match last.and_then(|h| By::parse(&h.actor)) {
                Some(By::Web | By::Cli) => "他核准過",
                _ => "程式照規則鎖住的，他沒有親自核准",
            };
            lines.push(format!("第 {} 版，{who}：", l.version));
            lines.extend(numbered(&l.items));
        }
        section("怎樣算做完", lines);
    }

    let mut review = full("review");
    if let Some(c) = reader.latest_checks(job)? {
        review.extend((text::checks_lines(&c, super::now()).iter()).flat_map(|l| lines_plain(l)));
    }
    section("最近一次審查與檢查", review);
    section("方向全文", full("direction"));
    section("計畫全文", full("plan"));
    section(
        "AI 問使用者的題（他沒親口回的不算同意）",
        asked_lines(opinion::latest(&texts)),
    );
    section("AI 的看法全文", full("take"));
    out.extend(super::press::takeover_lines(ctx, job)?);
    out.push(END.to_string());
    Ok(out)
}

/// 結論列的剩下的事，一件一行：是什麼、收掉之後誰做；AI 已經劃掉的寫原因，說有人在做的寫是哪件（填錯編號看得出來）。
/// 專案現在開不了小修的不說會交給 AI 做：照 `store/leftovers.rs` 的 `open_one`，寫收掉之後放在哪、還缺什麼。
fn listed(reader: &Reader, job: JobId, project: &str) -> Result<Vec<String>, StoreError> {
    let registered = reader.project(project)?.is_some();
    let line = |l: &LeftoverRow| {
        let how = l.how.as_deref().unwrap_or("沒寫原因");
        let shut = reader.no_small_fix(l.other_project.as_deref().unwrap_or(project))?;
        let ai = l.actor.as_deref().and_then(By::parse) == Some(By::Program);
        let then = match (l.state.as_str(), shut, &l.by_job) {
            ("open", ..) if l.you => "收掉之後等他決定".to_string(),
            // 要改的那個專案存完之後才變成開不了的，交給他。
            ("open", Some(why), _) if l.other_project.is_some() => {
                format!("收掉之後等他決定：{why}")
            }
            ("open", Some(why), _) if registered && l.kind == "ai" => {
                format!("收掉之後先記進小事清單，還不會開工：{why}")
            }
            ("open", Some(why), _) => format!("收掉之後留在這件的收尾，還不會開工：{why}"),
            ("open", None, _) if l.kind == "later" => {
                "收掉之後等時候到了，程式會交給 AI 做".to_string()
            }
            ("open", ..) => "收掉之後程式會交給 AI 做".to_string(),
            ("dropped", ..) if !ai => format!("登記成不用做了：{how}"),
            ("dropped", _, Some((by, _))) if l.drop_as.as_deref() == Some("taken") => {
                format!("AI 劃掉了，說{}在做：{how}", named(reader, *by)?)
            }
            ("dropped", ..) => format!("AI 劃掉了：{how}"),
            _ => match &l.became_job {
                Some((to, _)) => format!("登記成{}了", named(reader, *to)?),
                None => format!("處理過了：{how}"),
            },
        };
        Ok(format!("- {}（{}）", plain(&l.what), plain(&then)))
    };
    let rows = reader.leftovers_now(job)?;
    let mut out: Vec<String> = rows.iter().map(line).collect::<Result<_, StoreError>>()?;
    if out.is_empty() {
        out.push("沒有。".to_string());
    }
    Ok(out)
}

/// 整行可以照抄的指令：編輯器裡直接打 `foreman` 找不到，要寫完整路徑。
pub fn command(ctx: &Ctx, rest: &str) -> String {
    // `--db` 放在 `job` 後面，跟 `discuss.rs` 一樣：後面接什麼都帶得到。
    let db = ctx.db_flag.as_ref().map_or(String::new(), |p| {
        format!(" --db {}", shell_word(&p.to_string_lossy()))
    });
    format!("{} job{db} {rest}", shell_word(&exe()))
}

/// 同 `command`，換成 `mainline …`。
fn mainline_command(ctx: &Ctx, rest: &str) -> String {
    let db = ctx.db_flag.as_ref().map_or(String::new(), |p| {
        format!(" --db {}", shell_word(&p.to_string_lossy()))
    });
    format!("{} mainline {rest}{db}", shell_word(&exe()))
}

/// 指揮線：有一格開著、管底下工作的。
pub fn is_lead(table: Option<&Table>) -> bool {
    let open = |b: &Body| matches!(b, Body::Children { open: true, .. });
    table.is_some_and(|t| t.steps.iter().any(|s| open(&s.body)))
}

/// 「工作 C12「標題」」：給人看的編號。
fn named(reader: &Reader, id: JobId) -> Result<String, StoreError> {
    Ok(match reader.job(id)? {
        Some(Read::Ok(r)) => format!(
            "工作 {}「{}」",
            label(id, r.row.code.as_deref()),
            r.row.title
        ),
        Some(Read::Unreadable(u)) => {
            format!("工作 {}「{}」", label(id, u.code.as_deref()), u.title)
        }
        None => format!("工作 {id}（那件不在了）"),
    })
}

/// 底下的一件：給人看的編號、停在哪、標題。
fn child(reader: &Reader, id: JobId) -> Result<String, StoreError> {
    let line = match reader.job(id)? {
        None => format!("{id} 不見了"),
        Some(Read::Unreadable(u)) => {
            let name = label(id, u.code.as_deref());
            format!("{name}  讀不出來 · {}", u.title)
        }
        Some(Read::Ok(r)) => {
            let at = text::where_at(&r, None, &Steps::new(r.table.as_ref()), super::now());
            let at = match r.row.place {
                Place::ThisWeek | Place::Done | Place::Dropped => at,
                p => format!("{}，{at}", text::place(p)),
            };
            let name = label(id, r.row.code.as_deref());
            format!("{name}  {at} · {}", r.row.title)
        }
    };
    Ok(format!("- {}", plain(&line)))
}

/// 計畫審過不會停下等他的，存筆記之前要先提醒：（`takeover.md` 的哪一段, 裡面的 `{pass}`）。會停的、過了的不提醒。
/// 題目已經交出去的那份讀不到這次要存的，跟之後寫的分開講。
fn plan_note(
    reader: &Reader,
    r: &Readable,
) -> Result<Option<(&'static str, &'static str)>, StoreError> {
    let Some(table) = r.table.as_ref().filter(|_| !talk::ended(r)) else {
        return Ok(None);
    };
    // 照標籤放行打開時（現在關著）：標「不用管」「抓重點」、方向還沒確認的，他在方向確認卡按下去時會一起勾上「計畫審過就直接做」。
    let label = reader.label_ahead(r)?.is_some();
    let pass = |which| {
        Ok::<_, StoreError>(match reader.plan_will_stop(r, which)? {
            // 編輯器那側的收攤靠「不會停下給他看」「不一定會停下給他看」這幾個字決定要不要先給他看。
            WillStop::Passes => {
                Some("審過就直接做，不會停下給他看（除非審計畫的 AI 說要先給他看）")
            }
            WillStop::Unsure => Some("審過之後不一定會停下給他看"),
            WillStop::Stops if label => Some(
                "在他自己到面板確認方向之後（你替他代按的不算），審過就直接做，不會停下給他看（除非審計畫的 AI 說要先給他看）",
            ),
            WillStop::NoGate | WillStop::Past | WillStop::Stops => None,
        })
    };
    // 走過核准那關的 `pass` 都是空的，這裡只看交出去了沒。
    let from = talk::unsent_from(reader, r)?;
    let written = !(from..table.steps.len()).any(|s| gives_plan(table, s));
    let (now, later) = (pass(WhichPlan::Now)?, pass(WhichPlan::Later)?);
    Ok(match (written, now, later) {
        (true, Some(p), _) => Some(("plan-now", p)),
        (true, None, Some(p)) => Some(("plan-rewrite", p)),
        (false, _, Some(p)) => Some(("plan-later", p)),
        _ => None,
    })
}

/// 照這件現在的樣子挑說明。叫他按的都先問 `panel` 現在按不按得下。
#[expect(
    clippy::too_many_lines,
    reason = "停在哪裡對到哪一段說明，分開就看不出漏了哪一種"
)]
fn guide(
    ctx: &Ctx,
    r: &Readable,
    table: Option<&Table>,
    pr: Option<&str>,
    (asked, running): (bool, bool),
    plan: Option<(&'static str, &'static str)>,
    panel: &Panel,
) -> Vec<String> {
    let row = &r.row;
    let status = &row.job.status;
    let (mut parts, mut gate, mut fact) = (Vec::new(), String::new(), "");
    let (mut buttons, mut done) = (String::new(), "");
    // 還有沒談定的，會合進去的那顆按了不收（`store/sorted.rs`）：先講談定。
    let settle_first = |buttons: String| match panel.talking {
        true => {
            format!("還有沒談定的，先跟他談定，談定之前要合的那顆按了不收；談定後，{buttons}")
        }
        false => buttons,
    };
    // 只剩 AI 讀過、沒有人分過的：先教分好，那顆這時換了名字。
    let sort_first = |name: &str, then: &str| {
        format!(
            "他說過的話還有沒分類的，先把〈他說過的，分好類〉那段「還沒分的」分好；沒分好之前，要合的那顆叫{name}。{then}"
        )
    };
    // 有話還沒人照做時，面板上〔合併〕換了名字，按下去那幾句就作廢。`back` 是退回的那顆，兩種卡叫不同名字。
    let merge = |ok: String, back: Option<&str>| {
        if panel.unsorted {
            return sort_first("〔這幾句看過了，合併〕", &ok);
        }
        if !panel.words {
            return ok;
        }
        let fix = back.map_or(String::new(), |b| format!("要照做按{b}，"));
        format!(
            "他在〔對話〕說過、還沒有 AI 照做的幾句列在下面〈使用者說過的話〉。{fix}那幾句不用了才按〔這幾句不用了，合併〕"
        )
    };
    if talk::ended(r) {
        parts.push(match row.merged_into {
            Some(_) => "merged-into",
            None => "ended",
        });
    } else {
        parts.extend(["live", "said", "goal"]);
        parts.extend(plan.map(|(part, _)| part));
        // 正在合併這類停不下來的時候沒有〔暫停〕。
        let pauses = panel.can("B22");
        // 已經合掉、停在收尾的，拿回去改也是白做：那句「這件不會再改」在最後。
        let fixable = !talk::over(status, table, pr);
        match &panel.loan {
            LoanNow::Lent { here: true, .. } => parts.push("lent-here"),
            LoanNow::Lent { here: false, .. } => parts.push("lent-other"),
            LoanNow::CanTake => parts.push("edit-code"),
            LoanNow::No => {
                parts.push("no-edit");
                if row.place == Place::Paused && fixable {
                    parts.push("edit-paused");
                }
            }
        }
        if is_lead(table) {
            parts.push("lead");
            // 統籌還有沒交代的：按〔結束這件〕會被擋，先補。
            parts.extend(panel.settled.as_ref().map(|_| "wrap-settled"));
        }
        let goes = may_go(row.place, row.started);
        if !goes {
            parts.push("shelved");
        }
        let all_done = (r.you.as_ref()).is_some_and(|y| y.need.kind() == YouKind::AllDone);
        match status {
            // 沒在做的，面板上沒有等他按的那張卡：先開始才會出現。
            _ if !goes && (all_done || matches!(status, Status::WaitingYou { .. })) => {
                parts.push("shelved-card");
                // 不在本週、停在收尾還差交代的：交代不用等那張卡，貼了接手照樣補。
                if !is_lead(table) {
                    parts.extend(panel.settled.as_ref().map(|_| "wrap-settled"));
                }
                if panel.conclusion.is_some() && row.place == Place::Paused {
                    parts.push("conclusion-paused");
                }
            }
            _ if asked => parts.push("choose"),
            _ if all_done => parts.push("all-done"),
            Status::WaitingYou { step, why, .. } => match why {
                Why::WrapUp if panel.settled.is_some() => parts.push("wrap-settled"),
                Why::WrapUp => parts.push("wrap"),
                Why::Gate if panel.conclusion.is_some() => {
                    let seen = panel.conclusion.as_ref().is_some_and(|c| c.seen.is_some());
                    parts.extend(seen.then_some("conclusion-seen"));
                    parts.push("conclusion");
                    // 結論那段交了去處：按〔收掉〕才寫，教怎麼改其中一條（進度與每條標記已在「談定的去了哪裡」印過）。
                    if panel.close_pending {
                        parts.push("conclusion-settled");
                    }
                }
                Why::Gate => {
                    parts.push("gate");
                    gate = Steps::new(table).titled(*step);
                    let ask = gate_ask(table.and_then(|t| ask_at(t, *step)));
                    let topic = table.is_some_and(topic);
                    let (ok, back) = gate_buttons(ask, topic, touches_ui(&row.job));
                    let back = back.filter(|(_, id)| panel.can(id)).map(|(b, _)| b);
                    buttons = back.map_or(ok.to_string(), |b| format!("{ok}，要改按{b}"));
                    if ask == GateAsk::Kind(GateKind::Merge) {
                        // 在 GitHub 上合掉的退回去也改不到，只差他按一下讓它往下走。
                        buttons = match pr {
                            Some(MERGED) => {
                                "PR 已經在 GitHub 上合併了，按〔合併〕接著收尾".to_string()
                            }
                            _ if panel.can("B24") => settle_first(merge(buttons, back)),
                            // 檢查還在跑、PR 被關掉、還沒有 PR：這時〔合併〕按不下去。
                            _ => {
                                let wait = match pr {
                                    Some(CHECKING) => "檢查還在跑，跑完才按得下〔合併〕",
                                    _ => "還沒有能合併的 PR，現在按不下〔合併〕",
                                };
                                back.map_or(wait.to_string(), |b| format!("{wait}；要改按{b}"))
                            }
                        };
                    }
                    let then = |t| gate_ahead(t, status, CONCLUSION);
                    if ask == GateAsk::Kind(GateKind::FirstTake) && table.is_some_and(then) {
                        parts.push("conclusion-next");
                        done = if topic {
                            "〔談完了〕"
                        } else {
                            "〔可以〕"
                        };
                    }
                    // 改的是草稿：還沒鎖過，或計畫重寫後新交的那份。
                    let locks = table.is_some_and(|t| locks_criteria(t, *step));
                    if locks && shown_criteria(table, &row.job).is_some_and(|c| c.version == 0) {
                        // 核准過一次之後，指令只收他本人。
                        match row.job.criteria.locked {
                            None => parts.push("criteria"),
                            Some(_) if panel.can("B71") => parts.push("criteria-press"),
                            Some(_) => {}
                        }
                    }
                }
                Why::MissingFact { fact: f } => {
                    parts.push("give");
                    fact = f;
                }
                Why::Failed { .. } | Why::Broken { .. } => {
                    parts.push("stopped");
                    let broken = matches!(why, Why::Broken { .. });
                    // 按下去會合進去的只請使用者按。
                    if needs_merge_press(status, table, pr) {
                        parts.push("press-merge");
                        let back = panel.can("B77").then_some("〔送回去修〕");
                        buttons = settle_first(merge("同意按〔合併〕".to_string(), back));
                    } else if table.is_some_and(|t| talk::merge_stuck(status, t, pr)) {
                        parts.push("merge");
                        // 送得回去的卡，〔重試〕改叫〔放行重跑〕；有話還沒人照做時名字前面再多一句。
                        // 已經在 GitHub 上合掉的，送回去也改不到。
                        let again = match (panel.can("B77"), panel.words) {
                            (true, _) if pr == Some(MERGED) => "再試按〔放行重跑〕",
                            (true, false) => "再試按〔放行重跑〕，要改按〔送回去修〕",
                            (true, true) => {
                                "要照他在〔對話〕說的改按〔送回去修〕，那幾句不用了才按〔這幾句不用了，放行重跑〕"
                            }
                            (false, false) => {
                                "再試按〔重試〕（有的時候那顆叫〔放行重跑〕，看卡上寫哪個）"
                            }
                            (false, true) => {
                                "他在〔對話〕說的那幾句不用了，才按〔這幾句不用了，重試〕（有的時候那顆叫〔這幾句不用了，放行重跑〕，看卡上寫哪個）"
                            }
                        };
                        let again = match panel.unsorted {
                            true if panel.can("B77") => {
                                sort_first("〔這幾句看過了，放行重跑〕", again)
                            }
                            true => sort_first("〔這幾句看過了，重試〕", again),
                            false => again.to_string(),
                        };
                        buttons = settle_first(again);
                    } else {
                        parts.push("retry");
                        if broken && table.is_some_and(|t| talk::sends_back_to_ai(t, *step)) {
                            parts.push("send-back");
                        }
                    }
                }
                Why::ChildCancelled { .. } => parts.extend(["stopped", "child-cancelled"]),
                Why::AfterCancelled { .. } => parts.extend(["stopped", "after-cancelled"]),
            },
            _ if running => {
                parts.push("running");
                if pauses {
                    parts.push("pause");
                }
            }
            _ => {}
        }
    }
    let into = row.merged_into.map_or(String::new(), |id| id.to_string());
    let taken = match &panel.loan {
        LoanNow::Lent { taken_at, .. } => crate::taipei::day_clock(*taken_at),
        _ => String::new(),
    };
    let mut text = GUIDE
        .split("\n---- ")
        .next()
        .unwrap_or_default()
        .to_string();
    for want in parts {
        let found = GUIDE
            .split("\n---- ")
            .skip(1)
            .filter_map(|p| p.split_once('\n'));
        if let Some((_, body)) = { found }.find(|(name, _)| *name == want) {
            text.push('\n');
            text.push_str(body.trim_end());
        }
    }
    let job = command(ctx, "");
    let (n, words) = match &panel.conclusion {
        Some(c) => (
            c.n.to_string(),
            c.seen.as_ref().map_or("", |(said, _)| said.as_str()),
        ),
        None => Default::default(),
    };
    let (settled, then) = match &panel.settled {
        Some(g) => (g.lines.join("\n"), g.then.as_str()),
        None => Default::default(),
    };
    text.replace("{settled}", &settled)
        .replace("{then}", then)
        .replace("{job}", job.trim_end())
        .replace("{id}", &label(row.id, row.code.as_deref()))
        .replace("{seen}", &row.version.to_string())
        .replace("{fact}", fact)
        .replace("{pass}", plan.map_or("", |(_, pass)| pass))
        .replace("{into}", &into)
        .replace("{taken}", &taken)
        .replace("{buttons}", &buttons)
        .replace("{done}", done)
        .replace("{n}", &n)
        .replace("{gate}", &plain(&gate))
        .replace("{words}", &plain(words))
        .lines()
        .map(str::to_string)
        .collect()
}

/// 討論的看法那關按鈕叫〔回一句〕，量測與寫文件的叫〔退回重做〕：不收改檔、交看法的格子又跟寫結論的同一段對話時分不出來，照工作類型認。
pub fn topic(table: &Table) -> bool {
    table.work_type.as_deref() == Some("topic")
}

/// 停在這種關卡時面板上的按鈕：同意的那句、退回的那顆與它的編號（沒有這顆的是空的）。
/// 正本在 `web/js/views.js`、`web/js/text.js`、`web/js/rows.js`，那邊改名 `tests/cli_takeover.rs` 會紅。
pub fn gate_buttons(
    ask: GateAsk,
    topic: bool,
    ui: Option<bool>,
) -> (&'static str, Option<(&'static str, &'static str)>) {
    let kind = match ask {
        GateAsk::Kind(kind) => kind,
        GateAsk::Start => return ("同意按〔開始寫程式〕", None),
        GateAsk::Unknown => return ("看過、同意往下走按〔讓它往下走〕", None),
        GateAsk::WrapUp => return ("剩下的事都處理完它自己會過", None),
    };
    match kind {
        GateKind::ConfirmDirection => (
            match ui {
                Some(true) => "同意按〔方向對，先做示意圖〕",
                Some(false) => "同意按〔方向對，開始寫計畫〕",
                None => "同意按〔方向對，往下走〕",
            },
            Some(("〔改方向〕", "B58")),
        ),
        GateKind::ConfirmStart => ("同意按〔開始〕", Some(("〔改方向〕", "B58"))),
        GateKind::ApprovePlan => ("同意按〔核准〕", Some(("〔退回重寫〕", "B70"))),
        GateKind::Mockup => ("同意按〔示意圖可以，往下做〕", Some(("〔送意見〕", "B18"))),
        GateKind::FirstTake if topic => ("談完按〔談完了〕", Some(("〔回一句〕", "B20"))),
        GateKind::FirstTake => ("同意按〔可以〕", Some(("〔退回重做〕", "B20"))),
        GateKind::Conclusion => (
            "他看過結論、說可以，記下之後面板上才有〔收掉〕",
            Some(("〔退回重寫〕", "B96")),
        ),
        GateKind::Merge => ("同意按〔合併〕", Some(("〔退回去修〕", "B26"))),
        GateKind::CiFiles => ("同意按〔看過了，推上去〕", Some(("〔退回重改〕", "B77"))),
        GateKind::OverSize => ("接受按〔這次照樣審完合併〕，不要了按〔放棄〕", None),
        GateKind::Outside => (
            "這關不能往下走，要在編輯器裡接著做按〔交回 wf〕，不要了按〔放棄〕",
            None,
        ),
    }
}

/// 討論最新一版看法的一句結論與題目（面板上同一塊）：每題的選項、選了會怎樣、AI 建議哪個。沒交（量測、舊的討論）不印。
fn asked_lines(opinion: Option<Opinion>) -> Vec<String> {
    let Some(o) = opinion else {
        return Vec::new();
    };
    let mut out = vec![format!("結論：{}", plain(&o.conclusion))];
    if o.questions.is_empty() {
        out.push("這一版沒有要他決定的題。".to_string());
        return out;
    }
    for (i, q) in o.questions.iter().enumerate() {
        out.push(format!("{}. {}", i + 1, plain(&q.text)));
        for c in &q.options {
            let mark = if c.recommended { "（AI 建議）" } else { "" };
            out.push(format!(
                "   - {}{mark}：{}",
                plain(&c.text),
                plain(&c.outcome)
            ));
        }
    }
    out.push(
        "面板上沒有先替他點好；他沒親口回的不要寫成照建議定了。他回了哪幾題，用上面存筆記的那行指令記下來。"
            .to_string(),
    );
    out
}
