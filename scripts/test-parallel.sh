#!/usr/bin/env bash
# 跑整套 Rust 測試，好幾個測試檔同時跑。CI 用這支；本機用 cargo test 結果一樣，只是比較慢。
# 為什麼同時跑：測試大多在等（等服務起來、等被砍的程式被叫回來），一個一個跑，GitHub 上測試那步要 8 分鐘左右。
# 為什麼最多 4 個：GitHub 的機器上再多也快不了多少（8 個跟 4 個差不多）。
# 以前 71 個一起起時 systemd 會回「Transport endpoint is not connected」，原因是驗服務檔的測試蓋掉了
# 系統的專線（#173 修掉）。修好之後（測試暫存資料夾也已改放記憶體，跟連不上無關），本機 140 個一起起連跑 2 次全綠、沒有連不上。
# 同時跑時紅過的測試檔改成最後單獨跑，見下面 alone。
# 要調高：先在 GitHub 上比過 4 個與更多個各花幾秒；調高前限 2 核連跑 20 次要全綠。
# 每個測試檔裡面怎麼跑照 cargo test 原樣（工作資料夾是所屬 crate 的資料夾，帶 CARGO_MANIFEST_DIR 與 CARGO）。
# 每個測試檔的輸出先寫進檔案，不過的最後整段印出來；開始時先印一行「起」，
# 整個工作卡到被 CI 停掉時，有「起」、沒有「過／不過」的那幾個就是卡住的。
#
# bash scripts/test-parallel.sh                         編好全部測試再跑，含文件裡的範例測試
# bash scripts/test-parallel.sh --list 檔 [--expect M]   不編，照檔裡的清單跑（給它自己的測試用）
#   清單每行四欄、用 tab 分開：執行檔、所屬 crate 資料夾、顯示名、target 名。帶 --expect 時拿 M 跟清單行數對。
# 結束碼：全過 0；測試檔數對不上、有不過、沒回報或跑了不只一次 1；參數錯 2；編譯不過照 cargo 的結束碼。
set -euo pipefail

usage() {
  echo "$1" >&2
  echo "用法：bash scripts/test-parallel.sh [--list 檔 [--expect 數字]]" >&2
  exit 2
}
list_file=""
expect=""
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
    *) usage "不認得的參數：$1" ;;
  esac
done
if [ -n "$expect" ] && [ -z "$list_file" ]; then
  usage "--expect 只能跟 --list 一起用"
fi

cd "$(dirname "$0")/.."
# 測試檔直接執行、不經 cargo，吃不到 .cargo/config.toml 的 [env]：補同一個預設值（開發版當成你本人下的指令，見那份檔）。
export FOREMAN_TEST_AS="${FOREMAN_TEST_AS:-person}"
jobs=4
# 最慢的幾個先起，整套比較快結束；跟 target 名完全相等才算。只影響快慢。
# stuck_hundred 單獨跑只要 16 秒，但吃 CPU，在 GitHub 上跟別人一起跑要 30～75 秒；太晚起的話最後只剩它在跑。
# claude_check 真的等滿一次 60 秒，是單一個最久的，所以也排前面。
first=(stuck_hundred claude_check stage_four_walk run_and_worker_kill swap_kill cli_run_claude check_alongside run_kill service_install claude_versions worker_kill worker_systemd)
# 等其他都跑完才一個一個單獨跑；名字也在 first 裡時以這裡為準。單獨跑還是紅，是它本身的問題，另外查，不要調這支腳本。
# 現在沒有：放過 run_restart（鎖被剛起的子程式短暫帶走）與 worker_systemd（問系統時偶爾回連不上），測試都改好了（#115），
# 單獨放最後在 GitHub 上多花約 16 秒，所以拿掉。哪個檔同時跑才會紅、又一時修不好，再放進來。
alone=()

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
rm -rf "$logs"
mkdir -p "$logs"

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

# 第四欄（target 名）完全等於 $1 的那幾行。
pick() { printf '%s\n' "$list" | awk -F'\t' -v n="$1" '$4 == n'; }
ordered=""
solo=""
for name in "${first[@]}"; do
  case " ${alone[*]} " in *" $name "*) continue ;; esac
  m=$(pick "$name")
  if [ -n "$m" ]; then ordered+="$m"$'\n'; else echo "先起清單裡的 $name 找不到（只影響快慢）"; fi
done
for name in "${alone[@]}"; do
  m=$(pick "$name")
  if [ -n "$m" ]; then solo+="$m"$'\n'; else echo "單獨跑清單裡的 $name 找不到"; fi
done
special=" ${first[*]} ${alone[*]} "
ordered+=$(printf '%s\n' "$list" | awk -F'\t' -v s="$special" 'index(s, " " $4 " ") == 0')
# 拿掉空行：xargs -d '\n' 會把空行也當成一個測試檔。
ordered=$(printf '%s\n' "$ordered" | { grep -v '^$' || true; })

run_one() {
  export TEST_PARALLEL_RUNNER_PID=$BASHPID
  local exe dir show log s rc=0 secs
  IFS=$'\t' read -r exe dir show _ <<< "$1"
  log="$LOGS/${show//\//__}.log"
  printf '起             %s\n' "$show"
  s=$(date +%s.%N)
  (cd "$dir" && CARGO_MANIFEST_DIR="$dir" CARGO="$CARGO_BIN" exec "$exe") > "$log" 2>&1 || rc=$?
  secs=$(awk -v s="$s" -v e="$(date +%s.%N)" 'BEGIN { printf "%.1f", e - s }')
  printf '%s\t%s\t%s\t%s\n' "$rc" "$secs" "$show" "$log" >> "$RESULTS"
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
start=$(date +%s)
xrc=0
if [ -n "$ordered" ]; then
  printf '%s\n' "$ordered" | xargs -P "$jobs" -d '\n' -n 1 bash -c "$one" _ || xrc=$?
fi
if [ -n "$solo" ]; then
  while IFS= read -r line; do
    bash -c "$one" _ "$line" < /dev/null # 跟 xargs 那段一樣；不接的話，讀輸入的測試會吃掉後面的清單
  done <<< "${solo%$'\n'}"
fi

doc=""
doc_ok=yes
if [ -z "$list_file" ]; then
  # 文件裡的範例測試，cargo test 原本最後會跑的那段。
  if cargo test --workspace --locked --doc > "$logs/doc.log" 2>&1; then doc="過"; else doc="不過"; doc_ok=no; fi
fi
secs=$(($(date +%s) - start))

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
  echo "xargs 結束碼 $xrc（不該發生：每個測試檔都包成一律回 0）"
fi
summary="$total 個測試檔：$((total - fail)) 過、$fail 不過；"
if [ -n "$doc" ]; then summary+="文件裡的範例測試：$doc；"; fi
echo "${summary}跑了 $secs 秒（最多同時 $jobs 個）"
if [ "$fail" -ne 0 ] || [ "$got" -ne "$total" ] || [ "$doc_ok" = no ] || [ "$xrc" -ne 0 ]; then exit 1; fi
