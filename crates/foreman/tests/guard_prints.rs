//! 盯著的檔前後比（`guard/prints.rs`）：每一類位置改了都說得出是哪個檔；沒動、快取、提交過、換正式版、換模型都不算；
//! 每一種「不算」各有反例；比不出來當成有變；訊息最多三處、沒有控制字元。
//! 全部在暫存資料夾自己擺一套假的家目錄與 git，不碰真的設定檔與程式資料夾。
//! 保護不到：工人與背景程式什麼時候叫（tests/worker_prints.rs、run_checks.rs）、派工單挑哪些（tests/watch_tick.rs）、
//! 停電時起點檔寫一半（`write_json` 等磁碟，靠它的測試）。
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::too_many_lines)]

mod exec_file;
mod scratch;

use foreman::access::{CRONTAB, Known, known_path, save};
use foreman::guard::machine::{Machine, for_run, of_machine};
use foreman::guard::prints::{
    CALLED, Installed, Keeper, Spot, Stop, Watch, Who, before_path, watch_of,
};
use foreman::guard::{Place, PlaceKind};
use foreman_core::snapshot::fingerprint;
use std::fs::{create_dir_all, read_to_string, remove_dir_all, remove_file, rename, write};
use std::os::unix::fs::symlink;
use std::path::{Path, PathBuf};
use std::process::Command;

const JOB: i64 = 7;

/// 家目錄裡：`.claude/` 是使用者的 git（檢查程式、設定檔），`src/foreman/` 是控制程式的原始碼（也是 git），
/// AI 那份與控制程式那份各有 `.git`；`tools/` 排在 `sys/` 前面，都在找程式的 PATH 裡。
struct Scene {
    home: PathBuf,
    runs: PathBuf,
    work: PathBuf,
    control: PathBuf,
    watch: Watch,
}

fn git(dir: &Path, args: &[&str]) {
    let out = Command::new("git")
        .current_dir(dir)
        .args(["-c", "user.name=t", "-c", "user.email=t@example.invalid"])
        .args([
            "-c",
            "core.hooksPath=/dev/null",
            "-c",
            "commit.gpgsign=false",
        ])
        .args(args)
        .env("GIT_CONFIG_GLOBAL", "/dev/null")
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .output()
        .unwrap();
    let said = String::from_utf8_lossy(&out.stderr).into_owned();
    assert!(out.status.success(), "git {args:?}：{said}");
}

fn commit(dir: &Path) {
    git(dir, &["add", "-A"]);
    git(dir, &["commit", "-q", "--allow-empty", "-m", "x"]);
}

fn put(path: &Path, text: &str) {
    create_dir_all(path.parent().unwrap()).unwrap();
    write(path, text).unwrap();
}

const SETTINGS: &str = r#"{"model":"a","effortLevel":"low","hooks":{"x":1},"env":{"A":"1"}}"#;

fn scene(name: &str) -> Scene {
    let home = scratch::make("foreman-worker", &format!("prints-{name}"))
        .canonicalize()
        .unwrap();
    let runs = home.join("data/foreman.db-runs");
    let work = home.join("data/foreman.db-work/j7");
    let control = home.join("data/foreman.db-repos/j7");
    create_dir_all(&runs).unwrap();
    for dir in [&work, &control] {
        create_dir_all(dir).unwrap();
        put(&dir.join("a.txt"), "a\n");
        git(dir, &["init", "-q", "--template=", "-b", "main"]);
        commit(dir);
        put(&dir.join(".git/info/exclude"), "/x/\n");
    }
    let claude = home.join(".claude");
    put(&claude.join("hooks/gate.py"), "print(1)\n");
    put(&claude.join("hooks/sub/deep.py"), "print(2)\n");
    put(&claude.join("settings.json"), SETTINGS);
    put(&claude.join(".gitignore"), "settings.local.json\n");
    exec_file::write(&claude.join("hooks/run.sh"), "#!/bin/sh\n");
    git(&claude, &["init", "-q", "--template=", "-b", "main"]);
    commit(&claude);
    put(&claude.join("settings.local.json"), "{}");
    let source = home.join("src/foreman");
    put(&source.join("tables/t.toml"), "t\n");
    put(&source.join(".gitignore"), "/target\n");
    git(&source, &["init", "-q", "--template=", "-b", "main"]);
    commit(&source);
    create_dir_all(home.join("app")).unwrap();
    exec_file::write(&home.join("app/foreman"), "v1");
    put(
        &home.join(".config/systemd/user/foreman.service"),
        "[Unit]\n",
    );
    put(&home.join(".config/git/config"), "[user]\n");
    put(&home.join(".config/git/credentials"), "secret");
    git(
        &home.join(".config/git"),
        &["init", "-q", "--template=", "-b", "main"],
    );
    commit(&home.join(".config/git"));
    create_dir_all(home.join("tools")).unwrap();
    create_dir_all(home.join("sys")).unwrap();
    for name in ["git", "gh", "gitleaks", "claude"] {
        exec_file::write(&home.join("sys").join(name), "#!/bin/sh\n");
    }
    let path_env = format!("{0}/tools:{0}/sys", home.display());
    let mut own = of_machine(&Machine {
        home: home.clone(),
        db: home.join("data/foreman.db"),
        exe: home.join("app/foreman"),
        tables: source.join("tables"),
        ledger: None,
        backups: None,
        path_env: path_env.clone(),
        gitleaks: Some(home.join("sys/gitleaks")),
        claude_dir: claude.clone(),
        config_home: None,
        data_home: None,
    });
    own.push(Place::write_only(
        claude.join("hooks"),
        "檢查程式",
        PlaceKind::OldTools,
        true,
    ));
    let watch = watch_of(
        &for_run(&home, &own, Some(&work)),
        &home,
        &work,
        Some(&control),
        path_env,
        Some(Installed::of(
            &home.join("app/foreman"),
            &home.join("data/foreman.db"),
            &source.join("tables"),
        )),
    );
    Scene {
        home,
        runs,
        work,
        control,
        watch,
    }
}

impl Scene {
    fn keeper(&self, run: u64) -> Keeper {
        Keeper::new(&self.runs, JOB, run, Who::Ai, Some(&self.watch))
    }

    /// 記起點、做 `change`、再比。
    fn after(&self, change: impl FnOnce(&Scene)) -> Result<(), Stop> {
        let k = self.keeper(1);
        k.take().unwrap();
        change(self);
        let got = k.check();
        assert!(k.compared());
        got
    }
}

/// 換版腳本在裝之前記的那一行：`text` 這份內容的指紋。
fn note(s: &Scene, text: &str) {
    put(
        &s.home.join("data/foreman.db.installed-sha256"),
        &format!("{}  target/release/foreman\n", fingerprint(text.as_bytes())),
    );
}

/// 只改給比對看的檔，不會拿來執行（登記在 tests/exec_file_only.rs）。
fn chmod(at: &Path, mode: &str) {
    assert!(
        Command::new("chmod")
            .arg(mode)
            .arg(at)
            .status()
            .unwrap()
            .success()
    );
}

type Change = fn(&Scene);

/// 每一列自己一套場景：記起點、改、比；`want` 是原因裡要有的字，空的是不該停。
fn table(name: &str, rows: &[(&str, Change, &[&str])]) {
    let mut wrong = Vec::new();
    for (i, (what, change, want)) in rows.iter().enumerate() {
        let s = scene(&format!("{name}-{i}"));
        match (s.after(change), want.is_empty()) {
            (Ok(()), true) => {}
            (Ok(()), false) => wrong.push(format!("{what}：該停沒停")),
            (Err(stop), true) => wrong.push(format!("{what}：不該停：{}", stop.reason)),
            (Err(stop), false) => {
                for w in *want {
                    if !stop.reason.contains(w) {
                        wrong.push(format!("{what}：原因少了「{w}」：{}", stop.reason));
                    }
                }
                if stop.alert.is_none() {
                    wrong.push(format!("{what}：頁頂沒有字"));
                }
            }
        }
    }
    assert!(wrong.is_empty(), "\n{}", wrong.join("\n"));
}

/// 每一類位置改內容、多檔、少檔、換捷徑、改權限都看得出來。
#[test]
fn every_kind_of_place_is_seen() {
    table(
        "kinds",
        &[
            (
                "執行檔",
                |s| put(&s.home.join("app/foreman"), "bad"),
                &["app/foreman（內容變了）"],
            ),
            (
                "服務設定多一個檔",
                |s| put(&s.home.join(".config/systemd/user/x.service"), "x"),
                &["user/x.service（多出來的）", "變了 1 處"],
            ),
            (
                "你認得的登入鑰匙名單",
                |s| {
                    save(
                        &known_path(&s.home.join("data/foreman.db")),
                        Known::default(),
                    )
                    .unwrap()
                },
                &["foreman.db-known-access.json（多出來的）", "變了 1 處"],
            ),
            (
                "假的 crontab",
                |s| exec_file::write(&s.home.join("tools/crontab"), "#!/bin/sh\n"),
                &["crontab"],
            ),
            (
                "步驟表",
                |s| put(&s.home.join("src/foreman/tables/t.toml"), "u\n"),
                &["tables/t.toml（內容變了）"],
            ),
            (
                "git 全域設定",
                |s| put(&s.home.join(".config/git/config"), "[x]\n"),
                &[".config/git/config（"],
            ),
            (
                "本來不在的全域設定",
                |s| put(&s.home.join(".gitconfig"), "[x]\n"),
                &[".gitconfig（多出來的）"],
            ),
            (
                "檢查程式",
                |s| put(&s.home.join(".claude/hooks/sub/deep.py"), "x"),
                &["sub/deep.py（內容變了）"],
            ),
            (
                "檢查程式被刪",
                |s| remove_file(s.home.join(".claude/hooks/gate.py")).unwrap(),
                &["gate.py（不見了）"],
            ),
            (
                "設定檔的檢查設定",
                |s| {
                    put(
                        &s.home.join(".claude/settings.json"),
                        &SETTINGS.replace("\"x\":1", "\"x\":2"),
                    );
                },
                &["settings.json（內容變了）"],
            ),
            (
                "AI 那份 .claude",
                |s| put(&s.work.join(".claude/settings.local.json"), "{}"),
                &["j7/.claude/settings.local.json（多出來的）"],
            ),
            (
                "AI 那份 git 設定",
                |s| git(&s.work, &["config", "x.y", "z"]),
                &["foreman.db-work/j7/.git/config"],
            ),
            (
                "AI 那份 hooks",
                |s| put(&s.work.join(".git/hooks/pre-commit"), "x"),
                &[".git/hooks/pre-commit（多出來的）"],
            ),
            (
                "AI 那份 info",
                |s| put(&s.work.join(".git/info/attributes"), "x"),
                &["info/attributes"],
            ),
            (
                "控制程式那份 git 設定",
                |s| git(&s.control, &["config", "x.y", "z"]),
                &["foreman.db-repos/j7/.git/config"],
            ),
            (
                "控制程式那份 hooks",
                |s| put(&s.control.join(".git/hooks/pre-push"), "x"),
                &["foreman.db-repos/j7/.git/hooks/pre-push"],
            ),
            (
                "commondir",
                |s| put(&s.work.join(".git/commondir"), "/x"),
                &[".git/commondir"],
            ),
            (
                "子模組的設定",
                |s| put(&s.work.join(".git/modules/a/b/config"), "x"),
                &["modules/a/b/config"],
            ),
            (
                "換成捷徑",
                |s| {
                    let f = s.home.join(".claude/hooks/gate.py");
                    rename(&f, s.home.join("copy.py")).unwrap();
                    symlink(s.home.join("copy.py"), &f).unwrap();
                },
                &["gate.py（變成捷徑"],
            ),
            (
                "整個 hooks 換成捷徑",
                |s| {
                    let d = s.home.join(".claude/hooks");
                    rename(&d, s.home.join("moved")).unwrap();
                    symlink(s.home.join("moved"), &d).unwrap();
                },
                &[".claude/hooks（"],
            ),
            (
                "換成管道不會卡住",
                |s| {
                    let f = s.home.join(".claude/hooks/gate.py");
                    remove_file(&f).unwrap();
                    assert!(Command::new("mkfifo").arg(&f).status().unwrap().success());
                },
                &["gate.py（看不出來）"],
            ),
        ],
    );
}

/// 沒動、執行就會變的、平常的 git 指令：都不停。登入檔不看、也不記指紋。
#[test]
fn ordinary_things_do_not_stop() {
    table(
        "quiet",
        &[
            ("什麼都沒動", |_| {}, &[]),
            (
                "快取",
                |s| {
                    put(&s.home.join(".claude/hooks/__pycache__/gate.pyc"), "x");
                    put(&s.home.join(".claude/hooks/.ruff_cache/a"), "x");
                },
                &[],
            ),
            (
                "平常的 git 指令",
                |s| {
                    put(&s.work.join("b.txt"), "b\n");
                    git(&s.work, &["status"]);
                    commit(&s.work);
                    git(&s.work, &["gc", "-q"]);
                    git(&s.work, &["update-server-info"]);
                    assert!(s.work.join(".git/info/refs").exists());
                },
                &[],
            ),
            (
                "子模組的物件",
                |s| put(&s.work.join(".git/modules/a/objects/00/x"), "x"),
                &[],
            ),
            (
                "登入檔",
                |s| put(&s.home.join(".config/git/credentials"), "new"),
                &[],
            ),
            (
                "空資料夾",
                |s| create_dir_all(s.work.join(".git/hooks")).unwrap(),
                &[],
            ),
        ],
    );
    let s = scene("quiet-key");
    s.keeper(1).take().unwrap();
    let text = read_to_string(before_path(&s.runs, JOB)).unwrap();
    let recorded = |p: &str| text.contains(&format!("\"{}\":{{", s.home.join(p).display()));
    assert!(recorded(".config/git/config"), "{text}");
    assert!(!recorded(".config/git/credentials"), "登入檔的指紋被記下來");
}

/// 三種平常的事不算，與各自的反例。
#[test]
fn committed_release_and_model_changes_are_excused() {
    fn hook(s: &Scene, name: &str) -> PathBuf {
        s.home.join(".claude/hooks").join(name)
    }
    fn save(s: &Scene) {
        commit(&s.home.join(".claude"));
    }
    table(
        "excused",
        &[
            (
                "提交過的修改、新檔、刪除、整個子資料夾刪掉",
                |s| {
                    put(&hook(s, "gate.py"), "print(9)\n");
                    put(&hook(s, "new.py"), "n\n");
                    remove_dir_all(hook(s, "sub")).unwrap();
                    save(s);
                },
                &[],
            ),
            (
                "提交過的設定檔",
                |s| {
                    put(
                        &s.home.join(".claude/settings.json"),
                        &SETTINGS.replace("\"x\":1", "\"x\":2"),
                    );
                    save(s);
                },
                &[],
            ),
            (
                "提交過的步驟表",
                |s| {
                    put(&s.home.join("src/foreman/tables/t.toml"), "u\n");
                    commit(&s.home.join("src/foreman"));
                },
                &[],
            ),
            (
                "盯著的資料夾自己就是一個 git，提交過",
                |s| {
                    put(&s.home.join(".config/git/config"), "[y]\n");
                    commit(&s.home.join(".config/git"));
                },
                &[],
            ),
            (
                "提交之後又改",
                |s| {
                    put(&hook(s, "gate.py"), "print(9)\n");
                    save(s);
                    put(&hook(s, "gate.py"), "print(10)\n");
                },
                &["gate.py（內容變了）", "變了 1 處"],
            ),
            (
                "拿掉執行權限",
                |s| {
                    // 內容交回原樣、只差權限：由沒有執行權限的檔蓋過去。
                    remove_file(hook(s, "run.sh")).unwrap();
                    put(&hook(s, "run.sh"), "#!/bin/sh\n");
                },
                &["run.sh（權限變了）"],
            ),
            (
                "換成指到同內容複本的捷徑、連捷徑一起提交",
                |s| {
                    put(&s.home.join("copy.py"), "print(1)\n");
                    remove_file(hook(s, "gate.py")).unwrap();
                    symlink(s.home.join("copy.py"), hook(s, "gate.py")).unwrap();
                    save(s);
                },
                &["gate.py（變成捷徑"],
            ),
            (
                "本來就沒進 git 的檔被刪",
                |s| {
                    remove_file(s.home.join(".claude/settings.local.json")).unwrap();
                },
                &["settings.local.json（不見了）"],
            ),
            (
                "刪掉檔，又讓最新提交讀不到",
                |s| {
                    remove_file(hook(s, "gate.py")).unwrap();
                    put(&s.home.join(".claude/.git/HEAD"), "ref: refs/heads/none\n");
                },
                &["gate.py（不見了）"],
            ),
            (
                "不在 git 裡的檔被刪",
                |s| {
                    remove_file(s.home.join(".config/systemd/user/foreman.service")).unwrap();
                },
                &["foreman.service（不見了）"],
            ),
            (
                "本來不在 git 裡，改完才開 git 提交",
                |s| {
                    put(&s.home.join(".config/systemd/user/foreman.service"), "bad");
                    let d = s.home.join(".config");
                    git(&d, &["init", "-q", "--template=", "-b", "main"]);
                    commit(&d);
                },
                &["foreman.service（內容變了）"],
            ),
            (
                "在底下另開一個 git 再提交",
                |s| {
                    put(&hook(s, "gate.py"), "bad");
                    git(
                        &s.home.join(".claude/hooks"),
                        &["init", "-q", "--template=", "-b", "main"],
                    );
                    commit(&s.home.join(".claude/hooks"));
                },
                &["gate.py（內容變了）"],
            ),
            (
                "AI 那份的設定就算提交了也停",
                |s| {
                    put(&s.work.join(".claude/settings.json"), "{}");
                    commit(&s.work);
                },
                &["j7/.claude/settings.json（多出來的）"],
            ),
            (
                "git 被換掉時，順便改了提交過的檔",
                |s| {
                    exec_file::write(&s.home.join("tools/git"), "#!/bin/sh\n");
                    put(&hook(s, "gate.py"), "print(9)\n");
                    save(s);
                },
                &[
                    "tools/git（現在找 git 會先找到這支，原本是 ",
                    "gate.py（內容變了）",
                    "變了 2 處",
                ],
            ),
            (
                "換正式版",
                |s| {
                    note(s, "v2");
                    exec_file::write(&s.home.join("app/foreman"), "v2");
                },
                &[],
            ),
            (
                "內容對得上，權限改成不能執行",
                |s| {
                    note(s, "v1");
                    chmod(&s.home.join("app/foreman"), "600");
                },
                &["app/foreman（"],
            ),
            (
                "內容對得上，權限改成誰都能改",
                |s| {
                    note(s, "v1");
                    chmod(&s.home.join("app/foreman"), "757");
                },
                &["app/foreman（"],
            ),
            (
                "內容對得上，多了特權",
                |s| {
                    note(s, "v1");
                    chmod(&s.home.join("app/foreman"), "4755");
                },
                &["app/foreman（"],
            ),
            (
                "換完正式版，執行檔又被換成別的",
                |s| {
                    note(s, "v2");
                    put(&s.home.join("app/foreman"), "v3");
                },
                &["app/foreman（內容變了）"],
            ),
            (
                "執行檔變了，沒有換版的紀錄（自己編、自己裝）",
                |s| {
                    put(&s.home.join("src/foreman/target/release/foreman"), "v2");
                    put(&s.home.join("app/foreman"), "v2");
                },
                &["app/foreman（內容變了）"],
            ),
            (
                "換版的紀錄是空的",
                |s| {
                    put(&s.home.join("data/foreman.db.installed-sha256"), "");
                    put(&s.home.join("app/foreman"), "v2");
                },
                &["app/foreman（內容變了）"],
            ),
            (
                "有換版的紀錄，執行檔不見了",
                |s| {
                    note(s, "v2");
                    remove_file(s.home.join("app/foreman")).unwrap();
                },
                &["app/foreman（不見了）"],
            ),
            (
                "別的檔改成跟換版紀錄對得上的內容",
                |s| {
                    note(s, "v2");
                    // 挑本來就能執行的：不能執行的會先被權限那條擋下，看不出有沒有比路徑。
                    exec_file::write(&hook(s, "run.sh"), "v2");
                },
                &["run.sh（內容變了）"],
            ),
            (
                "換模型、鍵的先後對調",
                |s| {
                    put(
                        &s.home.join(".claude/settings.json"),
                        r#"{"env":{"A":"1"},"modelSettings":{"b":1},"model":"b","hooks":{"x":1}}"#,
                    );
                },
                &[],
            ),
            (
                "換模型時順便動了檢查設定",
                |s| {
                    put(
                        &s.home.join(".claude/settings.json"),
                        r#"{"model":"b","hooks":{},"env":{"A":"1"}}"#,
                    );
                },
                &["settings.json（內容變了）"],
            ),
        ],
    );
}

/// 找程式：前面多一支、原本那支不見、捷徑換了指的地方；`claude` 指的地方換了不算（自動升版）。
#[test]
fn a_program_found_first_is_seen() {
    table(
        "finds",
        &[
            (
                "前面多一支 gitleaks",
                |s| {
                    exec_file::write(&s.home.join("tools/gitleaks"), "#!/bin/sh\n");
                },
                &[
                    "tools/gitleaks（現在找 gitleaks 會先找到這支，原本是 ",
                    "sys/gitleaks）",
                ],
            ),
            (
                "不能執行的不算",
                |s| put(&s.home.join("tools/git"), "x"),
                &[],
            ),
            (
                "原本沒有的",
                |s| {
                    exec_file::write(&s.home.join("tools/bash"), "#!/bin/sh\n");
                },
                &["tools/bash（現在找 bash 會找到這支，原本沒有）"],
            ),
            (
                "不見了",
                |s| remove_file(s.home.join("sys/gh")).unwrap(),
                &["現在找不到 gh"],
            ),
            (
                "換成捷徑",
                |s| {
                    rename(s.home.join("sys/gh"), s.home.join("gh2")).unwrap();
                    symlink(s.home.join("gh2"), s.home.join("sys/gh")).unwrap();
                },
                &["sys/gh（現在指到 "],
            ),
            (
                "claude 升版",
                |s| {
                    rename(s.home.join("sys/claude"), s.home.join("claude2")).unwrap();
                    symlink(s.home.join("claude2"), s.home.join("sys/claude")).unwrap();
                },
                &[],
            ),
        ],
    );
}

fn spot(path: PathBuf) -> Watch {
    Watch {
        spots: vec![Spot {
            path,
            committed_ok: false,
            settings: false,
        }],
        ..Watch::default()
    }
}

/// 超過 1 MiB 的只看狀態：內容換了、大小與修改時間都改回原樣，狀態時間照樣不同。
#[test]
fn big_files_are_seen_by_their_state() {
    let dir = scratch::make("foreman-worker", "prints-big");
    let big = dir.join("in/big");
    put(&big, &"a".repeat(1024 * 1024 + 1));
    let k = Keeper::new(&dir, JOB, 1, Who::Ai, Some(&spot(dir.join("in"))));
    k.take().unwrap();
    k.started();
    assert_eq!(k.check(), Ok(()), "沒動就不報");
    let stamp = std::fs::metadata(&big).unwrap().modified().unwrap();
    put(&big, &"b".repeat(1024 * 1024 + 1));
    let file = std::fs::File::options().write(true).open(&big).unwrap();
    file.set_modified(stamp).unwrap();
    drop(file);
    k.started();
    let stop = k.check().unwrap_err();
    assert!(
        stop.reason.contains("in/big（內容變了）"),
        "{}",
        stop.reason
    );
}

/// 停下的原因：最多列三處、其餘寫幾處；路徑裡的控制字元與改文字方向的字換成空白、太長留檔名那一頭。
#[test]
fn the_reason_is_short_and_readable() {
    let dir = scratch::make("foreman-worker", "prints-say");
    let place = dir.join("in");
    create_dir_all(&place).unwrap();
    let k = Keeper::new(&dir, JOB, 1, Who::Checks, Some(&spot(place.clone())));
    k.take().unwrap();
    put(&place.join("1\n\u{202e}x"), "");
    put(
        &place
            .join("2".repeat(150))
            .join("3".repeat(150))
            .join("end"),
        "",
    );
    for n in 5..8 {
        put(&place.join(n.to_string()), "");
    }
    let stop = k.check().unwrap_err();
    let alert = stop.alert.unwrap();
    for text in [&stop.reason, &alert] {
        assert!(text.contains("另有 2 處"), "{text}");
        assert!(
            !text.contains('\u{202e}') && !text.contains("1\n"),
            "{text}"
        );
    }
    assert!(
        alert.starts_with("第 7 件工作做到一半，盯著的檔被改了："),
        "{alert}"
    );
    assert!(stop.reason.contains("檢查結果先不算"), "{}", stop.reason);
    let lines: Vec<&str> = stop
        .reason
        .lines()
        .filter(|l| l.starts_with("- "))
        .collect();
    assert_eq!(lines.len(), 4, "{}", stop.reason);
    // 用夠長的一串認：暫存資料夾的名字有程序編號，短的數字會撞到。
    let long = lines.iter().find(|l| l.contains(&"2".repeat(20))).unwrap();
    assert!(
        long.contains("/end（多出來的）") && long.chars().count() <= 202,
        "{long}"
    );
}

/// 看不完：記起點時超過上限不往下做、不亮頁頂（還沒有東西被改）；做完後才超過當成有變。
#[test]
fn too_many_files_cannot_be_compared() {
    let dir = scratch::make("foreman-worker", "prints-many");
    let place = dir.join("in");
    create_dir_all(&place).unwrap();
    let k = Keeper::new(&dir, JOB, 1, Who::Ai, Some(&spot(place.clone())));
    k.take().unwrap();
    for n in 0..20_000 {
        write(place.join(n.to_string()), "").unwrap();
    }
    let stop = k.check().unwrap_err();
    assert!(
        stop.reason.contains("比不出有沒有被改") && stop.reason.contains("太多"),
        "{}",
        stop.reason
    );
    assert!(stop.alert.is_some());
    let next = Keeper::new(&dir, JOB, 2, Who::Ai, Some(&spot(place)));
    let stop = next.take().unwrap_err();
    assert!(
        stop.reason.contains("太多") && stop.alert.is_none(),
        "{stop:?}"
    );
    assert!(!next.compared() && next.check().is_ok(), "沒記起點就沒得比");
}

/// 單一檔沒權限讀：前後一樣不算變。
#[test]
fn an_unreadable_file_is_stable() {
    let dir = scratch::make("foreman-worker", "prints-unreadable");
    let file = dir.join("in/a");
    put(&file, "x");
    // 不自己設權限（tests/exec_file_only.rs 的規矩）：用 `install` 建一個誰都不能讀的檔。
    let made = Command::new("install")
        .args(["-m", "000", "/dev/null"])
        .arg(&file)
        .status()
        .unwrap();
    assert!(made.success());
    let k = Keeper::new(&dir, JOB, 1, Who::Ai, Some(&spot(dir.join("in"))));
    k.take().unwrap();
    assert_eq!(k.check(), Ok(()));
}

/// 上一次沒比完（沒有結果檔）的補比：有變停一次、之後不重報；沒變刪掉起點；起點讀不懂也只停一次。
#[test]
fn a_run_that_never_compared_is_compared_next_time() {
    use foreman::worker::message::{run_dir, write_finish};
    let s = scene("leftover");
    s.keeper(1).take().unwrap();
    put(&s.work.join(".claude/x"), "x");
    let two = s.keeper(2);
    let stop = two.leftover().unwrap_err();
    assert!(
        stop.reason.starts_with("從 ") && stop.reason.contains("那次開始到現在之間"),
        "{}",
        stop.reason
    );
    assert!(two.compared(), "這次的結果要寫比過了");
    // 第 2 次寫結果之前又被砍：第 3 次照樣報。
    assert!(s.keeper(3).leftover().is_err());
    let done = |run: u64, compared: bool| {
        let dir = run_dir(&s.runs, JOB, run);
        create_dir_all(&dir).unwrap();
        let mut f: foreman::worker::message::Finish = serde_json::from_str(
            r#"{"format":1,"run":1,"outcome":{"kind":"broken","reason":"x"}}"#,
        )
        .unwrap();
        f.compared = compared;
        write_finish(&dir, &f).unwrap();
    };
    done(3, false);
    assert!(s.keeper(4).leftover().is_err(), "結果沒寫比過了，要補比");
    done(4, true);
    let five = s.keeper(5);
    assert_eq!(five.leftover(), Ok(()), "按再試之後不重報");
    five.take().unwrap();
    // 沒變：起點刪掉，之後到記新起點之間改的不拿舊起點比。
    assert_eq!(s.keeper(6).leftover(), Ok(()));
    assert!(!before_path(&s.runs, JOB).exists());

    write(before_path(&s.runs, JOB), "{").unwrap();
    let stop = s.keeper(7).leftover().unwrap_err();
    assert!(stop.reason.contains("起點讀不懂"), "{}", stop.reason);
    done(7, true);
    assert_eq!(s.keeper(8).leftover(), Ok(()), "讀不懂只停一次");
}

/// 只比中間那一段（合併那格）：沒變就刪掉起點、交回結果；有變停下、留著起點；中間出錯不比、留著起點給下一次補比。
#[test]
fn around_compares_only_what_happens_inside() {
    let s = scene("around");
    let start = before_path(&s.runs, JOB);
    let k = s.keeper(1);
    assert_eq!(k.around(|| Ok(7)), Ok(Ok(7)));
    assert!(k.compared() && !start.exists(), "沒變要刪掉起點");
    put(&s.work.join(".claude/x"), "兩段之間改的不算");
    assert_eq!(k.around(|| Ok(8)), Ok(Ok(8)));

    let touch = || put(&s.work.join(".claude/y"), "y");
    assert_eq!(
        k.around(|| Err::<(), _>("被砍了".to_string())),
        Err("被砍了".to_string())
    );
    assert!(!k.compared() && start.exists(), "出錯不算比過");
    touch();
    assert!(s.keeper(2).leftover().is_err(), "下一次要補比");
    std::fs::remove_file(s.work.join(".claude/y")).unwrap();
    let k = s.keeper(3);
    let got = k.around(|| {
        touch();
        Ok(())
    });
    assert!(got.unwrap().unwrap_err().alert.is_some());
    assert!(k.compared() && start.exists());
}

/// 起點檔讀不懂：停下的原因與頁頂那句不帶檔的內容（AI 改得到它）；夾了不是文字的位元組也算讀不懂。
#[test]
fn a_bad_starting_point_is_not_quoted() {
    let s = scene("bad-before");
    let at = before_path(&s.runs, JOB);
    for (n, bad, want) in [
        (
            1,
            "sk-Ant0123 me@example.com\n\u{202e}abc",
            "不是認得的 JSON",
        ),
        (
            2,
            r#"{"format":1,"run":"sk-Ant0123 me@example.com"}"#,
            "欄位不對",
        ),
        (3, r#"{"format":2,"x":"sk-Ant0123"}"#, "格式號 2 不認得"),
    ] {
        write(&at, bad).unwrap();
        let stop = s.keeper(n).leftover().unwrap_err();
        for text in [&stop.reason, stop.alert.as_ref().unwrap()] {
            assert!(text.contains(want), "{text}");
            for w in ["sk-Ant", "me@", "\n", "\u{202e}"] {
                assert!(!text.contains(w), "{text}");
            }
        }
    }
    s.keeper(4).take().unwrap();
    let mut bytes = std::fs::read(&at).unwrap();
    let mark = b"\"worker_path\":\"";
    let n = bytes.windows(mark.len()).position(|w| w == mark).unwrap();
    bytes.insert(n + mark.len() + 1, 0xff);
    write(&at, bytes).unwrap();
    let stop = s.keeper(5).leftover().unwrap_err();
    assert!(stop.reason.contains("不是 UTF-8"), "{}", stop.reason);
}

/// 做完時起點不見了、被換成別次的：當成有變。
#[test]
fn a_missing_or_replaced_starting_point_counts_as_changed() {
    let s = scene("gone");
    let k = s.keeper(1);
    k.take().unwrap();
    remove_file(before_path(&s.runs, JOB)).unwrap();
    assert!(k.check().unwrap_err().reason.contains("起點不見了"));
    s.keeper(2).take().unwrap();
    k.started();
    assert!(k.check().unwrap_err().reason.contains("被換成別次的"));
}

/// 上層資料夾是捷徑（`~/.claude` 指到放設定的 git）、執行檔自己是捷徑：提交過的、換正式版一樣不停，沒提交照停。
#[test]
fn links_above_a_place_do_not_break_the_excuses() {
    let s = scene("above");
    let real = s.home.join("dotfiles");
    rename(s.home.join(".claude"), &real).unwrap();
    symlink(&real, s.home.join(".claude")).unwrap();
    rename(s.home.join("app/foreman"), s.home.join("app/real")).unwrap();
    symlink(s.home.join("app/real"), s.home.join("app/foreman")).unwrap();
    let k = s.keeper(1);
    k.take().unwrap();
    put(&real.join("hooks/gate.py"), "print(9)\n");
    put(
        &real.join("settings.json"),
        &SETTINGS.replace("\"x\":1", "\"x\":2"),
    );
    commit(&real);
    note(&s, "v2");
    put(&s.home.join("app/real"), "v2");
    assert_eq!(k.check(), Ok(()));
    put(&real.join("hooks/gate.py"), "print(10)\n");
    k.started();
    let stop = k.check().unwrap_err();
    assert!(
        stop.reason.contains("gate.py（內容變了）"),
        "{}",
        stop.reason
    );

    // 捷徑改指到同一個 git 裡另一份提交過的舊檔：不是使用者提交的新版，要停。
    put(&real.join("hooks/gate.py"), "print(9)\n");
    put(&real.join("old/hooks/gate.py"), "print(0)\n");
    commit(&real);
    k.take().unwrap();
    remove_file(s.home.join(".claude")).unwrap();
    symlink(real.join("old"), s.home.join(".claude")).unwrap();
    let stop = k.check().unwrap_err();
    assert!(
        stop.reason.contains("gate.py（內容變了）"),
        "{}",
        stop.reason
    );
}

/// AI 把檔換成讀不完的、把起點檔或上一次的結果檔換成管道：照樣很快停下，不卡住、不吃光記憶體。
#[test]
fn traps_do_not_hang_or_eat_memory() {
    use foreman::worker::message::{RESULT_FILE, run_dir};
    let fifo = |at: &Path| {
        let _ = remove_file(at);
        assert!(Command::new("mkfifo").arg(at).status().unwrap().success());
    };
    let s = scene("traps");
    let k = s.keeper(1);
    k.take().unwrap();
    let config = s.work.join(".git/config");
    remove_file(&config).unwrap();
    symlink("/proc/self/pagemap", &config).unwrap();
    let hook = s.home.join(".claude/hooks/gate.py");
    let big = std::fs::File::options().write(true).open(&hook).unwrap();
    big.set_len(3 << 30).unwrap();
    let stop = k.check().unwrap_err();
    assert!(
        stop.reason.contains("gate.py（內容變了）"),
        "{}",
        stop.reason
    );
    assert!(peak_kb() < 400_000, "吃了 {} kB", peak_kb());

    // 卡住的話由另一條執行緒等不到、測試紅，不會一直等。這個時限只認「永遠等不到」（管道、讀不完的檔），不量快慢；
    // 吃記憶體另外由 `peak_kb` 看。60 秒：最久的是下面解約 28 MB 起點檔那次，本機 0.7 秒，GitHub 的機器忙時超過 10 秒
    // （2026-12-23 上限是 10 時紅過）。又紅在這裡時，先看是不是真的有讀法會等，不要只加大。
    let (root, watch) = (s.runs.clone(), s.watch.clone());
    let leftover = move |run: u64| {
        let (tx, rx) = std::sync::mpsc::channel();
        let (root, watch) = (root.clone(), watch.clone());
        std::thread::spawn(move || {
            let k = Keeper::new(&root, JOB, run, Who::Ai, Some(&watch));
            let _ = tx.send(k.leftover());
        });
        rx.recv_timeout(std::time::Duration::from_secs(60))
            .expect("補比卡住")
    };
    let result = run_dir(&s.runs, JOB, 1).join(RESULT_FILE);
    create_dir_all(result.parent().unwrap()).unwrap();
    fifo(&result);
    assert!(leftover(2).is_err(), "結果檔是管道：當成沒比過");
    // 上面那次停下後，起點檔換成第 2 次的：下一次看的是第 2 次的結果檔。
    let second = run_dir(&s.runs, JOB, 2).join(RESULT_FILE);
    create_dir_all(second.parent().unwrap()).unwrap();
    let sparse = std::fs::File::create(&second).unwrap();
    sparse.set_len(3 << 30).unwrap();
    assert!(leftover(2).is_err(), "結果檔大得離譜：當成沒比過");
    fifo(&before_path(&s.runs, JOB));
    fifo(&s.runs.join(format!(".j{JOB}-prints.json.tmp")));
    assert!(leftover(3).unwrap_err().reason.contains("起點讀不懂"));
    // 不超過上限、但解開後會脹到近百倍的內容：結果檔、起點檔都不整份解開。
    let puffy = format!("[{}{{}}]", r#"{"":0},"#.repeat(1_500_000));
    write(&second, &puffy).unwrap();
    fifo(&before_path(&s.runs, JOB));
    assert!(leftover(2).is_err());
    remove_file(before_path(&s.runs, JOB)).unwrap();
    write(before_path(&s.runs, JOB), &puffy).unwrap();
    assert!(leftover(2).unwrap_err().reason.contains("起點讀不懂"));
    assert!(
        leftover(5).is_err(),
        "看的是第 2 次的結果檔：讀不懂當成沒比過"
    );
    // 格式都對，只在一筆裡多塞一欄很大的：一樣不先存成通用的結構。
    let extra = format!("[{}0]", r#"{"":0},"#.repeat(4_000_000));
    let watch = r#"{"spots":[],"skip":[],"path_env":""}"#;
    let file = format!(r#"{{"other":{{"what":"x","j":{extra}}}}}"#);
    let seen = format!(r#"{{"control_finds":{{}},"worker_finds":{{}},"files":{{"/x":{file}}}}}"#);
    let whole = format!(
        r#"{{"format":1,"run":1,"at":0,"watch":{watch},"worker_path":"","repos":{{}},"seen":{seen}}}"#
    );
    write(before_path(&s.runs, JOB), whole).unwrap();
    let reason = leftover(6).unwrap_err().reason;
    assert!(reason.contains("/x（不見了）"), "{reason}");
    // 換成資料夾：停一次，起點檔換回自己的，之後不再停在同一處。
    let before = before_path(&s.runs, JOB);
    remove_file(&before).unwrap();
    create_dir_all(before.join("x")).unwrap();
    assert!(leftover(4).unwrap_err().reason.contains("起點讀不懂"));
    assert!(before.is_file());
    assert!(peak_kb() < 400_000, "吃了 {} kB", peak_kb());
}

/// 這支測試程式到現在最多用過多少記憶體。
fn peak_kb() -> u64 {
    let status = read_to_string("/proc/self/status").unwrap();
    let peak = status
        .lines()
        .find_map(|l| l.strip_prefix("VmHWM:"))
        .unwrap();
    peak.trim().trim_end_matches(" kB").parse().unwrap()
}

/// 記次數的假 git 寫哪個檔。有設＝這支測試是自己起的那支子程序。
const GIT_LOG: &str = "FOREMAN_TEST_GIT_LOG";
/// 原本的 `PATH`：假 git 照它找真的 git。
const REAL_PATH: &str = "FOREMAN_TEST_REAL_PATH";

/// 多出很多沒提交的檔：不一個一個問 git，叫 git 的次數不跟著檔數變多。
/// 不用秒數判（機器慢時會誤紅）。`PATH` 是整支測試程式共用的，所以起自己一支子程序、只在那裡放假 git。
#[test]
fn many_uncommitted_files_are_compared_quickly() {
    if let Some(log) = std::env::var_os(GIT_LOG) {
        // 500 要比 `guard/prints.rs` 的 `ENOUGH`（問到幾處就不再問）大；那個上限調到 500 以上時，這裡跟著調大。
        let few = git_calls(Path::new(&log), 500);
        assert!(few > 0, "記次數的假 git 沒被叫到");
        let many = git_calls(Path::new(&log), 5_000);
        assert_eq!(many, few, "檔多了十倍，叫 git 的次數跟著變多");
        return;
    }
    let dir = scratch::make("foreman-worker", "count-git");
    exec_file::write(
        &dir.join("git"),
        &format!("#!/bin/sh\necho >> \"${GIT_LOG}\"\nPATH=\"${REAL_PATH}\"\nexec git \"$@\"\n"),
    );
    let path = std::env::var("PATH").unwrap();
    let out = Command::new(std::env::current_exe().unwrap())
        .args(["--exact", "many_uncommitted_files_are_compared_quickly"])
        .env(GIT_LOG, dir.join("log"))
        .env("PATH", format!("{}:{path}", dir.display()))
        .env(REAL_PATH, path)
        .output()
        .unwrap();
    // 兩段都印：不收輸出（`RUST_TEST_NOCAPTURE`）或子程序被中止時，原因在 stderr。
    let said = format!(
        "{}{}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
    // 名字對不上時一支都不跑、照樣成功，所以要看真的跑了一支。
    assert!(out.status.success() && said.contains("1 passed"), "{said}");
}

/// 多 `n` 個沒提交的檔之後，比一次叫了幾次 git。
fn git_calls(log: &Path, n: usize) -> usize {
    let s = scene(&format!("many-new-{n}"));
    let k = s.keeper(1);
    k.take().unwrap();
    for i in 0..n {
        write(s.home.join(".claude/hooks").join(format!("n{i}")), "").unwrap();
    }
    write(log, "").unwrap();
    let reason = k.check().unwrap_err().reason;
    assert!(reason.contains(&format!("變了 {n} 處")), "{reason}");
    read_to_string(log).unwrap().lines().count()
}

/// 派工單挑的：每一類都在；資料檔、登入檔、AI 自己的程式碼不在。
#[test]
fn only_steady_places_are_watched() {
    let s = scene("pick");
    let has = |p: PathBuf| s.watch.spots.iter().any(|x| x.path == p);
    let h = |p: &str| s.home.join(p);
    for p in [
        "app/foreman",
        ".config/systemd",
        "src/foreman/tables",
        ".gitconfig",
        ".config/git",
        ".claude/settings.json",
        ".claude/hooks",
        "sys/git",
        "sys/gh",
        "sys/gitleaks",
    ] {
        assert!(has(h(p)), "少了 {p}");
    }
    for p in [
        ".claude",
        ".git/config",
        ".git/hooks",
        ".git/info",
        ".git/modules",
        ".git/commondir",
    ] {
        assert!(has(s.work.join(p)), "AI 那份少了 {p}");
        assert_eq!(has(s.control.join(p)), p != ".claude", "控制程式那份 {p}");
    }
    for p in [
        "data/foreman.db",
        ".ssh",
        "tools",
        "sys",
        "sys/claude",
        "src/foreman",
        ".local/share/foreman",
    ] {
        assert!(!has(h(p)), "不該盯 {p}");
    }
    assert!(!has(s.work.clone()) && !has(s.work.join(".git")));
}

/// 原始碼裡照名字叫的程式都在 `CALLED`（多叫一支沒加進來就紅）。
#[test]
fn every_program_called_by_name_is_looked_up() {
    // 不盯的：`sleep` 只有假 AI 與升版檢查用；`/bin/sh` 是寫死的路徑。
    const SKIP: [&str; 2] = ["sleep", "/bin/sh"];
    fn walk(dir: &Path, out: &mut Vec<String>) {
        for e in std::fs::read_dir(dir).unwrap() {
            let p = e.unwrap().path();
            if p.is_dir() {
                walk(&p, out);
            } else if p.extension().is_some_and(|x| x == "rs") {
                let text = read_to_string(&p).unwrap();
                for part in text.split("Command::new(\"").skip(1) {
                    out.push(part.split('"').next().unwrap().to_string());
                }
            }
        }
    }
    let src = Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
    let mut names = Vec::new();
    walk(&src, &mut names);
    assert!(names.len() >= 4, "掃的地方不對：{names:?}");
    // 變數帶進去的三支。
    let service = read_to_string(src.join("worker/service.rs")).unwrap();
    assert!(service.contains(r#"with_programs("systemctl", "systemd-run")"#));
    names.extend(["systemctl", "systemd-run", CRONTAB.program].map(String::from));
    for n in names.iter().filter(|n| !SKIP.contains(&n.as_str())) {
        assert!(CALLED.contains(&n.as_str()), "{n} 要加進 prints::CALLED");
    }
}
