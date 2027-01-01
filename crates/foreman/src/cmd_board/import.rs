//! 照看過的那張表搬：一件一件開，不是整批一次寫（那要改存資料的格式）。
//! 半路斷掉就只搬了前面幾件，同一句再下一次會接著搬：開好還沒移的只補移動，搬好的不再開。
//! 不自動重試；送出後沒等到回覆的，再下一次會先看資料檔裡有沒有那件，不會開出第二件。

use super::plan::{Dep, Known, Moved, Plan, Put, Row};
use super::{Args, again, moved_lines, not_done, print_plan};
use crate::cmd_job::{self, Ctx, code, report};
use crate::cmd_table::say;
use crate::engine::program::github::issue::opens_pr;
use crate::exit::OK;
use crate::inbox::door::Door;
use crate::store::risk::RISK;
use crate::store::{
    Actor, Brief, By, JobId, Move, MoveAct, NewJob, Opening, Shelf, StoreError, Words,
};
use std::collections::BTreeMap;

/// 給人看計畫的那關要這句：搬來的一律當高風險。
const RISK_WHY: &str = "從舊看板整批搬來，沒有逐件判過風險，一律先當高風險";

pub fn run(ctx: &Ctx, args: &Args, plan: &Plan, known: &Known) -> u8 {
    let why = match args.code.as_deref() {
        Some(c) if c == plan.code => None,
        Some(_) => {
            Some("沒有搬：這串碼跟現在的表對不上（看過之後看板又變了，或是抄錯），上面是現在的表。")
        }
        None => Some("沒有搬：先看過上面這張表，再帶它的碼下一次。"),
    };
    if let Some(why) = why {
        print_plan(ctx, args, plan);
        return not_done(why);
    }
    let todo: Vec<&Row> = plan.rows.iter().filter(|r| r.todo()).collect();
    if todo.is_empty() {
        // 使用者自己開的不算：底下的對照也不印它。
        let ours = plan.rows.iter().filter(|r| r.was.is_some_and(|m| m.ours));
        say(&format!("沒有新的要搬：{} 件之前搬過了", ours.count()));
        return print_all(ctx, OK);
    }
    let door = match Door::open(&ctx.db, cmd_job::clock()) {
        Ok(d) => d,
        Err(e) => return report(ctx, &e),
    };
    let mut jobs: BTreeMap<&str, JobId> = BTreeMap::new();
    let mut stopped = None;
    for r in &todo {
        match one(&door, r, known, &jobs) {
            Ok(job) => {
                jobs.insert(&r.id, job);
            }
            Err(e) => {
                stopped = Some((r, e));
                break;
            }
        }
    }
    // 先放掉寫入的那一支再讀回（同 `cmd_job/new.rs`）。
    drop(door);
    let Some((r, e)) = stopped else {
        let code = print_all(ctx, OK);
        say(&format!(
            "搬好了 {} 件，沒有一件現在就開始。整批退掉：{}",
            jobs.len(),
            super::undo::command(ctx, None)
        ));
        return code;
    };
    // 開工作沒等到回覆時，`report` 會叫人先找再開：這裡再下一次就會自己找，不印那句。
    let code = match &e {
        StoreError::NoReply { .. } => {
            eprintln!("出錯：{e}");
            code(&e)
        }
        _ => report(ctx, &e),
    };
    say(&format!(
        "停在 {}（{}），這次搬好 {} 件。再下一次會接著搬：{}",
        r.id,
        r.title,
        jobs.len(),
        again(ctx, args, "import", Some(&plan.code))
    ));
    print_all(ctx, code)
}

/// 印歷次搬過的整份對照，回 `code`；讀不出來就回那個錯的結束碼。
fn print_all(ctx: &Ctx, code: u8) -> u8 {
    match moved_lines(ctx) {
        Ok(lines) => {
            lines.iter().for_each(|l| say(l));
            code
        }
        Err(e) => report(ctx, &e),
    }
}

/// 搬一件：開出來，再移到該放的地方。有日期的一次寫完（本週、記成按過開始、到那時才真的開始）。
fn one(
    door: &Door,
    r: &Row,
    known: &Known,
    jobs: &BTreeMap<&str, JobId>,
) -> Result<JobId, StoreError> {
    let job = match r.was {
        Some(Moved { job, .. }) => job,
        None => door.open_job(new_job(r, known, jobs)?)?,
    };
    let shelf = match (r.put, r.was) {
        (Put::Shelf(shelf), _) => Some(shelf),
        (Put::At(_), None) => None,
        // 開到一半斷掉之後看板才寫上日期：開好的那件補不了日期，放本週等人按。
        (Put::At(_), Some(_)) => Some(Shelf::ThisWeek),
    };
    if let Some(shelf) = shelf {
        door.move_job(MoveAct {
            job,
            mv: Move::To(shelf),
            actor: Actor::Cli { seen: 1 },
            grasp: None,
        })?;
    }
    Ok(job)
}

fn new_job(r: &Row, known: &Known, jobs: &BTreeMap<&str, JobId>) -> Result<NewJob, StoreError> {
    // 兩個都是排表時查過的；對不上是程式寫錯，停下講清楚，不猜。
    let lost = |what: &str| StoreError::Db(format!("搬 {} 時找不到{what}", r.id));
    let (snapshot, frozen) = known.tables.get(r.table).ok_or_else(|| lost("步驟表"))?;
    let after = r.after.iter().map(|d| match d {
        Dep::Job(job) => Ok(*job),
        Dep::Row(old) => (jobs.get(old.as_str()).copied()).ok_or_else(|| lost("要等的那件")),
    });
    let (opening, not_before) = match r.put {
        Put::At(at) => (Opening::StartNow, Some(at)),
        Put::Shelf(_) => (Opening::Undecided, None),
    };
    // 跟 `job new --issue` 同一個規矩：這件會開 PR 才記，不然 `job show` 會說合併後自動關，卻不會有 PR。
    let project = known.projects.get(&r.project).map(|(p, _)| p);
    let issue = (r.issue).filter(|n| *n > 0 && opens_pr(&frozen.table, project));
    let risky = frozen.table.facts.contains_key(RISK);
    Ok(NewJob {
        project: r.project.clone(),
        title: r.title.clone(),
        snapshot: snapshot.clone(),
        given: r.given.clone(),
        after: after.collect::<Result<_, _>>()?,
        not_before,
        moved_from: Words::new(&r.id),
        opening,
        stream: r.stream.as_deref().and_then(Words::new),
        by: By::Cli,
        brief: Brief {
            purpose: None,
            about: Words::new(&r.about),
            risk_why: Words::new(RISK_WHY).filter(|_| risky),
            issue,
            know: None,
            depth: None,
            work_type: r.work_type.map(str::to_string),
            came_from: None,
            // 舊看板沒有子專案：照標題現算。
            sub: None,
            due: None,
        },
    })
}
