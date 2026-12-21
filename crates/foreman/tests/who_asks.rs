//! 認「是誰下的指令」那一段本身（`who::who`、`who::allowed`、`who::under_claude`）：用假的 `/proc`、`/sys` 擺出
//! 各種程式資訊，看認成誰、收不收。真的系統單位裡的 AI 在 `tests/inbox_who.rs`、`tests/run_checks_who.rs` 試。
//!
//! 假的 `/sys` 裡管理組成員檔的擁有者要是 root：測試建不出 root 的檔，用捷徑指到 `/`（每台都是 root 的）。
#![allow(clippy::unwrap_used, clippy::expect_used)]

mod exec_file;
mod store_common;

use foreman::who::{Asker, Kind, Roots, Up, allowed, under_claude, who};
use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::process::Command;
use store_common::temp_dir;

const LOGIN: &str = "/user.slice/user-1003.slice/session-7.scope";

struct Fake {
    roots: Roots,
}

impl Fake {
    fn new(name: &str) -> Fake {
        let dir = temp_dir(name);
        let roots = Roots {
            proc: dir.join("proc"),
            sys: dir.join("sys"),
        };
        std::fs::create_dir_all(&roots.proc).unwrap();
        std::fs::create_dir_all(&roots.sys).unwrap();
        Fake { roots }
    }

    /// 擺一支程式：管理組、程式名、父程式、執行檔路徑（空字串＝讀不到）。
    fn put(&self, pid: u32, group: &str, name: &str, up: u32, exe: &str) {
        let p = self.roots.proc.join(pid.to_string());
        std::fs::create_dir_all(&p).unwrap();
        if !group.is_empty() {
            std::fs::write(p.join("cgroup"), format!("0::{group}\n")).unwrap();
        }
        std::fs::write(p.join("stat"), format!("{pid} ({name}) S {up} 1 1 0")).unwrap();
        if !exe.is_empty() {
            std::os::unix::fs::symlink(exe, p.join("exe")).unwrap();
        }
    }

    /// 一組管理組的成員檔：`root` 為真時用捷徑指到 `/`（擁有者 root），否則是測試自己建的檔。
    fn group(&self, path: &str, root: bool) {
        let dir = self.sys_dir(path);
        std::fs::create_dir_all(&dir).unwrap();
        let procs = dir.join("cgroup.procs");
        if root {
            std::os::unix::fs::symlink("/", procs).unwrap();
        } else {
            std::fs::write(procs, "").unwrap();
        }
    }

    fn sys_dir(&self, path: &str) -> PathBuf {
        self.roots
            .sys
            .join("fs/cgroup")
            .join(path.trim_start_matches('/'))
    }

    fn who(&self, pid: u32, env: &[(&str, &str)]) -> Asker {
        let env: Vec<(String, OsString)> = env
            .iter()
            .map(|(k, v)| (k.to_string(), OsString::from(v)))
            .collect();
        who(pid, &self.roots, &|name| {
            env.iter().find(|(k, _)| k == name).map(|(_, v)| v.clone())
        })
    }
}

fn job_ai(a: &Asker) -> &str {
    match a {
        Asker::JobAi { why } => why,
        other => panic!("應該是工作裡的 AI，認成 {other:?}"),
    }
}

fn editor_ai(a: &Asker) -> &str {
    match a {
        Asker::EditorAi { why } => why,
        other => panic!("應該是編輯器裡的 AI，認成 {other:?}"),
    }
}

/// 你登入那一組、沒有 Claude 記號、往上到 pid 1 都沒有 Claude：你本人。
/// 上層是管理員身分的程式（sshd、pid 1）讀不到執行檔路徑，只看名字，照樣是你本人。
#[test]
fn a_person_in_the_login_group_without_claude_is_you() {
    let f = Fake::new("who-person");
    f.group(LOGIN, true);
    f.put(100, LOGIN, "foreman", 99, "/home/me/.cargo/bin/foreman");
    f.put(99, LOGIN, "bash", 98, "/bin/bash");
    f.put(98, LOGIN, "sshd", 1, "");
    f.put(1, "/init.scope", "systemd", 0, "");
    assert_eq!(f.who(100, &[]), Asker::Person);
}

/// 不在你登入那一組：控制程式那一組底下的各單位、登入那一組更深一層、擁有者不是 root 的同名路徑、讀不到。
#[test]
fn anything_outside_the_login_group_is_a_job_ai() {
    let f = Fake::new("who-outside");
    let cases = [
        "/user.slice/user-1003.slice/user@1003.service/app.slice/foreman.service",
        "/user.slice/user-1003.slice/user@1003.service/app.slice/foreman-run-3.service",
        "/user.slice/user-1003.slice/session-7.scope/deeper",
        "/user.slice/user-1003.slice/session-.scope",
        "/user.slice/user-x.slice/session-7.scope",
        "/user.slice/user-1003.slice/session-7.scope/../session-7.scope",
        "/system.slice/actions.runner.service",
        "/",
    ];
    for (k, group) in cases.iter().enumerate() {
        let pid = 200 + u32::try_from(k).unwrap();
        f.group(group, true);
        f.put(pid, group, "foreman", 1, "/x/foreman");
        let a = f.who(pid, &[]);
        assert_eq!(job_ai(&a), "它不在你登入那一組程式裡", "{group}");
    }

    // 名字一樣，成員檔卻是你這個帳號的：不是管理程式建的那一組。
    let g = Fake::new("who-owner");
    g.group(LOGIN, false);
    g.put(300, LOGIN, "foreman", 1, "/x/foreman");
    assert_eq!(job_ai(&g.who(300, &[])), "它不在你登入那一組程式裡");

    // 成員檔不在、管理組讀不到、格式不對（舊版多行）：讀不到一律當工作裡的 AI。
    let h = Fake::new("who-unreadable");
    h.put(400, LOGIN, "foreman", 1, "/x/foreman");
    assert!(job_ai(&h.who(400, &[])).contains("讀不到它那一組的成員檔"));
    h.group(LOGIN, true);
    h.put(401, "", "foreman", 1, "/x/foreman");
    assert!(job_ai(&h.who(401, &[])).contains("讀不到它的管理組"));
    h.put(402, LOGIN, "foreman", 1, "/x/foreman");
    std::fs::write(
        h.roots.proc.join("402/cgroup"),
        "12:pids:/user.slice\n1:name=systemd:/user.slice\n",
    )
    .unwrap();
    assert!(job_ai(&h.who(402, &[])).contains("格式不對"));
    assert!(job_ai(&h.who(999, &[])).contains("讀不到它的管理組"));
}

/// 工人記號在你登入那一組裡也算工作裡的 AI（第一步就停）。
#[test]
fn the_worker_marks_count_even_in_the_login_group() {
    let f = Fake::new("who-marks");
    f.group(LOGIN, true);
    f.put(100, LOGIN, "foreman", 1, "/x/foreman");
    for name in ["FOREMAN_JOB", "FOREMAN_RUN"] {
        let a = f.who(100, &[(name, "3")]);
        assert_eq!(job_ai(&a), format!("環境裡有 {name}"));
    }
}

/// 你登入那一組裡：環境有 `CLAUDECODE`，或上層有 Claude Code（執行檔路徑有一段叫 claude，或程式名叫 claude）。
#[test]
fn claude_in_the_login_group_is_the_editor_ai() {
    let f = Fake::new("who-editor");
    f.group(LOGIN, true);
    f.put(100, LOGIN, "foreman", 1, "/x/foreman");
    assert_eq!(
        editor_ai(&f.who(100, &[("CLAUDECODE", "1")])),
        "環境裡有 CLAUDECODE"
    );
    // 執行檔叫版本號，路徑有一段是 claude。
    f.put(110, LOGIN, "foreman", 111, "/x/foreman");
    f.put(111, LOGIN, "bash", 112, "/bin/bash");
    f.put(
        112,
        LOGIN,
        "2.1.351",
        1,
        "/home/me/.local/share/claude/versions/2.1.351",
    );
    assert_eq!(editor_ai(&f.who(110, &[])), "上層有 Claude Code");
    // 讀不到執行檔在哪，只剩名字。
    f.put(120, LOGIN, "foreman", 121, "/x/foreman");
    f.put(121, LOGIN, "claude", 1, "");
    assert_eq!(editor_ai(&f.who(120, &[])), "上層有 Claude Code");
}

/// 往上讀到一半讀不到（程式剛好結束、這台設成看不到別支程式）：工作裡的 AI，不當沒有。
#[test]
fn a_parent_that_cannot_be_read_is_a_job_ai() {
    let f = Fake::new("who-gone");
    f.group(LOGIN, true);
    f.put(100, LOGIN, "foreman", 4_000, "/x/foreman");
    assert!(job_ai(&f.who(100, &[])).contains("讀不到上層程式"));
}

#[test]
fn under_claude_walks_up_by_path_or_by_name() {
    let f = Fake::new("who-up");
    let put = |pid, name, up, exe| f.put(pid, LOGIN, name, up, exe);
    // 人自己的終端機：家目錄裡有 .claude、路徑裡有像的字、程式名裡有括號都不算。
    put(10, "foreman", 11, "/home/me/.claude/bin/foreman");
    put(11, "bash) S 99 (", 12, "/bin/bash");
    put(12, "node", 1, "/opt/claude-desktop/node");
    put(1, "systemd", 0, "");
    let proc = &f.roots.proc;
    assert_eq!(under_claude(proc, 10), Up::None);
    put(20, "foreman", 21, "/x/foreman");
    put(21, "claude", 1, "");
    assert_eq!(under_claude(proc, 20), Up::Found);
    // 上一層不在：讀不到（原本當沒有）。
    put(40, "foreman", 4_000, "/x/foreman");
    assert!(matches!(under_claude(proc, 40), Up::Unreadable(_)));
    // 父程式那欄沒有：讀不到，不當沒有。
    put(45, "x) S", 0, "/x/x");
    std::fs::write(f.roots.proc.join("45/stat"), "45 (x) S").unwrap();
    assert!(matches!(under_claude(proc, 45), Up::Unreadable(_)));
    // 父程式繞成圈：不當掉、不算。
    put(50, "a", 51, "/x/a");
    put(51, "b", 50, "/x/b");
    assert_eq!(under_claude(proc, 50), Up::None);
}

/// 真的 `/proc`：從一支裝在 `claude/versions/<版本>` 底下的程式認得出來。
#[test]
fn under_claude_reads_the_real_proc() {
    let dir = temp_dir("who-real-proc");
    let fake = dir.join("claude/versions/2.0.0");
    std::fs::create_dir_all(fake.parent().unwrap()).unwrap();
    exec_file::copy(Path::new("/bin/bash"), &fake);
    // 後面多一個 true：只有一個指令時 bash 會直接換成 sleep，就不是這支了。
    let mut child = Command::new(&fake)
        .args(["-c", "sleep 30; true"])
        .spawn()
        .unwrap();
    let got = under_claude(Path::new("/proc"), child.id());
    let _ = child.kill();
    let _ = child.wait();
    assert_eq!(got, Up::Found);
}

/// 開發版的「當成誰」開關在第一步：照它回、後面都不看（程式資訊全不在也一樣）。
#[test]
fn the_test_switch_comes_first_in_debug_builds() {
    let f = Fake::new("who-switch");
    let a = f.who(100, &[("FOREMAN_TEST_AS", "person"), ("FOREMAN_JOB", "1")]);
    assert_eq!(a, Asker::Person);
    assert!(matches!(
        f.who(100, &[("FOREMAN_TEST_AS", "editor")]),
        Asker::EditorAi { .. }
    ));
    assert!(matches!(
        f.who(100, &[("FOREMAN_TEST_AS", "job")]),
        Asker::JobAi { .. }
    ));
    // 認不得的值當沒設，照真的認法（這裡什麼都讀不到）。
    assert!(job_ai(&f.who(100, &[("FOREMAN_TEST_AS", "root")])).contains("讀不到"));
}

/// 三欄乘三種人，加改完成條件鎖了沒。
#[test]
fn who_may_do_what() {
    let person = Asker::Person;
    let editor = Asker::EditorAi {
        why: "上層有 Claude Code".to_string(),
    };
    let job = Asker::JobAi {
        why: "它不在你登入那一組程式裡".to_string(),
    };
    let draft = Kind::Criteria { locked: false };
    let locked = Kind::Criteria { locked: true };
    for (kind, you, ed, ai) in [
        (Kind::Open, true, true, false),
        (Kind::Authority, true, false, false),
        (Kind::StagePair, true, true, false),
        (draft, true, true, false),
        (locked, true, false, false),
    ] {
        assert_eq!(allowed(kind, &person).is_ok(), you, "{kind:?} 你本人");
        assert_eq!(allowed(kind, &editor).is_ok(), ed, "{kind:?} 編輯器裡的 AI");
        assert_eq!(allowed(kind, &job).is_ok(), ai, "{kind:?} 工作裡的 AI");
    }
    assert_eq!(
        allowed(Kind::Authority, &job).unwrap_err(),
        "不收：這是工作裡的 AI 下的指令（它不在你登入那一組程式裡）。工作裡的 AI 下的寫入一律不收；核准、退回、換步驟表、取配對碼只收你本人在自己的終端機下，或在新首頁按。"
    );
    assert_eq!(
        allowed(Kind::Authority, &editor).unwrap_err(),
        "不收：這是編輯器裡的 AI 下的指令（上層有 Claude Code）。核准這類只收你本人：請使用者在自己的終端機下，或在新首頁按。"
    );
    assert!(
        allowed(Kind::Open, &job)
            .unwrap_err()
            .starts_with("不收：這是工作裡的 AI 下的指令")
    );
}
