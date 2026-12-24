#!/usr/bin/env bash
# 自動檢查只有這一支，本機與 GitHub 都叫它（.github/workflows/ci.yml 跑 small、full.yml 跑 full）。
#
# bash scripts/checks.sh small   小檢查：合併前跑。跑得久的測試檔只挑跟這次改動有關的（怎麼挑見 long-tests.mjs），
#                                真瀏覽器檢查改到畫面才跑。
#   --base <提交>                拿哪一版比出「這次改了什麼」；沒給用 origin/main，比不出來就當成全部改了。
#                                有給卻比不出來，結束碼 2：在 GitHub 上那代表程式抓得不夠深，不能當成什麼都沒改。
#   --no-tests                   不跑 Rust 測試，其他照跑。只有 GitHub 上收（ci.yml 在 repo 是私人時帶），本機帶了結束碼 2。
# bash scripts/checks.sh full    大檢查：每一項都跑，在主分支上跑。
#   測試、網頁測試、瀏覽器紅了再跑一次（機器忙時偶爾會紅），第二次過就算過，結果寫「第一次紅」；兩次都紅就是真的紅。
#   排版、clippy、行數不再跑：同樣的內容結果一定一樣。
# 兩種都能帶：
#   --no-browser                 不跑真瀏覽器檢查。
#   --list                       只印會跑哪幾步、挑到哪幾個久的測試檔，不跑。
#
# 前面紅了後面照跑，一輪看到全部問題。結束碼：全過 0、有一步紅 1、參數錯 2。
# 結果另存 target/checks/result.txt：一步一行，最後一行是「全過」或「紅：…」；沒跑完就沒有這份檔。
# 先裝好 cargo、node、jq；瀏覽器那幾步另要 playwright（找法見 scripts/web-check.mjs 開頭）。
set -uo pipefail

usage() {
  rm -f "$out/result.txt" # 帶了 --list 時下面沒刪；參數錯的不能留著上一次的「全過」
  echo "$1" >&2
  echo "用法：bash scripts/checks.sh small [--base <提交>] [--no-browser] [--no-tests] [--list]" >&2
  echo "      bash scripts/checks.sh full [--no-browser] [--list]" >&2
  exit 2
}
cd "$(dirname "$0")/.." || exit 2
out=target/checks
# 一開始就刪上一次的結果：這次停在哪裡都不會留著舊的「全過」。只列不跑時不動它。
case " $* " in *" --list "*) ;; *) rm -f "$out/result.txt" ;; esac

mode=${1:-}
case "$mode" in small | full) shift ;; *) usage "第一個參數要是 small 或 full" ;; esac
base=""
browser=yes
tests=yes
list=no
while [ $# -gt 0 ]; do
  case "$1" in
    --base)
      [ "$mode" = small ] || usage "--base 只有 small 用得到"
      [ -n "${2:-}" ] || usage "--base 後面要接提交"
      base=$2
      shift 2
      ;;
    --no-browser) browser=no; shift ;;
    --no-tests)
      # 只給 GitHub 用（那台每分鐘要錢）：測試在推之前的本機跑過，合併後的大檢查再跑。本機少跑了就沒有人跑。
      [ "$mode" = small ] && [ "${GITHUB_ACTIONS:-}" = true ] || usage "--no-tests 只有 GitHub 上的 small 用得到"
      tests=no
      shift
      ;;
    --list) list=yes; shift ;;
    *) usage "不認得的參數：$1" ;;
  esac
done

red=$out/red-tests.txt   # test-parallel.sh 寫的：這次不過的測試檔
again=$out/red-first.txt # 大檢查第一次紅的那幾個，第二次只跑它們
tmp=$(mktemp -d) || exit 2
trap 'rm -rf "$tmp"' EXIT

# 改到這些要看畫面有沒有壞。
UI='^(web/(js|css|assets|fixtures)/|web/(index\.html|security-headers\.json)$|scripts/web-(check|dev)\.mjs$)'

# 這次改到的檔寫進 $tmp/changed（用 NUL 隔開，中文檔名、空白都不會走樣），還沒提交的也算。
# 一步一步看結束碼：包成一句 `git diff $(git merge-base …)` 時，裡面失敗了整句照樣是 0，會以為什麼都沒改。
find_changed() {
  local from
  from=$(git merge-base "${base:-origin/main}" HEAD) || return 1
  git diff --no-renames -z --name-only "$from" > "$tmp/changed" || return 1
  git ls-files -z --others --exclude-standard >> "$tmp/changed"
}

: > "$tmp/skip"
ui=yes
if [ "$mode" = small ]; then
  if find_changed; then
    echo "這次改到 $(tr -cd '\0' < "$tmp/changed" | wc -c) 個檔（跟 ${base:-origin/main} 比）"
    grep -zqE "$UI" "$tmp/changed" || ui=no
    if [ "$tests" = yes ] && ! node scripts/long-tests.mjs < "$tmp/changed" > "$tmp/skip"; then
      echo "挑不出有關的測試檔，久的全跑"
      : > "$tmp/skip"
    fi
  elif [ -n "$base" ]; then
    rm -f "$out/result.txt" # 上面看到 --list 就沒刪；它可能是被當成 --base 的值
    echo "比不出跟 $base 差在哪：沒有這個提交，或程式抓得不夠深" >&2
    exit 2
  else
    echo "比不出跟 origin/main 差在哪，當成全部改了"
  fi
fi

joined() { awk 'NR > 1 { printf "、" } { printf "%s", $0 }'; }
if [ "$mode" = small ] && [ "$tests" = yes ]; then
  if node scripts/long-tests.mjs --names > "$tmp/names"; then
    grep -vxF -f "$tmp/skip" "$tmp/names" > "$tmp/picked"
    echo "久的測試檔挑到 $(wc -l < "$tmp/picked") 個：$(joined < "$tmp/picked")"
  else
    echo "久的測試檔全跑（列不出有哪幾個）"
  fi
  echo "留給大檢查 $(wc -l < "$tmp/skip") 個：$(joined < "$tmp/skip")"
fi

done_steps=() # 每一步的結果，一步一行
bad=()        # 紅的那幾步
names=()      # --list 時會跑的那幾步

# 印在步驟名後面：哪幾個測試檔紅。只有「*」時說不出是哪個檔。
which_red() {
  [ -s "$1" ] || return 0
  local n
  n=$(grep -vx '\*' "$1" | joined)
  if grep -qx '\*' "$1"; then n="${n:+$n，另}有說不出是哪個檔的，看上面的紀錄"; fi
  echo "（$n）"
}

# 每一步自己一組（set -m），這支被叫停時整組一起停：不然測試會繼續跑、一直拿著整台電腦共用的鎖；
# 按 Ctrl-C 也會被當成「這一步紅了」，接著往下跑，最後還可能印「全過」。
# test-parallel.sh 也有一份 together 與 stopped（它要能自己單獨跑），改這裡時那邊一起看。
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
  echo "被叫停了：正在跑的那一步一起停" >&2 || true
  exit "$1"
}
trap 'stopped 129' HUP
trap 'stopped 130' INT
trap 'stopped 143' TERM

# step <名字> <紅了再跑的指令，沒有就 -> <指令…>
step() {
  local name=$1 retry=$2 rc=0 start=$SECONDS said note=""
  shift 2
  if [ "$list" = yes ]; then names+=("$name"); return; fi
  echo "==== $name"
  together "$@" || rc=$?
  said=過
  if [ "$rc" -ne 0 ] && [ "$mode" = full ] && [ "$retry" != - ]; then
    echo "==== $name：第一次紅，再跑一次"
    rc=0
    together "$retry" "$@" || rc=$?
    if [ "$rc" -eq 0 ]; then said="第一次紅，再跑過了"; fi
  fi
  if [ "$name" = 測試 ]; then
    if [ "$rc" -ne 0 ]; then note=$(which_red "$red"); elif [ "$said" != 過 ]; then note=$(which_red "$again"); fi
  fi
  if [ "$rc" -ne 0 ]; then
    said=紅
    bad+=("$name$note")
  fi
  done_steps+=("$name：$said$note，$((SECONDS - start)) 秒")
  echo "---- ${done_steps[-1]}"
}
same() { "$@"; }

# 設定檔放哪（XDG_CONFIG_HOME）每次換成新的空資料夾：GitHub 的機器有設這個變數、自己的電腦多半沒有，
# 不一致的話，靠它才過的測試只有一邊會紅。不能指到真的 ~/.config，有的測試會寫進去。
rust_tests() {
  local config
  config=$(mktemp -d "$tmp/config.XXXXXX") || return 1
  XDG_CONFIG_HOME=$config bash scripts/test-parallel.sh "$@"
}
run_tests() {
  rm -f "$red" "$again"
  if [ -s "$tmp/skip" ]; then rust_tests --skip "$tmp/skip"; else rust_tests; fi
}
# 說得出是哪幾個檔紅，才只重跑那幾個；編譯失敗、文件範例沒過這種說不出檔名的，整步重跑，不能拿空名單當成過。
rerun_tests() {
  if [ -s "$red" ] && ! grep -qx '\*' "$red"; then
    mv "$red" "$again"
    rust_tests --only "$again"
  else
    rm -f "$red"
    rust_tests
  fi
}
web_tests() { node --test web/tests/*.test.mjs; }
real_browser() {
  cargo build --locked -p foreman || return 1
  # 這支直接叫剛編好的開發版下指令，不經 cargo，跟 test-parallel.sh 一樣補「當成你本人」（見 .cargo/config.toml）。
  FOREMAN_TEST_AS="${FOREMAN_TEST_AS:-person}" node scripts/web-check.mjs --foreman "${CARGO_TARGET_DIR:-target}/debug/foreman" --out target/web-shots-real
}

if [ "$list" = no ]; then mkdir -p "$out"; fi
step 排版 - cargo fmt --all --check
step clippy - cargo clippy --workspace --all-targets --locked -- -D warnings
left=() # 沒跑的，一件一行
if [ "$tests" = yes ]; then step 測試 rerun_tests run_tests; else left+=("沒跑：Rust 測試，推之前在本機跑、合併後的大檢查再跑"); fi
step 控制程式行數 - bash scripts/control-lines.sh
step 網頁測試 same web_tests
if [ "$browser" = no ]; then
  if [ "$mode" = full ]; then left+=("沒跑：瀏覽器"); elif [ "$ui" = yes ]; then left+=("沒跑：瀏覽器，本機與大檢查會跑"); fi
else
  if [ "$ui" = yes ]; then step 瀏覽器配假資料 same node scripts/web-check.mjs; fi
  if [ "$mode" = full ]; then
    step 瀏覽器檢查自己有沒有壞 same node scripts/web-check.mjs --self-test
    step 瀏覽器接真的控制程式 same real_browser
  fi
fi

if [ "$list" = yes ]; then
  echo "會跑：$(printf '%s\n' "${names[@]}" | joined)"
  if [ ${#left[@]} -gt 0 ]; then printf '%s\n' "${left[@]}"; fi
  exit 0
fi

if [ ${#bad[@]} -eq 0 ]; then last=全過; else last="紅：$(printf '%s\n' "${bad[@]}" | joined)"; fi
done_steps+=("${left[@]}")
printf '%s\n' "${done_steps[@]}" "$last" > "$out/result.txt.new"
mv "$out/result.txt.new" "$out/result.txt"
echo "==== 結果"
cat "$out/result.txt"
[ ${#bad[@]} -eq 0 ]
