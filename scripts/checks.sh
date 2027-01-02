#!/usr/bin/env bash
# 自動檢查只有這一支，本機、GitHub（.github/workflows/ci.yml 跑 small、full.yml 跑 full）與 foreman 都叫它。
#
# bash scripts/checks.sh small   小檢查：合併前跑。後端測試只跑跟這次改動有關的，其他留給大檢查（怎麼挑見 long-tests.mjs）；
#                                改到編譯設定、檢查腳本、沒有測試認領的檔，或什麼都沒改，就全跑並印原因。
#                                只改文件（根目錄的 .md）時只跑排版與測試分類。真瀏覽器檢查改到畫面才跑，全跑時也跑。
#   --base <提交>                拿哪一版比出「這次改了什麼」；沒給用 origin/main，比不出來就當成全部改了。
#                                有給卻比不出來，結束碼 2：在 GitHub 上那代表程式抓得不夠深，不能當成什麼都沒改。
#   --no-tests                   不跑 Rust 測試，其他照跑。只有 GitHub 上收（ci.yml 的 test 那台帶，測試由 rust 那幾台跑），本機帶了結束碼 2。
#   --part N/M                   只跑 Rust 測試的第 N 份（共 M 份），其他步驟都不跑；M 份都過才等於測試那一步過了。
#                                最後一行寫「第 N 份過（共 M 份）」，不寫「全過」。
#   --browser <哪一種>           只跑瀏覽器檢查，其他步驟都不跑（ci.yml 的 browser 那幾台帶）。fake 是配假資料那種，
#                                「fake N/M」只跑它的第 N 份（共 M 份）；real 是另外兩種。沒改到就什麼都不跑、結束碼 0。
#                                最後一行寫「瀏覽器這一種過（…）」，不寫「全過」。
# bash scripts/checks.sh near    推之前在本機跑：只查排版、測試分類、clippy、測試名單、行數，測試、網頁測試、瀏覽器由 GitHub 那輪跑。
#                                GitHub 不會跑（repo 是私人的、變數 PR_TESTS 是 no、查不到），
#                                或改到檢查本身（跟 origin/main 比，名單見下面 SELF）時，印原因、改跑完整的 small。
# bash scripts/checks.sh names   只印 GitHub 上小檢查的每一台關名（下面的 GITHUB_RUNS），一行一個，什麼都不跑。
# bash scripts/checks.sh full    大檢查：每一項都跑，在主分支上跑。
#   測試、網頁測試、瀏覽器紅了再跑一次（機器忙時偶爾會紅），第二次過就算過，結果寫「第一次紅」；兩次都紅就是真的紅。
#   排版、clippy、行數不再跑：同樣的內容結果一定一樣。
#   GitHub 上分 9 台跑（full.yml），每台帶跟 small 一樣的 --no-tests、--part N/M、--browser <哪一種>，最後一行也照 small 的寫法；
#   --part 時不比對改動、全部測試照樣分份，M 份加起來是全部。在這台跑的大檢查不分份。
# 三種都能帶：
#   --no-browser                 不跑真瀏覽器檢查。
#   --list                       只印會跑哪幾步、哪幾個測試檔，不跑。
# 測試名單（small、near、foreman 叫的那種才有，大檢查沒有「這次改了什麼」可比）：拿掉、改名或改成不跑一支既有測試，
#   要在 scripts/test-removals.txt 寫一行理由（scripts/test-guard.mjs）。跟分岔點比，用主分支那版的比對程式。
#
# bash scripts/checks.sh         沒帶模式，而且有 FOREMAN_REPORT：foreman 在它自己的工作裡叫的，照 README〈檢查腳本怎麼回報〉寫回報。
#   第一次跟 small 一樣照改動挑後端測試，跟 origin/main 比；改到畫面時三種瀏覽器檢查都跑，只改「送資料給畫面」的後端時
#   只跑接真的控制程式那種。比不出改了什麼、挑不出來、該全跑時，每一步都跑。
#   不自己重跑：foreman 會只點紅的那幾個再叫一次，那次照名單跑、不再挑。說不出是哪個檔的紅（編譯不過、文件範例沒過）
#   重跑時整步重跑，會比第一次多。
#   有 FOREMAN_MAY_LEAVE（專案公開、之後有人逐台核對並在沒跑時補跑）而且沒改到檢查本身時，只查排版、測試分類、clippy、
#   測試名單、行數，回報的 left 寫 GITHUB_RUNS。點名重跑時當沒給。
#   那個環境連不到這台電腦的使用者層 systemd，所以要用到的三步包在 scripts/own-systemd.sh 裡，另起一個只給測試用的。
#   scripts/checks-leave.txt 那幾支在那裡跑不了，不跑、在回報列成跳過。讀的是工作分支上那份名單。
#   回報裡的名字：測試檔是 foreman/<檔>，其他是步驟名；總數是測試檔數加步驟數加跳過的支數。
#   結束碼 2 而且沒有回報：環境變數或名單不對、不知道測試跑了幾個檔、只重跑時私用的 systemd 起不來。
#
# 這台一次只跑一條（full、--list 除外）：前面有人時排隊，每分鐘印前面是誰；外面已經握著位置就直接跑。
#   排滿 4 小時還沒輪到結束碼 75。怎麼排、怎麼看出握著卻沒在跑，見 scripts/queue.sh。
# 前面紅了後面照跑，一輪看到全部問題。結束碼：全過 0、有一步紅 1、參數錯 2。
# 結果另存 target/checks/result.txt：一步一行，最後一行是「全過」或「紅：…」；沒跑完就沒有這份檔。
# 先裝好 cargo、node、jq；瀏覽器那幾步另要 playwright（找法見 scripts/web-check.mjs 開頭）。
set -uo pipefail

usage() {
  rm -f "$out/result.txt" # 帶了 --list 時下面沒刪；參數錯的不能留著上一次的「全過」
  echo "$1" >&2
  echo "用法：bash scripts/checks.sh small [--base <提交>] [--no-browser] [--no-tests | --part <N/M>] [--list]" >&2
  echo "      bash scripts/checks.sh small [--base <提交>] --browser <real | fake | 'fake N/M'> [--list]" >&2
  echo "      bash scripts/checks.sh near [--no-browser] [--list]" >&2
  echo "      bash scripts/checks.sh full [--no-browser] [--no-tests | --part <N/M>] [--list]" >&2
  echo "      bash scripts/checks.sh full --browser <real | fake | 'fake N/M'> [--list]" >&2
  echo "      bash scripts/checks.sh names" >&2
  exit 2
}
cd "$(dirname "$0")/.." || exit 2
# 這台一次只跑一條本機檢查：第一個步驟之前排隊（queue_take），怎麼排見 scripts/queue.sh。
# 分支比主分支舊、還沒有那支時不排（foreman 跑的是主分支那版這支，資料夾卻是分支的）。
if [ -f scripts/queue.sh ]; then
  # shellcheck source=queue.sh
  source scripts/queue.sh
else
  queue_take() { echo "沒有 scripts/queue.sh（分支比主分支舊），這次不排隊" >&2; }
  queue_step() { :; }
  queue_let_go() { :; }
fi

# GitHub 上小檢查的每一台（.github/workflows/ci.yml 的關，matrix 展開後的名字）。只查排版和語法時，測試留給這幾台跑，
# 回報寫進 left，foreman 逐台核對都綠了才算檢查過（README〈檢查腳本怎麼回報〉）。改 ci.yml 的關名或台數時這裡一起改，
# 不一樣的話 tests/ci_files.rs 會紅、印差哪幾台。
GITHUB_RUNS=(test 'rust (1)' 'rust (2)' 'rust (3)' 'rust (4)' 'browser (fake 1/3)' 'browser (fake 2/3)' 'browser (fake 3/3)' 'browser (real)')
out=target/checks
if [ "${1:-}" = names ]; then
  [ $# -eq 1 ] || { echo "names 後面不接參數" >&2; exit 2; } # 不走 usage：它會刪上一次的結果
  printf '%s\n' "${GITHUB_RUNS[@]}"
  exit 0
fi
# 一開始就刪上一次的結果：這次停在哪裡都不會留著舊的「全過」。只列不跑時不動它。
case " $* " in *" --list "*) ;; *) rm -f "$out/result.txt" ;; esac

mode=${1:-}
if [ -z "$mode" ] && [ -n "${FOREMAN_REPORT:-}" ]; then mode=job; fi
case "$mode" in small | full | near) shift ;; job) ;; *) usage "第一個參數要是 small、near 或 full" ;; esac
asked=("$@") # near 改跑 small 時照樣帶過去
base=""
browser=yes
tests=yes
part=""
kind="" # 只跑瀏覽器檢查的哪一種：real、fake，或「fake N/M」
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
      # 只給 GitHub 用：那邊的測試分給別台跑。本機少跑了就沒有人跑。
      { [ "$mode" = small ] || [ "$mode" = full ]; } && [ "${GITHUB_ACTIONS:-}" = true ] || usage "--no-tests 只有 GitHub 上的 small 與 full 用得到"
      tests=no
      shift
      ;;
    --part)
      # 大檢查在 GitHub 分 9 台跑（full.yml），每台只跑一份；在這台跑的大檢查不分份。
      [ "$mode" = small ] || [ "$mode" = full ] || usage "--part 只有 small 與 full 用得到"
      [[ "${2:-}" =~ ^([1-9][0-9]?)/([1-9][0-9]?)$ ]] && [ "${BASH_REMATCH[1]}" -le "${BASH_REMATCH[2]}" ] ||
        usage "--part 後面要接像 2/4 這樣的，收到：${2:-}"
      part=$2
      shift 2
      ;;
    --browser)
      [ "$mode" = small ] || [ "$mode" = full ] || usage "--browser 只有 small 與 full 用得到"
      [[ "${2:-}" =~ ^(real|fake|fake\ ([1-9])/([1-9]))$ ]] && [ "${BASH_REMATCH[2]:-1}" -le "${BASH_REMATCH[3]:-1}" ] ||
        usage "--browser 後面要接 real、fake，或像 'fake 2/3' 這樣的，收到：${2:-}"
      kind=$2
      shift 2
      ;;
    --list) list=yes; shift ;;
    *) usage "不認得的參數：$1" ;;
  esac
done

if [ -n "$part" ] && [ "$tests" = no ]; then usage "--part 與 --no-tests 只能擇一"; fi
if [ -n "$kind" ] && { [ -n "$part" ] || [ "$tests" = no ] || [ "$browser" = no ]; }; then usage "--browser 不能跟 --no-browser、--no-tests、--part 一起帶"; fi

red=$out/red-tests.txt   # test-parallel.sh 寫的：這次不過的測試檔
ran=$out/ran.txt         # test-parallel.sh 寫的：這次跑了幾個測試檔
again=$out/red-first.txt # 大檢查第一次紅的那幾個，第二次只跑它們
tmp=$(mktemp -d) || exit 2
trap 'rm -rf "$tmp"' EXIT

# 說不出是哪個測試檔的紅（編譯失敗、文件範例沒過……）在回報裡叫這個名字，重跑時整步重跑。
NONAME='測試（說不出是哪個檔）'
STEPS=(排版 測試分類 clippy 測試名單 控制程式行數 網頁測試 瀏覽器配假資料 瀏覽器檢查自己有沒有壞 瀏覽器接真的控制程式)
leave=scripts/checks-leave.txt
inside=()     # 要用到使用者層 systemd 的步驟前面包這個
only=no       # foreman 只點了幾個重跑
whole=yes     # 測試那步整個跑（沒點名，或點到 NONAME）
if [ "$mode" = job ]; then
  report=$FOREMAN_REPORT
  only_from=${FOREMAN_ONLY:-}
  some=${FOREMAN_CHECKS:-}
  may=${FOREMAN_MAY_LEAVE:-}
  # 測試裡會再起這支，不能沿用這次的。
  unset FOREMAN_REPORT FOREMAN_ONLY FOREMAN_CHECKS FOREMAN_MAY_LEAVE
  rm -f "$report"
  refuse() {
    echo "$1" >&2
    exit 2
  }
  [ -z "${some// /}" ] || refuse "不認得的檢查種類：$some（跑哪些由這支照改動挑，登記時不要帶 --pick）"
  [ -f "$leave" ] || refuse "找不到不跑的名單：$leave"
  # 重複寫的只算一次：回報裡同一個名字出現兩次，foreman 會說讀不懂。
  # 哪些算空白行要跟 test-parallel.sh 讀同一份名單時一樣。
  { grep -v -e '^#' -e '^[[:space:]]*$' "$leave" || [ $? -eq 1 ]; } | awk '!seen[$0]++' > "$tmp/left-out" || refuse "讀不了不跑的名單：$leave"
  # 不用 `printf … | grep -q`：grep 比中就先走，printf 還沒寫完時整句算失敗（pipefail），機器忙時偶爾會比不中。
  is_step() {
    local one
    for one in "${STEPS[@]}"; do if [ "$one" = "$1" ]; then return 0; fi; done
    return 1
  }
  : > "$tmp/only-tests"
  : > "$tmp/only-steps"
  if [ -n "$only_from" ]; then
    only=yes
    whole=no
    while IFS= read -r name || [ -n "$name" ]; do
      case "$name" in
        "") ;;
        "$NONAME") whole=yes ;;
        # 寫不進去就停：少記一個，那個就沒重跑到，回報卻會說它沒紅。
        */*) echo "$name" >> "$tmp/only-tests" || refuse "記不下要重跑的：$name" ;;
        *)
          is_step "$name" || refuse "只重跑的名單上有不認得的名字：$name"
          echo "$name" >> "$tmp/only-steps" || refuse "記不下要重跑的：$name"
          ;;
      esac
    done < "$only_from" || refuse "讀不到只重跑的名單：$only_from"
    [ "$whole" = yes ] || [ -s "$tmp/only-tests" ] || [ -s "$tmp/only-steps" ] || refuse "只重跑的名單是空的：$only_from"
  fi
  inside=(env "OWN_SYSTEMD_FAILED=$tmp/no-systemd" bash scripts/own-systemd.sh)
fi
# 這次要不要跑這一步。
wanted() {
  if [ "$only" = no ]; then return 0; fi
  if [ "$1" = 測試 ]; then [ "$whole" = yes ] || [ -s "$tmp/only-tests" ]; else grep -qxF -- "$1" "$tmp/only-steps"; fi
}

# 改到這些要看畫面有沒有壞。瀏覽器檢查自己用到的每一支 scripts/*.mjs 也要在裡面，漏了 checks_script 會紅。
UI='^(web/(js|css|assets|fixtures)/|web/((index|work|prevent)\.html|security-headers\.json)$|scripts/(web-(check|check-work|check-work-real|check-prevent|dev)|job-id|ticket)\.mjs$)'

# 改到這些，畫面拿到的資料可能不一樣：foreman 叫的那次要接真的控制程式看一遍。
DATA='^crates/foreman/src/(web/|(card_view|upgrade_view|wrap_view|prevent_view)\.rs$)'

# 工作改到這支時，foreman 把主分支那版換個名字放在旁邊跑（run_checks.rs 的 Placed）：那份不是這次的改動。
# 直接跑 repo 裡這支時不排除，改到它要算數。
beside=$(basename "$0")
if [ "$beside" = checks.sh ]; then beside=""; fi

# 檢查本身：改到這些的那次不能把測試留給 GitHub——改鬆了，GitHub 照改鬆的那份跑，這台又不跑。
# scripts/long-tests.mjs 另外判（見 self_changed）。漏列了哪一支由 tests/checks_script.rs 抓。
SELF='^(\.github/.*|scripts/(checks\.sh|queue\.sh|test-parallel\.sh|own-systemd\.sh|checks-leave\.txt|control-lines\.sh))$'

# 這次改到的檔寫進 $tmp/changed（用 NUL 隔開，中文檔名、空白都不會走樣），還沒提交的也算。
# 一步一步看結束碼：包成一句 `git diff $(git merge-base …)` 時，裡面失敗了整句照樣是 0，會以為什麼都沒改。
find_changed() {
  local from
  from=$(git merge-base "${base:-origin/main}" HEAD) || return 1
  echo "$from" > "$tmp/from" # 挑測試時要拿那一版的內容，看檢查腳本是不是只改了名單
  git diff --no-renames -z --name-only "$from" > "$tmp/changed" || return 1
  git ls-files -z --others --exclude-standard > "$tmp/fresh" || return 1
  if [ -n "$beside" ]; then
    grep -zvxF -- "scripts/$beside" "$tmp/fresh" >> "$tmp/changed" || [ $? -eq 1 ]
  else
    cat "$tmp/fresh" >> "$tmp/changed"
  fi
}

# 跟 $1 分岔點比，有沒有改到檢查本身。有（或比不出來）回 0 並印原因，沒有回 1。
self_changed() {
  local base=$1 hit=""
  find_changed || { echo "比不出跟 $base 差在哪"; return 0; }
  hit=$(grep -zE "$SELF" "$tmp/changed" | tr '\0' ' ')
  if grep -zqxF scripts/long-tests.mjs "$tmp/changed"; then
    # 只改了測試登記名單（新加測試檔都要加一列）不算。做法有沒有改，問挑測試的那支自己：它說該全跑就是改了。
    if ! { rm -rf "$tmp/self" && mkdir "$tmp/self" &&
      printf 'scripts/long-tests.mjs\0' | node scripts/long-tests.mjs small --kind --base "$(cat "$tmp/from")" --to "$tmp/self" > /dev/null &&
      [ ! -e "$tmp/self/everything" ]; }; then
      hit+="scripts/long-tests.mjs "
    fi
  fi
  [ -n "$hit" ] || return 1
  echo "改到檢查本身：${hit% }"
}

# near 用：GitHub 會把完整的那輪跑完，本機才可以只查排版和語法。查不到就當成不會，寧可多跑。
# 一次最多等 60 秒：平常 1 秒內就回，連線卡住時不能讓推之前的檢查停在這裡。常常等到上限再調。
github_will_not() {
  local private pr_tests
  private=$(timeout 60 gh api 'repos/{owner}/{repo}' --jq .private 2> /dev/null) || private=""
  case "$private" in
    false) ;;
    true) echo "專案是私人的，GitHub 那輪不跑後端測試"; return 0 ;;
    *) echo "查不到專案是不是公開的"; return 0 ;;
  esac
  # 列全部再找：只問這一個的話，沒設過跟查不到都是失敗，分不出來。
  pr_tests=$(timeout 60 gh api 'repos/{owner}/{repo}/actions/variables?per_page=100' --jq '.variables[] | select(.name == "PR_TESTS") | .value' 2> /dev/null) || {
    echo "查不到變數 PR_TESTS"
    return 0
  }
  if [ "${pr_tests,,}" = no ]; then echo "變數 PR_TESTS 設成 $pr_tests，GitHub 那輪不跑後端測試"; return 0; fi
  return 1
}
whole_small() {
  echo "$1：改跑完整的小檢查"
  rm -rf "$tmp"
  exec bash scripts/checks.sh small "${asked[@]}"
}

: > "$tmp/skip"
: > "$tmp/elsewhere"
# 要不要跑，預設都跑；比得出改了什麼才往下減。
ui=yes   # 要看畫面的瀏覽器檢查
data=yes # 瀏覽器接真的控制程式，只有 job 與 --browser real 看它
web=yes  # 網頁測試
docs=no  # 只改文件：只跑排版與測試分類
none=no  # 一個後端測試都沒挑到
light=no # 只查排版和語法，測試留給 GitHub：只有 near 與 job 會是 yes
if [ "$mode" = near ]; then
  if why=$(github_will_not); then whole_small "$why"; fi
  # 一律跟 origin/main 比：跟上次推的比的話，第一次推改鬆檢查、第二次推別的檔，就只剩改鬆的那份在 GitHub 跑。
  if why=$(self_changed origin/main); then whole_small "$why"; fi
  light=yes
fi

everything() { ui=yes data=yes web=yes; }

# 挑後端測試：看這次改到哪些檔，寫出不跑的兩份名單（留給大檢查的、別處會跑的），印這次算哪一種。
# 挑的那支另外寫兩個記號檔：docs-only 是只改文件，everything 是該全跑。
pick_tests() {
  local rc=0 more=(--to "$tmp")
  if [ -s "$tmp/from" ]; then more+=(--base "$(cat "$tmp/from")"); fi
  # 只查語法時只拿「只改文件」那個記號：它印的「跑幾個、為什麼全跑」這次都不成立。
  if [ "$tests" = no ] || [ -n "$kind" ] || [ "$light" = yes ]; then more+=(--kind); fi
  if [ -n "$part" ]; then more+=(--part "$part"); fi
  if [ "$list" = yes ] && [ "$tests" = yes ] && [ -z "$kind" ]; then more+=(--list); fi
  # 先收起來，成功才印、才算數：印到一半壞掉時，前面印的不能信。
  node scripts/long-tests.mjs small "${more[@]}" < "$tmp/changed" > "$tmp/told" || rc=$?
  if [ "$rc" -eq 0 ]; then
    if [ "$light" = no ]; then cat "$tmp/told"; fi
    if [ -e "$tmp/everything" ]; then
      everything
    elif [ -e "$tmp/docs-only" ]; then
      docs=yes
    fi
    if [ -e "$tmp/run" ] && [ ! -s "$tmp/run" ]; then none=yes; fi
    return
  fi
  if [ "$mode" = near ]; then whole_small "挑不出有關的測試檔"; fi
  light=no
  : > "$tmp/skip"
  : > "$tmp/elsewhere"
  everything
  echo "這次算：一般改動"
  echo "挑不出有關的測試檔，全部都跑"
}

# foreman 點名重跑時不挑：照名單跑。
if [ "$mode" != full ] && [ "$only" = no ]; then
  if find_changed; then
    echo "這次改到 $(tr -cd '\0' < "$tmp/changed" | wc -c) 個檔（跟 ${base:-origin/main} 比）"
    grep -zqE "$UI" "$tmp/changed" || ui=no
    if [ "$ui" = no ]; then grep -zqE "$DATA" "$tmp/changed" || data=no; fi
    if [ "$mode" = job ] && [ "$may" = 1 ]; then
      if why=$(self_changed origin/main); then echo "$why：整套在這台跑"; else light=yes; fi
    fi
  elif [ -n "$base" ]; then
    rm -f "$out/result.txt" # 上面看到 --list 就沒刪；它可能是被當成 --base 的值
    echo "比不出跟 $base 差在哪：沒有這個提交，或程式抓得不夠深" >&2
    exit 2
  else
    echo "比不出跟 origin/main 差在哪，當成全部改了"
    : > "$tmp/changed"
    : > "$tmp/from"
  fi
  pick_tests
elif [ "$mode" = full ] && [ -n "$part" ]; then
  # 大檢查分份：不比對改動，挑測試那支沒拿到 --base 就當成比不出來、全部都跑、照樣分份，M 份加起來是全部。
  : > "$tmp/changed"
  : > "$tmp/from"
  pick_tests
fi

joined() { awk 'NR > 1 { printf "、" } { printf "%s", $0 }'; }

done_steps=() # 每一步的結果，一步一行
bad=()        # 紅的那幾步
red_steps=()  # 同上，只有名字，不含測試那步（那步要列的是測試檔）
count=0       # 跑了幾步
tests_rc=""   # 測試那步的結束碼，沒跑是空的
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
copy="" # 有寫的話，輸出照樣印、另外抄一份到這個檔
together() {
  local rc=0 pipe="" to="" copier="" mark="==== 這一步印完了 $$-$RANDOM$RANDOM"
  if [ -n "$copy" ]; then
    pipe=$tmp/pipe
    rm -f "$pipe"
    mkfifo "$pipe" || return 1
    # 指令一結束就往同一條管線寫記號，抄到記號為止：前面印的一定抄完，不管機器多忙；
    # 步驟留下的背景程式還在印字也不等它，它的字不會擠掉最後給 AI 看的那幾行。
    # 一次抄一整行：印到一半、還沒換行的字，要等換行或這一步結束才看得到。
    LC_ALL=C stdbuf -oL sed -n -e "/$mark\$/{s///;/./p;q}" -e p < "$pipe" | tee "$copy" &
    copier=$!
    exec {to}> "$pipe"
  fi
  set -m
  # 步驟起的程式拿不到排隊的鎖檔代號：留在背景也不會把位置帶走（不能寫 exec "$@"：有的步驟是這支裡的函式）。
  if [ -n "$to" ]; then (queue_let_go; "$@") >&"$to" 2>&1 {to}>&- & else (queue_let_go; "$@") & fi
  group=$!
  set +m
  wait "$group" || rc=$?
  group=""
  if [ -n "$to" ]; then
    (echo "$mark" >&"$to") 2> /dev/null || true # 抄的那支先沒了就寫不進去，不能連這支一起停
    exec {to}>&-
    wait "$copier" || true
  fi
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
  wanted "$name" || return 0
  count=$((count + 1))
  echo "==== $name"
  queue_step "$name"
  if [ "$mode" = job ]; then
    copy=$tmp/said-$name # 最後要再列紅的那幾步
  fi
  together "$@" || rc=$?
  said=過
  if [ "$rc" -ne 0 ] && [ "$mode" = full ] && [ "$retry" != - ]; then
    echo "==== $name：第一次紅，再跑一次"
    rc=0
    together "$retry" "$@" || rc=$?
    if [ "$rc" -eq 0 ]; then said="第一次紅，再跑過了"; fi
  fi
  if [ "$name" = 測試 ]; then
    tests_rc=$rc
    if [ "$rc" -ne 0 ]; then note=$(which_red "$red"); elif [ "$said" != 過 ]; then note=$(which_red "$again"); fi
  fi
  if [ "$rc" -ne 0 ]; then
    said=紅
    bad+=("$name$note")
    if [ "$name" != 測試 ]; then red_steps+=("$name"); fi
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
  XDG_CONFIG_HOME=$config "${inside[@]}" bash scripts/test-parallel.sh "$@"
}
run_tests() {
  rm -f "$red" "$again" "$ran"
  if [ "$mode" = job ] && [ "$whole" = no ]; then
    rust_tests --leave "$leave" --only "$tmp/only-tests"
    return
  fi
  local less=()
  narrow
  rust_tests "${less[@]}"
}
# 這一台該跑的範圍，寫進呼叫的人的 less：分份、整套跑時第一次與整步重跑都照這組，分份的機器重跑時才不會改跑整套。
# job 只跑有關檔那條（run_tests 開頭）不照這組：整步重跑時改跑整套扣掉不跑的名單，說不出哪個檔紅時寧可多跑。
narrow() {
  if [ "$mode" = job ]; then less+=(--leave "$leave"); fi
  if [ -s "$tmp/skip" ]; then less+=(--skip "$tmp/skip"); fi
  if [ -s "$tmp/elsewhere" ]; then less+=(--elsewhere "$tmp/elsewhere"); fi
  if [ -n "$part" ] && [ "${part%/*}" != 1 ]; then less+=(--no-doc); fi
}
# 說得出是哪幾個檔紅，才只重跑那幾個；編譯失敗、文件範例沒過這種說不出檔名的，整步照第一次的範圍重跑，不能拿空名單當成過。
rerun_tests() {
  if [ -s "$red" ] && ! grep -qx '\*' "$red"; then
    mv "$red" "$again"
    rust_tests --only "$again"
  else
    rm -f "$red"
    local less=()
    narrow
    rust_tests "${less[@]}"
  fi
}
web_tests() { "${inside[@]}" node --test web/tests/*.test.mjs; }
# 測試名單：跟分岔點比，拿掉、改名、改成不跑的測試要在放行檔寫一行（scripts/test-guard.mjs 檔頭）。
# 比對程式用主分支那版（不是分岔點：分支比主分支舊時分岔點上還沒有它）：這次順手把它改鬆，對這次沒有用。
# 主分支那版讀不懂（結束碼 2）會卡住每個改動，連修它的也卡；只有這次改到比對程式時才改用自己的再比一次。
GUARD=(scripts/test-guard.mjs scripts/test-seconds.mjs)
test_names() {
  local main=${base:-origin/main} from prog=scripts/test-guard.mjs rc=0 file diff_rc=0
  from=$(git merge-base "$main" HEAD) || { echo "比不出跟 $main 的分岔點，不能當成過"; return 1; }
  if git cat-file -e "$main:scripts/test-guard.mjs" 2> /dev/null; then
    mkdir -p "$tmp/guard/scripts" || return 1
    for file in "${GUARD[@]}"; do
      git show "$main:$file" > "$tmp/guard/$file" || { echo "拿不到主分支那版的 $file"; return 1; }
    done
    prog=$tmp/guard/scripts/test-guard.mjs
  elif [ -f scripts/test-guard.mjs ]; then
    echo "主分支上還沒有比對程式，這次用自己的"
  else
    echo "這條分支還沒有比對程式，不比"
    return 0
  fi
  node "$prog" --base "$from" || rc=$?
  if [ "$rc" -eq 2 ] && [ "$prog" != scripts/test-guard.mjs ]; then
    git diff --quiet "$from" -- "${GUARD[@]}" || diff_rc=$?
    if [ "$diff_rc" -eq 1 ]; then
      echo "主分支那版讀不懂，這次用自己的（比對程式有改，審的人請看）"
      rc=0
      node scripts/test-guard.mjs --base "$from" || rc=$?
    fi
  fi
  return "$rc"
}
real_browser() {
  cargo build --locked -p foreman || return 1
  # 這支直接叫剛編好的開發版下指令，不經 cargo，跟 test-parallel.sh 一樣補「當成你本人」（見 .cargo/config.toml）。
  FOREMAN_TEST_AS="${FOREMAN_TEST_AS:-person}" "${inside[@]}" node scripts/web-check.mjs --foreman "${CARGO_TARGET_DIR:-target}/debug/foreman" --out target/web-shots-real
}

if [ "$list" = no ]; then mkdir -p "$out"; fi
left=() # 沒跑的，一件一行
# 一個都沒挑到時不叫：test-parallel.sh 碰到一個都不剩會當成名單寫錯。
rust_step() {
  # 文件裡的範例由第 1 份跑：只要有挑到測試，第 1 份就不會是空的（long-tests.mjs 的 split）。
  if [ "$none" = no ]; then step 測試 rerun_tests run_tests; elif [ -n "$part" ]; then left+=("這一份沒有要跑的"); else left+=("沒跑：Rust 測試，沒有跟這次改動有關的"); fi
}
# 瀏覽器檢查的另外兩種：自我檢查、接真的控制程式。
real_steps() {
  if [ "$ui" = yes ]; then step 瀏覽器檢查自己有沒有壞 same node scripts/web-check.mjs --self-test; fi
  if [ "$ui" = yes ] || [ "$data" = yes ]; then step 瀏覽器接真的控制程式 same real_browser; fi
  if [ "$ui$data" = nono ]; then left+=("沒跑：瀏覽器，沒改到畫面與送給它的資料"); elif [ "$ui" = no ]; then left+=("沒跑：瀏覽器另外兩種，沒改到畫面"); fi
}
# 排隊：near 要不要改跑 small 都判完了（改跑的那支走到這裡自己排）。full 不排（挑電腦閒時跑、測試那段另有一把鎖）；
# foreman 叫的那種只有它帶了 FOREMAN_CHECKS_HELD_BY（握著位置）才走這裡，不然是還不會握鎖的舊版 foreman，照舊不排，
# 免得排隊的時間算進那一格的時限。
if [ "$list" = no ] && [ "$mode" != full ] && { [ "$mode" != job ] || [ -n "${FOREMAN_CHECKS_HELD_BY:-}" ]; }; then
  queue_take "checks.sh $mode" || exit $? # 排滿上限還沒輪到是 75
fi
# 號碼牌（scripts/ticket.mjs）：這台同時最多幾件重活。本機檢查鎖之後才拿（先後見 ticket.mjs 檔頭），大檢查也拿；
# 這次拿到（0）就 export 自己的程序編號，裡面的編譯、截圖、整套測試認得這張不再拿；不用拿（3，外層已經有、張數 0 這類）環境照舊；
# 排滿或出錯（其他）照跑，並叫裡面的也別再排。
if [ "$list" = no ] && { [ "$mode" != job ] || [ -n "${FOREMAN_CHECKS_HELD_BY:-}" ]; }; then
  node scripts/ticket.mjs take --for "$BASHPID" --what "checks.sh $mode" && ticket_rc=0 || ticket_rc=$?
  case $ticket_rc in
    0) export FOREMAN_TICKET_HELD_BY=$BASHPID ;;
    3) ;;
    *) export FOREMAN_TICKET_SKIP=1 ;;
  esac
fi
if [ -n "$part" ]; then
  rust_step
elif [ "$kind" = real ]; then
  real_steps
elif [ -n "$kind" ]; then
  fake=(node scripts/web-check.mjs)
  if [ "$kind" != fake ]; then fake+=(--part "${kind#fake }"); fi
  if [ "$ui" = yes ]; then step 瀏覽器配假資料 same "${fake[@]}"; else left+=("沒跑：瀏覽器配假資料，沒改到畫面"); fi
else
  step 排版 - cargo fmt --all --check
  step 測試分類 - node scripts/long-tests.mjs --problems
fi
if [ -n "$part$kind" ]; then
  :
elif [ "$docs" = yes ]; then
  left+=("只改文件：其他步驟都沒跑")
else
  step clippy - cargo clippy --workspace --all-targets --locked -- -D warnings
  if [ "$mode" != full ]; then step 測試名單 - test_names; fi
  if [ "$light" = yes ]; then :
  elif [ "$tests" = yes ]; then rust_step
  elif [ "$mode" = full ]; then left+=("這一台沒跑：Rust 測試（由 rust 那 4 台跑）")
  else left+=("這一台沒跑：Rust 測試（公開的專案由另外幾台跑；私人的要在推之前的本機跑）"); fi
  step 控制程式行數 - bash scripts/control-lines.sh
  if [ "$light" = no ] && [ "$web" = yes ]; then step 網頁測試 same web_tests; fi
  if [ "$light" = yes ]; then :
  elif [ "$browser" = no ]; then
    if [ "$mode" = full ]; then left+=("沒跑：瀏覽器"); elif [ "$ui" = yes ]; then left+=("這一台沒跑：瀏覽器（公開的專案由另外幾台跑；私人的在本機與大檢查跑）"); fi
  else
    if [ "$ui" = yes ]; then step 瀏覽器配假資料 same node scripts/web-check.mjs; fi
    if [ "$mode" = full ] || [ "$mode" = job ]; then real_steps; fi
  fi
fi
# 只改文件時也寫：GitHub 那幾台照樣會跑，回報的 left 照樣列。
if [ "$light" = yes ]; then left+=("留給 GitHub：$(printf '%s\n' "${GITHUB_RUNS[@]}" | joined)"); fi

if [ "$list" = yes ]; then
  echo "會跑：$(printf '%s\n' "${names[@]}" | joined)"
  if [ ${#left[@]} -gt 0 ]; then printf '%s\n' "${left[@]}"; fi
  exit 0
fi

if [ ${#bad[@]} -eq 0 ]; then
  last=全過
  if [ -n "$part" ]; then last="第 ${part%/*} 份過（共 ${part#*/} 份）"; fi # 只是一部分，不能被當成整輪過了
  if [ -n "$kind" ]; then last="瀏覽器這一種過（$kind）"; fi
  if [ "$light" = yes ]; then last="排版與語法都過（測試在 GitHub 跑）"; fi
else
  last="紅：$(printf '%s\n' "${bad[@]}" | joined)"
fi
done_steps+=("${left[@]}")
printf '%s\n' "${done_steps[@]}" "$last" > "$out/result.txt.new"
mv "$out/result.txt.new" "$out/result.txt"
echo "==== 結果"
cat "$out/result.txt"
if [ "$mode" != job ]; then
  [ ${#bad[@]} -eq 0 ]
  exit
fi

# 以下只有 foreman 叫的時候：寫回報。
# 紅的名字，一行一個。
{
  if [ ${#red_steps[@]} -gt 0 ]; then printf '%s\n' "${red_steps[@]}"; fi
  if [ "${tests_rc:-0}" -ne 0 ]; then
    if [ -s "$red" ]; then grep -vx '\*' "$red"; fi
    if [ ! -s "$red" ] || grep -qx '\*' "$red"; then
      # 說不出是哪個檔：這次點名的都當成還紅。foreman 重跑後只看點名的名字在不在，不列就等於說它們過了。
      echo "$NONAME"
      cat "$tmp/only-tests"
    elif [ "$only" = yes ] && [ "$whole" = yes ]; then
      # 整步重跑還有紅的，不管紅的是誰，點名的這一個都沒過。
      echo "$NONAME"
    fi
  fi
} | awk '!seen[$0]++' > "$tmp/reds" || refuse "紅的名單沒寫全，不能當成過"
# 紅了幾步，名單至少要有幾行。少了就是沒寫好（例如磁碟滿了），不能拿去說「沒有紅的」。
[ "$(wc -l < "$tmp/reds")" -ge ${#bad[@]} ] || refuse "紅的名單沒寫全，不能當成過：紅了 ${#bad[@]} 步"
: > "$tmp/skipped"
if [ -e "$tmp/no-systemd" ]; then
  # 不是程式的問題。第一次跑：回報 0 個，foreman 會停下等人。重跑時回報 0 個的話，AI 看到的是第一次的輸出，
  # 會去修沒壞的東西；不寫回報，附給它的才是這一次的最後幾行。
  echo "==== 私用 systemd 起不來，不是程式的問題：$(cat "$tmp/no-systemd")"
  [ "$only" = no ] || exit 2
  : > "$tmp/reds"
  total=0
else
  # 參數或名單不對時 test-parallel.sh 回 2，原因在上面它印的那行。
  if [ "${tests_rc:-0}" -eq 2 ]; then refuse "測試沒有跑：$(tail -n 3 "$tmp/said-測試")"; fi
  if [ -n "$tests_rc" ] && [ -s "$ran" ]; then
    files=$(cat "$ran")
  elif [ -n "$tests_rc" ] && { [ "$tests_rc" -eq 0 ] || [ -s "$red" ]; }; then
    refuse "測試那步跑完了，卻沒寫跑了幾個測試檔（$ran），不能當成過"
  else
    files=$(grep -c / "$tmp/reds") # 編譯失敗、這次沒跑測試那步：不知道有幾個，用列得出名字的
  fi
  cat "$tmp/left-out" > "$tmp/skipped"
  total=$((files + count + $(wc -l < "$tmp/skipped")))
fi
gone=$(if [ "$light" = yes ]; then printf '%s\n' "${GITHUB_RUNS[@]}"; fi | jq -Rsc 'split("\n") | map(select(. != ""))') || refuse "寫不出回報"
jq -n --argjson total "$total" --rawfile red "$tmp/reds" --rawfile skipped "$tmp/skipped" --argjson left "$gone" '
  def names: split("\n") | map(select(. != ""));
  { format: 1, total: $total, red: ($red | names), skipped: ($skipped | names) } + if $left == [] then {} else { left: $left } end' > "$report.new" || refuse "寫不出回報"
mv "$report.new" "$report" || refuse "寫不出回報"
[ -s "$tmp/reds" ] || exit 0

# foreman 只把最後 20 行給 AI：這裡最多 18 行，再列一次紅的是哪幾個、各自最後幾行。
n=$(wc -l < "$tmp/reds")
shown=$((n > 5 ? 5 : n))
echo "==== 紅的 $n 個：$(joined < "$tmp/reds")"
while IFS= read -r name; do
  case "$name" in
    */*) log=target/test-logs/${name//\//__}.log ;;
    "$NONAME") log=$tmp/said-測試 ;;
    *) log=$tmp/said-$name ;;
  esac
  echo "-- $name"
  if [ -f "$log" ]; then grep -av '^[[:space:]]*$' "$log" | tail -n $((17 / shown - 1)); fi
done < <(head -n "$shown" "$tmp/reds")
exit 1
