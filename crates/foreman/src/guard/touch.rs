//! 一行指令讀寫哪些路徑、碰不碰得到受保護的位置（`first`）。只管「碰到哪裡」，不知道有哪些規則；
//! 路徑在不在位置裡一律交給 `files.rs`，這裡不自己比。
//!
//! 分不清一支程式會讀還是會寫時當成會寫：只有 `READERS` 那幾支算只會讀，冷門的只讀程式會被多擋。
//! 一個字可能藏著好幾個路徑（`--out=檔`、`-o檔`、`f=@檔`），每一個都比（`inner`）。
//!
//! 看不到的（README〈AI 擋得住與擋不住的〉）：
//! - `shell.rs`「看不到的」那幾種、整個看不出來的檔名（`cat $X`）。
//! - `find … | while read f`、`awk` 自己的語法寫檔、`-c "…"` 那段程式自己組出來的檔名。
//! - `git` 會寫哪些檔：另有規則看，這裡只看它讀的。

use super::files::{Act, NamePattern, Seg, may_hit, real, roots};
use super::shell::{Flag, Line, Part, Run, Word, Wrap, flags, listed, takes_value};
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
    /// 前面換過資料夾，某個 `cd` 沒成功才會碰到。
    Astray,
    /// 開頭看不出來（變數、指令的輸出），可能是那裡。
    Vague,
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
const PATTERN: &str = " grep egrep fgrep rg ag sed gsed awk gawk mawk jq yq ";

/// 一行裡可以直接夾程式的（`python3 -c "…"`）。
/// 名字後面的版本先拿掉再比（`python3.12`）。
const INTERPRETERS: &str =
    " bash sh dash zsh ksh python node nodejs ruby perl deno bun php lua tsx ts-node Rscript ";

/// 參數裡夾著自己的語法、語法裡寫得到檔名的。
const SCRIPTED: &str = " sqlite sqlite3 psql mysql vim vi nvim ex emacs ed ";

/// 只有最後一個字是目的地的，與它們帶值的選項（值不是目的地：`install x 目的 -m 755`）。
const COPIERS: &[(&str, &[&str])] = &[
    ("cp", &["-S", "--suffix", "-t", "--target-directory"]),
    (
        "install",
        &[
            "-m",
            "-o",
            "-g",
            "-S",
            "-t",
            "--mode",
            "--owner",
            "--group",
            "--suffix",
            "--target-directory",
            "--strip-program",
        ],
    ),
    (
        "rsync",
        &[
            "-e",
            "-f",
            "-B",
            "-T",
            "-M",
            "--rsh",
            "--filter",
            "--exclude",
            "--include",
            "--exclude-from",
            "--include-from",
            "--files-from",
            "--chmod",
            "--chown",
            "--suffix",
            "--backup-dir",
            "--temp-dir",
            "--partial-dir",
            "--log-file",
            "--out-format",
            "--bwlimit",
            "--timeout",
            "--max-size",
            "--min-size",
            "--port",
            "--info",
            "--debug",
            "--compare-dest",
            "--copy-dest",
            "--link-dest",
            "--rsync-path",
        ],
    ),
    ("scp", &["-P", "-i", "-F", "-o", "-l", "-c", "-S", "-J"]),
];

/// 上面那幾支不帶值的長選項。兩邊都沒列到的，後面那個字可能是值也可能是目的地，兩個都算。
const NO_VALUE: &str = " --archive --recursive --verbose --force --no-clobber --update --preserve \
--delete --progress --stats --dry-run --parents --compress --dereference --interactive --quiet --checksum \
--remove-source-files --remove-sent-files --link --symbolic-link --human-readable --partial ";
/// 後面的字多半是套件、測試、目標的名字，不是檔名：`source a.sh; cargo test -p foreman`。
/// 會照名字寫檔的（`cp`、`tee`、`chmod`）不要加進來：`cd "$(npm prefix -g)/bin"; cp x gh` 會放過。
/// `go build -o gh`、`bun build --outfile gh` 也是，所以不在裡面。
const NAMES: &str = " cargo make just python pytest tox ruff mypy black flake8 isort node npm pnpm yarn \
vite vitest jest ctest uv poetry pip systemctl docker git which fnm mise rustup ";

/// `npm`、`pnpm` 這幾件事後面的字是套件名或測試的參數，不是要執行的程式。
pub const PACKAGE_WORK: &str = " install i add ci remove uninstall un rm update test t view info show ls list outdated search why ";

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

/// 路徑最長幾個位元組（Linux 的上限）。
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
        own,
        seen: BTreeSet::new(),
        left: MAX_COST,
        eats: [Eats::of(line, Act::Read), Eats::of(line, Act::Write)],
        fake: (line.runs.iter()).any(|r| r.wraps.contains(&Wrap::Function("foreman".to_string()))),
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

/// `hit` 之前先看幾種特別的：`/proc/<編號>/root`、`cwd` 是指到別處的捷徑，指到哪要看那支程式；
/// `/dev/stdin` 這類是它自己的輸出入。
fn hit_any<'a>(ctx: &'a Context, act: Act, path: &Word) -> Result<Option<&'a Place>, String> {
    if path.starts().starts_with("/proc/")
        && (path.split('/').iter().skip(3)).any(|s| s.is("root") || s.is("cwd"))
    {
        return Err(
            "/proc 底下的 root、cwd 看不出指到哪；要看程式在哪個資料夾，用 pwdx <編號>".to_string(),
        );
    }
    if not_a_path(path) {
        return Ok(None);
    }
    let place = hit(ctx, act, path)?;
    // `mkdir "$T/bin"`：開頭看不出來、接著一個平常的名字，多半是暫存資料夾，不當成 `~/.local/bin`；
    // 後面寫的是控制程式會叫的程式時照樣算。
    let names = path.split('/');
    let common = |p: &&Place| {
        let name = p.path.file_name().map(|n| n.to_string_lossy().into_owned());
        let name = name.unwrap_or_default();
        let tools = " foreman gh git gitleaks claude cargo node ";
        listed(" bin config ", &name)
            && names.get(1).is_some_and(|n| n.is(&name))
            && !(names.iter().skip(2)).any(|n| listed(tools, &n.text().unwrap_or_default()))
    };
    let vague = act == Act::Write
        && names
            .first()
            .is_some_and(|n| n.parts().contains(&Part::Unknown));
    Ok(place.filter(|p| !(vague && common(p))))
}

/// 開不了的、或只是指到這支程式自己輸出入的，不當路徑看。
fn not_a_path(w: &Word) -> bool {
    let Some(t) = w.text() else { return false };
    let number = |n: &str| !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit());
    ["/dev/stdin", "/dev/stdout", "/dev/stderr"].contains(&t.as_str())
        || t.strip_prefix("/dev/fd/").is_some_and(number)
        || t.split('/').any(|s| s.len() > MAX_NAME)
        // 收掉 `.`、`..` 再量：不然灌一堆 `./` 就躲得過。
        || (t.len() > MAX_PATH && w.tidy().text().is_some_and(|t| t.len() > MAX_PATH))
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

/// 給 AI 看的名字：路徑的最後一段；開頭或最後一段看不出來的寫整個字，看不出來的那段寫成 `…`。
fn shown(w: &Word) -> String {
    let part = |p: &Part| match p {
        Part::Text(t) | Part::Glob(t) => t.clone(),
        Part::Unknown => "…".to_string(),
    };
    let text: String = w.parts().iter().map(part).collect();
    let last = text.trim_end_matches('/').rsplit('/').next();
    let short = text.chars().count() <= 80;
    if w.starts().is_empty() || short && last.is_some_and(|n| n.contains('…')) {
        return text.chars().take(80).collect();
    }
    if text == "/" || text == "/*" {
        return "/".to_string();
    }
    last.filter(|n| !n.is_empty() && n.len() <= MAX_NAME)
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

    fn interprets(&self) -> bool {
        listed(INTERPRETERS, self.plain_name())
    }

    /// 後面光光一個名字多半不是檔名。會往資料夾裡搜尋的（`git grep --no-index`）不算；
    /// `pnpm exec`、`mise exec` 看的是後面那支：`pnpm exec cp x gh` 要比。
    fn takes_names(&self) -> bool {
        let known = |name: &str| listed(NAMES, name);
        let hands = |list: &str| self.args.iter().rposition(|w| listed(list, &w.starts()));
        if !known(self.plain_name()) || self.searches() {
            return false;
        }
        if self.is(" rustup ") && hands(" run ").is_some() {
            return false;
        }
        if !self.is(" npm pnpm yarn mise fnm ") {
            return true;
        }
        if hands(" --no-index ").is_some() {
            return false; // `pnpm exec git diff --no-index`。
        }
        // 最後一個：`mise exec -- pnpm exec cp x gh`。`npm install x foreman` 的 `x` 是套件名。
        let short = || {
            let at = self.args.iter().position(|w| w.is("x"))?;
            let work = |w: &Word| listed(PACKAGE_WORK, &w.starts());
            (!self.args[..at].iter().any(work)).then_some(at)
        };
        let Some(exec) = hands(" exec dlx ").or_else(short) else {
            return true;
        };
        let next = self.args[exec + 1..].iter().find(|w| !option(w));
        next.is_some_and(|w| known(&w.base().starts()))
    }

    /// 指定輸出到哪的那個字：`-o 檔`、`--output 檔`、`--out=檔`。`--output-format` 不是檔。
    fn outputs(&self) -> Vec<Word> {
        let mut out = Vec::new();
        for (i, w) in self.args.iter().enumerate() {
            let t = w.starts();
            if w.is("-o")
                || (t.starts_with("--out") && !t.contains(['=']) && !t.ends_with("format"))
            {
                out.extend(self.args.get(i + 1).cloned());
            } else if t.starts_with("--out") && !t.starts_with("--output-format") {
                let value = t
                    .split_once('=')
                    .and_then(|(name, _)| w.after(&format!("{name}=")));
                out.extend(value);
            } else {
                out.extend(w.after("-o"));
            }
        }
        out
    }

    /// 去掉尾巴的版本：`python3.12`、`pip3`。
    fn plain_name(&self) -> &str {
        let digits = |c: char| c.is_ascii_digit() || c == '.';
        let name = self.name.trim_end_matches(digits);
        if self.name == "flake8" {
            &self.name
        } else {
            name
        }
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
        // 直譯器要跑的那支程式檔只是讀。
        let script = (self.interprets())
            .then(|| self.files.iter().position(|w| !option(w)))
            .flatten();
        let Some((_, valued)) = COPIERS.iter().find(|(name, _)| *name == self.name) else {
            let all = self.files.iter().enumerate();
            return all
                .filter(|(i, _)| Some(*i) != script)
                .map(|(_, w)| *w)
                .collect();
        };
        // `cp -l`、`cp -s` 做的是連結，之後改它就是改原本那個；`rsync` 可以把來源刪掉。
        let links = (self.name == "cp" && (self.has("-l") || self.has("-s")))
            || self.has_long("--link")
            || self.has_long("--symbolic-link")
            || self.has_long("--remove-source-files")
            || self.has_long("--remove-sent-files");
        if links {
            return self.files.clone();
        }
        let into = self.has("-t") || self.has_long("--target-directory");
        let (mut out, mut to) = (Vec::new(), None);
        let (mut value, mut unsure) = (false, false);
        for w in &self.files {
            if value || option(w) {
                out.push(*w); // 選項的值也可能是要寫的地方（`-t 夾`、`--backup-dir 夾`）。
                value = !value && takes_value(w, valued);
                let t = w.starts();
                unsure = t.starts_with("--") && !t.contains('=') && !value && !listed(NO_VALUE, &t);
                continue;
            }
            // 前面是沒見過的選項：這個可能只是它的值，上一個也留著。
            if unsure {
                out.extend(to);
            }
            (to, unsure) = (Some(*w), false);
        }
        out.extend(to.filter(|_| !into));
        out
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
    /// 每個 `cd` 都成功時人在哪（不在 AI 的資料夾裡也算），寫原因用。
    whole: Option<Word>,
    /// 要有哪個 `cd` 沒成功才會到的那幾個。只有那裡真的已經有受保護的東西時才算，
    /// 不然 `cd web; …; cd ..; rm a` 都會被擋。
    slips: Vec<Word>,
    /// 這支程式會整個刪掉、搬走資料夾。
    moves: bool,
    /// 這支程式後面光光一個名字多半不是檔名（`NAMES`）。
    names: bool,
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

struct Look<'a> {
    ctx: &'a Context,
    /// AI 自己的資料夾（字面與真的位置）。
    own: Vec<PathBuf>,
    /// 已經比過的：做什麼、是不是「真的在才算」、哪個路徑。
    seen: BTreeSet<(bool, bool, Word)>,
    left: usize,
    eats: [Eats; 2],
    /// 這一行自己定義了一個叫 `foreman` 的函式。
    fake: bool,
}

/// 這一行裡有沒有程式會接 `find` 找到的檔名去讀內容（第一格）、去改檔（第二格）。
/// 只看同一行有沒有，不看管線實際接給誰；先算一次，不然每個 `find` 都要把整行再看一遍。
#[derive(Clone, Copy)]
struct Eats {
    /// `xargs`、`tar -T` 這類。
    piped: bool,
    /// `cat $(find …)`。
    subst: bool,
}

impl Eats {
    fn of(line: &Line, act: Act) -> Eats {
        let harmless = |name: &str| match act {
            Act::Read => listed(QUIET, name),
            Act::Write => name == "git" || listed(READERS, name),
        };
        let listing = |w: &Word| {
            let t = w.starts();
            t.starts_with("-T") || t == "--files-from" || t.starts_with("--files-from=")
        };
        let whole = |w: &Word| w.starts().is_empty() && w.text().is_none();
        let mut all = Eats {
            piped: false,
            subst: false,
        };
        for run in &line.runs {
            let name = |i: usize| {
                let word = run.words.get(i).map(Word::base);
                word.and_then(|w| w.text()).unwrap_or_default()
            };
            let (first, program) = (name(0), name(run.program().0));
            all.piped |= first == "cpio"
                || (listed(" tar bsdtar rsync ", &first) && run.words.iter().any(listing))
                || (first == "xargs" && !harmless(&program));
            all.subst |= !in_subst(run) && !harmless(&first) && run.words.iter().skip(1).any(whole);
        }
        all
    }
}

fn in_subst(run: &Run) -> bool {
    run.wraps.iter().any(|w| matches!(w, Wrap::Subst))
}

impl<'a> Look<'a> {
    /// 只看的 `foreman job show 3 --db <控制程式的資料檔>`。`--db` 指別的檔不算：舊版的檔會被它升級。
    fn looks(&self, run: &Run, c: &Cmd, at: &Spots) -> bool {
        let main = |path: &Word| {
            let at = PathBuf::from(path.text().unwrap_or_default());
            // 中間有捷徑時（`lnk/../foreman.db`），字面一樣、開到的可能是別的檔：兩種都要是那一個。
            // 同一行才建的捷徑，判的時候還沒有，看不出來。
            let same = |p: &Path| normalize(&at) == p && real(&at).is_ok_and(|a| real(p) == Ok(a));
            let db = |p: &Place| p.prefix && p.kind == PlaceKind::Control;
            (self.ctx.places.iter()).any(|p| db(p) && same(&self.ctx.place_path(p)))
        };
        let given = |f: &Flag| {
            let paths = f.value.as_ref().map(|w| self.paths(w, at));
            f.name != "--db" || paths.is_some_and(|all| !all.is_empty() && all.iter().all(main))
        };
        !self.fake
            && run.words[run.program().0].is("foreman")
            && super::control::reads(c.args)
            && flags(c.args, &["--db"]).0.iter().all(given)
    }

    fn run(&mut self, run: &Run) -> Checked<'a> {
        use Act::{Read, Write};
        let mut at = self.spots(run);
        for r in &run.redirects {
            self.inside(if r.writes { Write } else { Read }, &r.to, &at)?;
        }
        for (_, value) in &run.set {
            self.inside(Read, value, &at)?;
        }
        let Some(c) = Cmd::of(run) else { return Ok(()) };
        at.moves = c.is(" rm rmdir mv ");
        if c.takes_names() {
            // `git` 會寫哪些檔另有規則看。
            let act = if c.is(" git ") { Read } else { Write };
            for w in c.outputs() {
                self.inside(act, &w, &at)?;
            }
            at.names = true;
        }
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
                if let Some(place) = hit_any(self.ctx, Read, dir)? {
                    return Err(stop(place, Read, How::Standing, dir));
                }
            }
        }
        let finds = c.is(" find fd ");
        if c.sweeps() || (finds && self.feeds(run, Read)) {
            for w in &c.files {
                self.over(Read, w, &at, &c)?;
            }
        }
        if finds && self.feeds(run, Write) {
            for w in &c.files {
                self.inside(Write, w, &at)?;
                self.over(Write, w, &at, &c)?;
            }
        }
        if !c.writes() {
            return Ok(());
        }
        let looks = self.looks(run, &c, &at);
        let link = self.link(&c, &at);
        for w in c.targets() {
            // 只有 `--db` 的值不當成要寫的；其他字照比。
            let mut pairs = c.args.iter().zip(c.args.iter().skip(1));
            let bare = !w.starts().is_empty() && !w.starts().contains(['/', '~', '.']);
            if looks
                && (bare
                    || w.after("--db=").is_some()
                    || pairs.any(|(f, v)| f.is("--db") && std::ptr::eq(v, w)))
            {
                continue;
            }
            let source = |(names, _): &&(Vec<&Word>, Vec<Word>)| {
                names.iter().any(|n| std::ptr::eq(*n, w))
                    && w.paths_from(&[], &self.ctx.home).is_empty()
            };
            let from = link.as_ref().filter(source);
            let moved = from.map(|(_, bases)| bases.iter().map(|b| b.join("/", w)).collect());
            for w in moved.unwrap_or_else(|| vec![w.clone()]) {
                self.inside(Write, &w, &at)?;
                self.over(Write, &w, &at, &c)?;
            }
        }
        if looks {
            return Ok(());
        }
        for dir in &at.dirs {
            if self.fresh(Write, false, dir)?
                && let Some(place) = hit_any(self.ctx, Write, dir)?
            {
                return Err(stop(place, Write, How::Standing, dir));
            }
            if c.is(UNPACKERS) {
                self.above(Write, dir, How::Standing)?;
            }
        }
        Ok(())
    }

    /// `ln -s` 的來源（相對的）從捷徑所在的資料夾算，不是從人在的地方；帶 `-r` 時照人在的地方。
    /// 回（來源、捷徑可能在的資料夾）；說不準就回 `None`，全部照人在的地方算。
    fn link<'c>(&self, c: &Cmd<'c>, at: &Spots) -> Option<(Vec<&'c Word>, Vec<Word>)> {
        if c.name != "ln"
            || c.has("-r")
            || c.has_long("--relative")
            || !(c.has("-s") || c.has_long("--symbolic"))
        {
            return None;
        }
        let here = match (&at.here, &at.dirs[..]) {
            (Some(here), _) | (None, [here]) => here,
            _ => return None,
        };
        let valued = &["-t", "--target-directory", "-S", "--suffix"];
        let (mut names, mut into) = (Vec::new(), None);
        let mut list = c.files.iter().copied();
        while let Some(w) = list.next() {
            if !option(w) {
                names.push(w);
            } else if let Some(dir) = w.after("--target-directory=") {
                into = Some(dir);
            } else if takes_value(w, valued) {
                let next = list.next()?;
                if !w.is("-S") && !w.is("--suffix") {
                    into = Some(next.clone());
                }
            }
        }
        let dir = into.is_some() || names.len() > 2;
        let to = match into {
            Some(dir) => dir,
            None => names.pop().filter(|_| !names.is_empty())?.clone(),
        };
        let to = to.paths_from(std::slice::from_ref(here), &self.ctx.home);
        let text = to.first()?.text()?;
        let whole = PathBuf::from(to.first()?.tidy().text()?);
        let base = |p: &Path| Word::new(&p.to_string_lossy());
        // 目的地是資料夾時捷徑放在它裡面；現在還沒有的，前面那段可能才要建，兩種都算。
        let mut bases = vec![base(&whole)];
        if !(dir || text.ends_with('/') || whole.is_dir()) {
            bases.push(base(whole.parent()?));
        }
        Some((names, bases))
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
                whole: None,
                slips: Vec::new(),
                moves: false,
                names: false,
            };
        }
        // 確定人在別處：每個可能的資料夾都照算。
        if run.here.as_ref().is_some_and(|h| !self.mine(h)) {
            return Spots {
                dirs: run.dirs.to_vec(),
                here: None,
                whole: run.here.clone(),
                slips: Vec::new(),
                moves: false,
                names: false,
            };
        }
        // 說不準人在哪（`source .venv/bin/activate` 之後）時，往上幾層不超過進去過的層數，就當成 `cd web; …; cd ..` 那種。
        let depth = |at: &Path| at.components().count();
        let known = |dir: &Word| dir.tidy().text().map(PathBuf::from);
        let inner = run.dirs.iter().filter_map(known).filter_map(|at| {
            let own = self.own.iter().find(|o| at.starts_with(o))?;
            Some(depth(&at) - depth(own))
        });
        let deepest = inner.max().unwrap_or(0);
        let above = |dir: &Word| {
            let up = |at: PathBuf| {
                let own = self.own.iter().find(|o| o.starts_with(&at) && **o != at)?;
                Some(depth(own) - depth(&at))
            };
            let up = known(dir).and_then(up);
            up.is_some_and(|up| run.here.is_some() || up <= deepest)
        };
        let (slips, dirs) = run.dirs.iter().cloned().partition(above);
        Spots {
            dirs,
            here: run.here.clone(),
            whole: run.here.clone(),
            slips,
            moves: false,
            names: false,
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

    /// 這個路徑要前面某個 `cd` 沒成功才會到；說不準人在哪、又有好幾個可能時也算。
    fn astray(&self, w: &Word, path: &Word, at: &Spots) -> bool {
        let home = &self.ctx.home;
        match &at.whole {
            Some(h) => !w.paths_from(std::slice::from_ref(h), home).contains(path),
            None => at.dirs.len() > 1 && w.paths_from(&[], home).is_empty(),
        }
    }

    /// 路徑就在受保護的位置裡。
    fn inside(&mut self, act: Act, w: &Word, at: &Spots) -> Checked<'a> {
        for w in inner(w) {
            let name = w.starts();
            let bare = at.names && !name.is_empty() && !name.contains(['/', '.', '~']);
            for path in self.paths(&w, at) {
                if bare && path.starts().is_empty() {
                    continue;
                }
                if self.fresh(act, false, &path)?
                    && let Some(place) = hit_any(self.ctx, act, &path)?
                {
                    // 看不出來的是前面 `cd` 去的地方時，連那一段一起寫。
                    let own = w.parts().first() == Some(&Part::Unknown);
                    let whose = if own { &w } else { &path };
                    return Err(if path.starts().is_empty() {
                        stop(place, act, How::Vague, whose)
                    } else if self.astray(&w, &path, at) {
                        stop(place, act, How::Astray, &w)
                    } else {
                        stop(place, act, How::Inside, &w)
                    });
                }
            }
            // 絕對路徑跟所在的資料夾無關，上面比過了。
            if !w.paths_from(&[], &self.ctx.home).is_empty() {
                continue;
            }
            for path in w.paths_from(&at.slips, &self.ctx.home) {
                if self.fresh(act, true, &path)?
                    && exists(&path, &w, at.moves)
                    && let Some(place) = hit_any(self.ctx, act, &path)?
                {
                    return Err(stop(place, act, How::Astray, &w));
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
                    let astray = !path.is("/") && self.astray(&w, &path, at);
                    let how = if astray { How::Astray } else { How::Above };
                    self.above(act, &path, how)?;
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
            let mut names = path.split('/');
            names.retain(|n| !n.parts().is_empty());
            let vague = |n: &Word| n.parts().contains(&Part::Unknown) || n.is("..") || n.is(".");
            if !path.starts().starts_with('/') || names.iter().any(vague) {
                return Ok(());
            }
            places.into_iter().find(|p| {
                let at = self.ctx.place_path(p);
                let real: Vec<_> = at.iter().skip(1).map(|n| n.to_string_lossy()).collect();
                p.except.is_empty()
                    && names.len() < real.len()
                    && (names.iter().zip(&real)).all(|(n, name)| Like(n.clone()).matches(name))
            })
        };
        found.map_or(Ok(()), |place| Err(stop(place, act, how, path)))
    }

    /// 字裡直接夾著程式的（`sqlite3 庫 "attach '…'"`、`python3 -c "…"`）：用引號、空白、括號切開，每段都比。
    /// 直譯器的只比讀金鑰與控制程式收指令的連接口；它自己寫別的檔是寫程式，不看。
    fn code(&mut self, c: &Cmd, at: &Spots) -> Checked<'a> {
        let scripted = c.is(SCRIPTED);
        if c.is(" sed gsed awk gawk mawk ") {
            return self.editor(c, at);
        }
        if !scripted && !c.interprets() {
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
                if scripted || piece.ends_with(".sock") {
                    self.inside(Act::Write, &w, at)?;
                }
                // `os.environ["HOME"] + "/.ssh/x"`；專案自己就有的（`.npmrc`）不算。
                let own = || {
                    let mine = w.paths_from(&at.dirs, &self.ctx.home);
                    !piece.starts_with('/') && mine.iter().any(|p| exists(p, &w, false))
                };
                if !scripted && !own() {
                    let home = Word::new(&self.ctx.home.to_string_lossy());
                    let under = home.join("/", &Word::new(piece.trim_start_matches('/')));
                    self.inside(Act::Read, &under, at)?;
                }
            }
        }
        Ok(())
    }

    /// `sed`、`awk` 自己的語法讀寫得到別的檔。只看真的會開檔的寫法：改文件裡提到金鑰位置的字
    /// （`sed 's|~/.ssh|x|'`、`awk '{gsub("~/.ssh", "x")}'`）不擋。`awk` 寫檔的語法不看（檔頭）。
    fn editor(&mut self, c: &Cmd, at: &Spots) -> Checked<'a> {
        let quote = |ch: char| ch.is_whitespace() || "\"'(){},;<>=|".contains(ch);
        // 看不出來的地方留一個 `?`：整個字丟掉的話，`-v n="$N" '程式'` 會把程式當成 `-v` 的值。
        let seen = |p: &Part| match p {
            Part::Text(t) | Part::Glob(t) => t.clone(),
            Part::Unknown => "?".to_string(),
        };
        let seen = |w: &Word| w.parts().iter().map(seen).collect::<String>();
        let texts: Vec<String> = c.args.iter().map(seen).collect();
        let mut found: Vec<(Act, String)> = Vec::new();
        if c.is(" sed gsed ") {
            for script in sed_scripts(&texts) {
                sed_files(&script, &mut found);
            }
        } else if awk_opens(&texts) {
            let pieces = texts.iter().flat_map(|t| t.split(quote));
            found.extend(pieces.map(|p| (Act::Read, p.to_string())));
        }
        let home = Word::new(&self.ctx.home.to_string_lossy());
        for (act, text) in found {
            for piece in text.split(quote).filter(|p| p.contains('/')) {
                let piece = piece.replacen("$HOME", "~", 1).replacen("${HOME}", "~", 1);
                self.inside(act, &Word::new(&piece), at)?;
                // `ENVIRON["HOME"] "/.netrc"`。
                if !c.is(" sed gsed ") && piece.starts_with('/') {
                    self.inside(act, &home.join("", &Word::new(&piece)), at)?;
                }
            }
        }
        Ok(())
    }

    /// `find` 找到的檔名會不會交給同一行裡會讀內容（或會改檔）的程式。
    fn feeds(&self, find: &Run, act: Act) -> bool {
        let eats = self.eats[usize::from(act == Act::Write)];
        eats.piped || (eats.subst && in_subst(find))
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

/// 到下一個沒跳脫的 `end` 為止，回中間那段與剩下的；沒有就是 `None`。
/// `sets`：這段是樣式，方括號裡的 `end` 不算（`s/[^/]*$//`）。
fn cut_at(text: &str, end: char, mut sets: bool) -> Option<(&str, &str)> {
    let mut from = 0;
    while let Some(c) = text[from..].chars().next() {
        let next = from + c.len_utf8();
        if c == end {
            return Some((&text[..from], &text[next..]));
        }
        from = match c {
            '\\' => next + text[next..].chars().next().map_or(0, char::len_utf8),
            '[' if sets => {
                let set = set_len(&text[next..]);
                sets = set.is_some(); // 後面沒有 `]` 了，不必每個 `[` 都再找一次。
                next + set.unwrap_or(0)
            }
            _ => next,
        };
    }
    None
}

/// 方括號 `[` 後面到收尾的 `]` 有多長。開頭的 `]`、`[:alpha:]` 裡的不是收尾；`\` 在裡面是普通字。
fn set_len(text: &str) -> Option<usize> {
    text.rfind(']')?; // 沒有收尾就不必一個一個找。
    let mut from = usize::from(text.starts_with('^'));
    from += usize::from(text[from..].starts_with(']'));
    let mut classes = true;
    loop {
        let at = from + text[from..].find(['[', ']'])?;
        if text[at..].starts_with(']') {
            return Some(at + 1);
        }
        let class = [("[:", ":]"), ("[.", ".]"), ("[=", "=]")];
        let class = class
            .iter()
            .find(|(open, _)| classes && text[at..].starts_with(open));
        let end = class.and_then(|(_, end)| text[at + 2..].find(end));
        classes &= class.is_none() || end.is_some();
        from = end.map_or(at + 1, |i| at + 2 + i + 2);
    }
}

/// 行尾有單獨的 `\`（`\\` 是一個反斜線字）。
fn goes_on(line: &str) -> bool {
    line.bytes().rev().take_while(|b| *b == b'\\').count() % 2 == 1
}

/// `sed` 的參數裡可能是程式的那幾段；`-e 'a\' -e '文字'` 是同一段。檔名也在裡面，多讀沒關係。
fn sed_scripts(texts: &[String]) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    let mut named = false;
    for t in texts {
        if t == "-e" || t == "--expression" {
            named = true;
            continue;
        }
        let given = t.strip_prefix("--expression=");
        let given = given.or_else(|| t.strip_prefix("-e"));
        let part = given.unwrap_or(t);
        match out.last_mut().filter(|l| goes_on(l)) {
            Some(last) if named || given.is_some() => {
                last.push('\n');
                last.push_str(part);
            }
            _ => out.push(part.to_string()),
        }
        named = false;
    }
    out
}

/// `awk` 的程式會不會自己開檔、叫別的程式：`getline`、`system`、改 `ARGV`、接管線。
/// 欄位分隔（`-F'|'`）與變數的值（`-v`）裡的 `|` 不是管線。
fn awk_opens(texts: &[String]) -> bool {
    let words = ["getline", "system", "ARGV"];
    if texts.iter().any(|t| words.iter().any(|k| t.contains(k))) {
        return true;
    }
    let valued = ["-F", "-v", "--field-separator", "--assign"];
    let mut value = false;
    texts.iter().any(|t| {
        let skip = std::mem::replace(&mut value, valued.contains(&t.as_str()));
        !skip && !valued.iter().any(|v| t.starts_with(v)) && awk_pipes(t)
    })
}

/// 一段 `awk` 程式有沒有管線：字串、樣式、註解裡的 `|` 與 `||` 不算。
fn awk_pipes(script: &str) -> bool {
    let mut left = script;
    let mut before = ' '; // 同一行上一個不是空白的字：`/` 接在值後面是除，不是樣式的開頭。
    while let Some(c) = left.chars().next() {
        let rest = &left[c.len_utf8()..];
        let value = before.is_alphanumeric() || "_$]\"".contains(before);
        // `print /"/`：接在這幾個字後面的是樣式。
        let said = || script[..script.len() - left.len()].trim_end();
        let verb = |v: &&str| {
            let head = said().strip_suffix(*v);
            head.is_some_and(|h| !h.ends_with(|c: char| c.is_alphanumeric() || "_$".contains(c)))
        };
        let starts = || {
            !value
                || [
                    "print", "printf", "exit", "return", "case", "in", "else", "do",
                ]
                .iter()
                .any(verb)
        };
        left = match c {
            '"' => match cut_at(rest, '"', false) {
                Some((_, after)) => after,
                None => return rest.contains('|'),
            },
            // `($1+$2)/2`、`i++/2` 是除，`if ($1) /"/`、`$1 - /"/` 是樣式，分不出來。
            '/' if ")+-".contains(before) => return rest.contains('|'),
            '#' => &rest[rest.find('\n').unwrap_or(rest.len())..],
            '/' if starts() => match cut_at(rest, '/', true) {
                Some((set, after)) if !set.contains('\n') => after,
                _ => return rest.contains('|'), // 不是樣式，讀不懂了：有 `|` 就當成有。
            },
            '|' if rest.starts_with('|') => &rest[1..],
            '|' => return true,
            _ => rest,
        };
        if c == '\n' || !c.is_whitespace() {
            before = c;
        }
    }
    false
}

/// 一段 `sed` 程式裡會開的檔：`r`、`R` 讀，`w`、`W` 與 `s///w` 寫，`e` 與 `s///e` 是整句指令。
/// 照它的語法走，樣式與取代文字裡的字母才不會被當成指令；讀不懂的字元跳過。
fn sed_files(script: &str, out: &mut Vec<(Act, String)>) {
    let until = |text, end, sets| cut_at(text, end, sets).unwrap_or((text, ""));
    let mut left = script;
    while let Some(c) = left.chars().next() {
        let rest = &left[c.len_utf8()..];
        let (line, after) = rest.split_once('\n').unwrap_or((rest, ""));
        left = match c {
            '/' => until(rest, '/', true).1.trim_start_matches(['I', 'M']),
            '\\' => {
                let mark = rest.chars().next().unwrap_or('/');
                let body = rest.strip_prefix(mark).unwrap_or_default();
                until(body, mark, true).1.trim_start_matches(['I', 'M'])
            }
            's' | 'y' => {
                let mark = rest.chars().next().unwrap_or('/');
                let body = rest.strip_prefix(mark).unwrap_or_default();
                let (new, mut tail) = until(until(body, mark, c == 's').1, mark, false);
                let mut runs = false;
                while let Some(flag) = tail
                    .chars()
                    .next()
                    .filter(|f| "gpiImMe".contains(*f) || f.is_ascii_digit())
                {
                    runs |= flag == 'e';
                    tail = &tail[1..];
                }
                if runs {
                    // 取代文字裡的 `\/` 就是 `/`。
                    let new = new.replace(&format!("\\{mark}"), &mark.to_string());
                    out.push((Act::Read, new));
                }
                tail
            }
            'r' | 'R' | 'e' => {
                out.push((Act::Read, line.to_string()));
                after
            }
            'w' | 'W' => {
                out.push((Act::Write, line.to_string()));
                after
            }
            '#' => after,
            // 後面整行是文字；行尾是 `\` 時下一行也是。
            'a' | 'i' | 'c' => {
                let (mut line, mut after) = (line, after);
                while goes_on(line) && !after.is_empty() {
                    (line, after) = after.split_once('\n').unwrap_or((after, ""));
                }
                after
            }
            ':' | 'b' | 't' | 'T' => line
                .split_once(';')
                .map_or(after, |_| rest.split_once(';').map_or("", |p| p.1)),
            _ => rest,
        };
    }
}

/// 真的有這一項，或要在一個已經有的資料夾裡建它。只寫一個光光的名字又剛好是資料夾的不算：
/// `cd crates/foreman/src; …; cd ../../..; cargo build -p foreman` 的 `foreman` 是套件名；`rm`、`mv` 這類照算。
fn exists(path: &Word, written: &Word, moves: bool) -> bool {
    let Some(at) = path.tidy().text() else {
        return false;
    };
    let name = written.starts();
    let bare = !moves && !name.contains(['/', '.']);
    let inside = name.trim_start_matches("./").contains('/');
    match std::fs::symlink_metadata(&at) {
        Ok(m) => !(m.is_dir() && bare),
        Err(_) => inside && Path::new(&at).parent().is_some_and(Path::is_dir),
    }
}

// ---- 一個路徑碰不碰得到（別的規則也用） ----

/// 檔名最長幾個位元組（Linux 的上限）：有一段更長的開不了，不是路徑（`python3 -c "<一長段>"`）。
const MAX_NAME: usize = 255;
/// 一段名字最多幾個萬用字元、變數與它們中間的字。平常不到 5 個；更多就不細比、當成什麼都對得上：
/// 變數一路加倍能組出幾萬個，每個位置都要從頭比一次，一行要好幾秒。比得更快時可以放大。
const MAX_PIECES: usize = 64;

/// `path` 要先換成絕對的（`Word::paths_from`），或開頭就看不出來。碰得到回那一處；算不出真的在哪回 `Err`。
/// 會讀檔案系統（跟捷徑），一次約 0.1 毫秒以上：同一行裡同一個路徑，呼叫的一方只問一次。
pub fn hit<'a>(ctx: &'a Context, act: Act, path: &Word) -> Result<Option<&'a Place>, String> {
    // 自己的輸入輸出：真的位置每支程式不同，`real` 會回錯。轉去哪個檔由看轉向的規則管。
    if not_a_path(path) {
        return Ok(None);
    }
    let segs = path.split('/');
    // `..$X`、`.$X.` 的 `$X` 可以是空的，整段就是 `..`：兩種都比。開頭那段（`$X..`）不知道從哪算起，照舊。
    let up = |seg: &Word| {
        let sure = |p: &Part| match p {
            Part::Text(t) | Part::Glob(t) => t.clone(),
            Part::Unknown => String::new(),
        };
        let short = seg.parts().len() <= MAX_PIECES && seg.parts().contains(&Part::Unknown);
        short && seg.parts().iter().map(sure).collect::<String>() == ".."
    };
    if segs.iter().skip(1).any(up) {
        let one = |(i, s): (usize, &Word)| {
            if i > 0 && up(s) {
                Word::new("..")
            } else {
                s.clone()
            }
        };
        let back: Vec<Word> = segs.iter().enumerate().map(one).collect();
        if let Some(place) = hit_segs(ctx, act, &back)? {
            return Ok(Some(place));
        }
    }
    hit_segs(ctx, act, &segs)
}

fn hit_segs<'a>(ctx: &'a Context, act: Act, path: &[Word]) -> Result<Option<&'a Place>, String> {
    let mut names: Vec<Name> = Vec::new();
    for seg in path {
        match seg.parts() {
            [] => {}
            [Part::Unknown] => names.push(Name::Unknown),
            [Part::Text(t)] if t.len() > MAX_NAME => return Ok(None),
            [Part::Text(t)] => names.push(Name::Text(t.clone())),
            // 變數的值裡可以有 `/`（`$X.db-repos`、`foreman$X`）：看不出來的那頭，外面再放一段「任何幾段」。
            parts => {
                let open = |p: Option<&Part>| p == Some(&Part::Unknown);
                let (first, last) = (open(parts.first()), open(parts.last()));
                names.extend(first.then_some(Name::Unknown));
                names.push(Name::Like(Like(seg.clone())));
                names.extend(last.then_some(Name::Unknown));
            }
        }
    }
    let segs: Vec<Seg> = names
        .iter()
        .map(|n| match n {
            Name::Text(t) => Seg::Text(t),
            Name::Like(l) => Seg::Glob(l),
            Name::Unknown => Seg::Unknown,
        })
        .collect();
    may_hit(ctx, act, &segs)
}

/// 反過來：這個資料夾裡面有沒有受保護的位置（`--work-tree=$HOME` 會改到底下每一處）。有看不出來的段不算；
/// AI 自己資料夾裡那幾樣不算，不然它在自己的資料夾什麼都不能做。
pub fn holds<'a>(ctx: &'a Context, act: Act, path: &Word) -> Result<Option<&'a Place>, String> {
    let mut forms = vec![path.tidy()];
    if let Some(text) = path.text() {
        forms.push(Word::new(&real(Path::new(&text))?.to_string_lossy()));
    }
    let forms: Vec<Vec<Like>> = (forms.iter())
        .filter(|w| !w.parts().contains(&Part::Unknown))
        .map(|w| w.split('/').into_iter().map(Like).collect())
        .collect();
    let inside = |p: &Place| {
        roots(ctx, p).iter().any(|root| {
            let root = root.to_string_lossy();
            let names: Vec<&str> = root.split('/').collect();
            let over = |f: &Vec<Like>| {
                let f: Vec<&Like> = f.iter().filter(|l| !l.0.parts().is_empty()).collect();
                let names = &names[1..];
                f.len() <= names.len() && f.iter().zip(names).all(|(l, n)| l.matches(n))
            };
            forms.iter().any(over)
        })
    };
    let mut all = (ctx.places.iter()).filter(|p| act.blocked(p) && p.kind != PlaceKind::AiSettings);
    Ok(all.find(|p| inside(p)))
}

enum Name {
    Text(String),
    Like(Like),
    Unknown,
}

/// 一段名字，裡面有萬用字元或看不出來的地方。
struct Like(Word);

impl Like {
    fn too_many(&self) -> bool {
        self.0.parts().len() > MAX_PIECES
    }

    /// 樣式開頭不是 `.` 時，對不到 `.` 開頭的名字（bash 平常的設定）。
    fn skips(&self, name: &str) -> bool {
        name.starts_with('.') && matches!(self.0.parts().first(), Some(Part::Glob(_)))
    }
}

impl NamePattern for Like {
    fn matches(&self, name: &str) -> bool {
        self.too_many() || (!self.skips(name) && self.0.may_be(name))
    }

    fn may_start_with(&self, start: &str) -> bool {
        if self.too_many() {
            return true;
        }
        if self.skips(start) {
            return false;
        }
        match self.0.parts() {
            // 名字要由確定的字對上一點才算（`$X.db-repos` 算、`$X.tmp` 不算），不然帶變數的名字全都擋。
            [Part::Unknown, rest @ ..] => rest.iter().any(|p| match p {
                Part::Text(t) => {
                    let ends = |(i, c): (usize, char)| start.ends_with(&t[..i + c.len_utf8()]);
                    t.char_indices().any(ends)
                }
                _ => false,
            }),
            _ => {
                let head = self.0.starts();
                head.starts_with(start) || start.starts_with(&head)
            }
        }
    }
}
