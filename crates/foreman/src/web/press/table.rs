//! 按鈕處理表：一列一個（按鈕, 動作），同一段判斷同時決定「整包裡這顆畫不畫、能不能按、比對值是什麼」
//! 與「按下去寫什麼」，兩邊說法不會不一。後面幾條線接新按鈕時只往 `ROWS` 加列。
//!
//! 刻意這樣，改之前先讀：
//! - 每列的 `judge` 第一步先問「這件現在落在哪種卡、這種卡會不會畫這顆」（`shows`），對不上回 `not_now`：
//!   例如停在「其他」卡時照步驟表也收核准，直接送〔方向對〕（B57）不能被收下。
//! - 退回類（〔改方向〕〔送意見〕〔退回重寫〕〔退回去修〕）只在那一步寫了「退回到哪一步」時能按：
//!   沒寫的那一步照步驟表退回會取消整件，不是你要的「退回去改」。`YouNeed.can` 把會取消的退回也算能退，所以另外查。
//! - 停在合併後的格子做不完：給〔跳過〕（B82）、不給〔放棄〕。沒停下等你、還沒合併的給〔暫停〕〔放棄〕，
//!   核准計畫、確認方向、看示意圖三關照舊沒有〔放棄〕（可以退回去改）。逐列的對照在 `tests/web_press_table.rs`。
//! - 〔做到好〕〔停〕（B83）：畫的跟寫入那邊（`store/grant.rs` 的 `plan_through`）收的是同一批，少畫的三種見 `through_shows`。
//!   開著時另外兩個勾選框（B15、B25）收起來：勾了也沒作用。〔計畫寫好先停下給我看〕（B76）照列：標了的，做到好也過不了。
//! - 動作名、`check` 欄名、`input` 欄名、版本號加不加一抄自格式說明「每顆按鈕的動作」，
//!   `tests/web_press_table.rs` 第二段逐列對回正本。
//! - 畫面會畫、但歸後面幾條線的按鈕（`NOT_WIRED`）照樣列，標 `not_wired`；按了回「這顆按鈕還沒接上」。

use crate::engine::program::github::{
    MERGEABLE, MERGED, fix_from_merge, merges_next, needs_merge_press,
};
use crate::store::risk;
use crate::store::snap::{GrantRow, HeldRow, QuestionRow, Side};
use crate::store::sorted::{Entry, ToLook};
use crate::store::{
    GrantWhat, Millis, Read, Readable, Shelf, StoreError, UPGRADE_TABLE, You, page_may_mark,
};
use crate::web::press::held;
use foreman_core::decide::{Status, can_skip, locks_criteria, retry_to, shown_criteria};
use foreman_core::needs_you::{
    Can, Waiting, YouKind, ask_at, gate_ahead, gates_ahead, merge_ahead,
};
use foreman_core::place::Place;
use foreman_core::said::HANDOFF;
use foreman_core::switch::passed_one_way;
use foreman_core::table::{Body, CI_FILES, CONCLUSION, FactType, OUTSIDE, Step, Table};
use serde_json::{Value, json};

/// 判斷時看的這件工作：讀到的樣子、附帶的資料、畫面上落在哪（跟組整包同一份算法，`web/data/job.rs` 的 `seen`）。
pub struct Seen<'a> {
    pub read: &'a Read,
    pub side: &'a Side,
    /// 畫面的 `state`；讀不出來的那件是 `failed`。
    pub state: Option<&'static str>,
    /// 畫面看得到的等你（`you` 那欄有值時）。
    pub you: Option<&'a You>,
    /// 現在幾點（〔復原〕看在等的那筆到時了沒）。
    pub now: Millis,
}

impl<'a> Seen<'a> {
    fn ok(&self) -> Option<&'a Readable> {
        match self.read {
            Read::Ok(r) => Some(r),
            Read::Unreadable(_) => None,
        }
    }

    fn kind(&self) -> Option<YouKind> {
        self.you.map(|y| y.need.kind())
    }

    fn other(&self) -> Option<&'static str> {
        self.you.and_then(|y| y.need.other())
    }

    fn place(&self) -> Option<Place> {
        self.ok().map(|r| r.row.place)
    }

    /// 做完或放棄了。
    pub fn finished(&self) -> bool {
        match self.read {
            Read::Ok(r) => {
                matches!(r.row.job.status, Status::Done | Status::Cancelled)
                    || r.row.place == Place::Dropped
            }
            Read::Unreadable(u) => u.place == "dropped" || u.place == "done",
        }
    }

    /// 停在標「等你按開始」的關卡、去處本週（畫面 `approved_waiting_start`）。
    fn waiting_start(&self) -> bool {
        self.ok()
            .is_some_and(|r| r.waiting_start && r.row.place == Place::ThisWeek)
    }

    /// 照步驟表現在收不收這種回應。
    fn can(&self, c: Can) -> bool {
        self.you.is_some_and(|y| y.need.can.contains(&c))
    }

    /// 停的那一步寫了「退回到哪一步」。
    fn rejects_back(&self) -> bool {
        let (Some(r), Some(y)) = (self.ok(), self.you) else {
            return false;
        };
        let step = r.table.as_ref().and_then(|t| t.steps.get(y.need.step));
        matches!(
            step.map(|s| &s.body),
            Some(Body::Gate {
                reject_to: Some(_),
                ..
            })
        )
    }

    /// 停在程式格子沒做完、那格表裡寫了退回到哪：回退回的那一格（從 0 算）；其他回 `None`。
    /// 卡上列著還沒人照做的話時，直接到寫程式那格（`github::fix_from_merge`）。
    pub fn send_back_to(&self) -> Option<usize> {
        let r = self.ok()?;
        let Status::WaitingYou {
            step,
            why: foreman_core::decide::Why::Broken { .. },
            ..
        } = &r.row.job.status
        else {
            return None;
        };
        let table = r.table.as_ref()?;
        if self.unread() {
            let pr = self.side.pr.as_ref().map(|p| p.state.as_str());
            if let Some((_, to)) = fix_from_merge(&r.row.job.status, table, pr) {
                return Some(to);
            }
        }
        foreman_core::table::send_back_to(table, *step)
    }

    /// 停在合併那格、缺的只是你按〔合併〕（`github::needs_merge_press`）。
    pub fn needs_merge_press(&self) -> bool {
        let pr = self.side.pr.as_ref().map(|p| p.state.as_str());
        self.ok()
            .is_some_and(|r| needs_merge_press(&r.row.job.status, r.table.as_ref(), pr))
    }

    /// 卡上列的有還沒有 AI 照做的：送回去修才直接到寫程式那格。只剩 AI 讀過、沒人分的不算（`store/apply.rs` 的
    /// `returned_at_gate` 也只看沒讀到的，兩邊不同時卡上寫的格子會跟真的退到的不一樣）。
    pub fn unread(&self) -> bool {
        self.words().iter().any(|w| !w.read)
    }

    /// 按下去就會合進去時，你在〔對話〕說過、還沒有 AI 照做的話，與 AI 讀過、沒有人分過的；其他時候是空的。卡上列的（整包 `words`）
    /// 與按鈕帶的 `said` 都從這裡來：兩份對不上，會變成看到兩句、同意了三句。
    pub fn words(&self) -> &'a [ToLook] {
        if self.lands() { &self.side.words } else { &[] }
    }

    /// 按下去就會合進去時，你說過、還沒談定的事；其他時候是空的。有的話按了不收（`store/apply.rs` 的 `talks_left`）。
    pub fn talking(&self) -> &'a [Entry] {
        if self.lands() {
            &self.side.talking
        } else {
            &[]
        }
    }

    fn lands(&self) -> bool {
        let pr = self.side.pr.as_ref().map(|p| p.state.as_str());
        self.ok().is_some_and(|r| {
            (r.table.as_ref()).is_some_and(|t| merges_next(&r.row.job.status, t, pr))
        })
    }

    /// 〔做到好〕開著的那一格；沒開、按過〔停〕是 `None`。
    pub fn through(&self) -> Option<&'a GrantRow> {
        (self.side.grants.iter()).find(|g| g.what == GrantWhat::Through.as_str() && g.given)
    }

    /// 停在合併那關、或停在合併那格只缺你按〔合併〕：做到好開著時，畫面要寫停下的原因。
    pub fn stopped_at_merge(&self) -> bool {
        kind_is(self, YouKind::Merge) || self.needs_merge_press()
    }

    /// 停在合併後的格子做不完、跳得過去（`decide::can_skip`）：給〔跳過〕、不給〔放棄〕（程式都合進去了，記成放棄是錯的）。
    /// 收尾問過 GitHub、說其實沒合的不算：給〔放棄〕、不給〔跳過〕。
    fn can_skip(&self) -> bool {
        kind_is(self, YouKind::Failed)
            && (self.ok())
                .is_some_and(|r| r.table.as_ref().is_some_and(|t| can_skip(t, &r.row.job)))
    }

    /// 表裡現在這格或後面有沒有問 `ask` 的關卡。
    pub fn gate_ahead(&self, ask: &str) -> bool {
        let ahead = |r: &Readable| Some(gate_ahead(r.table.as_ref()?, &r.row.job.status, ask));
        self.ok().and_then(ahead).unwrap_or(false)
    }

    /// 有 PR、還沒合也沒關。
    fn pr_open(&self) -> bool {
        self.side
            .pr
            .as_ref()
            .is_some_and(|p| p.state != "merged" && p.state != "closed")
    }

    /// 現在的執行編號。
    fn run(&self) -> Option<u64> {
        self.ok().and_then(|r| r.row.job.status.run())
    }

    /// 這件還沒結束的〔併進〕那筆的到時時間；沒有是 `None`。
    fn merge_due(&self) -> Option<Millis> {
        let slot = held::merge_slot(self.ok()?.row.id);
        self.side
            .held
            .iter()
            .find(|h| h.slot == slot)
            .map(|h| h.due_at)
    }

    /// 停在「選一個」卡（AI 問的題還沒答完）。
    pub fn choosing(&self) -> bool {
        kind_is(self, YouKind::Choose)
    }

    /// 現在能選的那題：這次執行還沒答的題裡，第一題沒有在等 10 秒的（格式說明「`held`」那節）；
    /// 不是「選一個」卡、或全部都在等時是 `None`。
    pub fn open_question(&self) -> Option<&'a QuestionRow> {
        if !self.choosing() {
            return None;
        }
        self.side.questions.iter().find(|q| {
            let slot = held::question_slot(q.id);
            !self.side.held.iter().any(|h| h.slot == slot)
        })
    }

    /// 這件還沒結束的〔選項〕那幾筆（等 10 秒才送出的答題）。
    pub fn question_held(&self) -> impl Iterator<Item = &'a HeldRow> {
        self.side
            .held
            .iter()
            .filter(|h| h.slot.starts_with("question:"))
    }

    /// 〔對話〕送出一句時會發生什麼（畫面 `ai.chat_mode`，B37 也照它分支）；做完、取消、放棄、讀不出來是 `None`。
    /// 先後：做完／讀不出來 → 有題目沒答 → 這一格是 AI 還是程式（程式優先於其他停著的）。
    /// 送了會到審查那格的另給代號：審查不收話（`Step::reviews`），不能寫「它會讀到」。
    pub fn chat_mode(&self) -> Option<ChatMode> {
        if self.finished() {
            return None;
        }
        let r = self.ok()?;
        let status = &r.row.job.status;
        let step = match status {
            Status::Ready { step }
            | Status::Running { step, .. }
            | Status::WaitingYou { step, .. }
            | Status::WaitingChildren { step, .. }
            | Status::Halted { step } => Some(*step),
            Status::Pending | Status::Done | Status::Cancelled => None,
        };
        let at = |i: usize| r.table.as_ref()?.steps.get(i);
        let looks = |i: usize| at(i).is_some_and(Step::reviews);
        let reviewing = step.is_some_and(looks);
        if self.choosing() {
            return Some(if reviewing {
                ChatMode::Reviewing
            } else {
                ChatMode::Asked
            });
        }
        let body = step.and_then(at).map(|s| &s.body);
        let is_ai = matches!(body, Some(Body::Ai { .. }));
        let is_program = matches!(body, Some(Body::Program { .. }));
        // 在本週、按過開始才會真的起 AI；收著、暫停的照「先存著」。
        let going = r.row.place == Place::ThisWeek && r.row.started;
        Some(match status {
            Status::Running { .. } | Status::Ready { .. } if is_ai && going && reviewing => {
                ChatMode::Reviewing
            }
            Status::Running { .. } | Status::Ready { .. } if is_ai && going => ChatMode::Live,
            Status::WaitingYou { step, why, .. }
                if is_ai && kind_is(self, YouKind::Failed) && self.can(Can::Retry) =>
            {
                // 審查說不過的重試是退回前面的格子，逾時、出錯的才是重審一次。
                let back = (r.table.as_ref()).and_then(|t| retry_to(t, *step, why).ok());
                if back.is_some_and(looks) {
                    ChatMode::RetryReview
                } else {
                    ChatMode::Retry
                }
            }
            Status::Running { .. }
            | Status::Ready { .. }
            | Status::WaitingYou { .. }
            | Status::Halted { .. }
                if is_program =>
            {
                ChatMode::Program
            }
            _ if (kind_is(self, YouKind::FirstTake) || kind_is(self, YouKind::Conclusion))
                && going =>
            {
                ChatMode::Reply
            }
            _ if going && matches!(body, Some(Body::Children { wake: Some(_), .. })) => {
                ChatMode::Wake
            }
            _ => ChatMode::Later,
        })
    }

    /// 這件現在給網頁看的那份文字的指紋；沒有是 `null`。
    fn shown(&self, kind: &str) -> Value {
        self.side.shown.get(kind).map_or(Value::Null, |s| json!(s))
    }
}

/// 不能按的原因（格式說明「按鈕」那節的 `why`）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Why {
    NotNow,
    Finished,
    ChecksRunning,
    NotWired,
}

impl Why {
    pub fn code(self) -> &'static str {
        match self {
            Why::NotNow => "not_now",
            Why::Finished => "finished",
            Why::ChecksRunning => "checks_running",
            Why::NotWired => "not_wired",
        }
    }
}

/// 〔對話〕送出一句時會發生什麼（格式說明 `ai.chat_mode`）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ChatMode {
    /// AI 格子在跑、或排著馬上要起 AI：巡查下一輪送給它，做完手上這步讀到。
    Live,
    /// 審查的格子在跑、馬上要跑，或它問的題還沒答：存著，之後交給會改的 AI。
    Reviewing,
    /// AI 格子失敗停下、能重試：存著、同一筆交易重試，帶著這句重做（審查說不過的，是退回前面那格重做）。
    Retry,
    /// 同上，但重試回到的是審查的格子：照樣重試，這句先存著，之後交給會改的 AI。
    RetryReview,
    /// 有題目沒答：存著，答完接回時帶走。
    Asked,
    /// 程式格子在跑或停下：這一格沒有 AI，存著，之後叫 AI 時帶。
    Program,
    /// 其他還沒結束的（關卡、等子工作、還沒開始、收著、暫停）：存著，下一次叫 AI 時帶。
    Later,
    /// 停著等你看 AI 的回覆、看結論：送出就等於按〔回一句〕／〔退回重做〕／〔退回重寫〕，AI 接著同一段對話做。
    Reply,
    /// 統籌工作在管著底下的：存著，巡查看到有新的話就叫 AI 起來看（`worker/lead.rs`）。
    Wake,
}

impl ChatMode {
    pub fn code(self) -> &'static str {
        match self {
            ChatMode::Live => "live",
            ChatMode::Reviewing => "reviewing",
            ChatMode::Retry => "retry",
            ChatMode::RetryReview => "retry_review",
            ChatMode::Asked => "asked",
            ChatMode::Program => "program",
            ChatMode::Later => "later",
            ChatMode::Reply => "reply",
            ChatMode::Wake => "wake",
        }
    }
}

/// 比對值放什麼（`check` 那格）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CheckOf {
    None,
    /// 會合進去、你說過的話還沒有 AI 照做時才有：卡上最後一句的編號（`said`）。沒有這種話時整格不給。
    Words,
    /// 給網頁看的方向確認全文指紋。
    Direction,
    /// 給網頁看的那份看法（AI 的回覆、說明）全文指紋。
    Take,
    /// 給網頁看的那份結論全文指紋。
    Conclusion,
    /// 給網頁看的計畫、審查全文指紋（沒有審查是 null）。
    Plan,
    /// 給網頁看的那份 `.github/` 改動內容的指紋（面板 `ci_files.sha`）。
    CiFiles,
    /// 最新一版示意圖：「第幾版:整版指紋」。
    Mockup,
    /// PR 號；`head` 為真時加 PR 現在那一版，有沒人照做的話再加 `said`（同 `Words`）。
    Pr {
        head: bool,
    },
    /// 〔檢查過了就自己合〕：PR 號與現在那一版，比法同 `Pr { head: true }`，但不記成按了合併。
    PrAgree,
    /// 現在的風險值。
    Risk,
    /// 缺的那一項資料的名字。
    Fact,
    /// 完成條件第幾版（面板 `criteria.version`；0 是還沒鎖的草稿）。
    Criteria,
    /// 現在能選的那題：題號；`text` 為真時加題目原文（〔選項〕到時送出比的就是這句）。
    Question {
        text: bool,
    },
}

/// 按下去要寫什麼（還沒放畫面填的東西）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Go {
    Approve {
        run: u64,
    },
    /// 退回；`field` 是 `input` 裡打的那句的欄名。
    Reject {
        run: u64,
        field: &'static str,
    },
    Retry {
        run: u64,
    },
    GiveFact {
        run: u64,
        fact: String,
        ty: FactType,
    },
    To(Shelf),
    /// 移去處，一起存懂多少、要懂到多深（新工作那排的〔本週做〕〔以後〕）。
    ToGrasp(Shelf),
    /// 先等 10 秒（`held.rs`）：新工作那排的〔併進〕。
    Hold,
    /// 收回在等的那筆：〔併進〕旁的〔復原〕。
    Unhold,
    /// 送回去修：帶 `input.text` 那句退回表裡寫的那一格。
    SendBack {
        run: u64,
    },
    /// 跳過合併後做不完的格子，留一件剩事等你決定。
    Skip {
        run: u64,
    },
    /// 晚點提醒（`input` 的 `until`、`on_news`）；不動版本號。
    Snooze,
    /// 拿回來；不動版本號。
    Unsnooze,
    /// 標優先或取消（`input.on`）；不動版本號。
    Priority,
    Start,
    /// 放棄；`grasp` 為真時一起存懂多少、要懂到多深（新工作那排）；`settle` 為真時，
    /// 變成這件的剩事一起記成不用做（`not_wanted`）。
    Drop {
        grasp: bool,
        settle: bool,
    },
    /// 標上或拿掉「計畫要你本人看」（`input.on`）。
    Look,
    /// 勾或取消勾授權（`input.on`）；merge 那格勾的那一版取自比對值。
    Grant(GrantWhat),
    /// 改完成條件（`input.items`、`input.reason`）：鎖了換下一版，還沒鎖改草稿。
    EditCriteria,
    /// 〔選項〕答這一題（`input.key`）：先等 10 秒（`held.rs`），到時才真的答。
    Choose {
        question: i64,
    },
    /// 〔再討論〕開或關（`input.on`）：開著時這題到期不照預設答。不動版本號。
    Rediscuss {
        question: i64,
    },
    /// 〔選項〕旁的〔復原〕：收回 `input.held` 指的那一筆。
    UndoHeld,
    /// 〔對話〕送出一句（`input.text`）：`retry` 有值時跟〔重試〕同一筆交易（版本號加一），沒有只存著（不加）。
    Chat {
        retry: Option<u64>,
    },
    /// 〔重新開始〕：不寫，回這件現在的樣子。
    Restart,
    /// 看法、看結論那兩關回 AI 一句（`input.text`）：同一筆退回那一格、存那句。那句只從 `chat` 給 AI，退回的原因寫固定一句，
    /// 不然同一句會在題目出現兩次。
    Reply {
        run: u64,
    },
    /// 放著等什麼（內容在 `input`）、不再等（`store/waits.rs`）。
    Wait,
    Unwait,
    /// 開指揮線（`input.title` 是指揮線的名字）。
    Wrap,
    /// 改類型（`input.type`）。
    Type,
    /// 改挑的子專案（`input.sub`，null 是改回照標題算）。
    Sub,
    /// 重新開啟已結束的（`store/reopen.rs`）；回的那件可能是另開的。
    Reopen,
    /// 這個選擇還沒接上：回做不了，`raw` 是這句。
    NotWired(&'static str),
}

/// 一列。
pub struct Row {
    pub button: &'static str,
    pub action: &'static str,
    pub check: CheckOf,
    /// 格式說明「check」那欄的欄名（第二段對正本用）。
    pub check_fields: &'static [&'static str],
    pub input: &'static [&'static str],
    /// 成功後版本號加一（格式說明「版本號」那欄寫「加一」）。
    pub bumps: bool,
    /// 只在判斷說能按時才列（不能按就整顆不畫）：〔送回去修〕（B77）。
    pub only_if_can: bool,
    shows: Shows,
    judge: fn(&Seen) -> Result<Go, Why>,
}

impl Row {
    /// 這件的卡會不會畫這顆。
    pub fn shows(&self, s: &Seen) -> bool {
        (self.shows)(s)
    }

    /// 能不能按、按了寫什麼。卡不畫這顆的回 `not_now`；做完或放棄回 `finished`。
    pub fn judge(&self, s: &Seen) -> Result<Go, Why> {
        // 〔重新開啟〕只給已經結束的，其他每一顆都相反。
        if s.finished() && self.button != "B90" {
            return Err(Why::Finished);
        }
        if !(self.shows)(s) {
            return Err(Why::NotNow);
        }
        (self.judge)(s)
    }

    /// 這顆現在的比對值（整包 `buttons` 裡的 `check`）；沒有比對值是 `None`。
    pub fn check_now(&self, s: &Seen) -> Option<Value> {
        let pr = s.side.pr.as_ref();
        Some(match self.check {
            CheckOf::None => return None,
            CheckOf::Words => json!({"said": s.words().last()?.line.id}),
            CheckOf::Direction => json!({"direction": s.shown("direction")}),
            CheckOf::Take => json!({"take": s.shown("take")}),
            CheckOf::Conclusion => json!({"conclusion": s.shown(HANDOFF)}),
            CheckOf::Plan => json!({"plan": s.shown("plan"), "review": s.shown("review")}),
            CheckOf::CiFiles => json!({"ci_files": s.shown(CI_FILES)}),
            CheckOf::Mockup => {
                let m = s.side.mockup.as_ref();
                json!({"mockup": m.map(|m| format!("{}:{}", m.n, m.sha))})
            }
            CheckOf::Pr { head: true } => {
                let mut c = json!({"pr": pr.map(|p| p.number), "head": pr.map(|p| &p.head)});
                if let Some(last) = s.words().last() {
                    c["said"] = json!(last.line.id);
                }
                c
            }
            CheckOf::PrAgree => json!({"pr": pr.map(|p| p.number), "head": pr.map(|p| &p.head)}),
            CheckOf::Pr { head: false } => json!({"pr": pr.map(|p| p.number)}),
            CheckOf::Risk => {
                let mut c = json!({"risk": s.ok().and_then(|r| risk::value(&r.row.job))});
                // 上面的統籌工作一勾，拿掉會怎樣就變了，這件的版本號卻沒變。
                if let Some(look) = &s.side.look {
                    c["off"] = json!(look.off);
                }
                c
            }
            CheckOf::Fact => json!({"fact": missing_fact(s).map(|(f, _)| f)}),
            CheckOf::Criteria => json!({"criteria": criteria_version(s)}),
            CheckOf::Question { text } => {
                let q = s.open_question();
                if text {
                    json!({"question": q.map(|q| q.id), "text": q.map(|q| &q.question)})
                } else {
                    json!({"question": q.map(|q| q.id)})
                }
            }
        })
    }
}

fn kind_is(s: &Seen, k: YouKind) -> bool {
    s.kind() == Some(k)
}

/// 給你看「要做什麼」的兩種卡：完整流程的方向確認、小修的〔開始〕。
fn confirms_direction(s: &Seen) -> bool {
    kind_is(s, YouKind::ConfirmDirection) || kind_is(s, YouKind::ConfirmStart)
}

fn missing_fact(s: &Seen) -> Option<(String, FactType)> {
    match &s.you?.need.waiting {
        Waiting::MissingFact { fact, ty: Some(ty) } => Some((fact.clone(), *ty)),
        _ => None,
    }
}

/// 照步驟表收核准。
fn approve(s: &Seen) -> Result<Go, Why> {
    match s.run() {
        Some(run) if s.can(Can::Approve) => Ok(Go::Approve { run }),
        _ => Err(Why::NotNow),
    }
}

/// 照步驟表收再試。
fn retry(s: &Seen) -> Result<Go, Why> {
    match s.run() {
        Some(run) if s.can(Can::Retry) => Ok(Go::Retry { run }),
        _ => Err(Why::NotNow),
    }
}

/// 照步驟表收退回、而且那一步寫了退回到哪一步。
fn reject(s: &Seen, field: &'static str) -> Result<Go, Why> {
    match s.run() {
        Some(run) if s.can(Can::Reject) && s.rejects_back() => Ok(Go::Reject { run, field }),
        _ => Err(Why::NotNow),
    }
}

/// 看法、看結論那兩關回一句：〔回一句〕〔退回重做〕〔退回重寫〕與〔對話〕送出走同一條。
fn reply(s: &Seen) -> Result<Go, Why> {
    match s.run() {
        Some(run) if s.can(Can::Reject) && s.rejects_back() => Ok(Go::Reply { run }),
        _ => Err(Why::NotNow),
    }
}

fn pr_merge(s: &Seen) -> Result<Go, Why> {
    // 停在合併那格、只缺你按：記下你看到的那一版，同一筆重跑那格。
    if s.needs_merge_press() {
        return retry(s);
    }
    match s.side.pr.as_ref().map(|p| p.state.as_str()) {
        Some("checking") => Err(Why::ChecksRunning),
        // 已經在 GitHub 上合掉的也要你按一下：合併那格看到已經合併就往下走。
        Some(MERGEABLE | MERGED) => approve(s),
        _ => Err(Why::NotNow),
    }
}

fn pr_return(s: &Seen) -> Result<Go, Why> {
    if s.side.pr.is_none() {
        return Err(Why::NotNow);
    }
    reject(s, "reason")
}

/// 〔計畫寫好先停下給我看〕：標了的在方向確認、核准計畫、沒停下等你又還沒合併時拿得掉；沒標的跟寫入那邊問同一支。
/// 停在方向確認時移到「以後」「暫停」的，寫入那邊收、這裡不列：那張卡沒在問方向。
fn look_shows(s: &Seen) -> bool {
    let direction = kind_is(s, YouKind::ConfirmDirection);
    if s.side.look.is_some() {
        return direction
            || kind_is(s, YouKind::ApprovePlan)
            || (s.you.is_none() && not_merged_yet(s));
    }
    let may = |r: &Readable| (r.table.as_ref()).is_some_and(|t| page_may_mark(t, &r.row.job));
    direction && s.ok().is_some_and(may)
}

fn drop_any(s: &Seen) -> Result<Go, Why> {
    match s.read {
        // 存的狀態讀不回來的寫不出新狀態，放不掉（`store/apply.rs` 的 `plan_move`）。
        Read::Unreadable(u) if matches!(u.error, StoreError::BadState { .. }) => Err(Why::NotNow),
        _ => Ok(Go::Drop {
            grasp: false,
            settle: not_wanted(s),
        }),
    }
}

/// 停在這幾種時按〔放棄〕是「這件事不做了」：剩事變來的，那件剩事一起記成不用做。
/// 出錯、超出範圍的不算：那是這次沒做成，剩事回到「收尾」等使用者決定。
fn not_wanted(s: &Seen) -> bool {
    // 資料檔記著 PR 已經合掉的：事情做完了，不是不做。剛在 GitHub 上合掉、還沒記到的認不出來。
    let merged = s.side.pr.as_ref().is_some_and(|p| p.state == MERGED);
    match s.kind() {
        Some(YouKind::ConfirmStart | YouKind::FirstTake | YouKind::Conclusion) => true,
        Some(YouKind::Merge | YouKind::Choose) => !merged,
        Some(YouKind::Failed) => s.needs_merge_press(),
        Some(YouKind::Other) => s.other() == Some("after_cancelled"),
        Some(_) => false,
        // 停在收尾的畫面也是 waiting，但它還有剩事，放不掉。
        // 還沒動工才算不做了；做到一半被停掉的不算，那件剩事要回去給使用者決定。還沒決定去處的有自己那顆（B31）。
        None => {
            !undecided(s)
                && s.ok()
                    .is_some_and(|r| r.row.job.status == Status::Pending || r.waiting_start)
        }
    }
}

/// 程式還沒合併、還停得掉：讀得出步驟表、沒走過合併那格（正在合也算走過）、不在收尾、PR 沒在 GitHub 上被合掉。
fn not_merged_yet(s: &Seen) -> bool {
    let merged = s.side.pr.as_ref().is_some_and(|p| p.state == MERGED);
    !merged
        && !s.finished()
        && s.ok().is_some_and(|r| {
            r.wrap_up.is_none()
                && (r.table.as_ref()).is_some_and(|t| passed_one_way(&r.row.job, t).is_none())
        })
}

/// 沒停下等你、在本週的四組：在做、AI 不見了、在等、還沒開始。
fn on_its_way(s: &Seen) -> bool {
    matches!(
        s.state,
        Some("working" | "ai_gone" | "waiting" | "not_started")
    )
}

/// 〔暫停〕：沒停下等你的，與停在方向、示意圖、核准計畫、看結論、合併的（移回來還停在原本那關）；
/// 停在答題的也給，但那題不留：移回本週再開始時，AI 從那一步重做。
/// 等子工作的不給，暫停只停得了自己，子工作會照跑；已經放著等的也不給。
fn pause_shows(s: &Seen) -> bool {
    let children = |st: &Status| matches!(st, Status::WaitingChildren { .. });
    let at_gate = matches!(
        s.kind(),
        Some(
            YouKind::ConfirmDirection
                | YouKind::ConfirmStart
                | YouKind::Mockup
                | YouKind::ApprovePlan
                | YouKind::Conclusion
                | YouKind::Merge
                | YouKind::Choose
        )
    );
    (on_its_way(s) || at_gate)
        // 剛選了答案、10 秒內會送出的不給，先按〔復原〕（同 `wait_shows`）。
        && s.question_held().next().is_none()
        && s.side.parked().is_none()
        && not_merged_yet(s)
        && !s.ok().is_some_and(|r| children(&r.row.job.status))
}

/// 沒停下等你時的〔放棄〕：本週那四組，加上收在「以後」「暫停」的。還沒決定去處的有自己那顆（B31）。
fn drop_shows(s: &Seen) -> bool {
    let shelved = matches!(s.place(), Some(Place::Later | Place::Paused));
    (on_its_way(s) || shelved) && not_merged_yet(s)
}

/// 〔計畫審過就直接做〕：核准計畫那頁與還沒開始那排，而且表裡現在這格或後面有核准計畫那一關。
/// 標了要你本人看的不列：標記擋得住它，勾了也過不了。
fn plan_pass_shows(s: &Seen) -> bool {
    s.through().is_none()
        && s.side.look.is_none()
        && (kind_is(s, YouKind::ApprovePlan) || (not_started(s) && !s.waiting_start()))
        && s.gate_ahead("approve_plan")
}

/// 〔檢查過了就自己合〕：在做的工作（沒停下等你，跟畫面 `views.js` 預設分支同一個判斷）、有沒合沒關的 PR、
/// 表裡現在這格或後面有合併那一關。走到合併頁時直接按〔合併〕，不畫它。
fn merge_agree_shows(s: &Seen) -> bool {
    s.through().is_none() && s.you.is_none() && s.pr_open() && s.gate_ahead("merge")
}

/// 〔做到好〕／〔停〕：沒開時跟寫入那邊（`grant.rs` 的 `plan_through`）收的是同一批，只少「改到不能改的地方」那種卡；
/// 開著時不在本週的不列（移回來才停得了），步驟表讀不出來的也不列。
fn through_shows(s: &Seen) -> bool {
    let Some(r) = s.ok().filter(|r| r.row.place == Place::ThisWeek) else {
        return false;
    };
    if s.finished() {
        return false;
    }
    if s.through().is_some() {
        return s.side.pr.as_ref().is_none_or(|p| p.state != MERGED);
    }
    // 改到不能改的地方：按了也走不下去。看步驟表那格，不看 `you`（移回本週、還沒按開始時是空的）。
    let status = &r.row.job.status;
    let stuck = |t: &Table| match status {
        Status::WaitingYou { step, .. } => ask_at(t, *step) == Some(OUTSIDE),
        _ => false,
    };
    let table = r.table.as_ref();
    !s.side.listed && table.is_some_and(|t| !stuck(t) && merge_ahead(t, status))
}

/// 給你看的完成條件是第幾版，草稿是 0，沒有條件是 `None`（跟面板 `criteria.version` 同一支）。
fn criteria_version(s: &Seen) -> Option<u32> {
    let r = s.ok()?;
    shown_criteria(r.table.as_ref(), &r.row.job).map(|c| c.version)
}

/// 停在逐條判完成條件的那一格不過：條件寫不清楚時改了再重試才有用。沒做完的不算（重試就會照現在的條件判）；
/// 交接那格也判，但沒達到照樣過，改條件救不了它。
fn judged_and_failed(s: &Seen) -> bool {
    let Some(r) = s.ok().filter(|_| kind_is(s, YouKind::Failed)) else {
        return false;
    };
    let Status::WaitingYou {
        step,
        why: foreman_core::decide::Why::Failed { .. },
        ..
    } = &r.row.job.status
    else {
        return false;
    };
    let step = r.table.as_ref().and_then(|t| t.steps.get(*step));
    step.is_some_and(|st| {
        let checks = matches!(
            st.body,
            Body::Ai {
                checks_criteria: true,
                ..
            }
        );
        checks && !st.gives_leftovers()
    })
}

/// 〔改完成條件〕：核准計畫頁停的這一關會鎖條件、有草稿（或已經鎖了）；合併頁、判條件那格不過的失敗卡已經鎖了；
/// 小修看示意圖那關也鎖了（〔開始〕在前面）：看圖改了主意，當場就能改。一般工作那關還沒鎖，不畫。
/// 規則正本在 `decide.rs` 的 `set_criteria`（寫入那筆再判一次），這裡只決定畫不畫。
fn criteria_edit_shows(s: &Seen) -> bool {
    let Some(r) = s.ok() else {
        return false;
    };
    let c = &r.row.job.criteria;
    if c.locked.is_some() {
        return kind_is(s, YouKind::ApprovePlan)
            || kind_is(s, YouKind::Merge)
            || kind_is(s, YouKind::Mockup)
            || judged_and_failed(s);
    }
    let locks = |step: usize| r.table.as_ref().is_some_and(|t| locks_criteria(t, step));
    kind_is(s, YouKind::ApprovePlan)
        && c.draft.is_some()
        && s.you.is_some_and(|y| locks(y.need.step))
}

/// 〔選項〕〔再討論〕：有能選的那題才畫（全部在等 10 秒時只畫〔復原〕）。
fn question_shows(s: &Seen) -> bool {
    s.open_question().is_some()
}

/// 〔復原〕（B74）：有還沒到時的〔選項〕那筆才能按；到時了（巡查最多晚一秒送出）回 not_now。
fn undo_held(s: &Seen) -> Result<Go, Why> {
    if s.question_held().any(|h| h.due_at > s.now) {
        Ok(Go::UndoHeld)
    } else {
        Err(Why::NotNow)
    }
}

/// 統籌工作，停在開著的那一格。底下全部結束、在等你的不算：已經沒有計畫要審。
fn managing(s: &Seen) -> bool {
    let open = |st: &Status| matches!(st, Status::WaitingChildren { open: true, .. });
    !kind_is(s, YouKind::AllDone) && s.ok().is_some_and(|r| open(&r.row.job.status))
}

/// 〔暫不處理〕的四種等待：沒結束、沒在等；步驟表改版的工作先後由程式排，不列。
/// 收不收以 `store/waits.rs` 的 `plan_set` 為準。
fn wait_shows(s: &Seen) -> bool {
    let may = |t: &Table| t.name != UPGRADE_TABLE;
    !s.finished()
        && s.side.wait.is_none()
        // 剛選了答案、10 秒內會送出的不收，先按〔復原〕。
        && s.question_held().next().is_none()
        && (s.ok()).is_some_and(|r| r.table.as_ref().is_some_and(may))
}

/// 〔開指揮線〕：沒結束、自己不是指揮線、不在別件底下。收不收以 `store/attach.rs` 的 `plan_attach` 為準。
fn wrap_shows(s: &Seen) -> bool {
    let may = |t: &Table| !t.leads() && t.name != UPGRADE_TABLE;
    !s.finished()
        && (s.ok()).is_some_and(|r| r.row.parent.is_none() && r.table.as_ref().is_some_and(may))
}

fn not_started(s: &Seen) -> bool {
    s.state == Some("not_started")
}

fn undecided(s: &Seen) -> bool {
    s.place() == Some(Place::Undecided)
}

const NONE: &[&str] = &[];

/// 這條接上的每一列。順序照格式說明動作表。
pub static ROWS: &[Row] = &[
    Row {
        button: "B19",
        action: "take_accept",
        check: CheckOf::Take,
        check_fields: &["take"],
        input: NONE,
        bumps: true,
        only_if_can: false,
        shows: |s| kind_is(s, YouKind::FirstTake),
        judge: approve,
    },
    Row {
        button: "B20",
        action: "take_comment",
        check: CheckOf::Take,
        check_fields: &["take"],
        input: &["text"],
        bumps: true,
        only_if_can: false,
        shows: |s| kind_is(s, YouKind::FirstTake),
        judge: reply,
    },
    Row {
        // 最新那一版在編輯器裡給他看過才列；寫入那筆再判一次（`store/conclusion.rs` 的 `unseen`）。
        button: "B95",
        action: "conclusion_accept",
        check: CheckOf::Conclusion,
        check_fields: &["conclusion"],
        input: NONE,
        bumps: true,
        only_if_can: true,
        shows: |s| kind_is(s, YouKind::Conclusion),
        judge: |s| match &s.side.conclusion {
            Some(c) if c.seen.is_some() => approve(s),
            _ => Err(Why::NotNow),
        },
    },
    Row {
        button: "B96",
        action: "conclusion_comment",
        check: CheckOf::Conclusion,
        check_fields: &["conclusion"],
        input: &["text"],
        bumps: true,
        only_if_can: false,
        shows: |s| kind_is(s, YouKind::Conclusion),
        judge: reply,
    },
    Row {
        button: "B11",
        action: "snooze_set",
        check: CheckOf::None,
        check_fields: NONE,
        input: &["until", "on_news"],
        // 晚點提醒是使用者自己的事，不讓版本號加一（格式說明「版本號」那節）。
        bumps: false,
        only_if_can: false,
        // 每張等你的卡都有；已經收著的按了是改時間。選「有新動靜再說」時擋住 AI 的不收，寫入那筆再驗一次。
        shows: |s| s.you.is_some(),
        judge: |_| Ok(Go::Snooze),
    },
    Row {
        button: "B11",
        action: "snooze_clear",
        check: CheckOf::None,
        check_fields: NONE,
        input: NONE,
        bumps: false,
        only_if_can: false,
        shows: |s| s.state == Some("snoozed"),
        judge: |_| Ok(Go::Unsnooze),
    },
    Row {
        button: "B97",
        action: "priority_set",
        check: CheckOf::None,
        check_fields: NONE,
        input: &["on"],
        // 優先是使用者自己的排法，不讓版本號加一（格式說明「版本號」那節）。
        bumps: false,
        only_if_can: false,
        // 做完、放棄的 `judge` 前面統一回已結束；寫入那筆再驗一次（`store/apply.rs` 的 `may_prioritize`）。
        // 讀不出來的沒有卡片可畫，寫入那筆也讀不回狀態，不列。
        shows: |s| !s.finished() && s.ok().is_some(),
        judge: |_| Ok(Go::Priority),
    },
    Row {
        button: "B12",
        action: "question_answer",
        check: CheckOf::Question { text: true },
        check_fields: &["question", "text"],
        input: &["key"],
        // 按下先等 10 秒，真的送出那刻才加一（`held.rs`）。
        bumps: false,
        only_if_can: false,
        shows: question_shows,
        judge: |s| match s.open_question() {
            Some(q) => Ok(Go::Choose { question: q.id }),
            None => Err(Why::NotNow),
        },
    },
    Row {
        button: "B13",
        action: "question_rediscuss",
        check: CheckOf::Question { text: false },
        check_fields: &["question"],
        input: &["on"],
        // 題目沒被答掉，版本號不動（格式說明動作表）。
        bumps: false,
        only_if_can: false,
        shows: question_shows,
        judge: |s| match s.open_question() {
            Some(q) => Ok(Go::Rediscuss { question: q.id }),
            None => Err(Why::NotNow),
        },
    },
    Row {
        button: "B14",
        action: "plan_approve",
        check: CheckOf::Plan,
        check_fields: &["plan", "review"],
        input: NONE,
        bumps: true,
        only_if_can: false,
        shows: |s| kind_is(s, YouKind::ApprovePlan),
        judge: approve,
    },
    Row {
        button: "B15",
        action: "plan_pass",
        check: CheckOf::None,
        check_fields: NONE,
        input: &["on"],
        bumps: true,
        only_if_can: false,
        shows: plan_pass_shows,
        judge: |_| Ok(Go::Grant(GrantWhat::Plan)),
    },
    Row {
        button: "B16",
        action: "children_plan_pass",
        check: CheckOf::None,
        check_fields: NONE,
        input: &["on"],
        bumps: true,
        only_if_can: false,
        shows: managing,
        judge: |_| Ok(Go::Grant(GrantWhat::ChildrenPlan)),
    },
    Row {
        button: "B17",
        action: "mockup_accept",
        check: CheckOf::Mockup,
        check_fields: &["mockup"],
        input: NONE,
        bumps: true,
        only_if_can: false,
        shows: |s| kind_is(s, YouKind::Mockup),
        judge: approve,
    },
    Row {
        button: "B18",
        action: "mockup_comment",
        check: CheckOf::Mockup,
        check_fields: &["mockup"],
        input: &["text"],
        bumps: true,
        only_if_can: false,
        shows: |s| kind_is(s, YouKind::Mockup),
        judge: |s| reject(s, "text"),
    },
    Row {
        button: "B21",
        action: "job_retry",
        check: CheckOf::Words,
        check_fields: NONE,
        input: NONE,
        bumps: true,
        only_if_can: false,
        // 缺的只是你按〔合併〕時不給：重跑只會再停一次（那種給 B24）。
        shows: |s| kind_is(s, YouKind::Failed) && !s.needs_merge_press(),
        judge: retry,
    },
    Row {
        button: "B37",
        action: "chat_send",
        check: CheckOf::None,
        check_fields: NONE,
        input: &["text"],
        // 看情況：AI 格子失敗停下那種跟重試同一筆、加一；其他只存著、不加（`web_press_table` 逐狀態對）。
        bumps: false,
        only_if_can: false,
        shows: |s| !s.finished(),
        // 做完、取消、放棄由 `Row::judge` 先擋成 `Why::Finished`，到不了這裡。
        // 跟畫面的 `ai.chat_mode` 同一個判斷（`Seen::chat_mode`），不另寫一份：
        // 只有 AI 格子失敗才帶話重試；程式格子失敗的重試是〔放行重跑〕，那句沒人讀，只存著。
        judge: |s| match (s.chat_mode(), s.run()) {
            (None, _) => Err(Why::NotNow),
            (Some(ChatMode::Retry | ChatMode::RetryReview), Some(run)) => {
                Ok(Go::Chat { retry: Some(run) })
            }
            (Some(ChatMode::Reply), _) => reply(s),
            (Some(_), _) => Ok(Go::Chat { retry: None }),
        },
    },
    Row {
        button: "B22",
        action: "place_pause",
        check: CheckOf::None,
        check_fields: NONE,
        input: NONE,
        bumps: true,
        only_if_can: false,
        // 超出小修範圍那種卡也有，字是〔交回 wf〕：程式與分支留著，移到「暫停」。
        shows: |s| {
            kind_is(s, YouKind::Failed)
                || kind_is(s, YouKind::Scope)
                || kind_is(s, YouKind::FirstTake)
                || pause_shows(s)
        },
        judge: |s| match s.place() {
            Some(Place::ThisWeek) => Ok(Go::To(Shelf::Paused)),
            _ => Err(Why::NotNow),
        },
    },
    Row {
        button: "B23",
        action: "place_drop",
        check: CheckOf::None,
        check_fields: NONE,
        input: &["reason"],
        bumps: true,
        only_if_can: false,
        shows: |s| {
            matches!(
                s.kind(),
                Some(
                    YouKind::Failed
                        | YouKind::ChildCancelled
                        | YouKind::AllDone
                        | YouKind::Other
                        | YouKind::Scope
                        | YouKind::CiFiles
                )
            ) && !s.can_skip()
                || matches!(s.read, Read::Unreadable(_))
                || not_wanted(s)
                || drop_shows(s)
        },
        judge: drop_any,
    },
    Row {
        button: "B24",
        action: "pr_merge",
        check: CheckOf::Pr { head: true },
        check_fields: &["pr", "head"],
        input: NONE,
        bumps: true,
        only_if_can: false,
        shows: |s| kind_is(s, YouKind::Merge) || s.needs_merge_press(),
        judge: pr_merge,
    },
    Row {
        button: "B25",
        action: "pr_merge_agree",
        check: CheckOf::PrAgree,
        check_fields: &["pr", "head"],
        input: &["on"],
        bumps: true,
        only_if_can: false,
        shows: merge_agree_shows,
        judge: |_| Ok(Go::Grant(GrantWhat::Merge)),
    },
    Row {
        button: "B26",
        action: "pr_return",
        check: CheckOf::Pr { head: false },
        check_fields: &["pr"],
        input: &["reason"],
        bumps: true,
        only_if_can: false,
        shows: |s| kind_is(s, YouKind::Merge),
        judge: pr_return,
    },
    Row {
        button: "B31",
        action: "place_this_week",
        check: CheckOf::None,
        check_fields: NONE,
        input: &["know", "depth"],
        bumps: true,
        only_if_can: false,
        shows: undecided,
        judge: |_| Ok(Go::ToGrasp(Shelf::ThisWeek)),
    },
    Row {
        button: "B31",
        action: "place_later",
        check: CheckOf::None,
        check_fields: NONE,
        input: &["know", "depth"],
        bumps: true,
        only_if_can: false,
        shows: undecided,
        judge: |_| Ok(Go::ToGrasp(Shelf::Later)),
    },
    Row {
        button: "B31",
        action: "job_merge_into",
        check: CheckOf::None,
        check_fields: NONE,
        input: &["into", "know", "depth"],
        // 按下先等 10 秒，真的送出那刻才加一（`held.rs`）。
        bumps: false,
        only_if_can: false,
        shows: undecided,
        judge: |_| Ok(Go::Hold),
    },
    Row {
        button: "B31",
        action: "place_drop",
        check: CheckOf::None,
        check_fields: NONE,
        input: &["reason", "know", "depth"],
        bumps: true,
        only_if_can: false,
        shows: undecided,
        // 還沒決定去處就放棄，也是決定不做。
        judge: |_| {
            Ok(Go::Drop {
                grasp: true,
                settle: true,
            })
        },
    },
    Row {
        button: "B33",
        action: "job_start",
        check: CheckOf::None,
        check_fields: NONE,
        input: NONE,
        bumps: true,
        only_if_can: false,
        shows: |s| not_started(s) && !s.waiting_start(),
        judge: |s| match s.ok() {
            Some(r) if r.row.place == Place::ThisWeek && !r.row.started => Ok(Go::Start),
            _ => Err(Why::NotNow),
        },
    },
    Row {
        button: "B34",
        action: "job_restart",
        check: CheckOf::None,
        check_fields: NONE,
        input: NONE,
        bumps: false,
        only_if_can: false,
        shows: |s| s.state == Some("ai_gone"),
        judge: |_| Ok(Go::Restart),
    },
    Row {
        button: "B38",
        action: "place_this_week",
        check: CheckOf::None,
        check_fields: NONE,
        input: NONE,
        bumps: true,
        only_if_can: false,
        shows: |s| s.place() == Some(Place::Paused),
        judge: |_| Ok(Go::To(Shelf::ThisWeek)),
    },
    Row {
        button: "B39",
        action: "place_this_week",
        check: CheckOf::None,
        check_fields: NONE,
        input: NONE,
        bumps: true,
        only_if_can: false,
        shows: |s| s.place() == Some(Place::Later),
        judge: |_| Ok(Go::To(Shelf::ThisWeek)),
    },
    Row {
        button: "B57",
        action: "direction_ok",
        check: CheckOf::Direction,
        check_fields: &["direction"],
        input: NONE,
        bumps: true,
        only_if_can: false,
        shows: confirms_direction,
        judge: approve,
    },
    Row {
        button: "B58",
        action: "direction_change",
        check: CheckOf::Direction,
        check_fields: &["direction"],
        input: &["text"],
        bumps: true,
        only_if_can: false,
        shows: confirms_direction,
        judge: |s| reject(s, "text"),
    },
    Row {
        button: "B59",
        action: "fact_give",
        check: CheckOf::Fact,
        check_fields: &["fact"],
        input: &["value"],
        bumps: true,
        only_if_can: false,
        shows: |s| kind_is(s, YouKind::MissingFact),
        judge: |s| match (s.run(), missing_fact(s)) {
            (Some(run), Some((fact, ty))) if s.can(Can::GiveFact) => {
                Ok(Go::GiveFact { run, fact, ty })
            }
            _ => Err(Why::NotNow),
        },
    },
    Row {
        button: "B60",
        action: "children_go_on",
        check: CheckOf::None,
        check_fields: NONE,
        input: NONE,
        bumps: true,
        only_if_can: false,
        shows: |s| kind_is(s, YouKind::ChildCancelled),
        judge: approve,
    },
    Row {
        button: "B63",
        action: "job_start",
        check: CheckOf::None,
        check_fields: NONE,
        input: NONE,
        bumps: true,
        only_if_can: false,
        shows: |s| not_started(s) && s.waiting_start(),
        judge: |s| match s.run() {
            Some(run) => Ok(Go::Approve { run }),
            None => Err(Why::NotNow),
        },
    },
    Row {
        button: "B66",
        action: "job_merge_undo",
        check: CheckOf::None,
        check_fields: NONE,
        input: NONE,
        bumps: false,
        only_if_can: false,
        // 只在有〔併進〕在等時畫；到時了（巡查最多晚一秒送出）回 not_now。
        shows: |s| undecided(s) && s.merge_due().is_some(),
        judge: |s| match s.merge_due() {
            Some(due) if due > s.now => Ok(Go::Unhold),
            _ => Err(Why::NotNow),
        },
    },
    Row {
        button: "B71",
        action: "criteria_edit",
        check: CheckOf::Criteria,
        check_fields: &["criteria"],
        input: &["items", "reason"],
        bumps: true,
        only_if_can: false,
        shows: criteria_edit_shows,
        judge: |_| Ok(Go::EditCriteria),
    },
    Row {
        button: "B72",
        action: "start_anyway",
        check: CheckOf::None,
        check_fields: NONE,
        input: NONE,
        bumps: true,
        only_if_can: false,
        shows: |s| s.other() == Some("after_cancelled"),
        judge: approve,
    },
    Row {
        button: "B73",
        action: "gate_pass",
        check: CheckOf::None,
        check_fields: NONE,
        input: NONE,
        bumps: true,
        only_if_can: false,
        // 超出小修範圍、照樣做得完的（改太多行）也用這顆，字是〔這次照樣審完合併〕；改到不能改的地方不收核准，不畫。
        shows: |s| {
            s.other() == Some("gate_unknown") || (kind_is(s, YouKind::Scope) && s.can(Can::Approve))
        },
        judge: approve,
    },
    Row {
        // 推上去前看一眼的〔看過了，推上去〕：一定帶看到的是哪一份，沒帶的寫入那邊不收（`store/apply.rs` 的 `unseen_ci`）。
        button: "B73",
        action: "ci_pass",
        check: CheckOf::CiFiles,
        check_fields: &["ci_files"],
        input: NONE,
        bumps: true,
        only_if_can: false,
        shows: |s| kind_is(s, YouKind::CiFiles),
        judge: approve,
    },
    Row {
        button: "B70",
        action: "plan_return",
        check: CheckOf::Plan,
        check_fields: &["plan", "review"],
        input: &["reason"],
        bumps: true,
        only_if_can: false,
        shows: |s| kind_is(s, YouKind::ApprovePlan),
        judge: |s| reject(s, "reason"),
    },
    Row {
        button: "B74",
        action: "press_undo",
        check: CheckOf::None,
        check_fields: NONE,
        input: &["held"],
        bumps: false,
        only_if_can: false,
        // 只在有〔選項〕在等時畫（〔併進〕那筆的復原是 B66）。
        shows: |s| s.choosing() && s.question_held().next().is_some(),
        judge: undo_held,
    },
    Row {
        button: "B76",
        action: "risk_raise",
        check: CheckOf::Risk,
        check_fields: &["risk", "off"],
        input: &["on"],
        bumps: true,
        only_if_can: false,
        shows: look_shows,
        judge: |_| Ok(Go::Look),
    },
    Row {
        button: "B77",
        action: "job_send_back",
        check: CheckOf::None,
        check_fields: NONE,
        input: &["text"],
        bumps: true,
        // 只有控制程式自己停下（程式格子沒做完）、表裡寫了退回到哪的才有；其他失敗卡整顆不畫。
        only_if_can: true,
        shows: |s| kind_is(s, YouKind::Failed),
        judge: |s| match (s.run(), s.send_back_to()) {
            (Some(run), Some(_)) => Ok(Go::SendBack { run }),
            _ => Err(Why::NotNow),
        },
    },
    Row {
        // 推上去前看一眼的〔退回重改〕：那是關卡，走退回，不是上面那種「控制程式停下、送回去修」。
        button: "B77",
        action: "ci_return",
        check: CheckOf::CiFiles,
        check_fields: &["ci_files"],
        input: &["text"],
        bumps: true,
        only_if_can: false,
        shows: |s| kind_is(s, YouKind::CiFiles),
        judge: |s| reject(s, "text"),
    },
    Row {
        button: "B82",
        action: "skip_after_merge",
        check: CheckOf::None,
        check_fields: NONE,
        input: NONE,
        bumps: true,
        only_if_can: false,
        // 收不收的規則正本在 `decide.rs` 的 `can_skip`，寫入那筆再判一次；有它就沒有 B23。
        shows: |s| s.can_skip(),
        judge: |s| s.run().map(|run| Go::Skip { run }).ok_or(Why::NotNow),
    },
    Row {
        button: "B83",
        action: "job_through",
        check: CheckOf::None,
        check_fields: NONE,
        input: &["on"],
        bumps: true,
        only_if_can: false,
        // 沒開時是〔做到好〕，開著時是〔停〕。停在核准計畫、示意圖按下去當場過：比的是整件的版本號，換了一份版本號一定變。
        shows: through_shows,
        judge: |_| Ok(Go::Grant(GrantWhat::Through)),
    },
    Row {
        button: "B85",
        action: "lead_finish",
        check: CheckOf::None,
        check_fields: NONE,
        input: NONE,
        bumps: true,
        only_if_can: false,
        shows: |s| kind_is(s, YouKind::AllDone),
        judge: approve,
    },
    Row {
        button: "B87",
        action: "wait_set",
        check: CheckOf::None,
        check_fields: NONE,
        input: &["kind", "what", "until", "job"],
        bumps: true,
        only_if_can: false,
        shows: wait_shows,
        judge: |_| Ok(Go::Wait),
    },
    Row {
        button: "B88",
        action: "wait_clear",
        check: CheckOf::None,
        check_fields: NONE,
        input: NONE,
        bumps: true,
        only_if_can: false,
        shows: |s| s.side.wait.is_some(),
        judge: |_| Ok(Go::Unwait),
    },
    Row {
        button: "B89",
        action: "type_set",
        check: CheckOf::None,
        check_fields: NONE,
        input: &["type"],
        bumps: true,
        only_if_can: false,
        shows: |s| {
            !s.finished() && (s.ok()).is_some_and(|r| r.table.as_ref().is_some_and(|t| !t.leads()))
        },
        judge: |_| Ok(Go::Type),
    },
    Row {
        button: "B90",
        action: "job_reopen",
        check: CheckOf::None,
        check_fields: NONE,
        input: NONE,
        // 看情況：接回原本那件的加一；另開一件的，原本那件不動。
        bumps: false,
        only_if_can: true,
        shows: |s| s.side.reopen && s.ok().is_some(),
        judge: |_| Ok(Go::Reopen),
    },
    Row {
        button: "B91",
        action: "lane_wrap",
        check: CheckOf::None,
        check_fields: NONE,
        input: &["title"],
        bumps: true,
        only_if_can: false,
        shows: wrap_shows,
        judge: |_| Ok(Go::Wrap),
    },
    Row {
        button: "B103",
        action: "sub_set",
        check: CheckOf::None,
        check_fields: NONE,
        input: &["sub"],
        bumps: true,
        only_if_can: false,
        shows: |s| {
            !s.finished()
                && s.side.subs_here
                && (s.ok()).is_some_and(|r| r.table.as_ref().is_some_and(|t| !t.leads()))
        },
        judge: |_| Ok(Go::Sub),
    },
];

/// 畫面會畫、這一關還沒接上的按鈕：（編號, 哪種卡會畫）。整包照樣列、標 `not_wired`。
/// 現在都接上了，清單留著：下一批畫面先做好的按鈕要用。
type Shows = fn(&Seen) -> bool;

static NOT_WIRED: &[(&str, Shows)] = &[];

/// 這顆、這個動作是哪一列；沒有回 `None`。
pub fn find(button: &str, action: &str) -> Option<&'static Row> {
    ROWS.iter()
        .find(|r| r.button == button && r.action == action)
}

/// 這顆是不是畫面會畫、還沒接上的。
pub fn not_wired(button: &str) -> bool {
    NOT_WIRED.iter().any(|(b, _)| *b == button)
}

/// 整包裡這件的 `buttons`（不含〔看摘要〕B10）。同一顆有好幾列（B31）時，有一列能按就算能按。
pub fn buttons(s: &Seen) -> Value {
    let mut out = serde_json::Map::new();
    for row in ROWS {
        if !row.shows(s) {
            continue;
        }
        let one = match row.judge(s) {
            Ok(go) => {
                let mut one = json!({"can": true});
                if let Some(check) = row.check_now(s) {
                    one["check"] = check;
                }
                // 〔放棄〕旁邊寫剩事會去哪：跟按下去做的（`Go::Drop`）是同一次判斷。
                if let (Go::Drop { settle: true, .. }, "B23") = (go, row.button) {
                    one["settles"] = json!(true);
                }
                // 結論還沒收掉就放棄：它列的剩事同一筆記成不用做（`store/conclusion.rs` 的 `dropped_before`）。
                let written = s.side.shown.contains_key(HANDOFF);
                if row.button == "B23" && written && s.gate_ahead(CONCLUSION) {
                    one["drops_list"] = json!(true);
                }
                // 〔做到好〕的確認句寫後面還有哪幾關；〔停〕沒有這欄。
                if row.button == "B83" && s.through().is_none() {
                    let ahead = |r: &Readable| Some(gates_ahead(r.table.as_ref()?, &r.row.job));
                    one["ahead"] = json!(s.ok().and_then(ahead).unwrap_or_default());
                }
                one
            }
            Err(_) if row.only_if_can => continue,
            Err(why) => json!({"can": false, "why": why.code()}),
        };
        let can = |v: &Value| v["can"] == json!(true);
        match out.get(row.button) {
            Some(before) if can(before) || !can(&one) => {}
            _ => {
                out.insert(row.button.to_string(), one);
            }
        }
    }
    for (button, shows) in NOT_WIRED {
        if shows(s) {
            out.insert(
                button.to_string(),
                json!({"can": false, "why": Why::NotWired.code()}),
            );
        }
    }
    Value::Object(out)
}
