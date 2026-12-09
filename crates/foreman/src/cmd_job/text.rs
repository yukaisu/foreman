//! 把工作的去處、狀態、歷史印成中文。
//!
//! 正本是 `foreman-core` 的型別（`decide.rs`、`place.rs`）；這裡每一種各寫一句，`match` 寫滿、不寫 `_ =>`，
//! 那邊多一種時這裡編譯不過，不會悄悄印不出來。

use crate::store::{By, JobId, Millis, Read, StoreError};
use foreman_core::decide::{Note, Skip, Status, Why};
use foreman_core::place::Place;
use foreman_core::table::{Body, Table};

/// 格子怎麼稱呼。讀得回步驟表就印表裡的 id（關卡另有標題），讀不回來只印序號。
pub struct Steps<'a> {
    table: Option<&'a Table>,
}

impl<'a> Steps<'a> {
    pub fn new(table: Option<&'a Table>) -> Steps<'a> {
        Steps { table }
    }

    /// 「第 N 格 id」（N 從 1 算）。
    pub fn name(&self, step: usize) -> String {
        match self.table.and_then(|t| t.steps.get(step)) {
            Some(s) => format!("第 {} 格 {}", step.saturating_add(1), s.id),
            None => format!("第 {} 格", step.saturating_add(1)),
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
        Status::WaitingYou { step, why, .. } => {
            // 格子 id 是英文，後面隔一格；關卡標題的「」已經隔開了。
            let at = steps.titled(*step);
            let gap = if at.ends_with('」') { "" } else { " " };
            format!("停在{at}{gap}等你：{}", why_text(why))
        }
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

pub fn why_text(w: &Why) -> String {
    match w {
        Why::Gate => "關卡".into(),
        Why::Failed { reason } => format!("不過，沒得退了：{reason}"),
        Why::Broken { reason } => format!("沒做完：{reason}"),
        Why::MissingFact { fact } => format!("缺資料 {fact}"),
        Why::ChildCancelled { count } => format!("{count} 件子工作被取消"),
    }
}

pub fn skip(s: &Skip) -> String {
    match s {
        Skip::CondFalse { fact } => format!("條件不成立（{fact}）"),
        Skip::NoChildren => "沒有子工作可開".into(),
    }
}

/// 歷史的一筆。
pub fn note(n: &Note, steps: &Steps) -> String {
    match n {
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
            "{} 不過，退回{}（第 {nth} 次，最多 {max} 次）：{reason}",
            steps.name(*step),
            steps.name(*to)
        ),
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
        Note::FactGiven { step, fact } => format!("{} 補上資料 {fact}", steps.name(*step)),
        Note::Finished => "走完了".into(),
        Note::Cancelled => "取消了".into(),
        Note::Halted { step, .. } => format!("{} 做到一半被停掉", steps.name(*step)),
        Note::Moved {
            to: Place::Undecided,
        } => "改回還沒決定哪週做".into(),
        Note::Moved { to } => format!("移到{}", place(*to)),
        Note::StartPressed => "按了開始".into(),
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
        Note::WorkerLost { step, nth, max, .. } => format!(
            "{} 的工人不見了（連續第 {nth} 次，最多重派 {max} 次）",
            steps.name(*step)
        ),
        Note::Retitled { from, to } => format!("標題從「{from}」改成「{to}」"),
        Note::StreamChanged {
            from: None,
            to: Some(to),
        } => format!("設了主線「{to}」"),
        Note::StreamChanged {
            from: Some(from),
            to: None,
        } => format!("拿掉主線「{from}」"),
        Note::StreamChanged {
            from: Some(from),
            to: Some(to),
        } => format!("主線從「{from}」改成「{to}」"),
        // 資料檔那層改成一樣的不收，不會寫這種；寫滿不留 `_ =>`。
        Note::StreamChanged {
            from: None,
            to: None,
        } => "主線改成沒有".into(),
    }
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

/// `job new --now` 開好後印的那句。`back` 是開好後讀回那件的結果；讀不回來照樣說開好了，
/// 原因寫在括號裡、叫他用 `show`（整句的指令）自己看——工作已經開了，不能讓人以為沒開而重開一件。
pub fn opened_now(
    id: JobId,
    title: &str,
    back: Result<Option<Read>, StoreError>,
    show: &str,
) -> String {
    let head = format!("開好了：工作 {id}「{title}」，在本週開始了");
    let why = match back {
        Ok(Some(Read::Ok(r))) => {
            let steps = Steps::new(r.table.as_ref());
            return format!(
                "{head}，現在{}（第 {} 版）",
                status(&r.row.job.status, &steps),
                r.row.version
            );
        }
        Ok(Some(Read::Unreadable(u))) => u.error.to_string(),
        Ok(None) => "資料檔裡找不到這件".to_string(),
        Err(e) => e.to_string(),
    };
    format!("{head}（讀不回現在停在哪：{why}；用 {show} 看）")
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
