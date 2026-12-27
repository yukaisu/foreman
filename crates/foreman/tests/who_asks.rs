//! 認「是誰下的指令」那一段本身（`who::who`、`who::not_from_a_job`、`who::allowed`、`who::under_claude`）：用假的
//! `/proc`、`/sys`、登入紀錄擺出各種程式資訊，看認成誰、收不收。不真的 ssh。真的系統單位裡的 AI 在 `tests/inbox_who.rs`、`tests/run_checks_who.rs` 試。
//!
//! 假的 `/sys` 裡管理組成員檔的擁有者要是 root：測試建不出 root 的檔，用捷徑指到 `/`（每台都是 root 的）。
#![allow(clippy::unwrap_used, clippy::expect_used)]

mod exec_file;
mod store_common;

use foreman::who::{Asker, Kind, Roots, Up, allowed, not_from_a_job, under_claude, who};
use std::ffi::OsString;
use std::net::UdpSocket;
use std::path::{Path, PathBuf};
use std::process::Command;
use store_common::temp_dir;

const LOGIN: &str = "/user.slice/user-1003.slice/session-7.scope";

/// 從別台電腦連進來的登入紀錄（192.0.2.x 是文件專用的位址，不會是這台的）。
const AWAY: &str = "REMOTE=1\nREMOTE_HOST=192.0.2.10\n";

struct Fake {
    roots: Roots,
}

impl Fake {
    fn new(name: &str) -> Fake {
        let dir = temp_dir(name);
        let roots = Roots {
            proc: dir.join("proc"),
            sys: dir.join("sys"),
            logins: dir.join("logins"),
        };
        std::fs::create_dir_all(&roots.proc).unwrap();
        std::fs::create_dir_all(&roots.sys).unwrap();
        std::fs::create_dir_all(&roots.logins).unwrap();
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

    /// 第 7 次登入（`LOGIN`）的登入紀錄。
    fn login(&self, text: &str) {
        std::fs::write(self.roots.logins.join("7"), text).unwrap();
    }

    /// 一組管理組的成員檔：`root` 為真時用捷徑指到 `/`（擁有者 root），否則是測試自己建的檔。
    /// 順手放一份「從別台電腦連進來」的登入紀錄，要別種的再用 `login` 蓋掉。
    fn group(&self, path: &str, root: bool) {
        let dir = self.sys_dir(path);
        std::fs::create_dir_all(&dir).unwrap();
        let procs = dir.join("cgroup.procs");
        if root {
            std::os::unix::fs::symlink("/", procs).unwrap();
        } else {
            std::fs::write(procs, "").unwrap();
        }
        self.login(AWAY);
    }

    fn sys_dir(&self, path: &str) -> PathBuf {
        self.roots
            .sys
            .join("fs/cgroup")
            .join(path.trim_start_matches('/'))
    }

    fn not_from_a_job(&self, pid: u32, env: &[&str]) -> Result<(), String> {
        not_from_a_job(pid, &self.roots, &|name| {
            env.contains(&name).then(|| OsString::from("1"))
        })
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

/// 這台機器對外的位址；沒有對外的路由時沒有。UDP 的 `connect` 只選路、不送封包。
fn own_address() -> Option<String> {
    let s = UdpSocket::bind("0.0.0.0:0").unwrap();
    s.connect("192.0.2.1:9").ok()?;
    Some(s.local_addr().unwrap().ip().to_string())
}

/// 從這台連回這台的 ssh 會多一次登入，那一組、環境、上層都像你本人：看登入紀錄的來源認出來。
/// 來源是別台、或直接在這台登入的照樣是你本人。
#[test]
fn a_login_from_this_machine_itself_is_not_you() {
    let f = Fake::new("who-loopback");
    f.group(LOGIN, true);
    f.put(100, LOGIN, "foreman", 1, "/x/foreman");
    f.put(1, "/init.scope", "systemd", 0, "");
    let mut here: Vec<(String, String)> = [
        ("127.0.0.1", "127.0.0.1"),
        ("127.0.1.1", "127.0.1.1"),
        ("::1", "::1"),
        ("::ffff:127.0.0.1", "127.0.0.1"),
    ]
    .map(|(host, said)| (host.to_string(), said.to_string()))
    .to_vec();
    match own_address() {
        Some(ip) => here.push((ip.clone(), ip)),
        None => println!("這台沒有對外的路由，「自己對外的位址」那列沒測"),
    }
    for (host, said) in here {
        f.login(&format!("REMOTE=1\nREMOTE_HOST={host}\n"));
        assert_eq!(
            job_ai(&f.who(100, &[])),
            format!("這次登入是從這台機器自己連進來的：{said}"),
            "{host}"
        );
    }
    for text in [AWAY, "REMOTE=1\nREMOTE_HOST=2001:db8::1\n", "REMOTE=0\n"] {
        f.login(text);
        assert_eq!(f.who(100, &[]), Asker::Person, "{text}");
    }
    // 編輯器裡的 AI 連回來：比編輯器那一欄嚴，算工作裡的 AI。
    f.login("REMOTE=1\nREMOTE_HOST=127.0.0.1\n");
    assert!(job_ai(&f.who(100, &[("CLAUDECODE", "1")])).contains("127.0.0.1"));
}

/// 看不出從哪登入：不收，寫得出原因。`REMOTE=0` 那列守順序：標「不是遠端」卻寫了來源，要看來源。
#[test]
fn a_login_of_unknown_origin_is_not_you() {
    let f = Fake::new("who-origin");
    f.group(LOGIN, true);
    f.put(100, LOGIN, "foreman", 1, "/x/foreman");
    f.put(1, "/init.scope", "systemd", 0, "");
    for (text, why) in [
        ("REMOTE=1\n", "看不出這次登入從哪連進來"),
        ("", "看不出這次登入從哪連進來"),
        (
            "REMOTE=1\nREMOTE_HOST=laptop\n",
            "看不懂這次登入從哪連進來：laptop",
        ),
        (
            "REMOTE=0\nREMOTE_HOST=localhost\n",
            "看不懂這次登入從哪連進來：localhost",
        ),
    ] {
        f.login(text);
        assert_eq!(job_ai(&f.who(100, &[])), why, "{text:?}");
    }
    // 沒帶網卡的 fe80:: 位址，系統答不出是不是這台：不當成別台。
    f.login("REMOTE=1\nREMOTE_HOST=fe80::1\n");
    assert!(job_ai(&f.who(100, &[])).contains("分不出 fe80::1 是不是這台機器"));
    std::fs::remove_file(f.roots.logins.join("7")).unwrap();
    assert!(job_ai(&f.who(100, &[])).contains("讀不到這次登入的紀錄"));
}

/// `foreman worker`、`foreman program` 的那道：控制程式正式起的（`user@` 底下）與你從別台連進來的放過；
/// 有工作記號、從這台連回來、看不出從哪登入的不做。
#[test]
fn worker_and_program_are_not_for_job_ais() {
    let f = Fake::new("who-not-a-job");
    let unit = "/user.slice/user-1003.slice/user@1003.service/app.slice/foreman-run-3.service";
    f.put(100, LOGIN, "foreman", 1, "/x/foreman");
    f.put(200, unit, "foreman", 1, "/x/foreman");
    f.group(LOGIN, true);
    assert_eq!(f.not_from_a_job(100, &[]), Ok(()));
    for pid in [100, 200] {
        for name in ["FOREMAN_JOB", "FOREMAN_RUN"] {
            assert_eq!(
                f.not_from_a_job(pid, &[name]).unwrap_err(),
                format!("不收：這個指令只給控制程式自己起，工作裡的 AI 不能下（環境裡有 {name}）")
            );
        }
    }
    f.login("REMOTE=1\nREMOTE_HOST=127.0.0.1\n");
    assert_eq!(
        f.not_from_a_job(100, &[]).unwrap_err(),
        "不收：這個指令只給控制程式自己起，工作裡的 AI 不能下（這次登入是從這台機器自己連進來的：127.0.0.1）"
    );
    std::fs::remove_file(f.roots.logins.join("7")).unwrap();
    let why = f.not_from_a_job(100, &[]).unwrap_err();
    assert!(why.contains("讀不到這次登入的紀錄"), "{why}");
    // 控制程式起的不在你登入那一組：不看登入紀錄。
    assert_eq!(f.not_from_a_job(200, &[]), Ok(()));
    // 連自己是哪一組都讀不到：不做。
    let why = f.not_from_a_job(999, &[]).unwrap_err();
    assert!(why.contains("讀不到它的管理組"), "{why}");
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
    let look = Kind::Gate { look: true };
    let other_gate = Kind::Gate { look: false };
    for (kind, you, ed, ai) in [
        (Kind::Open, true, true, false),
        (Kind::Authority, true, false, false),
        (Kind::StagePair, true, true, false),
        (draft, true, true, false),
        (locked, true, false, false),
        (look, true, true, false),
        (other_gate, true, false, false),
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
