//! 把 AI 下的一行 shell 指令拆成「會執行哪些程式、各帶什麼字、在哪個資料夾」（`read`），給擋指令的規則看。
//! 不知道 GitHub、不知道哪些位置要保護：那些歸用它的規則。純函式：不讀檔、不起程式。
//!
//! 語法用 `brush-parser` 解析，這裡走它的語法樹。規矩：
//! - 讀不懂、疊太深、展開太多、解析途中當掉，一律回 `Err`（規則照樣往外丟＝不准），不猜。
//! - `brush-parser` 有幾種寫法會默默讀錯（bash 會執行、它看不到）：`check` 列的那幾道檢查碰到就回 `Err`。
//!   升它的版本時 tests/guard_shell.rs 那張表紅就不升。
//! - 看不出來的字留成 `Part::Unknown`，由規則決定當成最壞還是沒事。
//! - 變數記得同一行裡給過的每一個值，不分先後與 `||`、`if` 哪一邊；`cd` 只加可能的位置、不拿掉舊的：寧可多看。
//!
//! 看不到的（刻意不處理，只列得出外面那個程式）：
//! - 執行了才知道內容的：先寫成檔再執行、`python3 -c`／`awk`／`perl -e` 裡叫的程式、編碼後再解開、
//!   檔案或別的程式的輸出餵給外殼（`bash < 檔`、`curl … | bash`、`echo … | tr … | bash`）、`$(echo 指令; 別的)`。
//! - 刻意繞的：bash 會再展開一次的文字（`a='x[$(指令)]'; (( a ))`、`${X@P}`、`PS4`）、`hash -p`、`cat <(echo 指令) | bash`、`exec <<< 指令` 之後的 `bash`。
//! - 函式與外殼用管線接：函式印出來的字餵給外殼（`f | bash`、`bash <(f)`）、餵給函式再由裡面的外殼執行（`… | f`）。
//! - 只在條件成立時才印、又不換行的 `echo -n`／`printf` 餵給外殼：當成一定會印，跟後面的接成一行。
//! - 陣列加進沒加引號的空值（`A+=($空的)`）：`"${A[*]}"` 會多算一個空格。`IFS` 改過之後，它中間的分隔字還是當成空格。
//! - `for` 清單裡沒加引號、接著別的字的變數（`for X in p$Y`）：`Y` 看不出來又帶空格時，bash 會多分出幾圈。
//! - 函式在變數給值之前就先被叫；函式裡的 `( )` 改過陣列；迴圈裡 `cd ..` 退到幾層外。

use super::{Ask, Context};
use brush_parser::ast::{self, Command, CompoundCommand, IoFileRedirectTarget, IoRedirect};
use brush_parser::word::{self, BraceExpressionMember, BraceExpressionOrText, Parameter};
use brush_parser::word::{ParameterExpr, SpecialParameter, TildeExpr, WordPiece};
use brush_parser::{Parser, ParserOptions};
use serde_json::Value;
use std::cell::RefCell;
use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::{Arc, Mutex, PoisonError};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

// 上限。平常的指令（真的 AI 下過的 353 條）離每一個都很遠；碰到就是不准，AI 會收到「分成幾次下」。
// 要放寬：先有真的指令被擋的例子，改完重跑 `stays_small_and_quick` 與 `survives_huge_commands`，要不倒、不靠時限停，平常一秒內。

/// 語法疊幾層（括號、大括號、`if`、`$(…)` 都算），不讓這裡的遞迴用完堆疊。平常不到 10 層。
const MAX_DEPTH: usize = 100;
/// 送進套件之前先擋的層數。套件疊 2,000 層要用 64 MB 堆疊（開發建置量的），500 層留四倍。
/// 比 `MAX_DEPTH` 寬是因為這裡只粗數、不分引號裡外；放寬要跟 `STACK` 一起加。
const MAX_OPEN: usize = 500;
/// 解析用的堆疊。只是預留位址，沒用到的不佔記憶體。
const STACK: usize = 64 * 1024 * 1024;
/// 同時開著幾個 `( (`（有沒有空白都算）、`case`。套件每多一層要試兩種讀法、時間加倍：6 層不到 1 毫秒，30 層要十幾秒。
/// 找到的寫法列在 `twins`、`split_sums`；沒找到的靠 `MAX_STUCK`。
/// 套件改掉這種試法時可以拿掉。
const MAX_TWINS: usize = 6;
/// 最多等多久。最後防線，沒有測試會紅：別的上限都沒擋住時，AI 那邊不會一直卡著。
/// 平常不到 5 毫秒，5 秒是留給機器忙的時候；工人問一次准不准的時限更短時要跟著調小。
const PATIENCE: Duration = Duration::from_secs(5);
/// 一個指令前面最多疊幾個外殼（`nohup nohup …`）：`calls` 一層一層往下找，幾千個會用完呼叫者的堆疊。平常不到 5 個。
const MAX_RUNNERS: usize = 64;
/// 一個字最長幾個位元組。Linux 不能把超過 128 KB 的字交給別的程式，留兩倍；檔案內容（`<<'E'`）不受這個限制。
const MAX_WORD: usize = 1 << 18;
/// `bash -c "bash -c …"` 往裡看幾層。平常 1～2 層；每多一層要整段重新解析。
const MAX_SHELLS: usize = 8;
/// 一個指令照多值的變數、大括號最多展開幾種：8 個各有兩種值的變數。超過不回錯，多值的改當看不出來。
const MAX_ALTS: usize = 256;
/// `for` 的清單最多照幾個值各拆一次、一個變數最多記幾個值：平常的清單在 20 個以內。
/// 超過不回錯，改當看不出來。
const MAX_LOOP: usize = 64;
/// 整行最多幾個 `Run`：規則會逐個看，太多時規則那邊先慢。平常最多幾十個。
const MAX_RUNS: usize = 4_096;
/// 最多幾個可能的資料夾。進出 `n` 個不同資料夾約有 2 的 `n` 次方種，1,024 約是 10 個。
const MAX_DIRS: usize = 1_024;
/// 整行的總花費（字數、字的長度、資料夾數、`calls` 要抄的份數加起來）：限制時間與記憶體。
/// 真實指令最多用到 4 千；用滿約 0.2 秒（開發建置約 1 秒，機器忙時也離 5 秒的時限夠遠）。
/// 會碰到的平常寫法只想得到一種：一個指令後面接上千個同名的檔（`eslint a/index.ts b/index.ts …`）。
const MAX_COST: usize = 300_000;
/// 超過時限、現在還卡著的解析最多幾條；再多就先不看。套件會越疊越慢的寫法不保證找得完，漏了最多浪費這幾顆核心。
/// 一支程式自己算（每跑一格起一支工人，重跑就從零算），不是整台一起算；做完的會把名額還回來。
/// 接進 `read` 的那兩行沒有測試會紅：要真的卡住三條 5 秒才測得到，只測了 `Stuck` 自己。
const MAX_STUCK: usize = 3;
static STUCK: Stuck = Stuck::new();
/// 跟「讀不懂」分開：不是這行寫錯。
pub const BUSY: &str = "前面有好幾行指令還卡在解析裡，這行先不看；不是這行寫錯，重跑這一格就會好";
const SUM: &str = "算式裡有換行或 ;";
const TOO_MANY: &str = "迴圈展開太多";
const TOO_LONG: &str = "解析太久";

/// 試走函式、`trap` 的字串時假裝所在的資料夾：走完還在這裡，就是沒換過。
const NOWHERE: &str = "/\u{E001}/\u{E001}";

/// 往裡面那一行傳「看不出來的一段」用的記號（私用區字元）；原文真的有這個字時也當看不出來。
const MARK: char = '\u{E000}';

thread_local! {
    /// 上一次拆的那一行與結果。
    static LAST: RefCell<Option<(Asked, Shared)>> = const { RefCell::new(None) };
}
/// 哪一次詢問、指令、所在資料夾、家目錄。詢問編號要算：上次「解析太久」的，AI 再下一次要重拆。
type Asked = (String, String, PathBuf, PathBuf);
type Shared = Result<Rc<Line>, String>;

/// 一次 Bash 詢問拆開的結果；不是 Bash 回 `Ok(None)`，其餘同 `read`。
/// 每條規則都來問同一行，只拆一次：各拆一次的話，拆很久的那幾行會超過 Claude Code 等工人回答的 30 秒。
pub fn of(ask: &Ask, ctx: &Context) -> Result<Option<Rc<Line>>, String> {
    if ask.tool != "Bash" {
        return Ok(None);
    }
    let key = (
        ask.tool_use_id.clone(),
        command(ask)?.to_string(),
        ask.cwd.clone(),
        ctx.home.clone(),
    );
    LAST.with_borrow_mut(|last| match last {
        Some((asked, line)) if *asked == key => line.clone(),
        _ => {
            let line = read(&key.1, &key.2, &key.3).map(Rc::new);
            *last = Some((key, line.clone()));
            line
        }
    })
    .map(Some)
}

/// Bash 詢問的 `command`；缺或不是字串回 `Err`。
pub fn command(ask: &Ask) -> Result<&str, String> {
    ask.input
        .get("command")
        .and_then(Value::as_str)
        .ok_or_else(|| "Bash 的 command 缺或不是字串".to_string())
}

/// 拆一行指令。讀不懂、疊太深、展開太多、解析途中當掉、解析太久回 `Err`。
pub fn read(command: &str, cwd: &Path, home: &Path) -> Result<Line, String> {
    read_within(command, cwd, home, PATIENCE)
}

/// 同 `read`，自己給時限。給測試用：要證明的是「別的上限先擋住、不靠時限」，
/// 在只有兩顆核心、同時跑四個測試檔的 GitHub 上，平常半秒的也會被擠過 5 秒。
pub fn read_within(
    command: &str,
    cwd: &Path,
    home: &Path,
    patience: Duration,
) -> Result<Line, String> {
    if !cwd.is_absolute() {
        return Err(format!("工作資料夾「{}」不是絕對路徑", cwd.display()));
    }
    if STUCK.full() {
        return Err(BUSY.to_string());
    }
    let (src, cwd, home) = (command.to_string(), cwd.to_path_buf(), home.to_path_buf());
    let (tell, told) = std::sync::mpsc::channel();
    let work = move || {
        let mut r = Reader::new(&cwd, &home, patience);
        let done = r.program(&src).and_then(|()| r.functions());
        r.runs.sort_by_key(|(order, _)| *order);
        let runs = r.runs.into_iter().map(|(_, run)| run).collect();
        let _ = tell.send(done.map(|()| Line { runs }));
    };
    // 另起一條堆疊大的執行緒：套件解析很深的括號會用完平常的堆疊，那是整支程式倒掉、接不住。
    // 等不到就回錯、不等它做完。走語法樹那半自己看時間會停；套件解析那半停不下來，靠 `too_deep` 先擋。
    let thread = std::thread::Builder::new().stack_size(STACK).spawn(work);
    let thread = thread.map_err(|e| format!("起不了解析用的執行緒：{e}"))?;
    let got = told.recv_timeout(patience);
    // 不能就這樣放掉（drop）：放掉的瞬間它剛好自己結束，glibc 會去寫已經還給系統的堆疊、整支程式倒掉
    // （glibc 2.39 上約千萬次碰到一次，倒在 `pthread_detach`；64 MB 的堆疊一用完就還，所以才會踩到）。
    // 有答案、當掉都是快結束了，等它；還在跑的記在 `STUCK`，之後再收。測試碰不到這個時間差，改這裡要小心。
    if matches!(got, Err(std::sync::mpsc::RecvTimeoutError::Timeout)) {
        STUCK.keep(thread);
    } else {
        let _ = thread.join();
    }
    match got {
        Ok(Ok(line)) => Ok(line),
        Ok(Err(Fail::Read(e) | Fail::Limit(e))) => Err(e),
        Err(std::sync::mpsc::RecvTimeoutError::Timeout) => Err(TOO_LONG.to_string()),
        Err(_) => Err("解析途中當掉".to_string()),
    }
}

/// 超過時限、還沒做完的解析。
#[derive(Default)]
pub struct Stuck(Mutex<Vec<JoinHandle<()>>>);

impl Stuck {
    pub const fn new() -> Stuck {
        Stuck(Mutex::new(Vec::new()))
    }

    /// 先收掉已經做完的，再看還卡著的是不是滿了。
    pub fn full(&self) -> bool {
        let mut list = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        while let Some(at) = list.iter().position(JoinHandle::is_finished) {
            let _ = list.swap_remove(at).join();
        }
        list.len() >= MAX_STUCK
    }

    pub fn keep(&self, thread: JoinHandle<()>) {
        let mut list = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        list.push(thread);
    }
}

/// 送進套件前先擋：括號與 `if`、`while` 這類開了幾層。套件用遞迴解析，太深會用完堆疊；
/// 連著的 `((` 它每多一層要試兩種讀法，時間成倍長。
fn too_deep(src: &str) -> bool {
    if nested(src) > MAX_OPEN {
        return true;
    }
    // 切不成字的，解析也會回錯。
    let all = brush_parser::tokenize_str(src).unwrap_or_default();
    // 括號另外數：`case x in x)` 的 `)` 沒有對應的 `(`，不能抵掉別的。
    let (mut words, mut marks, mut most) = (0usize, 0usize, 0);
    for t in &all {
        match t.to_str() {
            "if" | "while" | "until" | "for" | "case" | "time" | "coproc" | "!" | "[[" => {
                words += 1
            }
            "fi" | "done" | "esac" | "]]" => words = words.saturating_sub(1),
            "(" | "{" => marks += 1,
            ")" | "}" => marks = marks.saturating_sub(1),
            _ => {}
        }
        most = most.max(words + marks);
    }
    most > MAX_OPEN || twins(&all) > MAX_TWINS || split_sums(src) > MAX_TWINS
}

/// 套件要試兩種讀法、每多一層時間加倍的有幾層：`( (`（有沒有空白都算）與它裡面的每個 `(`、`case … in`。
/// 沒收尾的 `(` 也算：本來就是語法錯，套件卻會一直試。看切好的字，所以引號裡的、檔案內容裡的不算。
fn twins(all: &[brush_parser::Token]) -> usize {
    enum Open {
        Paren,
        Twin,
        Case,
    }
    let all: Vec<&str> = all
        .iter()
        .map(brush_parser::Token::to_str)
        .filter(|t| *t != "\n")
        .collect();
    let twin = |open: &[Open]| open.iter().any(|o| matches!(o, Open::Twin));
    let (mut open, mut most) = (Vec::new(), 0);
    for (i, t) in all.iter().enumerate() {
        match *t {
            "(" if twin(&open) || (i > 0 && all[i - 1] == "(") => open.push(Open::Twin),
            "(" => open.push(Open::Paren),
            "case" if all.get(i + 2) == Some(&"in") => open.push(Open::Case),
            // `case x in a)` 的 `)` 沒有對應的 `(`。
            ")" if !matches!(open.last(), Some(Open::Case)) => {
                open.pop();
            }
            // 只抵掉那個 `case`，裡面沒收尾的 `(` 留著；`case x in esac )` 的 `esac` 是樣式，不是收尾。
            "esac" if all.get(i + 1) != Some(&")") => {
                if let Some(at) = open.iter().rposition(|o| matches!(o, Open::Case)) {
                    open.remove(at);
                }
            }
            _ => continue,
        }
        let now = open.iter().filter(|o| !matches!(o, Open::Paren)).count();
        most = most.max(now);
        if most > MAX_TWINS {
            return most; // 已經太多：很長的不用數完。
        }
    }
    most.max(open.len())
}

/// 幾個 `$((` 不是用 `))` 收尾（`$((a) )`、沒收尾）：套件先當算式、再當兩層括號，後面整段各試一次。
fn split_sums(src: &str) -> usize {
    let odd = |(at, _): &(usize, &str)| {
        let (mut depth, mut rest) = (2, src[at + 3..].chars());
        while let Some(c) = rest.next() {
            depth += i32::from(c == '(') - i32::from(c == ')');
            if depth == 1 {
                return rest.next() != Some(')');
            }
        }
        true // 沒收尾的；沒有測試會紅，因為 `twins` 多半先擋到，留著當第二道。
    };
    src.match_indices("$((")
        .filter(odd)
        .take(MAX_TWINS + 1)
        .count()
}

/// 括號最多同時開著幾層（不分引號裡外，只是粗略先擋）。
fn nested(src: &str) -> usize {
    let (mut now, mut most) = (0usize, 0);
    for c in src.chars() {
        match c {
            '(' | '{' => now += 1,
            ')' | '}' => now = now.saturating_sub(1),
            _ => {}
        }
        most = most.max(now);
    }
    most
}

/// 一行指令會執行的每個程式，照出現順序；含 `$(…)`、函式裡、`bash -c` 字串裡的。
#[derive(Debug, Clone)]
pub struct Line {
    pub runs: Vec<Run>,
}

/// 執行一個程式。
#[derive(Debug, Clone)]
pub struct Run {
    /// 第一個是程式；只有指派、或整塊的轉向（`{ …; } > 檔`）時是空的。
    pub words: Vec<Word>,
    /// 這次執行時設著的變數：前面的 `X=…`、`env X=…`，與同一行更早的 `X=…`、`export`。給過幾個值就有幾筆。
    pub set: Vec<(String, Word)>,
    /// 拿掉的變數：`env -u`、`unset`（往後的都帶著）；`env -i` 是一個什麼都可能的字。
    pub unset: Vec<Word>,
    pub redirects: Vec<Redirect>,
    /// 可能的所在資料夾，都是絕對路徑（開頭看不出來的例外），`..` 原樣留著。
    pub dirs: Arc<[Word]>,
    /// 每個指令都成功時在哪一個資料夾；拿不準（只跑其中一邊、圈數不定、函式裡）是 `None`，看 `dirs`。
    pub here: Option<Word>,
    /// 由外到內包在哪些東西裡。
    pub wraps: Vec<Wrap>,
    /// 標準輸入看得出來的內容。
    stdin: Option<Arc<Word>>,
    /// 標準輸出轉到別處。
    quiet: bool,
}

/// `writes` 是寫檔（`>`、`>>`、`&>`…），不然是讀；`<<`、`<<<`、`2>&1` 不在這裡。
#[derive(Debug, Clone)]
pub struct Redirect {
    pub writes: bool,
    pub to: Word,
}

/// 包在什麼裡。`Shell` 帶外殼名（`bash`、`eval`、`ssh`…）；`Stdin` 是從標準輸入餵給外殼的。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Wrap {
    Shell(String),
    Subst,
    Subshell,
    Brace,
    Function(String),
    Loop,
    If,
    Stdin,
    Coproc,
}

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub enum Part {
    /// 確定的字。
    Text(String),
    /// `*`、`?`、`[…]` 的樣式。
    Glob(String),
    Unknown,
}

impl Part {
    fn size(&self) -> usize {
        match self {
            Part::Text(t) | Part::Glob(t) => t.len(),
            Part::Unknown => 1,
        }
    }
}

/// 展開後的一個字。
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Default)]
pub struct Word {
    parts: Vec<Part>,
}

impl Word {
    pub fn new(text: &str) -> Word {
        Word::from_parts(text_parts(text))
    }

    pub fn unknown() -> Word {
        Word {
            parts: vec![Part::Unknown],
        }
    }

    pub fn from_parts(list: impl IntoIterator<Item = Part>) -> Word {
        let mut parts: Vec<Part> = Vec::new();
        for p in list {
            match (parts.last_mut(), p) {
                (_, Part::Text(t)) if t.is_empty() => {}
                (Some(Part::Text(old)), Part::Text(t)) => old.push_str(&t),
                (Some(Part::Unknown), Part::Unknown) => {}
                (_, p) => parts.push(p),
            }
        }
        Word { parts }
    }

    pub fn parts(&self) -> &[Part] {
        &self.parts
    }

    /// 整個字都確定才有。
    pub fn text(&self) -> Option<String> {
        match self.parts.as_slice() {
            [] => Some(String::new()),
            [Part::Text(t)] => Some(t.clone()),
            _ => None,
        }
    }

    /// 整個字都確定而且等於 `s`。
    pub fn is(&self, s: &str) -> bool {
        match self.parts.as_slice() {
            [] => s.is_empty(),
            [Part::Text(t)] => t == s,
            _ => false,
        }
    }

    /// 開頭確定的那段。
    pub fn starts(&self) -> String {
        self.head().to_string()
    }

    fn head(&self) -> &str {
        match self.parts.first() {
            Some(Part::Text(t)) => t,
            _ => "",
        }
    }

    /// 確定以 `prefix` 開頭時，剩下的那個字。
    pub fn after(&self, prefix: &str) -> Option<Word> {
        let rest = self.head().strip_prefix(prefix)?;
        let first = std::iter::once(Part::Text(rest.to_string()));
        Some(Word::from_parts(
            first.chain(self.parts.iter().skip(1).cloned()),
        ))
    }

    /// 可不可能等於 `s`（樣式照樣式比、看不出來的當任何字）。
    pub fn may_be(&self, s: &str) -> bool {
        let to: Vec<char> = s.chars().collect();
        self.reach(&to).contains(&to.len())
    }

    /// 當路徑看：相對的對每個 `dirs` 各算一個；`..` 原樣留著。開頭看不出來的（可能是絕對路徑）只有它自己。
    pub fn paths(&self, run: &Run, home: &Path) -> Vec<Word> {
        self.paths_from(&run.dirs, home)
    }

    /// 同 `paths`，從給的那幾個資料夾算起。
    pub fn paths_from(&self, dirs: &[Word], home: &Path) -> Vec<Word> {
        if let Some(rest) = self.after("~/") {
            return vec![Word::new(&home.to_string_lossy()).join("/", &rest)];
        }
        if self.head().starts_with('/') || self.parts.first() == Some(&Part::Unknown) {
            return vec![self.clone()];
        }
        dirs.iter().map(|d| d.join("/", self)).collect()
    }

    fn size(&self) -> usize {
        self.parts.iter().map(Part::size).sum()
    }

    /// 收掉 `.`、空段與 `..`。`..` 前面那段看不出來時，整個前綴都可能被退掉：剩下「可能是任何地方」。
    pub fn tidy(&self) -> Word {
        let mut out: Vec<Word> = Vec::new();
        for seg in self.split('/') {
            if seg.parts.is_empty() || seg.is(".") {
                continue;
            }
            if !seg.is("..") {
                out.push(seg);
            } else if out.last().is_some_and(|w| w.parts.contains(&Part::Unknown)) {
                out = vec![Word::unknown()];
            } else {
                out.pop();
            }
        }
        let mut parts = Vec::new();
        for (i, seg) in out.into_iter().enumerate() {
            if i > 0 || seg.parts.first() != Some(&Part::Unknown) {
                parts.push(Part::Text("/".to_string()));
            }
            parts.extend(seg.parts);
        }
        if parts.is_empty() && self.head().starts_with('/') {
            return Word::new("/");
        }
        Word::from_parts(parts)
    }

    /// 照一個字元切開（只切確定的字）。
    pub fn split(&self, by: char) -> Vec<Word> {
        let mut out = vec![Vec::new()];
        for p in &self.parts {
            let Part::Text(t) = p else {
                if let Some(last) = out.last_mut() {
                    last.push(p.clone());
                }
                continue;
            };
            for (i, piece) in t.split(by).enumerate() {
                if i > 0 {
                    out.push(Vec::new());
                }
                if let Some(last) = out.last_mut() {
                    last.push(Part::Text(piece.to_string()));
                }
            }
        }
        out.into_iter().map(Word::from_parts).collect()
    }

    /// 路徑的最後一段。
    pub fn base(&self) -> Word {
        // 從後面找：每個名字都會叫一次，整個字切開在字很長時會很慢。
        let mut last: Vec<Part> = Vec::new();
        for p in self.parts.iter().rev() {
            if let Part::Text(t) = p
                && let Some(at) = t.rfind('/')
            {
                last.push(Part::Text(t[at + 1..].to_string()));
                break;
            }
            last.push(p.clone());
        }
        last.reverse();
        Word::from_parts(last)
    }

    pub fn join(&self, sep: &str, other: &Word) -> Word {
        let sep = std::iter::once(Part::Text(sep.to_string()));
        Word::from_parts(
            (self.parts.iter().cloned())
                .chain(sep)
                .chain(other.parts.iter().cloned()),
        )
    }

    /// 拿這個字從頭比 `to`，回比完停得到的每個位置。
    fn reach(&self, to: &[char]) -> BTreeSet<usize> {
        let mut now = BTreeSet::from([0]);
        for part in &self.parts {
            let mut next = BTreeSet::new();
            for at in now {
                match part {
                    Part::Text(t) => {
                        let mut state = Some(at);
                        for c in t.chars() {
                            state = state.filter(|at| to.get(*at) == Some(&c)).map(|at| at + 1);
                        }
                        next.extend(state);
                    }
                    Part::Unknown => next.extend(at..=to.len()),
                    Part::Glob(g) if g == "*" => {
                        let stop = to[at..].iter().position(|c| *c == '/');
                        next.extend(at..=stop.map_or(to.len(), |n| at + n));
                    }
                    Part::Glob(g) => {
                        let one = to.get(at).filter(|c| **c != '/' && class(g, **c));
                        next.extend(one.map(|_| at + 1));
                    }
                }
            }
            now = next;
        }
        now
    }
}

/// `?` 或 `[…]` 對不對得上這個字元。`[[:alpha:]]` 這種當任何字元。
fn class(glob: &str, c: char) -> bool {
    let Some(set) = glob.strip_prefix('[').and_then(|g| g.strip_suffix(']')) else {
        return true;
    };
    if set.contains("[:") {
        return true;
    }
    let not = set.starts_with(['!', '^']);
    let set: Vec<char> = set.chars().skip(usize::from(not)).collect();
    let mut hit = false;
    let mut i = 0;
    while i < set.len() {
        if i + 2 < set.len() && set[i + 1] == '-' {
            hit |= set[i] <= c && c <= set[i + 2];
            i += 3;
        } else {
            hit |= set[i] == c;
            i += 1;
        }
    }
    hit != not
}

/// 確定的字；裡面的記號換回「看不出來」。
fn text_parts(text: &str) -> Vec<Part> {
    let mut out = Vec::new();
    for (i, t) in text.split(MARK).enumerate() {
        if i > 0 {
            out.push(Part::Unknown);
        }
        out.push(Part::Text(t.to_string()));
    }
    out
}

/// 沒加引號的字：`*`、`?`、`[…]` 是樣式。
fn glob_parts(text: &str) -> Vec<Part> {
    let mut out = Vec::new();
    let mut plain = String::new();
    let mut rest = text;
    let mut dead = usize::MAX; // 剩這麼長以上時，`[` 後面都找不到 `]`：找過就不再找，不然很多個 `[` 會很慢。
    while let Some(c) = rest.chars().next() {
        let len = match c {
            '*' | '?' => 1,
            '[' if dead != usize::MAX && rest.len() > dead => 0,
            '[' => {
                let mut after = rest[1..].char_indices();
                let end = after.find(|(i, c)| (*c == ']' && *i > 0) || ['/', ' '].contains(c));
                match end {
                    Some((i, ']')) => i + 2,
                    _ => {
                        dead = rest.len() - end.map_or(rest.len(), |(i, _)| i + 1);
                        0
                    }
                }
            }
            _ => 0,
        };
        if len == 0 {
            plain.push(c);
            rest = &rest[c.len_utf8()..];
            continue;
        }
        out.extend(text_parts(&std::mem::take(&mut plain)));
        out.push(Part::Glob(rest[..len].to_string()));
        rest = &rest[len..];
    }
    out.extend(text_parts(&plain));
    out
}

/// 一次可能叫某個程式的地方。
#[derive(Debug, Clone)]
pub struct Call<'a> {
    pub run: &'a Run,
    /// 程式後面的字。
    pub args: Vec<Word>,
    /// 確定叫的是它；`false` 是「可能是」（程式名看不出來、或它只是別的程式的一個參數）。
    pub sure: bool,
}

impl Line {
    /// 每一次可能叫 `program` 的地方（包在 `timeout`、`env`、`xargs`、`find -exec` 後面的也算）。
    pub fn calls<'a>(&'a self, program: &str) -> Vec<Call<'a>> {
        let one = |run: &'a Run| {
            let found = find(&run.words, program);
            (found.into_iter()).map(move |(args, sure)| Call { run, args, sure })
        };
        self.runs.iter().flat_map(one).collect()
    }
}

impl Run {
    /// 真正的程式在第幾個字，與路上經過的外殼各在第幾個字：`timeout -s KILL 5 cat x` 是 4 與 `[0]`。
    /// 只剩外殼自己（`xargs`、`uv sync`）時程式就是它。`calls` 答「可能叫了誰」、寧可多列；這支只給一個答案，
    /// 用來分「哪幾個字是這支程式的參數」。`words` 是空的時候回 0。
    pub fn program(&self) -> (usize, Vec<usize>) {
        let (mut at, mut shells) = (0, Vec::new());
        while let Some(next) = self.after_shell(at) {
            shells.push(at);
            at = next;
        }
        (at, shells)
    }

    /// 第 `at` 個字是外殼時，它要執行的程式在第幾個字；不是外殼、或後面沒有程式回 `None`。
    fn after_shell(&self, at: usize) -> Option<usize> {
        let name = self.words.get(at)?.base().text()?;
        let (_, valued) = SHELL_FLAGS.iter().find(|(n, _)| *n == name)?;
        // 程式前面還有幾個不是選項的字：`flock 檔 …`、`taskset 遮罩 …`、`uv run …`。
        let by_run = RUN_FIRST.contains(&name.as_str());
        let mut left = usize::from(by_run || ["flock", "taskset", "chrt"].contains(&name.as_str()));
        let mut j = at + 1;
        loop {
            let w = self.words.get(j)?;
            let number = |t: &str| t.trim_end_matches(['s', 'm', 'h', 'd']).parse::<f64>();
            if w.head().starts_with('-') {
                j += 1 + usize::from(w.text().is_some_and(|t| listed(valued, &t)));
            } else if (name == "env" && w.head().contains('='))
                || (name == "timeout" && number(w.head()).is_ok())
            {
                j += 1;
            } else if left == 0 {
                return Some(j);
            } else if by_run && !w.is("run") {
                return None;
            } else {
                left -= 1;
                j += 1;
            }
        }
    }
}

/// 後面要先接 `run` 才是在執行別的程式。
const RUN_FIRST: [&str; 4] = ["uv", "poetry", "pipenv", "pdm"];

/// `Run::program` 認得的外殼與它們帶值的選項。沒列到的外殼，後面的字當成它自己的參數：只會多擋。
const SHELL_FLAGS: &[(&str, &str)] = &[
    ("timeout", " -s -k --signal --kill-after "),
    ("nice", " -n --adjustment "),
    ("ionice", " -c -n -p "),
    ("env", " -u -C --unset --chdir "),
    ("sudo", " -u -g "),
    ("doas", " -u "),
    ("xargs", " -I -n -P -L -d -a -s -E "),
    ("strace", " -o -e -p -s "),
    ("flock", " -w -E "),
    (
        "uv",
        " --with -p --python --project --directory --color --cache-dir --config-file --index-url --extra --group --env-file ",
    ),
    ("npx", " -p --package "),
    ("stdbuf", " -i -o -e "),
    ("exec", " -a "),
    ("time", " -o -f "),
    ("nohup", ""),
    ("setsid", ""),
    ("command", ""),
    ("builtin", ""),
    ("chronic", ""),
    ("unshare", ""),
    ("busybox", ""),
    ("taskset", ""),
    ("poetry", " -C --directory --project "),
    ("pipenv", ""),
    ("pdm", " -p --project "),
    ("sshpass", " -p -f -d -P "),
    ("chrt", " -T -P -D "),
    ("dbus-run-session", " --config-file --dbus-daemon "),
    ("setpriv", ""),
    ("xvfb-run", " -n -s -f -e -w -p "),
];

/// 後面接「要執行的程式」的外殼。
pub const RUNNERS: &[&str] = &[
    "timeout",
    "nice",
    "ionice",
    "env",
    "sudo",
    "doas",
    "nohup",
    "setsid",
    "stdbuf",
    "time",
    "command",
    "builtin",
    "exec",
    "xargs",
    "chronic",
    "strace",
    "unshare",
    "systemd-run",
    "uv",
    "npx",
    "busybox",
    "flock",
    "parallel",
    "taskset",
    "poetry",
    "pipenv",
    "pdm",
    "sshpass",
    "chrt",
    "dbus-run-session",
    "setpriv",
    "xvfb-run",
];

/// 後面的字只是文字，不當程式找。
const TEXTS: &[&str] = &[
    "echo", "printf", "grep", "egrep", "fgrep", "rg", "ag", "sed", "awk", "jq", "man", "which",
    "type", "whereis", "apropos", "test", "[", "git", "gh",
];

const SHELLS: &[&str] = &["bash", "sh", "dash", "zsh", "ksh", "rbash", "ash", "fish"];

/// `git --list-cmds=main`（git 2.43）加 `lfs`、`subtree`；漏了新的只會多擋，不會漏放。
pub const GIT_COMMANDS: &str = " add am annotate apply archive bisect blame branch bugreport bundle \
cat-file check-attr check-ignore check-mailmap checkout checkout-index check-ref-format cherry \
cherry-pick clean clone column commit commit-graph commit-tree config count-objects credential \
credential-cache credential-store daemon describe diagnose diff diff-files diff-index difftool \
diff-tree fast-export fast-import fetch fetch-pack filter-branch fmt-merge-msg for-each-ref \
for-each-repo format-patch fsck fsck-objects gc get-tar-commit-id grep hash-object help hook \
http-backend http-fetch http-push imap-send index-pack init init-db instaweb interpret-trailers lfs \
log ls-files ls-remote ls-tree mailinfo mailsplit maintenance merge merge-base merge-file \
merge-index merge-octopus merge-one-file merge-ours merge-recursive merge-resolve merge-subtree \
mergetool merge-tree mktag mktree multi-pack-index mv name-rev notes pack-objects pack-redundant \
pack-refs patch-id pickaxe prune prune-packed pull push quiltimport range-diff read-tree rebase \
receive-pack reflog remote remote-ext remote-fd remote-ftp remote-ftps remote-http remote-https \
repack replace request-pull rerere reset restore revert rev-list rev-parse rm send-email send-pack \
shell shortlog show show-branch show-index show-ref sparse-checkout stage stash status stripspace \
submodule subtree svn switch symbolic-ref tag unpack-file unpack-objects update-index update-ref \
update-server-info upload-archive upload-pack var verify-commit verify-pack verify-tag version \
whatchanged worktree write-tree ";

/// `list` 是用空白隔開、頭尾也有空白的清單。
pub fn listed(list: &str, name: &str) -> bool {
    !name.is_empty() && !name.contains(' ') && list.contains(&format!(" {name} "))
}

fn is_name(s: &str) -> bool {
    let word = |c: char| c.is_ascii_alphanumeric() || c == '_';
    s.chars().all(word) && s.starts_with(|c: char| !c.is_ascii_digit())
}

/// `X=…` 這種字：變數名與值。
fn assigned(w: &Word) -> Option<(String, Word)> {
    let name = w.head().split_once('=')?.0.to_string();
    let value = w.after(&format!("{name}="))?;
    is_name(&name).then_some((name, value))
}

/// 每一次可能叫 `name` 的地方：後面的字、確不確定。
fn find(words: &[Word], name: &str) -> Vec<(Vec<Word>, bool)> {
    search(words, name, true)
}

/// 看得出印什麼的那幾支。
const PRINTERS: [&str; 5] = ["echo", "printf", "cat", "tee", "mktemp"];

/// 這段字裡有沒有把認得的那幾個名字定義成函式（`echo() {…}`、`function echo {…}`）。只看字面：迴圈裡先叫後定義的
/// 也要算，寫在引號、註解裡的多算進來沒關係：只多看一種「看不出來」，原本印的字照看
/// （同一個指令裡九個以上時組合太多，整個當成看不出來）。
fn redefined(src: &str) -> Vec<&'static str> {
    let src = src.replace("\\\n", "");
    let defines = |name: &&str| {
        src.match_indices(name).any(|(at, _)| {
            let after = src[at + name.len()..].trim_start();
            let paren = after.strip_prefix('(').map(str::trim_start);
            paren.is_some_and(|s| s.starts_with(')'))
                || src[..at]
                    .trim_end_matches([' ', '\t'])
                    .ends_with("function")
        })
    };
    PRINTERS.into_iter().filter(|n| defines(n)).collect()
}

/// 同 `find`，不算整個程式名都看不出來的：不然每個 `$X …` 都會被當成 `eval`、`ssh`… 各拆一次。
fn named(words: &[Word], name: &str) -> Vec<(Vec<Word>, bool)> {
    search(words, name, false)
}

fn search(words: &[Word], name: &str, guess: bool) -> Vec<(Vec<Word>, bool)> {
    let mut f = Find {
        words,
        name,
        guess,
        seen: BTreeSet::new(),
        out: Vec::new(),
    };
    f.at(0, true);
    let Some(first) = words.first().map(Word::base) else {
        return f.out;
    };
    let asks = words.get(1).is_some_and(|w| w.is("-v") || w.is("-V"));
    let text = first.text().unwrap_or_default();
    if TEXTS.contains(&text.as_str()) || text == "find" || (text == "command" && asks) {
        return f.out;
    }
    for (i, w) in words.iter().enumerate().skip(1) {
        if !f.seen.contains(&i) && w.base().is(name) {
            f.out.push((words[i + 1..].to_vec(), false));
        }
    }
    f.out
}

/// `search` 最多會抄多少：每個可能是程式的地方都抄一份後面的字。同一個名字（或看不出來的字）出現幾次就抄幾份，
/// `$X $X …` 幾千個會吃光呼叫者的記憶體。
fn copies(words: &[Word]) -> usize {
    let size: usize = words.iter().map(|w| w.parts.len() + w.size() / 16).sum();
    let first = words.first().and_then(|w| w.base().text());
    if first.is_some_and(|t| TEXTS.contains(&t.as_str())) {
        return size; // `git add 檔 檔 …`：後面的字不當程式找。
    }
    let mut times: BTreeMap<Word, usize> = BTreeMap::new();
    for w in words {
        let mut base = w.base();
        if base.parts.iter().any(|p| !matches!(p, Part::Text(_))) {
            base = Word::unknown();
        } else if base.head().starts_with("git-") {
            base = Word::new("git"); // 找 `git` 時每個 `git-x` 都算。
        }
        *times.entry(base).or_default() += 1;
    }
    let vague = times.get(&Word::unknown()).copied().unwrap_or(0);
    let most = times.values().max().copied().unwrap_or(0) + vague;
    most * size
}

/// 這個指令是 shell 自己的 `name` 時，後面的字：前面只能是 `builtin`、`command`、`time`。
/// `npx eslint .` 的 `.` 不算，`npx`、`env` 叫不動 shell 自己的指令。
fn own<'a>(words: &'a [Word], name: &str) -> Option<&'a [Word]> {
    let at = (words.iter()).position(|w| {
        !["builtin", "command", "time"].iter().any(|x| w.is(x)) && !w.head().starts_with('-')
    })?;
    words[at].is(name).then(|| &words[at + 1..])
}

struct Find<'a> {
    words: &'a [Word],
    name: &'a str,
    guess: bool,
    seen: BTreeSet<usize>,
    out: Vec<(Vec<Word>, bool)>,
}

impl Find<'_> {
    /// 第 `i` 個字是程式時。
    fn at(&mut self, i: usize, sure: bool) {
        let Some(w) = self.words.get(i) else { return };
        if !self.seen.insert(i) {
            return;
        }
        let base = w.base();
        let args = &self.words[i + 1..];
        if base.parts == [Part::Unknown] {
            if self.guess {
                self.out.push((args.to_vec(), false));
            }
            return;
        }
        if base.may_be(self.name) {
            let clear = !base.parts.contains(&Part::Unknown);
            return self.out.push((args.to_vec(), sure && clear));
        }
        let Some(text) = base.text() else { return };
        if let Some(sub) = text.strip_prefix("git-").filter(|_| self.name == "git") {
            if listed(GIT_COMMANDS, sub) || sub.starts_with("credential-") {
                let mut all = vec![Word::new(sub)];
                all.extend(args.iter().cloned());
                self.out.push((all, sure));
            }
        } else if text == "find" {
            for j in i + 1..self.words.len() {
                if is_exec(&self.words[j]) {
                    self.at(j + 1, sure);
                }
            }
        } else if RUNNERS.contains(&text.as_str())
            && (text != "command" || !args.first().is_some_and(|w| w.is("-v") || w.is("-V")))
        {
            self.after_runner(i, &text, sure);
        }
    }

    /// 外殼後面，中間只隔著選項、選項的值、`X=…`、數字的那幾個字都可能是程式。
    fn after_runner(&mut self, i: usize, runner: &str, sure: bool) {
        let mut by_run = RUN_FIRST.contains(&runner);
        let mut skip =
            usize::from(["flock", "busybox", "npx", "taskset", "chrt"].contains(&runner));
        for j in i + 1..self.words.len() {
            let w = &self.words[j];
            let head = w.head();
            let number = |t: &str| {
                t.trim_end_matches(['s', 'm', 'h', 'd'])
                    .parse::<f64>()
                    .is_ok()
            };
            if head.starts_with('-')
                || assigned(w).is_some()
                || w.text().is_some_and(|t| number(&t))
            {
                continue;
            }
            let of_option = j > i + 1 && self.words[j - 1].head().starts_with('-');
            // `poetry add docker` 是裝套件，不是在執行它。
            if by_run && !of_option && !w.is("run") {
                return;
            }
            if by_run {
                by_run = !w.is("run");
                continue;
            }
            self.at(j, sure);
            if of_option || w.parts.first() == Some(&Part::Unknown) {
                continue;
            }
            if skip == 0 {
                return;
            }
            skip -= 1;
        }
    }
}

fn is_exec(w: &Word) -> bool {
    ["-exec", "-execdir", "-ok", "-okdir"]
        .iter()
        .any(|x| w.is(x))
}

/// 一個旗標：`name` 含開頭的 `-` 或 `--`。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Flag {
    pub name: String,
    pub value: Option<Word>,
}

/// 這個 `mktemp` 確定會開在 `/tmp` 底下、而且會成功：沒成功印出空字，`$T/home/…` 就變成 `/home/…`。
fn in_tmp(run: &Run) -> bool {
    let args: Option<Vec<String>> = run.words.iter().skip(1).map(Word::text).collect();
    let moved = (run.set.iter()).any(|(name, _)| ["TMPDIR", "PATH"].contains(&name.as_str()));
    let Some(args) = args.filter(|_| !moved) else {
        return false;
    };
    let (flags, names): (Vec<_>, Vec<_>) = args.iter().partition(|a| a.starts_with('-'));
    let known =
        |f: &&String| ["-d", "-q", "-t", "-dt", "--directory", "--quiet"].contains(&f.as_str());
    let tagged = flags.iter().any(|f| *f == "-t" || *f == "-dt");
    let good = |n: &String| {
        let name = if tagged {
            Some(n.as_str())
        } else {
            n.strip_prefix("/tmp/")
        };
        name.is_some_and(|n| n.ends_with("XXX") && !n.contains('/'))
    };
    flags.iter().all(known)
        && match names[..] {
            [] => !tagged,
            [one] => good(one),
            _ => false,
        }
}

/// 這個選項後面的那個字是不是它的值。併寫的看最後一個字母：`-qp foreman` 等於 `-q -p foreman`。
pub fn takes_value(option: &Word, valued: &[&str]) -> bool {
    let Some(t) = option.text() else { return false };
    let short = t.starts_with('-') && !t.starts_with("--");
    let last = t.chars().last().map(|c| format!("-{c}"));
    valued.contains(&t.as_str()) || (short && last.is_some_and(|l| valued.contains(&l.as_str())))
}

/// 旗標與其他參數分開；短旗標併寫拆開（`-sXPUT` → `-s`、`-X PUT`），`--method PUT` 與 `--method=PUT` 一樣；
/// `--` 之後都是其他參數。`valued` 是帶值的旗標。開頭看不出來、可能是旗標的字：放進旗標（`name` 空的、`value` 是那個字），
/// 同時也放進其他參數，看路徑的人才找得到。
pub fn flags(args: &[Word], valued: &[&str]) -> (Vec<Flag>, Vec<Word>) {
    let (mut out, mut rest) = (Vec::new(), Vec::new());
    let flag = |name: &str, value| Flag {
        name: name.to_string(),
        value,
    };
    let mut list = args.iter();
    while let Some(w) = list.next() {
        let head = w.head();
        if w.is("--") {
            rest.extend(list.cloned());
            break;
        }
        if head.is_empty() && !w.parts.is_empty() {
            out.push(flag("", Some(w.clone())));
            rest.push(w.clone());
        } else if !head.starts_with('-') || w.is("-") {
            rest.push(w.clone());
        } else if head.starts_with("--") {
            if !head.contains('=') && w.text().is_none() {
                // `--meth$A`：哪個旗標看不出來。
                out.push(flag("", Some(w.clone())));
                rest.push(w.clone());
            } else if let Some((name, _)) = head.split_once('=') {
                out.push(flag(name, w.after(&format!("{name}="))));
            } else if valued.contains(&head) {
                out.push(flag(head, list.next().cloned()));
            } else {
                out.push(flag(head, None));
            }
        } else {
            let mut left = w.after("-").unwrap_or_default();
            while let Some(c) = left.head().chars().next() {
                let name = format!("-{c}");
                left = left.after(&c.to_string()).unwrap_or_default();
                if valued.contains(&name.as_str()) {
                    let joined = !left.parts.is_empty();
                    let value = if joined {
                        Some(left)
                    } else {
                        list.next().cloned()
                    };
                    out.push(flag(&name, value));
                    left = Word::default();
                } else {
                    out.push(flag(&name, None));
                }
            }
            if !left.parts.is_empty() {
                out.push(flag("", Some(left)));
            }
        }
    }
    (out, rest)
}

// ---- 走語法樹 ----

enum Fail {
    /// 讀不懂：猜的外殼（`sure: false`）裡面碰到就跳過那一段。
    Read(String),
    /// 超過上限：一律往外丟。
    Limit(String),
}

type Done<T = ()> = Result<T, Fail>;

fn unread<T>(why: &str) -> Done<T> {
    Err(Fail::Read(why.to_string()))
}

/// 展開到一半的一段：字、沒加引號的變數值裡的空白（切成兩個字）、有引號（空的也留著）。
#[derive(Clone)]
enum Bit {
    Part(Part),
    Space,
    Keep,
}

impl Bit {
    fn size(&self) -> usize {
        match self {
            Bit::Part(Part::Text(t) | Part::Glob(t)) => 1 + t.len(),
            _ => 1,
        }
    }
}

/// 變數與陣列（`Reader` 的 `vars`、`arrays`）。
type Known = (
    BTreeMap<String, Option<Vec<Word>>>,
    BTreeMap<String, Alts<Word>>,
);

/// 幾種可能的展開。
type Alts<T> = Vec<Vec<T>>;

/// 函式本體留到整行走完再看：那時候同一行裡的變數與 `cd` 過的地方都知道了。
struct Later {
    def: ast::FunctionDefinition,
    wraps: Vec<Wrap>,
    depth: usize,
    shells: usize,
    order: usize,
}

struct Reader {
    home: String,
    /// 變數給過的每一個值；`None` 是看不出來。
    vars: BTreeMap<String, Option<Vec<Word>>>,
    arrays: BTreeMap<String, Alts<Word>>,
    unset: Vec<Word>,
    dirs: Arc<[Word]>,
    /// 見 `Run::here`。
    here: Option<Word>,
    /// 上一個資料夾（`cd -` 會回去的）；拿不準是 `None`。
    before: Option<Word>,
    /// 整行出現過的全部資料夾（函式本體用）。
    all_dirs: Vec<Word>,
    /// 前面的數字是出現順序：函式本體晚點才拆，靠它排回定義的地方。
    runs: Vec<(usize, Run)>,
    next: usize,
    later: VecDeque<Later>,
    /// 這一行（含 `eval`、`bash -c` 裡面）自己定義過哪幾個認得的名字（`echo`…）：印什麼就看不出來了。
    fakes: BTreeSet<&'static str>,
    /// 用過 `declare -n`：變數可能指到別的變數，全部看不出來。
    blind: bool,
    /// 改過 `IFS`：沒加引號的變數不知道怎麼切。
    ifs: bool,
    /// 指令前面的 `X=…`：那個指令是函式時，函式裡看得到。
    extra: Vec<(String, Vec<Word>, bool)>,
    aliases: BTreeMap<String, Vec<Word>>,
    /// 正在試走函式本體（只看它改哪些變數、`cd` 去哪）：不排進 `later`。
    trying: bool,
    /// 正在走函式本體：`runs` 都排在這個位置。
    pinned: Option<usize>,
    wraps: Vec<Wrap>,
    stdin: Option<Arc<Word>>,
    depth: usize,
    /// 正在走可能沒跑、或另開一個 shell 的一段。
    unsure: bool,
    /// `cd` 可能不是原本的 `cd`（函式、別名、`shopt`）。
    strange: bool,
    /// 試走函式時，在別的地方 `return` 過。
    fled: bool,
    /// 試走函式、`trap` 的字串時換過資料夾。
    walked: bool,
    /// 定義過會換資料夾的函式：叫它之後 `cd -` 回哪裡就不知道了。
    roams: bool,
    /// 標準輸出轉到別處：`$(echo 字 >&2)` 印不出字。
    quiet: bool,
    shells: usize,
    cost: usize,
    /// 到這個時間還沒走完就自己停：外面等不到就不等了，不能留一條一直跑的執行緒。
    until: Instant,
    /// 多值的變數改當看不出來（展開超過 `MAX_ALTS` 時重來一次）。
    single: bool,
    /// 剛剛有展開超過 `MAX_ALTS`。
    wide: bool,
}

fn options() -> ParserOptions {
    ParserOptions {
        // 真的 Bash 是關的，開著會把 `!(指令)` 讀成一個字。
        enable_extended_globbing: false,
        ..ParserOptions::default()
    }
}

impl Reader {
    fn new(cwd: &Path, home: &Path, patience: Duration) -> Reader {
        let cwd = Word::new(&cwd.to_string_lossy());
        Reader {
            home: home.to_string_lossy().into_owned(),
            vars: BTreeMap::new(),
            arrays: BTreeMap::new(),
            unset: Vec::new(),
            dirs: Arc::from([cwd.clone()]),
            here: Some(cwd.clone()),
            before: None,
            all_dirs: vec![cwd],
            runs: Vec::new(),
            next: 0,
            later: VecDeque::new(),
            fakes: BTreeSet::new(),
            blind: false,
            ifs: false,
            extra: Vec::new(),
            aliases: BTreeMap::new(),
            trying: false,
            pinned: None,
            wraps: Vec::new(),
            stdin: None,
            depth: 0,
            unsure: false,
            strange: false,
            fled: false,
            walked: false,
            roams: false,
            quiet: false,
            shells: 0,
            cost: 0,
            until: Instant::now() + patience,
            single: false,
            wide: false,
        }
    }

    fn spend(&mut self, n: usize) -> Done {
        self.cost += n + 1;
        if self.cost > MAX_COST || self.runs.len() > MAX_RUNS {
            return Err(Fail::Limit(TOO_MANY.to_string()));
        }
        // 最後防線，沒有測試會紅：別的上限都該先擋住。
        if Instant::now() > self.until {
            return Err(Fail::Limit(TOO_LONG.to_string()));
        }
        Ok(())
    }

    /// 抄一份變數與陣列：長度也算花費，不然一個很長的陣列配很多個短指令會一直抄。
    fn copied(&mut self) -> Done<Known> {
        let vars = self.vars.values().flatten().flatten();
        let all = vars.chain(self.arrays.values().flatten().flatten());
        let size: usize = all.map(|w| 1 + w.size() / 64).sum();
        self.spend(size / 4)?;
        Ok((self.vars.clone(), self.arrays.clone()))
    }

    /// 組出來的字也要花費：不然 `V1=$V0$V0; V2=$V1$V1; …` 每個只有一個值，長度卻一路加倍。
    fn weigh<'a>(&mut self, words: impl IntoIterator<Item = &'a Word>) -> Done {
        let mut total = 0;
        for w in words {
            let n = w.size();
            if n > MAX_WORD {
                return Err(Fail::Limit("展開出來的字太長".to_string()));
            }
            total += w.parts.len() + n / 4;
        }
        self.spend(total)
    }

    /// 包一層再走；出來時還原。`fork` 是另開一個 shell（裡面的 `cd` 不影響外面）。
    fn inside(&mut self, wrap: Wrap, fork: bool, go: impl FnOnce(&mut Self) -> Done) -> Done {
        if self.depth >= MAX_DEPTH {
            return Err(Fail::Limit(format!("疊超過 {MAX_DEPTH} 層")));
        }
        let (dirs, stdin) = (self.dirs.clone(), self.stdin.clone());
        let here = (self.here.clone(), self.before.clone());
        self.depth += 1;
        self.wraps.push(wrap);
        let (deep, walked) = (self.unsure, self.walked);
        self.unsure |= fork;
        let done = go(self);
        self.unsure = deep;
        self.wraps.pop();
        self.depth -= 1;
        self.stdin = stdin;
        if fork {
            self.dirs = dirs;
            self.walked = walked;
            (self.here, self.before) = here;
        }
        done
    }

    fn program(&mut self, src: &str) -> Done {
        if src.contains('\0') {
            return unread("有 NUL 字元");
        }
        if too_deep(src) {
            return Err(Fail::Limit("括號、if、迴圈疊太多層".to_string()));
        }
        let parsed = Parser::new(std::io::Cursor::new(src.as_bytes()), &options()).parse_program();
        let program = parsed.map_err(|e| Fail::Read(short(&e.to_string())))?;
        check(src, &program)?;
        self.fakes.extend(redefined(src));
        self.spend(src.len() / 8)?; // 迴圈裡反覆餵同一大段文字，每次都要重新解析。
        for list in &program.complete_commands {
            self.list(list)?;
        }
        Ok(())
    }

    /// 變數可能在看不到的地方被改過：全部看不出來。
    fn forget(&mut self) {
        self.vars.values_mut().for_each(|v| *v = None);
        for name in std::mem::take(&mut self.arrays).into_keys() {
            self.vars.insert(name, None);
        }
    }

    fn functions(&mut self) -> Done {
        for (name, values, append) in std::mem::take(&mut self.extra) {
            self.assign(&name, values, append);
        }
        while let Some(f) = self.later.pop_front() {
            self.dirs = Arc::from(self.all_dirs.as_slice());
            self.lose();
            self.wraps = f.wraps;
            (self.depth, self.shells) = (f.depth, f.shells);
            self.pinned = Some(f.order);
            self.stdin = None;
            self.function_body(&f.def)?;
        }
        Ok(())
    }

    fn function_body(&mut self, def: &ast::FunctionDefinition) -> Done {
        let wrap = Wrap::Function(def.fname.value.clone());
        self.inside(wrap, false, |r| {
            r.block_redirects(def.body.1.as_ref())?;
            r.compound(&def.body.0)
        })
    }

    /// 可能沒跑、可能跑好幾次的一段：走完不在原地，`here` 就拿不準（連裡面那幾個 `Run` 一起）。
    fn maybe(&mut self, go: impl FnOnce(&mut Self) -> Done) -> Done {
        let (was, from) = ((self.here.clone(), self.before.clone()), self.runs.len());
        let deep = std::mem::replace(&mut self.unsure, true);
        go(self)?;
        self.unsure = deep;
        let at = |w: &Option<Word>| w.as_ref().map(Word::tidy);
        if at(&was.0) == at(&self.here) {
            let same = at(&was.1) == at(&self.before);
            (self.here, self.before) = (was.0, was.1.filter(|_| same));
        } else {
            self.lose();
            self.runs[from..]
                .iter_mut()
                .for_each(|(_, r)| r.here = None);
        }
        Ok(())
    }

    /// 可能換到任何地方。
    fn anywhere(&mut self) -> Done {
        let any = [Word::unknown()];
        self.set_dirs(merged(&self.dirs, &any))?;
        self.all_dirs = merged(&self.all_dirs, &any);
        Ok(())
    }

    fn lose(&mut self) {
        (self.here, self.before) = (None, None);
    }

    fn list(&mut self, list: &ast::CompoundList) -> Done {
        for ast::CompoundListItem(and_or, end) in &list.0 {
            self.spend(4)?; // 不起程式的（`((1))`）也要時間，算 1 的話幾萬個要跑一秒。
            let fork = matches!(end, ast::SeparatorOperator::Async);
            let here = (self.here.clone(), self.before.clone());
            let outside = self.unsure;
            self.unsure |= fork; // `{ X=a; } &` 改的不會留到外面。
            self.pipeline(&and_or.first)?;
            let at = |w: &Option<Word>| w.as_ref().map(Word::tidy);
            let mut moved = false;
            let mut passed = vec![at(&self.here)];
            self.unsure |= !and_or.additional.is_empty();
            for more in &and_or.additional {
                match more {
                    ast::AndOr::And(p) => {
                        let was = (at(&self.here), at(&self.before));
                        self.pipeline(p)?;
                        moved |= was != (at(&self.here), at(&self.before));
                        passed.push(at(&self.here));
                    }
                    ast::AndOr::Or(p) => {
                        // 前面換過資料夾時，走到這裡不知道換了沒有。
                        let (from, left) = (self.runs.len(), at(&here.0) != at(&self.here));
                        self.maybe(|r| r.pipeline(p))?;
                        (self.runs[from..].iter_mut().filter(|_| left))
                            .for_each(|(_, r)| r.here = None);
                    }
                }
            }
            self.unsure = outside;
            // `cd .. && make && cd j1`：中間那個失敗就停在外面。中途都在原地底下的不要緊。
            let start = at(&here.0).and_then(|w| w.text()).unwrap_or_default();
            let under = |w: &Option<Word>| {
                let text = w.as_ref().and_then(Word::text).unwrap_or_default();
                text == start || text.starts_with(&format!("{start}/"))
            };
            if moved && (at(&here.0) != at(&self.here) || !passed.iter().all(under)) {
                self.lose();
            } else if moved {
                self.before = None;
            }
            if fork {
                (self.here, self.before) = here;
            }
        }
        Ok(())
    }

    fn pipeline(&mut self, p: &ast::Pipeline) -> Done {
        let outer = self.stdin.clone();
        for (i, c) in p.seq.iter().enumerate() {
            let from = self.runs.len();
            let here = (self.here.clone(), self.before.clone());
            let deep = self.unsure;
            self.unsure |= p.seq.len() > 1;
            self.command(c)?;
            self.unsure = deep;
            if p.seq.len() > 1 {
                // `shopt -s lastpipe` 時最後一段的 `cd` 會留下來。
                let stays = self.strange && self.here != here.0;
                (self.here, self.before) = here;
                if stays {
                    self.lose();
                }
            }
            if i + 1 < p.seq.len() {
                self.stdin = self.output(from)?;
            }
        }
        self.stdin = outer;
        Ok(())
    }

    /// `from` 之後那幾個 `Run` 印得出什麼：只認 `echo`、`printf`、`cat`、`tee`。
    /// 有的轉到別處時（`>&2`）：全部都印、只有沒轉的、每個各自一行都看；超過兩個印東西的，組合太多，再加一行看不出來的；
    /// 名字可能被換成別的函式時（`fakes`）也加，原本的照看。
    fn output(&mut self, from: usize) -> Done<Option<Arc<Word>>> {
        let (mut all, mut loud, mut each): (Vec<Part>, Vec<Part>, Vec<Word>) = Default::default();
        let (mut quiet, mut printed, mut faked) = (false, 0, false);
        for i in from..self.runs.len() {
            let run = &self.runs[i].1;
            let inner = run.wraps.get(self.wraps.len()..).unwrap_or_default();
            if inner.contains(&Wrap::Subst) {
                continue; // `$(…)` 裡印的進了那個字，不在這裡。
            }
            faked |= self.fakes.iter().any(|f| !find(&run.words, f).is_empty());
            let said = |name: &str| (find(&run.words, name).into_iter()).find(|(_, sure)| *sure);
            let mut out: Vec<Part> = Vec::new();
            if let Some((args, _)) = said("echo") {
                let raw = args.iter().take_while(|w| is_echo_flag(w)).count();
                let escapes = args[..raw].iter().any(|w| w.head().contains('e'));
                let line = spaced(&args[raw..]);
                out.extend(if escapes { escaped(&line) } else { line }.parts);
                if !args[..raw].iter().any(|w| w.head().contains('n')) {
                    out.push(Part::Text("\n".to_string()));
                }
            } else if let Some((args, _)) = said("printf") {
                out.extend(printed_by(&args).parts);
            } else if said("cat").or_else(|| said("tee")).is_some() {
                out.extend(run.stdin.iter().flat_map(|w| w.parts.clone()));
            }
            if !run.quiet {
                loud.extend(out.iter().cloned());
            }
            quiet |= run.quiet && !out.is_empty();
            printed += usize::from(!out.is_empty());
            // `echo a | { cat; cat; } | { cat; cat; } | …` 每過一段就加倍。
            let size: usize = out.iter().map(Part::size).sum();
            each.push(Word::from_parts(out.iter().cloned()));
            all.extend(out);
            self.spend(size / 4)?;
        }
        let mut kinds = vec![Word::from_parts(all)];
        if quiet {
            kinds.push(Word::from_parts(loud));
            kinds.append(&mut each);
        }
        if faked || (quiet && printed > 2) {
            kinds.push(Word::unknown());
        }
        let out = lines(kinds);
        Ok((!out.parts.is_empty()).then(|| Arc::new(out)))
    }

    fn command(&mut self, c: &Command) -> Done {
        match c {
            Command::Simple(s) => self.simple(s),
            Command::Compound(c, redirects) => {
                let was = (self.stdin.clone(), self.quiet);
                self.block_redirects(redirects.as_ref())?;
                self.compound(c)?;
                (self.stdin, self.quiet) = was;
                Ok(())
            }
            Command::Function(def) => {
                let order = self.pinned.unwrap_or(self.next * 2);
                // 先試走一次：它改的變數往後都看不出來，`cd` 過的地方往後都可能在。
                let runs = self.runs.len();
                let (vars, arrays) = self.copied()?;
                let trying = std::mem::replace(&mut self.trying, true);
                let was = (self.here.clone(), self.before.take());
                let from = Some(Word::new(NOWHERE));
                self.here = from.clone();
                let deep = std::mem::replace(&mut self.unsure, true);
                let fled = std::mem::replace(&mut self.fled, false);
                let walked = std::mem::replace(&mut self.walked, false);
                self.function_body(def)?;
                let walks = std::mem::replace(&mut self.walked, walked);
                self.walked |= walks;
                self.roams |= walks;
                self.unsure = deep;
                let left = std::mem::replace(&mut self.fled, fled);
                // 裡面 `cd $D`：叫它的時候 `D` 可能已經換了值，去哪都有可能。
                let vague = walks && def.to_string().contains('$');
                if self.here.as_ref().map(Word::tidy) == from && !left && !vague {
                    (self.here, self.before) = was;
                } else {
                    self.lose();
                }
                if vague {
                    self.anywhere()?;
                }
                self.trying = trying;
                self.drop_changed(&arrays);
                self.strange |= ["cd", "pushd", "popd"].contains(&def.fname.value.as_str());
                self.runs.truncate(runs);
                for (name, value) in &mut self.vars {
                    if vars.get(name) != Some(value) {
                        *value = None;
                    }
                }
                if !self.trying {
                    self.later.push_back(Later {
                        def: def.clone(),
                        wraps: self.wraps.clone(),
                        depth: self.depth,
                        shells: self.shells,
                        order,
                    });
                }
                Ok(())
            }
        }
    }

    fn compound(&mut self, c: &CompoundCommand) -> Done {
        match c {
            CompoundCommand::Arithmetic(a) => {
                self.sums(&a.expr.value);
                self.inner_only(&a.expr.value)
            }
            CompoundCommand::ArithmeticForClause(f) => self.inside(Wrap::Loop, false, |r| {
                for e in [&f.initializer, &f.condition, &f.updater]
                    .into_iter()
                    .flatten()
                {
                    r.sums(&e.value);
                    r.inner_only(&e.value)?;
                }
                r.maybe(|r| r.repeat(|r| r.list(&f.body.list)))
            }),
            CompoundCommand::BraceGroup(b) => self.inside(Wrap::Brace, false, |r| r.list(&b.list)),
            CompoundCommand::Subshell(s) => self.inside(Wrap::Subshell, true, |r| r.list(&s.list)),
            CompoundCommand::ForClause(f) => self.inside(Wrap::Loop, false, |r| r.for_loop(f)),
            CompoundCommand::CaseClause(c) => self.inside(Wrap::If, false, |r| {
                r.scalar(&c.value.value)?;
                for item in &c.cases {
                    for p in &item.patterns {
                        r.scalar(&p.value)?;
                    }
                    if let Some(body) = &item.cmd {
                        r.maybe(|r| r.list(body))?;
                    }
                }
                Ok(())
            }),
            CompoundCommand::IfClause(i) => self.inside(Wrap::If, false, |r| {
                let at = |r: &Reader| r.here.as_ref().map(Word::tidy);
                let was = at(r);
                r.list(&i.condition)?;
                let moved = at(r) != was;
                r.maybe(|r| r.list(&i.then))?;
                let from = r.runs.len();
                for e in i.elses.iter().flatten() {
                    if let Some(c) = &e.condition {
                        r.maybe(|r| r.list(c))?;
                    }
                    r.maybe(|r| r.list(&e.body))?;
                }
                // `if cd web; then …; else …`：走到 `else` 就是 `cd` 沒成功。
                (r.runs[from..].iter_mut().filter(|_| moved)).for_each(|(_, r)| r.here = None);
                Ok(())
            }),
            CompoundCommand::WhileClause(w) | CompoundCommand::UntilClause(w) => {
                self.inside(Wrap::Loop, false, |r| {
                    r.maybe(|r| {
                        r.repeat(|r| {
                            r.list(&w.0)?;
                            r.list(&w.1.list)
                        })
                    })
                })
            }
            CompoundCommand::Coprocess(c) => {
                self.inside(Wrap::Coproc, true, |r| r.command(&c.body))?;
                let name = c.name.as_ref().map_or("COPROC", |w| w.value.as_str());
                self.vars.insert(name.to_string(), None);
                self.arrays.remove(name);
                Ok(())
            }
            CompoundCommand::ExtendedTest(t) => self.test(&t.expr),
        }
    }

    fn test(&mut self, e: &ast::ExtendedTestExpr) -> Done {
        use ast::ExtendedTestExpr as E;
        match e {
            E::And(a, b) | E::Or(a, b) => {
                self.test(a)?;
                self.test(b)
            }
            E::Not(a) | E::Parenthesized(a) => self.test(a),
            E::UnaryTest(_, w) => self.inner_only(&w.value),
            E::BinaryTest(_, a, b) => {
                self.inner_only(&a.value)?;
                self.inner_only(&b.value)
            }
        }
    }

    /// 看不出圈數的迴圈：裡面改了變數的話，下一圈開頭就看得到，所以再走一次。
    fn repeat(&mut self, mut go: impl FnMut(&mut Self) -> Done) -> Done {
        let runs = self.runs.len();
        for turn in 0.. {
            let (vars, arrays) = self.copied()?;
            self.runs.truncate(runs);
            go(self)?;
            self.drop_changed(&arrays);
            if self.vars == vars {
                break;
            }
            // 4 圈：一圈傳一個的平常不會超過三個變數。
            if turn >= 4 {
                // `A=$B; B=$C; …` 一圈傳一個：還在變的當看不出來。最後防線，沒有測試會紅：
                // 不設也會停（一個變數最多記 `MAX_LOOP` 個值），只是巢狀的迴圈會慢很多。
                for (name, value) in &mut self.vars {
                    if vars.get(name) != Some(value) {
                        *value = None;
                    }
                }
            }
        }
        Ok(())
    }

    fn for_loop(&mut self, f: &ast::ForClauseCommand) -> Done {
        let (mut values, mut twice): (Vec<Word>, Vec<Word>) = Default::default();
        for w in f.values.iter().flatten() {
            for v in self.fields(&w.value)?.into_iter().flatten() {
                match values.contains(&v) {
                    true => twice.push(v),
                    false => values.push(v),
                }
            }
        }
        let name = &f.variable_name;
        // 進來之前的值也留著：這個迴圈可能沒跑、在另一個 shell 裡，前面叫過的函式也看得到。
        let old = self.vars.get(name).cloned();
        let old = old.or_else(|| self.unsure.then(|| Some(vec![Word::default()])));
        if values.is_empty() || values.len() > MAX_LOOP {
            self.vars.insert(name.clone(), None);
            return self.maybe(|r| r.repeat(|r| r.list(&f.body.list)));
        }
        // 每一圈的資料夾都從迴圈開始時那份算起（不然 `cd $d; …; cd ..` 每圈加倍），出來時合起來。
        let start = self.dirs.clone();
        let mut after = start.to_vec();
        let mut last = Some(values.clone());
        for v in &values {
            self.dirs = start.clone();
            self.vars.insert(name.clone(), Some(vec![v.clone()]));
            // 樣式、看不出來的值可能有好幾個，清單裡重複的不只走一圈：都當圈數不定。
            let once = v.parts.iter().all(|p| matches!(p, Part::Text(_))) && !twice.contains(v);
            self.maybe(|r| match once {
                true => r.list(&f.body.list),
                false => r.repeat(|r| r.list(&f.body.list)),
            })?;
            if !Arc::ptr_eq(&start, &self.dirs) {
                after = merged(&after, &self.dirs);
            }
            match self.vars.get(name).cloned().flatten() {
                Some(more) => last.iter_mut().for_each(|l| l.extend(more.iter().cloned())),
                None => last = None,
            }
        }
        match old {
            Some(Some(old)) => last.iter_mut().for_each(|l| l.extend(old.iter().cloned())),
            Some(None) => last = None,
            None => {}
        }
        self.set_dirs(after)?;
        self.vars.insert(
            name.clone(),
            last.map(|mut l| {
                l.sort();
                l.dedup();
                l
            }),
        );
        Ok(())
    }

    /// 整塊的轉向：寫檔讀檔的記成一個沒有字的 `Run`；標準輸入給裡面用。
    fn block_redirects(&mut self, list: Option<&ast::RedirectList>) -> Done {
        let mut redirects = Vec::new();
        for r in list.iter().flat_map(|l| &l.0) {
            if let Some(input) = self.redirect(r, &mut redirects)? {
                self.stdin = Some(input);
            }
        }
        if redirects.is_empty() {
            return Ok(());
        }
        self.push(Vec::new(), &[], redirects, None)
    }

    /// 一個轉向；回標準輸入看得出來的內容。
    fn redirect(&mut self, r: &IoRedirect, out: &mut Vec<Redirect>) -> Done<Option<Arc<Word>>> {
        use ast::IoFileRedirectKind as K;
        self.quiet |= match r {
            IoRedirect::OutputAndError(..) => true,
            IoRedirect::File(fd, kind, _) => {
                fd.is_none_or(|n| n == 1) && !matches!(kind, K::Read | K::DuplicateInput)
            }
            _ => false,
        };
        let (writes, raw) = match r {
            IoRedirect::HereString(_, w) => {
                let all = self.scalar(&w.value)?;
                return Ok(Some(Arc::new(lines(all))));
            }
            IoRedirect::HereDocument(_, h) if h.requires_expansion => {
                let pieces = word::parse_heredoc(&h.doc.value, &options());
                let pieces = pieces.map_err(|e| Fail::Read(short(&e.to_string())))?;
                let all: Vec<Word> = self.pieces(&pieces, true)?.into_iter().map(glue).collect();
                self.weigh(&all)?;
                return Ok(Some(Arc::new(lines(all))));
            }
            IoRedirect::HereDocument(_, h) => return Ok(Some(Arc::new(Word::new(&h.doc.value)))),
            IoRedirect::OutputAndError(w, _) => (true, &w.value),
            IoRedirect::File(_, kind, to) => {
                let writes = !matches!(kind, K::Read | K::DuplicateInput);
                match to {
                    IoFileRedirectTarget::Fd(_) => return Ok(None),
                    IoFileRedirectTarget::ProcessSubstitution(_, s) => {
                        return self.process(s);
                    }
                    IoFileRedirectTarget::Duplicate(w)
                        if w.value.trim_end_matches('-').parse::<u32>().is_ok()
                            || w.value == "-" =>
                    {
                        return Ok(None);
                    }
                    IoFileRedirectTarget::Filename(w) | IoFileRedirectTarget::Duplicate(w) => {
                        (writes, &w.value)
                    }
                }
            }
        };
        let to = self.scalar(raw)?;
        out.extend(to.into_iter().map(|to| Redirect { writes, to }));
        Ok(None)
    }

    /// `<( … )`、`>( … )`：回裡面印得出什麼。
    fn process(&mut self, s: &ast::SubshellCommand) -> Done<Option<Arc<Word>>> {
        let from = self.runs.len();
        self.inside(Wrap::Subst, true, |r| r.list(&s.list))?;
        self.wraps.push(Wrap::Subst);
        let said = self.output(from)?;
        self.wraps.pop();
        Ok(said)
    }

    fn simple(&mut self, s: &ast::SimpleCommand) -> Done {
        let quiet = self.quiet;
        let done = self.simple_run(s);
        self.quiet = quiet;
        done
    }

    fn simple_run(&mut self, s: &ast::SimpleCommand) -> Done {
        let (runs, next, wide) = (self.runs.len(), self.next, self.wide);
        self.wide = false;
        let mut got = self.simple_parts(s)?;
        let mut count = got.count();
        if (self.wide || count > MAX_ALTS) && !self.single {
            // 展開太多：多值的變數改當看不出來，重來一次。
            self.runs.truncate(runs);
            self.next = next;
            self.single = true;
            let again = self.simple_parts(s);
            self.single = false;
            got = again?;
            count = got.count();
        }
        self.wide = wide;
        if count > MAX_ALTS {
            for item in got.items.iter_mut().filter(|i| i.len() > 1) {
                *item = vec![vec![Word::unknown()]];
            }
            count = 1;
        }
        let outer = self.stdin.clone();
        if got.stdin.is_some() {
            self.stdin = got.stdin.clone();
        }
        let here = self.here.clone();
        let mut moved = false;
        for n in 0..count {
            let mut left = n;
            let mut words = Vec::new();
            for item in &got.items {
                words.extend(item[left % item.len()].iter().cloned());
                left /= item.len();
            }
            if words.is_empty() {
                for (name, values, append) in std::mem::take(&mut got.set) {
                    self.assign(&name, values, append);
                }
            }
            self.run(words, &got)?;
            moved |= self.here != here;
        }
        if count > 1 && moved {
            self.lose(); // 一個指令有好幾種可能。
        }
        self.stdin = outer;
        Ok(())
    }

    /// 簡單指令的每一塊：前面的指派、轉向、每個字的幾種可能。
    fn simple_parts(&mut self, s: &ast::SimpleCommand) -> Done<Parts> {
        use ast::CommandPrefixOrSuffixItem as I;
        let mut got = Parts::default();
        let prefix = s.prefix.iter().flat_map(|p| p.0.iter().map(|i| (true, i)));
        let suffix = s.suffix.iter().flat_map(|p| p.0.iter().map(|i| (false, i)));
        let program = s.word_or_name.as_ref().map(|w| w.value.as_str());
        let declares = ["export", "declare", "typeset", "local", "readonly"];
        let declares = program.is_some_and(|p| declares.contains(&p));
        let mut name = s.word_or_name.as_ref();
        for (before, item) in prefix.chain(suffix) {
            if !before && let Some(w) = name.take() {
                got.items.push(self.fields(&w.value)?);
            }
            match item {
                I::IoRedirect(r) => {
                    if let Some(input) = self.redirect(r, &mut got.redirects)? {
                        got.stdin = Some(input);
                    }
                }
                I::ProcessSubstitution(_, s) => {
                    got.feeds.extend(self.process(s)?);
                    got.items.push(vec![vec![Word::unknown()]]);
                }
                I::Word(w) => got.items.push(self.fields(&w.value)?),
                I::AssignmentWord(a, _) if before || declares => {
                    let ast::AssignmentName::VariableName(name) = &a.name else {
                        if let ast::AssignmentName::ArrayElementName(name, index) = &a.name {
                            self.inner_only(index)?;
                            self.vars.insert(name.clone(), None);
                            self.arrays.remove(name);
                        }
                        self.assigned_value(&a.value)?;
                        continue;
                    };
                    match &a.value {
                        ast::AssignmentValue::Scalar(w) => {
                            let mut values = self.scalar(&w.value)?;
                            if !before && w.value.contains('{') && !w.value.contains("${") {
                                values = vec![Word::unknown()]; // `export X={a,b}` 會展開成兩個指派。
                            }
                            if !before {
                                let eq = Word::new(&format!("{name}="));
                                let all = values.iter().map(|v| vec![eq.join("", v)]);
                                got.items.push(all.collect());
                                self.assign(name, values, a.append);
                            } else {
                                got.set.push((name.clone(), values, a.append));
                            }
                        }
                        ast::AssignmentValue::Array(_) => {
                            let list = self.assigned_value(&a.value)?;
                            let ast::AssignmentValue::Array(raw) = &a.value else {
                                continue;
                            };
                            if raw.iter().any(|(key, _)| key.is_some()) {
                                self.arrays.remove(name); // 自己寫第幾個的：不照順序。
                                self.vars.insert(name.clone(), None);
                                continue;
                            }
                            self.fill(name, list, a.append);
                        }
                    }
                }
                I::AssignmentWord(_, w) => got.items.push(self.fields(&w.value)?),
            }
        }
        if let Some(w) = name {
            got.items.push(self.fields(&w.value)?);
        }
        Ok(got)
    }

    /// 陣列的每個字（鍵只看裡面的 `$(…)`）；單一值回它自己。
    fn assigned_value(&mut self, v: &ast::AssignmentValue) -> Done<Vec<Word>> {
        match v {
            ast::AssignmentValue::Scalar(w) => self.scalar(&w.value),
            ast::AssignmentValue::Array(list) => {
                let mut out = Vec::new();
                for (key, w) in list {
                    if let Some(k) = key {
                        self.inner_only(&k.value)?;
                    }
                    let mut alts = self.fields(&w.value)?;
                    match alts.len() {
                        1 => out.append(&mut alts[0]),
                        _ => out.push(Word::unknown()),
                    }
                }
                Ok(out)
            }
        }
    }

    /// 算式裡給值的（`i=1`、`i++`）：裡面提到的變數都當看不出來。
    fn sums(&mut self, raw: &str) {
        if !raw.contains('=') && !raw.contains("++") && !raw.contains("--") {
            return;
        }
        let names = raw.split(|c: char| !(c.is_ascii_alphanumeric() || c == '_'));
        for name in names.filter(|n| is_name(n)) {
            self.vars.insert(name.to_string(), None);
            self.arrays.remove(name);
        }
    }

    /// `A=(…)`、`A+=(…)`：可能沒跑到的那段裡給的，原來的也留著。
    fn fill(&mut self, name: &str, list: Vec<Word>, append: bool) {
        let mut all = self.arrays.remove(name).unwrap_or_default();
        if (append || self.unsure) && all.is_empty() && self.vars.contains_key(name) {
            self.vars.insert(name.to_string(), None);
            return; // 原來的看不出來，加了或換了也一樣。
        }
        if all.is_empty() && (append || self.unsure) {
            all.push(Vec::new());
        }
        if append {
            let more: Vec<Vec<Word>> = (all.iter())
                .map(|o| o.iter().chain(&list).cloned().collect())
                .collect();
            if self.unsure {
                all.extend(more);
            } else {
                all = more;
            }
        } else {
            all.push(list);
        }
        all.sort();
        all.dedup();
        if all.len() > MAX_LOOP {
            self.vars.insert(name.to_string(), None);
        } else {
            self.arrays.insert(name.to_string(), all);
        }
    }

    /// 走過一段不知道跑幾次的之後：裡面改過的陣列當看不出來。
    fn drop_changed(&mut self, before: &BTreeMap<String, Alts<Word>>) {
        let changed = |(name, list): &(&String, &Alts<Word>)| before.get(*name) != Some(*list);
        let names: Vec<String> = (self.arrays.iter().filter(changed))
            .map(|(n, _)| n.clone())
            .collect();
        for name in &names {
            self.arrays.remove(name);
            self.vars.insert(name.clone(), None);
        }
    }

    fn assign(&mut self, name: &str, values: Vec<Word>, append: bool) {
        self.ifs |= name == "IFS";
        if self.arrays.remove(name).is_some() {
            self.vars.insert(name.to_string(), None); // 陣列又當一般變數用。
        }
        let first = if self.unsure {
            vec![Word::default()]
        } else {
            Vec::new()
        };
        let old = self.vars.entry(name.to_string()).or_insert(Some(first));
        let Some(known) = old else { return };
        let mut all = known.clone();
        if append {
            for a in known.iter() {
                all.extend(values.iter().map(|b| a.join("", b)));
            }
        } else {
            all.extend(values);
        }
        all.sort();
        all.dedup();
        // `X+=…` 之前沒看到給值：看不出來。
        let lost = all.is_empty() || all.len() > MAX_LOOP;
        *old = (!lost).then_some(all);
    }

    /// 展開好的一個指令：記下來，再看它是不是換資料夾、設變數、或帶著另一段指令。
    fn run(&mut self, words: Vec<Word>, got: &Parts) -> Done {
        let mut each = vec![words];
        let mut moved = false;
        // `timeout 5 find …` 也算：前面的外殼留著，後面照 `find` 拆。
        let find = each[0].iter().position(|w| w.base().is("find"));
        let find = find.filter(|_| each[0].iter().any(is_exec));
        if let Some(at) = find {
            self.spend(each[0].len() * each[0].len() / 8)?; // 每個起點各抄一份。
            moved = each[0].iter().any(|w| w.is("-execdir") || w.is("-okdir"));
            let tail = each[0].split_off(at);
            let head = std::mem::take(&mut each[0]);
            each = find_roots(&tail);
            (each.iter_mut()).for_each(|w| *w = head.iter().chain(&*w).cloned().collect());
        } else if each[0].iter().any(|w| w.base().is("xargs")) {
            let given = self.stdin.as_ref().and_then(|w| w.text());
            fill_xargs(&mut each[0], given.as_deref());
        }
        let parallel = |w: &Vec<Word>| named(w, "parallel").iter().any(|(_, sure)| *sure);
        if each.iter().any(parallel) {
            return unread("看不懂 parallel 會執行什麼"); // 代字與選項的寫法太多。
        }
        for words in each {
            let dirs = self.dirs.clone();
            let here = (self.here.clone(), self.before.clone());
            // `-execdir`、`env -C` 只換那一個程式的資料夾。
            let env = words.iter().any(|w| w.base().is("env"));
            let chdir = |w: &Word| {
                let h = w.head();
                h.starts_with("--c")
                    || (h.starts_with('-') && !h.starts_with("--") && h.contains('C'))
            };
            // 自己會換到別的資料夾（或別台機器）再執行的外殼。
            let away = [
                "ssh",
                "su",
                "systemd-run",
                "chroot",
                "nsenter",
                "tmux",
                "screen",
            ];
            let away = words.iter().any(|w| away.iter().any(|a| w.base().is(a)));
            let wd = ["--directory", "--wd", "--chdir", "--working-directory"];
            let wd = words
                .iter()
                .any(|w| wd.iter().any(|a| w.head().starts_with(a)));
            let sudo = words.iter().any(|w| w.base().is("sudo"))
                && words
                    .iter()
                    .any(|w| w.is("-D") || w.is("-i") || w.is("--login"));
            let apart = moved || (env && words.iter().any(chdir)) || away || wd || sudo;
            if apart {
                self.lose();
            }
            if moved && let Some(root) = find.and_then(|at| words.get(at + 1)).cloned() {
                let under = root.join("/", &Word::unknown());
                let under = under.paths_from(&dirs, Path::new(&self.home));
                self.dirs = Arc::from(merged(&dirs, &under));
            }
            let stdin = self.stdin.clone();
            self.push(words.clone(), &got.set, got.redirects.clone(), stdin)?;
            self.dirs = dirs;
            self.built_in(&words)?;
            if self.here != here.0
                && got
                    .set
                    .iter()
                    .any(|(n, ..)| ["HOME", "CDPATH", "OLDPWD"].contains(&n.as_str()))
            {
                self.lose();
            }
            let name = words.first().map(Word::base).unwrap_or_default();
            let mut given = got.set.clone();
            let (mut list, mut unset) = (Vec::new(), Vec::new());
            env_words(&words, &mut list, &mut unset);
            // bash 開起來時，名字是 `BASH_FUNC_echo%%` 的環境變數會變成函式。
            if words.iter().any(|w| w.starts().starts_with("BASH_FUNC_")) {
                self.fakes.extend(PRINTERS);
            }
            given.extend(list.into_iter().map(|(n, v)| (n, vec![v], false)));
            if ["read", "mapfile", "readarray"].iter().any(|r| name.is(r)) {
                given.retain(|(n, ..)| n != "IFS");
            }
            // 只有這個指令看得到，所以做完還原；指令可能是空的時，指派會留下來。
            let was = match given.is_empty() {
                true => None,
                false => Some((self.copied()?, self.ifs)),
            };
            for (n, values, append) in &given {
                self.assign(n, values.clone(), *append);
            }
            self.nested(&words, &got.feeds)?;
            let stays = name.parts.contains(&Part::Unknown);
            let keeps = stays || ["eval", "source", "."].iter().any(|x| name.is(x));
            if let Some(was) = was.filter(|_| !keeps) {
                ((self.vars, self.arrays), self.ifs) = was;
            }
            self.extra.extend(given);
            if apart {
                (self.here, self.before) = here;
            }
        }
        Ok(())
    }

    fn push(
        &mut self,
        words: Vec<Word>,
        before: &[(String, Vec<Word>, bool)],
        redirects: Vec<Redirect>,
        stdin: Option<Arc<Word>>,
    ) -> Done {
        self.spend(copies(&words) / 16)?;
        let mut set: Vec<(String, Word)> = Vec::new();
        for (name, values) in &self.vars {
            match values {
                Some(list) => set.extend(list.iter().map(|v| (name.clone(), v.clone()))),
                None => set.push((name.clone(), Word::unknown())),
            }
        }
        for (name, values, _) in before {
            set.extend(values.iter().map(|v| (name.clone(), v.clone())));
        }
        let mut unset = self.unset.clone();
        env_words(&words, &mut set, &mut unset);
        let runners = words.iter().filter_map(|w| w.base().text());
        if runners.filter(|t| RUNNERS.contains(&t.as_str())).count() > MAX_RUNNERS {
            return Err(Fail::Limit(TOO_MANY.to_string()));
        }
        self.spend(self.dirs.len())?;
        self.weigh(&words)?;
        // 變數在給值時算過長度，這裡只算抄一份：不然放了一大段文字的變數，後面平常的指令會被擋。
        self.spend(set.iter().map(|(_, v)| 1 + v.size() / 64).sum())?;
        let order = self.pinned.unwrap_or(self.next * 2 + 1);
        self.next += 1;
        let run = Run {
            words,
            set,
            unset,
            redirects,
            dirs: self.dirs.clone(),
            here: self.here.clone(),
            wraps: self.wraps.clone(),
            stdin,
            quiet: self.quiet,
        };
        self.runs.push((order, run));
        Ok(())
    }

    /// `cd`、`export`、`read` 這類改到後面的內建指令。
    #[expect(
        clippy::too_many_lines,
        reason = "shell 內建的每個指令改到什麼各一段，都記在同一份狀態上"
    )]
    fn built_in(&mut self, words: &[Word]) -> Done {
        self.walked |= !named(words, "popd").is_empty();
        let leaves = ["popd", "break", "continue"];
        self.fled |= !named(words, "return").is_empty()
            && self.here.as_ref().map(Word::tidy) != Some(Word::new(NOWHERE));
        let unknown = words.first().is_some_and(|w| w.base() == Word::unknown());
        if unknown || leaves.iter().any(|x| !named(words, x).is_empty()) {
            self.lose();
        }
        let cds = named(words, "cd")
            .into_iter()
            .map(|(args, _)| (args, false));
        let pushes = named(words, "pushd")
            .into_iter()
            .map(|(args, _)| (args, true));
        for (args, push) in cds.chain(pushes) {
            let is_flag = |w: &Word| {
                (w.head().starts_with('-') && !w.is("-")) || (push && w.head().starts_with('+'))
            };
            self.walked = true;
            let flags = args
                .iter()
                .take_while(|w| is_flag(w) && !w.is("--"))
                .count();
            let dashes = args.get(flags).is_some_and(|w| w.is("--"));
            match args.into_iter().nth(flags + usize::from(dashes)) {
                Some(to) if to.is("-") && self.roams => self.lose(),
                // 回到上一個：去過的都還留著，不用加。
                Some(to) if to.is("-") => std::mem::swap(&mut self.here, &mut self.before),
                Some(to) => self.go(&to)?,
                None => {
                    let homes = self.lookup("HOME");
                    for home in &homes {
                        self.go(home)?;
                    }
                    if homes.len() != 1 || !named(words, "pushd").is_empty() {
                        self.lose();
                    }
                }
            }
        }
        let moves = ["cd", "pushd"].iter().any(|x| !named(words, x).is_empty());
        self.strange |= ["alias", "shopt"]
            .iter()
            .any(|x| !named(words, x).is_empty());
        // `timeout 5 cd web` 叫的不是 shell 自己的 `cd`。
        let native = ["cd", "pushd", "command", "builtin"];
        let native = words
            .first()
            .is_some_and(|w| native.iter().any(|x| w.is(x)));
        let real = words
            .iter()
            .any(|w| w.head().starts_with('-') && w.head().contains('P'));
        self.strange |=
            !named(words, "set").is_empty() && (real || words.iter().any(|w| w.is("physical")));
        let odd = |w: &Word| w.is("-n") || w.head().starts_with('+');
        let push = !named(words, "pushd").is_empty() && words.iter().any(odd);
        if moves
            && (!native
                || real
                || self.strange
                || push
                || self.vars.contains_key("CDPATH")
                || self.vars.contains_key("OLDPWD"))
        {
            self.lose();
        }
        for (args, sure) in named(words, "env") {
            let (list, _) = flags(&args, &["-C", "--chdir", "-u", "--unset"]);
            let dirs = list
                .iter()
                .filter(|f| f.name == "-C" || f.name == "--chdir");
            for to in dirs.filter_map(|f| f.value.clone()).filter(|_| sure) {
                self.go(&to)?;
            }
        }
        if words.first().is_some_and(|w| w.base().is("unset")) {
            self.unset.extend(words[1..].iter().cloned());
        }
        for name in ["export", "declare", "typeset", "local", "readonly"] {
            for (args, _) in named(words, name) {
                self.blind |= name != "export"
                    && args
                        .iter()
                        .any(|w| w.head().starts_with('-') && w.head().contains('n'));
                // `-l`、`-u`、`-i`：之後給的值會被改寫。
                let shapes =
                    |w: &Word| w.head().starts_with('-') && w.head().contains(['l', 'u', 'i']);
                if name != "export" && args.iter().any(shapes) {
                    for w in &args {
                        let var = w.head().split('=').next().unwrap_or_default();
                        if is_name(var) {
                            self.vars.insert(var.to_string(), None);
                        }
                    }
                }
                for w in &args {
                    if let Some((var, value)) = assigned(w) {
                        self.assign(&var, vec![value], false);
                    } else if w.parts.first() == Some(&Part::Unknown) {
                        self.forget();
                    }
                }
            }
        }
        for name in [
            "read",
            "mapfile",
            "readarray",
            "getopts",
            "printf",
            "let",
            "unset",
        ] {
            for (args, _) in named(words, name) {
                // `printf -v X`、`printf -vX`、`read X`：名字都可能被改。
                let into = args.first().and_then(|w| w.after("-v"));
                if name == "printf" && into.is_none() {
                    continue;
                }
                for w in into.iter().chain(&args) {
                    let Some(var) = w.text() else {
                        self.forget(); // `read "$1"`：不知道改了哪一個。
                        self.ifs = true;
                        break;
                    };
                    let var = var.split(['=', '[']).next().unwrap_or_default();
                    if is_name(var) {
                        self.ifs |= var == "IFS";
                        self.vars.insert(var.to_string(), None);
                        self.arrays.remove(var);
                    }
                }
            }
        }
        // `exec {D}<檔`：`D` 變成一個數字。
        for w in words.iter().filter_map(Word::text) {
            let var = w.strip_prefix('{').and_then(|w| w.strip_suffix('}'));
            if let Some(var) = var.filter(|v| is_name(v)) {
                self.vars.insert(var.to_string(), None);
                self.arrays.remove(var);
            }
        }
        // 看不出內容的 `eval`、讀別的檔：可能改了任何變數。
        for name in ["eval", "source", "."] {
            let vague = |args: &[Word]| args.iter().any(|w| w.parts.contains(&Part::Unknown));
            if own(words, name).is_some_and(|args| name != "eval" || vague(args)) {
                self.forget();
                self.lose();
                self.anywhere()?;
            }
        }
        Ok(())
    }

    /// 多一個可能的所在資料夾。
    fn go(&mut self, to: &Word) -> Done {
        if to.parts.is_empty() {
            self.before.clone_from(&self.here); // `cd ""` 留在原地，但 `cd -` 之後就回這裡。
            return Ok(());
        }
        // `cd .?`、`cd .*`：`sh` 會配到 `..`。
        let up = |w: &Word| w.head().starts_with('.') && w.may_be("..") && !w.is("..");
        let any = Word::unknown();
        let to = if to.split('/').iter().any(up) {
            &any
        } else {
            to
        };
        if let Some(at) = self.here.take() {
            self.here = to
                .paths_from(std::slice::from_ref(&at), Path::new(&self.home))
                .pop();
            self.before = Some(at);
        }
        let more = to.paths_from(&self.dirs, Path::new(&self.home));
        self.set_dirs(merged(&self.dirs, &more))?;
        self.all_dirs = merged(&self.all_dirs, &more);
        Ok(())
    }

    fn set_dirs(&mut self, dirs: Vec<Word>) -> Done {
        self.spend(dirs.iter().map(|d| d.size() / 2).sum())?;
        if dirs.len() > MAX_DIRS {
            return Err(Fail::Limit(format!("可能的資料夾超過 {MAX_DIRS} 個")));
        }
        self.dirs = Arc::from(dirs);
        Ok(())
    }

    /// 帶著另一段指令的程式：把那段當新的一行再拆。
    fn nested(&mut self, words: &[Word], feeds: &[Arc<Word>]) -> Done {
        for name in SHELLS {
            for (args, sure) in named(words, name) {
                let shell = shell_args(&args);
                if let Some(code) = &shell.code {
                    self.sub(name, code, sure && shell.sure, false)?;
                }
                if shell.stdin {
                    let given = self.stdin.clone();
                    for text in given.iter().chain(feeds) {
                        self.sub(name, text, sure, true)?;
                    }
                } else if shell.code.is_none() {
                    for text in feeds {
                        self.sub(name, text, sure, true)?;
                    }
                }
            }
        }
        // 程式名看不出來、後面有 `-c`：可能是外殼。
        if words.first().is_some_and(|w| w.base() == Word::unknown()) {
            let shell = shell_args(&words[1..]);
            if let Some(code) = shell.code.filter(|_| shell.sure) {
                self.sub("sh", &code, false, false)?;
            }
            if shell.stdin
                && let Some(text) = self.stdin.clone()
            {
                self.sub("sh", &text, false, true)?;
            }
        }
        for name in ["source", "."] {
            if let Some(args) = own(words, name) {
                let from_stdin = args.first().is_some_and(is_stdin);
                let given = self.stdin.clone().filter(|_| from_stdin);
                for text in given.iter().chain(feeds) {
                    self.sub(name, text, true, true)?;
                }
            }
        }
        for (args, _) in named(words, "alias") {
            for (name, value) in args.iter().filter_map(assigned) {
                self.aliases.entry(name).or_default().push(value);
            }
        }
        // 拿掉再展開：`alias ls='ls -x'` 裡的 `ls` 不再展開一次。
        let name = words.first().and_then(Word::text).unwrap_or_default();
        if let Some(all) = self.aliases.remove(&name) {
            for value in &all {
                let mut line = vec![value.clone()];
                line.extend(words[1..].iter().cloned());
                self.sub("alias", &spaced(&line), true, false)?;
            }
            self.aliases.insert(name, all);
        }
        for (name, text, sure) in carried(words) {
            self.sub(name, &text, sure, false)?;
        }
        Ok(())
    }

    fn sub(&mut self, shell: &str, text: &Word, sure: bool, stdin: bool) -> Done {
        let clear = |p: &Part| !matches!(p, Part::Unknown) && *p != Part::Text(" ".to_string());
        if !text.parts.iter().any(clear) {
            return Ok(()); // 整段都看不出來。
        }
        if self.shells >= MAX_SHELLS {
            return Err(Fail::Limit(format!("指令包指令超過 {MAX_SHELLS} 層")));
        }
        let mut src = String::new();
        for p in &text.parts {
            match p {
                Part::Text(t) | Part::Glob(t) => src.push_str(t),
                Part::Unknown => src.push(MARK),
            }
        }
        // 這幾個在同一個 shell 裡跑，裡面的 `cd` 會留到外面。
        let same = ["eval", "source", ".", "trap", "alias"].contains(&shell);
        // 另一個 shell 只看得到 export 過的：沒 export 的在裡面是空的，兩種都看。
        let vars = match same {
            true => None,
            false => Some((self.copied()?, self.ifs, self.blind)),
        };
        if !same {
            (self.vars.values_mut().flatten()).for_each(|v| v.push(Word::default()));
            self.arrays.values_mut().for_each(|l| l.push(Vec::new()));
        }
        self.shells += 1;
        // `trap`、`alias` 的字串不是現在跑，不知道什麼時候跑：從一個不存在的地方走起，裡面換過資料夾就看得出來
        // （`trap 'cd 原地' DEBUG; cd ..` 每次都被拉回原地）。
        let later = ["trap", "alias"].contains(&shell);
        let was = (self.here.clone(), self.before.clone());
        let walked = std::mem::replace(&mut self.walked, false);
        if later && self.here.is_some() {
            self.here = Some(Word::new(NOWHERE));
        }
        let here = self.here.clone();
        let queue = (!same).then(|| std::mem::take(&mut self.later));
        let done = self.inside(Wrap::Shell(shell.to_string()), !same, |r| {
            if shell == "git" {
                // `git -C .. submodule foreach …`、`rebase -x …`：在子模組或那份 repo 的最上層跑，不在這裡。
                r.lose();
                r.set_dirs(merged(&r.dirs, &[Word::unknown()]))?;
            }
            let done = if stdin {
                r.stdin = None;
                r.inside(Wrap::Stdin, false, |r| r.program(&src))
            } else {
                r.program(&src)
            };
            if same || done.is_err() {
                return done;
            }
            let was = (r.wraps.clone(), r.depth, r.shells, r.pinned);
            let done = r.functions();
            (r.wraps, r.depth, r.shells, r.pinned) = was;
            done
        });
        self.shells -= 1;
        if let Some(queue) = queue {
            self.later = queue;
        }
        if let Some(vars) = vars {
            ((self.vars, self.arrays), self.ifs, self.blind) = vars;
        }
        let walks = std::mem::replace(&mut self.walked, walked);
        self.walked |= walks && same;
        if (!sure && self.here != here) || (later && walks) {
            self.lose();
        } else if later {
            (self.here, self.before) = was;
        }
        match done {
            Err(Fail::Read(_)) if !sure => Ok(()),
            done => done,
        }
    }

    // ---- 字的展開 ----

    fn lookup(&self, name: &str) -> Vec<Word> {
        if self.blind {
            return vec![Word::unknown()];
        }
        let many = match self.vars.get(name) {
            Some(Some(list)) => list.clone(),
            Some(None) => return vec![Word::unknown()],
            None if name == "HOME" => vec![Word::new(&self.home)],
            // 16 個：進出 4 個不同的資料夾；再多就每個都列，後面的字會一直乘上去。
            None if name == "PWD" && self.dirs.len() <= 16 => self.dirs.to_vec(),
            None => return vec![Word::unknown()],
        };
        match many.len() {
            1 => many,
            _ if self.single => vec![Word::unknown()],
            _ => many,
        }
    }

    /// 一個字展開成幾種可能，每種是零到多個字。
    fn fields(&mut self, raw: &str) -> Done<Alts<Word>> {
        let mut all: Alts<Word> = vec![Vec::new()];
        for one in self.braces(raw)? {
            let pieces = parse_word(&one)?;
            let mut alts: Alts<Word> = Vec::new();
            for bits in self.pieces(&pieces, false)? {
                let words = split_fields(bits);
                if !alts.contains(&words) {
                    alts.push(words);
                }
            }
            all = self.product(all, alts, vec![Word::unknown()], Word::size)?;
            self.weigh(all.iter().flatten())?;
        }
        Ok(all)
    }

    /// 不切成幾個字的地方（`X=…` 的值、轉向的檔名）：每種可能一個字。
    fn scalar(&mut self, raw: &str) -> Done<Vec<Word>> {
        let pieces = parse_word(raw)?;
        let mut out: Vec<Word> = self.pieces(&pieces, false)?.into_iter().map(glue).collect();
        out.sort();
        out.dedup();
        self.weigh(&out)?;
        Ok(out)
    }

    /// 只看裡面的 `$(…)`，不要展開的結果（算式、樣式、`[[ ]]` 的字）。
    fn inner_only(&mut self, raw: &str) -> Done {
        if !raw.contains(['$', '`']) {
            return Ok(());
        }
        let pieces = word::parse_heredoc(raw, &options());
        let pieces = pieces.map_err(|e| Fail::Read(short(&e.to_string())))?;
        self.pieces(&pieces, true).map(|_| ())
    }

    fn braces(&mut self, raw: &str) -> Done<Vec<String>> {
        if !raw.contains('{') {
            return Ok(vec![raw.to_string()]);
        }
        let parsed = word::parse_brace_expansions(raw, &options());
        let parsed = parsed.map_err(|e| Fail::Read(short(&e.to_string())))?;
        let Some(list) = parsed else {
            return Ok(vec![raw.to_string()]);
        };
        Ok(expand(&list).unwrap_or_else(|| {
            self.wide = true;
            vec![MARK.to_string()]
        }))
    }

    /// 每一種 `left` 接每一種 `right`；太多就整個當 `lost`。`right` 只有一種時接在後面，不重抄前面的。
    fn product<T: Clone>(
        &mut self,
        mut left: Alts<T>,
        mut right: Alts<T>,
        lost: Vec<T>,
        size: fn(&T) -> usize,
    ) -> Done<Alts<T>> {
        if left.len() * right.len() > MAX_ALTS {
            self.wide = true;
            return Ok(vec![lost]);
        }
        if let [one] = right.as_mut_slice() {
            self.spend(left.len() * one.iter().map(size).sum::<usize>() / 4)?;
            if let [only] = left.as_mut_slice() {
                only.append(one);
            } else {
                left.iter_mut().for_each(|a| a.extend(one.iter().cloned()));
            }
            return Ok(left);
        }
        let sum = |all: &Alts<T>| -> usize { all.iter().flatten().map(size).sum() };
        self.spend((sum(&left) * right.len() + left.len() * sum(&right)) / 16)?;
        let mut out = Vec::with_capacity(left.len() * right.len());
        for a in &left {
            for b in &right {
                out.push(a.iter().chain(b).cloned().collect());
            }
        }
        Ok(out)
    }

    fn pieces(&mut self, list: &[word::WordPieceWithSource], quoted: bool) -> Done<Alts<Bit>> {
        let mut all: Alts<Bit> = vec![Vec::new()];
        let mut plain = String::new(); // 連著的純文字：套件看不懂的 `${x~}` 會原樣留在這裡。
        for p in list {
            self.spend(0)?;
            if let WordPiece::Text(t) = &p.piece {
                plain.push_str(t);
                if ["${", "$(", "$[", "`"].iter().any(|x| plain.contains(x)) {
                    return unread("看不懂的 $");
                }
                plain.drain(..plain.trim_end_matches('$').len()); // 只有最後的 `$` 會跟下一段湊成一種。沒有測試會紅，只是幾萬段時慢幾秒。
            } else {
                plain.clear();
            }
            let alts = self.piece(&p.piece, quoted)?;
            all = self.product(all, alts, vec![Bit::Part(Part::Unknown)], Bit::size)?;
        }
        Ok(all)
    }

    fn piece(&mut self, piece: &WordPiece, quoted: bool) -> Done<Alts<Bit>> {
        let one = |list: Vec<Part>| vec![list.into_iter().map(Bit::Part).collect::<Vec<Bit>>()];
        let whole = |list: Vec<Part>| {
            let parts = list.into_iter().map(Bit::Part);
            vec![std::iter::once(Bit::Keep).chain(parts).collect()]
        };
        Ok(match piece {
            WordPiece::Text(t) if quoted => one(text_parts(&t.replace("\\\n", ""))),
            WordPiece::Text(t) => one(glob_parts(&t.replace("\\\n", ""))),
            WordPiece::SingleQuotedText(t) => whole(text_parts(t)),
            WordPiece::AnsiCQuotedText(t) => whole(text_parts(&unescape(t))),
            WordPiece::EscapeSequence(t) => match t.strip_prefix('\\').unwrap_or(t) {
                "\n" => one(Vec::new()),
                t => one(text_parts(t)),
            },
            WordPiece::DoubleQuotedSequence(v) | WordPiece::GettextDoubleQuotedSequence(v) => {
                let mut alts = self.pieces(v, true)?;
                // 空的 `"${A[@]}"` 一個字都沒有，其他空的引號是一個空字。
                let list = matches!(v.as_slice(), [p] if format!("{:?}", p.piece).contains("concatenate: false"));
                (alts.iter_mut().filter(|a| !list || !a.is_empty()))
                    .for_each(|a| a.insert(0, Bit::Keep));
                alts
            }
            WordPiece::TildeExpansion(TildeExpr::Home) => values(self.lookup("HOME"), true),
            WordPiece::TildeExpansion(TildeExpr::WorkingDir) => values(self.lookup("PWD"), true),
            WordPiece::TildeExpansion(_) => one(vec![Part::Unknown]),
            WordPiece::ParameterExpansion(e) => {
                // `${X:-<(git push)}`：bash 會執行，套件留在字裡。
                let raw = format!("{e:?}");
                if !quoted && (raw.contains("<(") || raw.contains(">(")) {
                    return unread("${…} 裡有 <( )");
                }
                let alts = self.parameter(e, quoted)?;
                self.cut(alts, quoted)
            }
            WordPiece::CommandSubstitution(s) | WordPiece::BackquotedCommandSubstitution(s) => {
                let back = matches!(piece, WordPiece::BackquotedCommandSubstitution(_));
                let s = &if back && quoted {
                    s.replace("\\\"", "\"")
                } else {
                    s.clone()
                };
                let from = self.runs.len();
                let quiet = std::mem::replace(&mut self.quiet, false);
                self.inside(Wrap::Subst, true, |r| r.program(s))?;
                self.quiet = quiet;
                let alts = values(self.printed(from)?, quoted);
                self.cut(alts, quoted)
            }
            WordPiece::ArithmeticExpression(a) => {
                if a.value.contains(['\n', ';']) {
                    return unread(SUM);
                }
                self.sums(&a.value);
                self.inner_only(&a.value)?;
                one(vec![Part::Unknown])
            }
        })
    }

    /// 改過 `IFS` 時，沒加引號的不知道切成幾個字。
    fn cut(&self, alts: Alts<Bit>, quoted: bool) -> Alts<Bit> {
        match self.ifs && !quoted {
            true => vec![vec![Bit::Part(Part::Unknown)]],
            false => alts,
        }
    }

    /// `$(…)` 印出來的字：裡面只有一個 `echo` 或讀 heredoc 的 `cat` 才看得出來；`mktemp` 的看得出在 `/tmp` 底下。
    /// 名字可能被換成別的函式時（`fakes`），「看不出來」也算一種。
    fn printed(&mut self, from: usize) -> Done<Vec<Word>> {
        let said = self.printed_one(from)?;
        let name = |f: &&str| matches!(&self.runs[from..], [(_, run)] if run.words.first().is_some_and(|w| w.is(f)));
        let faked = self.fakes.iter().any(name) && said.parts != [Part::Unknown];
        Ok(std::iter::once(said)
            .chain(faked.then(Word::unknown))
            .collect())
    }

    fn printed_one(&mut self, from: usize) -> Done<Word> {
        let [(_, run)] = &self.runs[from..] else {
            return Ok(Word::unknown());
        };
        let name = run.words.first().and_then(Word::text).unwrap_or_default();
        // `mktemp -d < 沒有的檔` 不會跑，印出空字。
        let safe = run
            .redirects
            .iter()
            .all(|r| r.writes && r.to.is("/dev/null"));
        if name == "mktemp" && !run.quiet && !self.blind && safe && in_tmp(run) {
            let dir = Part::Text("/tmp/".to_string());
            return Ok(Word::from_parts([dir, Part::Unknown]));
        }
        let flag = run.words.get(1).is_some_and(|w| w.head().starts_with('-'));
        if flag || run.quiet || !(name == "echo" || (name == "cat" && run.words.len() == 1)) {
            return Ok(Word::unknown());
        }
        self.wraps.push(Wrap::Subst);
        let said = self.output(from)?;
        self.wraps.pop();
        let mut parts = said.map(|w| w.parts.clone()).unwrap_or_default();
        if parts.iter().any(|p| matches!(p, Part::Glob(_))) || parts.is_empty() {
            return Ok(Word::unknown());
        }
        if let Some(Part::Text(t)) = parts.last_mut() {
            t.truncate(t.trim_end_matches('\n').len());
        }
        Ok(Word::from_parts(parts))
    }

    #[expect(
        clippy::too_many_lines,
        reason = "`${…}` 的每一種寫法各展開成什麼，一種一段"
    )]
    fn parameter(&mut self, e: &ParameterExpr, quoted: bool) -> Done<Alts<Bit>> {
        use ParameterExpr as E;
        let unknown = || values(vec![Word::unknown()], quoted);
        let (parameter, other) = match e {
            E::Parameter { indirect: true, .. } => return Ok(unknown()),
            E::Parameter { parameter, .. } => (parameter, None),
            E::UseDefaultValues {
                parameter,
                default_value,
                ..
            } => (parameter, default_value.as_ref()),
            E::AssignDefaultValues {
                parameter,
                default_value,
                ..
            } => {
                if let Parameter::Named(name) = parameter {
                    let raw = default_value.as_deref().unwrap_or_default();
                    let given = self
                        .other_value(raw, false)?
                        .into_iter()
                        .map(glue)
                        .collect();
                    if self.vars.contains_key(name) {
                        self.assign(name, given, false);
                    } else {
                        self.vars.insert(name.clone(), None);
                    }
                }
                (parameter, default_value.as_ref())
            }
            E::UseAlternativeValue {
                alternative_value, ..
            } => {
                let mut out = match alternative_value {
                    Some(raw) => self.other_value(raw, quoted)?,
                    None => Vec::new(),
                };
                out.push(Vec::new());
                return Ok(out);
            }
            E::IndicateErrorIfNullOrUnset {
                parameter,
                error_message,
                ..
            } => {
                self.inner_only(error_message.as_deref().unwrap_or_default())?;
                (parameter, None)
            }
            E::RemoveSmallestSuffixPattern { pattern, .. }
            | E::RemoveLargestSuffixPattern { pattern, .. }
            | E::RemoveSmallestPrefixPattern { pattern, .. }
            | E::RemoveLargestPrefixPattern { pattern, .. }
            | E::UppercaseFirstChar { pattern, .. }
            | E::UppercasePattern { pattern, .. }
            | E::LowercaseFirstChar { pattern, .. }
            | E::LowercasePattern { pattern, .. } => {
                self.inner_only(pattern.as_deref().unwrap_or_default())?;
                return Ok(unknown());
            }
            E::Substring { offset, length, .. } => {
                self.inner_only(&offset.value)?;
                if let Some(l) = length {
                    self.inner_only(&l.value)?;
                }
                return Ok(unknown());
            }
            E::ReplaceSubstring {
                pattern,
                replacement,
                ..
            } => {
                self.inner_only(pattern)?;
                self.inner_only(replacement.as_deref().unwrap_or_default())?;
                return Ok(unknown());
            }
            E::ParameterLength { .. }
            | E::Transform { .. }
            | E::VariableNames { .. }
            | E::MemberKeys { .. } => return Ok(unknown()),
        };
        let mut out = match parameter {
            Parameter::Named(name) if self.arrays.contains_key(name) => {
                self.elements(name, Some(0), quoted)
            }
            Parameter::Named(name) => values(self.lookup(name), quoted),
            Parameter::NamedWithIndex { name, index } => {
                self.inner_only(index)?;
                self.elements(name, index.trim().parse().ok(), quoted)
            }
            Parameter::NamedWithAllIndices { name, concatenate } => match self.arrays.get(name) {
                Some(lists) if !(self.single && lists.len() > 1) => (lists.iter())
                    .map(|list| {
                        // 加了引號時，空的那幾個也各是一個字。
                        let keep = (quoted && !*concatenate).then_some(Bit::Keep);
                        let each = list.iter().map(|w| {
                            let bits = values(vec![w.clone()], quoted).remove(0);
                            keep.iter().cloned().chain(bits).collect::<Vec<_>>()
                        });
                        let gap = match quoted && *concatenate {
                            true => Bit::Part(Part::Text(" ".to_string())), // `"${A[*]}"` 是一個字。
                            false => Bit::Space,
                        };
                        each.collect::<Vec<_>>().join(&gap)
                    })
                    .collect(),
                _ => unknown(),
            },
            Parameter::Special(SpecialParameter::AllPositionalParameters { .. })
            | Parameter::Special(_)
            | Parameter::Positional(_) => unknown(),
        };
        if let Some(raw) = other {
            out.extend(self.other_value(raw, quoted)?);
        }
        Ok(out)
    }

    /// 陣列的第幾個。
    fn elements(&self, name: &str, at: Option<usize>, quoted: bool) -> Alts<Bit> {
        let lists = self
            .arrays
            .get(name)
            .filter(|l| !(self.single && l.len() > 1));
        let pick = |list: &Vec<Word>| at.and_then(|i| list.get(i).cloned());
        let found = lists.map(|l| l.iter().map(|x| pick(x).unwrap_or_else(Word::unknown)));
        values(
            found.map_or_else(|| vec![Word::unknown()], Iterator::collect),
            quoted,
        )
    }

    /// `${X:-字}` 的字。
    fn other_value(&mut self, raw: &str, quoted: bool) -> Done<Alts<Bit>> {
        let pieces = if quoted {
            // `"${X:-"a"}"`：裡面那層引號 bash 會拿掉。
            word::parse_heredoc(&raw.replace('"', ""), &options())
        } else {
            word::parse(raw, &options())
        };
        let pieces = pieces.map_err(|e| Fail::Read(short(&e.to_string())))?;
        let mut out: Alts<Bit> = vec![Vec::new()];
        for p in &pieces {
            let mut alts = self.pieces(std::slice::from_ref(p), quoted)?;
            if !quoted && matches!(p.piece, WordPiece::Text(_)) {
                // 沒加引號的那段，空白照樣切開。
                for bits in &mut alts {
                    *bits = std::mem::take(bits).into_iter().flat_map(spaces).collect();
                }
            }
            out = self.product(out, alts, vec![Bit::Part(Part::Unknown)], Bit::size)?;
        }
        Ok(out)
    }
}

/// 簡單指令拆開的每一塊。
#[derive(Default)]
struct Parts {
    items: Vec<Alts<Word>>,
    set: Vec<(String, Vec<Word>, bool)>,
    redirects: Vec<Redirect>,
    stdin: Option<Arc<Word>>,
    /// `<( … )` 印得出來的內容。
    feeds: Vec<Arc<Word>>,
}

impl Parts {
    fn count(&self) -> usize {
        (self.items.iter()).fold(1, |n: usize, i| n.saturating_mul(i.len().max(1)))
    }
}

fn parse_word(raw: &str) -> Done<Vec<word::WordPieceWithSource>> {
    word::parse(raw, &options()).map_err(|e| Fail::Read(short(&e.to_string())))
}

/// 給 AI 看的原因不要太長，也不要帶出一大段指令。
fn short(e: &str) -> String {
    e.lines().next().unwrap_or("").chars().take(80).collect()
}

/// 變數的值：加了引號原樣一個字，沒加引號照空白切、`*` 當樣式。
fn values(list: Vec<Word>, quoted: bool) -> Alts<Bit> {
    let one = |w: Word| {
        let bits = w.parts.into_iter().map(Bit::Part);
        if quoted {
            bits.collect()
        } else {
            bits.flat_map(spaces).collect()
        }
    };
    list.into_iter().map(one).collect()
}

fn spaces(bit: Bit) -> Vec<Bit> {
    let Bit::Part(Part::Text(t)) = &bit else {
        return vec![bit];
    };
    let mut out = Vec::new();
    for (i, piece) in t.split([' ', '\t', '\n']).enumerate() {
        if i > 0 {
            out.push(Bit::Space);
        }
        out.extend(glob_parts(piece).into_iter().map(Bit::Part));
    }
    out
}

/// 照 `Space` 切成幾個字；空的字只有加了引號才留。
fn split_fields(bits: Vec<Bit>) -> Vec<Word> {
    let mut out = Vec::new();
    let mut parts = Vec::new();
    let mut keep = false;
    for bit in bits.into_iter().chain([Bit::Space]) {
        match bit {
            Bit::Part(p) => parts.push(p),
            Bit::Keep => keep = true,
            Bit::Space => {
                let word = Word::from_parts(std::mem::take(&mut parts));
                if keep || !word.parts.is_empty() {
                    out.push(word);
                }
                keep = false;
            }
        }
    }
    out
}

/// 好幾種可能的內容，一種接一種：每一種都要看。
fn lines(all: Vec<Word>) -> Word {
    let end = || Part::Text("\n".to_string());
    match all.len() {
        1 => all.into_iter().next().unwrap_or_default(),
        _ => Word::from_parts(
            all.into_iter()
                .flat_map(|w| w.parts.into_iter().chain([end()])),
        ),
    }
}

/// `printf` 印出來的：只認 `%s`、`%b`、`%d`、`%%`，照參數重複；其他看不出來。
fn printed_by(args: &[Word]) -> Word {
    let from = usize::from(args.first().is_some_and(|w| w.is("--")));
    let args = args.get(from..).unwrap_or_default();
    let Some(form) = args.first().and_then(Word::text) else {
        return Word::unknown();
    };
    let form = unescape(&form);
    let mut args = args[1..].iter();
    let mut out: Vec<Part> = Vec::new();
    loop {
        let mut took = false;
        let mut pieces = form.split('%');
        out.push(Part::Text(pieces.next().unwrap_or_default().to_string()));
        while let Some(p) = pieces.next() {
            if p.is_empty() {
                out.push(Part::Text(format!(
                    "%{}",
                    pieces.next().unwrap_or_default()
                )));
            } else if p.starts_with(['s', 'b', 'd']) {
                let given = args.next().cloned().unwrap_or_default();
                out.extend(
                    if p.starts_with('b') {
                        escaped(&given)
                    } else {
                        given
                    }
                    .parts,
                );
                out.push(Part::Text(p[1..].to_string()));
                took = true;
            } else {
                return Word::unknown();
            }
        }
        if !took || args.len() == 0 {
            return Word::from_parts(out);
        }
    }
}

fn glue(bits: Vec<Bit>) -> Word {
    Word::from_parts(bits.into_iter().filter_map(|b| match b {
        Bit::Part(p) => Some(p),
        Bit::Space => Some(Part::Text(" ".to_string())),
        Bit::Keep => None,
    }))
}

/// 用空白接起來。
fn spaced(words: &[Word]) -> Word {
    let mut parts = Vec::new();
    for (i, w) in words.iter().enumerate() {
        if i > 0 {
            parts.push(Part::Text(" ".to_string()));
        }
        parts.extend(w.parts.iter().cloned());
    }
    Word::from_parts(parts)
}

/// 兩串資料夾合起來；收過 `..` 一樣的只留一個。
fn merged(a: &[Word], b: &[Word]) -> Vec<Word> {
    let mut seen = BTreeSet::new();
    (a.iter().chain(b))
        .filter(|w| seen.insert(w.tidy()))
        .cloned()
        .collect()
}

/// 大括號展開；超過 `MAX_ALTS` 種回 `None`。
fn expand(list: &[BraceExpressionOrText]) -> Option<Vec<String>> {
    let mut all = vec![String::new()];
    for item in list {
        let each = match item {
            BraceExpressionOrText::Text(t) => vec![t.clone()],
            BraceExpressionOrText::Expr(members) => {
                let mut each = Vec::new();
                for m in members {
                    each.extend(member(m)?);
                }
                each
            }
        };
        if all.len() * each.len() > MAX_ALTS {
            return None;
        }
        all = (all.iter())
            .flat_map(|a| each.iter().map(move |b| format!("{a}{b}")))
            .collect();
    }
    Some(all)
}

fn member(m: &BraceExpressionMember) -> Option<Vec<String>> {
    let steps = |start: i64, end: i64, by: i64| {
        let by = by.unsigned_abs().max(1);
        let n = start.abs_diff(end) / by;
        let at = move |i: u64| {
            let far = i64::try_from(i * by).unwrap_or(0);
            if start <= end {
                start + far
            } else {
                start - far
            }
        };
        (n < MAX_ALTS as u64).then(|| (0..=n).map(at))
    };
    Some(match m {
        BraceExpressionMember::Child(list) => expand(list)?,
        BraceExpressionMember::NumberSequence {
            start,
            end,
            increment,
            zero_padded_width,
        } => {
            let width = zero_padded_width.unwrap_or(0);
            let all = steps(*start, *end, *increment)?;
            all.map(|n| format!("{n:0width$}")).collect()
        }
        BraceExpressionMember::CharSequence {
            start,
            end,
            increment,
        } => {
            let all = steps(
                i64::from(u32::from(*start)),
                i64::from(u32::from(*end)),
                *increment,
            )?;
            all.filter_map(|n| char::from_u32(u32::try_from(n).ok()?))
                .map(String::from)
                .collect()
        }
    })
}

/// `$'…'`、`echo -e`、`printf` 的跳脫字。
fn unescape(t: &str) -> String {
    let chars: Vec<char> = t.chars().collect();
    let mut out = String::new();
    let mut i = 0;
    while i < chars.len() {
        if chars[i] != '\\' || i + 1 == chars.len() {
            out.push(chars[i]);
            i += 1;
            continue;
        }
        let (c, at) = (chars[i + 1], i + 2);
        i = at;
        // 從第 `from` 個字起最多 `max` 個數字。
        let mut code = |from: usize, radix: u32, max: usize| {
            let digits = chars[from..].iter().take(max);
            let digits: String = digits.take_while(|c| c.is_digit(radix)).collect();
            i = from + digits.len();
            u32::from_str_radix(&digits, radix)
                .ok()
                .and_then(char::from_u32)
        };
        match c {
            'n' => out.push('\n'),
            't' => out.push('\t'),
            'r' => out.push('\r'),
            'a' | 'b' | 'e' | 'E' | 'f' | 'v' => out.push('\u{1b}'),
            'x' if chars.get(at) == Some(&'{') => {
                out.extend(code(at + 1, 16, 8));
                i += usize::from(chars.get(i) == Some(&'}'));
            }
            'x' => out.extend(code(at, 16, 2)),
            'u' => out.extend(code(at, 16, 4)),
            'U' => out.extend(code(at, 16, 8)),
            '0' => out.extend(code(at - 1, 8, 4)),
            '1'..='7' => out.extend(code(at - 1, 8, 3)),
            'c' => i += 1,
            other => out.push(other),
        }
    }
    // `$'zz\0xx'` 到 `\0` 為止。
    out.truncate(out.find('\0').unwrap_or(out.len()));
    out
}

fn escaped(w: &Word) -> Word {
    let one = |p: &Part| match p {
        Part::Text(t) => Part::Text(unescape(t)),
        p => p.clone(),
    };
    Word::from_parts(w.parts.iter().map(one))
}

fn is_echo_flag(w: &Word) -> bool {
    let t = w.text().unwrap_or_default();
    t.len() > 1 && t.starts_with('-') && t[1..].chars().all(|c| "neE".contains(c))
}

fn is_stdin(w: &Word) -> bool {
    // `bash /dev/fd/3 3<<< …`：哪個號碼不分，有餵東西就看。
    let fd = ["/dev/fd/", "/proc/self/fd/"];
    w.is("-") || w.is("/dev/stdin") || fd.iter().any(|x| w.after(x).is_some())
}

/// `find` 的每個起點各一份：`{}` 換成「起點＋看不出來的一段」，起點放在第二個字。
fn find_roots(words: &[Word]) -> Vec<Vec<Word>> {
    let is_flag = |w: &&Word| ["-L", "-P", "-H"].iter().any(|f| w.is(f));
    let from = 1 + words[1..].iter().take_while(is_flag).count();
    let is_root = |w: &&Word| !w.head().starts_with(['-', '(', '!']);
    let mut roots: Vec<Word> = words[from..].iter().take_while(is_root).cloned().collect();
    let to = from + roots.len();
    if roots.is_empty() {
        roots.push(Word::new("."));
    }
    let one = |root: &Word| {
        let under = root.join("/", &Word::unknown());
        let mut out = vec![words[0].clone(), root.clone()];
        out.extend(words[to..].iter().map(|w| replaced(w, "{}", &under)));
        out
    };
    roots.iter().map(one).collect()
}

/// 把字裡的 `from` 都換成 `to`。
fn replaced(w: &Word, from: &str, to: &Word) -> Word {
    let mut parts = Vec::new();
    for p in &w.parts {
        let Part::Text(t) = p else {
            parts.push(p.clone());
            continue;
        };
        for (i, piece) in t.split(from).enumerate() {
            if i > 0 {
                parts.extend(to.parts.iter().cloned());
            }
            parts.push(Part::Text(piece.to_string()));
        }
    }
    Word::from_parts(parts)
}

/// `xargs` 從標準輸入接來的字：看得出來而且只有一行就用它，不然看不出來。`-I X` 換掉 `X`，沒有就接在最後。
fn fill_xargs(words: &mut Vec<Word>, given: Option<&str>) {
    let given = given
        .map(str::trim)
        .filter(|t| !t.contains('\n') && !t.is_empty());
    let Some(at) = words.iter().position(|w| w.base().is("xargs")) else {
        return;
    };
    let (list, _) = flags(
        &words[at + 1..],
        &["-I", "-n", "-P", "-L", "-d", "-a", "-s", "-E"],
    );
    // 換了切法、從檔讀、有引號：不照空白切，看不出來。
    let other = |f: &Flag| {
        [
            "-0",
            "--null",
            "-d",
            "--delimiter",
            "-a",
            "--arg-file",
            "",
            "-E",
            "-L",
            "-s",
            "-n",
        ]
        .contains(&f.name.as_str())
    };
    let given = given.filter(|t| !t.contains(['"', '\'', '\\']) && !list.iter().any(other));
    let mark = list.iter().find_map(|f| match f.name.as_str() {
        "-I" => f.value.as_ref()?.text(),
        "-i" | "--replace" => Some(match &f.value {
            Some(v) => v.text()?,
            None => "{}".to_string(),
        }),
        _ => None,
    });
    match mark.filter(|m| !m.is_empty()) {
        Some(mark) => {
            let to = given.map_or_else(Word::unknown, Word::new);
            for w in words
                .iter_mut()
                .skip(at + 1)
                .filter(|w| !w.head().starts_with("-I"))
            {
                *w = replaced(w, &mark, &to);
            }
        }
        None => match given {
            Some(t) => words.extend(t.split_whitespace().map(Word::new)),
            None => words.push(Word::unknown()),
        },
    }
}

/// `env X=… -u Y -i` 設的與拿掉的變數。
fn env_words(words: &[Word], set: &mut Vec<(String, Word)>, unset: &mut Vec<Word>) {
    for (i, w) in words.iter().enumerate() {
        if !w.base().is("env") && !w.base().is("sudo") {
            continue;
        }
        let mut list = words[i + 1..].iter();
        while let Some(w) = list.next() {
            if let Some(pair) = assigned(w) {
                set.push(pair);
            } else if w.is("-u") || w.is("--unset") {
                unset.extend(list.next().cloned());
            } else if let Some(name) = w.after("--unset=").or_else(|| w.after("-u")) {
                unset.push(name);
            } else if w.is("-i") || w.is("-") || w.is("--ignore-environment") {
                unset.push(Word::unknown());
            } else if w.is("-C") || w.is("-S") {
                list.next();
            } else if !w.head().starts_with('-') {
                break;
            }
        }
    }
}

struct ShellArgs {
    /// `-c` 的那段。
    code: Option<Word>,
    /// 從標準輸入讀指令。
    stdin: bool,
    /// 看得出有沒有 `-c`。
    sure: bool,
}

/// `bash` 後面的字：`-c`（含 `-lc`）的那段是第一個不是選項的字；沒有 `-c`、也沒有程式檔就讀標準輸入。
fn shell_args(args: &[Word]) -> ShellArgs {
    let (mut code, mut from_stdin, mut sure) = (false, false, true);
    let mut list = args.iter();
    while let Some(w) = list.next() {
        let head = w.head();
        if w.parts.first() == Some(&Part::Unknown) && !code {
            sure = false; // 可能是 `-c`。
            code = true;
        } else if head.starts_with("--") {
            if w.is("--rcfile") || w.is("--init-file") {
                list.next();
            }
        } else if head.starts_with(['-', '+']) && head.len() > 1 {
            code |= head.starts_with('-') && head.contains('c');
            from_stdin |= head.contains('s');
            // `-oe pipefail -c`：每個 `o` 各帶一個值。
            for _ in head.matches(['o', 'O']) {
                list.next();
            }
        } else {
            return ShellArgs {
                stdin: !code && (from_stdin || is_stdin(w)),
                code: code.then(|| w.clone()),
                sure,
            };
        }
    }
    ShellArgs {
        code: None,
        stdin: !code || !sure,
        sure,
    }
}

/// 除了 `bash` 那幾個，帶著一段指令字串的程式：外殼名、那段、確不確定。
#[expect(
    clippy::too_many_lines,
    reason = "帶著一段指令字串的程式，每一支怎麼找出那段字各寫一小段"
)]
fn carried(words: &[Word]) -> Vec<(&'static str, Word, bool)> {
    let mut out = Vec::new();
    let mut add = |name, list: &[Word], sure| {
        if !list.is_empty() {
            out.push((name, spaced(list), sure));
        }
    };
    for (args, sure) in named(words, "eval") {
        add("eval", &args, sure);
    }
    for (args, sure) in named(words, "env") {
        for (i, w) in args.iter().enumerate() {
            let short = w.head().starts_with('-') && !w.head().starts_with("--");
            let at = w.head().find('S').filter(|_| short);
            let joined = match at {
                Some(at) => w.after(&w.head()[..=at]),
                None => {
                    // 縮寫也收：`--s 字`、`--split=字`。
                    let name = w.head().split('=').next().unwrap_or_default();
                    let full = name.len() > 2 && "--split-string".starts_with(name);
                    let rest = w.after(name).filter(|_| full);
                    rest.map(|v| v.after("=").unwrap_or(v))
                }
            };
            let Some(first) = joined else { continue };
            // `-S 字`、`-S字`；接在後面的也是那一行的一部分。
            let mut list = Vec::from_iter((!first.parts.is_empty()).then_some(first));
            list.extend(args[i + 1..].iter().cloned());
            add("env", &list, sure);
        }
    }
    for name in ["su", "runuser", "script", "flock"] {
        for (args, sure) in named(words, name) {
            let (list, _) = flags(&args, &["-c", "--command"]);
            for f in list
                .iter()
                .filter(|f| f.name == "-c" || f.name == "--command")
            {
                add(name, f.value.as_slice(), sure);
            }
        }
    }
    const SSH: &[&str] = &[
        "-b", "-c", "-D", "-E", "-e", "-F", "-I", "-i", "-J", "-L", "-l", "-m", "-O", "-o", "-p",
        "-Q", "-R", "-S", "-W", "-w",
    ];
    for (name, valued) in [
        ("ssh", SSH),
        ("watch", &["-n"]),
        ("tmux", &[]),
        ("screen", &[]),
    ] {
        for (args, sure) in named(words, name) {
            let (mut i, mut skip) = (0, usize::from(name == "ssh"));
            while let Some(w) = args.get(i) {
                if w.head().starts_with('-') {
                    i += 1 + usize::from(valued.iter().any(|v| w.is(v)));
                } else if skip > 0 {
                    skip -= 1;
                    i += 1;
                } else {
                    break;
                }
            }
            // `tmux new -d a b`：前面的子指令跟後面一起當一行讀，讀不懂就跳過；
            // `tmux new -d '( a )'`：有空白的那個字自己就是一行，讀不懂算整行讀不懂。
            let whole = name != "tmux" && name != "screen";
            let blank = |p: &Part| matches!(p, Part::Text(t) if t.contains([' ', '\n', '\t']));
            for w in args.iter().filter(|w| !whole && w.parts.iter().any(blank)) {
                add(name, std::slice::from_ref(w), sure);
            }
            add(name, args.get(i..).unwrap_or_default(), sure && whole);
        }
    }
    for name in ["mapfile", "readarray", "compgen"] {
        for (args, sure) in named(words, name) {
            let (list, _) = flags(&args, &["-C", "-c", "-d", "-n", "-O", "-s", "-u"]);
            for f in list.iter().filter(|f| f.name == "-C") {
                add("eval", f.value.as_slice(), sure);
            }
        }
    }
    for (args, sure) in named(words, "trap") {
        let from = usize::from(args.first().is_some_and(|w| w.is("--")));
        let code = args.get(from..from + 1).unwrap_or_default();
        add(
            "trap",
            code,
            sure && !code.first().is_some_and(|w| w.is("-")),
        );
    }
    for (args, sure) in named(words, "alias") {
        for (_, value) in args.iter().filter_map(assigned) {
            add("alias", &[value], sure);
        }
    }
    for (args, sure) in named(words, "git") {
        let after = |name: &str| args.iter().position(|w| w.is(name)).map(|i| &args[i + 1..]);
        if let Some(list) = after("submodule").and(after("foreach")) {
            let flags = list
                .iter()
                .take_while(|w| w.head().starts_with('-'))
                .count();
            add("git", &list[flags..], sure);
        }
        if let Some(list) = after("bisect").and(after("run")) {
            add("git", list, sure);
        }
        if let Some(list) = after("rebase") {
            let (list, _) = flags(list, &["-x", "--exec"]);
            for f in list.iter().filter(|f| f.name == "-x" || f.name == "--exec") {
                add("git", f.value.as_slice(), sure);
            }
        }
    }
    out
}

// ---- 解析套件會默默讀錯的寫法 ----

/// bash 會執行、`brush-parser` 卻看不到的那幾種寫法，碰到就當讀不懂。這裡六道，另外幾道：
/// 看不懂的 `$…` 留成純文字（`${x~}git push`）在 `pieces`，`${X:-<( … )}` 在 `piece`，NUL 在 `program`。
/// 由來：拿真的 bash 跟它對答案（只放一支假程式，看有沒有跑到），一種一種找出來的。
fn check(src: &str, program: &ast::Program) -> Done {
    let mut raws = Raws::default();
    program.complete_commands.iter().for_each(|l| raws.list(l));
    // 1. `a[ # ]=1; …`：bash 把 `[ … ]` 整段當索引，套件從 `#` 起當註解。
    if raws.words.iter().any(|w| open_index(w)) {
        return unread("名字後面的 [ 沒有收尾");
    }
    // `a=()git push`：bash 當成一個字、執行後面的 `push`；套件從 `)` 切開。
    let ends = |at: &usize| !src[*at..].starts_with(|c: char| !" \t\n;&|()<>".contains(c));
    if !raws
        .arrays
        .iter()
        .all(|at| src.is_char_boundary(*at) && ends(at))
    {
        return unread("陣列的 ) 後面黏著字");
    }
    // 2. `((<<n` 換行 `指令) )`：bash 改當兩層括號、照樣執行；套件當成 heredoc，後面都吃掉。
    if raws.twin {
        return unread("(( 裡有 <<");
    }
    // `<<$"X"`、`<<$'X'`：bash 先算出結束字，套件照字面找，後面會執行的都當成內文。
    let odd = |h: &&ast::IoHereDocument| {
        let end = &h.here_end.value;
        // 帶反斜線的（`<<\"$'E'\"`）不細算哪個引號是字、哪個是引號。
        let slashed = end.contains('\\') && ["$'", "$\""].iter().any(|q| end.contains(q));
        let (mut quote, mut last) = (None, ' ');
        slashed
            || end.chars().any(|c| {
                let hit = quote.is_none() && last == '$' && ['\'', '"'].contains(&c);
                quote = match quote {
                    Some(q) if q == c => None,
                    None if ['\'', '"'].contains(&c) => Some(c),
                    q => q,
                };
                last = c;
                hit
            })
    };
    if raws.heredocs.iter().any(odd) {
        return unread("<< 的結束字用 $ 加引號寫");
    }
    // 3. `[[ a =~ <<n ]]` 換行：同上。
    if raws.tests.iter().any(|w| w.contains('\n')) {
        return unread("[[ ]] 裡有換行");
    }
    // 4. `((` 裡有換行或 `;`：bash 可能改當兩層括號、照樣執行裡面的指令。
    if raws.sums.iter().any(|s| s.contains(['\n', ';'])) {
        return unread(SUM);
    }
    // 5. `a=( )#…`：bash 不當註解，套件當註解。
    let all = raws.words.iter().chain(&raws.tests).chain(&raws.sums);
    let seen: usize = all.map(|w| w.matches(")#").count()).sum();
    let docs: usize = (raws.heredocs.iter())
        .map(|h| h.doc.value.matches(")#").count())
        .sum();
    if src.matches(")#").count() > seen + docs {
        return unread("括號後面緊接 #");
    }
    Ok(())
}

/// 開頭像 `名字[`，而引號外沒有收尾的 `]`。
fn open_index(raw: &str) -> bool {
    let Some((name, rest)) = raw.split_once('[') else {
        return false;
    };
    if !is_name(name) {
        return false;
    }
    let mut quote = None;
    let mut chars = rest.chars();
    while let Some(c) = chars.next() {
        match (quote, c) {
            (None, ']') => return false,
            (None | Some('"'), '\\') => {
                chars.next();
            }
            (None, '"' | '\'') => quote = Some(c),
            (Some(q), c) if q == c => quote = None,
            _ => {}
        }
    }
    true
}

/// 語法樹裡每一段原文，各出現一次。
#[derive(Default)]
struct Raws<'a> {
    words: Vec<&'a str>,
    tests: Vec<&'a str>,
    sums: Vec<&'a str>,
    heredocs: Vec<&'a ast::IoHereDocument>,
    /// 每個 `X=( … )` 的 `)` 後面是原文第幾個位元組。
    arrays: Vec<usize>,
    /// `( (` 開頭的兩層括號裡有 heredoc。
    twin: bool,
}

impl<'a> Raws<'a> {
    fn list(&mut self, list: &'a ast::CompoundList) {
        for ast::CompoundListItem(and_or, _) in &list.0 {
            let more = and_or.additional.iter().map(|x| match x {
                ast::AndOr::And(p) | ast::AndOr::Or(p) => p,
            });
            for c in std::iter::once(&and_or.first)
                .chain(more)
                .flat_map(|p| &p.seq)
            {
                self.command(c);
            }
        }
    }

    fn command(&mut self, c: &'a Command) {
        match c {
            Command::Simple(s) => {
                self.words
                    .extend(s.word_or_name.iter().map(|w| w.value.as_str()));
                let prefix = s.prefix.iter().flat_map(|p| &p.0);
                for item in prefix.chain(s.suffix.iter().flat_map(|p| &p.0)) {
                    self.item(item);
                }
            }
            Command::Compound(c, redirects) => {
                self.compound(c);
                self.redirects(redirects.as_ref());
            }
            Command::Function(f) => {
                self.words.push(&f.fname.value);
                self.compound(&f.body.0);
                self.redirects(f.body.1.as_ref());
            }
        }
    }

    fn item(&mut self, item: &'a ast::CommandPrefixOrSuffixItem) {
        use ast::CommandPrefixOrSuffixItem as I;
        match item {
            I::IoRedirect(r) => self.redirect(r),
            I::Word(w) => self.words.push(&w.value),
            I::ProcessSubstitution(_, s) => self.list(&s.list),
            I::AssignmentWord(a, w) => match &a.value {
                ast::AssignmentValue::Scalar(_) => self.words.push(&w.value),
                // 陣列的每個字各算一次；整段原文也算的話同一個 `)#` 會數到兩次、漏掉被當註解的。
                ast::AssignmentValue::Array(list) => {
                    let end = w.loc.as_ref().map(|l| l.end.byte_offset);
                    self.arrays.push(end.unwrap_or(usize::MAX));
                    if let ast::AssignmentName::ArrayElementName(name, index) = &a.name {
                        self.words.extend([name.as_str(), index]);
                    }
                    for (key, value) in list {
                        self.words.extend(key.iter().map(|k| k.value.as_str()));
                        self.words.push(&value.value);
                    }
                }
            },
        }
    }

    fn redirects(&mut self, list: Option<&'a ast::RedirectList>) {
        list.iter()
            .flat_map(|l| &l.0)
            .for_each(|r| self.redirect(r));
    }

    fn redirect(&mut self, r: &'a IoRedirect) {
        match r {
            IoRedirect::HereDocument(_, h) => self.heredocs.push(h),
            IoRedirect::HereString(_, w) | IoRedirect::OutputAndError(w, _) => {
                self.words.push(&w.value);
            }
            IoRedirect::File(_, _, to) => match to {
                IoFileRedirectTarget::Fd(_) => {}
                IoFileRedirectTarget::ProcessSubstitution(_, s) => self.list(&s.list),
                IoFileRedirectTarget::Filename(w) | IoFileRedirectTarget::Duplicate(w) => {
                    self.words.push(&w.value);
                }
            },
        }
    }

    fn compound(&mut self, c: &'a CompoundCommand) {
        match c {
            CompoundCommand::Arithmetic(a) => self.sums.push(&a.expr.value),
            CompoundCommand::ArithmeticForClause(f) => {
                let all = [&f.initializer, &f.condition, &f.updater];
                self.sums
                    .extend(all.into_iter().flatten().map(|e| e.value.as_str()));
                self.list(&f.body.list);
            }
            CompoundCommand::BraceGroup(b) => self.list(&b.list),
            CompoundCommand::Subshell(s) => {
                let first = s.list.0.first().and_then(|i| i.0.first.seq.first());
                let two = matches!(
                    first,
                    Some(Command::Compound(CompoundCommand::Subshell(_), _))
                );
                let from = self.heredocs.len();
                self.list(&s.list);
                self.twin |= two && self.heredocs.len() > from;
            }
            CompoundCommand::ForClause(f) => {
                self.words
                    .extend(f.values.iter().flatten().map(|w| w.value.as_str()));
                self.list(&f.body.list);
            }
            CompoundCommand::CaseClause(c) => {
                self.words.push(&c.value.value);
                for item in &c.cases {
                    self.words
                        .extend(item.patterns.iter().map(|w| w.value.as_str()));
                    item.cmd.iter().for_each(|l| self.list(l));
                }
            }
            CompoundCommand::IfClause(i) => {
                self.list(&i.condition);
                self.list(&i.then);
                for e in i.elses.iter().flatten() {
                    e.condition.iter().for_each(|l| self.list(l));
                    self.list(&e.body);
                }
            }
            CompoundCommand::WhileClause(w) | CompoundCommand::UntilClause(w) => {
                self.list(&w.0);
                self.list(&w.1.list);
            }
            CompoundCommand::Coprocess(c) => self.command(&c.body),
            CompoundCommand::ExtendedTest(t) => self.test(&t.expr),
        }
    }

    fn test(&mut self, e: &'a ast::ExtendedTestExpr) {
        use ast::ExtendedTestExpr as E;
        match e {
            E::And(a, b) | E::Or(a, b) => {
                self.test(a);
                self.test(b);
            }
            E::Not(a) | E::Parenthesized(a) => self.test(a),
            E::UnaryTest(_, w) => self.tests.push(&w.value),
            E::BinaryTest(_, a, b) => self.tests.extend([a.value.as_str(), &b.value]),
        }
    }
}
