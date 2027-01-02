//! 「怎麼啟動 AI」的 Claude Code 實作：啟動參數、送進輸入的那一行、輸出的每一行怎麼判、怎樣算被砍。
//! 依據是 2026-12-10 用 Claude Code 2.1.341 在工人底下實測的行為（tests/fixtures/claude/ 是那次錄下的行）。
//! Claude Code 改版時：控制程式自己會拿新版跑 `foreman claude-check`（`cmd_claude_check.rs`），沒過不會用到；
//! 要照新版改行為時只改這個檔，改完在本機跑 tests/claude_real.rs（它會真的叫 Claude Code，GitHub 上不跑）。
//!
//! 過不過只看 AI 照固定格式填的那張表（結果行的 `structured_output`），不讀它講的話、不讀結束碼、不讀錯誤訊息的文字
//! （文字換版本會變）。Claude Code 自己回報出錯（額度、連線、接不回對話）一律算「沒做完」停下等人，不算「不過」：
//! 「不過」會照步驟表退回前面的格子重做，出錯時退回重做不對。
//! 例外：它請 AI 改結果表改到放棄（`GAVE_UP_FORM`）是 AI 填錯，算讀不懂、請 AI 重交一次。
//! 連不上伺服器、伺服器出錯（`AiError::outage`）由工人隔一下接著做一次（`run.rs`），這裡照樣判成沒做完、只多抄原值。

use super::helpers::ToolBack;
use super::launch::{Launcher, Talk};
use super::line::{Call, Line};
use super::message::{
    AiError, BadForm, CriteriaSaid, FilesSaid, FormSaid, Launch, Note, Order, Outcome, Quota,
    QuotaWindow, SaidCheck, SaidFile, good_rows, head,
};
use crate::guard;
use crate::store::Millis;
use foreman_core::decide::ChildSpec;
use serde_json::{Value, json};
use std::io::Write;
use std::os::unix::process::ExitStatusExt;
use std::process::ExitStatus;

pub struct ClaudeCode;

/// 只有 Claude Code 那一支收到 SIGTERM 時，它自己用這個碼結束、不交結果（官方文件 headless 那頁
/// 「exits with code 143」；2026-12-10 實測 0.9 秒後以它結束）。算被砍：不寫結果、讓控制程式重派。
/// 只認 143：130（SIGINT）官方寫的是「結束這一輪」，不是被收掉。拿掉它 tests/worker_claude.rs 結束碼 143 那列會紅。
pub const EXIT_SIGTERM: i32 = 143;

/// 固定帶的參數（接在程式後面、`--settings` 前面；`--settings` 的內容照派工單的保護位置組，在 `argv`），每一項旁邊寫為什麼、什麼時候可以拿掉。
/// 少了哪一項 tests/worker_claude.rs 啟動參數那列會紅。
pub const FIXED: &[&str] = &[
    // 用程式叫、一行一個 JSON 進出；`--verbose` 是 stream-json 輸出規定要帶的。
    "-p",
    "--input-format",
    "stream-json",
    "--output-format",
    "stream-json",
    "--verbose",
    // AI 讀到我們送的一句時原樣回報一行（`type` 是 `user`、`isReplay` 是真、帶我們給的 uuid），工人靠它知道題目與插話讀到了沒
    // （2026-12-18 用 2.1.352 實測；升版檢查第 13 項每版驗）。拿掉的話插話永遠不算讀到，交的結果一直不算。
    "--replay-user-messages",
    // 三份設定檔（使用者、專案、本機）一份都不讀，AI 自己在資料夾寫的放行設定也不算；讀寫檔工具只碰工作資料夾
    // （2026-12-21 用 2.1.353 實測）。下指令不受這個限制，靠先問控制程式那一層擋（`HELLO`）。
    // 代價：讀寫檔工具改不了 `.vscode/`、`.mcp.json`、`.husky/`、`.git/` 底下這類設定檔，AI 要改得用指令（題目有講）。
    "--restricted",
    // 只給這四種工具（交結果表的 StructuredOutput 由 --json-schema 自己帶出來，實測）：其他工具也會先問，
    // 但清單要多看懂一種寫法；`--restricted` 不點名就沒有 Bash。要多給一種工具時，`guard::rules::LISTED_TOOLS` 一起加。
    // 步驟表准派小幫手的格子換成 `TOOLS_WITH_HELPERS`（`argv`）。
    "--tools",
    TOOLS,
    // 不接使用者設的外掛工具。
    "--strict-mcp-config",
    // 再擋外掛、技能、規則檔、檢查程式（`--restricted` 已經不讀設定檔，這個留著多一層）。代價：AI 資料夾裡的
    // 說明檔也不讀，所以最上層的 CLAUDE.md 由控制程式放進題目（`parts.rs`）。什麼時候可以拿掉：AI 的資料夾裡有要它讀的說明、而且另有辦法擋使用者的規則時。
    "--safe-mode",
    // 沒事先准的動作怎麼處理要明寫：不寫的話 2.1.337 起從「每步都問」起跑。
    // `auto`：清單沒擋的動作，Claude Code 另叫一個模型判過才做（規則見 `guard/model.rs`）。中途掉成別的模式由 `ask_of` 的 `off` 擋。
    "--permission-mode",
    guard::model::MODE,
    // 這裡列的讀檔、寫檔、改檔事先放行，不保證經過模型判斷：它們靠清單（`guard::rules`）與 `--restricted` 擋。
    // 准哪些工具：一個逗號字串，拆成好幾個值啟動會失敗（2.1.333 起）。
    // 沒有 Bash：auto 開著時整個 Bash 的放行本來就不算；auto 萬一沒開著，少了它指令會自動拒絕，不會照跑（2026-12-22 實測）。
    "--allowedTools",
    ALLOWED,
    // 沒人回答詢問：會跳詢問的動作一律自動拒絕，不會卡著等人。被擋的動作列在結果行 `permission_denials`。
    "--permission-prompts",
    "none",
    // 題目以 / 開頭時當一般文字，不當成指令（2026-12-10 實測）。
    "--disable-slash-commands",
    // 思考深度用高，跟使用者平常用的一樣。`--restricted` 不讀使用者的設定檔，不帶這項就是 Claude Code 預設的 medium
    // （2026-12-22 查對話紀錄，opus 的每一段都有 medium）。什麼時候可以拿掉：步驟表能逐格寫思考深度時，改由派工單帶。
    "--effort",
    "high",
];

/// 給 AI 的工具（`--tools` 的值）。
pub const TOOLS: &str = "Bash,Read,Write,Edit";

/// 事先放行的工具（`--allowedTools` 的值）。
const ALLOWED: &str = "Read,Write,Edit";

/// 派工單寫只准讀檔（`GuardSpec::read_only`）時，上面兩項都換成它。沒算進驗過紀錄的指紋（`cmd_claude_check::check_parts`）：
/// 這一組壞了只是查不出停下的原因，不值得讓 Claude Code 換不了版。
const LOOK_TOOLS: &str = "Read";

/// 步驟表准派小幫手的格子（派工單 `helpers` 大於 0）給的工具。小幫手的每個動作一樣先問控制程式、一樣經過模型判斷
/// （2026-12-27 用 2.1.358 實測），所以給得起。
pub const TOOLS_WITH_HELPERS: &str = "Bash,Read,Write,Edit,Agent";

/// 准派小幫手時另外帶的 `--disallowedTools`：這幾種小幫手不列給 AI 看，只剩 `guard::helpers::KINDS`（實測）。
/// 少了它只是 AI 會多試一次被擋：真正擋的是 `guard/helpers.rs`。
pub const HELPER_KINDS_OFF: &str = "Agent(claude),Agent(Plan),Agent(web-fetch)";

/// 小幫手怎麼跑的四個設定，每次起 AI 都放進環境（`cmd_run::claude_config`；沒准派的格子沒有那個工具，放了沒差）。
pub const HELPER_ENV: [(&str, &str); 4] = [
    // 在前台跑、主 AI 等它回來。丟到背景時主 AI 會先交一次沒有它結果的答案（實測）。
    ("CLAUDE_CODE_FORK_SUBAGENT", "0"),
    // 小幫手拿不到派小幫手的工具。
    ("CLAUDE_CODE_MAX_SUBAGENT_SPAWN_DEPTH", "1"),
    // 跟 `guard::helpers::AT_ONCE` 同一個數，tests/helpers.rs 比著。
    ("CLAUDE_CODE_MAX_CONCURRENT_SUBAGENTS", "2"),
    // 換了模型的小幫手不吃 `--effort`，不寫就是預設的 medium（實測）。
    ("CLAUDE_CODE_SUBAGENT_EFFORT", "high"),
];

/// 步驟表的簡稱對到哪一版，每次起 AI 都放進環境（`cmd_run::claude_config`）。步驟表寫 `opus` 的格子、AI 再派的小幫手寫
/// `opus` 的、查停下原因與看卡住的 AI（`worker/checkup.rs` 寫死 `opus`，環境也從 `claude_config` 來）都照這裡跑；Claude Code 2.1.358 不設時 `opus` 對到 `claude-opus-5-6`（2027-01-02 帶 `--restricted --safe-mode` 實測）。
/// `--restricted` 不讀使用者設定檔，使用者在自己設定裡改的對照吃不到，所以這裡自己帶。
/// 只放 `ANTHROPIC_DEFAULT_<…>_MODEL` 這種指定模型的變數，金鑰不准進來：金鑰檢查（`claude_versions::looks_like_key`）
/// 只對這裡的名字免掉「`ANTHROPIC_` 開頭」那一條，tests/claude_versions.rs 查名字長相。
/// 換版改值；Claude Code 預設的 `opus` 就是要的那版時可以拿掉。也算進驗過紀錄的指紋（`cmd_claude_check::check_parts`）。
pub const MODEL_ENV: [(&str, &str); 1] = [("ANTHROPIC_DEFAULT_OPUS_MODEL", "claude-opus-5-5")];

/// 使用者環境裡會改掉上面那幾樣的設定，起 AI 前拿掉。
pub const HELPER_ENV_OFF: [&str; 4] = [
    "CLAUDE_CODE_SUBAGENT_MODEL",
    "CLAUDE_CODE_SUBAGENT_MODEL_FORCE",
    "CLAUDE_AUTO_BACKGROUND_TASKS",
    "CLAUDE_CODE_EXPERIMENTAL_AGENT_TEAMS",
];

/// 起來後送的第一行：註冊「每個動作先問我」（官方 Python SDK 的 `initialize`）。不限工具（`matcher` 是 null）；
/// 時限 30 秒：清單判一次不到 1 毫秒，30 秒是「工人卡住多久就算擋」的上限，之後真的要在這裡叫慢的判斷時再改。
/// `onFailure: block`：回錯、回錯格式、逾時都擋。沒帶時工人回錯會放行，逾時不會（2026-12-22 用 2.1.354 實測）。
/// 這三欄由 tests/worker_claude.rs 釘住；這一行也算進驗過紀錄的指紋（`cmd_claude_check::check_parts`）。
pub const HELLO: &str = r#"{"type":"control_request","request_id":"foreman-init","request":{"subtype":"initialize","hooks":{"PreToolUse":[{"matcher":null,"hookCallbackIds":["foreman-guard"],"timeout":30,"onFailure":"block"}]}}}"#;

/// `HELLO` 的 `request_id`：認回應用。
const HELLO_ID: &str = "foreman-init";

/// 要 AI 做完照填的表格（`--json-schema`）。只有這一份：判讀照它的欄位讀。
/// `did`、`files` 必填：AI 說過時工人拿 `files` 對取回的清單（`compare.rs`），說不過時有填就記進結果檔。
/// 後面十二樣（`texts`、`summary`、`mockups`、`deleted_tests`、`leftovers`、`chores_done`、`chores_skipped`、`start_check`、`said_sorted`、`settled`、`prevent`、`questions`）選填，題目要它交才交，讀法在 `FormSaid`；
/// `kind`（`TEXT_KINDS` 加 `EXPLAIN`）與 `summary` 收的字跟 `foreman_core::said` 一樣，由 tests/worker_claude.rs 對。摘要包在 `summary` 裡一層：
/// 最上層的 `outcome` 已經是「過或不過」。
/// 改這份表格（連欄位說明）之後，舊的驗過紀錄自動不算、要重驗（`cmd_claude_check::check_print` 把它算進去）。
pub const RESULT_SCHEMA: &str = r#"{"type":"object","additionalProperties":false,"required":["outcome","did","files"],"properties":{"outcome":{"type":"string","enum":["passed","failed","asking"],"description":"這一格要你做的事做完了填 passed；做不到或檢查沒過填 failed；題目准你問使用者、而且你拿不準到做不下去時填 asking，並填 questions"},"did":{"type":"string","description":"這一格你做了什麼，兩三句；改到這個資料夾外面的也寫在這裡"},"files":{"type":"array","description":"這一格你新增、改過、刪掉的每個檔，路徑從目前所在的資料夾算起；只列內容最後跟開始時不一樣的；改名寫成刪掉舊路徑、新增新路徑兩筆；沒改任何檔給空陣列","items":{"type":"object","additionalProperties":false,"required":["path","change"],"properties":{"path":{"type":"string"},"change":{"type":"string","enum":["added","modified","deleted"]}}}},"bulk_dirs":{"type":"array","description":"跑指令順便產生一大批檔的資料夾（例如編譯輸出、快取），從目前所在的資料夾算起、以 / 結尾；這些資料夾底下的檔不必在 files 一個個列；不能寫整個目前所在的資料夾","items":{"type":"string"}},"reason":{"type":"string","description":"填 failed 時必填：哪裡沒過，寫給下一個接手的人看"},"children":{"type":"array","description":"只有這一格要你列子工作時才填","items":{"type":"object","additionalProperties":false,"required":["table","title"],"properties":{"table":{"type":"string"},"title":{"type":"string"},"facts":{"type":"object","description":"值只能是字串、整數或布林","additionalProperties":{"anyOf":[{"type":"string"},{"type":"integer"},{"type":"boolean"}]}}}}},"criteria":{"type":"array","description":"只有題目要你交完成條件時才填：怎樣算做完，每條一句、看得出達到沒有","items":{"type":"string"}},"criteria_check":{"type":"array","description":"只有題目要你逐條判完成條件時才填，照條件的順序每條一筆","items":{"type":"object","additionalProperties":false,"required":["quote","verdict","evidence"],"properties":{"quote":{"type":"string","description":"一字不改抄那一條完成條件"},"verdict":{"type":"string","enum":["met","not_met","cant_tell"],"description":"met 達到、not_met 沒達到、cant_tell 看不出來；看不出來就填 cant_tell，不要猜"},"evidence":{"type":"string","description":"你看到的證據：指令輸出、檔案位置"},"only_checks":{"type":"object","description":"只有題目講了怎麼標「只差檢查有沒有過」、而且這條其餘部分都達到了才填；verdict 照填 cant_tell","additionalProperties":false,"required":["rest"],"properties":{"rest":{"type":"string","description":"其餘部分達到的證據；整條只講檢查就寫「沒有其餘部分」"},"runs":{"type":"array","description":"條件點名、你自己沒跑的指令，各是哪個檢查跑到的；沒有就給空陣列","items":{"type":"object","additionalProperties":false,"required":["command","place","at"],"properties":{"command":{"type":"string","description":"整段照抄條件裡那個指令，參數也要一樣"},"place":{"type":"string","enum":["github","local"],"description":"github 是 GitHub 的自動檢查、local 是這台電腦跑的專案登記的檢查"},"at":{"type":"string","description":"跑到它的檔名與那一行"}}}}}}}}},"texts":{"type":"array","description":"只有題目要你交文字時才填：每份一筆，題目點名哪幾種就交哪幾種","items":{"type":"object","additionalProperties":false,"required":["kind","body"],"properties":{"kind":{"type":"string","enum":["direction","plan","review","pr","handoff","take","explain"],"description":"direction 方向確認、plan 計畫、review 審查、pr PR 說明、handoff 交接、take 看法、explain 講解"},"body":{"type":"string","description":"全文，Markdown"}}}},"opinion":{"type":"object","description":"只有題目要你交一句結論與要他決定的題時才填","additionalProperties":false,"required":["conclusion","questions"],"properties":{"conclusion":{"type":"string","description":"一句結論，一行、60 字內"},"questions":{"type":"array","description":"要使用者決定的事，最多 3 題；沒有就給空陣列","items":{"type":"object","additionalProperties":false,"required":["text","options"],"properties":{"text":{"type":"string","description":"問題，一句"},"options":{"type":"array","description":"2～4 個選項","items":{"type":"object","additionalProperties":false,"required":["key","text","outcome","recommended"],"properties":{"key":{"type":"string","description":"這個選項的代號，小寫英文"},"text":{"type":"string","description":"選項的字"},"outcome":{"type":"string","description":"選了會怎樣"},"recommended":{"type":"boolean","description":"你建議這個；剛好一個填 true"}}}}}}}}},"summary":{"type":"object","description":"只有題目要你交摘要時才填：給使用者看的短句，題目點名哪幾句就交哪幾句，用白話寫","additionalProperties":false,"properties":{"asks":{"type":"string","description":"停下來要問使用者的那一句"},"want":{"type":"string","description":"使用者要的是什麼"},"intended":{"type":"string","description":"原本想做什麼"},"how":{"type":"array","description":"怎麼做，一步一句","items":{"type":"string"}},"not_doing":{"type":"string","description":"不做什麼"},"review_note":{"type":"string","description":"審查一句：審了什麼、還剩什麼"},"look_first":{"type":"string","description":"合併前要不要先給使用者看：不用就剛好寫「不用」，要的話一句白話講改到什麼"},"mockup_first":{"type":"string","description":"開工前要不要先畫示意圖：不用就剛好寫「不用」，要的話一句白話講畫面會動到哪裡"},"outcome":{"type":"string","description":"做完使用者會看到什麼"},"changes":{"type":"string","description":"改了什麼"},"checks":{"type":"string","description":"檢查跑了什麼、結果"},"delivered":{"type":"string","description":"做出了什麼"},"card":{"type":"object","description":"只有題目要你交說明卡時才填：使用者在看板點開這件工作看到的摘要，字數上限照題目","additionalProperties":false,"properties":{"name":{"type":"string","description":"名稱，寫成「前半｜事項」"},"change":{"type":"string","description":"整件做完後使用者會看到什麼不同"},"origin":{"type":"string","description":"起因：為什麼要做這件"},"progress":{"type":"string","description":"目前做到哪"},"stuck":{"type":"string","description":"為什麼停下來等使用者"},"todo":{"type":"string","description":"使用者要做的那一個動作"},"after":{"type":"string","description":"這一步之後會發生什麼"},"note":{"type":"string","description":"備註，沒有就不寫"}}}}},"mockups":{"type":"array","description":"只有題目要你交示意圖或改完的畫面時才填：圖檔路徑，從目前所在的資料夾算起","items":{"type":"string"}},"deleted_tests":{"type":"array","description":"這一格刪掉或關掉了測試時必填：哪個測試、為什麼","items":{"type":"object","additionalProperties":false,"required":["test","why"],"properties":{"test":{"type":"string"},"why":{"type":"string"}}}},"leftovers":{"type":"array","description":"只有題目要你交剩下的事時才填：一件一筆；沒有剩下的給空陣列","items":{"type":"object","additionalProperties":false,"required":["what","why","kind","kind_why","advice"],"properties":{"what":{"type":"string","description":"是什麼，一句白話"},"why":{"type":"string","description":"為什麼要處理：不處理會怎樣"},"kind":{"type":"string","enum":["ai","later","drop","you"],"description":"ai AI 做得了、later 時候沒到、drop 可以劃掉、you 只有題目列的那幾種才填；拿不準照題目寫的填"},"kind_why":{"type":"string","description":"為什麼是這一種"},"advice":{"type":"string","description":"你建議怎麼處理"},"drop_as":{"type":"string","enum":["stale","duplicate","taken"],"description":"kind 填 drop 時必填：stale 過期了、duplicate 跟別件重複、taken 有人在做"},"by_job":{"type":"integer","description":"drop_as 填 taken 時必填：題目列的還在做的工作裡，是哪一件的編號"},"wait_job":{"type":"integer","description":"kind 填 later、要等某件工作做完時填：題目列的還在做的工作裡，是哪一件的編號"},"look_on":{"type":"string","description":"kind 填 later、等的不是某件工作時必填：哪一天再看一次到了沒，寫成 2026-01-31 這樣"},"block":{"type":"string","description":"塊的名字，每件都寫，用白話，沒參與過的人看得懂；要放一起的幾件寫一模一樣的名字"},"block_why":{"type":"string","description":"跟別件放一起、或填 join_block 時必填：為什麼放一起，一句白話，講得出是哪一個決定、或哪一份東西，使用者會看到"},"join_block":{"type":"integer","description":"每件都先拿去跟題目列的「還沒談完的塊」一塊一塊對：跟哪一塊是同一個決定、或看同一份東西就能一起回答，就填那一塊的塊號；都不是才不填"},"same_as":{"type":"integer","description":"跟題目列的小事清單其中一件是同一件事、或在交代這一批的哪一件時必填：清單的號"},"other_project":{"type":"string","description":"要改的檔不在這個專案時必填：在哪個專案"}}}},"chores_done":{"type":"array","description":"只有題目說這件是小事湊成的一批時才填：做完的那幾件，寫清單的號","items":{"type":"integer"}},"chores_skipped":{"type":"array","description":"同上：這次沒動手的那幾件，寫清單的號","items":{"type":"integer"}},"start_check":{"type":"object","description":"只有題目要你先看這件能不能自己做時才填","additionalProperties":false,"required":["go","why"],"properties":{"go":{"type":"boolean","description":"true 你自己做得了；false 要使用者先看過，拿不準填 false"},"why":{"type":"string","description":"原因，一句白話，使用者會看到"},"look_on":{"type":"string","description":"只有在等的事還沒發生時才填（go 填 false）：下次哪一天再看，寫成 2026-01-31 這樣，最早明天"}}},"said_sorted":{"type":"array","description":"只有題目有「使用者說過、還沒分類的話」那段時才填：一件事一筆，照那段的規矩分","items":{"type":"object","additionalProperties":false,"required":["words","kind"],"properties":{"words":{"type":"array","description":"題目裡的第幾句，寫編號；好幾句講同一件事寫在一起","items":{"type":"integer"}},"kind":{"type":"string","enum":["settled","talking","known","deep","dropped","casual"],"description":"settled 定了、talking 還在談、known 已經懂、deep 要講透、dropped 不要了、casual 隨口；拿不準是定了還是還在談就填 talking"},"gist":{"type":"string","description":"白話一句，60 字以內；kind 填 casual 不用寫"},"change":{"type":"integer","description":"改的是題目最前面分好的哪一條：S2 就寫 2"},"change_row":{"type":"integer","description":"改的是你這次交的第幾筆，從 1 算；不能跟 change 一起填"}}}},"settled":{"type":"array","description":"只有題目有「談定的事要交代去處」那段時才填：一行一筆，照那段的規矩寫；寫回主線填 topic 與 body，只管這件填 only_here","items":{"type":"object","additionalProperties":false,"properties":{"said":{"type":"array","description":"交代的是題目列的哪幾條：S2 就寫 2","items":{"type":"integer"}},"rows":{"type":"array","description":"交代的是你這次交的 said_sorted 第幾筆，從 1 算；新分出來的還沒有 S 編號就用它","items":{"type":"integer"}},"topic":{"type":"string","description":"寫回主線的主題，短短幾個字"},"body":{"type":"string","description":"寫回主線的內容：定了什麼，一兩句白話"},"replace":{"type":"boolean","description":"同一個主題已經有定案、這次是改掉它時填 true"},"only_here":{"type":"string","description":"只管這件時填：為什麼只跟這件有關"}}}},"prevent":{"type":"object","description":"只有題目問你以後怎麼防同樣的錯時才填","additionalProperties":false,"properties":{"items":{"type":"array","description":"值得變成檢查或規則的，一種事一筆，最多 3 筆；沒有就空的、改寫 none_why","items":{"type":"object","additionalProperties":false,"required":["title","happened","evidence","again","make","proposal","scope"],"properties":{"title":{"type":"string","description":"是哪一種事，最多 40 字，不寫這件工作的名字"},"happened":{"type":"string","description":"這次真的發生了什麼，講得出具體的事"},"evidence":{"type":"array","description":"至少一份；每份 setback、text、link、file 四種挑一種寫","items":{"type":"object","additionalProperties":false,"properties":{"setback":{"type":"integer","description":"題目列的途中出過的第幾項"},"text":{"type":"string","description":"那件交過的哪一種文字，寫題目列的代號"},"link":{"type":"string","description":"https://github.com/ 開頭的連結"},"file":{"type":"string","description":"目前資料夾裡的檔，路徑從目前所在的資料夾算起"},"line":{"type":"integer","description":"file 是很長的文字檔時：要看的是第幾行"},"say":{"type":"string","description":"這份證據是什麼，幾個字，使用者會看到"}}}},"again":{"type":"string","description":"以後會在哪裡再犯"},"make":{"type":"string","enum":["check","rule"],"description":"建議做成 check 檢查，還是 rule 規則"},"proposal":{"type":"string","description":"建議怎麼防；make 是 rule 時就是要加的那一句，一行、最多 200 字"},"scope":{"type":"string","enum":["project","all"],"description":"project 只有這個專案用得到、all 每個專案都用得到"},"same_as":{"type":"integer","description":"跟題目清單裡的哪一筆是同一種事，寫它的編號；是新的一種就不填"},"setbacks":{"type":"array","description":"這一筆講的是途中出過的第幾項","items":{"type":"integer"}}}}},"none_why":{"type":"string","description":"items 是空的時必填：為什麼沒有值得防的，講得出這件工作的事"},"passed_over":{"type":"array","description":"途中出過、不值得防的，一項一筆","items":{"type":"object","additionalProperties":false,"required":["n","why"],"properties":{"n":{"type":"integer","description":"題目列的第幾項"},"why":{"type":"string","description":"為什麼不值得防"}}}}}},"questions":{"type":"array","description":"outcome 填 asking 時必填：問使用者的題目，一題一筆；互不相干的分開問","items":{"type":"object","additionalProperties":false,"required":["text","options","default","due_hours","undoable","needs_you"],"properties":{"text":{"type":"string","description":"問題，一句"},"context":{"type":"string","description":"背景：為什麼會有這個問題"},"options":{"type":"array","items":{"type":"object","additionalProperties":false,"required":["key","text","outcome","recommended"],"properties":{"key":{"type":"string","description":"這個選項的代號，小寫英文"},"text":{"type":"string","description":"選項的字"},"outcome":{"type":"string","description":"選了會怎樣"},"recommended":{"type":"boolean","description":"你建議這個"},"goes":{"type":"object","description":"選了之後工作不是交回給你接著做時才填：要先等著、暫停或不做","additionalProperties":false,"required":["to"],"properties":{"to":{"type":"string","enum":["outside","notice","date","job","pause","end"],"description":"outside 等外面的人或東西、notice 等使用者通知、date 等到某一天、job 等另一件工作做完、pause 暫停、end 不做了、結束"},"what":{"type":"string","description":"to 填 outside（等誰、等什麼）或 notice（等到什麼時候）時必填，20 字以內"},"date":{"type":"string","description":"to 填 date 時必填，寫成 2027-01-31 這樣"},"job":{"type":"integer","description":"to 填 job 時必填：那件工作的編號"}}}}}},"default":{"type":"string","description":"你建議照哪個選項做，寫它的 key；改得回來又不用使用者動手的會馬上照它答"},"due_hours":{"type":"integer","description":"幾小時後使用者還沒回就再提醒他"},"undoable":{"type":"boolean","description":"做了之後退不退得掉；退不掉的一直等使用者"},"needs_you":{"type":"boolean","description":"要不要使用者動手（跑指令、貼紀錄、上網站按），或答案是不是只有他知道；填 true 的會一直等使用者"},"why":{"type":"string","description":"為什麼建議 default 那個，一句；照它做了之後使用者會看到"},"redo":{"type":"string","description":"使用者事後改選另一個時要重做哪一段，20 字內，例如「抓榜單那段」"}}}}}}"#;

/// 接不回對話時 Claude Code 在結果行 `startup_failure_reason` 寫的值（實測）。
const RESUME_MISSING: &str = "resume_target_not_found";

impl Launcher for ClaudeCode {
    /// 派工單的 `ai.argv` 只取第一個（程式）：參數全由這裡組，多寫的回錯，不默默丟掉。
    fn argv(&self, order: &Order, talk: &Talk) -> Result<Vec<String>, String> {
        let program = match order.ai.argv.as_slice() {
            [] => return Err("指令是空的".to_string()),
            [program] => program,
            [_, extra @ ..] => {
                return Err(format!(
                    "Claude Code 的參數由工人組，派工單只能寫程式，多寫了 {extra:?}"
                ));
            }
        };
        // 沒帶「先問控制程式」不起：舊版控制程式寫的派工單不會變成沒擋就跑。拿掉 tests/worker_claude.rs「沒帶 guard」那列紅。
        let Some(spec) = &order.ai.guard else {
            return Err(
                "派工單沒帶「每個動作先問控制程式」的設定（guard），不起 Claude Code".to_string(),
            );
        };
        let mut argv = vec![program.clone()];
        let helpers = order.helpers > 0;
        argv.extend(FIXED.iter().map(|s| match *s {
            TOOLS | ALLOWED if spec.read_only => LOOK_TOOLS.to_string(),
            TOOLS if helpers => TOOLS_WITH_HELPERS.to_string(),
            other => other.to_string(),
        }));
        if helpers {
            argv.extend(["--disallowedTools", HELPER_KINDS_OFF].map(String::from));
        }
        // 測試環境可以不帶自己寫的規則（`cmd_run::no_model_rules`）；模型判斷照樣開著。
        let settings = if order.ai.no_model_rules {
            guard::model::without_rules()
        } else {
            guard::model::settings(&guard::Context::from_spec(spec))
        };
        argv.extend(["--settings".to_string(), settings.to_string()]);
        argv.extend(["--json-schema".to_string(), RESULT_SCHEMA.to_string()]);
        if let Some(model) = &order.model {
            argv.extend(["--model".to_string(), model.clone()]);
        }
        // 新對話用自己給的編號（工人先記下才知道要接回哪一段）；接回用 --resume。兩個不會同時出現。
        match talk {
            Talk::New(id) => argv.extend(["--session-id".to_string(), id.clone()]),
            Talk::Resume(id) => argv.extend(["--resume".to_string(), id.clone()]),
        }
        Ok(argv)
    }

    /// `uuid` 是官方 stream-json 輸入准帶的欄位；加了 `--replay-user-messages` 後讀到這句會原樣回報同一個 uuid。
    fn prompt_line(&self, text: &str, id: &str) -> String {
        json!({"type": "user", "message": {"role": "user", "content": [{"type": "text", "text": text}]}, "uuid": id})
            .to_string()
    }

    fn hello(&self, order: &Order) -> Option<String> {
        #[cfg(debug_assertions)]
        if order.ai.guard.as_ref().and_then(|g| g.fault) == Some(guard::Fault::NoHello) {
            return None;
        }
        order.ai.guard.as_ref().map(|_| HELLO.to_string())
    }

    /// 不准：`permissionDecision` 寫 deny、原因是給 AI 的那一句；准：回空的（不表態，交給 Claude Code 自己再判）。
    fn answer_line(&self, id: &str, verdict: &guard::Verdict) -> String {
        let response = match verdict {
            guard::Verdict::Deny { rule, why, .. } => json!({"hookSpecificOutput": {
                "hookEventName": "PreToolUse",
                "permissionDecision": "deny",
                "permissionDecisionReason": guard::deny_text(rule, why),
            }}),
            guard::Verdict::Pass => json!({}),
        };
        json!({"type": "control_response", "response": {"subtype": "success", "request_id": id, "response": response}})
            .to_string()
    }

    fn error_line(&self, id: &str, why: &str) -> String {
        json!({"type": "control_response", "response": {"subtype": "error", "request_id": id, "error": why}})
            .to_string()
    }

    /// 結果行 `permission_denials` 每一筆（工具名、參數、`tool_use_id`）。逾時擋下的不在裡面（實測），由我們自己的紀錄補。
    fn denied(&self, text: &str) -> Vec<guard::Ask> {
        let Ok(value) = serde_json::from_str::<Value>(text.trim_end_matches(['\n', '\r'])) else {
            return Vec::new();
        };
        if value.get("type").and_then(Value::as_str) != Some("result") {
            return Vec::new();
        }
        let list = value.get("permission_denials").and_then(Value::as_array);
        list.into_iter()
            .flatten()
            .map(|d| guard::Ask {
                tool: str_of(d, "tool_name")
                    .unwrap_or("（沒寫工具名）")
                    .to_string(),
                input: d.get("tool_input").cloned().unwrap_or(Value::Null),
                agent: str_of(d, "agent_id").map(str::to_string),
                cwd: std::path::PathBuf::new(),
                tool_use_id: str_of(d, "tool_use_id").unwrap_or("").to_string(),
            })
            .collect()
    }

    /// 由上往下，先符合的算。這個函式只有兩種副作用，都是在錯誤輸出印一行（工人的錯誤輸出進系統紀錄，
    /// `journalctl --user -u <單位>` 查得到）：開場那行用的不是訂閱登入時、結果行有被擋下的動作時。
    fn classify(&self, text: &str) -> Line {
        let text = text.trim_end_matches(['\n', '\r']);
        let Ok(value) = serde_json::from_str::<Value>(text) else {
            return Line::Output;
        };
        let field = |name: &str| value.get(name).and_then(Value::as_str);
        match field("type") {
            Some("keep_alive") => Line::KeepAlive,
            Some("system") if field("subtype") == Some("init") => match field("session_id") {
                Some(id) if !id.is_empty() => {
                    warn_api_key(field("apiKeySource"));
                    Line::Session(id.to_string())
                }
                _ => Line::Output,
            },
            Some("system") if field("subtype") == Some("permission_denied") => denied_now(&value),
            Some("system")
                if field("subtype") == Some("task_started")
                    && field("task_type") == Some("local_agent") =>
            {
                Line::HelperStarted(field("tool_use_id").unwrap_or("").to_string())
            }
            Some("system") if field("subtype") == Some("task_notification") => {
                let used = |name: &str| value.pointer(name).and_then(Value::as_u64);
                Line::HelperEnded {
                    id: field("tool_use_id").unwrap_or("").to_string(),
                    status: field("status").map(str::to_string),
                    tools: used("/usage/tool_uses"),
                    ms: used("/usage/duration_ms"),
                    // 做完了但主 AI 什麼都沒收到的，Claude Code 寫 `withheld`。
                    reported: match field("handback") {
                        Some("send") => Some(true),
                        Some("withheld") => Some(false),
                        _ => None,
                    },
                }
            }
            // 讀到我們送的一句（題目或插話）。工具結果也是 `user` 那種行，但沒有 `isReplay`。
            Some("user") if value.get("isReplay").and_then(Value::as_bool) == Some(true) => {
                match field("uuid") {
                    Some(id) if !id.is_empty() => Line::Heard(id.to_string()),
                    _ => Line::Output,
                }
            }
            // 小幫手說的話、用的工具、收到的結果都帶這一欄：不是主 AI 說的，不進「AI 說的話」。
            Some("assistant" | "user") if field("parent_tool_use_id").is_some() => Line::Output,
            Some("user") => tools_done(&value),
            Some("assistant") => said(&value),
            Some("control_response") => hello_reply(&value),
            Some("control_request") => ask_of(&value),
            Some("result") => {
                let denied = denials(&value);
                if !denied.is_empty() {
                    note(&format!(
                        "Claude Code：被擋的動作 {} 個（{}）",
                        denied.len(),
                        denied.join("、")
                    ));
                }
                classify_result(&value, denied.len())
            }
            _ => Line::Output,
        }
    }

    fn killed(&self, status: ExitStatus) -> bool {
        status.signal().is_some() || status.code() == Some(EXIT_SIGTERM)
    }

    /// 讀帳號用 Claude Code 公開的子指令（`claude auth status --help` 查得到），不讀它自己的設定檔（沒公開，升版可能改）。
    /// 2026-12-15 用 2.1.347 實測 0.05 秒、不連網；沒登入時結束碼 1、照樣印 JSON（tests/fixtures/claude/auth-status*.json）。
    fn account_argv(&self, ai: &Launch) -> Option<Vec<String>> {
        let program = ai.argv.first()?;
        Some(vec![
            program.clone(),
            "auth".to_string(),
            "status".to_string(),
            "--json".to_string(),
        ])
    }

    /// `loggedIn` 是真、`email` 是不空的字串才算讀到；其餘（沒登入、不是 JSON、欄位改名）一律讀不到。
    /// 不看結束碼：讀得懂的 JSON 本身就說了有沒有登入。
    fn account_from(&self, stdout: &str) -> Option<String> {
        let value: Value = serde_json::from_str(stdout.trim()).ok()?;
        if value.get("loggedIn").and_then(Value::as_bool) != Some(true) {
            return None;
        }
        value
            .get("email")
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|e| !e.is_empty())
            .map(str::to_string)
    }

    /// 開場那行抄登入方式與模型；對話快滿整理過一次記一筆；額度事件一律抄一份 `Quota`，最上層被拒時另外抄狀態（`claude-check` 用）；
    /// 結果行是 Claude Code 自己回報出錯時照抄原值（`AiError`；怎樣算出錯看 `claude_error`，請 AI 改表改到放棄那種也抄），
    /// 狀態碼又是 429 時另記一筆撞額度；助手訊息寫了用量上限也記一筆撞額度（`usage_limit`）。
    fn notes(&self, text: &str) -> Vec<Note> {
        let Ok(value) = serde_json::from_str::<Value>(text.trim_end_matches(['\n', '\r'])) else {
            return Vec::new();
        };
        let field = |v: &Value, name: &str| v.get(name).and_then(Value::as_str).map(str::to_string);
        match field(&value, "type").as_deref() {
            Some("system") if field(&value, "subtype").as_deref() == Some("init") => {
                let model = field(&value, "model").and_then(|m| model_name(&m));
                (field(&value, "apiKeySource")
                    .map(Note::ApiKeySource)
                    .into_iter())
                .chain(model.map(Note::Model))
                .collect()
            }
            // 2026-12-15 用 2.1.347 錄到的那行（tests/fixtures/claude/compact-boundary.jsonl）。
            Some("system") if field(&value, "subtype").as_deref() == Some("compact_boundary") => {
                vec![Note::Compacted]
            }
            Some("rate_limit_event") => {
                let Some(quota) = value
                    .get("rate_limit_info")
                    .and_then(|i| read_quota(i, text))
                else {
                    return Vec::new();
                };
                let mut out = Vec::new();
                // `allowed_warning` 也不抄：`claude-check` 只在乎真的被拒（跟改前一樣只看最上層）。
                if quota.status != "allowed" && quota.status != "allowed_warning" {
                    out.push(Note::RateLimited(quota.status.clone()));
                }
                out.push(Note::Quota(quota));
                out
            }
            Some("result") if claude_error(&value) => {
                // 錄到的真實結果行這一欄都是整數；字串、小數抄成沒有，`claude-check` 就把那次算沒過（寧嚴不寬）。
                let status = value.get("api_error_status").and_then(Value::as_i64);
                let mut out = vec![Note::AiError(AiError {
                    subtype: field(&value, "subtype"),
                    api_error_status: status,
                    startup_failure_reason: field(&value, "startup_failure_reason"),
                    rate_limit: None,
                    // 模型判斷沒開著的不抄這一欄，就不會被當成斷線（`AiError::outage`）：沒人判動作時不能再叫 AI。
                    terminal_reason: field(&value, "terminal_reason")
                        .filter(|_| never_checked(&value).is_none()),
                    api_error: field(&value, "api_error"),
                })];
                if status == Some(429) {
                    out.push(Note::QuotaRefused {
                        raw: head(text.trim_end()),
                        resets_at: None,
                    });
                }
                out
            }
            Some("assistant") => usage_limit(&value, text).into_iter().collect(),
            _ => Vec::new(),
        }
    }
}

/// 模型名最多留幾個字：正常的不到 40 字，只防哪天塞了一大段進來。
const MODEL_CHARS: usize = 100;

/// 開場那行的模型：去頭尾空白、只取第一行、截長。空的當沒寫。
/// 2026-12-22 用 2.1.354 實測：`--model opus` 寫的是 `claude-opus-5-6`，是真正的版本、不是簡稱。
fn model_name(raw: &str) -> Option<String> {
    let line = raw.trim().lines().next().unwrap_or_default().trim_end();
    (!line.is_empty()).then(|| super::chat::cut(line, MODEL_CHARS))
}

fn str_of<'a>(v: &'a Value, name: &str) -> Option<&'a str> {
    v.get(name).and_then(Value::as_str)
}

/// `HELLO` 的回應。要 `hook_on_failure_supported`（認得「出錯就擋」）與 `hooks_applied`（這次送的註冊真的掛上；
/// 掛不上就不會有任何詢問，等於出錯放行）兩個都是 true 才算確認。別的 `request_id` 的回應當一般輸出。
fn hello_reply(value: &Value) -> Line {
    let Some(r) = value.get("response") else {
        return Line::Output;
    };
    if str_of(r, "request_id") != Some(HELLO_ID) {
        return Line::Output;
    }
    if str_of(r, "subtype") != Some("success") {
        let why = str_of(r, "error").unwrap_or("（沒寫原因）");
        return Line::Hello(Err(format!("Claude Code 回錯：{why}")));
    }
    let yes = |name: &str| {
        r.pointer(&format!("/response/{name}"))
            .and_then(Value::as_bool)
            == Some(true)
    };
    let missing: Vec<&str> = ["hook_on_failure_supported", "hooks_applied"]
        .into_iter()
        .filter(|n| !yes(n))
        .collect();
    if missing.is_empty() {
        Line::Hello(Ok(()))
    } else {
        Line::Hello(Err(format!("回應裡 {} 不是 true", missing.join("、"))))
    }
}

/// Claude Code 問的一次（`hook_callback`、`PreToolUse`、有工具名）組成 `Ask`；其他詢問算不認得（回錯）。
/// 沒有 `request_id` 的回不了，當一般輸出（Claude Code 等到時限、照「出錯就擋」）。
/// 2026-12-21 用 2.1.353 錄到的長相：`request` 有 `subtype`、`callback_id`、`tool_use_id`、`input`；
/// `input` 有 `hook_event_name`、`tool_name`、`tool_input`、`cwd`、`permission_mode`，子代理裡的另有 `agent_id`。
/// 模型判斷有沒有開著只看這裡的 `permission_mode`：開場那行在 auto 被關掉時照樣寫 `auto`（2026-12-22 實測），不可靠；
/// AI 做任何事都要先問，看這一處就夠。沒帶這一欄當成沒開著。
fn ask_of(value: &Value) -> Line {
    let Some(id) = str_of(value, "request_id") else {
        return Line::Output;
    };
    let id = id.to_string();
    let req = value.get("request");
    let input = req.and_then(|r| r.get("input"));
    let field = |name: &str| input.and_then(|i| str_of(i, name));
    let hook = req.and_then(|r| str_of(r, "subtype")) == Some("hook_callback")
        && field("hook_event_name") == Some("PreToolUse");
    match (hook, field("tool_name")) {
        (true, Some(tool)) => Line::Ask {
            ask: guard::Ask {
                tool: tool.to_string(),
                input: input
                    .and_then(|i| i.get("tool_input"))
                    .cloned()
                    .unwrap_or(Value::Null),
                agent: field("agent_id").map(str::to_string),
                cwd: std::path::PathBuf::from(field("cwd").unwrap_or("")),
                tool_use_id: req
                    .and_then(|r| str_of(r, "tool_use_id"))
                    .or(field("tool_use_id"))
                    .unwrap_or("")
                    .to_string(),
            },
            id,
            off: match field("permission_mode") {
                Some(guard::model::MODE) => None,
                Some(other) if !other.trim().is_empty() => Some(other.to_string()),
                _ => Some("沒寫".to_string()),
            },
        },
        _ => Line::Unknown { id },
    }
}

/// 模型真的判了不准時，`message` 的開頭。沒給判決（逾時、連不上）的是別的句子，但 `decision_reason_type` 一樣是 `classifier`，
/// 所以看這句、不看類別（2026-12-22 比對：真擋 112 筆全中、沒給判決 62 筆全不中）。Claude Code 改了這句只是紀錄少標是誰擋的，擋照擋。
const MODEL_DENIED: &str =
    "Permission for this action was denied by the Claude Code auto mode classifier";

/// Claude Code 自己擋下的當場印的那一行。
fn denied_now(value: &Value) -> Line {
    let text = |name: &str| str_of(value, name).unwrap_or("").to_string();
    let message = text("message");
    let model = message.starts_with(MODEL_DENIED);
    Line::Denied {
        id: text("tool_use_id"),
        tool: text("tool_name"),
        by: model.then(|| guard::BY_AUTO_MODE.to_string()),
        // 模型擋的 `message` 後面跟著一大段給 AI 的指示，原因看 `decision_reason`；其他的 `message` 比較具體。缺一個就用另一個。
        why: match (model, text("decision_reason")) {
            (true, reason) if !reason.trim().is_empty() => reason,
            (_, reason) if message.trim().is_empty() && reason.trim().is_empty() => {
                "（沒寫原因）".to_string()
            }
            (false, reason) if message.trim().is_empty() => reason,
            _ => message,
        },
    }
}

/// 主 AI 收到的工具結果。2026-12-27 用 2.1.358 錄到的長相：`message.content` 是一串
/// `{"type":"tool_result","tool_use_id":…,"is_error":…}`，派小幫手的那次另有最上層的 `tool_use_result.status`
/// （做完是 `completed`、丟到背景是 `async_launched`）。沒有工具結果的算一般輸出。
fn tools_done(value: &Value) -> Line {
    let status = value
        .pointer("/tool_use_result/status")
        .and_then(Value::as_str);
    let backs: Vec<ToolBack> = value
        .pointer("/message/content")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter(|b| str_of(b, "type") == Some("tool_result"))
        .map(|b| ToolBack {
            id: str_of(b, "tool_use_id").unwrap_or("").to_string(),
            is_error: b.get("is_error").and_then(Value::as_bool) == Some(true),
            status: status.map(str::to_string),
            content: b.get("content").cloned().unwrap_or(Value::Null),
        })
        .collect();
    if backs.is_empty() {
        return Line::Output;
    }
    Line::ToolDone(backs)
}

/// 助手那一行：文字段接起來是 AI 說的話；工具呼叫帶的 `description`（Bash 有）當「在做什麼」的備用。
/// 工具呼叫另外帶出編號、工具名、參數（`calls`，給工人數重複）。三樣都沒有（只有思考）算一般輸出。2026-12-18 用 2.1.352 錄到的長相：
/// `message.content` 是一串 `{"type":"text","text":…}`、`{"type":"tool_use","input":{"description":…}}`、`{"type":"thinking",…}`。
fn said(value: &Value) -> Line {
    let blocks = value
        .pointer("/message/content")
        .and_then(Value::as_array)
        .map(Vec::as_slice)
        .unwrap_or_default();
    let kind = |b: &Value| b.get("type").and_then(Value::as_str).map(str::to_string);
    let text: Vec<&str> = blocks
        .iter()
        .filter(|b| kind(b).as_deref() == Some("text"))
        .filter_map(|b| b.get("text").and_then(Value::as_str))
        .filter(|t| !t.trim().is_empty())
        .collect();
    let doing = blocks
        .iter()
        .filter(|b| kind(b).as_deref() == Some("tool_use"))
        .filter_map(|b| b.pointer("/input/description").and_then(Value::as_str))
        .rfind(|d| !d.trim().is_empty())
        .map(str::to_string);
    // 工人數「同一個動作同樣的結果出現幾次」用（`repeat.rs`）；沒有編號的配不到結果，不收。
    let calls: Vec<Call> = blocks
        .iter()
        .filter(|b| kind(b).as_deref() == Some("tool_use"))
        .filter_map(|b| {
            Some(Call {
                id: str_of(b, "id").filter(|i| !i.is_empty())?.to_string(),
                tool: str_of(b, "name").unwrap_or("").to_string(),
                input: b.get("input").cloned().unwrap_or(Value::Null),
            })
        })
        .collect();
    if text.is_empty() && doing.is_none() && calls.is_empty() {
        return Line::Output;
    }
    Line::Said {
        text: text.join("\n\n"),
        doing,
        calls,
    }
}

/// 讀額度事件的 `rate_limit_info`：最上層狀態（不是字串就讀不懂、回空的）、重算時間、`unifiedWindows` 每一段。
/// 某一段形狀不對（用量不是數字）就略過那一段，不當成整行讀不懂；沒有那一段（例如沒有 5 小時）也一樣，不算出錯。
fn read_quota(info: &Value, raw: &str) -> Option<Quota> {
    let status = info.get("status").and_then(Value::as_str)?.to_string();
    let mut windows = std::collections::BTreeMap::new();
    if let Some(list) = info.get("unifiedWindows").and_then(Value::as_object) {
        for (name, w) in list {
            let Some(used) = w.get("utilization").and_then(Value::as_f64) else {
                continue;
            };
            windows.insert(
                name.clone(),
                QuotaWindow {
                    used: percent(used),
                    resets_at: w.get("resetsAt").and_then(seconds),
                    status: w.get("status").and_then(Value::as_str).map(str::to_string),
                },
            );
        }
    }
    Some(Quota {
        status,
        resets_at: info.get("resetsAt").and_then(seconds),
        limit: (info.get("rateLimitType").and_then(Value::as_str)).map(str::to_string),
        windows,
        raw: head(raw.trim_end()),
    })
}

/// 助手訊息寫了用量上限（2026-10 在一般對話紀錄錄到的樣子：`error` 是 `rate_limit`、或 `apiError` 是 `usage_limit_reached`，
/// 後者另附 `apiErrorParams.rate_limit_info.resetsAt`）。`-p` 模式真撞時長什麼樣還沒錄到，兩個欄位名都認。
fn usage_limit(value: &Value, raw: &str) -> Option<Note> {
    let field = |name: &str| value.get(name).and_then(Value::as_str);
    if field("error") != Some("rate_limit") && field("apiError") != Some("usage_limit_reached") {
        return None;
    }
    let resets_at = value
        .pointer("/apiErrorParams/rate_limit_info/resetsAt")
        .and_then(seconds);
    Some(Note::QuotaRefused {
        raw: head(raw.trim_end()),
        resets_at,
    })
}

/// Claude Code 給的 0～1（可能超過 1）換成百分比，四捨五入；負的、不是數字的當 0。
fn percent(fraction: f64) -> u32 {
    let p = (fraction * 100.0).round();
    if p.is_finite() && p > 0.0 {
        // 上限防呆：比 u32 大的當 u32 的最大值。
        if p >= f64::from(u32::MAX) {
            u32::MAX
        } else {
            p as u32
        }
    } else {
        0
    }
}

/// 從 1970 起算的秒（整數或小數）換成毫秒；不是數字、負的回空的。
fn seconds(v: &Value) -> Option<Millis> {
    let s = v.as_f64()?;
    if !s.is_finite() || s < 0.0 {
        return None;
    }
    Some((s * 1000.0).round() as Millis)
}

/// 結果行是不是 Claude Code 自己回報出錯：有 `startup_failure_reason`、`is_error` 是真、或 `subtype` 不是 `success`。
/// `classify_result` 與 `notes` 都照這一個判斷，不會一邊算出錯、一邊不抄原值；只有 `GAVE_UP_FORM` 那種兩邊不同：
/// 原值照抄（給人查），判讀算讀不懂、請 AI 重交。
fn claude_error(value: &Value) -> bool {
    let field = |name: &str| value.get(name).and_then(Value::as_str);
    field("startup_failure_reason").is_some()
        || value.get("is_error").and_then(Value::as_bool) == Some(true)
        || field("subtype") != Some("success")
}

/// 結果行怎麼判。「Claude Code 回報出錯」排在「AI 填的過」前面：同一行兩個都有時算沒做完，
/// 對調的話 tests/worker_claude.rs「出錯但表格填過」那列會紅。
/// `startup_failure_reason`、`is_error` 的型別不對（不是字串、不是布林）時照「沒有」往下判：錄到的真實行型別都對，
/// 不為沒見過的長相猜意思；`subtype` 不是 `success` 那一步還是會擋下大部分出錯。
/// 例外：Claude Code 請 AI 改表改到放棄（`GAVE_UP_FORM`）也標成出錯，但那是 AI 填錯，算讀不懂、請它重交。
/// 「模型判斷沒開著」排在它前面：沒人判動作時不能再叫 AI。
fn classify_result(value: &Value, denied: usize) -> Line {
    let field = |name: &str| value.get(name).and_then(Value::as_str);
    if let Some(why) = field("startup_failure_reason") {
        let reason = if why == RESUME_MISSING {
            let id = field("session_id").unwrap_or("（沒寫）");
            format!("接不回原本的對話（Claude Code 找不到 {id}）")
        } else {
            format!("Claude Code 起不來：{why}")
        };
        return broken(reason);
    }
    let gave_up_form = field("subtype") == Some(GAVE_UP_FORM);
    if claude_error(value) && !gave_up_form {
        let show = |name: &str| match value.get(name) {
            None | Some(Value::Null) => "（沒寫）".to_string(),
            Some(Value::String(s)) => s.clone(),
            Some(other) => other.to_string(),
        };
        let reason = format!(
            "Claude Code 回報出錯：subtype={}、api_error_status={}、terminal_reason={}、api_error={}；被擋的動作 {denied} 個",
            show("subtype"),
            show("api_error_status"),
            show("terminal_reason"),
            show("api_error"),
        );
        return broken(reason);
    }
    if let Some(why) = never_checked(value) {
        return broken(guard::model::off_text(&why));
    }
    let form = value.get("structured_output").filter(|f| !f.is_null());
    // 每一欄各自讀：讀得懂的留著，不合格的逐條寫進 `bad`。
    let (said, mut bad) = FormSaid::read(form);
    let unread = bad.len();
    let files = files_said(form, &mut bad);
    let crit = criteria_said(form, &mut bad);
    let children = children(form, &mut bad);
    let passed = match form.and_then(|f| f.get("outcome")).and_then(Value::as_str) {
        _ if gave_up_form => {
            bad = gave_up_problems(value);
            None
        }
        // 說不過時有交就記（給人查），沒交或形狀不對不算錯：不過本來就照步驟表走、不對清單。
        Some("failed") => {
            let reason = form
                .and_then(|f| f.get("reason"))
                .and_then(Value::as_str)
                .filter(|r| !r.trim().is_empty())
                .unwrap_or("（AI 沒寫原因）")
                .to_string();
            return Line::Result(Outcome::Failed { reason }, files, crit, Box::new(said));
        }
        // 說過卻沒交「做了什麼、改了哪些檔」、或哪一欄形狀不對：算讀不懂，不會被當成過。
        // 改成沒交也算過的話 tests/worker_claude.rs「缺 did／缺 files」那幾列會紅。
        Some("passed") => {
            if form.is_some_and(|f| f.get("did").is_none() && f.get("files").is_none()) {
                bad.push("did 與 files 沒填".to_string());
            }
            Some(Outcome::Passed { children })
        }
        // AI 停下來問你：題目照交的原樣帶給控制程式（在 `said` 那份），能當場答的程式答掉、接著叫 AI，其他停著等你答（不算沒做完）。
        // 沒有題目、或題目缺東西（選項少於兩個、預設不在選項裡…）算讀不懂。這時其他欄本來就不用交，壞了不管。
        Some("asking") => {
            bad.truncate(unread);
            if bad.is_empty() && said.questions.is_empty() {
                bad.push("outcome 是 asking，questions 卻沒有題目".to_string());
            }
            if bad.is_empty() {
                return Line::Result(
                    Outcome::Asking,
                    files,
                    CriteriaSaid::default(),
                    Box::new(said),
                );
            }
            None
        }
        other => {
            bad.push(match (form, other) {
                (None, _) => "沒有交結果表".to_string(),
                (Some(_), None) => "outcome 沒填".to_string(),
                (Some(_), Some(o)) => {
                    format!("outcome 是 {o}，要是 passed、failed、asking 其中一個")
                }
            });
            None
        }
    };
    match passed {
        Some(outcome) if bad.is_empty() => Line::Result(outcome, files, crit, Box::new(said)),
        _ => Line::BadResult(Box::new(BadForm::new(bad, files, crit, said))),
    }
}

/// AI 填的表一直不合格式，Claude Code 自己請它改了幾次之後放棄（2026-12-24 用 2.1.358 接本機假伺服器錄到，問到第 5 次）。
const GAVE_UP_FORM: &str = "error_max_structured_output_retries";

/// 放棄時 `errors` 寫哪一格不對，照原句；沒寫就說放棄了。
fn gave_up_problems(value: &Value) -> Vec<String> {
    let errors: Vec<String> = (value.get("errors").and_then(Value::as_array))
        .into_iter()
        .flatten()
        .filter_map(Value::as_str)
        .filter(|e| !e.trim().is_empty())
        .map(str::to_string)
        .collect();
    if errors.is_empty() {
        return vec!["結果表填了幾次都不合格式".to_string()];
    }
    errors
}

/// 結果行說「整場都沒檢查」時的原值。被擋的每一筆可能帶 `auto_mode_unchecked`：`no_verdict` 是那一次模型沒回，只有那個動作不做，
/// 整件照算；其他值（`no_check_in_session`、`nobody_to_ask`、以後新加的）一律當成模型判斷沒開著。
/// 要自己看：`guard::model::UNCHECKED_IS_NOT_AN_ERROR` 讓這幾種都不標成出錯。
fn never_checked(value: &Value) -> Option<String> {
    value
        .get("permission_denials")?
        .as_array()?
        .iter()
        .filter_map(|d| d.get("auto_mode_unchecked"))
        .find(|v| !v.is_null() && v.as_str() != Some("no_verdict"))
        .map(|v| match v.as_str() {
            Some(s) if s.trim().is_empty() => "沒寫".to_string(),
            Some(s) => s.to_string(),
            None => v.to_string(),
        })
}

/// Claude Code 自己回報出錯：沒做完，什麼都沒交。
fn broken(reason: String) -> Line {
    Line::Result(
        Outcome::Broken { reason },
        None,
        CriteriaSaid::default(),
        Box::default(),
    )
}

/// 表格裡的子工作清單：沒填是 `None`；每筆缺 `facts` 當空的；形狀不對的寫進 `bad`、整份不收。
fn children(form: Option<&Value>, bad: &mut Vec<String>) -> Option<Vec<ChildSpec>> {
    // 表格准 AI 不填 `facts`，子工作清單的型別要有：補成空的再照那個型別讀（多出欄位、型別不對都讀不懂）。
    let mut list = form?.get("children")?.clone();
    for (item, k) in list.as_array_mut().into_iter().flatten().zip(1..) {
        let Some(item) = item.as_object_mut() else {
            bad.push(format!("children 第 {k} 筆的格式不對：要是物件"));
            return None;
        };
        item.entry("facts").or_insert_with(|| json!({}));
    }
    all_rows("children", Some(&list), bad)
}

/// 每一筆都讀得懂才收；沒填、有一筆壞都是 `None`（壞的寫進 `bad`）。
fn all_rows<T: serde::de::DeserializeOwned>(
    key: &str,
    list: Option<&Value>,
    bad: &mut Vec<String>,
) -> Option<Vec<T>> {
    let before = bad.len();
    let rows = good_rows(key, Some(list?), bad);
    (bad.len() == before).then(|| rows.into_iter().map(|(_, row)| row).collect())
}

/// 表格裡的「做了什麼、改了哪些檔」：`did` 與 `files` 都沒填是 `None`；只填一個、型別不對、`change` 不是三種之一的
/// 寫進 `bad`、整份不收。
fn files_said(form: Option<&Value>, bad: &mut Vec<String>) -> Option<FilesSaid> {
    let form = form?;
    let (did, files) = (form.get("did"), form.get("files"));
    if did.is_none() && files.is_none() {
        return None;
    }
    let before = bad.len();
    let text = did.and_then(Value::as_str);
    if text.is_none() {
        bad.push("did 沒填或不是文字".to_string());
    }
    if files.is_none() {
        bad.push("files 沒填（沒有改檔就交空清單）".to_string());
    }
    let rows: Option<Vec<SaidFile>> = all_rows("files", files, bad);
    let bulk: Option<Vec<String>> = all_rows("bulk_dirs", form.get("bulk_dirs"), bad);
    if bad.len() > before {
        return None;
    }
    Some(FilesSaid {
        did: text?.to_string(),
        files: rows?,
        bulk_dirs: bulk.unwrap_or_default(),
    })
}

/// 表格裡的完成條件與逐條結果：沒填的是空的；形狀不對（不是字串陣列、`verdict` 不是三個值之一）的寫進 `bad`、那一欄不收。
fn criteria_said(form: Option<&Value>, bad: &mut Vec<String>) -> CriteriaSaid {
    let get = |key: &str| form.and_then(|f| f.get(key));
    CriteriaSaid {
        criteria: all_rows("criteria", get("criteria"), bad),
        check: all_rows::<SaidCheck>("criteria_check", get("criteria_check"), bad),
    }
}

/// 結果行裡被擋下的動作，每個寫工具名。
fn denials(value: &Value) -> Vec<String> {
    value
        .get("permission_denials")
        .and_then(Value::as_array)
        .map(|list| {
            list.iter()
                .map(|d| {
                    d.get("tool_name")
                        .and_then(Value::as_str)
                        .unwrap_or("（沒寫工具名）")
                        .to_string()
                })
                .collect()
        })
        .unwrap_or_default()
}

/// 開場那行寫的登入方式不是訂閱（`none`）時印一行：控制程式已經從 AI 的環境拿掉金鑰，還是用了金鑰代表環境有漏。
/// 這裡只留紀錄、不擋（「環境裡沒有任何金鑰」由整體設計第 2 關正式驗）。
fn warn_api_key(source: Option<&str>) {
    if let Some(source) = source
        && source != "none"
    {
        note(&format!(
            "Claude Code：用的不是訂閱登入（apiKeySource={source}）"
        ));
    }
}

fn note(text: &str) {
    let _ = writeln!(std::io::stderr(), "{text}");
}
