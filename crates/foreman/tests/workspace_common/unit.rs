//! 用系統服務真的起一次 `foreman program`：單位名、參數跟正式的一樣（`worker/service.rs` 的 `start`），跑完才回來。
//! 直接叫函式時不是自己一個單位，走的是弱的收法（`engine/program/pen.rs`）；要看真的關住、收光、收不掉，用這裡。
//! GitHub 上已經打開使用者層 systemd（ci.yml）。
#![allow(clippy::unwrap_used, clippy::expect_used, dead_code)]

use foreman::engine::program::message::read_order;
use foreman::worker::name::Names;
use foreman::worker::service::LIMITS;
use std::path::Path;
use std::process::{Command, Output, Stdio};

const BIN: &str = env!("CARGO_BIN_EXE_foreman");

/// 貼進檢查腳本的一段 sh：留一支 `sleep 300`，把它搬到關住腳本的那一組外面（foreman 自己那一組），收不掉。
/// 跑完 `$left` 是它的編號，而且已經搬好。
pub const ESCAPE_UP: &str = r#"
to=/sys/fs/cgroup$(sed -n 's/^0:://p' /proc/self/cgroup); to=${to%/checks}/foreman
setsid sh -c 'echo $$ > "$1/cgroup.procs" && exec sleep 300' sh "$to" < /dev/null > /dev/null 2>&1 &
left=$!
until [ "$(cat /proc/$left/comm)" = sleep ]; do sleep 0.02; done
"#;

/// 貼在會吃記憶體的檢查腳本最前面：等 foreman 搬出腳本那一組、上限套好（最多 5 秒）再往下，`$max` 是上限的檔。
/// 機器忙時要十幾毫秒。測試的上限很小，先吃過頭的話，套上限那一下會連腳本自己、甚至還沒搬走的 foreman 一起停；
/// 正式的上限大得多，那麼短吃不到。
pub const CAPPED: &str = r#"max="/sys/fs/cgroup$(sed -n 's/^0:://p' /proc/self/cgroup)/memory.max"
for i in $(seq 250); do [ "$(cat "$max")" = max ] || break; sleep 0.02; done"#;

/// 一支程式一口氣吃 300 MB 記憶體，比用到它的每個單位上限都大，照理吃到一半就被停。有自己的盡頭：foreman 跑自己的檢查時，
/// 單位的上限套不上（`scripts/own-systemd.sh`），一直吃的寫法會吃到整個檢查的上限（約 19 GB），連別的測試一起被停。
/// 只能有一支程式在要記憶體：寫成 `head … | tail` 時，`tail` 被停了、記憶體還沒還完，`head` 又來要，系統會再停一支，偶爾停到 foreman。
pub const EAT: &str = "dd if=/dev/zero of=/dev/null bs=300000000 count=1";

/// 起 `foreman program <dir>`，等它結束。`dir` 裡要先寫好派工單。
/// `before` 是起 foreman 之前在同一個單位裡先做的一段 sh（可空），`$U` 是單位那一層的路徑；做完 `exec` 成 foreman，
/// 所以還是系統直接起的那一支。寫成檔再起：直接放在 `systemd-run` 的參數裡，它會把 `$$` 換成 `$`。
pub fn run(dir: &Path, before: &str, env: &[(&str, &str)]) -> Output {
    run_with(dir, before, env, &[])
}

/// 同 `run`；`limits` 排在正式的用量上限後面，同一項以後面的為準（例如把記憶體調小）。
pub fn run_with(dir: &Path, before: &str, env: &[(&str, &str)], limits: &[&str]) -> Output {
    let order = read_order(dir).unwrap().expect("沒寫派工單");
    let unit = Names::new(dir.parent().unwrap())
        .unwrap()
        .unit(order.job, order.run);
    let start = dir.join("start.sh");
    let text = format!(
        "U=/sys/fs/cgroup$(sed -n 's/^0:://p' /proc/self/cgroup)\n{before}\nexec '{BIN}' program '{}'\n",
        dir.display()
    );
    std::fs::write(&start, text).unwrap();
    Command::new("systemd-run")
        .args(["--user", "--quiet", "--collect", "--wait", "--pipe"])
        .arg(format!("--unit={unit}"))
        .args(["-p", "TimeoutStopSec=10", "-p", "KillMode=control-group"])
        .args(LIMITS.iter().chain(limits).flat_map(|l| ["-p", l]))
        .args(env.iter().map(|(k, v)| format!("--setenv={k}={v}")))
        .arg("/bin/sh")
        .arg(&start)
        .stdin(Stdio::null())
        .output()
        .unwrap()
}
