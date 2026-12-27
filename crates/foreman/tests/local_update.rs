//! 看一次你電腦上那份專案、能更新就更新（`local_repo::update::once`）：什麼時候更新，什麼時候一個檔都不動、寫哪個原因。
//!
//! 邊界：repo 與遠端是 `workspace_common::site` 造的（遠端是同一台機器上的裸 repo），叫真的 git；`/proc` 換成假的資料夾。
//! 「不動」比的是整個資料夾每個檔的內容，加上 `.git` 裡的 HEAD、清單、分支、鎖檔（`mine`）。
//! 換到一半被砍的那種直接擺出小檔加半套，不靠真的砍（時間抓不準）；分支更新時才被鎖住，用不能寫的 `refs/heads` 重現。
//! 拿掉會紅的：`once` 的每一道判斷（兩個例外：換完再看一次分支，它跟 `--no-squash` 防同一件事；
//! git 動手前那幾毫秒你剛好改了檔時寫成 `Dirty`、收掉小檔，時間排不出來）、`merge` 帶的 `--no-overwrite-ignore`、關 hook、停下時的門。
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

fn status(s: &Site) -> String {
    let args = ["status", "--porcelain", "--untracked-files=no"];
    sh_git(&s.user, &args)
}

fn text(s: &Site, file: &str) -> String {
    std::fs::read_to_string(s.user.join(file)).unwrap()
}

/// 停在新版、沒有沒提交的改動、小檔也收掉了。
fn updated(s: &Site, tip: &str) {
    assert_eq!(head(s), tip);
    assert_eq!(
        sh_git(&s.user, &["symbolic-ref", "HEAD"]).trim(),
        "refs/heads/main"
    );
    assert_eq!(status(s), "");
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
    let cases: [Case; 31] = [
        (
            "dirty",
            |s| {
                // 同時有程式在跑：先講改動，等它跑完也更新不了。
                write(s, "src/lib.rs", "我改的\n");
                running(s, "7", "python3", &s.user, &["python3", "run.sh"]);
            },
            Why::Dirty(vec!["src/lib.rs".into()]),
            "",
        ),
        (
            "staged",
            |s| {
                write(s, "new.txt", "我加的\n");
                sh_git(&s.user, &["add", "new.txt"]);
            },
            Why::Dirty(vec!["new.txt".into()]),
            "",
        ),
        (
            // 新版把資料夾換成檔，裡面有你已經 `git add` 的：git 自己會放行、把它弄丟。
            "staged-in-a-folder-now-a-file",
            |s| {
                s.on_main("unbox", &[("src/lib.rs", None)]);
                s.on_main("file", &[("src", Some(b"x"))]);
                write(s, "src/mine.rs", "我的\n");
                sh_git(&s.user, &["add", "src/mine.rs"]);
            },
            Why::Dirty(vec!["src/mine.rs".into()]),
            "",
        ),
        (
            "staged-under-a-new-file",
            |s| {
                write(s, "new.txt/y", "我的\n");
                sh_git(&s.user, &["add", "new.txt/y"]);
            },
            Why::Dirty(vec!["new.txt/y".into()]),
            "",
        ),
        (
            "staged-file-now-a-folder",
            |s| {
                s.on_main("box", &[("box/in/z.txt", Some(b"z"))]);
                write(s, "box", "我的\n");
                sh_git(&s.user, &["add", "box"]);
            },
            Why::Dirty(vec!["box".into()]),
            "",
        ),
        (
            // 你把資料夾換成指到別處的捷徑，新版在那個資料夾多一個檔：不寫到捷徑指的地方去。
            "folder-is-a-link",
            |s| {
                s.on_main("in", &[("src/more.rs", Some(b"x"))]);
                std::fs::rename(s.user.join("src"), s.dir.join("搬走的 src")).unwrap();
                symlink(s.dir.join("搬走的 src"), s.user.join("src")).unwrap();
            },
            Why::Dirty(vec!["src/lib.rs".into()]),
            "",
        ),
        (
            // 已經 `git add` 的子模組：平常不看子模組，這種要看，不然整個資料夾連裡面沒提交的檔都會不見。
            "staged-submodule",
            |s| {
                submodule(s, "new.txt/sub");
                write(s, "new.txt/sub/work", "沒提交\n");
            },
            Why::Dirty(vec!["new.txt/sub".into()]),
            "",
        ),
        (
            // `git stash pop` 起的衝突不留「做到一半」的檔。
            "conflict",
            |s| {
                write(s, "README.md", "先收起來\n");
                sh_git(&s.user, &["stash", "-q"]);
                let theirs = Some("新版也改\n".as_bytes());
                s.on_main("readme", &[("README.md", theirs)]);
                sh_git(&s.user, &["pull", "-q", "--ff-only", "origin", "main"]);
                let mut pop = Command::new("git");
                pop.args(["stash", "pop", "-q"]).current_dir(&s.user);
                assert!(!pop.output().unwrap().status.success());
                s.on_main("later", &[("later.txt", Some(b"x"))]);
            },
            Why::GitBusy,
            "README.md 有衝突",
        ),
        (
            // 擋到兩個新檔的捷徑只列一次。
            "covers-link",
            |s| {
                s.on_main("box", &[("box/a", Some(b"a")), ("box/b", Some(b"b"))]);
                symlink("..", s.user.join("box")).unwrap();
            },
            Why::Covers(vec!["box".into()]),
            "",
        ),
        (
            // 改了名的，舊的那個名字也算你動過的。
            "renamed",
            |s| drop(sh_git(&s.user, &["mv", "src/lib.rs", "src/b.rs"])),
            Why::Dirty(vec!["src/lib.rs".into()]),
            "",
        ),
        (
            // `git status` 看不到的改動：git 自己擋。
            "skip",
            |s| {
                sh_git(&s.user, &["update-index", "--skip-worktree", "src/lib.rs"]);
                write(s, "src/lib.rs", "我改的\n");
            },
            Why::OnlyHere(vec!["src/lib.rs".into()]),
            "local changes",
        ),
        (
            "assume",
            |s| {
                sh_git(
                    &s.user,
                    &["update-index", "--assume-unchanged", "src/lib.rs"],
                );
                write(s, "src/lib.rs", "我改的\n");
            },
            Why::OnlyHere(vec!["src/lib.rs".into()]),
            "local changes",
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

/// 在 `at` 放一個別的 repo 並 `git add`（子模組）。
fn submodule(s: &Site, at: &str) {
    write(s, &format!("{at}/q"), "q\n");
    let dir = s.user.join(at);
    sh_git(&dir, &["init", "-q"]);
    sh_git(&dir, &["add", "-A"]);
    let me = ["-c", "user.name=n", "-c", "user.email=e@example.com"];
    sh_git(&dir, &[&me[..], &["commit", "-q", "-m", "子"]].concat());
    sh_git(&s.user, &["add", at]);
}

/// 已經提交的子模組，新版會動到它：換下去會弄丟你東西的就停、列出來，移走之後才更新；不會弄丟的照更新，裡面的檔還在。
/// 專案設了不看子模組（`ignore = all`）也一樣。
#[test]
fn a_committed_submodule_is_not_wiped() {
    // 名字、子模組在哪、新版在哪裡放一個檔（空的是只拿掉子模組）、你把子模組的資料夾換成什麼、要不要停。
    let cases = [
        ("file", "sub", "sub", "", true),
        ("above", "box/sub", "box", "", true),
        ("inside", "sub", "sub/d", "", true),
        ("gone", "sub", "", "", false),
        ("my-file", "sub", "", "檔", true),
        ("my-link", "sub", "", "捷徑", true),
    ];
    for (name, at, file, yours, stops) in cases {
        let s = site(&format!("submodule-{name}"));
        submodule(&s, at);
        let ignore = format!("[submodule \"m\"]\n\tpath = {at}\n\turl = x\n\tignore = all\n");
        write(&s, ".gitmodules", &ignore);
        sh_git(&s.user, &["add", ".gitmodules"]);
        sh_git(&s.user, &["commit", "-q", "-m", "子模組"]);
        sh_git(&s.user, &["push", "-q", "origin", "main"]);
        write(&s, &format!("{at}/d/work"), "沒提交\n");
        let theirs = s.dir.join("theirs");
        let (from, to) = (s.remote.to_str().unwrap(), theirs.to_str().unwrap());
        sh_git(&s.dir, &["clone", "-q", "-b", "main", from, to]);
        sh_git(&theirs, &["rm", "-q", "--cached", at]);
        std::fs::remove_dir_all(theirs.join(at)).unwrap();
        if !file.is_empty() {
            let full = theirs.join(file);
            let _ = std::fs::remove_dir(&full);
            std::fs::create_dir_all(full.parent().unwrap()).unwrap();
            std::fs::write(full, "檔\n").unwrap();
        }
        sh_git(&theirs, &["add", "-A"]);
        sh_git(&theirs, &["commit", "-q", "-m", "換掉"]);
        sh_git(&theirs, &["push", "-q", "origin", "main"]);
        let away = s.dir.join("搬走");
        if !yours.is_empty() {
            std::fs::rename(s.user.join(at), &away).unwrap();
            match yours {
                "檔" => write(&s, at, "我的\n"),
                _ => symlink(&away, s.user.join(at)).unwrap(),
            }
        }
        let got = look(&s);
        if !stops {
            assert!(got.unwrap().1, "{name}");
            assert_eq!(text(&s, &format!("{at}/d/work")), "沒提交\n", "{name}");
            continue;
        }
        assert_eq!(got.unwrap_err().0, Why::Covers(vec![at.into()]), "{name}");
        match yours {
            "檔" => assert_eq!(text(&s, at), "我的\n"),
            "捷徑" => assert!(s.user.join(at).is_symlink()),
            _ => assert_eq!(text(&s, &format!("{at}/d/work")), "沒提交\n", "{name}"),
        }
        std::fs::rename(s.user.join(at), s.dir.join("也搬走")).unwrap();
        // 沒抓下來的子模組就是一個空資料夾：裡面沒東西，不擋。
        std::fs::create_dir(s.user.join(at)).unwrap();
        assert!(look(&s).unwrap().1, "{name}");
        if !file.is_empty() {
            assert_eq!(text(&s, file), "檔\n", "{name}");
        }
    }
}

/// 沒解完的衝突，兩邊都新增、兩邊都刪掉的也認得。
#[test]
fn every_kind_of_conflict_is_seen() {
    for (name, stages) in [("AA", "2 3"), ("DD", "1")] {
        let s = site(&format!("conflict-{name}"));
        merged(&s);
        let put = format!(
            "h=$(git hash-object -w README.md); for n in {stages}; do printf '100644 %s %s\\tboth\\n' $h $n; done | git update-index --index-info"
        );
        sh(&s, &put);
        assert!(status(&s).starts_with(name), "{}", status(&s));
        let (why, said) = look(&s).unwrap_err();
        assert_eq!(why, Why::GitBusy, "{name}");
        assert!(said.contains("both 有衝突"), "{said}");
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

/// 登記了 `keep` 不用等，看一次：結果與印的行。
fn look_keeping(s: &Site, keep: &[&str]) -> (Result<(String, bool), Miss>, Vec<String>) {
    let mut p = s.project();
    p.keep_running = Some(keep.iter().map(|k| k.to_string()).collect());
    let (door, mut said) = (Door::default(), Vec::new());
    let got = once(&p, &proc(s), &note(s), &door, &mut |l| said.push(l));
    (got, said)
}

/// 有常駐程式、測試各一支的專案，GitHub 上又多了一版。
fn with_servers(name: &str) -> (Site, String) {
    let s = site(name);
    let files = ["bin/now", "now.py", "bin2/x.py", "tests/t.py"];
    s.on_main("bin", &files.map(|f| (f, Some(&b"pass\n"[..]))));
    sh_git(&s.user, &["pull", "-q", "--ff-only", "origin", "main"]);
    let tip = merged(&s);
    (s, tip)
}

/// 登記過的一直開著：照樣更新，寫出是哪一支還在跑。
#[test]
fn a_registered_program_that_stays_open_does_not_hold_it() {
    type Case = (
        &'static str,
        &'static [&'static str],
        &'static [&'static str],
    );
    let cases: [Case; 8] = [
        ("python3", &["python3", "bin/now", "--serve"], &["bin/now"]),
        ("python3", &["python3", "{root}/bin/now"], &["bin/now"]),
        (
            "python3",
            &[
                "python3", "-u", "-B", "-E", "-s", "-S", "-I", "-O", "-OO", "bin/now",
            ],
            &["bin/now"],
        ),
        ("uv", &["uv", "run", "bin/now"], &["bin/now"]),
        ("uv", &["uv", "run", "now.py"], &["now.py"]),
        ("python3", &["python3", "bin/now"], &["bin/"]),
        ("python3", &["python3", "bin/now"], &["tests/", "bin"]),
        // 被跑的那支登記過就好，它的參數是哪個檔不管。
        ("python3", &["python3", "bin/now", "tests/t.py"], &["bin/"]),
    ];
    for (i, (name, args, keep)) in cases.into_iter().enumerate() {
        let (s, tip) = with_servers(&format!("keep-{i}"));
        let root = s.user.to_str().unwrap();
        let args: Vec<String> = args.iter().map(|a| a.replace("{root}", root)).collect();
        let args: Vec<&str> = args.iter().map(String::as_str).collect();
        running(&s, "7", name, &s.user, &args);
        // 同一支開了兩次只列一次。
        running(&s, "8", name, &s.user, &args);
        let (got, said) = look_keeping(&s, keep);
        let file = if keep == ["now.py"] {
            "now.py"
        } else {
            "bin/now"
        };
        assert_eq!(got, Ok((tip.clone(), true)), "{args:?}");
        assert_eq!(
            said,
            [format!(
                "demo 的 {file} 還在跑：換檔前讀進去的部分是舊版，重開才全新"
            )],
            "{args:?}"
        );
        updated(&s, &tip);
    }
}

/// 登記的檔不是被跑的那支、寫法認不得、登記的是別的資料夾：照舊等，一個檔都不動，也不說誰還在跑。
#[test]
fn anything_but_the_registered_program_still_holds_it() {
    let (s, tip) = with_servers("keep-not");
    symlink("../tests/t.py", s.user.join("bin/link.py")).unwrap();
    let before = mine(&s);
    let cases: [(&str, &[&str]); 13] = [
        ("python3", &["python3", "-m", "pytest", "bin/now"]),
        ("uv", &["uv", "run", "pytest", "bin/now"]),
        ("python3", &["python3", "tests/t.py", "bin/now"]),
        ("python3", &["python3", "-", "bin/now"]),
        ("python3", &["python3", "-Bmpytest", "bin/now"]),
        ("python3", &["python3", "-X", "dev", "bin/now"]),
        ("python3", &["python3", "-m", "bin/now"]),
        ("python3", &["python3", "", "bin/now"]),
        ("uv", &["uv", "bin/now"]),
        ("uv", &["uv", "tool", "bin/now"]),
        ("uv", &["uv", "run", "-s", "bin/now"]),
        ("python3", &["python3", "bin2/x.py"]),
        // 捷徑在登記的資料夾裡，真的檔在沒登記的地方。
        ("python3", &["python3", "bin/link.py"]),
    ];
    for (name, args) in cases {
        running(&s, "7", name, &s.user, args);
        let (got, said) = look_keeping(&s, &["bin"]);
        assert_eq!(got.unwrap_err().0, Why::Running, "{args:?}");
        assert_eq!(said, [""; 0], "{args:?}");
        std::fs::remove_dir_all(proc(&s).join("7")).unwrap();
    }
    // `uv run` 後面是命令名、剛好跟登記的檔同名；被跑的是整個資料夾。
    std::fs::write(s.user.join("serve"), "").unwrap();
    for (name, args) in [
        ("uv", &["uv", "run", "serve", "tests/t.py"][..]),
        ("uv", &["uv", "run", "./bin", "tests/t.py"][..]),
        ("python3", &["python3", "bin", "tests/t.py"][..]),
    ] {
        running(&s, "7", name, &s.user, args);
        let (got, said) = look_keeping(&s, &["bin", "serve"]);
        assert_eq!(got.unwrap_err().0, Why::Running, "{args:?}");
        assert_eq!(said, [""; 0], "{args:?}");
        std::fs::remove_dir_all(proc(&s).join("7")).unwrap();
    }
    std::fs::remove_file(s.user.join("serve")).unwrap();
    // 工作目錄就在登記的資料夾裡：檔名剛好叫 `-`、空的參數，都不是被跑的那支。
    // 登記的資料夾裡有別的工作樹時，那棵裡的不是這份的程式。
    let bin = s.user.join("bin");
    std::fs::write(bin.join("-"), "").unwrap();
    let tree = bin.join("tree");
    let tree = tree.to_str().unwrap();
    sh_git(&s.user, &["worktree", "add", "-q", "--detach", tree]);
    for args in [
        &["python3", "-", "now"],
        &["python3", "", "now"],
        &["python3", "tree/bin/now", "now"],
    ] {
        running(&s, "7", "python3", &bin, args);
        let (got, said) = look_keeping(&s, &["bin"]);
        assert_eq!(got.unwrap_err().0, Why::Running, "{args:?}");
        assert_eq!(said, [""; 0], "{args:?}");
        std::fs::remove_dir_all(proc(&s).join("7")).unwrap();
    }
    sh_git(&s.user, &["worktree", "remove", "--force", tree]);
    std::fs::remove_file(bin.join("-")).unwrap();
    // 登記過的與沒登記的同時開著：先看到哪一支由檔案系統決定（照名字或照建立先後），編號與先後都對調。
    let (kept, other) = ("bin/now", "tests/t.py");
    for pair in [
        [("7", kept), ("8", other)],
        [("7", other), ("8", kept)],
        [("8", kept), ("7", other)],
        [("8", other), ("7", kept)],
    ] {
        for (pid, file) in pair {
            running(&s, pid, "python3", &s.user, &["python3", file]);
        }
        let (got, said) = look_keeping(&s, &["bin"]);
        assert_eq!(got.unwrap_err().0, Why::Running, "{pair:?}");
        assert_eq!(said, [""; 0], "{pair:?}");
        std::fs::remove_dir_all(proc(&s)).unwrap();
    }
    assert_eq!(mine(&s), before);
    // 登記過的開著，但換檔沒做成：不說它還在跑。
    running(&s, "7", "python3", &s.user, &["python3", "bin/now"]);
    let heads = s.user.join(".git/refs/heads");
    let lock = |mode| std::fs::set_permissions(&heads, PermissionsExt::from_mode(mode)).unwrap();
    lock(0o555);
    let (got, said) = look_keeping(&s, &["bin"]);
    lock(0o755);
    assert!(got.is_err());
    assert_eq!(said, [""; 0]);
    assert_ne!(head(&s), tip);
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
                write(s, "src/lib.rs", "我改的\n");
                sh_git(&s.user, &["add", "src/lib.rs"]);
            },
            Why::Dirty(vec!["src/lib.rs".into()]),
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
    write(&s, "src/lib.rs", "我改的\n");
    let mine = Why::Dirty(vec!["src/lib.rs".into()]);
    assert_eq!(look(&s).unwrap_err().0, mine);
    sh_git(&s.user, &["checkout", "-q", "src/lib.rs"]);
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
    // 列不下的在紀錄裡。
    let (_, rest) = look(&s).unwrap_err();
    assert!(rest.contains("z\"q、新 檔.txt"), "{rest}");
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
    // 查不到那一版、又有改過的檔：分不出是不是我們換的，當成做到一半。
    write(&s, "README.md", "改過\n");
    assert_eq!(look(&s).unwrap_err().0, Why::Half);
    sh_git(&s.user, &["checkout", "-q", "README.md"]);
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
    // 照 README 收：列得出你改的那五個，換成當時要換的那一版，你的筆記、新版沒碰的 README.md 還在。
    // `git diff` 會順手更新清單裡記的檔案時間，內容沒變，不比那個檔。
    let seen = || {
        let all = mine(&s).into_iter();
        all.filter(|(p, _)| p != ".git/index").collect::<Vec<_>>()
    };
    let before = seen();
    let listed = sh(&s, &half_steps(0, &from, &tip));
    let listed: BTreeSet<&str> = listed.lines().collect();
    assert_eq!(
        listed,
        BTreeSet::from(["-", "after.sh", "moved", "new.txt", "子/新 檔\"\\\t.txt"])
    );
    assert_eq!(seen(), before);
    let said = sh(&s, &half_steps(1, &from, &tip));
    assert_eq!(said, "換好了\n");
    let notes = || text(&s, "notes.md");
    assert_eq!((head(&s), notes()), (tip.clone(), "我的筆記\n".into()));
    assert_eq!(status(&s), " M README.md\n");
    assert_eq!(text(&s, "README.md"), "我改的\n");
    sh_git(&s.user, &["checkout", "-q", "README.md"]);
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
    write(&s, "src/lib.rs", "我改的\n");
    let mine = Why::Dirty(vec!["src/lib.rs".into()]);
    assert_eq!(look(&s).unwrap_err().0, mine);
    sh_git(&s.user, &["checkout", "-q", "src/lib.rs"]);
    // git 還沒動到檔就退出的（會蓋掉你的檔）：之後你改的檔照樣算你的，不是我們做到一半。
    write(&s, "new.txt", "我的\n");
    assert_eq!(look(&s).unwrap_err().0, Why::Covers(vec!["new.txt".into()]));
    write(&s, "src/lib.rs", "我改的\n");
    let mine = Why::Dirty(vec!["src/lib.rs".into()]);
    assert_eq!(look(&s).unwrap_err().0, mine);
    sh_git(&s.user, &["checkout", "-q", "src/lib.rs"]);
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
    // 新版沒碰的檔你改了也不擋補完，補完還在。
    write(&s, "README.md", "我改的\n");
    write(&s, "mine.txt", "我加的\n");
    sh_git(&s.user, &["add", "mine.txt"]);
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
    assert_eq!(status(&s), " M README.md\nA  mine.txt\n");
    assert_eq!(text(&s, "README.md"), "我改的\n");
    sh_git(&s.user, &["checkout", "-q", "README.md"]);
    sh_git(&s.user, &["rm", "-q", "--cached", "mine.txt"]);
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
    let readme = readme();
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
        Why::Dirty(names(1)),
        Why::OnlyHere(vec!["…".into()]),
        Why::Half,
        Why::Covers(names(1)),
        Why::Running,
    ] {
        let words = why.words(&p);
        let rest = words.strip_prefix(&start).unwrap();
        let ends = if matches!(why, Why::OnlyHere(_)) {
            // 這一種檔名在前面，後半句才認得出是哪一種。
            &['。'][..]
        } else {
            &['。', '，', '：', '（'][..]
        };
        let first = rest.split(ends).next().unwrap();
        let first = first.trim_end_matches("，更新會蓋掉");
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

/// 沒提交的改動跟新版沒碰到同一處：照樣更新，那些檔的內容與狀態一字不變。名字只是開頭一樣的不算碰到。
#[test]
fn changes_the_new_version_does_not_touch_stay_as_they_are() {
    let s = site("beside");
    s.on_main("d", &[("d/a.txt", Some(b"a")), ("gone.txt", Some(b"g"))]);
    sh_git(&s.user, &["pull", "-q", "--ff-only", "origin", "main"]);
    write(&s, "README.md", "改了沒 add\n");
    for file in ["d1", "src/lib.rs.bak", "new.txt2", "檔\n名"] {
        write(&s, file, "加了\n");
        sh_git(&s.user, &["add", file]);
    }
    write(&s, "d1", "add 之後又改\n");
    write(&s, "later.txt", "只說要加\n");
    sh_git(&s.user, &["add", "-N", "later.txt"]);
    std::fs::remove_file(s.user.join("run.sh")).unwrap();
    sh_git(&s.user, &["rm", "-q", "gone.txt"]);
    let mine = |s: &Site| {
        let staged = sh_git(&s.user, &["diff", "--cached", "HEAD"]);
        let edited = sh_git(&s.user, &["diff"]);
        (status(s), staged, edited)
    };
    let before = mine(&s);
    let same = |m: &BTreeMap<String, String>| {
        let ours = [
            ".git",
            "src/lib.rs",
            "new.txt",
            "local.cfg",
            "d/a.txt",
            "README.md1",
        ];
        let mut m = m.clone();
        m.retain(|p, _| !ours.contains(&p.as_str()) && !p.starts_with(".git/"));
        m
    };
    let files = same(&fingerprint(&s.user));
    merged(&s);
    // 你改了 README.md，新版多的檔只是名字接在它後面。
    let more: [(&str, Option<&[u8]>); 2] = [("d/a.txt", Some(b"b")), ("README.md1", Some(b"x"))];
    let tip = s.on_main("d2", &more);
    assert_eq!(look(&s), Ok((tip.clone(), true)));
    assert_eq!(head(&s), tip);
    assert_eq!(text(&s, "d/a.txt"), "b");
    assert_eq!(mine(&s), before);
    assert_eq!(same(&fingerprint(&s.user)), files);
    assert!(!s.user.join("run.sh").exists());
}

const SHARED: &str = "top=1\n\n\n\nmodel=SHARED\n\n\n\nend=1\n";

/// 專案多一個 `cfg`，兩邊都有。
fn with_cfg(name: &str) -> Site {
    let s = site(name);
    s.on_main("cfg", &[("cfg", Some(SHARED.as_bytes()))]);
    sh_git(&s.user, &["pull", "-q", "--ff-only", "origin", "main"]);
    s
}

/// 新版改 `cfg` 的第一行。
fn new_cfg(s: &Site) -> String {
    let text = SHARED.replace("top=1", "top=2");
    s.on_main("cfg2", &[("cfg", Some(text.as_bytes()))])
}

fn mine_cfg() -> String {
    SHARED.replace("SHARED", "MINE")
}

/// `cfg` 的 `model` 那行只有本機是 MINE，`git status` 看不出來：提交時由過濾程式換回去，或標了不看改動。
fn hide(s: &Site, how: &str) {
    if how == "filter" {
        write(s, ".git/info/attributes", "cfg filter=f\n");
        let clean = "sed s/MINE/SHARED/";
        sh_git(&s.user, &["config", "filter.f.clean", clean]);
        write(s, "cfg", &mine_cfg());
        // 時間退回以前：不然 git 會因為檔案太新而每次重比內容。
        let old = std::time::UNIX_EPOCH + std::time::Duration::from_secs(1_000_000);
        let file = std::fs::File::options()
            .write(true)
            .open(s.user.join("cfg"));
        file.unwrap().set_modified(old).unwrap();
        sh_git(&s.user, &["add", "cfg"]);
    } else {
        write(s, "cfg", &mine_cfg());
        sh_git(&s.user, &["update-index", how, "cfg"]);
    }
    assert_eq!(status(s), "", "{how} 該看不出來");
}

/// 過濾程式在提交時把本機那行換掉的檔：新版改到它就不動、寫成只留在本機的內容；過濾程式會照樣放回來的、LFS 那種的照更新。
#[test]
fn lines_a_filter_hides_are_not_overwritten() {
    let only = || Why::OnlyHere(vec!["cfg".into()]);
    type Case = (&'static str, fn(&Site), bool);
    let cases: [Case; 6] = [
        ("plain", |_| {}, false),
        // 取出來時原樣放回：本機那行一樣會不見。
        (
            "cat",
            |s| drop(sh_git(&s.user, &["config", "filter.f.smudge", "cat"])),
            false,
        ),
        // 同一個檔另外又有看得出來的改動：還原或提交都收不掉，不能說成只是沒提交。
        (
            "edited",
            |s| write(s, "cfg", &mine_cfg().replace("end=1", "end=2")),
            false,
        ),
        // 比不出來當成有。
        (
            "broken",
            |s| {
                sh_git(&s.user, &["config", "filter.f.smudge", "false"]);
                sh_git(&s.user, &["config", "filter.f.required", "true"]);
            },
            false,
        ),
        (
            "round-trip",
            |s| {
                let back = "sed s/SHARED/MINE/";
                sh_git(&s.user, &["config", "filter.f.smudge", back]);
            },
            true,
        ),
        (
            "process",
            // 回的第一行不對，git 就當它不能用、原樣放回；直接結束的（`false`）有時會讓整個 merge 停掉。
            |s| drop(sh_git(&s.user, &["config", "filter.f.process", "cat"])),
            true,
        ),
    ];
    for (name, set, goes) in cases {
        let s = with_cfg(&format!("filter-{name}"));
        hide(&s, "filter");
        set(&s);
        let tip = new_cfg(&s);
        let before = mine(&s);
        let got = look(&s);
        if goes {
            assert_eq!(got, Ok((tip.clone(), true)), "{name}");
            assert!(text(&s, "cfg").starts_with("top=2"), "{name}");
            continue;
        }
        let (why, said) = got.expect_err(name);
        assert_eq!(why, only(), "{name}：{said}");
        assert_eq!(mine(&s), before, "{name} 動到了");
    }
    // 新版沒碰到它就不管。
    let s = with_cfg("filter-beside");
    hide(&s, "filter");
    let tip = merged(&s);
    assert_eq!(look(&s), Ok((tip.clone(), true)));
    updated(&s, &tip);
    assert_eq!(text(&s, "cfg"), mine_cfg());
    // 你已經不要 git 管它了：是看得出來的改動，不去比清單裡沒有的那份。
    let s = with_cfg("filter-untracked");
    hide(&s, "filter");
    sh_git(&s.user, &["rm", "-q", "--cached", "cfg"]);
    new_cfg(&s);
    assert_eq!(look(&s).unwrap_err().0, Why::Dirty(vec!["cfg".into()]));
    // 新版第一次收進、你那份沒進 git 的同名檔：是「沒進 git 的檔」，不是這一種。
    let s = site("filter-new");
    write(&s, ".git/info/attributes", "new.txt filter=f\n");
    sh_git(&s.user, &["config", "filter.f.clean", "cat"]);
    write(&s, "new.txt", "我的\n");
    merged(&s);
    let why = look(&s).unwrap_err().0;
    assert_eq!(why, Why::Covers(vec!["new.txt".into()]));
}

fn readme() -> String {
    let file = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../README.md");
    std::fs::read_to_string(file).unwrap()
}

/// README 裡 `head` 那段的第 `n` 個指令框（從 0 數），去掉縮排。
fn steps(head: &str, n: usize) -> String {
    let readme = readme();
    let part = readme.split_once(&format!("\n**{head}**")).unwrap().1;
    let block = part.split("```\n").nth(n * 2 + 1).unwrap();
    let lines = block.lines().map(|l| format!("{}\n", l.trim_start()));
    if block.starts_with("  ") {
        lines.collect()
    } else {
        block.to_string()
    }
}

/// 「做到一半被中斷」的第 `n` 個指令框，填好兩個版本。
fn half_steps(n: usize, from: &str, tip: &str) -> String {
    let text = steps("做到一半被中斷", n);
    assert!(text.contains("OLD=\nNEW=\n"));
    text.replace("OLD=\nNEW=\n", &format!("OLD={from}\nNEW={tip}\n"))
}

/// 在你那份照著跑，一行失敗就停。
fn sh(s: &Site, text: &str) -> String {
    let mut c = Command::new("bash");
    c.args(["-ec", text]).current_dir(&s.user);
    let out = c.output().unwrap();
    assert!(out.status.success(), "{text}\n{out:?}");
    String::from_utf8(out.stdout).unwrap()
}

/// 要留著的先提交、照 README 接上 GitHub 的新版：你那份自己更新好，旁邊沒提交的與只留在本機的都還在，也沒推上去。
#[test]
fn connecting_as_the_readme_says_ends_updated() {
    let s = with_cfg("connect");
    let tip = new_cfg(&s);
    write(&s, "cfg", &SHARED.replace("end=1", "end=2"));
    assert_eq!(look(&s).unwrap_err().0, Why::Dirty(vec!["cfg".into()]));
    sh_git(&s.user, &["commit", "-q", "-m", "我的", "cfg"]);
    write(&s, "README.md", "還沒要提交\n");
    sh_git(&s.user, &["update-index", "--skip-worktree", "run.sh"]);
    write(&s, "run.sh", "只有本機\n");
    assert_eq!(look(&s).unwrap_err().0, Why::Ahead);
    sh(&s, &steps("接上 GitHub 的新版", 0));
    let (now, _) = look(&s).unwrap();
    assert!(now != tip && head(&s) == now);
    let both = SHARED.replace("top=1", "top=2").replace("end=1", "end=2");
    assert_eq!(text(&s, "cfg"), both);
    assert_eq!(text(&s, "README.md"), "還沒要提交\n");
    assert_eq!(text(&s, "run.sh"), "只有本機\n");
    let theirs = |f: &str| sh_git(&s.remote, &["show", &format!("main:{f}")]);
    assert_eq!(theirs("cfg"), both);
    assert!(!theirs("README.md").contains("還沒要提交") && !theirs("run.sh").contains("只有本機"));
    let trees = sh_git(&s.user, &["worktree", "list"]);
    assert_eq!(trees.lines().count(), 1, "暫時的資料夾沒收：{trees}");
}

/// 只留在本機的內容，三種藏法都照 README 收一遍，中間還有一行要給大家用的：更新好、那行填得回去，GitHub 上沒有它。
#[test]
fn putting_away_local_lines_as_the_readme_says_works() {
    let readme = readme();
    for how in ["filter", "--skip-worktree", "--assume-unchanged"] {
        let s = with_cfg(&format!("put-away{how}"));
        hide(&s, how);
        new_cfg(&s);
        let blocked = |s: &Site| look(s).unwrap_err().0;
        assert_eq!(blocked(&s), Why::OnlyHere(vec!["cfg".into()]), "{how}");
        let run = |text: &str| {
            let home = s.dir.display();
            sh(&s, &format!("HOME='{home}'; F=cfg; {text}"))
        };
        let flag = run("git ls-files -v -- \"$F\"");
        let marks = [("filter", "H"), ("--skip-worktree", "S")];
        let mark = marks.iter().find(|m| m.0 == how).map_or("h", |m| m.1);
        assert!(flag.starts_with(mark), "{how}：{flag}");
        let keep = steps("收好只留在本機的內容", 0);
        let (first, second) = (run(&keep), run(&keep));
        assert_ne!(first, second, "第二次會蓋掉第一次存的");
        let kept = first.trim_end().strip_prefix("cfg 存在 ").unwrap();
        let kept = Path::new(kept).join("cfg");
        run(&steps("收好只留在本機的內容", 1));
        // 只提交最後一行，不碰只有本機才有的那行。
        let share = SHARED.replace("end=1", "end=2");
        std::fs::write(s.dir.join("share"), &share).unwrap();
        run("git update-index --cacheinfo 100644,$(git hash-object -w ../share),cfg");
        sh_git(&s.user, &["commit", "-q", "-m", "給大家的"]);
        sh(&s, &steps("接上 GitHub 的新版", 0));
        assert!(matches!(blocked(&s), Why::OnlyHere(_) | Why::Dirty(_)));
        assert!(readme.contains("`rm -- \"$F\"`，再 `git checkout -- \"$F\"`"));
        run("rm -- \"$F\"; git checkout -- \"$F\"");
        let (tip, moved) = look(&s).unwrap();
        assert!(moved, "{how}");
        updated(&s, &tip);
        let both = share.replace("top=1", "top=2");
        assert_eq!(text(&s, "cfg"), both, "{how}");
        let theirs = sh_git(&s.remote, &["log", "-p", "main", "--", "cfg"]);
        assert!(!theirs.contains("MINE"), "{how} 推上去了：{theirs}");
        let kept = std::fs::read_to_string(&kept).unwrap();
        assert!(kept.contains("model=MINE"), "{how}");
        write(&s, "cfg", &both.replace("SHARED", "MINE"));
        if how == "filter" {
            assert!(readme.contains("`git diff -- \"$F\"`"));
            assert_eq!(run("git diff -- \"$F\""), "");
            assert!(readme.contains("`git add -- \"$F\"`"));
            run("git add -- \"$F\"");
        } else {
            let back = format!("git update-index {how} -- \"$F\"");
            assert!(readme.contains(&format!("`{back}`")), "{back}");
            run(&back);
        }
        assert_eq!(status(&s), "", "{how}");
    }
}

/// 換到一半（只換了幾個、清單已經全新、一個都還沒換），旁邊有你沒提交的檔：認得出是我們做的，照 README 收好後你的還在。
/// 新版有刪檔、改名、檔換成資料夾、資料夾換成檔、資料夾換成捷徑、拿掉裡面有沒提交檔的子模組。
#[test]
fn a_half_done_update_beside_your_changes_can_be_put_right() {
    type Stop = fn(&Site, &str);
    let stops: [(&str, Stop); 4] = [
        ("some", |s, _| {
            std::fs::remove_file(s.user.join("x")).unwrap();
            write(s, "x/y", "資料夾裡\n");
            write(s, "src/lib.rs", "pub fn b() {}\n");
            std::fs::remove_dir_all(s.user.join("link")).unwrap();
            symlink("src", s.user.join("link")).unwrap();
        }),
        ("index", |s, tip| {
            drop(sh_git(&s.user, &["read-tree", "-m", "-u", "HEAD", tip]));
            // 清單全新、有一個檔又缺了：不會自己補完。
            std::fs::remove_file(s.user.join("x/y")).unwrap();
        }),
        ("module", |s, tip| {
            // 只有不看的那個子模組在清單裡還是舊的：不能當成已經全新。
            let old = sh_git(&s.user, &["rev-parse", "HEAD:quiet"]);
            drop(sh_git(&s.user, &["read-tree", "-m", "-u", "HEAD", tip]));
            let old = format!("160000,{},quiet", old.trim());
            sh_git(&s.user, &["update-index", "--cacheinfo", &old]);
        }),
        ("none", |s, _| write(s, ".git/index.lock", "")),
    ];
    for (name, stop) in stops {
        let s = site(&format!("beside-{name}"));
        submodule(&s, "sub");
        sh_git(&s.user, &["commit", "-q", "-m", "子模組"]);
        sh_git(&s.user, &["push", "-q", "origin", "main"]);
        write(&s, "sub/work", "沒提交\n");
        // 專案設了不看這一個：新版把它往前，收好之後清單也要是新的。
        submodule(&s, "quiet");
        let ignore = "[submodule \"q\"]\n\tpath = quiet\n\turl = x\n\tignore = all\n";
        write(&s, ".gitmodules", ignore);
        sh_git(&s.user, &["add", ".gitmodules"]);
        sh_git(&s.user, &["commit", "-q", "-m", "再一個子模組"]);
        sh_git(&s.user, &["push", "-q", "origin", "main"]);
        let start: [(&str, Option<&[u8]>); 6] = [
            ("link/a.rs", Some(b"l\n")),
            ("src/a.rs", Some(b"a\n")),
            ("x", Some(b"x\n")),
            ("z/1", Some(b"1\n")),
            ("y [1].txt", Some(b"o\n")),
            ("y 1.txt", Some("你的\n".as_bytes())),
        ];
        s.on_main("start", &start);
        sh_git(&s.user, &["pull", "-q", "--ff-only", "origin", "main"]);
        let from = head(&s);
        s.on_main("away", &[("x", None), ("z/1", None), ("y [1].txt", None)]);
        let new: [(&str, Option<&[u8]>); 4] = [
            ("x/y", Some("資料夾裡\n".as_bytes())),
            ("z", Some(b"z\n")),
            ("renamed.txt", Some(b"o\n")),
            ("src/lib.rs", Some(b"pub fn b() {}\n")),
        ];
        s.on_main("new", &new);
        let theirs = s.dir.join("main-new");
        std::fs::remove_dir_all(theirs.join("link")).unwrap();
        symlink("src", theirs.join("link")).unwrap();
        std::fs::remove_dir(theirs.join("sub")).unwrap();
        sh_git(&theirs, &["add", "-A"]);
        let to = format!("160000,{},quiet", "1".repeat(40));
        sh_git(&theirs, &["update-index", "--cacheinfo", &to]);
        sh_git(&theirs, &["commit", "-q", "-m", "捷徑"]);
        sh_git(&theirs, &["push", "-q", "origin", "main"]);
        let tip = sh_git(&theirs, &["rev-parse", "HEAD"]).trim().to_string();
        sh_git(
            &s.user,
            &["fetch", "-q", "--no-recurse-submodules", "origin"],
        );
        write(&s, "README.md", "我改的\n");
        write(&s, "mine.txt", "我加的\n");
        sh_git(&s.user, &["add", "mine.txt"]);
        let step = format!(r#"{{"demo":{{"from":"{from}","to":"{tip}"}}}}"#);
        std::fs::write(note(&s), step).unwrap();
        stop(&s, &tip);
        assert_eq!(look(&s).unwrap_err().0, Why::Half, "{name}");
        let _ = std::fs::remove_file(s.user.join(".git/index.lock"));
        let listed = sh(&s, &half_steps(0, &from, &tip));
        assert!(!listed.contains("mine.txt"), "{name}：{listed}");
        // 停住之後你在會被換掉的資料夾裡加了檔：要列得出來，下一步會刪掉它。
        if name == "some" {
            for file in ["x/後來.txt", "z/後來.txt"] {
                write(&s, file, "我的\n");
                sh_git(&s.user, &["add", "-f", file]);
            }
            let listed = sh(&s, &half_steps(0, &from, &tip));
            let listed: BTreeSet<&str> = listed.lines().collect();
            assert!(
                listed.is_superset(&BTreeSet::from(["x/後來.txt", "z/後來.txt"])),
                "{listed:?}"
            );
            sh_git(&s.user, &["rm", "-q", "-f", "x/後來.txt", "z/後來.txt"]);
        }
        assert_eq!(sh(&s, &half_steps(1, &from, &tip)), "換好了\n", "{name}");
        assert_eq!(status(&s), " M README.md\nA  mine.txt\n", "{name}");
        assert_eq!(text(&s, "README.md"), "我改的\n");
        assert_eq!(text(&s, "mine.txt"), "我加的\n");
        assert_eq!(text(&s, "y 1.txt"), "你的\n", "{name}");
        assert_eq!(text(&s, "x/y"), "資料夾裡\n", "{name}");
        assert_eq!(text(&s, "src/a.rs"), "a\n", "{name}：順著捷徑刪到別處");
        assert!(s.user.join("link").is_symlink(), "{name}");
        assert_eq!(text(&s, "sub/work"), "沒提交\n", "{name}");
        let all = [
            "diff",
            "--cached",
            "--name-only",
            "--ignore-submodules=none",
        ];
        assert_eq!(sh_git(&s.user, &all), "mine.txt\n", "{name}");
        assert_eq!(look(&s), Ok((tip.clone(), false)), "{name}");
        // 其實沒動到檔就停的：旁邊有你的改動也認得出來，不說成做到一半。
        if name == "none" {
            let tip2 = s.on_main("more", &[("more.txt", Some(b"m"))]);
            let step = format!(r#"{{"demo":{{"from":"{tip}","to":"{tip2}"}}}}"#);
            std::fs::write(note(&s), step).unwrap();
            assert_eq!(look(&s), Ok((tip2, true)));
        }
    }
}
