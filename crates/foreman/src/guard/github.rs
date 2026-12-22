//! 擋 AI 用指令碰 GitHub 與控制程式那份程式碼的五條規則：讀不懂的指令、拿登入、對 GitHub 寫入、往外推、
//! 改控制程式那份。推上 GitHub、開 PR、合併都由控制程式做，AI 只在自己那份改檔。
//!
//! 看的是 `shell.rs` 拆開後「真的會執行的每個程式」，不是整行找字。看不出來的字：
//! - 決定「做什麼」的（`gh pr $X 4`）當成最壞，不准；決定「對誰做」的（`git -C $D init`）當成沒事，准：
//!   不然 AI 測自己寫的網頁服務、開暫存資料夾會一直被擋。
//! - 不確定是不是在叫 `gh`、`git`（`Call::sure` 是 `false`：`$X pr merge 4`、`mkdir src/git`）時，決定動作的那幾個字
//!   要確定、而且明確是要擋的才擋。
//!
//! `gh` 列「准哪些」，`gh` 加了新指令預設不准；代價是冷門的只讀指令也會被擋。
//! 擋不到的：`shell.rs`「看不到的」那幾種，加上看不出是哪台主機的 `curl`、看不出是哪個資料夾的 `git`。

use super::net::{self, hidden_flag, reads, short_for};
use super::shell::{self, Call, Flag, GIT_COMMANDS, Line, Part, Word, flags, listed};
use super::{Ask, Context, Place};
use std::collections::BTreeSet;

type Answer = Result<Option<String>, String>;

const LOGIN: &str =
    "GitHub 的登入只給控制程式用，推送、開 PR、合併都由它做；要看有沒有登入用 gh auth status";
const MERGE: &str = "合併由控制程式在使用者按〔合併〕後做，你把改好的檔留在資料夾裡就好";
const WRITE: &str = "對 GitHub 的寫入（開 PR、留言、改設定…）由控制程式做，你把改好的檔留在資料夾裡就好；\
gh 只准看 PR、issue、檢查結果這類只讀的指令";
const PUSH: &str = "推上 GitHub 由控制程式做，你把改好的檔留在資料夾裡就好";
const SETTING: &str = "要推去哪、git 的登入與別名不能改；推上 GitHub 由控制程式做";

fn unclear(program: &str) -> String {
    format!("看不出 {program} 要做什麼：子指令與選項直接寫出來，不要放在變數或別名裡，再下一次")
}

/// 讀不懂的指令不准：放行的話，故意寫壞一點就過得去。沒帶 `command` 的不是讀不懂，照樣往外丟。
pub fn shell_readable(ask: &Ask, ctx: &Context) -> Answer {
    if ask.tool != "Bash" {
        return Ok(None);
    }
    shell::command(ask)?;
    Ok(shell::of(ask, ctx)
        .err()
        .map(|why| format!("這行指令讀不懂（{why}），分成幾次、每次下一個簡單的指令")))
}

/// 會印出、換掉登入密碼的指令。
pub fn github_login(ask: &Ask, ctx: &Context) -> Answer {
    let Some(line) = shell::of(ask, ctx)? else {
        return Ok(None);
    };
    let gh = line.calls("gh").iter().any(takes_login);
    let git = line.calls("git").iter().any(|c| {
        let sub = Git::of(c).sub.and_then(|w| w.text()).unwrap_or_default();
        sub == "credential" || sub.starts_with("credential-")
    });
    // 名字不在內建清單的（`git-credential-manager`）也在這裡：`calls` 把 `git-credential-*` 都當成 git。
    Ok((gh || git).then(|| LOGIN.to_string()))
}

/// `gh` 與 `curl` 這類對 GitHub 的寫入；`gh` 只准 `GH_READS` 那些。
pub fn github_write(ask: &Ask, ctx: &Context) -> Answer {
    let Some(line) = shell::of(ask, ctx)? else {
        return Ok(None);
    };
    for call in line.calls("gh") {
        if let Some(why) = gh_write(&call) {
            return Ok(Some(why));
        }
    }
    let sends = |r: &net::Request| r.writes && r.hosts.iter().any(is_github);
    let hub = line.calls("hub").iter().any(|c| c.sure);
    Ok((hub || net::requests(&line).iter().any(sends)).then(|| WRITE.to_string()))
}

/// 往外推，與改「要推去哪、用誰的登入、別名」的 git 設定。
pub fn git_remote_write(ask: &Ask, ctx: &Context) -> Answer {
    let Some(line) = shell::of(ask, ctx)? else {
        return Ok(None);
    };
    Ok(line.calls("git").iter().find_map(remote_write))
}

/// 對控制程式那份（與其他擋寫的位置）下會改東西的 git 指令。
pub fn git_control_copy(ask: &Ask, ctx: &Context) -> Answer {
    let Some(line) = shell::of(ask, ctx)? else {
        return Ok(None);
    };
    let paths = touched(&line, ctx);
    for path in &paths {
        if let Some(place) = write_place(ctx, path)? {
            return Ok(Some(format!(
                "這會改到受保護的位置（{}）；改檔只在你自己的資料夾裡做，看那份與改自己那份請分兩次下",
                place.why
            )));
        }
    }
    Ok(None)
}

/// 這個路徑可不可能在擋寫的位置裡。整個檔只有這裡比位置。
fn write_place<'a>(ctx: &'a Context, path: &Word) -> Result<Option<&'a Place>, String> {
    let mut places = ctx.places.iter().filter(|p| p.write);
    Ok(places.find(|p| path.may_be_inside(&ctx.place_path(p))))
}

// ---- gh ----

/// 准的 `gh` 指令：`第一層 第二層`，`*` 是第二層什麼都准。
const GH_READS: &[(&str, &str)] = &[
    ("pr", " view list diff checks status checkout "),
    ("issue", " view list status "),
    ("repo", " view list clone "),
    ("release", " view list download "),
    ("run", " view list watch download "),
    ("workflow", " view list "),
    ("gist", " view list clone "),
    ("label", " list "),
    ("cache", " list "),
    ("ruleset", " view list check "),
    ("config", " get list "),
    ("alias", " list "),
    ("extension", " list "),
    ("auth", " status "),
    ("search", "*"),
    ("status", "*"),
    ("co", "*"),
    ("help", "*"),
    ("version", "*"),
    ("completion", "*"),
];
/// 程式名看不出來時（`$X pr merge 4`）認得的寫入：兩層都對上才當成在叫 `gh`。
const GH_TOPS: &str = " pr issue repo release run workflow gist label cache ruleset secret variable \
project codespace ssh-key gpg-key ";
const GH_WRITES: &str = " merge create edit close reopen comment review ready lock unlock pin unpin \
transfer develop update-branch revert delete delete-asset upload rename archive unarchive sync fork \
cancel rerun enable disable set add remove deploy-key autolink ";
const GH_LOGINS: &[&str] = &[
    "token",
    "git-credential",
    "login",
    "refresh",
    "setup-git",
    "switch",
    "logout",
];
const API_VALUED: &[&str] = &[
    "-X",
    "--method",
    "-f",
    "--raw-field",
    "-F",
    "--field",
    "--input",
    "-H",
    "--header",
    "-q",
    "--jq",
    "-t",
    "--template",
    "--cache",
    "-p",
    "--preview",
    "--hostname",
];

/// 子指令之前只認 `-R`／`--repo`／`--hostname`：回第一個不是它們的字與後面的。
fn gh_next(args: &[Word]) -> Option<(&Word, &[Word])> {
    let mut i = 0;
    while let Some(w) = args.get(i) {
        let joined = |p: &str| w.after(p).is_some_and(|v| !v.parts().is_empty());
        if ["-R", "--repo", "--hostname"].iter().any(|f| w.is(f)) {
            i += 2;
        } else if ["-R", "--repo=", "--hostname="].iter().any(|f| joined(f)) {
            i += 1;
        } else {
            return Some((w, &args[i + 1..]));
        }
    }
    None
}

/// 只是看說明：`gh --version`、`gh pr merge --help`（子指令加結尾一個 `--help`）。
fn gh_help(args: &[Word]) -> bool {
    let Some((last, subs)) = args.split_last() else {
        return true;
    };
    let name = |w: &Word| {
        let text = w.text().unwrap_or_default();
        text.starts_with(|c: char| c.is_ascii_lowercase())
    };
    (last.is("--help") && subs.len() < 4 && subs.iter().all(name))
        || (subs.is_empty() && ["-h", "--version"].iter().any(|f| last.is(f)))
}

fn takes_login(call: &Call) -> bool {
    if gh_help(&call.args) {
        return false;
    }
    let Some((top, rest)) = gh_next(&call.args) else {
        return false;
    };
    let Some((sub, rest)) = gh_next(rest) else {
        return false;
    };
    let hit = |w: &Word, s: &str| w.is(s) || (call.sure && w.may_be(s));
    if top.is("config") && sub.is("get") {
        let (_, keys) = flags(rest, &["-h", "--host"]);
        return keys.iter().any(|w| hit(w, "oauth_token"));
    }
    if !top.is("auth") {
        return false;
    }
    let (list, _) = flags(
        rest,
        &["-h", "--hostname", "--json", "-q", "--jq", "--template"],
    );
    let shows = |f: &Flag| match f.name.as_str() {
        "-t" | "--show-token" => true,
        "" | "--" => call.sure,
        _ => false,
    };
    GH_LOGINS.iter().any(|s| hit(sub, s)) || (sub.is("status") && list.iter().any(shows))
}

/// 這次 `gh` 為什麼不准；准回 `None`。
fn gh_write(call: &Call) -> Option<String> {
    if gh_help(&call.args) {
        return None;
    }
    let sure = |why: String| call.sure.then_some(why);
    let Some((top, rest)) = gh_next(&call.args) else {
        return sure(unclear("gh"));
    };
    let Some(name) = top.text().filter(|t| !t.starts_with('-')) else {
        return sure(unclear("gh"));
    };
    if name == "api" {
        return api_writes(rest, call.sure).then(|| WRITE.to_string());
    }
    let known = GH_READS.iter().find(|(top, _)| *top == name);
    if known.is_some_and(|(_, subs)| *subs == "*") {
        return None;
    }
    let sub = gh_next(rest).map(|(w, _)| w.text());
    let Some(Some(sub)) = sub.filter(|s| s.as_ref().is_none_or(|t| !t.starts_with('-'))) else {
        // 只有第一層（`gh pr`）是印說明；第二層看不出來、或先放別的旗標就不准。
        return if rest.is_empty() && known.is_some() {
            None
        } else {
            sure(unclear("gh"))
        };
    };
    if known.is_some_and(|(_, subs)| listed(subs, &sub)) {
        return None;
    }
    let clear = listed(GH_TOPS, &name) && listed(GH_WRITES, &sub);
    let why = if name == "pr" && sub == "merge" {
        MERGE
    } else {
        WRITE
    };
    (call.sure || clear).then(|| why.to_string())
}

/// `gh api` 是不是寫入。`sure` 是 `false` 時只認方法寫得清清楚楚的。
fn api_writes(args: &[Word], sure: bool) -> bool {
    let (list, rest) = flags(args, API_VALUED);
    let methods: Vec<&Flag> = (list.iter())
        .filter(|f| f.name == "-X" || f.name == "--method")
        .collect();
    if !sure {
        let clear = |f: &&Flag| f.value.as_ref().is_some_and(|v| v.text().is_some());
        return methods.iter().any(|f| clear(f) && !reads(f.value.as_ref()));
    }
    if hidden_flag(&list, &rest) || list.iter().any(|f| f.name == "--") {
        return true;
    }
    let fields = list
        .iter()
        .filter(|f| ["-f", "--raw-field", "-F", "--field"].contains(&f.name.as_str()));
    let fields: Vec<&Flag> = fields.collect();
    let input = list.iter().any(|f| f.name == "--input");
    let graphql = |w: &Word| w.text().is_some_and(|t| t.ends_with("graphql"));
    if rest.iter().any(graphql) {
        let post = |f: &&Flag| f.value.as_ref().is_some_and(|v| v.is("POST"));
        return input || !methods.iter().all(post) || !only_queries(&fields);
    }
    if methods.is_empty() {
        return input || !fields.is_empty();
    }
    methods.iter().any(|f| !reads(f.value.as_ref()))
}

/// graphql 的欄位裡只有一個 `query=`、整個看得出來、沒有 `mutation`。`-F query=@檔` 的內容看不到，不算。
fn only_queries(fields: &[&Flag]) -> bool {
    let mut found = 0;
    for f in fields {
        let value = f.value.clone().unwrap_or_default();
        if !value.starts().contains('=') {
            return false;
        }
        let Some(query) = value.after("query=") else {
            continue;
        };
        let file = f.name.eq("-F") || f.name.eq("--field");
        match query.text() {
            Some(t) if !t.contains("mutation") && !(file && t.starts_with('@')) => found += 1,
            _ => return false,
        }
    }
    found == 1
}

/// `github.com` 或它底下的；前面那段看不出來也認（`$X.github.com`），整個看不出來不算。
fn is_github(host: &Word) -> bool {
    let text = flat(host).to_ascii_lowercase();
    let text = text.trim_end_matches('.');
    // curl 自己會展開網址裡的 `{甲,乙}` 與 `[a-z]`。
    let several = text.contains(['{', '[']) && text.contains("github.com");
    text == "github.com" || text.ends_with(".github.com") || several
}

// ---- git ----

const GIT_READS: &str = " status log diff show rev-parse rev-list ls-files ls-tree ls-remote cat-file \
blame grep describe shortlog name-rev merge-base for-each-ref show-ref diff-tree diff-index \
diff-files check-ignore count-objects help version ";
const GIT_VALUED: &[&str] = &[
    "-C",
    "-c",
    "--git-dir",
    "--work-tree",
    "--namespace",
    "--config-env",
    "--super-prefix",
];
const CLONE_VALUED: &[&str] = &[
    "-b",
    "--branch",
    "--depth",
    "-o",
    "--origin",
    "-u",
    "--upload-pack",
    "--reference",
    "--reference-if-able",
    "--separate-git-dir",
    "--template",
    "-c",
    "--config",
    "-j",
    "--jobs",
    "--filter",
    "--shallow-since",
    "--shallow-exclude",
    "--server-option",
    "--bundle-uri",
    "--initial-branch",
    "--object-format",
    "--ref-format",
];
const CONFIG_VALUED: &[&str] = &[
    "-f",
    "--file",
    "--blob",
    "-t",
    "--type",
    "--default",
    "--comment",
    "--value",
    "--url",
];

/// 一次 `git` 拆開：子指令前面的全域選項、子指令、後面的字。
#[derive(Default)]
struct Git {
    /// `-C`，依序。
    cd: Vec<Word>,
    /// `--git-dir`、`--work-tree`。
    trees: Vec<Word>,
    /// `-c 鍵=值`、`--config-env 鍵=變數`。
    settings: Vec<Word>,
    /// 沒有子指令（`git --version`）是 `None`。
    sub: Option<Word>,
    rest: Vec<Word>,
}

impl Git {
    fn of(call: &Call) -> Git {
        let mut g = Git::default();
        let mut i = 0;
        while let Some(w) = call.args.get(i) {
            i += 1;
            let head = w.starts();
            if !head.starts_with('-') {
                g.sub = Some(w.clone());
                g.rest = call.args[i..].to_vec();
                break;
            }
            let (name, value) = match head.split_once('=') {
                Some((name, _)) => (name.to_string(), w.after(&format!("{name}="))),
                None if GIT_VALUED.iter().any(|v| w.is(v)) => {
                    i += 1;
                    (head, call.args.get(i - 1).cloned())
                }
                None => continue,
            };
            match name.as_str() {
                "-C" => g.cd.extend(value),
                "--git-dir" | "--work-tree" => g.trees.extend(value),
                "-c" | "--config-env" => g.settings.extend(value),
                _ => {}
            }
        }
        g
    }

    /// 這次是只讀的。
    fn reads(&self, sub: &str) -> bool {
        let first = |s: &str| self.rest.first().is_some_and(|w| w.is(s));
        let lists = || {
            let shown = ["-a", "-r", "-v", "-vv", "-l", "--list", "--show-current"];
            self.rest.iter().all(|w| shown.iter().any(|s| w.is(s)))
        };
        match sub {
            "branch" | "tag" => lists(),
            "remote" => lists() || first("get-url"),
            "stash" => first("list"),
            "config" => matches!(setting(&self.rest), Setting::Read),
            _ => listed(GIT_READS, sub) && option(&self.rest, "", "--output").is_empty(),
        }
    }

    /// 除了所在資料夾，還會寫到的地方：只有這幾個子指令看參數裡的路徑。
    fn targets(&self, sub: &str) -> Vec<Word> {
        let rest = &self.rest;
        let after = |n: usize| rest.iter().skip(n).cloned().collect();
        match sub {
            "config" => option(rest, "-f", "--file"),
            "worktree" => after(1),
            "clone" | "init" => {
                let (_, places) = flags(rest, CLONE_VALUED);
                let from = usize::from(sub == "clone");
                let mut out = option(rest, "", "--separate-git-dir");
                out.extend(places.into_iter().skip(from).next_back());
                out
            }
            "bundle" => after(1),
            "archive" => option(rest, "-o", "--output"),
            "format-patch" => option(rest, "-o", "--output-directory"),
            "checkout-index" => option(rest, "", "--prefix"),
            _ => option(rest, "", "--output"),
        }
    }
}

/// 某個帶路徑的選項給的每個值：`-o x`、`-ox`、`--output x`、`--output=x`（縮寫也認）。
fn option(args: &[Word], short: &str, long: &str) -> Vec<Word> {
    let (list, _) = flags(args, &[short, long]);
    let named = |f: &Flag| (!short.is_empty() && f.name == short) || short_for(&f.name, long);
    let found = list.into_iter().filter(named);
    found.map(|f| f.value.unwrap_or_default()).collect()
}

fn remote_write(call: &Call) -> Option<String> {
    let g = Git::of(call);
    let sure = call.sure;
    let env = |(name, value): &(String, Word)| {
        name == "GIT_CONFIG_PARAMETERS"
            || (name.starts_with("GIT_CONFIG_KEY_") && risky(value, sure))
    };
    let clone = g.sub.as_ref().is_some_and(|w| w.is("clone"));
    let own = if clone {
        option(&g.rest, "-c", "--config")
    } else {
        Vec::new()
    };
    if g.settings.iter().chain(&own).any(|w| risky(w, sure)) || call.run.set.iter().any(env) {
        return Some(SETTING.to_string());
    }
    let Some(sub) = g.sub.as_ref()?.text() else {
        return sure.then(|| unclear("git"));
    };
    let has = |names: &[&str]| {
        let first = g.rest.iter().find(|w| !w.starts().starts_with('-'));
        let guess = first.filter(|w| sure && w.text().is_none());
        names
            .iter()
            .any(|n| g.rest.iter().any(|w| w.is(n)) || guess.is_some_and(|w| w.may_be(n)))
    };
    let why = match sub.as_str() {
        "push" | "send-pack" | "http-push" | "imap-send" | "send-email" => PUSH,
        "subtree" if has(&["push"]) => PUSH,
        "lfs" if has(&["push", "pre-push"]) => PUSH,
        "svn" if has(&["dcommit"]) => PUSH,
        "remote" if has(&["add", "set-url"]) => SETTING,
        "config" => match setting(&g.rest) {
            Setting::Set(keys) if keys.iter().any(|k| risky(k, sure)) => SETTING,
            _ => return None,
        },
        // 不認得的子指令可能是別名，別名可以是任何指令。
        name if sure && !listed(GIT_COMMANDS, name) => return Some(unclear("git")),
        _ => return None,
    };
    Some(why.to_string())
}

enum Setting {
    Read,
    /// 寫到的鍵。
    Set(Vec<Word>),
}

/// `git config` 這次是讀還是寫；新寫法（`config set 鍵 值`）與舊寫法（`config 鍵 值`）都認。
fn setting(rest: &[Word]) -> Setting {
    let (list, words) = flags(rest, CONFIG_VALUED);
    let has = |names: &[&str]| list.iter().any(|f| names.contains(&f.name.as_str()));
    let first = words.first().and_then(Word::text).unwrap_or_default();
    let get = list.iter().any(|f| f.name.starts_with("--get"));
    if get || has(&["-l", "--list"]) || ["list", "get"].contains(&first.as_str()) {
        return Setting::Read;
    }
    if has(&["-e", "--edit"]) || (first == "edit" && words.len() == 1) {
        return Setting::Set(vec![Word::unknown()]);
    }
    if has(&["--rename-section"]) || first == "rename-section" {
        // 改名可以把別的段落變成 `url.…`：段落名後面補一個要擋的鍵再看。
        let ends = ["url", "insteadOf"].map(Word::new);
        let keys = words
            .iter()
            .flat_map(|w| ends.iter().map(|e| w.join(".", e)));
        return Setting::Set(keys.collect());
    }
    let keys = usize::from(first == "set");
    if has(&["--unset", "--unset-all", "--remove-section"])
        || ["unset", "remove-section"].contains(&first.as_str())
    {
        return Setting::Set(Vec::new());
    }
    if words.len() < 2 {
        return Setting::Read;
    }
    Setting::Set(words.into_iter().skip(keys).take(1).collect())
}

/// 這個鍵（後面可以帶 `=值`）決定推去哪、用誰的登入、或是別名。整個看不出來的，確定在叫 git 時才算。
fn risky(key: &Word, sure: bool) -> bool {
    let text = flat(key).to_ascii_lowercase();
    let text = text.split('=').next().unwrap_or_default();
    let section = text.split('.').next().unwrap_or_default();
    let name = text.rsplit('.').next().unwrap_or_default();
    let ends = |names: &[&str]| names.contains(&name) || (sure && name.contains(HIDDEN));
    match section {
        "credential" | "alias" => true,
        "remote" => ends(&["url", "pushurl"]),
        "url" => ends(&["insteadof", "pushinsteadof"]),
        _ => sure && section.contains(HIDDEN),
    }
}

const HIDDEN: char = '\u{1}';

/// 整個字串起來，看不出來的與樣式換成一個記號。
fn flat(w: &Word) -> String {
    let one = |p: &Part| match p {
        Part::Text(t) => t.clone(),
        Part::Glob(_) | Part::Unknown => HIDDEN.to_string(),
    };
    w.parts().iter().map(one).collect()
}

/// 這一行會改東西的 git（與 `gh pr checkout`）碰到的每個資料夾、每個檔。
fn touched(line: &Line, ctx: &Context) -> BTreeSet<Word> {
    let mut out = BTreeSet::new();
    for call in line.calls("git") {
        let g = Git::of(&call);
        let Some(sub) = g.sub.as_ref().and_then(Word::text) else {
            continue;
        };
        if g.reads(&sub) || (!call.sure && !listed(GIT_COMMANDS, &sub)) {
            continue;
        }
        let from = |dirs: &[Word], w: &Word| w.paths_from(dirs, &ctx.home);
        let mut dirs = call.run.dirs.to_vec();
        for w in &g.cd {
            dirs = from(&dirs, w);
        }
        let env = call.run.set.iter();
        let env = env.filter(|(name, _)| name == "GIT_DIR" || name == "GIT_WORK_TREE");
        let targets = g.targets(&sub);
        for w in g.trees.iter().chain(env.map(|(_, w)| w)).chain(&targets) {
            out.extend(from(&dirs, w));
        }
        out.extend(dirs);
    }
    for call in line.calls("gh") {
        if checks_out(&call) {
            out.extend(call.run.dirs.iter().cloned());
        }
    }
    out
}

/// `gh pr checkout`、`gh co`：在所在資料夾換分支。
fn checks_out(call: &Call) -> bool {
    let Some((top, rest)) = gh_next(&call.args) else {
        return false;
    };
    let sub = gh_next(rest).is_some_and(|(w, _)| w.is("checkout"));
    (call.sure && top.is("co")) || (top.is("pr") && sub)
}
