#!/usr/bin/env bash
# 印出控制程式現在幾行。算法只有這一份，別處要這個數字就跑這支，不另外抄。
# 算的是 git 管著的 src/ 底下所有 .rs（git 的樣式裡 * 會跨資料夾）；
# 測試都在 tests/、不在 src/，所以這個數字不含測試。
set -euo pipefail
cd "$(dirname "$0")/.."
# 先把結果收進變數：git 失敗時整支在這裡停，不會印出一個假的 0。
files=$(git ls-files 'src/*.rs')
lines=$(printf '%s\n' "$files" | xargs -r cat | wc -l)
echo "控制程式行數：$lines"
