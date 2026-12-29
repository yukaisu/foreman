//! 守 `scripts/own-systemd.sh`（檢查時另起一個只給測試用的使用者層 systemd）：起得來；它開的服務待在叫它的那一組底下，
//! 不會跑到這台電腦真的那個去，也看不到叫它的那邊的工作記號；結束、被叫停、起不來之後都不留東西；指令的結束碼照交，起不來時分得出來。
//!
//! 邊界：這支腳本要在自己開得了子資料夾的那一組裡叫，測試可能從登入的終端機跑，所以一律先用 `systemd-run --user`
//! 起一個單位、在裡面叫它。跑檢查時這裡連到的就是外層那個私用的，等於順便驗了「裡面再起一層」。
//! 保護不到：真的 foreman 起的那一組（登記專案時由它查）；整支被強制結束時留下的暫存資料夾（跑測試時會另外清）。
#![allow(clippy::unwrap_used, clippy::expect_used)]

#[path = "exec_file/mod.rs"]
mod exec_file;
#[path = "scratch/mod.rs"]
mod scratch;

use std::path::{Path, PathBuf};
use std::process::{Child, Command, Output, Stdio};
use std::time::{Duration, Instant};

fn script() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../scripts/own-systemd.sh")
}

struct Site {
    dir: PathBuf,
    unit: String,
}

impl Site {
    fn new(test: &str) -> Site {
        Site {
            dir: scratch::make("foreman-service", &format!("own-{test}")),
            unit: format!("foreman-own-systemd-test-{}-{test}", std::process::id()),
        }
    }

    /// 在一個新的單位裡跑 `before`（一段 sh）再叫腳本跑 `body`（一段 sh，`$D` 是這支測試的資料夾）。
    fn command(&self, before: &str, body: &str) -> Command {
        std::fs::write(self.dir.join("body.sh"), body).unwrap();
        // 腳本結束後、單位還在時就清點：單位一結束，系統會把剩下的收光，看不出腳本自己收了沒。
        // 被叫停的指令收到訊號到真的結束要一下，最多等 3 秒。`left` 是這個單位裡還剩哪些程式、哪些子資料夾。
        let start = format!(
            r#"export D='{dir}'
sed -n 's/^0:://p' /proc/self/cgroup > "$D/group"
{before}
bash '{script}' sh "$D/body.sh" &
echo $! > "$D/script"
wait $!
rc=$?
U=/sys/fs/cgroup$(cat "$D/group")
for i in $(seq 30); do
  : > "$D/left"
  find "$U" -mindepth 1 -type d >> "$D/left"
  for p in $(find "$U" -name cgroup.procs -exec cat {{}} +); do
    [ "$p" = $$ ] || tr '\0' ' ' 2> /dev/null < "/proc/$p/cmdline" >> "$D/left" || true
  done
  [ -s "$D/left" ] || break
  sleep 0.1
done
exit $rc
"#,
            dir = self.dir.display(),
            script = script().display(),
        );
        std::fs::write(self.dir.join("start.sh"), start).unwrap();
        let mut cmd = Command::new("systemd-run");
        cmd.args(["--user", "--quiet", "--collect", "--wait", "--pipe"])
            .args(["-p", "Delegate=memory", "-p", "TimeoutStopSec=20"])
            .arg(format!("--unit={}", self.unit))
            .arg("/bin/sh")
            .arg(self.dir.join("start.sh"))
            .stdin(Stdio::null());
        cmd
    }

    fn run(&self, before: &str, body: &str) -> Output {
        self.command(before, body).output().unwrap()
    }

    fn read(&self, name: &str) -> String {
        let text = std::fs::read_to_string(self.dir.join(name));
        text.unwrap_or_else(|e| panic!("沒寫出 {name}：{e}"))
            .trim()
            .to_string()
    }

    fn wait_for(&self, name: &str) {
        let until = Instant::now() + Duration::from_secs(30);
        while !self.dir.join(name).exists() {
            assert!(Instant::now() < until, "30 秒還沒有 {name}");
            std::thread::sleep(Duration::from_millis(20));
        }
    }

    /// 單位裡什麼都不剩、服務不在了、暫存資料夾也刪了。
    fn nothing_left(&self, how: &str) {
        assert_eq!(self.read("left"), "", "{how}：單位裡還有東西");
        let home = self.read("home");
        let home = Path::new(&home).parent().unwrap();
        assert!(home.starts_with("/dev/shm"), "{}", home.display());
        let pid = self.read("pid");
        let until = Instant::now() + Duration::from_secs(15);
        while home.exists() || Path::new("/proc").join(&pid).exists() {
            assert!(
                Instant::now() < until,
                "{how}：還留著（{} 或程式 {pid}）",
                home.display()
            );
            std::thread::sleep(Duration::from_millis(20));
        }
    }
}

/// 起一個不理 TERM 的服務，記下它的編號、在哪一組、暫存資料夾在哪。
const SERVICE: &str = r#"
echo "$XDG_RUNTIME_DIR" > "$D/home"
cat > "$D/service.sh" <<'X'
trap '' TERM
sed -n 's/^0:://p' /proc/self/cgroup > "$1/service-group"
echo $$ > "$1/pid.new" && mv "$1/pid.new" "$1/pid"
while :; do sleep 1; done
X
systemd-run --user --quiet sh "$D/service.sh" "$D" || exit 90
n=0; until [ -e "$D/pid" ]; do n=$((n + 1)); [ $n -lt 500 ] || exit 91; sleep 0.02; done
"#;

fn said(out: &Output) -> String {
    let text = [out.stdout.clone(), out.stderr.clone()].concat();
    String::from_utf8_lossy(&text).into_owned()
}

#[test]
fn its_services_stay_inside_and_nothing_is_left_when_it_ends() {
    let s = Site::new("end");
    // 等得到結束、結束碼收得到，是測試最常用的叫法。
    let body = format!(
        "{SERVICE}\nsystemd-run --user --quiet --wait sh -c 'exit 5'; echo $? > \"$D/inner\"\nexit 7\n"
    );
    let out = s.run("", &body);
    assert_eq!(out.status.code(), Some(7), "{}", said(&out));
    assert_eq!(s.read("inner"), "5");
    let (outer, inner) = (s.read("group"), s.read("service-group"));
    assert!(
        inner.starts_with(&format!("{outer}/")),
        "開到外面去了：{inner}，應該在 {outer} 底下"
    );
    // 最後 20 行要留給真的原因，收掉時不能多印。
    assert_eq!(said(&out), "", "多印了東西");
    s.nothing_left("結束");
}

/// 工作裡的 AI 跑測試時環境有工作記號：它開的服務看不到（不然測試起的工人一啟動就不收），直接跑的指令仍看得到。
#[test]
fn its_services_do_not_see_the_job_marks_but_the_command_does() {
    let s = Site::new("marks");
    let see = r#"echo "${FOREMAN_JOB-沒有} ${FOREMAN_RUN-沒有}""#;
    let body = format!(
        "cat > \"$D/see.sh\" <<'X'\n{see}\nX\n\
         sh \"$D/see.sh\" > \"$D/direct\"\n\
         systemd-run --user --quiet --wait --pipe sh \"$D/see.sh\" > \"$D/service\"\n"
    );
    let out = s.run("export FOREMAN_JOB=7 FOREMAN_RUN=2", &body);
    assert_eq!(out.status.code(), Some(0), "{}", said(&out));
    assert_eq!(s.read("direct"), "7 2");
    assert_eq!(s.read("service"), "沒有 沒有");
}

/// 只叫停腳本自己（檢查被停掉時就是這樣）：指令跟著停，私用的那個與它開的都收掉。
#[test]
fn stopping_it_leaves_nothing() {
    let s = Site::new("stop");
    let body = format!(
        "{SERVICE}\necho $$ > \"$D/body\"; touch \"$D/up\"; sleep 60; touch \"$D/after\"\n"
    );
    let mut child: Child = s.command("", &body).spawn().unwrap();
    s.wait_for("up");
    let kill = Command::new("kill").arg(s.read("script")).status().unwrap();
    assert!(kill.success());
    assert_eq!(child.wait().unwrap().code(), Some(143));
    s.nothing_left("叫停");
    assert!(!Path::new("/proc").join(s.read("body")).exists());
    assert!(!s.dir.join("after").exists());
}

/// 起不來：指令沒有跑、結束碼 3、記號檔寫了原因。指令自己回 3 的不會有記號檔，指令也看不到那個變數。
#[test]
fn when_it_cannot_start_the_command_does_not_run() {
    let s = Site::new("cannot");
    let mark = "export OWN_SYSTEMD_FAILED=\"$D/failed\"";
    // 這一組不准再開子資料夾，跟登入的終端機、一般 AI 對話那種一樣開不出來。
    let full = format!(
        "{mark}\necho 0 > \"/sys/fs/cgroup$(cat \"$D/group\")/cgroup.max.descendants\" || exit 92"
    );
    let out = s.run(&full, "touch \"$D/ran\"\n");
    assert_eq!(out.status.code(), Some(3), "{}", said(&out));
    assert!(!s.dir.join("ran").exists(), "起不來還是跑了指令");
    assert!(s.read("failed").contains("開不了子資料夾"));
    assert!(said(&out).contains("起不來，指令沒有跑"), "{}", said(&out));

    std::fs::remove_file(s.dir.join("failed")).unwrap();
    let body = "echo \"${OWN_SYSTEMD_FAILED-沒有}\" > \"$D/seen\"; exit 3\n";
    let out = s.run(mark, body);
    assert_eq!(out.status.code(), Some(3), "{}", said(&out));
    assert_eq!(s.read("seen"), "沒有");
    assert!(!s.dir.join("failed").exists());
}

/// 那一組刪不掉時說得出來（用假的 `rmdir` 演），結束碼照交。
#[test]
fn a_group_it_cannot_remove_is_said() {
    let s = Site::new("stuck");
    let bin = s.dir.join("bin");
    std::fs::create_dir(&bin).unwrap();
    exec_file::write(&bin.join("rmdir"), "#!/bin/sh\nexit 1\n");
    let out = s.run("export PATH=\"$D/bin:$PATH\"", "exit 6\n");
    assert_eq!(out.status.code(), Some(6), "{}", said(&out));
    let text = said(&out);
    assert_eq!(text.lines().count(), 1, "{text}");
    assert!(text.contains("那一組收不掉"), "{text}");
}

#[test]
fn without_a_command_it_says_how_to_use_it() {
    let out = Command::new("bash").arg(script()).output().unwrap();
    assert_eq!(out.status.code(), Some(2));
}
