//! 好幾個地方要用同一組字的代號清單：AI 的交件表格、步驟表、資料檔、網頁格式各有一份長相，字都從這裡來。
//!
//! 資料檔對會再長的這幾種不寫 `CHECK`（多一種就要整張表重建），所以寫資料檔的程式寫之前要先問這裡；
//! 交件表格、步驟表、資料檔、網頁格式裡寫的字由各自的測試對回這一份（`worker_claude`、`table_problems`、
//! `store_stage_four`、`web_format`），多一個、少一個都會紅。
//! 保護不到：之後寫資料檔的程式忘了先問這裡，要靠那條線的程式審查。

/// AI 交的整份文字有哪幾種（`texts.kind`）：方向確認、計畫、審查、PR 說明、交接、看法。
pub const TEXT_KINDS: &[&str] = &["direction", "plan", "review", "pr", "handoff", TAKE];

/// 程式算的「這件改到 `.github/` 的哪些、改了什麼」（JSON），跟文字放同一張表（`texts.kind`）。
/// 不放進 `TEXT_KINDS`：放進去步驟表就能叫 AI 交這一種，卡上「程式算的改動」會變成 AI 寫的。
pub const CI_FILES: &str = "ci_files";

/// 程式從 GitHub 抄來的、沒過的檢查的紀錄（JSON，`foreman` 的 `ci_log::RedLog`），跟文字放同一張表（`texts.kind`）。
/// 只給 AI 的題目用：不放進 `TEXT_KINDS`，網頁與「這次執行交了什麼」都不列它。
pub const CI_LOG: &str = "ci_log";

/// 標了「懂透」的工作，審程式的 AI 說「過」時多交的那份白話講解，跟文字放同一張表（`texts.kind`）。
/// 不放進 `TEXT_KINDS`，理由同 `CI_FILES`：放進去步驟表就能叫別格交它。要不要交由程式決定（派工單的 `explain`）。
pub const EXPLAIN: &str = "explain";

/// 討論的 AI 交看法時一起交的一句結論與要使用者決定的題（JSON，`foreman` 的 `store/opinion.rs`），跟文字放同一張表（`texts.kind`）。
/// 不放進 `TEXT_KINDS`，理由同 `EXPLAIN`：要不要交由程式決定（派工單的 `opinion`），不靠步驟表的 `gives`。
pub const OPINION: &str = "opinion";

/// 一句結論最多幾個字（去掉頭尾空白後算）。交件表格的說明寫同一個數，`worker_claude` 對。
/// 為什麼是 60：面板上結論是一行標題，桌機寬度一行放得下、手機折兩行內，一眼讀完；
/// 什麼時候可以放寬：實際交的結論常被這條擋下、補一輪又濃縮不進去時再調高。
pub const OPINION_LINE_MAX: usize = 60;

/// 一版看法最多問幾題。為什麼是 3：題目只放要他拍板的，一次太多他會全部照建議或整批不回；
/// 還有要決定的下一版再問。什麼時候可以放寬：他常回「還有別的要問」、或同一件談很多版才問完時。
pub const OPINION_QUESTIONS_MAX: usize = 3;

/// 一題最少幾個選項：少於 2 個就沒有要選的，不該列成題。
pub const OPINION_OPTIONS_MIN: usize = 2;

/// 一題最多幾個選項。為什麼是 4：面板每個選項一列、附選了會怎樣，再多一題就佔掉整個畫面；
/// 什麼時候可以放寬：實際常有題被這條擋下、拆不成兩題時。
pub const OPINION_OPTIONS_MAX: usize = 4;

/// 示意圖不是文字（交的是圖檔），步驟表 `gives` 寫這個字。
pub const MOCKUP: &str = "mockup";

/// 改完的畫面（截圖）也是圖檔，步驟表 `gives` 寫這個字（格式 9 起）。跟示意圖走同一個交件欄位 `mockups`，所以同一格不能兩個都交。
/// 資料檔 `mockups.kind` 也是這兩個字。
pub const SHOTS: &str = "shots";

/// 寫計畫交的那一種。
pub const PLAN: &str = "plan";

/// 審查（審計畫、審程式）交的那一種。
pub const REVIEW: &str = "review";

/// 實作交的那一種（PR 說明）。
pub const PR: &str = "pr";

/// 交接交的那一種。
pub const HANDOFF: &str = "handoff";
/// `gives` 裡代表看法（回給使用者的那段話）的那個字（步驟表格式 11 起；`TEXT_KINDS` 其中一個）。討論的回覆、
/// 量測與寫文件的說明都用它；存的時候對話那邊也留一列（`foreman` 的 `store/apply.rs`）。
pub const TAKE: &str = "take";

/// 交這幾種東西的是不是審查或拍改完的畫面的格子。這兩種 AI 不改程式，所以使用者在〔對話〕說的話不送給它：
/// 送了就算讀到，之後沒有人照做（審查的只列給它看）。沒寫交什麼的（舊的步驟表）算會動手，照收。
/// 步驟表把審查的格子寫成不交 `review` 時這裡認不出來，靠程式審查。
pub fn reviews(gives: &[String]) -> bool {
    gives.iter().any(|g| g == REVIEW || g == SHOTS)
}

/// 剩下的事也不是文字（一件件的清單，沒有就是空的），步驟表 `gives` 寫這個字（格式 7 起）。
pub const LEFTOVERS: &str = "leftovers";

/// 一件剩下的事是哪一種：AI 做得了、時候沒到、劃掉、要你決定。使用者核可的分法，不會再長。
/// 交件表格、資料檔、程式各有一份，`worker_claude` 比前後兩份，資料檔那份寫錯會存不進去。
pub const LEFTOVER_KINDS: &[&str] = &["ai", "later", "drop", "you"];

/// 劃掉的三種理由：過期、重複、有人在做。
pub const DROP_AS: &[&str] = &["stale", "duplicate", "taken"];

/// 看板上那張說明卡（`lines.name`；值是 `card::Card` 的 JSON 物件）。不放進 `LINES_FOR`：放了的話補過一輪還不合格會算不過，
/// 說明寫壞不該讓做完的成果重做。
pub const CARD: &str = "card";

/// 給人看的短句有哪幾句（`lines.name`）。`did` 是交件表格的「做了什麼」，`deleted_tests` 是刪掉的測試，
/// 其餘是交件表格 `summary` 裡的欄位。
pub const LINE_NAMES: &[&str] = &[
    "asks",
    "want",
    "intended",
    "how",
    "not_doing",
    "review_note",
    "look_first",
    "mockup_first",
    "outcome",
    "changes",
    "checks",
    "delivered",
    "did",
    "deleted_tests",
    CARD,
];

/// 審程式的 AI 答「合併前要不要先給使用者看」的那句短句（`lines.name`），與「不用」的寫法。
/// 〔做到好〕開著時，每一輪審程式都要剛好答這兩個字才自己合（`foreman` 的 `store/grant.rs`）。
/// 審計畫的 AI 答「開工前要不要先給使用者看這份計畫」也交這一句：答的不是剛好這兩個字、或漏答，計畫就標成要使用者本人看（`store/look.rs`）。
/// 不放進 `LINES_FOR`：漏答還會請 AI 補一次，補問容易得到順手的「不用」；漏答就停下給使用者看。
/// 收結果時交 `review`、題目有問的格子才留下這句（`foreman` 的 `worker/watch.rs`）。
pub const LOOK_FIRST: &str = "look_first";
pub const LOOK_FIRST_NO: &str = "不用";

/// 審查的題目問「有沒有把檢查或權限放鬆」時一定有的這幾個字（`tables/prompts/` 三份審查題目的定義段）。
/// 程式靠凍結的題目裡有沒有它，認出這件是不是用新題目審的（`foreman` 的 `store/look.rs` 的 `asked`）：
/// 用新題目審過的，開著〔做到好〕時不再因為改到哪個檔停。改題目時這幾個字要留著，`table_real` 會對。
pub const LOOSENED: &str = "把檢查或權限放鬆";

/// 算不算答了「不用」。剛好 `LOOK_FIRST_NO` 是。`with_tail` 時，`不用：`（全形冒號）開頭、後面有字，
/// 而且那段哪裡都沒寫「放鬆了」「多做了」的也是：新題目叫審的人動到管權限的程式、沒有放鬆時這樣寫。
/// 尾巴裡寫了那兩種（「不用：放鬆了…」「不用：動到…；但放鬆了…」）自相矛盾，當成要停；
/// 只找這兩個完整的寫法，不找「放鬆」兩個字：「沒有放鬆」是題目教的正常答法。「不用，但…」「不用停」都不是。
/// 只有用新題目審過、開著〔做到好〕的才收尾巴（`store/grant.rs`）；其他地方照舊只認剛好兩個字。
pub fn look_no(text: &str, with_tail: bool) -> bool {
    let text = text.trim();
    if text == LOOK_FIRST_NO {
        return true;
    }
    if !with_tail {
        return false;
    }
    let Some(tail) = look_tail(text) else {
        return false;
    };
    let said = tail.trim_start_matches('：').trim();
    !said.is_empty() && !tail.contains("放鬆了") && !tail.contains("多做了")
}

/// `不用：` 後面那段（去掉頭尾空白）；不是這樣開頭的回 `None`。給人看時拿掉前面兩個字用。
pub fn look_tail(text: &str) -> Option<&str> {
    let rest = text.trim().strip_prefix(LOOK_FIRST_NO)?;
    rest.strip_prefix('：').map(str::trim)
}

/// 小修寫「要改什麼」的 AI 答「要不要先畫示意圖」的那句短句：剛好寫 `LOOK_FIRST_NO` 是不用畫，寫別的、漏答都畫
/// （`foreman` 的 `check_words.rs`）。不放進 `LINES_FOR`：一般工作的方向確認也交 `direction`，放了會連它也要交；
/// 補問也容易得到順手的「不用」。題目有問的格子才留下這句（`foreman` 的 `worker/watch.rs`）。
pub const MOCKUP_FIRST: &str = "mockup_first";

/// 交哪種文字，就要一起交哪幾句短句；示意圖與截圖不用。「哪一格交哪幾句」只有這一份：題目照它寫、工人照它查有沒有少交、
/// 核准與合併前照它列該有哪幾句。每個 AI 格另外都存 `did`，有刪測試才存 `deleted_tests`；
/// `asks`（要問你的題）、`checks`（檢查跑了什麼）不是跟著文字交的，不在這裡。
pub const LINES_FOR: &[(&str, &[&str])] = &[
    ("direction", &["want", "how", "not_doing", "outcome"]),
    ("plan", &["intended", "how", "not_doing", "outcome"]),
    ("review", &["review_note"]),
    ("pr", &["changes"]),
    ("handoff", &["delivered"]),
    (TAKE, &[]),
    (MOCKUP, &[]),
    (SHOTS, &[]),
    (LEFTOVERS, &[]),
];

/// 交這幾種文字要一起交的短句，照第一次出現的順序、不重複。
pub fn lines_for<'a>(gives: impl IntoIterator<Item = &'a str>) -> Vec<&'static str> {
    let mut out = Vec::new();
    for kind in gives {
        let lines = LINES_FOR.iter().find(|(k, _)| *k == kind);
        for line in lines.into_iter().flat_map(|(_, l)| l.iter()) {
            if !out.contains(line) {
                out.push(*line);
            }
        }
    }
    out
}

/// 文字種類與短句的中文名（寫進題目與給人看的原因）；不認得的照原字。
pub fn label(code: &str) -> &str {
    match code {
        "direction" => "方向確認",
        "plan" => "計畫",
        "review" => "審查",
        "pr" => "PR 說明",
        "handoff" => "交接",
        EXPLAIN => "講解",
        TAKE => "看法",
        MOCKUP => "示意圖",
        SHOTS => "改完的畫面",
        LEFTOVERS => "剩下的事",
        "asks" => "要問你的",
        "want" => "你要的",
        "intended" => "原本想做",
        "how" => "怎麼做",
        "not_doing" => "不做",
        "review_note" => "審查一句",
        "look_first" => "要不要先給你看",
        "mockup_first" => "要不要先畫示意圖",
        "outcome" => "做完會看到什麼",
        "changes" => "改了什麼",
        "checks" => "檢查跑了什麼",
        "delivered" => "做出了什麼",
        "did" => "做了什麼",
        "deleted_tests" => "刪掉的測試",
        "criteria" => "完成條件",
        CARD => "說明卡",
        other => other,
    }
}

/// 系統提醒從哪來（`alerts.kind`）：Claude Code 升版檢查沒過、換新版沒換成、帳號停了、
/// 等 10 秒的那個選擇最後送不出去（`alerts.subject` 填 `held.slot`；同一題下次送成功、或題目答掉時收掉）、
/// 某一格跑的時候盯著的檔變了（`alerts.subject` 填工作編號；那件離開「停下等你」時收掉）、
/// 步驟表同一個寫法實際用的模型換了一版（按〔全部看過〕收掉）、
/// 檢查之後還原時另存了原本那版的提交（按〔全部看過〕收掉）、
/// 每天的備份沒做成或沒設定放哪（做成就收掉）、
/// 合併後你電腦上那份沒跟著更新（`alerts.subject` 填專案名；更新好了收掉）、
/// 通知送不到 Google Chat（送到了、或不送了就收掉）、
/// 這一版程式附的步驟表跟登記的現行版不同（`alerts.subject` 填哪一種；發布了就收掉）、
/// 大檢查沒過、沒有新結果、或它的定時停了這些（`alerts.subject` 填哪一種；好了就收掉）、
/// 電腦上其他定時工作停了、沒做成（`alerts.subject` 填清單裡的名字，清單自己的事填空字串；好了就收掉）、
/// 這台電腦多了你沒認過的登入鑰匙、開機自動執行（`alerts.subject` 填哪一處；刪掉或認了就收掉）、
/// 同一種看 AI 有沒有卡住的訊號滿 3 件看完都說沒卡住（`alerts.subject` 填訊號種類；按〔全部看過〕收掉）。
pub const ALERT_KINDS: &[&str] = &[
    "claude_check",
    "upgrade",
    "account",
    "held_refused",
    "guard_changed",
    "model",
    "put_back",
    "backup",
    "local_repo",
    "notify",
    "tables",
    "batch",
    "timer",
    "access",
    "stall_fine",
];

/// 額度算哪一段（`account_usage.span`）：5 小時、7 天。
pub const SPANS: &[&str] = &["five_hour", "seven_day"];

/// 使用者現在懂多少（`jobs.know`）：不熟悉、略有了解、熟悉。
pub const KNOW: &[&str] = &["none", "some", "full"];

/// `KNOW` 給人看的字，照同一個順序；跟 `web/js/rows.js`、格式說明的那份由 `web_format` 與 `format-sync` 兩支測試對。
pub const KNOW_NAMES: &[&str] = &["不熟悉", "略有了解", "熟悉"];

/// 使用者要懂到多深（`jobs.depth`）：不需了解、了解重點、能自行修改、完整掌握。
pub const DEPTH: &[&str] = &["skip", "gist", "edit", DEEP];

/// `DEPTH` 給人看的字，照同一個順序；對法同 `KNOW_NAMES`。
pub const DEPTH_NAMES: &[&str] = &["不需了解", "了解重點", "能自行修改", "完整掌握"];

/// `DEPTH` 的代號換成給人看的字；不在清單裡是 `None`。
pub fn depth_name(code: &str) -> Option<&'static str> {
    let at = DEPTH.iter().position(|d| *d == code);
    at.map(|i| DEPTH_NAMES[i])
}

/// 懂透：標了它的工作，審程式過了要附一份講解（`EXPLAIN`）。
pub const DEEP: &str = "deep";

/// 使用者說過的一句分成哪一種（`said_sorted.kind`）：代號, 給人看的字, 什麼樣的話算這一種（寫進審查的題目）。
/// 資料檔的 CHECK 由 `store_migrations` 對，教 AI 分類的例子（`cmd_job/takeover.md`）由 `cli_said` 對，
/// 交件表格的字由 `worker_claude` 對。
pub const SORTS: &[(&str, &str, &str)] = &[
    (
        SETTLED,
        "定了",
        "說好要怎麼做，或說好不做什麼、範圍縮到哪裡",
    ),
    (TALKING, "還在談", "看得出還沒決定、要再想、叫你先別合"),
    (KNOWN, "已經懂", "他說這個已經知道了，不用再解釋"),
    (DEEP, "要講透", "他問這是什麼、為什麼，要跟他講清楚"),
    (DROPPED, "不要了", "上面分好的某一條，他說不要了"),
    (CASUAL, "隨口", "跟這件怎麼做沒關係：招呼、道謝、問進度"),
];
pub const SETTLED: &str = "settled";
/// 還有這一種的工作不能合併。
pub const TALKING: &str = "talking";
pub const KNOWN: &str = "known";
pub const DROPPED: &str = "dropped";
/// 不成一條：沒有編號、沒有白話。
pub const CASUAL: &str = "casual";

/// `SORTS` 給人看的字；不認得的照原字。
pub fn sort_name(kind: &str) -> &str {
    let found = SORTS.iter().find(|(code, ..)| *code == kind);
    found.map_or(kind, |(_, name, _)| name)
}

/// 控制字元、看不見的字元與會改左右方向的字元。
pub fn odd_char(c: char) -> bool {
    c.is_control()
        || matches!(c, '\u{61c}' | '\u{feff}' | '\u{200b}'..='\u{200f}' | '\u{2028}'..='\u{202e}' | '\u{2060}'..='\u{2069}')
        // 軟連字號、零寬連接、空白的諺文與點字：Unicode 不當它們是空白，`trim` 去不掉。
        || matches!(c, '\u{ad}' | '\u{34f}' | '\u{115f}' | '\u{1160}' | '\u{180e}' | '\u{2800}' | '\u{3164}' | '\u{ffa0}')
}

/// 別人寫的字給人看之前（終端機、新首頁的面板）：控制字元（含換行、Esc）與看不見的方向字元換成空白。
pub fn plain(s: &str) -> String {
    let chars: Vec<char> = s.chars().collect();
    let picture = |c: Option<&char>| {
        c.is_some_and(
            |c| matches!(c, '\u{fe0f}' | '\u{2190}'..='\u{2bff}' | '\u{1f000}'..='\u{1faff}'),
        )
    };
    // 兩個圖案中間的 U+200D 是把它們接成一個表情（一家人、職業）用的，留著。
    let joins = |i: usize| {
        chars[i] == '\u{200d}' && picture(chars[..i].last()) && picture(chars.get(i + 1))
    };
    let clean: String = (chars.iter().enumerate())
        .map(|(i, c)| if odd_char(*c) && !joins(i) { ' ' } else { *c })
        .collect();
    clean.trim().to_string()
}
