//! 整支程式叫 git 的唯一出口（`tests/only_one_place_runs_git.rs` 守：`Command::new("git")` 只准在這個檔）。
//! 每個入口各管一種要碰的東西：
//!
//! - `Git::local`：會碰到 AI 那份的、只在本機動的都走它。不讀使用者與系統的 git 設定、先拿掉環境裡所有 `GIT_` 開頭的變數，
//!   固定關掉 hooks、fsmonitor、自動整理、簽章：AI 在自己那份 `.git/config` 設的東西不會被執行（12-17 實測 fsmonitor、filter），
//!   使用者全域設的提交、推送檢查也不會在控制程式那份跑。`core.fsync=committed`：提交的內容等磁碟，停電後不會只剩半份。
//! - `Git::remote`：連外的。fetch、ls-remote 只是讀；收尾刪 GitHub 上的工作分支（`push --force-with-lease=<分支>:<那一版> origin :<分支>`）
//!   靠 lease 才能重做：上面已經不是那一版（被刪過、別人推過新的）就不會刪。留使用者的全域設定（要用 gh 的登入小幫手），
//!   照樣關掉 hooks；結束碼 128（git 的「做不下去」：斷線、沒權限都是它，不讀錯誤文字分）隔 5 秒、20 秒再試，共三次。
//!   其他結束碼不再試：推送被拒（分支受保護、lease 對不上）是 1，再試也一樣。它的工作資料夾是控制程式那份，不碰 AI 那份；
//!   只有重算怎麼合時（`github/since_agreed.rs`）在暫存 repo 裡抓，刻意不經過控制程式那份。
//!   控制程式那份的設定專案的測試改得到：會連外的格子開頭要先叫 `engine/program/workspace/mod.rs` 的 `ready` 或 `point_origin` 整理，
//!   不然推跟抓會對著別處（`tests/only_one_place_runs_git.rs` 把會連外的檔列成名單，多一個就紅）。
//! - `Git::fake_remote`：假 GitHub（`github/fake.rs`）在假遠端（本機的光禿 repo）上算合併、記一顆提交用。只准 `FAKE_REMOTE` 裡的子指令，
//!   設定跟本機的一樣隔開，另帶固定的作者（光禿 repo 沒有使用者設定，`commit-tree` 要有名字）。只有測試與 `--github fake` 用得到。
//! - `Git::user`：讀使用者 repo 的東西（設定、最上層在哪、有沒有某條分支、某條分支上有哪些檔、遠端的主分支）。只准讀：
//!   開頭的子指令不在 `USER_READS` 裡就不跑。留全域設定，讀到的跟使用者自己下指令看到的一樣。
//! - `Git::follow`：合併後把使用者那份往前更新（`local_repo/update.rs`）。只准 `FOLLOW` 裡的子指令，`merge` 後面一定要接 `--ff-only`：
//!   切分支、還原、暫存、推送都跑不了。留全域設定（要用 gh 的登入小幫手），關掉 hooks（不替使用者執行專案的東西）；
//!   查狀態時不去搶清單的鎖（`GIT_OPTIONAL_LOCKS=0`）。結束碼 128 不自動再試，由排程那層管。
//! - `Git::content`：本機的、列得出內容或數得出行數的比對。屬性從空的樹讀：AI 在 repo 裡放 `.gitattributes` 寫 `-diff`，
//!   藏不住文字檔的內容。另帶一份屬性規則（`text_rules`）：副檔名不在 `NOT_TEXT` 上的一律當文字，夾了 NUL 的程式檔照樣逐行列出、
//!   照實數行。`Git::local` 下的 `diff`、`show`、`diff-tree` 只准列檔名（`output` 擋），不走這裡的當場回錯。
//!
//! 本機的（`Git::local`、`Git::content`）另外不理會 `git replace`：列出來的內容要跟真的推上去的是同一份。
//! 本機與連外的都不理會 `.git/info/grafts`（舊功能，能把一個提交寫成接在別的後面）：理會的話，還沒推的改動會被當成早就在主分支上。
//! 也不准用 `origin/` 開頭的短名字（`output` 擋）：同名的標籤、分支排在前面，比對的起點會換掉，要寫 `workspace::main_ref`。
//! 本機與連外的都不看加速用的提交索引（`core.commitGraph=false`）：它記的「上一個是誰」可以跟提交本身不一樣。
//!
//! 存提交（`commit-tree`）一律帶 `Cmd::signed_as`：作者用使用者 repo 當下設的姓名信箱，不用控制程式那份設定檔裡的，
//! 專案的測試在那份裡跑 `git config user.name …` 就會改掉它。
//!
//! 路徑一律用 `-z` 讀、用 `--literal-pathspecs` 加 `--pathspec-from-file=- --pathspec-file-nul` 送（`Cmd::paths`），
//! 不經過 shell：檔名裡的 `[`、`*`、開頭的 `:` 都當普通字。
//!
//! 鎖檔：git 寫到一半被強制砍會在 `.git` 底下留 `*.lock`，之後每個 git 指令都回 128。`clear_locks` 只收控制程式那份的路徑，
//! 每個動作開頭叫一次；安全是因為同一件工作同時最多一個工人（`watch.rs` 的 `start_worker` 守），沒有別的 git 在用這一份。

use crate::engine::program::run_checks::kill_group;
use crate::run_limited::{self, Ran};
use crate::scratch::Scratch;
use std::cell::Cell;
use std::ffi::{OsStr, OsString};
use std::os::unix::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};

/// `within` 等太久砍掉時的結束碼：git 自己不會回負的，被別人砍的是 -1。
pub const STUCK: i32 = -2;

thread_local! {
    /// `until` 記的截止時間。
    static UNTIL: Cell<Option<Instant>> = const { Cell::new(None) };
}

/// 跑 `go`，這段期間這條執行緒叫的每個 git 都不准超過 `at`：到了就連它另起的程式一起砍、結束碼回 `STUCK`；
/// 已經過了的連起都不起。包在裡面的取較早的那個，離開（當掉也算）就還原。
/// 給 `backup_work.rs` 用：`workspace::snapshot` 裡叫好幾個 git，不必一路多傳一個時限。
/// 有的讀法把「結束碼不是 0」當成「沒有」，所以叫的一方做完還要自己看一次過了 `at` 沒有。
pub fn until<T>(at: Instant, go: impl FnOnce() -> T) -> T {
    struct Back(Option<Instant>);
    impl Drop for Back {
        fn drop(&mut self) {
            UNTIL.set(self.0);
        }
    }
    let back = Back(UNTIL.get());
    UNTIL.set(Some(back.0.map_or(at, |before| before.min(at))));
    go()
}

/// 收整組：只砍 `git bundle` 那一支的話，它另起的 `git pack-objects` 會留著繼續跑。
fn kill_all(child: &mut Child) {
    if !kill_group(child.id()) {
        let _ = child.kill();
    }
}

/// 本機 git 固定帶的設定（`-c`）。
const LOCAL_CONFIG: &[&str] = &[
    "core.hooksPath=/dev/null",
    // 不讀家目錄的 `~/.config/git/ignore`、`attributes`（不設的話 git 照預設路徑讀，`GIT_CONFIG_GLOBAL` 擋不到）：
    // 開資料夾時已經抄進 `.git/info/exclude`，之後家目錄改了也不影響取回。
    "core.excludesFile=/dev/null",
    "core.attributesFile=/dev/null",
    "core.fsmonitor=false",
    "diff.ignoreSubmodules=all",
    "gc.auto=0",
    "maintenance.auto=false",
    "commit.gpgsign=false",
    "tag.gpgsign=false",
    "core.fsync=committed",
    "core.commitGraph=false",
    "core.quotePath=false",
    "advice.detachedHead=false",
    // 有給 `GIT_GRAFT_FILE` 時 git 每次多印八行英文，會混進給人看的原因。
    "advice.graftFileDeprecated=false",
    "init.defaultBranch=main",
];

/// 連外的 git 固定帶的設定。`http.lowSpeed*`：一分鐘每秒不到 1 KB 就當斷了，不無限等。
const REMOTE_CONFIG: &[&str] = &[
    "core.hooksPath=/dev/null",
    "core.commitGraph=false",
    "advice.graftFileDeprecated=false",
    "gc.auto=0",
    "maintenance.auto=false",
    "http.lowSpeedLimit=1000",
    "http.lowSpeedTime=60",
];

/// `Git::follow` 固定帶的設定。
const FOLLOW_CONFIG: &[&str] = &[
    "core.hooksPath=/dev/null",
    "core.fsmonitor=false",
    "gc.auto=0",
    "maintenance.auto=false",
    "submodule.recurse=false",
    "core.quotePath=false",
    "http.lowSpeedLimit=1000",
    "http.lowSpeedTime=60",
];

/// `Git::follow` 准跑的子指令；`worktree` 只准 `list`，`merge` 只准往前接，`cat-file` 只准 `--filters`（取出來該長的樣子）。
const FOLLOW: &[&str] = &[
    "rev-parse",
    "symbolic-ref",
    "config",
    "fetch",
    "merge-base",
    "status",
    "diff",
    "worktree",
    "check-attr",
    "cat-file",
    "merge",
];

/// `Git::user` 准跑的子指令（只讀）。
const USER_READS: &[&str] = &[
    "config",
    "rev-parse",
    "symbolic-ref",
    "ls-remote",
    "ls-tree",
];

/// `Git::fake_remote` 准跑的子指令。
const FAKE_REMOTE: &[&str] = &[
    "rev-parse",
    "merge-tree",
    "commit-tree",
    "update-ref",
    "merge-base",
    "cat-file",
    "log",
];

/// 不看任何 `.gitattributes` 時讀屬性的地方：git 內建的空樹。
const EMPTY_TREE: &str = "4b825dc642cb6eb9a060e54bf8d69288fbee4904";

/// 本來就不是文字的副檔名（空白分開）：只有這些照 git 自己判（有 NUL 就當二進位、只寫一行），其他一律當文字列出來。
/// 漏了一種，它的亂碼會被列出來、行數變多，看得見，補進來就好；反過來把會是程式碼或設定的放進來，夾一個 NUL 就藏得住整個檔，
/// 所以拿不準的不放：`.ts` 也是 TypeScript、`.dat` 看不出是什麼、`.pth` Python 會自己執行、`.pkl` 也是設定語言；`.keystore` 本身就是金鑰，要讓審查注意到。
const NOT_TEXT: &str = "png jpg jpeg gif webp avif heic heif jfif bmp ico icns tif tiff psd woff woff2 ttf ttc otf eot \
    zip gz tgz bz2 xz zst 7z rar tar jar whl apk mp3 wav ogg flac m4a aac mp4 mov webm avi mkv \
    pdf doc docx xls xlsx ppt pptx db sqlite sqlite3 coverage parquet npy npz h5 \
    bin pt onnx safetensors tflite so dylib dll exe a o class pyc wasm lockb";

/// 給 git 的屬性規則：全部當文字（`diff`），`NOT_TEXT` 的還給 git 自己判（`!diff`）。副檔名大小寫都認。
fn text_rules() -> String {
    let mut rules = String::from("* diff\n");
    for ext in NOT_TEXT.split_whitespace() {
        rules.push_str("*.");
        for c in ext.chars() {
            if c.is_ascii_alphabetic() {
                rules.push_str(&format!("[{c}{}]", c.to_ascii_uppercase()));
            } else {
                rules.push(c);
            }
        }
        rules.push_str(" !diff\n");
    }
    rules
}

/// git 「做不下去」的結束碼（斷線、沒權限）。連外的只有這個再試（見檔頭）。
const GIT_FATAL: i32 = 128;

/// 連外失敗後隔多久再試（共試 `RETRY_WAITS.len() + 1` 次）。
const RETRY_WAITS: &[Duration] = &[Duration::from_secs(5), Duration::from_secs(20)];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Kind {
    Local,
    Remote,
    User,
    Follow,
    FakeRemote,
}

/// 一個還沒跑的 git 指令。
pub struct Cmd {
    kind: Kind,
    /// 帶 `--literal-pathspecs`（本機的預設帶）。`check-ignore` 收的是檔名不是路徑規則，帶了會整個失敗，用 `names` 拿掉。
    literal: bool,
    cwd: PathBuf,
    args: Vec<OsString>,
    env: Vec<(OsString, OsString)>,
    input: Option<Vec<u8>>,
    /// 最多等多久（`within`）；沒給一直等。
    limit: Option<Duration>,
    /// 從 `Git::content` 來的。
    content: bool,
}

/// 跑完的結果：結束碼與標準輸出（標準錯誤併進錯誤訊息）。
#[derive(Debug, Clone)]
pub struct Out {
    pub code: i32,
    pub stdout: Vec<u8>,
    pub stderr: String,
}

impl Out {
    /// 標準輸出去掉結尾換行，當成一行文字。
    pub fn line(&self) -> String {
        String::from_utf8_lossy(&self.stdout).trim_end().to_string()
    }

    /// 標準輸出用 NUL 分開的每一段（`-z` 的輸出），去掉空的。
    pub fn nul_split(&self) -> Vec<Vec<u8>> {
        self.stdout
            .split(|b| *b == 0)
            .filter(|s| !s.is_empty())
            .map(<[u8]>::to_vec)
            .collect()
    }
}

/// 使用者 repo 讀得到的一項設定（含全域那份）；沒設、空的、讀不到都是 `None`。
pub fn user_config(repo: &Path, key: &str) -> Option<String> {
    let out = Git::user(repo)
        .args(["config", "--get", key])
        .output()
        .ok()?;
    Some(out.line()).filter(|v| out.code == 0 && !v.is_empty())
}

/// 入口（見檔頭）。
pub struct Git;

impl Git {
    /// 本機、會碰到 AI 那份的指令；`cwd` 是要在哪個資料夾跑。
    pub fn local(cwd: &Path) -> Cmd {
        Cmd::new(Kind::Local, cwd)
    }

    /// 列得出內容、或數得出行數的比對（`sub` 是子指令加它專用的旗子，見檔頭）。
    pub fn content(cwd: &Path, sub: &[&str]) -> Cmd {
        let mut cmd = Cmd::new(Kind::Local, cwd)
            .arg(format!("--attr-source={EMPTY_TREE}"))
            .args(sub)
            .args([
                "--no-renames",
                "--no-color",
                "--no-ext-diff",
                "--no-textconv",
            ]);
        cmd.content = true;
        cmd
    }

    /// 連外的指令；`control` 是控制程式那份（例外見檔頭）。
    pub fn remote(control: &Path) -> Cmd {
        Cmd::new(Kind::Remote, control)
    }

    /// 假 GitHub 在假遠端上的指令（只准 `FAKE_REMOTE` 裡的子指令）；`remote` 是那個光禿 repo。
    pub fn fake_remote(remote: &Path) -> Cmd {
        Cmd::new(Kind::FakeRemote, remote)
    }

    /// 讀使用者 repo 的指令（只准 `USER_READS` 裡的子指令）。
    pub fn user(repo: &Path) -> Cmd {
        Cmd::new(Kind::User, repo)
    }

    /// 合併後把使用者那份往前更新（`local_repo/update.rs`）：只准 `FOLLOW` 裡的子指令，`merge` 後面一定要接 `--ff-only`。
    pub fn follow(repo: &Path) -> Cmd {
        Cmd::new(Kind::Follow, repo)
    }
}

impl Cmd {
    fn new(kind: Kind, cwd: &Path) -> Cmd {
        Cmd {
            kind,
            literal: kind == Kind::Local,
            cwd: cwd.to_path_buf(),
            args: Vec::new(),
            env: Vec::new(),
            input: None,
            limit: None,
            content: false,
        }
    }

    pub fn arg(mut self, a: impl AsRef<OsStr>) -> Cmd {
        self.args.push(a.as_ref().to_os_string());
        self
    }

    pub fn args<I, S>(mut self, args: I) -> Cmd
    where
        I: IntoIterator<Item = S>,
        S: AsRef<OsStr>,
    {
        for a in args {
            self.args.push(a.as_ref().to_os_string());
        }
        self
    }

    /// 用控制程式那份的 git 資料、看另一個資料夾的檔（`--git-dir`、`--work-tree`），另用一份暫存的清單檔（`GIT_INDEX_FILE`），
    /// 不動控制程式那份自己的清單。要放在子指令之前叫。
    pub fn over(mut self, git_dir: &Path, work_tree: &Path, index: &Path) -> Cmd {
        let mut g = OsString::from("--git-dir=");
        g.push(git_dir);
        let mut w = OsString::from("--work-tree=");
        w.push(work_tree);
        self.args.insert(0, w);
        self.args.insert(0, g);
        self.env
            .push(("GIT_INDEX_FILE".into(), index.as_os_str().to_os_string()));
        self
    }

    /// 路徑清單從標準輸入送（NUL 分開、照字面），加在指令最後。
    pub fn paths(mut self, paths: &[Vec<u8>]) -> Cmd {
        self.args.push("--pathspec-from-file=-".into());
        self.args.push("--pathspec-file-nul".into());
        let mut input = Vec::new();
        for p in paths {
            input.extend_from_slice(p);
            input.push(0);
        }
        self.input = Some(input);
        self
    }

    /// 這個指令收的是檔名、不是路徑規則（`check-ignore`）：不帶 `--literal-pathspecs`（帶了 git 會拒絕）。
    /// 檔名本來就照字面讀，`[`、`*` 不會被當成萬用字元。
    pub fn names(mut self) -> Cmd {
        self.literal = false;
        self
    }

    /// 最多等這麼久，超過就砍掉，結束碼回 `STUCK`。給 `workspace::read_ref_soon` 這種單獨一個指令用；
    /// 一串指令共用一個截止時間的用 `until`。
    pub fn within(mut self, limit: Duration) -> Cmd {
        self.limit = Some(limit);
        self
    }

    /// 存提交的人：使用者 repo（`repo`）讀得到的姓名信箱。讀不到（repo 搬走了）就用這份設定檔裡的，開資料夾時存過一次。
    pub fn signed_as(mut self, repo: &Path) -> Cmd {
        if let (Some(name), Some(email)) = (
            user_config(repo, "user.name"),
            user_config(repo, "user.email"),
        ) {
            for who in ["AUTHOR", "COMMITTER"] {
                self.env
                    .push((format!("GIT_{who}_NAME").into(), name.clone().into()));
                self.env
                    .push((format!("GIT_{who}_EMAIL").into(), email.clone().into()));
            }
        }
        self
    }

    /// 送進標準輸入的內容。
    pub fn input(mut self, bytes: Vec<u8>) -> Cmd {
        self.input = Some(bytes);
        self
    }

    /// 跑，結束碼不是 0 也回 `Ok`（呼叫的一方自己看）。起不來回錯。連外的失敗照檔頭重試。
    pub fn output(self) -> Result<Out, String> {
        // `--` 後面的是路徑，專案可以有叫 `origin/` 的資料夾；`-B` 後面的是要切去的分支名，主分支可以叫 `origin/…`。
        // 範圍（`A..B`、`^A`）拆開看。
        let to = self.args.iter().position(|a| a == "-B").map(|i| i + 1);
        if self.kind == Kind::Local
            && let Some(a) = (self.args.iter().enumerate())
                .filter(|(i, _)| Some(*i) != to)
                .map(|(_, a)| a)
                .take_while(|a| *a != "--")
                .filter_map(|a| a.to_str())
                .find(|a| {
                    a.split("..")
                        .any(|p| p.trim_start_matches(['.', '^']).starts_with("origin/"))
                })
        {
            return Err(format!(
                "{a} 會先認到同名的標籤或分支，主分支要寫完整的名字（workspace::main_ref）"
            ));
        }
        // 會列內容或數行數的比對只准走 `Git::content`。這道只防照平常寫法多寫一處：只認 `diff`、`show`、`diff-tree`，
        // 前面帶 `-c`、`-C` 或 `--raw` 配 `-p` 的不認（沒有人這樣寫）。也沒擋 `log -p`、`format-patch`（`log` 有好幾處讀提交說明）。
        // `diff --quiet` 也一起擋：現在 `Git::local` 沒有人這樣用，要用時再放行。
        if self.kind == Kind::Local && !self.content {
            let texts: Vec<&str> = self.args.iter().filter_map(|a| a.to_str()).collect();
            let sub = texts.iter().find(|a| !a.starts_with("--"));
            let sub = sub.copied().unwrap_or("");
            let names = ["--name-only", "--name-status", "--raw"];
            if ["diff", "show", "diff-tree"].contains(&sub)
                && !texts.iter().any(|a| names.contains(a))
            {
                return Err(format!(
                    "git {sub} 會列內容或數行數，改走 Git::content：直接下會被 repo 的 .gitattributes 藏住"
                ));
            }
        }
        if matches!(self.kind, Kind::User | Kind::Follow) {
            let first = self.args.first().and_then(|a| a.to_str()).unwrap_or("");
            if self.kind == Kind::User && !USER_READS.contains(&first) {
                return Err(format!("讀使用者 repo 只准 {USER_READS:?}，這次是 {first}"));
            }
            if self.kind == Kind::Follow {
                let second = self.args.get(1).and_then(|a| a.to_str());
                let fits = match first {
                    "merge" => second == Some("--ff-only"),
                    "worktree" => second == Some("list"),
                    "cat-file" => second == Some("--filters"),
                    _ => FOLLOW.contains(&first),
                };
                if !fits {
                    let second = second.unwrap_or("");
                    return Err(format!(
                        "更新使用者 repo 只准 {FOLLOW:?}（merge 後面接 --ff-only、worktree 後面接 list、cat-file 後面接 --filters），這次是 {first} {second}"
                    ));
                }
            }
            if first == "config"
                && !matches!(
                    self.args.get(1).and_then(|a| a.to_str()),
                    Some("--get" | "--get-all")
                )
            {
                return Err("讀使用者 repo 的設定只准 config --get 或 --get-all".to_string());
            }
            // 帶兩個參數的 symbolic-ref 會改 ref：只准「-q --short <ref>」這種讀法。
            let rest: Vec<&str> = self.args[1..].iter().filter_map(|a| a.to_str()).collect();
            if first == "symbolic-ref" && (rest.len() != 3 || rest[..2] != ["-q", "--short"]) {
                return Err("讀使用者 repo 的 symbolic-ref 只准 -q --short <ref>".to_string());
            }
        }
        if self.kind == Kind::FakeRemote {
            let first = self.args.first().and_then(|a| a.to_str()).unwrap_or("");
            if !FAKE_REMOTE.contains(&first) {
                return Err(format!("假遠端只准 {FAKE_REMOTE:?}，這次是 {first}"));
            }
        }
        let mut waits = RETRY_WAITS.iter();
        loop {
            let out = self.once()?;
            if out.code != GIT_FATAL || self.kind != Kind::Remote {
                return Ok(out);
            }
            match waits.next() {
                Some(w) => std::thread::sleep(*w),
                None => return Ok(out),
            }
        }
    }

    /// 跑，結束碼不是 0 回錯（附 git 的原文）。
    pub fn run(self) -> Result<Out, String> {
        let what = self.describe();
        let out = self.output()?;
        if out.code == 0 {
            Ok(out)
        } else {
            Err(format!(
                "git {what} 失敗（結束碼 {}）：{}",
                out.code,
                out.stderr.trim()
            ))
        }
    }

    fn describe(&self) -> String {
        let shown: Vec<String> = (self.args.iter())
            .filter(|a| !a.to_string_lossy().starts_with("--git-dir="))
            .filter(|a| !a.to_string_lossy().starts_with("--work-tree="))
            .filter(|a| !a.to_string_lossy().starts_with("--attr-source="))
            .take(3)
            .map(|a| a.to_string_lossy().into_owned())
            .collect();
        shown.join(" ")
    }

    fn once(&self) -> Result<Out, String> {
        let mut cmd = Command::new("git");
        cmd.current_dir(&self.cwd);
        // 先拿掉環境裡所有 GIT_ 開頭的（外面設的 GIT_DIR、GIT_INDEX_FILE 會讓指令跑到別的 repo），再加這一次要的。
        for (k, _) in std::env::vars_os() {
            if k.to_string_lossy().starts_with("GIT_") {
                cmd.env_remove(&k);
            }
        }
        cmd.env("LC_ALL", "C").env("GIT_TERMINAL_PROMPT", "0");
        let config = match self.kind {
            Kind::Local => {
                // 專案的測試在控制程式那份下 `git replace`，列出來的內容就不是真的要推的那份：不理會替換。
                cmd.env("GIT_CONFIG_GLOBAL", "/dev/null")
                    .env("GIT_CONFIG_NOSYSTEM", "1")
                    .env("GIT_NO_REPLACE_OBJECTS", "1")
                    .env("GIT_GRAFT_FILE", "/dev/null");
                LOCAL_CONFIG
            }
            Kind::Remote => {
                cmd.env("GIT_GRAFT_FILE", "/dev/null");
                REMOTE_CONFIG
            }
            Kind::FakeRemote => {
                cmd.env("GIT_CONFIG_GLOBAL", "/dev/null")
                    .env("GIT_CONFIG_NOSYSTEM", "1")
                    .env("GIT_AUTHOR_NAME", "fake-github")
                    .env("GIT_AUTHOR_EMAIL", "fake-github@example.invalid")
                    .env("GIT_COMMITTER_NAME", "fake-github")
                    .env("GIT_COMMITTER_EMAIL", "fake-github@example.invalid");
                LOCAL_CONFIG
            }
            Kind::User => &["core.hooksPath=/dev/null", "core.fsmonitor=false"][..],
            Kind::Follow => {
                cmd.env("GIT_OPTIONAL_LOCKS", "0");
                FOLLOW_CONFIG
            }
        };
        for c in config {
            cmd.arg("-c").arg(c);
        }
        // 夾了 NUL 的程式檔也要列得出內容（`NOT_TEXT`）。規則檔放在專案外、每次新開：專案的測試沒辦法事先偽造。
        // 路徑要是絕對的：git 找不到這個檔不報錯，當成沒有規則。`rules` 活到跑完才刪。
        let rules = self
            .content
            .then(|| Scratch::new("git-rules"))
            .transpose()?;
        if let Some(dir) = &rules {
            let file = std::path::absolute(dir.path().join("attributes"))
                .map_err(|e| format!("算不出給 git 的規則放哪：{e}"))?;
            std::fs::write(&file, text_rules()).map_err(|e| format!("寫不了給 git 的規則：{e}"))?;
            let mut set = OsString::from("core.attributesFile=");
            set.push(&file);
            cmd.arg("-c").arg(set);
        }
        // 本機的一律照字面讀路徑：檔名裡的 `[`、`*`、開頭的 `:` 都當普通字。
        if self.literal {
            cmd.arg("--literal-pathspecs");
        }
        cmd.args(&self.args);
        for (k, v) in &self.env {
            cmd.env(k, v);
        }
        cmd.stderr(Stdio::piped());
        // 換你的檔案時另開一組：在終端機跑 `foreman run` 按 Ctrl-C，中斷會送給整組，git 跟著停就留下半套。
        if self.kind == Kind::Follow && self.args.first().is_some_and(|a| a == "merge") {
            cmd.process_group(0);
        }
        let left = UNTIL
            .get()
            .map(|t| t.saturating_duration_since(Instant::now()));
        let ran = match left {
            None => run_limited::run(cmd, self.input.clone(), self.limit),
            Some(Duration::ZERO) => Ok(Ran::TooLong {
                exited: None,
                stdout: None,
            }),
            Some(left) => {
                cmd.process_group(0);
                let limit = self.limit.map_or(left, |own| own.min(left));
                run_limited::run_with(cmd, self.input.clone(), Some(limit), kill_all, ())
            }
        };
        let out = match ran {
            Ok(Ran::Done(out)) => out,
            Ok(Ran::TooLong { .. }) => {
                // 截止時間到的不寫幾秒：剩幾秒每次都不同。
                let own = self.limit.filter(|own| left.is_none_or(|left| *own < left));
                let how = own.map_or("時間到了沒回".to_string(), |own| {
                    format!("超過 {} 秒沒回", own.as_secs())
                });
                return Ok(Out {
                    code: STUCK,
                    stdout: Vec::new(),
                    stderr: format!("git {} {how}", self.describe()),
                });
            }
            Err(e) => return Err(format!("叫不起 git（{}）：{e}", self.describe())),
        };
        Ok(Out {
            code: out.status.code().unwrap_or(-1),
            stdout: out.stdout,
            stderr: String::from_utf8_lossy(&out.stderr).into_owned(),
        })
    }
}

/// 刪控制程式那份 `.git` 底下留下的 `*.lock`（見檔頭）。`objects/` 不看：git 不在那裡放鎖檔，而且檔最多。
/// 只收控制程式那份：路徑最後一段要是 `.git`，不會去刪使用者 repo 的。
pub fn clear_locks(git_dir: &Path) -> Result<u32, String> {
    if git_dir.file_name() != Some(OsStr::new(".git")) {
        return Err(format!("只清控制程式那份的 .git：{}", git_dir.display()));
    }
    let mut removed = 0;
    let mut todo = vec![git_dir.to_path_buf()];
    while let Some(dir) = todo.pop() {
        let entries = match std::fs::read_dir(&dir) {
            Ok(e) => e,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => continue,
            Err(e) => return Err(format!("讀不了 {}：{e}", dir.display())),
        };
        for entry in entries {
            let entry = entry.map_err(|e| format!("讀不了 {}：{e}", dir.display()))?;
            let path = entry.path();
            let kind = entry
                .file_type()
                .map_err(|e| format!("看不到 {} 是什麼：{e}", path.display()))?;
            if kind.is_dir() {
                if entry.file_name() != "objects" {
                    todo.push(path);
                }
            } else if path.extension() == Some(OsStr::new("lock")) {
                std::fs::remove_file(&path)
                    .map_err(|e| format!("鎖檔 {} 刪不掉：{e}", path.display()))?;
                removed += 1;
            }
        }
    }
    Ok(removed)
}
