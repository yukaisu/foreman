//! 一行指令讀寫哪些路徑、碰不碰得到受保護的位置（`first`）。只管「碰到哪裡」，不知道有哪些規則；
//! 路徑在不在位置裡一律交給 `files.rs`，這裡不自己比。
//!
//! 分不清一支程式會讀還是會寫時當成會寫：只有 `READERS` 那幾支算只會讀，冷門的只讀程式會被多擋。
//! 一個字可能藏著好幾個路徑（`--out=檔`、`-o檔`、`f=@檔`），每一個都比（`inner`）。
//!
//! 看不到的（README〈AI 擋得住與擋不住的〉）：
//! - `shell.rs`「看不到的」那幾種、整個看不出來的檔名（`cat $X`）。
//! - `find … | while read f`、`sed`／`awk` 自己的語法寫檔、`-c "…"` 那段程式自己組出來的檔名。
//! - `git` 會寫哪些檔：另有規則看，這裡只看它讀的。

use super::files::{Act, NamePattern, Seg, may_hit, real};
use super::shell::{Flag, Line, Part, Run, Word, Wrap, flags, listed};
use super::{Context, Place, PlaceKind, normalize};
use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

/// 碰到的第一個地方。
#[derive(Debug, Clone)]
pub struct Touch<'a> {
    pub place: &'a Place,
    pub act: Act,
    pub how: How,
    /// AI 寫的那個路徑的最後一段，寫進給它的那句話。
    pub shown: String,
}

/// 怎麼碰到的。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum How {
    /// 路徑就在受保護的位置裡。
    Inside,
    /// 路徑是它的上層，而這支程式會整個掃過去、搬走或改掉。
    Above,
    /// 人在它裡面（或上層），由程式自己決定寫哪些檔。
    Standing,
}

/// 只會讀的程式。會寫檔的（`xxd`、`uniq`、`tree`）不要加進來；加之前看它的說明有沒有「輸出到檔」的選項，
/// 有的話同時加進 `WRITE_FLAGS`。漏了只會多擋。
const READERS: &str = " cat tac ls head tail less more grep egrep fgrep rg ag find fd stat file wc diff cmp comm \
md5sum sha1sum sha256sum du df readlink realpath test [ [[ cd pushd popd pwd which type whereis echo printf jq yq \
sort cut nl od hexdump strings basename dirname awk sed column paste tr bat export source . ps pgrep ss lsof sleep \
kill wait true false set exit declare local read if man command ";

/// 只會讀的程式裡，帶了哪個選項就會寫檔：程式、短的、長的。
const WRITE_FLAGS: &[(&str, &str, &str)] = &[
    ("sed", "-i", "--in-place"),
    ("yq", "-i", "--inplace"),
    ("sort", "-o", "--output"),
    ("less", "-o", "--log-file"),
    ("less", "-O", "--LOG-FILE"),
];

/// 後面的字只是文字，不是檔名。
const PLAIN: &str = " echo printf ";

/// 第一個不是選項的字是樣式、不是檔名。
const PATTERN: &str = " grep egrep fgrep rg ag sed awk jq yq ";

/// 一行裡可以直接夾程式的（`python3 -c "…"`）。
const INTERPRETERS: &str = " bash sh dash zsh ksh python python3 node ruby perl deno bun ";

/// 只有最後一個字是目的地的。
const COPIERS: &str = " cp install rsync scp ";

/// 給它一個資料夾就會往裡面搜尋的；沒給路徑時搜尋所在的資料夾。
const SEARCHERS: &str = " rg ag ack ";
const GREPS: &str = " grep egrep fgrep ";

/// 給它一個資料夾就會讀裡面每個檔的。
const PACKERS: &str = " tar bsdtar zip rsync 7z cpio ln ";

/// 自己決定寫哪些檔的：站在哪裡就寫到哪裡。
const UNPACKERS: &str = " tar bsdtar unzip 7z patch cpio ";

/// 給 `/` 就真的會動整台電腦的；別的程式的 `/` 多半是網址（`vite build --base=/`）。
const MOVERS: &str =
    " rm mv cp chmod chown chgrp rsync install find tar bsdtar unzip 7z patch cpio ";

/// 接在 `find` 後面也不會印出檔案內容的。
const QUIET: &str = " ls echo rm du stat basename dirname touch wc test [ file ";

/// 一行最多比多少（每個路徑算它的長度加 100，平常約兩百，等於約一萬個路徑）；每個路徑要問系統好幾次。
/// 真的 AI 下過的一行最多用到幾萬。
const MAX_COST: usize = 2_000_000;
const TOO_MANY: &str = "路徑太多，分成幾次、每次在一個資料夾裡做";

/// Linux 開不了更長的名字與路徑，所以不當成路徑：`python3 -c "…"` 的程式內容多半落在這裡。
const MAX_NAME: usize = 255;
const MAX_PATH: usize = 4096;

/// 這一行第一個碰到受保護位置的地方；沒有是 `None`，算不出來回 `Err`（規則照樣往外丟＝不准）。
pub fn first<'a>(line: &Line, cwd: &Path, ctx: &'a Context) -> Result<Option<Touch<'a>>, String> {
    let mut own: Vec<PathBuf> = ctx.places.iter().flat_map(|p| p.except.clone()).collect();
    own.sort();
    own.dedup();
    if own.is_empty() {
        own.push(normalize(cwd));
    }
    let mut look = Look {
        ctx,
        line,
        own,
        seen: BTreeSet::new(),
        left: MAX_COST,
    };
    for run in &line.runs {
        match look.run(run) {
            Ok(()) => {}
            Err(Stop::Hit(touch)) => return Ok(Some(touch)),
            Err(Stop::Unsure(why)) => return Err(why),
        }
    }
    Ok(None)
}

/// 這一行會寫的檔：轉向的目標，與不是只會讀的程式的參數（含藏在 `=` 後面的）。寧可多列。
pub fn written(line: &Line) -> Vec<Word> {
    let mut out = Vec::new();
    for run in &line.runs {
        let to = run.redirects.iter().filter(|r| r.writes).map(|r| &r.to);
        out.extend(to.flat_map(inner));
        if let Some(c) = Cmd::of(run).filter(Cmd::writes) {
            out.extend(c.targets().into_iter().flat_map(inner));
        }
    }
    out
}

/// 絕對路徑的字碰不碰得到受保護的位置：切成一段一段交給 `may_hit`。樣式開頭不是 `.` 的對不到 `.` 開頭的名字，跟 bash 一樣。
pub fn hit<'a>(ctx: &'a Context, act: Act, path: &Word) -> Result<Option<&'a Place>, String> {
    let steps = steps(path);
    // `/proc/<編號>/root`、`cwd` 是指到別處的捷徑，指到哪要看那支程式。
    let proc = matches!(steps.first(), Some(Step::Text(t)) if t == "proc");
    if proc
        && (steps.iter().skip(2)).any(|s| matches!(s, Step::Text(t) if t == "root" || t == "cwd"))
    {
        return Err("/proc 底下的 root、cwd 看不出指到哪".to_string());
    }
    if steps.is_empty() || not_a_path(path) {
        return Ok(None);
    }
    let segs: Vec<Seg> = steps.iter().map(Step::seg).collect();
    may_hit(ctx, act, &segs)
}

/// 路徑的一段。
enum Step {
    Text(String),
    Glob(Pattern),
    Unknown,
}

impl Step {
    fn seg(&self) -> Seg<'_> {
        match self {
            Step::Text(t) => Seg::Text(t),
            Step::Glob(g) => Seg::Glob(g),
            Step::Unknown => Seg::Unknown,
        }
    }
}

struct Pattern(Word);

impl Pattern {
    /// 樣式開頭不是 `.` 時，`.` 開頭的名字對不上。
    fn skips(&self, name: &str) -> bool {
        name.starts_with('.') && !self.0.starts().starts_with('.')
    }
}

impl NamePattern for Pattern {
    fn matches(&self, name: &str) -> bool {
        !self.skips(name) && self.0.may_be(name)
    }

    fn may_start_with(&self, start: &str) -> bool {
        let head = self.0.starts();
        !self.skips(start) && (head.starts_with(start) || start.starts_with(&head))
    }
}

fn steps(path: &Word) -> Vec<Step> {
    let mut all: Vec<Vec<Part>> = vec![Vec::new()];
    for part in path.parts() {
        let Part::Text(text) = part else {
            all.last_mut()
                .into_iter()
                .for_each(|s| s.push(part.clone()));
            continue;
        };
        for (i, piece) in text.split('/').enumerate() {
            if i > 0 {
                all.push(Vec::new());
            }
            if let Some(last) = all.last_mut().filter(|_| !piece.is_empty()) {
                last.push(Part::Text(piece.to_string()));
            }
        }
    }
    let step = |parts: Vec<Part>| match parts.as_slice() {
        [Part::Text(t)] => Step::Text(t.clone()),
        p if p.contains(&Part::Unknown) => Step::Unknown,
        _ => Step::Glob(Pattern(Word::from_parts(parts))),
    };
    (all.into_iter().filter(|p| !p.is_empty()))
        .map(step)
        .collect()
}

/// 開不了的、或只是指到這支程式自己輸出入的，不當路徑看。
fn not_a_path(w: &Word) -> bool {
    let Some(t) = w.text() else { return false };
    let number = |n: &str| !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit());
    ["/dev/stdin", "/dev/stdout", "/dev/stderr"].contains(&t.as_str())
        || t.strip_prefix("/dev/fd/").is_some_and(number)
        || t.split('/').any(|s| s.len() > MAX_NAME)
}

/// 一個字裡可能藏著的每個路徑：它自己、每個 `=` 後面、`:@,<` 後面看起來像路徑的、短選項黏著的值、`file:` 後面。
fn inner(w: &Word) -> Vec<Word> {
    let head = w.starts();
    // 太長的開不了：只看最後那一段，`python3 -c` 的程式內容不會一個 `=` 抄一份。
    let from = |i: usize| head.len() - i <= MAX_PATH;
    let mut cuts = BTreeSet::new();
    for (i, c) in head.char_indices() {
        let after = i + c.len_utf8();
        let path = head[after..].starts_with(['/', '~', '.']);
        if c == '=' || (path && ":@,<".contains(c)) {
            cuts.insert(after);
        }
    }
    if head.starts_with('-') && !head.starts_with("--") {
        cuts.extend(head.char_indices().skip(2).map(|(i, _)| i));
        cuts.extend((head.len() == 2).then_some(2)); // `-o$X`
    }
    for scheme in ["file://localhost", "file://", "file:"] {
        cuts.extend(head.starts_with(scheme).then_some(scheme.len()));
    }
    let whole = std::iter::once(w.clone());
    let cut = cuts.into_iter().filter(|i| from(*i));
    whole
        .chain(cut.filter_map(|i| w.after(&head[..i])))
        .filter(|w| !w.parts().is_empty())
        .collect()
}

/// 給 AI 看的名字：路徑的最後一段；看不出來就不寫名字。
fn shown(w: &Word) -> String {
    let text = w.text().unwrap_or_default();
    let name = text.trim_end_matches('/').rsplit('/').next();
    name.filter(|n| !n.is_empty() && n.len() <= MAX_NAME)
        .map_or_else(|| "這行指令寫的路徑".to_string(), str::to_string)
}

/// 一次執行拆成：真正的程式、它的參數與選項。
struct Cmd<'r> {
    name: String,
    args: &'r [Word],
    flags: Vec<Flag>,
    /// 參數裡可能是檔名的（拿掉搜尋的樣式）。
    files: Vec<&'r Word>,
}

impl<'r> Cmd<'r> {
    /// 沒有程式（只有指派、轉向）是 `None`。
    fn of(run: &'r Run) -> Option<Cmd<'r>> {
        let at = run.program().0;
        let name = run.words.get(at)?.base().text().unwrap_or_default();
        let args = &run.words[at + 1..];
        let mut c = Cmd {
            name,
            args,
            flags: flags(args, &[]).0,
            files: args.iter().collect(),
        };
        let given = ["-e", "-f"].iter().any(|f| c.has(f))
            || ["--file", "--regexp", "--expression", "--from-file"]
                .iter()
                .any(|f| c.has_long(f));
        // 只有一個字時分不出是樣式還是檔（`yq 檔`），當成檔。
        if c.is(PATTERN) && !given && args.iter().filter(|w| !option(w)).count() > 1 {
            let at = args.iter().position(|w| !option(w));
            let files = args.iter().enumerate().filter(|(i, _)| Some(*i) != at);
            c.files = files.map(|(_, w)| w).collect();
        }
        Some(c)
    }

    fn is(&self, list: &str) -> bool {
        listed(list, &self.name)
    }

    fn has(&self, short: &str) -> bool {
        self.flags.iter().any(|f| f.name == short)
    }

    /// 長選項可以只寫開頭（`--recurs`）。
    fn has_long(&self, long: &str) -> bool {
        (self.flags.iter()).any(|f| f.name.len() > 4 && long.starts_with(&f.name))
    }

    fn says(&self, words: &[&str]) -> bool {
        self.args.iter().any(|w| words.iter().any(|x| w.is(x)))
    }

    /// `find -exec`、`fd -x` 後面的程式。
    fn starts(&self) -> impl Iterator<Item = String> {
        let exec: &[&str] = match self.name.as_str() {
            "find" => &["-exec", "-execdir", "-ok", "-okdir"],
            "fd" => &["-x", "-X", "--exec", "--exec-batch"],
            _ => &[],
        };
        let next = |p: &'r [Word]| p.get(1).map(|w| w.base().text().unwrap_or_default());
        (self.args.windows(2))
            .filter(|p| exec.iter().any(|x| p[0].is(x)))
            .filter_map(next)
    }

    /// 會讀到資料夾裡每個檔的內容。
    fn sweeps(&self) -> bool {
        let all = self.has("-r") || self.has("-R") || self.has_long("--recursive");
        self.searches()
            || self.is(PACKERS)
            || (self.is(" cp scp ") && (all || self.has("-a") || self.has_long("--archive")))
            || (self.name == "diff" && all)
            || self.starts().next().is_some()
    }

    /// 往資料夾裡搜尋內容。
    fn searches(&self) -> bool {
        let deep = self.has("-r")
            || self.has("-R")
            || self.has_long("--recursive")
            || self.says(&["recurse", "-drecurse", "--directories=recurse"]);
        self.is(SEARCHERS)
            || (self.is(GREPS) && deep)
            || (self.name == "git" && self.says(&["--no-index"]))
    }

    /// 會不會寫檔；`git` 另有規則看。
    fn writes(&self) -> bool {
        let flag = |(name, short, long): &(&str, &str, &str)| {
            *name == self.name && (self.has(short) || self.has_long(long))
        };
        let found = self.says(&["-delete", "-fprint", "-fprint0", "-fprintf", "-fls"]);
        self.name != "git"
            && (!self.is(READERS)
                || WRITE_FLAGS.iter().any(flag)
                || (self.name == "awk" && self.says(&["inplace"]))
                || (self.name == "find" && found)
                || self.starts().any(|p| !listed(READERS, &p)))
    }

    /// 會寫檔時，哪幾個字是要寫的地方。
    fn targets(&self) -> Vec<&'r Word> {
        let into = self.has("-t") || self.has_long("--target-directory");
        let last = self.files.iter().rposition(|w| !option(w));
        // 直譯器要跑的那支程式檔只是讀。
        let script = (self.is(INTERPRETERS))
            .then(|| self.files.iter().position(|w| !option(w)))
            .flatten();
        let keep = |i: usize, w: &Word| {
            Some(i) != script && (!self.is(COPIERS) || into || option(w) || Some(i) == last)
        };
        let all = self.files.iter().enumerate();
        all.filter(|(i, w)| keep(*i, w)).map(|(_, w)| *w).collect()
    }
}

fn option(w: &Word) -> bool {
    w.starts().starts_with('-')
}

/// 這次執行可能在哪些資料夾。
struct Spots {
    dirs: Vec<Word>,
    /// 每個 `cd` 都成功時人在 AI 自己的資料夾裡：`..` 開頭的只從這裡算。
    here: Option<Word>,
    /// 要有哪個 `cd` 沒成功才會到的那幾個。只有那裡真的已經有受保護的檔時才算，
    /// 不然 `cd web; …; cd ..; rm a` 都會被擋。
    slips: Vec<Word>,
}

enum Stop<'a> {
    Hit(Touch<'a>),
    Unsure(String),
}

impl From<String> for Stop<'_> {
    fn from(why: String) -> Self {
        Stop::Unsure(why)
    }
}

type Checked<'a> = Result<(), Stop<'a>>;

struct Look<'a, 'l> {
    ctx: &'a Context,
    line: &'l Line,
    /// AI 自己的資料夾（字面與真的位置）。
    own: Vec<PathBuf>,
    /// 已經比過的：做什麼、是不是「真的在才算」、哪個路徑。
    seen: BTreeSet<(bool, bool, Word)>,
    left: usize,
}

impl<'a> Look<'a, '_> {
    fn run(&mut self, run: &Run) -> Checked<'a> {
        use Act::{Read, Write};
        let at = self.spots(run);
        for r in &run.redirects {
            self.inside(if r.writes { Write } else { Read }, &r.to, &at)?;
        }
        for (_, value) in &run.set {
            self.inside(Read, value, &at)?;
        }
        let Some(c) = Cmd::of(run) else { return Ok(()) };
        // 外殼自己的選項與值：`strace -o 檔`、`xargs -a 檔`。`X=值` 只是設定，不會寫。
        let (program, shells) = run.program();
        for (i, w) in run.words[..program].iter().enumerate() {
            if !shells.contains(&i) {
                self.inside(Read, w, &at)?;
                if option(w) || !w.starts().contains('=') {
                    self.inside(Write, w, &at)?;
                }
            }
        }
        self.code(&c, &at)?;
        if c.is(PLAIN) {
            return Ok(());
        }
        for w in &c.files {
            self.inside(Read, w, &at)?;
        }
        if c.searches() {
            for dir in &at.dirs {
                self.above(Read, dir, How::Standing)?;
                if let Some(place) = hit(self.ctx, Read, dir)? {
                    return Err(stop(place, Read, How::Standing, dir));
                }
            }
        }
        if c.sweeps() || (c.is(" find fd ") && self.feeds(run)) {
            for w in &c.files {
                self.over(Read, w, &at, &c)?;
            }
        }
        if !c.writes() {
            return Ok(());
        }
        for w in c.targets() {
            self.inside(Write, w, &at)?;
            self.over(Write, w, &at, &c)?;
        }
        for dir in &at.dirs {
            if self.fresh(Write, false, dir)?
                && let Some(place) = hit(self.ctx, Write, dir)?
            {
                return Err(stop(place, Write, How::Standing, dir));
            }
            if c.is(UNPACKERS) {
                self.above(Write, dir, How::Standing)?;
            }
        }
        Ok(())
    }

    fn mine(&self, dir: &Word) -> bool {
        let at = dir.tidy().text().map(PathBuf::from);
        at.is_some_and(|at| self.own.iter().any(|o| at.starts_with(o)))
    }

    fn spots(&self, run: &Run) -> Spots {
        let home = &self.ctx.home;
        // `env -C 夾`、`uv run --directory 夾`：後面那支程式在那個資料夾裡跑。
        let front = &run.words[..run.program().0];
        let mut moved = Vec::new();
        for (i, w) in front.iter().enumerate() {
            let next = front.get(i + 1).cloned();
            let to = match w.text().as_deref() {
                Some("-C" | "--chdir" | "--directory") => next,
                _ => ["--chdir=", "--directory=", "-C"]
                    .iter()
                    .find_map(|x| w.after(x)),
            };
            moved.extend(to.into_iter().flat_map(|w| w.paths(run, home)));
        }
        if !moved.is_empty() {
            return Spots {
                dirs: moved,
                here: None,
                slips: Vec::new(),
            };
        }
        let Some(here) = run.here.clone().filter(|h| self.mine(h)) else {
            return Spots {
                dirs: run.dirs.to_vec(),
                here: None,
                slips: Vec::new(),
            };
        };
        let above = |dir: &Word| {
            let at = dir.tidy().text().map(PathBuf::from);
            at.is_some_and(|at| self.own.iter().any(|o| o.starts_with(&at) && *o != at))
        };
        let (slips, dirs) = run.dirs.iter().cloned().partition(above);
        Spots {
            dirs,
            here: Some(here),
            slips,
        }
    }

    /// 這個字（與藏在裡面的）在哪些絕對路徑。
    fn paths(&self, w: &Word, at: &Spots) -> Vec<Word> {
        match &at.here {
            Some(here) if w.starts().starts_with("..") => {
                w.paths_from(std::slice::from_ref(here), &self.ctx.home)
            }
            _ => w.paths_from(&at.dirs, &self.ctx.home),
        }
    }

    /// 路徑就在受保護的位置裡。
    fn inside(&mut self, act: Act, w: &Word, at: &Spots) -> Checked<'a> {
        for w in inner(w) {
            for path in self.paths(&w, at) {
                if self.fresh(act, false, &path)?
                    && let Some(place) = hit(self.ctx, act, &path)?
                {
                    return Err(stop(place, act, How::Inside, &w));
                }
            }
            // 絕對路徑跟所在的資料夾無關，上面比過了。
            if !w.paths_from(&[], &self.ctx.home).is_empty() {
                continue;
            }
            for path in w.paths_from(&at.slips, &self.ctx.home) {
                if self.fresh(act, true, &path)?
                    && is_file(&path)
                    && let Some(place) = hit(self.ctx, act, &path)?
                {
                    return Err(stop(place, act, How::Inside, &w));
                }
            }
        }
        Ok(())
    }

    /// 路徑是受保護位置的上層。
    fn over(&mut self, act: Act, w: &Word, at: &Spots, c: &Cmd) -> Checked<'a> {
        for w in inner(w) {
            for path in self.paths(&w, at) {
                if act == Act::Read || !path.is("/") || c.is(MOVERS) {
                    self.above(act, &path, How::Above)?;
                }
            }
        }
        Ok(())
    }

    /// AI 自己資料夾裡那幾樣不算：不然它在自己的資料夾 `rm`、`tar xf` 都會被擋。
    fn above(&mut self, act: Act, path: &Word, how: How) -> Checked<'a> {
        self.spend(path)?;
        if not_a_path(path) {
            return Ok(());
        }
        let places = self.ctx.places.iter().filter(|p| {
            p.kind != PlaceKind::AiSettings && if act == Act::Read { p.read } else { p.write }
        });
        let found = if let Some(text) = path.text() {
            let (plain, real) = (normalize(Path::new(&text)), real(Path::new(&text))?);
            places.into_iter().find(|p| {
                let at = self.ctx.place_path(p);
                at.starts_with(&plain) || at.starts_with(&real)
            })
        } else {
            // 帶萬用字元：一段一段對得上；看不出來的、有 `..` 的不比。
            let steps = steps(path);
            let vague = |s: &Step| match s {
                Step::Unknown => true,
                Step::Text(t) => t == ".." || t == ".",
                Step::Glob(_) => false,
            };
            if !path.starts().starts_with('/') || steps.iter().any(vague) {
                return Ok(());
            }
            places.into_iter().find(|p| {
                let at = self.ctx.place_path(p);
                let names: Vec<_> = at.iter().skip(1).map(|n| n.to_string_lossy()).collect();
                p.except.is_empty()
                    && steps.len() < names.len()
                    && steps.iter().zip(&names).all(|(s, name)| match s {
                        Step::Text(t) => t == name,
                        Step::Glob(g) => g.matches(name),
                        Step::Unknown => false,
                    })
            })
        };
        found.map_or(Ok(()), |place| Err(stop(place, act, how, path)))
    }

    /// 字裡直接夾著程式的（`sqlite3 庫 "attach '…'"`、`python3 -c "…"`）：用引號、空白、括號切開，每段都比。
    /// 直譯器的只比讀金鑰與控制程式收指令的連接口；它自己寫別的檔是寫程式，不看。
    fn code(&mut self, c: &Cmd, at: &Spots) -> Checked<'a> {
        let sqlite = c.name == "sqlite3";
        if !sqlite && !c.is(INTERPRETERS) {
            return Ok(());
        }
        let cut = |ch: char| ch.is_whitespace() || "\"'`(){}[],;<>".contains(ch);
        for text in c.args.iter().filter_map(Word::text) {
            for piece in text.split(cut) {
                if !piece.contains('/') && !piece.starts_with('.') {
                    continue;
                }
                let w = Word::new(piece);
                self.inside(Act::Read, &w, at)?;
                if sqlite || piece.ends_with(".sock") {
                    self.inside(Act::Write, &w, at)?;
                }
                if !sqlite {
                    // `os.environ["HOME"] + "/.ssh/x"`。
                    let home = Word::new(&self.ctx.home.to_string_lossy());
                    let under = home.join("/", &Word::new(piece.trim_start_matches('/')));
                    self.inside(Act::Read, &under, at)?;
                }
            }
        }
        Ok(())
    }

    /// `find` 找到的檔名會不會交給同一行裡會讀內容的程式。只看同一行有沒有，不看管線實際接給誰。
    fn feeds(&self, find: &Run) -> bool {
        let subst = |r: &Run| r.wraps.iter().any(|w| matches!(w, Wrap::Subst));
        let listing = |w: &Word| {
            let t = w.starts();
            t.starts_with("-T") || t == "--files-from" || t.starts_with("--files-from=")
        };
        self.line.runs.iter().any(|run| {
            let name = |i: usize| {
                let word = run.words.get(i).map(Word::base);
                word.and_then(|w| w.text()).unwrap_or_default()
            };
            let (first, program) = (name(0), name(run.program().0));
            let whole = |w: &Word| w.starts().is_empty() && w.text().is_none();
            first == "cpio"
                || (listed(" tar bsdtar rsync ", &first) && run.words.iter().any(listing))
                || (first == "xargs" && !listed(QUIET, &program))
                || (subst(find)
                    && !subst(run)
                    && !listed(QUIET, &first)
                    && run.words.iter().skip(1).any(whole))
        })
    }

    /// 第一次比這個路徑；同時扣花費。
    fn fresh(&mut self, act: Act, real: bool, path: &Word) -> Result<bool, String> {
        let new = self.seen.insert((act == Act::Read, real, path.clone()));
        if new {
            self.spend(path)?;
        }
        Ok(new)
    }

    fn spend(&mut self, path: &Word) -> Result<(), String> {
        let size = |p: &Part| match p {
            Part::Text(t) | Part::Glob(t) => t.len(),
            Part::Unknown => 1,
        };
        let cost = 100 + path.parts().iter().map(size).sum::<usize>();
        self.left = self.left.checked_sub(cost).ok_or(TOO_MANY)?;
        Ok(())
    }
}

fn stop<'a>(place: &'a Place, act: Act, how: How, w: &Word) -> Stop<'a> {
    Stop::Hit(Touch {
        place,
        act,
        how,
        shown: shown(w),
    })
}

/// 真的有這個檔（資料夾不算）。
fn is_file(path: &Word) -> bool {
    let at = path.tidy().text();
    at.is_some_and(|at| std::fs::symlink_metadata(at).is_ok_and(|m| !m.is_dir()))
}
