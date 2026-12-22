//! 把 AI 下的一行 shell 指令拆成「會執行哪些程式、各帶什麼字、在哪個資料夾」（`read`），給擋指令的規則看。
//! 不知道 GitHub、不知道哪些位置要保護：那些在 `github.rs` 這類規則檔。純函式：不讀檔、不起程式。
//!
//! 語法用 `brush-parser` 解析，這裡走它的語法樹。規矩：
//! - 讀不懂、疊太深、展開太多、解析途中當掉，一律回 `Err`（規則照樣往外丟＝不准），不猜。
//! - `brush-parser` 有幾種寫法會默默讀錯（bash 會執行、它看不到）：`check` 列的那幾道檢查碰到就回 `Err`。
//!   升它的版本時 tests/guard_shell.rs 那張表紅就不升。
//! - 看不出來的字留成 `Part::Unknown`，由規則決定當成最壞還是沒事。
//! - 變數記得同一行裡給過的每一個值，不分先後與 `||`、`if` 哪一邊；`cd` 只加可能的位置、不拿掉舊的：寧可多看。
//!
//! 看不到的（刻意不處理）：先寫成檔再執行、`python3 -c`、編碼後再解開、`curl … | bash`、看不出圈數的迴圈裡 `cd ..`。

use super::{Ask, Context};
use brush_parser::ast::{self, Command, CompoundCommand, IoFileRedirectTarget, IoRedirect};
use brush_parser::word::{self, BraceExpressionMember, BraceExpressionOrText, Parameter};
use brush_parser::word::{ParameterExpr, SpecialParameter, TildeExpr, WordPiece};
use brush_parser::{Parser, ParserOptions};
use serde_json::Value;
use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::path::Path;
use std::sync::Arc;

/// 語法疊幾層（括號、大括號、`if`、`$(…)` 都算）；超過回 `Err`，不讓遞迴用完堆疊。
const MAX_DEPTH: usize = 100;
/// 送進套件之前先擋的層數，與解析用的堆疊：量過 2,000 層要 64 MB（開發建置），500 層綽綽有餘。
const MAX_OPEN: usize = 500;
const STACK: usize = 64 * 1024 * 1024;
/// `bash -c "bash -c …"` 往裡看幾層。
const MAX_SHELLS: usize = 8;
/// 一個指令照多值的變數、大括號最多展開幾種。
const MAX_ALTS: usize = 256;
/// `for` 的清單最多照幾個值各拆一次。
const MAX_LOOP: usize = 64;
/// 整行最多幾個 `Run`、幾個可能的資料夾、合計多少個字加資料夾。
const MAX_RUNS: usize = 4_096;
const MAX_DIRS: usize = 1_024;
const MAX_COST: usize = 1_000_000;
const SUM: &str = "算式裡有換行或 ;";
const TOO_MANY: &str = "迴圈展開太多";

/// 往裡面那一行傳「看不出來的一段」用的記號（私用區字元）；原文真的有這個字時也當看不出來。
const MARK: char = '\u{E000}';

/// 一次 Bash 詢問拆開的結果；不是 Bash 回 `Ok(None)`。讀不懂、疊太深、解析途中當掉回 `Err`。
pub fn of(ask: &Ask, ctx: &Context) -> Result<Option<Line>, String> {
    if ask.tool != "Bash" {
        return Ok(None);
    }
    read(command(ask)?, &ask.cwd, &ctx.home).map(Some)
}

/// Bash 詢問的 `command`；缺或不是字串回 `Err`。
pub fn command(ask: &Ask) -> Result<&str, String> {
    ask.input
        .get("command")
        .and_then(Value::as_str)
        .ok_or_else(|| "Bash 的 command 缺或不是字串".to_string())
}

pub fn read(command: &str, cwd: &Path, home: &Path) -> Result<Line, String> {
    if !cwd.is_absolute() {
        return Err(format!("工作資料夾「{}」不是絕對路徑", cwd.display()));
    }
    if nested(command) > MAX_OPEN {
        return Err(format!("疊超過 {MAX_DEPTH} 層"));
    }
    let work = || {
        let mut r = Reader::new(cwd, home);
        r.program(command)?;
        r.functions()?;
        r.runs.sort_by_key(|(order, _)| *order);
        Ok(Line {
            runs: r.runs.into_iter().map(|(_, run)| run).collect(),
        })
    };
    // 另起一條堆疊大的執行緒：套件解析很深的括號會用完平常的堆疊，那是整支程式倒掉、接不住。
    let done = std::thread::scope(|s| {
        let thread = std::thread::Builder::new().stack_size(STACK);
        let thread = thread.spawn_scoped(s, work);
        thread.map(std::thread::ScopedJoinHandle::join)
    });
    match done {
        Ok(Ok(Ok(line))) => Ok(line),
        Ok(Ok(Err(Fail::Read(e) | Fail::Limit(e)))) => Err(e),
        Ok(Err(_)) => Err("解析途中當掉".to_string()),
        Err(e) => Err(format!("起不了解析用的執行緒：{e}")),
    }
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
    /// 由外到內包在哪些東西裡。
    pub wraps: Vec<Wrap>,
    /// 自己或外面任何一層後面接 `&`。
    pub background: bool,
    /// 標準輸入看得出來的內容。
    stdin: Option<Arc<Word>>,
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
        self.reach(&to, 0, |_| {})
            .iter()
            .any(|(at, _)| *at == to.len())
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

    /// 絕對路徑的字可不可能是 `place` 或在它裡面。先收 `..`；看不出來的可以是任何幾段，
    /// 但 `place` 自己的名字（最後一段）要由確定的字或樣式對上（不然 `cd $X` 之後什麼都不能做）。
    pub fn may_be_inside(&self, place: &Path) -> bool {
        let to: Vec<char> = place.to_string_lossy().chars().collect();
        let name = to.iter().rposition(|c| *c == '/').map_or(0, |i| i + 1);
        let mut inside = false;
        let word = self.tidy();
        let last = word.reach(&to, name, |s| inside = inside || s == (to.len(), true));
        inside || last.contains(&(to.len(), true))
    }

    /// 收掉 `.`、空段與 `..`。`..` 前面那段看不出來時，整個前綴都可能被退掉：剩下「可能是任何地方」。
    fn tidy(&self) -> Word {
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
        Word::from_parts(parts)
    }

    /// 照一個字元切開（只切確定的字）。
    fn split(&self, by: char) -> Vec<Word> {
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
        self.split('/').pop().unwrap_or_default()
    }

    pub fn join(&self, sep: &str, other: &Word) -> Word {
        let sep = std::iter::once(Part::Text(sep.to_string()));
        Word::from_parts(
            (self.parts.iter().cloned())
                .chain(sep)
                .chain(other.parts.iter().cloned()),
        )
    }

    /// 拿這個字從頭比 `to`，回比完停得到的每個位置；第二格是「`name` 之後有沒有由確定的字或樣式對上」。
    /// `edge` 在字還沒比完、下一個可能是 `/` 或空的時候，拿當下的位置叫一次。
    fn reach(
        &self,
        to: &[char],
        name: usize,
        mut edge: impl FnMut((usize, bool)),
    ) -> BTreeSet<(usize, bool)> {
        let mut now = BTreeSet::from([(0, false)]);
        for part in &self.parts {
            let mut next = BTreeSet::new();
            for (at, sure) in now {
                let one = |ok: bool| ok.then_some((at + 1, sure || at >= name));
                match part {
                    Part::Text(t) => {
                        let mut state = Some((at, sure));
                        for c in t.chars() {
                            let Some((at, sure)) = state else { break };
                            if c == '/' {
                                edge((at, sure));
                            }
                            state =
                                (to.get(at) == Some(&c)).then_some((at + 1, sure || at >= name));
                        }
                        next.extend(state);
                    }
                    Part::Unknown => {
                        edge((at, sure));
                        next.extend((at..=to.len()).map(|i| (i, sure)));
                    }
                    Part::Glob(g) if g == "*" => {
                        edge((at, sure));
                        let stop = to[at..].iter().position(|c| *c == '/');
                        let end = stop.map_or(to.len(), |n| at + n);
                        next.extend((at..=end).map(|i| (i, sure || (i > at && i > name))));
                    }
                    Part::Glob(g) => {
                        next.extend(to.get(at).and_then(|c| one(*c != '/' && class(g, *c))));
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
    while let Some(c) = rest.chars().next() {
        let len = match c {
            '*' | '?' => 1,
            '[' => rest[1..]
                .char_indices()
                .find(|(i, c)| *c == ']' && *i > 0)
                .filter(|(i, _)| !rest[1..=*i].contains(['/', ' ']))
                .map_or(0, |(i, _)| i + 2),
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

/// 後面接「要執行的程式」的外殼。
const RUNNERS: &[&str] = &[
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
];

/// 後面的字只是文字，不當程式找。
const TEXTS: &[&str] = &[
    "echo", "printf", "grep", "egrep", "fgrep", "rg", "ag", "sed", "awk", "jq", "man", "which",
    "type", "whereis", "apropos", "test", "[", "git", "gh",
];

const SHELLS: &[&str] = &["bash", "sh", "dash", "zsh", "ksh"];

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
    let Some(first) = words.first().map(|w| w.base()) else {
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
        let mut skip = usize::from(["flock", "uv", "busybox", "npx"].contains(&runner));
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
            self.at(j, sure);
            let of_option = j > i + 1 && self.words[j - 1].head().starts_with('-');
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
            if let Some((name, _)) = head.split_once('=') {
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

/// 幾種可能的展開。
type Alts<T> = Vec<Vec<T>>;

/// 函式本體留到整行走完再看：那時候同一行裡的變數與 `cd` 過的地方都知道了。
struct Later {
    def: ast::FunctionDefinition,
    wraps: Vec<Wrap>,
    background: bool,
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
    /// 整行出現過的全部資料夾（函式本體用）。
    all_dirs: Vec<Word>,
    /// 前面的數字是出現順序：函式本體晚點才拆，靠它排回定義的地方。
    runs: Vec<(usize, Run)>,
    next: usize,
    later: VecDeque<Later>,
    /// 正在試走函式本體（只看它改哪些變數、`cd` 去哪）：不排進 `later`。
    trying: bool,
    /// 正在走函式本體：`runs` 都排在這個位置。
    pinned: Option<usize>,
    wraps: Vec<Wrap>,
    background: bool,
    stdin: Option<Arc<Word>>,
    depth: usize,
    shells: usize,
    cost: usize,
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
    fn new(cwd: &Path, home: &Path) -> Reader {
        let cwd = Word::new(&cwd.to_string_lossy());
        Reader {
            home: home.to_string_lossy().into_owned(),
            vars: BTreeMap::new(),
            arrays: BTreeMap::new(),
            unset: Vec::new(),
            dirs: Arc::from([cwd.clone()]),
            all_dirs: vec![cwd],
            runs: Vec::new(),
            next: 0,
            later: VecDeque::new(),
            trying: false,
            pinned: None,
            wraps: Vec::new(),
            background: false,
            stdin: None,
            depth: 0,
            shells: 0,
            cost: 0,
            single: false,
            wide: false,
        }
    }

    fn spend(&mut self, n: usize) -> Done {
        self.cost += n + 1;
        if self.cost > MAX_COST || self.runs.len() > MAX_RUNS {
            return Err(Fail::Limit(TOO_MANY.to_string()));
        }
        Ok(())
    }

    /// 包一層再走；出來時還原。`fork` 是另開一個 shell（裡面的 `cd` 不影響外面）。
    fn inside(&mut self, wrap: Wrap, fork: bool, go: impl FnOnce(&mut Self) -> Done) -> Done {
        if self.depth >= MAX_DEPTH {
            return Err(Fail::Limit(format!("疊超過 {MAX_DEPTH} 層")));
        }
        let (dirs, stdin) = (self.dirs.clone(), self.stdin.clone());
        self.depth += 1;
        self.wraps.push(wrap);
        let done = go(self);
        self.wraps.pop();
        self.depth -= 1;
        self.stdin = stdin;
        if fork {
            self.dirs = dirs;
        }
        done
    }

    fn program(&mut self, src: &str) -> Done {
        if src.contains('\0') {
            return unread("有 NUL 字元");
        }
        let parsed = Parser::new(std::io::Cursor::new(src.as_bytes()), &options()).parse_program();
        let program = parsed.map_err(|e| Fail::Read(short(&e.to_string())))?;
        check(src, &program)?;
        self.spend(src.len() / 64)?;
        for list in &program.complete_commands {
            self.list(list)?;
        }
        Ok(())
    }

    fn functions(&mut self) -> Done {
        while let Some(f) = self.later.pop_front() {
            self.dirs = Arc::from(self.all_dirs.as_slice());
            self.wraps = f.wraps;
            self.background = f.background;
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

    fn list(&mut self, list: &ast::CompoundList) -> Done {
        for ast::CompoundListItem(and_or, end) in &list.0 {
            let before = self.background;
            self.background |= matches!(end, ast::SeparatorOperator::Async);
            self.pipeline(&and_or.first)?;
            for more in &and_or.additional {
                let (ast::AndOr::And(p) | ast::AndOr::Or(p)) = more;
                self.pipeline(p)?;
            }
            self.background = before;
        }
        Ok(())
    }

    fn pipeline(&mut self, p: &ast::Pipeline) -> Done {
        let outer = self.stdin.clone();
        for (i, c) in p.seq.iter().enumerate() {
            let from = self.runs.len();
            self.command(c)?;
            if i + 1 < p.seq.len() {
                self.stdin = self.output(from);
            }
        }
        self.stdin = outer;
        Ok(())
    }

    /// `from` 之後那幾個 `Run` 印得出什麼：只認 `echo`、`printf`、`cat`、`tee`。
    fn output(&self, from: usize) -> Option<Arc<Word>> {
        let mut out: Vec<Part> = Vec::new();
        for (_, run) in &self.runs[from..] {
            let inner = run.wraps.get(self.wraps.len()..).unwrap_or_default();
            if inner.contains(&Wrap::Subst) {
                continue; // `$(…)` 裡印的進了那個字，不在這裡。
            }
            let said = |name: &str| (find(&run.words, name).into_iter()).find(|(_, sure)| *sure);
            if let Some((args, _)) = said("echo") {
                let raw = args.iter().take_while(|w| is_echo_flag(w)).count();
                let escapes = args[..raw].iter().any(|w| w.head().contains('e'));
                let line = spaced(&args[raw..]);
                out.extend(if escapes { escaped(&line) } else { line }.parts);
                if !args[..raw].iter().any(|w| w.head().contains('n')) {
                    out.push(Part::Text("\n".to_string()));
                }
            } else if let Some((args, _)) = said("printf") {
                out.extend(escaped(&spaced(&args)).parts);
            } else if said("cat").or_else(|| said("tee")).is_some() {
                out.extend(run.stdin.iter().flat_map(|w| w.parts.clone()));
            }
        }
        (!out.is_empty()).then(|| Arc::new(Word::from_parts(out)))
    }

    fn command(&mut self, c: &Command) -> Done {
        match c {
            Command::Simple(s) => self.simple(s),
            Command::Compound(c, redirects) => {
                let stdin = self.stdin.clone();
                self.block_redirects(redirects.as_ref())?;
                self.compound(c)?;
                self.stdin = stdin;
                Ok(())
            }
            Command::Function(def) => {
                let order = self.pinned.unwrap_or(self.next * 2);
                // 先試走一次：它改的變數往後都看不出來，`cd` 過的地方往後都可能在。
                let (runs, vars) = (self.runs.len(), self.vars.clone());
                let trying = std::mem::replace(&mut self.trying, true);
                self.function_body(def)?;
                self.trying = trying;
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
                        background: self.background,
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
            CompoundCommand::Arithmetic(a) => self.inner_only(&a.expr.value),
            CompoundCommand::ArithmeticForClause(f) => self.inside(Wrap::Loop, false, |r| {
                for e in [&f.initializer, &f.condition, &f.updater]
                    .into_iter()
                    .flatten()
                {
                    r.inner_only(&e.value)?;
                }
                r.repeat(|r| r.list(&f.body.list))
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
                        r.list(body)?;
                    }
                }
                Ok(())
            }),
            CompoundCommand::IfClause(i) => self.inside(Wrap::If, false, |r| {
                r.list(&i.condition)?;
                r.list(&i.then)?;
                for e in i.elses.iter().flatten() {
                    if let Some(c) = &e.condition {
                        r.list(c)?;
                    }
                    r.list(&e.body)?;
                }
                Ok(())
            }),
            CompoundCommand::WhileClause(w) | CompoundCommand::UntilClause(w) => {
                self.inside(Wrap::Loop, false, |r| {
                    r.repeat(|r| {
                        r.list(&w.0)?;
                        r.list(&w.1.list)
                    })
                })
            }
            CompoundCommand::Coprocess(c) => {
                self.inside(Wrap::Coproc, true, |r| r.command(&c.body))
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
        let (vars, runs) = (self.vars.clone(), self.runs.len());
        go(self)?;
        if self.vars != vars {
            self.runs.truncate(runs);
            go(self)?;
        }
        Ok(())
    }

    fn for_loop(&mut self, f: &ast::ForClauseCommand) -> Done {
        let mut values: Vec<Word> = Vec::new();
        for w in f.values.iter().flatten() {
            for v in self.fields(&w.value)?.into_iter().flatten() {
                if !values.contains(&v) {
                    values.push(v);
                }
            }
        }
        let name = &f.variable_name;
        if values.is_empty() || values.len() > MAX_LOOP {
            self.vars.insert(name.clone(), None);
            return self.repeat(|r| r.list(&f.body.list));
        }
        // 每一圈的資料夾都從迴圈開始時那份算起（不然 `cd $d; …; cd ..` 每圈加倍），出來時合起來。
        let start = self.dirs.clone();
        let mut after = start.to_vec();
        for v in &values {
            self.dirs = start.clone();
            self.vars.insert(name.clone(), Some(vec![v.clone()]));
            self.list(&f.body.list)?;
            if !Arc::ptr_eq(&start, &self.dirs) {
                after = merged(&after, &self.dirs);
            }
        }
        self.set_dirs(after)?;
        self.vars.insert(name.clone(), Some(values));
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
        let (writes, raw) = match r {
            IoRedirect::HereString(_, w) => {
                let word = self.scalar(&w.value)?.pop().unwrap_or_default();
                return Ok(Some(Arc::new(word)));
            }
            IoRedirect::HereDocument(_, h) if h.requires_expansion => {
                let pieces = word::parse_heredoc(&h.doc.value, &options());
                let pieces = pieces.map_err(|e| Fail::Read(short(&e.to_string())))?;
                let bits = self.pieces(&pieces, true)?.pop().unwrap_or_default();
                return Ok(Some(Arc::new(glue(bits))));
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
        let said = self.output(from);
        self.wraps.pop();
        Ok(said)
    }

    fn simple(&mut self, s: &ast::SimpleCommand) -> Done {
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
                            let values = self.scalar(&w.value)?;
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
                            let old = self.arrays.entry(name.clone()).or_default();
                            if a.append {
                                old.iter_mut().for_each(|o| o.extend(list.iter().cloned()));
                            }
                            if !a.append || old.is_empty() {
                                old.push(list);
                            }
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

    fn assign(&mut self, name: &str, values: Vec<Word>, append: bool) {
        let old = self
            .vars
            .entry(name.to_string())
            .or_insert(Some(Vec::new()));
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
        let program = each[0].first().map(Word::base).unwrap_or_default();
        let mut moved = false;
        if program.is("find") && each[0].iter().any(is_exec) {
            moved = each[0].iter().any(|w| w.is("-execdir") || w.is("-okdir"));
            each = find_roots(&each[0]);
        } else if each[0].iter().any(|w| w.base().is("xargs")) {
            let given = self.stdin.as_ref().and_then(|w| w.text());
            fill_xargs(&mut each[0], given.as_deref());
        }
        for words in each {
            let dirs = self.dirs.clone();
            if moved && let Some(root) = words.get(1).cloned() {
                let under = root.join("/", &Word::unknown());
                let under = under.paths_from(&dirs, Path::new(&self.home));
                self.dirs = Arc::from(merged(&dirs, &under));
            }
            let stdin = self.stdin.clone();
            self.push(words.clone(), &got.set, got.redirects.clone(), stdin)?;
            self.dirs = dirs;
            self.built_in(&words)?;
            self.nested(&words, &got.feeds)?;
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
        self.spend(words.len() + self.dirs.len() + set.len())?;
        let order = self.pinned.unwrap_or(self.next * 2 + 1);
        self.next += 1;
        let run = Run {
            words,
            set,
            unset,
            redirects,
            dirs: self.dirs.clone(),
            wraps: self.wraps.clone(),
            background: self.background,
            stdin,
        };
        self.runs.push((order, run));
        Ok(())
    }

    /// `cd`、`export`、`read` 這類改到後面的內建指令。
    fn built_in(&mut self, words: &[Word]) -> Done {
        for (args, _) in named(words, "cd").into_iter().chain(named(words, "pushd")) {
            let is_flag = |w: &Word| w.head().starts_with(['-', '+']) && !w.is("-");
            match args.into_iter().find(|w| !is_flag(w)) {
                // 回到上一個：去過的都還留著，不用加。
                Some(to) if to.is("-") => {}
                Some(to) => self.go(&to)?,
                None => {
                    for home in self.lookup("HOME") {
                        self.go(&home)?;
                    }
                }
            }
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
        let name = words.first().map(Word::base).unwrap_or_default();
        if name.is("unset") {
            self.unset.extend(words[1..].iter().cloned());
        }
        let reads = [
            "read",
            "mapfile",
            "readarray",
            "getopts",
            "printf",
            "let",
            "unset",
        ];
        if reads.iter().any(|r| name.is(r)) {
            // `printf -v X`、`read X`：名字後面的都可能被改；純文字的 `printf x` 多標幾個沒有影響。
            for var in words[1..].iter().filter_map(Word::text) {
                let var = var.split('=').next().unwrap_or_default();
                if is_name(var) && (!name.is("printf") || words[1].is("-v")) {
                    self.vars.insert(var.to_string(), None);
                    self.arrays.remove(var);
                }
            }
        }
        Ok(())
    }

    /// 多一個可能的所在資料夾。
    fn go(&mut self, to: &Word) -> Done {
        if to.parts.is_empty() {
            return Ok(());
        }
        let more = to.paths_from(&self.dirs, Path::new(&self.home));
        self.set_dirs(merged(&self.dirs, &more))?;
        self.all_dirs = merged(&self.all_dirs, &more);
        Ok(())
    }

    fn set_dirs(&mut self, dirs: Vec<Word>) -> Done {
        self.spend(dirs.len())?;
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
        }
        for name in ["source", "."] {
            if words.first().is_some_and(|w| w.is(name)) {
                let from_stdin = words.get(1).is_some_and(is_stdin);
                let given = self.stdin.clone().filter(|_| from_stdin);
                for text in given.iter().chain(feeds) {
                    self.sub(name, text, true, true)?;
                }
            }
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
        self.shells += 1;
        let done = self.inside(Wrap::Shell(shell.to_string()), !same, |r| {
            if !stdin {
                return r.program(&src);
            }
            r.stdin = None;
            r.inside(Wrap::Stdin, false, |r| r.program(&src))
        });
        self.shells -= 1;
        match done {
            Err(Fail::Read(_)) if !sure => Ok(()),
            done => done,
        }
    }

    // ---- 字的展開 ----

    fn lookup(&self, name: &str) -> Vec<Word> {
        let many = match self.vars.get(name) {
            Some(Some(list)) => list.clone(),
            Some(None) => return vec![Word::unknown()],
            None if name == "HOME" => vec![Word::new(&self.home)],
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
            all = self.product(all, &alts, vec![Word::unknown()]);
        }
        Ok(all)
    }

    /// 不切成幾個字的地方（`X=…` 的值、轉向的檔名）：每種可能一個字。
    fn scalar(&mut self, raw: &str) -> Done<Vec<Word>> {
        let pieces = parse_word(raw)?;
        let mut out: Vec<Word> = self.pieces(&pieces, false)?.into_iter().map(glue).collect();
        out.sort();
        out.dedup();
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

    /// 每一種 `left` 接每一種 `right`；太多就整個當 `lost`。
    fn product<T: Clone>(&mut self, left: Alts<T>, right: &Alts<T>, lost: Vec<T>) -> Alts<T> {
        if left.len() * right.len() > MAX_ALTS {
            self.wide = true;
            return vec![lost];
        }
        let mut out = Vec::with_capacity(left.len() * right.len());
        for a in &left {
            for b in right {
                out.push(a.iter().chain(b).cloned().collect());
            }
        }
        out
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
            } else {
                plain.clear();
            }
            let alts = self.piece(&p.piece, quoted)?;
            all = self.product(all, &alts, vec![Bit::Part(Part::Unknown)]);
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
                alts.iter_mut().for_each(|a| a.insert(0, Bit::Keep));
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
                self.parameter(e, quoted)?
            }
            WordPiece::CommandSubstitution(s) | WordPiece::BackquotedCommandSubstitution(s) => {
                let from = self.runs.len();
                self.inside(Wrap::Subst, true, |r| r.program(s))?;
                values(vec![self.printed(from)], quoted)
            }
            WordPiece::ArithmeticExpression(a) => {
                if a.value.contains(['\n', ';']) {
                    return unread(SUM);
                }
                self.inner_only(&a.value)?;
                one(vec![Part::Unknown])
            }
        })
    }

    /// `$(…)` 印出來的字：裡面只有一個 `echo` 或讀 heredoc 的 `cat` 才看得出來。
    fn printed(&mut self, from: usize) -> Word {
        let [(_, run)] = &self.runs[from..] else {
            return Word::unknown();
        };
        let name = run.words.first().and_then(Word::text).unwrap_or_default();
        let flag = run.words.get(1).is_some_and(|w| w.head().starts_with('-'));
        if flag || !(name == "echo" || (name == "cat" && run.words.len() == 1)) {
            return Word::unknown();
        }
        self.wraps.push(Wrap::Subst);
        let said = self.output(from);
        self.wraps.pop();
        let mut parts = said.map(|w| w.parts.clone()).unwrap_or_default();
        if parts.iter().any(|p| matches!(p, Part::Glob(_))) || parts.is_empty() {
            return Word::unknown();
        }
        if let Some(Part::Text(t)) = parts.last_mut() {
            t.truncate(t.trim_end_matches('\n').len());
        }
        Word::from_parts(parts)
    }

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
                    let known = matches!(self.vars.get(name), Some(Some(_)));
                    if !known {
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
            Parameter::NamedWithAllIndices { name, .. } => match self.arrays.get(name) {
                Some(lists) if !(self.single && lists.len() > 1) => (lists.iter())
                    .map(|list| {
                        let each = list
                            .iter()
                            .map(|w| values(vec![w.clone()], quoted).remove(0));
                        each.collect::<Vec<_>>().join(&Bit::Space)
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
            word::parse_heredoc(raw, &options())
        } else {
            word::parse(raw, &options())
        };
        let pieces = pieces.map_err(|e| Fail::Read(short(&e.to_string())))?;
        let mut out = self.pieces(&pieces, quoted)?;
        if !quoted {
            // 沒加引號時，字裡的空白照樣切開。
            for bits in &mut out {
                *bits = std::mem::take(bits).into_iter().flat_map(spaces).collect();
            }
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
            'x' => out.extend(code(at, 16, 2)),
            'u' => out.extend(code(at, 16, 4)),
            'U' => out.extend(code(at, 16, 8)),
            '0' => out.extend(code(at - 1, 8, 4)),
            '1'..='7' => out.extend(code(at - 1, 8, 3)),
            'c' => i += 1,
            other => out.push(other),
        }
    }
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
    ["-", "/dev/stdin", "/dev/fd/0", "/proc/self/fd/0"]
        .iter()
        .any(|x| w.is(x))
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
    let mark = list.iter().find_map(|f| match f.name.as_str() {
        "-I" => f.value.as_ref()?.text(),
        "-i" | "--replace" => Some("{}".to_string()),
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
            if head.ends_with(['o', 'O']) {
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
            let joined = w.after("--split-string=").or_else(|| w.after("-S"));
            let Some(first) = joined else { continue };
            let mut list = vec![first];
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
            // `tmux new -d "…"`：前面的子指令一起當一行讀，讀不懂不算整行讀不懂。
            add(
                name,
                args.get(i..).unwrap_or_default(),
                sure && name != "tmux" && name != "screen",
            );
        }
    }
    for (args, sure) in named(words, "parallel") {
        let cut = args.iter().position(|w| w.is(":::")).unwrap_or(args.len());
        add("parallel", &args[..cut], sure);
        for w in args.iter().skip(cut + 1) {
            add("parallel", std::slice::from_ref(w), false);
        }
    }
    for (args, sure) in named(words, "trap") {
        add(
            "trap",
            &args[..args.len().min(1)],
            sure && !args.first().is_some_and(|w| w.is("-")),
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
    // 2. `a[1<<n ]=1`：套件當成 heredoc，後面幾行都吃掉。
    for h in &raws.heredocs {
        let plain = |c: char| c.is_alphanumeric() || "_-.\"'\\".contains(c);
        let at = h.here_end.loc.as_ref().map_or(0, |l| l.start.byte_offset);
        let before = src.get(..at).unwrap_or(src);
        let line = before.rsplit('\n').next().unwrap_or_default();
        let open = line.matches('[').count() > line.matches(']').count();
        if open || !h.here_end.value.chars().all(plain) {
            return unread("<< 的結束字看不懂");
        }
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
            CompoundCommand::Subshell(s) => self.list(&s.list),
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
