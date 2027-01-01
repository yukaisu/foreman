//! `stage_script.rs` 與 `stage_script_readme.rs` 共用的：把 `scripts/stage.sh` 複製到暫存 git repo、放好假指令、跑一次。
//!
//! 只放兩邊都用到的。讀 README 或 `scripts/web-check.mjs` 的不要放這裡：小檢查照「哪個測試會讀哪個檔」挑要跑的
//! （`scripts/long-tests.mjs`），放進來兩支測試檔都會被算成讀它，只改網頁時就要多等 `stage_script` 那 40 秒。
//! 用的一方自己引 `exec_file`、`scratch`。
#![allow(clippy::unwrap_used, clippy::expect_used, dead_code)]

use super::{exec_file, scratch};
use std::os::unix::process::{CommandExt, ExitStatusExt};
use std::path::{Path, PathBuf};
use std::process::Command;

/// 接在會改東西或跑檢查的假指令「寫一行記錄」後面：記錄那行是 `DIE_AT` 開頭時，把整組強制砍掉（連換版腳本自己），
/// 演「換版換到一半被中斷」。`DIE_WHEN`：`before` 在這支做事之前，`after` 在它做完之後（中途 `exit` 的也算）。
/// 砍的是整組，所以帶 `DIE_AT` 的那次一定要另起一組（`Site::run_args`），不然會砍到測試自己。
pub const DIE: &str = r##"line="${0##*/} $*"
die() { [ -n "$DIE_AT" ] && [ "$DIE_WHEN" = "$1" ] && case "$line" in "$DIE_AT"*) kill -KILL 0 ;; esac; }
trap 'code=$?; die after; exit $code' EXIT
die before
"##;

/// 記錄那行之後接上 `DIE` 的假指令。
pub fn can_die(fake: &str) -> String {
    let at = fake.find(">> \"$LOG\"\n").unwrap() + ">> \"$LOG\"\n".len();
    format!("{}{DIE}{}", &fake[..at], &fake[at..])
}

/// `install` 把當時的換版紀錄抄一份到 `$STATE/note-at-install`（正式那套的）與 `$STATE/<紀錄檔名>-at-install`
/// （測試環境的兩份）：看得出裝之前寫的是什麼。
/// `REBUILT` 有值時裝一份多一行的（真的 cargo 又編了一次、內容不同）；`NOTE_STUCK` 有值時把紀錄換成資料夾，之後補寫會失敗。
pub const CARGO: &str = r##"#!/bin/sh
echo "cargo $*" >> "$LOG"
case "$1" in
build) mkdir -p target/release && cp "$FAKE_FOREMAN" target/release/foreman ;;
install)
  root=; prev=
  for a in "$@"; do [ "$prev" = --root ] && root=$a; prev=$a; done
  mkdir -p "${root:-$HOME/.cargo}/bin" && cp "$FAKE_FOREMAN" "${root:-$HOME/.cargo}/bin/foreman"
  note=$(dirname "$FOREMAN_STAGE_PROD_UNIT")/foreman.db.installed-sha256
  [ -f "$note" ] && cp "$note" "$STATE/note-at-install"
  for n in "$FOREMAN_STAGE_HOME"/foreman.db.installed-*; do [ -f "$n" ] && cp "$n" "$STATE/${n##*/}-at-install"; done
  [ -n "$REBUILT" ] && echo "# 又編了一次" >> "${root:-$HOME/.cargo}/bin/foreman"
  [ -n "$NOTE_STUCK" ] && rm -f "$note" && mkdir "$note"
  exit 0 ;;
esac
"##;

/// 大檢查過了沒：`GREEN` 是問某一筆時的結束碼、`NEWEST` 是問最新綠點時的、`ON_GITHUB` 是問在 GitHub 上過了沒時的，沒給都是 0。
/// `GREEN_ONLY` 有值時只有那一筆是綠的。`STATE_CODE` 是問某一筆到哪了的結束碼（沒給是 0），印的字照真的那支；4 印 `STATE_SAID`。
/// `MOVE_HEAD` 有值時，回答到哪了之前先多提交一筆（演等的時候版本變了）；`DIRTY` 有值時改一個檔。
/// 急修：`PICKED` 是問「都是從主分支挑過來的嗎」的結束碼（沒給是 1，不是）、`KEEPS` 是問「正式版急修過的都有嗎」的（沒給是 0，都有）；1 都印一筆。
/// 兩份真瀏覽器檢查的替身（帶 `--foreman` 的是真程式那份）。`NODE_BAD`：`fixtures`／`real` 那一份先印一條問題、
/// 再印 30 張截圖上的同一個字級問題（跟真程式那份一樣每行前面帶截圖名）、結束碼 1；`crash` 兩份都只往 stderr 印錯誤；`cannot` 兩份都回結束碼 2（沒有 playwright）。
/// 兩份都把拿到的 `FOREMAN_BROWSER_HELD_BY` 與自己有沒有握著瀏覽器那把鎖寫進 `$STATE/browser-<fixtures|real>`。
/// 號碼牌（`scripts/ticket.mjs take`）不記進 `$LOG`，寫進 `$STATE/ticket`；`TICKET_RC` 是它的結束碼（沒給是 0，拿到）。
pub const NODE: &str = r##"#!/bin/sh
# 換版替兩份截圖拿號碼牌：不記進 $LOG（程序編號每次不同），記進 $STATE/ticket，連同那時截圖鎖有沒有人握著。
case "$1 $2" in
"scripts/ticket.mjs take")
  flock -n "$FOREMAN_BROWSER_LOCK" true && b=free || b=held
  echo "$3 $4 browser=$b" >> "$STATE/ticket"
  exit "${TICKET_RC:-0}" ;;
esac
echo "node $*" >> "$LOG"
[ -n "$NODE_OPTIONS" ] && echo "node 帶著 NODE_OPTIONS=$NODE_OPTIONS" >> "$LOG"
case "$1 $2" in
*"/scripts/batch.mjs green")
  [ "$3" = --github ] && exit "${ON_GITHUB:-0}"
  if [ -n "$3" ] && [ -n "$GREEN_ONLY" ]; then [ "$3" = "$GREEN_ONLY" ]; exit; fi
  [ -n "$3" ] && exit "${GREEN:-0}"
  [ "${NEWEST:-0}" = 0 ] && echo 1111111111111111111111111111111111111111
  exit "${NEWEST:-0}" ;;
*"/scripts/batch.mjs state")
  [ -n "$MOVE_HEAD" ] && git -c user.name=t -c user.email=t@t commit -q --allow-empty -m 等的時候多一筆
  [ -n "$DIRTY" ] && echo "# 改了" >> tables/code-change.toml
  case "${STATE_CODE:-0}" in
  0) echo "全過（在 GitHub，https://x/actions/runs/7）" ;;
  1) echo "紅了：測試（guard）（在 GitHub，https://x/actions/runs/7）" ;;
  2) echo "查不到：連不上 api.github.com" >&2 ;;
  3) echo "在跑（在 GitHub，https://x/actions/runs/7）" ;;
  4) echo "${STATE_SAID:-還沒測}" ;;
  esac
  exit "${STATE_CODE:-0}" ;;
*"/scripts/batch.mjs picked")
  [ "${PICKED:-1}" = 1 ] && echo "f1c3af2b  手改"
  exit "${PICKED:-1}" ;;
*"/scripts/batch.mjs keeps")
  [ "${KEEPS:-0}" = 1 ] && echo "de37ff41  fix: 修正 (#9)"
  exit "${KEEPS:-0}" ;;
esac
which=fixtures
case " $* " in *" --foreman "*) which=real ;; esac
# 換版先替兩份拿一次瀏覽器的鎖：記下拿到的變數與這支有沒有握著那把鎖（fdinfo 有 lock: 那行）。
lock=no
for fd in /proc/$$/fd/*; do
  [ "$(readlink -f "$fd")" = "$(readlink -f "$FOREMAN_BROWSER_LOCK")" ] && grep -qs '^lock:' "/proc/$$/fdinfo/${fd##*/}" && lock=yes
done
echo "held_by=${FOREMAN_BROWSER_HELD_BY:-無} lock=$lock ticket=${FOREMAN_TICKET_HELD_BY:+有}${FOREMAN_TICKET_SKIP:+不排}" > "$STATE/browser-$which"
case "$NODE_BAD" in
"$which")
  echo "  按了沒反應：〔核准〕"
  i=0; while [ $i -lt 30 ]; do echo "  第 $i 張：字太小 11px：h2「本週總表」"; i=$((i+1)); done
  echo "$which 的總數：31 處"
  exit 1 ;;
mixed)
  [ "$which" = real ] || { echo "$which 的總數：0 處"; exit 0; }
  echo "  flow-1：有橫向捲動"
  echo "  flow-2：有橫向捲動"
  for s in 走流程 答題 對話; do
    echo "  $s：主控台錯誤：TypeError: x"
    echo "  $s：安全設定攔截：script-src"
    echo "  $s：對比不夠 4.4：按鈕"
  done
  echo "real 的總數：11 處"
  exit 1 ;;
crash)
  echo "Error: 控制程式一開就停" >&2
  i=0; while [ $i -lt 10 ]; do echo "    at 第 $i 層" >&2; i=$((i+1)); done
  exit 1 ;;
cannot) echo "找不到 playwright" >&2; exit 2 ;;
esac
echo "$which 的總數：0 處"
"##;

/// `NOT_STAGE` 有值時 `stage check` 回 1（資料檔不是測試環境的）；`NO_BACKUP` 有值時 `backup` 回 75。
/// `CLAUDE_BAD` 有值時 `claude-check` 用那個結束碼結束；它拿到的 PATH 記在 `$STATE/claude-path`，
/// 瀏覽器那把鎖拿不拿得到（換版的下一步，該已經放開）記在 `$STATE/browser-after`；號碼牌的兩個記號與牌的主人
/// （`$STATE/ticket` 裡 `--for` 那支）還在不在記在 `$STATE/ticket-after`。
/// `SELF_BAD` 有值時 `selfcheck` 回 1（這一版讀不了那個資料檔）。
/// 備份帶到的 installed-commit 抄一份到 `$STATE/kept-commit`：看得出備份當下寫的是哪一筆。
/// `backup` 真的建 `<--to>/<序號>-manual/`，`--keep` 的檔放進 `program/`，照真的那句印（那句對不對在 `tests/cli_backup.rs`）。
pub const FOREMAN: &str = r##"#!/bin/sh
echo "foreman $*" >> "$LOG"
[ "$1 $2" = "stage check" ] && [ -n "$NOT_STAGE" ] && exit 1
[ "$1" = selfcheck ] && [ -n "$SELF_BAD" ] && { echo "沒過：資料檔比這一版新"; exit 1; }
[ "$1" = claude-check ] && echo "$PATH" > "$STATE/claude-path"
[ "$1" = claude-check ] && { flock -n "$FOREMAN_BROWSER_LOCK" true && echo "放開了 held_by=${FOREMAN_BROWSER_HELD_BY:-無}" || echo 還握著; } > "$STATE/browser-after"
if [ "$1" = claude-check ]; then
  o=$(sed -n 's/^--for \([0-9]*\).*/\1/p' "$STATE/ticket" 2> /dev/null)
  # 牌的主人被 kill 之後還沒被收掉時是 Z（已經結束）；等它結束最多 5 秒，只防卡死。
  for _ in $(seq 50); do
    st=$(sed 's/.*) //' "/proc/$o/stat" 2> /dev/null | cut -d ' ' -f 1)
    case "${st:-Z}" in Z) break ;; esac
    sleep 0.1
  done
  echo "held=${FOREMAN_TICKET_HELD_BY:-無} skip=${FOREMAN_TICKET_SKIP:-無} owner=${st:-Z}" > "$STATE/ticket-after"
fi
[ "$1" = claude-check ] && [ -n "$CLAUDE_BAD" ] && { echo "沒過第 7 項"; exit "$CLAUDE_BAD"; }
[ "$1" = backup ] && [ -n "$NO_BACKUP" ] && { echo "備份沒做成：沒空間了" >&2; exit 75; }
for a in "$@"; do case "$a" in */installed-commit) cp "$a" "$STATE/kept-commit" ;; esac; done
if [ "$1" = backup ]; then
  n=$(($(cat "$STATE/backup-n" 2>/dev/null || echo 0) + 1)); echo "$n" > "$STATE/backup-n"
  to=; prev=
  for a in "$@"; do [ "$prev" = --to ] && to=$a; prev=$a; done
  made=$to/$(printf '20260101-%06d-manual' "$n"); mkdir -p "$made"; prev=
  for a in "$@"; do [ "$prev" = --keep ] && mkdir -p "$made/program" && cp "$a" "$made/program/"; prev=$a; done
  echo "備份好了：$made（第 1 版、1 件工作）"
fi
exit 0
"##;

/// `show -p InvocationID --value <服務>` 回現在的啟動編號；`restart` 換一個新的。
pub const SYSTEMCTL: &str = r##"#!/bin/sh
echo "systemctl $*" >> "$LOG"
case "$2" in
show) cat "$STATE/inv" ;;
restart)
  echo "new-$$" > "$STATE/inv"
  [ -n "$TOUCH_PROD" ] && echo "# 被改了" >> "$FOREMAN_STAGE_PROD_UNIT"
  : ;;
is-active)
  # 重驗那段時間裡系統回 activating（等著自動重起）：不算停。
  if [ "$JOURNAL" = recheck ] && [ "$(cat "$STATE/journal-n")" -lt 5 ]; then echo activating; exit 3; fi
  echo "${IS_ACTIVE:-active}"
  [ "${IS_ACTIVE:-active}" = active ] || exit 3 ;;
esac
"##;

/// `JOURNAL`：`new` 這次啟動印巡查開始與接回；`old-only` 只有舊的那次啟動有；`mismatch` 這次有對不上收掉。
/// 下面幾種都印了巡查開始，差在 AI：`recheck` 前 4 次在驗、之後可以跑了；`recheck-failed` 前 2 次在驗、之後沒過；
/// `recheck-stuck` 一直在等別人驗；`recheck-dead` 在驗；`failed` 一開始就是沒過的；`lost` 第一次看是好的、之後沒在跑。
/// `crash-loop` 每次看完就當掉又重起（換啟動編號）；`crash-once` 只有第一次看完那樣。
/// 用 `-u` 看整個服務的紀錄時，一律只印舊的那次（腳本改回看全部紀錄就會被舊的那句騙過）。
pub const JOURNALCTL: &str = r##"#!/bin/sh
echo "journalctl $*" >> "$LOG"
id=; unit=
for a in "$@"; do case "$a" in _SYSTEMD_INVOCATION_ID=*) id=${a#*=} ;; -u) unit=1 ;; esac; done
old() { echo "巡查開始：舊的那次"; echo "第 1 輪：接回工人 1 個"; }
if [ -n "$unit" ]; then old; exit 0; fi
if [ "$id" = old-id ]; then old; exit 0; fi
[ "$id" = "$(cat "$STATE/inv")" ] || exit 0
case "$JOURNAL" in
new) echo "巡查開始：這次"; echo "第 1 輪：接回工人 2 個" ;;
crash-loop) echo "巡查開始：這次"; echo "next-$(date +%N)" > "$STATE/inv" ;;
crash-once) echo "巡查開始：這次"; [ -f "$STATE/crashed" ] || { : > "$STATE/crashed"; echo next-id > "$STATE/inv"; } ;;
mismatch) echo "巡查開始：這次"; echo "第 1 輪：對不上收掉 1 個" ;;
recheck | recheck-failed | recheck-stuck | recheck-dead | failed | lost)
  n=$(($(cat "$STATE/journal-n" 2>/dev/null || echo 0) + 1)); echo "$n" > "$STATE/journal-n"
  case "$JOURNAL" in
  recheck*) [ "$JOURNAL" = recheck-stuck ] && echo "AI 沒在跑：另一個驗 Claude Code 正在跑，等它跑完，最多再一分鐘就接上" ||
    echo "AI 沒在跑：正在驗 Claude Code 9.9.9（約 3 分半），過了自己接著跑" ;;
  failed) echo "AI 沒在跑：Claude Code 9.9.9 沒過第 6 項（原因：背景程式還在）" ;;
  esac
  echo "巡查開始：這次"
  case "$JOURNAL-$((n > 4))-$((n > 2))-$((n > 1))" in
  recheck-1-*) echo "AI 可以跑了：用 Claude Code 9.9.9，驗過的那一份：/x" ;;
  recheck-failed-*-1-*) echo "AI 沒在跑：Claude Code 9.9.9 沒過第 6 項（原因：背景程式還在）" ;;
  lost-*-*-1) echo "AI 沒在跑：沒有能用的 Claude Code（找不到 claude）" ;;
  esac ;;
esac
"##;

/// 暫存 repo 一開始就有的那條 rc 分支。
pub const RC: &str = "2026-01-01";

pub struct Site {
    pub dir: PathBuf,
}

pub struct Ran {
    pub code: Option<i32>,
    /// 被哪個訊號結束的（9 是強制砍掉）。
    pub signal: Option<i32>,
    pub all: String,
    pub log: String,
}

impl Site {
    /// 暫存 repo（main 已推到 origin、有一條 rc 指到它）、假指令、假的正式服務檔、測試環境資料夾（有資料檔）。
    pub fn new(test: &str) -> Site {
        // 放系統暫存區、不放 repo 底下的 target/：這裡要 git commit，放在 repo 裡面會被當成那個 repo 的一部分。
        let dir = scratch::make("foreman-ws", &format!("stage-{test}"))
            .canonicalize()
            .unwrap();
        for sub in [
            "repo/scripts",
            "repo/tables",
            "fake",
            "state",
            "home",
            "prod/bin",
            "stage",
            "tools",
            "ai",
            "disk",
        ] {
            std::fs::create_dir_all(dir.join(sub)).unwrap();
        }
        let script = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../scripts/stage.sh");
        exec_file::copy(&script, &dir.join("repo/scripts/stage.sh"));
        std::fs::write(dir.join("repo/tables/code-change.toml"), "# 表\n").unwrap();
        // 跟真的 repo 一樣不追蹤 target/：promote 編出來的執行檔不算沒提交的改動。
        std::fs::write(dir.join("repo/.gitignore"), "/target/\n").unwrap();
        for (name, text) in [
            ("cargo", can_die(CARGO)),
            ("node", can_die(NODE)),
            ("foreman", can_die(FOREMAN)),
            ("systemctl", can_die(SYSTEMCTL)),
            ("journalctl", JOURNALCTL.to_string()),
        ] {
            exec_file::write(&dir.join("fake").join(name), &text);
        }
        exec_file::write(&dir.join("prod/bin/foreman"), "#!/bin/sh\n# 正式那支\n");
        // 假 gitleaks 不放在 PATH 上（`FOREMAN_STAGE_GITLEAKS` 指過去）：找不到的那列拿掉這個變數就找不到。
        exec_file::write(&dir.join("tools/gitleaks"), "#!/bin/sh\nexit 0\n");
        exec_file::write(&dir.join("tools/cswap"), "#!/bin/sh\nexit 0\n");
        // 正式服務的 PATH 上才有的 claude：照別的 PATH 找會找不到。
        exec_file::write(&dir.join("ai/claude"), "#!/bin/sh\nexit 0\n");
        // 測試環境上一次裝的那支（deploy 開頭拿它查資料檔帶不帶記號）。
        std::fs::create_dir_all(dir.join("stage/bin")).unwrap();
        exec_file::copy(&dir.join("fake/foreman"), &dir.join("stage/bin/foreman"));
        let unit = format!(
            "[Service]\nExecStart=\"{p}/bin/foreman\" run --tables \"{p}/tables\" --db \"{p}/foreman.db\" \
             --github gh --ai claude --ai-path-prepend \"{p}/guard\"\nEnvironment=\"PATH={ai}:/usr/bin:/bin\"\n",
            p = dir.join("prod").display(),
            ai = dir.join("ai").display()
        );
        std::fs::write(dir.join("prod/foreman.service"), unit).unwrap();
        std::fs::write(dir.join("state/inv"), "old-id\n").unwrap();
        std::fs::write(dir.join("stage/foreman.db"), "").unwrap();
        let s = Site { dir };
        s.git(&["init", "-q", "-b", "main"]);
        s.git(&["add", "-A"]);
        s.git(&["commit", "-q", "-m", "第一顆"]);
        let origin = s.dir.join("origin.git");
        let ok = Command::new("git")
            .args(["init", "-q", "--bare"])
            .arg(&origin)
            .status()
            .unwrap();
        assert!(ok.success());
        s.git(&["remote", "add", "origin", origin.to_str().unwrap()]);
        s.git(&["push", "-q", "origin", "main"]);
        s.git(&["push", "-q", "origin", &format!("main:refs/heads/rc/{RC}")]);
        s
    }

    /// 跟正式那套一樣：服務檔的執行檔就是 `cargo install` 裝的位置，現在裝著舊的一版。`new` 給的是另一個位置，
    /// 裝完它也不會變，看不出「再跑一次時正式的程式已經是新的」。
    pub fn like_real(test: &str) -> Site {
        let s = Site::new(test);
        let unit = s.dir.join("prod/foreman.service");
        let text = std::fs::read_to_string(&unit).unwrap();
        let from = s.dir.join("prod/bin/foreman").display().to_string();
        assert_eq!(text.matches(&from).count(), 1, "{text}");
        let to = s.prod_bin().display().to_string();
        std::fs::write(&unit, text.replace(&from, &to)).unwrap();
        std::fs::create_dir_all(s.prod_bin().parent().unwrap()).unwrap();
        exec_file::write(&s.prod_bin(), &format!("#!/bin/sh\n{OLD}\n"));
        std::fs::write(s.dir.join("prod/installed-commit"), "舊的那一筆\n").unwrap();
        s.program(1);
        s.passed(&s.head());
        s
    }

    pub fn prod_bin(&self) -> PathBuf {
        self.dir.join("home/.cargo/bin/foreman")
    }

    /// 接下來編出來的是第 `n` 版：每一版內容不同，才分得出備份裡、裝著的是哪一版。
    pub fn program(&self, n: u32) {
        let text = format!("{}# 第 {n} 版\n", can_die(FOREMAN));
        exec_file::write(&self.dir.join("fake/foreman"), &text);
    }

    /// 主分支多一筆，它是第 `n` 版，已經可以換上正式版。回那一筆。
    pub fn release(&self, n: u32) -> String {
        self.another();
        self.git(&[
            "push",
            "-q",
            "origin",
            &format!("main:refs/heads/rc/2026-01-{n:02}"),
        ]);
        self.program(n);
        self.passed(&self.head());
        self.head()
    }

    /// 切回第 `n` 版的那一筆。
    pub fn back_to(&self, n: u32, commit: &str) {
        self.git(&["checkout", "-q", commit]);
        self.program(n);
    }

    /// 換正式版，要換得成。
    pub fn promote(&self) -> Ran {
        let r = self.run("promote", &[]);
        assert_eq!(r.code, Some(0), "{}\n{}", r.all, r.log);
        r
    }

    /// 換正式版，在 `at` 開頭那一步之前或之後被強制砍掉。
    pub fn cut(&self, at: &str, when: &str) {
        let r = self.run("promote", &[("DIE_AT", at), ("DIE_WHEN", when)]);
        assert_eq!(r.signal, Some(9), "{when}「{at}」沒砍到：{}", r.all);
    }

    /// 有帶程式的備份，舊到新：（資料夾, 哪一版程式, 配的是哪一筆）。
    pub fn kept(&self) -> Vec<(PathBuf, String, String)> {
        let mut all: Vec<PathBuf> = std::fs::read_dir(self.backups())
            .unwrap()
            .map(|e| e.unwrap().path())
            .filter(|p| p.join("program/foreman").exists())
            .collect();
        all.sort();
        all.into_iter()
            .map(|p| {
                let commit = std::fs::read_to_string(p.join("program/installed-commit")).unwrap();
                let program = which(&p.join("program/foreman"));
                (p, program, commit.trim().to_string())
            })
            .collect()
    }

    /// origin 上 `prefix/` 底下的分支：（名字, 指到哪個 commit），照名字排。
    pub fn branches(&self, prefix: &str) -> Vec<(String, String)> {
        let head = format!("refs/heads/{prefix}/");
        let all = self.git(&["ls-remote", "origin", &format!("{head}*")]);
        all.lines()
            .map(|l| {
                let (commit, name) = l.split_once('\t').unwrap();
                let name = name.strip_prefix(&head).unwrap();
                (name.to_string(), commit.to_string())
            })
            .collect()
    }

    pub fn drop_rc(&self) {
        self.git(&["push", "-q", "origin", &format!(":refs/heads/rc/{RC}")]);
    }

    /// 主分支多一筆，推上 origin。
    pub fn another(&self) {
        self.git(&["commit", "-q", "--allow-empty", "-m", "又一顆"]);
        self.git(&["push", "-q", "origin", "main"]);
    }

    /// 紀錄正式版裝著哪一筆的那個檔。
    pub fn installed(&self) -> Option<String> {
        let text = std::fs::read_to_string(self.dir.join("prod/installed-commit")).ok()?;
        Some(text.trim().to_string())
    }

    pub fn repo(&self) -> PathBuf {
        self.dir.join("repo")
    }

    pub fn git(&self, args: &[&str]) -> String {
        let out = Command::new("git")
            .args([
                "-c",
                "user.name=t",
                "-c",
                "user.email=t@t",
                "-c",
                "commit.gpgsign=false",
            ])
            .args(args)
            .current_dir(self.repo())
            .output()
            .unwrap();
        assert!(out.status.success(), "git {args:?}：{out:?}");
        String::from_utf8(out.stdout).unwrap().trim().to_string()
    }

    pub fn gitleaks(&self) -> PathBuf {
        self.dir.join("tools/gitleaks")
    }

    pub fn cswap(&self) -> PathBuf {
        self.dir.join("tools/cswap")
    }

    /// 放備份的資料夾：上一層在、它自己還沒建。
    pub fn backups(&self) -> PathBuf {
        self.dir.join("disk/backups")
    }

    pub fn head(&self) -> String {
        self.git(&["rev-parse", "HEAD"])
    }

    /// 記一筆「這個 commit 在測試環境全部過」。
    pub fn passed(&self, commit: &str) {
        std::fs::create_dir_all(self.dir.join("stage/passed")).unwrap();
        std::fs::write(self.dir.join("stage/passed").join(commit), "").unwrap();
    }

    pub fn run(&self, what: &str, vars: &[(&str, &str)]) -> Ran {
        self.run_args(&[what], vars)
    }

    pub fn run_args(&self, args: &[&str], vars: &[(&str, &str)]) -> Ran {
        let log = self.dir.join("calls.log");
        std::fs::write(&log, "").unwrap();
        // 不接真的 PATH：這台機器裝了 gitleaks 的話，「找不到 gitleaks」那列會被它騙過。
        let path = format!("{}:/usr/bin:/bin", self.dir.join("fake").display());
        let mut c = Command::new("bash");
        if vars.iter().any(|(k, _)| *k == "DIE_AT") {
            c.process_group(0);
        }
        let out = c
            .arg(self.repo().join("scripts/stage.sh"))
            .args(args)
            .current_dir(self.repo())
            .env("PATH", path)
            .env("HOME", self.dir.join("home"))
            .env("FOREMAN_STAGE_HOME", self.dir.join("stage"))
            .env(
                "FOREMAN_STAGE_PROD_UNIT",
                self.dir.join("prod/foreman.service"),
            )
            .env("FOREMAN_STAGE_WAIT_S", "2")
            .env("FOREMAN_STAGE_SETTLE_S", "0")
            .env("LOG", &log)
            .env("STATE", self.dir.join("state"))
            .env("FAKE_FOREMAN", self.dir.join("fake/foreman"))
            .env("JOURNAL", "new")
            .env("FOREMAN_STAGE_GITLEAKS", self.gitleaks())
            .env("FOREMAN_STAGE_CSWAP", self.cswap())
            .env("FOREMAN_STAGE_BACKUPS", self.backups())
            // 換版替兩份真瀏覽器檢查拿的鎖：放這次的暫存資料夾，不碰這台真的那把。
            .env("FOREMAN_BROWSER_LOCK", self.dir.join("browser.lock"))
            .env_remove("FOREMAN_BROWSER_HELD_BY")
            .env_remove("FOREMAN_TICKET_HELD_BY")
            .env_remove("FOREMAN_TICKET_SKIP")
            .env_remove("TICKET_RC")
            .env_remove("NO_BACKUP")
            .env_remove("CLAUDE_BAD")
            .env_remove("REBUILT")
            .env_remove("NOTE_STUCK")
            .env_remove("DIE_AT")
            .env_remove("DIE_WHEN")
            .env_remove("XDG_CONFIG_HOME")
            .env_remove("CARGO_HOME")
            .env_remove("TOUCH_PROD")
            .env_remove("NOT_STAGE")
            .env_remove("NODE_BAD")
            .env_remove("GREEN")
            .env_remove("GREEN_ONLY")
            .env_remove("STATE_CODE")
            .env_remove("STATE_SAID")
            .env_remove("MOVE_HEAD")
            .env_remove("DIRTY")
            .env_remove("NEWEST")
            .env_remove("PICKED")
            .env_remove("KEEPS")
            .env_remove("SELF_BAD")
            .env_remove("ON_GITHUB")
            .env_remove("NODE_OPTIONS")
            .env_remove("IS_ACTIVE")
            .env_remove("FOREMAN_STAGE_CHECK_WAIT_S")
            .envs(vars.iter().copied())
            .output()
            .unwrap();
        Ran {
            code: out.status.code(),
            signal: out.status.signal(),
            all: format!(
                "{}{}",
                String::from_utf8(out.stdout).unwrap(),
                String::from_utf8(out.stderr).unwrap()
            ),
            log: std::fs::read_to_string(&log).unwrap(),
        }
    }
}

/// 換版之前裝著的那支，最後一行寫的。
pub const OLD: &str = "# 舊程式";

/// 這支假程式是哪一版：最後一行。
pub fn which(program: &Path) -> String {
    let text = std::fs::read_to_string(program).unwrap();
    text.lines().last().unwrap().to_string()
}

/// 這行是問 `batch.mjs`（大檢查過了沒、急修合不合規矩）：只是讀，不算動到什麼。
pub fn asks(line: &str) -> bool {
    ["green", "state", "picked", "keeps"]
        .iter()
        .any(|what| line.contains(&format!("/scripts/batch.mjs {what}")))
}

/// 急修用的暫存 repo：正式版裝著 `base`；主分支上它後面依序是還沒測完的功能、兩筆修正、一筆跟功能撞在一起的修正、一筆對正式版沒有作用的。
pub struct Hotfix {
    pub s: Site,
    pub base: String,
    pub feature: String,
    pub fix: String,
    pub fix2: String,
    pub clash: String,
    pub noop: String,
}

impl Hotfix {
    pub fn new(test: &str) -> Hotfix {
        let s = Site::new(test);
        // hotfix 自己會提交；工作樹開在 repo 底下，不能讓主資料夾看起來有沒提交的東西。
        s.git(&["config", "user.name", "t"]);
        s.git(&["config", "user.email", "t@t"]);
        std::fs::write(s.repo().join(".git/info/exclude"), "/.claude/\n").unwrap();
        let save = |file: &str, text: &str| {
            let path = s.repo().join(file);
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(path, format!("{text}\n")).unwrap();
            s.git(&["add", "-A"]);
            s.git(&["commit", "-q", "-m", text]);
            s.head()
        };
        let base = save(".github/workflows/ci.yml", "    branches: [main, 'rc/**']");
        let feature = save("feature.txt", "feat: 還沒測完");
        let fix = save("fix.txt", "fix: 修正");
        let fix2 = save("fix2.txt", "fix: 另一筆修正");
        let clash = save("feature.txt", "fix: 修功能的");
        // 對正式版沒有作用的一筆：把正式版本來就沒有的東西改回去。
        save(".github/workflows/ci.yml", "壞掉的 'rc/**'");
        let noop = save(".github/workflows/ci.yml", "    branches: [main, 'rc/**']");
        s.git(&["push", "-q", "origin", "main"]);
        let h = Hotfix {
            s,
            base,
            feature,
            fix,
            fix2,
            clash,
            noop,
        };
        h.installs(&h.base);
        h
    }

    /// 正式版裝著 `commit`。
    pub fn installs(&self, commit: &str) {
        let file = self.s.dir.join("prod/installed-commit");
        std::fs::write(file, format!("{commit}\n")).unwrap();
    }

    /// 切到 `at`、把 `fix` 挑上去，回新的那一筆。
    pub fn pick(&self, at: &str, fix: &str) -> String {
        self.s.git(&["switch", "-q", "--detach", at]);
        self.s.git(&["cherry-pick", "-x", fix]);
        self.s.head()
    }

    pub fn push(&self, commit: &str, rc: &str) {
        let to = format!("{commit}:refs/heads/rc/{rc}");
        self.s.git(&["push", "-q", "origin", &to]);
    }
}

/// 指令記錄裡會改東西或跑檢查的那幾行（讀紀錄、讀啟動編號、問服務在不在、問 `batch.mjs` 的不算）。
pub fn steps(r: &Ran) -> Vec<String> {
    r.log
        .lines()
        .filter(|l| {
            !l.starts_with("journalctl ")
                && !l.contains(" show ")
                && !l.contains("is-active")
                && !asks(l)
        })
        .map(str::to_string)
        .collect()
}
