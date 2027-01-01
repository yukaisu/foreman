//! 拿程式到編輯器改、交還、不改了（`Ask::Loan`，指令 `job take-code`、`job hand-back`）。
//! 誰收先由 `who::allowed` 照 `Kind::Loan` 判（工作裡的 AI 不收、你本人只收不改了）；編輯器裡的 AI 下的，
//! 這裡再判是不是使用者開著的編輯器分頁（`typed::Scene::front`，沿用替你按那一套）。`who::allowed` 拿不到對話紀錄，所以放這裡。
//! 交給 `store::LoanWrite` 的分頁一律是系統給的那段對話（連進來那支程式的環境），不收指令帶的；你本人傳 `None`。
//!
//! 沒改到的交還（`DropEnd { unchanged: true }`）不收正在還原的；你本人送的還原完成要先開始還原過。這兩道先讀再寫、不在同一筆交易：
//! 指令那頭整段握著這件的檔案鎖（`cmd_job/loan.rs`），同一件的拿、交還、不改了不會兩道同時跑。

use super::wire::{LoanAsk, LoanReply};
use crate::store::read::Reader;
use crate::store::writer::Handle;
use crate::store::{LoanDone, LoanRefusal, LoanWrite, StoreError};
use crate::typed;
use crate::who::{Asker, REFUSED};
use std::path::Path;

/// 下指令的那一邊：誰、在哪段對話、環境像不像背景對話、它的 Claude Code 設定資料夾。
pub struct From<'a> {
    pub asker: &'a Asker,
    pub talk: Option<&'a str>,
    pub background: bool,
    pub config: Option<&'a Path>,
}

/// 編輯器裡的 AI 不在前台分頁時的那句。
pub const NOT_FRONT: &str =
    "這不是使用者開著的編輯器分頁（背景對話、讀不到對話紀錄都算），什麼都沒寫";

/// 照做一種；不收的原因放在 `LoanReply::Refused`（什麼都沒寫），認人不過回 `StoreError::Inbox`。
pub fn loan(h: &Handle, db: &Path, from: &From, ask: &LoanAsk) -> Result<LoanReply, StoreError> {
    let talk = match from.asker {
        Asker::Person => None,
        Asker::EditorAi { .. } => {
            let front = from.talk.zip(from.config).is_some_and(|(talk, config)| {
                typed::scene(config, talk).front(&config.join("sessions"), from.background)
            });
            match from.talk {
                Some(talk) if front => Some(talk.to_string()),
                _ => return Err(StoreError::Inbox(format!("{REFUSED}{NOT_FRONT}"))),
            }
        }
        // `who::allowed` 已經擋了；這裡再擋一次，免得哪天歸欄改了就放進來。
        Asker::JobAi { why } => {
            return Err(StoreError::Inbox(format!(
                "{REFUSED}這是工作裡的 AI 下的指令（{why}），拿到編輯器改不收"
            )));
        }
    };
    let w = match (ask.clone(), talk) {
        (LoanAsk::Take { job, switch }, Some(talk)) => LoanWrite::Take { job, talk, switch },
        (LoanAsk::HandBack { job, note }, Some(talk)) => LoanWrite::HandBack { job, talk, note },
        (LoanAsk::Take { .. } | LoanAsk::HandBack { .. }, None) => {
            return Ok(LoanReply::Refused(
                LoanRefusal::HandBackNeedsTab.to_string(),
            ));
        }
        (LoanAsk::DropBegin { job }, talk) => LoanWrite::BeginDrop { job, talk },
        (LoanAsk::DropEnd { job, unchanged }, talk) => {
            if let Some(why) = end_refused(db, job, unchanged, talk.is_none())? {
                return Ok(LoanReply::Refused(why));
            }
            LoanWrite::EndDrop { job, talk }
        }
    };
    let fresh_take = matches!(ask, LoanAsk::Take { .. });
    Ok(match h.loan(w)? {
        LoanDone::Done { applied, loan } => LoanReply::Done {
            n: loan.n,
            taken_at: loan.taken_at,
            dropping_at: loan.dropping_at,
            fresh: fresh_take && applied.is_some(),
        },
        LoanDone::Refused(why) => LoanReply::Refused(why.to_string()),
    })
}

/// 還原完成、沒改到的交還收不收（見檔頭）。沒有沒結束的列交給寫入那邊回「沒有拿到編輯器改」。
fn end_refused(
    db: &Path,
    job: crate::store::JobId,
    unchanged: bool,
    person: bool,
) -> Result<Option<String>, StoreError> {
    let reader = Reader::open(db)?;
    let Some(open) = reader
        .loans(job)?
        .into_iter()
        .find(|l| l.ended_at.is_none())
    else {
        return Ok(None);
    };
    Ok(match (unchanged, open.dropping_at) {
        (true, Some(_)) => Some(LoanRefusal::Dropping.to_string()),
        (false, None) if person => Some(
            "還沒開始還原：先下 `foreman job hand-back <編號> --drop`，它會先開始還原再做完"
                .to_string(),
        ),
        _ => None,
    })
}
