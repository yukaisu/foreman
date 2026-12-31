#!/usr/bin/env bash
# 另起一個只給測試用的使用者層 systemd，在它底下跑一個指令，跑完把它與它開的程式全部收掉。
#
# bash scripts/own-systemd.sh <指令…>      例：bash scripts/own-systemd.sh cargo test --locked -p foreman --test all worker_kill::
#
# 為什麼要：foreman 跑專案的檢查時，會切斷跟這台電腦那個使用者層 systemd 的連線，免得測試把程式開到外面、收不回來。
# foreman 自己有很多測試要真的起背景服務。這裡起的那個放在自己這一組（cgroup）底下，它開的程式也都在這一組裡，仍然收得回來。
#
# 做不到的：系統不會再替它開的程式各自限記憶體、分處理器。要靠那個的測試列在 scripts/checks-leave.txt。
#   不能為了那幾支打開分組：自己這一組開了之後就不能再直接放程式，foreman 會搬不進來，重跑時停在「關不住」。
# 在哪裡叫得動：自己這一組是你的才行（foreman 起的單位、`systemd-run --user -p Delegate=memory` 起的）。
#   登入的終端機、一般的 AI 對話那一組是系統的，會是結束碼 3。
# 它開的服務看不到工作記號（FOREMAN_JOB、FOREMAN_RUN）：工作裡的 AI 跑測試時環境有這兩個，傳進去的話，
#   測試起的工人會被當成 AI 下的、一啟動就不收。直接在這支底下跑的指令照樣看得到。
# 只載入這裡寫的幾個單位，不載入你桌面的、也不載入你裝的服務；指令看得到的 XDG_RUNTIME_DIR 是暫存的。
#
# 結束碼：照那個指令的；沒帶指令 2；systemd 起不來 3，那時指令沒有跑。
#   指令自己也可能回 3，要分得出來就先設 OWN_SYSTEMD_FAILED=<檔>：起不來時才會有這個檔。這個變數不往指令裡傳。
set -uo pipefail

failed=${OWN_SYSTEMD_FAILED:-}
unset OWN_SYSTEMD_FAILED # 裡面再起一層而起不來時，不能寫到外層的記號
if [ $# -eq 0 ]; then
  echo "用法：bash scripts/own-systemd.sh <指令…>" >&2
  exit 2
fi

box=""  # 私用的那個與它開的程式待的那一組
home="" # 它的暫存資料夾
group="" # 正在跑的指令

# 整組一次強制結束，不請它自己收：試過送 TERM，它開的程式會留下來。
# 最多等 10 秒收光：平常幾十毫秒，占很多記憶體的程式要久一點。看到下面那句「收不掉」、之後又自己不見了，再調長。
clean() {
  trap '' HUP INT TERM PIPE
  if [ -n "$box" ]; then
    echo 1 > "$box/cgroup.kill"
    for _ in $(seq 200); do
      if grep -qx 'populated 0' "$box/cgroup.events"; then break; fi
      sleep 0.05
    done
    find "$box" -depth -type d -exec rmdir {} \; 2> /dev/null
    if [ -e "$box" ]; then echo "私用 systemd 那一組收不掉：$box" >&2 || true; fi
  fi
  if [ -n "$home" ]; then rm -rf "$home"; fi
}
trap clean EXIT

# 同 scripts/checks.sh 的 together 與 stopped：指令自己一組，這支被叫停時整組一起停。
stopped() {
  trap '' PIPE
  if [ -n "$group" ]; then kill -TERM -- "-$group" 2> /dev/null || true; fi
  exit "$1"
}
trap 'stopped 129' HUP
trap 'stopped 130' INT
trap 'stopped 143' TERM

cannot() {
  if [ -n "$failed" ]; then echo "$1" > "$failed"; fi
  echo "私用 systemd 起不來，指令沒有跑：$1" >&2
  if [ -s "$home/log" ]; then tail -n 5 "$home/log" >&2; fi
  exit 3
}

# 名字每次不同：這支底下的測試會再起一層，固定的名字會收到外層的。
here=/sys/fs/cgroup$(sed -n 's/^0:://p' /proc/self/cgroup)
box=$(mktemp -d "$here/own-systemd.XXXXXX" 2> /dev/null) || { box=""; cannot "在 $here 底下開不了子資料夾"; }
# 開頭與程序編號照測試暫存資料夾的取法（crates/foreman/tests/scratch/mod.rs）：這支被強制結束、來不及刪時，
# 之後跑測試會順便清掉。放記憶體是因為裡面的通訊檔路徑有長度上限，放深的資料夾會超過。
home=$(mktemp -d "/dev/shm/foreman-service-$$-own.XXXXXX") || { home=""; cannot "開不了暫存資料夾"; }
units=$home/config/units
mkdir -m 700 "$home/run"
mkdir -p "$units" "$home/config/systemd/user"

unit() { printf '%s\n' '[Unit]' 'DefaultDependencies=no' "${@:2}" > "$units/$1"; }
unit basic.target
unit shutdown.target
unit own.target 'Wants=dbus.socket dbus.service'
unit dbus.socket '[Socket]' 'ListenStream=%t/bus'
# 要由這個 systemd 自己帶起：另外起一個 D-Bus 的話，`systemd-run --wait` 會失敗。
unit dbus.service 'Requires=dbus.socket' '[Service]' 'Type=notify' 'Slice=session.slice' \
  'ExecStart=/usr/bin/dbus-daemon --session --address=systemd: --nofork --nopidfile --systemd-activation'

export XDG_RUNTIME_DIR=$home/run
unset DBUS_SESSION_BUS_ADDRESS
(
  echo "$BASHPID" > "$box/cgroup.procs" || exit 1
  # XDG_CONFIG_HOME：不讀你的 systemd 設定。單位只從暫存的四個位置找。
  exec env -u SYSTEMD_EXEC_PID -u NOTIFY_SOCKET -u INVOCATION_ID -u MANAGERPID \
    -u FOREMAN_JOB -u FOREMAN_RUN \
    XDG_CONFIG_HOME="$home/config" \
    SYSTEMD_UNIT_PATH="$home/run/systemd/transient:$home/run/systemd/user:$home/config/systemd/user:$units" \
    /usr/lib/systemd/systemd --user --unit=own.target
) > "$home/log" 2>&1 < /dev/null &
manager=$!
disown "$manager" # 收掉時 bash 才不會多印一段「Killed」，占掉給 AI 看的最後幾行

# 最多等 10 秒起來：平常 0.2 秒。機器忙時看到「還問不到」、單獨再跑就好，再調長。
up=no
until=$((SECONDS + 10))
while [ "$SECONDS" -lt "$until" ] && [ -e "/proc/$manager" ]; do
  if systemctl --user is-active --quiet dbus.service 2> /dev/null; then up=yes; break; fi
  sleep 0.1
done
[ "$up" = yes ] || cannot "等了 $((SECONDS - until + 10)) 秒還問不到"

set -m
"$@" &
group=$!
set +m
rc=0
wait "$group" || rc=$?
group=""
exit "$rc"
