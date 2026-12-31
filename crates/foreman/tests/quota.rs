//! 額度用完的整段：假的 Claude Code 印手寫的額度行，真的起 `foreman run --ai claude`、真的經過使用者層 systemd 起工人，
//! 演五種劇本：被拒後時間到用同一段對話接著跑；被拒後換了帳號馬上接著跑；回了沒見過的額度狀態停住、
//! 人跑 `foreman account release` 才放開；被拒卻沒說幾點重算也停住；沒有 5 小時那段照跑、不算出錯。
//! 另演一種不是額度事件的被拒：助手訊息寫用量上限（結果行 429 那種只在 tests/worker_claude.rs 判讀那層測）。
//!
//! 邊界：假 Claude Code 是這支測試自己寫的小腳本——帳號讀 `<現場>/account`（沒有這個檔就回沒登入）、第 N 次被叫時
//! `<現場>/limit-N.jsonl` 在就印它然後等著被收掉，不在就交「過」（`<現場>/before-N.jsonl` 在就先印它）；
//! 每次被叫的參數記在 `<現場>/argv`。
//! 保護不到：真的 Claude Code 撞額度時印的樣子（沒人看過，第 16 條真撞一次才算驗完）；停著的期間時限不跑、
//! 失敗與不見次數不加、同帳號另一件也不起（tests/watch_tick.rs 與 tests/decide_scenarios.rs 守）。
#![allow(clippy::unwrap_used, clippy::expect_used)]

mod claude_fake;
mod worker_common;

use claude_fake::seed_passed;
use foreman::claude_versions::Paths;
use foreman::cmd_job::shell_word;
use foreman::cmd_run::runs_dir;
use foreman::worker::gate;
use foreman::worker::message::Quota;
use foreman::worker::name::Names;
use foreman::worker::service::{Services, Systemd};
use rusqlite::{Connection, OpenFlags};
use std::path::PathBuf;
use std::process::{Child, Command, Stdio};
use std::time::{Duration, SystemTime, UNIX_EPOCH};
use worker_common::{temp_dir, wait_until_or};

const FIXTURES: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/fixtures/claude");
const ME: &str = "you@example.com";

/// 一支測試的現場：資料檔（一件一格 AI、馬上開始）、假 Claude Code、7 天那道擋、跑著的控制程式。
struct Scene {
    dir: PathBuf,
    db: PathBuf,
    child: Option<Child>,
}

impl Scene {
    fn new(name: &str) -> Scene {
        let dir = temp_dir(&format!("quota-{name}"));
        let db = dir.join("foreman.db");
        let tables = dir.join("tables");
        std::fs::create_dir_all(tables.join("p")).unwrap();
        std::fs::write(
            tables.join("one-ai.toml"),
            "title = \"一格 AI\"\nname = \"one-ai\"\nformat = 1\n\n[[step]]\nid = \"x\"\nkind = \"ai\"\nprompt = \"p/a.md\"\n",
        )
        .unwrap();
        std::fs::write(tables.join("p/a.md"), "做一件事").unwrap();
        let guard = dir.join("guard");
        std::fs::create_dir_all(&guard).unwrap();
        std::fs::write(dir.join("account"), ME).unwrap();
        let s = Scene {
            dir,
            db,
            child: None,
        };
        let fake = s.fake_claude();
        seed_passed(&Paths::for_db(&s.db), &fake, "2.1.346", 1);
        let out = s
            .cmd()
            .args(["job", "new"])
            .arg(tables.join("one-ai.toml"))
            .args(["--project", "foreman", "--title", "一格", "--now", "--db"])
            .arg(&s.db)
            .output()
            .unwrap();
        assert!(out.status.success(), "{out:?}");
        s
    }

    /// 假 Claude Code（見檔頭）。放在 `bin/claude`，PATH 最前面就是它。
    fn fake_claude(&self) -> PathBuf {
        let body = r#"#!/bin/sh
F='@F@'
D='@D@'
for a in "$@"; do
  case "$a" in --version) echo '2.1.346 (Claude Code)'; exit 0;; esac
done
if [ "$1" = auth ]; then
  [ -f "$D/account" ] || { cat "$F/auth-status-logged-out.json"; exit 1; }
  sed "s/you@example.com/$(cat "$D/account")/" "$F/auth-status.json"; exit 0
fi
echo "$*" >> "$D/argv"
ID=
while [ $# -gt 0 ]; do
  case "$1" in --session-id|--resume) ID="$2"; shift;; esac
  shift
done
IFS= read -r line
@HELLO@N=$(( $(cat "$D/calls" 2>/dev/null || echo 0) + 1 ))
echo "$N" > "$D/calls"
sed "s/8e60fbca-86ac-430e-8f3e-a0ee721af3c3/$ID/" "$F/init.jsonl"
[ -f "$D/touch-$N" ] && mkdir -p .claude && echo '{}' > .claude/settings.json
if [ -f "$D/limit-$N.jsonl" ]; then
  cat "$D/limit-$N.jsonl"
  exec cat > /dev/null
fi
[ -f "$D/before-$N.jsonl" ] && cat "$D/before-$N.jsonl"
cat "$F/result-passed-handmade.jsonl"
cat > /dev/null
exit 0
"#;
        let bin = self.dir.join("bin");
        std::fs::create_dir_all(&bin).unwrap();
        let path = bin.join("claude");
        let text = body
            .replace("@F@", FIXTURES)
            .replace("@D@", &self.dir.to_string_lossy())
            .replace("@HELLO@", claude_fake::HELLO_SH);
        worker_common::exec_file::write(&path, &text);
        path
    }

    fn cmd(&self) -> Command {
        let mut c = Command::new(env!("CARGO_BIN_EXE_foreman"));
        claude_fake::put_handbook(&self.dir.join(".claude"));
        c.env("HOME", &self.dir)
            .env_remove("CLAUDE_CONFIG_DIR")
            .env_remove("XDG_DATA_HOME")
            .env_remove("FOREMAN_JOB")
            .env_remove("FOREMAN_RUN")
            .env(
                "PATH",
                format!("{}:/usr/bin:/bin", self.dir.join("bin").display()),
            );
        c
    }

    /// 第 `n` 次被叫時印這一行額度事件（之後等著被收掉）。
    fn limit_on(&self, n: u32, line: &str) {
        std::fs::write(
            self.dir.join(format!("limit-{n}.jsonl")),
            format!("{line}\n"),
        )
        .unwrap();
    }

    fn start(&mut self) {
        let log = std::fs::File::create(self.dir.join("run.log")).unwrap();
        let child = self
            .cmd()
            .args([
                "run",
                "--web-port",
                "0",
                "--ai",
                "claude",
                "--every",
                "100",
                "--ledger",
            ])
            .arg(self.dir.join("ledger.log"))
            .arg("--tables")
            .arg(self.dir.join("tables"))
            .arg("--db")
            .arg(&self.db)
            .arg("--ai-path-prepend")
            .arg(self.dir.join("guard"))
            .stdout(Stdio::from(log.try_clone().unwrap()))
            .stderr(Stdio::from(log))
            .spawn()
            .unwrap();
        self.child = Some(child);
    }

    /// 控制程式印的與資料檔裡帳號、執行的樣子（等不到時附上）。
    fn scene(&self) -> String {
        let log = std::fs::read_to_string(self.dir.join("run.log")).unwrap_or_default();
        let argv = std::fs::read_to_string(self.dir.join("argv")).unwrap_or_default();
        format!(
            "控制程式印的：\n{log}\n假 Claude Code 被叫：\n{argv}\n帳號：{:?}\n執行：{:?}",
            self.accounts(),
            self.runs()
        )
    }

    fn show(&self) -> String {
        let out = self
            .cmd()
            .args(["job", "show", "1", "--db"])
            .arg(&self.db)
            .output()
            .unwrap();
        String::from_utf8_lossy(&out.stdout).into_owned()
    }

    fn conn(&self) -> Connection {
        Connection::open_with_flags(&self.db, OpenFlags::SQLITE_OPEN_READ_ONLY).unwrap()
    }

    /// 每個帳號：（帳號, 停著沒, 停到幾點）。
    fn accounts(&self) -> Vec<(String, bool, Option<i64>)> {
        let c = self.conn();
        let mut st = c
            .prepare("SELECT account, stopped_at IS NOT NULL, stopped_until FROM accounts ORDER BY account")
            .unwrap();
        st.query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))
            .unwrap()
            .collect::<Result<_, _>>()
            .unwrap()
    }

    /// 工作 1 每次執行的結果（還沒結束是空的）。
    fn runs(&self) -> Vec<Option<String>> {
        let c = self.conn();
        let mut st = c
            .prepare("SELECT result FROM runs WHERE job_id = 1 ORDER BY run")
            .unwrap();
        st.query_map([], |r| r.get(0))
            .unwrap()
            .collect::<Result<_, _>>()
            .unwrap()
    }

    fn usage(&self) -> Vec<(String, i64)> {
        let c = self.conn();
        let mut st = c
            .prepare("SELECT span, used FROM account_usage WHERE account = ?1 ORDER BY span")
            .unwrap();
        st.query_map([ME], |r| Ok((r.get(0)?, r.get(1)?)))
            .unwrap()
            .collect::<Result<_, _>>()
            .unwrap()
    }

    fn calls(&self) -> u32 {
        std::fs::read_to_string(self.dir.join("calls"))
            .ok()
            .and_then(|t| t.trim().parse().ok())
            .unwrap_or(0)
    }

    fn wait(&self, what: &str, limit: Duration, mut check: impl FnMut(&Scene) -> bool) {
        wait_until_or(limit, what, || check(self), || self.scene());
    }

    /// 撞額度那次之後：帳號停著、那次執行收成 limited、又開了一次還沒起工人。
    fn wait_stopped(&self) {
        self.wait(
            "帳號停下、那次執行收成撞額度",
            Duration::from_secs(30),
            |s| {
                s.accounts().iter().any(|a| a.0 == ME && a.1)
                    && s.runs().first() == Some(&Some("limited".to_string()))
            },
        );
    }

    fn wait_passed(&self) {
        self.wait("接著跑、交了過", Duration::from_secs(30), |s| {
            s.runs().last() == Some(&Some("passed".to_string()))
        });
    }

    /// 第一次開新對話（`--session-id`），第二次接回同一段（`--resume` 同一個編號）。
    fn resumed_same_session(&self) {
        let argv = std::fs::read_to_string(self.dir.join("argv")).unwrap();
        let lines: Vec<&str> = argv.lines().collect();
        assert_eq!(lines.len(), 2, "{}", self.scene());
        let id = |l: &str, flag: &str| {
            let words: Vec<&str> = l.split(' ').collect();
            let at = words.iter().position(|w| *w == flag)?;
            words.get(at + 1).map(|w| (*w).to_string())
        };
        let first = id(lines[0], "--session-id").expect("第一次沒帶 --session-id");
        assert_eq!(id(lines[1], "--resume"), Some(first), "{}", self.scene());
    }
}

impl Drop for Scene {
    fn drop(&mut self) {
        if let Some(mut c) = self.child.take() {
            let _ = c.kill();
            let _ = c.wait();
        }
        let runs = runs_dir(&self.db);
        if runs.is_dir() {
            let sys = Systemd::default();
            for u in sys
                .alive(&Names::new(&runs).unwrap().all_prefix())
                .unwrap_or_default()
            {
                let _ = sys.kill(&u);
            }
        }
    }
}

fn now_secs() -> i64 {
    i64::try_from(
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_secs(),
    )
    .unwrap()
}

/// 一行額度事件：最上層 `status` 與 `resetsAt`（沒有就不放），各段用量。
fn limit_line(status: &str, resets_at: Option<i64>, windows: &str) -> String {
    let top = resets_at.map_or(String::new(), |r| format!(", \"resetsAt\": {r}"));
    format!(
        "{{\"type\": \"rate_limit_event\", \"rate_limit_info\": {{\"status\": \"{status}\"{top}, \"unifiedWindows\": {{{windows}}}}}, \"session_id\": \"x\"}}"
    )
}

/// 被拒、說了幾點重算：帳號停到那時、時間一到自己接著跑，接回同一段對話；那次執行記成撞額度、不算失敗。
#[test]
fn rejected_then_resumes_when_the_time_comes() {
    let mut s = Scene::new("resume");
    // 10 秒：要在重算前走完「帳號停下、只叫過一次」那幾行，機器忙時 4 秒會來不及（先放開、先叫第二次就紅）。
    let at = now_secs() + 10;
    s.limit_on(
        1,
        &limit_line(
            "rejected",
            Some(at),
            &format!("\"five_hour\": {{\"utilization\": 1.0, \"resetsAt\": {at}, \"status\": \"rejected\"}}, \"seven_day\": {{\"utilization\": 0.41, \"resetsAt\": {}, \"status\": \"allowed\"}}", at + 86_400),
        ),
    );
    s.start();
    s.wait_stopped();
    assert_eq!(
        s.accounts(),
        vec![(ME.to_string(), true, Some(at * 1000))],
        "{}",
        s.scene()
    );
    assert_eq!(
        s.usage(),
        vec![
            ("five_hour".to_string(), 100),
            ("seven_day".to_string(), 41)
        ]
    );
    assert_eq!(s.calls(), 1, "停著時不該再叫：{}", s.scene());
    s.wait_passed();
    assert!(now_secs() >= at, "還沒到重算時間就接著跑了：{}", s.scene());
    assert_eq!(s.calls(), 2);
    s.resumed_same_session();
    assert_eq!(
        s.runs(),
        vec![Some("limited".to_string()), Some("passed".to_string())]
    );
    s.wait("到期的帳號放開", Duration::from_secs(10), |s| {
        s.accounts().iter().all(|a| !a.1)
    });
}

/// 被拒、重算還要很久，換帳號的工具把機器換到別的帳號：下一輪就用新帳號接著跑，不等重算。
#[test]
fn rejected_then_another_account_goes_on_at_once() {
    let mut s = Scene::new("switch");
    let at = now_secs() + 3_600;
    s.limit_on(
        1,
        &limit_line(
            "rejected",
            Some(at),
            &format!("\"five_hour\": {{\"utilization\": 1.0, \"resetsAt\": {at}, \"status\": \"rejected\"}}"),
        ),
    );
    s.start();
    s.wait_stopped();
    std::fs::write(s.dir.join("account"), "other@example.com").unwrap();
    s.wait_passed();
    s.resumed_same_session();
    assert!(
        s.accounts().iter().any(|a| a.0 == ME && a.1),
        "原本那個帳號照樣停著：{}",
        s.scene()
    );
}

/// 不是額度事件、是助手訊息寫了用量上限（附重算時間）：工人一樣收掉 AI，帳號停到那一行說的時間；換帳號後接著跑。
/// 拿掉 `claude.rs` 的 `usage_limit` 或工人收掉 AI 那段，等不到帳號停下。
#[test]
fn usage_limit_message_stops_until_its_reset_time() {
    let mut s = Scene::new("usage-limit");
    let at = now_secs() + 3_600;
    s.limit_on(
        1,
        &format!(
            "{{\"type\": \"assistant\", \"error\": \"rate_limit\", \"apiError\": \"usage_limit_reached\", \"apiErrorParams\": {{\"rate_limit_info\": {{\"resetsAt\": {at}}}}}, \"session_id\": \"x\"}}"
        ),
    );
    s.start();
    s.wait_stopped();
    assert_eq!(
        s.accounts(),
        vec![(ME.to_string(), true, Some(at * 1000))],
        "{}",
        s.scene()
    );
    std::fs::write(s.dir.join("account"), "other@example.com").unwrap();
    s.wait_passed();
    s.resumed_same_session();
}

/// 回了沒見過的額度狀態：帳號停著、不設放開時間，巡好幾輪都不再叫；人跑 `foreman account release` 才接著跑。
#[test]
fn unknown_status_waits_for_release() {
    let mut s = Scene::new("unknown");
    s.limit_on(1, &limit_line("paused_by_org", None, ""));
    s.start();
    s.wait_stopped();
    assert_eq!(s.accounts(), vec![(ME.to_string(), true, None)]);
    held_until_release(&s);
}

/// 撞額度那次同時改了盯著的檔：先停下等人、頁頂亮，寫得出也撞了額度；帳號這次不停（按再試後會再撞一次、照平常停）。
/// 也是正式的 `foreman run` 從派工、比對到停下的整段。
#[test]
fn rejected_while_a_watched_file_changed_stops_for_you() {
    let mut s = Scene::new("watched");
    std::fs::write(s.dir.join("touch-1"), "").unwrap();
    s.limit_on(1, &limit_line("rejected", None, ""));
    s.start();
    s.wait("停下等你", Duration::from_secs(30), |s| {
        s.runs().first().is_some_and(Option::is_some)
    });
    assert_eq!(s.runs(), vec![Some("broken".to_string())], "{}", s.scene());
    assert!(s.accounts().iter().all(|a| !a.1), "{}", s.scene());
    let alert: String = s
        .conn()
        .query_row(
            "SELECT raw FROM alerts WHERE kind = 'guard_changed' AND cleared_at IS NULL",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert!(
        alert.contains(".claude/settings.json（多出來的）"),
        "{alert}"
    );
    let state: String = s
        .conn()
        .query_row("SELECT state FROM jobs WHERE id = 1", [], |r| r.get(0))
        .unwrap();
    assert!(state.contains("這次也撞到額度"), "{state}");
}

/// 被拒卻沒說幾點重算（最上層與每一段都沒有）：一樣停著等人放開，不猜時間。
#[test]
fn rejected_without_reset_time_waits_for_release() {
    let mut s = Scene::new("no-reset");
    s.limit_on(
        1,
        &limit_line(
            "rejected",
            None,
            "\"five_hour\": {\"utilization\": 1.0, \"status\": \"rejected\"}",
        ),
    );
    s.start();
    s.wait_stopped();
    assert_eq!(s.accounts(), vec![(ME.to_string(), true, None)]);
    held_until_release(&s);
}

/// 停著、不知道幾點放開：等 2 秒（巡二十輪）仍只叫過一次；`foreman account` 列得出停著；放開後接著跑同一段對話。
/// 資料檔不在預設位置：每一處叫人照貼的放開指令都要帶 `--db`，不然會動到別份。
fn held_until_release(s: &Scene) {
    std::thread::sleep(Duration::from_secs(2));
    assert_eq!(s.calls(), 1, "停著還叫了：{}", s.scene());
    let release = format!(
        "foreman account release {ME} --db {}",
        shell_word(&s.db.to_string_lossy())
    );
    let list = s
        .cmd()
        .args(["account", "--db"])
        .arg(&s.db)
        .output()
        .unwrap();
    let text = String::from_utf8_lossy(&list.stdout);
    assert!(
        text.contains(&format!("停著，看過後跑 {release} 放開")),
        "{text}"
    );
    // 工作那一列那句（`gate::judge`）與帳號那行分開比：兩行都有這段指令，只比指令的話漏掉一處看不出來。
    let waits = format!("看過後在終端機跑 {release} 放開");
    s.wait(
        "工作那一列寫怎麼放開",
        Duration::from_secs(10),
        |s| s.show().contains(&waits),
    );
    let show = s.show();
    assert!(
        show.contains(&format!("停著，看過後跑 {release} 放開")),
        "帳號那行：{show}"
    );
    let alerts: Vec<String> = s
        .conn()
        .prepare("SELECT raw FROM alerts WHERE cleared_at IS NULL")
        .unwrap()
        .query_map([], |r| r.get(0))
        .unwrap()
        .map(Result::unwrap)
        .collect();
    assert!(alerts.iter().any(|a| a.contains(&waits)), "{alerts:?}");
    let out = s
        .cmd()
        .args(["account", "release", ME, "--db"])
        .arg(&s.db)
        .output()
        .unwrap();
    assert!(out.status.success(), "{out:?}");
    assert!(String::from_utf8_lossy(&out.stdout).contains(&format!("放開了帳號 {ME}")));
    s.wait_passed();
    s.resumed_same_session();
    assert!(s.accounts().iter().all(|a| !a.1), "{}", s.scene());
}

/// 資料檔在預設位置時不帶 `--db`、字照舊；不在時每一句都帶。
#[test]
fn release_command_names_the_db_only_when_it_is_elsewhere() {
    let me = Ok(ME.to_string());
    let stopped = [(ME.to_string(), None)];
    for (note, want) in [
        ("", format!("跑 foreman account release {ME} 放開")),
        (
            " --db /d/f.db",
            format!("跑 foreman account release {ME} --db /d/f.db 放開"),
        ),
    ] {
        let row = gate::judge(0, &stopped, &me, note).unwrap().raw;
        assert!(row.ends_with(&want), "{row}");
        for status in ["rejected", "paused_by_org"] {
            let quota = Quota {
                status: status.to_string(),
                resets_at: None,
                limit: None,
                windows: Default::default(),
                raw: String::new(),
            };
            let alert = gate::stop_of(0, ME, &quota, note).alert;
            assert!(alert.ends_with(&want), "{alert}");
        }
    }
}

/// 只有 7 天那段、沒有 5 小時那段（有些帳號讀不到）：照跑、不停帳號、只記 7 天那段的用量。
#[test]
fn no_five_hour_window_is_not_an_error() {
    let mut s = Scene::new("no-five");
    let at = now_secs() + 86_400;
    s.limit_on(
        1,
        &limit_line(
            "allowed",
            Some(at),
            &format!("\"seven_day\": {{\"utilization\": 0.52, \"resetsAt\": {at}, \"status\": \"allowed\"}}"),
        ),
    );
    // 被允許時 AI 照樣做完：第 1 次被叫印完額度行接著交「過」，不等著被收。
    std::fs::rename(s.dir.join("limit-1.jsonl"), s.dir.join("before-1.jsonl")).unwrap();
    s.start();
    s.wait_passed();
    assert_eq!(s.calls(), 1);
    assert_eq!(s.runs(), vec![Some("passed".to_string())]);
    s.wait(
        "記下 7 天那段的用量",
        Duration::from_secs(10),
        |s| s.usage() == vec![("seven_day".to_string(), 52)],
    );
    assert!(s.accounts().iter().all(|a| !a.1), "{}", s.scene());
}
