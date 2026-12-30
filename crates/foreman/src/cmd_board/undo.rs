//! 把搬進來的整批退掉：搬來之後沒動過的都放棄，動過的留著、列出來。退的是歷次搬進來的全部，不只最近一次。
//! 先印會退哪幾件與碼，帶了碼才退。只收你本人（放棄歸 `Kind::Authority`）。
//! 舊看板不改；退掉的（原因是 `UNDONE`）當成沒搬過，可以再搬。

use super::{Args, UNDONE, not_done};
use crate::cmd_job::{self, Ctx, open_reader, report};
use crate::cmd_table::say;
use crate::exit::OK;
use crate::inbox::door::Door;
use crate::store::read::Reader;
use crate::store::{Actor, By, JobId, JobRow, Move, MoveAct, Read, StoreError, Words};
use foreman_core::decide::Status;
use foreman_core::place::Place;
use foreman_core::snapshot;
use std::collections::BTreeSet;

/// 會退的（編號、版本號）、不退的（編號、為什麼），與留下來卻在等會被退掉的（編號、等哪幾件）。
#[derive(Default)]
struct Found {
    go: Vec<(JobId, i64)>,
    stay: Vec<(JobId, &'static str)>,
    left: Vec<(JobId, Vec<JobId>)>,
}

/// 整批退掉的指令，給人照抄。
pub fn command(ctx: &Ctx, code: Option<&str>) -> String {
    let none = Args {
        dir: None,
        no_repo: None,
        keep: BTreeSet::new(),
        code: None,
        db: None,
    };
    super::again(ctx, &none, "undo", code)
}

pub fn run(ctx: &Ctx, given: Option<&str>) -> u8 {
    let found = open_reader(&ctx.db).and_then(|r| match r {
        Some(r) => find(&r),
        None => Ok(Found::default()),
    });
    let found = match found {
        Ok(f) => f,
        Err(e) => return report(ctx, &e),
    };
    // 印的是會退哪幾件、碼也從這幾件的版本號算：看過之後誰動了，碼就對不上。
    let print = snapshot::fingerprint(format!("{:?}", found.go).as_bytes());
    let code = &print[..8];
    if given != Some(code) {
        list(&found);
        if found.go.is_empty() {
            return OK;
        }
        say(&format!("照這樣退：{}", command(ctx, Some(code))));
        return not_done(match given {
            Some(_) => "沒有退：這串碼跟現在的對不上（看過之後又變了，或是抄錯）。",
            None => "還沒退：看過沒問題，再下上面那句。",
        });
    }
    let door = match Door::open(&ctx.db, cmd_job::clock()) {
        Ok(d) => d,
        Err(e) => return report(ctx, &e),
    };
    // 編號大的先：先放棄被等的那件，等它的會停下來問人。
    let mut done = 0;
    for (job, seen) in found.go.iter().rev() {
        if let Err(e) = drop_one(&door, *job, *seen) {
            let code = report(ctx, &e);
            say(&format!(
                "退到工作 {job} 停下，已經退掉 {done} 件。剩下的先看一次再退：{}",
                command(ctx, None)
            ));
            return code;
        }
        done += 1;
    }
    say(&format!(
        "退掉了 {done} 件：{}。舊看板沒有動過，可以再搬一次",
        ids(found.go.iter().map(|(job, _)| *job))
    ));
    OK
}

fn drop_one(door: &Door, job: JobId, seen: i64) -> Result<(), StoreError> {
    let reason = Words::new(UNDONE).ok_or(StoreError::Db("放棄原因是空的".to_string()))?;
    door.move_job(MoveAct {
        job,
        mv: Move::Drop { reason },
        actor: Actor::Cli { seen },
        grasp: None,
    })
    .map(drop)
}

fn ids(jobs: impl Iterator<Item = JobId>) -> String {
    let all: Vec<String> = jobs.map(|j| j.to_string()).collect();
    format!("工作 {}", all.join("、"))
}

fn list(found: &Found) {
    if found.go.is_empty() {
        say("沒有可以退的");
    } else {
        let jobs = found.go.iter().map(|(job, _)| *job);
        say(&format!("會退 {} 件：{}", found.go.len(), ids(jobs)));
    }
    if !found.stay.is_empty() {
        say(&format!("不退 {} 件：", found.stay.len()));
        for (job, why) in &found.stay {
            say(&format!("  工作 {job}（{why}）"));
        }
    }
    for (job, on) in &found.left {
        let on = ids(on.iter().copied());
        say(&format!("工作 {job} 在等{on}：退掉後它會停下問你"));
    }
}

/// 這支程式搬進來、還沒結束的，分成退與不退；留下來的（含使用者自己開的）有誰在等會被退掉的，也找出來。
fn find(reader: &Reader) -> Result<Found, StoreError> {
    let mut out = Found::default();
    let mut waiting: Vec<(JobId, Vec<JobId>)> = Vec::new();
    for read in reader.jobs()? {
        match read {
            Read::Ok(r) => {
                let row = &r.row;
                let ended = matches!(row.job.status, Status::Done | Status::Cancelled);
                if ended || row.place == Place::Dropped {
                    continue;
                }
                let ours = crate::store::is_ours(row.moved_from.as_deref(), row.about.as_deref());
                if ours && untouched(reader, row)? {
                    out.go.push((row.id, row.version));
                    continue;
                }
                if ours {
                    out.stay.push((row.id, "搬進來之後動過"));
                }
                waiting.push((row.id, row.waits.clone()));
            }
            Read::Unreadable(u) => {
                let ours = crate::store::is_ours(u.moved_from.as_deref(), u.about.as_deref());
                if ours && Place::parse(&u.place) != Some(Place::Dropped) {
                    out.stay.push((u.id, "讀不出來，要退就自己放棄它"));
                }
            }
        }
    }
    for (job, mut on) in waiting {
        on.retain(|on| out.go.iter().any(|(go, _)| go == on));
        if !on.is_empty() {
            out.left.push((job, on));
        }
    }
    Ok(out)
}

/// 搬進來之後沒動過：版本號還是搬完那一刻的（改去處、改標題、按開始、勾授權、跑任何一格都會加一），
/// 沒有一筆歷史是網頁按的（開好還沒移就斷掉、使用者自己移走的，版本號剛好一樣），也沒有留過話（不加版本號）。
fn untouched(reader: &Reader, row: &JobRow) -> Result<bool, StoreError> {
    // 有日期的一次寫完；其他的開好再移一次，移之前就斷掉的停在第 1 版。
    let fresh = if row.not_before.is_some() { 1 } else { 2 };
    if row.version > fresh {
        return Ok(false);
    }
    let web = By::Web.as_str();
    let by_web = reader.history(row.id)?.iter().any(|h| h.actor == web);
    Ok(!by_web && reader.chat_of(row.id)?.is_empty())
}
