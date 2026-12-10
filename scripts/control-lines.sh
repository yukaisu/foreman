#!/usr/bin/env bash
# 印出控制程式與網頁後端現在各幾行。算法只有這一份，別處要這兩個數字就跑這支，不另外抄。
# 算的是 git 管著的各 crate 的 src/ 底下所有 .rs；測試都在各 crate 的 tests/，所以數字不含測試。
# 網頁後端放哪還沒定，這兩個位置都算網頁後端、不算進控制程式：crates/foreman-web/src/ 底下全部，
# 以及 crates/foreman/src/web/ 底下全部加 crates/foreman/src/web.rs。放到第三種位置時這支不會發現，
# 會被算進控制程式：那時同一張 PR 改這裡的 web_re。
# 樣式要帶 :(glob)：不帶的話 git 的 * 會跨資料夾，連 crates/<x>/tests/src/ 底下的也算進來。
#
# 帶 --detail 再列控制程式每一塊各幾行：每個 crate 的 src/ 底下第一層每個檔或資料夾算一塊
# （crates/foreman-core/src/decide.rs、crates/foreman/src/worker/ 這樣），由大到小，
# 最後一行「各塊合計：N」，N 等於第一行。網頁後端不分塊（第二行已經是它的總數）。
set -euo pipefail
cd "$(dirname "$0")/.."
detail=no
case "${1:-}" in
  "") ;;
  --detail) detail=yes ;;
  *)
    echo "不認得的參數：$1（只收 --detail）" >&2
    exit 2
    ;;
esac
if [ $# -gt 1 ]; then
  echo "參數太多：只收一個 --detail" >&2
  exit 2
fi
# 先把結果收進變數：git 失敗時整支在這裡停，不會印出一個假的 0。
files=$(git ls-files ':(glob)crates/*/src/**/*.rs')
web_re='^crates/foreman-web/src/|^crates/foreman/src/web/|^crates/foreman/src/web\.rs$'
# grep 一行都沒挑到時結束碼是 1，那是正常的（例如還沒有網頁後端），不讓整支停。
control=$(printf '%s\n' "$files" | { grep -Ev "$web_re" || true; } | { grep -v '^$' || true; })
web=$(printf '%s\n' "$files" | { grep -E "$web_re" || true; })
count() { printf '%s\n' "$1" | { grep -v '^$' || true; } | xargs -r cat | wc -l; }
lines=$(count "$control")
if [ "$lines" -eq 0 ]; then
  echo "沒數到控制程式：crates/*/src/ 底下沒有 git 管著的 .rs" >&2
  exit 1
fi
echo "控制程式行數：$lines"
if [ -z "$web" ]; then
  echo "網頁後端行數：0（還沒有網頁後端）"
else
  echo "網頁後端行數：$(count "$web")"
fi
if [ "$detail" = yes ]; then
  while IFS= read -r f; do
    n=$(wc -l < "$f")
    block=$(printf '%s' "$f" | awk -F/ '{ if (NF > 4) print $1 "/" $2 "/" $3 "/" $4 "/"; else print $0 }')
    printf '%s\t%s\n' "$block" "$n"
  done <<< "$control" |
    awk -F'\t' '{ sum[$1] += $2 } END { for (b in sum) printf "%d\t%s\n", sum[b], b }' |
    sort -t "$(printf '\t')" -k1,1nr -k2,2 |
    awk -F'\t' '{ printf "  %s：%d\n", $2, $1; total += $1 } END { printf "各塊合計：%d\n", total }'
fi
