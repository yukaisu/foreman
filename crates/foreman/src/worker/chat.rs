//! 工人那一側的「你說的話」：把控制程式寫的插話（`say/<編號>.json`）送進 AI 的輸入、認 AI 回報讀到了哪幾句（`heard.json`）、
//! 把 AI 說的話接進 `ai-said.jsonl` 並算「在做什麼」。工人本體（`run.rs`）在三處呼叫這裡：起 AI 時（`Chat::new`、`Talker`）、
//! 讀輸出時（`note_heard`、`note_said`、`counts`）、補正那一輪換輸入時（`Chat::next_round`）。
//!
//! 規則：
//! 1. 一句只送一次：送過的編號記在記憶體（`Chat::sent`）。起來時先放進派工單帶過的（題目裡已經有）與 `heard.json` 記過讀到的
//!    （同一次執行的工人被重起時，AI 接回的那段對話裡已經有）；`say/` 的檔名就是編號，控制程式重開只會把同名檔再寫一次。
//! 2. 讀到才算：只有 AI 回報同一個 uuid 才記進 `heard.json`；寫進輸入不算。派工單帶的那幾句，題目那行被回報讀到才算。
//! 3. 送了還沒讀到的話會讓交的結果不算（`counts`）：AI 讀到那句會再做一輪、再交一次，那一次才算。
//! 4. 輸入關了之後到的話不送，留著；這次執行結束後那句還是沒送到，控制程式下一次叫 AI 時寫進題目。
//! 5. 補正那一輪：送過而且讀到的不再送；第一輪送了沒讀到的（第一支 AI 已經結束）當成沒送過，在補正那一輪重送。
//!
//! 刻意不做的：`heard.json` 寫不進去時只印一行、照樣做完（控制程式下一次叫 AI 會把那句再帶一次，可能重複一句；
//! 題目那段寫了「可能已經讀過」）。讀到回報一直不來（只會在 Claude Code 改版後發生）不另外處理，靠那一格的時限收掉，
//! 升版檢查第 13 項先抓得到。

use super::launch::Launcher;
use super::message::{
    AiSaid, ChatLine, HeardFile, HeardId, Outcome, chat_uuid, parse_heard_id, read_ai_said,
    read_heard, read_says, write_heard,
};
use super::run::{Seen, StdinSlot, lock, now_ms, step};
use std::collections::BTreeSet;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{self, RecvTimeoutError, Sender};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::Duration;

/// 送話執行緒多久看一次 `say/`。巡查每秒寫一輪，半秒看一次就不會多等一輪。巡查一輪的間隔改了要跟著改（維持一半以下）；
/// 再短只是多讀幾次資料夾，AI 也是做完手上那步才讀，不會更快。
const SAY_EVERY: Duration = Duration::from_millis(500);

/// 「在做什麼」最多幾個字（超過截斷、加「…」）。新首頁總表每件只有一行，AI 一段話的開頭就夠看出在做什麼；
/// 這個數只管存進資料檔多長，畫面放不下由網頁自己截。
pub const DOING_CHARS: usize = 80;

/// AI 說的一段最多幾個字（超過截掉、加「…」）。對話分頁每段都放，AI 偶爾一次貼整份檔或長輸出，不截會把資料檔與
/// 分頁撐大；1,000 字是規劃時的預設（看得懂它在說什麼），收到「截掉看不懂」的回報再調大。
pub const SAID_CHARS: usize = 1000;

/// 交了結果、那時還有送了沒讀到的話、之後沒再交就結束：摘要與原因多這一句。
pub const UNHEARD: &str = "交結果時還有你說的話沒讀到";

/// 送話執行緒、讀輸出、主執行緒共用的。
pub struct Chat {
    dir: PathBuf,
    /// 送過的編號（含派工單帶的、`heard.json` 記過讀到的）。
    sent: BTreeSet<i64>,
    /// 派工單帶的那幾句：題目那行被回報讀到時一起算讀到。
    carried: Vec<i64>,
    heard: HeardFile,
    /// 現在這一輪的輸入；補正那一輪換新的。
    slot: Arc<Mutex<StdinSlot>>,
    /// 讀不懂、已經印過一次的 `say/` 檔：不每半秒印一次。
    bad_told: BTreeSet<String>,
}

impl Chat {
    pub fn new(dir: &Path, order: &super::message::Order) -> Chat {
        // 同一次執行的工人被重起：接著舊的寫，不蓋掉前一個工人記的讀到。讀不懂就從空的重記（印一行）。
        let heard = match read_heard(dir) {
            Ok(h) => h.unwrap_or_default(),
            Err(e) => {
                let _ = writeln!(std::io::stderr(), "工人：舊的 heard.json 讀不懂，重記：{e}");
                HeardFile::default()
            }
        };
        let carried: Vec<i64> = order.chat.iter().map(|c| c.id).collect();
        let sent = (carried.iter().copied())
            .chain(heard.heard.iter().map(|h| h.id))
            .collect();
        Chat {
            dir: dir.to_path_buf(),
            sent,
            carried,
            heard,
            slot: Arc::new(Mutex::new(StdinSlot::default())),
            bad_told: BTreeSet::new(),
        }
    }

    /// 起好一輪 AI 之後換成那一輪的輸入。換的時候上一輪送了沒讀到的當成沒送過（規則 5）。
    pub(super) fn next_round(&mut self, slot: &Arc<Mutex<StdinSlot>>) {
        let lost: Vec<i64> = lock(&self.slot).pending.iter().copied().collect();
        for id in lost {
            self.sent.remove(&id);
        }
        self.slot = Arc::clone(slot);
    }

    /// 第一輪的輸入（`start_ai` 起好之後）。
    pub(super) fn first_round(&mut self, slot: &Arc<Mutex<StdinSlot>>) {
        self.slot = Arc::clone(slot);
    }

    /// 到現在讀到幾句。
    pub(super) fn heard_count(&self) -> usize {
        self.heard.heard.len()
    }

    fn mark(&mut self, id: i64, at: crate::store::Millis) -> bool {
        if self.heard.heard.iter().any(|h| h.id == id) {
            return false;
        }
        self.heard.heard.push(super::message::Heard { id, at });
        true
    }

    fn save(&mut self) {
        self.heard.format = super::message::FORMAT;
        if let Err(e) = write_heard(&self.dir, &self.heard) {
            let _ = writeln!(std::io::stderr(), "工人：heard.json 寫不進去：{e}");
        }
    }
}

/// `ai-said.jsonl` 已經寫到第幾段（工人重起時接著數）；讀不懂當 0（印一行）。
pub fn said_so_far(dir: &Path) -> u64 {
    match read_ai_said(dir) {
        Ok(list) => list.iter().map(|s| s.n).max().unwrap_or(0),
        Err(e) => {
            let _ = writeln!(std::io::stderr(), "工人：{e}，AI 說的話從第 1 段重數");
            0
        }
    }
}

/// 送話執行緒。丟掉時叫它停（不等它：它最多半秒後自己看到）。
pub struct Talker {
    _stop: Sender<()>,
}

impl Talker {
    pub fn start(dir: &Path, launcher: &Arc<dyn Launcher>, chat: &Arc<Mutex<Chat>>) -> Talker {
        let (tx, rx) = mpsc::channel::<()>();
        let (dir, launcher, chat) = (dir.to_path_buf(), Arc::clone(launcher), Arc::clone(chat));
        thread::spawn(move || {
            loop {
                send_says(&dir, launcher.as_ref(), &chat);
                match rx.recv_timeout(SAY_EVERY) {
                    Err(RecvTimeoutError::Timeout) => {}
                    Ok(()) | Err(RecvTimeoutError::Disconnected) => return,
                }
            }
        });
        Talker { _stop: tx }
    }
}

/// 看一次 `say/`：照編號順序，沒送過的寫進這一輪的 AI 輸入。
/// 輸入關了就停（留著，規則 4）；題目還在寫（輸入不在、也還沒關）就等下一次。
/// 拿輸入、記名單在 `slot` 的鎖裡；寫在鎖外（照 `send_prompt` 的做法，不然「讀輸出」拿同一把鎖會被擋住），寫完拿鎖放回，
/// 那時看到要關（`close_requested`、`closed`）就丟掉。
fn send_says(dir: &Path, launcher: &dyn Launcher, chat: &Mutex<Chat>) {
    let (lines, bad) = read_says(dir);
    let (slot, todo) = {
        let mut c = lock(chat);
        for why in bad {
            if c.bad_told.insert(why.clone()) {
                let _ = writeln!(std::io::stderr(), "工人：插話檔讀不懂：{why}");
            }
        }
        let todo: Vec<ChatLine> = lines
            .into_iter()
            .filter(|l| !c.sent.contains(&l.id))
            .collect();
        (Arc::clone(&c.slot), todo)
    };
    for line in todo {
        let stdin = {
            let mut s = lock(&slot);
            if s.closed || s.close_requested {
                return;
            }
            let Some(stdin) = s.stdin.take() else {
                return;
            };
            s.pending.insert(line.id);
            stdin
        };
        let mut stdin = stdin;
        let text = launcher.prompt_line(&line.text, &chat_uuid(line.id));
        let wrote = stdin
            .write_all(format!("{text}\n").as_bytes())
            .and_then(|()| stdin.flush());
        {
            let mut s = lock(&slot);
            if s.close_requested || s.closed {
                drop(stdin);
            } else {
                s.stdin = Some(stdin);
            }
        }
        lock(chat).sent.insert(line.id);
        match wrote {
            Ok(()) => step(dir, &format!("送一句插話（編號 {}）", line.id)),
            // AI 已經結束：那句沒人讀，留在名單裡、`delivered_at` 還是空的，下一次叫 AI 帶走。
            Err(e) => step(dir, &format!("插話（編號 {}）寫不進 AI：{e}", line.id)),
        }
    }
}

/// 交的結果算不算：送了的話都讀到了才算，算的話當場關輸入（同一次拿鎖）。不算的話輸入不關，等 AI 讀到、再交一次。
/// 拿掉名單條件 tests/worker_run.rs「插話沒讀到就交的不算」那列會紅。
pub(super) fn counts(slot: &Mutex<StdinSlot>) -> bool {
    let mut slot = lock(slot);
    if !slot.pending.is_empty() {
        return false;
    }
    slot.closed = true;
    match slot.stdin.take() {
        Some(stdin) => drop(stdin),
        // 寫題目或插話的那一方還握著：請它寫完就關。不設的話 tests/worker_run.rs 第 18 列逾時。
        None => slot.close_requested = true,
    }
    true
}

/// AI 回報讀到一句：從名單拿掉（`slot` 的鎖裡），記進 `heard.json`。題目那行（第一輪）讀到時，派工單帶的那幾句一起算讀到。
/// 不認得的 uuid（Claude Code 自己的訊息）不管。
pub(super) fn note_heard(chat: &Mutex<Chat>, slot: &Mutex<StdinSlot>, uuid: &str) {
    let now = now_ms();
    match parse_heard_id(uuid) {
        Some(HeardId::Chat(id)) => {
            lock(slot).pending.remove(&id);
            let mut c = lock(chat);
            if c.mark(id, now) {
                c.save();
            }
        }
        Some(HeardId::Prompt(round)) => {
            let mut c = lock(chat);
            let mut changed = false;
            if round == 0 && c.heard.prompt_at.is_none() {
                c.heard.prompt_at = Some(now);
                changed = true;
            }
            for id in c.carried.clone() {
                changed |= c.mark(id, now);
            }
            if changed {
                c.save();
            }
        }
        None => {}
    }
}

/// AI 說了一段：有字就接進 `ai-said.jsonl`、第一行當「在做什麼」；只有工具呼叫的說明時，AI 還沒說過話才拿它當「在做什麼」。
pub(super) fn note_said(dir: &Path, seen: &Mutex<Seen>, text: &str, doing: Option<&str>) {
    let text = text.trim();
    let n = {
        let mut seen = lock(seen);
        if text.is_empty() {
            if !seen.doing.spoke
                && let Some(d) = doing
            {
                seen.doing.now = Some(cut(first_line(d), DOING_CHARS));
            }
            return;
        }
        seen.doing.spoke = true;
        seen.doing.now = Some(cut(first_line(text), DOING_CHARS));
        seen.doing.n += 1;
        seen.doing.n
    };
    let said = AiSaid {
        n,
        at: now_ms(),
        text: cut(text, SAID_CHARS),
    };
    if let Err(e) = super::message::append_ai_said(dir, &said) {
        let _ = writeln!(std::io::stderr(), "工人：AI 說的話寫不進去：{e}");
    }
}

pub(super) fn first_line(text: &str) -> &str {
    text.trim().lines().next().unwrap_or("").trim()
}

/// 超過 `max` 個字截掉、加「…」（照字數，中文不會被切半）。
pub fn cut(text: &str, max: usize) -> String {
    if text.chars().count() <= max {
        return text.to_string();
    }
    let mut out: String = text.chars().take(max).collect();
    out.push('…');
    out
}

/// 照不算數的那一筆判時，原因多一句。過的沒有原因，只在摘要裡註明。
pub fn note_unheard(outcome: Outcome) -> Outcome {
    match outcome {
        Outcome::Failed { reason } => Outcome::Failed {
            reason: format!("{reason}（{UNHEARD}）"),
        },
        Outcome::Broken { reason } => Outcome::Broken {
            reason: format!("{reason}（{UNHEARD}）"),
        },
        other => other,
    }
}
