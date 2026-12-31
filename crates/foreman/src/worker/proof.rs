//! AI 逐條判完成條件時寫的證據站不站得住：空的、或說跑過某個指令而這一次執行的紀錄裡沒有；標了「只差檢查有沒有過」的，
//! 那個標記站不站得住。只看輸入算答案，不讀檔。
//!
//! 有問題時工人接回同一段對話請 AI 補一次（跟別的補正合在同一輪，見 `run.rs`）；補了還是一樣，「達到」改成看不出來（`settle`）。
//!
//! 刻意這樣，改之前先讀：
//! - 比「哪支腳本、哪個子指令跑過沒有」，不比整句：AI 常用變數、迴圈叫同一支，逐字比會把真的跑過的當成沒跑。
//!   代價是參數不同（跑 A 測試寫成 B）抓不到。
//! - 指令失敗也算跑過：有的條件本來就要看到它失敗。沒下過、或每次都被擋下的才算沒跑過。
//! - 認不準的一律當成沒問題：誤抓會讓工作白停，漏掉只是跟沒有這一層時一樣。
//!   「只差檢查有沒有過」的標記相反（`mark_problem`）：放過會直接往合併走，所以條件點名的指令認不出參數、沒交代清楚都不算，
//!   而且指令整段一字不差地比，不用 `key`：它對 `cargo test --locked -p a --test b` 只留 `cargo test`，換一個測試檔也會算有交代。
//!   檢查會照改動挑測試的專案，標 `github` 或 `local` 的那個測試這次不一定跑到：這裡不擋，程式不知道別的專案的檢查會不會挑，靠題目講。
//! - 切指令不用 `guard/shell.rs` 的 `read`：它看不到 `python3 -c` 裡再叫的程式，會把真的跑過的當成沒跑。

use super::message::{CriteriaSaid, FormSaid, OnlyChecks, Order, SaidCheck, SaidLeftover};
use foreman_core::criteria::{BLANK, ByChecks, RunPlace, Verdict, same};
use foreman_core::said::LEFTOVERS;

/// 一條的證據有什麼問題；`at` 從 0 算。一條最多一筆。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Gap {
    pub at: usize,
    pub why: Why,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Why {
    /// 沒寫（只有空白也算）。
    Empty,
    /// 說跑過、紀錄裡沒有的指令；好幾個用「、」接起來。
    NotRun(String),
    /// 標了「只差檢查有沒有過」，標記站不住：差在哪。
    Mark(String),
}

/// 查證據時要對的東西。
#[derive(Debug, Clone, Copy, Default)]
pub struct Against<'a> {
    /// 條件原文，順序同逐條結果。
    pub items: &'a [String],
    /// 這一格能標「只差檢查有沒有過」時才有；沒有的話標了也不看。
    pub only_checks: Option<&'a OnlyChecks>,
    /// 這一次執行真的跑過的指令全文，`None` 是紀錄不完整、不比。
    pub ran: Option<&'a [String]>,
    /// 不用查的那幾條（`carry` 換過的）：證據是程式寫的，裡面的「自己跑」是審程式的 AI 跑的，那時查過了。
    pub skip: &'a [usize],
}

/// 會被當成「說跑過某個指令」的程式名。`cat`、`grep` 這類不放：AI 可以用別的工具讀檔、搜尋，紀錄裡本來就沒有。
const PROGRAMS: &[&str] = &[
    "bash", "sh", "cargo", "npm", "npx", "pnpm", "yarn", "node", "python", "python3", "pytest",
    "uv", "uvx", "go", "make", "docker", "git",
];
/// 後面接的是要跑的檔：只比那個檔，同一支腳本可以直接跑、也可以換一個程式叫。
const INTERPRETERS: &[&str] = &["bash", "sh", "python", "python3", "node"];
/// 段首是這些的只是讀檔、搜尋、印字、查語法，不算跑過後面寫到的腳本。拿掉的話「只讀過那支腳本」那幾列會紅。
const READERS: &[&str] = &[
    "cat",
    "sed",
    "grep",
    "egrep",
    "rg",
    "ls",
    "head",
    "tail",
    "wc",
    "diff",
    "awk",
    "echo",
    "printf",
    "find",
    "cd",
    "test",
    "[",
    "[[",
    "stat",
    "file",
    "less",
    "sort",
    "cut",
    "cp",
    "nl",
    "chmod",
    "shellcheck",
];
/// 指令前面是這些字、而且再前面只有 `MINE` 的，才算「自己跑」。
const RUNS: &[&str] = &[
    "跑了一次",
    "跑一次",
    "跑過",
    "跑了",
    "跑",
    "執行過",
    "執行了",
    "執行",
];
/// 前面有這些字，才算講明是自己跑的。沒有的時候認得比較嚴（`by_me`）。
/// 「重」「本機」不放：講程式也常寫「失敗後重新執行 git push」「在本機執行 git push」。
const MYSELF: &[&str] = &[
    "自己",
    "我",
    "實",
    "手動",
    "親自",
    "親手",
    "這次",
    "這一格",
    "這格",
];
/// 說自己跑時會帶的字。前面多了別的字（作者、使用者、程式、按下按鈕時、裡面）就是在講別人或在講程式，不比：
/// 會冒出來的說法列不完，所以只列認得的這一邊。
const MINE: &[&str] = &[
    "已",
    "本機",
    "親手",
    "自己",
    "我",
    "實際",
    "實",
    "手動",
    "親自",
    "直接",
    "單獨",
    "這一格",
    "這格",
    "這次",
    "這裡",
    "重新",
    "重",
    "再",
    "另外",
    "另",
    "又",
    "也",
    "只",
    "先",
    "接著",
    "然後",
    "最後",
    "並",
    "都",
];
/// 同一小句的第二個指令：跟前一個之間是這些字，就跟前一個一樣算。
const ANDS: &[&str] = &["和", "與", "及", "跟", "再", "又", "並", "接著", "然後"];
/// 或指令開頭、後面緊接這些字（在講跑出來的結果）。要緊接：「`git push` 失敗印錯誤」是在講程式，
/// 「`cargo test` 由同事跑過」是別人跑的，中間會夾哪些字列不完。
const RESULTS: &[&str] = &["印", "輸出", "最後一行", "全過", "結束碼", "跑過", "跑完"];
/// 結果直接寫在指令後面、中間沒有中文的（`pytest x.py rc=0`）。
const CODES: &[&str] = &["rc=", "exit"];
/// 整句（到句號、分號為止）前面講過這些人的，後面幾小句多半還在講他們，不比。
const OTHERS: &[&str] = &["作者", "別人", "使用者"];
/// 句子裡有這些字的在講程式，後面幾句沒講明是自己的「跑 甲」多半還在講它。
const SUBJECTS: &[&str] = &[
    "程式", "腳本", "裡面", "工人", "按下", "服務", "流程", "按鈕", "畫面", "先",
];
/// 指名是自己跑的字。
const NAMED: &[&str] = &["自己", "我", "親", "手動"];
/// 小句裡有這些字，就是提過跑東西（`claims` 的 `heard`）。
const HEARD: &[&str] = &["跑", "執行", ".sh", "./", "通過", "全過", "全綠"];
/// 小句裡有這些字的不比。
const DOUBTS: &[&str] = &[
    // 在說沒跑、跑不了
    "沒",
    "不",
    "無法",
    "未",
    // 在轉述別人跑的
    "CI",
    "PR",
    "GitHub",
    "自動檢查",
    "那格",
    "那一步",
    "實作",
    "上一",
    "審",
    // 在講文件或程式裡寫的指令
    "說明",
    "寫",
    "原指令",
    "計畫",
    "README",
    "會",
    "教",
    "模擬",
    "範例",
];
/// 段首的這些字不是程式，跳過再看。
const SHELL_WORDS: &[&str] = &[
    "do", "then", "else", "elif", "if", "while", "until", "!", "time", "{", "(",
];
/// 給人看時一個指令最多印幾個字。
const SHOWN: usize = 80;

/// 每條證據的問題，照條件的順序。空的證據三種判定都查（沒達到、看不出來沒寫原因，使用者不知道怎麼辦）；
/// 有沒有跑過只查「達到」的。看不出來、標了「只差檢查有沒有過」的改查標記站不站得住；跟別種判定一起交的標記不看。
pub fn gaps(said: &[SaidCheck], against: Against) -> Vec<Gap> {
    let mut out = Vec::new();
    for (at, c) in said.iter().enumerate() {
        if against.skip.contains(&at) {
            continue;
        }
        if let (Some(only), Some(mark), Verdict::CantTell) =
            (against.only_checks, &c.only_checks, c.verdict)
        {
            let item = against.items.get(at).map_or("", String::as_str);
            if let Some(why) = mark_problem(item, mark, only, against.ran) {
                let why = Why::Mark(why);
                out.push(Gap { at, why });
            }
            continue;
        }
        if c.evidence.trim_matches(BLANK).is_empty() {
            out.push(Gap {
                at,
                why: Why::Empty,
            });
            continue;
        }
        let Some(ran) = against.ran.filter(|_| c.verdict == Verdict::Met) else {
            continue;
        };
        let missing = not_run(&claims(&c.evidence), ran);
        if !missing.is_empty() {
            let why = Why::NotRun(missing.join("、"));
            out.push(Gap { at, why });
        }
    }
    out
}

/// 說跑過、紀錄裡沒有的那幾個（給人看的短寫）。
fn not_run(claims: &[Claim], ran: &[String]) -> Vec<String> {
    let mut missing: Vec<String> = (claims.iter())
        .filter(|claim| !ran.iter().any(|line| did(&claim.words, line)))
        .map(|claim| claim.shown.clone())
        .collect();
    missing.dedup();
    missing
}

/// 條件裡有這些字，才算講到檢查。
const ABOUT_CHECKS: &[&str] = &["檢查", "測試", "CI", "全過", "全綠", "結束碼"];

/// 「只差檢查有沒有過」的標記哪裡站不住；站得住回 `None`。三道：條件真的講到檢查或某個指令、其餘部分寫了證據、
/// 條件點名的每個指令都有交代（自己跑過，或哪個檢查的哪一行跑到它）。
/// 查得出有沒有寫，查不出寫得對不對（README〈AI 逐條判完成條件〉）。
fn mark_problem(
    item: &str,
    mark: &ByChecks,
    only: &OnlyChecks,
    ran: Option<&[String]>,
) -> Option<String> {
    let named = named(item);
    if named.is_empty() && !ABOUT_CHECKS.iter().any(|w| item.contains(w)) {
        return Some("這一條沒提到檢查、測試或哪個指令".to_string());
    }
    let blank = |s: &str| s.trim_matches(BLANK).is_empty();
    if blank(&mark.rest) {
        return Some("rest 沒寫其餘部分達到的證據".to_string());
    }
    if (mark.runs.iter()).any(|r| whole(&r.command).is_empty() || blank(&r.at)) {
        return Some("runs 有一筆沒寫是哪個指令、或哪個檔的哪一行".to_string());
    }
    let local = |place: RunPlace| place == RunPlace::Local;
    if only.script_changed
        && let Some(r) = mark.runs.iter().find(|r| local(r.place))
    {
        return Some(format!(
            "這次改了檢查腳本，這台電腦跑的是主分支那版，不能算它跑到 {}",
            whole(&r.command)
        ));
    }
    if !only.left.is_empty()
        && let Some(r) = mark.runs.iter().find(|r| local(r.place))
    {
        return Some(format!(
            "這次的測試留給 GitHub 跑，這台電腦只查了排版和語法，不能算它跑到 {}",
            whole(&r.command)
        ));
    }
    let claims = claims(&mark.rest);
    for (command, readable) in named {
        if !readable {
            return Some(format!(
                "條件點名的 {command}，程式認不出參數，對不了是哪個檢查跑到的"
            ));
        }
        let told = mark.runs.iter().any(|r| whole(&r.command) == command)
            || claims.iter().any(|c| c.whole == command);
        if !told {
            return Some(format!(
                "條件點名的 {command} 沒交代：沒說自己跑過，也沒說是哪個檢查跑到的（指令要整段一樣）"
            ));
        }
    }
    let missing = not_run(&claims, ran?);
    (!missing.is_empty()).then(|| {
        format!(
            "rest 說自己跑過 {}，但這一次的紀錄裡沒有真的跑過",
            missing.join("、")
        )
    })
}

/// 條件點名的每個指令：整段、認不認得出參數。先照反引號切：「`甲`, `乙`」中間是半形逗號時，不切會當成一個指令。
fn named(item: &str) -> Vec<(String, bool)> {
    let mut out = Vec::new();
    for part in item.split('`') {
        for (start, args, end) in commands(part) {
            let readable = key(&part[start..args], &part[args..end]).is_some();
            out.push((whole(&part[start..end]), readable));
        }
    }
    out
}

/// 拿來比是不是同一個指令的字：開頭的反引號拿掉、切到下一個反引號為止（AI 常寫「`cargo test` rc=0」）、
/// 結尾的標點拿掉（單獨一個 `.`、`a::` 是參數，留著：這個字也印給 AI 照抄）、連續空白縮成一個。
fn whole(command: &str) -> String {
    let start = command.trim_start_matches(|c: char| c == '`' || c.is_whitespace());
    let text = start.split('`').next().unwrap_or_default().trim_end();
    let mut text = text.split_whitespace().collect::<Vec<_>>().join(" ");
    while text.ends_with(['"', '\'', ')', '(', '.', ':', ',', ';'])
        && !text.ends_with(" .")
        && !text.ends_with("::")
    {
        text.pop();
    }
    text.trim_end().to_string()
}

/// 交接時沿用程式查到的：派工單列的那幾條，AI 判達到或看不出來的都換成達到加程式那份證據，判沒達到的不動。
/// 一般工作合併後畫面顯示的是交接那次的判定，不換的話看不到當初憑什麼算過。回換了哪幾條，`gaps` 不查它們。
/// 抄的原文跟那一條對不上的不換：不知道它判的是哪一條，等它重交。
pub fn carry(order: &Order, crit: &mut CriteriaSaid) -> Vec<usize> {
    let (Some(items), true, Some(checks)) =
        (&order.criteria, order.checks_criteria, &mut crit.check)
    else {
        return Vec::new();
    };
    if checks.len() != items.items.len() {
        return Vec::new();
    }
    let mut carried = Vec::new();
    for a in &order.answered {
        let (Some(item), Some(c)) = (items.items.get(a.at), checks.get_mut(a.at)) else {
            continue;
        };
        if c.verdict == Verdict::NotMet || !same(item, &c.quote) {
            continue;
        }
        c.verdict = Verdict::Met;
        c.evidence.clone_from(&a.evidence);
        c.only_checks = None;
        carried.push(a.at);
    }
    carried
}

/// 補正題目、紀錄裡逐條寫的那一句。
pub fn say(gaps: &[Gap]) -> Vec<String> {
    (gaps.iter())
        .map(|g| match &g.why {
            Why::Empty => format!("第 {} 條沒寫證據（evidence 是空的）", g.at + 1),
            Why::NotRun(cmd) => format!(
                "第 {} 條說跑過 {cmd}，但這一次的紀錄裡沒有真的跑過（沒下過，或每次都被擋下）",
                g.at + 1
            ),
            Why::Mark(why) => format!("第 {} 條標了只差檢查結果（only_checks），但{why}", g.at + 1),
        })
        .collect()
}

/// 不能再請 AI 補了：站不住的「達到」改成看不出來；另外兩種判定不動，只補一句沒寫原因。
/// 站不住的「只差檢查結果」標記拿掉，判定維持看不出來（照舊停下等你），證據後面寫程式為什麼不接手。
/// 要交剩下的事的格子（合併後的交接，退不回去重做）每改一條補一件，不然工作會直接結束、沒有人知道。
/// 回改了判定的那幾條，一條一句。拿掉改判，`tests/worker_criteria.rs` 補過還是站不住的那幾列會紅。
pub fn settle(
    order: &Order,
    crit: &mut CriteriaSaid,
    form: &mut FormSaid,
    gaps: &[Gap],
) -> Vec<String> {
    let (Some(items), Some(checks)) = (&order.criteria, &mut crit.check) else {
        return Vec::new();
    };
    let hands_over = order.gives.iter().any(|g| g == LEFTOVERS);
    // AI 自己判了沒達到、清單卻是空的：不替它補，照舊由 `gave::check` 停下，不然它漏列的那條就沒人知道。
    let own_unlisted = checks.iter().any(|c| c.verdict != Verdict::Met)
        && form.leftovers.as_ref().is_some_and(Vec::is_empty);
    // 沒交清單的也不補：當成少交，由 `gave::check` 說。
    let mut list = (form.leftovers.as_mut()).filter(|_| hands_over && !own_unlisted);
    let next = if list.is_some() {
        "，已列成剩下的事。"
    } else {
        "。條件不用改；按〔重試〕會照步驟表重做再審一次。"
    };
    let mut changed = Vec::new();
    for gap in gaps {
        let Some(c) = checks.get_mut(gap.at) else {
            continue;
        };
        if let Why::Mark(why) = &gap.why {
            let mark = c.only_checks.take();
            let said = [c.evidence.as_str(), mark.as_ref().map_or("", |m| &m.rest)]
                .into_iter()
                .map(|s| s.trim_matches(BLANK))
                .find(|s| !s.is_empty())
                .unwrap_or("AI 沒寫原因");
            c.evidence = format!("{said}\nAI 說只差檢查有沒有過，程式沒有接手去查：{why}。");
            changed.push(format!("第 {} 條的「只差檢查結果」不算", gap.at + 1));
            continue;
        }
        if c.verdict != Verdict::Met {
            c.evidence = "AI 沒寫原因".to_string();
            continue;
        }
        c.verdict = Verdict::CantTell;
        c.evidence = match &gap.why {
            Why::Empty => format!("AI 填了「達到」卻沒寫證據，所以程式當成看不出來{next}"),
            Why::NotRun(cmd) => format!(
                "AI 說跑過 {cmd}，但這次審查的紀錄裡沒有真的跑過（沒下過，或每次都被安全規則擋下），\
                 所以程式當成看不出來{next}AI 原本寫的證據：{}",
                c.evidence
            ),
            Why::Mark(_) => continue,
        };
        if let (Some(list), Some(item)) = (&mut list, items.items.get(gap.at)) {
            list.push(leftover(item, gap));
        }
        changed.push(format!("第 {} 條的「達到」當成看不出來", gap.at + 1));
    }
    changed
}

/// 一條沒確認的條件，列成一件要使用者看的剩事。
fn leftover(item: &str, gap: &Gap) -> SaidLeftover {
    let why = match &gap.why {
        Why::Empty => "AI 說達到了，卻沒寫證據".to_string(),
        Why::NotRun(cmd) => format!("AI 說達到了，但它說跑過的 {cmd} 紀錄裡沒有"),
        Why::Mark(why) => format!("AI 說只差檢查結果，但{why}"),
    };
    SaidLeftover {
        what: format!("看一次完成條件「{}」有沒有達到", item.trim_matches(BLANK)),
        why: format!("{why}；不看的話，沒做到也不會有人發現"),
        kind: "you".to_string(),
        kind_why: "程式只看得出證據站不住，有沒有達到要人看".to_string(),
        advice: "自己看一次有沒有達到，沒有就另開一件改".to_string(),
        drop_as: None,
        by_job: None,
        wait_job: None,
        look_on: None,
        block: None,
        block_why: None,
        join_block: None,
        same_as: None,
        other_project: None,
    }
}

/// 證據裡一個「說跑過」的指令：`words` 要出現在同一段真的跑過的指令裡才算對到。
struct Claim {
    words: Vec<String>,
    shown: String,
    /// 沒截短的整段指令（`whole`）。
    whole: String,
}

/// 證據裡哪些指令是在說自己跑過。一小句一小句看，認不準的那一小句整個不比。
fn claims(evidence: &str) -> Vec<Claim> {
    let mut out = Vec::new();
    // 前面提過跑東西（不管比不比、認不認得是哪支）：後面只寫「某指令印…」的，多半是在轉述那支裡面又叫的。
    let mut heard = false;
    // 已經說自己跑了一個。
    let mut told = false;
    // 前面的句子在講程式：「程式先 fetch。跑 git push」。
    let mut program = false;
    for sentence in evidence.split(['。', '；', '\n']) {
        // 前面還有別的小句：主詞可能寫在那裡（「程式先查金鑰，再跑 git push」）。
        // 「看了 a.rs。再跑 git push」接著上一句講，前面沒說過自己跑也不算句首。
        let joined = ANDS.iter().any(|w| bare(sentence).starts_with(w));
        let mut first = told || !joined;
        for clause in sentence.split(['，', '、']) {
            let before_heard = heard;
            // 「小檢查全綠」「`make` 全過」沒寫跑，也是在說跑過一套。
            heard |= HEARD.iter().any(|w| clause.contains(w)) || !commands(clause).is_empty();
            if OTHERS.iter().any(|w| clause.contains(w)) {
                break;
            }
            if !DOUBTS.iter().any(|w| clause.contains(w)) && !cites_a_line(clause) {
                told |= claims_in(clause, first, before_heard, program, &mut out);
            }
            first = false;
        }
        program |= SUBJECTS.iter().any(|w| sentence.contains(w));
    }
    out
}

/// 一小句裡的，接在 `out` 後面；回有沒有。`first` 是沒講明自己的「跑 甲」也算，
/// `heard` 是前面的小句提過跑東西，`program` 是前面的句子在講程式。
fn claims_in(clause: &str, first: bool, heard: bool, program: bool, out: &mut Vec<Claim>) -> bool {
    // 前一個指令的結尾、算不算自己跑的。
    let mut last: Option<(usize, bool)> = None;
    let mut found = false;
    for (start, args, end) in commands(clause) {
        let before = &clause[last.map_or(0, |(at, _)| at)..start];
        let mine = match last {
            // 「自己跑甲 執行 乙」是甲裡面執行乙：要有連接字才算又跑一個。
            Some((_, mine)) => {
                mine && ANDS.iter().any(|w| before.contains(w)) && by_me(before, ANDS, true)
            }
            None => {
                let after = bare(&clause[end..]);
                let shows = RESULTS.iter().any(|w| after.starts_with(w))
                    || CODES.iter().any(|w| after.starts_with(w))
                    // 「`git push || exit 1`」是引用程式碼裡的一行。
                    || (!clause[args..end].contains(['|', '&', ';'])
                        && shows_a_code(&clause[args..end]));
                // 「`npm install` 跑完才跑…」在講程式。
                let later =
                    after.contains(['時', '就', '後', '再', '才']) && !after.contains("最後");
                // 前面在講程式時，「這次跑 甲」「實際跑 甲」「甲 印…」也可能還在講它，指令前面要指名是自己。
                (!program || NAMED.iter().any(|w| before.contains(w)))
                    && (by_me(before, &[], first)
                        || (!heard && !later && shows && only_mine(before, &[])))
            }
        };
        last = Some((end, mine));
        if !mine {
            continue;
        }
        found = true;
        if let Some(words) = key(&clause[start..args], &clause[args..end]) {
            let shown = clause[start..end].split('`').next().unwrap_or_default();
            let shown = shown.trim_end_matches(['"', '\'', ')', '(', ' ', '.', ':', ',']);
            let shown = shown.chars().take(SHOWN).collect();
            let whole = whole(&clause[start..end]);
            out.push(Claim {
                words,
                shown,
                whole,
            });
        }
    }
    found
}

/// 跟指令寫在一起的半形字裡有沒有結束碼（`rc=0`、`exit 1`、`exit code 0`）。後面要有數字、前面要斷開：
/// `node exit.js`、`npm test -- --exit`、`git commit -m exit` 是指令自己的參數。
fn shows_a_code(args: &str) -> bool {
    let joins = |c: char| c.is_ascii_alphanumeric() || "_-./".contains(c);
    // 反引號裡面的是指令自己的：`git commit -m "exit 1"`。
    let args = args.split_once('`').map_or(args, |(_, out)| out);
    CODES.iter().any(|w| {
        args.match_indices(w).any(|(at, _)| {
            let rest = args[at + w.len()..].trim_start_matches([' ', '=', ':']);
            let rest = rest.strip_prefix("code").unwrap_or(rest);
            !args[..at].chars().next_back().is_some_and(joins)
                && rest
                    .trim_start_matches([' ', '=', ':'])
                    .starts_with(|c: char| c.is_ascii_digit())
        })
    })
}

/// 指令前面這段字是不是「自己跑」：拿掉結尾的「跑」之後只剩說自己的字；`joins` 是另外准的連接字
/// （有連接字時不必再寫一次「跑」）。
/// 沒講明是自己（`MYSELF`）的「跑 甲」「再跑 甲」只有在句首（`first`）才算，「執行 甲」「在…跑 甲」一律不算：多半在講程式。
fn by_me(before: &str, joins: &[&str], first: bool) -> bool {
    let text = bare(before);
    let Some(rest) = RUNS.iter().find_map(|w| text.strip_suffix(w)) else {
        return !joins.is_empty() && only_mine(text, joins);
    };
    let sure = MYSELF.iter().any(|w| rest.contains(w));
    let plain = first && !text.contains("執行") && !rest.contains('在');
    only_mine(rest, joins) && (sure || plain)
}

/// 去掉頭尾的空白、引號、括號與指令前面的 `變數=值`。
fn bare(text: &str) -> &str {
    let marks = |c: char| c.is_whitespace() || "`\"'「『（(：:*".contains(c);
    // 清單開頭的「- 」「1. 」也去掉。
    let listed = |c: char| marks(c) || c.is_ascii_digit() || "-.".contains(c);
    let mut text = text.trim_start_matches(listed).trim_matches(marks);
    while let Some((rest, word)) = text.rsplit_once([' ', '`', '「']) {
        if !is_assignment(word) {
            break;
        }
        text = rest.trim_matches(marks);
    }
    if is_assignment(text) { "" } else { text }
}

/// 只有說自己的字（可以再接「在哪裡」，但不能是一個檔）。
fn only_mine(text: &str, joins: &[&str]) -> bool {
    let mut text = bare(text);
    while let Some(rest) = (MINE.iter().chain(joins)).find_map(|w| text.strip_prefix(w)) {
        text = rest.trim_start();
    }
    text.is_empty() || (text.starts_with('在') && !names_a_file(text))
}

/// 小句裡每個「程式名 空白 參數」的位置：（程式名開頭, 參數開頭, 結尾）。參數只收半形的字；程式名前面緊接中文也認得
/// （「跑bash x.sh」），緊接英數、路徑的不算（`rebash`、`bin/sh`）。
fn commands(clause: &str) -> Vec<(usize, usize, usize)> {
    let bytes = clause.as_bytes();
    let mut out = Vec::new();
    let mut from = 0;
    for (at, _) in clause.char_indices() {
        let glued = clause[..at]
            .chars()
            .next_back()
            .is_some_and(|c| c.is_ascii_alphanumeric() || "_-./".contains(c));
        if at < from || glued {
            continue;
        }
        let rest = &clause[at..];
        let Some(name) =
            (PROGRAMS.iter()).find(|p| rest.strip_prefix(**p).is_some_and(|r| r.starts_with(' ')))
        else {
            continue;
        };
        let args = at + name.len();
        let mut end = args;
        loop {
            let spaces = bytes[end..].iter().take_while(|b| **b == b' ').count();
            let word = (bytes[end + spaces..].iter())
                .take_while(|b| b.is_ascii_graphic())
                .count();
            if word == 0 {
                break;
            }
            end += spaces + word;
        }
        if end > args {
            out.push((at, args, end));
            from = end;
        }
    }
    out
}

/// 要拿去比的字：程式名與第一個不是 `-` 開頭的參數（路徑只取檔名）。參數認不出是什麼（佔位的 `<檔>`、
/// 版本號「node 24」）回 `None`、不比。
fn key(program: &str, args: &str) -> Option<Vec<String>> {
    let quotes = ['`', '"', '\'', '(', ')'];
    let mut rest = (args.split_whitespace())
        .map(|a| a.trim_matches(quotes))
        .filter(|a| !a.is_empty() && !a.starts_with('-'));
    // `bash -n` 只查語法：照實寫、照實跑的也只對得到檔名，不比。
    if ["bash", "sh"].contains(&program)
        && args
            .split_whitespace()
            .any(|a| a.trim_matches(|c: char| c != '-' && !c.is_ascii_alphanumeric()) == "-n")
    {
        return None;
    }
    // `npm run test` 與 `npm test` 是同一個。
    let first = match rest.next() {
        Some("run") if ["npm", "pnpm", "yarn"].contains(&program) => rest.next(),
        first => first,
    };
    let Some(first) = first else {
        return Some(vec![program.to_string()]);
    };
    let plain = |c: char| c.is_ascii_alphanumeric() || "_./@:-".contains(c);
    // `tests/test_a.py::test_x` 只比到檔。
    let first = first.split("::").next().unwrap_or_default();
    let word = first.split(|c| !plain(c)).next().unwrap_or_default();
    let word = word.trim_end_matches(['.', ':', '/']);
    let word = word.rsplit('/').next().unwrap_or_default();
    if !word.contains(|c: char| c.is_ascii_alphabetic()) {
        return None;
    }
    let mut words = vec![word.to_string()];
    if !INTERPRETERS.contains(&program) {
        words.insert(0, program.to_string());
    }
    Some(words)
}

/// 有沒有「第 40 行」「第 3-8 行」：在講檔案的哪一行寫了什麼。
fn cites_a_line(clause: &str) -> bool {
    clause.split('第').skip(1).any(|rest| {
        let rest = rest.trim_start();
        let tail = rest.trim_start_matches(|c: char| c.is_ascii_digit() || "-~～".contains(c));
        tail.len() < rest.len() && tail.trim_start().starts_with('行')
    })
}

/// 有沒有像檔名的字（`x.rs`、`docs/x.md:40`）：英數、點、小寫字母。
fn names_a_file(text: &str) -> bool {
    let bytes = text.as_bytes();
    (bytes.windows(3)).any(|w| {
        (w[0].is_ascii_alphanumeric() || w[0] == b'_' || w[0] == b'-')
            && w[1] == b'.'
            && w[2].is_ascii_lowercase()
    })
}

/// 這一次下的指令 `line` 有沒有跑到 `words` 講的那支。切得粗，切錯時偏向當成跑過。
fn did(words: &[String], line: &str) -> bool {
    // 行尾的 `\` 是同一個指令折行。
    let line = line.replace("\\\n", " ");
    // 括號裡外各看各的。`$(` 留一個 `$`：外面那支的參數是裡面印出來的（`bash $(ls …)`），看不出是哪支。
    let cut = (line.replace("$(", "$\n"))
        .replace("<(", "\n")
        .replace(">(", "\n");
    // 右括號切與不切各看一次：引號裡的括號（`pytest -k "(a or b)" x.py`）切了會把同一個指令拆開。
    let split = |marks: &'static [char]| cut.split(marks);
    split(&['\n', ';', '|', '&', '`'])
        .chain(split(&['\n', ';', '|', '&', '`', ')']))
        .any(|part| {
            let part = part.split(" #").next().unwrap_or_default();
            let mut tokens = part
                .split_whitespace()
                .skip_while(|t| SHELL_WORDS.contains(t) || is_assignment(t));
            let Some(head) = tokens.next() else {
                return false;
            };
            let name = head.trim_start_matches(['(', '{', '"', '\'']);
            let name = name.rsplit('/').next().unwrap_or(name);
            let rest: Vec<&str> = tokens.collect();
            // 把東西交給別支跑（`xargs bash`、`find … -exec bash`、`git bisect run`、`git rebase --exec`）。
            let plain = |t: &str| t.trim_matches(['"', '\'']).to_string();
            let hands_on = (name == "xargs"
                || rest
                    .iter()
                    .any(|t| ["-exec", "--exec"].contains(t) || (name == "git" && *t == "run")))
                && rest.iter().any(|t| PROGRAMS.contains(&plain(t).as_str()));
            // `for f in …` 只是列名字，跑不跑看迴圈裡面。看差異、看歷史的 `git` 只算 `git` 自己。
            let only_reads = READERS.contains(&name)
                || (name == "git" && words[0] != "git")
                || (["bash", "sh"].contains(&name) && rest.first() == Some(&"-n"));
            if name.starts_with('#') || name == "for" || (only_reads && !hands_on) {
                return false;
            }
            if (words.iter()).all(|w| has(part, w) || rest.iter().any(|t| globs(t, w))) {
                return true;
            }
            // 跑的東西是一批檔、從管道來的、或參數裡有變數（`bash "$S"`、迴圈、`timeout 60 bash "$S"`、
            // `uv run pytest -n 4 "$T"`、`… | bash`），這一段看不出是哪支：拿整行比。
            // 代價：同一行另外有帶變數的指令時，只讀過那支腳本也算跑過。輸出寫到哪裡的變數不算。
            let mut to = false;
            let args: Vec<&str> = (rest.iter())
                .filter(|t| !std::mem::replace(&mut to, t.ends_with('>')))
                .map(|t| t.split('>').next().unwrap_or_default())
                .filter(|t| !t.is_empty() && !["1", "2"].contains(t))
                .collect();
            let target = args.iter().find(|t| !t.starts_with('-'));
            let piped = INTERPRETERS.contains(&name) && (target.is_none() || rest.contains(&"-s"));
            let hidden = head.contains(['$', '*'])
                || args.iter().any(|t| t.contains('$'))
                || target.is_some_and(|t| t.contains('*'))
                || hands_on
                || piped
                || part.ends_with('$');
            hidden
                && words.iter().all(|w| {
                    // `for s in check lint; do bash scripts/$s.sh`：整行只有去掉副檔名的名字。
                    let stem = w.rsplit_once('.').map_or("", |(stem, _)| stem);
                    has(&line, w) || (!stem.is_empty() && (has(&line, stem) || line.contains('*')))
                })
        })
}

/// `變數=值`（前面可以有引號）。
fn is_assignment(token: &str) -> bool {
    let token = token.trim_start_matches(['"', '\'']);
    token.split_once('=').is_some_and(|(name, _)| {
        !name.is_empty() && name.chars().all(|c| c.is_ascii_alphanumeric() || c == '_')
    })
}

/// `word` 有沒有單獨成字地出現（前後不是英數、`_`、`-`）。
fn has(text: &str, word: &str) -> bool {
    let joins = |c: char| c.is_ascii_alphanumeric() || c == '_' || c == '-';
    text.match_indices(word).any(|(at, _)| {
        !text[..at].chars().next_back().is_some_and(joins)
            && !text[at + word.len()..].chars().next().is_some_and(joins)
    })
}

/// 有 `*`、`?`、`[a]`、`{a,b}` 的路徑（`scripts/*.sh`）對不對得到檔名 `word`；只看頭尾寫死的字，兩頭都沒有、
/// 也沒寫是哪個資料夾的就不算（`git add *`、`docker ps --format '{{.Names}}'` 會對到所有指令）。
fn globs(token: &str, word: &str) -> bool {
    let token = token.split('>').next().unwrap_or_default();
    let token = token.trim_matches(['"', '\'']);
    // 整個路徑看一次、只看最後一段再看一次：`{x/check,lint}.sh` 要前者，`a*/tests/test_*.py` 要後者。
    let name = token.rsplit('/').next().unwrap_or_default();
    [token, name].iter().any(|t| {
        let (Some((before, _)), Some((_, tail))) = (
            t.split_once(['*', '?', '[', '{']),
            t.rsplit_once(['*', '?', ']', '}']),
        ) else {
            return false;
        };
        let head = before.rsplit('/').next().unwrap_or_default();
        let fixed = head.len() + tail.len();
        // `tests/*` 是一整個資料夾：只對檔名，`git add src/*` 才不會對到 `push`。
        let whole = token.contains('/') && word.contains('.');
        (fixed > 0 || whole)
            && word.len() >= fixed
            && word.starts_with(head)
            && word.ends_with(tail)
    })
}
