# 你在 foreman 的工作裡時

先跑 `echo "$FOREMAN_JOB"`：印出數字，就是 foreman 在背景派你來做的，只看這一節，不看下面〈foreman 開 PR 的步驟〉。印空的，只看這一節最後的〈改到一半時〉與〈寫 Rust 時〉，這一節其他的跳過。

- 不提交、不推、不開 PR、不標可以審：你做完之後由 foreman 做。
- 交出去之前跑這幾樣，都過才交：
  - `cargo fmt --all --check`
  - `cargo clippy --workspace --all-targets --locked -- -D warnings`
  - 改到的測試檔，一次一個：`cargo test --locked -p foreman --test all <檔名>::`（自己編成一支的用 `--test <檔名>`，名單在 `crates/foreman/Cargo.toml`）；`crates/foreman-core/tests/` 的每個檔都自己編成一支，用 `cargo test --locked -p foreman-core --test <檔名>`
  - 改到 `web/` 時：`node --test web/tests/*.test.mjs`
- 加了測試檔：在 `scripts/long-tests.mjs` 的 `TESTS` 加一列，寫改到哪些程式才跑它（怎麼寫見 README〈加測試檔〉那段）。沒寫的檢查會紅。
- 不用跑整套，也不用跑 `scripts/checks.sh`：你交出去之後會自動檢查，紅的會退回來給你。專案公開時跑檢查那一格只查排版和語法，測試在 GitHub 跑；兩邊紅的都會退回來。
- 測試說連不到系統服務（`Failed to connect to bus`、`systemd-run` 失敗）：前面加 `bash scripts/own-systemd.sh` 再跑一次，例如 `bash scripts/own-systemd.sh cargo test --locked -p foreman --test all worker_kill::`。`scripts/checks-leave.txt` 列的那幾支這樣也跑不了，不用管它們。
- 要畫面截圖：`node scripts/web-check.mjs --out <資料夾>`。這台一次只跑一份真瀏覽器檢查：前面有人在跑時它自己排隊、每分鐘印前面是誰，輪到就開始，不用自己包排隊。它也會先拿號碼牌（見〈改到一半時〉）。

## 改到一半時

寫的人自己照做；審程式的人看不到你中間跑了什麼，不審這段。

- 改到一半想知道寫得對不對（型別、借用、少了 `use`），跑 `cargo check --workspace --locked`：只檢查、不產出執行檔，改一行之後幾秒就好，編整套測試要二十秒上下。改到測試檔，或改了測試會用到的函式、型別長什麼樣（名稱、參數、回傳型別、欄位、拿掉 `pub`）時，加 `--all-targets` 連測試一起檢查：會慢一些，最慢跟編測試差不多。
- 要跑測試時才編測試，只跑要跑的那個檔：`cargo test --locked -p foreman --test all <檔名>::`（自己編成一支的用 `--test <檔名>`，名單在 `crates/foreman/Cargo.toml`）；`crates/foreman-core/tests/` 的檔用 `cargo test --locked -p foreman-core --test <檔名>`。`-p foreman --test all` 那道會把合成一支的測試整支編一次（二十秒上下），所以只在真的要跑測試時用；不為了確認語法去編測試：`cargo test --no-run`、`cargo build --tests` 一樣是在編測試，也不用它們確認語法。
- 指令輸出出現「排號碼牌」是在排隊，不是卡住：這台同時最多 3 件編譯、測試、檢查、截圖，輪到會自己開始（README〈號碼牌：這台同時最多幾件重活〉）。排隊的時間會算進你自己套的 `timeout`，別套太短；要等很久就改用背景跑。

## 寫 Rust 時

寫的人照做。審程式的人看到違反，算「中度」、退回重改，不當成寫法偏好放過。clippy 抓得到的不列在這裡。

- 編譯器抱怨資料歸誰、活多久時，先想該由誰持有、別人是借用還是拿走，再決定要不要 `clone`。不拿 `clone` 來消掉錯誤。
- 呼叫的人要依錯誤種類做不同的事，就用 enum 分種類，不比對錯誤文字。文字只給人看。
- 改到舊的文字錯誤那一段時，順手換成種類；只換改到的那一段。已經存下來的舊紀錄要照樣讀得懂。
- 加 `Mutex` 前，先說得出哪兩條執行緒要共用這份資料。說不出來就不要加，改用傳參數。
- 函式超過 100 行，拆成每一段都叫得出名字的幾個函式；不為了湊行數切成「前半、後半」。
- 要替 clippy 開例外，用 `#[expect(…, reason = "…")]` 掛在那一個函式或那一行，不整個檔放開。原因寫這裡為什麼不適用，不寫「先讓它過」。

# foreman 開 PR 的步驟

PR 上跑的是小檢查（`.github/workflows/ci.yml`，只跑跟改動有關的，分 9 台同時跑），合進 main 之後攢一批跑大檢查（`full.yml`，全部跑一遍，分 9 台約 10 分鐘；攢滿 10 件還沒測過的合併、或最近一輪紅時下一件合進來才自動跑，上版前手動叫一輪；可能在 GitHub，也可能在自己的電腦跑，看 `node scripts/batch.mjs status` 就好）。PR 在「草稿」狀態時小檢查整個跳過，標成可以審才跑，所以開 PR 照下面走。

repo 是公開還是私人，做法不一樣：

- **公開**：GitHub 不扣分鐘，每一輪會把該跑的後端測試與瀏覽器檢查跑完。本機只查排版和語法，測試交給 GitHub，GitHub 那輪跟審查同時進行。
- **私人**：每跑一輪就扣帳號的分鐘數，GitHub 不跑後端測試與瀏覽器檢查，所以推之前要先在本機跑完整的小檢查，審查沒問題才開 GitHub 那輪。

不用自己記是哪一種：`gh repo view --json isPrivate` 查得到，下面第 2 步的指令也會自己分。

1. **開 PR 一律帶 `--draft`**：`gh pr create --draft --title … --body-file …`。
2. **每次推之前，在本機跑** `bash scripts/checks.sh near`，結束碼 0 才推。它自己排隊（整台一次只跑一條），不用在外面包 `flock`；前面有人時每分鐘印前面是誰，排滿 4 小時沒輪到結束碼 75，照實回報。
   - 公開時它只查排版、測試分類、clippy、測試名單、行數這五樣，測試、網頁測試、瀏覽器由 GitHub 跑，最後一行是「排版與語法都過（測試在 GitHub 跑）」。
   - 私人時（或變數 `PR_TESTS` 設成 `no`、查不到、改到檢查本身）它自己改跑完整的小檢查，並印原因；私人時 GitHub 那輪不跑後端測試與瀏覽器檢查，這次沒跑就等於合併前沒人跑過。改到檢查本身（`.github/`、`checks.sh` 那幾支）時照樣在這台跑完：不然改鬆的檢查會在 GitHub 上放水。
   - 這台跑完整的小檢查時（上一點那幾種情況）紅了：先看紀錄，確認跟這次的改動無關，才單獨重跑紅的那一支，最多一次，並把原因寫進 PR。單獨重跑只是先確認：過了還是要再跑一次整套的 `bash scripts/checks.sh near`，結束碼 0 才推；單獨重跑或整套又紅在同一處，就停下查，先照第 5 步看是不是 main 本來就壞。`Transport endpoint is not connected` 是同一台電腦上別的程式（多半是別的分支在跑測試）暫時搶走了使用者層 systemd 的連線，也照這樣重跑。瀏覽器檢查紅的，單獨重跑照 README〈用假資料看畫面〉「只想重跑其中一段」那段與它後面那段。
   - 同一份內容跑過就不用再跑（鎖住的驗收裡有它時，那一次就算）。它跟 `origin/main` 比，久沒更新就先 `git fetch origin`。它會把每一步都跑完再一起列哪幾步紅；只想看會跑什麼加 `--list`。
   `cargo`、`node` 直接跑，不用先查、也不要在指令前接 `PATH`。某一道真的回 `command not found`（例如重啟過的背景對話）才補，只補在那一道前面：`cargo` 在 `~/.cargo/bin`，`node` 在 `~/.nvm/versions/node/` 底下最新版的 `bin`。`checks.sh` 中途印出 `command not found` 也算：停掉、補了再重跑。
   另外要 `jq`，改到畫面時還要 playwright，也要找得到。補了還找不到就停下回報。
3. **什麼時候標成可以審**：
   - **公開**：送審的同時就標成可以審，讓 GitHub 那輪跟審查一起跑，不用等一邊完才開始另一邊。免審的小改動推完就標。
   - **私人**：審查沒剩問題時才標成可以審（免審的小改動是驗收跑完時），省分鐘數。

   兩種都用下面的等法等結果，結束碼 0 才算 CI 過。結束碼 3 是有幾台沒跑：推之前那次 `near` 跑的是完整的小檢查（最後一行「全過」）就算過，不是就跑 `bash scripts/checks.sh small`，全過才算。**合併前要的一樣：最後一版審過，而且那一版的檢查綠了**，缺一個都不標可合併。被權限擋下就停、不換寫法繞，請使用者在 PR 頁按〔Ready for review〕，按完照等法接著等。
4. 標成可以審之後不再是草稿，GitHub 每推一次都會自動跑：修完審查意見、第 2 步過了就推，推完用下面的等法等新的那一輪。舊的那輪會自己停掉。
5. **落後 main 不用更新**：別人先合了，照合。只有兩種情況才把 main 併進來再推：有文字衝突，或小檢查紅在 main 本來就壞的地方。
   後面那種：小檢查紅在自己沒碰的檔時，先用 `node scripts/batch.mjs status` 看 main 的大檢查：最近一輪紅在同一個地方，就是 main 壞了，等修正合進 main，把 main 併進來再推；在 GitHub 按重跑沒有用，重跑的還是原本那份內容。
   沒寫紅、但列出「還沒有綠的」，是還沒測到、還不知道：手動叫一輪（照 README〈大檢查〉那節的表，看現在是在 GitHub 還是自己的電腦跑），用背景指令等它跑完再看，不要先去修自己沒碰的檔。
6. **寫計畫時，驗收指令寫 `bash scripts/checks.sh near`**，不寫整套：公開時它只查排版和語法（驗收時這台不跑測試），測試由 GitHub 跑；私人時它自己跑完整的。整套由合併後的大檢查跑。
7. **目標是 `rc/` 的 PR 是急修**：照 README〈急修：只把一個修正換上正式版〉走。用 rebase 合，不用 squash：squash 會弄丟「從哪一筆挑過來」那行，那條 rc 就不能用了。

## 標可以審後的等法

直接查這顆提交的檢查結果，不看 `gh pr checks`：草稿那輪留下的「跳過」有時比真的跑的那輪晚開始，它就一直只列「跳過」。拿 `bash scripts/checks.sh names` 印的那幾台逐台核對，只有 `test` 一台綠、其他跳過不算綠。在這條分支的資料夾裡、推完之後，用背景指令跑（最久 40 分鐘），印 `CI 綠了`、結束碼 0 才算過；結束碼 1 是紅了或等不到，3 是有幾台沒跑（處理法見上面第 3 步）：

```
names=$(bash scripts/checks.sh names) && [ -n "$names" ] || { echo "列不出該跑哪幾台（要在這條分支的資料夾裡跑）：停下回報，不標可合併、不合併" >&2; exit 1; }
want=$(printf '%s\n' "$names" | jq -Rsc 'split("\n") | map(select(. != ""))')
gh pr ready <N>
head=$(git rev-parse HEAD); seen=
skipped() { echo "這幾台沒跑：$1。推之前這台沒跑過整套的 checks.sh small，就跑 bash scripts/checks.sh small，全過才算" >&2; exit 3; }
for i in $(seq 240); do
  s=$(gh api "repos/{owner}/{repo}/commits/$head/check-runs?per_page=100" --jq "$want"' as $want | .check_runs as $all | [$all[] | select(.conclusion != "skipped")] | if length == 0 then "none" elif any(.[]; .status != "completed") then "running" elif any(.[]; .conclusion != "success") then "red" else (($want - [.[].name]) | join("、")) as $miss | if $miss == "" then "ok" elif any($all[]; .conclusion == "skipped") then "skip:" + $miss else "missing:" + $miss end end' 2>/dev/null) || s=none
  [ "$s" = none ] || seen=1
  case "$s" in
    ok) echo "CI 綠了：$head"; exit 0 ;;
    red) echo "CI 紅了：$head。沒過的列在下面；是 cancelled、又有較新的一輪時，以較新的為準" >&2
      gh api "repos/{owner}/{repo}/commits/$head/check-runs?per_page=100" --jq '.check_runs[] | select(.conclusion != "success" and .conclusion != "skipped") | "\(.name) \(.conclusion) \(.html_url)"' >&2
      exit 1 ;;
    skip:*) skipped "${s#skip:}" ;;
    missing:*) [ "$i" -lt 90 ] || skipped "${s#missing:}" ;;
    none) [ -n "$seen" ] || [ "$i" -lt 90 ] || { echo "等了 15 分鐘，$head 還沒有檢查（沒推上去、GitHub 沒開工，或一直連不上）：停下回報，不標可合併、不合併" >&2; exit 1; } ;;
  esac
  sleep 10
done
echo "等了 40 分鐘 CI 還沒跑完：停下回報，不標可合併、不合併" >&2; exit 1
```
