//! `foreman project set／list` 整支跑起來：印什麼、結束碼是幾、資料檔裡記了什麼；工人起的 AI 下這個指令不收；
//! 控制程式開著時一樣登記得進去（走指令通道）。
//!
//! 邊界：真的起編好的執行檔，repo 是這支測試在暫存資料夾自己造的（`git init`、一個提交、一份「遠端」）。
//! 每次起執行檔都把 `HOME`、`XDG_DATA_HOME` 指到暫存資料夾，碰不到使用者真的資料檔。
//! 造 repo 用的 git 在測試裡直接叫（測的是 foreman 讀不讀得對，不是怎麼造 repo）。
//! 保護不到：開資料夾那格照登記的內容找 repo（tests/workspace_git.rs、workspace_flow.rs）。
#![allow(clippy::unwrap_used, clippy::expect_used)]

mod store_common;

use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};
use store_common::{dump, temp_dir};

struct Out {
    code: Option<i32>,
    out: String,
    err: String,
}

/// 在 `dir` 跑 git（造測試用的 repo），失敗就紅。
fn git(dir: &Path, args: &[&str]) {
    let o = Command::new("git")
        .args([
            "-c",
            "user.name=t",
            "-c",
            "user.email=t@t",
            "-c",
            "init.defaultBranch=main",
        ])
        .args(args)
        .current_dir(dir)
        .env("GIT_CONFIG_GLOBAL", "/dev/null")
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .output()
        .unwrap();
    assert!(
        o.status.success(),
        "git {args:?}：{}",
        String::from_utf8_lossy(&o.stderr)
    );
}

struct Site {
    dir: PathBuf,
    db: PathBuf,
    /// 使用者的 repo：從 `origin`（同一個暫存資料夾裡的一份空 repo）複製來，有 `origin/HEAD`。
    repo: PathBuf,
    /// 沒有遠端、只有本機主分支的 repo。
    alone: PathBuf,
}

fn site(name: &str) -> Site {
    let dir = temp_dir(&format!("cli-project-{name}"));
    let origin = dir.join("origin.git");
    std::fs::create_dir_all(&origin).unwrap();
    git(&origin, &["init", "-q", "--bare"]);
    let seed = dir.join("seed");
    std::fs::create_dir_all(seed.join("scripts")).unwrap();
    std::fs::write(seed.join("README.md"), "示範\n").unwrap();
    std::fs::write(seed.join("scripts/check.sh"), "#!/bin/sh\n").unwrap();
    git(&seed, &["init", "-q"]);
    git(&seed, &["add", "-A"]);
    git(&seed, &["commit", "-q", "-m", "第一顆"]);
    git(&seed, &["push", "-q", origin.to_str().unwrap(), "main"]);
    git(&dir, &["clone", "-q", origin.to_str().unwrap(), "repo"]);
    let alone = dir.join("alone");
    std::fs::create_dir_all(&alone).unwrap();
    std::fs::write(alone.join("a.txt"), "a\n").unwrap();
    git(&alone, &["init", "-q", "-b", "trunk"]);
    git(&alone, &["add", "-A"]);
    git(&alone, &["commit", "-q", "-m", "一"]);
    Site {
        db: dir.join("f.db"),
        repo: dir.join("repo").canonicalize().unwrap(),
        alone: alone.canonicalize().unwrap(),
        dir,
    }
}

impl Site {
    fn command(&self, args: &[&str]) -> Command {
        let mut cmd = Command::new(env!("CARGO_BIN_EXE_foreman"));
        cmd.args(args)
            .arg("--db")
            .arg(&self.db)
            .env("HOME", &self.dir)
            .env("XDG_DATA_HOME", &self.dir)
            .env_remove("FOREMAN_JOB")
            .env_remove("FOREMAN_RUN")
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        cmd
    }

    fn run(&self, args: &[&str]) -> Out {
        out(self.command(args))
    }

    /// 當成 demo 已經查過、跑得起來。
    fn checked(&self) {
        store_common::mark_checked(&self.db, "demo");
    }

    fn rows(&self) -> Vec<String> {
        let conn = rusqlite::Connection::open(&self.db).unwrap();
        let mut stmt = conn
            .prepare("SELECT name, path, IFNULL(remote, '空'), branch, IFNULL(checks, '空') FROM projects ORDER BY name")
            .unwrap();
        stmt.query_map([], |r| {
            Ok((0..5)
                .map(|i| r.get::<_, String>(i).unwrap())
                .collect::<Vec<_>>()
                .join("|"))
        })
        .unwrap()
        .collect::<Result<_, _>>()
        .unwrap()
    }
}

fn out(mut cmd: Command) -> Out {
    let o = cmd.output().unwrap();
    Out {
        code: o.status.code(),
        out: String::from_utf8(o.stdout).unwrap(),
        err: String::from_utf8(o.stderr).unwrap(),
    }
}

/// 沒登記檢查腳本時，登記完印的那一句。
const NO_SCRIPT: &str = "沒登記檢查腳本，先不查跑不跑得起來：不改程式的工作（討論、量測）現在就開得了；要開改程式的，補一支再登記一次 --checks <腳本>\n";

#[test]
fn set_reads_branch_and_remote_from_the_repo_and_list_shows_it() {
    let s = site("set");
    let repo = s.repo.to_str().unwrap();
    let o = s.run(&[
        "project",
        "set",
        "demo",
        "--path",
        repo,
        "--checks",
        "scripts/check.sh",
    ]);
    assert_eq!(o.code, Some(0), "{}{}", o.out, o.err);
    let origin = s.dir.join("origin.git");
    let origin = origin.to_str().unwrap();
    let db = s.db.to_str().unwrap();
    assert_eq!(
        o.out,
        format!(
            "登記好了：demo　repo {repo}，主分支 main，遠端 {origin}\n檢查腳本：scripts/check.sh\n\
             開始查跑不跑得起來：工作 1（控制程式現在沒開，開了才會查）。結果看 foreman project list demo --db {db}\n"
        )
    );
    assert_eq!(
        s.rows(),
        [format!("demo|{repo}|{origin}|main|scripts/check.sh")]
    );

    // 同名的再登記一次是換掉：不用遠端、主分支自己給。
    let alone = s.alone.to_str().unwrap();
    let o = s.run(&[
        "project", "set", "demo", "--path", alone, "--local", "--branch", "trunk",
    ]);
    assert_eq!(o.code, Some(0), "{}{}", o.out, o.err);
    assert_eq!(
        o.out,
        format!(
            "登記好了：demo　repo {alone}，主分支 trunk，遠端 沒有（只用本機）\n\
             專案換了位置，上次登記的檢查腳本、先跑哪種、哪些檔算畫面、教訓檔、PR 標題的格式、換檔時不用等的程式沒有沿用；要用就加 --checks、--pick、--ui-paths、--lessons、--pr-title、--keep-running 再登記一次\n{NO_SCRIPT}"
        )
    );
    let o = s.run(&[
        "project",
        "set",
        "other",
        "--path",
        repo,
        "--remote",
        "https://example.com/o.git",
    ]);
    assert_eq!(o.code, Some(0), "{}{}", o.out, o.err);
    assert_eq!(
        s.rows(),
        [
            format!("demo|{alone}|空|trunk|空"),
            format!("other|{repo}|https://example.com/o.git|main|空"),
        ]
    );
    let o = s.run(&["project", "list"]);
    assert_eq!(o.code, Some(0), "{}", o.err);
    assert_eq!(
        o.out,
        format!(
            "demo　repo {alone}，主分支 trunk，遠端 沒有（只用本機），檢查腳本 還沒登記，畫面 還沒登記（改程式的工作會停下來等你登記）；自動開的小修要等你按〔開始〕；還不能開改程式的工作，正在查（工作 1）\n\
             other　repo {repo}，主分支 main，遠端 https://example.com/o.git，檢查腳本 還沒登記，畫面 還沒登記（改程式的工作會停下來等你登記）；自動開的小修要等你按〔開始〕；還不能開改程式的工作\n"
        )
    );
}

/// 沒有檢查腳本就不開「查專案」（查了一定不過，還會留一件工作在首頁等人）：沒給過、這次拿掉都是。
/// 這次沒給、沿用上次那支的照舊開：只看這次有沒有給 `--checks` 的話，只改遠端就不會重查。
#[test]
fn set_opens_the_check_only_when_there_is_a_script() {
    let s = site("no-script");
    let repo = s.repo.to_str().unwrap();
    let set = |more: &[&str]| {
        let o = s.run(&[&["project", "set", "demo", "--path", repo], more].concat());
        assert_eq!(o.code, Some(0), "{more:?}：{}{}", o.out, o.err);
        let conn = rusqlite::Connection::open(&s.db).unwrap();
        let sql = "SELECT count(*) FROM jobs";
        let jobs: i64 = conn.query_row(sql, [], |r| r.get(0)).unwrap();
        (o.out.ends_with(NO_SCRIPT), jobs)
    };
    assert_eq!(set(&[]), (true, 0), "沒給過");
    assert_eq!(set(&["--checks", "scripts/check.sh"]), (false, 1));
    let kept = set(&["--remote", "https://example.com/o.git"]);
    assert_eq!(kept, (false, 2), "沿用上次那支的，登記變了要重查");
    assert_eq!(set(&["--no-checks"]), (true, 2), "這次拿掉");
}

/// 新專案還沒對到主線：專案照樣登記，查專案不開、講要先下哪道指令；對好再查就開得成、掛那條。
#[test]
fn a_project_without_a_mainline_is_registered_but_not_checked_yet() {
    let s = site("no-line");
    let o = s.run(&["mainline", "set", "書店線"]);
    assert_eq!(o.code, Some(0), "{}{}", o.out, o.err);
    let (repo, db) = (s.repo.to_str().unwrap(), s.db.display());
    let script = ["--checks", "scripts/check.sh"];
    let set = [&["project", "set", "demo", "--path", repo], &script[..]].concat();
    let o = s.run(&set);
    assert_eq!(o.code, Some(1), "{}{}", o.out, o.err);
    assert_eq!(s.rows().len(), 1, "專案要照樣登記");
    let want = format!(
        "沒有照做：專案「demo」還沒對到主線。先 foreman mainline set <主線> --project demo --db {db}，再下一次\n\
         專案登記著，但查專案的工作沒開成；再下一次 foreman project check demo --db {db}\n"
    );
    assert!(o.out.ends_with(&want), "{}", o.out);
    let streams = || {
        let conn = rusqlite::Connection::open(&s.db).unwrap();
        let mut stmt = conn.prepare("SELECT stream FROM jobs").unwrap();
        let all = stmt.query_map([], |r| r.get(0)).unwrap();
        all.collect::<Result<Vec<Option<String>>, _>>().unwrap()
    };
    assert_eq!(streams(), []);
    s.run(&["mainline", "set", "書店線", "--project", "demo"]);
    let o = s.run(&["project", "check", "demo"]);
    assert_eq!(o.code, Some(0), "{}{}", o.out, o.err);
    assert_eq!(streams(), [Some("書店線".to_string())]);
}

/// 檢查腳本與先跑哪種沒給就沿用上次的，明說才清掉；主分支與遠端每次照 repo 重讀；專案換了位置不沿用、要說一聲。
#[test]
fn set_keeps_the_script_and_picks_unless_told_otherwise() {
    let s = site("keep");
    let (repo, alone) = (s.repo.to_str().unwrap(), s.alone.to_str().unwrap());
    let picks = || {
        let conn = rusqlite::Connection::open(&s.db).unwrap();
        let sql = "SELECT IFNULL(checks, '空') || '|' || IFNULL(pick, '空') FROM projects";
        conn.query_row(sql, [], |r| r.get::<_, String>(0)).unwrap()
    };
    let set = |path: &str, more: &[&str]| {
        let o = s.run(&[&["project", "set", "demo", "--path", path], more].concat());
        assert_eq!(o.code, Some(0), "{more:?}：{}{}", o.out, o.err);
        o.out
    };
    let kept = r#"scripts/check.sh|[{"paths":["web/"],"run":["web"]},{"paths":["todo/","tests/"],"run":["py","lint"]}]"#;
    let out = set(
        repo,
        &[
            "--checks",
            "scripts/check.sh",
            "--pick",
            "web/=web",
            "--pick",
            "todo/,tests/=py,lint",
        ],
    );
    assert!(
        out.contains(
            "檢查腳本：scripts/check.sh\n改了哪裡先跑哪種：web/ → web；todo/、tests/ → py、lint；其他全跑\n"
        ),
        "{out}"
    );
    assert_eq!(picks(), kept);
    set(repo, &["--remote", "https://example.com/o.git"]);
    assert_eq!(picks(), kept, "沒給的要沿用");
    let listed = s.run(&["project", "list"]).out;
    assert!(listed.contains("改了哪裡先跑哪種 web/ → web"), "{listed}");
    set(repo, &["--no-pick"]);
    assert_eq!(picks(), "scripts/check.sh|空");
    set(repo, &["--no-checks", "--pick", "web/=web"]);
    assert_eq!(picks(), r#"空|[{"paths":["web/"],"run":["web"]}]"#);

    let out = set(alone, &["--branch", "trunk"]);
    assert_eq!(picks(), "空|空", "換了位置不沿用");
    assert!(out.contains("專案換了位置"), "{out}");
    let out = set(alone, &["--branch", "trunk"]);
    assert!(!out.contains("專案換了位置"), "{out}");
}

/// 沿用的腳本已經從 repo 拿掉、`--pick` 寫錯、又給又不要：都不收，登記不動。
#[test]
fn set_refuses_a_gone_script_and_bad_picks() {
    let s = site("bad-pick");
    let repo = s.repo.to_str().unwrap();
    let set = |more: &[&str]| s.run(&[&["project", "set", "demo", "--path", repo], more].concat());
    let o = set(&["--checks", "scripts/check.sh", "--pick", "web/=web"]);
    assert_eq!(o.code, Some(0), "{}{}", o.out, o.err);
    let before = s.rows();
    for (bad, why) in [
        (&["--pick", "web/"][..], "要寫成 <路徑>=<種類>"),
        (&["--pick", "./web/=web"], "路徑「./web/」不行"),
        (&["--pick", "/web/=web"], "路徑「/web/」不行"),
        (&["--pick", "web/*=web"], "路徑「web/*」不行"),
        (&["--pick", "web/=Web"], "種類「Web」不行"),
        (&["--pick", "web/="], "種類「」不行"),
        (
            &["--pick", "web/=web", "--no-pick"],
            "--pick 與 --no-pick 只能給一個",
        ),
        (
            &["--checks", "scripts/check.sh", "--no-checks"],
            "--checks 與 --no-checks 只能給一個",
        ),
    ] {
        let o = set(bad);
        assert_eq!(o.code, Some(2), "{bad:?}：{}", o.out);
        assert!(o.err.contains(why), "{bad:?}：{}", o.err);
    }
    std::fs::remove_file(s.repo.join("scripts/check.sh")).unwrap();
    let o = set(&[]);
    assert_eq!(o.code, Some(2), "{}", o.out);
    assert!(
        o.err.contains("檢查腳本 scripts/check.sh 不在 repo 裡"),
        "{}",
        o.err
    );
    assert_eq!(s.rows(), before);
}

/// 哪些檔算畫面：沒登記、列出來的、沒有畫面三種，印的與列的都分得出來；沒給就沿用，寫錯與兩個都給不收。
/// 例子是找書那個專案真的會登記的幾條路徑。
#[test]
fn ui_paths_are_registered_kept_and_checked() {
    let s = site("ui");
    let repo = s.repo.to_str().unwrap();
    let set = |more: &[&str]| s.run(&[&["project", "set", "demo", "--path", repo], more].concat());
    let now = || {
        let conn = rusqlite::Connection::open(&s.db).unwrap();
        let sql = "SELECT IFNULL(ui_paths, '空') FROM projects";
        conn.query_row(sql, [], |r| r.get::<_, String>(0)).unwrap()
    };
    let listed = || s.run(&["project", "list"]).out;
    assert_eq!(set(&[]).code, Some(0));
    assert_eq!(now(), "空");
    assert!(listed().contains("畫面 還沒登記"), "{}", listed());
    let o = set(&["--ui-paths", "frontend/src/,frontend/index.html"]);
    assert!(
        o.out
            .contains("哪些檔算畫面：frontend/src/、frontend/index.html\n"),
        "{}{}",
        o.out,
        o.err
    );
    let kept = r#"["frontend/src/","frontend/index.html"]"#;
    assert_eq!(now(), kept);
    assert_eq!(set(&["--checks", "scripts/check.sh"]).code, Some(0));
    assert_eq!(now(), kept, "沒給的要沿用");
    for (bad, why) in [
        (
            &["--ui-paths", "/web/"][..],
            "--ui-paths 的路徑「/web/」不行",
        ),
        (&["--ui-paths", "web/,"], "--ui-paths 的路徑「」不行"),
        (
            &["--ui-paths", "web/", "--no-ui"],
            "--ui-paths 與 --no-ui 只能給一個",
        ),
    ] {
        let o = set(bad);
        assert_eq!(o.code, Some(2), "{bad:?}：{}", o.out);
        assert!(o.err.contains(why), "{bad:?}：{}", o.err);
        assert_eq!(now(), kept);
    }
    let o = set(&["--no-ui"]);
    assert!(
        o.out.contains("哪些檔算畫面：這個專案沒有畫面\n"),
        "{}",
        o.out
    );
    assert_eq!(now(), "[]");
    assert!(listed().contains("畫面 這個專案沒有畫面"), "{}", listed());
}

/// 教訓檔：登記、列出、沿用、換位置不沿用、取消；讀不到的不收、說原因。沿用的那份後來不見了，登記別的照收、說一聲。
/// 改這一樣不會重查專案（查一次要跑完整套測試）。
#[test]
fn lessons_are_registered_kept_and_dropped() {
    let s = site("lessons");
    let (repo, alone) = (s.repo.to_str().unwrap(), s.alone.to_str().unwrap());
    let set_at = |path: &str, more: &[&str]| {
        s.run(&[&["project", "set", "demo", "--path", path], more].concat())
    };
    let set = |more: &[&str]| set_at(repo, more);
    let ask = |sql: &str| {
        let conn = rusqlite::Connection::open(&s.db).unwrap();
        conn.query_row(sql, [], |r| r.get::<_, String>(0)).unwrap()
    };
    let now = || ask("SELECT IFNULL(lessons, '空') FROM projects");
    let jobs = || ask("SELECT CAST(count(*) AS TEXT) FROM jobs");
    let real = s.dir.canonicalize().unwrap().join("notes.md");
    std::fs::write(&real, "# 一\n- 二\n").unwrap();
    let link = s.dir.join("link.md");
    std::os::unix::fs::symlink(&real, &link).unwrap();
    let kept = real.to_str().unwrap();

    assert_eq!(set(&["--checks", "scripts/check.sh"]).code, Some(0));
    assert_eq!((now(), jobs()), ("空".to_string(), "1".to_string()));
    let o = set(&["--lessons", link.to_str().unwrap()]);
    let said = format!("教訓檔：{kept}（2 行）\n");
    assert!(o.out.contains(&said), "{}{}", o.out, o.err);
    assert_eq!(now(), kept, "存走到底的真正位置");
    assert_eq!(jobs(), "1", "正在查的那件還算數，不另開");
    s.checked();
    let listed = s.run(&["project", "list"]).out;
    assert!(listed.contains(&format!("，教訓檔 {kept}，")), "{listed}");
    let o = set(&[]);
    assert!(o.out.contains(&said), "{}", o.out);
    assert_eq!(now(), kept, "沒給的要沿用");

    std::fs::write(s.dir.join("empty.md"), "\n").unwrap();
    std::fs::write(s.dir.join("raw.md"), [0xff, 0xfe]).unwrap();
    for (bad, why) in [
        ("gone.md", "No such file"),
        ("seed", "不是一般的檔"),
        ("empty.md", "檔是空的"),
        ("raw.md", "不是 UTF-8 文字"),
    ] {
        let at = s.dir.join(bad);
        let o = set(&["--lessons", at.to_str().unwrap()]);
        assert_eq!(o.code, Some(2), "{bad}：{}", o.out);
        assert!(
            o.err.contains(why) && o.err.contains(bad),
            "{bad}：{}",
            o.err
        );
    }
    let o = set(&["--lessons", kept, "--no-lessons"]);
    assert_eq!(o.code, Some(2), "{}", o.out);
    assert!(
        o.err.contains("--lessons 與 --no-lessons 只能給一個"),
        "{}",
        o.err
    );
    assert_eq!(now(), kept, "寫錯的不動登記");

    std::fs::remove_file(&real).unwrap();
    let o = set(&["--no-ui"]);
    assert_eq!(o.code, Some(0), "{}", o.err);
    assert!(
        o.out
            .contains(&format!("教訓檔：{kept} 現在讀不到（No such file")),
        "{}",
        o.out
    );
    assert_eq!(now(), kept);
    assert_eq!(set(&["--no-lessons"]).code, Some(0));
    assert_eq!(
        (now(), jobs()),
        ("空".to_string(), "1".to_string()),
        "不重查"
    );

    std::fs::write(&real, "一\n").unwrap();
    assert_eq!(set(&["--lessons", kept]).code, Some(0));
    let o = set_at(alone, &["--branch", "trunk"]);
    assert!(
        o.out
            .contains("教訓檔、PR 標題的格式、換檔時不用等的程式沒有沿用"),
        "{}{}",
        o.out,
        o.err
    );
    assert_eq!(now(), "空", "換了位置不沿用");
}

/// PR 標題的格式：認得的才收、沒給沿用、換位置不沿用、清得掉、只改它不重查。
#[test]
fn the_pr_title_format_is_registered_kept_and_dropped() {
    let s = site("pr-title");
    let (repo, alone) = (s.repo.to_str().unwrap(), s.alone.to_str().unwrap());
    let set_at = |path: &str, more: &[&str]| {
        let mut args = vec!["project", "set", "demo", "--path", path, "--local"];
        args.extend(["--branch", if path == repo { "main" } else { "trunk" }]);
        args.extend(more);
        s.run(&args)
    };
    let list = || s.run(&["project", "list"]).out;
    let shown = "PR 標題的格式 type(範圍): 描述";

    let o = set_at(repo, &["--checks", "scripts/check.sh"]);
    assert_eq!(o.code, Some(0), "{}", o.err);
    assert!(!list().contains("PR 標題的格式"), "{}", list());

    let o = set_at(repo, &["--pr-title", "conventional"]);
    assert_eq!(o.code, Some(0), "{}", o.err);
    assert!(
        o.out.contains("PR 標題的格式：type(範圍): 描述"),
        "{}",
        o.out
    );
    // 跑檢查要用的沒變：正在查的那件照用，不另開一件。
    assert!(o.out.contains("正在查跑不跑得起來：工作 1"), "{}", o.out);
    assert!(list().contains(shown), "{}", list());

    for (more, why) in [
        (
            &["--pr-title", "gitmoji"][..],
            "--pr-title 不認得「gitmoji」",
        ),
        (
            &["--pr-title", "conventional", "--no-pr-title"][..],
            "--pr-title 與 --no-pr-title 只能給一個",
        ),
    ] {
        let o = set_at(repo, more);
        assert_eq!(o.code, Some(2), "{}", o.out);
        assert!(o.err.contains(why), "{}", o.err);
    }

    set_at(repo, &["--no-ui"]);
    assert!(list().contains(shown), "沒給就沿用：{}", list());
    set_at(repo, &["--no-pr-title"]);
    assert!(!list().contains("PR 標題的格式"), "{}", list());
    // 換位置要說一聲：只有這一樣沒沿用時也要說（別樣都先清掉、從沒登記過哪些檔算畫面的另一個專案）。
    let only = |path: &str, branch: &str, more: &[&str]| {
        let base = [
            "project", "set", "only", "--path", path, "--local", "--branch", branch,
        ];
        s.run(&[&base[..], more].concat())
    };
    only(repo, "main", &["--pr-title", "conventional"]);
    let o = only(alone, "trunk", &[]);
    assert!(
        o.out.contains("PR 標題的格式、換檔時不用等的程式沒有沿用"),
        "{}{}",
        o.out,
        o.err
    );
    set_at(repo, &["--pr-title", "conventional"]);
    // 停下時叫人照貼的那行登記指令要帶著它，不然專案換位置時照貼就掉了。
    let project = foreman::store::read::Reader::open(&s.db)
        .unwrap()
        .project("demo")
        .unwrap()
        .unwrap();
    let words = project.set_words().join(" ");
    assert!(words.contains("--pr-title conventional"), "{words}");
    set_at(alone, &[]);
    assert!(!list().contains("PR 標題的格式"), "{}", list());
}

/// 換檔時不用等的程式：登記、列出、沒給沿用、給了整份換掉、清得掉、換位置不沿用、只改它不重查。
#[test]
fn programs_not_waited_for_are_registered_kept_and_dropped() {
    let s = site("keep-running");
    let (repo, alone) = (s.repo.to_str().unwrap(), s.alone.to_str().unwrap());
    let set_at = |name: &str, path: &str, more: &[&str]| {
        let branch = if path == repo { "main" } else { "trunk" };
        let base = [
            "project", "set", name, "--path", path, "--local", "--branch", branch,
        ];
        s.run(&[&base[..], more].concat())
    };
    let set = |more: &[&str]| set_at("demo", repo, more);
    let project = || {
        let r = foreman::store::read::Reader::open(&s.db).unwrap();
        r.project("demo").unwrap().unwrap()
    };
    let now = || project().keep_running.map(|k| k.join(" "));
    let list = || s.run(&["project", "list"]).out;

    let o = set(&["--checks", "scripts/check.sh"]);
    assert_eq!(o.code, Some(0), "{}", o.err);
    assert!(!o.out.contains("不用等的程式"), "{}", o.out);
    assert!(!list().contains("換檔時不用等"), "{}", list());
    assert_eq!(now(), None);

    let o = set(&["--keep-running", "bin/,tools/serve.py"]);
    let said = "換檔時不用等的程式：bin/、tools/serve.py\n";
    assert!(o.out.contains(said), "{}{}", o.out, o.err);
    // 跑檢查要用的沒變：正在查的那件照用，不另開一件。
    assert!(o.out.contains("正在查跑不跑得起來：工作 1"), "{}", o.out);
    let shown = "，換檔時不用等 bin/、tools/serve.py，畫面";
    assert!(list().contains(shown), "{}", list());

    for (more, why) in [
        (
            &["--keep-running", "/bin/now"][..],
            "--keep-running 的路徑「/bin/now」不行",
        ),
        (
            &["--keep-running", "bin/,,x"][..],
            "--keep-running 的路徑「」不行",
        ),
        (&["--keep-running", ""][..], "--keep-running 的路徑「」不行"),
        (
            &["--keep-running", "bin/", "--no-keep-running"][..],
            "--keep-running 與 --no-keep-running 只能給一個",
        ),
    ] {
        let o = set(more);
        assert_eq!(o.code, Some(2), "{}", o.out);
        assert!(o.err.contains(why), "{}", o.err);
    }

    let o = set(&["--no-ui"]);
    assert!(o.out.contains(said), "沒給就沿用：{}", o.out);
    assert_eq!(now().as_deref(), Some("bin/ tools/serve.py"));
    set(&["--keep-running", "hooks/"]);
    assert_eq!(now().as_deref(), Some("hooks/"), "給了就整份換掉");
    let words = project().set_words().join(" ");
    assert!(words.contains("--keep-running hooks/"), "{words}");
    let o = set(&["--no-keep-running"]);
    assert!(!o.out.contains("不用等的程式"), "{}", o.out);
    assert_eq!(now(), None);

    // 換位置要說一聲：只有這一樣沒沿用時也要說。
    set_at("only", repo, &["--keep-running", "bin/"]);
    let o = set_at("only", alone, &[]);
    assert!(
        o.out.contains("換檔時不用等的程式沒有沿用"),
        "{}{}",
        o.out,
        o.err
    );
    assert!(!list().contains("換檔時不用等"), "{}", list());
}

/// 改到就等你本人按合併的檔：登記、列出、沒給沿用、換位置照樣沿用、清得掉、只改它不重查；寫錯的、對不到檔的整筆不登記。
#[test]
fn files_that_wait_for_you_are_registered_and_kept() {
    let s = site("only-you");
    let (repo, alone) = (s.repo.to_str().unwrap(), s.alone.to_str().unwrap());
    let set_at = |path: &str, more: &[&str]| {
        let base = ["project", "set", "demo", "--path", path];
        s.run(&[&base[..], more].concat())
    };
    let set = |more: &[&str]| set_at(repo, more);
    let project = || {
        let r = foreman::store::read::Reader::open(&s.db).unwrap();
        r.project("demo").unwrap().unwrap()
    };
    let now = || project().only_you.map(|k| k.join(" "));
    let list = || s.run(&["project", "list"]).out;

    let o = set(&["--checks", "scripts/check.sh"]);
    assert_eq!(o.code, Some(0), "{}", o.err);
    assert!(!o.out.contains("改到就等你"), "{}", o.out);
    assert!(!list().contains("改到就等你"), "{}", list());

    let o = set(&["--only-you", "scripts/,README*"]);
    let said = "改到就等你本人按〔合併〕：scripts/、README*\n";
    assert!(o.out.contains(said), "{}{}", o.out, o.err);
    // 跑檢查要用的沒變：正在查的那件照用，不另開一件。
    assert!(o.out.contains("正在查跑不跑得起來：工作 1"), "{}", o.out);
    let shown = "，改到就等你本人按〔合併〕 scripts/、README*，畫面";
    assert!(list().contains(shown), "{}", list());

    // 還沒進主分支的檔對不到：工作資料夾裡有也不算。
    std::fs::write(s.repo.join("new.txt"), "新\n").unwrap();
    for (given, why) in [
        ("/etc/passwd", "--only-you 的「/etc/passwd」不行"),
        (
            "scripts/../README.md",
            "--only-you 的「scripts/../README.md」不行",
        ),
        ("scripts/,,x", "--only-you 的「」不行"),
        ("", "--only-you 的「」不行"),
        ("**", "--only-you 的「**」不行"),
        (
            "scripts/,README*,scirpts/",
            "--only-you 的 scirpts/ 在主分支 main 上對不到任何檔",
        ),
        (
            "new.txt",
            "--only-you 的 new.txt 在主分支 main 上對不到任何檔",
        ),
        ("*.sh", "--only-you 的 *.sh 在主分支 main 上對不到任何檔"),
    ] {
        let o = set(&["--only-you", given]);
        assert_eq!(o.code, Some(2), "{given}：{}", o.out);
        assert!(o.err.contains(why), "{given}：{}", o.err);
        assert_eq!(now().as_deref(), Some("scripts/ README*"), "{given}");
    }
    let o = set(&["--only-you", "scripts/", "--no-only-you"]);
    assert!(
        o.err.contains("--only-you 與 --no-only-you 只能給一個"),
        "{}",
        o.err
    );

    let o = set(&["--no-ui"]);
    assert!(o.out.contains(said), "沒給就沿用：{}", o.out);
    // 照貼的那行不帶它：之後加長了，再貼一次舊的會變成改短。
    assert!(!project().set_words().join(" ").contains("--only-you"));
    set(&["--only-you", "scripts/"]);
    assert_eq!(now().as_deref(), Some("scripts/"), "給了就整份換掉");
    // 原本就有的不再查：檔之後刪了，照舊的登記還收。
    git(&s.repo, &["rm", "-q", "-r", "scripts"]);
    git(&s.repo, &["commit", "-q", "-m", "刪掉"]);
    git(&s.repo, &["push", "-q", "origin", "main"]);
    let o = set(&["--no-checks", "--only-you", "scripts/,README.md"]);
    assert_eq!(o.code, Some(0), "{}", o.err);

    // 換位置照樣沿用，對不到檔的說一聲；清掉要明講。
    let o = set_at(alone, &["--local", "--branch", "trunk"]);
    assert_eq!(
        now().as_deref(),
        Some("scripts/ README.md"),
        "{}{}",
        o.out,
        o.err
    );
    assert!(
        o.out
            .contains("這幾項在新的 repo 對不到檔：scripts/、README.md。"),
        "{}",
        o.out
    );
    let o = set_at(alone, &["--local", "--branch", "trunk", "--no-only-you"]);
    assert_eq!((o.code, now()), (Some(0), None), "{}", o.err);
    assert!(!list().contains("改到就等你"), "{}", list());
}

/// 編輯器裡的 AI 加得了、減不了；減的那次整筆不寫。同一個 repo 另取名字登記，看得到、也算進原本那份。
/// 控制程式開著的那條路見 `inbox_who.rs`。
#[test]
fn an_editor_ai_can_only_add_files_that_wait_for_you() {
    let s = site("only-you-who");
    let repo = s.repo.to_str().unwrap();
    let set = |who: &str, name: &str, more: &[&str]| {
        let base = ["project", "set", name, "--path", repo];
        let mut cmd = s.command(&[&base[..], more].concat());
        cmd.env("FOREMAN_TEST_AS", who);
        out(cmd)
    };
    let url = ["--remote", "https://github.com/o/demo"];
    let both = "scripts/,README.md";
    let o = set(
        "editor",
        "demo",
        &[&url[..], &["--only-you", "scripts/"]].concat(),
    );
    assert_eq!(o.code, Some(0), "{}", o.err);
    let o = set(
        "editor",
        "demo",
        &[&url[..], &["--only-you", both]].concat(),
    );
    assert_eq!(o.code, Some(0), "{}", o.err);

    let before = dump(&s.db);
    let other = ["--remote", "https://github.com/o/other"];
    for (more, gone) in [
        (
            [&url[..], &["--only-you", "scripts/"]].concat(),
            "README.md",
        ),
        (
            [&url[..], &["--no-only-you"]].concat(),
            "scripts/、README.md",
        ),
        (other.to_vec(), "scripts/、README.md"),
        (vec!["--local"], "scripts/、README.md"),
    ] {
        let o = set("editor", "demo", &more);
        assert_eq!(o.code, Some(2), "{more:?}：{}", o.out);
        let want = format!("不收：這樣登記之後，改到 {gone} 就不會等使用者按〔合併〕了。");
        assert!(o.err.contains(&want), "{more:?}：{}", o.err);
        assert_eq!(dump(&s.db), before, "{more:?}：不收卻寫了");
    }

    let o = set(
        "editor",
        "again",
        &["--remote", "git@github.com:O/Demo.git"],
    );
    let shown = "改到就等你本人按〔合併〕：scripts/、README.md\n";
    assert!(o.out.contains(shown), "{}{}", o.out, o.err);
    let o = set("person", "demo", &[&url[..], &["--no-only-you"]].concat());
    assert_eq!(o.code, Some(0), "{}", o.err);
    assert!(!o.out.contains("改到就等你"), "{}", o.out);
}

#[test]
fn list_before_anything_is_registered_says_so() {
    let s = site("empty");
    let o = s.run(&["project", "list"]);
    assert_eq!(
        (o.code, o.out.as_str()),
        (Some(0), "還沒登記任何專案（資料檔還沒建）\n"),
        "{}",
        o.err
    );
}

#[test]
fn every_problem_is_printed_at_once_and_nothing_is_written() {
    let s = site("bad");
    let sub = s.repo.join("scripts");
    // 不是最上層、主分支不存在、檢查腳本跑出 repo 外：三處一起印。
    let o = s.run(&[
        "project",
        "set",
        "demo",
        "--path",
        sub.to_str().unwrap(),
        "--branch",
        "nope",
        "--checks",
        "../../f.db",
    ]);
    assert_eq!(o.code, Some(2), "{}", o.out);
    let lines: Vec<&str> = o.err.lines().collect();
    assert_eq!(lines.len(), 3, "{}", o.err);
    assert!(lines[0].contains("不是 repo 的最上層"), "{}", o.err);
    assert!(lines[1].contains("repo 裡沒有分支 nope"), "{}", o.err);
    assert!(
        lines[2].contains("檢查腳本 ../../f.db 不在 repo 裡"),
        "{}",
        o.err
    );

    // 沒有 origin/HEAD 又沒給 --branch：要求給。
    let o = s.run(&[
        "project",
        "set",
        "demo",
        "--path",
        s.alone.to_str().unwrap(),
    ]);
    assert_eq!(o.code, Some(2));
    assert!(
        o.err
            .contains("讀不到主分支（origin/HEAD 沒設）：加 --branch"),
        "{}",
        o.err
    );
    // 不是 repo。
    let plain = s.dir.join("plain");
    std::fs::create_dir_all(&plain).unwrap();
    let o = s.run(&[
        "project",
        "set",
        "demo",
        "--path",
        plain.to_str().unwrap(),
        "--branch",
        "main",
    ]);
    assert_eq!(o.code, Some(2));
    assert!(o.err.contains("不是 git repo"), "{}", o.err);
    // 參數本身不對：印用法。
    let o = s.run(&[
        "project",
        "set",
        "--path",
        s.repo.to_str().unwrap(),
        "--remote",
        "x",
        "--local",
    ]);
    assert_eq!(o.code, Some(2));
    assert!(o.err.contains("project set 後面要接專案名"), "{}", o.err);
    assert!(
        o.err.contains("--remote 與 --local 只能給一個"),
        "{}",
        o.err
    );
    // 遠端網址空的、- 開頭的（之後會被 git 當成選項）登記時就擋。
    for bad in ["", "-oProxyCommand=x"] {
        let o = s.run(&[
            "project",
            "set",
            "demo",
            "--path",
            s.repo.to_str().unwrap(),
            "--remote",
            bad,
        ]);
        assert_eq!(o.code, Some(2), "「{bad}」：{}", o.out);
        assert!(o.err.contains("不能是空的、也不能用 - 開頭"), "{}", o.err);
    }
    assert!(!s.db.exists() || s.rows().is_empty(), "不該寫進任何一筆");
}

/// 新機器第一個指令就是登記專案：資料檔的資料夾還不在，先建好再寫。
#[test]
fn set_creates_the_folder_of_a_new_data_file() {
    let s = site("fresh");
    let db = s.dir.join("not-yet").join("deeper").join("f.db");
    let mut cmd = Command::new(env!("CARGO_BIN_EXE_foreman"));
    cmd.args(["project", "set", "demo", "--path"])
        .arg(&s.repo)
        .arg("--db")
        .arg(&db)
        .env("HOME", &s.dir)
        .env("XDG_DATA_HOME", &s.dir)
        .env_remove("FOREMAN_JOB")
        .env_remove("FOREMAN_RUN")
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    let o = out(cmd);
    assert_eq!(o.code, Some(0), "{}{}", o.out, o.err);
    assert!(o.out.contains("登記好了：demo"), "{}", o.out);
    assert!(db.exists());
}

#[test]
fn ai_started_by_a_worker_cannot_register_a_project() {
    let s = site("ai");
    for var in ["FOREMAN_JOB", "FOREMAN_RUN"] {
        let repo = s.repo.to_str().unwrap();
        let set = [
            "project",
            "set",
            "demo",
            "--path",
            repo,
            "--keep-running",
            "bin/",
        ];
        let mut cmd = s.command(&set);
        // 拿掉測試用的「當成誰」開關，照真的認法：環境裡有工人記號就是工作裡的 AI。
        cmd.env_remove("FOREMAN_TEST_AS").env(var, "3");
        let o = out(cmd);
        assert_eq!(o.code, Some(2), "{var}：{}", o.out);
        assert!(
            o.err
                .contains(&format!("不收：這是工作裡的 AI 下的指令（環境裡有 {var}）")),
            "{}",
            o.err
        );
    }
    assert!(!s.db.exists(), "AI 下的被擋，卻建出了資料檔");
    // 列出來看不受限制。
    let mut cmd = s.command(&["project", "list"]);
    cmd.env("FOREMAN_JOB", "3");
    assert_eq!(out(cmd).code, Some(0));
}

/// 自動開的小修不用等你按〔開始〕：指令誰都打不開，你本人與編輯器裡的 AI 關得了，工作裡的 AI 不行。
/// 改專案的其他登記不動它；專案換了位置或遠端變回要按，並說一聲：只比位置的話，編輯器裡的 AI 換掉遠端就能讓別的 repo 不等人就開工。
#[test]
fn nobody_turns_auto_start_on_by_command_and_a_moved_project_loses_it() {
    let s = site("auto-start");
    let (repo, alone) = (s.repo.to_str().unwrap(), s.alone.to_str().unwrap());
    let auto = |who: &str, on: &str| {
        let mut cmd = s.command(&["project", "auto-start", "demo", on]);
        cmd.env("FOREMAN_TEST_AS", who);
        out(cmd)
    };
    let ok = |args: &[&str]| {
        let o = s.run(args);
        assert_eq!(o.code, Some(0), "{args:?}：{}{}", o.out, o.err);
        o.out
    };
    let set = |more: &[&str]| ok(&[&["project", "set", "demo", "--path"], more].concat());
    ok(&["project", "set", "other", "--path", repo]);
    let o = auto("person", "--off");
    assert_eq!(o.code, Some(1), "{}", o.err);
    assert!(o.out.contains("專案 demo 還沒登記：先 "), "{}", o.out);
    set(&[repo]);

    let before = dump(&s.db);
    for who in ["person", "editor", "job"] {
        let o = auto(who, "--on");
        assert_eq!(o.code, Some(2), "{who}：{}", o.out);
        assert!(
            o.err.contains("現在每件自動開的小修都等你按〔開始〕"),
            "{}",
            o.err
        );
    }
    assert_eq!(dump(&s.db), before, "打不開，資料檔也沒變");
    // 沒有指令打得開：直接寫資料檔。
    let auto_on = || {
        let conn = rusqlite::Connection::open(&s.db).unwrap();
        let sql = "UPDATE projects SET auto_start = 1 WHERE name = 'demo'";
        assert_eq!(conn.execute(sql, []).unwrap(), 1);
    };
    let off = "自動開的小修要等你按〔開始〕";
    auto_on();
    assert_eq!(auto("job", "--off").code, Some(2));
    let list = ok(&["project", "list"]);
    let lines: Vec<&str> = list.lines().collect();
    assert!(lines[0].contains("不用等你按〔開始〕"), "{list}");
    assert!(lines[1].contains(off), "別的專案不受影響：{list}");
    let o = auto("editor", "--off");
    assert_eq!((o.code, o.out), (Some(0), format!("記好了：demo {off}\n")));
    assert!(!ok(&["project", "list"]).contains("不用等你按"));

    auto_on();
    set(&[repo, "--checks", "scripts/check.sh"]);
    assert!(ok(&["project", "list"]).contains("不用等你按"));
    let other = "https://example.com/other.git";
    for more in [
        &[repo, "--remote", other][..],
        &[alone, "--local", "--branch", "trunk"],
    ] {
        set(&[repo]);
        auto_on();
        let said = set(more);
        assert!(
            said.contains(&format!("專案換了位置或遠端，{off}")),
            "{said}"
        );
        assert!(!ok(&["project", "list"]).contains("不用等你按"));
    }

    for (args, want) in [
        (vec!["demo"], "要給 --off"),
        (vec!["demo", "--on", "--off"], "不收 --on"),
        (vec!["--off"], "後面要接一個專案名"),
    ] {
        let o = s.run(&[&["project", "auto-start"], &args[..]].concat());
        assert_eq!(o.code, Some(2));
        assert!(o.err.contains(want), "{args:?}：{}", o.err);
    }
}

/// 算自己的工具的專案在 `project list` 那行多一句，別的專案不寫；改其他登記不動它。
/// 換了遠端或位置，標記拿掉並說一聲，清單那句也不見。沒有指令標得上，跟資料檔改版一樣直接寫。
#[test]
fn an_own_tool_is_listed_and_a_moved_one_is_told_it_lost_the_mark() {
    let s = site("own-tool");
    let (repo, alone) = (s.repo.to_str().unwrap(), s.alone.to_str().unwrap());
    let ok = |args: &[&str]| {
        let o = s.run(args);
        assert_eq!(o.code, Some(0), "{args:?}：{}{}", o.out, o.err);
        o.out
    };
    let set = |more: &[&str]| ok(&[&["project", "set", "demo", "--path"], more].concat());
    let mark = || {
        let conn = rusqlite::Connection::open(&s.db).unwrap();
        let sql = "UPDATE projects SET own_tool = 1 WHERE name = 'demo'";
        assert_eq!(conn.execute(sql, []).unwrap(), 1);
    };
    let own = "算自己的工具（面板〔工具自己合〕開著時審過就自己合）；";
    let lost = "專案換了位置或遠端，不再算自己的工具";
    ok(&["project", "set", "other", "--path", repo]);
    set(&[repo]);
    assert!(!ok(&["project", "list"]).contains(own), "還沒標");
    mark();
    let list = ok(&["project", "list"]);
    let lines: Vec<&str> = list.lines().collect();
    assert!(lines[0].contains(own), "{list}");
    assert!(!lines[1].contains(own), "別的專案不寫：{list}");
    let said = set(&[repo, "--checks", "scripts/check.sh"]);
    assert!(!said.contains(lost), "{said}");
    assert!(ok(&["project", "list"]).contains(own));

    let other = "https://example.com/other.git";
    for more in [
        &[repo, "--remote", other][..],
        &[alone, "--local", "--branch", "trunk"],
    ] {
        set(&[repo]);
        mark();
        let said = set(more);
        assert!(said.contains(lost), "{said}");
        assert!(!ok(&["project", "list"]).contains(own));
    }
}

/// 專案換到別的 GitHub repo：還沒合併又帶著單號的工作要列出來，不然會關到新 repo 的同號單。
#[test]
fn moving_to_another_repo_lists_the_jobs_that_carry_an_issue() {
    let s = site("issue-moved");
    let repo = s.repo.to_str().unwrap();
    let set = |remote: &[&str]| {
        let o = s.run(&[&["project", "set", "demo", "--path", repo], remote].concat());
        assert_eq!(o.code, Some(0), "{}{}", o.out, o.err);
        o.out
    };
    let warned = "合併後可能關到新 repo 的同號單";
    let shop = ["--remote", "https://github.com/o/shop.git"];
    assert!(!set(&shop).contains(warned));
    let conn = rusqlite::Connection::open(&s.db).unwrap();
    // 只看工作那一列：步驟表、怎麼開的都不影響。
    let table = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tables/small-fix.toml");
    store_common::mark_checked(&s.db, "demo");
    for (title, issue) in [
        ("甲", Some("7")),
        ("乙", None),
        ("丙", Some("9")),
        ("丁", Some("11")),
    ] {
        let base = [
            "job",
            "new",
            table.to_str().unwrap(),
            "--project",
            "demo",
            "--title",
            title,
        ];
        let more = issue.map_or(vec![], |n| vec!["--issue", n]);
        let o = s.run(&[&base[..], &more].concat());
        assert_eq!(o.code, Some(0), "{}{}", o.out, o.err);
    }
    // 做完的、已經合併只剩收尾的都不會再關單，不列。
    for (title, status) in [
        ("丙", r#"{"kind":"done"}"#),
        (
            "丁",
            r#"{"kind":"waiting_you","step":0,"run":1,"why":{"kind":"wrap_up"}}"#,
        ),
    ] {
        let sql = "UPDATE jobs SET version = version + 1, state = json_set(state, '$.status', json(?1)) WHERE title = ?2";
        assert_eq!(conn.execute(sql, [status, title]).unwrap(), 1);
    }
    // 同一個 repo 換寫法、改成只用本機：不會關錯，不提醒。
    assert!(!set(&["--remote", "git@github.com:o/shop.git"]).contains(warned));
    assert!(!set(&["--local"]).contains(warned));
    set(&shop);
    let said = set(&["--remote", "https://github.com/o/other.git"]);
    assert!(
        said.contains(warned) && said.contains("同號單：工作 1（#7）。"),
        "{said}"
    );
}

/// 起好的控制程式；測試中途失敗也一定收掉。
struct Daemon(Child);

impl Drop for Daemon {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

#[test]
fn set_goes_through_the_inbox_while_the_control_program_runs() {
    let s = site("inbox");
    std::fs::create_dir_all(s.dir.join("t")).unwrap();
    // 控制程式要資料檔已經在：先在它沒開時登記一個。
    let alone = s.alone.to_str().unwrap();
    let o = s.run(&[
        "project", "set", "first", "--path", alone, "--branch", "trunk",
    ]);
    assert_eq!(o.code, Some(0), "{}{}", o.out, o.err);
    let log = s.dir.join("run.out");
    let ledger = s.dir.join("ledger");
    let tables = s.dir.join("t");
    let mut cmd = s.command(&[
        "run",
        "--web-port",
        "0",
        "--every",
        "100",
        "--ledger",
        ledger.to_str().unwrap(),
        "--tables",
        tables.to_str().unwrap(),
    ]);
    cmd.stdout(Stdio::from(std::fs::File::create(&log).unwrap()));
    let _daemon = Daemon(cmd.spawn().unwrap());
    let start = Instant::now();
    while !std::fs::read_to_string(&log)
        .unwrap_or_default()
        .contains("指令通道：")
    {
        assert!(
            start.elapsed() < Duration::from_secs(10),
            "控制程式 10 秒還沒開好通道"
        );
        std::thread::sleep(Duration::from_millis(50));
    }
    let repo = s.repo.to_str().unwrap();
    let o = s.run(&["project", "set", "demo", "--path", repo]);
    assert_eq!(o.code, Some(0), "{}{}", o.out, o.err);
    assert!(o.out.starts_with("登記好了：demo"), "{}", o.out);
    let o = s.run(&["project", "list"]);
    let lines: Vec<&str> = o.out.lines().collect();
    assert_eq!(lines.len(), 2, "{}{}", o.out, o.err);
    assert!(
        lines[0].starts_with(&format!("demo　repo {repo}，主分支 main")),
        "{}",
        o.out
    );
    assert!(
        lines[1].starts_with(&format!("first　repo {alone}，主分支 trunk")),
        "{}",
        o.out
    );
    // 登記主線走同一條通道。
    let o = s.run(&["mainline", "set", "書店線", "--project", "demo"]);
    let want = "登記好了，新的一條：書店線，demo 沒寫主線的新工作都掛這條\n";
    assert_eq!((o.code, o.out.as_str()), (Some(0), want), "{}", o.err);
    // 設產出放哪也走同一條通道，回原本設的。
    let home = s.dir.join("demo-outputs");
    std::fs::create_dir_all(&home).unwrap();
    let h = home.to_str().unwrap();
    for was in ["原本沒設", &format!("原本 {h}/lines/")] {
        let o = s.run(&["project", "outputs", "demo", h]);
        assert_eq!(o.code, Some(0), "{}{}", o.out, o.err);
        assert!(o.out.contains(was), "{}", o.out);
    }
    let said = std::fs::read_to_string(&log).unwrap();
    assert!(said.contains("登記主線"), "沒有經過控制程式：{said}");
    assert!(said.contains("設產出放哪"), "沒有經過控制程式：{said}");
}

/// 各專案的產出放哪：設、列、改、清；認不得的專案名、給成 `lines`、資料夾不在、寫不進去都不收、資料檔不動。
/// 「不分專案」還沒有工作也認得，開過工作、沒登記 repo 的專案名也認得。拿掉 `try_home` 那列「寫不進去」會紅；
/// 拿掉認專案名那段「nope」那列會紅。
#[test]
fn outputs_are_set_listed_changed_and_cleared() {
    use std::os::unix::fs::PermissionsExt as _;
    let s = site("outputs");
    let alone = s.alone.to_str().unwrap();
    let o = s.run(&[
        "project", "set", "first", "--path", alone, "--branch", "trunk",
    ]);
    assert_eq!(o.code, Some(0), "{}{}", o.out, o.err);
    let o = s.run(&["project", "outputs"]);
    assert_eq!(o.code, Some(0), "{}", o.err);
    assert!(o.out.starts_with("還沒有專案設產出放哪"), "{}", o.out);
    let home = s.dir.join("tooling-outputs");
    let other = s.dir.join("other-outputs");
    let locked = s.dir.join("locked");
    for d in [&home, &other, &locked] {
        std::fs::create_dir_all(d).unwrap();
    }
    let (h, h2) = (home.to_str().unwrap(), other.to_str().unwrap());
    let refused = |args: &[&str], code: i32, says: &str| {
        let o = s.run(args);
        let text = format!("{}{}", o.out, o.err);
        assert_eq!(o.code, Some(code), "{args:?}：{text}");
        assert!(text.contains(says), "{args:?}：{text}");
        assert_eq!(table(&s.db), Vec::<String>::new(), "{args:?} 寫進了資料檔");
    };
    refused(
        &["project", "outputs", "nope", h],
        1,
        "沒有叫 nope 的專案（要登記過或開過工作）。認得的有：first",
    );
    let lines = home.join("lines");
    refused(
        &["project", "outputs", "first", lines.to_str().unwrap()],
        2,
        "要給它的上一層",
    );
    let gone = s.dir.join("gone");
    refused(
        &["project", "outputs", "first", gone.to_str().unwrap()],
        2,
        "讀不到",
    );
    std::fs::set_permissions(&locked, std::fs::Permissions::from_mode(0o555)).unwrap();
    refused(
        &["project", "outputs", "first", locked.to_str().unwrap()],
        2,
        "寫不進去",
    );
    refused(&["project", "outputs", "first"], 2, "<專案> --none");
    refused(
        &["project", "outputs", "first", h, "--none"],
        2,
        "不收 --none",
    );
    assert!(!lines.exists(), "沒收卻建了 lines/");

    let o = s.run(&["project", "outputs", "first", h]);
    let want = format!(
        "記好了：first 之後新工作的產出放在 {h}/lines/（原本沒設，放在控制程式 --outputs 那個資料夾底下）。已經開好的產出資料夾不搬\n"
    );
    assert_eq!(
        (o.code, o.out.as_str()),
        (Some(0), want.as_str()),
        "{}",
        o.err
    );
    assert_eq!(table(&s.db), vec![format!("first|{h}")]);
    // `lines/` 與暫存處留著，試寫的檔刪掉了。
    for d in [lines, home.join(".foreman-staging")] {
        let left: Vec<_> = std::fs::read_dir(&d).unwrap().collect();
        assert!(left.is_empty(), "{} 留了試寫的檔：{left:?}", d.display());
    }

    // 「不分專案」還沒有任何工作也收；開過工作、沒登記 repo 的專案名也收。
    let o = s.run(&["project", "outputs", "不分專案", h2]);
    assert_eq!(o.code, Some(0), "{}{}", o.out, o.err);
    {
        let w = foreman::store::writer::Writer::open(&s.db, store_common::clock()).unwrap();
        let mut job = store_common::new_job("練習的一件");
        job.project = "練習".to_string();
        w.handle().open_job(job).unwrap();
    }
    let o = s.run(&["project", "outputs", "練習", h2]);
    assert_eq!(o.code, Some(0), "{}{}", o.out, o.err);
    let o = s.run(&["project", "outputs"]);
    let want = format!(
        "first  {h}/lines/\n不分專案  {h2}/lines/\n練習  {h2}/lines/\n沒列的專案放在控制程式 --outputs 那個資料夾底下；已經開好的產出資料夾不會跟著改\n"
    );
    assert_eq!(
        (o.code, o.out.as_str()),
        (Some(0), want.as_str()),
        "{}",
        o.err
    );

    let o = s.run(&["project", "outputs", "first", h2]);
    assert_eq!(o.code, Some(0), "{}", o.err);
    assert!(o.out.contains(&format!("（原本 {h}/lines/）")), "{}", o.out);
    let o = s.run(&["project", "outputs", "first", "--none"]);
    let want = format!(
        "記好了：first 之後新工作的產出改回放控制程式 --outputs 那個資料夾底下（原本 {h2}/lines/）。已經開好的產出資料夾不搬\n"
    );
    assert_eq!(
        (o.code, o.out.as_str()),
        (Some(0), want.as_str()),
        "{}",
        o.err
    );
    let o = s.run(&["project", "outputs", "first", "--none"]);
    assert_eq!(o.code, Some(0), "{}", o.err);
    assert!(o.out.starts_with("本來就沒設：first"), "{}", o.out);
    assert_eq!(
        table(&s.db),
        vec![format!("不分專案|{h2}"), format!("練習|{h2}")]
    );
}

/// 工作裡的 AI 設不了產出位置，而且在試寫之前就擋：不替它建 `lines/`。列出來照准（AI 下的那一層由保護規則擋）。
#[test]
fn ai_started_by_a_worker_cannot_set_outputs() {
    let s = site("outputs-ai");
    let alone = s.alone.to_str().unwrap();
    let o = s.run(&[
        "project", "set", "first", "--path", alone, "--branch", "trunk",
    ]);
    assert_eq!(o.code, Some(0), "{}{}", o.out, o.err);
    let home = s.dir.join("out");
    std::fs::create_dir_all(&home).unwrap();
    let mut cmd = s.command(&["project", "outputs", "first", home.to_str().unwrap()]);
    cmd.env_remove("FOREMAN_TEST_AS").env("FOREMAN_JOB", "3");
    let o = out(cmd);
    assert_eq!(o.code, Some(2), "{}", o.out);
    assert!(
        o.err
            .contains("不收：這是工作裡的 AI 下的指令（環境裡有 FOREMAN_JOB）"),
        "{}",
        o.err
    );
    assert!(!home.join("lines").exists(), "被擋了還建 lines/");
    assert_eq!(table(&s.db), Vec::<String>::new());
}

/// `project_outputs` 每一列寫成「專案|資料夾」，照專案排。
fn table(db: &Path) -> Vec<String> {
    let conn = rusqlite::Connection::open(db).unwrap();
    let mut stmt = conn
        .prepare("SELECT project || '|' || dir FROM project_outputs ORDER BY project")
        .unwrap();
    stmt.query_map([], |r| r.get(0))
        .unwrap()
        .collect::<Result<_, _>>()
        .unwrap()
}

/// 落後主分支照合：AI 下打開不收、什麼都沒寫（已有的專案與新登記都一樣）；本人下的收、列表印出來；
/// 關掉誰都收；沒給就沿用；AI 換了位置或遠端變回關並說一聲，本人換位置同時打開照收；兩個一起給報錯。
#[test]
fn only_you_turn_merge_behind_on_and_another_repo_turns_it_off() {
    let s = site("merge-behind");
    let (repo, alone) = (s.repo.to_str().unwrap(), s.alone.to_str().unwrap());
    let set = |who: &str, name: &str, path: &str, more: &[&str]| {
        let base = ["project", "set", name, "--path", path];
        let mut cmd = s.command(&[&base[..], more].concat());
        cmd.env("FOREMAN_TEST_AS", who);
        out(cmd)
    };
    let on = |name: &str| {
        let r = foreman::store::read::Reader::open(&s.db).unwrap();
        r.project(name).unwrap().map(|p| p.merge_behind)
    };
    let list = || s.run(&["project", "list"]).out;
    let said = "落後主分支照合：主分支往前走、跟這件沒衝突時不併主分支、不重等檢查\n";
    let refused = "不收：打開之後主分支往前走也不重等檢查，只收使用者本人";

    // 新登記帶著打開：AI 下的不收、什麼都沒寫。
    for who in ["editor", "job"] {
        let o = set(who, "demo", repo, &["--merge-behind"]);
        assert_eq!(o.code, Some(2), "{who}：{}", o.out);
        assert_eq!(on("demo"), None, "{who}：不收卻寫了");
    }
    let o = set("editor", "demo", repo, &[]);
    assert_eq!((o.code, on("demo")), (Some(0), Some(false)), "{}", o.err);
    assert!(!o.out.contains("落後主分支照合"), "{}", o.out);
    // 已有的專案：AI 下打開不收，資料檔整個沒變。
    let before = dump(&s.db);
    let o = set("editor", "demo", repo, &["--merge-behind"]);
    assert_eq!(o.code, Some(2), "{}", o.out);
    assert!(o.err.contains(refused), "{}", o.err);
    assert_eq!(dump(&s.db), before, "不收卻寫了");

    // 本人下的收，列表印出來；照貼的那行不帶它。
    let o = set("person", "demo", repo, &["--merge-behind"]);
    assert_eq!((o.code, on("demo")), (Some(0), Some(true)), "{}", o.err);
    assert!(o.out.contains(said), "{}", o.out);
    assert!(
        list().contains("等你登記），落後主分支照合；自動開"),
        "{}",
        list()
    );
    let r = foreman::store::read::Reader::open(&s.db).unwrap();
    let words = r.project("demo").unwrap().unwrap().set_words().join(" ");
    assert!(!words.contains("--merge-behind"), "{words}");
    // 沒給就沿用（AI 下的也一樣）；開著再給一次也收。
    let o = set("editor", "demo", repo, &["--no-ui"]);
    assert_eq!((o.code, on("demo")), (Some(0), Some(true)), "{}", o.err);
    assert!(o.out.contains(said), "{}", o.out);
    let o = set("editor", "demo", repo, &["--merge-behind"]);
    assert_eq!((o.code, on("demo")), (Some(0), Some(true)), "{}", o.err);
    // 關掉誰都收。
    let o = set("editor", "demo", repo, &["--no-merge-behind"]);
    assert_eq!((o.code, on("demo")), (Some(0), Some(false)), "{}", o.err);
    assert!(!o.out.contains("落後主分支照合"), "{}", o.out);
    assert!(!list().contains("落後主分支照合"), "{}", list());

    // AI 換了遠端或位置（給了 --merge-behind 也一樣）：變回關、說一聲。
    let gone = "換了 repo，落後主分支照合已關掉：要開請使用者本人";
    for more in [
        &["--remote", "https://example.com/other.git"][..],
        &[
            "--remote",
            "https://example.com/other.git",
            "--merge-behind",
        ],
    ] {
        set("person", "demo", repo, &["--merge-behind"]);
        let o = set("editor", "demo", repo, more);
        assert_eq!(
            (o.code, on("demo")),
            (Some(0), Some(false)),
            "{more:?}：{}",
            o.err
        );
        assert!(o.out.contains(gone), "{more:?}：{}", o.out);
    }
    set("person", "demo", repo, &["--merge-behind"]);
    let o = set("editor", "demo", alone, &["--local", "--branch", "trunk"]);
    assert_eq!((o.code, on("demo")), (Some(0), Some(false)), "{}", o.err);
    assert!(o.out.contains(gone), "{}", o.out);
    // 本人換位置或只換遠端：沒給一樣變回關；同時給 --merge-behind 照樣打開。
    for more in [
        &["--remote", "https://example.com/other.git"][..],
        &["--local"],
    ] {
        set("person", "demo", repo, &["--merge-behind"]);
        let o = set("person", "demo", repo, more);
        assert_eq!(
            (o.code, on("demo")),
            (Some(0), Some(false)),
            "{more:?}：{}",
            o.err
        );
        assert!(o.out.contains(gone), "{more:?}：{}", o.out);
    }
    set("person", "demo", repo, &["--merge-behind"]);
    let o = set("person", "demo", alone, &["--local", "--branch", "trunk"]);
    assert_eq!((o.code, on("demo")), (Some(0), Some(false)), "{}", o.err);
    assert!(o.out.contains(gone), "{}", o.out);
    let o = set(
        "person",
        "demo",
        repo,
        &[
            "--remote",
            "https://example.com/other.git",
            "--merge-behind",
        ],
    );
    assert_eq!((o.code, on("demo")), (Some(0), Some(true)), "{}", o.err);

    let o = set(
        "person",
        "demo",
        repo,
        &["--merge-behind", "--no-merge-behind"],
    );
    assert_eq!(o.code, Some(2));
    assert!(
        o.err
            .contains("--merge-behind 與 --no-merge-behind 只能給一個"),
        "{}",
        o.err
    );
}
