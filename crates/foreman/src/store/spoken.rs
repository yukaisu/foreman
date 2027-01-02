//! 使用者在編輯器裡親口說了，那段對話的 AI 能不能替他按：六件都成立才收（`check`），少一件就講是哪一件、什麼都不做。
//!
//! 刻意這樣，改之前先讀：
//! - 只看得出「這句是不是他打的、講哪一件、是不是現在這一版」，看不出意思。AI 會錯意、沒照實講，這裡都查不到。
//! - 先後一律比他送出的時間（`Scene::at`），不比紀錄裡第幾行。
//! - 核准要 AI 先講過現在這一版：給它看內容時印一張票（`ticket`），內容一變票就對不上。退回不用票，只要那句比這一版晚。
//! - 沒寫編號的「好」只在那一輪從頭到尾只談這件時才算。別件認得出編號才看得到；AI 只講別件的名稱時看不到。
//! - 問句、猶豫、附帶條件的字只列常見的，核准才查。寧可多問一次，不猜。退回不查：「先不要動首頁」就是退回的內容。
//! - 放棄跟核准一樣要票，另外要他說出「放棄」、不帶否定的字（`not_dropping`）：收不回來，拿不準就不收。
//! - 不收的那句話只講少了什麼，不教怎麼過：教了，AI 多半照著繞過去。
//!
//! 擋不到：他手打一段別人說的「可以」；AI 改掉自己這段對話的紀錄（`typed.rs` 檔頭）。

use super::apply::sha256;
use super::codes::{Code, parse};
use super::read::Reader;
use super::sorted::{START_VERBS, UNSURE, his};
use super::{JobId, Millis, Readable, StoreError};
use crate::cmd_board::read::still_open;
use crate::typed::{Message, Scene, What};
use foreman_core::decide::{Note, Status, Why};
use foreman_core::needs_you::{GateAsk, GateKind, ask_at, gate_ask};
use rusqlite::{Connection, OptionalExtension, Transaction, params};
use serde_json::Value;
use std::path::Path;

/// 能替他按的一顆：同一顆在別的關卡是另一個意思，所以連停在哪一關一起認。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Button {
    pub action: &'static str,
    pub at: At,
    pub kind: Kind,
}

/// 三種按法，核對的第三、四步照這個分。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    /// 核准那類：要票、查猶豫。
    Approve,
    /// 退回去改：不要票，只要比這一版晚、說了要改什麼。
    SendBack,
    /// 放棄：要票，整則要有「放棄」、不帶否定或要晚點的字（`not_dropping`）。
    Drop,
}

impl Kind {
    /// 要 AI 先看、帶票來的那兩種。
    pub fn needs_ticket(self) -> bool {
        matches!(self, Kind::Approve | Kind::Drop)
    }
}

/// 這件現在在哪，能按的照這個認（算法在 `inbox/spoken.rs` 的 `where_now`）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum At {
    /// 停在這一種關卡。
    Gate(GateKind),
    /// 停在合併那格、缺的只是他按〔合併〕：那時不是關卡（`Seen::needs_merge_press`）。
    MergeStop,
    /// 卡上畫著〔放棄〕（面板 B23 那列會出現）。
    Card,
}

const fn approve(action: &'static str, at: At) -> Button {
    Button {
        action,
        at,
        kind: Kind::Approve,
    }
}

const fn send_back(action: &'static str, at: At) -> Button {
    Button {
        action,
        at,
        kind: Kind::SendBack,
    }
}

const fn give_up(action: &'static str, at: At) -> Button {
    Button {
        action,
        at,
        kind: Kind::Drop,
    }
}

/// 不在這裡的一律不收。
/// `direction_ok` 停在 `ConfirmStart` 是小修的〔開始〕：按了就開始改程式，跟別的核准一樣要先看、講過這一版。
/// `direction_change` 在那一關是退回去重寫、不是取消。
/// 〔做到好〕這類按一次就一路放行的不在這裡。
pub const BUTTONS: &[Button] = &[
    approve("direction_ok", At::Gate(GateKind::ConfirmDirection)),
    approve("direction_ok", At::Gate(GateKind::ConfirmStart)),
    approve("mockup_accept", At::Gate(GateKind::Mockup)),
    approve("plan_approve", At::Gate(GateKind::ApprovePlan)),
    approve("pr_merge", At::Gate(GateKind::Merge)),
    approve("pr_merge", At::MergeStop),
    give_up("place_drop", At::Card),
    send_back("direction_change", At::Gate(GateKind::ConfirmDirection)),
    send_back("direction_change", At::Gate(GateKind::ConfirmStart)),
    send_back("mockup_comment", At::Gate(GateKind::Mockup)),
    send_back("plan_return", At::Gate(GateKind::ApprovePlan)),
    send_back("pr_return", At::Gate(GateKind::Merge)),
];

/// 名單外的按鈕、停在名單外的關卡不收時的原因。
pub const NOT_LISTED: &str = "這一關不能代按";

/// 停在 `at` 時，`action` 這顆能不能替他按。
pub fn button(action: &str, at: At) -> Option<&'static Button> {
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
    let told = if ask.button.kind.needs_ticket() {
        if ask.ticket != Some(ask.now) {
            return Err(No::Changed);
        }
        Some(told_at(scene, ask.now, at).ok_or(No::NotTold)?)
    } else if at <= ask.since {
        return Err(No::BeforeThis);
    } else {
        None
    };
    // 四、核准的不是問句、沒有猶豫；放棄的說了放棄、沒帶否定；退回的說了別的話。
    let no = match ask.button.kind {
        Kind::Approve => unsure(&text).then_some(No::Unsure),
        Kind::Drop => not_dropping(&text).then_some(No::Unsure),
        Kind::SendBack => nothing_said(&text, ask.job, ask.code).then_some(No::Nothing),
    };
    if let Some(no) = no {
        return Err(no);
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
    // 他點的（建議回覆、點選題）也算回過一次：AI 講完之後他點過、沒重講就再問，那時的「好」答的可能是別的。
    let typed = scene.talk.typed.iter().map(|m| scene.at(m));
    let before = typed.chain(scene.clicked.iter().copied());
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
    ask.button.kind.needs_ticket() || last_command_is_this(ask, at, &other)
}

/// 這張票跟現在的是同一件；要票的還要同一顆、同一份內容。
fn same_page(ticket: &str, ask: &Ask) -> bool {
    let name = |t: &str| t.split('-').next().map(str::to_string);
    let sha = |t: &str| t.rsplit('-').next().map(str::to_string);
    let needs = ask.button.kind.needs_ticket();
    name(ticket) == name(ask.now) && (!needs || sha(ticket) == sha(ask.now))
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

/// 放棄要說的字。
const DROP: &str = "放棄";
/// 「放棄」前面的這幾種講法是在說不要這件，不是不要放棄：拿掉再看剩下的。長的放前面，先拿掉。
const DROP_PHRASES: &[&str] = &["不要做了", "不要了", "不做了", "不用了", "不需要了"];
/// 拿掉上面那幾種之後，還有任一個就算帶否定。看單字不看詞：一個詞一個詞補，總有換個講法漏掉的
/// （「不要放棄」「不用放棄」「不放棄」「沒有要放棄」「無需放棄」「勿放棄」）。簡體的「没」也算。
/// 代價是「沒問題，放棄」「無所謂，放棄」這種也擋，他多說一次。
const DROP_NOT: &[char] = &[
    '不', '沒', '没', '別', '别', '免', '甭', '無', '无', '勿', '莫', '毋', '未', '休',
];
/// 英文的否定字（整個字、不分大小寫，全形先換成半形）。`can't`、`won't`、`don't` 先把 `n't` 換成 ` not` 再拆字，
/// 不單認 `t`：「T418 放棄」的 T 是編號。
const DROP_NOT_EN: &[&str] = &[
    "no", "not", "dont", "cannot", "never", "nope", "stop", "wait",
];
/// 要晚點或捨不得：「明天再放棄」「放棄之前先跟我講」「放棄太可惜了」「暫緩放棄」。
const DROP_LATER: &[&str] = &[
    "再", "留", "晚", "之前", "以前", "可惜", "太早", "暫緩", "稍後", "改天", "下週", "下周",
    "下次", "以後",
];
/// 附條件或在選：「如果 CI 一直紅就放棄」「放棄還是繼續」「放棄或繼續做」。
const DROP_IF: &[&str] = &["如果", "要是", "假如", "萬一", "的話", "還是", "或"];

/// 放棄時不算答應：沒說「放棄」；拿掉「放棄」前面的「不要了」這類之後，在問、猶豫，或帶否定、要晚點、附條件或在選的字。
/// 只擋得到字面上的，「明天處理掉」這種意思上的擋不到。
fn not_dropping(text: &str) -> bool {
    let Some(at) = text.find(DROP) else {
        return true;
    };
    let (head, tail) = text.split_at(at);
    let head = (DROP_PHRASES.iter()).fold(head.to_string(), |h, p| h.replace(p, ""));
    let rest = format!("{head}{tail}");
    let half: String = rest.chars().map(super::apply::chore_home::half).collect();
    let half = half
        .to_ascii_lowercase()
        .replace('’', "'")
        .replace("n't", " not");
    let mut english = half.split(|c: char| !c.is_ascii_alphabetic());
    let english_no = english.any(|w| DROP_NOT_EN.contains(&w));
    unsure(&rest)
        || rest.contains(DROP_NOT)
        || english_no
        || (DROP_LATER.iter().chain(DROP_IF)).any(|w| rest.contains(w))
}

/// 退回時他只叫了這件、沒說要改什麼：拿掉開場的「接手」這類字之後，剩下的只有編號
/// （「接手 C1038」「C1038」「接手 c1038」「Ｃ１０３８」）、這件的數字（編號去掉字母的「1038」、內部數字，前面補 0 也算），
/// 或開場後面緊接的數字（「接手 1038」）。其他字都算說了要改什麼：AI 問改第幾點時他回「3」、回「v2」都收；
/// 只有那個數字剛好是這件的（內部數字是 3 的工作，他回「3」）會被擋，他多講一個字就收。全形英數字先換成半形再認。
fn nothing_said(text: &str, job: JobId, code: Option<Code>) -> bool {
    let text: String = text
        .trim()
        .chars()
        .map(super::apply::chore_home::half)
        .collect();
    let (started, rest) = match START_VERBS.iter().find_map(|v| text.strip_prefix(v)) {
        Some(rest) => (true, rest),
        None => (false, text.as_str()),
    };
    let this = |n: i64| n == job || code.is_some_and(|(_, num)| num == n);
    let words = rest.split(|c: char| !c.is_alphanumeric());
    (words.filter(|w| !w.is_empty()).enumerate()).all(|(i, w)| {
        let digits = w.bytes().all(|b| b.is_ascii_digit());
        let number = digits.then(|| w.parse::<i64>().ok()).flatten();
        parse(w).is_some() || number.is_some_and(this) || (started && i == 0 && digits)
    })
}

/// 話裡的每個編號（`C1038`）；夾在別的英數字裡的不算。
fn codes(text: &str) -> impl Iterator<Item = Code> {
    let words = text.split(|c: char| !c.is_ascii_alphanumeric());
    words.filter_map(parse)
}

/// 一道指令裡提到的工作：編號整行都認；內部的數字只認緊接在 `foreman job <子指令>` 後面那個
/// （前面可以有引號，後面接空白、引號、分號、管線），不然 `2>&1`、`head -60` 會被當成別件。
/// 數字後面緊接 `>`、`<` 的不認：`39>檔` 在 shell 裡是把第 39 號輸出轉向，跟 `2>&1` 同一種寫法。
fn in_command(command: &str) -> impl Iterator<Item = Named> {
    let words: Vec<&str> = command.split_whitespace().collect();
    let ids: Vec<Named> = (words.windows(4))
        .filter(|w| w[0].ends_with("foreman") && w[1] == "job")
        .filter_map(|w| {
            let word = w[3].trim_start_matches(['"', '\'']);
            let digits = word.bytes().take_while(u8::is_ascii_digit).count();
            let (id, rest) = word.split_at(digits);
            let ends = rest.is_empty() || rest.starts_with([';', '|', '&', ')', '"', '\'']);
            ends.then(|| id.parse().ok().map(Named::Id)).flatten()
        })
        .collect();
    codes(command).map(Named::Code).chain(ids)
}

impl Reader {
    /// 有這件、而且還沒結束。資料檔有這件就看它；沒有的編號再查舊看板（`board`）。
    /// 不知道舊看板在哪（`None`）時，資料檔沒有的編號一律當成還沒結束的別件；查的時候出錯也是：多問使用者一次，不會按錯件。
    pub fn still_open(&self, named: Named, board: Option<&Path>) -> bool {
        match (open_here(self.conn(), named), named) {
            (Ok(Some(true)) | Err(_), _) => true,
            // 資料檔查得到、已經結束的就照資料檔，不再問舊看板（兩邊都有時舊看板可能沒更新）。
            (Ok(Some(false)), _) | (Ok(None), Named::Id(_)) => false,
            (Ok(None), Named::Code((letter, num))) => match board {
                Some(b) => still_open(b, &format!("{letter}{num}")),
                None => true,
            },
        }
    }
}

/// 資料檔有沒有這件、還沒結束沒有：沒有是 `None`。狀態讀不出來的當成還沒結束。
fn open_here(conn: &Connection, named: Named) -> rusqlite::Result<Option<bool>> {
    let open = "coalesce(status, '') NOT IN ('done', 'cancelled') AND place <> 'dropped'";
    let found = match named {
        Named::Id(id) => {
            let sql = format!("SELECT {open} FROM jobs WHERE id = ?1");
            conn.query_row(&sql, [id], |r| r.get(0))
        }
        Named::Code((letter, num)) => {
            let sql = format!(
                "SELECT {open} FROM job_codes c JOIN jobs ON jobs.id = c.job_id \
                 WHERE c.letter = ?1 AND c.num = ?2"
            );
            conn.query_row(&sql, (letter.to_string(), num), |r| r.get(0))
        }
    };
    found.optional()
}

/// 停在哪一種關卡；沒停在關卡、讀不出步驟表、沒標種類是 `None`。名單（`button`）的 `At::Gate` 照這個認。
pub fn gate_of(r: &Readable) -> Option<GateKind> {
    let Status::WaitingYou {
        step,
        why: Why::Gate,
        ..
    } = r.row.job.status
    else {
        return None;
    };
    match gate_ask(ask_at(r.table.as_ref()?, step)) {
        GateAsk::Kind(kind) => Some(kind),
        _ => None,
    }
}

/// 他那則要存進歷史的字：拿掉編輯器塞的標記、整則。
pub fn quoted(m: &Message) -> String {
    his(&m.text)
}

/// 核對過的那一下要在多久之內按下去：核對與按下去是同一個要求裡接著做的，久了就是別的路拿舊的一列來用。
/// 為什麼是 60 秒：正常隔幾毫秒，寫入那支排隊時最多慢到幾秒；一分鐘夠寬、又不讓舊的一列留著能用。
/// 什麼時候放開：核對與寫入拆成兩個要求（例如中間要等使用者再確認一次）時。
pub const FRESH_MS: Millis = 60_000;

/// 核對過的那一下（`Handle::spoken`）：按哪件的哪一顆、他的哪一則。
#[derive(Debug, Clone)]
pub struct SpokenWrite {
    pub job: JobId,
    pub action: String,
    /// 那則在對話紀錄裡的編號（`Message::id`）。
    pub said_id: String,
    /// 他打的整則，拿掉編輯器塞的標記（`his`）。
    pub said: String,
    /// 他按下送出的時間（`Scene::at`）。
    pub said_at: Millis,
}

pub(super) fn write_spoken(
    conn: &Connection,
    now: Millis,
    w: &SpokenWrite,
) -> Result<i64, StoreError> {
    conn.execute(
        "INSERT INTO spoken (job_id, action, said_id, said, said_at, at) VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
        params![w.job, w.action, w.said_id, w.said, w.said_at, now],
    )?;
    Ok(conn.last_insert_rowid())
}

/// 寫入那一筆替他按時叫（`apply.rs` 的 `write`）：那一列要在、沒用過、是這件、`FRESH_MS` 內記的。
/// 過了就同一筆記成用掉，回要排在歷史最前面的那筆；不過回 `SpokenRefused`，整筆不寫。
pub(super) fn take(tx: &Transaction, now: Millis, job: JobId, id: i64) -> Result<Note, StoreError> {
    let sql = "SELECT job_id, said, said_at, at, used_at FROM spoken WHERE id = ?1";
    type Row = (JobId, String, Millis, Millis, Option<Millis>);
    let row: Option<Row> = tx.query_row(sql, [id], |r| Row::try_from(r)).optional()?;
    let no = |why: &str| StoreError::SpokenRefused {
        job,
        why: why.to_string(),
    };
    let (of, said, said_at, at, used) = row.ok_or_else(|| no("沒有核對過使用者那句話"))?;
    if of != job {
        return Err(no("核對過的那句話是別件的"));
    }
    if used.is_some() {
        return Err(no(No::Used.why()));
    }
    if now - at > FRESH_MS {
        return Err(no("核對完太久了，重送一次"));
    }
    tx.execute(
        "UPDATE spoken SET used_at = ?2 WHERE id = ?1",
        params![id, now],
    )?;
    Ok(Note::PressedForYou { said, said_at })
}

impl Reader {
    /// 用掉過的：（他的哪一則, 用在哪件）。記了沒按成的不算。
    pub fn spoken_used(&self) -> Result<Vec<(String, JobId)>, StoreError> {
        let sql = "SELECT said_id, job_id FROM spoken WHERE used_at IS NOT NULL";
        let mut stmt = self.conn().prepare(sql)?;
        let rows = stmt.query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?;
        Ok(rows.collect::<Result<_, _>>()?)
    }
}
