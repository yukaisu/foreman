//! 把工作的去處、狀態、歷史印成中文。
//!
//! 正本是 `foreman-core` 的型別（`decide.rs`、`place.rs`）；這裡每一種各寫一句，`match` 寫滿、不寫 `_ =>`，
//! 那邊多一種時這裡編譯不過，不會悄悄印不出來。

use super::Ctx;
use crate::guard::BY_AUTO_MODE;
use crate::inbox::wire::Waiting;
use crate::store::ADD_AGAIN_MIN;
use crate::store::PUT_BACK;
use crate::store::codes::label;
use crate::store::denials::DeniedRow;
use crate::store::helpers::{HelperRow, ROUND};
use crate::store::snap::AccountRow;
use crate::store::stall::{self, Ring, Shown, StallCheck, due_at};
use crate::store::{
    By, Conclusion, JobId, LOOK_EDITOR, LOOK_YOU, LeftoverRow, Mark, Millis, NO_PROJECT, Read,
    Readable, RunRow, StoreError, WrapUp, mainline_fix,
};
use crate::store::{HOW_AUTO, HOW_KEPT};
use crate::taipei;
use crate::worker::account_switch::AccountSwitch;
use crate::worker::stall::{LOOKS_MAX, Look};
use foreman_core::card::type_name;
use foreman_core::decide::{
    AutoWhy, Note, RecoverHow, STUCK_HOURS, Skip, Status, WakeWhy, Why, wake_again_after,
};
use foreman_core::place::Place;
use foreman_core::said::depth_name;
use foreman_core::start::Waited;
use foreman_core::table::{Body, Table, Value};
use std::collections::BTreeMap;

/// 格子怎麼稱呼。讀得回步驟表就印表裡的 id（關卡另有標題），讀不回來只印序號。
/// 歷史裡換過版的工作，換版前後的格子要照各自那一版稱呼：遇到 `TableSwitched` 時呼叫 `switch_to` 換表。
/// `labels` 是凍結內容的指紋 → 「demo-gates 表第 2 版」，印換版那一筆用；沒給的印「另一版」。
pub struct Steps<'a> {
    table: Option<&'a Table>,
    labels: BTreeMap<String, String>,
}

impl<'a> Steps<'a> {
    pub fn new(table: Option<&'a Table>) -> Steps<'a> {
        Steps {
            table,
            labels: BTreeMap::new(),
        }
    }

    pub fn with_labels(table: Option<&'a Table>, labels: BTreeMap<String, String>) -> Steps<'a> {
        Steps { table, labels }
    }

    pub fn switch_to(&mut self, table: Option<&'a Table>) {
        self.table = table;
    }

    fn label(&self, fingerprint: &str) -> String {
        self.labels
            .get(fingerprint)
            .cloned()
            .unwrap_or_else(|| "另一版".to_string())
    }

    /// 「第 N 格 id」（N 從 1 算）。
    pub fn name(&self, step: usize) -> String {
        match self.table.and_then(|t| t.steps.get(step)) {
            Some(s) => format!("第 {} 格 {}", step.saturating_add(1), s.id),
            None => format!("第 {} 格", step.saturating_add(1)),
        }
    }

    /// 這一格是不是叫 AI 做的；讀不回步驟表、沒有這一格都算不是（不知道就不說「沒寫」）。
    pub fn is_ai(&self, step: usize) -> bool {
        self.table
            .and_then(|t| t.steps.get(step))
            .is_some_and(|s| matches!(s.body, Body::Ai { .. }))
    }

    /// 這一格第幾次退回之後換人審；沒寫、讀不回步驟表是空的。
    fn fresh_after(&self, step: usize) -> Option<u32> {
        self.table.and_then(|t| t.steps.get(step))?.fresh_after()
    }

    /// 停在收尾時前面做完了什麼：改程式的是合併，不收改檔的表（討論、量測、寫文件）是寫好結論。
    fn wrapped(&self) -> &'static str {
        if self.table.is_some_and(|t| t.no_changes) {
            "結論寫好了"
        } else {
            "程式已合併"
        }
    }

    /// 跟 `name` 一樣，關卡多帶標題：「第 N 格 id「標題」」。
    pub fn titled(&self, step: usize) -> String {
        let title = self.table.and_then(|t| match &t.steps.get(step)?.body {
            Body::Gate { title, .. } => Some(title.as_str()),
            Body::Ai { .. } | Body::Program { .. } | Body::Children { .. } => None,
        });
        match title {
            Some(t) => format!("{}「{t}」", self.name(step)),
            None => self.name(step),
        }
    }
}

pub fn place(p: Place) -> &'static str {
    match p {
        Place::Undecided => "還沒決定哪週做",
        Place::Later => "以後",
        Place::ThisWeek => "本週",
        Place::Paused => "暫停",
        Place::Done => "做完",
        Place::Dropped => "放棄",
    }
}

/// 第一行的去處：放棄的有原因就接「（原因：…）」。
pub fn place_with_reason(p: Place, reason: Option<&str>) -> String {
    match reason {
        Some(r) => format!("{}（原因：{r}）", place(p)),
        None => place(p).to_string(),
    }
}

/// 第二行的主線那一格。
pub fn stream(s: Option<&str>) -> String {
    match s {
        Some(s) => format!("主線 {s}"),
        None => "沒有主線".into(),
    }
}

/// `job show` 的截止日那行：「截止日：2027-01-08（12/31 編輯器裡的 AI 改：1/8 Mac 要到手）」；
/// 開工作時就填的（原因空著）寫「（12/31 開工作時填的）」，開工作那條分不出是誰，不寫誰。
pub fn due_line(due: &crate::store::DueRow) -> String {
    let day = crate::taipei::month_day(due.at);
    let when = match &due.why {
        None => format!("{day} 開工作時填的"),
        Some(why) => {
            let who = if due.editor {
                "編輯器裡的 AI "
            } else {
                "使用者"
            };
            format!("{day} {who}改：{}", plain(why))
        }
    };
    format!("截止日：{}（{when}）", due.due)
}

/// 第二行的子專案那一格；整個專案算別的專案的子專案時寫「那個專案／子專案」。
pub fn sub(job_project: &str, sub: &crate::store::Sub) -> String {
    if sub.project == job_project {
        format!("子專案 {}", plain(&sub.name))
    } else {
        format!("子專案 {}／{}", plain(&sub.project), plain(&sub.name))
    }
}

/// 讀不出來的工作存著的去處原文：讀得懂就照一般的說法（放棄的有原因就接上），壞的可能就是它，讀不懂才印原文。
pub fn stored_place(raw: &str, reason: Option<&str>) -> String {
    Place::parse(raw).map_or_else(
        || format!("去處存的是 {raw}"),
        |p| place_with_reason(p, reason),
    )
}

pub fn status(s: &Status, steps: &Steps) -> String {
    match s {
        Status::Pending => "還沒開始".into(),
        Status::Ready { step } => format!("準備判斷{} 做不做", steps.name(*step)),
        Status::Running { step, run } => {
            format!("{} 正在做（執行編號 {run}）", steps.name(*step))
        }
        Status::WaitingYou {
            step,
            why: Why::WrapUp,
            ..
        } => format!("停在{}：{}", steps.titled(*step), why_text(&Why::WrapUp)),
        Status::WaitingYou { step, why, .. } => {
            // 格子 id 是英文，後面隔一格；關卡標題的「」已經隔開了。
            let at = steps.titled(*step);
            let gap = if at.ends_with('」') { "" } else { " " };
            format!("停在{at}{gap}等你：{}", why_text(why))
        }
        Status::WaitingChildren {
            step, open: true, ..
        } => format!("{} 管著底下的工作", steps.name(*step)),
        Status::WaitingChildren { step, .. } => {
            format!("{} 在等子工作做完", steps.name(*step))
        }
        Status::Halted { step } => {
            format!("{} 做到一半被停掉，按開始從這一格重做", steps.name(*step))
        }
        Status::Done => "走完了".into(),
        Status::Cancelled => "取消了".into(),
    }
}

/// 一件工作在哪一步（不看在等什麼，那個見 `where_at`）：按過開始、還在等開始的寫「按過開始、在等」，
/// 其他照 `status`。
/// 停在收尾的（`wrap_up` 有值）寫剩幾件，不寫等你。
/// 談定的事還差交代、還在談的寫幾件、第一條是什麼（補完會怎樣由 `job show`、接手另外印）。
pub fn row_status(
    s: &Status,
    wrap_up: Option<&WrapUp>,
    place: Place,
    started: bool,
    steps: &Steps,
) -> String {
    if let Some(w) = wrap_up {
        let done = steps.wrapped();
        return match w {
            WrapUp::Open(0) => "剩下的事都處理完了，拉回本週按開始就結束".into(),
            WrapUp::Open(n) => format!("{done}，還有 {n} 件剩下的事沒處理"),
            WrapUp::Settled(p) if p.left > 0 => {
                format!(
                    "{done}，談定的 {} 件還沒交代（{}）",
                    p.left,
                    plain(&p.first)
                )
            }
            WrapUp::Settled(p) => {
                format!("{done}，還有 {} 件還在談（{}）", p.talking, plain(&p.first))
            }
            WrapUp::NoList if place == Place::ThisWeek && started => {
                format!("{done}，沒有交過剩下的事清單，看過再核准")
            }
            WrapUp::NoList => {
                format!("{done}，沒有交過剩下的事清單，拉回本週按開始，看過再核准")
            }
        };
    }
    if *s == Status::Pending && place == Place::ThisWeek && started {
        "按過開始、在等".into()
    } else {
        status(s, steps)
    }
}

/// 寫著「正在做」、其實在等的那一格（`w` 是控制程式說的標籤與那一句，字跟網頁一樣）。不是在做的回 `None`。
pub fn waiting_status(s: &Status, w: &Waiting, steps: &Steps) -> Option<String> {
    let Status::Running { step, run } = s else {
        return None;
    };
    Some(format!(
        "{} {}（執行編號 {run}）：{}",
        steps.name(*step),
        plain(&w.label),
        plain(&w.raw)
    ))
}

/// 一件工作停在哪：`job list`、`job show` 第一行、統籌工作底下的清單共用。
/// `w` 是控制程式說它在等什麼；沒有（沒在等、控制程式沒開）就照狀態寫。
/// 停下了、另一個 AI 還在查、查完可能由程式自己處理的（`You::checking`）不說等你：指揮線的 AI 與使用者看清單時，
/// 不會把還在查的當成在等他。不寫幾點有結果：`job show` 最後查原因那行寫了。
pub fn where_at(r: &Readable, w: Option<&Waiting>, steps: &Steps, now: Millis) -> String {
    let row = &r.row;
    let status = &row.job.status;
    if let (Some(you), Status::WaitingYou { step, why, .. }) = (&r.you, status)
        && you.checking(now)
    {
        return format!(
            "停在{}，另一個 AI 在查原因，查完要你決定才找你：{}",
            steps.titled(*step),
            why_text(why)
        );
    }
    w.and_then(|w| waiting_status(status, w, steps))
        .unwrap_or_else(|| row_status(status, r.wrap_up.as_ref(), row.place, row.started, steps))
}

/// 統籌工作底下的一件：編號（右對齊 4 格）、停在哪、標題。換行換成空格，一件只佔一行。
pub fn child_line(id: JobId, status: &str, title: &str) -> String {
    format!("{id:>4}  {status} · {title}").replace(['\r', '\n'], " ")
}

/// 為什麼叫 AI 起來看，一句。歷史與題目共用。
pub fn wake_why(why: &[WakeWhy]) -> String {
    let all: Vec<String> = (why.iter())
        .map(|w| match w {
            WakeWhy::Ended { job } => format!("工作 {job} 結束了"),
            WakeWhy::Said { .. } => "使用者說了話".to_string(),
            WakeWhy::AllDone => "底下的工作全部結束了".to_string(),
            WakeWhy::Stuck { job, .. } => {
                format!("工作 {job} 停下等使用者超過 {STUCK_HOURS} 小時")
            }
            WakeWhy::Due { .. } => "排的時間到了".to_string(),
            WakeWhy::AddAgain { .. } => "上次要做的調整沒做成".to_string(),
        })
        .collect();
    all.join("、")
}

/// 誰收的。
fn who(actor: Option<&str>) -> &'static str {
    match actor.and_then(By::parse) {
        Some(By::Web) => "網頁登記的",
        Some(By::Cli) => "指令登記的",
        Some(By::Program) | None => "程式收的",
    }
}

/// 清單上寫的原因；原因是專案還沒對到主線時，接上怎麼補。原因存著、也印在網頁上，所以裡面沒有指令，只在這裡接。
pub fn with_fix(ctx: &Ctx, project: &str, note: &str) -> String {
    let no_line = StoreError::NoMainline {
        project: project.to_string(),
        given: None,
        all: Vec::new(),
    };
    // 「不分專案」對不到主線，沒有指令可以補。
    if project == NO_PROJECT || !note.ends_with(&no_line.to_string()) {
        return plain(note);
    }
    let fix = mainline_fix(project, |rest| ctx.mainline_cmd(rest));
    plain(&format!("{note}，{fix}"))
}

/// 剩下的事那一段，一件一到三行；沒有就是空的。AI 寫的字過 `plain`（只佔一行、不帶控制字元）。
pub fn leftover_lines(ctx: &Ctx, project: &str, all: &[LeftoverRow]) -> Vec<String> {
    if all.is_empty() {
        return Vec::new();
    }
    let named = |(id, title): &(JobId, Option<String>)| match title {
        Some(t) => format!("工作 {id}「{}」", plain(t)),
        None => format!("工作 {id}"),
    };
    let mut out = vec![format!("剩下的事（{} 件）：", all.len())];
    for l in all {
        let how = plain(l.how.as_deref().unwrap_or_default());
        let listed = l.chore.as_ref().map(|(n, over)| match over {
            Some(over) => format!("小事清單第 {n} 件{}", plain(over)),
            None => format!("在小事清單第 {n} 件"),
        });
        let kind = match (l.state.as_str(), l.kind.as_str()) {
            ("done", _) if listed.is_some() => listed.as_deref().unwrap_or_default(),
            ("done", _) if how.starts_with(PUT_BACK) => "沒做成",
            ("done", _) => "做完了",
            ("dropped", _) => "劃掉了",
            ("job", _) => "變成工作",
            (_, "ai") => "AI 做得了",
            (_, "later") => "時候沒到",
            (_, "drop") if l.doubt.is_some() => "AI 建議劃掉",
            _ => "要你決定",
        };
        let more = match l.state.as_str() {
            // AI 說有人在做、程式查過的，印是哪件；之後被換掉的印換掉的原因。
            "dropped" if l.doubt.is_none() && how == plain(&l.kind_why) => {
                match (l.drop_as.as_deref(), &l.by_job) {
                    (Some("taken"), Some(job)) => format!("（有人在做：{}）", named(job)),
                    (Some("stale"), _) => format!("（過期了：{how}）"),
                    (Some("duplicate"), _) => format!("（重複：{how}）"),
                    _ => format!("（{how}）"),
                }
            }
            "job" => l
                .became_job
                .as_ref()
                .map(|j| format!("（{}）", named(j)))
                .unwrap_or_default(),
            "done" if l.chore.is_some() => String::new(),
            "done" | "dropped" => format!("（{how}；{}）", who(l.actor.as_deref())),
            _ => String::new(),
        };
        out.push(format!("  {} {kind}：{}{more}", l.id, plain(&l.what)));
        if l.state == "open" {
            out.push(format!(
                "     為什麼：{}　建議：{}",
                plain(&l.why),
                plain(&l.advice)
            ));
        }
        if let Some(note) = l.note.as_deref().filter(|_| l.state == "open" || l.looked) {
            out.push(format!("     {}", with_fix(ctx, project, note)));
        }
        if let Some(queue) = &l.queue {
            out.push(format!("     {queue}"));
        }
        if let Some(why) = &l.not_alone {
            out.push(format!("     AI 看過，說不該自己做：{}", plain(why)));
        }
        if let Some(why) = &l.not_made {
            out.push(format!("     {}", with_fix(ctx, project, why)));
        }
        if let Some(d) = &l.doubt {
            out.push(format!("     AI 說有人在做，查不到：{}", plain(d)));
        }
        if let Some(said) = &l.said {
            out.push(format!("     你說：{}", plain(said)));
        }
    }
    out
}

pub fn why_text(w: &Why) -> String {
    match w {
        Why::Gate => "關卡".into(),
        Why::WrapUp => "等剩下的事處理完".into(),
        Why::Failed { reason } => format!("不過，沒得退了：{reason}"),
        Why::Broken { reason, .. } => format!("沒做完：{reason}"),
        Why::MissingFact { fact } => format!("缺資料 {fact}"),
        Why::ChildCancelled { count } => format!("{count} 件子工作被取消"),
        Why::AfterCancelled { count, .. } => format!("要等的工作有 {count} 件被取消"),
    }
}

pub fn skip(s: &Skip) -> String {
    match s {
        Skip::CondFalse { fact } => format!("條件不成立（{fact}）"),
        Skip::NoChildren => "沒有子工作可開".into(),
        Skip::ApprovedBefore => "先前核准過，不再問".into(),
        Skip::ByYou => "你按了跳過".into(),
        Skip::CiFiles { seen } => ci_skipped(*seen).into(),
    }
}

/// 推上去前看一眼那關跳過的原因。
pub fn ci_skipped(seen: bool) -> &'static str {
    if seen {
        "你看過了，.github/ 的內容沒再變"
    } else {
        "沒改到 .github/"
    }
}

/// 「多等工作 23、不等工作 21」。
fn order_change(added: &[JobId], removed: &[JobId]) -> String {
    let more = added.iter().map(|id| format!("多等工作 {id}"));
    let less = removed.iter().map(|id| format!("不等工作 {id}"));
    more.chain(less).collect::<Vec<_>>().join("、")
}

/// 計畫已經過了才標（或標了、你核准過）的那句。
pub const PLAN_LATE: &str = "這份計畫已經過了，正在做的不受影響；退回重寫時才會停下給使用者看";

/// 誰標的（`plan_looks.who`）。
pub fn look_by(who: &str) -> &'static str {
    match who {
        LOOK_YOU => "使用者標了",
        LOOK_EDITOR => "編輯器裡的 AI 標了",
        _ => "審計畫的 AI 標了",
    }
}

/// 「要使用者本人看計畫：編輯器裡的 AI 標了：會用到正式帳號」。
pub fn plan_mark(mark: &Mark) -> String {
    let mut out = format!("要使用者本人看計畫：{}", look_by(&mark.who));
    if let Some(why) = &mark.why {
        out.push_str(&format!("：{}", plain(why)));
    }
    if let Some(why) = &mark.review_why {
        out.push_str(&format!("；審計畫的 AI 也標了：{}", plain(why)));
    }
    out
}

/// 停在看結論時那一行：第幾版、給使用者看過沒有。那句是 AI 記的，要讓使用者看得出來。
pub fn conclusion_line(c: &Conclusion) -> String {
    match &c.seen {
        Some((said, at)) => format!(
            "結論第 {} 版給使用者看過（{}，AI 記的：{}）",
            c.n,
            taipei::day_clock(*at),
            plain(said)
        ),
        None => format!("結論第 {} 版，還沒給使用者看過", c.n),
    }
}

/// 程式自己退回的原因，一句話（`Note::AutoReturned`）。
fn auto_why(why: AutoWhy) -> &'static str {
    match why {
        AutoWhy::WordsWaiting => "你在〔對話〕說的話還沒有 AI 讀到",
        AutoWhy::CriteriaChanged => "審過之後你改了完成條件",
        AutoWhy::NotReviewed => "最後一次改完還沒審過",
    }
}

/// 歷史的一筆。
#[expect(
    clippy::too_many_lines,
    reason = "每一種歷史紀錄配一段字，拆開反而找不到哪種配哪句"
)]
pub fn note(n: &Note, steps: &Steps) -> String {
    match n {
        Note::Opened => "開了".into(),
        Note::Started => "開始走".into(),
        Note::Skipped { step, why } => format!("{} 跳過：{}", steps.name(*step), skip(why)),
        Note::Entered { step, run, entry } => format!(
            "{} 開始做（第 {entry} 次進這一格，執行編號 {run}）",
            steps.name(*step)
        ),
        Note::Passed { step, .. } => format!("{} 過了", steps.name(*step)),
        Note::WentBack {
            step,
            to,
            nth,
            max,
            reason,
        } => format!(
            "{} 不過，退回{}（第 {nth} 次，最多 {max} 次{}）：{reason}",
            steps.name(*step),
            steps.name(*to),
            if steps.fresh_after(*step) == Some(*nth) {
                "；下一次換一個沒參與的 AI 審"
            } else {
                ""
            }
        ),
        Note::Stopped {
            step,
            why: Why::WrapUp,
            ..
        } => format!("{} 停在收尾：{}", steps.name(*step), why_text(&Why::WrapUp)),
        Note::Stopped { step, why, .. } => {
            format!("{} 停下等你：{}", steps.name(*step), why_text(why))
        }
        Note::Approved { step } => format!("{} 核准了", steps.name(*step)),
        Note::Rejected {
            step,
            to: Some(to),
            note,
        } => format!("{} 退回{}：{note}", steps.name(*step), steps.name(*to)),
        Note::Rejected {
            step,
            to: None,
            note,
        } => {
            format!("{} 退回，取消這件工作：{note}", steps.name(*step))
        }
        Note::Retried { step, to } => {
            format!("{} 再試，從{} 重做", steps.name(*step), steps.name(*to))
        }
        Note::Redone { step, to } => {
            format!(
                "{} 因為改選，回到{} 重做",
                steps.name(*step),
                steps.name(*to)
            )
        }
        Note::Recovered {
            step,
            to,
            how: RecoverHow::Again,
        } => format!(
            "{} 查原因的 AI 判「再跑一次多半會過」，程式自己重跑{}",
            steps.name(*step),
            steps.name(*to)
        ),
        Note::Recovered {
            step,
            to,
            how: RecoverHow::Fix,
        } => format!(
            "{} 查原因的 AI 判「做事的 AI 改得了」，程式帶著查到的原因從{} 重做",
            steps.name(*step),
            steps.name(*to)
        ),
        Note::FactGiven { step, fact } => format!("{} 補上資料 {fact}", steps.name(*step)),
        Note::Finished => "走完了".into(),
        Note::Cancelled => "取消了".into(),
        Note::Halted { step, .. } => format!("{} 做到一半被停掉", steps.name(*step)),
        Note::Moved {
            to: Place::Undecided,
        } => "改回還沒決定哪週做".into(),
        Note::Moved { to } => format!("移到{}", place(*to)),
        Note::StartPressed => "按了開始".into(),
        Note::TakenToEditor { step } => format!("{} 拿到編輯器改", steps.name(*step)),
        Note::HandedBack { step, note } => format!(
            "{} 從編輯器交還，編輯器的 AI 記的改了什麼：{}",
            steps.name(*step),
            plain(note)
        ),
        Note::EditorDropped { step } => format!(
            "{} 在編輯器說不改了，資料夾還原成拿走時的樣子",
            steps.name(*step)
        ),
        Note::Dropped {
            reason,
            merged_into: Some(into),
            ..
        } => format!("放棄了，併進工作 {into}：{reason}"),
        Note::Dropped {
            reason,
            merged_into: None,
            ..
        } => format!("放棄了：{reason}"),
        Note::RepickedLater {
            from,
            text,
            was,
            now,
            ..
        } => format!(
            "從工作 {from} 改選另開：「{}」當時選「{}」，改成「{}」",
            plain(text),
            plain(was),
            plain(now)
        ),
        Note::Reopened { from: Some(n), .. } => {
            format!("從工作 {n} 重新開啟，另開的這件，按〔開始〕才會動")
        }
        Note::Reopened {
            to,
            from: None,
            left,
        } => {
            let left = left
                .map(|n| format!("；工作 {n} 已經不管它了，從那件底下拿掉"))
                .unwrap_or_default();
            format!("重新開啟，放回「{}」{left}", place(*to))
        }
        Note::WorkerLost { step, nth, max, .. } => format!(
            "{} 的工人不見了（連續第 {nth} 次，最多重派 {max} 次）",
            steps.name(*step)
        ),
        Note::QuotaHit { step, .. } => format!(
            "{} 的 AI 撞到額度、先收掉，帳號放開後接著做（不算失敗）",
            steps.name(*step)
        ),
        Note::Stalled { step, .. } => {
            format!("{} 另一個 AI 看過，判定卡住了：停掉重做", steps.name(*step))
        }
        Note::TypeChanged { from: None, to } => format!("類型設成「{}」", type_name(to)),
        Note::TypeChanged {
            from: Some(from),
            to,
        } => format!("類型從「{}」改成「{}」", type_name(from), type_name(to)),
        // 全文太長，改前改後由 `brief_lines` 另外印。
        Note::BriefChanged {
            who,
            purpose,
            about,
            why,
            ..
        } => {
            let who = match who.as_str() {
                LOOK_EDITOR => "編輯器裡的 AI ",
                _ => "使用者",
            };
            let what = brief_what(purpose.is_some(), about.is_some());
            format!("{who}改了{what}，原因：「{}」", plain(why))
        }
        Note::Retitled { from, to } => format!("標題從「{from}」改成「{to}」"),
        Note::DigestJoined { title, .. } => {
            format!(
                "每日整理那天又按了一則〔現在就想試〕，加進這件：{}",
                plain(title)
            )
        }
        Note::StreamChanged {
            from,
            to,
            why,
            editor,
        } => stream_changed(from.as_deref(), to.as_deref(), why.as_deref(), *editor),
        Note::WakeStarted { why, .. } => format!("叫 AI 起來看：{}", wake_why(why)),
        Note::WakeResumed { .. } => "接著看（同一次）".to_string(),
        Note::WakeDone {
            judged,
            memo,
            cut,
            next_at,
            next_bad,
            ..
        } => {
            let mut s = format!("AI 看完了：{judged}");
            if let Some(at) = next_at {
                s.push_str(&format!("\n  {} 再看一次", taipei::day_clock(*at)));
            }
            if let Some(bad) = next_bad {
                s.push_str(&format!("\n  沒有排下次：{bad}"));
            }
            if !memo.is_empty() {
                s.push_str(&format!("\n  留給下次：{memo}"));
            }
            if *cut {
                s.push_str("（備忘太長，後面截掉了）");
            }
            s
        }
        Note::WakeFailed { nth, reason, .. } => {
            let next = match wake_again_after(*nth) {
                Some(m) => format!("{m} 分鐘後再試"),
                None => "先不試，等有新的事再叫".to_string(),
            };
            format!("這次沒看成（第 {nth} 次）：{reason}。{next}")
        }
        Note::ChildAdded {
            job,
            title,
            why: None,
        } => format!("底下加了工作 {job}「{title}」"),
        Note::ChildAdded {
            job,
            title,
            why: Some(why),
        } => format!("AI 在底下加了工作 {job}「{title}」：{why}"),
        Note::AddRefused {
            count,
            changes,
            reason,
            again_at,
        } => {
            let all = if count + changes > 1 { "都" } else { "" };
            let next = match again_at {
                Some(_) => format!("{ADD_AGAIN_MIN} 分鐘後再叫它看一次"),
                None => "先不自動再叫，等有新的事".to_string(),
            };
            let what = match (count, changes) {
                (n, 0) => format!("要加的 {n} 件{all}沒有加"),
                (0, n) => format!("要改先後的 {n} 筆{all}沒有做"),
                (n, m) => format!("要加的 {n} 件、要改先後的 {m} 筆{all}沒有做"),
            };
            format!("AI {what}：{reason}。{next}")
        }
        Note::Attached { to, title, why } => format!("收到工作 {to}「{title}」底下：{why}"),
        Note::ChildAttached {
            job,
            title,
            why,
            by_editor,
        } => {
            let who = if *by_editor {
                "編輯器裡的 AI "
            } else {
                ""
            };
            format!("{who}把工作 {job}「{title}」收到底下：{why}")
        }
        Note::Detached { from, title, why } => {
            format!("從工作 {from}「{title}」底下拿出來：{why}")
        }
        Note::ChildDetached { job, title, why } => {
            format!("底下的工作 {job}「{title}」拿出去了：{why}")
        }
        Note::ChildPlanPassed { job, title } => format!(
            "底下的工作 {job}「{title}」計畫審過，照{}由程式過了",
            grant_name("children_plan")
        ),
        Note::WaitsChanged {
            added,
            removed,
            why,
            by_ai,
            ..
        } => {
            let who = if *by_ai { "統籌工作的 AI " } else { "" };
            format!("{who}改了先後，{}：{why}", order_change(added, removed))
        }
        Note::WaitSet {
            on,
            what,
            until,
            job,
            picked,
        } => {
            let what = what.as_deref().unwrap_or_default();
            let on = match (on.as_str(), until, job) {
                (_, Some(at), _) => format!("等到 {}", crate::taipei::day(*at)),
                (_, _, Some(job)) => format!("等工作 {job} 做完"),
                ("notice", ..) => format!("等你通知：{what}"),
                _ => format!("等外部：{what}"),
            };
            match picked {
                Some(p) => format!("照你選的「{p}」先放著，{on}"),
                None => format!("先放著，{on}"),
            }
        }
        Note::WaitOver { why, job } => match (why.as_str(), job) {
            ("cancelled", Some(job)) => format!("在等的工作 {job} 被放棄了，停下等你"),
            ("met", Some(job)) => format!("在等的工作 {job} 做完了"),
            ("met", None) => "等到那一天了".into(),
            _ => "不再等待".into(),
        },
        Note::ChildWaitsChanged {
            job,
            title,
            added,
            removed,
            why,
            by_ai,
        } => {
            let how = order_change(added, removed);
            if *by_ai {
                format!("AI 改了底下的工作 {job}「{title}」的先後，{how}：{why}")
            } else {
                format!("底下的工作 {job}「{title}」改了先後，{how}：{why}")
            }
        }
        Note::TableSwitched {
            from,
            to,
            how,
            step,
            why,
        } => {
            let (from, to) = (steps.label(from), steps.label(to));
            match (how.as_str(), step) {
                ("undo", _) => format!("換回 {to}（原本 {from}）：{why}"),
                (_, Some(step)) => format!(
                    "換到 {to}（原本 {from}），退回{} 重做：{why}",
                    steps.name(*step)
                ),
                _ => format!("換到 {to}（原本 {from}），照新版接著走：{why}"),
            }
        }
        Note::CriteriaGiven {
            step,
            count,
            after_lock: false,
            ..
        } => format!(
            "{} 交了完成條件 {count} 條（草稿，核准時鎖住）",
            steps.name(*step)
        ),
        Note::CriteriaGiven {
            step,
            count,
            after_lock: true,
            ..
        } => format!(
            "{} 交了完成條件 {count} 條；條件已經鎖住，跟鎖住的不同時要你核准才換上",
            steps.name(*step)
        ),
        Note::CriteriaLocked {
            step,
            version,
            items,
            approved,
        } => {
            let how = if *approved {
                "核准時鎖住"
            } else {
                "沒經過核准，照表鎖住"
            };
            format!(
                "{} {how}完成條件第 {version} 版（{} 條）：{}",
                steps.name(*step),
                items.len(),
                numbered(items)
            )
        }
        Note::NoCriteria { step } => {
            format!(
                "{} 要鎖完成條件，但沒有格子交過，照常往下",
                steps.name(*step)
            )
        }
        Note::CriteriaChanged {
            version,
            items,
            why,
        } => format!(
            "完成條件改成第 {version} 版（{} 條），理由：{why}：{}",
            items.len(),
            numbered(items)
        ),
        Note::Judged {
            step,
            version,
            met,
            not_met,
            cant_tell,
            by_checks,
            ..
        } => {
            let mut s = format!(
                "{} 照完成條件第 {version} 版逐條判：達到 {met} 條、沒達到 {not_met} 條、看不出來 {cant_tell} 條",
                steps.name(*step)
            );
            if *by_checks > 0 {
                s.push_str(&format!(
                    "（其中 {by_checks} 條只差檢查結果，等自動檢查跑完由程式查）"
                ));
            }
            s
        }
        Note::RiskSet { from, to } => format!("風險從{}改成{}", risk(from), risk(to)),
        Note::PlanLookSet {
            who,
            why,
            risk_from,
        } => {
            let why = why.as_deref().map(|w| format!("：{}", plain(w)));
            let risk = risk_from
                .as_deref()
                .map(|r| format!("（風險從{}改成高）", risk(r)));
            format!(
                "{}，計畫要使用者本人看{}{}",
                look_by(who),
                why.unwrap_or_default(),
                risk.unwrap_or_default()
            )
        }
        Note::PlanLookCleared { risk_to } => match risk_to {
            Some(to) => format!("拿掉了「計畫要使用者本人看」，風險改成{}", risk(to)),
            None => "拿掉了「計畫要使用者本人看」".to_string(),
        },
        // 〔做到好〕是按鈕，不是勾選框。
        Note::Granted { what, on, .. } if what == "through" => match on {
            true => format!("按了{}", grant_name(what)),
            false => format!("{}停了", grant_name(what)),
        },
        Note::Granted {
            what,
            label: Some(label),
            ..
        } => format!(
            "按〔方向對〕時一起勾了{}（標籤是「{}」）",
            grant_name(what),
            depth_name(label).unwrap_or(label)
        ),
        Note::Granted { what, on, .. } => {
            let did = if *on { "勾了" } else { "取消勾" };
            format!("{did}{}", grant_name(what))
        }
        Note::GrantPassed { step, what } => {
            format!("{} 照{}由程式過了", steps.name(*step), grant_name(what))
        }
        Note::AgreedPassed {
            step,
            from,
            main,
            places,
        } => {
            // 檔名是 AI 取的：控制字元換成空白，不讓它在終端機多出一行。
            let list: Vec<String> = (places.iter())
                .map(|p| {
                    let path = p.path.replace(|c: char| c.is_control(), " ");
                    format!("{path} {} 處（共 {} 行）", p.n, p.lines)
                })
                .collect();
            format!(
                "{} 照你先前同意的那一版（{}）由程式過了：之後只多了主分支的內容（到 {}）與解衝突的地方：{}",
                steps.name(*step),
                from.get(..7).unwrap_or(from),
                main.get(..7).unwrap_or(main),
                list.join("、")
            )
        }
        Note::AgreedReviewed {
            step,
            from,
            agreed_at,
        } => format!(
            "{} 你 {} 按過合併的是 {}；之後 AI 改過、另一個 AI 審過，照你先前的同意合",
            steps.name(*step),
            taipei::day_clock(*agreed_at),
            from.get(..7).unwrap_or(from)
        ),
        Note::AutoReturned { step, to, why, .. } => format!(
            "{} {}，自動退回{}（〔做到好〕還開著）",
            steps.name(*step),
            auto_why(*why),
            steps.name(*to)
        ),
        Note::WrapUpPassed { step } => {
            format!("{} 剩下的事都處理完，由程式過了", steps.name(*step))
        }
        Note::AutoStarted { step } => format!(
            "{} 由程式過了：AI 看過說能自己做，這個專案設成不用等你按",
            steps.name(*step)
        ),
        Note::ByEditor { step } => {
            format!("{} 由編輯器裡的 AI 代按", steps.name(*step))
        }
        Note::PressedForYou { said, said_at } => format!(
            "由編輯器裡的 AI 代按，你 {} 說「{said}」",
            crate::taipei::day_clock(*said_at)
        ),
        Note::EditorPicked { step, picks } => {
            let list: Vec<String> = picks
                .iter()
                .map(|p| format!("工作 {} 選「{}」", p.job, p.text))
                .collect();
            format!(
                "{} 編輯器裡的 AI 代選：{}",
                steps.name(*step),
                list.join("、")
            )
        }
        Note::CriteriaDraftEdited { items, why } => format!(
            "完成條件草稿改了（{} 條），理由：{why}：{}",
            items.len(),
            numbered(items)
        ),
        // 停不停看後面那幾行：當場答掉的緊接著就是答了。
        Note::Asked { step, count, .. } => {
            format!("{} 的 AI 問了你 {count} 題", steps.name(*step))
        }
        Note::Answered { step, .. } => {
            format!(
                "{} 問的題都答完了，AI 接回同一段對話接著做",
                steps.name(*step)
            )
        }
        Note::QuestionAnswered {
            text,
            picked,
            how,
            was: Some(was),
            ..
        } if how == "chosen" => format!("改選「{text}」：從「{was}」改成「{picked}」"),
        Note::QuestionAnswered {
            text, picked, how, ..
        } => match how.as_str() {
            "default" => format!("「{text}」沒回，照預設選了 {picked}"),
            HOW_AUTO => format!("「{text}」AI 先照建議選了 {picked}，你還能改"),
            HOW_KEPT => format!("「{text}」沿用你之前選的 {picked}"),
            _ => format!("「{text}」你選了 {picked}"),
        },
    }
}

/// 主線改了的那筆：誰改的、原因接在後面；登記主線時程式補的兩個都沒有。
fn stream_changed(from: Option<&str>, to: Option<&str>, why: Option<&str>, editor: bool) -> String {
    let what = match (from, to) {
        (None, Some(to)) => format!("設了主線「{to}」"),
        (Some(from), None) => format!("拿掉主線「{from}」"),
        (Some(from), Some(to)) => format!("主線從「{from}」改成「{to}」"),
        // 資料檔那層改成一樣的不收，不會寫這種。
        (None, None) => "主線改成沒有".into(),
    };
    let who = if editor {
        "編輯器裡的 AI 改的："
    } else {
        ""
    };
    match why {
        Some(why) => format!("{who}{what}，原因：「{}」", plain(why)),
        None => format!("{who}{what}"),
    }
}

/// 改了哪幾樣。
pub fn brief_what(purpose: bool, about: bool) -> &'static str {
    match (purpose, about) {
        (true, true) => "目標和說明",
        (false, true) => "說明",
        _ => "目標",
    }
}

/// 一段文字，前面接 `head`：一行的接在後面，好幾行的另起、每行縮排（抄了哪一行都不會被當成這份自己的）。
pub fn block(head: &str, body: &str) -> Vec<String> {
    if body.lines().count() < 2 {
        return vec![format!("{head}：{}", plain(body))];
    }
    let mut out = vec![format!("{head}：")];
    out.extend(
        super::discuss::lines_plain(body)
            .into_iter()
            .map(|l| format!("  {l}")),
    );
    out
}

/// 換目標、說明那筆歷史的全文：改前、改後、照舊目標寫的哪裡對不上。別種是空的。
pub fn brief_lines(n: &Note) -> Vec<String> {
    let Note::BriefChanged {
        purpose,
        about,
        clash,
        ..
    } = n
    else {
        return Vec::new();
    };
    let mut out = Vec::new();
    for (name, swap) in [("目標", purpose), ("說明", about)] {
        if let Some(s) = swap {
            let from = s.from.as_deref().unwrap_or("（沒寫）");
            out.extend(block(&format!("{name}改前"), from));
            out.extend(block(&format!("{name}改後"), &s.to));
        }
    }
    out.extend(clash.iter().flat_map(|c| block("對不上的", c)));
    out
}

/// 授權那格的按鈕字：`plan`、`merge`、`through` 寫成畫面上的字，其他照原字（只有手改的資料會有）。
fn grant_name(what: &str) -> String {
    match what {
        "plan" => "〔計畫審過就直接做〕".into(),
        "merge" => "〔檢查過了就自己合〕".into(),
        "through" => "〔做到好〕".into(),
        "children_plan" => "〔子線計畫審過就直接做〕".into(),
        other => format!("授權 {other}"),
    }
}

/// 風險的字：`low`、`high` 寫成低、高，其他照原字（只有手改的資料會有）。
fn risk(v: &str) -> &str {
    match v {
        "low" => "低",
        "high" => "高",
        other => other,
    }
}

/// 一次檢查的數字：「共 214 個，過 213、跳過 1；不穩 1 個：去背_同時十張」（沒紅的不寫沒過、沒不穩的不寫不穩）。
/// 歷史裡檢查那格「過了」那行補在後面用。不穩同一個名字出現兩次只列一次。
pub fn checks_counts(total: i64, red: &[String], skipped: &[String], flaky: &[String]) -> String {
    let n = |v: &[String]| i64::try_from(v.len()).unwrap_or(i64::MAX);
    let passed = (total - n(red) - n(skipped)).max(0);
    let mut out = format!("共 {total} 個，過 {passed}");
    if !red.is_empty() {
        out.push_str(&format!("、沒過 {}", red.len()));
    }
    out.push_str(&format!("、跳過 {}", skipped.len()));
    let unique = distinct(flaky);
    if !unique.is_empty() {
        out.push_str(&format!(
            "；不穩 {} 個：{}",
            unique.len(),
            unique.join("、")
        ));
    }
    out
}

/// 去掉重複、照第一次出現的順序。
fn distinct(list: &[String]) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for x in list {
        if !out.contains(x) {
            out.push(x.clone());
        }
    }
    out
}

/// `job show` 印的最近一次檢查（接在「開工作時給的資料」後面）；清單讀不懂的照實說。
pub fn checks_lines(c: &crate::store::snap::CheckRow, now: Millis) -> Vec<String> {
    let list = |raw: &str| serde_json::from_str::<Vec<String>>(raw).ok();
    let (Some(red), Some(skipped), Some(flaky)) = (list(&c.red), list(&c.skipped), list(&c.flaky))
    else {
        return vec![format!(
            "最近一次檢查（執行編號 {}）：清單讀不懂，資料檔被改過",
            c.run
        )];
    };
    let place = if c.place == "ci" { "GitHub" } else { "本機" };
    let mut how = vec![place.to_string(), ago(now, c.at)];
    match c.full {
        Some(true) => how.push("專案登記的檢查".to_string()),
        Some(false) => how.push("只挑一部分".to_string()),
        None => {}
    }
    let n = |v: &[String]| i64::try_from(v.len()).unwrap_or(i64::MAX);
    let passed = (c.total - n(&red) - n(&skipped)).max(0);
    let mut out = vec![format!(
        "最近一次檢查（{}）：共 {} 個，過 {passed}、跳過 {}、沒過 {}",
        how.join("，"),
        c.total,
        skipped.len(),
        red.len()
    )];
    if !red.is_empty() {
        out.push(format!("  沒過：{}", red.join("、")));
    }
    if !skipped.is_empty() {
        let names = skipped.join("、");
        out.push(match c.skipped_before {
            Some(before) if n(&skipped) > before => {
                format!("  跳過比上一次多（上一次 {before} 個）：{names}")
            }
            Some(_) => format!("  跳過：{names}"),
            None => format!("  跳過（第一次跑，沒有上一次可比）：{names}"),
        });
    }
    let flaky = distinct(&flaky);
    if !flaky.is_empty() {
        let what = if c.outcome.as_deref() == Some("stopped") {
            "不穩（同一個測試這件工作第二次時好時壞，已停下等你）"
        } else {
            "不穩（紅了單獨重跑就過）"
        };
        out.push(format!("  {what}：{}", flaky.join("、")));
    }
    if c.script_changed == Some(true) {
        out.push(format!(
            "  {}",
            crate::engine::program::run_checks::SCRIPT_CHANGED
        ));
    }
    let left = (c.left_to.as_deref()).and_then(list).unwrap_or_default();
    if !left.is_empty() {
        out.push(format!(
            "  {}（{}）",
            crate::engine::program::github::body::LEFT_LINE,
            left.join("、")
        ));
    }
    out
}

/// `job show` 那行：「完成條件：第 V 版（N 條）」或「完成條件：還沒鎖（草稿 N 條）」；沒有就是 `None`。
/// 鎖了又有不同的一份等著換，後面接「，另有新交的 M 條，還沒換上」。
pub fn criteria_line(c: &foreman_core::criteria::Criteria) -> Option<String> {
    match (&c.locked, &c.draft) {
        (Some(l), draft) => {
            let more = draft.as_ref().map_or(String::new(), |d| {
                format!("，另有新交的 {} 條，還沒換上", d.len())
            });
            let (v, n) = (l.version, l.items.len());
            Some(format!("完成條件：第 {v} 版（{n} 條）{more}"))
        }
        (None, Some(d)) => Some(format!("完成條件：還沒鎖（草稿 {} 條）", d.len())),
        (None, None) => None,
    }
}

/// 完成條件逐條編號接成一行：「1. 甲　2. 乙」。
pub fn numbered(items: &[String]) -> String {
    items
        .iter()
        .enumerate()
        .map(|(k, i)| format!("{}. {i}", k + 1))
        .collect::<Vec<_>>()
        .join("　")
}

/// 從哪條舊線搬來（`job show` 那行）。
pub fn moved_from(from: &str) -> String {
    format!("從舊線 {from} 搬來")
}

/// 歷史裡記的「誰」：資料檔的寫法照 `By` 認，不認得的原樣印。
pub fn actor(a: &str) -> &str {
    match By::parse(a) {
        Some(By::Cli) => "指令",
        Some(By::Web) => "網頁",
        Some(By::Program) => "程式",
        None => a,
    }
}

/// `job show` 的「開始前要等：工作 1（還沒做完）、工作 3（做完了）；最早 1 小時 58 分後」。
pub fn waits_line(waits: &[(JobId, Waited)], not_before: Option<Millis>, now: Millis) -> String {
    let jobs: Vec<String> = waits
        .iter()
        .map(|(id, w)| {
            let how = match w {
                Waited::Done => "做完了",
                Waited::Cancelled => "被取消了",
                Waited::NotYet => "還沒做完",
            };
            format!("工作 {id}（{how}）")
        })
        .collect();
    let mut parts = Vec::new();
    if !jobs.is_empty() {
        parts.push(jobs.join("、"));
    }
    if let Some(at) = not_before {
        parts.push(earliest(now, at));
    }
    format!("開始前要等：{}", parts.join("；"))
}

/// 最早開始時間：「最早 2 小時後」，已經過了是「最早時間已經到了」。
pub fn earliest(now: Millis, at: Millis) -> String {
    if at <= now {
        "最早時間已經到了".into()
    } else {
        format!("最早 {}", later(now, at))
    }
}

/// `at` 離 `now` 還有多久：「2 小時後」「1 小時 58 分後」「1 天 3 小時後」；分鐘無條件捨去，
/// 剩不到一分鐘是「不到 1 分鐘後」，已經過了是「時間已經到了」。不印幾點幾分（免得要知道本機時區）。
pub fn later(now: Millis, at: Millis) -> String {
    let left = at.saturating_sub(now);
    if left <= 0 {
        return "時間已經到了".into();
    }
    let mins = left / 60_000;
    if mins == 0 {
        return "不到 1 分鐘後".into();
    }
    let (d, h, m) = (mins / 1440, mins % 1440 / 60, mins % 60);
    let mut parts = Vec::new();
    if d > 0 {
        parts.push(format!("{d} 天"));
    }
    if h > 0 {
        parts.push(format!("{h} 小時"));
    }
    if m > 0 {
        parts.push(format!("{m} 分"));
    }
    format!("{}後", parts.join(" "))
}

/// 開好了那句裡「，在工作 20 底下」；沒給 `--under` 是空字串。
pub fn under(lead: Option<JobId>) -> String {
    lead.map(|l| format!("，在工作 {l} 底下"))
        .unwrap_or_default()
}

/// `job new --now` 開好後印的那句。`back` 是開好後讀回那件的結果；讀不回來照樣說開好了，
/// 原因寫在括號裡、叫他用 `show`（整句的指令）自己看——工作已經開了，不能讓人以為沒開而重開一件。
/// `wait` 是開的時候給的「要等…」（`--after`、`--not-before`）：讀回來還在等開始，就說按過開始、在等哪些。
pub fn opened_now(
    id: JobId,
    title: &str,
    used: Option<&str>,
    under: Option<JobId>,
    back: Result<Option<Read>, StoreError>,
    wait: Option<&str>,
    show: &str,
) -> String {
    // 「工作 7「試新版」，用 demo-gates 表第 2 版（試用版）」：用表名開、或用到試用版時多那一段。
    let used = used.map(|u| format!("，{u}")).unwrap_or_default();
    let code = match &back {
        Ok(Some(Read::Ok(r))) => r.row.code.as_deref(),
        Ok(Some(Read::Unreadable(u))) => u.code.as_deref(),
        _ => None,
    };
    let label = label(id, code);
    let named = format!("工作 {label}「{title}」{}{used}", self::under(under));
    let why = match back {
        Ok(Some(Read::Ok(r))) => {
            if r.row.job.status == Status::Pending {
                let wait = wait.map(|w| format!("；開始前{w}")).unwrap_or_default();
                return format!(
                    "開好了：{named}，移到本週、按過開始，要等的還沒好，好了會自己開始{wait}（第 {} 版）",
                    r.row.version
                );
            }
            let steps = Steps::new(r.table.as_ref());
            return format!(
                "開好了：{named}，在本週開始了，現在{}（第 {} 版）",
                status(&r.row.job.status, &steps),
                r.row.version
            );
        }
        Ok(Some(Read::Unreadable(u))) => u.error.to_string(),
        Ok(None) => "資料檔裡找不到這件".to_string(),
        Err(e) => e.to_string(),
    };
    // 讀不回來時不知道真的開始了沒：有要等的就只說按過開始。
    let head = match wait {
        Some(_) => format!("開好了：{named}，在本週、按過開始"),
        None => format!("開好了：{named}，在本週開始了"),
    };
    format!("{head}（讀不回現在停在哪：{why}；用 {show} 看）")
}

/// `job show` 帳號那段：「最近一次記到的帳號 a@x.com：5 小時用了 100%（13:00 重算）、7 天 41%；停到 13:00」。
/// 沒讀過用量只寫帳號；停到幾點不知道寫「停著，看過後跑 <release> 放開」（`release` 見 `usage_text`）。
pub fn account_line(account: &str, row: Option<&AccountRow>, now: Millis, release: &str) -> String {
    let mut text = format!("最近一次記到的帳號 {account}");
    if let Some(row) = row {
        text.push_str(&usage_text(row, now, release));
    }
    text
}

/// 帳號後面接的用量與停用：「：5 小時用了 100%（13:00 重算）、7 天用了 41%；停到 13:00」；什麼都沒有是空字串。
/// `job show` 與 `foreman account` 共用。`release` 是放開這個帳號要照貼的整行指令（`Ctx::account_cmd`，資料檔不在預設位置時帶 `--db`）。
pub fn usage_text(row: &AccountRow, now: Millis, release: &str) -> String {
    let mut text = String::new();
    let spans: Vec<String> = (row.usage.iter())
        .map(|(span, used, resets_at)| {
            let name = span_name(span);
            match resets_at {
                Some(at) => format!("{name}用了 {used}%（{} 重算）", taipei::clock(now, *at)),
                None => format!("{name}用了 {used}%"),
            }
        })
        .collect();
    if !spans.is_empty() {
        text.push_str(&format!("：{}", spans.join("、")));
    }
    match &row.stopped {
        Some((_, Some(until), _)) => {
            text.push_str(&format!("；停到 {}", taipei::clock(now, *until)))
        }
        Some((_, None, _)) => text.push_str(&format!("；停著，看過後跑 {release} 放開")),
        None => {}
    }
    text
}

/// 用量那一段的名字：`five_hour`「5 小時」、`seven_day`「7 天」，其他照原值。
pub fn span_name(span: &str) -> String {
    match span {
        "five_hour" => "5 小時".to_string(),
        "seven_day" => "7 天".to_string(),
        other => format!("{other} "),
    }
}

/// `at` 離 `now` 多久：剛剛（不到一分鐘）、N 分鐘前、N 小時前、N 天前。`at` 在未來（時鐘被調過）也印剛剛。
pub fn ago(now: Millis, at: Millis) -> String {
    let secs = now.saturating_sub(at) / 1000;
    match secs {
        ..60 => "剛剛".into(),
        60..3600 => format!("{} 分鐘前", secs / 60),
        3600..86400 => format!("{} 小時前", secs / 3600),
        _ => format!("{} 天前", secs / 86400),
    }
}

/// 資料的值：是非、數字照寫，文字帶引號（看得出空字串與前後空白）。
pub fn value(v: &Value) -> String {
    match v {
        Value::Bool(b) => b.to_string(),
        Value::Int(n) => n.to_string(),
        Value::Str(s) => format!("{s:?}"),
    }
}

/// 另一個 AI 查到的判斷，白話（網頁那份在 `web/js/text.js` 的 `CHECKUP_VERDICT`，兩邊寫法可以不同）。
pub fn verdict_text(v: crate::worker::checkup::Verdict) -> &'static str {
    use crate::worker::checkup::Verdict;
    match v {
        Verdict::Again => "再跑一次多半會過",
        Verdict::Fixable => "做事的 AI 改得了",
        Verdict::You => "要你決定",
    }
}

/// 另一個 AI 查這次停下的原因（`job show` 最後印）。還沒結果的寫還有多久（不寫幾點幾分，同 `later`）；
/// 查的 AI 寫的字照換行分行、每行洗掉控制字元與改方向的字（`plain`），第二行起多縮兩格。
pub fn checkup_lines(c: &crate::store::checkup::AtStop, now: Millis) -> Vec<String> {
    use crate::store::checkup::{MOST, Shown};
    let row = &c.row;
    let wait = |what: String| {
        let when = match c.due {
            Some(due) if due > now => format!("最晚 {}有結果", later(now, due)),
            _ => "已經過了預計時間，還沒有結果".to_string(),
        };
        vec![format!("另一個 AI：{what}，{when}")]
    };
    match c.shown {
        Shown::Waiting => wait("等著查原因".to_string()),
        Shown::Queued => wait(format!("排隊等著查原因（查的 AI 同時最多 {MOST} 支）")),
        Shown::Checking => wait("正在查原因".to_string()),
        Shown::Found => {
            let verdict = row.verdict.map_or("（判斷讀不出來）", verdict_text);
            let mut out = vec![
                "另一個 AI 查到（這是它的看法，原本的原因照舊在上面）".to_string(),
                format!("  判斷：{verdict}"),
            ];
            out.extend(said_lines("  查到：", row.found.as_deref()));
            out.extend(said_lines("  建議：", row.advice.as_deref()));
            out.extend(row.held().map(|h| format!("  程式沒自己動手：{h}")));
            out
        }
        Shown::NotFound => {
            let why = row.why.as_deref().filter(|w| !plain(w).is_empty());
            let mut out = said_lines("另一個 AI 沒查出來：", Some(why.unwrap_or("（沒寫原因）")));
            out.extend(said_lines("  查到一半寫下的：", row.found.as_deref()));
            out
        }
    }
}

/// 別人寫的一段字接在 `head` 後面：每行洗過，空行不印，第二行起比 `head` 多縮兩格；沒字回空的。
fn said_lines(head: &str, text: Option<&str>) -> Vec<String> {
    let lines: Vec<String> = (text.unwrap_or_default().lines())
        .map(plain)
        .filter(|l| !l.is_empty())
        .collect();
    let indent = " ".repeat(head.len() - head.trim_start().len() + 2);
    (lines.iter().enumerate())
        .map(|(i, l)| {
            if i == 0 {
                format!("{head}{l}")
            } else {
                format!("{indent}{l}")
            }
        })
        .collect()
}

/// 放棄後收尾那一行（`job show` 最後印，讀得出來與讀不出來的工作都印）；`skipped`（工作不再是放棄的）不印。
/// 存好了的（`saved`）那句印在最前面（東西在哪、怎麼拿回來），後面接現在的狀態：在等刪的寫留到幾點，有原因用括號接在後面。
/// 卡住時那句帶「要留」與自己刪的指令，換行後縮兩格。
pub fn tidy_line(t: &crate::store::Tidy) -> Option<String> {
    use crate::store::TidyState;
    let indent = |s: &str| s.replace('\n', "\n  ");
    let detail = t.detail.as_deref().map(indent);
    let now = match t.state {
        TidyState::Todo => match t.delete_at {
            Some(at) => {
                let more = detail.map(|d| format!("（{d}）")).unwrap_or_default();
                format!("兩份資料夾留到 {}{more}", crate::taipei::day_clock(at))
            }
            None => "等下一輪收".to_string(),
        },
        TidyState::Running => "正在收".to_string(),
        TidyState::Retry => detail.unwrap_or_else(|| "等一下再試".to_string()),
        TidyState::Done => detail.unwrap_or_else(|| "收完了".to_string()),
        TidyState::Stuck => detail.unwrap_or_else(|| "（沒寫原因）".to_string()),
        TidyState::Skipped => return None,
    };
    let head = if t.state == TidyState::Stuck {
        "放棄後收尾卡住"
    } else {
        "放棄後收尾"
    };
    let saved = t.saved.as_deref().filter(|s| !s.is_empty()).map(indent);
    Some(match saved {
        Some(saved) => format!("{head}：{saved}；{now}"),
        None => format!("{head}：{now}"),
    })
}

/// 歷史裡一筆擋下印的兩行：哪一格想做什麼；誰擋的、為什麼（沒有原因、沒有規則名就不印那段）。
/// 字是 AI 與工人寫的，AI 改得到：控制字元、換行與改變文字方向的字換成空白，不讓它動到你的終端機。
pub fn denied_lines(d: &DeniedRow, steps: &Steps) -> [String; 2] {
    let place = run_name(d.step, d.run, steps);
    let d = &d.denied;
    let (tool, what) = (plain(&d.tool), plain(&d.what));
    let act = match tool.as_str() {
        "Bash" => "想下指令".to_string(),
        "Read" => "想讀".to_string(),
        "Write" => "想寫".to_string(),
        "Edit" => "想改".to_string(),
        "" => "想做一件控制程式不認得的事".to_string(),
        other => format!("想用 {other}"),
    };
    let what = if what.is_empty() {
        what
    } else {
        format!("：{what}")
    };
    let by = d.by.as_deref().filter(|b| !b.trim().is_empty());
    let who = match (d.layer.as_str(), by, d.rule.as_deref()) {
        ("", _, _) => "沒記到是誰擋的".to_string(),
        // 這個規則名由模型判斷那一層用：那層沒開著時清單代它擋。
        ("list", _, Some("model-off")) => "模型判斷沒開著".to_string(),
        ("list", _, _) => "控制程式的清單擋的".to_string(),
        ("claude_code", None, _) => "Claude Code 自己擋的".to_string(),
        ("claude_code", Some(BY_AUTO_MODE), _) => "模型判斷擋的".to_string(),
        ("claude_code", Some(by), _) => format!("{} 擋的", plain(by)),
        (layer, _, _) => format!("{} 擋的", plain(layer)),
    };
    let part = |s: &Option<String>| s.as_deref().map(plain).filter(|s| !s.is_empty());
    let why = part(&d.why).map_or(String::new(), |w| format!("：{w}"));
    let rule = part(&d.rule).map_or(String::new(), |r| format!("（規則 {r}）"));
    let by_helper = if d.agent.is_some() { "小幫手" } else { "" };
    [
        format!("{place}{by_helper}{act}{what}"),
        format!("{who}{why}{rule}"),
    ]
}

/// 「第 3 格 plan（執行編號 3）」；找不到那次執行的紀錄時沒有前半。
fn run_name(step: Option<usize>, run: u64, steps: &Steps) -> String {
    let step = step.map_or(String::new(), |s| steps.name(s));
    format!("{step}（執行編號 {run}）")
}

/// 歷史裡一個小幫手印的兩行：哪一格的第幾個、做什麼；做完了沒有、花多久、用幾次工具。
/// 字是 AI 寫的、紀錄檔 AI 改得到：過 `plain`，時間相減不會爆掉。
pub fn helper_lines(row: &HelperRow, steps: &Steps, now: Millis) -> [String; 2] {
    let h = &row.helper;
    let what = match plain(&h.what) {
        w if w.is_empty() => w,
        w => format!("：{w}"),
    };
    let place = run_name(row.place.as_ref().map(|p| p.step), row.run, steps);
    let first = format!("{place}第 {} 個{what}", h.nth);
    let since = |end: Millis| h.started_at.map(|s| took(end.saturating_sub(s)));
    let Some(end) = &h.end else {
        let said = match &row.place {
            Some(p) if p.ended_at.is_none() => match since(now) {
                Some(t) => format!("還在做，已經 {t}"),
                None => "還在做".to_string(),
            },
            // 那一格 AI 自己好好交了結果：小幫手不是被收掉的，是結束那筆沒記到。
            Some(p) if !matches!(p.result.as_deref(), Some("passed" | "failed" | "asked")) => {
                "沒做完：跟著 AI 一起停了".to_string()
            }
            _ => UNKNOWN_END.to_string(),
        };
        return [first, said];
    };
    let status = end.status.as_deref().map(plain).filter(|s| !s.is_empty());
    let (said, spent) = match (end.from.as_str(), status.as_deref()) {
        (ROUND, _) => ("沒做完：AI 中途重起，它跟著停了".to_string(), "停之前做了"),
        (_, None) => return [first, UNKNOWN_END.to_string()],
        (_, Some("completed")) if end.reported == Some(false) => {
            ("做完了但沒交回報，AI 拿不到它查到的東西".to_string(), "花")
        }
        (_, Some("completed")) => ("做完了".to_string(), "花"),
        (_, Some("failed")) => ("沒做完：它自己出錯".to_string(), "花"),
        (_, Some(other)) => (format!("沒做完：Claude Code 寫「{other}」"), "花"),
    };
    let time = (end.ms.map(took).or_else(|| since(end.at))).map(|t| format!("{spent} {t}"));
    let tools = end.tools.map(|n| format!("用了 {n} 次工具"));
    let tail: Vec<String> = [time, tools].into_iter().flatten().collect();
    let tail = match tail.is_empty() {
        true => String::new(),
        false => format!("；{}", tail.join("、")),
    };
    [first, format!("{said}{tail}")]
}

/// 小幫手結束了但沒寫狀態，或那一格正常結束、卻沒有它結束的紀錄。
const UNKNOWN_END: &str = "沒記到它做完沒有";

/// 花了多久：8 秒、3 分 12 秒、1 小時 5 分。負的（時鐘被調過、紀錄被改過）當 0 秒。
fn took(ms: Millis) -> String {
    let secs = ms.max(0) / 1000;
    match secs {
        ..60 => format!("{secs} 秒"),
        60..3600 => format!("{} 分 {} 秒", secs / 60, secs % 60),
        _ => format!("{} 小時 {} 分", secs / 3600, secs % 3600 / 60),
    }
}

/// 歷史「開始做」那行後面接的模型。有記到就印；AI 的格子已經結束還沒記到才印「沒寫」。
/// `run` 是那次執行的列；沒有那一列的是還沒開始記每次執行之前的舊工作，早就結束了。
pub fn model_tail(is_ai: bool, run: Option<&RunRow>) -> String {
    match run.and_then(|r| r.model.as_deref()) {
        Some(model) => format!("，模型 {}", plain(model)),
        None if is_ai && run.is_none_or(|r| r.ended_at.is_some()) => "，模型沒寫".to_string(),
        None => String::new(),
    }
}

/// 「開始做」那行印幾次換帳號（最近的）；更早的只寫幾次。一格換超過 5 次很少見，全印會把一行撐得很長。
const SWITCHES_SHOWN: usize = 5;

/// 歷史「開始做」那行最後面：那次執行做到一半換過帳號才印
/// 「，開始時帳號 a@x.com，14:05 換成 b@x.com、15:10 換成 c@x.com」。沒換過是空字串。
/// 帳號要過 `plain`：紀錄檔在執行資料夾，AI 改得到。
pub fn switched_tail(run: Option<&RunRow>, switched: &[AccountSwitch], now: Millis) -> String {
    if switched.is_empty() {
        return String::new();
    }
    let mut text = match run.and_then(|r| r.account.as_deref()) {
        Some(a) => format!("，開始時帳號 {}", plain(a)),
        None => "，開始時沒讀到帳號".to_string(),
    };
    let early = switched.len().saturating_sub(SWITCHES_SHOWN);
    if early > 0 {
        text.push_str(&format!("，更早還換過 {early} 次"));
    }
    let shown: Vec<String> = (switched[early..].iter())
        .map(|s| format!("{} 換成 {}", taipei::clock(now, s.at), plain(&s.account)))
        .collect();
    text.push_str(&format!("，{}", shown.join("、")));
    text
}

pub(crate) use foreman_core::said::odd_char;
pub use foreman_core::said::plain;

/// 每次執行在歷史裡最多印幾筆擋下（最早的）；其餘只寫還有幾筆，全部都在資料檔與 `asks.jsonl`。
pub const DENIED_SHOWN: usize = 20;

/// 歷史中間插的、沒有序號的東西。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Aside {
    Denied(DeniedItem),
    Helper(HelperRow),
    Stall(StallItem),
}

/// 歷史裡一筆「另一個 AI 看有沒有卡住」。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StallItem {
    /// 那次執行在哪一格；讀不到那次執行是 `None`。
    pub step: Option<usize>,
    pub row: StallCheck,
    pub shown: Shown,
    /// 這列的執行就是工作現在在跑的那次（還沒派出去、正在看的才接最晚幾點有結果）。
    pub live: bool,
}

/// 擋下、小幫手、看卡住併成一份，照時間排。一個小幫手只有一項，放在它開始的時間（沒記到開始就放結束）；
/// 看卡住放在決定派它去看的時刻。同一時間小幫手先、擋下再、看卡住最後。
pub fn asides(
    denied: Vec<DeniedRow>,
    helpers: Vec<HelperRow>,
    stalls: Vec<StallItem>,
) -> Vec<(Millis, Aside)> {
    let at = |r: &HelperRow| {
        let h = &r.helper;
        (h.started_at.or(h.end.as_ref().map(|e| e.at))).unwrap_or_default()
    };
    let mut out: Vec<(Millis, Aside)> = (helpers.into_iter())
        .map(|r| (at(&r), Aside::Helper(r)))
        .collect();
    out.extend((denied_items(denied).into_iter()).map(|(at, d)| (at, Aside::Denied(d))));
    out.extend((stalls.into_iter()).map(|s| (s.row.at, Aside::Stall(s))));
    out.sort_by_key(|(at, _)| *at);
    out
}

/// 為什麼叫它去看，白話。安靜用這一列自己的時刻算（不用現在的常數：常數以後改了，舊紀錄照樣對）；
/// 重複那種、做滿幾分鐘那種有存下細節（出現幾次、最近一次幾點、什麼動作、回來的開頭；做滿幾分鐘）就用細節，
/// 洗過控制字元、接成一行。
fn ring_text(row: &StallCheck) -> String {
    let detail = stall::said(row.detail.as_deref()).map(|d| d.replace('\n', " "));
    match (row.key.ring, detail) {
        (Ring::Quiet, _) => format!("{}沒有新動作", took(row.at.saturating_sub(row.key.mark))),
        (Ring::Repeat | Ring::Long, Some(detail)) => detail,
        (Ring::Long | Ring::Repeat, None) => row.key.ring.words().to_string(),
    }
}

/// 判斷的字：直接用 `Look::ALL` 那份，不另寫。
fn look_text(look: Option<Look>) -> &'static str {
    (look.and_then(|l| Look::ALL.iter().find(|(x, _)| *x == l)))
        .map_or("（判斷讀不出來）", |(_, w)| w)
}

/// 歷史裡一筆看卡住印的幾行：第一行哪一格哪次執行、為什麼叫它去；第二行起看到哪、判斷、查到的、建議。
/// 字是查的 AI 寫的：照換行分行、每行洗掉控制字元與改方向的字（`plain`），空的那行不印。
pub fn stall_lines(item: &StallItem, steps: &Steps, now: Millis) -> Vec<String> {
    let row = &item.row;
    let first = format!(
        "{}另一個 AI 看有沒有卡住：{}",
        run_name(item.step, row.key.run, steps),
        ring_text(row)
    );
    let mut out = vec![first];
    let wait = |what: &str| {
        let due = due_at(row).filter(|_| item.live);
        match due {
            Some(due) if due > now => format!("{what}，最晚 {}有結果", later(now, due)),
            Some(_) => format!("{what}，已經過了預計時間，還沒有結果"),
            None => what.to_string(),
        }
    };
    match item.shown {
        Shown::Waiting => out.push(wait("還沒派出去")),
        Shown::Looking => out.push(wait("正在看")),
        Shown::Seen => {
            let spent = match (row.started_at, row.ended_at) {
                (Some(s), Some(e)) => format!("（花 {}）", took(e.saturating_sub(s))),
                _ => String::new(),
            };
            out.push(format!(
                "看完{spent}，判斷：{}（這是它的看法）",
                look_text(row.look)
            ));
            out.extend(said_lines("查到：", row.found.as_deref()));
            out.extend(said_lines("建議：", row.advice.as_deref()));
        }
        Shown::NotSeen => {
            let why = row.why.as_deref().filter(|w| !plain(w).is_empty());
            out.extend(said_lines("沒看成：", Some(why.unwrap_or("（沒寫原因）"))));
            out.extend(said_lines("看到一半寫下的：", row.found.as_deref()));
        }
        Shown::Capped => out.push(format!(
            "這次執行已經看過 {LOOKS_MAX} 次，又安靜下來也不再派它去看"
        )),
    }
    out
}

/// 擋下的一項。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DeniedItem {
    One(DeniedRow),
    /// 那次執行另外還有幾筆沒印。
    More {
        run: u64,
        left: usize,
    },
}

/// 照時間排好要插進歷史的擋下：每次執行只留最早的 `DENIED_SHOWN` 筆，剩的合成一項、跟在那次最後印的一筆後面。
/// `rows` 照執行與先後排（`Reader::denials`）。
pub fn denied_items(rows: Vec<DeniedRow>) -> Vec<(Millis, DeniedItem)> {
    let mut runs: BTreeMap<u64, Vec<DeniedRow>> = BTreeMap::new();
    for r in rows {
        runs.entry(r.run).or_default().push(r);
    }
    let mut out = Vec::new();
    for (run, mut list) in runs {
        let left = list.len().saturating_sub(DENIED_SHOWN);
        list.truncate(DENIED_SHOWN);
        let last = list.iter().map(|r| r.denied.at).max().unwrap_or_default();
        out.extend(list.into_iter().map(|r| (r.denied.at, DeniedItem::One(r))));
        if left > 0 {
            out.push((last, DeniedItem::More { run, left }));
        }
    }
    out.sort_by_key(|(at, _)| *at);
    out
}

/// `job show` 的 PR 那一行：`PR #7 檢查中 <網址>`。狀態照 `prs.state` 換成中文；不認得的照原字印。
pub fn pr_line(pr: &crate::store::PrSaid) -> String {
    let state = match pr.state.as_str() {
        "checking" => "檢查中",
        "mergeable" => "可以合併",
        "merged" => "已合併",
        "draft" => "草稿",
        "closed" => "已關掉",
        other => other,
    };
    format!("PR #{} {state} {}", pr.number, pr.url)
}
