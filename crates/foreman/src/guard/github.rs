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
//! 擋不到的：`shell.rs`「看不到的」那幾種，加上看不出是哪台主機的 `curl`、看不出是哪個資料夾的 `git`，與 git 自己再去叫
//! 別的程式的寫法（`GIT_EDITOR=…`、`difftool --extcmd`、`filter-branch --tree-filter`、`grep -O`）。

use super::files::{Act, covers, real};
use super::net::{self, hidden_flag, reads, spelled};
use super::shell::{self, Call, Flag, GIT_COMMANDS, Part, Run, Word, flags, listed};
use super::{Ask, Context, Place, PlaceKind, touch};
use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

type Answer = Result<Option<String>, String>;

const LOGIN: &str =
    "GitHub 的登入只給控制程式用，推送、開 PR、合併都由它做；要看有沒有登入用 gh auth status";
const MERGE: &str = "合併由控制程式在使用者按〔合併〕後做，你把改好的檔留在資料夾裡就好";
const WRITE: &str = "對 GitHub 的寫入（開 PR、留言、改設定…）由控制程式做，你把改好的檔留在資料夾裡就好；\
gh 只准看 PR、issue、檢查結果這類只讀的指令";
const PUSH: &str = "推上 GitHub 由控制程式做，你把改好的檔留在資料夾裡就好";
const SETTING: &str =
    "要推去哪、git 的登入與別名、檔放在哪個資料夾（core.worktree）不能改；推上 GitHub 由控制程式做";

fn unclear(program: &str) -> String {
    format!("看不出 {program} 要做什麼：子指令與選項直接寫出來，不要放在變數或別名裡，再下一次")
}

/// 讀不懂的指令不准：放行的話，故意寫壞一點就過得去。沒帶 `command` 的不是讀不懂，照樣往外丟。
pub fn shell_readable(ask: &Ask, ctx: &Context) -> Answer {
    if ask.tool != "Bash" {
        return Ok(None);
    }
    shell::command(ask)?;
    Ok(shell::of(ask, ctx).err().map(|why| {
        if why == shell::BUSY {
            return why; // 不是這行寫錯，叫 AI 換寫法沒有用。要真的卡住三條才碰得到，沒有測試守。
        }
        format!("這行指令讀不懂（{why}），分成幾次、每次下一個簡單的指令")
    }))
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
    // 開了連線紀錄又關掉遮字，紀錄會印出登入標頭。
    let shown = line
        .runs
        .iter()
        .flat_map(|r| &r.set)
        .any(|(name, value)| name == "GIT_TRACE_REDACT" && !on(value));
    // 名字不在內建清單的（`git-credential-manager`）也在這裡：`calls` 把 `git-credential-*` 都當成 git。
    Ok((gh || git || shown).then(|| LOGIN.to_string()))
}

/// git 說的「開」。
fn on(value: &Word) -> bool {
    let text = value.text().unwrap_or_default().to_ascii_lowercase();
    ["true", "yes", "on"].contains(&text.as_str()) || text.parse::<i64>().is_ok_and(|n| n != 0)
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
    // `gh repo clone 甲 -- -c 鍵=值`：`--` 後面原樣交給 git。
    let sets = |call: &Call| {
        let end = call.args.iter().position(|w| w.is("--"))?;
        gh_targets(call)?;
        let keys = option(&call.args[end..][1..], "-c", "--config");
        (keys.iter().any(|k| risky(k, call.sure))).then(|| SETTING.to_string())
    };
    let git = line.calls("git").iter().find_map(remote_write);
    Ok(git.or_else(|| line.calls("gh").iter().find_map(sets)))
}

/// 對控制程式那份（與其他擋寫的位置）下會改東西的 git 指令，與在那裡換分支、下載的 `gh`。
pub fn git_control_copy(ask: &Ask, ctx: &Context) -> Answer {
    let Some(line) = shell::of(ask, ctx)? else {
        return Ok(None);
    };
    let mut look = Look::new(ctx);
    for run in &line.runs {
        if let Some(why) = look.trace(run)? {
            return Ok(Some(why));
        }
    }
    let (git, gh) = (line.calls("git"), line.calls("gh"));
    // 先看有沒有在上層開新的 git 專案，不管寫在前面後面：`git init t; mv t/.git .; git clean`。
    for call in &git {
        look.made |= look.makes(call);
        let g = Git::of(call);
        look.writers += usize::from(
            g.sub
                .as_ref()
                .is_some_and(|w| !w.text().is_some_and(|s| g.reads(&s))),
        );
    }
    for call in &gh {
        look.made |= look.gh_makes(call);
        look.writers += usize::from(gh_targets(call).is_some());
    }
    for call in git {
        if let Some(why) = look.git(&call)? {
            return Ok(Some(why));
        }
    }
    for call in gh {
        let Some(targets) = gh_targets(&call) else {
            continue;
        };
        let dirs = look.dirs(call.run);
        for w in &targets {
            if let Some(why) = look.reach(&dirs, w, false, false)? {
                return Ok(Some(why));
            }
        }
        if let Some(why) = look.hit(dirs, false)? {
            return Ok(Some(why));
        }
    }
    Ok(None)
}

/// 一行最多比多少字的路徑（可能的資料夾 × 路徑參數，每個算它的字數）。數字數、不數個數：變數可以一路加倍，
/// 三百字的一行就能組出一億多字，工人那段時間讀不到 AI 的輸出。五十萬字正式建置約 0.2 秒；平常一行不到一萬字。比得更快、
/// 或真的有平常寫法碰到時可以放大。
const MAX_CHARS: usize = 500_000;
/// 真的去比一個路徑算幾個字：要讀檔案系統，開發建置約 0.6 毫秒，跟比五百字差不多。只影響快慢，沒有測試守；比得更快時調小。
const LOOK: usize = 500;
const TOO_MANY: &str = "這行指令牽涉太多資料夾，分成幾次、每次在一個資料夾裡做";

/// 要比的一個路徑。
#[derive(Clone, PartialEq, Eq, PartialOrd, Ord)]
struct At {
    word: Word,
    /// 從「AI 自己資料夾的哪一個上層」算起的；見 `Look::dirs`。
    above: Option<String>,
}

/// 比「會不會改到擋寫的位置」。整個檔只有這裡比位置。
struct Look<'a> {
    ctx: &'a Context,
    /// AI 自己的資料夾（保護位置裡放出來的那幾處）。
    own: Vec<&'a PathBuf>,
    /// 每個上層：拿掉「包住這個上層的位置」之後剩下的。
    beside: BTreeMap<String, Context>,
    /// 這一行在上層裡開了新的 git 專案：之後「上層沒有 git」就不成立了。
    made: bool,
    /// 這一行有幾個會寫檔的 git、gh：`git diff --output=../x; cd ..; git apply x` 的 patch 是前半行才寫出來的。
    writers: usize,
    left: usize,
    /// 這一行比過、沒事的：同一處只比一次，比一次要讀檔案系統。
    passed: BTreeSet<(At, bool)>,
}

impl<'a> Look<'a> {
    fn new(ctx: &'a Context) -> Look<'a> {
        Look {
            ctx,
            own: ctx.places.iter().flat_map(|p| &p.except).collect(),
            beside: BTreeMap::new(),
            made: false,
            writers: 0,
            left: MAX_CHARS,
            passed: BTreeSet::new(),
        }
    }

    /// git 的執行紀錄寫去哪（`GIT_TRACE=/檔`、`GIT_TRACE2_EVENT=/檔`）：只讀的 git 也會寫，`gh` 這類自己叫 git 的也會，
    /// 所以不看是哪支程式。不是絕對路徑的（`GIT_TRACE=1`）git 不當檔。
    fn trace(&mut self, run: &Run) -> Answer {
        for (name, w) in &run.set {
            let file = w.text().is_none_or(|t| t.starts_with('/'));
            if !name.starts_with("GIT_TRACE") || !file {
                continue;
            }
            let dirs = self.dirs(run);
            if let Some(why) = self.reach(&dirs, w, false, false)? {
                return Ok(Some(why));
            }
        }
        Ok(None)
    }

    /// 這次 git 會改東西時，看它碰到的每個資料夾、每個檔。回為什麼不准。
    fn git(&mut self, call: &Call) -> Answer {
        let g = Git::of(call);
        let Some(sub) = g.sub.as_ref().and_then(Word::text) else {
            return Ok(None);
        };
        if g.reads(&sub) || (!call.sure && !listed(GIT_COMMANDS, &sub)) {
            return Ok(None);
        }
        let env = call.run.set.iter();
        let env = env.filter(|(name, _)| GIT_PLACES.contains(&name.as_str()));
        let trees: Vec<&Word> = g.trees.iter().chain(env.map(|(_, w)| w)).collect();
        let mut dirs = self.dirs(call.run);
        let (init, clone) = (sub == "init", sub == "clone");
        for w in &g.cd {
            let Some(next) = self.from(&dirs, w) else {
                return Ok(Some(TOO_MANY.to_string()));
            };
            dirs = next;
        }
        let all = !trees.is_empty() || (self.made && !init && !clone);
        let alone = self.writers == 1;
        let patches = (sub == "apply").then(|| if alone { g.patches() } else { Vec::new() });
        for d in &mut dirs {
            // 另外指定了 git 的資料夾、這一行剛開了一個、或 `git apply`（不必有 git 專案）真的讀得到那個 patch：
            // 站在上層也改得到那裡的檔，不放過。
            if all || patches.as_ref().is_some_and(|list| !self.missing(d, list)) {
                d.above = None;
            }
        }
        for w in trees {
            if let Some(why) = self.reach(&dirs, w, true, false)? {
                return Ok(Some(why));
            }
        }
        let targets = g.targets(&sub);
        for w in &targets {
            if let Some(why) = self.reach(&dirs, w, init, init || clone)? {
                return Ok(Some(why));
            }
        }
        // `git init 哪裡` 不碰人在的地方。
        let named = |w: &Word| !w.starts().is_empty();
        if init && !targets.is_empty() && targets.iter().all(named) {
            return Ok(None);
        }
        if init {
            dirs.iter_mut().for_each(At::plant);
        }
        // `clone` 只寫進新的資料夾，在家目錄下它不會動到別的。
        self.hit(dirs, !clone)
    }

    /// 這次 git 會不會在上層開一個新的專案：`init`、`clone` 開在那裡，或別的子指令把檔寫進那裡的 `.git`。
    fn makes(&mut self, call: &Call) -> bool {
        let g = Git::of(call);
        let sub = g.sub.as_ref().and_then(Word::text).unwrap_or_default();
        if g.reads(&sub) {
            return false;
        }
        let mut dirs = self.dirs(call.run);
        for w in &g.cd {
            dirs = self.from(&dirs, w).unwrap_or_default();
        }
        let env = call.run.set.iter();
        let env = env.filter(|(name, _)| GIT_PLACES.contains(&name.as_str()));
        let mut to = g.targets(&sub);
        to.extend(g.trees.iter().chain(env.map(|(_, w)| w)).cloned());
        let (init, clone) = (sub == "init", sub == "clone");
        let blind = init || (clone && into(call));
        self.opens(dirs, &to, blind, (init || clone).then(|| here(call, &to)))
    }

    /// 同 `makes`，看 `gh repo clone`。
    fn gh_makes(&mut self, call: &Call) -> bool {
        let sub = gh_next(&call.args).and_then(|(_, rest)| gh_next(rest));
        let clone = sub.is_some_and(|(sub, _)| sub.is("clone"));
        let Some(to) = gh_targets(call).filter(|_| clone) else {
            return false;
        };
        let dirs = self.dirs(call.run);
        self.opens(dirs, &to, into(call), Some(here(call, &to)))
    }

    /// 從 `dirs` 算起的 `to` 有沒有一個落在上層。`blind` 是看不出開在哪也算；`here` 只有會開新專案的才給：
    /// 會不會開在人在的地方。
    fn opens(&mut self, dirs: Vec<At>, to: &[Word], blind: bool, here: Option<bool>) -> bool {
        let new = here.is_some();
        let mut list = Vec::new();
        for w in to {
            // 超過字數上限時 `left` 歸零，後面一定回 `TOO_MANY`。
            list.extend(self.from(&dirs, w).unwrap_or_default());
        }
        if here == Some(true) {
            list.extend(dirs);
        }
        list.iter().any(|at| {
            let word = at.word.tidy();
            let Some(text) = word.text() else {
                return blind && self.may_be_over(&word.starts());
            };
            self.spend(LOOK);
            // 還不存在的新資料夾也算：`git init t; mv t/.git .`。
            (new && at.stays().is_some()) || self.over(Path::new(&text))
        })
    }

    /// 這個路徑是不是自己資料夾的某一個上層，或上層的 `.git`（與裡面）。順著捷徑走到的也算，算不出來當成是。
    fn over(&self, path: &Path) -> bool {
        let Ok(there) = real(path) else {
            return true;
        };
        self.own.iter().any(|own| {
            own.ancestors().skip(1).any(|up| {
                let git = up.join(".git");
                [path, &there]
                    .iter()
                    .any(|p| *p == up || p.starts_with(&git))
            })
        })
    }

    /// 開頭只看得出 `start` 的路徑，可不可能是上層或上層的 `.git`（`$(mktemp -d)` 是 `/tmp/tmp.` 開頭，不可能）。
    fn may_be_over(&self, start: &str) -> bool {
        // `..$X`：後面那段可以是空的，整段就是退一層。
        if start.ends_with("/..") || start.ends_with("/.") {
            return true;
        }
        self.own.iter().any(|own| {
            own.ancestors().skip(1).any(|up| {
                let git = up.join(".git");
                [up, &git]
                    .iter()
                    .any(|p| p.to_string_lossy().starts_with(start))
                    || Path::new(start).starts_with(&git)
            })
        })
    }

    /// 站在 `at` 時，`git apply` 的每個 patch 檔都讀不到（所以什麼都不會改）：都直接寫出來、落在上層裡、硬碟上沒有，
    /// 也不在自己的資料夾裡（同一行前面就寫得出來）；同一行有別的 git 會寫檔時不問這裡（`writers`）。沒給檔就是從標準輸入讀，不算。
    fn missing(&mut self, at: &At, patches: &[Word]) -> bool {
        let one = |look: &mut Self, w: &Word| {
            let list = look.from(std::slice::from_ref(at), w).unwrap_or_default();
            let gone = |p: &At| {
                let text = p.word.tidy().text().unwrap_or_default();
                p.stays().is_some() && !look.own.iter().any(|o| Path::new(&text).starts_with(o))
            };
            !w.is("-") && !list.is_empty() && list.iter().all(gone)
        };
        !patches.is_empty() && patches.iter().all(|w| one(self, w))
    }

    /// 人可能在的資料夾。`cd web && npm test; cd ..; git add -A` 的 `dirs` 含「`cd web` 失敗、`cd ..` 退到自己資料夾
    /// 外面」那種，照比的話這種平常寫法全擋；所以在外面、又不是「每個 `cd` 都成功」會到的那一處，記下它在自己資料夾的
    /// 哪一個上層裡（`above`），之後不跟包住那個上層的位置比（`foreman.db-work` 本來就整個在保護位置裡）。
    ///
    /// 放過的前提是真的 `cd` 失敗也做不了事，所以下面幾種不記或不算：上層或它的上面已經有 git 專案（`has_git`）、
    /// 這一行在那裡開一個（`made`、`At::plant`）、另外指定 `--git-dir`、`git apply` 讀得到 patch（`missing`）、
    /// 那個路徑真的在硬碟上（`At::stays`）。
    ///
    /// 硬碟看的是判的當下，所以同一行裡先用別的指令把 `.git`、捷徑或資料夾放到外面（`cp -r .git ../..`、
    /// `ln -s … ../x`），再故意讓 `cd` 失敗，這裡看不到：那是「用其他指令寫受保護的位置」，歸擋那一類的規則。
    fn dirs(&self, run: &Run) -> Vec<At> {
        let here = run.here.as_ref().map(Word::tidy);
        let above = |d: &Word| {
            let at = d.tidy();
            let text = at.text().filter(|_| Some(&at) != here.as_ref())?;
            let path = Path::new(&text);
            if self.own.iter().any(|o| path.starts_with(o)) {
                return None;
            }
            let near = |o: &&PathBuf| {
                o.ancestors()
                    .find(|a| path.starts_with(a))
                    .map(PathBuf::from)
            };
            let up = self
                .own
                .iter()
                .filter_map(near)
                .max_by_key(|a| a.as_os_str().len())?;
            (!has_git(&up)).then(|| up.to_string_lossy().into_owned())
        };
        let one = |d: &Word| At {
            word: d.clone(),
            above: above(d),
        };
        run.dirs.iter().map(one).collect()
    }

    /// 從這幾個資料夾算起的這一個路徑。`whole` 是連「裡面有沒有保護位置」也看；`plant` 見 `At::plant`。
    fn reach(&mut self, dirs: &[At], w: &Word, whole: bool, plant: bool) -> Answer {
        let Some(mut list) = self.from(dirs, w) else {
            return Ok(Some(TOO_MANY.to_string()));
        };
        if plant {
            list.iter_mut().for_each(At::plant);
        }
        self.hit(list, whole)
    }

    /// 從這幾個資料夾算起的路徑；先扣字數再組，超過上限回 `None`。
    fn from(&mut self, dirs: &[At], w: &Word) -> Option<Vec<At>> {
        let cost = dirs.iter().map(|d| size(&d.word) + size(w)).sum();
        if !self.spend(cost) {
            return None;
        }
        let one = |d: &At| {
            let list = w.paths_from(std::slice::from_ref(&d.word), &self.ctx.home);
            let above = d.above.clone();
            list.into_iter().map(move |word| At {
                word,
                above: above.clone(),
            })
        };
        Some(dirs.iter().flat_map(one).collect())
    }

    fn spend(&mut self, cost: usize) -> bool {
        let left = self.left.checked_sub(cost);
        self.left = left.unwrap_or(0);
        left.is_some()
    }

    /// 碰到擋寫的位置；`whole` 時連「把擋寫的位置包在裡面」也算。
    fn hit(&mut self, list: Vec<At>, whole: bool) -> Answer {
        for at in list {
            let key = (at, whole);
            if self.passed.contains(&key) {
                continue;
            }
            let at = &key.0;
            if !self.spend(LOOK + size(&at.word)) {
                return Ok(Some(TOO_MANY.to_string()));
            }
            let stays = at.stays();
            if let Some(above) = stays
                && !self.beside.contains_key(above)
            {
                let dir = Path::new(above);
                let forms = [dir.to_path_buf(), real(dir)?];
                let out = |p: &&Place| !covers(self.ctx, p, &forms);
                let rest = only(self.ctx, self.ctx.places.iter().filter(out));
                self.beside.insert(above.to_string(), rest);
            }
            let vague = at.word.parts().first() == Some(&Part::Unknown);
            let near = vague.then(|| named(self.ctx, &at.word));
            let ctx = match stays.and_then(|above| self.beside.get(above)) {
                Some(rest) => rest,
                None => near.as_ref().unwrap_or(self.ctx),
            };
            let word = if vague { &starless(&at.word) } else { &at.word };
            let mut place = touch::hit(ctx, Act::Write, word)?;
            if place.is_none() && whole && stays.is_none() {
                place = touch::holds(ctx, Act::Write, word)?;
            }
            if let Some(place) = place {
                return Ok(Some(format!(
                    "這會改到受保護的位置（{}）；改檔只在你自己的資料夾裡做，看那份與改自己那份請分兩次下",
                    place.why
                )));
            }
            self.passed.insert(key);
        }
        Ok(None)
    }
}

impl At {
    /// 就是那個上層，或在它裡面、硬碟上沒有這個路徑（`cd` 真的失敗時也做不了事）時回那個上層。
    fn stays(&self) -> Option<&str> {
        let above = self.above.as_deref()?;
        let text = self.word.tidy().text()?;
        let path = Path::new(&text);
        let gone = || path.starts_with(above) && path.symlink_metadata().is_err();
        (path == Path::new(above) || gone()).then_some(above)
    }

    /// 要在這裡開一個 git 專案：剛好是上層本身、或它的 `.git`，就不放過；開了之後 `git clean` 會刪到隔壁。
    fn plant(&mut self) {
        let Some(above) = &self.above else { return };
        let text = self.word.tidy().text().unwrap_or_default();
        if [Path::new(above), &Path::new(above).join(".git")].contains(&Path::new(&text)) {
            self.above = None;
        }
    }
}

/// `init`、`clone` 會不會開在人在的地方：沒寫目的地，或只寫了 `--separate-git-dir`（縮寫也認；連目的地一起寫的也算進來）。
fn here(call: &Call, to: &[Word]) -> bool {
    to.is_empty() || call.args.iter().any(|w| w.starts().starts_with("--se"))
}

/// `clone` 會不會把 git 的資料直接放進寫到的那個路徑（`--bare`、`--mirror`、`--separate-git-dir`，縮寫也認）。不會的話，
/// 目的地要是新的或空的資料夾，不可能就是上層，看不出開在哪也沒關係。
fn into(call: &Call) -> bool {
    let has = |w: &Word| {
        ["--ba", "--m", "--se"]
            .iter()
            .any(|s| w.starts().starts_with(s))
    };
    call.args
        .iter()
        .any(|w| has(w) || (w.text().is_none() && w.starts().starts_with('-')))
}

/// 這個資料夾在不在一個 git 專案裡。
fn has_git(dir: &Path) -> bool {
    dir.ancestors()
        .any(|a| a.join(".git").symlink_metadata().is_ok() || a.join("HEAD").is_file())
}

fn only<'p>(ctx: &Context, places: impl Iterator<Item = &'p Place>) -> Context {
    Context {
        home: ctx.home.clone(),
        places: places.cloned().collect(),
    }
}

/// 開頭看不出來的路徑要跟哪幾處比。資料檔那一組，看得出三個字以上就比；其他的只跟整段都寫出來的名字比（變數黏著字的
/// `$NAME.json`、`$APP-stage` 不算），名字很平常的（`.git/config`、`.local/bin`、`.local/share/foreman`）
/// 還要連上一層都寫出來，不然 `git -C "$X/config" add .` 會被擋錯。
fn named(ctx: &Context, path: &Word) -> Context {
    let segs = path.tidy().split('/');
    let clear = |w: &Word, name: &str| !w.parts().contains(&Part::Unknown) && w.may_be(name);
    // 整段是 `*` 的不算寫出來（`"$D"/*/config`），除非再上一層寫出來了（`"$X"/.local/*/foreman`）。
    let star = |w: &Word| matches!(w.parts(), [Part::Glob(g)] if g == "*");
    let near = |p: &&Place| {
        let at = ctx.place_path(p);
        let name = |p: Option<&Path>| {
            let name = p.and_then(Path::file_name).unwrap_or_default();
            name.to_string_lossy().into_owned()
        };
        let top = name(at.parent().and_then(Path::parent));
        let (dir, name) = (name(at.parent()), name(Some(&at)));
        let group = p.kind == PlaceKind::Control && (p.prefix || name.ends_with("-repos"));
        let special = name.starts_with('.') || name.contains('-');
        let starts = |w: &Word| w.starts().starts_with(&name);
        // 只看得出一兩個字的（`${n}s`）對得上太多平常名字，不算。
        let some = |w: &Word| {
            let one = |p: &Part| matches!(p, Part::Text(t) if t.len() > 2);
            w.parts().iter().any(one) && (w.text().is_none() || w.may_be(&name) || starts(w))
        };
        let data = group && segs.iter().any(some);
        data || (special && segs.iter().any(|w| clear(w, &name) || starts(w)))
            || (1..segs.len()).any(|i| {
                let known = !star(&segs[i - 1]) || (i > 1 && clear(&segs[i - 2], &top));
                known && clear(&segs[i - 1], &dir) && clear(&segs[i], &name)
            })
    };
    only(ctx, ctx.places.iter().filter(near))
}

/// 開頭就看不出來時，整段是 `*` 的也當看不出來：`for d in "$DIR"/*/; do git -C "$d" pull; done`。
fn starless(path: &Word) -> Word {
    let one = |seg: Word| match seg.parts() {
        [Part::Glob(g)] if g == "*" => Word::unknown(),
        _ => seg,
    };
    let mut list = path.split('/').into_iter().map(one);
    let first = list.next().unwrap_or_default();
    list.fold(first, |all, seg| all.join("/", &seg))
}

/// 一個路徑算幾個字；短的也算幾十個，比一次本來就有固定的花費（這個數字只影響快慢，沒有測試守）。
fn size(w: &Word) -> usize {
    let one = |p: &Part| match p {
        Part::Text(t) | Part::Glob(t) => t.len(),
        Part::Unknown => 1,
    };
    32 + w.parts().iter().map(one).sum::<usize>()
}

// ---- gh ----

/// 准的 `gh` 指令（照 gh 2.106 挑只讀的；漏了只會多擋）：`第一層 第二層`，`*` 是第二層什麼都准。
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
/// 程式名看不出來時（`$X pr merge 4`）認得的寫入（gh 2.106；漏了的，藏起程式名就過得去）：兩層都對上才當成在叫 `gh`。
const GH_TOPS: &str = " pr issue repo release run workflow gist label cache ruleset secret variable \
project codespace ssh-key gpg-key ";
const GH_WRITES: &str = " merge create edit close reopen comment review ready lock unlock pin unpin \
transfer develop update-branch revert delete delete-asset upload rename archive unarchive sync fork \
cancel rerun enable disable set add remove deploy-key autolink ";
/// `gh auth` 底下會印出或換掉登入的（gh 2.106；沒列到的還有 `GH_READS` 擋）。
const GH_LOGINS: &[&str] = &[
    "token",
    "git-credential",
    "login",
    "refresh",
    "setup-git",
    "switch",
    "logout",
];
/// `gh api` 帶值的旗標（gh 2.106）；漏了的，它的值會被當成多一個參數，多擋一次。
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

/// `gh release download`、`gh run download` 帶值的旗標（gh 2.106）；漏了的，`-pO` 這種會被拆成 `-p`、`-O`。
const DOWNLOAD_VALUED: &[&str] = &[
    "-p",
    "--pattern",
    "-A",
    "--archive",
    "-D",
    "--dir",
    "-O",
    "--output",
    "-n",
    "--name",
    "-R",
    "--repo",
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

/// 只是看說明：`gh --version`、`gh pr merge --help`（子指令加結尾一個 `--help`；gh 的子指令最多三層，
/// 再多就是參數，`--help` 可能是別的旗標的值）。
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
    if hidden_flag(args, API_VALUED, rest.len()) {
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

/// 對控制程式那份也准的子指令（git 2.43）；漏了只會多擋。
const GIT_READS: &str = " status log diff show rev-parse rev-list ls-files ls-tree ls-remote cat-file \
blame grep describe shortlog name-rev merge-base for-each-ref show-ref diff-tree diff-index \
diff-files check-ignore count-objects help version ";
/// 平常用的子指令：只改所在的專案，參數裡的路徑（檔名、提交訊息）不用另外看。沒列到的（底層的、少見的）會照參數
/// 寫到別處，每個參數都看，所以漏列只會多看、不會漏擋。
const GIT_PLAIN: &str = " add am bisect branch checkout cherry-pick clean commit diff difftool fetch grep \
hash-object log merge mv notes prune pull rebase reflog remote reset restore revert rm show \
sparse-checkout stage stash status submodule switch tag update-index update-ref ";
/// 子指令前面帶值的選項（git 2.43）；漏了的，它的值會被當成子指令。
const GIT_VALUED: &[&str] = &[
    "-C",
    "-c",
    "--git-dir",
    "--work-tree",
    "--namespace",
    "--config-env",
    "--super-prefix",
    "--attr-source",
    "--shallow-file",
];
/// `clone`、`init` 帶值的選項（git 2.43）；漏了的，它的值會被當成目的地。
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
/// 指到程式碼放在哪的環境變數。
const GIT_PLACES: &[&str] = &[
    "GIT_DIR",
    "GIT_WORK_TREE",
    "GIT_COMMON_DIR",
    "GIT_INDEX_FILE",
    "GIT_OBJECT_DIRECTORY",
];
/// `git config` 決定做什麼的長選項（git 2.43），認縮寫用。
const CONFIG_LONG: &[&str] = &[
    "--file",
    "--edit",
    "--list",
    "--get",
    "--get-all",
    "--get-regexp",
    "--get-urlmatch",
    "--rename-section",
    "--remove-section",
    "--unset",
    "--unset-all",
];
/// `git config` 帶值的選項（git 2.43）；漏了的，它的值會被當成鍵。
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
                // `init-db` 是 `init` 的舊名。
                g.sub = Some(if w.is("init-db") {
                    Word::new("init")
                } else {
                    w.clone()
                });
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
        // 交給 `git log`、`git diff` 的都收這個（`git stash list --output=檔`）。
        if !option(&self.rest, "", "--output").is_empty() {
            return false;
        }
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
            // 只看不改：出現別的選項就當成會改。
            "apply" => {
                let shows = ["--check", "--stat", "--numstat", "--summary"];
                let plain = |w: &Word| {
                    let text = w.text();
                    text.is_some_and(|t| !t.starts_with('-') || shows.contains(&t.as_str()))
                };
                self.rest.iter().all(plain)
                    && shows.iter().any(|s| self.rest.iter().any(|w| w.is(s)))
            }
            _ => listed(GIT_READS, sub),
        }
    }

    /// `git apply` 要讀的 patch 檔。
    fn patches(&self) -> Vec<Word> {
        if self.rest.iter().any(|w| w.text().is_none()) {
            return Vec::new(); // 看不出來的可能是選項，後面那個字就不是檔名了。
        }
        let valued = [
            "--build-fake-ancestor",
            "-C",
            "-p",
            "--directory",
            "--exclude",
            "--include",
            "--whitespace",
        ];
        flags(&spelled(&self.rest, &valued), &valued).1
    }

    /// 除了所在資料夾，還會寫到的地方：只有這幾個子指令看參數裡的路徑。
    fn targets(&self, sub: &str) -> Vec<Word> {
        let rest = &self.rest;
        let after = |n: usize| rest.iter().skip(n).cloned().collect();
        match sub {
            "config" => option(rest, "-f", "--file"),
            "worktree" => after(1),
            "apply" => {
                let mut out = option(rest, "", "--directory");
                out.extend(option(rest, "", "--build-fake-ancestor"));
                out
            }
            "clone" | "init" => {
                let (_, places) = flags(&spelled(rest, CLONE_VALUED), CLONE_VALUED);
                let from = usize::from(sub == "clone");
                let mut out = option(rest, "", "--separate-git-dir");
                out.extend(places.into_iter().skip(from).next_back());
                out
            }
            "bundle" => after(1),
            "archive" => option(rest, "-o", "--output"),
            "format-patch" => option(rest, "-o", "--output-directory"),
            "checkout-index" => option(rest, "", "--prefix"),
            // 每個參數、`--名字=值`、`-o值` 都看。
            _ if !listed(GIT_PLAIN, sub) => {
                let mut out: Vec<Word> = after(0);
                out.extend(option(rest, "-o", "--output"));
                let (list, _) = flags(rest, &[]);
                let long = list.into_iter().filter(|f| f.name.starts_with("--"));
                out.extend(long.filter_map(|f| f.value));
                out
            }
            _ => option(rest, "", "--output"),
        }
    }
}

/// 某個帶路徑的選項給的每個值：`-o x`、`-ox`、`--output x`、`--output=x`（縮寫也認）。
fn option(args: &[Word], short: &str, long: &str) -> Vec<Word> {
    let (list, _) = flags(&spelled(args, &[long]), &[short, long]);
    let named = |f: &Flag| f.name == long || (!short.is_empty() && f.name == short);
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
        // git 推送時自己叫的那幾支；從標準輸入收「推」。
        "remote-http" | "remote-https" | "remote-ftp" | "remote-ftps" | "remote-ext"
        | "remote-fd" => PUSH,
        // 後面接的是另一個 git 子指令。
        "for-each-repo" if sure => return Some(unclear("git")),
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
    let (list, words) = flags(
        &spelled(rest, &[CONFIG_LONG, CONFIG_VALUED].concat()),
        CONFIG_VALUED,
    );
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
        "core" => ends(&["worktree"]),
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

/// 會改到所在資料夾的 `gh`（換分支、下載），與它另外指定的目的地；別的回 `None`。
fn gh_targets(call: &Call) -> Option<Vec<Word>> {
    let (top, rest) = gh_next(&call.args)?;
    if call.sure && top.is("co") {
        return Some(Vec::new());
    }
    let (sub, rest) = gh_next(rest)?;
    if top.is("pr") && sub.is("checkout") {
        return Some(Vec::new());
    }
    if (top.is("release") || top.is("run")) && sub.is("download") {
        let (list, _) = flags(rest, DOWNLOAD_VALUED);
        let to = |f: &Flag| ["-D", "--dir", "-O", "--output"].contains(&f.name.as_str());
        let values = list.into_iter().filter(to).filter_map(|f| f.value);
        // `-O=檔` 的等號不算、`-O =檔` 的是檔名：這裡分不出來，兩種都比。
        let both = |v: Word| v.after("=").into_iter().chain([v]);
        return Some(values.flat_map(both).collect());
    }
    if !((top.is("repo") || top.is("gist")) && sub.is("clone")) {
        return None;
    }
    // `gh repo clone 誰/哪個 [資料夾] [-- git 的選項]`。
    let end = rest.iter().position(|w| w.is("--")).unwrap_or(rest.len());
    let (_, own) = flags(&rest[..end], &["-u", "--upstream-remote-name"]);
    let git = rest.get(end + 1..).unwrap_or_default();
    let (_, places) = flags(&spelled(git, CLONE_VALUED), CLONE_VALUED);
    let mut out: Vec<Word> = own.into_iter().skip(1).chain(places).collect();
    out.extend(option(git, "", "--separate-git-dir"));
    Some(out)
}
