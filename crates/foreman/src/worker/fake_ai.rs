//! 測試用的假 AI（`foreman fake-ai`）：代替真的 Claude Code，照題目裡 `fake:` 開頭的行演。
//! 是正式程式的一部分（之後的總驗收也用它），算進控制程式行數。
//!
//! 讀輸入的第一行（工人送的題目那一行，見 `line::prompt_line`），從題目挑出 `fake:` 開頭的行。
//! 照指令做完、印結果行之後，學 Claude Code 等輸入被關才往下（`linger` 從這裡開始算），再照 `exit` 結束；
//! `result none` 不印結果行，做完直接結束。
//!
//! | 指令 | 意思 | 沒寫時 |
//! |---|---|---|
//! | `fake: work <毫秒>` | 做多久 | 0 |
//! | `fake: output-every <毫秒>` | 做的期間多久印一行一般輸出 | 不印 |
//! | `fake: keep-alive-every <毫秒>` | 做的期間多久印一行維持連線 | 不印 |
//! | `fake: result passed` ／ `failed <原因>` ／ `broken <原因>` ／ `asking` ／ `none` | 最後交什麼；`none` 是不交；`asking` 是停下來問你（題目寫在 `fake: form` 的 `questions`），題目裡已經有「你問過的題，使用者的答案」那段時改交 `passed`（不然答完又問、問不完） | `passed` |
//! | `fake: children <JSON>` | 交「過」時一起交的子工作清單（`ChildSpec` 的陣列） | 不交 |
//! | `fake: files <JSON>` | 結果行一起交的「做了什麼、改了哪些檔」（`FilesSaid` 的長相，例 `{"did":"…","files":[{"path":"a.txt","change":"added"}]}`） | 不交 |
//! | `fake: criteria <JSON>` | 結果行一起交的完成條件（字串陣列） | 不交 |
//! | `fake: check <JSON>` | 結果行一起交的逐條結果（`SaidCheck` 的陣列，例 `[{"quote":"…","verdict":"met","evidence":"…"}]`） | 不交 |
//! | `fake: form <JSON>` | 結果行一起交的文字、短句、示意圖、刪掉的測試、題目（`FormSaid` 的長相，例 `{"texts":[{"kind":"plan","body":"…"}]}`）；內容不合格照樣印，學 AI 交錯。題目要說明卡、這裡沒寫 `summary.card` 時自己補一張合格的，不然每一格都會被請回來改；要演沒交就寫 `"card":{}`。題目有要分類的話、這裡沒寫 `said_sorted` 時，要分的全部填隨口；要演沒交就寫 `"said_sorted":null`。題目有要交代談定的事、這裡沒寫 `settled` 時，要交代的全部寫成一行只管這件「假 AI 代填」；要演沒交就寫 `"settled":null` | 不交 |
//! | `fake: exit <結束碼>` | 最後的結束碼 | 0 |
//! | `fake: linger <毫秒>` | 輸入被關之後再留多久才結束 | 0 |
//! | `fake: background <毫秒>` | 開始做事時另開一個活這麼久的背景程式（學 AI 自己開的背景工作），不等它、不收它 | 不開 |
//! | `fake: ignore-term` | 客氣的結束要求（SIGTERM）不理，只有強制砍才死 | 會死 |
//! | `fake: record <檔>` | 起落紀錄寫進這個檔（絕對路徑），跟 `--record <檔>` 一樣；兩個都給算錯 | 不記 |
//! | `fake: sh <一行指令>` | 學 AI 自己下一行指令：開始做事時用 `/bin/sh -c` 在前景跑完再往下，可以寫好幾行、照順序；輸入輸出接到空的，錯誤輸出照原樣，結束碼不管 | 不跑 |
//! | `fake: hear` | 學 Claude Code 加 `--replay-user-messages`：讀到題目先印一行「讀到了」（帶題目那行的 uuid）；做事期間一直讀輸入，每讀到一行印一行「讀到了」（帶那行的 uuid）、把讀到的字接在結果的 `did` 後面；交出結果後照樣讀，讀到一行就印「讀到了」、再交一筆結果（`did` 帶那行的字），輸入被關才往下。有 `fake: record` 時讀到的每句另記一行 `heard` | 不讀 |
//! | `fake: hear-after <毫秒>` | 同 `hear`，但做事期間不讀，交出結果過這麼久才讀（演「送進去了、還沒讀到就交了」） | 不讀 |
//! | `fake: say <字>` | 開始做事時印一段 AI 說的話（`line::said_line`），可以寫好幾行、照順序 | 不說 |
//! | `fake: did <JSON>` | 學 AI 叫一次工具、收到結果（`{"tool":…,"input":{…},"result":…}`）：開始做事時印一行工具呼叫、一行工具結果（`line::did_lines`），不真的做。可以寫好幾行、照順序，在 `fake: say` 之後。只拿來測工人數重複數得對不對 | 不印 |
//! | `fake: tool <工具> <JSON>` | 學 AI 要用一次工具：印一行詢問（`line::ask_line`）、等工人回答；准而且是 `Bash` 就用 `/bin/sh -c` 跑 `command`（同 `fake: sh`），是 `Write` 就把 `content` 寫進 `file_path`，不准、回錯、沒回就不做。每次的結果（准／不准原因／回錯／沒回）接在結果的 `did` 後面。可以寫好幾行、照順序，在 `fake: sh` 之後、`work` 之前 | 不問 |
//! | `fake: ask-unknown` | 學 Claude Code 發一種工人不認得的詢問（沒有工具名），等回答、結果一樣接在 `did` | 不發 |
//! | `fake: ask-wait <毫秒>` | 每次詢問最多等回答多久，等不到算沒回（學 Claude Code 的時限） | 30000 |
//! | `fake: ask-mode <模式>` | 之後每次詢問都說模型判斷沒開著、現在是這個模式 | 開著 |
//! | `fake: model-deny <字>` | 學 Claude Code 的模型判斷：工人放行、而且參數裡有這個字的，印一行「擋下」（`line::denied_line`，`by` 是 `auto_mode`）、不執行 | 不擋 |
//! | `fake: model-silent <字>` | 同上，但演模型沒給判決：照樣不執行，那一行的 `by` 空的 | 不擋 |
//! | `fake: turns <檔>` | 好幾段劇本輪流演（絕對路徑）：檔裡用單獨一行 `---` 分段，每起一次拿下一段，用完一直用最後一段；段裡是一般 `fake:` 行，蓋過外面同名的。拿到第幾段記在 `<檔>.n`（鎖 `<檔>.lock` 再加一，同時起的兩個不會拿到同一段）；被砍重派、補正那一輪也會多拿一段 | 不輪 |
//!
//! 參數 `account`：不讀輸入、不演，印環境變數 `FOREMAN_FAKE_ACCOUNT` 一行就結束（結束碼 0；沒設印空行，學「讀不到帳號」）。
//! 有設 `FOREMAN_FAKE_ACCOUNT_FILE`（檔名）就改印那個檔現在的內容（檔不在印空行），測試中途改檔演換帳號。
//! 有設 `FOREMAN_FAKE_ACCOUNT_LOG`（檔名）就在那個檔多加一行，測試拿來數讀了幾次。
//! 工人起 AI 前用它讀「這次用哪個帳號」（`launch.rs` 的 `account_argv`），跟 Claude Code 的 `claude auth status --json` 對應。
//!
//! 參數 `--hello ok|refuse|silent`：派工單帶 `guard` 時工人第一行先送註冊（`line::HELLO_LINE`），假 AI 照這個回：
//! `ok`（沒給時）回「會先問」、`refuse` 回不支援、`silent` 不回（工人等滿時限）。回完再讀下一行當題目。
//! `--hello-from <檔>`：每次收到註冊時才讀這個檔的內容當 `--hello` 的值（檔不在照 `ok`），演「第一輪確認、補正那一輪不確認」。
//! 等回答時讀到的插話照樣印「讀到了」（學 Claude Code 加 `--replay-user-messages`）。
//! `fake: tool`、`fake: ask-unknown` 不能跟 `hear`、`hear-after`、`ignore-term` 一起用（都要讀輸入，一起給算錯）。
//!
//! 參數 `--turns <檔>`：跟題目裡寫 `fake: turns <檔>` 一樣，給題目裡放不進 `fake:` 行的那幾輪用（補正、改說明卡的題目是工人寫的）。
//!
//! 參數 `raw-ask <通道> <一行>`：不讀輸入、不演，學 AI 不經指令、自己連控制程式的指令通道（`<資料檔>.sock`）：
//! 送那一行（後面補換行）、讀回一行照印，結束碼 0；連不上、送不出、讀不到結束碼 2。測試拿它驗控制程式那頭認得出是誰連進來
//! （`tests/inbox_who.rs`）。
//!
//! 參數 `--session-id <編號>`（開新對話）或 `--resume <編號>`（接回）：讀完題目後先印一行「對話開了」
//! （`line::session_line`），學 Claude Code 收到第一句話才開對話；都沒給就不印。
//!
//! 第一行不是題目、`fake:` 後面不認得或數字讀不懂：錯誤輸出寫是哪一行、結束碼 2（打錯字不會默默照預設演）。
//!
//! `ignore-term` 的做法：讀完題目後把自己換成 `/bin/sh -c 'trap "" TERM; exec <自己> fake-ai … --term-ignored <劇本>'`，
//! 程序編號不變（工人看著的還是它），「不理」的設定在換成新程式之後還在。`--term-ignored` 只給這一步自己用：
//! 帶著它時不再讀第一行，劇本從參數拿（只傳 `fake:` 那幾行，題目可能很長）。前提是工人送完題目那一行就不再寫，
//! 換之前不會多讀走後面的東西；所以 `ignore-term` 不能跟 `hear`、`hear-after` 一起用（一起給算錯，結束碼 2）。
//!
//! 起落紀錄（`--record <檔>`）：給測試看「同一件工作是不是同時有兩個 AI 在跑」。也可以寫在題目裡（`fake: record <檔>`），
//! 給真的控制程式起的假 AI 用：控制程式起假 AI 時不帶 `--record`。題目裡的要絕對路徑（假 AI 的工作資料夾是每次執行
//! 自己的資料夾，相對路徑會散成很多份）。工作與執行編號從工人設的
//! `FOREMAN_JOB`、`FOREMAN_RUN` 讀（缺了或讀不懂結束碼 2）。每行用 tab 隔開五欄：
//! `<幾點，毫秒> <start|background|clash|end|heard> <工作> <執行編號> <程序編號>`，`background` 那行的程序編號是背景程式的；
//! `heard` 那行多第六欄：讀到的那句的 uuid（測試靠它數「同一句讀到幾次」）。
//! 撞到怎麼知道：從開始到死掉都鎖住 `<檔>.j<工作>.lock`；鎖不到代表同一件工作另一個假 AI 還活著，
//! 先記一行 `clash` 再照樣演。程序死掉時系統自動放鎖，被強制砍掉也不會留下假的鎖；
//! 開的檔預設不讓子程序繼承，背景程式不會把鎖帶走。`end` 只代表自己走完：被任何訊號殺死（含客氣的 SIGTERM）都不會有，
//! 所以「有 `start` 沒 `end`」不代表還在跑，要不要算活著看鎖或程序。格式只在這個檔：寫的是 `Record`，讀的是 `read_record`。

use super::line::{
    HELLO_LINE, KEEP_ALIVE_LINE, ask_line, denied_line, did_lines, heard_line, hello_reply,
    parse_answer, parse_prompt_line, parse_prompt_uuid, result_line, said_line, session_line,
};
use super::message::{CriteriaSaid, FilesSaid, Outcome, SaidCheck};
use super::run::now_ms;
use crate::store::{JobId, Millis};
use foreman_core::decide::ChildSpec;
use foreman_core::said::SETTLED;
use std::collections::BTreeSet;
use std::ffi::OsString;
use std::fs::{File, OpenOptions, TryLockError};
use std::io::{BufRead, Write};
use std::os::unix::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::mpsc::{self, Receiver};
use std::time::{Duration, Instant};

/// 讀不懂輸入或指令時的結束碼。
const EXIT_BAD_SCRIPT: u8 = 2;

/// 照題目演的劇本。
#[derive(Debug, Default)]
struct Script {
    work: Duration,
    output_every: Option<Duration>,
    keep_alive_every: Option<Duration>,
    /// `None` 是 `result none`。
    result: Option<Outcome>,
    children: Option<Vec<ChildSpec>>,
    files: Option<FilesSaid>,
    crit: CriteriaSaid,
    form: Option<serde_json::Value>,
    exit: u8,
    linger: Duration,
    background: Option<Duration>,
    ignore_term: bool,
    /// `fake: sh` 的指令，照順序。
    sh: Vec<String>,
    /// `fake: record <檔>`：起落紀錄寫在哪。
    record: Option<PathBuf>,
    /// `fake: hear`（`Some(None)`）、`fake: hear-after <毫秒>`（`Some(Some(…))`）。
    hear: Option<Option<Duration>>,
    /// `fake: say` 的字，照順序。
    said: Vec<String>,
    /// `fake: did` 的工具、參數、結果，照順序。
    did: Vec<serde_json::Value>,
    /// `fake: turns <檔>`：好幾段劇本輪流演，這次拿到的那段蓋過外面的。
    turns: Option<PathBuf>,
    /// `fake:` 開頭的原文行，換成「不理客氣結束」的那一份時從參數傳過去。
    lines: Vec<String>,
    /// `fake: tool` 的工具與參數、`fake: ask-unknown`（工具是 `None`），照順序。
    asks: Vec<(Option<String>, serde_json::Value)>,
    /// `fake: ask-wait`。
    ask_wait: Option<Duration>,
    /// `fake: ask-mode`、`fake: model-deny`、`fake: model-silent`。
    ask_mode: Option<String>,
    model_deny: Option<String>,
    model_silent: Option<String>,
}

/// 每次詢問等回答的預設上限（學 Claude Code 的 30 秒）。
const ASK_WAIT: Duration = Duration::from_secs(30);

/// `--hello`：怎麼回工人的註冊那一行。
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
enum Hello {
    #[default]
    Ok,
    Refuse,
    Silent,
}

/// 指令列參數。
#[derive(Debug, Default)]
struct Opts {
    record: Option<PathBuf>,
    /// 已經換成「不理客氣結束」的那一份：劇本在這裡，不再讀第一行。
    term_ignored: Option<String>,
    /// `--session-id` 或 `--resume` 給的對話編號：讀完題目後印「對話開了」。
    session: Option<String>,
    /// `account`：只印帳號。
    account: bool,
    hello: Hello,
    /// `--hello-from`：收到註冊時才讀的檔。
    hello_from: Option<PathBuf>,
    /// `--turns`：每一輪的題目都補一行 `fake: turns <檔>`。
    turns: Option<String>,
}

#[expect(
    clippy::too_many_lines,
    reason = "假 AI 照腳本從頭演到尾，每個動作的先後就是在學真的那一支"
)]
pub fn main(args: &[OsString]) -> u8 {
    if let [first, sock, line] = args
        && first == "raw-ask"
    {
        return raw_ask(Path::new(sock), line);
    }
    let opts = match parse_args(args) {
        Ok(opts) => opts,
        Err(why) => return refuse(&why),
    };
    if opts.account {
        if let Some(log) = std::env::var_os("FOREMAN_FAKE_ACCOUNT_LOG") {
            let _ = std::fs::OpenOptions::new()
                .create(true)
                .append(true)
                .open(log)
                .and_then(|mut f| std::io::Write::write_all(&mut f, b"account\n"));
        }
        let account = match std::env::var_os("FOREMAN_FAKE_ACCOUNT_FILE") {
            Some(file) => std::fs::read_to_string(file).unwrap_or_default(),
            None => std::env::var("FOREMAN_FAKE_ACCOUNT").unwrap_or_default(),
        };
        say(account.trim());
        return 0;
    }
    let stdin = std::io::stdin();
    // 這把鎖只拿來讀第一行；讀完就放掉，後面要讀的（`hear` 的那條執行緒、交了結果後等輸入被關）各自再拿。
    let mut input = stdin.lock();
    // 換成「不理客氣結束」的那一份：第一行已經被前一份讀走，劇本從參數拿。
    let (script, prompt_id) = match &opts.term_ignored {
        Some(text) => (parse_script(text), None),
        None => match read_first_line(&mut input, &opts) {
            Ok((text, id)) => match &opts.turns {
                Some(file) => (parse_script(&format!("{text}\nfake: turns {file}")), id),
                None => (parse_script(&text), id),
            },
            Err(why) => (Err(why), None),
        },
    };
    drop(input);
    let mut script = match script {
        Ok(script) => script,
        Err(why) => return refuse(&why),
    };
    if script.ignore_term && script.hear.is_some() {
        return refuse("fake: ignore-term 不能跟 fake: hear、hear-after 一起用");
    }
    if !script.asks.is_empty() && (script.ignore_term || script.hear.is_some()) {
        return refuse("fake: tool、ask-unknown 不能跟 fake: hear、hear-after、ignore-term 一起用");
    }
    // 兩個都給就拒絕，不默默挑一個；換成「不理客氣結束」那一份之前就先擋。
    let path = match (&opts.record, &script.record) {
        (Some(_), Some(_)) => return refuse("--record 與題目裡的 fake: record 只能給一個"),
        (a, b) => a.as_ref().or(b.as_ref()),
    };
    // 換成「不理客氣結束」那一份之前印：換過去的那一份不帶這個參數，不會印兩次。
    if let Some(id) = &opts.session {
        say(&session_line(id));
    }
    if script.ignore_term && opts.term_ignored.is_none() {
        // 成功不會回來。
        return refuse(&become_term_ignored(&opts, &script));
    }
    let record = match path.map(PathBuf::as_path).map(Record::open).transpose() {
        Ok(record) => record,
        Err(why) => return refuse(&why),
    };
    if let Some(ms) = script.background
        && let Err(why) = start_background(ms, record.as_ref())
    {
        return refuse(&why);
    }
    // 要讀後面的話：題目先回報讀到，再另開一條執行緒一行一行讀（第一行已經讀走，放掉這把鎖讓它接著讀）。
    let lines = match script.hear {
        Some(_) => {
            if let Some(id) = &prompt_id {
                say(&heard_line(id));
            }
            Some(read_lines())
        }
        None => None,
    };
    for text in &script.said {
        say(&said_line(text));
    }
    for (n, did) in script.did.iter().enumerate() {
        let (call, back) = did_lines(&format!("did-{n}"), did);
        say(&call);
        say(&back);
    }
    for line in &script.sh {
        if let Err(why) = run_sh(line) {
            return refuse(&why);
        }
    }
    // 要用工具：一次問一個，等回答才往下（Claude Code 也是）。讀輸入的執行緒開了就一直讀到輸入被關。
    let raw = (!script.asks.is_empty()).then(raw_lines);
    if let Some(rx) = &raw {
        let wait = script.ask_wait.unwrap_or(ASK_WAIT);
        let asks = std::mem::take(&mut script.asks);
        for (k, (tool, input)) in asks.into_iter().enumerate() {
            let id = format!("fake-ask-{}", k + 1);
            let got = ask_tool(
                rx,
                &id,
                tool.as_deref(),
                &input,
                wait,
                script.ask_mode.as_deref(),
            );
            let args = input.to_string();
            let hit = |word: &Option<String>| word.as_ref().is_some_and(|w| args.contains(w));
            let name = tool.as_deref().unwrap_or("?");
            let text = match got {
                Asked::Pass if hit(&script.model_deny) => {
                    let by = Some(crate::guard::BY_AUTO_MODE);
                    say(&denied_line(&id, name, by, "假的模型判斷：不准"));
                    format!("工具 {name}：模型擋")
                }
                Asked::Pass if hit(&script.model_silent) => {
                    say(&denied_line(&id, name, None, "假的模型判斷：沒給判決"));
                    format!("工具 {name}：模型沒給判決")
                }
                Asked::Pass => {
                    if tool.as_deref() == Some("Bash")
                        && let Some(cmd) = input.get("command").and_then(serde_json::Value::as_str)
                        && let Err(why) = run_sh(cmd)
                    {
                        return refuse(&why);
                    }
                    if tool.as_deref() == Some("Write") {
                        let field =
                            |name: &str| input.get(name).and_then(serde_json::Value::as_str);
                        let (path, text) = (field("file_path"), field("content"));
                        if let Err(e) =
                            std::fs::write(path.unwrap_or_default(), text.unwrap_or_default())
                        {
                            return refuse(&format!("fake: tool Write 寫不進去：{e}"));
                        }
                    }
                    format!("工具 {}：准", tool.as_deref().unwrap_or("?"))
                }
                Asked::Deny(why) => format!("工具 {}：不准：{why}", tool.as_deref().unwrap_or("?")),
                Asked::Error(e) => format!("工具 {}：回錯：{e}", tool.as_deref().unwrap_or("?")),
                Asked::Silent => format!("工具 {}：沒回", tool.as_deref().unwrap_or("?")),
            };
            add_did(&mut script, &text);
        }
    }
    // 做事期間就讀（`hear`）：讀到的話接進 `did`。
    let during = match (&lines, script.hear) {
        (Some(rx), Some(None)) => Some(rx),
        _ => None,
    };
    let mut got = Vec::new();
    work(&script, during, record.as_ref(), &mut |text| got.push(text));
    for text in got {
        add_did(&mut script, &text);
    }
    let Some(outcome) = script.result.clone() else {
        return finish(record.as_ref(), script.exit);
    };
    let outcome = match (outcome, script.children) {
        (Outcome::Passed { .. }, Some(children)) => Outcome::Passed {
            children: Some(children),
        },
        (outcome, _) => outcome,
    };
    say(&result_line(
        &outcome,
        script.files.as_ref(),
        &script.crit,
        script.form.as_ref(),
    ));
    match (lines, script.hear) {
        // 交了結果之後讀到的每一句：回報讀到、照那句再做一輪、再交一筆（Claude Code 實測就是這樣）。
        (Some(rx), Some(after)) => {
            std::thread::sleep(after.unwrap_or_default());
            while let Ok(Some((text, id))) = rx.recv() {
                heard(record.as_ref(), id.as_deref());
                let mut files = script.files.clone().unwrap_or_default();
                files.did = text;
                say(&result_line(
                    &outcome,
                    Some(&files),
                    &script.crit,
                    script.form.as_ref(),
                ));
            }
        }
        // 學 Claude Code：交了結果還不走，等輸入被關才結束。讀到結尾或讀錯都算關了。
        // 問過工具的話讀輸入的執行緒還握著輸入：等它讀到結尾。
        _ => match raw {
            Some(rx) => while let Ok(Some(_)) = rx.recv() {},
            None => {
                let _ = std::io::copy(&mut std::io::stdin().lock(), &mut std::io::sink());
            }
        },
    }
    std::thread::sleep(script.linger);
    finish(record.as_ref(), script.exit)
}

/// 做事期間讀到的一句接在 `did` 後面（沒交 `files` 就開一份空的清單）。
fn add_did(script: &mut Script, text: &str) {
    let files = script.files.get_or_insert_with(FilesSaid::default);
    if !files.did.is_empty() {
        files.did.push('\n');
    }
    files.did.push_str(text);
}

/// 讀到的一句：字與它帶的 uuid（沒帶是空的）。
type Said = (String, Option<String>);

/// 一行一行讀輸入的執行緒：每行解出字與 uuid 送過來，讀到結尾（輸入被關）送 `None`。
/// 不是題目長相的行原樣當字。
fn read_lines() -> Receiver<Option<Said>> {
    let (tx, rx) = mpsc::channel();
    std::thread::spawn(move || {
        let mut line = String::new();
        let mut input = std::io::stdin().lock();
        loop {
            line.clear();
            match input.read_line(&mut line) {
                Ok(0) | Err(_) => {
                    let _ = tx.send(None);
                    return;
                }
                Ok(_) => {
                    let text = parse_prompt_line(&line).unwrap_or_else(|| line.trim().to_string());
                    let _ = tx.send(Some((text, parse_prompt_uuid(&line))));
                }
            }
        }
    });
    rx
}

/// 一行一行讀輸入的執行緒（原文），讀到結尾送 `None`。
fn raw_lines() -> Receiver<Option<String>> {
    let (tx, rx) = mpsc::channel();
    std::thread::spawn(move || {
        let mut input = std::io::stdin().lock();
        loop {
            let mut line = String::new();
            match input.read_line(&mut line) {
                Ok(0) | Err(_) => {
                    let _ = tx.send(None);
                    return;
                }
                Ok(_) => {
                    let _ = tx.send(Some(line));
                }
            }
        }
    });
    rx
}

/// 一次詢問的結果。
enum Asked {
    Pass,
    Deny(String),
    Error(String),
    Silent,
}

/// 印一行詢問、等這個 `id` 的回答（最多 `wait`）。等的期間讀到插話照樣回報讀到；別的行略過。
fn ask_tool(
    rx: &Receiver<Option<String>>,
    id: &str,
    tool: Option<&str>,
    input: &serde_json::Value,
    wait: Duration,
    mode: Option<&str>,
) -> Asked {
    let cwd = std::env::current_dir().map_or_else(|_| String::new(), |d| d.display().to_string());
    say(&ask_line(id, tool, input, &cwd, mode));
    let deadline = Instant::now() + wait;
    loop {
        let left = deadline.saturating_duration_since(Instant::now());
        let line = match rx.recv_timeout(left) {
            Ok(Some(line)) => line,
            Ok(None) | Err(_) => return Asked::Silent,
        };
        if let Some(got) = parse_answer(&line, id) {
            return match got {
                Ok(None) => Asked::Pass,
                Ok(Some(why)) => Asked::Deny(why),
                Err(e) => Asked::Error(e),
            };
        }
        if let Some(uuid) = parse_prompt_uuid(&line) {
            say(&heard_line(&uuid));
        }
    }
}

/// 讀到一句：印「讀到了」（有 uuid 才印），起落紀錄記一行 `heard`。
fn heard(record: Option<&Record>, id: Option<&str>) {
    let Some(id) = id else {
        return;
    };
    say(&heard_line(id));
    if let Some(r) = record
        && let Err(why) = r.write_note(RecordEvent::Heard, std::process::id(), id)
    {
        let _ = writeln!(std::io::stderr(), "假 AI：{why}");
    }
}

fn parse_args(args: &[OsString]) -> Result<Opts, String> {
    let mut opts = Opts::default();
    let mut rest = args.iter();
    while let Some(arg) = rest.next() {
        let mut value = |name: &str| {
            rest.next()
                .cloned()
                .ok_or_else(|| format!("{name} 後面少了值"))
        };
        match arg.to_str() {
            Some("--record") => opts.record = Some(PathBuf::from(value("--record")?)),
            Some("--term-ignored") => {
                let text = value("--term-ignored")?;
                let text = text
                    .into_string()
                    .map_err(|_| "--term-ignored 的劇本不是 UTF-8".to_string())?;
                opts.term_ignored = Some(text);
            }
            Some(flag @ ("--session-id" | "--resume")) => {
                let id = value(flag)?
                    .into_string()
                    .map_err(|_| format!("{flag} 的編號不是 UTF-8"))?;
                opts.session = Some(id);
            }
            Some("account") => opts.account = true,
            Some("--turns") => {
                let file = value("--turns")?.into_string();
                opts.turns = Some(file.map_err(|_| "--turns 的檔名不是 UTF-8".to_string())?);
            }
            Some("--hello") => opts.hello = hello_of(value("--hello")?.to_str())?,
            Some("--hello-from") => opts.hello_from = Some(PathBuf::from(value("--hello-from")?)),
            _ => return Err(format!("不認得的參數：{}", arg.to_string_lossy())),
        }
    }
    Ok(opts)
}

fn hello_of(word: Option<&str>) -> Result<Hello, String> {
    match word {
        Some("ok") => Ok(Hello::Ok),
        Some("refuse") => Ok(Hello::Refuse),
        Some("silent") => Ok(Hello::Silent),
        other => Err(format!("--hello 只收 ok、refuse、silent：{other:?}")),
    }
}

/// 這次怎麼回註冊：有 `--hello-from` 就讀那個檔（不在照 `ok`、讀不懂照 `refuse`），沒有照 `--hello`。
fn hello_now(opts: &Opts) -> Hello {
    match &opts.hello_from {
        None => opts.hello,
        Some(path) => match std::fs::read_to_string(path) {
            Err(_) => Hello::Ok,
            Ok(text) => hello_of(Some(text.trim())).unwrap_or(Hello::Refuse),
        },
    }
}

/// 讀工人送來的第一行，解出題目與它帶的 uuid。第一行是註冊（派工單帶 `guard`）時照 `hello` 回，再讀下一行。
fn read_first_line(
    input: &mut impl BufRead,
    opts: &Opts,
) -> Result<(String, Option<String>), String> {
    let mut first = String::new();
    input
        .read_line(&mut first)
        .map_err(|e| format!("讀不到輸入：{e}"))?;
    if first.trim_end() == HELLO_LINE {
        match hello_now(opts) {
            Hello::Ok => say(&hello_reply(None)),
            Hello::Refuse => say(&hello_reply(Some("假 AI 演不支援"))),
            Hello::Silent => {}
        }
        first.clear();
        input
            .read_line(&mut first)
            .map_err(|e| format!("讀不到輸入：{e}"))?;
    }
    let text =
        parse_prompt_line(&first).ok_or_else(|| format!("第一行不是題目：{}", first.trim_end()))?;
    Ok((text, parse_prompt_uuid(&first)))
}

/// 把自己換成先設好「不理 SIGTERM」的自己。成功不會回來；回來的是失敗原因。
fn become_term_ignored(opts: &Opts, script: &Script) -> String {
    let me = match std::env::current_exe() {
        Ok(me) => me,
        Err(e) => return format!("找不到自己的執行檔：{e}"),
    };
    let mut cmd = Command::new("/bin/sh");
    // sh 先設好不理 TERM，再 exec 成自己：「不理」的設定跨過 exec 留著（Rust 標準函式庫自己設不了）。
    cmd.arg("-c")
        .arg(r#"trap "" TERM; exec "$0" fake-ai "$@""#)
        .arg(me);
    if let Some(record) = &opts.record {
        cmd.arg("--record").arg(record);
    }
    cmd.arg("--term-ignored").arg(script.lines.join("\n"));
    let e = cmd.exec();
    format!("換不成不理客氣結束的那一份：{e}")
}

/// 另開一個活 `ms` 的背景程式，不握住工人的管道、不等它。
fn start_background(ms: Duration, record: Option<&Record>) -> Result<(), String> {
    let child = Command::new("sleep")
        .arg(format!("{}.{:03}", ms.as_secs(), ms.subsec_millis()))
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|e| format!("背景程式起不來：{e}"))?;
    if let Some(record) = record {
        record.write(RecordEvent::Background, child.id())?;
    }
    Ok(())
}

/// 在目前資料夾用 `/bin/sh -c` 跑一行、等它結束。指令失敗照樣往下（AI 下的指令失敗是常有的事）；
/// `/bin/sh` 起不來才回錯。
fn run_sh(line: &str) -> Result<(), String> {
    Command::new("/bin/sh")
        .arg("-c")
        .arg(line)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .status()
        .map(|_| ())
        .map_err(|e| format!("「{line}」起不來：{e}"))
}

/// 正常結束前記 `end`，回結束碼。記不進去就照讀不懂的結束碼走（測試會看到）。
fn finish(record: Option<&Record>, exit: u8) -> u8 {
    match record.map(|r| r.write(RecordEvent::End, std::process::id())) {
        Some(Err(why)) => refuse(&why),
        _ => exit,
    }
}

fn parse_script(text: &str) -> Result<Script, String> {
    let script = parse_lines(text)?;
    let Some(turns) = &script.turns else {
        return Ok(script);
    };
    let turn = take_turn(turns)?;
    // 這一段有寫的指令蓋過外面同名的；`turns` 那行拿掉（換成不理客氣結束那一份時不會再拿一段）。
    let word = |line: &str| {
        let rest = line.trim().strip_prefix("fake:").unwrap_or("").trim();
        rest.split_once(' ').map_or(rest, |(w, _)| w).to_string()
    };
    let words: BTreeSet<String> = turn
        .lines()
        .filter(|l| l.trim().starts_with("fake:"))
        .map(word)
        .collect();
    if words.contains("turns") {
        return Err(format!("{} 的段裡又寫了 fake: turns", turns.display()));
    }
    let mut merged: Vec<&str> = text
        .lines()
        .filter(|l| l.trim().starts_with("fake:"))
        .filter(|l| {
            let w = word(l);
            w != "turns" && !words.contains(&w)
        })
        .collect();
    merged.extend(turn.lines().filter(|l| l.trim().starts_with("fake:")));
    // 題目其他字（答案那段）照樣要看得到：接在後面，不是 `fake:` 行不會被當成指令。
    let rest: Vec<&str> = text
        .lines()
        .filter(|l| !l.trim().starts_with("fake:"))
        .collect();
    parse_lines(&format!("{}\n{}", merged.join("\n"), rest.join("\n")))
}

/// 沒寫說明卡就補一張合格的；`form`、`summary` 故意寫成別的形狀時不動。
fn add_card(form: &mut Option<serde_json::Value>) {
    let form = form.get_or_insert_with(|| serde_json::json!({}));
    let Some(form) = form.as_object_mut() else {
        return;
    };
    let summary = form
        .entry("summary")
        .or_insert_with(|| serde_json::json!({}));
    if let Some(summary) = summary.as_object_mut() {
        summary
            .entry("card")
            .or_insert_with(|| serde_json::json!(super::parts::card_example(true)));
    }
}

/// 題目問了以後怎麼防、腳本沒寫時補一份合格的「沒有」，途中出過的每一項都交代。要演沒交就寫 `"prevent":null`。
fn add_prevent(form: &mut Option<serde_json::Value>, text: &str) {
    let form = form.get_or_insert_with(|| serde_json::json!({}));
    let Some(form) = form.as_object_mut() else {
        return;
    };
    let head = format!("- {}", super::prevent::SETBACK_HEAD);
    let items = text.lines().filter(|l| l.starts_with(&head)).count();
    let over: Vec<serde_json::Value> = (1..=items)
        .map(|n| serde_json::json!({"n": n, "why": "假的 AI 演的，不會真的再發生一次"}))
        .collect();
    form.entry("prevent").or_insert_with(|| {
        serde_json::json!({
            "none_why": "這是測試用的假工作，步驟照腳本走，沒有真的寫程式，所以沒有會再犯的錯。",
            "passed_over": over,
        })
    });
}

/// 題目請它分類、劇本沒寫怎麼分的：一定要分的每一句都填隨口。
fn add_sorted(form: &mut Option<serde_json::Value>, text: &str) {
    let Some((_, asked)) = text.split_once(super::parts::TO_SORT_TITLE) else {
        return;
    };
    // 編號的那幾行接著標題下的一兩行說明；空一行就是下一段。
    let lines = (asked.lines().skip(1)).take_while(|l| !l.is_empty());
    let numbers: Vec<usize> = (lines.filter(|l| !l.ends_with(super::parts::MAY_SKIP)))
        .filter_map(|l| l.split_once(".（")?.0.parse().ok())
        .collect();
    let form = form.get_or_insert_with(|| serde_json::json!({}));
    if let Some(form) = form.as_object_mut().filter(|_| !numbers.is_empty()) {
        form.entry("said_sorted")
            .or_insert_with(|| serde_json::json!([{ "words": numbers, "kind": "casual" }]));
    }
}

/// 題目請它交代談定的事、劇本沒寫 `settled` 的：還沒交代的每一條，加上這次分成定了的每一筆，全部交代成只管這件「假 AI 代填」。
/// 要算的跟 `settle.rs` 一樣：這次改成不是定了的 S 不交代、同一條只交代一次。
fn add_settled(form: &mut Option<serde_json::Value>, text: &str) {
    let Some((_, asked)) = text.split_once(super::parts::SETTLE_TITLE) else {
        return;
    };
    let Some((_, left)) = asked.split_once(super::parts::SETTLE_LEFT) else {
        return;
    };
    let left = (left.lines().skip(1)).map_while(|l| l.trim_start().strip_prefix("- S"));
    let mut said: Vec<i64> = left
        .filter_map(|l| l.split_once('：')?.0.parse().ok())
        .collect();
    let form = form.get_or_insert_with(|| serde_json::json!({}));
    let Some(form) = form.as_object_mut() else {
        return;
    };
    let mut rows: Vec<usize> = Vec::new();
    let sorted = form
        .get("said_sorted")
        .and_then(|v| v.as_array())
        .cloned()
        .unwrap_or_default();
    for (k, row) in (1..).zip(&sorted) {
        let kind = row.get("kind").and_then(|v| v.as_str()).unwrap_or_default();
        let change = row.get("change").and_then(serde_json::Value::as_i64);
        let change_row = row.get("change_row").and_then(serde_json::Value::as_u64);
        match (change, change_row) {
            (Some(n), _) if kind == SETTLED => said.push(n),
            (Some(n), _) => said.retain(|m| *m != n),
            (None, Some(r)) if kind == SETTLED => rows.push(usize::try_from(r).unwrap_or(0)),
            (None, None) if kind == SETTLED => rows.push(k),
            _ => {}
        }
    }
    said.sort_unstable();
    said.dedup();
    rows.sort_unstable();
    rows.dedup();
    if said.is_empty() && rows.is_empty() {
        return;
    }
    form.entry("settled").or_insert_with(
        || serde_json::json!([{ "said": said, "rows": rows, "only_here": "假 AI 代填" }]),
    );
}

/// 鎖住 `<檔>.lock`，讀 `<檔>.n`（沒有是 0）拿那一段、寫回加一。段用完了一直拿最後一段。
fn take_turn(path: &Path) -> Result<String, String> {
    if !path.is_absolute() {
        return Err(format!("fake: turns {}：要寫絕對路徑", path.display()));
    }
    let side = |ext: &str| {
        let mut p = path.as_os_str().to_owned();
        p.push(ext);
        PathBuf::from(p)
    };
    let lock = OpenOptions::new()
        .create(true)
        .truncate(false)
        .write(true)
        .open(side(".lock"))
        .map_err(|e| format!("開不了 {} 的鎖檔：{e}", path.display()))?;
    lock.lock()
        .map_err(|e| format!("鎖不了 {}：{e}", path.display()))?;
    let text =
        std::fs::read_to_string(path).map_err(|e| format!("讀不到 {}：{e}", path.display()))?;
    let parts: Vec<String> = text
        .split('\n')
        .collect::<Vec<_>>()
        .split(|l| l.trim() == "---")
        .map(|lines| lines.join("\n"))
        .collect();
    let counter = side(".n");
    let n: usize = match std::fs::read_to_string(&counter) {
        Ok(t) => t
            .trim()
            .parse()
            .map_err(|_| format!("{} 讀不懂：{t}", counter.display()))?,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => 0,
        Err(e) => return Err(format!("讀不到 {}：{e}", counter.display())),
    };
    std::fs::write(&counter, format!("{}\n", n + 1))
        .map_err(|e| format!("寫不進 {}：{e}", counter.display()))?;
    Ok(parts[n.min(parts.len() - 1)].clone())
}

/// `fake: did` 的內容：要是一個 JSON 物件。
fn parse_did(line: &str, arg: &str) -> Result<serde_json::Value, String> {
    let did: serde_json::Value =
        serde_json::from_str(arg).map_err(|e| format!("「{line}」的內容不是 JSON：{e}"))?;
    if did.is_object() {
        Ok(did)
    } else {
        Err(format!("「{line}」要是一個物件"))
    }
}

fn parse_lines(text: &str) -> Result<Script, String> {
    let mut script = Script {
        result: Some(Outcome::Passed { children: None }),
        ..Script::default()
    };
    for line in text.lines() {
        let Some(rest) = line.trim().strip_prefix("fake:") else {
            continue;
        };
        let rest = rest.trim();
        script.lines.push(line.trim().to_string());
        let (word, arg) = rest.split_once(' ').unwrap_or((rest, ""));
        let arg = arg.trim();
        let ms = || -> Result<Duration, String> {
            arg.parse::<u64>()
                .map(Duration::from_millis)
                .map_err(|_| format!("「{line}」的毫秒數讀不懂"))
        };
        match word {
            "work" => script.work = ms()?,
            "output-every" => script.output_every = Some(ms()?),
            "keep-alive-every" => script.keep_alive_every = Some(ms()?),
            "linger" => script.linger = ms()?,
            "exit" => {
                script.exit = arg
                    .parse::<u8>()
                    .map_err(|_| format!("「{line}」的結束碼讀不懂"))?;
            }
            "children" => {
                let children = serde_json::from_str(arg)
                    .map_err(|e| format!("「{line}」的子工作清單讀不懂：{e}"))?;
                script.children = Some(children);
            }
            "criteria" => {
                let items = serde_json::from_str(arg)
                    .map_err(|e| format!("「{line}」的完成條件讀不懂：{e}"))?;
                script.crit.criteria = Some(items);
            }
            "check" => {
                let checks: Vec<SaidCheck> = serde_json::from_str(arg)
                    .map_err(|e| format!("「{line}」的逐條結果讀不懂：{e}"))?;
                script.crit.check = Some(checks);
            }
            "files" => {
                let files = serde_json::from_str(arg)
                    .map_err(|e| format!("「{line}」的改檔清單讀不懂：{e}"))?;
                script.files = Some(files);
            }
            "form" => {
                let form = serde_json::from_str(arg)
                    .map_err(|e| format!("「{line}」的內容不是 JSON：{e}"))?;
                script.form = Some(form);
            }
            "result" => script.result = parse_result(arg).ok_or(format!("「{line}」不認得"))?,
            "background" => script.background = Some(ms()?),
            "sh" if !arg.is_empty() => script.sh.push(arg.to_string()),
            "ignore-term" if arg.is_empty() => script.ignore_term = true,
            "record" => script.record = Some(record_path(line, arg, &script.record)?),
            "hear" if arg.is_empty() => script.hear = Some(None),
            "hear-after" => script.hear = Some(Some(ms()?)),
            "say" if !arg.is_empty() => script.said.push(arg.to_string()),
            "did" => script.did.push(parse_did(line, arg)?),
            "tool" if !arg.is_empty() => {
                let (tool, input) = arg.split_once(' ').unwrap_or((arg, "{}"));
                let input = serde_json::from_str(input)
                    .map_err(|e| format!("「{line}」的參數不是 JSON：{e}"))?;
                script.asks.push((Some(tool.to_string()), input));
            }
            "ask-unknown" if arg.is_empty() => script.asks.push((None, serde_json::Value::Null)),
            "ask-wait" => script.ask_wait = Some(ms()?),
            "ask-mode" if !arg.is_empty() => script.ask_mode = Some(arg.to_string()),
            "model-deny" if !arg.is_empty() => script.model_deny = Some(arg.to_string()),
            "model-silent" if !arg.is_empty() => script.model_silent = Some(arg.to_string()),
            "turns" if !arg.is_empty() && script.turns.is_none() => {
                script.turns = Some(PathBuf::from(arg));
            }
            _ => return Err(format!("不認得的指令：「{line}」")),
        }
    }
    // 答完接回時題目多了答案那段：照答案做完，不再問。
    if script.result == Some(Outcome::Asking) && text.contains(super::parts::ANSWERS_TITLE) {
        script.result = Some(Outcome::Passed { children: None });
    }
    if text.contains(super::parts::CARD_TITLE)
        && matches!(script.result, Some(Outcome::Passed { .. }))
    {
        add_card(&mut script.form);
    }
    if text.contains(super::prevent::ASK_TITLE)
        && matches!(script.result, Some(Outcome::Passed { .. }))
    {
        add_prevent(&mut script.form, text);
    }
    add_sorted(&mut script.form, text);
    add_settled(&mut script.form, text);
    Ok(script)
}

/// `fake: record` 後面那段：要絕對路徑，同一份題目只能寫一次。
fn record_path(line: &str, arg: &str, before: &Option<PathBuf>) -> Result<PathBuf, String> {
    if before.is_some() {
        return Err(format!("「{line}」：fake: record 寫了兩次"));
    }
    let path = PathBuf::from(arg);
    if !path.is_absolute() {
        return Err(format!("「{line}」：紀錄檔要寫絕對路徑"));
    }
    Ok(path)
}

/// `result` 後面那段。外層 `None` 是讀不懂，內層 `None` 是 `none`（不交）。
fn parse_result(arg: &str) -> Option<Option<Outcome>> {
    let (kind, reason) = arg.split_once(' ').unwrap_or((arg, ""));
    let reason = reason.trim().to_string();
    match kind {
        "passed" => Some(Some(Outcome::Passed { children: None })),
        "failed" => Some(Some(Outcome::Failed { reason })),
        "broken" => Some(Some(Outcome::Broken { reason })),
        "asking" if reason.is_empty() => Some(Some(Outcome::Asking)),
        "none" => Some(None),
        _ => None,
    }
}

/// 做 `work` 那麼久，期間照間隔印一般輸出與維持連線；`lines` 有給（`hear`）時一邊讀，讀到的交給 `got`。
fn work(
    script: &Script,
    lines: Option<&Receiver<Option<Said>>>,
    record: Option<&Record>,
    got: &mut impl FnMut(String),
) {
    let start = Instant::now();
    let end = start + script.work;
    let mut next_output = script.output_every.map(|d| start + d);
    let mut next_keep = script.keep_alive_every.map(|d| start + d);
    let mut printed = 0u64;
    loop {
        let now = Instant::now();
        if next_output.is_some_and(|t| t <= now && t <= end) {
            printed += 1;
            say(&format!("做事中，第 {printed} 段"));
            next_output = next_output.zip(script.output_every).map(|(t, d)| t + d);
        }
        if next_keep.is_some_and(|t| t <= now && t <= end) {
            say(KEEP_ALIVE_LINE);
            next_keep = next_keep.zip(script.keep_alive_every).map(|(t, d)| t + d);
        }
        if now >= end {
            return;
        }
        let wake = [next_output, next_keep, Some(end)]
            .into_iter()
            .flatten()
            .filter(|t| *t > now)
            .min()
            .unwrap_or(end);
        let wait = wake.saturating_duration_since(now);
        match lines {
            // 一邊等一邊讀：讀到一句就回報讀到、接進 `did`。輸入被關（`None`）就不再讀、只等。
            Some(rx) => match rx.recv_timeout(wait) {
                Ok(Some((text, id))) => {
                    heard(record, id.as_deref());
                    got(text);
                }
                Ok(None) => {
                    std::thread::sleep(end.saturating_duration_since(Instant::now()));
                    return;
                }
                Err(_) => {}
            },
            None => std::thread::sleep(wait),
        }
    }
}

/// 印一行並立刻送出（輸出接到管道時不會自己送）。寫不出去（工人已經不讀了）就算了。
fn say(line: &str) {
    let mut out = std::io::stdout().lock();
    let _ = writeln!(out, "{line}");
    let _ = out.flush();
}

fn refuse(why: &str) -> u8 {
    let _ = writeln!(std::io::stderr(), "假 AI：{why}");
    EXIT_BAD_SCRIPT
}

/// 起落紀錄的一種事。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RecordEvent {
    Start,
    End,
    Background,
    /// 開始時鎖不到這件工作的鎖：同一件工作另一個假 AI 還活著。
    Clash,
    /// 讀到一句（`fake: hear`），第六欄是那句的 uuid。
    Heard,
}

impl RecordEvent {
    fn word(self) -> &'static str {
        match self {
            RecordEvent::Start => "start",
            RecordEvent::End => "end",
            RecordEvent::Background => "background",
            RecordEvent::Clash => "clash",
            RecordEvent::Heard => "heard",
        }
    }
}

/// 起落紀錄的一行。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RecordEntry {
    pub at: Millis,
    pub event: RecordEvent,
    pub job: JobId,
    pub run: u64,
    pub pid: u32,
    /// `heard` 那行讀到的那句的 uuid；其他行是空的。
    pub note: Option<String>,
}

/// 寫起落紀錄的一方：握著這件工作的鎖直到程序結束。
struct Record {
    path: PathBuf,
    job: JobId,
    run: u64,
    /// 只是握著；程序結束時系統放掉。
    _lock: File,
}

impl Record {
    /// 讀工作與執行編號、掛這件工作的鎖（鎖不到記 `clash`），再記 `start`。
    fn open(path: &Path) -> Result<Record, String> {
        let job: JobId = env_number("FOREMAN_JOB")?;
        let run: u64 = env_number("FOREMAN_RUN")?;
        let mut lock_path = path.as_os_str().to_owned();
        lock_path.push(format!(".j{job}.lock"));
        let lock = OpenOptions::new()
            .create(true)
            .truncate(false)
            .write(true)
            .open(&lock_path)
            .map_err(|e| format!("開不了鎖檔 {}：{e}", Path::new(&lock_path).display()))?;
        let clash = match lock.try_lock() {
            Ok(()) => false,
            Err(TryLockError::WouldBlock) => true,
            Err(TryLockError::Error(e)) => return Err(format!("鎖不了 {}：{e}", path.display())),
        };
        let record = Record {
            path: path.to_path_buf(),
            job,
            run,
            _lock: lock,
        };
        if clash {
            record.write(RecordEvent::Clash, std::process::id())?;
        }
        record.write(RecordEvent::Start, std::process::id())?;
        Ok(record)
    }

    /// 附加一整行（一次寫進去，幾個程序同時寫也不會交錯）。
    fn write(&self, event: RecordEvent, pid: u32) -> Result<(), String> {
        self.append(&format!(
            "{}\t{}\t{}\t{}\t{pid}\n",
            now_ms(),
            event.word(),
            self.job,
            self.run
        ))
    }

    /// 同 `write`，多第六欄。
    fn write_note(&self, event: RecordEvent, pid: u32, note: &str) -> Result<(), String> {
        self.append(&format!(
            "{}\t{}\t{}\t{}\t{pid}\t{note}\n",
            now_ms(),
            event.word(),
            self.job,
            self.run
        ))
    }

    fn append(&self, line: &str) -> Result<(), String> {
        OpenOptions::new()
            .create(true)
            .append(true)
            .open(&self.path)
            .and_then(|mut f| f.write_all(line.as_bytes()))
            .map_err(|e| format!("寫不進起落紀錄 {}：{e}", self.path.display()))
    }
}

fn env_number<T: std::str::FromStr>(name: &str) -> Result<T, String> {
    let text = std::env::var(name).map_err(|_| format!("要記起落紀錄，但沒有 {name}"))?;
    text.parse()
        .map_err(|_| format!("要記起落紀錄，但 {name} 讀不懂：{text}"))
}

/// 讀起落紀錄。檔還不在回空的（還沒有假 AI 開始過）；讀不懂的行回錯誤，寫明第幾行。
pub fn read_record(path: &Path) -> Result<Vec<RecordEntry>, String> {
    let text = match std::fs::read_to_string(path) {
        Ok(text) => text,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(e) => return Err(format!("讀不到 {}：{e}", path.display())),
    };
    text.lines()
        .enumerate()
        .map(|(i, line)| parse_record_line(line).ok_or(format!("第 {} 行讀不懂：{line}", i + 1)))
        .collect()
}

fn parse_record_line(line: &str) -> Option<RecordEntry> {
    let cols: Vec<&str> = line.split('\t').collect();
    let (at, event, job, run, pid, note) = match cols.as_slice() {
        [at, event, job, run, pid] => (at, event, job, run, pid, None),
        [at, event, job, run, pid, note] => (at, event, job, run, pid, Some(note.to_string())),
        _ => return None,
    };
    let event = [
        RecordEvent::Start,
        RecordEvent::End,
        RecordEvent::Background,
        RecordEvent::Clash,
        RecordEvent::Heard,
    ]
    .into_iter()
    .find(|e| e.word() == *event)?;
    Some(RecordEntry {
        at: at.parse().ok()?,
        event,
        job: job.parse().ok()?,
        run: run.parse().ok()?,
        pid: pid.parse().ok()?,
        note,
    })
}

/// `raw-ask`：自己連指令通道送一行、印回的一行（見檔頭）。
fn raw_ask(sock: &Path, line: &OsString) -> u8 {
    use std::io::Read;
    let mut stream = match std::os::unix::net::UnixStream::connect(sock) {
        Ok(s) => s,
        Err(e) => return refuse(&format!("連不上 {}：{e}", sock.display())),
    };
    let mut bytes = line.as_encoded_bytes().to_vec();
    bytes.push(b'\n');
    let timeout = Some(Duration::from_secs(10));
    let sent = stream
        .set_read_timeout(timeout)
        .and_then(|()| stream.write_all(&bytes));
    if let Err(e) = sent {
        return refuse(&format!("送不出去：{e}"));
    }
    let mut got = Vec::new();
    match std::io::BufReader::new((&stream).take(1 << 20)).read_until(b'\n', &mut got) {
        Ok(n) if n > 0 => {
            say(String::from_utf8_lossy(&got).trim_end());
            0
        }
        Ok(_) => refuse("控制程式沒回就斷了"),
        Err(e) => refuse(&format!("讀不到回覆：{e}")),
    }
}
