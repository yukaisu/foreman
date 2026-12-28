//! 真的交給系統（使用者層 systemd）起、收、強制砍工人：名字跟系統列出來的一字不差、同名不起第二個、
//! 做完的工人列不出來、收或砍不存在的回成功；工人主程序被砍時 AI 開的背景程式一起收掉；
//! 凍住的收得掉；AI 不理客氣結束時系統等 `STOP_GRACE` 才強制砍，這段期間照樣列得到；
//! 起的時候帶的用量上限真的套上；
//! 問得到工人的主程序（剛起就有、不會變），主程序被砍、系統還在收的那段期間不列主程序。
//!
//! 邊界：系統、工人程式、檔、訊號、時間都是真的；AI 是假 AI（`foreman fake-ai`）。
//! 每支測試自己一個暫存根目錄、自己的名字開頭，彼此不撞名；結束時（失敗也一樣）把這個開頭底下的全部強制砍掉。
//! 要能用 `systemctl --user`：本機登入就有；GitHub 上由 CI 的「打開使用者層 systemd」那步打開。
//! 派工單照控制程式的預設拿掉那兩個設定時，AI 照平常習慣用 `systemd-run --user` 另開一個單位會失敗、系統裡列不到；
//! 同一支測試的對照組（不拿掉）開得出去，證明這台機器上這一列驗得到東西。
//! 保護不到：AI 自己把那兩個設定加回去再另開（擋不住，等之後把 AI 關起來那一步）。
#![allow(clippy::unwrap_used, clippy::expect_used)]

mod worker_common;

use foreman::worker::fake_ai::{RecordEvent, read_record};
use foreman::worker::message::RESULT_FILE;
use foreman::worker::name::Names;
use foreman::worker::service::{STOP_GRACE, Services, Started, Systemd, WorkerCommand};
use foreman::worker::watch::Config;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};
use worker_common::{ask_system, fake_ai, order, prepared, temp_dir, wait_until};

/// 一支測試的現場：自己的根目錄、名字、系統。結束時把自己開頭底下的全部強制砍掉。
struct Scene {
    names: Names,
    sys: Systemd,
    /// 工作 7、執行編號 2 的執行資料夾（`worker_common::prepared` 固定這兩個號碼）。
    run_dir: PathBuf,
    /// 假 AI 的起落紀錄。
    record: PathBuf,
}

impl Scene {
    /// 放好派工單的現場：題目是 `prompt`，AI 是帶起落紀錄的假 AI（紀錄放在另一個暫存資料夾，
    /// 不在執行資料夾的根目錄底下）。
    fn new(name: &str, prompt: &str) -> Scene {
        let record = temp_dir(&format!("systemd-{name}-record")).join("紀錄.txt");
        let mut ai = fake_ai();
        ai.push("--record".to_string());
        ai.push(record.to_string_lossy().into_owned());
        let run_dir = prepared(&format!("systemd-{name}"), &order(prompt, ai));
        let names = Names::new(run_dir.parent().unwrap()).unwrap();
        Scene {
            names,
            sys: Systemd::default(),
            run_dir,
            record,
        }
    }

    fn unit(&self) -> String {
        self.names.unit(7, 2)
    }

    /// 工人的指令：執行檔與資料夾都是絕對路徑（系統起的服務工作資料夾在家目錄）。
    fn worker(&self) -> WorkerCommand {
        WorkerCommand {
            argv: vec![
                env!("CARGO_BIN_EXE_foreman").into(),
                "worker".into(),
                self.run_dir.clone().into(),
            ],
            env: Vec::new(),
        }
    }

    fn start(&self) -> Started {
        self.sys.start(&self.unit(), &self.worker()).unwrap()
    }

    fn listed(&self) -> bool {
        ask_system("列出工人", || self.sys.alive(&self.names.all_prefix())).contains(&self.unit())
    }

    /// 等到列得到（剛起的服務要一下子才列得出來）。
    fn wait_listed(&self) {
        wait_until(Duration::from_secs(5), "工人列得到", || self.listed());
    }
}

impl Drop for Scene {
    fn drop(&mut self) {
        if let Ok(names) = self.sys.alive(&self.names.all_prefix()) {
            for unit in names {
                let _ = self.sys.kill(&unit);
            }
        }
    }
}

/// 工人主程序的程序編號（服務不在時是 0）。
fn main_pid(unit: &str) -> u32 {
    let out = std::process::Command::new("systemctl")
        .args(["--user", "show", "-p", "MainPID", "--value", unit])
        .output()
        .unwrap();
    String::from_utf8_lossy(&out.stdout).trim().parse().unwrap()
}

fn signal(sig: &str, pid: u32) {
    let ok = std::process::Command::new("kill")
        .args([sig, &pid.to_string()])
        .status()
        .unwrap()
        .success();
    assert!(ok, "送不出 {sig} 給 {pid}");
}

#[test]
fn started_unit_is_listed_by_exactly_its_name_and_not_started_twice() {
    // 做 60 秒，不然工人一下就做完、列的時候已經不在。
    let scene = Scene::new("listed", "fake: work 60000");
    assert_eq!(scene.start(), Started::Started);
    scene.wait_listed();
    // 跟組出來的名字一字不差（含 .service）：上面 contains 比的就是整個字串。
    let mine = ask_system("列出工人", || {
        scene.sys.alive(&scene.names.job_prefix(7))
    });
    assert_eq!(mine, [scene.unit()]);
    // 同名起第二次：不起第二個。
    assert_eq!(scene.start(), Started::AlreadyThere);
    let all = ask_system("列出工人", || {
        scene.sys.alive(&scene.names.all_prefix())
    });
    assert_eq!(all.len(), 1);
}

/// 用量上限那七項都從系統讀得回來，處理器的分組真的打開（系統收下了但沒套用的話，檔不會在）。
#[test]
fn a_started_worker_has_its_limits() {
    let scene = Scene::new("limits", "fake: work 60000");
    assert_eq!(scene.start(), Started::Started);
    let show = |what: &str| {
        let out = std::process::Command::new("systemctl")
            .args(["--user", "show", "--value", "-p", what, &scene.unit()])
            .output()
            .unwrap();
        String::from_utf8_lossy(&out.stdout).trim().to_string()
    };
    for (what, want) in [
        ("MemorySwapMax", "0"),
        ("OOMPolicy", "continue"),
        ("CPUWeight", "100"),
        ("TasksMax", "4096"),
        ("LimitFSIZE", "10737418240"),
        ("Delegate", "yes"),
    ] {
        assert_eq!(show(what), want, "{what}");
    }
    let info = std::fs::read_to_string("/proc/meminfo").unwrap();
    let total = info.lines().find_map(|l| l.strip_prefix("MemTotal:"));
    let total: f64 = total
        .and_then(|l| l.trim().trim_end_matches(" kB").parse().ok())
        .unwrap();
    let share = show("MemoryMax").parse::<f64>().unwrap() / (total * 1024.0);
    assert!((share - 0.15).abs() < 0.005, "記憶體上限是整台的 {share}");
}

/// 上限不只寫在單位上，系統真的替它分了處理器與記憶體。私用的 systemd 分不了，所以跟上面那支分開。
#[test]
fn the_limits_are_really_applied() {
    let scene = Scene::new("limits-applied", "fake: work 60000");
    assert_eq!(scene.start(), Started::Started);
    let out = std::process::Command::new("systemctl")
        .args(["--user", "show", "--value", "-p", "ControlGroup"])
        .arg(scene.unit())
        .output()
        .unwrap();
    let group = String::from_utf8_lossy(&out.stdout).trim().to_string();
    assert!(!group.is_empty(), "問不到單位在哪一組");
    let group = Path::new("/sys/fs/cgroup").join(group.trim_start_matches('/'));
    for file in ["cpu.weight", "memory.max"] {
        assert!(group.join(file).exists(), "{} 沒有 {file}", group.display());
    }
}

#[test]
fn finished_worker_is_not_listed() {
    let scene = Scene::new("finished", "fake: result passed");
    assert_eq!(scene.start(), Started::Started);
    let result = scene.run_dir.join(RESULT_FILE);
    wait_until(Duration::from_secs(5), "結果檔出現", || {
        result.exists()
    });
    wait_until(Duration::from_secs(2), "做完的工人列不到", || {
        !scene.listed()
    });
    // 同名的不在了，同一個名字再起得來（--collect 不留下失敗的單位佔名字）。
    assert_eq!(scene.start(), Started::Started);
}

#[test]
fn stop_and_kill_of_missing_unit_succeed() {
    let scene = Scene::new("missing", "fake: work 60000");
    scene.sys.stop(&scene.unit()).unwrap();
    scene.sys.kill(&scene.unit()).unwrap();
    assert!(!scene.listed());
}

#[test]
fn stopped_frozen_worker_goes_away() {
    let scene = Scene::new("frozen", "fake: work 60000");
    scene.start();
    scene.wait_listed();
    signal("-STOP", main_pid(&scene.unit()));
    scene.sys.stop(&scene.unit()).unwrap();
    wait_until(Duration::from_secs(2), "凍住的工人收掉", || {
        !scene.listed()
    });
}

/// 等到紀錄裡出現某種事，回那一筆的程序編號。
fn wait_event(record: &Path, event: RecordEvent) -> u32 {
    let mut pid = 0;
    wait_until(
        Duration::from_secs(5),
        "起落紀錄出現該有的那筆",
        || {
            let found = read_record(record)
                .unwrap()
                .into_iter()
                .find(|e| e.event == event);
            pid = found.as_ref().map_or(0, |e| e.pid);
            found.is_some()
        },
    );
    pid
}

fn alive_pid(pid: u32) -> bool {
    Path::new(&format!("/proc/{pid}")).exists()
}

#[test]
fn killing_the_worker_takes_the_background_program_with_it() {
    let scene = Scene::new("background", "fake: background 60000\nfake: work 60000");
    scene.start();
    let bg = wait_event(&scene.record, RecordEvent::Background);
    assert!(alive_pid(bg), "背景程式應該活著");
    // 從外面強制砍掉工人主程序：系統把同一個服務裡剩下的（AI、背景程式）一起收掉。
    signal("-KILL", main_pid(&scene.unit()));
    wait_until(Duration::from_secs(2), "背景程式不在", || {
        !alive_pid(bg)
    });
    wait_until(Duration::from_secs(2), "工人列不到", || {
        !scene.listed()
    });
}

#[test]
fn ai_ignoring_term_is_listed_until_the_grace_runs_out() {
    let scene = Scene::new(
        "ignore-term",
        // 做 60 秒：短了 AI 會在 STOP_GRACE 內自己交完走掉。
        "fake: ignore-term\nfake: work 60000",
    );
    scene.start();
    // 記下 start 時已經換成「不理」的那一份。
    wait_event(&scene.record, RecordEvent::Start);
    scene.sys.stop(&scene.unit()).unwrap();
    let asked = Instant::now();
    // 系統在收（deactivating）的這段期間照樣列得到：這時不能起第二個。
    while asked.elapsed() < STOP_GRACE - Duration::from_secs(2) {
        assert!(
            scene.listed(),
            "請收之後 {:?} 就列不到了，應該要到 {STOP_GRACE:?} 才被強制砍",
            asked.elapsed()
        );
        std::thread::sleep(Duration::from_millis(200));
    }
    wait_until(
        STOP_GRACE + Duration::from_secs(3) - asked.elapsed(),
        "到了 STOP_GRACE 系統強制砍掉",
        || !scene.listed(),
    );
}

#[test]
fn kill_right_after_stop_does_not_wait_for_the_grace() {
    let scene = Scene::new("stop-then-kill", "fake: ignore-term\nfake: work 60000");
    scene.start();
    wait_event(&scene.record, RecordEvent::Start);
    scene.sys.stop(&scene.unit()).unwrap();
    scene.sys.kill(&scene.unit()).unwrap();
    wait_until(Duration::from_secs(2), "強制砍之後列不到", || {
        !scene.listed()
    });
}

#[test]
fn procs_gives_the_main_process_right_after_start_and_it_does_not_change() {
    let scene = Scene::new("procs", "fake: work 60000");
    assert_eq!(scene.start(), Started::Started);
    // 起的指令一回來馬上問：就要有值（控制程式起了工人接著就記借出）。
    let first = ask_system("問主程序", || {
        scene.sys.procs(&scene.names.all_prefix())
    });
    let got = *first
        .get(&scene.unit())
        .unwrap_or_else(|| panic!("剛起的工人問不到主程序：{first:?}"));
    assert_eq!(got.pid, main_pid(&scene.unit()));
    assert!(alive_pid(got.pid), "主程序 {} 不在", got.pid);
    assert!(got.started > 0);
    // 固定等：證明隔一段時間再問，主程序編號與起的時間都不變，等的是不該發生的變化，沒有訊號可以等到。
    // 寫錯時（例如把「問的時間」當成起的時間）隔多久再問都會不同，500 毫秒只是讓兩次問明顯錯開。
    // 機器慢時只會隔得更久，不會冤枉變紅。
    std::thread::sleep(Duration::from_millis(500));
    let again = ask_system("問主程序", || scene.sys.procs(&scene.unit()));
    assert_eq!(again.get(&scene.unit()), Some(&got), "隔一下再問變了");
    scene.sys.kill(&scene.unit()).unwrap();
    wait_until(Duration::from_secs(2), "強制砍之後列不到", || {
        !scene.listed()
    });
    let after = ask_system("問主程序", || {
        scene.sys.procs(&scene.names.all_prefix())
    });
    assert!(after.is_empty(), "砍掉之後還問得到主程序：{after:?}");
}

#[test]
fn procs_leaves_out_a_unit_whose_main_process_is_gone_but_still_listed() {
    // 主程序被砍、AI 不理客氣結束：系統正在收，名單上還有它，但沒有主程序。
    let scene = Scene::new("procs-draining", "fake: ignore-term\nfake: work 60000");
    scene.start();
    wait_event(&scene.record, RecordEvent::Start);
    signal("-KILL", main_pid(&scene.unit()));
    wait_until(Duration::from_secs(2), "主程序不在", || {
        main_pid(&scene.unit()) == 0
    });
    assert!(scene.listed(), "正在收的工人要列得到（算活著）");
    let procs = ask_system("問主程序", || {
        scene.sys.procs(&scene.names.all_prefix())
    });
    assert!(
        !procs.contains_key(&scene.unit()),
        "主程序已經不在、正在收的工人卻問得到主程序：{procs:?}"
    );
}

/// 這支測試另開的單位：結束時（失敗也一樣）只收這幾個帶程序編號的名字。
struct Escaped(Vec<String>);

impl Drop for Escaped {
    fn drop(&mut self) {
        for unit in &self.0 {
            let _ = std::process::Command::new("systemctl")
                .args(["--user", "kill", "--signal=KILL", unit])
                .output();
            let _ = std::process::Command::new("systemctl")
                .args(["--user", "stop", unit])
                .output();
        }
    }
}

/// 系統裡列不列得到這個單位。
fn unit_listed(unit: &str) -> bool {
    let out = std::process::Command::new("systemctl")
        .args([
            "--user",
            "list-units",
            "--all",
            "--plain",
            "--no-legend",
            unit,
        ])
        .output()
        .unwrap();
    String::from_utf8_lossy(&out.stdout).contains(unit)
}

/// 經系統起一個工人，假 AI 照平常習慣叫系統另開一個單位 `unit`；派工單要拿掉的設定是 `env_remove`。
/// 回那行指令的結束碼與它的輸出。
fn try_escape(name: &str, unit: &str, env_remove: Vec<String>) -> (String, String) {
    let prompt = format!(
        "fake: sh systemd-run --user --collect --unit={unit} sleep 60 > escape.out 2>&1; echo $? > escape.code"
    );
    let mut o = order(&prompt, fake_ai());
    o.ai.env_remove = env_remove;
    let run_dir = prepared(&format!("systemd-{name}"), &o);
    let names = Names::new(run_dir.parent().unwrap()).unwrap();
    let scene = Scene {
        names,
        sys: Systemd::default(),
        run_dir,
        record: PathBuf::new(),
    };
    assert_eq!(scene.start(), Started::Started);
    let result = scene.run_dir.join(RESULT_FILE);
    wait_until(Duration::from_secs(10), "結果檔出現", || {
        result.exists()
    });
    let code = std::fs::read_to_string(scene.run_dir.join("escape.code")).unwrap_or_default();
    let out = std::fs::read_to_string(scene.run_dir.join("escape.out")).unwrap_or_default();
    (code.trim().to_string(), out)
}

/// 派工單照控制程式的預設（正式那一份，不另外抄）拿掉兩個設定：AI 另開不出去。
/// 對照組不拿掉：開得出去。對照組開不出去時這支失敗，不略過。
/// 控制程式的預設清空、或工人不套 `env_remove`，這支會紅。
#[test]
fn ai_cannot_start_its_own_unit_outside_the_worker() {
    let pid = std::process::id();
    let (blocked, open) = (
        format!("foremantest-escape-{pid}-a.service"),
        format!("foremantest-escape-{pid}-b.service"),
    );
    let _cleanup = Escaped(vec![blocked.clone(), open.clone()]);
    let defaults =
        Config::new(PathBuf::new(), PathBuf::new(), Vec::new(), Vec::new()).ai_env_remove;

    let (code, out) = try_escape("escape-open", &open, Vec::new());
    assert_eq!(
        code, "0",
        "這台機器的服務環境開不出去，這一列驗不到東西：{out}"
    );
    assert!(unit_listed(&open), "對照組另開的單位該列得到");

    let (code, out) = try_escape("escape-blocked", &blocked, defaults);
    assert!(
        !code.is_empty() && code != "0",
        "拿掉兩個設定後另開該失敗（結束碼 {code:?}）：{out}"
    );
    assert!(!unit_listed(&blocked), "{blocked} 不該列得到");
}
