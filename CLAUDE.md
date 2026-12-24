# foreman 開 PR 的步驟

GitHub 的自動檢查（`.github/workflows/ci.yml`）每跑一輪就扣帳號的分鐘數。PR 在「草稿」狀態時那一關整個跳過，標成可以審才跑，所以開 PR 照下面走。

1. **開 PR 一律帶 `--draft`**：`gh pr create --draft --title … --body-file …`。
2. **草稿期間每次推之前，在本機把自動檢查跑一遍**：照 `.github/workflows/ci.yml` 裡 `test` 那關的各步執行（「省一輪」「裝編譯器」「打開使用者層 systemd」三步是給 GitHub 機器的，跳過；其他步驟條件裡的 `steps.same…` 本機不用管，當成要跑）。不要把指令抄在這裡，以 ci.yml 為準。
   同一份內容只跑一遍：這一版要送審查、或已經標成可以審時，有鎖住的驗收就跑驗收當這一遍，ci.yml 有、驗收沒列的步驟補跑；還在改到一半的推照 ci.yml 跑。
   先跑 `command -v cargo; command -v node`，兩個都印出路徑就不用補。要分開查：寫成 `command -v cargo node` 時只要找到一個就算成功。
   有一個沒印出路徑（例如重啟過的背景對話）才跑：
   `export PATH="$HOME/.cargo/bin:$(ls -d "$HOME"/.nvm/versions/node/*/bin 2>/dev/null | sort -V | tail -1):$PATH"`
   `bash scripts/test-parallel.sh` 要 `jq`，也要找得到。加完還找不到就停下回報。
   ci.yml 裡條件有 `!cancelled()` 的步驟是「前面紅了後面照跑」，本機也一樣把各步都跑完再看全部問題，不要遇到第一個紅就停。
3. **準備標可合併之前才標成可以審**（要審的線是審查沒剩問題時；免審的小改動是驗收跑完時），用下面的等法，結束碼 0 才算 CI 過。被權限擋下就停、不換寫法繞，請使用者在 PR 頁按〔Ready for review〕，按完照等法接著等。
4. 標成可以審之後不再是草稿，GitHub 每推一次都會自動跑；推之前仍先在本機跑一遍（照第 2 步，跑驗收那一種），再用下面的等法等結果。

## 標可以審後的等法

直接查這顆提交的檢查結果，不看 `gh pr checks`：草稿那輪留下的「跳過」有時比真的跑的那輪晚開始，它就一直只列「跳過」。在這條分支的資料夾裡、推完之後，用背景指令跑（最久 40 分鐘），印 `CI 綠了`、結束碼 0 才算過：

```
gh pr ready <N>
head=$(git rev-parse HEAD); seen=
for i in $(seq 240); do
  s=$(gh api "repos/{owner}/{repo}/commits/$head/check-runs" --jq '[.check_runs[] | select(.conclusion != "skipped")] | if length == 0 then "none" elif any(.[]; .status != "completed") then "running" elif all(.[]; .conclusion == "success") then "ok" else "red" end' 2>/dev/null) || s=none
  [ "$s" = none ] || seen=1
  case "$s" in
    ok) echo "CI 綠了：$head"; exit 0 ;;
    red) echo "CI 紅了：$head。沒過的列在下面；是 cancelled、又有較新的一輪時，以較新的為準" >&2
      gh api "repos/{owner}/{repo}/commits/$head/check-runs" --jq '.check_runs[] | select(.conclusion != "success" and .conclusion != "skipped") | "\(.name) \(.conclusion) \(.html_url)"' >&2
      exit 1 ;;
    none) [ -n "$seen" ] || [ "$i" -lt 90 ] || { echo "等了 15 分鐘，$head 還沒有檢查（沒推上去、GitHub 沒開工，或一直連不上）：停下回報，不標可合併、不合併" >&2; exit 1; } ;;
  esac
  sleep 10
done
echo "等了 40 分鐘 CI 還沒跑完：停下回報，不標可合併、不合併" >&2; exit 1
```
