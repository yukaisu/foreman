#!/usr/bin/env bash
# 印出控制程式現在幾行。算法只有這一份，別處要這個數字就跑這支，不另外抄。
# 算的是 git 管著的各 crate 的 src/ 底下所有 .rs；測試都在各 crate 的 tests/，所以這個數字不含測試。
# 樣式要帶 :(glob)：不帶的話 git 的 * 會跨資料夾，連 crates/<x>/tests/src/ 底下的也算進來。
set -euo pipefail
cd "$(dirname "$0")/.."
# 先把結果收進變數：git 失敗時整支在這裡停，不會印出一個假的 0。
files=$(git ls-files ':(glob)crates/*/src/**/*.rs')
lines=$(printf '%s\n' "$files" | xargs -r cat | wc -l)
if [ "$lines" -eq 0 ]; then
  echo "沒數到控制程式：crates/*/src/ 底下沒有 git 管著的 .rs" >&2
  exit 1
fi
echo "控制程式行數：$lines"
