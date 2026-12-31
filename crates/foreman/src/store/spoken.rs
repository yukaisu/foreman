//! 使用者在編輯器裡親口說了，那段對話的 AI 能不能替他按：六件都成立才收（`check`），少一件就講是哪一件、什麼都不做。
//!
//! 刻意這樣，改之前先讀：
//! - 只看得出「這句是不是他打的、講哪一件、是不是現在這一版」，看不出意思。AI 會錯意、沒照實講，這裡都查不到。
//! - 先後一律比他送出的時間（`Scene::at`），不比紀錄裡第幾行。
//! - 核准要 AI 先講過現在這一版：給它看內容時印一張票（`ticket`），內容一變票就對不上。退回不用票，只要那句比這一版晚。
//! - 沒寫編號的「好」只在那一輪從頭到尾只談這件時才算。別件認得出編號才看得到；AI 只講別件的名稱時看不到。
//! - 問句、猶豫、附帶條件的字只列常見的，核准才查。寧可多問一次，不猜。退回不查：「先不要動首頁」就是退回的內容。
//! - 不收的那句話只講少了什麼，不教怎麼過：教了，AI 多半照著繞過去。
//!
//! 擋不到：他手打一段別人說的「可以」；AI 改掉自己這段對話的紀錄（`typed.rs` 檔頭）。

use super::apply::sha256;
use super::codes::{Code, parse};
use super::read::Reader;
use super::sorted::{UNSURE, after_start, his};
use super::{JobId, Millis};
use crate::cmd_board::read::still_open;
use crate::typed::{Message, Scene, What};
use foreman_core::needs_you::GateKind;
use rusqlite::Connection;
use serde_json::Value;
use std::path::Path;

/// 能替他按的一顆：同一顆在別的關卡是另一個意思，所以連停在哪一關一起認。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Button {
    pub action: &'static str,
    pub at: GateKind,
    /// 核准那類；不是的是退回去改。
    pub approves: bool,
}

const fn approve(action: &'static str, at: GateKind) -> Button {
    Button {
        action,
        at,
        approves: true,
    }
}

const fn send_back(action: &'static str, at: GateKind) -> Button {
    Button {
        action,
        at,
        approves: false,
    }
}

/// 不在這裡的一律不收。
/// `direction_ok` 停在 `ConfirmStart` 是小修的〔開始〕：按了就開始改程式，不在這裡。`direction_change` 在那一關
/// 是退回去重寫、不是取消，所以收。
pub const BUTTONS: &[Button] = &[
    approve("direction_ok", GateKind::ConfirmDirection),
    approve("mockup_accept", GateKind::Mockup),
    approve("plan_approve", GateKind::ApprovePlan),
    send_back("direction_change", GateKind::ConfirmDirection),
    send_back("direction_change", GateKind::ConfirmStart),
    send_back("mockup_comment", GateKind::Mockup),
    send_back("plan_return", GateKind::ApprovePlan),
    send_back("pr_return", GateKind::Merge),
];

/// 停在 `at` 這一關時，`action` 這顆能不能替他按。
pub fn button(action: &str, at: GateKind) -> Option<&'static Button> {
    BUTTONS.iter().find(|b| b.action == action && b.at == at)
}

/// 現在這一版的票：`<編號>-<版本號>-<8 碼>`。8 碼照按鈕與它的比對值算，內容或按鈕不同就不同。
pub fn ticket(name: &str, version: i64, action: &str, check: &Value) -> String {
    let sha = sha256(&format!("{action}\n{check}"));
    let short: String = sha.chars().take(8).collect();
    format!("{name}-{version}-{short}")
}

/// 一則訊息或一道指令裡提到的一件工作。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Named {
    Code(Code),
    /// 內部的數字編號，只從指令裡認。
    Id(JobId),
}

/// 要替他按的這一下。
pub struct Ask<'a> {
    pub scene: &'a Scene,
    /// 是他開著的編輯器分頁（`Scene::front`）。
    pub front: bool,
    /// AI 帶來的他那則話。
    pub said: &'a str,
    pub button: &'a Button,
    pub job: JobId,
    /// 還沒編到號的是 `None`：他沒辦法在話裡指名，只能靠「那一輪只談這件」。
    pub code: Option<Code>,
    /// AI 帶來的票。
    pub ticket: Option<&'a str>,
    /// 照現在的狀態重算的票。
    pub now: &'a str,
    /// 這件從什麼時候停在這一關等他。
    pub since: Millis,
    /// 提到的這件真的有、而且還沒結束。
    pub open: &'a dyn Fn(Named) -> bool,
    /// 用掉過的：（哪一則, 用在哪件）。
    pub used: &'a [(String, JobId)],
}

/// 為什麼不收。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum No {
    NotFront,
    NotHis,
    Changed,
    NotTold,
    BeforeThis,
    Unsure,
    Nothing,
    WhichOne,
    Used,
}

impl No {
    /// 給 AI 看的一句：少了什麼。
    pub fn why(self) -> &'static str {
        match self {
            No::NotFront => "這段對話不是使用者開著的編輯器分頁",
            No::NotHis => "這段對話裡，使用者沒有打過一字不差的這一整則",
            No::Changed => "內容變了，跟你講給使用者聽的不是同一版，重講一次",
            No::NotTold => "使用者說這句之前，你還沒有把現在這一版講給他聽",
            No::BeforeThis => "使用者這句是在現在這一版出來之前說的",
            No::Unsure => "使用者這句是在問、還在猶豫，或附帶了條件，不算答應",
            No::Nothing => "使用者這句只是要你接手，沒有說要改什麼",
            No::WhichOne => "看不出使用者這句講的是哪一件，問他是哪一件",
            No::Used => "使用者這句已經用過一次了",
        }
    }
}

/// 核准時不算答應的字，另加 `UNSURE`。不列「沒有」：「可以，沒有腳本也能開」是答應。
const NOT_YES: &[&str] = &[
    "不要",
    "先別",
    "不行",
    "不可以",
    "不能",
    "不對",
    "但",
    "等一下",
    "先停",
];
/// 沒打問號的問法。
const ASKING: &[&str] = &[
    "嗎",
    "可不可以",
    "能不能",
    "要不要",
    "是不是",
    "了沒",
    "會怎樣",
    "為什麼",
    "怎麼",
    "什麼",
];

/// 六件都成立就回是他的哪一則。名單（`button`）在這之前就查過。
pub fn check<'a>(ask: &Ask<'a>) -> Result<&'a Message, No> {
    // 一、他開著的編輯器分頁。
    if !ask.front {
        return Err(No::NotFront);
    }
    // 二、他打的整則。一樣的字說過好幾次，算最晚那次。
    let scene = ask.scene;
    let quote = one_line(&his(ask.said));
    let same = |m: &&Message| !quote.is_empty() && one_line(&his(&m.text)) == quote;
    let said = scene.talk.typed.iter().filter(same);
    let said = said.max_by_key(|m| scene.at(m)).ok_or(No::NotHis)?;
    let (at, text) = (scene.at(said), his(&said.text));
    // 三、講的是現在這一版。
    let told = if ask.button.approves {
        if ask.ticket != Some(ask.now) {
            return Err(No::Changed);
        }
        Some(told_at(scene, ask.now, at).ok_or(No::NotTold)?)
    } else if at <= ask.since {
        return Err(No::BeforeThis);
    } else {
        None
    };
    // 四、核准的不是問句、沒有猶豫；退回的說了別的話。
    if ask.button.approves {
        if unsure(&text) {
            return Err(No::Unsure);
        }
    } else if !after_start(text.trim()).contains(char::is_alphanumeric) {
        return Err(No::Nothing);
    }
    // 五、說得出是哪一件。
    let named = ask.code.is_some_and(|c| codes(&text).any(|n| n == c));
    if !named && !only_this(ask, said, at, &text, told) {
        return Err(No::WhichOne);
    }
    // 六、沒用過。一則寫了好幾件的編號，每件各能用一次。
    let mut used = ask.used.iter().filter(|(id, _)| *id == said.id).peekable();
    if used.peek().is_some() && !(named && used.all(|(_, job)| *job != ask.job)) {
        return Err(No::Used);
    }
    Ok(said)
}

/// `before` 之前，最近一次印這張票、印完 AI 也對他開過口的時間。
fn told_at(scene: &Scene, ticket: &str, before: Millis) -> Option<Millis> {
    let spoke = |after: Millis| {
        let said = |w: &What| matches!(w, What::Said(_));
        (scene.did.iter()).any(|d| said(&d.what) && after < d.at && d.at < before)
    };
    let printed = scene.did.iter().filter(|d| match &d.what {
        What::Printed(t) => t == ticket && spoke(d.at),
        _ => false,
    });
    printed.map(|d| d.at).max()
}

/// 他那則沒寫這件的編號時，從他上一則到這一則之間是不是只談這件。
fn only_this(ask: &Ask, said: &Message, at: Millis, text: &str, told: Option<Millis>) -> bool {
    let scene = ask.scene;
    let other = |n: Named| {
        let own = match n {
            Named::Code(c) => Some(c) == ask.code,
            Named::Id(id) => id == ask.job,
        };
        !own && (ask.open)(n)
    };
    let others = |text: &str| codes(text).any(|c| other(Named::Code(c)));
    if scene.queued.contains(&said.id) || others(text) {
        return false;
    }
    let before = scene.talk.typed.iter().map(|m| scene.at(m));
    let last = before.filter(|t| *t < at).max().unwrap_or(Millis::MIN);
    // 他回的要是講完之後的第一則。
    if told.is_some_and(|t| t <= last) {
        return false;
    }
    let mut round = scene.did.iter().filter(|d| last < d.at && d.at < at);
    let strays = round.any(|d| match &d.what {
        What::Said(t) | What::Asked(t) => others(t),
        What::Ran(c) => in_command(c).any(other),
        What::Printed(t) => !same_page(t, ask),
    });
    if strays {
        return false;
    }
    // 退回沒有票：最近談的那件要是這件。
    ask.button.approves || last_command_is_this(ask, at, &other)
}

/// 這張票跟現在的是同一件；核准還要同一顆、同一份內容。
fn same_page(ticket: &str, ask: &Ask) -> bool {
    let name = |t: &str| t.split('-').next().map(str::to_string);
    let sha = |t: &str| t.rsplit('-').next().map(str::to_string);
    name(ticket) == name(ask.now) && (!ask.button.approves || sha(ticket) == sha(ask.now))
}

/// `before` 之前最近一道提到工作的 `foreman job` 指令，提到的是這件、沒有別件。
fn last_command_is_this(ask: &Ask, before: Millis, other: &dyn Fn(Named) -> bool) -> bool {
    let own = |n: &Named| match *n {
        Named::Code(c) => Some(c) == ask.code,
        Named::Id(id) => id == ask.job,
    };
    let ran = ask.scene.did.iter().filter_map(|d| match &d.what {
        What::Ran(c) if d.at < before => {
            let mine = in_command(c).any(|n| own(&n));
            let theirs = in_command(c).any(other);
            (mine || theirs).then_some((d.at, mine && !theirs))
        }
        _ => None,
    });
    ran.max_by_key(|(at, _)| *at).is_some_and(|(_, this)| this)
}

/// 空白與換行收成一格：從指令帶進來時常常不一樣。
fn one_line(text: &str) -> String {
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// 在問、還在猶豫，或附帶了條件。
fn unsure(text: &str) -> bool {
    let mut chars = text.chars().peekable();
    while let Some(c) = chars.next() {
        // 網址裡的 `?` 後面緊接著字母，不是問句。
        let ends = |next: Option<&char>| next.is_none_or(|n| !n.is_ascii_alphanumeric());
        if c == '？' || (c == '?' && ends(chars.peek())) {
            return true;
        }
    }
    // 「沒什麼問題」不是在問。
    let asked = text.replace("沒什麼", "");
    ASKING.iter().any(|w| asked.contains(w))
        || (UNSURE.iter().chain(NOT_YES)).any(|w| text.contains(w))
}

/// 話裡的每個編號（`C1038`）；夾在別的英數字裡的不算。
fn codes(text: &str) -> impl Iterator<Item = Code> {
    let words = text.split(|c: char| !c.is_ascii_alphanumeric());
    words.filter_map(parse)
}

/// 一道指令裡提到的工作：編號整行都認；內部的數字只認緊接在 `foreman job <子指令>` 後面那個，
/// 不然 `2>&1`、`head -60` 會被當成別件。
fn in_command(command: &str) -> impl Iterator<Item = Named> {
    let words: Vec<&str> = command.split_whitespace().collect();
    let ids: Vec<Named> = (words.windows(4))
        .filter(|w| w[0].ends_with("foreman") && w[1] == "job")
        .filter_map(|w| {
            let digits = w[3].bytes().take_while(u8::is_ascii_digit).count();
            let (id, rest) = w[3].split_at(digits);
            let ends = rest.is_empty() || rest.starts_with([';', '|', '&', ')', '"', '\'']);
            ends.then(|| id.parse().ok().map(Named::Id)).flatten()
        })
        .collect();
    codes(command).map(Named::Code).chain(ids)
}

impl Reader {
    /// 有這件、而且還沒結束：資料檔與舊看板（`board`，沒給就不查）有一邊是就算。
    /// 查的時候出錯當成還沒結束：多問使用者一次，不會按錯件。
    pub fn still_open(&self, named: Named, board: Option<&Path>) -> bool {
        let here = open_here(self.conn(), named).unwrap_or(true);
        let there =
            |(letter, num): Code| board.is_some_and(|b| still_open(b, &format!("{letter}{num}")));
        here || matches!(named, Named::Code(c) if there(c))
    }
}

fn open_here(conn: &Connection, named: Named) -> rusqlite::Result<bool> {
    // 狀態讀不出來的當成還沒結束。
    let open = "coalesce(status, '') NOT IN ('done', 'cancelled') AND place <> 'dropped'";
    match named {
        Named::Id(id) => {
            let sql = format!("SELECT EXISTS (SELECT 1 FROM jobs WHERE id = ?1 AND {open})");
            conn.query_row(&sql, [id], |r| r.get(0))
        }
        Named::Code((letter, num)) => {
            let sql = format!(
                "SELECT EXISTS (SELECT 1 FROM job_codes c JOIN jobs ON jobs.id = c.job_id \
                 WHERE c.letter = ?1 AND c.num = ?2 AND {open})"
            );
            conn.query_row(&sql, (letter.to_string(), num), |r| r.get(0))
        }
    }
}
