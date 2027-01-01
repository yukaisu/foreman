#!/usr/bin/env bash
# 本機檢查排隊：這台電腦一次只跑一條，大家拿同一個鎖檔（/tmp/foreman-checks.lock，FOREMAN_CHECKS_LOCK 可以換）。
#
# bash scripts/queue.sh <指令…>   排到了才起那個指令，等它結束、照它的結束碼結束。又重又少見、想排的指令用
#                                 （例如故意改壞程式看測試會不會紅）。checks.sh 自己會排，不用包。
# source scripts/queue.sh          只載入函式、不拿鎖（checks.sh 這樣用）：
#   queue_take <這條是什麼>        排隊；拿到就回 0，排滿 FOREMAN_QUEUE_MAX_WAIT 還沒輪到回 75。
#   queue_step <步驟名>            拿到之後每一步開始時叫，排隊的人看得到現在在哪一步。
#   queue_let_go                   起子程序之前叫：關掉指到鎖檔的代號，留在背景的程式才不會把位置帶走。沒拿過鎖時什麼都不做。
#
# 外面已經握著同一把就不再拿，不然會等自己。兩種認法，任一成立就算：
#   (a) 從自己往上一層一層找，有程序握著（`flock 鎖檔 bash scripts/checks.sh near` 這種舊包法、queue.sh 包、foreman 握著都算）。
#   (b) 環境變數 FOREMAN_CHECKS_HELD_BY=<程序編號>，而且那支真的握著：隔著私用 systemd、往上找不到時用。
#   拿到的一方會設這兩個變數往下傳（FOREMAN_CHECKS_LOCK 也傳，兩邊認同一把）。
# GitHub 上（GITHUB_ACTIONS=true）不排：每台都是新機器，只有自己。
#
# 排隊用會擋住等的 flock（作業系統看得到誰在排）。鎖放開時叫醒所有在等的讓它們搶，所以輪到誰不照先後。
# 排隊的訊息都印在 stderr，每 FOREMAN_QUEUE_TICK 秒（60）印一次前面是誰、排了多久、還有幾條在等。
# 握著的寫狀態檔 <鎖檔>.who（一行一欄 名=值：pid、dir、what、since、step、step_since），foreman 也讀寫同一份
# （crates/foreman/src/checks_queue.rs，兩邊欄位要一樣）。讀的人先核對 pid 真的握著，對不上就只印程序編號和資料夾。
#
# 握著位置卻沒在跑：握著 FOREMAN_QUEUE_IDLE_SEC 秒（600）以上，而且最近這段時間握著的程序往下整串加起來用不到
# FOREMAN_QUEUE_IDLE_CPU 秒（10）處理器，就印「異常：」。只顯示、不停掉：判錯時砍掉的是別條線正在跑的檢查。
# 整串裡有程序在等測試那把鎖（FOREMAN_TEST_LOCK，沒設是 /tmp/foreman-full-test.lock，跟 test-parallel.sh 同一套）時
# 改印「在等測試那把鎖」，不算異常。在等截圖那把鎖（FOREMAN_BROWSER_LOCK，沒設是 /tmp/foreman-browser.lock，跟 web-check.mjs
# 同一把）、在排號碼牌（FOREMAN_TICKETS，沒設是 /tmp/foreman-tickets，scripts/ticket.mjs 的 wait/ 裡有它）也一樣。
# 這幾個數字與鎖檔路徑在 checks_queue.rs 也有一份，tests/checks_queue.rs 比對兩邊一樣。
# 2026-12-31 量：只剩 `sleep 5` 迴圈的一分鐘用 0.02 秒處理器（10 分鐘約 0.2 秒）；正常跑的見下一行。
# 同一天量到正常跑的一次完整小檢查（排版、clippy、整套測試、網頁測試、瀏覽器）整串用約 3,270 秒處理器、跑 904 秒，
# 其中只有 clippy 的那 15 秒也遠超過門檻。
#
# FOREMAN_QUEUE_IDLE_SEC、FOREMAN_QUEUE_IDLE_CPU、FOREMAN_QUEUE_TICK、FOREMAN_QUEUE_MAX_WAIT 只給測試縮短用。

QUEUE_LOCK=$(realpath -m "${FOREMAN_CHECKS_LOCK:-/tmp/foreman-checks.lock}")
QUEUE_TEST_LOCK=$(realpath -m "${FOREMAN_TEST_LOCK:-/tmp/foreman-full-test.lock}")
QUEUE_BROWSER_LOCK=$(realpath -m "${FOREMAN_BROWSER_LOCK:-/tmp/foreman-browser.lock}")
QUEUE_TICKETS=${FOREMAN_TICKETS:-/tmp/foreman-tickets}
QUEUE_IDLE_SEC=${FOREMAN_QUEUE_IDLE_SEC:-600}
QUEUE_IDLE_CPU=${FOREMAN_QUEUE_IDLE_CPU:-10}
# 每分鐘印一次：夠看出有沒有在動，排一小時也只印 60 行。嫌吵再拉長。
QUEUE_TICK=${FOREMAN_QUEUE_TICK:-60}
# 排滿 4 小時還沒輪到就停（結束碼 75）：4 小時與 75 沿用 2026-12-31 定的手動包法（flock -E 75 -w 14400）。
# 最慢的一次完整小檢查約 40 分鐘，4 小時是前面排了好幾條還等得到；常常排滿才輪到時先查為什麼一直有人握著。
QUEUE_MAX_WAIT=${FOREMAN_QUEUE_MAX_WAIT:-14400}
QUEUE_FD=""     # 自己拿的鎖檔代號
QUEUE_IN=""     # 1：排到了（自己拿的，或外面已經握著）
QUEUE_WAITER="" # 在等的那支 flock
QUEUE_SEEN=()   # 異常判斷用：每圈記一筆「幾秒 處理器時間」，握著的換人就清掉
QUEUE_WHO=""    # 上面那些紀錄是記哪一支握著的

# 程序 $1 有沒有握著鎖。只看「檔開著、而且系統記它拿到了」，還在排隊的不算；不看程式叫什麼名字。
queue_holds() {
  local fd
  [ -n "${1:-}" ] || return 1
  for fd in "/proc/$1/fd/"*; do
    if [ "$fd" -ef "$QUEUE_LOCK" ] && grep -qs '^lock:' "/proc/$1/fdinfo/${fd##*/}"; then return 0; fi
  done
  return 1
}
queue_parent() { awk '/^PPid:/ { print $2 }' "/proc/$1/status" 2> /dev/null || true; }

# 外面已經握著（見檔頭 (a)(b)）。
queue_held_outside() {
  local p=$BASHPID by=${FOREMAN_CHECKS_HELD_BY:-}
  while [ "${p:-0}" -gt 1 ]; do
    if queue_holds "$p"; then return 0; fi
    p=$(queue_parent "$p")
  done
  [[ "$by" =~ ^[0-9]+$ ]] && queue_holds "$by"
}

# 狀態檔裡的一欄。
queue_field() { sed -n "s/^$1=//p" "$QUEUE_LOCK.who" 2> /dev/null | head -n 1; }

# 寫整份狀態檔：先寫暫存檔再換上去，讀的人不會讀到寫一半的。寫不成不算錯，排隊的人只是少看到幾個字。
queue_write() {
  local tmp v vals=()
  # 一欄一行：值裡的換行換成空白（跟 checks_queue.rs 的 write_state 一樣），不然會多出一欄。
  for v in "$@"; do vals+=("${v//$'\n'/ }"); done
  set -- "${vals[@]}"
  tmp=$(mktemp "$QUEUE_LOCK.who.XXXXXX" 2> /dev/null) || return 0
  if printf 'pid=%s\ndir=%s\nwhat=%s\nsince=%s\nstep=%s\nstep_since=%s\n' "$@" > "$tmp"; then
    mv -f "$tmp" "$QUEUE_LOCK.who" 2> /dev/null || rm -f "$tmp"
  else
    rm -f "$tmp"
  fi
}

# 真正握著的程序：狀態檔寫的那支還握著就是它；不然掃一遍，取最上面那支（它的上一層沒握著）。沒人握著印空的。
queue_holder() {
  local pid fd
  pid=$(queue_field pid)
  if [[ "$pid" =~ ^[0-9]+$ ]] && queue_holds "$pid" && ! queue_holds "$(queue_parent "$pid")"; then
    echo "$pid"
    return
  fi
  # 只看開著這個檔的，不用每一支程序的每一個代號都比一次。
  while IFS= read -r fd; do
    pid=${fd#/proc/}
    pid=${pid%%/*}
    if queue_holds "$pid" && ! queue_holds "$(queue_parent "$pid")"; then
      echo "$pid"
      return
    fi
  done < <(find /proc/[0-9]*/fd -maxdepth 1 -lname "$(printf '%s' "$QUEUE_LOCK" | sed 's/[][*?\\]/\\&/g')" 2> /dev/null)
}

# 一行說明握著的那支：狀態檔對得上就寫它是什麼、在哪、幾點開始、在哪一步；對不上只寫程序編號與資料夾。
queue_describe() {
  local -
  set +eu
  local pid=$1 line dir step since
  if [ -z "$pid" ]; then
    echo "看不出是哪一支（可能剛放開）"
    return
  fi
  if [ "$(queue_field pid)" = "$pid" ]; then
    line="$(queue_field what)（$(queue_field dir)）"
    since=$(queue_field since)
    if [[ "$since" =~ ^[0-9]+$ ]]; then line+="，$(date -d "@$since" +%H:%M) 開始"; fi
    step=$(queue_field step)
    if [ -n "$step" ]; then line+="，現在在「$step」"; fi
  else
    dir=$(readlink "/proc/$pid/cwd" 2> /dev/null)
    line="程序 $pid（${dir:-看不到資料夾}）"
  fi
  echo "$line"
}

# 幾秒寫成給人看的。
queue_span() {
  local s=$1
  if [ "$s" -ge 3600 ] && [ $((s % 3600)) -eq 0 ]; then
    echo "$((s / 3600)) 小時"
  elif [ "$s" -ge 60 ]; then
    echo "$((s / 60)) 分鐘"
  else
    echo "$s 秒"
  fi
}

# 握著的那支往下整串：第一行是加起來的處理器時間（時脈數，/proc/<pid>/stat 第 14–17 欄），接著 `pid <編號>`
# 一行一支，`leaf <編號>` 是最底下的（底下沒有別的程序）。讀不到的程序（剛結束）跳過。
queue_tree() {
  cat /proc/[0-9]*/stat 2> /dev/null | awk -v root="$1" '
    {
      # 第二欄是程式名，裡面可能有空白與括號：從最後一個「) 」之後才照空白切。
      if (!match($0, /.*\) /)) next
      n = split(substr($0, RSTART + RLENGTH), f, " ")
      if (n < 15) next
      pid = $1
      parent[pid] = f[2]
      ticks[pid] = f[12] + f[13] + f[14] + f[15]
      kids[f[2]] = kids[f[2]] " " pid
    }
    END {
      if (!(root in parent)) exit
      todo[1] = root; head = 1; tail = 1; sum = 0
      while (head <= tail) {
        p = todo[head++]
        sum += ticks[p]
        print "pid " p
        if (kids[p] == "") { print "leaf " p; continue }
        m = split(kids[p], ks, " ")
        for (i = 1; i <= m; i++) todo[++tail] = ks[i]
      }
      print "ticks " sum
    }'
}

# 在等 $1 那個檔的鎖的程序編號，一行一支（/proc/locks 的「->」那幾行，同一個 inode）。
queue_waiters() {
  local ino
  ino=$(stat -c %i "$1" 2> /dev/null) || return 0
  awk -v ino="$ino" '$2 == "->" && $7 ~ (":" ino "$") { print $6 }' /proc/locks 2> /dev/null
}

# 在排號碼牌的程序編號，一行一支（$QUEUE_TICKETS/wait/<毫秒>-<程序編號>-<起始時間>，那支還在、起始時間對得上才算）。
queue_ticket_waiters() {
  local f name pid
  for f in "$QUEUE_TICKETS"/wait/*; do
    name=${f##*/}
    [[ "$name" =~ ^[0-9]+-([0-9]+)-([0-9]+)$ ]] || continue
    pid=${BASH_REMATCH[1]}
    if [ "$(sed 's/.*) //' "/proc/$pid/stat" 2> /dev/null | cut -d ' ' -f 20)" = "${BASH_REMATCH[2]}" ]; then echo "$pid"; fi
  done
}

# 每圈印一次：前面是誰、還有幾條在等；握著太久又沒在跑時加印「異常：」。$1 是排了幾秒。
queue_look() {
  # 只是印給人看：這裡出錯（程序剛好結束、讀不到）不能讓整支停下。
  local -
  set +eu
  local waited=$1 pid now line ticks tick=0 then="" t c held since leaves="" nleaves=0 waiting="" others kind=""
  pid=$(queue_holder)
  now=$(date +%s)
  if [ "$pid" != "$QUEUE_WHO" ]; then
    QUEUE_SEEN=()
    QUEUE_WHO=$pid
  fi
  line="  在跑的：$(queue_describe "$pid")"
  if [ "$waited" -gt 0 ]; then line="  排了 $(queue_span "$waited")；${line#  }"; fi
  echo "$line" >&2
  others=$(queue_waiters "$QUEUE_LOCK" | wc -l)
  if [ "$others" -gt 0 ]; then echo "  另外還有 $others 條在這台等，輪到誰不照先後（foreman 的工作在首頁另外排）" >&2; fi
  [ -n "$pid" ] || return 0
  # 整串用了多少處理器、最底下是哪幾支、有沒有在等測試那把鎖、截圖那把鎖、號碼牌（waiting 記在等哪一種，先對到的算）。
  local tree tested browsing queued
  tree=$(queue_tree "$pid")
  ticks=$(sed -n 's/^ticks //p' <<< "$tree")
  [ -n "$ticks" ] || return 0
  tested=$(queue_waiters "$QUEUE_TEST_LOCK")
  browsing=$(queue_waiters "$QUEUE_BROWSER_LOCK")
  queued=$(queue_ticket_waiters)
  while read -r kind t; do
    case "$kind" in
      pid)
        if [ -n "$tested" ] && grep -qxF "$t" <<< "$tested"; then waiting=${waiting:-tests}; fi
        if [ -n "$browsing" ] && grep -qxF "$t" <<< "$browsing"; then waiting=${waiting:-browser}; fi
        if [ -n "$queued" ] && grep -qxF "$t" <<< "$queued"; then waiting=${waiting:-ticket}; fi
        ;;
      leaf)
        if [ "$nleaves" -lt 3 ]; then
          c=$(tr '\0' ' ' 2> /dev/null < "/proc/$t/cmdline")
          # 剛結束、還沒被收掉的那支（迴圈裡每秒一支的 sleep 常碰到）指令讀出來是空的，程式名還在：改寫程式名。
          [ -n "${c% }" ] || c=$(cat "/proc/$t/comm" 2> /dev/null)
          if [ -n "${c% }" ]; then
            leaves+="${leaves:+、}${c% }"
            nleaves=$((nleaves + 1))
          fi
        fi
        ;;
    esac
  done <<< "$tree"
  QUEUE_SEEN+=("$now $ticks")
  # 拿「門檻那麼久以前」最近的那一筆比；還沒記滿那麼久就不判。
  for c in "${QUEUE_SEEN[@]}"; do
    t=${c% *}
    if [ $((now - t)) -ge "$QUEUE_IDLE_SEC" ]; then then=${c#* }; fi
  done
  [ -n "$then" ] || return 0
  case "$waiting" in
    tests) echo "  在跑的那條在等測試那把鎖（大檢查在跑測試），不算卡住" >&2; return 0 ;;
    browser) echo "  在跑的那條在等截圖那把鎖（別人在截圖），不算卡住" >&2; return 0 ;;
    ticket) echo "  在跑的那條在排號碼牌（這台的重活排滿了），不算卡住" >&2; return 0 ;;
  esac
  tick=$(getconf CLK_TCK 2> /dev/null || echo 100)
  [ $((ticks - then)) -lt $((QUEUE_IDLE_CPU * tick)) ] || return 0
  since=$(queue_field since)
  if [ "$(queue_field pid)" = "$pid" ] && [[ "$since" =~ ^[0-9]+$ ]]; then held=$((now - since)); else held=$(queue_age "$pid"); fi
  echo "異常：在跑的那條（程序 $pid，$(queue_what "$pid")）握著位置 $(queue_span "$held")，這 $(queue_span "$QUEUE_IDLE_SEC")底下幾乎沒用處理器，只剩：${leaves:-看不到}" >&2
  echo "  可能卡住了。看它在做什麼：ps -o pid,etime,args --ppid $pid；確定卡住再停掉它：kill $pid" >&2
}

# 握著的那支是什麼：狀態檔對得上寫 what，不然寫它的指令。
queue_what() {
  if [ "$(queue_field pid)" = "$1" ]; then queue_field what; else tr '\0' ' ' < "/proc/$1/cmdline" 2> /dev/null | cut -c 1-60; fi
}

# 程序 $1 起來多久了（秒）：沒有狀態檔時拿來當握了多久。
queue_age() {
  local start up tick
  start=$(awk '{ if (match($0, /.*\) /)) { split(substr($0, RSTART + RLENGTH), f, " "); print f[20] } }' "/proc/$1/stat" 2> /dev/null)
  up=$(cut -d ' ' -f 1 /proc/uptime)
  tick=$(getconf CLK_TCK 2> /dev/null || echo 100)
  [ -n "$start" ] || { echo 0; return; }
  awk -v u="$up" -v s="$start" -v t="$tick" 'BEGIN { printf "%d", u - s / t }'
}

# 排隊時被叫停（外層的 timeout、Ctrl-C）：檢查還沒開始。
queue_stopped() {
  trap '' PIPE
  if [ -n "$QUEUE_WAITER" ]; then kill "$QUEUE_WAITER" 2> /dev/null || true; fi
  echo "排隊時被停掉，檢查沒有跑" >&2 || true
  exit "$1"
}

# 拿不到時在這裡等。回 0 是拿到了，75 是排滿上限。
queue_wait() {
  local start=$SECONDS rc saved left t
  saved=$(trap -p INT TERM HUP)
  trap 'queue_stopped 130' INT
  trap 'queue_stopped 143' TERM
  trap 'queue_stopped 129' HUP
  echo "排隊：這台一次只跑一條本機檢查，前面有一條在跑，輪到就開始" >&2
  queue_look 0
  while :; do
    left=$((QUEUE_MAX_WAIT - (SECONDS - start)))
    # 秒數只防卡死：前面那條一直不放，排滿上限就停下說是誰，不永遠等。
    if [ "$left" -le 0 ]; then
      echo "排了 $(queue_span "$QUEUE_MAX_WAIT")還沒輪到：前面是 $(queue_describe "$(queue_holder)")" >&2
      trap - INT TERM HUP
      eval "$saved"
      return 75
    fi
    t=$((left < QUEUE_TICK ? left : QUEUE_TICK))
    # 放背景再等：外層叫停時 `wait` 會馬上回來跑上面的 trap，不用等 flock 自己逾時。
    flock -w "$t" "$QUEUE_FD" &
    QUEUE_WAITER=$!
    rc=0
    wait "$QUEUE_WAITER" || rc=$?
    QUEUE_WAITER=""
    if [ "$rc" -eq 0 ]; then break; fi
    if [ "$rc" -ne 1 ]; then
      echo "排隊出錯（flock 結束碼 $rc），不排了，直接跑" >&2
      break
    fi
    queue_look $((SECONDS - start))
  done
  trap - INT TERM HUP
  eval "$saved"
  echo "排了 $(queue_span $((SECONDS - start)))，輪到這一條" >&2
}

queue_take() {
  local what=$1 rc=0
  if [ "${GITHUB_ACTIONS:-}" = true ]; then return 0; fi
  if queue_held_outside; then
    QUEUE_IN=1
    return 0
  fi
  if ! exec {QUEUE_FD}>> "$QUEUE_LOCK"; then
    echo "開不了排隊用的鎖檔 $QUEUE_LOCK，這次不排隊直接跑" >&2
    QUEUE_FD=""
    return 0
  fi
  if ! flock -n "$QUEUE_FD"; then
    queue_wait || rc=$?
    if [ "$rc" -ne 0 ]; then return "$rc"; fi
  fi
  QUEUE_IN=1
  export FOREMAN_CHECKS_HELD_BY=$BASHPID FOREMAN_CHECKS_LOCK=$QUEUE_LOCK
  queue_write "$BASHPID" "$PWD" "$what" "$(date +%s)" "" ""
}

# 每一步開始時改狀態檔的 step 兩欄。狀態檔是別人寫的（外面握著的那支）也照改，只要寫的那支真的握著。
queue_step() {
  local pid tmp
  [ "$QUEUE_IN" = 1 ] || return 0
  pid=$(queue_field pid)
  [[ "$pid" =~ ^[0-9]+$ ]] && queue_holds "$pid" || return 0
  tmp=$(mktemp "$QUEUE_LOCK.who.XXXXXX" 2> /dev/null) || return 0
  if awk -v s="$1" -v t="$(date +%s)" '!/^step(_since)?=/ { print } END { print "step=" s; print "step_since=" t }' "$QUEUE_LOCK.who" > "$tmp" 2> /dev/null; then
    mv -f "$tmp" "$QUEUE_LOCK.who" 2> /dev/null || rm -f "$tmp"
  else
    rm -f "$tmp"
  fi
}

queue_let_go() {
  local fd
  for fd in "/proc/$BASHPID/fd/"*; do
    if [ "$fd" -ef "$QUEUE_LOCK" ]; then eval "exec ${fd##*/}>&-"; fi
  done
}

# 直接跑（不是 source）：包一個指令。
if [ "${BASH_SOURCE[0]}" = "$0" ]; then
  set -uo pipefail
  if [ $# -eq 0 ]; then
    echo "用法：bash scripts/queue.sh <指令…>" >&2
    exit 2
  fi
  what="queue.sh $*"
  queue_take "${what:0:80}" || exit $?
  rc=0
  (
    queue_let_go
    exec "$@"
  ) || rc=$?
  exit "$rc"
fi
