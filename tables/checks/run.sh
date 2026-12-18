#!/usr/bin/env bash
# 專案沒用 foreman project set <專案> --checks <腳本> 登記檢查腳本時，才跑這一支。
# 它不知道專案怎麼測，所以回報「共 0 個」：跑檢查那格照判法停下等你（README「檢查腳本怎麼回報」的「怎麼判」）。
# 刻意不讓 AI 自己挑一支來跑：專案裡的腳本 AI 改得到，等於讓它自己出題自己改。
set -euo pipefail
echo "這個專案沒登記檢查腳本：foreman project set <專案> --checks <腳本>"
if [ -n "${FOREMAN_REPORT:-}" ]; then
  printf '{"format":1,"total":0,"red":[],"skipped":[]}\n' > "$FOREMAN_REPORT"
fi
