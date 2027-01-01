//! `foreman job start／approve／reject <編號> --seen <版本號>`：叫一件工作開始走、在關卡上核准或退回。
//! `foreman job retry <編號> --seen <版本號>`：停在不過或沒做完時再試。
//! `foreman job give <編號> --seen <版本號> 名字=值`：停在缺資料時補上那一筆。
//! `foreman job drop <編號> --seen <版本號> --reason <原因>`：放棄一件工作。
//! `foreman job switch <編號> --seen <版本號> --to <版號> [--back-to <格子名>] --why <原因>`：換到步驟表另一版；
//! `foreman job switch-back <編號> --seen <版本號> --why <原因>`：把最後那次換版原樣換回（規則在資料檔那層）。
//! `foreman job attach <編號> --under <統籌工作編號> --seen <版本號> --why <原因>`：收到統籌工作底下（規則在 `store/attach.rs`）。
//! `foreman job detach <編號> --seen <版本號> --why <原因>`：從統籌工作底下拿出來（規則在 `store/rearrange.rs`）。
//! `foreman job wait <編號> --seen <版本號> [--after <編號>]… [--not-after <編號>]… --why <原因>`：還沒開始的改要等誰
//! （規則同一個檔）。
//!
//! 刻意這樣，改之前先讀：
//! - 人下的指令一定帶他看到的版本號（`--seen`，`job show` 印的「第幾版」）。送出用的版本號只來自
//!   「讀出來給人看的那一列」或「這個指令上一筆自己寫完的結果」，`send`、`send_event` 裡不重讀——送出前再讀一次
//!   永遠對得上，等於沒比。真正擋寫入的是 `store/apply.rs` 裡 UPDATE 的條件；這裡先比一次只是省得為
//!   一個註定被擋的寫入搶鎖。
//! - 工作不在本週時先替它移到本週再開始：兩筆寫入。控制程式開著時兩筆各從通道送一次，中間巡查可能插進來
//!   寫別件；這件沒按過開始，巡查不會動它，真被別人改了第二筆會回版本對不上。
//!   第二筆失敗（讀不回表、資料檔出錯）時已經移到本週、還沒開始，照實印出來，不自動補做。
//! - 寫入走 `inbox::door::Door`：拿得到寫入權自己寫，拿不到（控制程式開著）交給控制程式寫，挑字的程式同一份。
//! - 什麼狀態收核准、退回、再試、補資料只由照表算下一步的那段（`foreman_core::decide`）與資料檔那層
//!   （不在本週或沒按過開始時不准叫 AI）判斷，這裡不另寫一份；被拒時印讀出來那一列的狀態（拒的時候
//!   什麼都沒寫，那就是現在的狀態）。統籌工作的核准另外重查底下那幾件來挑字（`refused_under`）：
//!   它們自己結束不會動到統籌工作那一列。再試、補資料收下但工作還不會動、或因為不在本週被拒時，只照讀到的
//!   去處挑一句告訴人下一步（`not_going`、`fail_back_to` 是照表那段與 `place::may_go` 的第二份說法，
//!   只拿來挑字）。
//! - 停在合併那關、有 PR 的，`approve` 不收（資料檔那層回 `MergeOnWeb`）：指令帶不了「你看到的是 PR 哪一版」，
//!   合併只在網頁按。這裡不另外擋。
//! - `drop` 不照 `start` 先擋讀不出來的工作：放棄要讓步驟表存壞的工作也清得掉（資料檔那層不讀表）。
//!   存的狀態讀不回來的由資料檔那層回 `BadState`。

use super::text::{self, Steps};
use super::{Ctx, new, no_db, open_reader, report, show};
use crate::cmd_table::say;
use crate::engine::program::github::fix_from_merge;
use crate::inbox::door::Door;
use crate::store::codes::label;
use crate::store::risk;
use crate::store::{
    Act, Actor, Applied, By, JobId, JobRow, LookAct, Move, MoveAct, Read, Readable, Rearrange,
    RearrangeAct, SeenWrite, Shelf, StoreError, SwitchAct, SwitchBack, SwitchHow, Words,
};
use foreman_core::decide::{Event, Refusal, Status, Why, locks_criteria};
use foreman_core::place::{self, Place};
use foreman_core::start::Waited;
use foreman_core::table::Body;

/// 用指令送一次移動或開始。`seen` 由呼叫的一方給：讀給人看的那一列，或這個指令上一筆自己寫完的結果。
pub fn send(door: &Door, job: JobId, seen: i64, mv: Move) -> Result<Applied, StoreError> {
    door.move_job(MoveAct {
        job,
        mv,
        actor: Actor::Cli { seen },
        grasp: None,
    })
}

/// 用指令送一件事（再試、補資料這類；核准、退回走 `gate`）。`seen` 的規矩跟 `send` 一樣。
pub fn send_event(door: &Door, job: JobId, seen: i64, event: Event) -> Result<Applied, StoreError> {
    door.apply(Act::new(job, event, Actor::Cli { seen }))
}

/// 讀出給人看的那一列；讀不出來、不存在、資料檔出錯時已經印好話，回結束碼。
pub(super) fn read_row(ctx: &Ctx, job: JobId) -> Result<Readable, u8> {
    let reader = match open_reader(&ctx.db) {
        Ok(Some(r)) => r,
        Ok(None) => return Err(no_db(job)),
        Err(e) => return Err(report(ctx, &e)),
    };
    match reader.job(job) {
        Ok(Some(Read::Ok(read))) => Ok(*read),
        // 讀不出來的工作送什麼都會被拒絕，先照實說原因，不搶鎖。
        Ok(Some(Read::Unreadable(u))) => Err(report(ctx, &u.error)),
        Ok(None) => Err(report(ctx, &StoreError::NoSuchJob(job))),
        Err(e) => Err(report(ctx, &e)),
    }
}

pub fn start(ctx: &Ctx, job: JobId, seen: i64) -> u8 {
    let read = match read_row(ctx, job) {
        Ok(read) => read,
        Err(code) => return code,
    };
    let row = read.row;
    let name = label(job, row.code.as_deref());
    let steps = Steps::new(read.table.as_ref());
    // 先看是不是已經結束，再看是不是已經開始：做完的工作去處還是本週、按過開始。
    let over = match row.job.status {
        Status::Done => Some("已經走完了"),
        Status::Cancelled => Some("已經取消了"),
        _ => None,
    };
    let started = row.place == Place::ThisWeek && row.started;
    let pressed = if row.job.status == Status::Pending {
        "已經按過開始，在等要等的"
    } else {
        "已經開始了"
    };
    if let Some(over) = over.or(started.then_some(pressed)) {
        say(&format!(
            "沒有照做：工作 {name} {over}（第 {} 版）",
            row.version
        ));
        return 1;
    }
    if seen != row.version {
        let current = row.version;
        return report(ctx, &StoreError::Stale { job, current, seen });
    }
    let door = match Door::open(&ctx.db, super::clock()) {
        Ok(d) => d,
        Err(e) => return report(ctx, &e),
    };
    let mut seen = seen;
    let moved = row.place != Place::ThisWeek;
    if moved {
        match send(&door, job, seen, Move::To(Shelf::ThisWeek)) {
            Ok(applied) => seen = applied.version,
            Err(e) => return report(ctx, &e),
        }
    }
    match send(&door, job, seen, Move::Start) {
        // 還要等：只記了按過開始，巡查等到了再開始（要等的有被取消的，下一輪停下等你）。
        Ok(applied) if applied.job.status == Status::Pending => {
            let how = if moved { "移到本週，" } else { "" };
            let waits = match open_reader(&ctx.db).and_then(|r| match r {
                Some(r) => show::wait_states(&r, &row.waits),
                None => Ok(Vec::new()),
            }) {
                Ok(w) => w,
                Err(e) => return report(ctx, &e),
            };
            let cancelled = waits
                .iter()
                .filter(|(_, w)| *w == Waited::Cancelled)
                .count();
            let what = if cancelled > 0 {
                format!("要等的工作有 {cancelled} 件被取消，下一輪會停下等你")
            } else {
                "要等的還沒好，好了會自己開始".to_string()
            };
            say(&format!(
                "按過開始了：工作 {name} {how}{what}（第 {} 版）",
                applied.version
            ));
            0
        }
        Ok(applied) => {
            let how = if moved { "移到本週，" } else { "" };
            say(&format!(
                "開始了：工作 {name} {how}現在{}（第 {} 版）",
                now_at(ctx, job, &applied, &steps),
                applied.version
            ));
            0
        }
        Err(e) => {
            if moved {
                say(&format!(
                    "工作 {name} 移到本週了（第 {seen} 版），但開始沒成功："
                ));
            }
            report(ctx, &e)
        }
    }
}

/// 在關卡上核准。
pub fn approve(ctx: &Ctx, job: JobId, seen: i64) -> u8 {
    gate(ctx, job, seen, None)
}

/// 在關卡上退回，`note` 是原因。
pub fn reject(ctx: &Ctx, job: JobId, seen: i64, note: &Words) -> u8 {
    gate(ctx, job, seen, Some(note))
}

/// 核准（`note` 是 `None`）或退回共用的一段：讀出那一列 → 比版本號 → 送 → 照結果印。
fn gate(ctx: &Ctx, job: JobId, seen: i64, note: Option<&Words>) -> u8 {
    let (read, run) = match checked_row(ctx, job, seen) {
        Ok(pair) => pair,
        Err(code) => return code,
    };
    let row = &read.row;
    let name = label(job, row.code.as_deref());
    let steps = Steps::new(read.table.as_ref());
    let (what, event) = match note {
        None => ("核准", Event::Approve { run }),
        Some(n) => (
            "退回",
            Event::Reject {
                run,
                note: n.as_str().to_string(),
            },
        ),
    };
    // 改版工作停在「先看 AI 怎麼判」那關時編輯器裡的 AI 也收；讀不到當不是（只收你本人）。
    let look = open_reader(&ctx.db)
        .and_then(|r| r.map_or(Ok(false), |r| r.at_upgrade_look(&read)))
        .unwrap_or(false);
    let door = match Door::open(&ctx.db, super::clock()) {
        Ok(d) => d,
        Err(e) => return report(ctx, &e),
    };
    let act = Act::new(job, event, Actor::Cli { seen });
    let applied = match door.apply_at_gate(act, look) {
        Ok(applied) => applied,
        Err(StoreError::Refused(
            Refusal::Finished | Refusal::NotNow | Refusal::StaleRun { .. },
        )) => {
            // 停在開著的子工作格：講得出為什麼就講，講不出來照舊。
            if note.is_none()
                && let Some(line) = refused_under(ctx, &read)
            {
                say(&line);
                return 1;
            }
            return refused_here(&read, &steps, what);
        }
        Err(e) => return report(ctx, &e),
    };
    let version = applied.version;
    let now = now_at(ctx, job, &applied, &steps);
    let line = match note {
        None if applied.job.status == Status::Done => {
            format!("核准了：工作 {name} 走完了（第 {version} 版）")
        }
        None => format!("核准了：工作 {name} 現在{now}（第 {version} 版）"),
        // 退回只有停在關卡上才收，退到哪從那格關卡在表裡寫的找。
        Some(_) => {
            let at = match row.job.status {
                Status::WaitingYou { step, .. } => Some(step),
                _ => None,
            };
            match (at, at.and_then(|s| back_to(&read, s))) {
                (Some(at), _) if applied.job.status == Status::Cancelled => format!(
                    "退回了：{} 沒寫退到哪，工作 {name} 已取消（第 {version} 版）",
                    steps.name(at)
                ),
                (_, Some(to)) => format!(
                    "退回了：工作 {name} 退回到{}，現在{now}（第 {version} 版）",
                    steps.name(to)
                ),
                _ => format!("退回了：工作 {name} 現在{now}（第 {version} 版）"),
            }
        }
    };
    say(&line);
    // 這次核准的是不是鎖條件的關卡（只拿來挑要不要多印一行）。
    let at_lock = match row.job.status {
        Status::WaitingYou { step, .. } => {
            read.table.as_ref().is_some_and(|t| locks_criteria(t, step))
        }
        _ => false,
    };
    if note.is_none() && at_lock {
        criteria_lines(ctx, job, row, &applied);
    }
    0
}

/// 核准鎖條件的關卡後多印的一行：這次鎖住了第幾版、怎麼改；或計畫重寫後換成了第幾版。
fn criteria_lines(ctx: &Ctx, job: JobId, before: &JobRow, applied: &Applied) {
    let (old, new) = (&before.job.criteria, &applied.job.criteria);
    let how = ctx.cmd(&format!("criteria {job} --set <檔> --why \"<理由>\""));
    match (&old.locked, &new.locked) {
        (None, Some(l)) => say(&format!(
            "鎖住完成條件第 {} 版（{} 條）；之後要改用 {how}",
            l.version,
            l.items.len()
        )),
        (Some(o), Some(l)) if o.version != l.version => say(&format!(
            "完成條件換成第 {} 版（{} 條）；第 {} 版留在歷史裡，之後要改用 {how}",
            l.version,
            l.items.len(),
            o.version
        )),
        _ => {}
    }
}

/// 收下之後停在哪。停在收尾的再讀一次，寫還有幾件（`Applied` 沒帶）；讀不到就照狀態寫。
fn now_at(ctx: &Ctx, job: JobId, applied: &Applied, steps: &Steps) -> String {
    let status = &applied.job.status;
    let wrap_up = match status {
        Status::WaitingYou {
            why: Why::WrapUp, ..
        } => read_row(ctx, job).ok().and_then(|r| r.wrap_up),
        _ => None,
    };
    match wrap_up {
        Some(w) => text::row_status(status, Some(&w), applied.place, applied.started, steps),
        None => text::status(status, steps),
    }
}

/// 這件事在讀出來那一列的狀態下不收（做完了、停的地方不對、執行編號對不上）：印現在的狀態，結束碼 1。
fn refused_here(read: &Readable, steps: &Steps, what: &str) -> u8 {
    let row = &read.row;
    // 停在收尾的寫還有幾件；其他照停在哪寫（還沒開始的不寫「在等」，那是清單上的講法）。
    let now = match &read.wrap_up {
        Some(w) => text::row_status(&row.job.status, Some(w), row.place, row.started, steps),
        None => text::status(&row.job.status, steps),
    };
    say(&format!(
        "沒有照做：工作 {} 現在{now}，不收{what}（第 {} 版）",
        label(row.id, row.code.as_deref()),
        row.version
    ));
    1
}

/// 統籌工作停在開著的那一格、核准不收時的那句：底下還有哪幾件沒結束，或它自己要先按開始。
/// 兩個都有時先講沒結束的。只拿來挑字，擋不擋由資料檔那層決定；講不出來（別的原因、查的時候出錯）是 `None`。
fn refused_under(ctx: &Ctx, read: &Readable) -> Option<String> {
    let row = &read.row;
    let Status::WaitingChildren {
        run, open: true, ..
    } = row.job.status
    else {
        return None;
    };
    let (job, version) = (row.id, row.version);
    let name = label(job, row.code.as_deref());
    let reader = open_reader(&ctx.db).ok()??;
    let left = reader.children(job, run).ok()?;
    if !left.is_empty() {
        let ids: Vec<String> = (left.iter())
            .map(|&c| label(c, reader.code(c).ok().flatten().as_deref()))
            .collect();
        return Some(format!(
            "沒有照做：工作 {name} 底下還有 {} 件沒結束（{}），都結束才能核准（第 {version} 版）",
            left.len(),
            ids.join("、")
        ));
    }
    if place::may_go(row.place, row.started) {
        return None;
    }
    let start = ctx.cmd(&format!("start {job} --seen {version}"));
    Some(format!(
        "沒有照做：工作 {name} {}，不收核准；先 {start}，再照它印的版本號核准",
        not_going(row.place, row.started)
    ))
}

/// 讀出來那一列（比過版本號），與這次送的事要帶的執行編號。
pub(super) fn checked_row(ctx: &Ctx, job: JobId, seen: i64) -> Result<(Readable, u64), u8> {
    let read = read_row(ctx, job)?;
    let row = &read.row;
    if seen != row.version {
        let current = row.version;
        return Err(report(ctx, &StoreError::Stale { job, current, seen }));
    }
    // 狀態沒有執行編號時帶上一次的，照樣送：收不收只由照表算下一步的那段判斷。
    let run = row.job.status.run().unwrap_or(row.job.last_run);
    Ok((read, run))
}

/// 工作為什麼還不會往下走（只在 `place::may_go` 不成立時呼叫）。
fn not_going(place: Place, started: bool) -> &'static str {
    match (place, started) {
        (Place::ThisWeek, _) => "還沒按開始",
        _ => "不在本週",
    }
}

/// 收下了、但它不會往下走時接在後面的那半句：「，但它不在本週，還不會往下走；要它動先 …」。會走就是空的。
fn stays(ctx: &Ctx, job: JobId, applied: &Applied) -> Option<String> {
    if place::may_go(applied.place, applied.started) {
        return None;
    }
    let start = ctx.cmd(&format!("start {job} --seen {}", applied.version));
    Some(format!(
        "，但它{}，還不會往下走；要它動先 {start}",
        not_going(applied.place, applied.started)
    ))
}

/// 停在不過或沒做完時再試。
pub fn retry(ctx: &Ctx, job: JobId, seen: i64) -> u8 {
    let (read, run) = match checked_row(ctx, job, seen) {
        Ok(pair) => pair,
        Err(code) => return code,
    };
    let name = label(job, read.row.code.as_deref());
    let row = &read.row;
    let steps = Steps::new(read.table.as_ref());
    let door = match Door::open(&ctx.db, super::clock()) {
        Ok(d) => d,
        Err(e) => return report(ctx, &e),
    };
    let applied = match send_event(&door, job, seen, Event::Retry { run }) {
        Ok(applied) => applied,
        // 沒做完的再試要馬上叫 AI 重做，不在本週（或沒按開始）時資料檔那層不准，回 `NotNow`。
        Err(StoreError::Refused(Refusal::NotNow))
            if matches!(
                row.job.status,
                Status::WaitingYou {
                    why: Why::Broken { .. },
                    ..
                }
            ) && !place::may_go(row.place, row.started) =>
        {
            let start = ctx.cmd(&format!("start {job} --seen {}", row.version));
            say(&format!(
                "沒有照做：工作 {name} {}，再試會叫 AI 馬上重做；先 {start}，再照它印的版本號再試",
                not_going(row.place, row.started)
            ));
            return 1;
        }
        Err(StoreError::Refused(
            Refusal::Finished | Refusal::NotNow | Refusal::StaleRun { .. },
        )) => return refused_here(&read, &steps, "再試"),
        Err(e) => return report(ctx, &e),
    };
    // 收了就一定是停在不過或沒做完；從哪格重做照表那段的規則再說一次，只拿來印。
    let from = match &row.job.status {
        Status::WaitingYou {
            step,
            why: Why::Failed { .. },
            ..
        } => steps.name(fail_back_to(&read, *step)),
        Status::WaitingYou { step, .. } => steps.name(*step),
        // 照表那段只在停下等你時收再試，走不到這裡；真的走到也照實印現在的狀態。
        _ => String::new(),
    };
    let version = applied.version;
    let line = match stays(ctx, job, &applied) {
        _ if from.is_empty() => format!(
            "再試了：工作 {name} 現在{}（第 {version} 版）",
            text::row_status(
                &applied.job.status,
                None,
                applied.place,
                applied.started,
                &steps
            )
        ),
        None => format!(
            "再試了：工作 {name} 從{from} 重做，現在{}（第 {version} 版）",
            text::status(&applied.job.status, &steps)
        ),
        Some(rest) => format!("再試了：工作 {name} 會從{from} 重做{rest}"),
    };
    say(&line);
    0
}

/// 停在程式格子沒做完時送回去修：帶一句話退回那格表裡寫的退回那格（`on_fail.back_to`）重做，不算退回次數。
pub fn send_back(ctx: &Ctx, job: JobId, seen: i64, note: &Words) -> u8 {
    let (read, run) = match checked_row(ctx, job, seen) {
        Ok(pair) => pair,
        Err(code) => return code,
    };
    let name = label(job, read.row.code.as_deref());
    let row = &read.row;
    let steps = Steps::new(read.table.as_ref());
    // 收不收由照表算下一步的那段判；先在這裡講清楚為什麼不收，免得只印「不收送回去修」。
    let at = match &row.job.status {
        Status::WaitingYou {
            step,
            why: Why::Broken { .. },
            ..
        } => *step,
        _ => {
            say(&format!(
                "沒有照做：工作 {name} 現在{}，不是停在程式格子沒做完，不收送回去修（第 {} 版）",
                text::status(&row.job.status, &steps),
                row.version
            ));
            return 1;
        }
    };
    if send_back_to(&read, at).is_none() {
        say(&format!(
            "沒有照做：{} 在步驟表裡沒寫退回到哪（on_fail.back_to），不收送回去修；不帶 --send-back 是再試這一格",
            steps.name(at)
        ));
        return 1;
    }
    // 退到哪一格要在送出前算：你說過、還沒有 AI 照做的話會讓它直接到寫程式那格，送出後那幾句就被 AI 帶走了。
    let to = match fix_step(ctx, job, &read) {
        Ok(fix) => fix.or_else(|| send_back_to(&read, at)),
        Err(e) => return report(ctx, &e),
    };
    let door = match Door::open(&ctx.db, super::clock()) {
        Ok(d) => d,
        Err(e) => return report(ctx, &e),
    };
    let event = Event::SendBack {
        run,
        note: note.as_str().to_string(),
    };
    let applied = match send_event(&door, job, seen, event) {
        Ok(applied) => applied,
        Err(StoreError::Refused(
            Refusal::Finished | Refusal::NotNow | Refusal::StaleRun { .. },
        )) => return refused_here(&read, &steps, "送回去修"),
        Err(e) => return report(ctx, &e),
    };
    let to = to.map(|t| steps.name(t)).unwrap_or_default();
    let version = applied.version;
    let line = match stays(ctx, job, &applied) {
        None => format!(
            "送回去修了：工作 {name} 退到{to}，那句話會帶給 AI，現在{}（第 {version} 版）",
            text::status(&applied.job.status, &steps)
        ),
        Some(rest) => format!("送回去修了：工作 {name} 會從{to} 重做{rest}"),
    };
    say(&line);
    0
}

/// 停在合併那格、你說過的話還沒有 AI 照做時，送回去修直接到哪一格（`github::fix_from_merge`）；其他是 `None`。
fn fix_step(ctx: &Ctx, job: JobId, read: &Readable) -> Result<Option<usize>, StoreError> {
    let Some(table) = read.table.as_ref() else {
        return Ok(None);
    };
    let reader = crate::store::read::Reader::open(&ctx.db)?;
    if reader.unsent_chat(job)?.is_empty() {
        return Ok(None);
    }
    let pr = reader.pr_row(job)?;
    let state = pr.as_ref().map(|p| p.state.as_str());
    Ok(fix_from_merge(&read.row.job.status, table, state).map(|(_, to)| to))
}

/// 程式格子表裡寫的「不過時退回到哪一格」（從 0 算）；沒寫、讀不到、不是程式格子是 `None`。
pub(super) fn send_back_to(read: &Readable, step: usize) -> Option<usize> {
    foreman_core::table::send_back_to(read.table.as_ref()?, step)
}

/// 不過的那格表裡寫的「退回到哪一格」（從 0 算）；沒寫、讀不到是原格。照 `decide` 的 `retry_failed`。
fn fail_back_to(read: &Readable, step: usize) -> usize {
    let to = read.table.as_ref().and_then(|table| {
        let (Body::Ai { on_fail, .. } | Body::Program { on_fail, .. }) =
            &table.steps.get(step)?.body
        else {
            return None;
        };
        let id = &on_fail.as_ref()?.back_to;
        table.steps.iter().position(|s| &s.id == id)
    });
    to.unwrap_or(step)
}

/// 停在缺資料時補上那一筆。值照表宣告的型別轉，轉不過去原樣送，由照表那段回「不對」。
pub fn give(ctx: &Ctx, job: JobId, seen: i64, fact: &str, raw: &str) -> u8 {
    let (read, run) = match checked_row(ctx, job, seen) {
        Ok(pair) => pair,
        Err(code) => return code,
    };
    let name = label(job, read.row.code.as_deref());
    let steps = Steps::new(read.table.as_ref());
    let value = new::typed_one(read.table.as_ref(), fact, raw);
    let shown = text::value(&value);
    let door = match Door::open(&ctx.db, super::clock()) {
        Ok(d) => d,
        Err(e) => return report(ctx, &e),
    };
    let event = Event::GiveFact {
        run,
        fact: fact.to_string(),
        value,
    };
    let applied = match send_event(&door, job, seen, event) {
        Ok(applied) => applied,
        // 不交給 `report`：它印的是資料檔錯誤的說法，會多一段「這件事現在不收：」。
        Err(StoreError::Refused(wrong @ Refusal::WrongFact { .. })) => {
            say(&format!("沒有照做：{wrong}"));
            return 1;
        }
        Err(StoreError::Refused(
            Refusal::Finished | Refusal::NotNow | Refusal::StaleRun { .. },
        )) => return refused_here(&read, &steps, "補資料"),
        Err(e) => return report(ctx, &e),
    };
    let version = applied.version;
    let line = match stays(ctx, job, &applied) {
        None => format!(
            "補上了：工作 {name} 的 {fact} 是 {shown}，現在{}（第 {version} 版）",
            text::status(&applied.job.status, &steps)
        ),
        Some(rest) => format!("補上了：工作 {name} 的 {fact} 是 {shown}{rest}"),
    };
    say(&line);
    0
}

/// 停的那格關卡寫的「退回到哪一格」（從 0 算）；沒寫、不是關卡、表讀不回來是 `None`。
fn back_to(read: &Readable, step: usize) -> Option<usize> {
    let table = read.table.as_ref()?;
    let Body::Gate {
        reject_to: Some(id),
        ..
    } = &table.steps.get(step)?.body
    else {
        return None;
    };
    table.steps.iter().position(|s| &s.id == id)
}

pub fn drop(ctx: &Ctx, job: JobId, seen: i64, reason: &str) -> u8 {
    let Some(reason) = Words::new(reason) else {
        eprintln!("放棄原因不能是空白");
        return 2;
    };
    let reader = match open_reader(&ctx.db) {
        Ok(Some(r)) => r,
        Ok(None) => return no_db(job),
        Err(e) => return report(ctx, &e),
    };
    let name = label(job, reader.code(job).ok().flatten().as_deref());
    let current = match reader.job(job) {
        Ok(Some(Read::Ok(read))) => read.row.version,
        // 步驟表存壞的也放得掉：只拿版本號，不看表。
        Ok(Some(Read::Unreadable(u))) => u.version,
        Ok(None) => return report(ctx, &StoreError::NoSuchJob(job)),
        Err(e) => return report(ctx, &e),
    };
    if seen != current {
        return report(ctx, &StoreError::Stale { job, current, seen });
    }
    let door = match Door::open(&ctx.db, super::clock()) {
        Ok(d) => d,
        Err(e) => return report(ctx, &e),
    };
    let text = reason.as_str().to_string();
    match send(&door, job, seen, Move::Drop { reason }) {
        Ok(applied) => {
            say(&format!(
                "放棄了工作 {name}（第 {} 版）：{text}",
                applied.version
            ));
            0
        }
        Err(e) => report(ctx, &e),
    }
}

/// 換到同一張表的第 `to` 版。不先讀：修改次數由資料檔那層比，換法做不做得到也只由它判斷。
pub fn switch(
    ctx: &Ctx,
    job: JobId,
    seen: i64,
    to: i64,
    back_to: Option<String>,
    why: Words,
) -> u8 {
    let how = match back_to {
        Some(to) => SwitchHow::MoveBack { to },
        None => SwitchHow::MoveOn,
    };
    let door = match Door::open_existing(&ctx.db, super::clock()) {
        Ok(d) => d,
        Err(e) => return report(ctx, &e),
    };
    let act = SwitchAct {
        job,
        to,
        how: how.clone(),
        why,
        seen,
        by: By::Cli,
    };
    match door.switch_table(act) {
        Ok(applied) => {
            let how = match how {
                SwitchHow::MoveOn => "照新版接著走".to_string(),
                SwitchHow::MoveBack { to } => format!("退回 {to} 重做"),
            };
            switched(
                ctx,
                job,
                &applied,
                &format!("換好了：工作 {} 換到", ctx.name(job)),
                &how,
            );
            // 換版只加一版；多加的那次是停在收尾由程式自己過，動過了就換不回。後面的格子都被跳過而走完的照樣換得回。
            if applied.job.status == Status::Done && applied.version > seen + 1 {
                say("剩下的事都處理完了，換過去工作就結束，換不回去");
                return 0;
            }
            let back = ctx.cmd(&format!(
                "switch-back {job} --seen {} --why <原因>",
                applied.version
            ));
            say(&format!("換錯了要換回：{back}"));
            0
        }
        Err(e) => report(ctx, &e),
    }
}

/// 換回最後那次換版。
pub fn switch_back(ctx: &Ctx, job: JobId, seen: i64, why: Words) -> u8 {
    let door = match Door::open_existing(&ctx.db, super::clock()) {
        Ok(d) => d,
        Err(e) => return report(ctx, &e),
    };
    match door.switch_back(SwitchBack {
        job,
        why,
        seen,
        by: By::Cli,
    }) {
        Ok(applied) => {
            switched(
                ctx,
                job,
                &applied,
                &format!("換回去了：工作 {} 回到", ctx.name(job)),
                "",
            );
            0
        }
        Err(e) => report(ctx, &e),
    }
}

/// 收到統籌工作 `under` 底下。收不收只由資料檔那層判斷；讀兩件是為了印標題。
pub fn attach(ctx: &Ctx, job: JobId, under: JobId, seen: i64, why: Words) -> u8 {
    let read = match read_row(ctx, job) {
        Ok(read) => read,
        Err(code) => return code,
    };
    let door = match Door::open_existing(&ctx.db, super::clock()) {
        Ok(d) => d,
        Err(e) => return report(ctx, &e),
    };
    let act = RearrangeAct {
        job,
        how: Rearrange::Attach { under },
        why,
        seen,
        by: By::Cli,
        editor: false,
    };
    let applied = match door.rearrange(act) {
        Ok(applied) => applied,
        Err(e) => return report(ctx, &e),
    };
    // 收進去了才讀：沒有那件時由資料檔那層講原因。
    let lead = match read_row(ctx, under) {
        Ok(read) => read.row,
        Err(code) => return code,
    };
    let steps = Steps::new(read.table.as_ref());
    say(&format!(
        "收進去了：工作 {}「{}」在工作 {}「{}」底下了，照樣接著做，現在{}（第 {} 版）",
        label(job, read.row.code.as_deref()),
        text::plain(&read.row.title),
        label(under, lead.code.as_deref()),
        text::plain(&lead.title),
        now_at(ctx, job, &applied, &steps),
        applied.version
    ));
    0
}

/// 從統籌工作底下拿出來。收不收只由資料檔那層判斷；先讀一次是為了印標題與原本在哪件底下。
pub fn detach(ctx: &Ctx, job: JobId, seen: i64, why: Words) -> u8 {
    let read = match read_row(ctx, job) {
        Ok(read) => read,
        Err(code) => return code,
    };
    let door = match Door::open_existing(&ctx.db, super::clock()) {
        Ok(d) => d,
        Err(e) => return report(ctx, &e),
    };
    let act = RearrangeAct {
        job,
        how: Rearrange::Detach,
        why,
        seen,
        by: By::Cli,
        editor: false,
    };
    let applied = match door.rearrange(act) {
        Ok(applied) => applied,
        Err(e) => return report(ctx, &e),
    };
    let steps = Steps::new(read.table.as_ref());
    let lead = (read.row.parent).map_or(String::new(), |(p, _)| ctx.name(p));
    say(&format!(
        "拿出來了：工作 {}「{}」不在工作 {lead} 底下了，接著自己走，現在{}（第 {} 版）",
        label(job, read.row.code.as_deref()),
        text::plain(&read.row.title),
        now_at(ctx, job, &applied, &steps),
        applied.version
    ));
    0
}

/// 還沒開始的改要等誰。收不收只由資料檔那層判斷；寫完重讀一次，印現在要等哪幾件。
pub fn wait(ctx: &Ctx, job: JobId, seen: i64, how: Rearrange, why: Words) -> u8 {
    let (title, name) = match read_row(ctx, job) {
        Ok(read) => (read.row.title, label(job, read.row.code.as_deref())),
        Err(code) => return code,
    };
    let door = match Door::open_existing(&ctx.db, super::clock()) {
        Ok(d) => d,
        Err(e) => return report(ctx, &e),
    };
    let act = RearrangeAct {
        job,
        how,
        why,
        seen,
        by: By::Cli,
        editor: false,
    };
    let applied = match door.rearrange(act) {
        Ok(applied) => applied,
        Err(e) => return report(ctx, &e),
    };
    let row = match read_row(ctx, job) {
        Ok(read) => read.row,
        Err(code) => return code,
    };
    let waits = match open_reader(&ctx.db).and_then(|r| match r {
        Some(r) => show::wait_states(&r, &row.waits),
        None => Ok(Vec::new()),
    }) {
        Ok(w) => w,
        Err(e) => return report(ctx, &e),
    };
    let now = if waits.is_empty() && row.not_before.is_none() {
        "開始前不用等別件".to_string()
    } else {
        text::waits_line(&waits, row.not_before, super::now())
    };
    let rest = stays(ctx, job, &applied).unwrap_or_default();
    say(&format!(
        "改好了：工作 {name}「{}」{now}（第 {} 版）{rest}",
        text::plain(&title),
        applied.version
    ));
    0
}

/// 標上（`why` 有值）、拿掉「計畫要使用者本人看」。收不收只由資料檔那層判斷。
pub fn hold_plan(ctx: &Ctx, job: JobId, seen: i64, why: Option<Words>) -> u8 {
    let (title, name) = match read_row(ctx, job) {
        Ok(read) => (read.row.title, label(job, read.row.code.as_deref())),
        Err(code) => return code,
    };
    let door = match Door::open_existing(&ctx.db, super::clock()) {
        Ok(d) => d,
        Err(e) => return report(ctx, &e),
    };
    let on = why.is_some();
    let act = LookAct {
        job,
        on,
        why,
        actor: Actor::Cli { seen },
        editor: false,
    };
    let applied = match door.look(act) {
        Ok(applied) => applied,
        Err(e) => return report(ctx, &e),
    };
    let title = text::plain(&title);
    let (late, still) = after_hold(ctx, job);
    if on {
        let what = if late {
            format!("標好了：工作 {name}「{title}」。{}", text::PLAN_LATE)
        } else {
            format!("標好了：工作 {name}「{title}」的計畫要使用者本人看過才開始做")
        };
        say(&format!("{what}（第 {} 版）", applied.version));
        return 0;
    }
    let rest = stays(ctx, job, &applied).unwrap_or_default();
    let rest = match still {
        Some(why) => format!("；{why}計畫照舊停下等使用者核准{rest}"),
        None => rest,
    };
    say(&format!(
        "拿掉了：工作 {name}「{title}」的計畫不再指定要使用者本人看（第 {} 版）{rest}",
        applied.version
    ));
    0
}

/// 記下第 `n` 版結論給使用者看過了、他說了什麼。收不收只由資料檔那層判斷。
pub fn conclusion_seen(ctx: &Ctx, job: JobId, n: i64, said: String) -> u8 {
    let row = match read_row(ctx, job) {
        Ok(read) => read.row,
        Err(code) => return code,
    };
    let write = SeenWrite { job, n, said };
    let done = Door::open_existing(&ctx.db, super::clock()).and_then(|d| d.conclusion_seen(write));
    if let Err(e) = done {
        return report(ctx, &e);
    }
    let name = label(job, row.code.as_deref());
    say(&format!(
        "記好了：工作 {name} 的結論第 {n} 版給使用者看過了。這不算接受結論，請他到面板按〔接受結論〕。"
    ));
    0
}

/// 標上、拿掉之後再讀一次：（計畫是不是已經過了, 沒標了還是會停的話，那句前面要接的原因）。讀不到就都當沒有，只少印一句。
fn after_hold(ctx: &Ctx, job: JobId) -> (bool, Option<&'static str>) {
    let read = || -> Result<(bool, Option<&'static str>), StoreError> {
        let Some(reader) = open_reader(&ctx.db)? else {
            return Ok((false, None));
        };
        let Some(Read::Ok(r)) = reader.job(job)? else {
            return Ok((false, None));
        };
        let Some(table) = &r.table else {
            return Ok((false, None));
        };
        let late = reader.plan_look(&r)?.is_some_and(|l| l.late);
        // 已經停在那一關的：過得了的話拿掉的同一筆就過了，還停著就是過不了，不管風險與那一關的條件。
        if crate::store::at_plan_gate(table, &r.row.job) {
            return Ok((late, Some("")));
        }
        let still = !crate::store::plan_passed(table, &r.row.job)
            && risk::will_stop(table, &r.row.job) == Some(true)
            && !reader.plan_agreed(job, table)?
            && (!reader.lead_plan(job, &reader.frozen(&r.row.fingerprint)?)?
                || reader.stops_for_old_goal(&r)?)
            // 標「不用管」「抓重點」、方向還沒確認的：按〔確認方向〕時可能一起勾上，不能說照舊停下。
            && reader.label_ahead(&r)?.is_none();
        Ok((late, still.then_some("風險還是高，")))
    };
    read().unwrap_or_default()
}

/// 換好之後印一行：「<head> demo-gates 表第 2 版，<how>，<現在的狀態>（第 N 版）」。表名與版號寫完後讀一次（只讀）。
pub(crate) fn switched(ctx: &Ctx, job: JobId, applied: &Applied, head: &str, how: &str) {
    let read = open_reader(&ctx.db).ok().flatten();
    let found = read.as_ref().and_then(|r| match r.job(job) {
        Ok(Some(Read::Ok(x))) => Some(*x),
        _ => None,
    });
    let label = found
        .as_ref()
        .and_then(|x| {
            let (name, v) = read.as_ref()?.version_of(&x.row.fingerprint).ok()??;
            Some(format!("{name} 表第 {v} 版"))
        })
        .unwrap_or_else(|| "另一版".to_string());
    let steps = Steps::new(found.as_ref().and_then(|x| x.table.as_ref()));
    let how = if how.is_empty() {
        String::new()
    } else {
        format!("，{how}")
    };
    say(&format!(
        "{head} {label}{how}，{}（第 {} 版）",
        now_at(ctx, job, applied, &steps),
        applied.version
    ));
}
