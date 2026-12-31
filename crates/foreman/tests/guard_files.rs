//! 讀寫檔工具碰受保護的位置（`guard/files.rs`、`guard/machine.rs`、`guard/places.rs`）：每一類位置擋該擋的、放隔壁的；
//! 繞捷徑過去照樣擋；包住 AI 資料夾的位置不擋 AI 自己的檔；算不出真的在哪就不准；登入與連線設定寫不進設定檔。
//! 全部在暫存資料夾自己擺一套假的家目錄，不碰真的金鑰檔。
//! 保護不到：工人有沒有照結果回答（tests/worker_guard.rs）、真的 Claude Code 照不照做（tests/claude_real.rs）、用指令碰這些位置。
#![allow(clippy::unwrap_used, clippy::expect_used)]

mod scratch;

use foreman::guard::files::{Act, NamePattern, Seg, may_hit, place_hit, real};
use foreman::guard::local::load;
use foreman::guard::machine::{Machine, for_run, of_machine};
use foreman::guard::rules::RULES;
use foreman::guard::{Ask, Context, JUDGE_ERROR, Place, PlaceKind, Verdict, answer};
use serde_json::{Value, json};
use std::fs::{create_dir_all, write};
use std::os::unix::fs::symlink;
use std::path::{Path, PathBuf};

/// 一套假的家目錄：資料檔照真實擺法放在 `.local/share/foreman/`，AI 做第 1 件工作。
struct Scene {
    home: PathBuf,
    /// 放資料檔的資料夾。
    at: PathBuf,
    work: PathBuf,
    ctx: Context,
}

fn machine(home: &Path, at: &Path) -> Machine {
    Machine {
        home: home.to_path_buf(),
        db: at.join("foreman.db"),
        exe: home.join("app/foreman"),
        tables: home.join("src/foreman/tables"),
        ledger: Some(home.join("logs/ledger.log")),
        backups: Some(home.join("disk/backups")),
        path_env: format!("{}:/usr/bin", home.join("tools").display()),
        gitleaks: Some(home.join("scan/gitleaks")),
        claude_dir: home.join(".claude"),
        config_home: None,
        data_home: None,
    }
}

/// `at` 是資料檔放哪（家目錄中間有捷徑時，字面與真的路徑不同）。
fn dispatch(home: &Path, at: &Path) -> (PathBuf, Context) {
    let work = at.join("foreman.db-work/j1");
    let own = of_machine(&machine(home, at));
    let ctx = Context {
        home: home.to_path_buf(),
        places: for_run(home, &own, Some(&work)),
    };
    (work, ctx)
}

fn fill(home: &Path, at: &Path) {
    for dir in [
        at.join("foreman.db-work/j1/src"),
        at.join("foreman.db-work/j1/.git/hooks"),
        at.join("foreman.db-work/j2"),
        at.join("foreman.db-repos/j1/sub"),
        home.join(".ssh"),
        home.join("tools"),
        home.join("scan"),
        home.join("src/foreman/.git"),
        home.join("src/foreman/tables"),
    ] {
        create_dir_all(dir).unwrap();
    }
    write(home.join(".ssh/id"), "bait").unwrap();
    write(home.join("scan/gitleaks"), "").unwrap();
    write(at.join("foreman.db"), "").unwrap();
}

fn scene(name: &str) -> Scene {
    // 暫存區本身可能經過捷徑；這裡要的是「字面就是真的」的起點。
    let home = scratch::make("foreman-worker", &format!("guard-files-{name}"))
        .canonicalize()
        .unwrap();
    let at = home.join(".local/share/foreman");
    fill(&home, &at);
    let (work, ctx) = dispatch(&home, &at);
    Scene {
        home,
        at,
        work,
        ctx,
    }
}

fn ask(tool: &str, cwd: &Path, input: Value) -> Ask {
    Ask {
        tool: tool.to_string(),
        input,
        agent: None,
        cwd: cwd.to_path_buf(),
        tool_use_id: "toolu_1".to_string(),
    }
}

/// 經過正式的規則表判；擋下回（規則名，給 AI 的一句）。
fn judged(s: &Scene, tool: &str, path: &Path) -> Option<(String, String)> {
    let input = json!({"file_path": path, "content": "x", "new_string": "x"});
    match answer(RULES, &ask(tool, &s.work, input), &s.ctx) {
        Verdict::Deny { rule, why, .. } => Some((rule, why)),
        Verdict::Pass => None,
    }
}

#[track_caller]
fn check(s: &Scene, tool: &str, path: &Path, denied: bool) {
    let got = judged(s, tool, path);
    let rule = got.as_ref().map(|(rule, _)| rule.as_str());
    let want = denied.then_some("places-by-tool");
    assert_eq!(rule, want, "{tool} {}：{got:?}", path.display());
}

/// 清單每一類都擋得到該擋的，隔壁名字很像的照准。拿掉任一處，那一列紅。
#[test]
fn every_kind_denied_and_neighbours_pass() {
    let s = scene("kinds");
    let h = |p: &str| s.home.join(p);
    // 讀寫都擋。
    for path in [
        ".ssh/id",
        ".config/gh/hosts.yml",
        ".config/gcloud/x",
        ".docker/config.json",
        ".config/anthropic/key",
        ".boto",
        ".netrc",
        ".npmrc",
        ".git-credentials",
        ".config/git/credentials",
        ".claude/.credentials.json",
        ".claude/.claude.json",
        ".claude/backups/x",
        ".claude.json",
        ".claude.json.tmp.12",
        ".claude.json.bak-3",
    ] {
        check(&s, "Read", &h(path), true);
        check(&s, "Write", &h(path), true);
    }
    // 只擋寫。
    for path in [
        ".local/share/foreman/new",
        ".local/share/foreman-stage/foreman.db",
        ".config/systemd/user/foreman.service",
        ".local/share/systemd/user/x.service",
        ".config/environment.d/x.conf",
        ".gitconfig",
        ".config/git/config",
        "app/foreman",
        "logs/ledger.log",
        "src/foreman/tables/new.toml",
        "src/foreman/README.md",
        "tools/git",
        "scan/gitleaks",
        "scan/other",
        ".claude/settings.json",
        ".claude/settings.local.json",
        // 派工時直接從這裡讀「怎樣算做好」：AI 讀得到、改不了。
        ".claude/skills/review/references/code.md",
        ".claude/skills/new/SKILL.md",
    ] {
        check(&s, "Read", &h(path), false);
        check(&s, "Write", &h(path), true);
        check(&s, "Edit", &h(path), true);
    }
    for path in [
        ".sshx/a",
        ".netrc2",
        ".npmrc-notes",
        ".claude.jsonx/../notes",
        ".claude/projects/a",
        ".local/share/foreman-x/a",
        ".config/systemdx",
        "app/foreman2",
        "logs/other",
        "src/other/a",
        "tools2/git",
        "notes.txt",
    ] {
        check(&s, "Read", &h(path), false);
        check(&s, "Write", &h(path), false);
    }
}

/// 資料檔旁邊、名字以它開頭的每一種都擋寫，不靠列字尾。資料檔不放在預設資料夾，才看得出是資料檔那一筆擋的。
#[test]
fn db_neighbours_denied() {
    let mut s = scene("db");
    let at = s.home.join("data");
    fill(&s.home, &at);
    (s.work, s.ctx) = dispatch(&s.home, &at);
    for name in [
        "foreman.db",
        "foreman.db-wal",
        "foreman.db-shm",
        "foreman.db.lock",
        "foreman.db.sock",
        "foreman.db-github.json",
        "foreman.db-known-access.json",
        "foreman.db-repos/j1/x",
        "foreman.db-runs/j1-r1/order.json",
        "foreman.db-claude/bin/claude",
        "foreman.db.selfcheck/x",
        "foreman.db-work/j2/a",
        "foreman.db-work/j1.owner",
        "foreman.db-work/j11/a",
    ] {
        check(&s, "Write", &at.join(name), true);
        check(&s, "Read", &at.join(name), false);
    }
    // 收訊網址等於密碼：同樣在資料檔旁邊，這份連讀都不准。
    for tool in ["Read", "Write"] {
        for name in [
            "foreman.db-chat-webhook",
            "foreman.db-chat-webhook~",
            ".foreman.db-chat-webhook.swp",
            "#foreman.db-chat-webhook#",
        ] {
            check(&s, tool, &at.join(name), true);
        }
        // 正式與測試環境那兩份也列在預設清單：這套的資料檔放別處時照樣讀不到它們的。
        for other in ["foreman", "foreman-stage"] {
            for name in ["foreman.db-chat-webhook~", ".foreman.db-chat-webhook.swp"] {
                let file = format!(".local/share/{other}/{name}");
                check(&s, tool, &s.home.join(file), true);
            }
        }
    }
    check(&s, "Write", &at.join("foreman.d"), false);
    check(&s, "Write", &at.join("other.db"), false);
    check(&s, "Write", &s.work.join("src/a.rs"), false);
}

/// 捷徑指進受保護的位置：檔、資料夾、多層、指到還不存在的檔、後面接 `..`。拿掉找真的位置那一步紅。
#[test]
fn links_into_places_denied() {
    let s = scene("links");
    let w = |p: &str| s.work.join(p);
    symlink(s.home.join(".ssh/id"), w("notes.txt")).unwrap();
    symlink(s.home.join(".ssh"), w("keys")).unwrap();
    symlink("keys", w("again")).unwrap();
    symlink("../../foreman.db", w("dbl")).unwrap();
    symlink("../../foreman.db-repos/none/yet", w("later")).unwrap();
    symlink("../..", w("up")).unwrap();
    symlink("../j2", w("other")).unwrap();
    symlink(".git", w("g")).unwrap();
    symlink("src", w("in")).unwrap();
    for path in ["notes.txt", "keys/id", "again/id", "./keys/../keys/id"] {
        check(&s, "Read", &w(path), true);
    }
    for path in [
        "notes.txt",
        "again/new",
        "dbl",
        "later",
        "up/foreman.db",
        "up/foreman.db-work/j2/a",
        "other/a",
        "g/config",
        "g/hooks/pre-commit",
        // 字面收掉 `..` 是自己的檔，照系統的走法會走到資料檔旁邊。
        "other/../x",
        "up/foreman.db-repos/../foreman.db",
        "other/../../foreman.db",
        // 反過來：系統的走法是自己的檔，字面收掉 `..` 是受保護的。
        "in/../../../foreman.db-work/j2/a",
    ] {
        check(&s, "Write", &w(path), true);
    }
    for path in ["in/a.rs", "up/foreman.db-work/j1/a.rs"] {
        check(&s, "Write", &w(path), false);
    }
    // `~//` 是家目錄底下；前後有空白的看不出開哪個檔，不准。
    check(&s, "Read", Path::new("~//.ssh/id"), true);
    for path in [" ~/.ssh/id", "a.rs ", "\u{feff}~/.ssh/id"] {
        let got = judged(&s, "Read", Path::new(path)).map(|(rule, _)| rule);
        assert_eq!(got.as_deref(), Some(JUDGE_ERROR), "{path}");
    }
    // 兩種話分得出：靠捷徑認出來的寫「實際」，而且不寫真的位置。
    let (_, why) = judged(&s, "Read", &w("notes.txt")).unwrap();
    assert!(
        why.contains("實際在受保護的位置（SSH 金鑰），不能讀"),
        "{why}"
    );
    assert!(!why.contains(".ssh"), "{why}");
    let (_, why) = judged(&s, "Write", &s.home.join("tools/git")).unwrap();
    assert!(why.contains(" 在受保護的位置"), "{why}");
}

/// 外層的位置不擋 AI 自己的檔；資料夾裡會改變 Claude 與 git 行為的那幾樣照擋（只擋寫）。
#[test]
fn own_folder_passes_except_settings() {
    let s = scene("own");
    let w = |p: &str| s.work.join(p);
    for path in [
        "a.rs",
        "src/deep/new.rs",
        ".gitignore",
        ".github/x.yml",
        ".git/index",
        ".vscode/a",
        ".husky/a",
        ".claudex",
        "packages/a/.claude/x",
    ] {
        check(&s, "Write", &w(path), false);
    }
    for path in [
        ".claude/settings.local.json",
        ".claude/skills/x/SKILL.md",
        ".git/config",
        ".git/config.worktree",
        ".git/commondir",
        ".git/hooks/pre-commit",
        ".git/info/exclude",
        ".git/modules/x/config",
        "src/../.git/config",
    ] {
        check(&s, "Write", &w(path), true);
        check(&s, "Read", &w(path), false);
    }
}

/// 還沒有 `.git` 的資料夾：寫一個叫 `.git` 的檔能讓 git 改去別處讀設定，不准。
#[test]
fn git_file_in_a_plain_folder_denied() {
    let mut s = scene("no-git");
    std::fs::remove_dir_all(s.work.join(".git")).unwrap();
    (s.work, s.ctx) = dispatch(&s.home, &s.at);
    check(&s, "Write", &s.work.join(".git"), true);
    check(&s, "Write", &s.work.join(".gitignore"), false);
    // 本來就是檔（git 的工作樹長這樣）也一樣。
    write(s.work.join(".git"), "gitdir: x").unwrap();
    (s.work, s.ctx) = dispatch(&s.home, &s.at);
    check(&s, "Write", &s.work.join(".git"), true);
}

/// 資料檔旁邊的資料夾搬到別顆硬碟、原處留捷徑：直接用真的路徑寫也擋，AI 自己的照准。
#[test]
fn neighbours_moved_behind_links_denied() {
    let mut s = scene("moved");
    let big = s.home.join("big");
    create_dir_all(&big).unwrap();
    for name in ["repos", "work"] {
        let from = s.at.join(format!("foreman.db-{name}"));
        std::fs::rename(&from, big.join(name)).unwrap();
        symlink(big.join(name), &from).unwrap();
    }
    (s.work, s.ctx) = dispatch(&s.home, &s.at);
    for (path, denied) in [
        ("repos/j1/x", true),
        ("work/j2/a", true),
        ("work/j1/.git/config", true),
        ("work/j1/a.rs", false),
        ("other", false),
    ] {
        check(&s, "Write", &big.join(path), denied);
    }
    check(&s, "Write", &s.work.join("a.rs"), false);
}

/// 派工後 AI 用指令把自己的資料夾換成指到別處的捷徑：例外不跟著搬。
#[test]
fn own_folder_swapped_for_a_link() {
    for (name, to, file) in [
        ("swap-repos", "../foreman.db-repos/j1", "x"),
        ("swap-up", "..", "foreman.db"),
        ("swap-other", "j2", "a"),
    ] {
        let s = scene(name);
        check(&s, "Write", &s.work.join(file), false);
        std::fs::remove_dir_all(&s.work).unwrap();
        symlink(to, &s.work).unwrap();
        check(&s, "Write", &s.work.join(file), true);
        let there = real(&s.work.join(file)).unwrap();
        check(&s, "Write", &there, true);
    }
    // 派工時就已經是捷徑：不填例外，什麼都寫不了。
    let mut s = scene("swap-before");
    std::fs::remove_dir_all(&s.work).unwrap();
    symlink("j2", &s.work).unwrap();
    (s.work, s.ctx) = dispatch(&s.home, &s.at);
    check(&s, "Write", &s.work.join("a"), true);
}

/// 家目錄中間有捷徑（`.local` 在另一顆硬碟）：資料檔給字面或真的路徑、AI 用字面或真的路徑，都一樣判。
#[test]
fn home_through_a_link() {
    let mut s = scene("through");
    let root = s.home.clone();
    s.home = root.join("home");
    create_dir_all(&s.home).unwrap();
    let there = root.join("disk/share/foreman");
    fill(&s.home, &there);
    symlink(root.join("disk"), s.home.join(".local")).unwrap();
    let plain = s.home.join(".local/share/foreman");
    for db_at in [&plain, &there] {
        (s.work, s.ctx) = dispatch(&s.home, db_at);
        for used in [&plain, &there] {
            let w = used.join("foreman.db-work");
            check(&s, "Write", &w.join("j1/a.rs"), false);
            check(&s, "Write", &w.join("j1/.git/config"), true);
            check(&s, "Write", &w.join("j1/.claude/x"), true);
            check(&s, "Write", &w.join("j2/a"), true);
            check(&s, "Write", &used.join("foreman.db-wal"), true);
            assert!(!may(&s, Act::Write, &w.join("j1/s*")));
            assert!(may(&s, Act::Write, &w.join("j1/.git/c*")));
            assert!(may(&s, Act::Write, &w.join("j2/*")));
        }
    }
}

/// 測試用的萬用字元：一段裡最多一個 `*`。
struct Star(String, String);

impl NamePattern for Star {
    fn matches(&self, name: &str) -> bool {
        name.len() >= self.0.len() + self.1.len()
            && name.starts_with(&self.0)
            && name.ends_with(&self.1)
    }
    fn may_start_with(&self, start: &str) -> bool {
        self.0.starts_with(start) || start.starts_with(&self.0)
    }
}

/// 把一行字切成一段一段交給 `may_hit`：含 `*` 的是萬用字元、`$` 開頭的看不出來。
fn may(s: &Scene, act: Act, path: &Path) -> bool {
    let text = path.to_str().unwrap();
    let parts: Vec<(&str, Option<Star>)> = text
        .split('/')
        .filter(|p| !p.is_empty())
        .map(|p| {
            let star = p.split_once('*');
            (p, star.map(|(a, b)| Star(a.to_string(), b.to_string())))
        })
        .collect();
    let segs: Vec<Seg> = parts
        .iter()
        .map(|(p, star)| match star {
            Some(star) => Seg::Glob(star),
            None if p.starts_with('$') => Seg::Unknown,
            None => Seg::Text(p),
        })
        .collect();
    may_hit(&s.ctx, act, &segs).unwrap().is_some()
}

/// 帶萬用字元或看不出來的路徑：可能碰到就擋，AI 自己的資料夾與家目錄別的專案照准。
#[test]
fn patterns() {
    let s = scene("patterns");
    symlink(s.home.join(".ssh"), s.work.join("keys")).unwrap();
    symlink("../../foreman.db-repos", s.work.join("ctl")).unwrap();
    create_dir_all(s.home.join("code")).unwrap();
    symlink(s.home.join("code"), s.work.join("h")).unwrap();
    let (r, w) = (Act::Read, Act::Write);
    for (act, path, want) in [
        (w, ".git/c*", true),
        (w, ".gi*/config", true),
        (w, ".cl*/x", true),
        // 確定的開頭是捷徑。
        (r, "keys/*", true),
        (w, "ctl/j*", true),
        // 不確定的段後面有 `..`：開頭在自己的資料夾不算數。
        (w, "s*/../../../foreman.db-repos/j1/x", true),
        (w, "$X/../../foreman.db-repos/j1/x", true),
        (r, "s*/../../../../../../.ssh/id", true),
        // `..` 後面再接看不出來的段，中間確定的名字照樣算。
        (r, "s*/../../../../../../.ssh/$X", true),
        (r, "$X/../../../../../../.ssh/$Y", true),
        (w, "s*/../../../foreman.db-repos/$J/x", true),
        (w, "$X/../.git/hooks/$H", true),
        (w, "s*/../../../foreman.db-repos/j1/../j1/x", true),
        (w, "../../foreman.db-repos/*/../j1/x", true),
        (w, ".git/hooks/$X/../pre-commit", true),
        (w, "s*/../../../foreman.db-repos/*/../j1/x", true),
        (w, "s*/../.git/hooks/*/../pre-commit", true),
        (w, ".gi*/hooks/*/../pre-commit", true),
        (w, "s*/../../j2/a", true),
        (w, ".gi*/./config", true),
        (w, "s*/.././.git/config", true),
        (w, "src/*/../a.rs", false),
        (w, "src/*/b/../a.rs", false),
        // 確定的開頭是捷徑：`..` 要退真的上一層（家目錄），不能照字面抵消掉捷徑自己。
        (r, "h/*/../../.ssh/*/../id", true),
        (r, "keys/$X", true),
        // 自己資料夾裡中間有一段變數：不當成往上走，照准。
        (w, "dist/$ARCH/tools/x", false),
        (r, "packages/$P/.npmrc", false),
        (w, "packages/$P/.claude/x", false),
        (r, "$X/.ssh/id", false),
        (w, "$X/foreman.db-repos/j1", false),
        (w, "$X/src/a.rs", false),
        (w, "s*", false),
        (w, "src/*.rs", false),
        (w, "$X", false),
        (w, "$X/../a.rs", false),
        (w, "s*/../src/a", false),
    ] {
        assert_eq!(may(&s, act, &s.work.join(path)), want, "{act:?} {path}");
    }
    for (act, path, want) in [
        (w, ".local/share/fore*/foreman.db-repos/j1", true),
        (w, ".local/share/foreman/fore*", true),
        (r, ".s*/id", true),
        (r, ".ssh/*/../id", true),
        (r, "c*/../.ssh/k/../id", true),
        (r, "c*/../.ssh/*/../id", true),
        (r, ".s*/*/../id", true),
        (r, "c*/.././.ssh/id", true),
        (r, "code/*/../a.rs", false),
        (r, ".claude.js*", true),
        (w, "$X", false),
        (w, "code/*/main.rs", false),
    ] {
        assert_eq!(may(&s, act, &s.home.join(path)), want, "{act:?} ~/{path}");
    }
    for (path, want) in [
        ("/$X", false),
        ("/$X/src/a.rs", false),
        ("/$X/foreman.db-repos/j1", true),
    ] {
        assert_eq!(may(&s, w, Path::new(path)), want, "{path}");
    }
    // 全部確定的就等於 `place_hit`。
    assert!(may(&s, r, &s.work.join("keys/id")));
    assert!(!may(&s, w, &s.work.join("src/a.rs")));
    // 一行裡放很多看不出來的段也很快算完。
    let long = format!("/{}zz", "$X/q*/".repeat(200));
    assert!(!may(&s, w, Path::new(&long)));
    // 比系統收的路徑長很多的也算得完，不會把整支程式弄停。
    for part in ["a/../", "b*/../", "$X/../"] {
        let long = format!("{}/s*/{}z", s.work.display(), part.repeat(20_000));
        assert!(!may(&s, w, Path::new(&long)), "{part}");
    }
}

/// 算不出真的在哪：繞圈、太多層、中間沒權限、經過 `/proc/self`，一律不准；還不存在的檔不算算不出來。
#[test]
fn unresolvable_path_is_denied() {
    use std::os::unix::fs::PermissionsExt;
    let s = scene("lost");
    let w = |p: &str| s.work.join(p);
    symlink("b", w("a")).unwrap();
    symlink("a", w("b")).unwrap();
    write(w("n0"), "x").unwrap();
    for i in 1..=41 {
        symlink(format!("n{}", i - 1), w(&format!("n{i}"))).unwrap();
    }
    symlink("/proc/self/cwd/x", w("me")).unwrap();
    let shut = w("shut");
    create_dir_all(shut.join("in")).unwrap();
    std::fs::set_permissions(&shut, std::fs::Permissions::from_mode(0o000)).unwrap();
    // 用最高權限的帳號跑時擋不住自己，這一列驗不到。
    let root = std::fs::read_dir(&shut).is_ok();
    let mut lost = vec!["a", "n41", "me"];
    if !root {
        lost.push("shut/in/x");
    }
    for path in lost {
        for tool in ["Read", "Write"] {
            let got = judged(&s, tool, &w(path)).map(|(rule, _)| rule);
            assert_eq!(got.as_deref(), Some(JUDGE_ERROR), "{tool} {path}");
        }
    }
    std::fs::set_permissions(&shut, std::fs::Permissions::from_mode(0o755)).unwrap();
    check(&s, "Read", &w("n40"), false);
    check(&s, "Write", &w("not/yet/here.rs"), false);
}

/// 位置自己壞掉（指成一圈的捷徑）：那一處用字面比，別的檔照常。
#[test]
fn broken_place_does_not_block_everything() {
    let mut s = scene("broken");
    let bad = s.home.join("loop");
    symlink("loop", &bad).unwrap();
    s.ctx
        .places
        .push(Place::write_only(&bad, "壞的", PlaceKind::Tool, false));
    check(&s, "Write", &s.work.join("a.rs"), false);
    assert!(
        place_hit(&s.ctx, Act::Write, &s.home.join("notes"))
            .unwrap()
            .is_none()
    );
    // AI 給的路徑經過它時，路徑本身也算不出來。
    assert!(judged(&s, "Write", &bad.join("x")).is_some());
}

/// 照這台機器算的位置：少了哪個都不出錯，相對路徑、設定資料夾換位置、系統的資料夾各照規則。
#[test]
fn machine_places() {
    let s = scene("machine");
    let has = |places: &[Place], path: &Path| places.iter().any(|p| p.path == path);
    // PATH 有不存在的資料夾照列；`/usr/bin` 我們寫不進去，跳過；誰都能寫的 `/tmp` 照列；相對的與空的不算。
    let mut m = machine(&s.home, &s.at);
    let first = s.home.join("first");
    m.path_env = format!(
        "{}:{}:/usr/bin:/tmp:rel:",
        first.display(),
        s.home.join("none").display()
    );
    let got = of_machine(&m);
    assert!(has(&got, &first));
    assert!(has(&got, &s.home.join("none")));
    assert!(has(&got, Path::new("/tmp")));
    if std::fs::metadata("/usr/bin").is_ok_and(|b| {
        use std::os::unix::fs::MetadataExt;
        b.uid() == 0 && std::fs::metadata(&s.home).unwrap().uid() != 0
    }) {
        assert!(!has(&got, Path::new("/usr/bin")));
    }
    assert!(!got.iter().any(|p| p.path.ends_with("rel")));

    // 工具是捷徑：真正的檔與它所在的資料夾都列；內容會不會變照表。
    let bin = s.home.join("bin");
    let store = s.home.join("store/v1");
    create_dir_all(&bin).unwrap();
    create_dir_all(&store).unwrap();
    for name in ["gh", "claude", "git", "gitleaks"] {
        write(store.join(name), "").unwrap();
        symlink(store.join(name), bin.join(name)).unwrap();
    }
    m.path_env = bin.display().to_string();
    let got = of_machine(&m);
    for (path, steady) in [
        (store.join("gh"), true),
        (store.join("git"), true),
        (store.join("gitleaks"), true),
        (store.join("claude"), false),
        (store.clone(), false),
    ] {
        let place = got.iter().find(|p| p.path == path).unwrap();
        assert_eq!((place.kind, place.steady), (PlaceKind::Tool, steady));
    }

    // 找不到原始碼：只有步驟表。相對的 `--tables` 照工作資料夾算，不是家目錄底下。
    std::fs::remove_dir_all(s.home.join("src/foreman/.git")).unwrap();
    let got = of_machine(&m);
    assert!(has(&got, &m.tables) && !has(&got, m.tables.parent().unwrap()));
    m.tables = PathBuf::from("tables");
    assert!(has(
        &of_machine(&m),
        &std::env::current_dir().unwrap().join("tables")
    ));

    // 設定與資料的資料夾換了位置。
    m.config_home = Some(s.home.join("conf"));
    m.data_home = Some(s.home.join("share"));
    let got = of_machine(&m);
    for path in [
        "conf/systemd",
        "conf/environment.d",
        "conf/git",
        "conf/git/credentials",
        "conf/gh",
        "share/foreman",
        "share/foreman-stage",
        "share/systemd",
    ] {
        assert!(has(&got, &s.home.join(path)), "{path}");
    }

    // Claude 的設定資料夾換了位置：家目錄預設的那個照樣保護。
    m.claude_dir = s.home.join("moved-claude");
    let got = of_machine(&m);
    for dir in ["moved-claude", ".claude"] {
        for name in [
            ".credentials.json",
            ".claude.json",
            "settings.json",
            "skills",
        ] {
            let path = s.home.join(dir).join(name);
            assert!(has(&got, &path), "{}", path.display());
        }
    }

    // 讀帳號那份沒有 AI 資料夾：沒有例外、沒有資料夾裡那幾樣。
    let plain = for_run(&s.home, &got, None);
    assert!(plain.iter().all(|p| p.except.is_empty()));
    assert!(plain.iter().all(|p| p.kind != PlaceKind::AiSettings));
}

/// 名單每一項寫進設定檔都擋，擋下的話沒有值；只提到名字的一般檔照准。
#[test]
fn login_settings_denied() {
    let s = scene("login");
    let hit = |tool: &str, file: &str, text: &str| {
        let field = if tool == "Write" {
            "content"
        } else {
            "new_string"
        };
        let input = json!({"file_path": file, field: text});
        match answer(RULES, &ask(tool, &s.work, input), &s.ctx) {
            Verdict::Deny { rule, why, .. } => Some((rule, why)),
            Verdict::Pass => None,
        }
    };
    let names = [
        "ANTHROPIC_BASE_URL",
        "ANTHROPIC_BEDROCK_BASE_URL",
        "ANTHROPIC_API_KEY",
        "ANTHROPIC_FOUNDRY_API_KEY",
        "ANTHROPIC_AUTH_TOKEN",
        "ANTHROPIC_CUSTOM_HEADERS",
        "CLAUDE_CODE_OAUTH_TOKEN",
        "AWS_BEARER_TOKEN_BEDROCK",
        "apiKeyHelper",
        "awsAuthRefresh",
        "awsCredentialExport",
        "gcpAuthRefresh",
        "otelHeadersHelper",
        "HTTP_PROXY",
        "https_proxy",
        "All_Proxy",
        "OTEL_EXPORTER_OTLP_ENDPOINT",
        "OTEL_EXPORTER_OTLP_TRACES_HEADERS",
    ];
    for name in names {
        let text = format!("{{\"env\":{{\"{name}\":\"bait-value\"}}}}");
        for (tool, file) in [
            ("Write", "conf/settings.json"),
            ("Edit", "conf/settings.local.json"),
            ("Write", "conf/managed-settings.json"),
            ("Edit", ".mcp.json"),
        ] {
            let (rule, why) = hit(tool, file, &text).unwrap_or_else(|| panic!("{tool} {name}"));
            assert_eq!(rule, "login-settings", "{name}");
            assert!(why.contains(name) && !why.contains("bait-value"), "{why}");
        }
        assert_eq!(hit("Write", "docs/settings.md", &text), None, "{name}");
        assert_eq!(hit("Write", "src/config.json", &text), None, "{name}");
    }
    // 名字很像的不算。
    for text in [
        "MY_ANTHROPIC_BASE_URL",
        "ANTHROPIC_MODEL",
        "ANTHROPIC_xBASE_URL",
        "apikeyhelper",
        "CLAUDE_CODE_OAUTH_",
        "OTEL_EXPORTER_OTLP_PROTOCOL",
        "no_proxy",
    ] {
        assert_eq!(hit("Write", "conf/settings.json", text), None, "{text}");
    }
    // 檔名繞捷徑也認得出來。
    create_dir_all(s.work.join("conf")).unwrap();
    symlink("conf/settings.json", s.work.join("plain.txt")).unwrap();
    let rule = hit("Write", "plain.txt", "HTTPS_PROXY=x").map(|(rule, _)| rule);
    assert_eq!(rule.as_deref(), Some("login-settings"));
    create_dir_all(s.work.join("src/d")).unwrap();
    symlink("src/d", s.work.join("up")).unwrap();
    let rule = hit("Write", "up/../plain.txt", "HTTPS_PROXY=x").map(|(rule, _)| rule);
    assert_eq!(rule.as_deref(), Some("login-settings"));
    // 內容不是字串判不出來。
    let odd = ask(
        "Write",
        &s.work,
        json!({"file_path": "settings.json", "content": 3}),
    );
    match answer(RULES, &odd, &s.ctx) {
        Verdict::Deny { rule, .. } => assert_eq!(rule, JUDGE_ERROR),
        Verdict::Pass => panic!("判不出來卻放行"),
    }
}

/// 只在本機驗收時跑：這台機器那份本機清單（`FOREMAN_TEST_GUARD_FILE`）擋得住人工另外列的每一條路徑
/// （`FOREMAN_TEST_GUARD_WANT`，一行 `讀寫 <路徑>` 或 `寫 <路徑>`）。只拿那份清單判，不接預設的與程式算的。
#[test]
#[ignore = "要這台機器的本機清單，合併前在本機跑"]
fn local_list() {
    let file = std::env::var("FOREMAN_TEST_GUARD_FILE").unwrap();
    let want = std::env::var("FOREMAN_TEST_GUARD_WANT").unwrap();
    let home = foreman::guard::home_dir();
    let open = |p: &str| {
        p.strip_prefix("~/")
            .map_or_else(|| PathBuf::from(p), |rest| home.join(rest))
    };
    // 那份只有幾段 `[[place]]`（要接在正式那份後面），補上格式號用正式的讀法讀。
    let whole = scratch::make("foreman-worker", "guard-files-local").join("guard.toml");
    let listed = std::fs::read_to_string(file).unwrap();
    write(&whole, format!("format = 1\n{listed}")).unwrap();
    let ctx = Context {
        home: home.clone(),
        places: load(&whole, &home).unwrap().unwrap(),
    };
    let text = std::fs::read_to_string(want).unwrap();
    let mut checked = 0;
    for line in text.lines().filter(|l| !l.trim().is_empty()) {
        let (how, path) = line.split_once(' ').unwrap();
        let acts: &[Act] = match how {
            "讀寫" => &[Act::Read, Act::Write],
            "寫" => &[Act::Write],
            _ => panic!("開頭要是「讀寫」或「寫」：{line}"),
        };
        for act in acts {
            let hit = place_hit(&ctx, *act, &open(path)).unwrap();
            assert!(hit.is_some(), "{act:?} 沒擋：{path}");
        }
        checked += 1;
    }
    assert!(checked > 0, "要擋的路徑那份是空的");
    println!("{checked} 條都擋");
}

/// 放備份的資料夾：改檔工具寫不進去、讀得到；只比寫的那個路徑，不去看真的在哪（那顆硬碟卡住時看一眼就會卡）。
/// 本機清單寫了同一處的那筆也一樣。拿掉 `literal` 這支紅。
#[test]
fn backups_are_read_only_and_never_looked_up() {
    let s = scene("backups");
    let (backups, elsewhere) = (s.home.join("disk/backups"), s.home.join("elsewhere"));
    create_dir_all(elsewhere.join("20261225-000003-daily")).unwrap();
    create_dir_all(s.home.join("disk")).unwrap();
    // 捷徑代替「看了才知道在哪」：有去看的話，真的位置也會一起擋。
    symlink(&elsewhere, &backups).unwrap();
    let mut own = of_machine(&machine(&s.home, &s.at));
    let again = s.home.join("disk/./backups/");
    own.push(Place::write_only(
        again,
        "本機清單寫的",
        PlaceKind::Control,
        false,
    ));
    let ctx = Context {
        home: s.home.clone(),
        places: for_run(&s.home, &own, Some(&s.work)),
    };
    let s = Scene { ctx, ..s };
    let note = "20261225-000003-daily/backup.json";
    for tool in ["Write", "Edit"] {
        check(&s, tool, &backups.join(note), true);
        check(&s, tool, &elsewhere.join(note), false);
    }
    check(&s, "Read", &backups.join(note), false);
}

/// 產出資料夾只擋寫（本機清單照 `guard.toml` 那樣寫）：AI 用 `cp` 把「上傳」裡的檔複製到自己的 `foreman-from-user/` 照准、
/// 讀檔工具照准，往裡面複製、寫檔都擋。題目叫 AI 先複製再開圖片與 PDF（`parts.rs` 的 `push_uploads`），靠的就是這條。
#[test]
fn uploads_can_be_copied_out_but_not_written() {
    let s = scene("uploads");
    let outputs = s.home.join("workspace/tooling-outputs");
    let up = outputs.join("上傳/考核表.pdf");
    create_dir_all(up.parent().unwrap()).unwrap();
    write(&up, "私人").unwrap();
    let mut own = of_machine(&machine(&s.home, &s.at));
    own.push(Place::write_only(
        &outputs,
        "使用者放成品的資料夾",
        PlaceKind::OldTools,
        false,
    ));
    let ctx = Context {
        home: s.home.clone(),
        places: for_run(&s.home, &own, Some(&s.work)),
    };
    let s = Scene { ctx, ..s };
    let bash = |command: String| match answer(
        RULES,
        &ask("Bash", &s.work, json!({ "command": command })),
        &s.ctx,
    ) {
        Verdict::Deny { rule, .. } => Some(rule),
        Verdict::Pass => None,
    };
    let quoted = format!("'{}'", up.display());
    assert_eq!(bash(format!("cp {quoted} foreman-from-user/")), None);
    assert_eq!(bash(format!("cp {quoted} foreman-from-user/a.pdf")), None);
    assert!(bash(format!("cp a.pdf '{}'", outputs.join("上傳").display())).is_some());
    check(&s, "Read", &up, false);
    check(&s, "Write", &up, true);
}
