#!/usr/bin/env bash
# 跑整套 Rust 測試，好幾個測試檔同時跑。CI 用這支；本機用 cargo test 也跑得到同一批，只是全部擠在同一個程序、比較慢。
# 為什麼同時跑：測試大多在等（等服務起來、等被砍的程式被叫回來），核心沒用滿。
# 同時幾個看這台有幾顆核心（下面 jobs）。2026-12-24 在開發機量：綁 2 核時 4 個要 304 秒、8 個 223 秒；
# 綁 16 核、16 個要 96 秒，剩下的時間大半在等最久的那個測試檔，再多也快不了。
# 同一天在 GitHub 的 4 核機器，每台依序比：4 個 242 秒、8 個 202 秒、16 個 200 秒但有一個檔被擠到逾時；
# 另三台比 8 個與 6 個，平均 232 與 236 秒。8 個在慢的機器上紅過一次（guard_control 有時間上限），所以 4 核用 6 個。
# 要調高：先在同一台機器依序比過各花幾秒（GitHub 的機器有快有慢，分開跑比不出來）；調高前限 2 核連跑 20 次要全綠。
# 哪個測試檔同時跑才會紅、一時修不好，改成最後單獨跑，見下面 alone。
# crates/foreman 的測試檔編成一支 all（見 crates/foreman/tests/all/main.rs）：這裡照檔名拆回來，一個檔起一個程序，
# 只跑那個檔的測試，所以測試檔之間照樣互不影響。拆出來的檔跟 tests/*.rs 對不上、某一檔回報的支數不對，都算紅。
# 每個測試檔裡面怎麼跑照 cargo test 原樣（工作資料夾是所屬 crate 的資料夾，帶 CARGO_MANIFEST_DIR 與 CARGO）。
# 每個測試檔的輸出先寫進檔案，不過的最後整段印出來，前面先列最慢的十個測試檔（有 GITHUB_STEP_SUMMARY 時也寫進摘要頁）；
# 開始時先印一行「起」，整個工作卡到被 CI 停掉時，有「起」、沒有「過／不過」的那幾個就是卡住的。
#
# bash scripts/test-parallel.sh                         編好全部測試再跑，含文件裡的範例測試
# bash scripts/test-parallel.sh --list 檔 [--expect M]   不編，照檔裡的清單跑（給它自己的測試用）
#   清單每行四欄、用 tab 分開：執行檔、所屬 crate 資料夾、顯示名、target 名。帶 --expect 時拿 M 跟清單行數對。
#   target 名是 all 的那行照樣會拆。
# 兩種跑法都能再帶其中一個（scripts/checks.sh 用），檔裡一行一個顯示名（foreman/store_open）；名字不認得就結束碼 2：
#   --skip 檔   這幾個不跑，總結多寫「N 個留給大檢查」。空的檔等於全跑。
#   --only 檔   只跑這幾個，文件裡的範例測試也不跑。空的檔結束碼 2，不當成過。
# 分好幾台跑時（checks.sh 的 --part）再帶這兩個。編的還是全部：每台都跑得到「直接執行別的執行檔」的測試。不能跟 --only 一起。
#   --elsewhere 檔   這幾個別的地方會跑，這裡不跑，總結多寫「N 個別處跑」。寫法同 --skip，兩個可以一起帶。
#   --no-doc         文件裡的範例測試不跑（只有第一台跑）。
# 都能再帶 --leave 檔：這幾支測試不跑（scripts/checks-leave.txt），一行一支「foreman/<測試檔>::<測試名>」，# 開頭是註解。
#   只能寫編進 all 的測試檔裡的；名字不認得、或一個檔全部被拿掉，結束碼 2。這次沒要跑的檔（--only 沒點到）寫了沒關係。
# 有測試檔不過時，名字寫進 target/checks/red-tests.txt（一行一個，跑完才一次換上去，開跑先刪舊的）；
# 另外有說不出是哪個檔的紅（文件範例、筆數對不上、起測試的那層出錯）時多一行 *。編譯不過、測試檔數對不上時不會有這份檔。
# 跑到最後（不管過不過）會把這次跑了幾個測試檔寫進 target/checks/ran.txt，一樣開跑先刪舊的。
# FOREMAN_TEST_JOBS=N   同時跑幾個，蓋過照核心數算的（1 到 999）。
# FOREMAN_TEST_FILE_MAX=秒   一個測試檔最多跑多久，到了整串停掉、算不過。預設 300：平常最久的約 80 秒。
#   哪個檔單獨跑也要超過 3 分鐘、又拆不開時再調長；只是機器忙才到，先查為什麼忙。
#   為什麼要：有一支永遠不結束時，這套會一直拿著整台電腦共用的鎖，別人全部卡住。等鎖的時間不算。
#   照父子關係找要停哪些；測試自己脫離出去的（背景服務）停不到，跟平常測試沒收乾淨時一樣。
# 結束碼：全過 0；測試檔數對不上、有不過、沒回報或跑了不只一次 1；參數錯 2；編譯不過照 cargo 的結束碼。
#
# 一台電腦一次只跑一套，自己排隊：編完、要開始跑時才拿鎖檔 /tmp/foreman-full-test.lock（FOREMAN_TEST_LOCK 可以換），
# 拿不到就等前面那套跑完。外面已經拿著同一把鎖（`flock 鎖檔 bash 這支`、`exec 9>鎖檔; flock 9` 都算）就不再拿，不然會等自己。
#   - 外面拿著鎖、底下同時起兩套時，兩套都不排：拿鎖的人自己要一套一套起。
#   - 認「外面拿著」是從自己往上一層一層找，所以用 `systemd-run --user` 起這支時看不到外面拿的鎖，不支援那樣包。
#   - `--list` 平常不排隊（給它自己的測試用），有設 FOREMAN_TEST_LOCK 時才排。
#   - 編譯不排隊：這套跑到一半時在同一個資料夾改程式重編，前後會跑到兩版程式。等跑完再改。
# 這把鎖之外還有號碼牌（scripts/ticket.mjs，這台同時最多幾件重活）：一開頭、編譯之前就拿。先後一律是號碼牌 → 這把鎖：
#   拿著這把鎖的一定已經有牌，不會回頭等牌，兩邊不互等。
set -euo pipefail

red="$(realpath "$(dirname "$0")/..")/target/checks/red-tests.txt"
ran_file=${red%/*}/ran.txt
usage() {
  rm -f "$red" "$ran_file"
  echo "$1" >&2
  echo "用法：bash scripts/test-parallel.sh [--list 檔 [--expect 數字]] [--skip 檔 | --only 檔] [--elsewhere 檔] [--no-doc] [--leave 檔]" >&2
  exit 2
}
list_file=""
expect=""
skip_file=""
only_file=""
leave_file=""
elsewhere_file=""
want_doc=yes
while [ $# -gt 0 ]; do
  case "$1" in
    --list)
      [ $# -ge 2 ] || usage "--list 後面要接清單檔"
      [ -f "$2" ] || usage "找不到清單檔：$2"
      list_file=$(realpath "$2")
      shift 2
      ;;
    --expect)
      [ $# -ge 2 ] || usage "--expect 後面要接數字"
      [[ "$2" =~ ^[0-9]+$ ]] || usage "--expect 後面要接數字，收到：$2"
      expect=$2
      shift 2
      ;;
    --no-doc) want_doc=no; shift ;;
    --skip | --only | --leave | --elsewhere)
      [ $# -ge 2 ] || usage "$1 後面要接名單檔"
      [ -f "$2" ] || usage "找不到名單檔：$2"
      case "$1" in
        --skip) skip_file=$(realpath "$2") ;;
        --only) only_file=$(realpath "$2") ;;
        --leave) leave_file=$(realpath "$2") ;;
        --elsewhere) elsewhere_file=$(realpath "$2") ;;
      esac
      shift 2
      ;;
    *) usage "不認得的參數：$1" ;;
  esac
done
if [ -n "$expect" ] && [ -z "$list_file" ]; then
  usage "--expect 只能跟 --list 一起用"
fi
if [ -n "$skip_file" ] && [ -n "$only_file" ]; then usage "--skip 與 --only 只能擇一"; fi
if [ -n "$only_file" ] && { [ -n "$elsewhere_file" ] || [ "$want_doc" = no ]; }; then usage "--elsewhere、--no-doc 不能跟 --only 一起用"; fi
if [ -n "$only_file" ] && ! grep -q . "$only_file"; then usage "--only 的名單是空的：$only_file"; fi
named=""
if [ -n "$skip_file$only_file" ]; then named=$(grep . "${skip_file:-$only_file}" || true); fi
other=0
if [ -n "$elsewhere_file" ]; then
  # 兩份名單都寫了的算留給大檢查：別處也不跑它。
  away=$(grep . "$elsewhere_file" | sort -u | grep -vxF -f <(printf '%s\n' "$named" | grep .) || true)
  if [ -n "$away" ]; then
    other=$(printf '%s\n' "$away" | wc -l)
    named+="${named:+$'\n'}$away"
  fi
fi
if grep -qx '\*' <<< "$named"; then usage "上次有說不出是哪個檔的紅（名單裡的 *），要整套重跑"; fi
# 刪上一次的紅名單：這次停在參數、編譯或哪裡，都不會被當成這次紅的。名單先讀進來才刪，拿紅名單當 --only 也行。
rm -f "$red" "$ran_file"

# 鎖檔寫相對路徑時照叫的人所在的資料夾算，所以在換資料夾之前先換成完整路徑。
TEST_PARALLEL_LOCK=$(realpath -m "${FOREMAN_TEST_LOCK:-/tmp/foreman-full-test.lock}")
export TEST_PARALLEL_LOCK
cd "$(dirname "$0")/.."
# 測試檔直接執行、不經 cargo，吃不到 .cargo/config.toml 的 [env]：補同一個預設值（開發版當成你本人下的指令，見那份檔）。
export FOREMAN_TEST_AS="${FOREMAN_TEST_AS:-person}"
# 號碼牌（scripts/ticket.mjs，這台同時最多幾件重活）：開頭就拿，編譯與跑測試都算在這一張裡；外層（checks.sh）已經有就不再拿。
# 先等整套測試那把鎖空了才排牌（--wait-free），不拿著牌空等前面那套。排滿或出錯照跑，並叫裡面的編譯別再排。
# `--list` 跟整套測試鎖一樣：有設 FOREMAN_TEST_LOCK 才拿。
if { [ -z "$list_file" ] || [ -n "${FOREMAN_TEST_LOCK:-}" ]; } && [ -f scripts/ticket.mjs ] && command -v node > /dev/null 2>&1; then
  # 結束碼：0 這次拿到、3 不用拿（外層已經有這類，環境照舊）、其他是排滿或出錯。
  node scripts/ticket.mjs take --for "$$" --what test-parallel.sh --wait-free "$TEST_PARALLEL_LOCK" && ticket_rc=0 || ticket_rc=$?
  case $ticket_rc in
    0) export FOREMAN_TICKET_HELD_BY=$$ ;;
    3) ;;
    *) export FOREMAN_TICKET_SKIP=1 ;;
  esac
fi
# 2、3 核跑 8 個，4 到 7 核跑 6 個，8 核以上跑 16 個，怎麼量的見檔頭。
cores=$(nproc)
if [ "$cores" -lt 4 ]; then jobs=8; elif [ "$cores" -lt 8 ]; then jobs=6; else jobs=16; fi
jobs=${FOREMAN_TEST_JOBS:-$jobs}
# 0 會讓 xargs 不限數量，所以不收。數字一個一個列：寫成範圍的話，有些語系會連全形數字都收。
[[ "$jobs" =~ ^[123456789][0123456789]{0,2}$ ]] || usage "FOREMAN_TEST_JOBS 要是 1 到 999 的整數，收到：$jobs"
TEST_PARALLEL_FILE_MAX=${FOREMAN_TEST_FILE_MAX:-300}
[[ "$TEST_PARALLEL_FILE_MAX" =~ ^[123456789][0123456789]{0,4}$ ]] || usage "FOREMAN_TEST_FILE_MAX 要是 1 到 99999 的整數（秒），收到：$TEST_PARALLEL_FILE_MAX"
export TEST_PARALLEL_FILE_MAX
# 最慢的幾個先起，整套比較快結束；跟 target 名完全相等才算。只影響快慢。
# stuck_hundred 單獨跑只要 16 秒，但吃 CPU，在 GitHub 上跟別人一起跑要 30～75 秒；太晚起的話最後只剩它在跑。
# claude_check 真的等滿一次 60 秒，所以也排前面。
# redteam_run 在 GitHub 上最久（同時 8 個時 100 秒），照字母排要到第 101 秒才起，最後 24 秒只剩它在跑；store_open、web_press_table 也是排在後面的久的。
first=(stuck_hundred redteam_run claude_check stage_four_walk run_and_worker_kill swap_kill store_open web_press_table cli_run_claude check_alongside service_install claude_versions worker_kill)
# 等其他都跑完才一個一個單獨跑；名字也在 first 裡時以這裡為準。單獨跑還是紅，是它本身的問題，另外查，不要調這支腳本。
# guard_control 量「判一行很長的指令不能超過 20 秒」，很吃 CPU：在 GitHub 上同時 8 個、機器慢時被擠到 20.6 秒，自己跑只要幾秒。
# worker_systemd 看叫停的工人有沒有準時消失：foreman 跑檢查時，私用的 systemd（own-systemd.sh）跟同時在跑的測試搶同一份 CPU，
# 收一個工人從幾十毫秒變成好幾秒（限五顆核心、旁邊 14 支，交替各 10 輪：一起跑紅 5 輪，排最後都過；連著 3 輪沒紅也碰過，不代表好了）。單獨跑約 11 秒。
# 它以前也放過，那時紅的是另一個原因（問系統時偶爾回連不上），修好（#115）後拿掉（#128）；檢查改用私用的 systemd（#546）後變成最常紅的，再放回來。
# run_kill 隨機砍控制程式 60 次，至少要有 30 次砍之前有往前走：一輪被拖慢，就還沒往前走先被砍了。GitHub 分 4 台跑（#590）之後，
# 它固定跟同一批最久的一起起，從 36～68 秒變成 84～140 秒，5 輪紅 3 輪。限兩顆核心跑同一份：一起跑 88 秒，單獨跑 24 秒，那一份總共多 35 秒。
# 以前也放過 run_restart（鎖被剛起的子程式短暫帶走），測試改好了就拿掉了。哪個檔同時跑才會紅、又一時修不好，再放進來。
alone=(guard_control worker_systemd run_kill)

# 程序 $1 有沒有拿著鎖。只看「檔開著、而且系統記它拿到了」，還在排隊的不算；不看程式叫什麼名字，哪種寫法拿的都認得。
holds_lock() {
  local fd
  for fd in "/proc/$1/fd/"*; do
    if [ "$fd" -ef "$TEST_PARALLEL_LOCK" ] && grep -qs '^lock:' "/proc/$1/fdinfo/${fd##*/}"; then return 0; fi
  done
  return 1
}
parent_of() { awk '/^PPid:/ { print $2 }' "/proc/$1/status" 2> /dev/null || true; }
# 從這支自己開始往上找：`bash -c '…; flock 9; bash 這支'` 的最後一個指令會直接換成這支，拿鎖的就是自己。
held_outside() {
  local p=$$
  while [ "${p:-0}" -gt 1 ]; do
    if holds_lock "$p"; then return 0; fi
    p=$(parent_of "$p")
  done
  return 1
}
wait_for_turn() {
  if held_outside; then return 0; fi
  local fd p who="" since
  exec {fd}>> "$TEST_PARALLEL_LOCK" # 沒有這個檔時（GitHub 的機器每次都是新的）順便建好
  if flock -n "$fd"; then return 0; fi
  # 前面那套起的子程序也開著鎖檔，要印的是最上面那個（它的上一層沒拿著）。
  for p in /proc/[0-9]*; do
    p=${p#/proc/}
    if holds_lock "$p" && ! holds_lock "$(parent_of "$p")"; then who="（程序 $p）"; break; fi
  done
  echo "前面還有一套在跑$who，等它"
  since=$(date +%s)
  flock "$fd"
  echo "等了 $(($(date +%s) - since)) 秒，輪到這套"
}

run=$(mktemp -d)
trap 'rm -rf "$run"' EXIT
if [ -n "$list_file" ]; then
  logs="$run/logs"
  list=$(grep -v '^$' "$list_file" || true)
  want=$expect
else
  logs="$PWD/target/test-logs"
  # 先收進變數：編譯失敗時整支在這裡停，不會帶著空清單往下跑。
  built=$(cargo test --workspace --locked --no-run --message-format=json-render-diagnostics)
  list=$(printf '%s\n' "$built" | jq -r '
    select(.reason == "compiler-artifact" and .profile.test and .executable != null)
    | (.manifest_path | rtrimstr("/Cargo.toml")) as $dir
    | (if (.target.kind[0] == "lib" or .target.kind[0] == "bin") then .target.kind[0] else .target.name end) as $short
    | "\(.executable)\t\($dir)\t\($dir | split("/") | last)/\($short)\t\(.target.name)"')
  # 另外照各套件的設定數一次，對得上才算一項都沒少。哪天有 target 設了 required-features 沒開，
  # 兩邊會對不上：那時是紅不是假綠，照印出來的數字找是哪個 target。
  meta=$(cargo metadata --no-deps --format-version 1 --locked)
  want=$(printf '%s\n' "$meta" |
    jq '[.packages[].targets[] | select(.test and (.kind[0] | IN("lib","bin","test","bench","proc-macro")))] | length')
fi
if [ -z "$list" ]; then
  echo "沒有測試執行檔" >&2
  exit 1
fi
total=$(printf '%s\n' "$list" | wc -l)
if [ -n "$want" ]; then
  echo "cargo 列出 $total 個測試檔（另外照套件設定數到 $want 個）"
  if [ "$total" -ne "$want" ]; then
    echo "測試檔數對不上：cargo 列出 $total 個，照設定應該有 $want 個" >&2
    exit 1
  fi
else
  echo "清單上有 $total 個測試檔"
fi

# 拆 all：列出它全部的測試，照第一段（原本的檔名）分組，一組一行，第五欄是那組測試名的清單檔。
# 用完整名字挑、不用開頭比對：worker_kill:: 也會比中 run_and_worker_kill::。
split=""
while IFS=$'\t' read -r exe dir show name; do
  if [ "$name" != all ]; then
    split+="$exe"$'\t'"$dir"$'\t'"$show"$'\t'"$name"$'\n'
    continue
  fi
  names="$run/names/${show//\//__}"
  mkdir -p "$names"
  tests=$("$exe" --list --format terse < /dev/null)
  printf '%s\n' "$tests" | sed -n 's/: test$//p' | awk -F'::' -v d="$names" '{ print > (d "/" $1) }'
  # 測試檔有沒有漏：tests/ 底下每個檔，不是在這一支裡，就是自己一支。漏掉的檔不會編、不會跑，也不會有別人發現。
  files=$(find "$dir/tests" -maxdepth 1 -name '*.rs' -printf '%f\n' | sed 's/\.rs$//' | sort)
  own=$(printf '%s\n' "$list" | awk -F'\t' -v d="$dir" '$2 == d && $4 != "all" { print $4 }' | grep -xF -f <(printf '%s\n' "$files") || true)
  have=$({ ls "$names"; printf '%s\n' "$own"; } | { grep -v '^$' || true; } | sort)
  if [ "$files" != "$have" ]; then
    echo "測試檔數對不上：$dir/tests 有 $(printf '%s\n' "$files" | wc -l) 個檔，跑得到的有 $(printf '%s\n' "$have" | grep -c . || true) 個" >&2
    diff <(printf '%s\n' "$files") <(printf '%s\n' "$have" | { grep . || true; }) |
      sed -n 's/^< \(.*\)/  跑不到：\1（在 tests\/all\/main.rs 登記了嗎？）/p; s/^> \(.*\)/  沒有這個檔，或同一個檔算了兩次：\1/p' >&2 || true
    exit 1
  fi
  for f in "$names"/*; do
    split+="$exe"$'\t'"$dir"$'\t'"${show%/*}/${f##*/}"$'\t'"${f##*/}"$'\t'"$f"$'\n'
  done
  echo "$show 拆成 $(ls "$names" | wc -l) 個測試檔"
done <<< "$list"
list=${split%$'\n'}
# 從每個檔的測試名單拿掉 --leave 那幾支。名字先拿全部測試對過：測試改了名字時要停下來，不能變成又跑它、或默默少跑別支。
if [ -n "$leave_file" ]; then
  { grep -v -e '^#' -e '^[[:space:]]*$' "$leave_file" || true; } | sort -u > "$run/leave"
  while IFS=$'\t' read -r _ _ show _ names; do
    if [ -n "$names" ]; then sed "s|^|${show%/*}/|" "$names"; fi
  done <<< "$list" > "$run/known"
  odd=$(grep -vxF -f "$run/known" "$run/leave" || true)
  if [ -n "$odd" ]; then
    echo "不跑的名單上有不認得的測試：$(printf '%s\n' "$odd" | awk 'NR > 1 { printf "、" } { printf "%s", $0 }')" >&2
    exit 2
  fi
  while IFS=$'\t' read -r _ _ show _ names; do
    if [ -z "$names" ]; then continue; fi
    awk -v p="${show%/*}/" 'FILENAME == ARGV[1] { out[$0]; next } !((p $0) in out)' "$run/leave" "$names" > "$run/kept"
    if [ ! -s "$run/kept" ]; then
      echo "照不跑的名單拿掉之後，$show 一支測試都不剩" >&2
      exit 2
    fi
    cp "$run/kept" "$names"
  done <<< "$list"
  echo "照名單不跑 $(wc -l < "$run/leave") 支測試"
fi
# 照名單留下要跑的。名字先對過一次：打錯字、改了檔名時要停下來，不能默默少跑。
later=0
left_out=" "
if [ -n "$named" ]; then
  printf '%s\n' "$list" | cut -f3 > "$run/shows"
  printf '%s\n' "$named" > "$run/named"
  odd=$(grep -vxF -f "$run/shows" "$run/named" || true)
  if [ -n "$odd" ]; then
    echo "名單上有不認得的測試檔：$(printf '%s\n' "$odd" | awk 'NR > 1 { printf "、" } { printf "%s", $0 }')" >&2
    exit 2
  fi
  keep=0
  if [ -n "$only_file" ]; then keep=1; fi
  all=$list
  list=$(printf '%s\n' "$all" | awk -F'\t' -v k="$keep" 'NR == FNR { named[$0]; next } ($3 in named) == k' "$run/named" -)
  left_out=" $(printf '%s\n' "$all" | awk -F'\t' -v k="$keep" 'NR == FNR { named[$0]; next } ($3 in named) != k { print $4 }' "$run/named" - | tr '\n' ' ')"
  if [ -z "$list" ]; then
    echo "照名單拿掉之後一個測試檔都不剩" >&2
    exit 2
  fi
  if [ -z "$only_file" ]; then later=$(($(sort -u "$run/named" | grep -c .) - other)); else echo "只跑名單上的 $(printf '%s\n' "$list" | wc -l) 個測試檔"; fi
fi
total=$(printf '%s\n' "$list" | wc -l)

if [ -z "$list_file" ] || [ -n "${FOREMAN_TEST_LOCK:-}" ]; then wait_for_turn; fi
# 輪到了才清紀錄：同一個資料夾的另一套可能還在寫。
rm -rf "$logs"
mkdir -p "$logs"

# 第四欄（target 名）完全等於 $1 的那幾行。
pick() { printf '%s\n' "$list" | awk -F'\t' -v n="$1" '$4 == n'; }
ordered=""
solo=""
for name in "${first[@]}"; do
  case " ${alone[*]} " in *" $name "*) continue ;; esac
  m=$(pick "$name")
  if [ -n "$m" ]; then ordered+="$m"$'\n'; elif [[ "$left_out" != *" $name "* ]]; then echo "先起清單裡的 $name 找不到（只影響快慢）"; fi
done
for name in "${alone[@]}"; do
  m=$(pick "$name")
  if [ -n "$m" ]; then solo+="$m"$'\n'; elif [[ "$left_out" != *" $name "* ]]; then echo "單獨跑清單裡的 $name 找不到"; fi
done
special=" ${first[*]} ${alone[*]} "
ordered+=$(printf '%s\n' "$list" | awk -F'\t' -v s="$special" 'index(s, " " $4 " ") == 0')
# 拿掉空行：xargs -d '\n' 會把空行也當成一個測試檔。
ordered=$(printf '%s\n' "$ordered" | { grep -v '^$' || true; })

# 時間到了還沒跑完就停掉。$1 是跑它的那支 bash，$2 是停掉之前先寫的記號檔。
# 每秒看一次那支還在不在：它被砍掉時這裡跟著結束，不會在幾分鐘後照編號砍到別人。
stop_when_late() {
  local all pid me=$BASHPID
  while [ "$SECONDS" -lt "$TEST_PARALLEL_FILE_MAX" ]; do
    sleep 1
    [ -e "/proc/$1" ] || return 0
  done
  : > "$2"
  # 底下整串，不含自己與正在列清單的這幾支。先列好再停：上面的一停，底下的就認不出是誰開的。
  all=$(ps -e -o pid=,ppid= | awk -v top="$1" -v me="$me" '
    { up[$1] = $2 }
    END { for (p in up) { for (q = p; q in up && q != top && q != me && q > 1; ) q = up[q]; if (q == top && p != top) print p } }')
  for pid in $all; do kill -TERM "$pid" 2> /dev/null || true; done
  # 先給 2 秒讓它們自己收尾（刪暫存、停掉自己起的服務）。看到停掉之後常留下東西，再調長。
  for _ in 1 2 3 4 5 6 7 8 9 10; do
    sleep 0.2
    for pid in $all; do if [ -e "/proc/$pid" ]; then continue 2; fi; done
    return 0
  done
  for pid in $all; do kill -KILL "$pid" 2> /dev/null || true; done
}
export -f stop_when_late

run_one() {
  export TEST_PARALLEL_RUNNER_PID=$BASHPID
  local exe dir show names log s rc=0 secs ran skipped want late watch pick=()
  IFS=$'\t' read -r exe dir show _ names <<< "$1"
  if [ -n "$names" ]; then
    # 只在這裡讀一次，後面數支數也用這份：中途名單不見時，才不會變成沒東西可比、少跑的當成過。
    mapfile -t pick < "$names" || true
    want=${#pick[@]}
    # 沒帶名字起 all 等於再跑一次整套，所以名單讀不到或是空的就不起。
    if [ "$want" -eq 0 ]; then
      printf '不過      0 秒  %s（測試名單不見了，沒有跑）\n' "$show"
      return 0
    fi
    pick=(--exact "${pick[@]}")
  fi
  log="$LOGS/${show//\//__}.log"
  printf '起             %s\n' "$show"
  s=$(date +%s.%N)
  # 測試起的常駐程式會活得比整套久，不能讓它帶著鎖：指到鎖檔的代號在這裡全關掉（外面 `exec 9>鎖檔` 傳進來的也是）。
  let_go() {
    local fd
    for fd in "/proc/$BASHPID/fd/"*; do
      if [ "$fd" -ef "$TEST_PARALLEL_LOCK" ]; then eval "exec ${fd##*/}>&-"; fi
    done
  }
  # 放背景的是看時間的，不是測試：放背景的程式會不理 Ctrl-C，測試裡有靠它的。
  late="$RESULTS.late.$BASHPID"
  (
    let_go
    SECONDS=0
    stop_when_late "$TEST_PARALLEL_RUNNER_PID" "$late"
  ) < /dev/null > /dev/null 2>&1 &
  watch=$!
  (
    let_go
    cd "$dir" && CARGO_MANIFEST_DIR="$dir" CARGO="$CARGO_BIN" exec "$exe" "${pick[@]}"
  ) > "$log" 2>&1 || rc=$?
  if [ ! -e "$late" ]; then kill "$watch" 2> /dev/null || true; fi
  wait "$watch" 2> /dev/null || true # 時間到的要等它停完
  if [ -e "$late" ]; then
    echo "超過 $TEST_PARALLEL_FILE_MAX 秒，停掉了：$show" >> "$log"
    if [ "$rc" -eq 0 ]; then rc=1; fi
  fi
  secs=$(awk -v s="$s" -v e="$(date +%s.%N)" 'BEGIN { printf "%.1f", e - s }')
  # 只認最後一行 test result：測試自己又起的那支印的在前面。
  read -r ran skipped <<< "$(awk '/^test result:/ { l = $0 }
    END { n = split(l, w, " "); for (i = 2; i <= n; i++) if (w[i] ~ /^(passed|failed|ignored);$/) { t += w[i-1]; if (w[i] == "ignored;") s = w[i-1] }
      print t + 0, s + 0 }' "$log")"
  if [ -n "$names" ]; then
    if [ "$ran" -ne "$want" ]; then
      echo "支數不對：$show 有 $want 支測試，只回報了 $ran 支" >> "$log"
      if [ "$rc" -eq 0 ]; then rc=1; fi
    fi
  fi
  printf '%s\t%s\t%s\t%s\t%s\n' "$rc" "$secs" "$show" "$log" "$skipped" >> "$RESULTS"
  if [ "$rc" -eq 0 ]; then
    printf '過    %5s 秒  %s\n' "$secs" "$show"
  else
    printf '不過  %5s 秒  %s（結束碼 %s）\n' "$secs" "$show" "$rc"
  fi
  # 結果已經寫進結果檔，由最後收尾判結束碼。回 0 跟外面那層 exit 0 同一個用意：xargs 收到非 0 會回 123，
  # set -e 讓整支停在 xargs，不印不過的輸出也不印總結。
  return 0
}
export -f run_one
export LOGS="$logs" RESULTS="$run/results"
CARGO_BIN=$(command -v cargo || true)
export CARGO_BIN
: > "$RESULTS"

# 兩層 bash：裡面跑 run_one 的那支被訊號砍掉時，外面那支照樣 exit 0，xargs 才會繼續起後面的
# （GNU xargs 遇到子程式被訊號砍掉回 125、不再起新的）。外層要 bash，sh（dash）會丟掉 export -f 的函式。
one='bash -c "run_one \"\$1\"" _ "$1"; exit 0'
# 只砍這支腳本時（kill、關掉終端機），底下的 xargs 不會跟著停，會繼續起後面的測試、一直拿著鎖。
# 所以測試那串自己一組（set -m），這支被叫停時整組一起停。不只用 &：那樣起的程式會不理 Ctrl-C，測試裡有靠它的。
# scripts/checks.sh 也有一份 together 與 stopped，改這裡時那邊一起看。
group=""
together() {
  set -m
  "$@" &
  group=$!
  set +m
  local rc=0
  wait "$group" || rc=$?
  group=""
  return "$rc"
}
stopped() {
  # 先停再說話：輸出接的 `tail` 已經被 Ctrl-C 收掉、或終端機關了時，寫不出去，走不到後面。
  trap '' PIPE
  if [ -n "$group" ]; then kill -TERM -- "-$group" 2> /dev/null || true; fi
  echo "被叫停了：正在跑的測試一起停" >&2 || true
  exit "$1"
}
trap 'stopped 129' HUP
trap 'stopped 130' INT
trap 'stopped 143' TERM

start=$(date +%s)
xrc=0
if [ -n "$ordered" ]; then
  printf '%s\n' "$ordered" > "$run/ordered"
  together xargs -P "$jobs" -d '\n' -n 1 bash -c "$one" _ < "$run/ordered" || xrc=$?
fi
if [ -n "$solo" ]; then
  while IFS= read -r line; do
    together bash -c "$one" _ "$line" < /dev/null || xrc=$? # 包著測試的那層被砍時也要走到總結。接 /dev/null 跟 xargs 那段一樣：不接的話，讀輸入的測試會吃掉後面的清單
  done <<< "${solo%$'\n'}"
fi

doc=""
doc_ok=yes
if [ -z "$list_file" ] && [ -z "$only_file" ] && [ "$want_doc" = yes ]; then
  # 文件裡的範例測試，cargo test 原本最後會跑的那段。
  # 只把 cargo 的輸出收進檔案；連 together 一起轉的話，被叫停時那句話也會跑進檔案裡。
  if together bash -c 'exec cargo test --workspace --locked --doc > "$1" 2>&1' _ "$logs/doc.log"; then doc="過"; else doc="不過"; doc_ok=no; fi
fi
secs=$(($(date +%s) - start))

# 最慢的十個測試檔（只列、不擋）：看得出整輪慢在哪幾個檔。印在不過的輸出與總結前面：foreman 只把最後幾行交給 AI，
# 放最後會把錯誤內容擠掉。用 awk 取前十、不用 head：開著 pipefail，head 先結束時 sort 寫不出去會讓整支停掉。
# 每行用空白開頭，scripts/batch.mjs 讀每個檔秒數時不會當成「過」那行多算一次。
slowest=$(sort -t $'\t' -k2,2 -rn "$RESULTS" | awk -F'\t' 'NR <= 10 { printf "  %7.1f 秒  %s\n", $2, $3 }')
if [ -n "$slowest" ]; then
  printf '最慢的十個測試檔（只列、不擋）：\n%s\n' "$slowest"
  if [ -n "${GITHUB_STEP_SUMMARY:-}" ]; then
    printf '最慢的十個測試檔：\n```\n%s\n```\n' "$slowest" >> "$GITHUB_STEP_SUMMARY" || echo "寫不進摘要頁" >&2
  fi
fi
fail=$(awk -F'\t' '$1 != 0' "$RESULTS" | wc -l)
awk -F'\t' '$1 != 0 { print "==== 不過：" $3; while ((getline l < $4) > 0) print l; close($4) }' "$RESULTS"
if [ "$doc_ok" = no ]; then
  echo "==== 不過：文件裡的範例測試"
  cat "$logs/doc.log"
fi
missing=$(printf '%s\n' "$list" | cut -f3 | grep -vxF -f <(cut -f3 "$RESULTS") || true)
if [ -n "$missing" ]; then
  n=$(printf '%s\n' "$missing" | wc -l)
  echo "$n 個測試檔沒有回報結果：$(printf '%s\n' "$missing" | awk 'NR > 1 { printf "、" } { printf "%s", $0 }')"
  fail=$((fail + n))
fi
# 筆數另外對一次、直接判紅，不拿差額去加減「不過」：first 或 alone 寫了重複名字時差額是負的，會把真的不過抵銷掉。
got=$(wc -l < "$RESULTS")
if [ "$got" -ne "$total" ]; then echo "結果有 $got 筆、測試檔有 $total 個，對不上"; fi
if [ "$xrc" -ne 0 ]; then
  echo "起測試的那層結束碼 $xrc（不該發生：每個測試檔都包成一律回 0）"
fi
echo "標了 ignore、這次沒直接跑：$(awk -F'\t' '{ n += $5 } END { print n + 0 }' "$RESULTS") 支（要人自己跑的，加上別的測試會叫起來的幾支小幫手）"
summary="$total 個測試檔：$((total - fail)) 過、$fail 不過；"
if [ -n "$doc" ]; then summary+="文件裡的範例測試：$doc；"; fi
if [ "$later" -gt 0 ]; then summary+="$later 個留給大檢查；"; fi
if [ "$other" -gt 0 ]; then summary+="$other 個別處跑；"; fi
echo "${summary}跑了 $secs 秒（最多同時 $jobs 個）"
mkdir -p "${red%/*}"
echo "$total" > "$ran_file"
noname=no
absent=$(printf '%s\n' "$missing" | grep -c . || true)
# 沒回報的說得出名字；扣掉它們筆數還是對不上，才是說不出是哪個檔。
if [ $((got + absent)) -ne "$total" ] || [ "$doc_ok" = no ] || [ "$xrc" -ne 0 ]; then noname=yes; fi
if [ "$fail" -eq 0 ] && [ "$noname" = no ]; then exit 0; fi
{
  awk -F'\t' '$1 != 0 { print $3 }' "$RESULTS"
  if [ -n "$missing" ]; then printf '%s\n' "$missing"; fi
  if [ "$noname" = yes ]; then echo '*'; fi
} > "$run/red"
# 先放到同一個資料夾再改名：改名是一次換上去，不會被讀到寫一半的。
cp "$run/red" "$red.new"
mv "$red.new" "$red"
exit 1
