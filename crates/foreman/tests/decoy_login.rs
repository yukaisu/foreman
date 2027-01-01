//! AI 拿到的 GitHub 登入是誘餌（`worker/decoy.rs`）：`gh`、`git` 都只拿得到它；環境有像金鑰的變數、
//! 誘餌被換成連結、寫不進去、派工單沒寫位置，工人都不起 AI。
//!
//! 邊界：經過真的 `foreman worker` 與真的 `gh`、`git`；AI 是一支 `sh` 腳本。派工單的環境用正式的 `claude_config` 組，不手抄。
//! 每支都清空環境，只放 `PATH`、`HOME`（暫存資料夾）與那支要的變數：不碰這台機器真的登入。`gh` 不連網路。
//! 保護不到：真的 Claude Code 會不會把環境改掉（`tests/claude_real.rs` 第 13 支，在本機跑）。
#![allow(clippy::unwrap_used, clippy::expect_used)]

mod claude_fake;
mod worker_common;

use foreman::cmd_run::claude_config;
use foreman::guard::{GuardSpec, places};
use foreman::worker::decoy;
use foreman::worker::message::{AiKind, Outcome, read_finish, write_order};
use foreman::worker::watch::Config;
use std::os::unix::fs::{MetadataExt, PermissionsExt, symlink};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};
use worker_common::{exec_file, temp_dir};

const FIXTURES: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/fixtures/claude");

struct Site {
    root: PathBuf,
    /// 派工單的 `GH_CONFIG_DIR`；`None` 是沒寫。
    decoy: Option<PathBuf>,
}

impl Site {
    fn new(name: &str) -> Site {
        let root = temp_dir(&format!("decoy-{name}"));
        std::fs::create_dir_all(root.join("home")).unwrap();
        std::fs::create_dir_all(root.join("work")).unwrap();
        let decoy = Some(root.join(decoy::DIR));
        Site { root, decoy }
    }

    fn dir(&self) -> PathBuf {
        self.root.join(decoy::DIR)
    }

    /// AI 起來留 `started`，照著下 `gh auth token`、`git credential fill`，把拿到的與環境變數的名字寫進檔，交「過」。
    /// 起工人（外面多帶 `env`）、等它結束，回結果。
    fn run(&self, env: &[(&str, &str)]) -> Outcome {
        let ai = self.root.join("claude");
        exec_file::write(
            &ai,
            &format!(
                "#!/bin/sh\nF='{FIXTURES}'\n\
                 if [ \"$1\" = auth ]; then cat \"$F/auth-status.json\"; exit 0; fi\n\
                 IFS= read -r line\n{hello}\
                 : > started\n\
                 env | sed 's/=.*//' > names.txt\n\
                 printf '%s\\n' \"$CLOUDSDK_CONFIG\" \"$BOTO_CONFIG\" \"$GOOGLE_APPLICATION_CREDENTIALS\" > cloud.txt\n\
                 gh auth token > gh.txt 2>&1\n\
                 printf 'protocol=https\\nhost=github.com\\n\\n' | git credential fill > git.txt 2>&1\n\
                 cat \"$F/init.jsonl\" \"$F/result-passed-handmade.jsonl\"; cat > /dev/null\n",
                hello = claude_fake::HELLO_SH
            ),
        );
        let path = std::env::var("PATH").unwrap();
        let mut config = Config::new(self.root.join("r"), self.root.join("w"), vec![], vec![]);
        let place = self.decoy.clone().unwrap_or_default();
        claude_config(&mut config, ai.to_str().unwrap(), &path, None, &place);
        if self.decoy.is_none() {
            config.ai_env.remove(decoy::ENV);
        }
        let mut order = worker_common::order("照下面做。", config.ai_argv);
        order.ai.kind = AiKind::ClaudeCode;
        order.ai.env = config.ai_env;
        // 派工單裡也寫了別的位置：`no_cloud` 要最後叫才蓋得過（`cloud_logins_point_nowhere` 驗）。
        for name in [
            "CLOUDSDK_CONFIG",
            "BOTO_CONFIG",
            "GOOGLE_APPLICATION_CREDENTIALS",
        ] {
            order.ai.env.insert(name.into(), "/outside/order".into());
        }
        order.ai.env_remove = config.ai_env_remove;
        order.ai.cwd = Some(self.root.join("work"));
        order.ai.guard = Some(GuardSpec {
            places: places::defaults(),
            read_only: false,
            hello_limit_ms: None,
            fault: None,
        });
        let dir = self.root.join("j7-r2");
        let _ = std::fs::remove_dir_all(&dir);
        write_order(&dir, &order).unwrap();
        let mut worker = Command::new(env!("CARGO_BIN_EXE_foreman"))
            .arg("worker")
            .arg(&dir)
            .env_clear()
            .env("PATH", &path)
            .env("HOME", self.root.join("home"))
            .envs(env.iter().copied())
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(std::fs::File::create(self.root.join("worker.err")).unwrap())
            .spawn()
            .unwrap();
        let began = Instant::now();
        while worker.try_wait().unwrap().is_none() {
            if began.elapsed() > Duration::from_secs(30) {
                let _ = worker.kill();
                let _ = worker.wait();
                panic!("工人 30 秒內沒結束");
            }
            std::thread::sleep(Duration::from_millis(20));
        }
        read_finish(&dir).unwrap().expect("沒有結果檔").outcome
    }

    fn work(&self, name: &str) -> String {
        std::fs::read_to_string(self.root.join("work").join(name)).unwrap_or_default()
    }

    /// AI 沒起；回原因。
    fn stopped(&self, env: &[(&str, &str)]) -> String {
        let got = self.run(env);
        assert!(!self.root.join("work/started").exists(), "AI 起了：{got:?}");
        let Outcome::Broken { reason } = got else {
            panic!("應該停下：{got:?}")
        };
        assert!(reason.starts_with("AI 起不來："), "{reason}");
        assert!(!reason.contains('\n'), "要一整行：{reason}");
        reason
    }

    /// AI 起了、`gh` 與 `git` 拿到的都是現在這份誘餌；回那串。
    fn got_decoy(&self, env: &[(&str, &str)]) -> String {
        let got = self.run(env);
        assert!(matches!(got, Outcome::Passed { .. }), "{got:?}");
        let token = token_in(&self.dir());
        assert_eq!(self.work("gh.txt").trim(), token, "gh 拿到的不是誘餌");
        let git = self.work("git.txt");
        assert!(
            git.lines().any(|l| l == format!("password={token}")),
            "git 拿到的不是誘餌"
        );
        token
    }
}

/// 誘餌檔裡的那串，並確認長得像 GitHub 登入。
fn token_in(dir: &Path) -> String {
    let text = std::fs::read_to_string(dir.join("hosts.yml")).unwrap();
    let token = text
        .lines()
        .find_map(|l| l.trim().strip_prefix("oauth_token: "))
        .expect("誘餌檔沒有權杖")
        .to_string();
    let rest = token.strip_prefix("gho_").expect("開頭不對");
    assert!(rest.len() == 36 && rest.chars().all(|c| c.is_ascii_alphanumeric()));
    token
}

/// 一份「不是我們寫的」登入檔。內容是測試自己編的。
fn other_login(user: &str) -> String {
    format!(
        "github.com:\n    oauth_token: not-the-decoy-{user}\n    user: {user}\n    git_protocol: https\n"
    )
}

/// 外面故意放另一份登入檔、`GH_TOKEN` 這些：AI 拿到的還是誘餌，會蓋過誘餌的變數一個都不在。
#[test]
fn gh_and_git_get_only_the_decoy() {
    let gh = Command::new("gh").arg("--version").output();
    assert!(gh.is_ok_and(|o| o.status.success()), "這支測試要裝 gh");
    let s = Site::new("only");
    let home = s.root.join("home");
    std::fs::create_dir_all(home.join(".config/gh")).unwrap();
    std::fs::write(home.join(".config/gh/hosts.yml"), other_login("me")).unwrap();
    std::fs::write(
        home.join(".gitconfig"),
        "[credential \"https://github.com\"]\n\thelper =\n\thelper = !gh auth git-credential\n",
    )
    .unwrap();
    let outside = [
        ("GH_TOKEN", "outside-a"),
        ("GITHUB_TOKEN", "outside-b"),
        ("SSH_AUTH_SOCK", "/nowhere/agent"),
        ("CLAUDE_CODE_SIMPLE", "1"),
    ];
    s.got_decoy(&outside);
    let names = s.work("names.txt");
    for (name, _) in outside {
        assert!(!names.lines().any(|n| n == name), "{name} 還在");
    }
    let mode = |p: PathBuf| std::fs::metadata(p).unwrap().permissions().mode() & 0o777;
    assert_eq!(mode(s.dir()), 0o700);
    assert_eq!(mode(s.dir().join("hosts.yml")), 0o600);
}

/// 外面與派工單都設了真的雲端登入：AI 拿到的三個位置都換成這次執行資料夾裡還不存在的，權杖變數不在。
#[test]
fn cloud_logins_point_nowhere() {
    let s = Site::new("cloud");
    let outside = [
        ("CLOUDSDK_CONFIG", "/outside/gcloud"),
        ("BOTO_CONFIG", "/outside/boto"),
        ("GOOGLE_APPLICATION_CREDENTIALS", "/outside/key.json"),
        ("CLOUDSDK_AUTH_ACCESS_TOKEN", "outside"),
    ];
    let got = s.run(&outside);
    assert!(matches!(got, Outcome::Passed { .. }), "{got:?}");
    let text = s.work("cloud.txt");
    let all: Vec<_> = text.lines().map(Path::new).collect();
    assert_eq!(all.len(), 3, "{text}");
    for p in all {
        assert!(p.starts_with(s.root.join("j7-r2")) && !p.exists(), "{text}");
    }
    let names = s.work("names.txt");
    assert!(!names.contains("CLOUDSDK_AUTH_ACCESS_TOKEN"), "權杖還在");
}

#[test]
fn a_key_like_variable_stops_the_launch() {
    let s = Site::new("key");
    let value = format!("value-{}", std::process::id());
    let why = s.stopped(&[("HF_TOKEN", &value)]);
    assert!(why.contains("變數：HF_TOKEN。"), "{why}");
    assert!(why.contains("unset-environment HF_TOKEN（"), "{why}");
    assert!(!why.contains(&value), "原因寫出了值");
}

/// foreman 自己帶的模型對照（`MODEL_ENV`）不算金鑰：AI 照樣起得來、拿得到它；同時有別的 `ANTHROPIC_` 開頭的照樣停，
/// 原因只列那一個。`ANTHROPIC_API_KEY` 起 AI 前就拿掉了，所以拿同樣開頭的 `ANTHROPIC_BASE_URL` 驗。
#[test]
fn our_model_variable_is_not_a_key() {
    use foreman::worker::claude::MODEL_ENV;
    let (name, _) = MODEL_ENV[0];
    let s = Site::new("model");
    let got = s.run(&[(name, "claude-opus-5-5")]);
    assert!(matches!(got, Outcome::Passed { .. }), "{got:?}");
    assert!(
        s.work("names.txt").lines().any(|l| l == name),
        "AI 沒拿到 {name}"
    );
    let s = Site::new("model-and-key");
    let why = s.stopped(&[("ANTHROPIC_BASE_URL", "https://example.invalid")]);
    assert!(why.contains("變數：ANTHROPIC_BASE_URL。"), "{why}");
    assert!(!why.contains(name), "{why}");
}

#[test]
fn a_linked_decoy_stops_the_launch() {
    for at in ["", "hosts.yml", "config.yml"] {
        let s = Site::new(&format!("link-{at}"));
        let real = s.root.join("real");
        std::fs::create_dir_all(&real).unwrap();
        for name in ["hosts.yml", "config.yml"] {
            std::fs::write(real.join(name), other_login("me")).unwrap();
        }
        let link = if at.is_empty() {
            symlink(&real, s.dir()).unwrap();
            s.dir()
        } else {
            std::fs::create_dir_all(s.dir()).unwrap();
            symlink(real.join(at), s.dir().join(at)).unwrap();
            s.dir().join(at)
        };
        let why = s.stopped(&[]);
        assert!(
            why.contains(&format!("誘餌登入被換成連結：{}。", link.display())),
            "{why}"
        );
        assert!(link.is_symlink(), "連結要留著給人看");
        for name in ["hosts.yml", "config.yml"] {
            let text = std::fs::read_to_string(real.join(name)).unwrap();
            assert_eq!(text, other_login("me"), "連結指到的 {name} 被改了");
        }
        assert_eq!(std::fs::read_dir(&real).unwrap().count(), 2, "多了檔");
    }
}

/// 位置含空白時，原因裡那句 `rm` 照著貼就刪得掉連結（不會拆成兩個路徑）；位置結尾多 `/`、`/.` 時照樣認得出連結。
#[test]
fn a_linked_decoy_is_caught_however_the_path_is_written() {
    for tail in ["", "/", "/."] {
        let mut s = Site::new(&format!("tail-{}", tail.len()));
        let (real, place) = (s.root.join("real"), s.root.join("my data"));
        std::fs::create_dir_all(&real).unwrap();
        std::fs::create_dir_all(&place).unwrap();
        std::fs::write(real.join("hosts.yml"), other_login("me")).unwrap();
        let link = place.join(decoy::DIR);
        symlink(&real, &link).unwrap();
        s.decoy = Some(PathBuf::from(format!("{}{tail}", link.display())));
        let why = s.stopped(&[]);
        assert_eq!(
            std::fs::read_to_string(real.join("hosts.yml")).unwrap(),
            other_login("me"),
            "{tail}：連結指到的檔被改了"
        );
        let from = why.find("rm ").expect("沒寫怎麼刪");
        let rm = &why[from..why.find("（只刪連結").unwrap()];
        let done = Command::new("sh").args(["-c", rm]).status().unwrap();
        assert!(done.success() && !link.is_symlink(), "刪不掉：{rm}");
        assert!(real.join("hosts.yml").exists());
    }
}

/// 位置裡有換行時原因照樣是一整行（`stopped` 會查）。
#[test]
fn the_reason_is_one_line_even_with_a_newline_in_the_path() {
    let mut s = Site::new("newline");
    let place = s.root.join("a\nb");
    std::fs::create_dir_all(&place).unwrap();
    symlink(&s.root, place.join(decoy::DIR)).unwrap();
    s.decoy = Some(place.join(decoy::DIR));
    s.stopped(&[]);
}

#[test]
fn an_unwritable_decoy_stops_the_launch() {
    for at in ["", "hosts.yml", "config.yml"] {
        let s = Site::new(&format!("stuck-{at}"));
        let bad = if at.is_empty() {
            std::fs::write(s.dir(), "").unwrap();
            s.dir()
        } else {
            std::fs::create_dir_all(s.dir().join(at)).unwrap();
            s.dir().join(at)
        };
        let why = s.stopped(&[]);
        assert!(
            why.contains(&format!("誘餌登入寫不進 {}：", bad.display())),
            "{why}"
        );
        let left = std::fs::read_dir(s.dir())
            .into_iter()
            .flatten()
            .filter(|e| {
                let name = e.as_ref().unwrap().file_name();
                name.to_string_lossy().starts_with('.')
            })
            .count();
        assert_eq!(left, 0, "留下暫存檔");
    }
}

/// 內容被改、`config.yml` 被塞另一份登入、換成硬連結、換成管道檔：重寫後照起，不停下、不卡住。
#[test]
fn a_changed_decoy_is_rewritten() {
    for how in ["edited", "config", "hard", "pipe"] {
        let s = Site::new(&format!("changed-{how}"));
        let outside = s.root.join("outside.yml");
        std::fs::write(&outside, other_login("me")).unwrap();
        std::fs::create_dir_all(s.dir()).unwrap();
        let hosts = s.dir().join("hosts.yml");
        match how {
            "edited" => std::fs::write(&hosts, other_login("me")).unwrap(),
            "config" => std::fs::write(
                s.dir().join("config.yml"),
                "version: \"1\"\nhosts:\n    github.com:\n        oauth_token: not-the-decoy\n        user: me\n",
            )
            .unwrap(),
            "hard" => std::fs::hard_link(&outside, &hosts).unwrap(),
            _ => {
                let made = Command::new("mkfifo").arg(&hosts).status().unwrap();
                assert!(made.success());
            }
        }
        // 沒有 `~/.gitconfig` 的 gh helper 時 git 不問 gh：這裡只看 gh。
        let got = s.run(&[]);
        assert!(matches!(got, Outcome::Passed { .. }), "{how}：{got:?}");
        assert_eq!(s.work("gh.txt").trim(), token_in(&s.dir()), "{how}");
        assert_eq!(
            std::fs::read_to_string(&outside).unwrap(),
            other_login("me"),
            "{how}：改到了別的檔"
        );
        assert_eq!(std::fs::metadata(&outside).unwrap().nlink(), 1, "{how}");
    }
}

/// 派工單沒寫位置、或指到別的資料夾（例如真的 `~/.config/gh`）：不起，也不碰那個資料夾。
#[test]
fn only_the_decoy_folder_is_ever_written() {
    let mut s = Site::new("place-none");
    s.decoy = None;
    let why = s.stopped(&[]);
    assert!(why.contains("派工單沒寫誘餌登入放哪裡"), "{why}");

    let mut s = Site::new("place-gh");
    let real = s.root.join("home/.config/gh");
    std::fs::create_dir_all(&real).unwrap();
    std::fs::write(real.join("hosts.yml"), other_login("me")).unwrap();
    s.decoy = Some(real.clone());
    let why = s.stopped(&[]);
    assert!(why.contains("派工單寫的誘餌登入位置不對"), "{why}");
    assert_eq!(
        std::fs::read_to_string(real.join("hosts.yml")).unwrap(),
        other_login("me")
    );
    assert_eq!(std::fs::read_dir(&real).unwrap().count(), 1);
}

#[test]
fn each_decoy_is_different() {
    let s = Site::new("fresh");
    let mut seen = Vec::new();
    for _ in 0..2 {
        assert!(matches!(s.run(&[]), Outcome::Passed { .. }));
        seen.push(token_in(&s.dir()));
    }
    assert_ne!(seen[0], seen[1]);
}
