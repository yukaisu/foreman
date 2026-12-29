//! 守 `scripts/stage.sh`（測試環境的裝、換版、換正式版）：
//! - promote 只換「測試環境全部過、工作樹乾淨、已經進主分支」的 commit；任一不成立時不叫 cargo、不叫 node、不叫系統重起服務。
//! - promote 只換綠點（大檢查全過的那一筆）：在跑、紅了、沒跑完、還沒測、查不到，都停在動任何東西之前，說得出是哪一種、怎麼重跑同一筆。
//! - deploy 另外收大檢查還在跑的（剛叫的會等它開始），其他一樣停；急修與 setup 照舊只收綠點。
//! - 走完一輪的與大檢查全過的不是同一筆，promote 不換；大檢查紅了不作廢走完的那一輪，同一筆重跑全過就換得了。
//! - `status` 印得出裝著的那一筆大檢查到哪；還在跑時那行不會讓走一輪開不起來。等大檢查要等多久在 `web/tests/batch.test.mjs`。
//! - 急修（不在主分支、但每一筆都是從那裡挑過來的）要從現在的正式版分出來、有 rc 最新指到它，才裝得上測試環境、換得上正式版。
//! - 正式版急修過的，換上去的版本少了就停，deploy 與 promote 都擋。
//! - hotfix 從正式版那一筆另開 rc 與工作樹，只多指定的修正；任何一步不成，工作樹、本機分支、GitHub 上的 rc 都跟之前一樣。
//! - promote 另外要在 GitHub 上也全過：只在自己的電腦過、查不到，都停在動任何東西之前；deploy 不問這個。
//! - deploy 先開 rc 分支才裝（同一筆沿用、同一天換一筆編 -2）；promote 要有 rc 指到這一筆，換好開同名的 releases 分支。
//! - promote 裝好馬上記下裝的是哪一筆；下一次換版的備份帶著上一筆。
//! - promote 裝之前先記下要裝的是哪一份，正在跑的工作拿它比（`guard/prints.rs`）：照 promote 換的不停，之後又被換成別的照停。
//!   裝上去的跟編好的不同就改記裝上去的；沒記成時，裝之前就停，裝之後照樣重起、印一句。
//! - deploy 一樣先記再裝，另記步驟表清單：正在跑的工作不停，換完又被動過的照停；任一份沒記成就不裝。
//! - promote 在編出新版之後、試跑資料檔之前跑兩份真瀏覽器檢查；任一份沒過就停，印得出是哪一份、哪一項，不試跑、不裝、不重起。
//! - promote 在瀏覽器檢查之後、試跑之前，照正式服務的 PATH 用新版先驗 Claude Code；沒過、沒驗成就停，不試跑、不備份、不裝、不重起。
//!   照那個 PATH 找不到 claude 時一開始就停。要不要真的驗由 `claude-check --if-needed` 自己判（`tests/cli_run_claude.rs`）。
//! - promote 試跑過了先備份（連正式的執行檔與服務檔）才裝；備份沒做成就不裝、不重起。放備份的位置沒給、
//!   不是完整路徑、上一層不在時，一開始就停。備份本身做得對不對在 `tests/backup.rs`、`tests/cli_backup.rs`。
//! - promote 換到一半被強制砍掉（每一步前後各一次），照原指令再跑一次就換得完；帶程式的備份裡最新那份一定是換之前的程式，
//!   README〈退回舊版〉那行查到的就是它。改換另一筆、換回上一筆、手動換過也都查得到，不會印現在裝著的這一版。
//! - 放備份的位置：環境變數給的優先，沒給用正式服務檔記著的；換位置而本機保護清單還寫著舊的，一開始就停。
//!   裝好新版、重起之前寫進服務檔；測試環境裝新版也寫（它自己的資料夾）。
//! - 重起後網頁開了、AI 還在等驗 Claude Code 時接著等（上限另計）；AI 停著的原因不是在驗就馬上說失敗、印原因；服務停了馬上說失敗。
//! - `status` 有一項「AI 在跑」，停著時印原因。
//! - 重起後只看這次啟動的紀錄：只有舊的那次啟動印過「巡查開始」、或這次有「對不上收掉」都算失敗。
//! - deploy 跑完時正式服務檔或它的執行檔變了，結束碼 1。
//! - README「換新版之前先試跑」的指令行，每一行都出現在 promote 裡（換版步驟的正本是 stage.sh，兩邊釘在一起）。
//! - stage.sh 認「AI 沒在跑」「AI 可以跑了」與在驗的那幾句抄自 `src/claude_keeper.rs`，逐句確認兩邊都有。
//! - 推上 GitHub 前查金鑰的 gitleaks：deploy、promote 一開始就找（正式服務檔 → `FOREMAN_STAGE_GITLEAKS` → PATH），
//!   找不到就停、什麼都沒裝；找到了，裝好新版之後、重起之前叫新版 `service add-gitleaks` 補進服務檔。
//!   「補完指紋對得上」不在這裡驗（假的 foreman 只記一行），在 `tests/service_install.rs`。
//!
//! 邊界：腳本複製到這支測試自己的暫存 git repo（系統暫存區）（另建一個光禿 repo 當 origin）再跑；PATH 前面放假的
//! `cargo`、`node`、`systemctl`、`journalctl`，被叫到就在記錄檔寫一行，不碰真的服務與 `~/.cargo`（HOME 也換掉）。
//! 大檢查過了沒、急修合不合規矩由假的 `node` 回答，查得對不對在 `web/tests/batch.test.mjs`。
//! 保護不到：setup（要真的 gh、Claude Code、常駐服務，靠真的裝一次）、真的系統紀錄長什麼樣（靠真的 deploy 一次）、
//! 真瀏覽器檢查本身查得對不對（`scripts/web-check.mjs`，換版時真的跑）。
//! 換到一半被中斷還有這幾種測不到：`cargo install` 自己搬檔的那一刻、真的停電（只用強制砍掉代表）、系統重起服務到一半、
//! deploy；算指紋、寫小檔、推 `releases/` 這幾步不是假指令，沒有各砍一次。
//! 備份只留最新 20 份：中斷後又做了快 20 份才再跑，會把有舊程式的那份擠掉，那次停在「沒記成」，再下一次就照常留新程式。
//! 連斷兩次、又換三個不同的版本（換乙裝好就斷、換回甲在裝之前又斷、改換丙）時，備份會留乙、配的卻是甲的紀錄：沒處理。
#![allow(clippy::unwrap_used, clippy::expect_used)]

#[path = "exec_file/mod.rs"]
mod exec_file;
#[path = "scratch/mod.rs"]
mod scratch;

use foreman::claude_keeper::{IDLE_HEAD, Idle, READY_HEAD, idle_text};
use foreman::guard::prints::{Installed, Keeper, Spot, Stop, Watch, Who};
use std::collections::BTreeSet;
use std::os::unix::process::{CommandExt, ExitStatusExt};
use std::path::{Path, PathBuf};
use std::process::Command;

/// 接在會改東西或跑檢查的假指令「寫一行記錄」後面：記錄那行是 `DIE_AT` 開頭時，把整組強制砍掉（連換版腳本自己），
/// 演「換版換到一半被中斷」。`DIE_WHEN`：`before` 在這支做事之前，`after` 在它做完之後（中途 `exit` 的也算）。
/// 砍的是整組，所以帶 `DIE_AT` 的那次一定要另起一組（`Site::run_args`），不然會砍到測試自己。
const DIE: &str = r##"line="${0##*/} $*"
die() { [ -n "$DIE_AT" ] && [ "$DIE_WHEN" = "$1" ] && case "$line" in "$DIE_AT"*) kill -KILL 0 ;; esac; }
trap 'code=$?; die after; exit $code' EXIT
die before
"##;

/// 記錄那行之後接上 `DIE` 的假指令。
fn can_die(fake: &str) -> String {
    let at = fake.find(">> \"$LOG\"\n").unwrap() + ">> \"$LOG\"\n".len();
    format!("{}{DIE}{}", &fake[..at], &fake[at..])
}

/// `install` 把當時的換版紀錄抄一份到 `$STATE/note-at-install`（正式那套的）與 `$STATE/<紀錄檔名>-at-install`
/// （測試環境的兩份）：看得出裝之前寫的是什麼。
/// `REBUILT` 有值時裝一份多一行的（真的 cargo 又編了一次、內容不同）；`NOTE_STUCK` 有值時把紀錄換成資料夾，之後補寫會失敗。
const CARGO: &str = r##"#!/bin/sh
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
const NODE: &str = r##"#!/bin/sh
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
/// `CLAUDE_BAD` 有值時 `claude-check` 用那個結束碼結束；它拿到的 PATH 記在 `$STATE/claude-path`。
/// `SELF_BAD` 有值時 `selfcheck` 回 1（這一版讀不了那個資料檔）。
/// 備份帶到的 installed-commit 抄一份到 `$STATE/kept-commit`：看得出備份當下寫的是哪一筆。
/// `backup` 真的建 `<--to>/<序號>-manual/`，`--keep` 的檔放進 `program/`，照真的那句印（那句對不對在 `tests/cli_backup.rs`）。
const FOREMAN: &str = r##"#!/bin/sh
echo "foreman $*" >> "$LOG"
[ "$1 $2" = "stage check" ] && [ -n "$NOT_STAGE" ] && exit 1
[ "$1" = selfcheck ] && [ -n "$SELF_BAD" ] && { echo "沒過：資料檔比這一版新"; exit 1; }
[ "$1" = claude-check ] && echo "$PATH" > "$STATE/claude-path"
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
const SYSTEMCTL: &str = r##"#!/bin/sh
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
const JOURNALCTL: &str = r##"#!/bin/sh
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
const RC: &str = "2026-01-01";

struct Site {
    dir: PathBuf,
}

struct Ran {
    code: Option<i32>,
    /// 被哪個訊號結束的（9 是強制砍掉）。
    signal: Option<i32>,
    all: String,
    log: String,
}

impl Site {
    /// 暫存 repo（main 已推到 origin、有一條 rc 指到它）、假指令、假的正式服務檔、測試環境資料夾（有資料檔）。
    fn new(test: &str) -> Site {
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
    fn like_real(test: &str) -> Site {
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

    fn prod_bin(&self) -> PathBuf {
        self.dir.join("home/.cargo/bin/foreman")
    }

    /// 接下來編出來的是第 `n` 版：每一版內容不同，才分得出備份裡、裝著的是哪一版。
    fn program(&self, n: u32) {
        let text = format!("{}# 第 {n} 版\n", can_die(FOREMAN));
        exec_file::write(&self.dir.join("fake/foreman"), &text);
    }

    /// 主分支多一筆，它是第 `n` 版，已經可以換上正式版。回那一筆。
    fn release(&self, n: u32) -> String {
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
    fn back_to(&self, n: u32, commit: &str) {
        self.git(&["checkout", "-q", commit]);
        self.program(n);
    }

    /// 換正式版，要換得成。
    fn promote(&self) -> Ran {
        let r = self.run("promote", &[]);
        assert_eq!(r.code, Some(0), "{}\n{}", r.all, r.log);
        r
    }

    /// 換正式版，在 `at` 開頭那一步之前或之後被強制砍掉。
    fn cut(&self, at: &str, when: &str) {
        let r = self.run("promote", &[("DIE_AT", at), ("DIE_WHEN", when)]);
        assert_eq!(r.signal, Some(9), "{when}「{at}」沒砍到：{}", r.all);
    }

    /// 有帶程式的備份，舊到新：（資料夾, 哪一版程式, 配的是哪一筆）。
    fn kept(&self) -> Vec<(PathBuf, String, String)> {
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

    /// 照 README〈退回舊版〉那行查要用哪一份備份，回它印的位置。
    fn asked(&self) -> PathBuf {
        let readme = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../README.md");
        let readme = std::fs::read_to_string(readme).unwrap();
        let section = readme.split("\n### 退回舊版\n").nth(1).unwrap();
        let section = section.split("\n### ").next().unwrap();
        let mut lines = section.lines().filter(|l| l.starts_with("for b in "));
        let line = lines.next().expect("README〈退回舊版〉沒有查詢那一行");
        assert!(lines.next().is_none(), "查詢的那一行有兩行");
        let place = "/mnt/omo12t/ivan/foreman-backups";
        assert!(line.contains(place), "{line}");
        let out = Command::new("bash")
            .args(["-c", &line.replace(place, self.backups().to_str().unwrap())])
            .env("HOME", self.dir.join("home"))
            .output()
            .unwrap();
        let text = String::from_utf8_lossy(&out.stdout);
        assert!(!text.trim().is_empty(), "一份都沒印：{out:?}");
        PathBuf::from(text.trim())
    }

    /// origin 上 `prefix/` 底下的分支：（名字, 指到哪個 commit），照名字排。
    fn branches(&self, prefix: &str) -> Vec<(String, String)> {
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

    fn drop_rc(&self) {
        self.git(&["push", "-q", "origin", &format!(":refs/heads/rc/{RC}")]);
    }

    /// 主分支多一筆，推上 origin。
    fn another(&self) {
        self.git(&["commit", "-q", "--allow-empty", "-m", "又一顆"]);
        self.git(&["push", "-q", "origin", "main"]);
    }

    /// 紀錄正式版裝著哪一筆的那個檔。
    fn installed(&self) -> Option<String> {
        let text = std::fs::read_to_string(self.dir.join("prod/installed-commit")).ok()?;
        Some(text.trim().to_string())
    }

    fn repo(&self) -> PathBuf {
        self.dir.join("repo")
    }

    fn git(&self, args: &[&str]) -> String {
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

    fn gitleaks(&self) -> PathBuf {
        self.dir.join("tools/gitleaks")
    }

    fn cswap(&self) -> PathBuf {
        self.dir.join("tools/cswap")
    }

    /// 放備份的資料夾：上一層在、它自己還沒建。
    fn backups(&self) -> PathBuf {
        self.dir.join("disk/backups")
    }

    fn head(&self) -> String {
        self.git(&["rev-parse", "HEAD"])
    }

    /// 記一筆「這個 commit 在測試環境全部過」。
    fn passed(&self, commit: &str) {
        std::fs::create_dir_all(self.dir.join("stage/passed")).unwrap();
        std::fs::write(self.dir.join("stage/passed").join(commit), "").unwrap();
    }

    fn run(&self, what: &str, vars: &[(&str, &str)]) -> Ran {
        self.run_args(&[what], vars)
    }

    fn run_args(&self, args: &[&str], vars: &[(&str, &str)]) -> Ran {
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
const OLD: &str = "# 舊程式";

/// 這支假程式是哪一版：最後一行。
fn which(program: &Path) -> String {
    let text = std::fs::read_to_string(program).unwrap();
    text.lines().last().unwrap().to_string()
}

/// 這行是問 `batch.mjs`（大檢查過了沒、急修合不合規矩）：只是讀，不算動到什麼。
fn asks(line: &str) -> bool {
    ["green", "state", "picked", "keeps"]
        .iter()
        .any(|what| line.contains(&format!("/scripts/batch.mjs {what}")))
}

/// 沒叫 cargo 與 node（問 `batch.mjs` 的不算），也沒叫系統重起或換服務（`show` 只是讀），foreman 只叫過查記號（`stage check` 只讀）。
fn touched_nothing(r: &Ran) -> bool {
    !r.log.lines().any(|l| {
        l.starts_with("cargo ")
            || (l.starts_with("node ") && !asks(l))
            || (l.starts_with("systemctl ") && !l.contains(" show "))
            || (l.starts_with("foreman ") && !l.starts_with("foreman stage check "))
    })
}

#[test]
fn promote_refuses_unless_passed_clean_and_on_main() {
    let s = Site::new("promote-refuse");
    // 沒有過關紀錄。
    let r = s.run("promote", &[]);
    assert_eq!(r.code, Some(1), "{}", r.all);
    assert!(r.all.contains("不換：這個 commit"), "{}", r.all);
    assert!(touched_nothing(&r), "{}", r.log);
    // 過關的是別的 commit。
    s.passed("0123456789abcdef0123456789abcdef01234567");
    let r = s.run("promote", &[]);
    assert_eq!(r.code, Some(1), "{}", r.all);
    assert!(touched_nothing(&r), "{}", r.log);
    // 過了，但工作樹有沒提交的改動。
    s.passed(&s.head());
    std::fs::write(s.repo().join("tables/code-change.toml"), "# 改了\n").unwrap();
    let r = s.run("promote", &[]);
    assert_eq!(r.code, Some(1), "{}", r.all);
    assert!(r.all.contains("不換：工作樹有還沒提交的改動"), "{}", r.all);
    assert!(touched_nothing(&r), "{}", r.log);
    // 提交了、也過了，但還沒推到 origin 的 main。
    s.git(&["commit", "-qam", "第二顆"]);
    s.passed(&s.head());
    let r = s.run("promote", &[]);
    assert_eq!(r.code, Some(1), "{}", r.all);
    assert!(
        r.all
            .contains("不換：這個 commit 還沒進主分支（origin/main）。當急修也不行，這幾筆不是從主分支挑過來的：\nf1c3af2b  手改\n"),
        "{}",
        r.all
    );
    assert!(touched_nothing(&r), "{}", r.log);
    s.git(&["remote", "set-url", "origin", "/nowhere.git"]);
    let r = s.run("promote", &[]);
    assert_eq!(r.code, Some(1), "{}", r.all);
    assert!(r.all.contains("停下：不換：連不上 GitHub"), "{}", r.all);
    assert!(touched_nothing(&r), "{}", r.log);
}

/// 大檢查不是全過時可能是哪一種：（`STATE_CODE`, `STATE_SAID`, 停下那句要有的字）。查不到的另外列。
const NOT_PASSED: [(&str, &str, &str); 3] = [
    ("1", "", "大檢查還沒全過：紅了：測試（guard）（在 GitHub，"),
    ("4", "沒跑完", "大檢查還沒全過：沒跑完"),
    ("4", "還沒測", "大檢查還沒全過：還沒測"),
];

/// 印出來的「停下：」那一行，`start` 開頭。
fn stopped<'a>(r: &'a Ran, start: &str) -> &'a str {
    let line = r.all.lines().find(|l| l.starts_with(start));
    line.unwrap_or_else(|| panic!("沒有「{start}」那行：{}", r.all))
}

/// 沒有綠點、最新的綠點查不到時說得出來；setup 仍在裝任何東西之前問是不是綠點。
#[test]
fn only_a_green_commit_is_installed() {
    let s = Site::new("green");
    s.drop_rc();
    for (newest, word) in [
        (
            "0",
            "最新的綠點：git switch --detach 1111111111111111111111111111111111111111",
        ),
        ("1", "主分支也還沒有綠點：先叫一輪 gh workflow run full.yml"),
        ("2", "最新的綠點查不到"),
    ] {
        let r = s.run("deploy", &[("STATE_CODE", "1"), ("NEWEST", newest)]);
        assert_eq!(r.code, Some(1), "{newest}：{}", r.all);
        assert!(stopped(&r, "停下：").contains(word), "{}", r.all);
        assert!(touched_nothing(&r), "{}", r.log);
        assert!(s.branches("rc").is_empty(), "還沒過就開了 rc");
    }
    // setup 要真的 GitHub 與 Claude Code，跑不了：看腳本原文，問在裝之前。
    let script = std::fs::read_to_string(s.repo().join("scripts/stage.sh")).unwrap();
    let setup = script.split("cmd_setup() {").nth(1).unwrap();
    let before = setup.split("\tinstall_files\n").next().unwrap();
    assert!(before.contains("\thead=$(head_commit)\n\tneed_from_main \"$head\" \"\" \"，沒裝\"\n\tneed_green \"$head\" \"\"\n\tneed_fixes \"$head\" \"\"\n"));
}

/// 大檢查還在跑：照裝，說清楚換正式版要等它；問的時候有帶「等它開始」。改回只收綠點、或拿掉 `--wait-start` 會紅。
#[test]
fn deploy_installs_while_the_full_check_is_running() {
    let s = Site::new("running");
    let head = s.head();
    let r = s.run("deploy", &[("STATE_CODE", "3"), ("GREEN", "1")]);
    assert_eq!(r.code, Some(0), "{}", r.all);
    let says =
        "大檢查還在跑（在 GitHub，https://x/actions/runs/7）：先裝進測試環境，換正式版要等它全過\n";
    assert!(r.all.contains(says), "{}", r.all);
    let last = r.all.lines().last().unwrap();
    assert!(
        last.starts_with(&format!("測試環境換成 {head}")),
        "{}",
        r.all
    );
    let deployed = std::fs::read_to_string(s.dir.join("stage/deployed")).unwrap();
    assert_eq!(deployed.trim(), head);
    // 不等的話，照 README 叫一輪馬上裝，GitHub 還沒標「在跑」，幾乎每次都會停下。
    let asked = format!("/scripts/batch.mjs state {head} --wait-start");
    assert!(r.log.lines().any(|l| l.ends_with(&asked)), "{}", r.log);
    // 已經全過的照裝，不說還在跑。
    let r = s.run("deploy", &[]);
    assert_eq!(r.code, Some(0), "{}", r.all);
    assert!(!r.all.contains("大檢查還在跑"), "{}", r.all);
}

/// 紅了、沒跑完、還沒測、查不到、不認得的結束碼：都停在編譯、開 rc、重起之前，說得出是哪一筆、哪一種。
#[test]
fn deploy_stops_unless_the_full_check_passed_or_is_running() {
    let s = Site::new("not-passed");
    s.drop_rc();
    let head = s.head();
    let others = [
        ("2", "", "查不到大檢查的結果"),
        ("9", "", "查不到大檢查的結果"),
    ];
    for (code, said, word) in NOT_PASSED.iter().chain(&others) {
        let r = s.run("deploy", &[("STATE_CODE", code), ("STATE_SAID", said)]);
        assert_eq!(r.code, Some(1), "{word}：{}", r.all);
        let line = stopped(&r, "停下：");
        assert!(line.contains(word) && line.contains(&head), "{line}");
        assert!(touched_nothing(&r), "{word}：{}", r.log);
        assert!(s.branches("rc").is_empty(), "{word}：還沒過就開了 rc");
        assert!(!s.dir.join("stage/deployed").exists(), "{word}");
    }
}

/// 等大檢查開始的那幾分鐘裡版本或檔案變了：不裝。不然編的是新的一筆，記的卻是舊的。
#[test]
fn deploy_stops_when_the_commit_changes_while_waiting() {
    for what in ["MOVE_HEAD", "DIRTY"] {
        let s = Site::new(&format!("moved-{what}"));
        s.drop_rc();
        for code in ["0", "3"] {
            let r = s.run("deploy", &[("STATE_CODE", code), (what, "1")]);
            assert_eq!(r.code, Some(1), "{what} {code}：{}", r.all);
            let line = stopped(&r, "停下：");
            assert!(line.contains("版本或檔案變了，沒裝"), "{line}");
            assert!(touched_nothing(&r), "{what}：{}", r.log);
            assert!(s.branches("rc").is_empty(), "{what}");
            // 演完收回來，下一列從乾淨的、已經在主分支上的開始。
            s.git(&["reset", "-q", "--hard", "origin/main"]);
        }
    }
}

/// 急修不放寬：那一筆的大檢查還在跑時不裝，也不叫人再叫一輪（會多排一輪）。
#[test]
fn a_hotfix_still_waits_for_the_full_check() {
    let h = Hotfix::new("hotfix-running");
    let s = &h.s;
    let good = h.pick(&h.base, &h.fix);
    h.push(&good, "2026-01-28");
    let rcs = s.branches("rc");
    let running = [("PICKED", "0"), ("GREEN", "1"), ("STATE_CODE", "3")];
    let r = s.run("deploy", &running);
    assert_eq!(r.code, Some(1), "{}", r.all);
    let line = stopped(&r, "停下：");
    assert!(line.contains(&good), "{line}");
    assert!(line.contains("大檢查還沒全過：在跑（在 GitHub，"), "{line}");
    assert!(line.ends_with("等它跑完再跑一次 deploy"), "{line}");
    assert!(touched_nothing(&r), "{}", r.log);
    assert_eq!(s.branches("rc"), rcs);
    assert!(!s.dir.join("stage/deployed").exists());
}

/// 走完一輪了，大檢查還沒全過：每一種都不換、說得出是哪一種。要重跑的印得出重跑同一筆的指令，不叫人切到別筆（剛走完的會白費）。
/// 走完的紀錄留著：同一筆重跑全過就換得了。
#[test]
fn promote_says_why_the_full_check_is_not_passed() {
    let s = Site::new("promote-why");
    let head = s.head();
    s.passed(&head);
    let refused = |vars: &[(&str, &str)], word: &str| {
        let r = s.run("promote", vars);
        assert_eq!(r.code, Some(1), "{word}：{}", r.all);
        let line = stopped(&r, "停下：不換：").to_string();
        assert!(line.contains(&head) && line.contains(word), "{line}");
        assert!(!r.all.contains("git switch --detach"), "{}", r.all);
        assert!(touched_nothing(&r), "{word}：{}", r.log);
        assert_eq!(s.installed(), None, "{word}");
        assert!(s.branches("releases").is_empty(), "{word}");
        line
    };
    let rerun =
        format!("重跑同一筆：gh workflow run full.yml --ref rc/{RC}，等它全過再跑一次 promote");
    for (code, said, word) in NOT_PASSED {
        let vars = [("GREEN", "1"), ("STATE_CODE", code), ("STATE_SAID", said)];
        let line = refused(&vars, word);
        assert!(line.ends_with(&rerun), "{line}");
    }
    let line = refused(
        &[("GREEN", "1"), ("STATE_CODE", "3")],
        "大檢查還沒全過：在跑（在 GitHub，",
    );
    assert!(line.ends_with("等它跑完再跑一次 promote"), "{line}");
    refused(&[("GREEN", "2")], "查不到大檢查的結果");
    refused(&[("GREEN", "1"), ("STATE_CODE", "2")], "查不到大檢查的結果");
    // 兩次查詢之間剛好全過：放不放行只看第一次問的，這次照樣停。
    refused(&[("GREEN", "1")], "剛剛才全過：再跑一次 promote");
    // 找不到是哪條 rc：不亂印一條，也不叫人切走。
    s.drop_rc();
    let line = refused(
        &[("GREEN", "1"), ("STATE_CODE", "1")],
        "找不到指到這一筆的 rc 分支",
    );
    assert!(!line.contains("--ref"), "{line}");
    s.git(&["push", "-q", "origin", &format!("main:refs/heads/rc/{RC}")]);

    let r = s.run("promote", &[]);
    assert_eq!(r.code, Some(0), "{}", r.all);
    assert_eq!(s.installed(), Some(head));
}

/// 走完一輪的是一筆、大檢查全過的是另一筆：停在哪一筆上都不換；同一筆兩邊都過才換。
#[test]
fn promote_wants_both_on_the_same_commit() {
    let s = Site::new("same-commit");
    let walked = s.head();
    s.passed(&walked);
    let green = s.release(2);
    std::fs::remove_file(s.dir.join("stage/passed").join(&green)).unwrap();
    let vars = [("GREEN_ONLY", green.as_str()), ("STATE_CODE", "3")];
    for (at, word) in [
        (&walked, "大檢查還沒全過"),
        (&green, "還沒在測試環境全部過"),
    ] {
        s.git(&["checkout", "-q", at]);
        let r = s.run("promote", &vars);
        assert_eq!(r.code, Some(1), "{word}：{}", r.all);
        let line = stopped(&r, "停下：不換：");
        assert!(line.contains(word) && line.contains(at), "{line}");
        assert!(touched_nothing(&r), "{word}：{}", r.log);
        assert_eq!(s.installed(), None, "{word}");
    }
    s.passed(&green);
    let r = s.run("promote", &vars);
    assert_eq!(r.code, Some(0), "{}", r.all);
    assert_eq!(s.installed(), Some(green));
}

/// 測試環境的資料檔被之前裝的版本升上去、這一版讀不了：平常上版的 deploy 停在試跑時，說得出照 README 哪一段。
#[test]
fn a_deploy_that_cannot_read_the_stage_says_how_to_rebuild() {
    let s = Site::new("rebuild");
    let hint = "照 README〈測試環境〉的「測試環境裝回可用」";
    for (vars, want) in [
        ([("SELF_BAD", "1")], true),
        ([("JOURNAL", "mismatch")], false),
    ] {
        std::fs::write(s.dir.join("state/inv"), "old-id\n").unwrap();
        let r = s.run("deploy", &vars);
        assert_eq!(r.code, Some(1), "{}", r.all);
        assert_eq!(r.all.contains(hint), want, "{}", r.all);
    }
    // 說的那一節、那幾個字、要貼的那幾行要在 README 裡。
    let readme = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../README.md");
    let readme = std::fs::read_to_string(readme).unwrap();
    let part = readme.split("\n### 測試環境\n").nth(1).unwrap();
    let part = part.split("\n### ").next().unwrap();
    let part = part
        .split("\n**測試環境裝回可用**")
        .nth(1)
        .expect("README〈測試環境〉沒有「測試環境裝回可用」");
    for step in ["node scripts/batch.mjs green", "setup", "deploy"] {
        assert!(part.contains(step), "README 那一段沒有 {step}");
    }
}

/// 只在自己的電腦過、查不到在哪過的：promote 停在動任何東西之前，印得出拿哪條 rc 去補跑；deploy 照裝。
#[test]
fn promote_wants_a_pass_on_github_too() {
    let s = Site::new("on-github");
    let head = s.head();
    s.passed(&head);
    for (on_github, word) in [
        (
            "1",
            format!("只在自己的電腦測過。先跑 gh workflow run full.yml --ref rc/{RC}，"),
        ),
        ("2", "查不到大檢查是在哪裡跑的".to_string()),
    ] {
        let r = s.run("promote", &[("ON_GITHUB", on_github)]);
        assert_eq!(r.code, Some(1), "{on_github}：{}", r.all);
        let line = r.all.lines().find(|l| l.starts_with("停下：不換："));
        assert!(line.is_some_and(|l| l.contains(&word)), "{}", r.all);
        assert!(touched_nothing(&r), "{}", r.log);
        assert_eq!(s.installed(), None);
        // 問的就是要換的這一筆。
        let asked = format!("/scripts/batch.mjs green --github {head}");
        assert!(r.log.lines().any(|l| l.ends_with(&asked)), "{}", r.log);
    }
    let r = s.run("deploy", &[("ON_GITHUB", "1")]);
    assert_eq!(r.code, Some(0), "{}", r.all);
    let r = s.run("promote", &[]);
    assert_eq!(r.code, Some(0), "{}", r.all);
}

/// deploy 只裝主分支上的，而且先開好 rc 才裝：開不成就什麼都不裝。
#[test]
fn deploy_opens_the_rc_branch_first_or_stops() {
    let s = Site::new("rc");
    s.drop_rc();
    // 遠端有一條就叫 rc 的分支時，rc/… 推不上去。
    s.git(&["push", "-q", "origin", "main:refs/heads/rc"]);
    let r = s.run("deploy", &[]);
    assert_eq!(r.code, Some(1), "{}", r.all);
    assert!(r.all.contains(" 沒推上去，沒裝"), "{}", r.all);
    assert!(touched_nothing(&r), "{}", r.log);
    s.git(&["push", "-q", "origin", ":refs/heads/rc"]);
    // 正式服務檔不在：停下，也不留一條沒裝過的 rc。
    let r = s.run("deploy", &[("FOREMAN_STAGE_PROD_UNIT", "/nowhere.service")]);
    assert_eq!(r.code, Some(1), "{}", r.all);
    assert!(r.all.contains("找不到正式服務檔"), "{}", r.all);
    assert!(s.branches("rc").is_empty());

    let today = || {
        let out = Command::new("date")
            .arg("+%F")
            .env("TZ", "Asia/Taipei")
            .output();
        String::from_utf8(out.unwrap().stdout).unwrap()
    };
    let mut want = Vec::new();
    for tail in ["", "-2", "-3"] {
        // 日期剛好跨過半夜就重新算起：同一天的才會編號。
        let day = today();
        let r = s.run("deploy", &[]);
        assert_eq!(r.code, Some(0), "{}", r.all);
        if today() != day {
            return;
        }
        let name = format!("{}{tail}", day.trim());
        assert!(r.all.contains(&format!("開了 rc/{name}\n")), "{}", r.all);
        want.push((name.clone(), s.head()));
        assert_eq!(s.branches("rc"), want);
        // 同一筆再裝一次：不多開。
        let r = s.run("deploy", &[]);
        assert_eq!(r.code, Some(0), "{}", r.all);
        assert!(r.all.contains(&format!("沿用 rc/{name}\n")), "{}", r.all);
        assert_eq!(s.branches("rc"), want);
        s.another();
    }

    // 還沒進主分支、連不上 GitHub。
    s.git(&["commit", "-q", "--allow-empty", "-m", "還沒推"]);
    let r = s.run("deploy", &[]);
    assert_eq!(r.code, Some(1), "{}", r.all);
    let says = "停下：這個 commit 還沒進主分支（origin/main），沒裝。當急修也不行，這幾筆不是從主分支挑過來的：\nf1c3af2b  手改\n";
    assert!(r.all.contains(says), "{}", r.all);
    assert!(touched_nothing(&r), "{}", r.log);
    assert_eq!(s.branches("rc"), want);
    s.git(&["remote", "set-url", "origin", "/nowhere.git"]);
    let r = s.run("deploy", &[]);
    assert_eq!(r.code, Some(1), "{}", r.all);
    assert!(r.all.contains("停下：連不上 GitHub，沒裝"), "{}", r.all);
    assert!(touched_nothing(&r), "{}", r.log);
}

/// 台北今天的日期，rc 用它取名。
fn today() -> String {
    let out = Command::new("date")
        .arg("+%F")
        .env("TZ", "Asia/Taipei")
        .output();
    let text = String::from_utf8(out.unwrap().stdout).unwrap();
    text.trim().to_string()
}

/// 急修用的暫存 repo：正式版裝著 `base`；主分支上它後面依序是還沒測完的功能、兩筆修正、一筆跟功能撞在一起的修正、一筆對正式版沒有作用的。
struct Hotfix {
    s: Site,
    base: String,
    feature: String,
    fix: String,
    fix2: String,
    clash: String,
    noop: String,
}

impl Hotfix {
    fn new(test: &str) -> Hotfix {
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
    fn installs(&self, commit: &str) {
        let file = self.s.dir.join("prod/installed-commit");
        std::fs::write(file, format!("{commit}\n")).unwrap();
    }

    /// 切到 `at`、把 `fix` 挑上去，回新的那一筆。
    fn pick(&self, at: &str, fix: &str) -> String {
        self.s.git(&["switch", "-q", "--detach", at]);
        self.s.git(&["cherry-pick", "-x", fix]);
        self.s.head()
    }

    fn push(&self, commit: &str, rc: &str) {
        let to = format!("{commit}:refs/heads/rc/{rc}");
        self.s.git(&["push", "-q", "origin", &to]);
    }
}

/// 不在主分支上的只收合規矩的急修；少一個條件，deploy、promote 都停在動任何東西之前。拿掉 `need_from_main` 任一道會紅。
#[test]
fn off_main_only_a_proper_hotfix_is_installed() {
    let h = Hotfix::new("hotfix-install");
    let s = &h.s;
    let stops = |at: &str, vars: &[(&str, &str)], word: &str| {
        s.git(&["switch", "-q", "--detach", at]);
        s.passed(at);
        let rcs = s.branches("rc");
        for (what, start) in [("deploy", "停下：這"), ("promote", "停下：不換：這")] {
            let r = s.run(what, vars);
            assert_eq!(r.code, Some(1), "{what} {word}：{}", r.all);
            assert!(r.all.contains(start), "{what} {word}：{}", r.all);
            assert!(r.all.contains(word), "{what} {word}：{}", r.all);
            assert!(touched_nothing(&r), "{what} {word}：{}", r.log);
        }
        assert_eq!(s.branches("rc"), rcs, "{word}");
    };
    let ok = [("PICKED", "0")];
    let newer = h.pick(&h.feature, &h.fix);
    let good = h.pick(&h.base, &h.fix);
    stops(&good, &[("PICKED", "1")], "當急修也不行");
    stops(&good, &[("PICKED", "2")], "是不是急修也查不出來");
    stops(&good, &ok, "不是哪條 rc 最新的那一筆");
    h.push(&good, "2026-01-28");
    h.push(&newer, "2026-01-29");
    let forked = "不是從現在的正式版";
    stops(&newer, &ok, forked);
    h.installs(&h.feature);
    stops(&good, &ok, forked);
    h.installs(&"2".repeat(40));
    stops(&good, &ok, forked);
    std::fs::remove_file(s.dir.join("prod/installed-commit")).unwrap();
    stops(&good, &ok, "不知道正式版裝的是哪一筆");
    h.installs(&h.base);
    // 沒全過：叫的是那條 rc 的一輪，不是叫人切到主分支的綠點（那會連沒測完的一起上）。
    for (code, said, word) in NOT_PASSED {
        let vars = [
            ("PICKED", "0"),
            ("GREEN", "1"),
            ("STATE_CODE", code),
            ("STATE_SAID", said),
        ];
        stops(&good, &vars, word);
        stops(
            &good,
            &vars,
            "gh workflow run full.yml --ref rc/2026-01-28，等它全過再跑一次 ",
        );
        let r = s.run("deploy", &vars);
        assert!(!r.all.contains("git switch --detach"), "{}", r.all);
    }

    let r = s.run("deploy", &ok);
    assert_eq!(r.code, Some(0), "{}", r.all);
    assert!(r.all.contains("沿用 rc/2026-01-28\n"), "{}", r.all);
    // 只在自己的電腦跑過大檢查的急修也不換，補跑的是它自己那條 rc。
    let r = s.run("promote", &[("PICKED", "0"), ("ON_GITHUB", "1")]);
    assert_eq!(r.code, Some(1), "{}", r.all);
    let again = "只在自己的電腦測過。先跑 gh workflow run full.yml --ref rc/2026-01-28，";
    assert!(r.all.contains(again), "{}", r.all);
    assert!(touched_nothing(&r), "{}", r.log);
    let r = s.run("promote", &ok);
    assert_eq!(r.code, Some(0), "{}", r.all);
    let release = [("2026-01-28".to_string(), good.clone())];
    assert_eq!(s.branches("releases"), release);
    assert_eq!(s.installed(), Some(good.clone()));
    // 急修過的正式版再急修一次。
    let again = h.pick(&good, &h.fix2);
    h.push(&again, "2026-01-30");
    let r = s.run("deploy", &ok);
    assert_eq!(r.code, Some(0), "{}", r.all);
}

/// 正式版急修過的，換上去的版本少了、或查不出來：deploy 與 promote 都停。主分支上的也要查。拿掉任一處 `need_fixes` 會紅。
#[test]
fn what_was_hotfixed_is_never_lost() {
    let h = Hotfix::new("hotfix-keeps");
    let s = &h.s;
    let head = s.head();
    s.passed(&head);
    let asked = format!("/scripts/batch.mjs keeps {} {head}", h.base);
    for (what, start) in [("deploy", "停下："), ("promote", "停下：不換：")] {
        let lost = format!(
            "{start}正式版急修過的，這個 commit（{head}）沒有，換上去會再壞一次。改裝比它新的綠點。少了：\nde37ff41  fix: 修正 (#9)\n"
        );
        let unknown = format!("{start}查不出正式版急修過的在不在這一筆裡");
        for (keeps, word) in [("1", lost), ("2", unknown)] {
            let r = s.run(what, &[("KEEPS", keeps)]);
            assert_eq!(r.code, Some(1), "{what} {keeps}：{}", r.all);
            assert!(r.all.contains(&word), "{what} {keeps}：{}", r.all);
            assert!(r.log.lines().any(|l| l.ends_with(&asked)), "{}", r.log);
            assert!(touched_nothing(&r), "{what} {keeps}：{}", r.log);
        }
    }
    // 要裝的自己也是急修：不能叫人改裝主分支的綠點，那會連還沒測完的一起上。
    let good = h.pick(&h.base, &h.fix);
    h.push(&good, "2026-01-28");
    s.passed(&good);
    for what in ["deploy", "promote"] {
        let r = s.run(what, &[("PICKED", "0"), ("KEEPS", "1")]);
        assert_eq!(r.code, Some(1), "{what}：{}", r.all);
        assert!(
            r.all.contains("正式版又急修過一次")
                && r.all
                    .contains("用 scripts/stage.sh hotfix 重開一條。少了：\nde37ff41"),
            "{what}：{}",
            r.all
        );
        assert!(!r.all.contains("綠點"), "{what}：{}", r.all);
        assert!(touched_nothing(&r), "{what}：{}", r.log);
    }
    s.git(&["switch", "-q", "main"]);
    // 還沒有「裝的是哪一筆」的紀錄：沒有東西可以比，照裝。
    std::fs::remove_file(s.dir.join("prod/installed-commit")).unwrap();
    let r = s.run("deploy", &[("KEEPS", "1")]);
    assert_eq!(r.code, Some(0), "{}", r.all);
    assert!(!r.log.contains("batch.mjs keeps"), "{}", r.log);
}

/// 測試環境裝過更新的版本時，急修這一版讀不了它的資料檔：急修才多印怎麼重建，而且只在試跑沒過時印。
#[test]
fn a_hotfix_says_how_to_rebuild_a_stage_that_is_too_new() {
    let h = Hotfix::new("hotfix-old-db");
    let s = &h.s;
    let hint = "照 README〈急修〉第 5 步的「測試環境太新」重建";
    let says = |vars: &[(&str, &str)]| {
        std::fs::write(s.dir.join("state/inv"), "old-id\n").unwrap();
        let r = s.run("deploy", vars);
        assert_eq!(r.code, Some(1), "{}", r.all);
        r.all.contains(hint)
    };
    assert!(!says(&[("SELF_BAD", "1")]));
    let good = h.pick(&h.base, &h.fix);
    h.push(&good, "2026-01-28");
    assert!(says(&[("PICKED", "0"), ("SELF_BAD", "1")]));
    assert!(!says(&[("PICKED", "0"), ("JOURNAL", "mismatch")]));
    // 說的那一節、那一步、那幾個字要在 README 裡。
    let readme = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../README.md");
    let readme = std::fs::read_to_string(readme).unwrap();
    let part = readme
        .split("\n### 急修")
        .nth(1)
        .expect("README 沒有〈急修〉");
    let step = part.split("\n5. ").nth(1).unwrap();
    assert!(step.split("\n6. ").next().unwrap().contains("測試環境太新"));
}

/// 開不成的每一種：停下、說得出原因，工作樹、本機分支、GitHub 上的 rc 都跟之前一樣。
#[test]
fn a_hotfix_that_cannot_start_leaves_nothing_behind() {
    let h = Hotfix::new("hotfix-stop");
    let s = &h.s;
    let first = s.git(&["rev-list", "--max-parents=0", "main"]);
    let fixed = h.pick(&h.base, &h.fix);
    let local = h.pick(&h.base, &h.fix2);
    s.git(&["switch", "-q", "main"]);
    let state = || {
        (
            s.git(&["worktree", "list"]),
            s.git(&["branch", "--list"]),
            s.branches("rc"),
            std::fs::read_dir(s.repo().join(".claude/worktrees")).map_or(0, Iterator::count),
        )
    };
    let stops = |args: &[&str], installed: &str, vars: &[(&str, &str)], word: &str| {
        h.installs(installed);
        let before = state();
        let r = s.run_args(&[&["hotfix"], args].concat(), vars);
        assert_eq!(r.code, Some(1), "{word}：{}", r.all);
        let line = r.all.lines().find(|l| l.starts_with("停下："));
        assert!(line.is_some_and(|l| l.contains(word)), "{word}：{}", r.all);
        assert_eq!(state(), before, "{word}");
        assert!(touched_nothing(&r), "{word}：{}", r.log);
    };
    let ok = [("PICKED", "0")];
    let (base, fix) = (h.base.as_str(), h.fix.as_str());
    let has = format!("正式版已經有 {fix}");
    stops(&[], base, &ok, "要給主分支上那筆修正");
    stops(&[fix], &"2".repeat(40), &ok, "在 GitHub 上找不到");
    stops(&[fix], &first, &ok, "還沒有急修要的檢查");
    stops(&["nosuch"], base, &ok, "找不到 nosuch 這筆提交");
    stops(&[&local], base, &ok, "還沒進主分支");
    stops(&[fix], &h.fix2, &ok, &has);
    stops(&[fix], &fixed, &ok, &has);
    stops(&[&h.clash], base, &ok, "挑不過去");
    let merge = {
        s.git(&["switch", "-q", "--detach", fix]);
        s.git(&["merge", "-q", "--no-ff", "-m", "併", &h.fix2]);
        let merge = s.head();
        s.git(&["push", "-q", "-f", "origin", "HEAD:main"]);
        s.git(&["switch", "-q", "main"]);
        merge
    };
    stops(&[&merge], base, &ok, "修正挑不成（原因在上面）");
    s.git(&["push", "-q", "-f", "origin", "main"]);
    // 前面一筆挑得過去、後面一筆撞到：前面那筆也不留。
    stops(&[fix, &h.clash], base, &ok, "挑不過去");
    stops(&[fix], base, &[], "來源編號對不回主分支");
    let noop = format!("正式版本來就是 {} 改完的樣子", h.noop);
    stops(&[&h.noop], base, &ok, &noop);
    // 資料夾、分支本來就在：停下，不收別人的。
    let day = today();
    let place = s.repo().join(format!(".claude/worktrees/hotfix-{day}"));
    let own = format!("hotfix/{day}");
    std::fs::create_dir_all(&place).unwrap();
    let there = s.run_args(&["hotfix", fix], &ok);
    let kept = place.is_dir();
    let _ = std::fs::remove_dir(&place);
    s.git(&["branch", &own, base]);
    let named = s.run_args(&["hotfix", fix], &ok);
    let branch = s.git(&["branch", "--list", &own]);
    if today() != day {
        return; // 剛好跨過半夜，名字會不一樣
    }
    assert!(there.all.contains("已經在了") && kept, "{}", there.all);
    assert!(
        named.all.contains("開不成") && !branch.is_empty(),
        "{}",
        named.all
    );
    assert!(!place.exists(), "分支沒佔到，不該開資料夾");
    s.git(&["branch", "-q", "-D", &own]);
    // 推到一半被中斷、收的時候又來一次：一樣收乾淨。
    let git = s.dir.join("fake/git");
    for signal in ["INT", "TERM", "HUP"] {
        let text = format!(
            "#!/bin/sh\n[ \"$3\" = push ] && {{ kill -{signal} $PPID; exit 1; }}\n[ \"$3 $4\" = \"worktree remove\" ] && kill -{signal} $PPID\nexec /usr/bin/git \"$@\"\n"
        );
        exec_file::write(&git, &text);
        let before = state();
        let r = s.run_args(&["hotfix", fix], &ok);
        assert_eq!(r.code, Some(130), "{signal}：{}", r.all);
        assert!(r.all.contains("被中斷了"), "{signal}：{}", r.all);
        assert_eq!(state(), before, "{signal}");
    }
    std::fs::remove_file(&git).unwrap();
    // 遠端有一條就叫 rc 的分支時，rc/… 推不上去。
    s.drop_rc();
    s.git(&["push", "-q", "origin", "main:refs/heads/rc"]);
    stops(&[fix], base, &ok, "沒推上去");
    s.git(&["remote", "set-url", "origin", "/nowhere.git"]);
    let r = s.run_args(&["hotfix", fix], &ok);
    assert!(r.all.contains("停下：連不上 GitHub"), "{}", r.all);
    std::fs::remove_file(s.dir.join("prod/installed-commit")).unwrap();
    let r = s.run_args(&["hotfix", fix], &ok);
    assert_eq!(r.code, Some(1), "{}", r.all);
    assert!(r.all.contains("不知道正式版裝的是哪一筆"), "{}", r.all);
    // 用法印得到最後一個指令：開頭多一行說明時，印到第幾行要跟著改。
    let r = s.run("nosuch", &[]);
    assert_eq!(r.code, Some(2), "{}", r.all);
    assert!(r.all.contains("scripts/stage.sh hotfix <提交>…"));
    assert!(r.all.contains("scripts/stage.sh promote "), "{}", r.all);
}

/// 開成了：新的 rc 跟正式版同一筆，工作樹比它只多指定的那幾筆、都帶著來源編號；原來的 rc 不動、同一天的往下編號。
#[test]
fn a_hotfix_branch_has_only_the_picked_fixes() {
    let h = Hotfix::new("hotfix-open");
    let s = &h.s;
    let today = today();
    h.push(&h.feature, &today);
    let before = s.branches("rc");
    let r = s.run_args(&["hotfix", &h.fix, &h.fix2], &[("PICKED", "0")]);
    assert_eq!(r.code, Some(0), "{}", r.all);
    if self::today() != today {
        return; // 剛好跨過半夜，名字會不一樣
    }
    let name = format!("{today}-2");
    let mut want = before;
    want.push((name.clone(), h.base.clone()));
    want.sort();
    assert_eq!(s.branches("rc"), want);
    let tree = s
        .repo()
        .join(".claude/worktrees")
        .join(format!("hotfix-{name}"));
    let says = format!(
        "開了 rc/{name}（跟正式版同一筆）。修正挑好在 {}，照 README〈急修〉第 3 步開 PR\n",
        tree.display()
    );
    assert!(r.all.contains(&says), "{}", r.all);
    let range = format!("{}..hotfix/{name}", h.base);
    let picked = |sha: &str| format!("(cherry picked from commit {sha})");
    let log = s.git(&["log", "--reverse", "--format=%s%n%b", &range]);
    let lines: Vec<&str> = log.lines().filter(|l| !l.is_empty()).collect();
    assert_eq!(
        lines,
        [
            "fix: 修正",
            &picked(&h.fix),
            "fix: 另一筆修正",
            &picked(&h.fix2)
        ]
    );
    assert!(tree.join("fix.txt").exists() && !tree.join("feature.txt").exists());
    assert_eq!(s.git(&["status", "--porcelain"]), "");
}

/// 查完名字、還沒推之前，別人用同一個名字開了 rc：停下，不把那條移到自己這一筆。
#[test]
fn deploy_never_moves_an_rc_opened_at_the_same_time() {
    let s = Site::new("rc-race");
    s.drop_rc();
    let first = s.head();
    s.another();
    exec_file::write(
        &s.dir.join("fake/git"),
        r#"#!/bin/sh
if [ "$3" = push ] && [ ! -e "$STATE/raced" ]; then
  touch "$STATE/raced"
  for last; do :; done
  /usr/bin/git -C "$2" push -q origin "HEAD~1:${last#*:}"
fi
exec /usr/bin/git "$@"
"#,
    );
    let r = s.run("deploy", &[]);
    assert_eq!(r.code, Some(1), "{}", r.all);
    assert!(r.all.contains(" 沒推上去，沒裝"), "{}", r.all);
    assert!(touched_nothing(&r), "{}", r.log);
    let rc = s.branches("rc");
    assert_eq!(rc.len(), 1);
    assert_eq!(rc[0].1, first);
}

/// 沒有 rc 指到這一筆就不換；換好後記下裝的是哪一筆、開同名的 releases；下一次換版的備份帶著上一筆。
#[test]
fn promote_records_what_is_installed_and_opens_the_release_branch() {
    let s = Site::new("release");
    let first = s.head();
    s.passed(&first);
    let r = s.run("promote", &[]);
    assert_eq!(r.code, Some(0), "{}", r.all);
    assert!(
        r.all
            .contains(&format!("正式那套換成 {first}（releases/{RC}）"))
    );
    assert_eq!(s.branches("releases"), [(RC.to_string(), first.clone())]);
    assert_eq!(s.installed(), Some(first.clone()));
    let kept = s.dir.join("state/kept-commit");
    assert!(!kept.exists(), "第一次換版還沒有紀錄可以帶");
    // 同一筆再換一次：同名同一筆，不算錯。
    let r = s.run("promote", &[]);
    assert_eq!(r.code, Some(0), "{}", r.all);

    s.another();
    let second = s.head();
    s.passed(&second);
    let r = s.run("promote", &[]);
    assert_eq!(r.code, Some(1), "{}", r.all);
    assert!(
        r.all
            .contains("不換：沒有 rc 分支指到這個 commit（先 deploy）"),
        "{}",
        r.all
    );
    assert!(touched_nothing(&r), "{}", r.log);
    assert_eq!(s.installed(), Some(first.clone()));

    // releases 推不上去：已經換了，要說清楚、印補推的指令、結束碼不是 0。
    s.git(&["push", "-q", "origin", "main:refs/heads/rc/2026-01-02"]);
    s.git(&[
        "push",
        "-q",
        "origin",
        &format!(":refs/heads/releases/{RC}"),
    ]);
    s.git(&["push", "-q", "origin", "main:refs/heads/releases"]);
    let r = s.run("promote", &[]);
    assert_eq!(r.code, Some(1), "{}", r.all);
    let again = format!("補推：git push origin {second}:refs/heads/releases/2026-01-02");
    assert!(
        r.all.contains(&format!("正式版已經換成 {second}")),
        "{}",
        r.all
    );
    assert!(r.all.contains(&again), "{}", r.all);
    assert_eq!(s.installed(), Some(second));
    let kept = std::fs::read_to_string(kept).unwrap();
    assert_eq!(kept.trim(), first, "備份要在記下新的那一筆之前做");
}

/// 指令記錄裡會改東西或跑檢查的那幾行（讀紀錄、讀啟動編號、問服務在不在、問 `batch.mjs` 的不算）。
fn steps(r: &Ran) -> Vec<String> {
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

const FIXTURES_CHECK: &str = "node scripts/web-check.mjs --out target/web-shots-promote/fixtures";
const REAL_CHECK: &str = "node scripts/web-check.mjs --foreman target/release/foreman --out target/web-shots-promote/real";

#[test]
fn promote_runs_the_steps_in_order() {
    let s = Site::new("promote-ok");
    s.passed(&s.head());
    // 呼叫的人 shell 裡的 Node 外掛不帶進換版檢查。
    let r = s.run("promote", &[("NODE_OPTIONS", "--no-warnings")]);
    assert_eq!(r.code, Some(0), "{}\n{}", r.all, r.log);
    let db = s.dir.join("prod/foreman.db");
    let want = [
        "cargo build --release --locked -p foreman".to_string(),
        FIXTURES_CHECK.to_string(),
        REAL_CHECK.to_string(),
        format!(
            "foreman claude-check --if-needed --db {} --candidate {}/claude --ai-path-prepend {}/guard",
            db.display(),
            s.dir.join("ai").display(),
            s.dir.join("prod").display()
        ),
        format!("foreman selfcheck --db {}", db.display()),
        format!(
            "foreman backup --db {} --to {} --keep {p}/bin/foreman --keep {p}/foreman.service",
            db.display(),
            s.backups().display(),
            p = s.dir.join("prod").display()
        ),
        "cargo install --locked --path crates/foreman".to_string(),
        format!(
            "foreman service add-gitleaks --name foreman --gitleaks {}",
            s.gitleaks().display()
        ),
        format!(
            "foreman service add-cswap --name foreman --cswap {}",
            s.cswap().display()
        ),
        format!(
            "foreman service add-backups --name foreman --backups {}",
            s.backups().display()
        ),
        "foreman service add-down-notice --name foreman".to_string(),
        "systemctl --user restart foreman".to_string(),
    ];
    let mut calls = steps(&r);
    // 兩份檢查同時跑，誰先寫到記錄不一定。
    if calls.len() > 2 {
        calls[1..3].sort_by_key(|l| l.contains("--foreman"));
    }
    assert_eq!(calls, want, "{}", r.log);
    assert!(r.all.contains("foreman 起來了"), "{}", r.all);
    assert!(r.all.contains("接回工人 2 個"), "{}", r.all);
    assert!(
        s.dir.join("home/.cargo/bin/foreman").exists(),
        "沒裝到正式的位置"
    );
}

/// 一件工作做到一半：記起點、做 `change`、再比，跟工人做的一樣（`Keeper`）。正式的執行檔在 `$HOME/.cargo/bin`，
/// 換版紀錄的位置照資料檔算（`Installed::of`，正式派工也用它）；腳本在 `repo/` 編，跟資料檔、步驟表不在同一個資料夾。
fn job_meanwhile(s: &Site, run: u64, change: impl FnOnce()) -> Result<(), Stop> {
    let exe = s.dir.join("home/.cargo/bin/foreman");
    let watch = Watch {
        spots: vec![Spot {
            path: exe.clone(),
            committed_ok: false,
            settings: false,
        }],
        installed: Some(Installed::of(
            &exe,
            &s.dir.join("prod/foreman.db"),
            &s.dir.join("prod/tables"),
        )),
        ..Watch::default()
    };
    meanwhile(s, run, &watch, change)
}

fn meanwhile(s: &Site, run: u64, watch: &Watch, change: impl FnOnce()) -> Result<(), Stop> {
    let runs = s.dir.join("runs");
    std::fs::create_dir_all(&runs).unwrap();
    let k = Keeper::new(&runs, 7, run, Who::Ai, Some(watch));
    k.take().unwrap();
    change();
    k.check()
}

/// 換正式版時正在跑的工作不停；換完執行檔又被換成別的照停。拿掉 promote 裝之前記指紋那行、或兩邊的檔名對不上，會紅。
#[test]
fn promote_does_not_stop_running_jobs() {
    let s = Site::new("promote-jobs");
    s.passed(&s.head());
    let exe = s.dir.join("home/.cargo/bin/foreman");
    std::fs::create_dir_all(exe.parent().unwrap()).unwrap();
    exec_file::write(&exe, "舊版");
    let promote = |vars: &[(&str, &str)]| {
        let r = s.run("promote", vars);
        assert_eq!(r.code, Some(0), "{}", r.all);
        assert!(r.log.contains("systemctl --user restart foreman"));
        r.all
    };
    let read = |p: PathBuf| std::fs::read_to_string(p).unwrap();
    let note = s.dir.join("prod/foreman.db.installed-sha256");
    let early = s.dir.join("state/note-at-install");

    let got = job_meanwhile(&s, 1, || {
        promote(&[]);
    });
    assert_eq!(got, Ok(()));
    assert_ne!(read(exe.clone()), "舊版", "沒換到，上面等於沒驗");
    assert_eq!(read(early.clone()), read(note.clone()), "裝之前就要寫好");

    let stop = job_meanwhile(&s, 2, || std::fs::write(&exe, "別的").unwrap()).unwrap_err();
    assert!(
        stop.reason.contains("bin/foreman（內容變了）"),
        "{}",
        stop.reason
    );

    // 裝的時候又編出不一樣的一份：改記真的裝上去的。
    let got = job_meanwhile(&s, 3, || {
        promote(&[("REBUILT", "1")]);
    });
    assert_eq!(got, Ok(()));
    assert_ne!(read(early), read(note.clone()));

    // 這次補寫失敗：程式已經換了，照樣重起，印一句；正在跑的工作停下給人看。
    std::fs::write(&exe, "舊版").unwrap();
    let got = job_meanwhile(&s, 4, || {
        let said = promote(&[("REBUILT", "1"), ("NOTE_STUCK", "1")]);
        assert!(said.contains("新的紀錄沒寫成"), "{said}");
    });
    assert!(got.is_err());

    // 裝之前就寫不成（上面留下的資料夾還在）：不裝、不重起。
    let r = s.run("promote", &[]);
    assert_eq!(r.code, Some(1), "{}", r.all);
    assert!(r.all.contains("停下：不換：要裝哪一份沒記成"), "{}", r.all);
    let last = steps(&r).pop().unwrap();
    assert!(last.starts_with("foreman backup "), "{}", r.log);
}

/// 測試環境換版時正在跑的工作不停（執行檔、改過的、新增的、拿掉的步驟表都是換版）；換完又被動過的照停。
/// 拿掉 deploy 裝之前記的任一份紀錄、或控制程式不認步驟表清單，會紅。
#[test]
fn deploy_does_not_stop_running_jobs() {
    let s = Site::new("deploy-jobs");
    let stage = s.dir.join("stage");
    let (exe, tables) = (stage.join("bin/foreman"), stage.join("tables"));
    let put = |at: PathBuf, text: &str| {
        std::fs::create_dir_all(at.parent().unwrap()).unwrap();
        std::fs::write(at, text).unwrap();
    };
    // 上一版裝的：執行檔不一樣、一張表是舊內容、一個檔這一版拿掉了。這一版多一個子資料夾裡的檔。
    exec_file::write(&exe, &format!("{FOREMAN}# 舊版\n"));
    put(tables.join("code-change.toml"), "# 舊表\n");
    put(tables.join("gone.md"), "舊的\n");
    put(s.repo().join("tables/prompts/report/do.md"), "新的\n");
    s.git(&["add", "-A"]);
    s.git(&["commit", "-q", "-m", "加一個提示詞"]);
    s.git(&["push", "-q", "origin", "main"]);
    // 跟正式派工一樣：步驟表整個資料夾、提交過的不算（測試環境不在 git 裡，這條放行不了它）。
    let spot = |path: &Path| Spot {
        path: path.to_path_buf(),
        committed_ok: true,
        settings: false,
    };
    let watch = Watch {
        spots: vec![spot(&exe), spot(&tables)],
        installed: Some(Installed::of(&exe, &stage.join("foreman.db"), &tables)),
        ..Watch::default()
    };
    let deploy = |vars: &[(&str, &str)]| {
        std::fs::write(s.dir.join("state/inv"), "old-id\n").unwrap();
        let r = s.run("deploy", vars);
        assert_eq!(r.code, Some(0), "{}", r.all);
    };
    let read = |p: PathBuf| std::fs::read_to_string(p).unwrap();

    let got = meanwhile(&s, 1, &watch, || deploy(&[]));
    assert_eq!(got, Ok(()));
    // 三種步驟表的改動都真的發生了，上面才算驗到。
    assert_eq!(read(tables.join("code-change.toml")), "# 表\n");
    assert_eq!(read(tables.join("prompts/report/do.md")), "新的\n");
    assert!(!tables.join("gone.md").exists());
    for name in [
        "foreman.db.installed-sha256",
        "foreman.db.installed-tables-sha256",
    ] {
        let early = s.dir.join(format!("state/{name}-at-install"));
        assert_eq!(read(early), read(stage.join(name)), "{name} 裝之前就要寫好");
    }

    // 裝的時候又編出不一樣的一份：改記真的裝上去的。
    let got = meanwhile(&s, 2, &watch, || deploy(&[("REBUILT", "1")]));
    assert_eq!(got, Ok(()));

    let stops = |run: u64, want: &str, change: &dyn Fn()| {
        let stop = meanwhile(&s, run, &watch, change).unwrap_err();
        assert!(stop.reason.contains(want), "{want}：{}", stop.reason);
    };
    // 只給比對看的檔，不會拿來執行（登記在 tests/exec_file_only.rs）。
    let chmod = |mode: &str, at: PathBuf| {
        let ok = Command::new("chmod").arg(mode).arg(at).status().unwrap();
        assert!(ok.success());
    };
    // 內容沒變、只改能不能執行。
    stops(3, "tables/code-change.toml（權限變了）", &|| {
        chmod("u+x", tables.join("code-change.toml"));
    });
    stops(4, "tables/code-change.toml（內容變了）", &|| {
        put(tables.join("code-change.toml"), "# AI 改的\n");
    });
    stops(5, "tables/extra.md（多出來的）", &|| {
        put(tables.join("extra.md"), "多的\n");
    });
    stops(6, "tables/prompts/report/do.md（權限變了）", &|| {
        chmod("o+w", tables.join("prompts/report/do.md"));
    });
    stops(7, "tables/prompts/report/do.md（不見了）", &|| {
        std::fs::remove_file(tables.join("prompts/report/do.md")).unwrap();
    });
    // 清單是空的（沒寫完）不能當成「每個檔都拿掉了」。
    put(stage.join("foreman.db.installed-tables-sha256"), "");
    stops(8, "tables/extra.md（不見了）", &|| {
        std::fs::remove_file(tables.join("extra.md")).unwrap();
    });
    stops(9, "bin/foreman（內容變了）", &|| {
        std::fs::write(&exe, "別的").unwrap();
    });
}

/// 要裝哪一份記不成就不裝、不重起：裝下去的話正在跑的工作全部停下。
#[test]
fn deploy_installs_nothing_unless_it_can_record_what() {
    for (name, said) in [
        ("foreman.db.installed-sha256", "停下：要裝哪一份沒記成"),
        (
            "foreman.db.installed-tables-sha256",
            "停下：要裝哪幾個步驟表沒記成",
        ),
    ] {
        let s = Site::new(&format!("deploy-{name}"));
        std::fs::create_dir_all(s.dir.join("stage").join(name)).unwrap();
        let r = s.run("deploy", &[]);
        assert_eq!(r.code, Some(1), "{}", r.all);
        assert!(r.all.contains(said), "{}", r.all);
        assert!(!r.log.contains("cargo install"), "{}", r.log);
        assert!(!r.log.contains(" restart "), "{}", r.log);
        assert!(!s.dir.join("stage/tables").exists(), "步驟表換掉了");
    }
}

/// 新版驗 Claude Code 沒過（1）、沒驗成（75）：停在試跑之前，正式那套沒動。拿掉那道後面的 `|| stop` 會紅。
#[test]
fn promote_stops_when_claude_code_does_not_pass() {
    let s = Site::new("promote-claude");
    s.passed(&s.head());
    for bad in ["1", "75"] {
        let r = s.run("promote", &[("CLAUDE_BAD", bad)]);
        assert_eq!(r.code, Some(1), "{bad}：{}", r.all);
        assert!(r.all.contains("沒過第 7 項"), "{}", r.all);
        assert!(
            r.all.contains(
                "停下：不換：新版驗 Claude Code 沒過或沒驗成（原因在上面），正式那套沒動"
            ),
            "{}",
            r.all
        );
        let last = steps(&r).pop().unwrap();
        assert!(last.starts_with("foreman claude-check "), "{}", r.log);
        assert!(!s.dir.join("home/.cargo/bin/foreman").exists(), "裝了");
    }
    // 驗的時候看到的就是正式服務的 PATH：別的 PATH 找到的可能是另一支 claude、另一個 uv。
    let seen = std::fs::read_to_string(s.dir.join("state/claude-path")).unwrap();
    assert_eq!(
        seen.trim(),
        format!("{}:/usr/bin:/bin", s.dir.join("ai").display())
    );
}

/// 照正式服務的 PATH 找不到 claude、服務檔少了 7 天那道擋：編譯之前就停。
#[test]
fn promote_stops_before_building_without_claude() {
    let s = Site::new("promote-noclaude");
    s.passed(&s.head());
    let unit = s.dir.join("prod/foreman.service");
    let text = std::fs::read_to_string(&unit).unwrap();
    let (guard, _) = text.split_once(" --ai-path-prepend").unwrap();
    let no_guard = format!("{guard}\nEnvironment=\"PATH=/usr/bin:/bin\"\n");
    for (unit_text, why) in [
        (no_guard, "讀不到 PATH 或 --ai-path-prepend"),
        (text.clone(), "照正式服務的 PATH 找不到 claude"),
    ] {
        std::fs::write(&unit, unit_text).unwrap();
        let _ = std::fs::remove_file(s.dir.join("ai/claude"));
        let r = s.run("promote", &[]);
        assert_eq!(r.code, Some(1), "{}", r.all);
        assert!(
            r.all.contains("停下：不換：") && r.all.contains(why),
            "{}",
            r.all
        );
        assert!(touched_nothing(&r), "{}", r.log);
    }
}

/// 備份沒做成就不裝、不重起；位置有問題一開始就停，不等編譯。拿掉備份後面的 `|| stop`、或開頭兩道檢查會紅。
#[test]
fn promote_does_not_install_without_a_backup() {
    let s = Site::new("promote-backup");
    s.passed(&s.head());
    let r = s.run("promote", &[("NO_BACKUP", "1")]);
    assert_eq!(r.code, Some(1), "{}", r.all);
    assert!(r.all.contains("備份沒做成：沒空間了"), "{}", r.all);
    assert!(
        r.all
            .contains("停下：不換：換版前的備份沒做成（原因在上面），正式那套沒動"),
        "{}",
        r.all
    );
    let last = steps(&r).pop().unwrap();
    assert!(last.starts_with("foreman backup "), "{}", r.log);
    assert!(!s.dir.join("home/.cargo/bin/foreman").exists(), "裝了");

    let far = s.dir.join("沒接上/backups");
    for (to, why) in [
        ("", "不知道換版前的備份要放哪"),
        ("disk/backups", "不知道換版前的備份要放哪"),
        (far.to_str().unwrap(), "上一層不在"),
        ("/disk/100%/backups", "換一個沒有這些字的資料夾"),
        ("/disk/$HOME/backups", "換一個沒有這些字的資料夾"),
        ("/disk/a\\b", "換一個沒有這些字的資料夾"),
    ] {
        let r = s.run("promote", &[("FOREMAN_STAGE_BACKUPS", to)]);
        assert_eq!(r.code, Some(1), "{to}：{}", r.all);
        assert!(r.all.contains(why), "{to}：{}", r.all);
        assert!(touched_nothing(&r), "{to}：{}", r.log);
    }
}

/// 換到一半在每一步前後各被砍一次，照原指令再跑一次：都換得完，而且帶程式的備份裡最新那份是舊程式配舊的那一筆，
/// 照 README 那行查到的就是它。要砍哪幾步從一次正常換版的記錄取，以後多一步會自己多砍一格。
/// 拿掉 promote「只備份資料檔」的判斷、或判斷裡認「這一筆已經記了」的那半，會紅。
#[test]
fn a_promote_cut_short_anywhere_is_finished_by_running_it_again() {
    let s = Site::like_real("cut-none");
    let all = steps(&s.promote());
    // 路徑每個暫存資料夾不同，只取到第一個完整路徑之前。
    let places: BTreeSet<String> = all
        .iter()
        .map(|l| {
            l.split_once(" /")
                .map_or(l.clone(), |(a, _)| format!("{a} "))
        })
        .collect();
    assert_eq!(places.len(), all.len(), "有兩步分不開：{all:?}");
    assert!(places.len() >= 11, "{places:?}");
    // 暫存資料夾要在這條執行緒建（`scratch`），砍與再跑分幾條執行緒。
    let mut cells = Vec::new();
    for (i, at) in places.iter().enumerate() {
        for when in ["before", "after"] {
            cells.push((at, when, Site::like_real(&format!("cut-{i}-{when}"))));
        }
    }
    std::thread::scope(|scope| {
        for some in cells.chunks(cells.len().div_ceil(4)) {
            scope.spawn(move || {
                for (at, when, s) in some {
                    finished_after_a_cut(s, at, when);
                }
            });
        }
    });
}

fn finished_after_a_cut(s: &Site, at: &str, when: &str) {
    let cell = format!("{when}「{at}」");
    s.cut(at, when);
    let already = which(&s.prod_bin()) != OLD;
    let r = s.promote();
    assert_eq!(which(&s.prod_bin()), "# 第 1 版", "{cell}：裝的不是新的");
    let head = s.head();
    assert_eq!(s.installed(), Some(head.clone()), "{cell}");
    assert!(
        steps(&r).contains(&"systemctl --user restart foreman".to_string()),
        "{cell}：沒重起\n{}",
        r.log
    );
    assert_eq!(
        s.branches("releases"),
        [(RC.to_string(), head)],
        "{cell}：GitHub 上沒記正式版是哪一筆"
    );
    let kept = s.kept();
    let (place, program, commit) = kept.last().expect("沒有帶程式的備份");
    assert_eq!(
        (program.as_str(), commit.as_str()),
        (OLD, "舊的那一筆"),
        "{cell}：最新那份帶的不是舊程式：{kept:?}"
    );
    assert_eq!(&s.asked(), place, "{cell}：照 README 查到的不是那一份");
    let says = format!("這次只備份資料檔，換之前的舊程式在 {}\n", place.display());
    assert_eq!(r.all.contains(&says), already, "{cell}：{}", r.all);
}

/// 沒被中斷的照舊：每次換版都留換之前那一版，照 README 手動換過的也是。同一筆重換只備份資料檔。
/// 判斷寫成「紀錄對不上就算換到一半」的話，手動換過那段會紅。
#[test]
fn each_promote_keeps_the_version_before_it() {
    let s = Site::like_real("keep-each");
    let first = s.head();
    s.promote();
    let second = s.release(2);
    for again in [false, true] {
        let r = s.promote();
        assert_eq!(r.all.contains("這次只備份資料檔"), again, "{}", r.all);
        assert!(!r.all.contains("沒換完"), "{}", r.all);
        let (place, program, commit) = s.kept().pop().unwrap();
        assert_eq!((program.as_str(), &commit), ("# 第 1 版", &first));
        assert_eq!(s.asked(), place);
    }
    assert_eq!(s.installed(), Some(second));

    // 照 README 的步驟手動換上第 3 版：沒有人改 `installed-from`。
    let third = s.release(3);
    exec_file::copy(&s.dir.join("fake/foreman"), &s.prod_bin());
    std::fs::write(s.dir.join("prod/installed-commit"), format!("{third}\n")).unwrap();
    s.release(4);
    s.promote();
    let (place, program, commit) = s.kept().pop().unwrap();
    assert_eq!((program.as_str(), &commit), ("# 第 3 版", &third));
    assert_eq!(s.asked(), place);
}

/// 換到一半被砍，改換另一筆：說得出再往前那一版在哪，README 那行印的都不是現在裝的這一版。
#[test]
fn after_a_cut_another_version_still_leaves_a_way_back() {
    // 裝好、還沒記是哪一筆就斷：第 1 版不留，認換之前那份。
    let s = Site::like_real("cut-other-early");
    s.cut("cargo install", "after");
    s.release(2);
    let r = s.promote();
    let (old, program, _) = s.kept().pop().unwrap();
    assert_eq!(program, OLD);
    let says = format!("換之前的舊程式在 {}\n", old.display());
    assert!(r.all.contains(&says), "{}", r.all);
    assert_eq!(s.asked(), old);

    // 記了才斷：第 1 版照常留，另外說再往前那份在哪。
    let s = Site::like_real("cut-other-late");
    let first = s.head();
    s.cut("foreman service add-down-notice", "after");
    let (old, _, _) = s.kept().pop().unwrap();
    s.release(2);
    let r = s.promote();
    let says = format!(
        "上次換的 {first} 沒換完：這次照常留它的程式，再往前那一版在 {}\n",
        old.display()
    );
    assert!(r.all.contains(&says), "{}", r.all);
    let (place, program, commit) = s.kept().pop().unwrap();
    assert_eq!((program.as_str(), &commit), ("# 第 1 版", &first));
    assert_eq!(s.asked(), place);

    // 第 1 版換完，第 2 版在裝之前、或裝好就斷，換回第 1 版：要退的都是第 1 版之前那支。
    for when in ["before", "after"] {
        let s = Site::like_real(&format!("cut-back-{when}"));
        let first = s.head();
        s.promote();
        s.release(2);
        s.cut("cargo install", when);
        let now = which(&s.prod_bin());
        assert_ne!(which(&s.asked().join("program/foreman")), now, "{when}");
        s.back_to(1, &first);
        s.promote();
        assert_eq!(which(&s.prod_bin()), "# 第 1 版", "{when}");
        assert_eq!(which(&s.asked().join("program/foreman")), OLD, "{when}");
    }
}

/// 換第 2 版裝好就斷、換回第 1 版（重編過，內容不同），之後照常換第 3 版：留的是換之前那支，不會一直當成換到一半。
/// 拿掉判斷裡「上次要換的不是現在紀錄的那一筆」會紅。
#[test]
fn a_rebuilt_way_back_is_kept_by_the_next_promote() {
    let s = Site::like_real("cut-rebuilt");
    let first = s.head();
    s.promote();
    s.release(2);
    s.cut("cargo install", "after");
    s.git(&["checkout", "-q", &first]);
    s.program(11);
    s.promote();
    s.git(&["checkout", "-q", "main"]);
    s.release(3);
    let r = s.promote();
    assert!(!r.all.contains("這次只備份資料檔"), "{}", r.all);
    let (place, program, commit) = s.kept().pop().unwrap();
    assert_eq!((program.as_str(), &commit), ("# 第 11 版", &first));
    assert_eq!(s.asked(), place);
}

/// 記著的那份備份讀不到：說一句，照常留程式。旁邊留著寫到一半的 `installed-from.new`：不管它，照樣接得完，跑完也不留。
#[test]
fn a_cut_promote_copes_with_a_lost_backup_or_a_half_written_note() {
    let s = Site::like_real("cut-lost");
    s.cut("cargo install", "after");
    let (old, _, _) = s.kept().pop().unwrap();
    std::fs::rename(s.backups(), s.dir.join("disk/搬走了")).unwrap();
    let r = s.promote();
    let says = format!("上次換之前的舊程式記在 {}，現在讀不到\n", old.display());
    assert!(r.all.contains(&says), "{}", r.all);
    assert_eq!(s.kept().len(), 1, "沒有舊的可認時要照常留程式");

    let s = Site::like_real("cut-note");
    s.cut("cargo install", "after");
    let half = s.dir.join("prod/foreman.db.installed-from.new");
    std::fs::write(&half, "寫到一").unwrap();
    s.promote();
    let (place, program, _) = s.kept().pop().unwrap();
    assert_eq!(program, OLD);
    assert_eq!(s.asked(), place);
    assert!(!half.exists(), "沒有先寫旁邊再改名");
}

/// 任一份檢查沒過：停在試跑資料檔之前。拿掉任一份 `web_passed` 的判斷會紅。
#[test]
fn promote_stops_when_a_browser_check_fails() {
    let s = Site::new("promote-web");
    s.passed(&s.head());
    let untouched = |r: &Ran| {
        let calls = steps(r);
        calls.len() == 3 && calls.iter().filter(|l| l.starts_with("node ")).count() == 2
    };
    for (bad, which, other) in [
        ("fixtures", "假資料那份", "real 的總數：0 處"),
        ("real", "真程式那份", "fixtures 的總數：0 處"),
    ] {
        let r = s.run("promote", &[("NODE_BAD", bad)]);
        assert_eq!(r.code, Some(1), "{bad}：{}", r.all);
        assert!(r.all.contains(&format!("{which}沒過：")), "{}", r.all);
        assert!(
            r.all
                .contains(&format!("不換：真瀏覽器檢查沒過（{which}）")),
            "{}",
            r.all
        );
        // 30 張截圖上的同一個問題只印一次，另一種問題沒被擠掉。
        assert!(r.all.contains("按了沒反應：〔核准〕"), "{}", r.all);
        assert_eq!(r.all.matches("字太小 11px").count(), 1, "{}", r.all);
        assert!(r.all.contains(&format!("{bad} 的總數：31 處")), "{}", r.all);
        assert!(r.all.contains(other), "過的那份也要印總數：{}", r.all);
        assert!(untouched(&r), "{}", r.log);
    }
    // 中途死掉：原因在 stderr。
    let r = s.run("promote", &[("NODE_BAD", "crash")]);
    assert_eq!(r.code, Some(1), "{}", r.all);
    assert!(r.all.contains("Error: 控制程式一開就停"), "{}", r.all);
    assert!(
        r.all
            .contains("不換：真瀏覽器檢查沒過（假資料那份 真程式那份）"),
        "{}",
        r.all
    );
    assert!(untouched(&r), "{}", r.log);
    let r = s.run("promote", &[("NODE_BAD", "cannot")]);
    assert_eq!(r.code, Some(1), "{}", r.all);
    assert!(r.all.contains("這份檢查跑不起來（結束碼 2）"), "{}", r.all);
    assert!(untouched(&r), "{}", r.log);
}

/// 同一個問題出現在幾段只印一次；只寫得出畫面名的問題每個畫面各留一條。認問題用的詞抄自 `scripts/web-check.mjs`。
#[test]
fn promote_prints_each_problem_once_but_keeps_each_screen() {
    let s = Site::new("promote-dedup");
    s.passed(&s.head());
    let r = s.run("promote", &[("NODE_BAD", "mixed")]);
    assert_eq!(r.code, Some(1), "{}", r.all);
    for once in [
        "主控台錯誤：TypeError",
        "安全設定攔截：script-src",
        "對比不夠 4.4",
    ] {
        assert_eq!(r.all.matches(once).count(), 1, "{once}：{}", r.all);
    }
    for screen in ["flow-1：有橫向捲動", "flow-2：有橫向捲動"] {
        assert!(r.all.contains(screen), "{screen}：{}", r.all);
    }
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../scripts");
    let script = std::fs::read_to_string(root.join("stage.sh")).unwrap();
    let check = std::fs::read_to_string(root.join("web-check.mjs")).unwrap();
    let words: Vec<&str> = script
        .split("match($0, /(")
        .nth(1)
        .expect("stage.sh 沒有去重複那行")
        .split(")/)")
        .next()
        .unwrap()
        .split('|')
        .collect();
    assert_eq!(words.len(), 4, "{words:?}");
    for word in words {
        assert!(
            check.contains(word),
            "web-check.mjs 不再印「{word}」，stage.sh 的去重複會失效"
        );
    }
}

/// 找不到 node：還沒編就停。PATH 換成「系統指令扣掉 node」的一份，系統裝了 node 的機器上也驗得到。
#[test]
fn promote_stops_before_building_without_node() {
    let s = Site::new("promote-nonode");
    s.passed(&s.head());
    std::fs::remove_file(s.dir.join("fake/node")).unwrap();
    let system = s.dir.join("system");
    std::fs::create_dir_all(&system).unwrap();
    for from in ["/usr/bin", "/bin"] {
        for entry in std::fs::read_dir(from).unwrap() {
            let entry = entry.unwrap();
            if entry.file_name() != "node" {
                // 兩個資料夾同名的（/bin 連到 /usr/bin 時全部同名）第二次建不起來，略過。
                let _ = std::os::unix::fs::symlink(entry.path(), system.join(entry.file_name()));
            }
        }
    }
    let path = format!("{}:{}", s.dir.join("fake").display(), system.display());
    let r = s.run("promote", &[("PATH", &path)]);
    assert_eq!(r.code, Some(1), "{}", r.all);
    assert!(r.all.contains("不換：找不到 node"), "{}", r.all);
    assert!(touched_nothing(&r), "{}", r.log);
}

/// 改回「看全部紀錄找那句」會被舊的那次啟動騙過；這次有對不上收掉也不算好。
#[test]
fn restarts_only_count_this_start_and_no_mismatch() {
    let s = Site::new("wait");
    s.passed(&s.head());
    for (journal, want) in [
        ("old-only", "秒內沒看到這次啟動印「巡查開始」"),
        ("mismatch", "這次啟動有工人對不上被收掉"),
    ] {
        for what in ["deploy", "promote"] {
            std::fs::write(s.dir.join("state/inv"), "old-id\n").unwrap();
            let r = s.run(what, &[("JOURNAL", journal)]);
            assert_eq!(r.code, Some(1), "{what} {journal}：{}", r.all);
            assert!(r.all.contains(want), "{what} {journal}：{}", r.all);
        }
    }
    std::fs::write(s.dir.join("state/inv"), "old-id\n").unwrap();
    let r = s.run("deploy", &[]);
    assert_eq!(r.code, Some(0), "{}", r.all);
}

#[test]
fn deploy_installs_into_the_stage_and_guards_the_real_one() {
    let s = Site::new("deploy");
    // 工作樹不乾淨：不裝。
    std::fs::write(s.repo().join("tables/code-change.toml"), "# 改了\n").unwrap();
    let r = s.run("deploy", &[]);
    assert_eq!(r.code, Some(1), "{}", r.all);
    assert!(touched_nothing(&r), "{}", r.log);
    s.git(&["checkout", "--", "tables"]);
    // 資料檔不是測試環境的（FOREMAN_STAGE_HOME 指錯）：不裝。拿掉 deploy 開頭查記號那道會紅。
    let r = s.run("deploy", &[("NOT_STAGE", "1")]);
    assert_eq!(r.code, Some(1), "{}", r.all);
    assert!(r.all.contains("不是測試環境的資料檔，不裝"), "{}", r.all);
    assert!(touched_nothing(&r), "{}", r.log);

    let r = s.run("deploy", &[]);
    assert_eq!(r.code, Some(0), "{}", r.all);
    let stage = s.dir.join("stage");
    assert!(
        r.log.contains(&format!(
            "cargo install --locked --path {} --root {}",
            s.repo().join("crates/foreman").display(),
            stage.display()
        )),
        "{}",
        r.log
    );
    assert!(
        r.log.contains(&format!(
            "foreman selfcheck --db {}",
            stage.join("foreman.db").display()
        )),
        "{}",
        r.log
    );
    assert!(
        r.log.contains("systemctl --user restart stage-foreman"),
        "{}",
        r.log
    );
    assert!(
        !r.log.contains("restart foreman\n"),
        "重起了正式那套：{}",
        r.log
    );
    assert!(stage.join("tables/code-change.toml").exists());
    assert_eq!(
        std::fs::read_to_string(stage.join("deployed"))
            .unwrap()
            .trim(),
        s.head()
    );
    assert!(
        !s.dir.join("home/.cargo/bin/foreman").exists(),
        "裝到正式的位置了"
    );

    // 重起時正式服務檔被改：結束碼 1。拿掉指紋守門會紅。
    let r = s.run("deploy", &[("TOUCH_PROD", "1")]);
    assert_eq!(r.code, Some(1), "{}", r.all);
    assert!(r.all.contains("正式那套在這次操作中被改了"), "{}", r.all);
    // 成功訊息排在比完指紋之後：被動到時不印「換成」。拿掉 guard_done 會紅。
    assert!(
        !r.all.contains("測試環境換成"),
        "正式那套被改了還印了成功：{}",
        r.all
    );
    // 重起之後才失敗（這次啟動有對不上收掉）：也比了指紋；裝上去的紀錄不留舊的 commit，免得替它記過關。
    std::fs::write(stage.join("deployed"), "舊的\n").unwrap();
    let r = s.run("deploy", &[("TOUCH_PROD", "1"), ("JOURNAL", "mismatch")]);
    assert_eq!(r.code, Some(1), "{}", r.all);
    assert!(
        r.all.contains("正式那套在這次操作中被改了"),
        "失敗時沒比指紋：{}",
        r.all
    );
    assert!(
        !stage.join("deployed").exists(),
        "失敗後還留著上一次裝上去的紀錄"
    );
}

/// 重起後 AI 還在等驗 Claude Code：超過平常的秒數也接著等；AI 停著而且等不會好的馬上停、印原因；服務停了馬上停。
/// 拿掉放寬上限、停了就停、或 `wait_up` 看最後一句那段會紅。
#[test]
fn restarts_wait_while_rechecking_and_stop_at_once_when_the_service_is_dead() {
    let s = Site::new("recheck");
    s.passed(&s.head());
    for what in ["deploy", "promote"] {
        let run = |vars: &[(&str, &str)]| {
            std::fs::write(s.dir.join("state/inv"), "old-id\n").unwrap();
            let _ = std::fs::remove_file(s.dir.join("state/journal-n"));
            let began = std::time::Instant::now();
            (s.run(what, vars), began.elapsed().as_secs())
        };
        // 平常的上限是 2 秒，第 5 秒 AI 才可以跑。
        let (r, _) = run(&[("JOURNAL", "recheck")]);
        assert_eq!(r.code, Some(0), "{what}：{}", r.all);
        assert_eq!(r.all.matches("接著等").count(), 1, "{what}：{}", r.all);

        let (r, _) = run(&[
            ("JOURNAL", "recheck-stuck"),
            ("FOREMAN_STAGE_CHECK_WAIT_S", "4"),
        ]);
        assert_eq!(r.code, Some(1), "{what}：{}", r.all);
        assert!(
            r.all
                .contains("重起後 4 秒，AI 還沒起來：AI 沒在跑：另一個驗 Claude Code 正在跑"),
            "{what}：{}",
            r.all
        );

        // 網頁開了、AI 卻起不來：馬上算失敗，印原因。
        for (journal, why) in [
            (
                "failed",
                "Claude Code 9.9.9 沒過第 6 項（原因：背景程式還在）",
            ),
            (
                "recheck-failed",
                "Claude Code 9.9.9 沒過第 6 項（原因：背景程式還在）",
            ),
            ("lost", "沒有能用的 Claude Code（找不到 claude）"),
        ] {
            let (r, secs) = run(&[("JOURNAL", journal), ("FOREMAN_STAGE_CHECK_WAIT_S", "60")]);
            assert_eq!(r.code, Some(1), "{what} {journal}：{}", r.all);
            let want = format!("網頁開了，但 AI 沒在跑：{why}");
            assert!(r.all.contains(&want), "{what} {journal}：{}", r.all);
            assert!(
                !r.all.contains("起來了（這次啟動"),
                "{what} {journal}：{}",
                r.all
            );
            assert!(secs < 15, "{what} {journal}：等了 {secs} 秒才停");
        }

        for dead in ["failed", "inactive"] {
            let (r, secs) = run(&[
                ("JOURNAL", "recheck-dead"),
                ("IS_ACTIVE", dead),
                ("FOREMAN_STAGE_CHECK_WAIT_S", "60"),
            ]);
            assert_eq!(r.code, Some(1), "{what} {dead}：{}", r.all);
            assert!(
                r.all.contains("停了，不會自己再起") && r.all.contains("停之前在驗 Claude Code"),
                "{what} {dead}：{}",
                r.all
            );
            assert!(secs < 10, "{what} {dead}：等了 {secs} 秒才停");
        }
        let (r, secs) = run(&[
            ("JOURNAL", "old-only"),
            ("IS_ACTIVE", "failed"),
            ("FOREMAN_STAGE_WAIT_S", "60"),
        ]);
        assert_eq!(r.code, Some(1), "{what}：{}", r.all);
        assert!(r.all.contains("停了，不會自己再起"), "{what}：{}", r.all);
        assert!(!r.all.contains("在驗"), "{what}：{}", r.all);
        assert!(secs < 10, "{what}：等了 {secs} 秒才停");
    }
}

/// 剛說「巡查開始」就當掉、又被系統重起：從頭看新的那次；一直這樣就到上限停下，不會等不完。
/// `settled` 不記啟動編號、或等的那幾秒不算進上限會紅。
#[test]
fn a_service_that_keeps_restarting_is_not_up() {
    let s = Site::new("crash-loop");
    std::fs::write(s.dir.join("state/inv"), "old-id\n").unwrap();
    let began = std::time::Instant::now();
    let r = s.run("deploy", &[("JOURNAL", "crash-loop")]);
    assert_eq!(r.code, Some(1), "{}", r.all);
    assert!(r.all.contains("一直重起，2 秒內沒有站穩"), "{}", r.all);
    assert!(began.elapsed().as_secs() < 30);
    std::fs::write(s.dir.join("state/inv"), "old-id\n").unwrap();
    let r = s.run("deploy", &[("JOURNAL", "crash-once")]);
    assert_eq!(r.code, Some(0), "{}", r.all);
    assert!(r.all.contains("起來了（這次啟動 next-id"), "{}", r.all);
}

/// 狀態檢查：這次啟動最後一句是「沒在跑」就沒過、印原因；可以跑了、或一開就好的算過。拿掉看最後一句那段會紅。
#[test]
fn status_says_whether_the_ai_is_running() {
    let s = Site::new("status-ai");
    for (journal, looks, want) in [
        ("new", 1, "過　AI 在跑\n"),
        ("recheck", 5, "過　AI 在跑\n"),
        (
            "recheck-dead",
            1,
            "沒過 AI 在跑（AI 沒在跑：正在驗 Claude Code 9.9.9",
        ),
        (
            "failed",
            1,
            "沒過 AI 在跑（AI 沒在跑：Claude Code 9.9.9 沒過第 6 項",
        ),
    ] {
        let _ = std::fs::remove_file(s.dir.join("state/journal-n"));
        std::fs::write(s.dir.join("state/inv"), "this-id\n").unwrap();
        let mut all = String::new();
        for _ in 0..looks {
            let r = s.run("status", &[("JOURNAL", journal)]);
            all = r.all;
        }
        assert!(all.contains(want), "{journal}：{all}");
    }
    // 服務沒在跑時沒有這次的紀錄，不能因此算 AI 在跑。
    let r = s.run("status", &[("JOURNAL", "none"), ("IS_ACTIVE", "inactive")]);
    assert!(r.all.contains("沒過 AI 在跑\n"), "{}", r.all);
}

/// 裝著的那一筆大檢查到哪：每一種都印得出來，問的是裝著的那一筆、不等。六項都過、大檢查也全過，結束碼才是 0。
/// 還在跑時那行不是「過」「沒過」開頭：走一輪開始前數的就是這兩種（`stage-walk.mjs` 的 `ready`），不能因此開不起來。
#[test]
fn status_shows_the_full_check_of_what_is_installed() {
    let s = Site::new("status-full");
    exec_file::write(&s.dir.join("fake/curl"), "#!/bin/sh\nexit 0\n");
    std::fs::write(s.dir.join("state/inv"), "this-id\n").unwrap();
    let head = s.head();
    let deployed = s.dir.join("stage/deployed");
    std::fs::write(&deployed, format!("{head}\n")).unwrap();
    let line = |r: &Ran| {
        let mut all = r.all.lines().filter(|l| l.starts_with("大檢查"));
        let one = all.next().unwrap_or_else(|| panic!("{}", r.all));
        assert!(all.next().is_none(), "{}", r.all);
        one.to_string()
    };
    let count = |r: &Ran, head: &str| r.all.lines().filter(|l| l.starts_with(head)).count();
    for walked in [false, true] {
        if walked {
            s.passed(&head);
        }
        for (code, said, word) in [
            ("0", "", "全過（在 GitHub，"),
            ("1", "", "紅了：測試（guard）"),
            ("2", "", "查不到"),
            ("3", "", "在跑（在 GitHub，"),
            ("4", "沒跑完", "沒跑完"),
            ("4", "還沒測", "還沒測"),
        ] {
            let r = s.run("status", &[("STATE_CODE", code), ("STATE_SAID", said)]);
            let want = format!("大檢查　{} {word}", &head[..8]);
            assert!(line(&r).starts_with(&want), "{word}：{}", r.all);
            let ok = walked && code == "0";
            assert_eq!(r.code, Some(i32::from(!ok)), "{word}：{}", r.all);
            // 走一輪開始前看的：沒過的只有「全部過」那項，其他五項都是過。
            let bad: Vec<&str> = r.all.lines().filter(|l| l.starts_with("沒過")).collect();
            assert_eq!(bad.len(), usize::from(!walked), "{}", r.all);
            assert!(bad.iter().all(|l| l.contains("全部過")), "{}", r.all);
            assert_eq!(count(&r, "過"), 5 + usize::from(walked), "{}", r.all);
            let asked = format!("/scripts/batch.mjs state {head}");
            assert!(r.log.lines().any(|l| l.ends_with(&asked)), "{}", r.log);
            assert!(!r.log.contains("--wait-start"), "{}", r.log);
        }
    }
    // 切到別筆：問的還是裝著的那一筆。別項沒過，大檢查全過也不能把結束碼蓋成 0。
    s.another();
    let r = s.run("status", &[]);
    assert!(line(&r).contains(&head[..8]), "{}", r.all);
    assert_eq!(r.code, Some(1), "{}", r.all);
    std::fs::remove_file(&deployed).unwrap();
    let r = s.run("status", &[]);
    assert_eq!(line(&r), "大檢查　沒有裝上去的紀錄，沒有查");
    assert_eq!(r.code, Some(1), "{}", r.all);
}

#[test]
fn checking_lines_come_from_the_controller() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR"));
    let script = std::fs::read_to_string(root.join("../../scripts/stage.sh")).unwrap();
    let lines: Vec<&str> = script
        .split("\nCHECKING=(\n")
        .nth(1)
        .expect("stage.sh 沒有 CHECKING")
        .split("\n)\n")
        .next()
        .unwrap()
        .lines()
        .map(|l| l.trim().trim_matches('\''))
        .collect();
    let version = "9.9.9".to_string();
    let from_program = [
        idle_text(&Idle::Checking { version }, "x"),
        idle_text(&Idle::Elsewhere, "x"),
    ];
    assert_eq!(lines.len(), from_program.len(), "{lines:?}");
    for (line, said) in lines.iter().zip(&from_program) {
        assert!(
            said.starts_with(&format!("{IDLE_HEAD}{line}")),
            "控制程式印「{said}」，stage.sh 認的是「{line}」"
        );
    }
    for (name, head) in [("AI_IDLE", IDLE_HEAD), ("AI_READY", READY_HEAD)] {
        assert!(script.contains(&format!("\n{name}='{head}'\n")), "{name}");
    }
    // 其他原因不能被認成「在驗」：等到上限才說失敗，看的人白等半小時。
    let others = [
        Idle::NoProgram("x".to_string()),
        Idle::Lock("x".to_string()),
        Idle::Crashed {
            version: "9.9.9".to_string(),
        },
    ];
    for other in &others {
        let said = idle_text(other, "x");
        assert!(
            !lines
                .iter()
                .any(|l| said.starts_with(&format!("{IDLE_HEAD}{l}"))),
            "{said}"
        );
    }
}

/// README「換新版之前先試跑」code 區塊裡的指令行（cargo、node、target/、systemctl、sha256sum 開頭），每一行都出現在 promote 裡；
/// `--db` 與 ` >` 後面的值兩邊寫法不同（README 寫路徑、腳本寫變數），比到那裡為止。換版紀錄的檔名另外對程式讀的那個。
#[test]
fn readme_steps_match_promote() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let readme = std::fs::read_to_string(root.join("README.md")).unwrap();
    let script = std::fs::read_to_string(root.join("scripts/stage.sh")).unwrap();
    let section = readme
        .split("\n### 換新版之前先試跑\n")
        .nth(1)
        .expect("README 沒有「換新版之前先試跑」")
        .split("\n### ")
        .next()
        .unwrap();
    let promote = script
        .split("cmd_promote() {")
        .nth(1)
        .expect("stage.sh 沒有 cmd_promote")
        .split("\n}\n")
        .next()
        .unwrap();
    let mut inside = false;
    let mut lines = Vec::new();
    for line in section.lines().map(str::trim) {
        if line.starts_with("```") {
            inside = !inside;
            continue;
        }
        if inside
            && ["cargo ", "node ", "target/", "systemctl ", "sha256sum "]
                .iter()
                .any(|p| line.starts_with(p))
        {
            if line.starts_with("sha256sum ") {
                let [x, db, t] = ["x", "/d/foreman.db", "t"].map(Path::new);
                let note = Installed::of(x, db, t).note;
                let name = note.file_name().unwrap().to_str().unwrap();
                assert!(line.ends_with(&format!("/{name}")), "{line} 該是 {name}");
            }
            let line = line.split(" --db ").next().unwrap();
            lines.push(line.split(" >").next().unwrap().to_string());
        }
    }
    assert!(lines.len() >= 9, "README 那節的指令行少於九行：{lines:?}");
    for line in &lines {
        assert!(
            promote.lines().any(|l| l.trim().starts_with(line.as_str())),
            "README 的「{line}」不在 stage.sh 的 promote 裡"
        );
    }
}

/// 找不到 gitleaks：deploy、promote 一開始就停、什麼都沒裝。找得到：裝好新版之後、重起之前叫新版補進服務檔，
/// 位置照「正式服務檔 → 環境變數」的順序。拿掉補那一步、或挪到重起之後，這支會紅。
#[test]
fn gitleaks_is_found_first_and_added_after_install_before_restart() {
    let s = Site::new("gitleaks");
    s.passed(&s.head());
    for what in ["deploy", "promote"] {
        let r = s.run(what, &[("FOREMAN_STAGE_GITLEAKS", "")]);
        assert_eq!(r.code, Some(1), "{what}：{}", r.all);
        assert!(r.all.contains("找不到 gitleaks"), "{what}：{}", r.all);
        assert!(touched_nothing(&r), "{what}：{}", r.log);
    }
    let r = s.run("deploy", &[]);
    assert_eq!(r.code, Some(0), "{}", r.all);
    let lines: Vec<&str> = r.log.lines().collect();
    let at = |p: &str| {
        lines
            .iter()
            .position(|l| l.starts_with(p))
            .unwrap_or_else(|| panic!("沒叫 {p}：{}", r.log))
    };
    let add = at(&format!(
        "foreman service add-gitleaks --name stage-foreman --gitleaks {}",
        s.gitleaks().display()
    ));
    assert!(at("cargo install") < add, "{}", r.log);
    assert!(
        add < at("systemctl --user restart stage-foreman"),
        "{}",
        r.log
    );
    // 正式服務檔已經寫了 --gitleaks：用它，不看環境變數。
    let unit = s.dir.join("prod/foreman.service");
    let text = std::fs::read_to_string(&unit).unwrap();
    let other = s.dir.join("tools/gitleaks-prod");
    exec_file::write(&other, "#!/bin/sh\nexit 0\n");
    std::fs::write(
        &unit,
        text.replacen(
            " run ",
            &format!(" run --gitleaks \"{}\" ", other.display()),
            1,
        ),
    )
    .unwrap();
    let r = s.run("deploy", &[]);
    assert_eq!(r.code, Some(0), "{}", r.all);
    assert!(
        r.log.contains(&format!("--gitleaks {}", other.display())),
        "{}",
        r.log
    );
}

/// 找不到 cswap：deploy、promote 一開始就停、什麼都沒裝。找得到：裝好新版之後、重起之前叫新版補進服務檔；
/// 正式服務檔寫的那支還能執行就用它，不能了改用環境變數的。拿掉補那一步、或不看能不能執行，這支會紅。
#[test]
fn cswap_is_found_first_and_a_dead_one_in_the_unit_is_replaced() {
    let s = Site::new("cswap");
    s.passed(&s.head());
    for what in ["deploy", "promote"] {
        let r = s.run(what, &[("FOREMAN_STAGE_CSWAP", "")]);
        assert_eq!(r.code, Some(1), "{what}：{}", r.all);
        assert!(r.all.contains("找不到 cswap"), "{what}：{}", r.all);
        assert!(touched_nothing(&r), "{what}：{}", r.log);
    }
    let added = |r: &Ran| {
        assert_eq!(r.code, Some(0), "{}", r.all);
        let at = |p: &str| {
            (r.log.lines().position(|l| l.starts_with(p)))
                .unwrap_or_else(|| panic!("沒叫 {p}：{}", r.log))
        };
        let head = "foreman service add-cswap --name stage-foreman --cswap ";
        let add = at(head);
        assert!(at("cargo install") < add, "{}", r.log);
        let restart = at("systemctl --user restart stage-foreman");
        assert!(add < restart, "{}", r.log);
        PathBuf::from(&r.log.lines().nth(add).unwrap()[head.len()..])
    };
    assert_eq!(added(&s.run("deploy", &[])), s.cswap());
    let unit = s.dir.join("prod/foreman.service");
    let text = std::fs::read_to_string(&unit).unwrap();
    let mine = s.dir.join("tools/cswap-prod");
    let with = format!(" run --cswap \"{}\" ", mine.display());
    std::fs::write(&unit, text.replacen(" run ", &with, 1)).unwrap();
    assert_eq!(added(&s.run("deploy", &[])), s.cswap(), "那支已經不在");
    exec_file::write(&mine, "#!/bin/sh\nexit 0\n");
    assert_eq!(added(&s.run("deploy", &[])), mine);
}

/// 放備份的位置：沒給就用正式服務檔記著的；給了新的就用新的，但本機保護清單還寫著舊的就先停、什麼都沒動。
/// 測試環境裝新版：重起之前寫進它自己的資料夾。拿掉任一步這支紅。
#[test]
fn the_backup_place_is_remembered_and_moved_with_the_list() {
    let s = Site::new("backup-place");
    s.passed(&s.head());
    let (old, new) = (s.dir.join("disk/old"), s.backups());
    let (old, new) = (old.to_str().unwrap(), new.to_str().unwrap());
    let unit = s.dir.join("prod/foreman.service");
    let text = std::fs::read_to_string(&unit).unwrap();
    let text = text.replacen(" run ", &format!(" run --backups \"{old}\" "), 1);
    std::fs::write(&unit, text).unwrap();
    let used = |r: &Ran, to: &str| {
        assert_eq!(r.code, Some(0), "{}", r.all);
        assert!(r.log.contains(&format!(" --to {to} ")), "{}", r.log);
        let add = format!("foreman service add-backups --name foreman --backups {to}");
        assert!(r.log.lines().any(|l| l == add), "{}", r.log);
    };
    used(&s.run("promote", &[("FOREMAN_STAGE_BACKUPS", "")]), old);

    let list = s.dir.join("home/.config/foreman/guard.toml");
    std::fs::create_dir_all(list.parent().unwrap()).unwrap();
    let write = |to: &str| {
        let text = format!("format = 1\n# 以前是 \"{old}\"\n[[place]]\npath = \"{to}\"\n");
        std::fs::write(&list, text).unwrap();
    };
    write(old);
    let r = s.run("promote", &[]);
    assert_eq!(r.code, Some(1), "{}", r.all);
    let says = format!("guard.toml 這一行改成新的再重跑：4:path = \"{old}\"");
    assert!(r.all.contains(&says), "{}", r.all);
    assert!(touched_nothing(&r), "{}", r.log);
    // 位置沒換時，清單寫著它是對的。
    used(&s.run("promote", &[("FOREMAN_STAGE_BACKUPS", old)]), old);
    write(new);
    used(&s.run("promote", &[]), new);

    let r = s.run("deploy", &[]);
    assert_eq!(r.code, Some(0), "{}", r.all);
    let at = |p: &str| {
        r.log
            .find(p)
            .unwrap_or_else(|| panic!("沒叫 {p}：{}", r.log))
    };
    let own = s.dir.join("stage/backups");
    let add = at(&format!(
        "foreman service add-backups --name stage-foreman --backups {}\n",
        own.display()
    ));
    assert!(at("cargo install") < add);
    let restart = at("systemctl --user restart stage-foreman");
    assert!(add < restart);
    assert!(at("foreman service add-down-notice --name stage-foreman\n") < restart);
    // setup 要真的 GitHub 與 Claude Code，跑不了：看腳本原文。
    let script = std::fs::read_to_string(s.repo().join("scripts/stage.sh")).unwrap();
    let setup = script.split("cmd_setup() {").nth(1).unwrap();
    let setup = setup.split("\n}\n").next().unwrap();
    assert!(setup.contains("--backups \"$STAGE_HOME/backups\""));
    // 少了它，剛裝好的測試環境讀不到用量，條件到了的工作都不會自己開始。
    assert!(setup.contains("--cswap \"$CSWAP\""));
}

/// 測試環境練習用的 repo 要在程式的名單上，不在的話 setup 登記不了它。
#[test]
fn the_playground_is_on_the_practice_list() {
    let script = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../scripts/stage.sh");
    let text = std::fs::read_to_string(script).unwrap();
    let repo = text.lines().find_map(|l| l.strip_prefix("PLAYGROUND="));
    assert!(foreman::cmd_stage::PRACTICE_REPOS.contains(&repo.unwrap()));
}
