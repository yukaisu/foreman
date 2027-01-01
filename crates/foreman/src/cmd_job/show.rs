//! `foreman job show <編號>`：看一件工作放在哪、停在哪、每一步的經過，最後是 AI 用過的對話與帳號。只讀，不搶鎖。

use super::text::{self, Aside, DeniedItem, StallItem, Steps};
use super::{Ctx, no_db, open_reader, report, shell_word};
use crate::cmd_run::runs_dir;
use crate::cmd_table::say;
use crate::engine::program::github::{merges_next, needs_merge_press};
use crate::engine::program::workspace::{ci, collect::SCOPE_NOTE};
use crate::guard::ASKS_FILE;
use crate::store::RunRow;
use crate::store::codes::label;
use crate::store::read::Reader;
use crate::store::risk::{self, Origin};
use crate::store::sorted::ToLook;
use crate::store::stall;
use crate::store::{
    HistoryRow, JobId, JobRow, Millis, Read, StoreError, UPGRADE_TABLE, Unreadable,
};
use crate::taipei::day_clock;
use crate::worker::account_switch;
use crate::worker::message::run_dir;
use crate::worker::talks::read_talks;
use crate::worker::watch::wake_entry;
use foreman_core::decide::{Note, Status, Why};
use foreman_core::needs_you::ask_at;
use foreman_core::place::Place;
use foreman_core::said::SETTLED;
use foreman_core::start::Waited;
use foreman_core::table::{
    CI_FILES, CONCLUSION, FactSource, OUTSIDE, OVER_SIZE, RUN_CHECKS, Table, Value as Fact,
};
use std::collections::BTreeMap;

#[expect(
    clippy::too_many_lines,
    reason = "一件工作印在畫面上的每一段，由上到下就是印出來的順序"
)]
pub fn run(ctx: &Ctx, job: i64) -> u8 {
    let reader = match open_reader(&ctx.db) {
        Ok(Some(r)) => r,
        Ok(None) => return no_db(job),
        Err(e) => return report(ctx, &e),
    };
    let read = match reader.job(job) {
        Ok(Some(Read::Ok(read))) => *read,
        Ok(Some(Read::Unreadable(u))) => return unreadable(ctx, &reader, &u),
        Ok(None) => return report(ctx, &StoreError::NoSuchJob(job)),
        Err(e) => return report(ctx, &e),
    };
    let history = match reader.history(job) {
        Ok(h) => h,
        Err(e) => return report(ctx, &e),
    };
    let row = &read.row;
    // 做完、取消的工作讀的那一層判等你不讀回步驟表（做完的只為進度格讀，讀壞不連累，也不放進 `table`）；
    // 這裡要印格子名，自己補讀一次（只讀）。
    // 讀不回來（凍結的內容壞了、不見了）照印其他欄、格子只印序號並寫原因；資料檔本身出錯照常回報。
    let (finished_table, table_error) = match finished_table(&reader, &read) {
        Ok(found) => found,
        Err(e) => return report(ctx, &e),
    };
    let table = read.table.as_ref().or(finished_table.as_ref());
    let steps = Steps::new(table);
    let now = super::now();

    // 按過開始、還在等開始的，是在等要等的（下面那行印在等什麼）。
    let waiting = super::waiting(&ctx.db, &reader, &[&read]);
    let status = text::where_at(&read, waiting.get(&job), &steps, now);
    say(&first_line(row, &status));
    // 談定的事還差交代：補完之後會怎樣、怎麼交代。
    match super::settled::after(ctx, &reader, job, read.wrap_up.as_ref()) {
        Ok(next) => next.iter().for_each(|l| say(l)),
        Err(e) => return report(ctx, &e),
    }
    match super::loan::lent_line(&reader, job) {
        Ok(line) => line.iter().for_each(|l| say(l)),
        Err(e) => return report(ctx, &e),
    }
    if let Some(into) = row.merged_into {
        match merged_line(&reader, into) {
            Ok(line) => say(&line),
            Err(e) => return report(ctx, &e),
        }
    }
    if let Some(e) = &table_error {
        // 外層那句也是「讀不回來」，只印裡面那層原因。
        let why = match e {
            StoreError::BadSnapshot(inner) => inner.to_string(),
            other => other.to_string(),
        };
        say(&format!("（步驟表讀不回來，格子只印序號：{why}）"));
    }
    let name = table.map_or("讀不回來", |t| t.name.as_str());
    let version = match table_version(&reader, name, &row.fingerprint) {
        Ok(v) => v,
        Err(e) => return report(ctx, &e),
    };
    // 沒登記子專案的專案、指揮線，那格整個不出現。
    let sub = match reader.sub_of(job) {
        Ok(sub) => sub.map(|s| text::sub(&row.project, &s)),
        Err(e) => return report(ctx, &e),
    };
    let mut head = vec![
        format!("專案 {}", row.project),
        text::stream(row.stream.as_deref()),
    ];
    head.extend(sub);
    head.extend([
        format!("步驟表 {name}{version}"),
        format!("開於 {}", text::ago(now, row.created_at)),
    ]);
    head.extend(
        row.waiting_since
            .filter(|_| read.wrap_up.is_none())
            .map(|at| format!("從 {} 開始等你", text::ago(now, at))),
    );
    say(&head.join(" · "));
    match reader.due_of(job) {
        Ok(Some(due)) => say(&text::due_line(&due)),
        Ok(None) => {}
        Err(e) => return report(ctx, &e),
    }
    if let Err(e) = print_family(ctx, &reader, row) {
        return report(ctx, &e);
    }
    let pr = match reader.pr_row(job) {
        Ok(pr) => pr,
        Err(e) => return report(ctx, &e),
    };
    if let Some(pr) = &pr {
        say(&text::pr_line(pr));
    }
    if let Some(purpose) = &row.purpose {
        say(&format!("目標：{purpose}"));
    }
    if let Some(about) = &row.about {
        say(&format!("說明：{about}"));
    }
    if let Some(n) = row.issue {
        say(&format!("工作單：#{n}（合併後自動關）"));
    }
    let mark = match reader.plan_mark(job) {
        Ok(mark) => mark,
        Err(e) => return report(ctx, &e),
    };
    if let Some(why) = &row.risk_why {
        match risk::origin(&history, &row.job) {
            Origin {
                first: Some(first),
                by_you: true,
            } => say(&format!("{}{why}", risk::why_at_first(first))),
            o if risk::raised_by_mark(&o, &row.job) => {
                say(&format!("風險：{}", risk::raised_text(mark.is_some())));
            }
            _ => say(&format!("風險的理由：{why}")),
        }
    }
    if let Some(mark) = &mark {
        say(&text::plan_mark(mark));
        match reader.plan_look(&read) {
            Ok(Some(look)) if look.late => say(text::PLAN_LATE),
            Ok(_) => {}
            Err(e) => return report(ctx, &e),
        }
    }
    match reader.not_alone(job) {
        Ok(Some((why, not_made))) => {
            say(&format!("AI 看過，說不該自己做：{}", text::plain(&why)));
            if let Some(not_made) = not_made {
                say(&text::with_fix(ctx, &row.project, &not_made));
            }
        }
        Ok(None) => {}
        Err(e) => return report(ctx, &e),
    }
    if row.place == Place::Dropped {
        match reader.taken_by(job) {
            Ok(all) => {
                for (item, what, from) in all {
                    let back = ctx.cmd(&format!("take-back {item} --why \"理由\""));
                    say(&format!(
                        "因為這件在做而劃掉的：{item}「{}」（工作 {from} 剩下的）；要拿回來：{back}",
                        text::plain(&what)
                    ));
                }
            }
            Err(e) => return report(ctx, &e),
        }
    }
    if let Some(from) = &row.moved_from {
        say(&text::moved_from(from));
    }
    if !row.waits.is_empty() || row.not_before.is_some() {
        let waits = match wait_states(&reader, &row.waits) {
            Ok(w) => w,
            Err(e) => return report(ctx, &e),
        };
        say(&text::waits_line(&waits, row.not_before, now));
        // 步驟表改版的工作，先後由程式排，改不了。
        if let Status::WaitingYou {
            why: Why::AfterCancelled { was: None, .. },
            ..
        } = &row.job.status
            && name != UPGRADE_TABLE
        {
            let gone = waits.iter().filter(|(_, w)| *w == Waited::Cancelled);
            let gone: String = gone.map(|(id, _)| format!(" --not-after {id}")).collect();
            say(&format!(
                "改等別件：{}",
                ctx.cmd(&format!(
                    "wait {job} --seen {} --after <編號>{gone} --why \"理由\"",
                    row.version
                ))
            ));
        }
    }
    match reader.leftovers(job) {
        Ok(all) => {
            text::leftover_lines(ctx, &row.project, &all)
                .iter()
                .for_each(|l| say(l));
            // 件號就是每件最前面的數字，跟工作編號不同套。
            if all.iter().any(|l| l.state == "open") {
                say(&format!(
                    "  處理好一件：{}（或 --drop \"為什麼不用做\"、--job <工作編號>）",
                    ctx.cmd("settle <件號> --done \"怎麼做完的\"")
                ));
            }
            if all.iter().any(|l| l.state != "open") {
                say(&format!(
                    "  登記錯了、劃錯了：{}",
                    ctx.cmd("take-back <件號> --why \"理由\"")
                ));
            }
        }
        Err(e) => return report(ctx, &e),
    }

    match prevent_lines(&reader, job) {
        Ok(lines) => lines.iter().for_each(|l| say(l)),
        Err(e) => return report(ctx, &e),
    }

    // 開工作時給的，與之後算出來、補上的分開印；做完的工作補讀表也失敗時分不出來，全部算一起。
    let given_here = |name: &str| {
        table.is_none_or(|t| {
            t.facts
                .get(name)
                .is_none_or(|f| f.source == FactSource::Given)
        })
    };
    let facts = |given: bool| {
        let list: Vec<String> = row
            .job
            .facts
            .iter()
            // 為什麼停、程式在哪有好幾行，停在那兩關時另外印；`.github/` 改動的指紋人看不懂，停在那關時印檔名。
            .filter(|(k, _)| {
                given_here(k) == given && ![SCOPE_NOTE, CI_FILES].contains(&k.as_str())
            })
            .map(|(k, v)| format!("{k} = {}", text::value(v)))
            .collect();
        list.join("、")
    };
    let given = facts(true);
    say(&format!(
        "開工作時給的資料：{}",
        if given.is_empty() { "沒有" } else { &given }
    ));
    let later = facts(false);
    if !later.is_empty() {
        say(&format!("之後算出來或補上的資料：{later}"));
    }
    if let (
        Status::WaitingYou {
            step,
            why: Why::Gate,
            ..
        },
        Some(table),
        Some(Fact::Str(note)),
    ) = (&row.job.status, table, row.job.facts.get(SCOPE_NOTE))
        && matches!(ask_at(table, *step), Some(OVER_SIZE | OUTSIDE))
    {
        say(&format!(
            "為什麼停：{}",
            note.replacen('\n', "\n程式在：", 1)
                .replace("\ngit ", "\n抓回你的 repo：git ")
        ));
    }
    if let (
        Status::WaitingYou {
            step,
            why: Why::Gate,
            ..
        },
        Some(table),
    ) = (&row.job.status, table)
        && ask_at(table, *step) == Some(CI_FILES)
    {
        let texts = match reader.texts_shown(&[job]) {
            Ok(mut t) => t.remove(&job).unwrap_or_default(),
            Err(e) => return report(ctx, &e),
        };
        ci::lines(&texts).iter().for_each(|l| say(l));
    }
    if let Status::WaitingYou {
        step,
        why: Why::Gate,
        ..
    } = &row.job.status
        && table.and_then(|t| ask_at(t, *step)) == Some(CONCLUSION)
    {
        match reader.conclusion(job) {
            Ok(Some(c)) => say(&text::conclusion_line(&c)),
            Ok(None) => {}
            Err(e) => return report(ctx, &e),
        }
    }
    if let Some(line) = text::criteria_line(&row.job.criteria) {
        say(&format!(
            "{line}；全文見 {}",
            ctx.cmd(&format!("criteria {job}"))
        ));
    }
    match reader.job_talk(job) {
        Ok(Some(t)) => say(&format!(
            "編輯器裡談過 {} 份，最後一份 {}；全文見 {}",
            t.n,
            day_clock(t.at),
            ctx.cmd(&format!("takeover {job}"))
        )),
        Ok(None) => {}
        Err(e) => return report(ctx, &e),
    }
    match settled_brief(ctx, &reader, job, &label(job, row.code.as_deref())) {
        Ok(line) => line.iter().for_each(|l| say(l)),
        Err(e) => return report(ctx, &e),
    }
    let latest = match reader.latest_checks(job) {
        Ok(c) => c,
        Err(e) => return report(ctx, &e),
    };
    if let Some(c) = &latest {
        text::checks_lines(c, now).iter().for_each(|l| say(l));
    }

    let tables = match switched_tables(&reader, &history) {
        Ok(t) => t,
        Err(e) => return report(ctx, &e),
    };
    let checked = match passed_checks(&reader, job, &history) {
        Ok(c) => c,
        Err(e) => return report(ctx, &e),
    };
    let runs = match reader.runs(job) {
        Ok(r) => r,
        Err(e) => return report(ctx, &e),
    };
    let now_run = match row.job.status {
        Status::Running { run, .. } => Some(run),
        _ => None,
    };
    let asides = match asides(&reader, job, &runs, now_run) {
        Ok(a) => a,
        Err(e) => return report(ctx, &e),
    };
    print_history(
        ctx, job, &history, &runs, &asides, table, &tables, &checked, now,
    );
    let may_go = foreman_core::place::may_go(row.place, row.started);
    print_checks_way_on(ctx, job, &read, &steps, &history, latest.as_ref(), may_go);
    let state = pr.as_ref().map(|p| p.state.as_str());
    let press = needs_merge_press(&row.job.status, table, state);
    // 重試會直接合進去、你說過的話還有沒有 AI 照做的，或 AI 讀過、沒人分過的：指令不收（`store/apply.rs` 的 `words_left`）。
    let words = if table.is_some_and(|t| merges_next(&row.job.status, t, state)) {
        match reader.to_look_at(job) {
            Ok(w) => w,
            Err(e) => return report(ctx, &e),
        }
    } else {
        Vec::new()
    };
    print_talks(ctx, &reader, row, may_go, (press, &words), now);
    if let Err(e) = print_tidy(&reader, job) {
        return report(ctx, &e);
    }
    // 另一個 AI 查這次停下的原因：只印現在停著的這一次，按了重試、放棄之後就不印。
    if let Err(e) = print_checkup(&reader, row, table, state, now) {
        return report(ctx, &e);
    }
    let finished = matches!(row.place, Place::Done | Place::Dropped);
    if !row.started && !finished {
        let start = ctx.cmd(&format!("start {job} --seen {}", row.version));
        say(&format!("還沒按開始。要它動：{start}"));
    }
    0
}

/// 第一行：編號、標題、放在哪、停在哪、第幾版。`job takeover` 的第一行也是這句。
pub fn first_line(row: &JobRow, status: &str) -> String {
    format!(
        "工作 {}「{}」：{}，{status}（第 {} 版）",
        label(row.id, row.code.as_deref()),
        row.title,
        text::place_with_reason(row.place, row.dropped_reason.as_deref()),
        row.version
    )
}

/// 做完、取消的工作讀的那一層沒讀步驟表，這裡補讀；讀不回來的回原因，資料檔本身出錯才回錯。
pub fn finished_table(
    reader: &Reader,
    read: &crate::store::Readable,
) -> Result<(Option<Table>, Option<StoreError>), StoreError> {
    if read.table.is_some() {
        return Ok((None, None));
    }
    match reader.frozen(&read.row.fingerprint) {
        Ok(f) => Ok((Some(f.table), None)),
        Err(e @ (StoreError::BadSnapshot(_) | StoreError::NoSuchSnapshot(_))) => {
            Ok((None, Some(e)))
        }
        Err(e) => Err(e),
    }
}

/// AI 用過的每段對話：名字、編號、這件工作最後一次執行的帳號；停在「不過」「沒做完」的接著印重試指令，
/// 還沒做完也沒取消的最後印去哪裡跟這個 AI 說話（停在收尾的不印：AI 的格子都做完了）。
/// 沒有任何對話不印。對話紀錄或執行紀錄讀不懂只印一行原因，不影響前面的輸出與結束碼。
///
/// 不給在終端機接回對話的指令：那樣開的對話不經過控制程式，擋法管不到，用的又是使用者真的 GitHub 登入。
/// 停在合併那格、缺的只是你按〔合併〕（`press`），或你說過的話還有 `words` 句沒有 AI 照做：不印重試
/// （跑了還是停在同一個地方、或不收），改指到網頁按。
/// README 抄了最後那句，`tests/cli_job.rs` 會比對，改字要一起改。
fn print_talks(
    ctx: &Ctx,
    reader: &Reader,
    row: &JobRow,
    may_go: bool,
    (press, words): (bool, &[ToLook]),
    now: Millis,
) {
    let (job, status, version) = (row.id, &row.job.status, row.version);
    let talks = match read_talks(&runs_dir(&ctx.db), job) {
        Ok(t) => t,
        Err(e) => {
            say(&format!("AI 對話紀錄讀不懂：{e}"));
            return;
        }
    };
    if talks.is_empty() {
        return;
    }
    let runs = match reader.runs(job) {
        Ok(r) => r,
        Err(e) => {
            say(&format!("執行紀錄讀不到，帳號與能不能重試都不知道：{e}"));
            return;
        }
    };
    // 程式格的執行也開一列、不會有帳號：取最近一次記到帳號的那次；那次做到一半換過的，取最後換成的那個。
    let last = runs.iter().rev().find_map(|r: &RunRow| {
        account_switch::read(&run_dir(&runs_dir(&ctx.db), job, r.run))
            .pop()
            .map(|s| text::plain(&s.account))
            .or_else(|| r.account.clone())
    });
    let account = match last.as_deref() {
        // 那個帳號的用量與停用接在後面；讀不到帳號表只少那一段。
        Some(a) => {
            let row = reader
                .accounts()
                .ok()
                .and_then(|all| all.into_iter().find(|r| r.account == a));
            let release = ctx.account_cmd(&format!("release {a}"));
            text::account_line(a, row.as_ref(), now, &release)
        }
        None => "還沒記到帳號".to_string(),
    };
    let open_run = runs.iter().any(|r| r.ended_at.is_none());
    let wraps = matches!(
        status,
        Status::WaitingYou {
            why: Why::WrapUp,
            ..
        }
    );
    // 停在「不過」「沒做完」才有重試指令。
    let retry = matches!(
        status,
        Status::WaitingYou {
            why: Why::Failed { .. } | Why::Broken { .. },
            ..
        }
    )
    .then(|| ctx.cmd(&format!("retry {job} --seen {version}")));
    // 叫統籌工作的 AI 起來看，每次都是新的一段：只印最近那段，不然越叫越長、把上面的判斷推走。
    // 哪段最近照執行紀錄認：退回前面那格再叫時，格號比較小的才是最近的。
    let last = (runs.iter().rev())
        .map(|r| (r.step, r.entry))
        .find(|w| talks.keys().any(|n| wake_entry(n) == Some(*w)));
    let old = |name: &str| last.is_some() && wake_entry(name).is_some_and(|w| Some(w) != last);
    for (name, id) in talks.iter().filter(|(n, _)| !old(n)) {
        say(&format!("AI 對話 {name}：{}，{account}", shell_word(id)));
    }
    let older = talks.keys().filter(|n| old(n)).count();
    if older > 0 {
        say(&format!("另外 {older} 段是更早叫起來看的，不列"));
    }
    // 「沒做完」又不在本週（或沒按開始）的 `job retry` 不收，最後一行會叫人先按開始。
    let refused = !may_go
        && matches!(
            status,
            Status::WaitingYou {
                why: Why::Broken { .. },
                ..
            }
        );
    if let Some(retry) = retry.filter(|_| !open_run && !refused) {
        let unread = words.iter().filter(|w| !w.read).count();
        if unread > 0 {
            say(&format!(
                "要它往下走：你在〔對話〕說的話還有 {unread} 句沒有 AI 照做，到新首頁這件的面板看過再按"
            ));
        } else if !words.is_empty() {
            let (n, sort) = (words.len(), ctx.cmd(&format!("said {job}")));
            say(&format!(
                "要它往下走：你在〔對話〕說的話有 {n} 句沒有人看過談定了沒，到新首頁這件的面板看過再按，或在編輯器跑 {sort} 分好"
            ));
        } else if press {
            say("要它往下走：到新首頁這件的面板按〔合併〕");
        } else {
            say(&format!("要它再做一次，跑 {retry}"));
        }
    }
    // 停在收尾時 AI 的格子都做完了，跟它說話也沒有下一格會讀到。
    if !wraps && !matches!(status, Status::Done | Status::Cancelled) {
        say("要跟這個 AI 說話：新首頁那件的〔對話〕（輸入框會寫送出後怎樣）");
    }
}

/// 要等的每件現在怎樣（照給的順序）。那件讀不出來算還沒做完；不見了（只有繞過程式刪資料才會）也算還沒做完。
pub fn wait_states(reader: &Reader, ids: &[JobId]) -> Result<Vec<(JobId, Waited)>, StoreError> {
    ids.iter()
        .map(|id| {
            let w = match reader.job(*id)? {
                Some(Read::Ok(r)) => match r.row.job.status {
                    // 停在收尾的程式已經合併，不用等它談完（跟資料檔那層的 `waited_kind` 一樣）。
                    Status::Done
                    | Status::WaitingYou {
                        why: Why::WrapUp, ..
                    } => Waited::Done,
                    Status::Cancelled => Waited::Cancelled,
                    _ => Waited::NotYet,
                },
                Some(Read::Unreadable(_)) | None => Waited::NotYet,
            };
            Ok((*id, w))
        })
        .collect()
}

/// 讀不出來的工作：印存著的那幾欄與原因，歷史讀得到就照一般的格式印（格子只印序號）。結束碼 1。
fn unreadable(ctx: &Ctx, reader: &Reader, u: &Unreadable) -> u8 {
    say(&unreadable_line(u));
    unreadable_rest(ctx, reader, u)
}

/// 讀不出來的工作的第一行。
pub fn unreadable_line(u: &Unreadable) -> String {
    let place = text::stored_place(&u.place, u.dropped_reason.as_deref());
    format!(
        "工作 {}「{}」：{place}，讀不出來（第 {} 版）",
        label(u.id, u.code.as_deref()),
        u.title,
        u.version
    )
}

/// 第一行之後的那幾行。印得出來結束碼 1。
pub fn unreadable_rest(ctx: &Ctx, reader: &Reader, u: &Unreadable) -> u8 {
    if let Some(into) = u.merged_into {
        match merged_line(reader, into) {
            Ok(line) => say(&line),
            Err(e) => return report(ctx, &e),
        }
    }
    say(&format!("原因：{}", u.error));
    let now = super::now();
    // 讀不出狀態的照樣分得出子專案：只看專案、標題、挑過的。
    let sub = match reader.sub_of(u.id) {
        Ok(sub) => sub.map(|s| format!(" · {}", text::sub(&u.project, &s))),
        Err(e) => return report(ctx, &e),
    };
    say(&format!(
        "專案 {} · {}{} · 開於 {}",
        u.project,
        text::stream(u.stream.as_deref()),
        sub.unwrap_or_default(),
        text::ago(now, u.created_at)
    ));
    if let Some(from) = &u.moved_from {
        say(&text::moved_from(from));
    }
    match reader.history(u.id) {
        Ok(history) => {
            // 讀不出狀態也讀不出步驟表：不讀每次執行，沒有看卡住那種紀錄。
            let asides = match asides(reader, u.id, &[], None) {
                Ok(a) => a,
                Err(e) => return report(ctx, &e),
            };
            let (tables, checked) = (Switched::new(), BTreeMap::new());
            // 沒有步驟表、分不出哪格叫 AI，不印模型。
            print_history(
                ctx,
                u.id,
                &history,
                &[],
                &asides,
                None,
                &tables,
                &checked,
                now,
            );
        }
        Err(e) => return report(ctx, &e),
    }
    // 狀態讀不出來的工作也放得掉（收尾只靠 `jobs` 表直接存的欄位），收尾那行照印。
    if let Err(e) = print_tidy(reader, u.id) {
        return report(ctx, &e);
    }
    1
}

/// 插進歷史的：AI 被擋下的動作、派過的小幫手、另一個 AI 看有沒有卡住（`runs` 每次執行各讀一次；不用看了的不印）。
/// `now_run` 是工作現在在跑的那次執行，其他狀態 `None`。
fn asides(
    reader: &Reader,
    job: JobId,
    runs: &[RunRow],
    now_run: Option<u64>,
) -> Result<Vec<(Millis, Aside)>, StoreError> {
    let mut stalls = Vec::new();
    for r in runs {
        for row in reader.stall_checks(job, r.run)? {
            if let Some(shown) = stall::shown(&row) {
                stalls.push(StallItem {
                    step: Some(r.step),
                    live: now_run == Some(r.run),
                    row,
                    shown,
                });
            }
        }
    }
    Ok(text::asides(
        reader.denials(job)?,
        reader.helpers(job)?,
        stalls,
    ))
}

/// 放棄後收尾那一行（`text::tidy_line`）；沒排進過收尾不印。
fn print_tidy(reader: &Reader, job: JobId) -> Result<(), StoreError> {
    if let Some(line) = reader.tidy(job)?.as_ref().and_then(text::tidy_line) {
        say(&line);
    }
    Ok(())
}

/// 另一個 AI 查這次停下的原因（`Reader::checkup_at_stop`）；不是停在這次、只差按〔合併〕、略過的不印。
fn print_checkup(
    reader: &Reader,
    row: &JobRow,
    table: Option<&Table>,
    pr: Option<&str>,
    now: Millis,
) -> Result<(), StoreError> {
    if let Some(c) = reader.checkup_at_stop(row.id, &row.job.status, table, pr)? {
        text::checkup_lines(&c, now).iter().for_each(|l| say(l));
    }
    Ok(())
}

/// 被併進的那件。
fn merged_line(reader: &Reader, into: JobId) -> Result<String, StoreError> {
    Ok(format!("併進 → {}", titled(reader, into)?))
}

/// 「工作 N「標題」」，標題是現在的（讀不出來的那件也有標題）。
/// 「那件不在了」照理走不到（用到的兩欄都有外鍵），只有繞過程式關掉外鍵刪掉那件才會碰到，不另寫測試。
pub fn titled(reader: &Reader, id: JobId) -> Result<String, StoreError> {
    Ok(match reader.job(id)? {
        Some(Read::Ok(r)) => format!("工作 {id}「{}」", r.row.title),
        Some(Read::Unreadable(u)) => format!("工作 {id}「{}」", u.title),
        None => format!("工作 {id}（那件不在了）"),
    })
}

/// 這件在誰底下；是統籌工作、停在開著的那一格，再列底下有哪幾件。都沒有就不印。
fn print_family(ctx: &Ctx, reader: &Reader, row: &JobRow) -> Result<(), StoreError> {
    if let Some((parent, _)) = row.parent {
        let line = format!("在{}底下", titled(reader, parent)?);
        say(&line.replace(['\r', '\n'], " "));
    }
    match row.job.status {
        Status::WaitingChildren {
            run, open: true, ..
        } => print_under(ctx, reader, row.id, run),
        _ => Ok(()),
    }
}

/// 統籌工作這一批底下的每一件，一件一行。讀不出來的寫原因，其他件照印。
/// 「還沒結束」跟擋核准的同一種算法（`Reader::children`）。
fn print_under(ctx: &Ctx, reader: &Reader, job: JobId, run: u64) -> Result<(), StoreError> {
    let ids = reader.all_children(job, run)?;
    if ids.is_empty() {
        let under = label(job, reader.code(job)?.as_deref());
        let add = ctx.cmd(&format!(
            "new <步驟表> --project <專案> --title \"<標題>\" --under {under} --now"
        ));
        say(&format!("底下還沒有工作。要加：{add}"));
        return Ok(());
    }
    let open = reader.children(job, run)?.len();
    say(&format!(
        "底下的工作（{} 件，還沒結束 {open} 件）：",
        ids.len()
    ));
    let mut kids = Vec::new();
    for id in ids {
        kids.extend(reader.job(id)?);
    }
    let readable: Vec<_> = (kids.iter())
        .filter_map(|k| match k {
            Read::Ok(r) => Some(&**r),
            Read::Unreadable(_) => None,
        })
        .collect();
    let waiting = super::waiting(&ctx.db, reader, &readable);
    for kid in &kids {
        say(&match kid {
            Read::Ok(r) => {
                let row = &r.row;
                let at = text::where_at(
                    r,
                    waiting.get(&row.id),
                    &Steps::new(r.table.as_ref()),
                    super::now(),
                );
                // 被擱著的要跟正在走的分得出來；本週與已經結束的不加。
                let at = match row.place {
                    Place::ThisWeek | Place::Done | Place::Dropped => at,
                    p @ (Place::Undecided | Place::Later | Place::Paused) => {
                        format!("{}，{at}", text::place(p))
                    }
                };
                text::child_line(row.id, &at, &row.title)
            }
            Read::Unreadable(u) => {
                text::child_line(u.id, &format!("讀不出來：{}", u.error), &u.title)
            }
        });
    }
    Ok(())
}

/// 換過版的工作，歷史裡每一份表：指紋 → （讀回的表，「demo-gates 表第 2 版」）。沒換過是空的。
/// 讀不回來的那份不放表（格子只印序號），照樣有名字。
type Switched = BTreeMap<String, (Option<Table>, String)>;

fn switched_tables(reader: &Reader, history: &[HistoryRow]) -> Result<Switched, StoreError> {
    let mut out = Switched::new();
    for h in history {
        let Note::TableSwitched { from, to, .. } = &h.note else {
            continue;
        };
        for fp in [from, to] {
            if out.contains_key(fp) {
                continue;
            }
            let table = reader.frozen(fp).ok().map(|f| f.table);
            let label = match reader.version_of(fp)? {
                Some((name, v)) => format!("{name} 表第 {v} 版"),
                None => "沒登記的版本".to_string(),
            };
            out.insert(fp.clone(), (table, label));
        }
    }
    Ok(out)
}

/// 歷史裡「過了」那幾次執行在本機跑的檢查：執行編號 → 「共 N 個，過 x、跳過 y；不穩 k 個：…」。沒跑檢查的不放。
fn passed_checks(
    reader: &Reader,
    job: JobId,
    history: &[HistoryRow],
) -> Result<BTreeMap<u64, String>, StoreError> {
    let mut out = BTreeMap::new();
    for h in history {
        let Note::Passed { run, .. } = h.note else {
            continue;
        };
        if let Some((total, red, skipped, flaky)) = reader.checks_of_run(job, run)? {
            out.insert(run, text::checks_counts(total, &red, &skipped, &flaky));
        }
    }
    Ok(out)
}

/// 停在跑檢查那格「沒做完」時，照現在的版本號印兩種往下走的指令：看過了、這次放行（再試）；
/// 那格寫了退回到哪時多印送回去給 AI 修。退回次數用完停在「不過」的不印（它收不了送回去修）。
fn print_checks_way_on(
    ctx: &Ctx,
    job: JobId,
    read: &crate::store::Readable,
    steps: &Steps,
    history: &[HistoryRow],
    latest: Option<&crate::store::snap::CheckRow>,
    may_go: bool,
) {
    let row = &read.row;
    let Status::WaitingYou {
        step,
        why: Why::Broken { .. },
        ..
    } = row.job.status
    else {
        return;
    };
    let is_checks = read.table.as_ref().is_some_and(|t| {
        t.steps.get(step).is_some_and(|s| {
            matches!(&s.body, foreman_core::table::Body::Program { action, .. } if action == RUN_CHECKS)
        })
    });
    if !is_checks {
        return;
    }
    let v = row.version;
    // 只有檢查本身判停下（那一次的檢查結果是 stopped）的再試才是放行；斷線、找不到腳本、工人不見這類停下，
    // 再試只是同一格重跑，不清之前的不穩（判法同 `Reader::flaky_seen`）。
    let last_in = history.iter().rev().find_map(|h| match h.note {
        Note::Entered { step: s, run, .. } if s == step => Some(run),
        _ => None,
    });
    let judged_stop = latest.is_some_and(|c| {
        c.place == "local"
            && c.outcome.as_deref() == Some("stopped")
            && u64::try_from(c.run).ok() == last_in
    });
    let retry = ctx.cmd(&format!("retry {job} --seen {v}"));
    // 暫停中（或還沒按開始）再試不收，照貼會被拒：不印，最後一行會叫人先按〔開始〕。
    if may_go {
        say(&if judged_stop {
            format!("看過了、這次放行（之前的不穩從頭數）：{retry}")
        } else {
            format!("這一格再跑一次（之前的不穩照算）：{retry}")
        });
    }
    if let Some(to) = super::act::send_back_to(read, step) {
        say(&format!(
            "送回去給 AI 修（退到{}，那句話帶給 AI）：{}",
            steps.name(to),
            ctx.cmd(&format!(
                "retry {job} --seen {v} --send-back \"<要 AI 做什麼>\""
            ))
        ));
    }
}

/// 歷史從第一筆換版的 `from` 那份表開始印（沒換過就是工作現在那份），遇到換版換成 `to` 那份。
/// `runs` 是這件工作每次執行的列，「開始做」那行接上那次實際用的模型，做到一半換過帳號的再接換成哪個。
/// `asides` 是 AI 被擋下的動作與派過的小幫手，照時間插在中間、沒有序號（不是工作往下走的一步）：同一時間歷史先印；
/// 比最後一筆歷史晚的（正在跑的那一格）印在結尾。
#[allow(clippy::too_many_arguments)]
fn print_history(
    ctx: &Ctx,
    job: JobId,
    history: &[HistoryRow],
    runs: &[RunRow],
    asides: &[(Millis, Aside)],
    current: Option<&Table>,
    tables: &Switched,
    checked: &BTreeMap<u64, String>,
    now: Millis,
) {
    if history.is_empty() && asides.is_empty() {
        say("歷史：還沒有");
        return;
    }
    let labels = tables
        .iter()
        .map(|(fp, (_, label))| (fp.clone(), label.clone()))
        .collect();
    let first = history.iter().find_map(|h| match &h.note {
        Note::TableSwitched { from, .. } => Some(tables.get(from).and_then(|(t, _)| t.as_ref())),
        _ => None,
    });
    let mut steps = Steps::with_labels(first.unwrap_or(current), labels);
    // 有哪一種才說明哪一種：都沒有的工作，印出來跟沒有這兩樣之前一樣。
    let mut about = String::new();
    if asides.iter().any(|(_, a)| matches!(a, Aside::Denied(_))) {
        about.push_str("；「擋下」是 AI 的動作沒被執行");
    }
    if asides.iter().any(|(_, a)| matches!(a, Aside::Helper(_))) {
        about.push_str("；「小幫手」是 AI 另外叫來幫忙的 AI");
    }
    if asides.iter().any(|(_, a)| matches!(a, Aside::Stall(_))) {
        about.push_str("；「看卡住」是另一個 AI 看這一步有沒有卡住");
    }
    say(&format!("歷史（誰按的：指令／網頁／程式{about}）："));
    // 第一行接時間與是哪種紀錄，第二行起縮排對齊（三種紀錄共用這份版面）。
    let lines_of = |at: Millis, who: &str, lines: &[String]| {
        let mut lines = lines.iter();
        if let Some(first) = lines.next() {
            say(&format!(
                "{:>4}  {}  {who}  {first}",
                "",
                text::ago(now, at)
            ));
        }
        lines.for_each(|l| say(&format!("{:22}{l}", "")));
    };
    let print_aside = |at: Millis, item: &Aside, steps: &Steps| match item {
        Aside::Helper(row) => lines_of(at, "小幫手", &text::helper_lines(row, steps, now)),
        Aside::Denied(DeniedItem::One(row)) => {
            lines_of(at, "擋下", &text::denied_lines(row, steps))
        }
        Aside::Stall(item) => lines_of(at, "看卡住", &text::stall_lines(item, steps, now)),
        Aside::Denied(DeniedItem::More { run, left }) => {
            let asks = run_dir(&runs_dir(&ctx.db), job, *run).join(ASKS_FILE);
            say(&format!(
                "{:>4}  執行編號 {run} 另外還擋了 {left} 筆，全部在 {}",
                "",
                asks.display()
            ));
        }
    };
    let mut asides = asides.iter().peekable();
    for h in history {
        while let Some((at, item)) = asides.next_if(|(at, _)| *at < h.at) {
            print_aside(*at, item, &steps);
        }
        if let Note::TableSwitched { to, .. } = &h.note {
            steps.switch_to(tables.get(to).and_then(|(t, _)| t.as_ref()));
        }
        let mut line = text::note(&h.note, &steps);
        if let Note::Passed { run, .. } = h.note
            && let Some(counts) = checked.get(&run)
        {
            line.push_str(&format!("：{counts}"));
        }
        if let Note::Entered { step, run, .. } = h.note {
            let row = runs.iter().find(|r| r.run == run);
            line.push_str(&text::model_tail(steps.is_ai(step), row));
            let switched = account_switch::read(&run_dir(&runs_dir(&ctx.db), job, run));
            line.push_str(&text::switched_tail(row, &switched, now));
        }
        say(&format!(
            "{:>4}  {}  {}  {line}",
            h.seq,
            text::ago(now, h.at),
            text::actor(&h.actor),
        ));
        for l in text::brief_lines(&h.note) {
            say(&format!("          {l}"));
        }
    }
    for (at, item) in asides {
        print_aside(*at, item, &steps);
    }
}

/// 「步驟表 X」後面接的版本：表名發布過才印——現行版、試用版、舊版（附現行是第幾版）、沒登記的版本
/// （發布之前就開的、或用沒發布的內容開的）。表名沒發布過印空字串，跟以前一樣。
fn table_version(reader: &Reader, name: &str, fingerprint: &str) -> Result<String, StoreError> {
    let Some((current, trial)) = reader.table_state(name)? else {
        return Ok(String::new());
    };
    let version = reader
        .version_of(fingerprint)?
        .filter(|(n, _)| n == name)
        .map(|(_, v)| v);
    Ok(match version {
        Some(v) if v == current => format!(" 表第 {v} 版（現行版）"),
        Some(v) if Some(v) == trial => format!(" 表第 {v} 版（試用版）"),
        Some(v) => format!(" 表第 {v} 版（現行是第 {current} 版）"),
        None => format!("（沒登記的版本；現行是第 {current} 版）"),
    })
}

/// 「以後怎麼防」答了什麼：寫進「避免再犯」的哪幾筆、答「沒有」的理由、排除掉的事；結束了還沒答的寫走到哪。
/// 還沒走到要答的時候，一行都不印。
fn prevent_lines(reader: &Reader, job: JobId) -> Result<Vec<String>, StoreError> {
    let plain = text::plain;
    let mut lines = Vec::new();
    if let Some(answer) = reader.prevent_answer(job)? {
        let why = answer.none_why.as_deref().map(plain);
        match (answer.how.as_str(), why, answer.with_job) {
            ("with", _, Some(with)) => {
                let with = label(with, reader.code(with)?.as_deref());
                lines.push(format!("以後怎麼防：跟工作 {with} 一起答了，看那一件"));
            }
            ("waived", ..) => lines.push("以後怎麼防：使用者說不用補答".to_string()),
            (_, Some(why), _) => lines.push(format!("以後怎麼防：沒有要防的：{why}")),
            _ => {}
        }
        for item in reader.prevent_items()? {
            if item
                .seen
                .iter()
                .any(|s| s.job.as_ref().is_some_and(|(id, _)| *id == job))
            {
                lines.push(format!(
                    "以後怎麼防：避免再犯第 {} 筆「{}」",
                    item.id,
                    plain(&item.title)
                ));
            }
        }
        for (what, why) in &answer.passed_over {
            lines.push(format!("  不用防的：{}：{}", plain(what), plain(why)));
        }
    }
    if let Some(owed) = reader.prevent_owed()?.into_iter().find(|o| o.job == job) {
        let name = |job: JobId| reader.code(job).map(|code| label(job, code.as_deref()));
        let with = owed.with_job.map(name).transpose()?;
        let ask = owed.ask_job.map(name).transpose()?;
        let state = match (owed.state.as_str(), with, ask) {
            ("with", Some(with), _) => format!("等工作 {with} 一起答"),
            ("running", _, Some(ask)) => format!("背景在補問：工作 {ask}"),
            ("failed", ..) => format!(
                "背景補不到，等使用者決定再補一次還是不用補：{}",
                owed.why.as_deref().map(plain).unwrap_or_default()
            ),
            _ => "排著，背景會補問".to_string(),
        };
        lines.push(format!("以後怎麼防：還沒答到（{state}）"));
    }
    Ok(lines)
}

/// 談定的事那一行（`settled::brief`）：沒有分成「定了」的不印。全文太長，只放件數與去哪看。
fn settled_brief(
    ctx: &Ctx,
    reader: &Reader,
    job: i64,
    name: &str,
) -> Result<Option<String>, StoreError> {
    let has = reader.sorted(job)?.iter().any(|e| e.kind == SETTLED);
    if !has {
        return Ok(None);
    }
    let view = reader.settled_of(job)?;
    Ok(Some(super::settled::brief(&view, name, |rest| {
        ctx.cmd(rest)
    })))
}
