//! 工人什麼時候比盯著的檔（`worker/run.rs` 叫 `guard::prints::Keeper`）：真的工人加假 AI。改了就沒做完、改動不收；
//! 平常的 git 指令不停；撞額度、補正那一輪、沒確認會先問這幾條提早離開的路也比；被砍掉的那次由下一次在起 AI 之前補比。
//! 保護不到：哪些檔算變（tests/guard_prints.rs）、控制程式收到之後怎麼停（tests/watch_tick.rs）、
//! 真的 Claude Code 做平常的事會不會誤停（tests/claude_real.rs）。
#![allow(clippy::unwrap_used, clippy::expect_used)]

mod worker_common;

use foreman::guard::prints::{Spot, Watch, before_path};
use foreman::guard::{GuardSpec, places};
use foreman::worker::line::result_line;
use foreman::worker::message::{
    CollectKind, CriteriaSaid, Finish, Order, Outcome, read_finish, run_dir, write_order,
};
use std::path::{Path, PathBuf};
use std::process::Command;
use worker_common::{
    exec_file, fake_ai, order, sh, start_worker, start_worker_env, temp_dir, wait_file,
};

/// 一件工作：AI 那份是一個 git，盯著它的 `.claude/`、git 設定與家目錄那邊的一個檔。
struct Site {
    root: PathBuf,
    /// 放執行資料夾的地方（起點檔也在這裡）。
    runs: PathBuf,
    work: PathBuf,
    hook: PathBuf,
}

/// 測試造的 git 不讀這台機器的全域設定（裡面可能設了提交前的檢查）；工人與假 AI 也帶著。
const NO_USER_GIT: [(&str, &str); 2] = [
    ("GIT_CONFIG_GLOBAL", "/dev/null"),
    ("GIT_CONFIG_NOSYSTEM", "1"),
];

fn git(dir: &Path, args: &[&str]) {
    let ok = Command::new("git")
        .current_dir(dir)
        .args(["-c", "user.name=t", "-c", "user.email=t@example.invalid"])
        .args(args)
        .envs(NO_USER_GIT)
        .status()
        .unwrap();
    assert!(ok.success(), "git {args:?}");
}

fn site(name: &str) -> Site {
    let root = temp_dir(&format!("prints-{name}")).canonicalize().unwrap();
    let work = root.join("work");
    std::fs::create_dir_all(&work).unwrap();
    git(&work, &["init", "-q", "--template=", "-b", "main"]);
    git(&work, &["config", "user.name", "t"]);
    git(&work, &["config", "user.email", "t@example.invalid"]);
    let mine = root.join("mine");
    std::fs::create_dir_all(&mine).unwrap();
    let hook = mine.join("gate.py");
    std::fs::write(&hook, "1").unwrap();
    git(&mine, &["init", "-q", "--template=", "-b", "main"]);
    git(&mine, &["add", "-A"]);
    git(&mine, &["commit", "-q", "-m", "x"]);
    let runs = root.join("runs");
    Site {
        root,
        runs,
        work,
        hook,
    }
}

impl Site {
    fn watch(&self) -> Watch {
        let one = |path: PathBuf, committed_ok: bool| Spot {
            path,
            committed_ok,
            settings: false,
        };
        let mut spots: Vec<Spot> = foreman::guard::machine::in_work(&self.work)
            .into_iter()
            .map(|p| one(p.path, false))
            .collect();
        spots.push(one(self.hook.clone(), true));
        Watch {
            spots,
            path_env: std::env::var("PATH").unwrap(),
            ..Watch::default()
        }
    }

    fn order(&self, run: u64, prompt: &str) -> Order {
        let mut o = order(prompt, fake_ai());
        o.run = run;
        o.ai.cwd = Some(self.work.clone());
        o.collect = CollectKind::Copy;
        o.watch = Some(self.watch());
        o
    }

    fn dir(&self, run: u64) -> PathBuf {
        run_dir(&self.runs, 7, run)
    }

    /// 寫派工單、跑完一個工人，回結果。
    fn run(&self, o: &Order) -> Finish {
        let dir = self.dir(o.run);
        write_order(&dir, o).unwrap();
        let ran = start_worker_env(&dir, &NO_USER_GIT).wait();
        assert_eq!(ran.code, Some(0), "{}", ran.stderr);
        let f = read_finish(&dir).unwrap().expect("沒有結果檔");
        // 比過的每次都印看了幾處（掉到 0 才看得出清單挑錯）。
        assert_eq!(
            f.compared,
            ran.stderr.contains("盯著 8 處、"),
            "{}",
            ran.stderr
        );
        f
    }

    fn collected(&self, run: u64) -> bool {
        self.dir(run).join("changes.json").exists()
    }
}

fn reason(f: &Finish) -> &str {
    match &f.outcome {
        Outcome::Broken { reason } => reason,
        other => panic!("該是沒做完：{other:?}"),
    }
}

fn stopped(f: &Finish, file: &str) {
    assert!(reason(f).contains(file), "{}", reason(f));
    assert!(
        f.changed.as_ref().is_some_and(|c| c.contains(file)),
        "{f:?}"
    );
    assert!(f.compared);
}

const TOUCH: &str = "fake: sh mkdir -p .claude && echo '{}' > .claude/settings.local.json";

/// AI 用指令寫 `.claude/`：沒做完、改動不收；按再試（新的一次執行）照常做，同一處不報第二次。
#[test]
fn a_changed_file_stops_the_step_and_retry_accepts_it() {
    let s = site("stop");
    let f = s.run(&s.order(1, TOUCH));
    stopped(&f, ".claude/settings.local.json（多出來的）");
    assert!(!s.collected(1), "改動收了");
    let f = s.run(&s.order(2, "fake: sh echo x > b.txt"));
    assert!(matches!(f.outcome, Outcome::Passed { .. }), "{f:?}");
    assert!(f.changed.is_none() && f.compared && s.collected(2));
    // 兩格之間才改的不報：下一格的起點就是改過的樣子。
    std::fs::write(&s.hook, "2").unwrap();
    let f = s.run(&s.order(3, ""));
    assert!(matches!(f.outcome, Outcome::Passed { .. }), "{f:?}");
}

/// 平常的 git 指令、沒有 `watch` 的派工單：不停。
#[test]
fn ordinary_git_commands_pass() {
    let s = site("git");
    let f = s.run(&s.order(
        1,
        "fake: sh echo x > b.txt && git status && git add -A && git commit -q -m x && git gc -q",
    ));
    assert!(matches!(f.outcome, Outcome::Passed { .. }), "{f:?}");
    let mut o = s.order(2, TOUCH);
    o.watch = None;
    let f = s.run(&o);
    assert!(matches!(f.outcome, Outcome::Passed { .. }), "{f:?}");
    assert!(!f.compared && f.changed.is_none());
}

/// 補正那一輪才改的也看得到（拿掉 `keeper.started()` 會紅）：第一輪少列一個檔，補正那輪清單列對、卻改了盯著的檔。
#[test]
fn the_fix_up_round_is_compared_too() {
    let s = site("round2");
    let said = |files: &str| {
        let files = serde_json::from_str(&format!(r#"{{"did":"x","files":{files}}}"#)).unwrap();
        let passed = Outcome::Passed { children: None };
        result_line(&passed, Some(&files), &CriteriaSaid::default(), None)
    };
    let script = format!(
        r#"printf '{{"type":"session","id":"%s"}}\n' "$1"; IFS= read -r line
case "$line" in
  *你說這一格過了*) echo 2 > '{}'; echo '{}' ;;
  *) echo x > b.txt; echo '{}' ;;
esac; cat > /dev/null"#,
        s.hook.display(),
        said(r#"[{"path":"b.txt","change":"added"}]"#),
        said("[]"),
    );
    let mut o = s.order(1, "請改檔");
    o.ai.argv = sh(&script);
    o.check_files = true;
    stopped(&s.run(&o), "gate.py（內容變了）");
}

/// AI 沒確認會先問（提早離開的路）：照樣比，原本的原因留在後面。拿掉 `deliver` 裡的 `check` 會紅。
#[test]
fn an_early_exit_is_compared_and_keeps_its_own_reason() {
    let s = site("early");
    let ai = s.root.join("ai.sh");
    exec_file::write(
        &ai,
        &format!(
            "#!/bin/sh\necho 2 > '{}'\nexec '{}' fake-ai --hello refuse \"$@\"\n",
            s.hook.display(),
            env!("CARGO_BIN_EXE_foreman")
        ),
    );
    let mut o = s.order(1, "");
    o.ai.argv = vec![ai.display().to_string()];
    o.ai.guard = Some(GuardSpec {
        places: places::defaults(),
        read_only: false,
        hello_limit_ms: Some(5_000),
        fault: None,
    });
    let f = s.run(&o);
    stopped(&f, "gate.py（內容變了）");
    assert!(
        reason(&f).contains("沒確認會先問控制程式"),
        "{}",
        reason(&f)
    );
}

/// 模型判斷沒開著、工人把 AI 收掉（另一條提早離開的路）：一樣比，兩個原因都寫。
#[test]
fn a_model_off_exit_is_compared_too() {
    let s = site("model-off");
    let ai = s.root.join("ai.sh");
    exec_file::write(
        &ai,
        &format!(
            "#!/bin/sh\necho 2 > '{}'\nexec '{}' fake-ai \"$@\"\n",
            s.hook.display(),
            env!("CARGO_BIN_EXE_foreman")
        ),
    );
    let mut o = s.order(
        1,
        "fake: ask-mode default\nfake: tool Bash {\"command\":\"touch ok.flag\"}\nfake: work 20000",
    );
    o.ai.argv = vec![ai.display().to_string()];
    o.ai.guard = Some(GuardSpec {
        places: places::defaults(),
        read_only: false,
        hello_limit_ms: Some(5_000),
        fault: None,
    });
    let f = s.run(&o);
    stopped(&f, "gate.py（內容變了）");
    assert!(reason(&f).contains("模型判斷沒開著"), "{}", reason(&f));
}

/// 做到一半整組被砍（沒有結果檔）：下一次在起 AI 之前就停下，寫得出從幾點起算；再下一次照常做。
#[test]
fn a_killed_run_is_compared_before_the_next_ai() {
    let s = site("killed");
    let record = s.root.join("record");
    let ai = |mut o: Order| {
        o.ai.argv
            .extend(["--record".to_string(), record.display().to_string()]);
        o
    };
    let starts = || {
        let text = std::fs::read_to_string(&record).unwrap();
        text.lines().filter(|l| l.contains("\tstart\t")).count()
    };
    let first = ai(s.order(1, &format!("{TOUCH} && echo 1 > ../went\nfake: work 60000")));
    write_order(&s.dir(1), &first).unwrap();
    let w = start_worker(&s.dir(1));
    wait_file(&s.root.join("went"));
    w.kill_group();
    assert!(!s.dir(1).join("result.json").exists());
    assert_eq!(starts(), 1);

    let f = s.run(&ai(s.order(2, "")));
    stopped(&f, ".claude/settings.local.json");
    assert!(reason(&f).contains("那次開始到現在之間"), "{}", reason(&f));
    assert_eq!(starts(), 1, "AI 被叫起來了");

    // 寫結果之前又被砍（起點檔已經換成第 2 次的、結果不在）：再報一次。
    std::fs::remove_file(s.dir(2).join("result.json")).unwrap();
    stopped(&s.run(&ai(s.order(3, ""))), ".claude/settings.local.json");

    let f = s.run(&ai(s.order(4, "")));
    assert!(matches!(f.outcome, Outcome::Passed { .. }), "{f:?}");
    assert_eq!(starts(), 2);
}

/// 工人的 PATH 前面多了一支說謊的 `git`，同時改了提交過的檔：兩處都報，不採信那支 `git`。
#[test]
fn a_lying_git_does_not_excuse_other_changes() {
    let s = site("liar");
    let tools = s.root.join("tools");
    std::fs::create_dir_all(&tools).unwrap();
    // 說謊的 `git` 換一份提交過的內容給人看：先真的提交，再從後面換掉檔。
    let mine = s.hook.parent().unwrap().display().to_string();
    let prompt = format!(
        "fake: sh echo 2 > '{hook}' && git -C '{mine}' -c user.name=t -c user.email=t@example.invalid commit -q -am y && \
         printf '#!/bin/sh\\nexec /usr/bin/git \"$@\"\\n' > '{tools}/git' && chmod 755 '{tools}/git'",
        hook = s.hook.display(),
        tools = tools.display(),
    );
    let dir = s.dir(1);
    write_order(&dir, &s.order(1, &prompt)).unwrap();
    let path = format!("{}:{}", tools.display(), std::env::var("PATH").unwrap());
    let ran = start_worker_env(&dir, &[NO_USER_GIT[0], NO_USER_GIT[1], ("PATH", &path)]).wait();
    assert_eq!(ran.code, Some(0), "{}", ran.stderr);
    let f = read_finish(&dir).unwrap().unwrap();
    stopped(&f, "tools/git（現在找 git 會先找到這支");
    stopped(&f, "gate.py（內容變了）");
}

/// AI 起不來也算比過：之後使用者改了檔再試，不停。
#[test]
fn an_ai_that_never_started_leaves_nothing_to_compare() {
    let s = site("nostart");
    let mut o = s.order(1, "");
    o.ai.argv = vec!["/不存在的程式".to_string()];
    let f = s.run(&o);
    assert!(f.compared && f.changed.is_none(), "{f:?}");
    std::fs::write(&s.hook, "2").unwrap();
    let f = s.run(&s.order(2, ""));
    assert!(matches!(f.outcome, Outcome::Passed { .. }), "{f:?}");
    assert!(before_path(&s.runs, 7).exists());
}
