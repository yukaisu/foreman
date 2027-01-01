//! `foreman job edit <編號> --purpose-file <檔> --about-file <檔>`：換掉一件工作的目標、說明。
//!
//! 不帶 `--seen` 只看不寫：印改前改後、照舊目標寫好的有哪幾份、會不會被擋，給編輯器裡的 AI 拿去問使用者；
//! 帶了才寫。收不收由資料檔那層判斷（`store/brief.rs`），只看的那次問同一支。
//!
//! 刻意這樣，改之前先讀：
//! - 內容一律從檔讀：說明常有反引號、引號，直接打在指令上會被 shell 吃掉。
//! - 輸出太長會被編輯器收進檔、只看得到開頭，所以最要緊的排前面，最後一行固定是 `END`。
//!   寫好的那幾份不在這裡印，叫它讀 `job takeover`。
//! - 退回、核准不在這裡做：只寫請使用者按哪一顆、貼哪一段。哪一顆問 `talk.rs` 的 `heed`，跟接手說明同一份。

use super::takeover::command;
use super::talk::{Heed, Panel, ended, heed, unsent_from};
use super::text::{self, block, plain};
use super::{Ctx, clock, no_db, open_reader, report, shell_word};
use crate::cmd_table::say;
use crate::inbox::door::Door;
use crate::store::codes::label;
use crate::store::read::Reader;
use crate::store::talks::heeds;
use crate::store::{
    Actor, BriefAct, BriefLook, JobId, Read, Readable, StoreError, WhichPlan, WillStop, Words,
    step_of,
};
use crate::web::data;
use foreman_core::decide::{Status, Swap, shown_criteria};
use foreman_core::needs_you::{GateAsk, GateKind};
use foreman_core::said::HANDOFF;
use foreman_core::table::{Body, Step, Table};
use std::path::{Path, PathBuf};

/// 只看的那次的最後一行。沒看到就是輸出被收進檔案、或中途斷了。
pub const END: &str = "（內容到這裡結束）";

/// 讀好的參數；檔都還沒讀。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EditCmd {
    pub purpose: Option<PathBuf>,
    pub about: Option<PathBuf>,
    pub clash: Option<PathBuf>,
    /// `--stream`：改主線（`restream.rs`），不跟上面三個一起給。
    pub stream: Option<Words>,
    /// 要寫才有：（看到第幾版, 為什麼）。
    pub write: Option<(i64, Words)>,
    /// `--due`：改截止日（`due.rs`），裡面是 `None` 是拿掉；一定跟 `write` 一起給，不跟上面四個一起給。
    pub due: Option<Option<String>>,
    /// `--sub <名字>`／`--sub-auto`：改挑的子專案（`resub.rs`），裡面是 `None` 是改回照標題算；不跟 `write` 以外的一起給。
    pub sub: Option<Option<Words>>,
}

pub fn run(ctx: &Ctx, job: JobId, cmd: &EditCmd) -> u8 {
    if let (Some(due), Some(write)) = (&cmd.due, &cmd.write) {
        return super::due::run(ctx, job, due.as_deref(), write);
    }
    if let Some(to) = &cmd.sub {
        return super::resub::run(ctx, job, to.as_ref(), cmd.write.as_ref());
    }
    if let Some(to) = &cmd.stream {
        return super::restream::run(ctx, job, to, cmd.write.as_ref());
    }
    let read = |file: &Option<PathBuf>| file.as_deref().map(words_of).transpose();
    let (purpose, about, clash) = match (read(&cmd.purpose), read(&cmd.about), read(&cmd.clash)) {
        (Ok(p), Ok(a), Ok(c)) => (p, a, c),
        (Err(e), ..) | (_, Err(e), _) | (.., Err(e)) => {
            eprintln!("{e}");
            return 2;
        }
    };
    let Some((seen, why)) = &cmd.write else {
        let look = look(ctx, job, cmd, purpose.as_ref(), about.as_ref());
        return printed(ctx, job, look);
    };
    let act = BriefAct {
        job,
        purpose,
        about,
        clash: clash.clone(),
        why: why.clone(),
        actor: Actor::Cli { seen: *seen },
        editor: false,
    };
    let was = open_reader(&ctx.db).ok().flatten();
    // 寫之前先記下真的換了哪幾樣：給了、但跟現在一樣的不算。
    let look = (was.as_ref())
        .and_then(|r| {
            r.brief_look(job, act.purpose.as_ref(), act.about.as_ref())
                .ok()
        })
        .unwrap_or_default();
    let applied = match Door::open_existing(&ctx.db, clock()).and_then(|d| d.edit_brief(act)) {
        Ok(applied) => applied,
        Err(e) => return report(ctx, &e),
    };
    let what = text::brief_what(look.purpose.is_some(), look.about.is_some());
    // 寫完才讀；讀不到只少印要按哪一顆，不能說成沒改。
    let after = open_reader(&ctx.db)
        .and_then(|r| r.map_or(Ok(None), |r| after(&r, job, &look, clash.as_ref())));
    let (name, lines) = match after {
        Ok(Some(found)) => found,
        Ok(None) => (job.to_string(), Vec::new()),
        Err(e) => (
            job.to_string(),
            vec![format!(
                "改完之後讀不到現在停在哪（{e}），先跑 job takeover 再告訴他怎麼按"
            )],
        ),
    };
    say(&format!(
        "改好了：工作 {name} 換了{what}（現在是第 {} 版），改前改後留在歷史裡。",
        applied.version
    ));
    lines.iter().for_each(|l| say(l));
    0
}

/// 檔的內容；開頭看不見的 BOM（有些編輯器會加）與頭尾空白拿掉，空白的不收。
fn words_of(file: &Path) -> Result<Words, String> {
    let text =
        std::fs::read_to_string(file).map_err(|e| format!("讀不到 {}：{e}", file.display()))?;
    Words::new(text.trim_start_matches('\u{feff}'))
        .ok_or_else(|| format!("{} 是空白的", file.display()))
}

fn printed(ctx: &Ctx, job: JobId, look: Result<Option<Vec<String>>, StoreError>) -> u8 {
    match look {
        Ok(Some(lines)) => {
            lines.iter().for_each(|l| say(l));
            0
        }
        Ok(None) => no_db(job),
        Err(e) => report(ctx, &e),
    }
}

/// 只看：這樣改會怎樣、AI 接著要做什麼。資料檔還沒建是 `None`。
fn look(
    ctx: &Ctx,
    job: JobId,
    cmd: &EditCmd,
    purpose: Option<&Words>,
    about: Option<&Words>,
) -> Result<Option<Vec<String>>, StoreError> {
    let Some(reader) = open_reader(&ctx.db)? else {
        return Ok(None);
    };
    // 同一次讀取：版本號要跟印出來的改前是同一刻的。
    reader.one_read(|_| {
        let r = match reader.job(job)?.ok_or(StoreError::NoSuchJob(job))? {
            Read::Ok(r) => r,
            Read::Unreadable(_) => {
                let why = "這件的狀態讀不出來，先請使用者到面板處理".to_string();
                return Err(StoreError::BriefRefused { job, why });
            }
        };
        let look = reader.brief_look(job, purpose, about)?;
        let name = label(job, r.row.code.as_deref());
        let mut out = vec![format!(
            "還沒改：工作 {name}「{}」（第 {} 版）",
            plain(&r.row.title),
            r.row.version
        )];
        out.extend(swap_lines("目標", look.purpose.as_ref()));
        out.extend(swap_lines("說明", look.about.as_ref()));
        out.extend(next(ctx, &reader, &r, cmd, &name, &look)?);
        out.push(END.to_string());
        Ok(Some(out))
    })
}

fn swap_lines(name: &str, swap: Option<&Swap>) -> Vec<String> {
    let Some(s) = swap else {
        return vec![format!("{name}：不變")];
    };
    let mut out = vec![name.to_string()];
    out.extend(block("  改前", s.from.as_deref().unwrap_or("（沒寫）")));
    out.extend(block("  改後", &s.to));
    out
}

/// 改前改後下面那段：寫好的有哪幾份、會不會被擋、接著做什麼、整行可以照抄的指令。
fn next(
    ctx: &Ctx,
    reader: &Reader,
    r: &Readable,
    cmd: &EditCmd,
    name: &str,
    look: &BriefLook,
) -> Result<Vec<String>, StoreError> {
    if let Some(why) = &look.refused {
        return Ok(vec![format!("這樣改不收：{why}。")]);
    }
    let mut out = Vec::new();
    let wrote = !look.written.is_empty();
    if wrote {
        out.push(format!(
            "照舊目標寫好的：{}。先讀全文（{}），逐份跟新目標對過{}。",
            look.written.join("、"),
            command(ctx, &format!("takeover {name}")),
            if look.written.iter().any(|w| w.starts_with("示意圖")) {
                "；示意圖要在面板看"
            } else {
                ""
            }
        ));
    }
    out.push("接著做：".to_string());
    out.push("- 先把改前改後給使用者看，他說要改才下。".to_string());
    if wrote {
        out.push(
            "- 逐份對過，跟新目標對不上的每一處寫成一個檔，一處一行、寫在哪一份的哪裡；都對得上就寫都對得上與為什麼。\
             一起給他看，問他要不要重寫。"
                .to_string(),
        );
    }
    if let Some(pass) = pass_line(reader, r)? {
        let hold = format!(
            "hold-plan {name} --seen {} --why \"<他的話>\"",
            r.row.version
        );
        out.push(format!(
            "- {pass}。問他要不要停；他說要停才先下 `{}`，下完版本號會加一。",
            command(ctx, &hold)
        ));
    }
    let mut line = format!("edit {name}");
    for (flag, file) in [
        ("--purpose-file", cmd.purpose.as_deref()),
        ("--about-file", cmd.about.as_deref()),
        (
            "--clash-file",
            wrote.then(|| cmd.clash.as_deref().unwrap_or(Path::new("對不上.md"))),
        ),
    ] {
        if let Some(file) = file {
            line.push_str(&format!(" {flag} {}", shell_word(&file.to_string_lossy())));
        }
    }
    line.push_str(&format!(" --why \"<他的話>\" --seen {}", r.row.version));
    out.push(format!("他說要改就下：{}", command(ctx, &line)));
    Ok(out)
}

/// 計畫審過不會停下等他的，改之前要先問。會停的、過了的是 `None`。算的是換了之後：指揮線的勾這時過不了照舊目標寫的那份。
fn pass_line(reader: &Reader, r: &Readable) -> Result<Option<&'static str>, StoreError> {
    if r.table.is_none() || ended(r) {
        return Ok(None);
    }
    let (now, later) = (
        reader.plan_will_stop(r, WhichPlan::NowIfEdited)?,
        reader.plan_will_stop(r, WhichPlan::Later)?,
    );
    // 標「不用管」「抓重點」、方向還沒確認的：他按〔方向對〕時會一起勾上〔計畫審過就直接做〕。
    let label = reader.label_ahead(r)?.is_some();
    Ok(match (now, later) {
        (WillStop::Passes, _) => Some("這件的計畫審過就直接做，不會停下給他看"),
        (WillStop::Stops, _) if label => {
            Some("他按了〔方向對〕之後（你替他代按的不算），這件的計畫審過就直接做，不會停下給他看")
        }
        (WillStop::Unsure, _) => Some("這件的計畫審過之後不一定會停下給他看"),
        (WillStop::Stops, WillStop::Passes) => {
            Some("現在這份計畫審過會停下等他核准；審不過退回重寫的那份，審過就直接做")
        }
        _ => None,
    })
}

/// 改完要告訴使用者的：（給人看的編號, 每一行）。
fn after(
    reader: &Reader,
    job: JobId,
    look: &BriefLook,
    clash: Option<&Words>,
) -> Result<Option<(String, Vec<String>)>, StoreError> {
    let Some((Read::Ok(r), side)) = data::for_press(reader, job, super::now())? else {
        return Ok(None);
    };
    let name = label(job, r.row.code.as_deref());
    let status = &r.row.job.status;
    let table = r.table.as_ref();
    let wrote = |name: &str| look.written.iter().any(|w| w == name);
    // 正在做的那個 AI 手上的題目是舊的：題目已經交出去才算，排隊的等一下讀到的就是新的。
    let handed = matches!(status, Status::Running { .. })
        && step_of(status).is_some_and(|s| unsent_from(reader, &r).is_ok_and(|from| from > s));
    let writing = handed && table.zip(step_of(status)).is_some_and(|(t, s)| heeds(t, s));
    let mut out = Vec::new();
    // 完成條件會不會再交一份：現在這格起還有要交的，或（下面）退回去會重做到要交的那格。
    let gives = |s: &Step| matches!(s.body, Body::Ai { gives_criteria, .. } if gives_criteria);
    let ahead = |t: &Table| t.steps.iter().skip(step_of(status).unwrap_or(0)).any(gives);
    let mut again = match table.is_some_and(ahead) {
        true => "AI 還會交新的一份，使用者核准才換上。",
        false => "還是照這份判做完沒有。",
    };
    let read = Read::Ok(r.clone());
    match heed(reader, &r, &Panel::of(&read, &side))? {
        Heed::Ended => out.push("這件已經結束，不會有 AI 照著做；重新開啟時才用得到。".into()),
        Heed::Lead => {
            out.push("不會叫醒它，下次起來看時才讀到；底下的工作沒有跟著改。".into());
        }
        Heed::Later => {}
        Heed::Back {
            step,
            ask,
            back,
            goes,
        } => {
            let steps = table.map_or(&[][..], |t| &t.steps[..step]);
            let to = table.and_then(|t| match &t.steps[step].body {
                Body::Gate { reject_to, .. } => reject_to.as_deref(),
                _ => None,
            });
            let redo = steps.iter().skip_while(|s| Some(s.id.as_str()) != to);
            if redo.into_iter().any(gives) {
                again = "退回重寫時 AI 會交新的一份，使用者核准才換上；不重寫，就還是照這份判做完沒有。";
            }
            let start = if goes { "" } else { "先開始這件，再" };
            if look.written.is_empty() {
                // 沒有要對的（改版工作先看 AI 怎麼判這類），也就沒附清單。
                out.push(format!(
                    "停在這一關的那份是照舊目標做的，沒有退回；要重做，{start}請使用者按{back}，寫一句哪裡要改。"
                ));
            } else {
                out.push(format!(
                    "照舊目標寫的沒有退回：{}。要重寫，{start}請使用者按{back}，貼這段（清單寫都對得上就不用按）：",
                    look.written.join("、")
                ));
            }
            out.extend(
                clash
                    .iter()
                    .flat_map(|c| super::discuss::lines_plain(c.as_str())),
            );
            if ask == GateAsk::Kind(GateKind::ConfirmDirection) {
                out.push("不退回的話，計畫會照新目標寫。".into());
            }
        }
        Heed::Over { .. } => out.push("這件不會再改；要做新目標請另開一件。".into()),
        Heed::Merge { press } => out.push(format!(
            "這件照舊目標做好了；要改，請他先在〔對話〕說，{press}。"
        )),
        // 正在寫方向、計畫、看法、結論的，只印最後那行。
        Heed::Say { .. } if writing => {}
        Heed::Say { .. } => {
            let done = table.is_some_and(|t| t.no_changes)
                && reader.text_handed_at(job, HANDOFF)?.is_some();
            let by = match (wrote("計畫"), wrote("「要改什麼」")) {
                (true, _) => "原來的計畫",
                (_, true) => "原來那份「要改什麼」",
                _ => "舊的目標",
            };
            out.push(match done {
                true => "這件不會再改；要做新目標請另開一件。".into(),
                false => format!("它照{by}做；要改請他在〔對話〕說。"),
            });
        }
    }
    if let Some(c) = shown_criteria(table, &r.row.job).filter(|_| !ended(&r)) {
        let which = match c.version {
            0 => "怎樣算做完的草稿".to_string(),
            n => format!("怎樣算做完第 {n} 版"),
        };
        out.push(format!("{which}沒有跟著改，{again}"));
    }
    if writing {
        out.push("它這一輪讀的是舊的；要這一輪就照新的做，請他在〔對話〕說。".to_string());
    } else if handed {
        out.push("現在正在做的那個 AI 讀的是舊的。".to_string());
    }
    Ok(Some((name, out)))
}
