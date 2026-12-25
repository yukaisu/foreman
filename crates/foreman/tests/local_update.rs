//! 看一次你電腦上那份專案、能更新就更新（`local_repo::update::once`）：什麼時候更新，什麼時候一個檔都不動、寫哪個原因。
//!
//! 邊界：repo 與遠端是 `workspace_common::site` 造的（遠端是同一台機器上的裸 repo），叫真的 git；`/proc` 換成假的資料夾。
//! 「不動」比的是整個資料夾每個檔的內容，加上 `.git` 裡的 HEAD、清單、分支、鎖檔（`mine`）。
//! 換到一半被砍的那種直接擺出小檔加半套，不靠真的砍（時間抓不準）；分支更新時才被鎖住，用不能寫的 `refs/heads` 重現。
//! 拿掉會紅的：`once` 的每一道判斷（兩個例外：換完再看一次分支，它跟 `--no-squash` 防同一件事；
//! git 動手前那幾毫秒你剛好改了檔時要收掉小檔，時間排不出來）、`merge` 帶的 `--no-overwrite-ignore`、關 hook、停下時的門。
//! 保護不到：真的 GitHub 與登入；抓、換檔案超過時限；最後一次查完到 git 上鎖之間的幾毫秒。
//! 什麼時候看、提醒怎麼開在 `tests/local_repo.rs`。
#![allow(clippy::unwrap_used, clippy::expect_used)]

mod workspace_common;

use foreman::local_repo::update::{Door, Miss, Why, once};
use std::collections::{BTreeMap, BTreeSet};
use std::io::Write;
use std::os::unix::fs::{OpenOptionsExt, PermissionsExt, symlink};
use std::path::{Path, PathBuf};
use std::process::Command;
use workspace_common::{Site, fingerprint, sh_git, site, write_exec};

fn note(s: &Site) -> PathBuf {
    s.dir.join("foreman.db-local-repo.json")
}

/// 空的假 `/proc`：沒有程式在跑。
fn proc(s: &Site) -> PathBuf {
    let dir = s.dir.join("proc");
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

fn look(s: &Site) -> Result<(String, bool), Miss> {
    let door = Door::default();
    let quiet = &mut |l| panic!("不該說話：{l}");
    once(&s.project(), &proc(s), &note(s), &door, quiet)
}

/// 你看得到的全部：每個檔的內容，加上 `.git` 裡的 HEAD、清單、分支與鎖檔。
fn mine(s: &Site) -> BTreeMap<String, String> {
    let git = |p: &str| {
        let lock = Path::new(p).extension().is_some_and(|e| e == "lock");
        [".git/HEAD", ".git/index", ".git/packed-refs"].contains(&p)
            || p.starts_with(".git/refs/heads/")
            || lock
    };
    let all = fingerprint(&s.user).into_iter();
    all.filter(|(p, _)| !p.starts_with(".git/") || git(p))
        .collect()
}

fn write(s: &Site, file: &str, text: &str) {
    let full = s.user.join(file);
    std::fs::create_dir_all(full.parent().unwrap()).unwrap();
    std::fs::write(full, text).unwrap();
}

fn head(s: &Site) -> String {
    sh_git(&s.user, &["rev-parse", "HEAD"]).trim().to_string()
}

/// 新版：改一個檔、加兩個檔。
fn merged(s: &Site) -> String {
    let files: [(&str, Option<&[u8]>); 3] = [
        ("src/lib.rs", Some(b"pub fn b() {}\n")),
        ("new.txt", Some("新的\n".as_bytes())),
        ("local.cfg", Some("新版的\n".as_bytes())),
    ];
    s.on_main("new", &files)
}

/// 停在新版、沒有沒提交的改動、小檔也收掉了。
fn updated(s: &Site, tip: &str) {
    assert_eq!(head(s), tip);
    assert_eq!(
        sh_git(&s.user, &["symbolic-ref", "HEAD"]).trim(),
        "refs/heads/main"
    );
    let status = ["status", "--porcelain", "--untracked-files=no"];
    assert_eq!(sh_git(&s.user, &status), "");
    let left = std::fs::read_to_string(note(s)).unwrap_or_default();
    assert!(!left.contains("demo"), "小檔沒收：{left}");
}

/// 乾淨的那份：更新到最新那一版，專案的 hook 一支都沒跑、你的 git 設定改不了做法、你自己 `git pull` 用的檔沒被碰。
#[test]
fn a_clean_copy_is_updated() {
    let s = site("follow");
    let ran = s.dir.join("hook-ran");
    for hook in [
        "post-merge",
        "reference-transaction",
        "post-index-change",
        "post-checkout",
    ] {
        let text = format!("#!/bin/sh\necho {hook} >> '{}'\n", ran.display());
        write_exec(&s.user.join(".git/hooks").join(hook), &text);
    }
    for (key, value) in [
        // 使用者的全域設定可能指到別處，專案的 hook 本來就不跑，那樣驗不到。
        ("core.hooksPath", ".git/hooks"),
        ("branch.main.mergeoptions", "--squash"),
        ("merge.ff", "false"),
        ("merge.autostash", "true"),
    ] {
        sh_git(&s.user, &["config", key, value]);
    }
    write(&s, "notes/草稿.md", "沒進 git 的\n");
    let tip = merged(&s);
    assert_eq!(look(&s), Ok((tip.clone(), true)));
    updated(&s, &tip);
    assert_eq!(
        std::fs::read_to_string(s.user.join("new.txt")).unwrap(),
        "新的\n"
    );
    assert!(s.user.join("notes/草稿.md").exists());
    assert!(!ran.exists(), "跑了專案的 hook");
    assert!(!s.user.join(".git/FETCH_HEAD").exists(), "碰了 FETCH_HEAD");
    let before = mine(&s);
    assert_eq!(look(&s), Ok((tip, false)));
    assert_eq!(mine(&s), before);
}

/// 主分支已經有新版時就好了，不管你現在停在哪條分支、有沒有沒提交的改動。
#[test]
fn a_main_that_already_has_it_is_fine_wherever_you_are() {
    let s = site("had");
    let tip = merged(&s);
    sh_git(&s.user, &["pull", "-q", "--ff-only", "origin", "main"]);
    sh_git(&s.user, &["checkout", "-q", "-b", "wip"]);
    write(&s, "README.md", "改到一半\n");
    let before = mine(&s);
    assert_eq!(look(&s), Ok((tip, false)));
    assert_eq!(mine(&s), before);
}

/// 一種情況一列：先弄成那樣，看一次，什麼都沒動、原因對、細節裡有那個字。
#[test]
fn anything_of_yours_is_left_alone() {
    type Case = (&'static str, fn(&Site), Why, &'static str);
    let cases: [Case; 22] = [
        (
            "dirty",
            |s| {
                // 同時有程式在跑：先講改動，等它跑完也更新不了。
                write(s, "README.md", "我改的\n");
                running(s, "7", "python3", &s.user, &["python3", "run.sh"]);
            },
            Why::Dirty,
            "README.md",
        ),
        (
            "staged",
            |s| {
                write(s, "mine.txt", "我加的\n");
                sh_git(&s.user, &["add", "mine.txt"]);
            },
            Why::Dirty,
            "mine.txt",
        ),
        (
            // `git status` 看不到的改動：git 自己擋，檔名只在紀錄裡看得到。
            "skip",
            |s| {
                sh_git(&s.user, &["update-index", "--skip-worktree", "src/lib.rs"]);
                write(s, "src/lib.rs", "我改的\n");
            },
            Why::Dirty,
            "src/lib.rs",
        ),
        (
            "branch",
            |s| {
                // 又在別的分支、又有改動：先講分支，叫你提交到那條沒有用。
                sh_git(&s.user, &["checkout", "-q", "-b", "wip"]);
                write(s, "README.md", "我改的\n");
            },
            Why::OffBranch,
            "",
        ),
        (
            "detached",
            |s| drop(sh_git(&s.user, &["checkout", "-q", "--detach"])),
            Why::OffBranch,
            "",
        ),
        (
            "ahead",
            |s| {
                write(s, "mine.txt", "我的\n");
                sh_git(&s.user, &["add", "-A"]);
                sh_git(&s.user, &["commit", "-q", "-m", "還沒推"]);
            },
            Why::Ahead,
            "",
        ),
        (
            "index-lock",
            |s| write(s, ".git/index.lock", ""),
            Why::GitBusy,
            "index.lock",
        ),
        (
            "head-lock",
            |s| write(s, ".git/HEAD.lock", ""),
            Why::GitBusy,
            "HEAD.lock",
        ),
        (
            "main-lock",
            |s| write(s, ".git/refs/heads/main.lock", ""),
            Why::GitBusy,
            "main.lock",
        ),
        (
            "packed-lock",
            |s| write(s, ".git/packed-refs.lock", ""),
            Why::GitBusy,
            "packed-refs.lock",
        ),
        (
            "merging",
            |s| {
                // 合併做到一半本來就有改動，不是叫你提交。
                write(s, "README.md", "合到一半\n");
                write(s, ".git/MERGE_HEAD", "");
            },
            Why::GitBusy,
            "MERGE_HEAD",
        ),
        (
            "rebasing",
            |s| write(s, ".git/rebase-merge/x", ""),
            Why::GitBusy,
            "rebase-merge",
        ),
        (
            "covers",
            |s| write(s, "new.txt", "我的\n"),
            Why::Covers(vec!["new.txt".into()]),
            "",
        ),
        (
            // 被忽略的檔，git 平常直接蓋掉。
            "covers-ignored",
            |s| {
                write(s, ".git/info/exclude", "local.cfg\n");
                write(s, "local.cfg", "我的設定\n");
            },
            Why::Covers(vec!["local.cfg".into()]),
            "",
        ),
        (
            "covers-dir",
            |s| write(s, "new.txt/裡面", "我的\n"),
            Why::Covers(vec!["new.txt".into()]),
            "",
        ),
        (
            // 新版把資料夾換成檔，裡面有你被忽略的檔。
            "covers-old-dir",
            |s| {
                s.on_main("unbox", &[("src/lib.rs", None)]);
                s.on_main("file", &[("src", Some(b"x"))]);
                write(s, ".git/info/exclude", "*.log\n");
                write(s, "src/我的.log", "我的\n");
            },
            Why::Covers(vec!["src".into()]),
            "",
        ),
        (
            "covers-parent",
            |s| {
                s.on_main("box", &[("box/z.txt", Some(b"z"))]);
                // 被忽略的，而且同名的是上層資料夾：動手前查不到，靠 git 擋。
                write(s, ".git/info/exclude", "box\n");
                write(s, "box", "我的\n");
            },
            Why::Covers(vec!["box".into()]),
            "",
        ),
        (
            "url",
            |s| {
                drop(sh_git(
                    &s.user,
                    &["remote", "set-url", "origin", "/elsewhere"],
                ))
            },
            Why::Moved,
            "網址",
        ),
        (
            "not-git",
            |s| std::fs::rename(s.user.join(".git"), s.user.join("git-old")).unwrap(),
            Why::Moved,
            "最上層",
        ),
        (
            "gone",
            |s| std::fs::rename(&s.user, s.dir.join("搬走")).unwrap(),
            Why::Moved,
            "不在",
        ),
        (
            "no-remote",
            |s| std::fs::rename(&s.remote, s.dir.join("remote-old")).unwrap(),
            Why::Fetch,
            "fetch",
        ),
        (
            "python",
            |s| running(s, "7", "python3.12", &s.user, &["python3", "run.sh"]),
            Why::Running,
            "python3.12",
        ),
    ];
    for (name, set, why, detail) in cases {
        let s = site(&format!("leave-{name}"));
        merged(&s);
        set(&s);
        let there = s.user.exists();
        let before = there.then(|| mine(&s));
        let (got, said) = look(&s).expect_err(name);
        assert_eq!(got, why, "{name}：{said}");
        assert!(said.contains(detail), "{name}：{said}");
        assert_eq!(there.then(|| mine(&s)), before, "{name} 動到了");
        // 小檔留著的話，下一次會把你改的當成我們做到一半。
        let (again, said) = look(&s).expect_err(name);
        assert_eq!(again, why, "{name} 第二次：{said}");
    }
}

/// 假 `/proc` 裡放一支程式。
fn running(s: &Site, pid: &str, name: &str, cwd: &Path, args: &[&str]) {
    let dir = proc(s).join(pid);
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("comm"), format!("{name}\n")).unwrap();
    std::fs::write(dir.join("cmdline"), args.join("\0") + "\0").unwrap();
    symlink(cwd, dir.join("cwd")).unwrap();
}

/// 不算「正在跑裡面的程式」的：別的程式、跑別處的檔、只帶選項的、在別的工作樹裡的、讀不到的（別的帳號）。照樣更新。
#[test]
fn only_python_running_your_files_holds_it() {
    let s = site("proc");
    let tree = s.user.join("trees/a");
    sh_git(
        &s.user,
        &["worktree", "add", "-q", "-b", "a", tree.to_str().unwrap()],
    );
    running(&s, "1", "vim", &s.user, &["vim", "run.sh"]);
    running(&s, "2", "python3", &s.user, &["python3", "/bin/sh"]);
    running(
        &s,
        "3",
        "python3",
        &s.user,
        &["python3", "-run.sh", "沒這個檔"],
    );
    running(&s, "4", "uv", &tree, &["uv", "run", "run.sh"]);
    running(&s, "5", "python3", &s.dir, &["python3", "user/run.sh"]);
    running(
        &s,
        "6",
        "python3",
        Path::new("/沒有"),
        &["python3", "run.sh"],
    );
    running(&s, "self", "python3", &s.user, &["python3", "run.sh"]);
    let tip = merged(&s);
    assert_eq!(look(&s), Ok((tip.clone(), true)));
    updated(&s, &tip);
    // uv 也算；整份清單列不出來當成有人在用。
    s.on_main("more", &[("more.txt", Some(b"x"))]);
    let before = mine(&s);
    running(&s, "8", "uv", &s.user, &["uv", "run", "./run.sh"]);
    assert_eq!(look(&s).unwrap_err().0, Why::Running);
    std::fs::rename(proc(&s), s.dir.join("proc-old")).unwrap();
    let door = Door::default();
    let none = s.dir.join("沒有");
    let got = once(&s.project(), &none, &note(&s), &door, &mut |_| {});
    assert_eq!(got.unwrap_err().0, Why::Running);
    assert_eq!(mine(&s), before);
}

/// 掃 `/proc` 的時候你切了分支、或別的 git 開始做事：掃完再查一次，不動。
/// 假 `/proc` 裡放一條管子：讀到它時停住，等這裡做完那件事才放行。
#[test]
fn what_you_do_during_the_scan_is_seen() {
    type Case = (&'static str, fn(&Site), Why);
    let cases: [Case; 4] = [
        (
            "branch",
            |s| drop(sh_git(&s.user, &["checkout", "-q", "-b", "wip"])),
            Why::OffBranch,
        ),
        ("merge", |s| write(s, ".git/MERGE_HEAD", ""), Why::GitBusy),
        (
            "commit",
            |s| {
                drop(sh_git(
                    &s.user,
                    &["commit", "-q", "--allow-empty", "-m", "我的"],
                ))
            },
            Why::Ahead,
        ),
        (
            "add",
            |s| {
                write(s, "README.md", "我改的\n");
                sh_git(&s.user, &["add", "README.md"]);
            },
            Why::Dirty,
        ),
    ];
    for (name, set, why) in cases {
        let s = site(&format!("scan-{name}"));
        merged(&s);
        let (got, before) = during_scan(&s, set);
        let (got, said) = got.expect_err(name);
        assert_eq!(got, why, "{name}：{said}");
        assert_eq!(mine(&s), before, "{name} 動到了");
    }
    // 你自己拉到更新的一版：算好了，不說出錯。
    let s = site("scan-pull");
    let tip = merged(&s);
    let (got, _) = during_scan(&s, |s| {
        s.on_main("more", &[("more.txt", Some(b"x"))]);
        sh_git(&s.user, &["pull", "-q", "--ff-only", "origin", "main"]);
    });
    assert_eq!(got, Ok((tip, true)));
    assert!(s.user.join("more.txt").exists());
    updated(&s, &head(&s));
}

/// 掃到一半停住、做 `set`、再放行。回看的結果與做完那一刻的樣子。
fn during_scan(
    s: &Site,
    set: impl FnOnce(&Site),
) -> (Result<(String, bool), Miss>, BTreeMap<String, String>) {
    let dir = proc(s).join("9");
    std::fs::create_dir(&dir).unwrap();
    let pipe = dir.join("comm");
    let made = Command::new("mkfifo").arg(&pipe).status().unwrap();
    assert!(made.success());
    std::thread::scope(|t| {
        let looking = t.spawn(|| look(s));
        // 開得起來就代表那邊正在讀；還沒讀到就回錯。它沒掃就先看完的話當場紅，不在這裡等到天亮。
        let mut out = loop {
            let mut open = std::fs::OpenOptions::new();
            if let Ok(f) = open.write(true).custom_flags(libc::O_NONBLOCK).open(&pipe) {
                break f;
            }
            assert!(
                !looking.is_finished(),
                "沒掃到就看完了：{:?}",
                looking.join()
            );
            std::thread::sleep(std::time::Duration::from_millis(2));
        };
        set(s);
        let before = mine(s);
        out.write_all(b"vim\n").unwrap();
        drop(out);
        let got = looking.join().unwrap();
        std::fs::remove_dir_all(&dir).unwrap();
        (got, before)
    })
}

/// git 沒換成、也沒動到檔：不留小檔，之後你改的還是你的。原因照 git 的情況，不一律說別的 git 在跑。
#[test]
fn a_refusal_that_touched_nothing_leaves_no_note() {
    let s = site("refused");
    let tip = merged(&s);
    sh_git(&s.user, &["config", "merge.verifySignatures", "true"]);
    assert_eq!(look(&s).unwrap_err().0, Why::GitFailed);
    write(&s, "README.md", "我改的\n");
    assert_eq!(look(&s).unwrap_err().0, Why::Dirty);
    sh_git(&s.user, &["checkout", "-q", "README.md"]);
    sh_git(&s.user, &["config", "merge.verifySignatures", "false"]);
    // 換檔案的途中別的 git 拿住主分支的鎖：檔案換了、分支沒動，下一次補完。
    let lock = s.user.join(".git/refs/heads/main.lock");
    let smudge = format!("touch '{}'; cat", lock.display());
    sh_git(&s.user, &["config", "filter.slow.smudge", &smudge]);
    write(&s, ".git/info/attributes", "new.txt filter=slow\n");
    let (why, said) = look(&s).unwrap_err();
    assert_eq!(why, Why::GitBusy, "{said}");
    std::fs::remove_file(&lock).unwrap();
    assert_eq!(look(&s), Ok((tip.clone(), true)));
    updated(&s, &tip);
}

/// 只多了新檔、寫到一半失敗（底下有個資料夾不能寫）：那幾個新檔是我們寫的，不說成你沒進 git 的檔。
#[test]
fn new_files_written_halfway_are_ours() {
    let s = site("half-new");
    write(&s, "box/我的", "x");
    let mode = |m| {
        let to = std::fs::Permissions::from_mode(m);
        std::fs::set_permissions(s.user.join("box"), to).unwrap();
    };
    let from = head(&s);
    s.on_main(
        "new",
        &[("a_new.txt", Some(b"a")), ("box/z.txt", Some(b"z"))],
    );
    mode(0o555);
    let first = look(&s).unwrap_err();
    let second = look(&s).unwrap_err();
    mode(0o755);
    assert_eq!(first.0, Why::GitFailed, "{}", first.1);
    assert!(
        s.user.join("a_new.txt").exists(),
        "該寫進一個，這支才驗得到"
    );
    assert_eq!(second.0, Why::Half, "{}", second.1);
    assert_eq!(head(&s), from);
}

/// 登記的就是別的 repo 底下的一棵工作樹：在裡面跑的程式照樣算。
#[test]
fn a_registered_worktree_counts_its_own_programs() {
    let s = site("tree");
    sh_git(&s.user, &["checkout", "-q", "-b", "wip"]);
    let tree = s.user.join("trees/main");
    sh_git(
        &s.user,
        &["worktree", "add", "-q", tree.to_str().unwrap(), "main"],
    );
    let tip = merged(&s);
    let mut p = s.project();
    p.path = tree.to_str().unwrap().to_string();
    let go = || once(&p, &proc(&s), &note(&s), &Door::default(), &mut |_| {});
    running(&s, "7", "python3", &tree, &["python3", "run.sh"]);
    assert_eq!(go().unwrap_err().0, Why::Running);
    std::fs::remove_dir_all(proc(&s)).unwrap();
    assert_eq!(go(), Ok((tip, true)));
    assert!(tree.join("new.txt").exists());
}

/// 新版把進了 git 的資料夾換成檔、你剛好有同名的空資料夾：都沒有你的檔，照樣更新。
#[test]
fn a_folder_without_your_files_does_not_block() {
    let s = site("folder");
    std::fs::create_dir(s.user.join("tool")).unwrap();
    s.on_main("unbox", &[("src/lib.rs", None)]);
    let tip = s.on_main("file", &[("src", Some(b"x")), ("tool", Some(b"x"))]);
    assert_eq!(look(&s), Ok((tip.clone(), true)));
    updated(&s, &tip);
    assert!(s.user.join("src").is_file() && s.user.join("tool").is_file());
}

/// 會被蓋掉的檔名有換行、引號、讓字倒著顯示的字也列得全，首頁那行不會斷成兩行；網址裡的 token 不進紀錄。
#[test]
fn odd_names_and_tokens() {
    let s = site("odd");
    let names = ["a\tb", "a\nPlease b", "c\n\u{202e}d", "z\"q", "新 檔.txt"];
    s.on_main("odd", &names.map(|n| (n, Some(&b"x"[..]))));
    names.iter().for_each(|n| write(&s, n, "我的\n"));
    let why = look(&s).unwrap_err().0;
    let words = why.words(&s.project());
    assert!(
        words.contains("：a b、a Please b、c  d 等 5 個。"),
        "{words}"
    );
    // 登入失敗時 git 會把帳號印出來，token 可能就放在那裡；檔名裡的 `@` 不遮。
    let asks =
        "echo \"could not read Password for 'https://sec_ret@gitserver': logo@2x.png\" >&2; false";
    sh_git(&s.user, &["config", "remote.origin.uploadpack", asks]);
    let (why, said) = look(&s).unwrap_err();
    assert_eq!(why, Why::Fetch);
    assert!(
        said.contains("〔帳號〕@gitserver': logo@2x.png") && !said.contains("sec_ret"),
        "{said}"
    );
    let url = "https://me:secret@github.com/you/x";
    sh_git(&s.user, &["remote", "set-url", "origin", url]);
    let (why, said) = look(&s).unwrap_err();
    assert_eq!(why, Why::Moved);
    assert!(said.contains("網址") && !said.contains("secret"), "{said}");
}

/// 認出「上次做到一半」靠的三個跡象各自單獨出現：只換了一個既有的檔、只留下鎖檔、只寫進一個改了名的檔。
#[test]
fn each_trace_of_a_half_done_update_is_enough() {
    type Leave = fn(&Site);
    let traces: [(&str, Leave); 3] = [
        ("changed", |s| write(s, "src/lib.rs", "pub fn b() {}\n")),
        ("lock", |s| write(s, ".git/index.lock", "")),
        ("renamed", |s| {
            write(s, "改名.md", "示範 repo\n");
        }),
    ];
    for (name, set) in traces {
        let s = site(&format!("trace-{name}"));
        let from = head(&s);
        let readme = std::fs::read(s.user.join("README.md")).unwrap();
        let files: [(&str, Option<&[u8]>); 3] = [
            ("src/lib.rs", Some(b"pub fn b() {}\n")),
            ("README.md", None),
            ("改名.md", Some(&readme)),
        ];
        let tip = s.on_main("new", &files);
        let step = format!(r#"{{"demo":{{"from":"{from}","to":"{tip}"}}}}"#);
        std::fs::write(note(&s), step).unwrap();
        set(&s);
        let before = mine(&s);
        assert_eq!(look(&s).unwrap_err().0, Why::Half, "{name}");
        assert_eq!(mine(&s), before, "{name} 動到了");
    }
}

/// 小檔記的新那一版已經不在了（遠端改寫過歷史），那份又是乾淨的：照常更新。
/// 新版把捷徑換成真的資料夾：從捷徑看過去有同名的檔，不算你的。
#[test]
fn a_lost_version_and_a_replaced_link_do_not_block() {
    let s = site("lost");
    symlink("src", s.user.join("box")).unwrap();
    sh_git(&s.user, &["add", "box"]);
    sh_git(&s.user, &["commit", "-q", "-m", "捷徑"]);
    sh_git(&s.user, &["push", "-q", "origin", "main"]);
    let step = format!(
        r#"{{"demo":{{"from":"{}","to":"{}"}}}}"#,
        head(&s),
        "1".repeat(40)
    );
    std::fs::write(note(&s), step).unwrap();
    s.on_main("unlink", &[("box", None)]);
    let tip = s.on_main("dir", &[("box/lib.rs", Some(b"x"))]);
    assert_eq!(look(&s), Ok((tip.clone(), true)));
    updated(&s, &tip);
}

/// 換到一半被砍（檔案換了一些、鎖檔還在）：寫的是上次做到一半，不叫你提交；鎖檔刪了也還是。收好之後自己更新。
#[test]
fn a_half_done_update_is_not_called_your_change() {
    let s = site("half");
    let from = head(&s);
    // 新版另外有兩個名字像選項的新檔、一個中文名的新檔、一個改了名的檔：git 預設印法會讓後兩種漏列。
    merged(&s);
    let run_sh = std::fs::read(s.user.join("run.sh")).unwrap();
    let more: [(&str, Option<&[u8]>); 5] = [
        ("-x", Some(b"x")),
        ("-", Some(b"x")),
        ("子/新 檔\"\\\t.txt", Some(b"x")),
        ("run.sh", None),
        ("after.sh", Some(&run_sh)),
    ];
    s.on_main("names", &more);
    // 還有兩個捷徑：一個已經換好、你沒動過，一個被你改成指到別處。
    let theirs = s.dir.join("main-names");
    for (at, to) in [(&theirs, "README.md"), (&s.user, "run.sh")] {
        symlink("README.md", at.join("link")).unwrap();
        symlink(to, at.join("moved")).unwrap();
    }
    sh_git(&theirs, &["add", "-A"]);
    sh_git(&theirs, &["commit", "-q", "-m", "捷徑"]);
    sh_git(&theirs, &["push", "-q", "origin", "main"]);
    let tip = sh_git(&theirs, &["rev-parse", "HEAD"]).trim().to_string();
    let step = format!(r#"{{"demo":{{"from":"{from}","to":"{tip}"}}}}"#);
    std::fs::write(note(&s), step).unwrap();
    write(&s, "src/lib.rs", "pub fn b() {}\n");
    write(&s, "-x", "x");
    // 之後你改了一個舊檔、一個新版才有的檔；GitHub 又往前，多了一個跟你沒進 git 的檔同名的。
    write(&s, "README.md", "我改的\n");
    for f in ["-", "new.txt", "子/新 檔\"\\\t.txt", "after.sh"] {
        write(&s, f, "我也改的\n");
    }
    write(&s, ".git/HEAD.lock", "");
    write(&s, "notes.md", "我的筆記\n");
    s.on_main("more", &[("notes.md", Some(b"theirs\n"))]);
    write(&s, ".git/index.lock", "");
    for lock in [true, false] {
        if !lock {
            std::fs::remove_file(s.user.join(".git/index.lock")).unwrap();
            std::fs::remove_file(s.user.join(".git/HEAD.lock")).unwrap();
        }
        let before = mine(&s);
        let (why, said) = look(&s).unwrap_err();
        assert_eq!(why, Why::Half, "{said}");
        // 兩個鎖檔都要寫，照著刪才收得了。
        assert_eq!(said.contains("index.lock、"), lock, "{said}");
        assert_eq!(said.contains("HEAD.lock 在"), lock, "{said}");
        assert_eq!(mine(&s), before);
    }
    // 照 README 收：列得出你改的那六個，退到當時要換的那一版，你的筆記還在。
    let readme = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../README.md");
    let readme = std::fs::read_to_string(readme).unwrap();
    let part = readme.split_once("**做到一半被中斷**").unwrap().1;
    let blocks: Vec<&str> = part.split("```\n").collect();
    let (list, reset) = (blocks[1], blocks[3]);
    let fill = format!("OLD={from}\nNEW={tip}\n");
    let list = list.replace("OLD=\nNEW=\n", &fill);
    assert!(list.contains(&fill));
    let run = |text: &str| {
        let mut c = Command::new("bash");
        let out = c.args(["-c", text]).current_dir(&s.user).output().unwrap();
        assert!(out.status.success(), "{out:?}");
        String::from_utf8(out.stdout).unwrap()
    };
    // `git diff` 會順手更新清單裡記的檔案時間，內容沒變，不比那個檔。
    let seen = || {
        let all = mine(&s).into_iter();
        all.filter(|(p, _)| p != ".git/index").collect::<Vec<_>>()
    };
    let before = seen();
    let listed = run(&list);
    let listed: BTreeSet<&str> = listed.lines().collect();
    assert_eq!(
        listed,
        BTreeSet::from([
            "-",
            "README.md",
            "after.sh",
            "moved",
            "new.txt",
            "子/新 檔\"\\\t.txt"
        ])
    );
    assert_eq!(seen(), before);
    run(&format!("{fill}{reset}"));
    let notes = || std::fs::read_to_string(s.user.join("notes.md")).unwrap();
    assert_eq!((head(&s), notes()), (tip.clone(), "我的筆記\n".into()));
    assert_eq!(
        look(&s).unwrap_err().0,
        Why::Covers(vec!["notes.md".into()])
    );
    updated(&s, &tip);
    assert_eq!(notes(), "我的筆記\n");
}

/// 小檔留著、但其實沒動到檔，或你已經自己往前走了：那筆不算，照平常判。
#[test]
fn a_note_that_no_longer_fits_is_dropped() {
    let s = site("stale");
    let (from, tip) = (head(&s), merged(&s));
    let step = |from: &str| format!(r#"{{"demo":{{"from":"{from}","to":"{tip}"}}}}"#);
    // 不是從現在這一版換的：你改的就是你改的。
    std::fs::write(note(&s), step(&tip)).unwrap();
    write(&s, "README.md", "我改的\n");
    assert_eq!(look(&s).unwrap_err().0, Why::Dirty);
    sh_git(&s.user, &["checkout", "-q", "README.md"]);
    // git 還沒動到檔就退出的（會蓋掉你的檔）：之後你改的檔照樣算你的，不是我們做到一半。
    write(&s, "new.txt", "我的\n");
    assert_eq!(look(&s).unwrap_err().0, Why::Covers(vec!["new.txt".into()]));
    write(&s, "README.md", "我改的\n");
    assert_eq!(look(&s).unwrap_err().0, Why::Dirty);
    sh_git(&s.user, &["checkout", "-q", "README.md"]);
    std::fs::remove_file(s.user.join("new.txt")).unwrap();
    // 那次還沒動到檔就停了。
    std::fs::write(note(&s), step(&from)).unwrap();
    assert_eq!(look(&s), Ok((tip.clone(), true)));
    updated(&s, &tip);
}

/// 檔案換完、分支還沒往前就停住：下一次自己補完，補完接著跟到這之間又多的那一版。
#[test]
fn files_already_new_are_finished_by_itself() {
    let s = site("finish");
    let heads = s.user.join(".git/refs/heads");
    let mode = |m| std::fs::set_permissions(&heads, std::fs::Permissions::from_mode(m)).unwrap();
    let from = head(&s);
    merged(&s);
    mode(0o555);
    let (why, said) = look(&s).unwrap_err();
    mode(0o755);
    // 沒權限：不是別的 git 在跑，等不到它好。
    assert_eq!(why, Why::GitFailed, "{said}");
    assert_eq!(head(&s), from);
    assert!(
        s.user.join("new.txt").exists(),
        "該停在一半，這支才驗得到補完"
    );
    let tip = s.on_main("more", &[("more.txt", Some(b"x"))]);
    // 換完之後你又改了檔：不補。
    write(&s, "new.txt", "我改的\n");
    let before = mine(&s);
    let (why, said) = look(&s).unwrap_err();
    assert_eq!(why, Why::Half);
    // README 的收法要從紀錄抄這兩版。
    assert!(said.starts_with(&format!("從 {from} 換到 ")) && said.contains(" 的途中"));
    assert_eq!(mine(&s), before);
    // 只有時間變、內容一樣的檔不算你改的。
    write(&s, "new.txt", "新的\n");
    let old = std::time::SystemTime::UNIX_EPOCH;
    let file = std::fs::File::options()
        .write(true)
        .open(s.user.join("new.txt"));
    file.unwrap().set_modified(old).unwrap();
    let (got, _) = during_scan(&s, |s| write(s, "new.txt", "掃到一半改的\n"));
    assert_eq!(got.unwrap_err().0, Why::Half);
    write(&s, "new.txt", "新的\n");
    assert_eq!(look(&s), Ok((tip.clone(), true)));
    updated(&s, &tip);
    assert!(s.user.join("more.txt").exists());
}

/// 小檔讀不懂：說一聲，當成沒有，照樣更新。
#[test]
fn a_broken_note_is_said_and_ignored() {
    let s = site("note");
    let tip = merged(&s);
    std::fs::write(note(&s), "壞的").unwrap();
    let mut said = Vec::new();
    let door = Door::default();
    let got = once(&s.project(), &proc(&s), &note(&s), &door, &mut |l| {
        said.push(l)
    });
    assert_eq!(got, Ok((tip.clone(), true)));
    assert!(said.len() == 1 && said[0].contains("讀不懂"), "{said:?}");
    updated(&s, &tip);
}

/// 控制程式要停了：還沒開始換的就不換；正在換的關不上，要等。
#[test]
fn stopping_keeps_it_from_starting() {
    let s = site("door");
    merged(&s);
    let before = mine(&s);
    let door = Door::default();
    assert!(door.shut());
    let got = once(&s.project(), &proc(&s), &note(&s), &door, &mut |_| {});
    assert_eq!(got.unwrap_err().0, Why::GitBusy);
    assert_eq!(mine(&s), before);
    let door = Door::default();
    assert!(door.enter() && !door.shut());
    door.leave();
    assert!(door.shut() && !door.enter());
}

/// 首頁那一行每種原因的字，與 README 那張表寫的一樣；檔名最多列三個。
#[test]
fn every_reason_is_in_the_readme() {
    let s = site("words");
    let p = s.project();
    let readme = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../README.md");
    let readme = std::fs::read_to_string(readme).unwrap();
    assert!(readme.contains("\n### 合併後更新你電腦上那份\n"));
    let names = |n: usize| (1..=n).map(|i| format!("{i}.txt")).collect::<Vec<_>>();
    let start = format!("demo 合併好了，但你電腦上的 {} 沒跟著更新：", p.path);
    for why in [
        Why::Moved,
        Why::Fetch,
        Why::GitBusy,
        Why::GitFailed,
        Why::OffBranch,
        Why::Ahead,
        Why::Dirty,
        Why::Half,
        Why::Covers(names(1)),
        Why::Running,
    ] {
        let words = why.words(&p);
        let rest = words.strip_prefix(&start).unwrap();
        let first = rest.split(['。', '，', '：', '（']).next().unwrap();
        assert!(
            readme.contains(&format!("| `{first}")),
            "README 沒有：{first}"
        );
    }
    let said = |n| Why::Covers(names(n)).words(&p);
    assert!(
        said(3).contains("：1.txt、2.txt、3.txt。移走"),
        "{}",
        said(3)
    );
    assert!(
        said(5).contains("：1.txt、2.txt、3.txt 等 5 個。移走"),
        "{}",
        said(5)
    );
}
