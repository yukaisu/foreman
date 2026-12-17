#!/usr/bin/env bash
# 示範用的檢查腳本，真的內容等照這份表跑之前再寫。結束碼 0 是過，其他是不過。
#
# 程式用三個環境變數跟腳本講話（說明在 README「檢查腳本怎麼回報」）：
#   FOREMAN_REPORT  把回報寫到這個檔：共幾個測試、哪幾個紅、跳過哪幾個
#   FOREMAN_CHECKS  只跑這幾種檢查（步驟表 pick 的 run），空白隔開；空的就全跑
#   FOREMAN_ONLY    一個檔，一行一個測試名，只重跑這幾個；沒設就不限
set -euo pipefail
echo "示範：還沒有真的檢查"
if [ -n "${FOREMAN_REPORT:-}" ]; then
  printf '{"format":1,"total":0,"red":[],"skipped":[]}\n' > "$FOREMAN_REPORT"
fi
