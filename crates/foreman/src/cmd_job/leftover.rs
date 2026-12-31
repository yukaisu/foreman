//! `foreman job settle <件號> --done <怎麼做完的> | --drop <為什麼不用做> | --job <工作編號> [--said <使用者的原話>]`：
//! 登記一件剩下的事處理了。`foreman job take-back <件號> --why <理由>`：把處理過的拿回來。
//! `foreman job blocks [<塊號>]`、`split <件號>`、`talk <塊號> --note <談到哪>`：剩下的事一塊一塊看、拿出一件、記下談到哪。
//!
//! 件號（`job show` 每件最前面的數字）跟工作編號是兩套號，所以印回來的句子都帶那件的內容，打錯看得出來。
//! 收不收只由資料檔那層判斷（`store/leftovers.rs`），這裡只挑字。沒有版本號可比：同一件登記兩次，第二次不收。

use super::text::{ago, leftover_lines, plain};
use super::{Ctx, act, open_reader, report, settled};
use crate::cmd_table::say;
use crate::inbox::door::Door;
use crate::store::{
    BlockRow, BlockWrite, By, JobId, Read, SettleAct, SettleHow, Settled, StoreError, TakeBackAct,
    TookBack, Words, WrapUp,
};
use foreman_core::decide::Status;
use foreman_core::place;

pub fn settle(ctx: &Ctx, item: i64, how: SettleHow, said: Option<Words>) -> u8 {
    let what = match &how {
        SettleHow::Done { .. } => "做完了".to_string(),
        SettleHow::Dropped { .. } => "不用做".to_string(),
        SettleHow::Job { id } => format!("變成工作 {id}{}", title(ctx, *id)),
    };
    let act = SettleAct {
        item,
        how,
        said,
        by: By::Cli,
    };
    match send(ctx, |d| d.settle(act)) {
        Ok(s) => {
            say(&format!(
                "記好了：{item}「{}」{what}。{}",
                plain(&s.what),
                rest(ctx, &s)
            ));
            0
        }
        Err(e) => refused(ctx, item, e),
    }
}

/// 登記完之後原本那件怎樣。
fn rest(ctx: &Ctx, s: &Settled) -> String {
    let job = s.job;
    if s.applied.is_some() {
        return format!("工作 {job} 沒有剩下的事了，走完了");
    }
    if s.left > 0 {
        return format!("工作 {job} 還有 {} 件沒處理", s.left);
    }
    // 沒有剩的、也不是這次結束的：本來就結束了、還沒走到收尾、談定的事還差交代，或不在本週。讀不到就只說沒有剩的。
    match act::read_row(ctx, job) {
        Ok(r) if matches!(r.row.job.status, Status::Done | Status::Cancelled) => String::new(),
        Ok(r) if matches!(r.wrap_up, Some(WrapUp::Settled(_))) => {
            let next = (open_reader(&ctx.db).ok().flatten())
                .and_then(|reader| settled::after(ctx, &reader, job, r.wrap_up.as_ref()).ok())
                .flatten();
            format!(
                "工作 {job} 沒有剩下的事了，但還不會結束：{}",
                next.unwrap_or_else(|| "談定的事還差交代".to_string())
            )
        }
        Ok(r) if !place::may_go(r.row.place, r.row.started) => {
            format!("工作 {job} 沒有剩下的事了，放回本週、按開始之後就結束")
        }
        _ => format!("工作 {job} 沒有剩下的事了"),
    }
}

pub fn take_back(ctx: &Ctx, item: i64, why: Words) -> u8 {
    let act = TakeBackAct {
        item,
        why,
        by: By::Cli,
    };
    match send(ctx, |d| d.take_back(act)) {
        Ok(TookBack {
            job,
            what,
            left,
            opened,
            ..
        }) => {
            let now = match opened {
                None => format!("工作 {job} 現在還有 {left} 件沒處理"),
                Some(new) => format!(
                    "工作 {job} 已經結束、不重新打開，另開了工作 {new}，寫好要改什麼會停在〔開始〕等你"
                ),
            };
            say(&format!("拿回來了：{item}「{}」，{now}", plain(&what)));
            0
        }
        Err(e) => refused(ctx, item, e),
    }
}

pub fn block(ctx: &Ctx, write: BlockWrite) -> u8 {
    let split = matches!(write, BlockWrite::Split { .. });
    match send(ctx, |d| d.block(write)) {
        Ok(b) => {
            let name = plain(&b.name);
            say(&if split {
                format!(
                    "拿出來了：「{name}」自己是第 {} 塊，之後新的剩事不會放進來",
                    b.block
                )
            } else {
                format!("記好了：第 {} 塊「{name}」談到哪", b.block)
            });
            0
        }
        Err(e) => report(ctx, &e),
    }
}

/// 不帶塊號列還沒談完的；帶了把那一塊印完整。
pub fn blocks(ctx: &Ctx, one: Option<i64>) -> u8 {
    let read = open_reader(&ctx.db).and_then(|r| r.map_or(Ok(Vec::new()), |r| r.blocks(one)));
    let all = match (read, one) {
        (Ok(all), Some(id)) if all.is_empty() => return report(ctx, &StoreError::NoSuchBlock(id)),
        (Ok(all), _) => all,
        (Err(e), _) => return report(ctx, &e),
    };
    if all.is_empty() {
        say("沒有還沒談完的剩事");
    }
    for b in &all {
        if one.is_some() {
            print(ctx, b, None);
        } else {
            head(b).iter().for_each(|l| say(l));
        }
    }
    0
}

/// 一塊印完整：頭幾行，接每件的前因後果與建議。`now` 有給的話，每件多一行「現在：」（照 `items` 的順序）。
pub fn print(ctx: &Ctx, b: &BlockRow, now: Option<&[String]>) {
    head(b).iter().for_each(|l| say(l));
    for (n, l) in b.items.iter().enumerate() {
        let (job, title) = (l.from.0, plain(&l.from.1));
        say(&format!("工作 {job}「{title}」剩下的："));
        leftover_lines(ctx, &b.project, std::slice::from_ref(l))
            .iter()
            .skip(1)
            .for_each(|l| say(l));
        if l.live {
            // `leftover_lines` 只替還沒處理的印這兩句；已經變成小修的，帶人談的對話一樣要看。
            if l.state != "open" {
                let (why, advice) = (plain(&l.why), plain(&l.advice));
                say(&format!("     為什麼：{why}　建議：{advice}"));
            }
            say(&format!("     為什麼是這一種：{}", plain(&l.kind_why)));
        }
        if let Some(now) = now.and_then(|all| all.get(n)) {
            say(&format!("     現在：{now}"));
        }
    }
}

/// 一塊的頭幾行：塊號、名字、幾件、幾件要你、為什麼放一起、上次談到哪。
fn head(b: &BlockRow) -> Vec<String> {
    let live = b.items.iter().filter(|l| l.live).count();
    let you = b.items.iter().filter(|l| l.you).count();
    let mut out = vec![format!(
        "{} {}（專案 {}）：還有 {live} 件，{you} 件要你",
        b.id,
        plain(&b.name),
        plain(&b.project)
    )];
    out.extend((b.why.iter()).map(|w| format!("  放一起是因為：{}", plain(w))));
    out.extend((b.alone).then(|| "  你拿出來的，不再放新的進來".to_string()));
    let talk = b.talk.as_ref();
    out.extend(
        talk.map(|(t, at)| format!("  上次談到（{}）：{}", ago(super::now(), *at), plain(t))),
    );
    out
}

fn send<T>(ctx: &Ctx, ask: impl FnOnce(&Door) -> Result<T, StoreError>) -> Result<T, StoreError> {
    Door::open_existing(&ctx.db, super::clock()).and_then(|d| ask(&d))
}

/// 沒等到回覆時叫人看原本那件：不知道寫了沒，再下一次也安全（登記過的不收）。
fn refused(ctx: &Ctx, item: i64, e: StoreError) -> u8 {
    let source = || {
        let reader = open_reader(&ctx.db).ok()??;
        reader.leftover_source(item).ok()?
    };
    match e {
        StoreError::NoReply { job: None } => report(ctx, &StoreError::NoReply { job: source() }),
        e => report(ctx, &e),
    }
}

/// 「另一頁的提示」：那件工作的標題，讀不到是空的（有沒有那件由資料檔那層說）。
fn title(ctx: &Ctx, id: JobId) -> String {
    let read = open_reader(&ctx.db).ok().flatten().map(|r| r.job(id));
    match read {
        Some(Ok(Some(Read::Ok(r)))) => format!("「{}」", plain(&r.row.title)),
        _ => String::new(),
    }
}
