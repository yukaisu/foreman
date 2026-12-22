#!/usr/bin/env bash
# 合進 main 那輪用：這份內容在 PR 上已經整套跑過而且全過，就在 $GITHUB_OUTPUT 寫 same=true，ci.yml 後面各步不再跑。
# 判不出來一律照跑：任何一項查不到、對不上、gh 出錯，都只印原因、不寫 same=true。結束碼永遠是 0。
# 五項都成立才算：①剛好一個 PR 合成這個提交 ②檔案內容（tree）跟 PR 最後一版一模一樣
# ③合併前的 main 已經在 PR 裡（PR 那輪測的就是合起來的內容，不是舊的 main 加上 PR；靠 ci.yml 只收目標是 main 的 PR）
# ④PR 那一版沒有紅的一輪、也沒有哪一輪按過 Re-run（重跑變綠時，GitHub 只留最後的綠，看不到前面紅過），而且有一輪 test 全過、每一步都真的跑了（跳過不算；草稿那輪整關跳過，不會被當成過）
# ⑤不是手動重跑。
# ci.yml 之後多了「PR 上本來就會跳過」的步驟時，④的排除名單要一起加，不然會變成每次都照跑（安全，但沒省到）。
set -uo pipefail
repo=${GITHUB_REPOSITORY:-} sha=${GITHUB_SHA:-}
full() { echo "照跑整套：$1"; exit 0; }
[ "${GITHUB_EVENT_NAME:-}" = push ] || full "不是合進 main 那輪"
[ "${GITHUB_RUN_ATTEMPT:-}" = 1 ] || full "手動重跑"
[ -n "$repo" ] && [ -n "$sha" ] || full "不知道是哪個提交"

# 剛合併時 GitHub 可能還查不到是哪個 PR，隔幾秒再查，最多三次。
# 多等 10 秒比照跑整套的 8 分鐘便宜；常印「找不到剛好一個 PR」、事後卻查得到時，才加次數。
pr=""
for wait in 0 5 5; do
  sleep "$wait"
  pr=$(gh api "repos/$repo/commits/$sha/pulls" \
    --jq ".[] | select(.merge_commit_sha == \"$sha\" and .merged_at != null) | \"\(.number) \(.head.sha)\"") || full "查 PR 時 gh 出錯"
  [ -n "$pr" ] && break
done
[ "$(printf '%s\n' "$pr" | grep -c .)" = 1 ] || full "找不到剛好一個 PR 合成這個提交"
read -r number head <<< "$pr"

now=$(gh api "repos/$repo/git/commits/$sha" --jq '"\(.tree.sha) \(.parents[0].sha)"') || full "讀不到這個提交"
read -r tree before <<< "$now"
pr_tree=$(gh api "repos/$repo/git/commits/$head" --jq .tree.sha) || full "讀不到 PR #$number 最後一版"
[ -n "$tree" ] && [ "$tree" = "$pr_tree" ] || full "內容跟 PR #$number 最後一版不一樣"
behind=$(gh api "repos/$repo/compare/$before...$head" --jq .behind_by) || full "比不出 PR #$number 有沒有落後 main"
[ "$behind" = 0 ] || full "PR #$number 合併時落後 main，測的不是合起來的內容"

runs=$(gh api "repos/$repo/actions/runs?head_sha=$head&event=pull_request&per_page=100" \
  --jq '.workflow_runs[] | select(.path == ".github/workflows/ci.yml") | "\(.conclusion) \(.run_attempt) \(.head_sha) \(.id)"') || full "查不到 PR #$number 的檢查"
case "$runs" in *failure* | *timed_out*) full "PR #$number 最後一版有一輪是紅的" ;; esac
printf '%s\n' "$runs" | awk -v h="$head" 'NF && ($2 != 1 || $3 != h) { bad = 1 } END { exit bad }' ||
  full "PR #$number 有一輪按過 Re-run，或查到的不是最後一版"
for run in $(printf '%s\n' "$runs" | awk '$1 == "success" { print $4 }'); do
  # 「省一輪」那步在 PR 上本來就不跑，不看；其他有一步不是 success 就不算。
  ok=$(gh api "repos/$repo/actions/runs/$run/jobs" --jq '[.jobs[] | select(.name == "test" and .conclusion == "success")
      | [.steps[] | select(.name | startswith("省一輪") | not)]
      | select(any(.name == "測試") and all(.conclusion == "success"))] | length') || full "讀不到 PR #$number 那輪的步驟"
  if [ "$ok" = 1 ]; then
    url="https://github.com/$repo/actions/runs/$run"
    echo "same=true" >> "$GITHUB_OUTPUT"
    said="內容跟 PR #$number 最後一版一模一樣，那一版整套已全過：$url"
    echo "這次沒有重跑測試。$said" >> "$GITHUB_STEP_SUMMARY"
    echo "::notice title=這次沒有重跑測試::$said"
    exit 0
  fi
done
full "PR #$number 最後一版沒有整套真的跑過而且全過的一輪"
