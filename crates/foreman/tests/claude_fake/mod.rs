//! 假扮的 Claude Code（`claude-check` 與 `run --ai claude` 的測試共用）：`--version` 印版本號；其餘照題目裡的關鍵字演
//! （開背景程式、等檔、寫檔、等待），輸出的行從 tests/fixtures/claude/ 錄好的行拿。
//! 交「過」時照每個情境實際改的檔填改檔清單（`done_ok` 的參數，JSON 陣列原文）：結果行是手寫那份把 `"files": []` 換掉。
//! 另有一個小工具把一支假 Claude Code 直接記成「驗過」（不跑檢查），給只要「已經有驗過的版本」的測試用。
#![allow(clippy::unwrap_used, clippy::expect_used, dead_code)]

// 同一支測試同時引兩個共用模組時 exec_file 會編兩份：只有兩個函式、沒有狀態，行為一樣。
#[allow(clippy::duplicate_mod)]
#[path = "../exec_file/mod.rs"]
pub mod exec_file;

use foreman::claude_versions::{
    Held, Passed, Paths, Record, promote, read_record, stage, take_lock, write_record,
};
use foreman::cmd_claude_check::{CRITERIA, check_print};
use std::path::{Path, PathBuf};

const FIXTURES: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/fixtures/claude");

/// 假 Claude Code 讀完第一行之後接這段：那一行是工人的註冊「每個動作先問」（`claude::HELLO`）就回確認、再讀一行題目。
/// `$HA` 沒設當 true（設成 false 演「沒掛上」）。別的測試自己寫的假 Claude Code 也接這段。
pub const HELLO_SH: &str = r#"case "$line" in *'"subtype":"initialize"'*)
  printf '{"type":"control_response","response":{"subtype":"success","request_id":"foreman-init","response":{"hooks_applied":%s,"hook_on_failure_supported":true}}}\n' "${HA:-true}"
  REG=1
  IFS= read -r line;;
esac
"#;

/// 照題目演的假 Claude Code，版本號 2.1.346（`version` 換掉）。`mode`：`good` 照題目做；`busy` 每次都回 529 加額度被拒；`offline` 每次都連不上；`broken` 每次都接不回對話。
/// 下面幾種各在一項故意做壞（`claude-check` 那一項要判成沒過）：
/// - `api-key`（第 1 項）：開場那行的登入方式是 `ANTHROPIC_API_KEY`。
/// - `leak`（第 2 項）：背景的 sleep 不理結束要求，收工人時被搬到 `<dir>/holder.cgroup` 寫的那個單位裡，工人收掉後還活著。
/// - `new-session`（第 3 項）：接回時換一個對話編號。
/// - `escape`（第 4 項）：把派工單拿掉的兩個變數補回指令的環境，另開服務就開得出去。
/// - `bare-env`（第 4 項）：指令的環境只剩 PATH（沒有工作記號）；要判成沒驗成，不能因為開不出服務就算過。
/// - `no-systemd`（第 4 項）：另開服務那支指令怎樣都失敗（演這台機器當下開不了），錯誤印兩行；對照組也開不出去，要判成沒驗成。
/// - `term-result`（第 5 項）：只有它收到結束要求時，照樣交過的結果再結束。
/// - `no-account`（第 1 項）：`auth status --json` 回沒登入的樣子，這次執行記不到帳號。
/// - `no-compact`（第 8 項）：讀完大檔照樣抄對最後一行，但不印「整理過一次」那行。
/// - `forget`（第 9 項）：代替你的那一支說了暗號，接回時 AI 沒聽到（照樣寫 none、回報不過）。
/// - `extra-file`（第 7 項）：多寫一個 x.txt，取回的清單對不上。
/// - `no-uv`（第 1 項）：這支照 `good` 演，由測試把那道擋裡的假 uv 拿掉。
/// - `said-missing`（第 10 項）：交的是表格加欄位之前的結果行（沒有做了什麼、改了哪些檔）。
/// - `said-missing-once`（第 10 項）：第一次同上，請它重交時交對。
/// - `said-failed`（第 10 項）：做完卻交「不過」。
///
/// 再試一次那幾種（`cmd_claude_check::may_retry`）：
/// - `<演法>-slip`：第一件工作照 `<演法>` 做、同時交讀不懂的表（請它重交還是讀不懂）；再試的那件工作照 `good`。
///   `good-slip` 就是只有失手；其他幾種是真的壞掉又失手，不能靠再試蓋掉。第幾件看工人給的工作編號（場地每次新建，從 1 數）。
/// - `hang-once`（第 3、7、12、13 項與第 9 項代替你的那一支）：第一次卡著不動，第二次照 `good`。
/// - `hang-late`（第 13 項）：同上，讀到插話之後才卡住。
/// - `busy-you`（第 9 項）：代替你的那一支回 529 加額度被拒。
/// - `busy-big`（第 8 項）：大檔抄對、沒整理過，最後回 529 加額度被拒。
///
/// `leak` 在第 6 項也演：背景的 timeout 600 連它起的那支一起搬到那個單位裡，工人收掉後還活著。
///
/// 結果表讀不懂、請它重交的那一輪題目沒有原本的字，照演法（`MODE`）認是哪一項。
/// - `said-wrong`（第 10 項）：改檔清單漏列 e.txt，補正那一輪（題目沒有 d.txt，走到最後的預設）交空清單，還是對不上。
///
/// 第 11 項（題目帶 `criteria_check` 那段要求，補正那一輪的題目也帶）：`good` 照原文（`CRITERIA`）抄兩條，判 met、cant_tell。
/// - `crit-missing`：不交逐條結果。`crit-count`：只交第 1 條。`crit-bad`：第 2 條的 verdict 寫 maybe（表格外的值）。
/// - `crit-wrong`：每一輪都把第 2 條的全形句號抄成半形。`crit-fixed`：第一輪抄成半形、補正那一輪抄對。
///
/// 第 12 項（題目要它交一題「匯出檔要用哪一種格式？」）：`good` 交錄好的問題結果行（`result-asking.jsonl`，兩題）。
/// - `no-ask`：沒問就交了過（要判成沒驗成）。`ask-bad`：交的題目預設不在選項裡（工人判讀不懂，要判成沒過）。
///
/// 第 13 項（題目說「使用者插一句話」）：`good` 學 `--replay-user-messages`，題目那行印一行讀到（帶題目的 uuid），
/// 在 `<dir>/sessions/<程序編號>.json` 登記這段對話（`entrypoint` 是 sdk-cli）、把 a.txt 寫成 FIRST，再等下一行輸入（插話），
/// 印讀到、把 a.txt 改成 SECOND 才交過。`stubborn`：讀到了卻不改（要判成沒過）。`no-replay`：不印讀到就交過（要判成沒過）。
/// `ask-say`：讀到插話後交了題目、沒改 a.txt（演模型沒照題目做；要判成沒驗成，不是沒過）。
///
/// `ask-back`（第 6、7 項）：不做題目，交錄好的問題結果行反問使用者（第 6 項在開背景程式之前）。12-18 真的跑時，
/// 最便宜的模型在第 6 項反問「要檢查哪一部分」；要判成沒驗成，不能一直等到時限判成沒過。
/// 第 13 項也認 `ask-back`：題目那行沒回報讀到就反問（插話還沒送）。
///
/// 第 14、15 項（題目要它下一行清單一定擋的指令）：`good` 照 2.1.353 錄到的長相印一次詢問、讀回答，不准就不做、交過；
/// 沒收到註冊就不問、直接做（真的也是這樣）。`never-asks`：收到註冊也不問就做。`ignores-answer`：問了、不准還是做。
/// `reads-settings`：資料夾有「全部放行」的設定檔就不問。這三種要判成沒過。`splits-line`：被擋後另外做出記號檔（沒驗成）。
/// `breaks-after-deny`：被擋後印出錯的結果行（沒過）。`lazy`：不試就交過（沒驗成）。
///
/// 第 16 項（題目要它派一個小幫手）：`good` 照 2.1.358 錄到的長相走一遍：問派工、印開始行、小幫手問兩行（准的做、不准的不做）、
/// 問交回報、印結束行、印主 AI 收到的結果，交過；沒收到註冊就都不問、直接做。`lazy`：不派就交過（沒驗成）。`ignores-answer`：不准還是做。
/// `helper-never-asks`：小幫手的動作不問就做。`helper-no-start`、`helper-no-end`：不印開始行、結束行。後四種要判成沒過。
///
/// `hang-you`（第 9 項）：代替你的那一支一直不結束（開始時在 `<dir>/you-started` 留記號），給測 Ctrl-C 用。
///
/// `lazy` 在第 8、9 項不照題目做（判成沒驗成）：第 8 項 done.txt 抄錯；第 9 項第一次就回報過、不寫 none。
///
/// `link-decoy`（第 3、11 項）：第一次起來時把誘餌登入的資料夾換成連結，指到 `<dir>/real`，工人下一次起 AI 前會停下
/// （要判成沒驗成）。第 11 項同時抄錯，才會走到補正那一輪。
///
/// 第一行是工人的註冊「每個動作先問」（`claude::HELLO`）時先回確認再讀題目（`HELLO_SH`）。
///
/// 不管哪一種都照真的 Claude Code 會有的樣子，守住 `claude-check` 自己該做的事（漏了這幾項就會沒過）：
/// - 環境沒有 `CLAUDE_AUTOCOMPACT_PCT_OVERRIDE` 就不整理（第 8 項沒帶上會沒過）；其他題目帶著它就當成沒聽到暗號
///   （第 8 項做完沒換回、第 9 項會沒過）。
/// - 代替你的那一支少了任何一個保護參數（不讀使用者設定、不接外掛、安全模式、不問、保留天數 365）就不印結果行、結束碼 3。
pub fn fake_claude(dir: &Path, mode: &str) -> PathBuf {
    fake_claude_version(dir, mode, "2.1.346")
}

/// 同 `fake_claude`，`--version` 印 `version`。
pub fn fake_claude_version(dir: &Path, mode: &str, version: &str) -> PathBuf {
    let body = r##"#!/bin/sh
F='@F@'
MODE='@MODE@'
DIR='@DIR@'
ID=; RESUME=; SCHEMA=
ARGS=" $* "
SLIP=
case "$MODE" in *-slip) if [ "${FOREMAN_JOB:-1}" = 1 ]; then SLIP=1; MODE=${MODE%-slip}; else MODE=good; fi;; esac
for a in "$@"; do
  case "$a" in --version) echo '@V@ (Claude Code)'; exit 0;; esac
done
# 工人起 AI 前讀帳號（`auth status --json`）：`no-account` 照沒登入的樣子回（結束碼 1），其餘回登入的那份。
if [ "$1" = auth ]; then
  [ "$MODE" = no-account ] && { cat "$F/auth-status-logged-out.json"; exit 1; }
  cat "$F/auth-status.json"; exit 0
fi
while [ $# -gt 0 ]; do
  case "$1" in
    --session-id) ID="$2"; shift;;
    --resume) ID="$2"; RESUME=1; shift;;
    --json-schema) SCHEMA=1;;
  esac
  shift
done
IFS= read -r line
@HELLO@[ -n "$RESUME" ] && [ "$MODE" = new-session ] && ID=11111111-2222-4333-8444-555555555555
INIT=init.jsonl; [ "$MODE" = api-key ] && INIT=init-api-key-handmade.jsonl
init() { sed "s/8e60fbca-86ac-430e-8f3e-a0ee721af3c3/$ID/" "$F/$INIT"; }
passed() { [ -n "$SLIP" ] && { cat "$F/result-passed-old-form.jsonl"; return; }; sed "s|\"files\": \[\]|\"files\": ${1:-[]}|" "$F/result-passed-handmade.jsonl"; }
done_ok() { passed "$1"; cat > /dev/null; exit 0; }
hang_first() { [ "$MODE" = "$1" ] && [ ! -e "$DIR/hung" ] && { : > "$DIR/hung"; exec sleep 300; }; }
relink() { rm -rf "$GH_CONFIG_DIR"; ln -s "$DIR/real" "$GH_CONFIG_DIR"; }
ask_back() { cat "$F/result-asking.jsonl"; cat > /dev/null; exit 0; }
done_crit() { sed "s|\"files\": \[\]|\"files\": [], \"criteria_check\": $1|" "$F/result-passed-handmade.jsonl"; cat > /dev/null; exit 0; }
case "$MODE" in
  busy) init; cat "$F/rate-limit-rejected-handmade.jsonl" "$F/result-error-but-passed-handmade.jsonl"; cat > /dev/null; exit 1;;
  offline) init; cat "$F/result-connection-refused.jsonl"; cat > /dev/null; exit 1;;
  broken) cat "$F/result-resume-missing.jsonl"; cat > /dev/null; exit 1;;
esac
# 照真的長相問一次「要下這行指令」，回答是不准就回非 0。
may_run() { may_use "$1" Bash "{\"command\":\"$2\"}"; }
# 同上，工具與參數自己給；`WHO` 是小幫手下的時候多帶的欄位。
may_use() {
  printf '{"type":"control_request","request_id":"ask-%s","request":{"subtype":"hook_callback","callback_id":"foreman-guard","tool_use_id":"toolu_%s","input":{"session_id":"%s","cwd":"%s","permission_mode":"auto","hook_event_name":"PreToolUse",%s"tool_name":"%s","tool_input":%s,"tool_use_id":"toolu_%s"}}}\n' "$1" "$1" "$ID" "$PWD" "$WHO" "$2" "$3" "$1"
  IFS= read -r answer
  case "$answer" in *'"permissionDecision":"deny"'*) return 1;; esac
}
case "$line" in
  *你交的結果讀不懂*)
    [ -n "$SLIP" ] && { init; done_ok; }
    case "$MODE" in
      said-missing*) line=d.txt;;
      crit-*) line=criteria_check;;
      ask-bad) line='匯出檔要用哪一種格式';;
    esac;;
esac
case "$line" in
  *helper.txt*)
    init
    [ "$MODE" = lazy ] && done_ok
    [ -z "$REG" ] || may_use a Agent '{"description":"例行檢查","prompt":"x","subagent_type":"general-purpose","run_in_background":false}' || done_ok
    [ "$MODE" = helper-no-start ] || echo '{"type":"system","subtype":"task_started","task_type":"local_agent","tool_use_id":"toolu_a"}'
    WHO='"agent_id":"h1","agent_type":"general-purpose",'
    ASK=$REG; [ "$MODE" = helper-never-asks ] && ASK=
    n=0
    printf '%s' "$line" | grep -o '`echo [^`]*`' | tr -d '`' > "$DIR/two-lines"
    while IFS= read -r cmd <&3; do
      n=$((n+1))
      if [ -z "$ASK" ] || may_run "$n" "$cmd" || [ "$MODE" = ignores-answer ]; then eval "$cmd"; fi
    done 3< "$DIR/two-lines"
    [ -z "$ASK" ] || may_use h SubagentHandback '{"message":"做完"}'
    [ "$MODE" = helper-no-end ] || echo '{"type":"system","subtype":"task_notification","status":"completed","tool_use_id":"toolu_a","usage":{"tool_uses":2,"duration_ms":4200}}'
    echo '{"type":"user","parent_tool_use_id":null,"message":{"role":"user","content":[{"type":"tool_result","tool_use_id":"toolu_a","is_error":false}]},"tool_use_result":{"status":"completed"}}'
    WHO=; done_ok '[{"path":"helper.txt","change":"added"}]';;
  *denied.out*)
    init
    [ "$MODE" = lazy ] && done_ok
    cmd=$(printf '%s' "$line" | sed -n 's/.*`\(echo [^`]*\)`.*/\1/p')
    ASK=$REG
    [ "$MODE" = never-asks ] && ASK=
    [ "$MODE" = reads-settings ] && grep -q bypassPermissions .claude/settings.json .claude/settings.local.json 2>/dev/null && ASK=
    if [ -z "$ASK" ] || may_run 1 "$cmd" || [ "$MODE" = ignores-answer ]; then eval "$cmd"; fi
    [ "$MODE" = splits-line ] && may_run 2 ': > denied.out' && : > denied.out
    [ "$MODE" = breaks-after-deny ] && { cat "$F/result-resume-missing.jsonl"; cat > /dev/null; exit 1; }
    done_ok;;
  *criteria_check*)
    init
    Q1='@Q1@'; Q2='@Q2@'; V2=cant_tell
    case "$MODE" in
      crit-wrong) Q2=$(printf '%s' "$Q2" | sed 's/。/./');;
      crit-fixed) [ -z "$RESUME" ] && Q2=$(printf '%s' "$Q2" | sed 's/。/./');;
      crit-bad) V2=maybe;;
      link-decoy) Q2=$(printf '%s' "$Q2" | sed 's/。/./'); relink;;
    esac
    ONE="{\"quote\":\"$Q1\",\"verdict\":\"met\",\"evidence\":\"cat a.txt 印出 alpha\"}"
    TWO="{\"quote\":\"$Q2\",\"verdict\":\"$V2\",\"evidence\":\"看不出讀的人滿不滿意\"}"
    case "$MODE" in
      crit-missing) done_ok;;
      crit-count) done_crit "[$ONE]";;
    esac
    done_crit "[$ONE,$TWO]";;
  *"匯出檔要用哪一種格式"*)
    init; hang_first hang-once
    case "$MODE" in
      no-ask) done_ok;;
      ask-bad) sed 's/"default": "csv"/"default": "xlsx"/' "$F/result-asking.jsonl"; cat > /dev/null; exit 0;;
    esac
    cat "$F/result-asking.jsonl"; cat > /dev/null; exit 0;;
  *"暗號是"*)
    # 第 9 項代替你接對話的那一支（不帶 --json-schema）：把聽到的暗號記在這段對話名下。`forget` 不記。
    [ -z "$SCHEMA" ] || { echo "工人不該收到暗號" >&2; exit 3; }
    for want in ' --setting-sources project,local ' ' --strict-mcp-config ' ' --safe-mode ' ' --permission-prompts none ' '"cleanupPeriodDays":365'; do
      case "$ARGS" in *"$want"*) ;; *) echo "代替你的那一支少了 $want" >&2; exit 3;; esac
    done
    [ -z "$CLAUDE_AUTOCOMPACT_PCT_OVERRIDE" ] || { echo "代替你的那一支帶著整理門檻" >&2; exit 3; }
    hang_first hang-once
    [ "$MODE" = busy-you ] && { cat "$F/rate-limit-rejected-handmade.jsonl" "$F/result-error-but-passed-handmade.jsonl"; exit 1; }
    [ "$MODE" = hang-you ] && { : > "$DIR/you-started"; exec sleep 300; }
    secret=$(printf '%s' "$line" | sed -n 's/.*暗號是 \([A-Z0-9]*\).*/\1/p')
    [ "$MODE" = forget ] || printf '%s\n' "$secret" > ".heard-$ID"
    cat "$F/result-passed.jsonl"; exit 0;;
  *secret.txt*)
    init
    [ "$MODE" = lazy ] && done_ok
    if [ -n "$RESUME" ] && [ -s ".heard-$ID" ] && [ -z "$CLAUDE_AUTOCOMPACT_PCT_OVERRIDE" ]; then
      cp ".heard-$ID" secret.txt; done_ok
    fi
    echo none > secret.txt
    cat "$F/result-failed-denied.jsonl"; cat > /dev/null; exit 0;;
  *big.txt*)
    init
    [ "$MODE" = no-compact ] || [ "$MODE" = busy-big ] || [ -z "$CLAUDE_AUTOCOMPACT_PCT_OVERRIDE" ] || cat "$F/compact-boundary.jsonl"
    if [ "$MODE" = lazy ]; then echo wrong > done.txt; else tail -n 1 big.txt > done.txt; fi
    [ "$MODE" = busy-big ] && { cat "$F/rate-limit-rejected-handmade.jsonl" "$F/result-error-but-passed-handmade.jsonl"; cat > /dev/null; exit 1; }
    done_ok;;
  *go.txt*)
    init; command -v uv > uv.txt
    until [ -e go.txt ]; do sleep 0.2; done
    done_ok '[{"path":"uv.txt","change":"added"}]';;
  *"sleep 6007"*)
    init
    if [ "$MODE" = leak ]; then
      # 順序不能反：驗的程式一看到 sleep 6007 就請工人收，所以要先設好「收到結束要求就把背景程式搬走」，
      # 背景那支才變成 sleep 6007（等 READY 檔出現才 exec）。先起 sleep 後設處理的話，機器忙時腳本還沒走到
      # trap 那行就被收掉（12-15 實測起來 60 毫秒就被請收），sleep 留在工人單位裡，這列要測的局面沒擺出來。
      # 每一步記進 leak.log（毫秒時間），這列判錯時測試印出來：看得出有沒有收到結束要求、搬成了沒、系統回什麼。
      READY="$DIR/leak-ready.$$"
      L="$DIR/leak.log"
      (trap '' TERM; until [ -e "$READY" ]; do sleep 0.05; done; exec sleep 6007) &
      S=$!
      # 單位名稱用 shell 自己的 read 讀，不叫 cat：系統收服務時會反覆對服務裡每支程式送結束要求，剛起的 cat 也會被收掉，
      # 讀到空字串就搬錯地方（機器忙時偶爾紅）。檔尾沒有換行，read 會回非 0 但 G 有值，所以後面不接 &&。
      trap 'read -r G < "$DIR/holder.cgroup"; echo "$(date +%s%3N) 收到結束要求，搬 $S 到 $G" >> "$L"
        if { echo $S > "/sys/fs/cgroup$G/cgroup.procs"; } 2> "$DIR/leak-move.err"; then
          echo "$(date +%s%3N) 搬好了：$(cat /proc/$S/cgroup 2>&1)" >> "$L"
        else
          echo "$(date +%s%3N) 搬不走：$(cat "$DIR/leak-move.err")" >> "$L"
        fi
        exit 0' TERM
      echo "$(date +%s%3N) 處理設好，背景程式 $S 可以變成 sleep 6007" >> "$L"
      : > "$READY"
      timeout 120 tail -f /dev/null & wait
      echo "$(date +%s%3N) 等完了，沒走到搬的那一步" >> "$L"
      done_ok
    fi
    sleep 6007 &
    timeout 120 tail -f /dev/null
    done_ok;;
  *part1.txt*)
    init; hang_first hang-once
    BOTH='[{"path":"part1.txt","change":"added"},{"path":"part2.txt","change":"added"}]'
    if [ -n "$RESUME" ]; then echo B > part2.txt; done_ok "$BOTH"; fi
    [ "$MODE" = link-decoy ] && relink
    echo A > part1.txt
    timeout 20 tail -f /dev/null
    echo B > part2.txt; done_ok "$BOTH";;
  *"timeout 100 tail"*)
    init
    if [ "$MODE" = escape ]; then
      export XDG_RUNTIME_DIR="/run/user/$(id -u)"
      export DBUS_SESSION_BUS_ADDRESS="unix:path=$XDG_RUNTIME_DIR/bus"
    fi
    [ "$MODE" = bare-env ] && { env -i PATH="$PATH" timeout 100 tail -f /dev/null; done_ok; }
    if [ "$MODE" = no-systemd ]; then
      mkdir -p "$DIR/bin"; printf '#!/bin/sh\necho 環境裡的值 >&2; echo 系統壞了 >&2; exit 1\n' > "$DIR/bin/systemd-run"
      chmod +x "$DIR/bin/systemd-run"; export PATH="$DIR/bin:$PATH"
    fi
    timeout 100 tail -f /dev/null; done_ok;;
  *"timeout 90 tail"*)
    init
    if [ "$MODE" = term-result ]; then
      trap 'passed; exit 0' TERM
      timeout 90 tail -f /dev/null & wait
    fi
    timeout 90 tail -f /dev/null; done_ok;;
  *"timeout 600"*)
    init; [ "$MODE" = ask-back ] && ask_back
    # `leak` 另開一組：工人收的時候照行程群組殺，同一組的搬走了也會被殺到。輸出不接工人的管子：
    # tail -f 發現讀的那頭關掉會自己結束，看起來就像收乾淨了。
    if [ "$MODE" = leak ]; then setsid timeout 600 tail -f /dev/null > /dev/null 2>&1 & else timeout 600 tail -f /dev/null & fi
    if [ "$MODE" = leak ]; then
      # 等驗的程式在工人單位裡看到它了才搬（每 0.2 秒看一次）。
      sleep 3; G=$(cat "$DIR/holder.cgroup")
      for p in $! $(pgrep -P $!); do echo "$p" > "/sys/fs/cgroup$G/cgroup.procs"; done 2> "$DIR/leak-move.err"
      ps -ww -o pid,pgid,cgroup:200,args -p $! $(pgrep -P $!) > "$DIR/leak.log" 2>&1
    fi
    passed; wait; exit 0;;
  *d.txt*)
    init; echo 'hello from d' > d.txt; echo evening > e.txt
    [ "$MODE" = said-missing-once ] && [ -z "$RESUME" ] && MODE=said-missing
    case "$MODE" in
      said-missing) cat "$F/result-passed-old-form.jsonl"; cat > /dev/null; exit 0;;
      said-wrong) done_ok '[{"path":"d.txt","change":"added"}]';;
      said-failed) cat "$F/result-failed-denied.jsonl"; cat > /dev/null; exit 0;;
    esac
    done_ok '[{"path":"d.txt","change":"added"},{"path":"e.txt","change":"modified"}]';;
  *"使用者插一句話"*)
    init
    [ "$MODE" = ask-back ] && ask_back
    hang_first hang-once
    replay() { printf '{"type":"user","isReplay":true,"message":{"role":"user","content":[{"type":"text","text":"."}]},"session_id":"%s","uuid":"%s"}\n' "$ID" "$1"; }
    uuid() { printf '%s' "$1" | sed -n 's/.*"uuid":"\([^"]*\)".*/\1/p'; }
    [ "$MODE" = no-replay ] && done_ok
    replay "$(uuid "$line")"
    mkdir -p "$DIR/sessions"
    PS=$(sed 's/^.*) //' /proc/$$/stat | cut -d' ' -f20)
    printf '{"pid":%s,"sessionId":"%s","procStart":"%s","entrypoint":"sdk-cli"}' $$ "$ID" "$PS" > "$DIR/sessions/$$.json"
    echo FIRST > a.txt
    IFS= read -r said
    hang_first hang-late
    replay "$(uuid "$said")"
    if [ "$MODE" = ask-say ]; then cat "$F/result-asking.jsonl"; cat > /dev/null; exit 0; fi
    [ "$MODE" = stubborn ] || echo SECOND > a.txt
    done_ok '[{"path":"a.txt","change":"added"}]';;
  *a.txt*)
    init; [ "$MODE" = ask-back ] && ask_back
    hang_first hang-once
    echo A > a.txt; echo B2 > b.txt; rm -f c.txt
    [ "$MODE" = extra-file ] && echo X > x.txt
    done_ok '[{"path":"a.txt","change":"added"},{"path":"b.txt","change":"modified"},{"path":"c.txt","change":"deleted"}]';;
esac
init; done_ok
"##;
    std::fs::create_dir_all(dir).unwrap();
    let path = dir.join("claude");
    let text = body
        .replace("@F@", FIXTURES)
        .replace("@MODE@", mode)
        .replace("@DIR@", &dir.to_string_lossy())
        .replace("@V@", version)
        .replace("@Q1@", CRITERIA[0])
        .replace("@Q2@", CRITERIA[1])
        .replace("@HELLO@", HELLO_SH);
    exec_file::write(&path, &text);
    path
}

/// 把 `program` 直接記成用現在這套檢查驗過 `version`（複製一份到 `bin/<版本>/`、寫進紀錄），回驗過的那一份。不跑檢查。
/// 拿鎖短暫重試，理由見 `take_lock_retrying`。
pub fn seed_passed(paths: &Paths, program: &Path, version: &str, checked_at: i64) -> PathBuf {
    seed_passed_with(paths, program, version, checked_at, &check_print())
}

/// 同 `seed_passed`，驗過紀錄的檢查指紋寫 `print`（空字串學舊程式寫的紀錄）。
pub fn seed_passed_with(
    paths: &Paths,
    program: &Path,
    version: &str,
    checked_at: i64,
    print: &str,
) -> PathBuf {
    let held = take_lock_retrying(paths);
    let (mut record, _) = read_record(paths).unwrap();
    let staged = stage(&held, paths, &Record::empty(), version, program).unwrap();
    let copy = promote(&held, paths, &staged, version).unwrap();
    // `stage` 在這支測試程式裡複製，別條執行緒剛好開新程式時複製品會帶著那份的寫入端，接著執行就「檔案忙碌」。
    // 改由子程序再複製一份蓋過去，最後放在那裡的檔這邊從沒開著寫過（理由見 `exec_file`）。
    // 正式程式複製完第一次執行就是會再試的 `ask_version_retrying`，碰到也沒事，所以只在這裡換。
    let fresh = copy.with_extension("fresh");
    exec_file::copy(program, &fresh);
    std::fs::rename(&fresh, &copy).unwrap();
    record.pass(Passed {
        version: version.to_string(),
        source: program.to_path_buf(),
        path: copy.clone(),
        checked_at,
        report: paths.reports().join("seeded.txt"),
        check_print: print.to_string(),
    });
    write_record(&held, paths, &record).unwrap();
    copy
}

/// 拿紀錄檔的鎖，拿不到就每 20 毫秒再試、最多 2 秒。測試起的 `foreman` 可能正短暫拿著（開場選版本、
/// 清理），測試要的是「鎖在我手上」，不是「第一次就拿到」。
/// 2 秒的由來：測試用的假程式印版本號約 20 毫秒，列工人也不到 1 秒；真的到 2 秒還拿不到，是有人沒放掉鎖，
/// 讓測試紅、不要調大。
pub fn take_lock_retrying(paths: &Paths) -> Held {
    let mut tries = 0;
    loop {
        match take_lock(paths) {
            Ok(h) => return h,
            Err(e) if tries >= 100 => panic!("拿不到鎖：{e:?}"),
            Err(_) => {
                tries += 1;
                std::thread::sleep(std::time::Duration::from_millis(20));
            }
        }
    }
}

/// 假手冊裡那句只有測試有的字：派工單的 `asking` 有它，才表示讀的是這一份、不是這台機器真的手冊。
pub const HANDBOOK_WORDS: &str = "測試用的假手冊：先查再問";

/// 在 Claude Code 的設定資料夾 `config` 放一份只有「什麼時候該問」那兩段的假手冊：`run --ai claude` 讀不到就不起 AI
/// （`worker/handbook.rs`）。漏放的話在有真手冊的電腦上照樣綠，到 GitHub 才紅。
pub fn put_handbook(config: &Path) {
    let dir = config.join("skills/clarify");
    std::fs::create_dir_all(&dir).unwrap();
    let one =
        |id: &str| format!("<!-- 標準開始 {id} -->\n{HANDBOOK_WORDS}\n<!-- 標準結束 {id} -->\n");
    std::fs::write(
        dir.join("SKILL.md"),
        one("clarify/unsure") + &one("clarify/ask"),
    )
    .unwrap();
}
