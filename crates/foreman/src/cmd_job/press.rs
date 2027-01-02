//! `foreman job press <編號> [<哪一顆>] [--said <他打的整則> | --said-file <檔>] [--ticket <票>] [--note <AI 補充>]`：
//! 使用者在編輯器親口說了，替他按（規則在 `store/spoken.rs`，按下去在 `inbox/spoken.rs`）。
//! - 不給哪一顆：列這件現在能替他按哪幾顆，不印票。
//! - 給了、沒給他的話（看）：核准、合併、〔開始〕、放棄印現在這一版的內容，最後一行是票；退回不用先看。
//!   放棄要帶 `--note` 寫原因，原因算進票，送的時候帶同一句。
//! - 給了他的話（送）：控制程式核對那句話，過了才按。
//!
//! 刻意這樣，改之前先讀：票只在「看」時印，看的是現在這一版；換版票就對不上，要重看重講。
//! 合併與放棄的「看」讀法照面板那張卡（合併卡「控制程式量到的」、〔放棄〕旁的剩事），不另算。
//! 不收時只講少了什麼，不教怎麼過（`spoken::No::why`）。

use super::args::SaidFrom;
use super::{Ctx, open_reader, report};
use crate::cmd_table::say;
use crate::inbox::door::Door;
use crate::inbox::spoken::{
    NOTE_FIRST, WORDS_FIRST, listed, row_of, spoken_check, where_now, words_first,
};
use crate::inbox::wire::PressAsk;
use crate::read_file;
use crate::store::codes::label;
use crate::store::facts::{MergeFacts, ReturnedBy};
use crate::store::read::Reader;
use crate::store::snap::Side;
use crate::store::spoken::{self, At, Button, Kind, ticket};
use crate::store::{AutoBlocked, JobId, MOST_AUTO, Read, StoreError, ThroughStop};
use crate::typed::TICKET;
use crate::web::data;
use crate::web::press::table::{self, Seen};
use foreman_core::needs_you::GateKind;

/// 他那句話的檔最多讀多大。為什麼是 64 KiB：要核對的是他打的一則訊息，真的打字很少超過幾 KB；
/// 太大的多半是帶錯檔，讀了也對不到。什麼時候放開：真的有他打的整則超過這個大小、因此不收時。
const SAID_MAX: u64 = 64 * 1024;

pub fn run(
    ctx: &Ctx,
    job: JobId,
    action: Option<&str>,
    said: Option<SaidFrom>,
    ticket: Option<String>,
    note: Option<String>,
) -> u8 {
    let Some(action) = action else {
        return list(ctx, job).unwrap_or_else(|e| report(ctx, &e));
    };
    let said = match said {
        None => {
            return look(ctx, job, action, note.as_deref()).unwrap_or_else(|e| report(ctx, &e));
        }
        Some(SaidFrom::Text(t)) => t,
        Some(SaidFrom::File(f)) => match read_file::read_linked(&f, SAID_MAX) {
            Ok(bytes) => String::from_utf8_lossy(&bytes).into_owned(),
            Err(e) => {
                eprintln!("讀不到 {}：{e}", f.display());
                return 2;
            }
        },
    };
    // 按完狀態就換了，動詞要照按之前停在哪裡講。
    let at = read(ctx, job)
        .ok()
        .flatten()
        .map(|f| f.at)
        .unwrap_or_default();
    let ask = PressAsk {
        job,
        action: action.to_string(),
        said,
        ticket,
        note,
    };
    let sent = Door::open_existing(&ctx.db, super::clock()).and_then(|d| d.press(&ctx.db, ask));
    match sent {
        Ok(v) => {
            say(&format!(
                "替使用者{}了工作 {job}（第 {v} 版）。",
                what(action, &at)
            ));
            0
        }
        Err(e) => report(ctx, &e),
    }
}

/// 一顆按鈕做什麼，給人看的動詞。`direction_ok` 停在小修的〔開始〕是按〔開始〕。
fn what(action: &str, at: &[At]) -> &'static str {
    match action {
        "direction_ok" if at.contains(&At::Gate(GateKind::ConfirmStart)) => "按〔開始〕",
        "direction_ok" => "核准方向",
        "mockup_accept" => "核准示意圖",
        "plan_approve" => "核准計畫",
        "pr_merge" => "合併",
        "place_drop" => "放棄",
        "direction_change" => "退回方向",
        "mockup_comment" => "退回示意圖",
        "plan_return" => "退回計畫",
        "pr_return" => "退回 PR",
        _ => "按",
    }
}

/// 這件讀到的樣子；現在沒有能替他按的地方是 `None`。
fn read(ctx: &Ctx, job: JobId) -> Result<Option<Found>, StoreError> {
    let Some(reader) = open_reader(&ctx.db)? else {
        return Err(StoreError::Missing(ctx.db.clone()));
    };
    let now = super::now();
    let Some((read, side)) = data::for_press(&reader, job, now)? else {
        return Err(StoreError::NoSuchJob(job));
    };
    let at = where_now(&read, &data::seen(&read, &side, now));
    if at.is_empty() {
        return Ok(None);
    }
    let code = reader.code(job)?;
    Ok(Some(Found {
        reader,
        read,
        side,
        at,
        name: label(job, code.as_deref()),
        now,
    }))
}

struct Found {
    reader: Reader,
    read: Read,
    side: Side,
    /// 現在在哪（`inbox::spoken::where_now`）。
    at: Vec<At>,
    name: String,
    now: crate::store::Millis,
}

impl Found {
    fn seen(&self) -> Seen<'_> {
        data::seen(&self.read, &self.side, self.now)
    }
}

/// 現在能替他按哪幾顆。
fn list(ctx: &Ctx, job: JobId) -> Result<u8, StoreError> {
    let Some(f) = read(ctx, job)? else {
        say(&format!("工作 {job} 現在沒有能替使用者按的。"));
        return Ok(0);
    };
    let seen = f.seen();
    let mut can: Vec<String> = Vec::new();
    for b in spoken::BUTTONS.iter().filter(|b| f.at.contains(&b.at)) {
        let ok = row_of(b).is_some_and(|r| r.judge(&seen).is_ok());
        let line = format!("{}（{}）", b.action, what(b.action, &f.at));
        if ok && !can.contains(&line) {
            can.push(line);
        }
    }
    if can.is_empty() {
        say(&format!("{} 現在沒有能替使用者按的。", f.name));
    } else {
        say(&format!("{} 現在能替使用者按：{}", f.name, can.join("、")));
    }
    Ok(0)
}

/// 看：核准、合併、〔開始〕、放棄印現在這一版與票。
fn look(ctx: &Ctx, job: JobId, action: &str, note: Option<&str>) -> Result<u8, StoreError> {
    let no = |why: &str| StoreError::SpokenRefused {
        job,
        why: why.to_string(),
    };
    let f = read(ctx, job)?.ok_or_else(|| no("這件現在沒停在要你按的關卡"))?;
    let button = listed(action, &f.at).ok_or_else(|| no(spoken::NOT_LISTED))?;
    if button.kind == Kind::SendBack {
        say("退回不用先看：把使用者打的整則用 --said-file 帶上送出。");
        return Ok(0);
    }
    if button.kind == Kind::Drop && note.is_none_or(|n| n.trim().is_empty()) {
        return Err(no(NOTE_FIRST));
    }
    let t = ticket_of(&f, button, note)?.ok_or_else(|| no("這件現在的狀態不收這個動作"))?;
    let mut out = match action {
        "pr_merge" => merge_lines(&f)?,
        "place_drop" => drop_lines(&f, note.unwrap_or_default())?,
        _ => text_lines(&f, job, action)?,
    };
    out.push(
        "把上面講給使用者聽，這一則只講這一件、不提別件；他打字說好，再帶他打的整則送出。"
            .to_string(),
    );
    if button.kind == Kind::Drop {
        out.push("送出時 --note 帶同一句原因：原因一改票就對不上，要重看重講。".to_string());
    }
    out.push(format!("{TICKET}{t}"));
    say(&out.join("\n"));
    Ok(0)
}

/// 計畫、方向（含小修的〔開始〕）、示意圖：印全文。
fn text_lines(f: &Found, job: JobId, action: &str) -> Result<Vec<String>, StoreError> {
    let texts = f
        .reader
        .texts_shown(&[job])?
        .remove(&job)
        .unwrap_or_default();
    let full = |kind: &str| {
        texts
            .iter()
            .find(|t| t.kind == kind)
            .map(|t| t.body.clone())
    };
    let mut out = Vec::new();
    match action {
        "plan_approve" => {
            out.push("## 計畫全文".to_string());
            out.extend(full("plan"));
            out.push("## 審查結論".to_string());
            out.extend(full("review"));
        }
        "direction_ok" if f.at.contains(&At::Gate(GateKind::ConfirmStart)) => {
            out.push("## 要改什麼（全文）：他說好就按〔開始〕，之後不再停下對方向".to_string());
            out.extend(full("direction"));
        }
        "direction_ok" => {
            out.push("## 方向全文".to_string());
            out.extend(full("direction"));
        }
        _ => match &f.side.mockup {
            Some(mock) => {
                out.push(format!("## 第 {} 版示意圖：請他打開圖看過再問", mock.n));
                out.push(mock.images.clone());
            }
            None => out.push("還沒有示意圖。".to_string()),
        },
    }
    Ok(out)
}

/// 合併：PR、合併卡「控制程式量到的」那塊、做到好停在這裡的原因、卡上還沒處理的話。
fn merge_lines(f: &Found) -> Result<Vec<String>, StoreError> {
    let seen = f.seen();
    let mut out = vec!["## 合併".to_string()];
    if let Some(pr) = &f.side.pr {
        out.push(format!(
            "PR #{}（{}）：{}",
            pr.number,
            pr_state(&pr.state),
            pr.url
        ));
    }
    let Read::Ok(r) = &f.read else {
        return Ok(out);
    };
    let (facts, stop) = f.reader.one_read(|s| {
        let table = s.panel_table(r)?;
        let walked = s.walked(r)?;
        let facts = s.merge_facts(r, table.as_ref(), walked.as_ref())?;
        let stop = match seen.through().is_some() && seen.stopped_at_merge() {
            true => s.through_stop(r)?,
            false => None,
        };
        Ok((facts, stop))
    })?;
    if let Some(facts) = &facts {
        out.extend(fact_lines(facts));
    }
    if let Some(stop) = &stop {
        out.push(format!(
            "〔做到好〕開著卻停在這裡，因為：{}",
            stop_words(stop)
        ));
    }
    let talking = seen.talking();
    if !talking.is_empty() {
        out.push(format!("還在談、沒談定的事 {} 件：", talking.len()));
        out.extend(talking.iter().map(|t| format!("- {}", t.gist)));
    }
    let words = seen.words();
    if !words.is_empty() {
        out.push(format!(
            "他在〔對話〕說過、還沒有 AI 照做的話 {} 句：",
            words.len()
        ));
        out.extend(words.iter().map(|w| format!("- {}", w.line.text)));
    }
    if words_first(&seen) {
        out.push(format!("{WORDS_FIRST}。"));
    }
    Ok(out)
}

fn pr_state(state: &str) -> &str {
    match state {
        "checking" => "檢查中",
        "mergeable" => "檢查過了、可以合",
        "merged" => "已經在 GitHub 上合掉",
        "closed" => "已經關掉",
        other => other,
    }
}

/// 合併卡「控制程式量到的」那塊，每格一行；讀法同面板（`web/data/panel.rs` 的 `facts`）。
fn fact_lines(f: &MergeFacts) -> Vec<String> {
    let mut out = Vec::new();
    if let Some(n) = f.changed_lines {
        out.push(format!("改了 {n} 行"));
    }
    if let Some(r) = f.review {
        let last = match r.last {
            Some(true) => "最後一次說可以",
            Some(false) => "最後一次說不行",
            None => "還沒有結論",
        };
        out.push(format!("審程式的 AI 交回 {} 次，{last}", r.times));
        if r.stale {
            out.push("最後一次改完之後還沒有再審過".to_string());
        }
        out.push(match r.latest {
            true => "PR 上就是控制程式最後做出來的那一版".to_string(),
            false => "還沒確認 PR 上是不是控制程式最後做出來的那一版".to_string(),
        });
    }
    if !f.returned.is_empty() {
        let each = f.returned.iter().map(|(by, n)| {
            let by = match by {
                ReturnedBy::You => "使用者退回",
                ReturnedBy::Retry => "重試",
                ReturnedBy::Step(name) => name.as_str(),
                ReturnedBy::Program => "程式自己退回",
            };
            format!("{by} {n} 次")
        });
        out.push(format!(
            "退回重寫程式：{}",
            each.collect::<Vec<_>>().join("、")
        ));
    }
    for (q, a) in &f.defaulted {
        out.push(format!("他沒回、照預設做的題：{q} → {a}"));
    }
    let only = &f.only_you;
    if only.total > 0 {
        let files = only.files.join("、");
        out.push(format!(
            "改到他指定要本人按〔合併〕的檔 {} 個：{files}（他親口說要合、你代按的也算他按過）",
            only.total
        ));
    }
    out
}

/// 〔做到好〕停在合併的原因，給 AI 講給他聽的一句；畫面那份在 `web/js/text.js` 的 `THROUGH_STOP`。
fn stop_words(stop: &ThroughStop) -> String {
    let lines = |raw: &str| raw.lines().collect::<Vec<_>>().join("；");
    match stop {
        ThroughStop::StillTalking(raw) => format!("還有事情沒談定：{}", lines(raw)),
        ThroughStop::NotLatest => "PR 上的不是控制程式最後做出來的那一版".to_string(),
        ThroughStop::NotReviewed(b) => blocked_words("最後一次改完之後，還沒有另一個 AI 審過", *b),
        ThroughStop::CriteriaChanged(b) => blocked_words("審過之後他改了完成條件", *b),
        ThroughStop::OldTable => "這件照舊的步驟表做，判斷不了該不該先給他看".to_string(),
        ThroughStop::Guarded(file) if file.is_empty() => "改到自動檢查的設定或檢查腳本".to_string(),
        ThroughStop::Guarded(file) => format!("改到自動檢查的設定或檢查腳本：{file}"),
        ThroughStop::LookFirst(said) if said.is_empty() => {
            "審程式的 AI 沒說要不要先給他看".to_string()
        }
        ThroughStop::LookFirst(said) => format!("審程式的 AI 說要先給他看：{said}"),
        ThroughStop::UiNotSeen => {
            "改到畫面，開工前說不用畫示意圖，他還沒看過改完的畫面".to_string()
        }
        ThroughStop::Others => "PR 裡有別人推的提交，沒有審過".to_string(),
        ThroughStop::OnlyYou => "改到他指定要自己按〔合併〕的檔".to_string(),
        ThroughStop::JustSettled(raw) => format!("剛談定的事，程式可能還沒照著改：{}", lines(raw)),
        ThroughStop::WordsWaiting(b) => blocked_words("他在〔對話〕說的話還沒有 AI 讀到", *b),
        ThroughStop::Unsorted => "他在〔對話〕說的話 AI 讀過，還沒有人看過談定了沒".to_string(),
    }
}

/// 程式會自己退回的那三種，沒退、停下的原因接在後面；畫面那份在 `web/js/text.js` 的 `THROUGH_BLOCKED`。
fn blocked_words(why: &str, blocked: Option<AutoBlocked>) -> String {
    match blocked {
        None => why.to_string(),
        Some(AutoBlocked::SameRound) => format!("{why}。同一版已經自動退回過一次，這次停下等他"),
        Some(AutoBlocked::TooMany) => format!("{why}。已經自動退回 {MOST_AUTO} 次，這次停下等他"),
    }
}

/// 放棄：會做哪些事，照放棄當下收尾的程式（README〈放棄〉）與面板〔放棄〕旁寫的剩事。
fn drop_lines(f: &Found, note: &str) -> Result<Vec<String>, StoreError> {
    let seen = f.seen();
    let mut out = vec!["## 放棄".to_string()];
    let scope = [GateKind::OverSize, GateKind::Outside];
    if scope.iter().any(|g| f.at.contains(&At::Gate(*g))) {
        out.push("這會取消整件：要改的比說好的多，放棄就是整件不做，沒有別的退路。".to_string());
    }
    match &f.side.pr {
        Some(pr) if pr.state != "merged" && pr.state != "closed" => {
            out.push(format!("關掉 PR #{}。", pr.number));
        }
        Some(pr) => out.push(format!(
            "PR #{} {}，不用關。",
            pr.number,
            pr_state(&pr.state)
        )),
        None => {}
    }
    out.push(
        "有 GitHub 分支的，還沒推的改動先推到這件的分支，分支不刪，之後找得回；還沒開分支的（計畫階段）、專案沒接 GitHub 的沒有地方可推。"
            .to_string(),
    );
    out.push(
        "一天後，AI 改程式用的兩份資料夾這一天沒人動過才刪；動過就留著等他自己處理。".to_string(),
    );
    if let Read::Ok(r) = &f.read
        && let Some(run) = r.row.job.status.run()
    {
        let kids = f.reader.children(r.row.id, run)?;
        if !kids.is_empty() {
            let ids: Vec<String> = kids.iter().map(ToString::to_string).collect();
            out.push(format!(
                "底下還沒結束的 {} 件（工作 {}）會跟著放棄。",
                kids.len(),
                ids.join("、")
            ));
        }
    }
    let flags = &table::buttons(&seen)["B23"];
    if flags["settles"] == serde_json::json!(true) {
        let job = match &f.read {
            Read::Ok(r) => r.row.id,
            Read::Unreadable(u) => u.id,
        };
        let n = f.reader.became_from(job)?.len();
        if n > 0 {
            out.push(format!(
                "它是從別件剩下的事開出來的：那 {n} 件剩下的事一起記成不用做。"
            ));
        }
    }
    if flags["drops_list"] == serde_json::json!(true) {
        out.push("結論還沒收掉：結論列的剩下的事一起記成不用做。".to_string());
    }
    out.push(format!("原因記成：{}", note.trim()));
    Ok(out)
}

/// 這一顆照現在這一版算的票；讀不出來、現在的狀態不收、放棄沒帶原因時是 `None`。
fn ticket_of(f: &Found, b: &Button, note: Option<&str>) -> Result<Option<String>, StoreError> {
    let Read::Ok(r) = &f.read else {
        return Ok(None);
    };
    let seen = f.seen();
    let Some(row) = row_of(b).filter(|row| row.judge(&seen).is_ok()) else {
        return Ok(None);
    };
    let check = spoken_check(b, row, &seen, note);
    Ok(check.map(|c| ticket(&f.name, r.row.version, b.action, &c)))
}

/// 接手時附票的關卡：接手已經印過這三關的全文，他說好就能直接帶票送出。
/// 合併、小修的〔開始〕、放棄不附：接手沒印改了幾行、指定的檔、放棄會做什麼，要 AI 先跑「看」。
const TAKEOVER_TICKET: &[GateKind] = &[
    GateKind::ConfirmDirection,
    GateKind::Mockup,
    GateKind::ApprovePlan,
];

/// 接手時附在最後的那幾行：停在方向、示意圖、計畫三關時，核准那顆的票。
pub(super) fn takeover_lines(ctx: &Ctx, job: JobId) -> Result<Vec<String>, StoreError> {
    let Some(f) = read(ctx, job)? else {
        return Ok(Vec::new());
    };
    let gates = TAKEOVER_TICKET.iter().map(|g| At::Gate(*g));
    let Some(at) = gates.into_iter().find(|a| f.at.contains(a)) else {
        return Ok(Vec::new());
    };
    let b = spoken::BUTTONS
        .iter()
        .find(|b| b.at == at && b.kind == Kind::Approve);
    let Some(b) = b else {
        return Ok(Vec::new());
    };
    let Some(t) = ticket_of(&f, b, None)? else {
        return Ok(Vec::new());
    };
    Ok(vec![
        format!(
            "\n## 替他按\n他聽完上面這版說好，就照這行送出（{}）：`{}`",
            what(b.action, &f.at),
            super::takeover::command(
                ctx,
                &format!(
                    "press {} {} --ticket {t} --said-file <他打的整則>",
                    f.name, b.action
                )
            )
        ),
        format!("{TICKET}{t}"),
    ])
}
