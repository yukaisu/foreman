# foreman
常駐的開發流程控制程式（Rust）

| 你要做的事 | 照哪一節做 |
|---|---|
| 把程式編起來、跑測試 | 建置與測試 |
| 查一份步驟表寫得對不對 | 查一份步驟表 |
| 寫好的步驟表先用假工作走一遍，看條件與退回路線對不對 | 先用假工作走一遍 |
| 寫一份新的步驟表 | 步驟表怎麼寫 |
| 開一件工作、叫它開始、看它停在哪 | 用指令操作工作 |
| 步驟表改了新版：新工作才用新版、先讓幾件試用、看每一版有幾件還沒結束 | 發布步驟表與試用版 |
| 步驟表改了新版：看兩版差在哪、把還沒結束的舊工作換到新版、換錯了換回 | 步驟表換版：把舊工作換到新版 |
| 步驟表改了新版：讓 AI 逐件判斷舊工作怎麼換、看它的判斷與換完的報告 | 步驟表改版：讓 AI 逐件判斷舊工作 |
| 加一個外部套件 | 加外部套件 |
| 替資料檔加欄位或加表 | 資料檔 |
| 手動跑一次工人、看假 AI 會演什麼、列出或收掉系統裡的工人 | 工人 |
| 看工人被砍掉、卡住時控制程式怎麼處理，試一次真的砍 | 工人（控制程式怎麼看著工人） |
| 看控制程式現在幾行 | 控制程式行數 |
| 在終端機跑巡查，讓工作自己往下走 | 巡查（在前景跑） |
| 讓巡查開機自己起、被砍掉系統自己起回來 | 巡查（裝成常駐服務） |
| 換新版程式之前先試跑，確定新版開得了現在的資料檔 | 巡查（換新版之前先試跑） |
| 看控制程式怎麼領要做的事、被砍掉怎麼接著走 | 巡查 |
| 在本機打開新首頁、檢查畫面 | 新首頁 |
| 看畫面跟後端之間的資料長什麼樣 | `web/format/README.md`（另一份檔） |

程式分兩個 crate：`crates/foreman-core` 只看輸入算答案（不碰檔案、時鐘、資料庫），`crates/foreman` 是執行檔。

## 建置與測試

需要 [rustup](https://rustup.rs)。編譯器版本寫在 `rust-toolchain.toml`，先照它裝好：

```
rustup toolchain install
cargo --version
```

`cargo --version` 應該印 `cargo 1.100.1` 開頭的一行。接著在 repo 根目錄：

```
cargo build --workspace --locked
cargo test --workspace --locked
```

`cargo build` 成功時最後一行是 `Finished`；`cargo test` 每一組最後一行是 `test result: ok.`。

GitHub 上的自動檢查改跑 `bash scripts/test-parallel.sh`：跑的測試一樣，但好幾個測試檔同時跑（上限寫在腳本開頭），整套快很多；成功時最後一行是「N 個測試檔：N 過、0 不過；…」。本機想快也可以用它（要先裝 `jq`，只在 Linux 上跑過）。

PR 在「草稿」狀態時，GitHub 上的自動檢查會整關跳過（PR 頁顯示 `test — Skipped`），標成「Ready for review」才跑；合進 main 那次照跑。所以開 PR 請先開成草稿（`gh pr create --draft`），草稿期間改在本機跑上面那兩行，改好要送審再標成可以審（`gh pr ready <PR 編號>`，或在 PR 頁按〔Ready for review〕）。標完幾秒內頁面上只有「跳過」，新一輪還沒出現，別當成通過。給 AI 的完整步驟與等法在 `CLAUDE.md`。

## 查一份步驟表

步驟表是一份 TOML 檔，寫一件工作依序要走哪幾格、每格誰做、不過退回哪裡。查 repo 附的範例：

```
cargo run -q --locked -p foreman -- table check examples/tables/code-change.toml
```

合格時第一行是 `合格：code-change（格式 1），共 19 格；收進 8 個檔，指紋 ` 加 12 個字，接著每格一行，結束碼 0。「收進幾個檔」是表裡用到的提示詞與腳本檔數。指紋是從表裡寫的欄位與這些檔的內容算出來的一串碼：內容改一個字它就變，只改註解、空行、欄位順序不變。

不合格時第一行是 `不合格，N 處：`，接著每處一行，寫第幾格、方括號裡的問題代號、哪裡不對，結束碼 1。一份表的全部問題一次列完，不必改一個跑一次。例如把 `on_fail` 的 `back_to` 打錯字：

```
不合格，1 處：
- 第 6 格 plan-review〔BackToUnknown〕：on_fail.back_to 寫 "plna"，表裡沒有這一格
```

檔案讀不到或指令打錯，結束碼是 2，說明印在錯誤輸出。

這支程式讀得懂格式 1～4（表頭的 `format`）。格式 2 多兩個選填欄位：關卡的 `ask`（這一關問你什麼）與每一格的 `progress`（算進度條的哪一段），合格時那一格會多印「問你 …」「進度段 …」。格式 1 的表寫了這兩個欄位會被指出要把 `format` 改成 2；格式 3、4 多的欄位也一樣（「步驟表怎麼寫」列了哪份範例有說明）；寫成 5 之類不認得的號碼，回 `UnsupportedFormat`、說明只讀得懂格式 1、2、3、4。

格式 3 再多三個完成條件（這件工作怎樣算做完）的欄位：AI 格子的 `gives_criteria`（這一格交完成條件）、`checks_criteria`（這一格照鎖住的條件逐條判），關卡的 `locks_criteria`（核准或被條件跳過時把條件鎖住），合格時那一格會多印「交完成條件」「逐條判完成條件」「核准或跳過時鎖住完成條件」。格式 1、2 的表寫了會被指出要把 `format` 改成 3。擺的位置不對回 `CriteriaStepsInvalid`：同一格又交又判、鎖的關卡不只一個或前面沒有交條件的格、判的格子不在鎖的關卡後面、交了條件卻沒有關卡鎖它。

合格的表最後可能多一行 `提醒：`，列出表裡用到、但現在只有名字還沒有程式的動作；這不算錯。

## 先用假工作走一遍

表查過合格，條件或退回路線寫錯還是看不出來。這支指令用一件假工作照表從頭走到尾，印出每一格是做了、跳過、退回還是停下；不開資料檔、不起工人、不叫 AI，跑完什麼都沒留下。查 repo 附的範例：

```
cargo run -q --locked -p foreman -- table walk examples/tables/code-change.toml \
  --given touches_ui=false --given risk=low --set changed_lines=30
```

應該看到頭兩行：

```
code-change：19 格，收進 8 個檔，指紋 62237e4042e6
假工作帶的資料：開工作時給 risk="low"、touches_ui=false；程式格子算出 changed_lines=30
```

第一行的格數、檔數、指紋跟 `table check` 印的同一組。接著每一步一行，最前面是序號，講法跟 `job show` 看真工作的經過一樣，例如 ` 25  第 14 格 code-review 跳過：條件不成立（changed_lines）`；「開始做」那行後面寫誰做（由 AI 做、由程式做加動作名、開子工作的格子寫開了 2 件假的子工作）。最後一行是 `結束：走完了`、`結束：取消了` 或 `結束：停在第 N 格 … 等你：…`。

四種參數，都寫成 `名字=值`、可以給好幾次：

| 參數 | 意思 |
|---|---|
| `--given 名字=值` | 開工作時給的資料（跟 `job new --given` 同一個字） |
| `--set 名字=值` | 程式格子算出的資料，走到算它的那一格才交 |
| `--fail 格子=次數` | 那一格（只能點 AI 或程式格子）前幾次進來都回報不過 |
| `--reject 格子=次數` | 那個關卡前幾次都被你退回；關卡沒寫 `reject_to` 的，退回就是取消整件 |

表裡宣告的每一筆資料都要給，連這次會被跳過、用不到的也要給；用錯種類會說該用哪一個。次數是 1 到 100 的整數。沒點名的格子一律過、關卡一律核准、開子工作的格子當成開了兩件、兩件都做完，所以同樣的參數一定印出同樣的結果。點了 `--fail`／`--reject` 但那一格沒走到（例如被條件跳過），最後多一行 `提醒：`，告訴你那條退回路線這次沒走到。

結束碼：

| 結束碼 | 意思 |
|---|---|
| 0 | 走完、取消，或停在表的寫法造成的「等你」（不過沒得退了、缺資料） |
| 1 | 表不合格，印的跟 `table check` 一樣 |
| 2 | 檔案讀不到或參數不對（少給、多給、`--given`／`--set` 用反、型別不對、格子不存在、點錯種類的格子、次數不對、同一個給兩次），錯的全部列在錯誤輸出 |
| 3 | 程式自己對不上（交給照表走那一段的東西跟表對不上、走了太多步還沒停），是 foreman 的錯，不是表的錯 |

`examples/walks/` 存了兩份 `code-change` 走一遍的結果：`code-change-all-pass.txt` 每一格都走到、全部都過；`code-change-back-and-skip.txt` 有跳過、有退回。每份第一行是產生它的參數，第二行起是輸出，測試（`crates/foreman/tests/cli_walk.rs`）每次重新跑並逐字比對。範例表或提示詞改了，測試會紅並印出重新產生那份檔的指令，在 repo 根目錄照抄跑即可。

## 步驟表怎麼寫

格式說明只有一份，就是範例檔本身的註解：

- `examples/tables/code-change.toml`：改一段程式的流程，每個欄位第一次出現的地方有說明。
- `examples/tables/umbrella.toml`：一件工作開幾件子工作並等它們做完。
- `examples/tables/demo-gates.toml`：三格都是停下等你的關卡，拿來試下一節的指令。
- `examples/tables/next/demo-gates.toml`：同一張表的下一版（格式 2），格式 2 多的兩個欄位說明在它的註解，拿來試「發布步驟表與試用版」。
- `examples/tables/demo-program.toml`：三格都是程式做的假對外動作，拿來試「巡查」一節的在前景跑。
- `examples/tables/criteria-demo.toml`（格式 3）：計畫交完成條件、核准計畫時鎖住、審查與交接逐條判，格式 3 多的三個欄位說明在它的註解。
- `examples/tables/format4-demo.toml`（格式 4）：一格交計畫與示意圖、後面的格讀它、改了哪些檔就跑哪些檢查，格式 4 多的四個欄位說明在它的註解。四個欄位現在只讀進來、查寫得對不對，照著做的程式之後才接上。

抄一份範例去改，改完照上一節查。表裡寫的提示詞檔與腳本檔，路徑是從表所在的資料夾算起，所以表要跟它用到的 `prompts/`、`checks/` 放在一起；只把表複製到別處，查表會說找不到那些檔。提示詞與腳本要是表的資料夾底下的文字檔；用連結指到資料夾外面會被擋（`FileOutside`）。

格式加了欄位卻沒寫進範例，測試會紅。

### 檢查腳本怎麼回報

跑檢查那一格（動作 `run-checks`，還沒有程式）叫的腳本，結束碼 0 是過、其他是不過；另外把「共幾個、哪幾個紅、跳過哪幾個」寫成一個檔，畫面才列得出來、紅的才能單獨重跑。程式用三個環境變數跟腳本講話：

| 環境變數 | 意思 |
|---|---|
| `FOREMAN_REPORT` | 把回報寫到這個檔 |
| `FOREMAN_CHECKS` | 只跑這幾種檢查（步驟表 `pick` 的 `run`），空白隔開；空的就全跑 |
| `FOREMAN_ONLY` | 一個檔，一行一個測試名，只重跑這幾個；沒設就不限 |

回報長這樣（`total` 是過、紅、跳過全部加起來；`red` 與 `skipped` 是測試名）：

```
{"format":1,"total":120,"red":["web/board.test.mjs 拖曳"],"skipped":["claude_real"]}
```

名字重複、空白、紅的加跳過的比 `total` 多，都算讀不懂。讀法在 `crates/foreman-core/src/check_report.rs`，可以抄的骨架在 `examples/tables/checks/run.sh`。

## 用指令操作工作

用 `job` 底下的指令開一件工作、叫它開始、在關卡上核准或退回、停下時再試或補資料、看它現在停在哪與每一步的經過、不做了就放棄。下面用示範表走一遍，資料檔放在 `/tmp`，不碰你平常用的那一份。在 repo 根目錄：

```
DB=/tmp/foreman-demo.db
rm -f "$DB" "$DB".lock "$DB"-wal "$DB"-shm
cargo run -q --locked -p foreman -- job new examples/tables/demo-gates.toml --project foreman --title "試走一件" --stream 示範 --given extra=false --db "$DB"
```

應該看到 `開好了：工作 1「試走一件」，還沒決定哪週做、還沒開始（第 1 版）。`，同一行後半是照抄的開始指令。程式印的指令開頭是 `foreman`；在 repo 裡沒裝執行檔時，把開頭的 `foreman` 換成 `cargo run -q --locked -p foreman --`。開出來的工作停著：還沒決定哪週做，要按開始才會動。`--stream` 是這件工作歸在哪條主線底下（例如「找書」），畫面拿來分組；可以不給，給了不能是空白。表裡宣告成開工作時給的資料，每一個都要用 `--given 名字=值` 給，少給、多給、型別不對都不開（結束碼 1）。

```
cargo run -q --locked -p foreman -- job start 1 --seen 1 --db "$DB"
```

應該看到 `開始了：工作 1 移到本週，現在停在第 1 格 look「先看一下」等你：關卡（第 3 版）`。工作不在本週時，這個指令先替它移到本週再開始，所以版本號從 1 跳到 3。

`--seen` 是你看到的版本號，照 `job new` 或 `job show` 印的「第幾版」抄。每次有人或程式改動那件工作，版本號就加一；你看過之後它被改過，指令會回 `沒有照做：工作 1 現在是第 N 版，你帶的是第 1 版，你看到的已經是舊的`，什麼都沒寫。這時先看一次再決定要不要按。

```
cargo run -q --locked -p foreman -- job show 1 --db "$DB"
```

第一行是 `工作 1「試走一件」：本週，停在第 1 格 look「先看一下」等你：關卡（第 3 版）`，第二行是 `專案 foreman · 主線 示範 · 步驟表 demo-gates · 開於 剛剛 · 從 剛剛 開始等你`（沒給主線寫「沒有主線」），接著是開工作時給的資料，最後是歷史：每一筆一行，寫多久前、誰做的（指令、網頁或程式）、發生什麼事。第一筆是「開了」，記是誰開的（指令、網頁或程式），沒按開始的工作也有；這版之前開的工作沒有這一筆，歷史寫「還沒有」。

工作停在關卡上等你時，核准讓它往下走，退回要寫原因：

```
cargo run -q --locked -p foreman -- job approve 1 --seen 3 --db "$DB"
```

應該看到 `核准了：工作 1 現在停在第 3 格 final「最後確認」等你：關卡（第 4 版）`。中間那格只在開工作時給 `extra=true` 才停，這次給的是 `false`，所以直接跳到第 3 格。

```
cargo run -q --locked -p foreman -- job reject 1 --seen 4 --note "標題打錯" --db "$DB"
```

應該看到 `退回了：工作 1 退回到第 1 格 look，現在停在第 1 格 look「先看一下」等你：關卡（第 5 版）`。原因會記進歷史；`--note` 沒給或只有空白，指令不收（結束碼 2）。

退回退到哪一格，是步驟表裡那個關卡的 `reject_to` 寫的。**關卡沒寫 `reject_to` 時，退回就是取消整件工作**，取消了退不回來，回的話是 `退回了：第 N 格 … 沒寫退到哪，工作 1 已取消`。

再核准兩次：

```
cargo run -q --locked -p foreman -- job approve 1 --seen 5 --db "$DB"
cargo run -q --locked -p foreman -- job approve 1 --seen 6 --db "$DB"
```

第二次應該看到 `核准了：工作 1 走完了（第 7 版）`。工作不在關卡上時（還沒開始、已經走完）按核准或退回，回 `沒有照做：工作 1 現在…，不收核准`，什麼都沒寫。

不做了就放棄，一定要寫原因。上面那件已經走完、不能再放棄，另開一件來試：

```
cargo run -q --locked -p foreman -- job new examples/tables/demo-gates.toml --project foreman --title "試走第二件" --given extra=false --db "$DB"
cargo run -q --locked -p foreman -- job drop 2 --seen 1 --reason "只是試走" --db "$DB"
```

應該看到 `放棄了工作 2（第 2 版）：只是試走`。之後 `job show 2` 的第一行是 `工作 2「試走第二件」：放棄（原因：只是試走），取消了（第 2 版）`；被併進別件的，第二行多一句 `併進 → 工作 N「那件現在的標題」`。在跑的 AI 會被叫停。步驟表存壞、讀不出來的工作也放得掉；已經放棄或做完的不能再放棄。

想看全部工作，一件一行：

```
cargo run -q --locked -p foreman -- job list --db "$DB"
```

應該看到兩行：

```
   1  本週 · 走完了 · foreman · 試走一件 · 第 7 版 · 剛剛
   2  放棄 · 取消了 · foreman · 試走第二件 · 第 2 版 · 剛剛
```

每行是編號、去處、停在哪、專案、標題、版本號、多久前改過。做完、放棄的也列；某一件存的狀態讀不出來時，那件照樣一行、停在哪那欄寫原因，其他件照常。

確定這週就要做的，開的時候帶 `--now`，一個指令開好就開始；從舊工具搬過來的，用 `--moved-from` 記下它在舊工具裡的代號：

```
cargo run -q --locked -p foreman -- job new examples/tables/demo-gates.toml --project foreman --title "一開就走" --given extra=false --now --moved-from old-42 --db "$DB"
```

應該看到 `開好了：工作 3「一開就走」，在本週開始了，現在停在第 1 格 look「先看一下」等你：關卡（第 1 版）`。開工作、移到本週、開始是同一次寫入，所以是第 1 版，之後的指令照 `--seen 1` 帶；開始那步出錯就整件不開。`job show 3` 在專案那行下面多一行 `從舊線 old-42 搬來`，歷史記的是指令開的。`--now` 後面不接值；舊線代號不查格式、也不查舊工具裡有沒有這條，給了不能是空白。

要一件工作等別件做完、或排在某個時間之後才開始，開的時候加 `--after <編號>`（可以給好幾次）、`--not-before <時間>`：

```
cargo run -q --locked -p foreman -- job new examples/tables/demo-gates.toml --project foreman --title "等第一件" --given extra=false --after 1 --not-before +2h --db "$DB"
cargo run -q --locked -p foreman -- job start 4 --seen 1 --db "$DB"
```

應該看到 `開好了：工作 4「等第一件」，還沒決定哪週做、還沒開始；開始前要等工作 1 做完、最早 2 小時後（第 1 版）。` 與 `按過開始了：工作 4 移到本週，要等的還沒好，好了會自己開始（第 3 版）`。工作 1 已經走完，但時間還沒到；`job show 4` 第一行是 `工作 4「等第一件」：本週，按過開始、在等（第 3 版）`，多一行 `開始前要等：工作 1（做完了）；最早 1 小時 59 分後` 這類。等到了由巡查讓它開始。時間寫 `+30m`、`+2h`、`+1d`（從現在起），或帶時差的 `2026-12-10T09:00+08:00`；沒寫時差、沒有這一天、格式錯（結束碼 2）或要等的編號不存在（結束碼 1）都不開。跟 `--now` 一起給時，開好那句寫 `移到本週、按過開始，要等的還沒好，好了會自己開始；開始前…`，一樣等到了才開始。

要等的那件被放棄或併進別件，這件不會自己開始：最晚下一輪巡查停在第 1 格等你，`job show` 寫 `要等的工作有 1 件被取消`。`job approve` 核准就現在從第 1 格開始（其他還在等的、時間沒到的一併不等），不然就放棄它。

工作停下等你，除了停在關卡上，還有兩種用指令推得動：AI 或程式那一格不過、沒做完（逾時、出錯），按再試；缺一筆資料，補上。

先試補資料。用一份臨時寫在 `/tmp` 的表：開工作時給 `flag=false`，算 size 的那格程式被跳過，下一格要看 size 才知道做不做，就停下等你補：

```
D=/tmp/foreman-fix-demo
rm -rf "$D"
mkdir -p "$D/tables/p"
printf '請做一件事\n' > "$D/tables/p/a.md"
cat > "$D/tables/needs.toml" <<'TOML'
title = "缺資料的示範"
name = "needs"
format = 1

[facts.flag]
type = "bool"
given = true

[facts.size]
type = "int"
set_by = "calc"

[[step]]
id = "calc"
kind = "program"
action = "fake-facts"
sets = ["size"]
when = [{ fact = "flag", op = "eq", value = true }]

[[step]]
id = "write"
kind = "ai"
prompt = "p/a.md"
when = [{ fact = "size", op = "gt", value = 0 }]
TOML
cargo run -q --locked -p foreman -- job new "$D/tables/needs.toml" --project foreman --title 示範補資料 --given flag=false --now --db "$D/demo.db"
cargo run -q --locked -p foreman -- job give 1 --seen 1 size=5 --db "$D/demo.db"
```

應該看到 `開好了：工作 1「示範補資料」，在本週開始了，現在停在第 2 格 write 等你：缺資料 size（第 1 版）`，接著 `補上了：工作 1 的 size 是 5，現在第 2 格 write 正在做（執行編號 2）（第 2 版）`，結束碼 0。這裡還沒開巡查，所以它停在「正在做」、還沒有人做，下面開巡查時會一起做掉。一次補一筆，寫成 `名字=值`，值照表宣告的型別讀（是非寫 `true`／`false`、數字只收整數）；名字不是缺的那個、或型別不對，回 `沒有照做：補的資料不對：size 宣告成 int，補的是 string` 這類，什麼都沒寫（結束碼 1）。

再試要有 AI 真的回「不過」。用假 AI（照題目裡 `fake:` 開頭的行演，不叫真的 Claude Code）加巡查跑一次；巡查要能問使用者層 systemd，前提跟下面〈控制程式怎麼看著工人〉的砍工人示範一樣。接著上面，在同一個資料檔再開一件，題目叫假 AI 交「不過」：

```
printf 'title = "一格 AI"\nname = "ai-once"\nformat = 1\n\n[[step]]\nid = "write"\nkind = "ai"\nprompt = "p/fail.md"\n' > "$D/tables/ai-once.toml"
printf '請做一件事\nfake: result failed 少了測試\n' > "$D/tables/p/fail.md"
cargo run -q --locked -p foreman -- job new "$D/tables/ai-once.toml" --project foreman --title 示範再試 --now --db "$D/demo.db"
cargo run -q --locked -p foreman -- run --ledger "$D/ledger.log" --tables "$D/tables" --db "$D/demo.db"
```

巡查每一輪有做事才印一行，`收了結果 N 筆` 是那一輪收到幾件的結果。等兩件都收到（通常第 1 輪那行就是 `收了結果 2 筆`，偶爾分在兩輪各 1 筆；另一件是工作 1，補完資料的那格也一起做了）就按 Ctrl-C。`--ledger` 是什麼見〈巡查〉的〈在前景跑〉。再看工作 2：

```
cargo run -q --locked -p foreman -- job show 2 --db "$D/demo.db"
```

第一行應該是 `工作 2「示範再試」：本週，停在第 1 格 write 等你：不過，沒得退了：少了測試（第 2 版）`。「沒得退了」是表裡沒寫不過要退回哪一格（`on_fail`），或退回次數用完了。按再試：

```
cargo run -q --locked -p foreman -- job retry 2 --seen 2 --db "$D/demo.db"
```

應該看到 `再試了：工作 2 從第 1 格 write 重做，現在第 1 格 write 正在做（執行編號 3）（第 3 版）`，`job show 2` 的歷史多兩筆 `第 1 格 write 再試，從第 1 格 write 重做` 與 `第 1 格 write 開始做（第 2 次進這一格，執行編號 3）`，誰按的寫「指令」。執行編號每次重做都換新的。表裡寫了不過要退回別格的，從那一格重做，回的話也寫那一格。

工作走到一半被移出本週（例如移到「之後」），或移出再移回本週、還沒重新按開始時，程式不會叫 AI 做事。這時再試、補資料回的話會講下一步，句子裡寫的是「不在本週」或「還沒按開始」：

- 停在「不過」的再試、停在「缺資料」的補資料：照收（結束碼 0），只是先記下、不動，回 `再試了：工作 N 會從第 1 格 write 重做，但它不在本週，還不會往下走；要它動先 foreman job start N --seen M`。
- 停在「沒做完」的再試：再試會馬上叫 AI 重做，所以不收（結束碼 1），什麼都沒寫，回 `沒有照做：工作 N 不在本週，再試會叫 AI 馬上重做；先 foreman job start N --seen M，再照它印的版本號再試`。

兩句裡的開始指令是整行印好的（`N`、`M` 已經填上工作編號與現在的版本號），照抄就好；`job start` 不在本週的會先移回本週再開始。

停在關卡、開好之後還沒按過開始（一步都還沒走）、已經走完的工作，再試或補資料都回 `沒有照做：工作 N 現在…，不收再試`（或「不收補資料」），什麼都沒寫。

網頁格式裡的按鈕動作（`web/format/README.md`「每顆按鈕的動作」）只有標了種類的關卡（例如核准計畫）有名字；一般關卡的核准、退回，要等關卡能標種類之後才對得上那張表。再試對到 B21 `job_retry`，補資料對到 B59 `fact_give`。

平常用時不給 `--db`：資料檔放在 `$XDG_DATA_HOME/foreman/foreman.db`，沒設 `XDG_DATA_HOME` 就放 `~/.local/share/foreman/foreman.db`，第一次 `job new` 時自動建。程式更新後資料檔要升級時，`job show` 會先替它升級再讀。

### 完成條件

走格式 3 的表（例如 `examples/tables/criteria-demo.toml`）時，計畫那格交出「怎樣算做完」，你核准計畫（或那一關被條件跳過）時鎖成第 1 版，之後每一格 AI 的題目都接上這份原文。核准那次多印一行：

```
鎖住完成條件第 1 版（2 條）；之後要改用 foreman job criteria 7 --set <檔> --why "<理由>"
```

看現在是第幾版、每一版的全文、誰在什麼時候為什麼改：

```
$ foreman job criteria 7
完成條件第 2 版（2 條），3 分鐘前由指令改，理由：第 2 條原本漏寫空白怎麼算
  1. 工作停在關卡時按核准，完成條件被鎖成第 1 版
  2. AI 引用的條件跟原文差一個字（頭尾空白不算），這一格不算過
第 1 版（2 條），1 小時前核准第 2 格 approve-plan 時鎖住
  1. 工作停在關卡時按核准，完成條件被鎖成第 1 版
  2. AI 引用的條件跟原文差一個字，這一格不算過
```

改條件：寫一個一行一條的檔（空行不算、每行頭尾空白拿掉），附理由與你看到的版本號：

```
foreman job criteria 7 --set new.txt --why "第 2 條原本漏寫空白怎麼算" --seen 15
```

應該看到 `改了：工作 7 的完成條件換成第 2 版（2 條）；第 1 版留在歷史裡（工作現在是第 16 版）`；兩版全文都在 `job show` 的歷史裡。不收的情況（結束碼 1）：理由空白、改成跟現在一字不差、條目是空的或超過 20 條或一條超過 500 字、條件還沒鎖（要改就在鎖的關卡退回交條件那格重交）、工作已經結束。

只有人能改：控制程式自己、AI 交的結果都改不了；工人起的 AI 在自己的資料夾下這個指令也會被擋（環境裡有 `FOREMAN_JOB` 或 `FOREMAN_RUN` 就回結束碼 2）。這一關擋得到不小心的，擋不到故意拿掉環境變數的；歷史記的是「指令」，事後查得到。

鎖住之後計畫那格被退回重寫、交了新條件：只當建議記在歷史裡，鎖住的不變，核准時多印「交條件那格新交的完成條件沒換上（鎖住的照舊），要換用 …」。

逐條判的格子（例如審查）交的結果決定怎麼走：全部達到才算過；有沒達到的照步驟表的「不過」退回；沒有沒達到、只有看不出來的停下等你，`job show` 寫哪幾條看不出來、為什麼，按 `job retry` 照步驟表退回重跑。判到一半條件被人改了，交回的結果是照舊版判的，算沒做完，按 `job retry` 照新版重判。

結束碼：

| 結束碼 | 什麼時候 |
|---|---|
| 0 | 照做了、讀到了 |
| 1 | 沒照做：表不合格、版本號是舊的、工作已經開始了、已經放棄或做完了、工作現在不收這個動作（例如不在關卡上就核准）、工作不存在、給的資料不對、補的資料不對、那件工作存的狀態或步驟表讀不回來；說明印在標準輸出 |
| 2 | 指令打錯、放棄原因、退回原因、主線或舊線代號是空白、表或資料檔讀不到、資料檔出錯、`--db` 指到的不是 foreman 的資料檔（這時不動那個檔）、控制程式不收這個要求（例如它的版本跟指令不一樣）；說明印在錯誤輸出，打錯時接著印用法 |
| 3 | 另一支程式正在寫同一個資料檔、而且它沒開指令通道（不是控制程式，或控制程式剛起、還沒開好），這次沒寫；等它結束再跑一次 |
| 4 | 送給控制程式了，但它沒回覆就斷了（被砍、10 秒沒回），不知道這次寫進去沒有；先 `job show`（開工作時是 `job list` 找同標題、剛剛開的那件）看一次再決定 |

控制程式（`foreman run`，見「在前景跑」）開著時，寫的指令照樣能下：指令拿不到寫入權，就從資料檔旁邊的指令通道交給控制程式寫，印的字與結束碼跟它沒開時一樣。拿到 4 時，帶版本號的指令再下一次是安全的（寫過了會回版本號是舊的，不會做兩次）；`job new` 再下一次會開出第二件，所以先找。

結束碼 3 時讀的 `job show` 照樣能用。資料檔要先升級（換了新版程式後第一次用）時，讀的指令要寫檔替它升級；這時有別支程式拿著寫入權，連 `job show` 都回 2，說明叫你用新版重啟控制程式（拿著的多半是舊版的控制程式，等多久它都不會替新版升級）；拿著的不是控制程式的話，等它結束再跑一次。寫的那支程式結束或當掉，作業系統會自動放掉它的鎖，下一次就寫得進去。

## 發布步驟表與試用版

步驟表發布過之後，新工作用哪一版由資料檔裡的登記決定，不再是「檔案現在長怎樣就用怎樣」：每一版有編號、有原因，新工作預設用現行版，只有開工作時點名的幾件用試用版；已經開工的工作照開工那一版走完（開工時表已經凍結一份跟著工作走）。從沒發布過的表名照上一節的用法，檔案現讀現用，不用多一步。

下面用 `demo-gates` 與它的下一版走一遍，資料檔放在 `/tmp`。在 repo 根目錄：

```
DB=/tmp/foreman-tables.db
rm -f "$DB" "$DB".lock "$DB"-wal "$DB"-shm
cargo run -q --locked -p foreman -- table publish examples/tables/demo-gates.toml --why "第一版" --db "$DB"
```

應該看到 `發布了：demo-gates 表第 1 版（格式 1，3 格），現在是現行版`。表不合格時跟查表一樣列出問題、結束碼 1，什麼都不登記。

```
cargo run -q --locked -p foreman -- table publish examples/tables/next/demo-gates.toml --why "關卡標上種類" --trial --db "$DB"
cargo run -q --locked -p foreman -- job new demo-gates --project foreman --title "照舊" --given extra=false --db "$DB"
cargo run -q --locked -p foreman -- job new demo-gates --trial --project foreman --title "試新版" --given extra=false --db "$DB"
```

第一行應該看到 `發布了：demo-gates 表第 2 版（格式 2，3 格），現在是試用版；新工作照舊用第 1 版，開工作加 --trial 才用第 2 版`。後兩行開的工作，`開好了` 那句分別寫 `用 demo-gates 表第 1 版`、`用 demo-gates 表第 2 版（試用版）`。`job new` 後面給的是表名（只有小寫英文、數字、`-`）時拿登記的版本；給檔案路徑時，那份檔的內容要剛好等於現行版或試用版，不然不開（結束碼 1），說明叫你先發布。`--trial` 只配表名。

```
cargo run -q --locked -p foreman -- table list --db "$DB"
```

應該看到 `demo-gates  現行版 表第 1 版（格式 1）還沒結束 1 件 · 試用版 表第 2 版（格式 2）還沒結束 1 件`。

試用沒問題就轉正：把試用版那份不帶 `--trial` 再發一次。

```
cargo run -q --locked -p foreman -- table publish examples/tables/next/demo-gates.toml --why "試用沒問題" --db "$DB"
cargo run -q --locked -p foreman -- job show 1 --db "$DB"
```

第一行應該看到 `發布了：demo-gates 表第 2 版，從試用版轉成現行版`，第二行說還沒結束的舊工作有 1 件、照舊版走（改版用的表還沒發布，沒開改版工作，見「步驟表改版：讓 AI 逐件判斷舊工作」）；`job show` 第二行寫 `步驟表 demo-gates 表第 1 版（現行是第 2 版）`。

不試了就取消試用版：`table drop-trial demo-gates --why <原因>`，已經用試用版開的工作照它的版本走完。其他規則：

- 同一份內容只有一個號碼：跟現行版一樣的再發一次回「沒有變」，不多記一版；把舊內容再發一次，拿回它原本的號碼。
- 同一張表同時只有一個試用版，再發一個試用版會蓋掉前一個（紀錄留著）；試用版不能跟現行版一樣，還沒有現行版時也不能先發試用版。
- 每次發布、轉正、取消試用都記一筆（誰、何時、原因、第幾版），不刪。
- 子工作一律用現行版，不跟著大工作用試用版（見「開子工作」）。
- 這次換上之前開的工作、從沒發布過的表開的工作不補登記，`job show` 照舊只寫表名；表名發布過之後，用沒登記的內容開的舊工作寫「沒登記的版本」。
- 控制程式開著時，`table publish`、`table drop-trial` 跟 `job` 的寫入一樣從指令通道交給它寫。結束碼跟上一節那張表相同。

## 步驟表換版：把舊工作換到新版

上一節發布新版之後，已經開工的舊工作照開工那一版走完。改版用的表發布過的話，發布新的現行版時控制程式會自動開一件改版工作，讓 AI 逐件判斷、照判斷換（見下一節）；這一節是自己一件一件換。要讓某件舊工作改走新版，就用這一節的三個指令：先看兩版差在哪、影響哪幾件，再一件一件換過去，換錯了可以換回。程式只檢查這個換法做不做得到、真的換過去、留紀錄；每件該不該換、退到哪一格，由下指令的人判斷。

兩種換法：
- **照新版接著走**（不帶 `--back-to`）：從新版裡同名的那一格接著走，後面照新版的順序。
- **退回重做**（帶 `--back-to <格子名>`）：退回新版那一格重做，只能退到它停的位置或更前面。換版時寫的原因會像關卡退回一樣交給重做的那幾格看。

新舊兩版用**格子名**對應：同名的算同一格，做過幾次、退回原因、子工作清單跟著名字搬過去，位置換了也對得上；新版拿掉的格子，這些紀錄就丟掉（換之前的整份狀態留在換版紀錄裡，換回時拿得回來）。把格子改名，程式會當成拿掉一格、加了一格；做過的對外動作改名後若排在它停的位置後面，換過去之後會再做一次（程式認不出那是同一格，換之前不會擋）。

下面用 `demo-gates` 與它的下一版 `examples/tables/next-mockup/demo-gates.toml`（只在 look 後面插一關 mockup）走一遍，資料檔放在 `/tmp`。在 repo 根目錄：

```
DB=/tmp/foreman-switch.db
rm -f "$DB" "$DB".lock "$DB"-wal "$DB"-shm
F="cargo run -q --locked -p foreman --"
$F table publish examples/tables/demo-gates.toml --why "第一版" --db "$DB"
$F job new demo-gates --project foreman --title "舊工作" --given extra=true --now --db "$DB"
$F job new demo-gates --project foreman --title "快做完的" --given extra=true --now --db "$DB"
$F job approve 2 --seen 1 --db "$DB"
$F job approve 2 --seen 2 --db "$DB"
$F table publish examples/tables/next-mockup/demo-gates.toml --why "加一關看示意圖" --db "$DB"
$F table diff demo-gates 1 2 --db "$DB"
```

最後一行應該看到：

```
demo-gates 表第 1 版 → 第 2 版：mockup 新加，其他 3 格沒改
還沒結束、用第 1 版的工作 2 件：
  工作 1「舊工作」停在第 1 格 look「先看一下」等你：關卡；改動都在它後面　照新版接著走：可以
  工作 2「快做完的」停在第 3 格 final「最後確認」等你：關卡；照新版接著走會跳過 mockup（排在它前面、它沒走過）　照新版接著走：可以
```

`table diff` 只讀，不改資料檔。每件舊工作那一行寫：它停在哪、停的那格改了沒、走過的格子哪些改了、照新版接著走會跳過哪些它沒走過的格子（新加的、只是換了位置的都算）、會再走一次哪些走過的格子，最後是照新版接著走做不做得到（做不到時括號裡寫原因）。跳過一道新關卡要不要緊是判斷，這裡只列出來、不擋。

工作 2 停在 final，新加的 mockup 排在它前面、它沒看過。把它換過去並退回 mockup 重做（`--seen` 抄 `job show` 第一行結尾的「第幾版」，那是這件工作的修改次數，跟表的版本無關）：

```
$F job switch 2 --seen 3 --to 2 --back-to mockup --why "新加的示意圖關要補看" --db "$DB"
```

應該看到 `換好了：工作 2 換到 demo-gates 表第 2 版，退回 mockup 重做，停在第 2 格 mockup「看示意圖」等你：關卡（第 4 版）`，下一行印換回去的指令。`job show 2` 的歷史多一筆 `換到 demo-gates 表第 2 版（原本 demo-gates 表第 1 版），退回第 2 格 mockup 重做：新加的示意圖關要補看`；換版之前那幾筆的格子照第 1 版稱呼，之後照第 2 版。

換錯了就換回：

```
$F job switch-back 2 --seen 4 --why "判錯了" --db "$DB"
```

應該看到 `換回去了：工作 2 回到 demo-gates 表第 1 版，停在第 3 格 final「最後確認」等你：關卡（第 5 版）`，狀態、步驟表版本、每次執行的紀錄都跟換之前一模一樣。再按一次回 `沒有可以換回的換版`、結束碼 1。

做不到的換法不收，什麼都不寫，並說原因。例如工作 1 停在 look，要退到排在它後面的 mockup：

```
$F job switch 1 --seen 1 --to 2 --back-to mockup --why "試試" --db "$DB"
```

應該看到 `沒有照做：工作 1 換不了：mockup 在它停的位置（新版的 look）後面，退回只能往前；資料檔沒有改`、結束碼 1。會被擋下的換法：
- AI 正在跑那一格（正在跑的照的是舊版說明）、工作已經做完或取消、目標版沒登記或就是現在這一版。
- 照新版接著走，但它停的那格新版拿掉了或換了種類（要換就帶 `--back-to` 指定退到哪格）、它停著等補的那筆資料新版沒有。
- 退回時：那格新版沒有、排在它停的位置後面、它正在等子工作（這一批還沒結束）。
- 換過去之後會再做一次「只靠紀錄防重做」的對外動作（例如做過的那格被新版排到它停的位置後面，或退回路上會再走一遍）。哪些動作算，見「巡查」那張表最後一欄。
- 換過去之後照新版走不動。

換回的規則：只換回最後一次換版，而且只在換過去之後「還沒動過」時——這件工作的修改次數從換過去之後沒變，而且沒有開始做任何一格（沒叫 AI、沒跑程式、沒開子工作）。動過的不收，訊息會叫你改用 `job switch --to <舊版號>`（照舊版接著走，同樣要過上面的檢查）。改版工作換過去的那件，換錯了用下一節的 `upgrade undo`：動過也換得回，AI 在跑會被叫停。

其他規則：
- 一次換一件，不跟著換子工作：大工作換了，它開的子工作照自己的版本走。
- 每次換與換回都記一筆（誰、何時、原因、從哪一版到哪一版、怎麼換），不刪。
- 控制程式開著時，`job switch`、`job switch-back` 跟其他寫入一樣從指令通道交給它寫。結束碼跟「用指令操作工作」那張表相同：0 照做、1 沒照做、2 參數打錯、3 有人在寫、4 送出後沒等到回覆。

## 步驟表改版：讓 AI 逐件判斷舊工作

發布一張表的新現行版（或把試用版轉正）時，有用舊版、還沒做完的工作，控制程式就在同一刻開一件「改版工作」：程式列出每件舊工作停在哪、哪些換法做得到，交給 AI 逐件判斷「照舊做完／換到新版接著走／換到新版退回某格重做／拿不準」並寫理由，程式檢查每個判斷做不做得到，做得到的才用上一節的 `job switch` 換。前三次改版（所有表合計）AI 判完先停下給你看，之後只有拿不準時才停。列出時 AI 正在跑的、判斷後又往前走而沒換的，換完時另開一件「補判」改版工作，等它們停下再判一輪（最多等 24 小時）。

改版本身也照一份步驟表走：`tables/upgrade.toml`，每一格做什麼、拿不準與換錯時怎麼手動處理，寫在旁邊的 `tables/upgrade.md`。要先發布它一次，之後發布別張表的新版才會開改版工作：

```
foreman table publish tables/upgrade.toml --why "開始用改版工作"
```

沒發布過時，發布新版那行指令第二行會寫 `沒開改版工作：改版用的表還沒發布過`，舊工作照舊版走。發試用版、取消試用、沒有舊工作時也不開。升級控制程式之後 `tables/upgrade.toml` 有改（例如多了一格），照上面那行再發布一次：之後開的改版工作才用新的那份，已經開了的照它開工時那份走完。

下面用上一節的 `demo-gates` 走一遍，判斷那格換成假 AI（劇本照件號寫好答案），所以不用登入 Claude Code。資料檔放在 `/tmp`，在 repo 根目錄：

```
T=/tmp/foreman-upgrade; DB=$T/foreman.db
rm -rf "$T"; mkdir -p "$T/fake/prompts"
cp tables/upgrade.toml "$T/fake/"
cat > "$T/fake/prompts/upgrade-judge.md" <<'END'
fake: sh printf '%s' '{"summary":"在 look 後面加了一關看示意圖","items":[{"job":1,"verdict":"move_on","reason":"改動都在它後面"},{"job":2,"verdict":"move_back","back_to":"mockup","reason":"它沒看過示意圖就要最後確認"}]}' > upgrade/answer.json
END
F="cargo run -q --locked -p foreman --"
$F table publish examples/tables/demo-gates.toml --why "第一版" --db "$DB"
$F job new demo-gates --project foreman --title "舊工作" --given extra=true --now --db "$DB"
$F job new demo-gates --project foreman --title "快做完的" --given extra=true --now --db "$DB"
$F job approve 2 --seen 1 --db "$DB"
$F job approve 2 --seen 2 --db "$DB"
$F table publish "$T/fake/upgrade.toml" --why "改版用的表（假 AI）" --db "$DB"
$F table publish examples/tables/next-mockup/demo-gates.toml --why "加一關看示意圖" --db "$DB"
```

最後一行應該看到兩行：`發布了：demo-gates 表第 2 版（格式 1，4 格），現在是現行版（原本是第 1 版）`，與 `用舊版、還沒結束的工作 2 件：開了改版工作 3，AI 會逐件判斷怎麼換（前三次改版先給你看，這是第 1 次）；看判斷：foreman upgrade show 3 --db /tmp/foreman-upgrade/foreman.db`。改版工作要巡查推著走，在前景跑十幾秒：

```
timeout 20 $F run --ledger "$T/ledger" --tables "$T/fake" --db "$DB" --every 200
$F upgrade show 3 --db "$DB"
```

`upgrade show` 應該印：

```
改版工作 3：demo-gates 第 1 版 → 第 2 版「加一關看示意圖」　停在第 5 格 look「先看 AI 怎麼判」等你：關卡
AI：在 look 後面加了一關看示意圖
第 1 版 → 第 2 版：mockup 新加，其他 3 格沒改
  工作 1「舊工作」停在 look → 換到新版接著走：改動都在它後面
  工作 2「快做完的」停在 final → 換到新版、退回 mockup 重做：它沒看過示意圖就要最後確認
照這樣換：foreman job approve 3 --seen 5 --db /tmp/foreman-upgrade/foreman.db　要 AI 重判：foreman job reject 3 --seen 5 --note <你的意見> --db /tmp/foreman-upgrade/foreman.db
```

到這裡兩件舊工作都還沒換。照最後一行核准，再巡幾秒：

```
$F job approve 3 --seen 5 --db "$DB"
timeout 5 $F run --ledger "$T/ledger" --tables "$T/fake" --db "$DB" --every 200
$F upgrade show 3 --db "$DB"
```

第一行改成 `……　走完了`，每件那行寫 `已換到第 2 版，接著走`、`已換到第 2 版，退回 mockup`，下面各印一行換錯時用的 `foreman upgrade undo`。`job list` 看得到工作 2 停在第 2 格 mockup。

工作 2 其實快做完了、不用補看示意圖，照報告那行換回（`--seen` 是那件工作的修改次數）：

```
$F upgrade undo 3 2 --seen 4 --why "判錯了，它不用看示意圖" --db "$DB"
$F upgrade list --db "$DB"
```

第一行應該看到 `換回去了：工作 2 回到 demo-gates 表第 1 版，停在第 3 格 final「最後確認」等你：關卡（第 5 版）`；`upgrade list` 每件改版工作一行，這裡是 `改版工作 3：demo-gates 第 1 版 → 第 2 版「加一關看示意圖」　走完了　2 件：換了 2，其中 1 件後來換回`。`upgrade show 3` 那件後面多一句 `你換回第 1 版了（原因：判錯了，它不用看示意圖）`，不再印換回的指令。

拿不準時選做法：上面那串的假 AI 沒判拿不準，這裡只示意。如果 AI 判工作 2 拿不準，報告停在「先看」那關時每個做法印一行 `foreman upgrade pick <改版工作> <工作> <代號> --seen <改版工作的修改次數>`（`--db` 後面印完整路徑，這裡省略）：

```
  工作 2「快做完的」停在 final → 拿不準：看不出它還需不需要看示意圖
    a）退回補看示意圖：foreman upgrade pick 3 2 a --seen 5 --db …
    b）快做完了，照舊版做完：foreman upgrade pick 3 2 b --seen 5 --db …
還有 1 件拿不準沒選：直接核准的話，沒選的照舊版做完
```

照第一行選了印 `選好了：工作 2 選 a）退回補看示意圖；核准之後才換，核准之前可以改選`，報告那件改成 `……；你選了 a）退回補看示意圖`。選的當下舊工作不動，核准時才照選的換。

判斷與換的規則：
- AI 只判斷，換一律由程式做。AI 判的換法做不到（退到它停的位置後面、新版沒有那格、會再做一次做過的對外動作、漏判、沒寫理由、沒交新的答案檔），整批退回給 AI 並寫原因；同一件第二次還做不到改成拿不準、照舊版。在「先看」那關退回時，你寫的意見交給 AI，判錯次數重新算。
- 判斷之後那件又動過（換了版本、往前走、被退回、補了資料），不照舊的判斷換，報告寫「判斷後動過，沒換」；只改標題、主線、去處的照樣換。你在「先看」那關先手動換過的，報告寫「你手動換過」，核准後不再動它。
- 列出時 AI 正在跑的那件這次不給判；發布之前開的工作（沒有版號）只在報告寫件數，要換用 `job switch`。
- 再判一輪（補判）：列出時 AI 正在跑的、判斷後動過沒換的，換的同一筆寫入裡記「要再判」並開一件補判改版工作（`upgrade show` 那件寫「等它停下由改版工作 N 再判一輪」）。補判走同一張改版用的表，第一格 `wait` 等那幾件都停下（停在關卡、等子工作、被移出本週、該走下一格都算停下）才列、判、換；一般改版這格一進就過。報告、選做法、換回照一般改版。
  - 最多等 24 小時，從開補判那一刻照時鐘算（控制程式關著的時間也算）；到了還在跑的照舊版，報告寫「等滿 24 小時還在跑」。一件工作連著好幾格都是 AI 時多半要等滿，要先換就等它停下後用報告附的 `job switch`。
  - 同一張表又發布新版、新的改版在排時不等也不判，交給新的改版當一般舊工作列；原本那件換完時已經有新改版在排就不開補判。已經做完、被你手動換掉的不等、不判，全都這樣就不開。
  - 只補判一次：補判列出時又在跑、判完又動過的照舊版，報告附手動換的指令。補判不算進「前三次」，停不停照原本那件（原本那件是前三次之一才停，不然只在有拿不準時停）。
  - 改版用的表重發成開不成工作的一版時不開補判，換照樣算數、報告寫原因；開補判那一刻資料檔寫不進去，換也不算，巡查下一輪整筆重做。存的改版用的表內容壞掉時跟發布開改版工作一樣大聲失敗，重發一次 `tables/upgrade.toml` 就恢復。
- 拿不準的一定停在「先看」那關，每件一定有「照舊版做完（不換）」可選（AI 沒列由程式補）；AI 兩次都判不出來、由程式改成拿不準的，做法由程式照做得到的換法列。核准之前用 `upgrade pick` 選、可以改選，選不加改版工作的修改次數，同一個 `--seen` 可以連選好幾件；核准時照選的換，沒選的照舊版做完。在「先看」那關退回叫 AI 重判，之前選的全部清掉（新答案的代號可能是別的意思）。核准後還沒換的，報告每個做法改印現成的 `job switch`。
- `upgrade pick` 不收（資料檔不變、說原因）：改版工作不在「先看」那關、那件不是拿不準、沒有這個代號、`--seen` 過期、那件在判斷之後動過（選「照舊版做完」不看這條）。
- 換錯了用 `upgrade undo`：照這次改版換的那一筆換回，回到換之前停的那一格，不是最後一次換版、也不是時光倒流——在新版按過的核准、補的資料不算了，AI 在新版改過的檔留在工作資料夾。AI 正在跑就叫停（控制程式被砍掉重開也照樣叫停），晚到的結果不收；每格做過幾次不歸零，新版才有的格子做過幾次另外記著，之後再換過去接著算。不收（資料檔不變、說原因）：工作已經做完或取消、換過去之後開過子工作、做過只能做一次的對外動作（再走一次舊版會做出第二份）、之後又換過別版（先換回後面那次，或用 `job switch --to <舊版號>`）、已經換回、那件沒被這次改版換過。用 `job switch-back` 手動換的規則照上一節，不受這條影響。
- 同一張表上一件改版還沒做完，新的那件等它；輪到時要換去的那版已經被更新的版本取代，就直接結束、交給後面那件。不要這件改版了用 `job drop`，排在它後面的那件會停下問「原本要等的那件被取消了，還要做嗎」，`job approve` 就開始。
- 控制程式在換到一半被砍掉，重開後不會把同一件換兩次、判錯次數不會多算。
- 正式用時判斷那格叫真的 Claude Code：發布 repo 裡的 `tables/upgrade.toml`，巡查加 `--ai claude`（見「叫真的 Claude Code」）。
- 改了 AI 看到的題目要重跑真 AI 測試：`tables/prompts/upgrade-judge.md`、`tables/upgrade.toml`（含判斷用的模型）、`foreman_core::upgrade::ANSWER_FORMAT` 任一樣改了，`tests/upgrade_judge_real.rs` 的指紋比對會紅；改到 `foreman_core::upgrade::input` 裡判斷用的段落（逐格差異、每件停在哪、做得到的換法、補判那行「上一輪」判了什麼）沒有程式守，一樣要跑。在本機跑（叫真的 Claude Code，7 件舊工作、其中 1 件判完被按過去再由補判判一次，預設 3 輪；2026-12-16 三次實測 3 輪各花 85～286 秒，每輪原本那件與補判各上限 10 分鐘），跑完會改寫 `crates/foreman/tests/fixtures/upgrade_judge_real.txt`，一起提交：

```
PATH="$HOME/.local/bin:$PATH" cargo test --locked -p foreman --test upgrade_judge_real -- --ignored --nocapture
```

## 加外部套件

先在 `deps-allowlist.toml` 補一項並寫理由，再改 `Cargo.toml`。不在清單上的套件建置會失敗，錯誤訊息會印出要補的那幾行；清單上有、卻沒有任何 `Cargo.toml` 在用的，建置也會失敗。

`crates/foreman-core` 能用的套件另有一份更短的名單，在 `crates/foreman/tests/core_deps.rs`。

## 資料檔

所有工作的狀態存在一個 SQLite 檔。它的結構（有哪些表、哪些欄位）寫在 `crates/foreman/migrations/`，一個編號一個檔；程式開資料檔時會把還沒跑過的編號照順序跑完。已經合併的檔不能改，要改結構就加下一號：

1. 在 `crates/foreman/migrations/` 加 `NNN_名字.sql`（NNN 接著現有的最大號，例如現在最大是 `015_stage_four.sql`，下一個就是 `016_…`），並在 `crates/foreman/src/store/schema.rs` 的 `MIGRATIONS` 照順序加一列。
2. 產一份這一版的樣本資料：

   ```
   cargo test --locked -p foreman --test store_migrations -- --ignored write_sample_for_latest
   ```

   應該印出 `寫好 …/tests/fixtures/db/vNNN.sql`，並多出那個檔。它的內容是用現在的程式開出來、走出來的工作，不要手改。
3. 跑 `cargo test --locked -p foreman --test store_migrations`。第一次會紅，訊息寫「NNN_名字 的指紋是 …」；把這個名字和指紋照順序加進同一個測試檔的 `PINNED`。再紅一次、訊息寫「PLACES 沒寫第 N 版樣本的答案」時，在同一個檔的 `PLACES` 加一列（新樣本跟上一版同一支程式造的就寫 `(N, BUILT)`）。
4. 再跑一次，最後一行是 `test result: ok.`；加 `-- --nocapture` 會看到「驗了 N 份樣本資料檔…都升到最新的第 N 版」。

改結構和補舊資料分成兩號：加欄位、建表一號，把舊資料補進新欄位另一號。改版檔只寫升上去的方向；升級失敗時整筆退回，資料檔停在原本的版本。

不是每種新欄位都走改版檔：工作狀態（`jobs.state` 那一格 JSON）裡後來加的欄位（工人連續不見幾次、完成條件），舊資料沒有時讀成空的，不用改版檔。代價是退回舊版程式時，有這些欄位的工作舊程式讀不懂（它拒讀多出來的欄位），要退回就用升級前的資料檔備份。

整個 repo 只有 `crates/foreman/src/store/writer.rs` 會開可以寫的連線（兩條：寫入的那一條，和把寫入日誌搬回主檔的那一條，後者只搬已經寫好的、不改資料），寫入的指令只在它和 `store/apply.rs` 兩個檔，其他地方都用只能讀的方式開；`store_single_writer` 這支測試守著。

停電與等磁碟：寫進資料檔的東西，作業系統會先放在記憶體、晚一點才真的寫進磁碟；「等磁碟」是叫它現在就寫、寫完才回來，停電後還在的只有等過的。程式被砍時作業系統還在，交給它的照樣會寫進磁碟；停電或整台當機才會掉還沒等過的那段。所以控制程式不是每寫一筆都等（別的程式塞磁碟時，一次要等 0.1 秒以上，一輪要寫幾十筆就會拖到好幾秒），而是：

- 你按的（網頁、指令）：寫成功後等過磁碟才回「照做了」，你看到成功的事停電後一定還在。
- 控制程式自己寫的：每一輪列完要做的事之後等一次，再去做對外的事（開 PR、合併）。清單上每件事「決定要做它」的那筆紀錄在列清單之前就寫了，等一次就都在磁碟上；停電頂多掉最後不到一輪的紀錄（例如「做完了」），重開後照資料檔重算，對外的事照舊先查流水帳，做過的不再做。AI 剛好在那不到一秒裡交回的那一格，可能要重跑一次。
- 每支控制程式開起來第一輪一定真的等一次：上一支可能是被砍的，留下還沒等過的紀錄。
- 等磁碟出錯不重試：寫入的那一支直接停下，控制程式以「暫時失敗」（結束碼 75）結束，由系統服務重起。出錯多半是磁碟或檔案系統壞了，紀錄裡會有一行「資料檔寫入停下：等不到磁碟確認：…」（把寫入日誌搬回主檔出錯是「資料檔寫入停下：搬寫入日誌出錯：…」，磁碟滿也算），接著一行「寫入的那一支已經停了…巡查跟著停」。

守這幾條的測試：`power_loss`（模擬每做一次對外的事就停電，每件都剛好做一次）、`store_flush`（誰等、誰不等、出錯就停）。之後加新的對外動作，只能在巡查處理清單時做，不能同一輪寫進去、同一輪就做（`crates/foreman/src/engine/mod.rs` 檔頭有寫為什麼）。

版本號什麼時候加一：`jobs` 那一列每改一次加 1，一件事連走幾格只加一次。不該讓版本號動的資料（工人還活著、要做的事做完的時間、使用者看過沒）放別張表，不寫進 `jobs`。資料檔自己擋：改 `jobs` 卻沒把版本號剛好加 1 的指令會被拒絕。之後的改版檔要補舊資料、會改到 `jobs` 時，同一句加 `version = version + 1`；要整張重建 `jobs`，在同一個檔把 `jobs_write_bumps_version`、`jobs_place_rules_update`、`jobs_place_rules_insert`、`jobs_drop_rules_update`、`jobs_drop_rules_insert`、`jobs_child_rules_update`、`jobs_child_rules_insert` 七個觸發器與 `jobs_by_status`、`jobs_by_project`、`jobs_child_once` 三個索引建回來。漏了觸發器 `store_apply`、`store_place`、`store_drop`、`store_children_schema` 的測試會紅；這份清單跟資料檔裡真的有的對不上，`store_children_schema` 也會紅。

去處與按過開始：每件工作在 `jobs` 上有 `place`（去處：還沒決定、以後、本週、暫停、做完、放棄）、`place_since`（什麼時候換到這個去處）、`started`（這次進本週後按過〔開始〕沒有）。只有放在本週、而且按過開始的工作才會往下走（判斷寫在 `foreman-core` 的 `place::may_go`，派工、巡查也問它）。改去處、按開始走 `Handle::move_job`；外面直接送開始、下一格、停下一律不收。移出本週時在跑的 AI 會被叫停，狀態記成 `halted`，拉回本週再按開始從那一格重做。被取消的工作去處一律是放棄。去處、按過開始、狀態三樣對不上（例如 AI 在跑卻不在本週）的寫入，資料檔自己擋。

放棄與併進：使用者要取消一件工作只走 `Handle::move_job` 的 `Move::Drop`（一定帶原因）或 `Move::MergeInto`（原因由程式寫成「併進：那件現在的標題」（標題前後的空白拿掉），另外記在 `merged_into`）；外面直接送取消一律不收。狀態取消、去處放棄、原因在同一次寫入裡寫完，中途失敗什麼都不留。放棄不讀步驟表，凍結的表讀不回來的工作也放得掉；存的狀態壞了的放不掉，要人手動修資料檔。併進的對象要是別件、還沒被放棄（做完的可以）。原因與主線（`stream`）不能是空白（半形、全形空白、tab、換行都算），有原因或被併進哪件的一定是放棄、被併進的一定有原因，這些資料檔自己擋。放棄在跑、等子工作的工作時，那一次執行在同一筆寫入收尾成 `cancelled`。

改標題與主線：開工作時 `NewJob.stream` 給主線（可以不給）；之後改標題、改主線（含改成沒有主線）走 `Handle::edit_job`，跟放棄、移動同一個比版本號的寫入，歷史記一筆 `retitled` 或 `stream_changed`（改前改後都在）。改成跟現在一樣的不收、版本號不動，免得白白讓別人的畫面過期。不看狀態：做完、放棄了的也改得了，放棄原因與被併進哪件原樣留著；存的狀態壞了的改不了。

第 15 版一次加好、走完一條真的流程要用的表。「還沒」是現在沒有程式寫它，先把長相定好（`store_stage_four` 守），讓分頭做的幾塊照同一份長相接；接上的時候改這一欄：

| 表 | 放什麼 | 誰寫 |
|---|---|---|
| `projects` | 專案在哪：路徑、遠端、主分支、檢查腳本 | 還沒：登記專案的指令 |
| `texts`、`lines`、`mockups` | AI 交的整份文字、給你看的短句、示意圖 | 還沒：收工人的結果時 |
| `outputs` | 這件工作的產出資料夾 | 還沒：開工作資料夾時 |
| `checks` | 檢查跑了幾個、紅的、跳過的、不穩的 | 還沒：跑檢查、等 GitHub 檢查的那兩格 |
| `prs` | PR 的號碼、網址、現在哪一版、你同意的是哪一版 | 還沒：開 PR 與合併的那幾格、你按〔合併〕時 |
| `accounts`、`account_usage` | 訂閱帳號停到幾點、用了幾成 | 還沒：讀到額度狀態時 |
| `grants`、`snoozes`、`seen` | 授權、晚點提醒、上次看過 | 還沒：網頁按鈕 |
| `held`、`press_days` | 按了先等 10 秒的、每天按了幾次與幾次畫面過期 | 還沒：網頁按鈕 |
| `chat` | 你在網頁說的與 AI 說的 | 還沒：網頁送話時、工人印出 AI 的話時 |
| `alerts`、`reports` | 系統提醒、看回報 | 還沒：常駐服務、改版工作 |
| `web_state`、`pair_keys` | 按鈕開了沒、配對過的瀏覽器（只存鑰匙的指紋） | 還沒：網頁後端 |

既有的表也加了欄位，一樣還沒有程式寫：`jobs` 的 `purpose`（目標）、`about`（說明）、`risk_why`（風險的理由）、`know` 與 `depth`（你現在懂多少、要懂到多深，只存不影響流程）；`questions` 的選項、背景、再討論、是人選的還是照預設到期；`runs.doing`（現在在做什麼）；`upgrades.skipped`（讀不回來被跳過的）與 `upgrade_items.kept_by_you`（你單獨留在舊版的）。文字種類、短句、提醒從哪來、額度算哪一段，這幾種字會再長，資料檔不擋，寫之前先問 `foreman-core` 的 `said.rs`。

每次執行：AI 或程式每開始做一格，`runs` 表記一列（工作、執行編號、第幾格、第幾次進這一格、開始時間），離開那一格時同一筆寫入填上結束時間與結果。結果有七種：`passed`（過）、`failed`（不過）、`broken`（沒做完）、`children_done`（子工作都結束）、`cancelled`（取消；改版換回時叫停的那次也記這個，不記 `halted`，舊版的 AI 才不會收到「上一次做到一半」的提醒）、`lost`（工人不見了）、`halted`（被移出本週叫停），還沒結束的是空的。另外先留了兩種、還沒有程式寫：`asked`（AI 停下來問你。等你答的期間那次執行不結束，題目都答完那一刻才收尾、換新的執行編號接回同一段對話）、`limited`（額度用完，當場收尾、換新的執行編號，等帳號放開再叫 AI，不算工人不見）。審查第幾輪看 `entry`，結論看 `result`。`step` 換版時怎麼改見下面「工作換到步驟表另一版時」那段。同一列的 `worker`（借給哪個工人）、`lease_until`（幾點前要回報）、`beat_at`、`last_output_at`（AI 最後一次有輸出）、`present`（工人在不在）、`present_changed_at`、`worker_pid` 與 `worker_started`（借給的工人的主程序編號與啟動時間，控制程式重開後拿來認是不是同一支）、`account`（這次 AI 用的訂閱帳號，回報或結果第一次帶來時寫上，之後不再改；兩條路走同一句寫入）是記帳：走 `Handle::ledger`，只改還沒結束的那一列，不碰 `jobs`、版本號不加、不發通知。工人連續不見的那一格最多重派 3 次，第 4 次停下等你。

工作換到步驟表另一版時（見「步驟表換版」），它每次執行那幾列的「第幾格」照格子名改成新版的序號（換回時改回來），它開過的子工作那一列的 `parent_step` 也一樣（子工作的修改次數跟著加 1）。另一版沒有的格子（換過去時新版拿掉的、用 `upgrade undo` 換回時新版才有的），執行那幾列改成 10000 加原序號（這是約定，資料檔不擋；已經是 10000 以上的不再動），不會撞到另一版同位置的格子，那格的 AI 不會收到不屬於它的「上一次做到一半」；換回時照換版紀錄改回原序號。子工作的 `parent_step` 對不到的不改，序號可能剛好等於新版同位置的另一格，只影響畫面把它標在哪一格。接受的小差：換過去讓開之後，用 `job switch --to <舊版>`（不是換回）回到舊版時，讓開的那幾列找不回原本的格子，那格重做時 AI 收不到「上一次做到一半」，只會整格重做、不會做錯。換版只通知大工作，畫面上正開著子工作的人下次按按鈕會因修改次數過期被擋一次，重新整理就好。

查一件工作的每次執行（這台機器沒有 `sqlite3` 指令，用 python3；唯讀開，不會改到檔）。在資料檔所在的資料夾跑，`DB`、`JOB` 換成你要查的檔名與工作編號：

```
DB=foreman.db JOB=1
python3 -c 'import sqlite3,sys; c=sqlite3.connect("file:"+sys.argv[1]+"?mode=ro",uri=True); [print(*r, sep=" | ") for r in c.execute("SELECT run, step, entry, result, reason, worker, present FROM runs WHERE job_id = ? ORDER BY run", (int(sys.argv[2]),))]' "$DB" "$JOB"
```

應該看到每次執行一行，欄位依序是執行編號、第幾格、第幾次進、結果、原因、工人、在不在。一件「寫計畫 → 審計畫不過、退回重寫 → 再審到一半」的工作長這樣（還沒結束的那一列結果是 `None`）：

```
1 | 0 | 1 | passed | None | None | None
2 | 1 | 1 | failed | 漏了風險 | None | None
3 | 0 | 2 | passed | None | None | None
4 | 1 | 2 | None | None | foreman-1a2b3c4d-j1-r1.service | 1
```

## 工人

工人（`foreman worker <執行資料夾>`）替一件工作叫 AI 做一格：照資料夾裡的派工單起 AI、把題目交給它、定時報平安，AI 結束後把結果寫回同一個資料夾。它跟控制程式是分開的兩支程式，兩邊只靠這個資料夾裡的檔傳話：

| 檔 | 誰寫 | 誰讀 | 內容 |
|---|---|---|---|
| `order.json` | 控制程式（起工人之前） | 工人 | 派工單：哪件工作、第幾格、題目、AI 怎麼啟動、多久報一次平安 |
| `beat.json` | 工人（每隔一段時間整檔換掉） | 控制程式 | 回報：第幾次、AI 還在不在、AI 最後一次有輸出是幾點、起 AI 前讀到的訂閱帳號（讀不到就沒有這欄） |
| `result.json` | 工人（只寫一次） | 控制程式 | 結果：過、不過（帶原因）、沒做完（帶原因）；AI 報過對話編號就帶 `conversation_id`，讀到帳號就帶 `account`（跟回報的同一個）；AI 交了「做了什麼、改了哪些檔」就帶 `files_said`，跟取回的清單對照的結果在 `files_check`（見「AI 交的改檔清單」）；AI 交了文字、短句、示意圖、刪掉的測試或題目就帶 `form`（見「AI 交的文字與題目」） |
| `ai-stderr.log` | AI 的錯誤輸出 | 人 | 查問題用，接在後面寫 |
| `changes.json` | 工人（AI 結束後、寫結果之前） | 人 | 這一格 AI 新增、改過、刪掉了哪些檔；派工單有 `"collect":"copy"` 才有 |
| `changes/` | 工人 | 人 | 新增與改過的檔各一份，照原本的路徑放 |

過不過只看 AI 交的結果行，不看 AI 的結束碼。AI 被別人砍掉時（被訊號殺死；Claude Code 是自己用結束碼 143 結束）工人不寫結果、結束碼 3；`result.json` 已經在時工人不再叫 AI。欄位與規則的正本在 `crates/foreman/src/worker/` 各檔的檔頭。

執行資料夾以外，還有三樣是每件工作一份、每次執行共用的：

- **AI 的資料夾**：派工單的 `ai.cwd`。`foreman run` 放在資料檔旁邊的 `<資料檔名>-work/j<工作>/`，同一件工作每次執行都在這裡做，所以工人被砍、重派之後，AI 看得到上一次寫到一半的檔。派工單沒寫 `ai.cwd` 時，AI 在執行資料夾做。
- **對話編號紀錄檔**：執行資料夾旁邊的 `j<工作>-talks.json`，只記「對話名字 → 對話編號」，不存對話內容。步驟表每一格有一個對話名字，同名的格子接同一段對話。工人第一次起 AI 時給一個新的對話編號，AI 回報「對話開了」才記進這個檔；下一次執行看到記過，就叫 AI 接回那一段（假 AI 收到的參數是 `--resume <編號>`，第一次是 `--session-id <編號>`）。上一次是被砍掉或移出本週被停下的，題目最後多一段「這一格上一次做到一半被中斷了。先看哪些已經做完，只補還沒做完的。」
- **底**：執行資料夾旁邊的 `j<工作>-base/n<格子名>-e<第幾次進格>.json`，這一格這次進格第一次開始做之前，AI 的資料夾裡每個檔的路徑與指紋（照內容算的一串字，內容差一個字就不一樣）。下一段「AI 改過的檔」拿它來比。

AI 交了結果卻不結束（Claude Code 交完結果會等它自己開的背景程式結束，開著不關的伺服器就一直等不到）：工人最多再等 60 秒，就把 AI 那支程式強制砍掉、照它交的結果寫 `result.json`，AI 開的背景程式隨工人結束被系統一起收掉。工人結束那行摘要會寫 `AI 交了結果 60.0 秒還沒結束、工人把它砍了`。

AI 的環境裡拿掉 `XDG_RUNTIME_DIR`、`DBUS_SESSION_BUS_ADDRESS` 兩個設定（派工單的 `ai.env_remove`，預設值在 `watch.rs` 的 `Config::new`）。程式靠這兩個設定找到使用者層 systemd；拿掉之後，AI 照平常習慣用 `systemd-run --user` 另開一個單位會失敗，它開的程式就不會跑到工人外面、收工人時收不到。擋不住的：AI 自己把這兩個設定加回去再開。代價：AI 自己要用使用者層 systemd、或靠同一條連線的工具時也會失敗，例如在格子裡叫 AI 跑這個 repo 的整套測試，要起真工人的那幾支會紅。

手動跑一次（用假 AI，不叫真的 Claude Code；要先照〈建置與測試〉裝好編譯器）。在 repo 根目錄先編好，再放一份派工單：

```
cargo build --locked
FOREMAN="$PWD/target/debug/foreman"
RUN="$(mktemp -d)/j7-r2"
WORK="$(dirname "$RUN")/work"
mkdir -p "$RUN" "$WORK"
cat > "$RUN/order.json" <<JSON
{"format":1,"job":7,"run":2,"step":1,"step_name":"審查","entry":1,
 "prompt":"請審查\nfake: work 300\nfake: sh echo hi > notes.md\nfake: result failed 少了測試",
 "feedback":[],"model":null,"conversation":null,"beat_every_ms":100,
 "ai":{"argv":["$FOREMAN","fake-ai"],"cwd":"$WORK"},"collect":"copy"}
JSON
"$FOREMAN" worker "$RUN"; echo "結束碼 $?"
```

應該看到 `工人結束：工作 7、執行編號 2、對話 <36 個字的編號>、結果 failed、AI 結束碼 0、清單 1 筆（新增 1、改過 0、刪掉 0，掃了 1 個檔）、花了 0.3 秒` 和 `結束碼 0`（編號與秒數每次不同）。假 AI 在 `$WORK` 寫了一個 `notes.md`，工人把它收回來了：

```
cat "$RUN/changes.json"; echo; cat "$RUN/changes/notes.md"
```

應該印 `{"format":1,"job":7,"run":2,"step":1,"entry":1,"scanned":1,"files":[{"path":"notes.md","change":"added","kind":"file","size":3,"sha256":"98ea6e4f…","copied":true}],"skipped":[]}` 與 `hi`。接著：

```
cat "$RUN/result.json"
```

應該印 `{"format":1,"run":2,"outcome":{"kind":"failed","reason":"少了測試"},"conversation_id":"…"}`，最後那個編號跟上一行摘要裡的一樣。這份派工單的 `conversation` 是空的，所以不記對話編號紀錄檔，每次都開新對話。同一個資料夾再跑一次 `"$FOREMAN" worker "$RUN"`，會印「結果本來就在、沒叫 AI」、結束碼 0，結果檔不變。

假 AI 照題目裡 `fake:` 開頭的行演（做多久、印不印維持連線、交什麼結果、結束碼幾號）。指令表只寫在 `crates/foreman/src/worker/fake_ai.rs` 的檔頭，要演別的情況就改 `prompt`：一行一個指令，例如要它交「過」但結束碼是 1，`prompt` 寫 `"fake: result passed\nfake: exit 1"`。`fake: sh <一行指令>` 會真的在 AI 的資料夾跑那行指令，不要拿不信任的步驟表配假 AI 跑。

### AI 改過的檔

派工單寫了 `"collect":"copy"`（`foreman run` 寫的都有）時，工人在起 AI 之前記下底，AI 結束之後掃一次 AI 的資料夾跟底比，把改動收進執行資料夾：`changes.json` 是清單，`changes/` 放新增與改過的檔各一份。收的期間照常回報，收完才寫 `result.json`。

- **跟誰比**：同一格同一次進格只記一次底。工人被砍、重派的那一次，清單會包含被砍那次已經寫好的檔，所以同一次進格有好幾次執行時，每一份清單都是從那次進格開始的累計，看最後一份就好、不要加總。被退回後再進同一格算新的一次進格，另記一份底。
- **清單每一筆**：`path` 路徑、`change`（`added` 新增／`modified` 改過／`deleted` 刪掉）、`kind`（`file` 一般檔／`symlink` 捷徑／`other` 管道、裝置這類特殊檔）、`size` 位元組、`sha256` 指紋（就是複製出來那一份的）、`copied` 有沒有複製。檔名不是 UTF-8 的多一欄 `path_hex`（原始位元組），`path` 裡讀不出來的字換成「�」。最上層的 `scanned` 是做完時資料夾裡看到幾項，`skipped` 是沒往下走的資料夾。沒動過的檔不列；只改權限、內容沒變的不算改過；空資料夾不列。
- **三種只記一筆、不複製**（`not_copied` 寫原因）：捷徑（`symlink`，只記 `target` 指到哪，不跟進去，指到資料夾的也一樣）；超過 50 MiB（52,428,800 位元組）的檔（`too_big`，照樣有大小與指紋）；管道、裝置這類特殊檔（`special`，不去讀）。
- **`.git` 整個不收**：名字是 `.git` 的資料夾（任何一層）不往下走，裡面的檔一筆都不列，只在 `skipped` 記一行。
- **收不回來**（磁碟滿、目的地寫不進去）：這一格算沒做完，原因寫「AI 說過了，但改動取不回來：…」（AI 說不過時兩個原因都寫），工作停下等你。
- **開始前的底記不下來、或已經有的底讀不懂**：AI 不起，這一格算沒做完，原因寫底的完整路徑。看過內容後刪掉那個檔、再 `foreman job retry <工作>`；刪掉後，這一輪先前寫的檔不會出現在清單。
- **只看 AI 的資料夾**：清單只比 AI 的資料夾前後。AI 改了資料夾以外的檔不會出現在清單；假 AI 只在自己的資料夾做事，但真的 Claude Code（見下一段）沒有被關起來，改得到你改得到的任何地方。
- **不收的**：AI 被別人砍掉、沒寫結果的那一次（它改的檔由同一格下一次執行的清單涵蓋）；跑檢查腳本的格子。舊的清單、複製出來的檔與底不會自動清。

### AI 交的改檔清單

AI 說「過」時不只聽它說：它交結果時要一起交「做了什麼」（`did`）與「改了哪些檔」（`files`，每筆路徑與 `added`／`modified`／`deleted`），工人收回改動之後拿它對上面那張取回的清單（`foreman run` 派的格子一律對）。跑指令順便產生一大批檔的資料夾可以寫進 `bulk_dirs`（例如 `build/`），底下的檔不必一個個列，但不能寫整個資料夾。

- **對上**：照舊過，`result.json` 的 `files_check.verdict` 是 `matched`。
- **對不上**（說改了卻沒變、改了卻沒列、種類寫錯、同一個檔列兩種）：工人接回同一段對話補正一輪，題目逐條寫差在哪；補正後對上算過（`files_check.rounds` 是 2，第一輪差在哪記在 `first_gaps`）。還是對不上、補正那輪說過卻沒交清單、或 AI 沒報對話編號沒法補正：這一格算沒做完，原因寫「AI 說這格過了，但它交的改檔清單跟實際改動對不上（N 處）：」接逐條，工作停下等你。不走步驟表的「不過」：那會退回表裡指定的格子，常常不是列錯的這一格。
- **對不了的不算錯**：AI 列的路徑在它的資料夾外面、在任一層 `.git` 底下，或取回的清單上檔名不是 UTF-8 的，工人看不到實際有沒有改，記在 `files_check.unverifiable`。
- **重來的那一次**：同一格同一次進格前面被砍或出錯重試過，題目最後一句請 AI 把前面幾次改的也列進來（跟取回的清單一樣是累計的）。
- **只在 AI 說「過」時對**：說不過照步驟表走；假 AI 沒交清單（沒寫 `fake: files`）也不對。

### AI 逐條判完成條件

步驟表標了 `checks_criteria` 的格子、而且工作的完成條件已經鎖住時，AI 交結果要多交 `criteria_check`：照條件的順序每條一筆，`quote` 一字不改抄那一條、`verdict` 填 `met`（達到）／`not_met`（沒達到）／`cant_tell`（看不出來）、`evidence` 寫證據。標了 `gives_criteria` 的格子要多交 `criteria`（字串陣列）。

- **抄的原文要一字不差**：每條頭尾的空白不算，中間差一個字、一個標點（含全形換半形）都算不同。不同時工人接回同一段對話補正一輪（跟改檔清單對不上那種合在同一輪），補正後對上照它判的走，第一輪差在哪記在 `result.json` 的 `quote_first_gaps`；還是不同、或 AI 沒報對話編號沒法補正，這一格算沒做完，原因逐條寫。
- **只轉派工單要求的**：寫程式那類格子多交了條件或逐條結果，只留在 `result.json` 給人查，照常過。
- 假 AI 用 `fake: criteria <JSON>`、`fake: check <JSON>` 交這兩樣（`crates/foreman/src/worker/fake_ai.rs` 檔頭的表）。

### AI 交的文字與題目

交件表格（`crates/foreman/src/worker/claude.rs` 的 `RESULT_SCHEMA`）另外有五樣選填，題目要 AI 交它才交，記在 `result.json` 的 `form`。現在只記下來，存進資料檔、送到畫面是之後的事：

| 欄位 | 放什麼 |
|---|---|
| `texts` | 整份文字，每份寫是哪一種：方向確認（`direction`）、計畫（`plan`）、審查（`review`）、PR 說明（`pr`）、交接（`handoff`） |
| `summary` | 給你看的短句：在問什麼、你要的、原本想做、怎麼做、不做、審查一句、做完會看到什麼、改了什麼、檢查結果、做出了什麼 |
| `mockups` | 示意圖的檔 |
| `deleted_tests` | 刪掉或關掉了哪些測試、為什麼 |
| `questions` | 要問你的題目，一題一筆：問題、背景、選項（每個寫選了會怎樣、建不建議）、預設、幾小時內不回就照預設、做了退不退得掉 |

- **交了但不合格**（文字種類不認得、同一種文字交兩份、內容空白、題目少於兩個選項、預設不在選項裡）：AI 說「過」時整份結果算讀不懂、停下等你；說「不過」時照步驟表走，只有不合格的那一樣不記。
- **AI 說「要問你」**（`outcome` 填 `asking`）：提問還沒接上，這一格先算沒做完、停下等你，原因寫「AI 想問你 2 題，提問還沒接上：」接每一題。不會自己照預設走；按重試，或接回那段對話回答之後再重試。
- **補正過一輪的**：補正那輪沒再交的沿用第一輪的，短句一句一句看。
- 假 AI 用 `fake: form <JSON>` 交這五樣。

改這份表格的任何一個字，這台機器驗過的 Claude Code 版本就要全部重驗一次（約 16 次最便宜模型的呼叫），所以幾塊要用的欄位一次加齊。

### 叫真的 Claude Code

`foreman run --ai claude` 把 AI 格子交給真的 Claude Code，不加就是假 AI。先在同一個終端機確認 `claude` 找得到、已經用訂閱登入（`claude` 能開對話就是登入了）；它會用你的訂閱額度。`foreman run` 啟動時在自己的 PATH 找 `claude`（只看絕對路徑的資料夾），找不到印 `找不到 claude：PATH 裡每個資料夾都沒有（--ai claude 要先裝好 Claude Code 並登入）`、結束碼 2，一輪都不巡。找到之後只用在這台機器驗過的版本（見下面〈Claude Code 升版怎麼驗〉）：第一次用時會先驗約 3 分鐘。登入過期這裡驗不出來：第一格會以「Claude Code 回報出錯」停下等你，重新登入後用 `job retry` 再跑。

這台機器有「新版套件上傳滿 7 天才准裝」這類包在安裝工具外面的擋法時，加 `--ai-path-prepend <放那道擋的資料夾>`，把它排到 AI 找程式的最前面；不排最前面，AI 會直接找到真的安裝工具、繞過那道擋。沒給時開場印 `沒設 --ai-path-prepend：AI 裝套件不會經過你放在前面的那道擋`。

走一遍（在 repo 根目錄；第一次會先驗約 3 分鐘、約 16 次最便宜模型的呼叫，之後叫一次）：

```
DB=/tmp/foreman-claude-demo.db
rm -rf "$DB" "$DB".lock "$DB"-wal "$DB"-shm "$DB"-runs "$DB"-work /tmp/foreman-claude-demo-tables
mkdir -p /tmp/foreman-claude-demo-tables/p
printf '在目前資料夾建立 hello.txt，內容只有 OK。做完回報過。\n' > /tmp/foreman-claude-demo-tables/p/hello.md
printf 'title = "叫一次"\nname = "hello"\nformat = 1\n\n[[step]]\nid = "x"\nkind = "ai"\nprompt = "p/hello.md"\nmodel = "claude-haiku-5-5"\n' > /tmp/foreman-claude-demo-tables/hello.toml
cargo run -q --locked -p foreman -- job new /tmp/foreman-claude-demo-tables/hello.toml --project foreman --title 叫一次 --now --db "$DB"
cargo run -q --locked -p foreman -- run --ai claude --ledger /tmp/foreman-claude-demo.log --tables /tmp/foreman-claude-demo-tables --db "$DB"
```

第一次會先印 `還沒有驗過的 Claude Code：先驗 2.1.346（…）`，接著每一項各一行 `驗 2.1.346： 1 啟動並交回結果…  過  8 秒` 與 `驗 2.1.346：過了：之後控制程式改用 2.1.346。報告在 …`（版本號與秒數照你的機器）。開場第二行應該是 `AI 格子交給工人做（真的 Claude Code 2.1.346，驗過的那一份：/tmp/foreman-claude-demo.db-claude/bin/2.1.346/claude），…`，幾秒後印 `第 N 輪：收了結果 1 筆`。按 Ctrl-C 停下，再看：

```
cat /tmp/foreman-claude-demo.db-work/j1/hello.txt
cat /tmp/foreman-claude-demo.db-runs/j1-r1/result.json
```

應該看到 `OK`（AI 常不寫換行，下一道的輸出會接在它後面）與 `{"format":1,"run":1,"outcome":{"kind":"passed"},"conversation_id":"<36 個字的編號>","api_key_source":"none","result_line_at":<毫秒>,"account":"<你登入的 email>"}`。`api_key_source`、`result_line_at` 是 `claude-check` 用的（登入方式、工人收到結果的時間）；`account` 是這次用的訂閱帳號（見下面「帳號」）。Claude Code 自己回報出錯時還多一欄 `ai_error`，照抄它回報的原值；對話快滿、Claude Code 自己整理過時多一欄 `compactions`（整理了幾次）。

再看這件工作：

```
cargo run -q --locked -p foreman -- job show 1 --db "$DB"
```

歷史後面多幾行，AI 的每段對話一組：

```
AI 對話 x：<36 個字的編號>，最近一次記到的帳號 <你登入的 email>
  要接著談：在 VSCode 打開資料夾 /tmp/foreman-claude-demo.db-work/j1 從過去的對話選它，或在終端機跑 cd /tmp/foreman-claude-demo.db-work/j1 && claude --resume <編號>
  談完把那個分頁關掉（VSCode 重開時會自己接回還開著的分頁）
```

工作還在跑（有一次執行沒結束，或狀態是正在做）時，第二行改成 `工作還在跑，現在不要打開：兩邊會同時寫同一段對話`，不印怎麼打開。停在「不過」或「沒做完」等你時，第三行後面多 `，再跑 foreman job retry 1 --seen <版本> … 讓它接著做`：你在那段對話裡講的話，下一次執行接回時 AI 聽得到（升版檢查第 9 項每版都驗這件事）。還沒有對話的工作（沒有 AI 格子、或 AI 還沒報對話編號）不印這幾行。

跟假 AI 不一樣的地方：

- **怎麼起**：參數全由 `crates/foreman/src/worker/claude.rs` 組，每一項為什麼要帶寫在那裡。不讀你家目錄的設定、規則、檢查與外掛工具（安全模式），所以 AI 資料夾裡的 `CLAUDE.md` 也不讀；對話紀錄保留天數明寫成 365 天。AI 的環境帶 `foreman run` 自己的 PATH（`--ai-path-prepend` 的資料夾排最前面）與 `DISABLE_AUTOUPDATER=1`（不讓控制程式叫起來的 AI 把你電腦上的 Claude Code 升版），拿掉 `ANTHROPIC_API_KEY`、`ANTHROPIC_AUTH_TOKEN`。
- **過不過**：AI 照固定格式填一張表（`passed` 或 `failed` 加原因），只看這張表。Claude Code 自己回報出錯（額度用完、連不上、接不回對話）一律算「沒做完」停下等你，不算「不過」。
- **AI 碰得到什麼**：它用的是你的帳號，程式沒有另外關它，讀檔、改檔、下任何指令都准（讀得到改得到你讀得到改得到的一切，也連得上網路）；其他會跳出詢問的動作一律自動拒絕，被擋了幾個印在工人的紀錄（`journalctl --user -u <工人單位>`）。照平常習慣叫系統另開服務會失敗（AI 的環境拿掉了 `XDG_RUNTIME_DIR`、`DBUS_SESSION_BUS_ADDRESS`，見上面〈工人〉講環境那段）；它故意把設定加回去就擋不住。
- **帳號**：工人起 AI 前先跑一次 `claude auth status --json`，讀當下登入的訂閱帳號（email），隨回報與結果送回控制程式，記在資料檔這次執行的 `account` 欄；第一次記到後就不再改，這次執行中途被切帳號工具換了帳號也照舊記開頭那個。沒登入、印的讀不懂、10 秒沒回都算讀不到：工人的錯誤輸出印一行 `工人：讀不到這次用的帳號：…`、帳號欄空著，照樣起 AI（沒登入的話 AI 自己會以「Claude Code 回報出錯」停下）。只記下、不指定：用哪個帳號照舊由你切帳號的方式決定。
- **被砍**：只對 Claude Code 那一支送 SIGTERM 時它用結束碼 143 結束，工人當成被砍、不寫結果，控制程式重派。重派後拿對話編號接回同一段對話，題目多一段「上一次做到一半被中斷了」。
- **接不回對話**（Claude Code 清掉了那段紀錄）：停下等你，原因寫 `接不回原本的對話（Claude Code 找不到 <編號>）`。要讓它開新對話重做：打開 `<資料檔>-runs/j<工作>-talks.json`（內容像 `{"format":1,"talks":{"<對話名字>":"<編號>"}}`），把那個名字連同編號刪掉，再 `job retry`。
- 題目裡 `fake:` 開頭的行只有假 AI 認得，真的 Claude Code 會當成題目的一部分；那種步驟表不要配 `--ai claude`。
- 裝成常駐服務（`foreman service install`）照舊是假 AI：服務檔不帶 `--ai`，服務的環境裡 PATH 也沒有 `claude`。

#### Claude Code 升版怎麼驗

Claude Code 自己會升版（一兩天一版）。控制程式只從「在這台機器驗過」的那一份起 AI：驗過的版本複製一份放在資料檔旁邊的 `<資料檔>-claude/bin/<版本>/claude`，紀錄在同一個資料夾的 `versions.json`，每次驗的報告在 `reports/`。驗的是下面這幾項，只看檔案、程序、系統裡的服務單位、對話編號與 Claude Code 印的紀錄行，不看 AI 講的話：

1. 啟動並交回結果：訂閱登入、資料檔記下這次用的帳號（只看有沒有，不比對是誰、報告不印 email）、AI 的環境沒有名字像金鑰的變數、自動更新關著、AI 找到的 `uv` 在 `--ai-path-prepend` 底下
2. 收掉工人時，連 AI 自己在背景開的程式一起收掉
3. 工人被砍後，下一個工人接回同一段對話
4. AI 叫系統另外開一支程式，開不出去
5. 結束要求只送給 Claude Code 本身時，它不交結果，控制程式當成被砍、重派
6. AI 交了結果、背景程式還在跑：60 秒後連背景程式整組收掉，照它交的結果算
7. AI 新增、修改、刪掉的檔，工人取回的清單一筆不差
8. 對話長到快滿，Claude Code 自己把前面整理成摘要後接著做完：這一項的 AI 多帶 `CLAUDE_CODE_AUTO_COMPACT_WINDOW=100000`（多長算快滿，允許的最小值）與 `CLAUDE_AUTOCOMPACT_PCT_OVERRIDE=50`（到五成就整理；再低的話 Claude Code 開場自帶的說明整理完還在門檻上，每讀一段就整理，連三次後它自己停下，見程式裡 `COMPACT_ENV` 的說明），叫它分段讀一個大檔、把最後一行抄下來；Claude Code 至少要整理一次、抄得對、結果是過
9. 你在別處接過同一段對話說了一句，控制程式接回時 AI 聽得到：第一次執行 AI 沒聽過暗號、回報不過；檢查自己起一支 Claude Code 用 `--resume` 接同一段對話說暗號（代替你在 VSCode 打開它），再照 `foreman job retry` 同一條路再試；第二次要接回同一段對話、寫出那個暗號
10. AI 交的改檔清單照表格填了，跟工人取回的對得上（模型列錯、補正後還是對不上算沒驗成；Claude Code 沒把表格的新欄位交出來算沒過）
11. 逐條判斷照原文引用：派工單帶兩條鎖住的完成條件（第二條是含全形標點的中文句），AI 交的逐條結果照表格填、一字不改抄出每條原文（模型抄錯、補正後還是不同算沒驗成；沒交逐條結果、條數不對、判斷欄不是 met／not_met／cant_tell 算沒過；每條判成什麼寫進報告、不影響過不過）

驗過的紀錄記著當時那套檢查的指紋（AI 要照填的表格、每一項的題目與名字）。之後這套檢查改了，用舊檢查驗過的版本當沒驗過：下一次開 `foreman run --ai claude` 先在前景重驗一輪，拿已經複製好的那一份驗。

手動驗一版（約 3 分鐘、約 16 次最便宜模型的呼叫，其中第 8 項一次讀進約 9 萬 token；`--db` 跟 `foreman run` 用的同一份）：

```
cargo run -q --locked -p foreman -- claude-check --candidate "$(command -v claude)" --db /tmp/foreman-claude-demo.db
```

應該看到每一項各一行，最後 `驗 <版本>：過了：之後控制程式改用 <版本>。報告在 …`，結束碼 0。結果分三種：

| 結果 | 結束碼 | 之後怎麼做 |
|---|---|---|
| 過 | 0 | `foreman run --ai claude` 開著的話 10 分鐘內換過去，沒開的話下次開就用這一版 |
| 沒過：行為跟以前不一樣（例如背景程式收不掉） | 1 | 記下第幾項與原因，不再自動重驗；控制程式繼續用上一個驗過的版本。修好或換版後手動再跑一次 |
| 沒驗成：看得出是環境問題（API 回 429／5xx、額度被拒（rejected）、AI 沒照題目做、拿不到 AI 程序的環境） | 75 | 不代表新版壞了：隔 1、2、4、8 小時再試，四次都沒驗成就停、等你手動跑 |

另一個驗正在跑（同一個資料夾的 `lock` 被拿著）也回 75；Ctrl-C 中斷回 75、不寫紀錄。參數錯回 2。

`foreman run --ai claude` 開場照紀錄決定用哪一份：PATH 上那支驗過就用它複製的那份；沒驗過、但有驗過的舊版，先用舊版並印 `Claude Code 有新版 <版本>，還沒驗：先用驗過的 <舊版>，新版在背景驗（約 3 分鐘）`；一份驗過的都沒有就先在前景驗，過了用、沒過或沒驗成印原因並以結束碼 78 結束（驗到一半按 Ctrl-C 結束碼 0、不寫紀錄）。換到新的一版時只留正在用的與上一個驗過的兩份（每份約 300 MB）。開場也先收掉上次背景驗到一半被強制砍留下的驗的工人。

開著不關時，每 10 分鐘看一次 PATH 上那支換版了沒（捷徑指到的檔沒變就不再跑 `--version`）：

- 新版沒驗過：在背景驗（跟手動跑 `claude-check` 同一套每一項，算控制程式自己驗的），巡查照常推其他工作。過了印 `換到 Claude Code <新版>：之後新派的工人用它；已經在跑的工人照舊用 <舊版> 做完`；已經在跑的工人不受影響。
- 沒過、沒驗成還沒到再試的時間、四次都沒驗成、讀不到版本：繼續用舊版，原因只印一次（開場印過的開著時不再印）。沒驗成到了再試的時間會再驗；你手動驗過的版本，下一次看版本時換過去。
- 背景驗當掉（foreman 自己的程式出錯，印 `背景驗 Claude Code <版本> 當掉了…`），或驗完紀錄裡卻沒有那一版的結果（讀不到複製那份的版本號、過了卻寫不進紀錄，印 `背景驗 Claude Code <版本> 結束了，紀錄裡卻沒有結果…`，原因在它上面那幾行 `驗 …`）：這次開著不再驗那一版；當掉請回報。重開會再驗。
- 正在用的那一份被刪掉、或你手動重驗它沒過：退回上一個驗過的、繼續跑，印 `正在用的 Claude Code <版本> 那一份不見了：退回上一個驗過的 <舊版>，之後新派的工人用它`；沒有上一個才以結束碼 78 停。複製被刪掉的那一版之後會被當成沒驗過、在背景重驗。
- 版本紀錄讀不懂（被手改壞）：正在用的那一份還在就繼續用它、印一次原因，這段期間不換版也不在背景驗（自動驗會把整份紀錄蓋掉），修好或刪掉紀錄後恢復；那一份也不在了才以 78 停。紀錄被刪掉、或手動重驗正在用的那版沒驗成：繼續用它，照常看新版。

按一次 Ctrl-C 時背景驗做完手上那一步就停、收掉驗的工人、不寫紀錄（印 `等背景驗收掉驗的工人（最多約半分鐘），再按一次 Ctrl-C 馬上停`）。換版之後，做到一半的工作下一格接回原本那段對話時用新版接；萬一接不回，那一格停下等你。

裝成常駐服務（`foreman service install`）照舊是假 AI，所以只有你自己開 `foreman run --ai claude` 時才會在背景驗。

真的叫 Claude Code 的三支測試在 `crates/foreman/tests/claude_real.rs`，GitHub 上不跑（沒有登入）。改到 `worker/claude.rs`、`worker/launch.rs`、工人起 AI 那一段或 `claude-check` 的人，合併前在本機跑；第一次在一台機器上跑先只跑第 1 支：

```
PATH="$HOME/.local/bin:$PATH" cargo test --locked -p foreman --test claude_real starts_and_returns -- --ignored --nocapture
PATH="$HOME/.local/bin:$PATH" cargo test --locked -p foreman --test claude_real -- --ignored --test-threads=1 --nocapture
```

第一道應該看到 `超過 30 天的對話紀錄：跑前 N 份、跑後 N 份`（兩個數一樣）與 `test result: ok. 1 passed`；數字變少就停下、不要再跑（Claude Code 清掉了你的舊對話紀錄）。第二道約五分鐘、約十九次模型呼叫（第 2 支跑 `claude-check` 每一項，跑完也數一次舊對話紀錄；要一起驗 7 天那道擋，加環境變數 `FOREMAN_TEST_AI_PATH_PREPEND=<那個資料夾>`），最後 `test result: ok. 3 passed`。紅了先看它貼出的 `ai-stderr.log` 與結果：原因是「Claude Code 回報出錯」多半是登入過期或額度用完，重新登入或等額度回來再跑。第 2 支沒過時，第 1、3 支會跟著等不到結果（版本沒驗過，控制程式不起 AI），先看第 2 支印的是哪一項。

一格 AI 連跑兩小時，控制程式不會把它當成卡住收掉或重派，另外一支 `crates/foreman/tests/claude_long.rs` 驗，不在上面那道裡（要兩個多小時）。改到工人回報、巡查續期與過期、步驟表時限的人，或想確認新版 Claude Code 撐得住長時間的人跑：

```
PATH="$HOME/.local/bin:$PATH" cargo test --locked -p foreman --test claude_long -- --ignored --nocapture
```

約 2 小時 20 分、約 15 次最便宜模型的呼叫。AI 用前景的 `timeout 590 tail -f /dev/null` 等 14 次、每次記一行時間（Claude Code 會擋單獨一行的長 `sleep`）；最後應該看到 `一格連跑 2 小時 N 分：只有一次執行、沒有因為沒回報被收掉、沒有重派，結果是過` 與 `test result: ok. 1 passed`。這台機器還沒有驗過的版本時，它開場會先跑一輪 `claude-check`（同一份版本紀錄），沒過的話控制程式不起 AI、這支空等到 3 個半小時才失敗：開跑幾分鐘後看 `/tmp/foreman-worker-*-claude-real-long/run.out` 有沒有 `過了`，沒有就停掉、先照上面跑 `claude_real` 修好再跑。失敗訊息寫「沒驗成、重跑」是 AI 沒照題目做，不是控制程式的錯；中途撞額度會停下等你，等額度回來再跑。

### 系統裡的工人

控制程式起工人時不自己當它的父程序，而是請這台機器管背景程式的系統服務（使用者層 systemd，不用管理員權限）起：控制程式重啟時工人不受影響，收工人時系統把工人、AI 和 AI 自己開的背景程式整組收掉。程式在 `crates/foreman/src/worker/service.rs`，名字怎麼組在同一個資料夾的 `name.rs`。

控制程式起的工人名字長這樣：`foreman-3f9a01c2-j7-r2.service`。`j7-r2` 是工作 7、執行編號 2；`3f9a01c2` 是從放執行資料夾的上層資料夾位置算出來的 8 個字，一份資料檔一個，同一台機器上兩份資料檔同時跑也不撞名。

接著上面那段，手動用系統起一個工人看看。上面那個資料夾已經有結果、工人會直接結束，所以另開一個，題目讓假 AI 做 60 秒：

```
RUN2="$(mktemp -d)/j7-r3"
mkdir -p "$RUN2"
cat > "$RUN2/order.json" <<JSON
{"format":1,"job":7,"run":3,"step":1,"step_name":"審查","entry":1,
 "prompt":"請審查\nfake: work 60000",
 "feedback":[],"model":null,"conversation":null,"beat_every_ms":1000,
 "ai":{"argv":["$FOREMAN","fake-ai"]}}
JSON
systemd-run --user --unit=foreman-demo-j7-r3.service --collect "$FOREMAN" worker "$RUN2"
```

應該看到 `Running as unit: foreman-demo-j7-r3.service; invocation ID: …`。系統起的程式拿不到你終端機的環境，所以工人與資料夾都用完整路徑（`$FOREMAN`、`$RUN2` 在這裡就是）。名字只要 `foreman-` 開頭下面的列表就列得到；控制程式起的才是帶 8 個字的那種格式。

列出現在活著的工人：

```
systemctl --user list-units 'foreman-*' --all --no-legend --plain
```

應該看到一行 `foreman-demo-j7-r3.service loaded active running …/foreman worker …/j7-r3`。沒有任何工人在跑時什麼都不印。

收掉它：

```
systemctl --user stop foreman-demo-j7-r3.service
```

不印東西、結束碼 0；再列一次是空的。系統先客氣地請它結束，約 10 秒還不走就自己強制砍（秒數在 `service.rs` 的 `STOP_GRACE`），等的這段期間列出來第 3 欄是 `deactivating`，仍算活著。

看工人印了什麼：

```
journalctl --user -u foreman-demo-j7-r3.service --no-pager
```

被收掉的工人只看得到 `Started`、`Stopping`、`Stopped` 三行（同一個名字之前起過的也會一起列在前面）；自己做完結束的工人，這裡會多一行跟上面手動跑時一樣的 `工人結束：工作 7、…` 摘要。

### 控制程式怎麼看著工人

`foreman run` 走到 AI 格子時，由 `crates/foreman/src/worker/watch.rs` 起工人、看著它。每秒一輪做這幾件事：

- 起工人之前，先看系統這件工作還有沒有別的工人活著；有就請它收、這一輪不起，等它真的不在了才起。所以同一件工作同時最多一個工人。「哪些工人活著」一輪只問系統一次，這一輪自己起的當場記進去。
- 工人交了結果，照結果讓工作往下走。
- 工人沒交結果就不在了（被砍、當掉）：記成「工人不見了」，同一格換一個執行編號重做；連續不見到第 4 次就停下等你。
- 工人還在、卻太久沒回報（卡住）：請系統收掉它；請了還不走就強制砍，工作停下等你，原因寫「工人收不掉」。
- 取消或暫停的工作，它的工人請系統收一次（系統回成功就不再請，失敗下一輪再請），30 秒後還在就強制砍，不會重派；暫停的等你重新按開始才重做那一格。

控制程式自己停了一陣子才回來（重開、機器睡眠），回來那一輪不判卡住：那段時間是控制程式沒在看，不是工人沒回報。

控制程式被砍掉或重開時，工人不受影響、照樣做（它是系統起的，不是控制程式的子程序）。控制程式回來後要先認出還在跑的工人是不是自己當初起的那一支：起工人時，控制程式跟系統要這個工人的主程序編號與啟動時間，跟「借給哪個工人」一起記進資料檔。程序編號會被系統拿去給後來的程式用，所以兩個數字一起比才認得準。重開（或停了 30 秒以上才回來）的第一輪，拿系統現在回報的跟記的比：

- 一樣：就是當初那一支，接著看它，做到一半的那一格不重做。那一輪印 `第 1 輪：接回工人 1 個`。
- 不一樣（例如資料檔還原成舊的一份，或有人手動用同一個名字起了別的程式）：請系統收掉同名的那一支，這一格換一個執行編號重做，跟「工人不見了」算同一個重派次數。那一輪印：

  ```
  第 1 輪：對不上收掉 1 個
    錯：工作 7 執行 2：系統裡同名的工人不是當初起的那一個（記的是程序 4312、現在是程序 9087），已請系統收掉，這一格重派
  ```

- 系統那邊問不到：那一輪不收任何工人，下一輪再比。
- 系統正在收的工人（主程序已經不在、底下還有程式在收尾）不比，等它從系統名單上消失再算工人不見了。

平常每秒那一輪不比：工人活著時系統不准同名的起第二個，而這個名字只有控制程式會起。

真的砍掉 `foreman run` 再起的固定劇本是 `crates/foreman/tests/run_restart.rs`（要有使用者層 systemd，本機約 6 秒）。在 repo 根目錄跑：

```
cargo test --locked -p foreman --test run_restart -- --nocapture
```

應該看到兩段「重開後 foreman run 印的：」，一段裡有 `第 1 輪：接回工人 1 個`，另一段裡有 `第 1 輪：對不上收掉 1 個` 與上面那句錯，最後 `test result: ok. 2 passed`。

控制程式與工人混著隨機砍很多次的測試是 `crates/foreman/tests/run_and_worker_kill.rs`（要有使用者層 systemd，本機約 50 秒、GitHub 上約 45 秒）：開 100 件工作（一格 AI 與三格 AI 各半，分散在前 30 秒陸續開始），真的 `foreman run` 被強制砍 20 次、工人被整組強制砍 20 次，兩種隨機穿插，其中至少 3 次是趁控制程式停著時砍工人；查每件工作做完或照規則停下、工人沒被砍過的那一格不重做、同一件工作從頭到尾沒有同時兩個 AI 或兩個工人、至少 10 支重開的 `foreman run` 接回了工人。在 repo 根目錄跑：

```
cargo test --locked -p foreman --test run_and_worker_kill -- --nocapture
```

應該看到第一行 `真的砍控制程式與工人各 20 次（亂數種子 <數字>；…）`、一張結果表（「同時兩個 AI」「同時兩個工人」「沒被砍工人卻重做的格子」都是 0），最後 `test result: ok. 1 passed`。不過時，用那個種子重放同一組工作長度、開始時間、動作順序與間隔（真的砍在哪一刻每次還是不同）：

```
SEED=1796880967   # 換成你那次第一行印的種子
FOREMAN_BOTH_KILL_SEED="$SEED" cargo test --locked -p foreman --test run_and_worker_kill -- --nocapture
```

第一行應該印同一個種子。按 Ctrl-C 中斷過的話，照下面 `worker_kill` 那段最後的做法，用開場印的工人名字開頭收掉留下的工人。

換新版加上亂砍的測試是 `crates/foreman/tests/swap_kill.rs`（要有使用者層 systemd）。每件工作 5 格，有一般的、等別件做完才開始的、會開子工作的、表裡有關卡的、沒按開始的、中途被暫停的；真的砍控制程式與工人，中間換 3 次新版（照〈換新版之前先試跑〉那四步的做法：試跑過了 → 舊的客氣地停 → 換檔 → 起新的，其中 1 次帶資料檔改版），另有 1 個試跑沒過的新版不換上去。查每件工作做完、照表停在關卡、照安排沒動，或是被砍造成的停下（不超過 1%）；同一件對外的事最多做一次、沒有同時兩個 AI 或兩個工人、工人沒被砍過的 AI 格子不重做、每次換新版都接回還在跑的工人。分兩種：

- 縮小版（100 件、砍 20 次，本機約 45 秒）：`cargo test` 整套都會跑到，GitHub 上每張 PR 也跑。
- 千件版（1,000 件、砍 112 次，本機約 4 分半）：GitHub 上不跑（要幾分鐘，那邊的機器跑不跑得動沒量過）。要換掉巡查、工人、資料檔的寫法，或一個大階段做完時，在本機手動跑一次。

兩種都要先編測試用的新版，再跑（在 repo 根目錄）：

```
cargo build --locked -p foreman --example foreman-next
cargo test --locked -p foreman --test swap_kill -- --nocapture
```

應該看到第一行 `換新版加上亂砍・縮小版（亂數種子 <數字>；…）`、一張結果表（「同一件對外的事做兩次 0」「同時兩個 AI 0」「同時兩個工人 0」「沒被砍卻重做的格子 0」、換新版 3 次都接回），最後 `test result: ok. 1 passed; 0 failed; 1 ignored`。千件版把第二行換成：

```
cargo test --locked -p foreman --test swap_kill -- --ignored --nocapture thousand
```

結果表一樣，第一行是 `千件版`，「被砍造成的停下」是 3（故意對 3 件的同一格連砍 4 次）。不過時用第一行的種子重放：

```
SEED=1796880967   # 換成你那次第一行印的種子
FOREMAN_SWAP_KILL_SEED="$SEED" cargo test --locked -p foreman --test swap_kill -- --nocapture
```

要看系統服務變慢時一輪還在不在 1 秒內（換掉巡查或工人的寫法之後），在千件版前面加兩個設定：每次系統指令多等 0.03 秒（PATH 前面放 `crates/foreman/tests/fixtures/slow-systemd`，等多久用 `FOREMAN_SLOW_SYSTEMD=<秒>` 改），而且有一輪到 1 秒就算失敗：

```
FOREMAN_SWAP_KILL_MAX_TICK_MS=1000 PATH="$PWD/crates/foreman/tests/fixtures/slow-systemd:$PATH" cargo test --locked -p foreman --test swap_kill -- --ignored --nocapture thousand
```

結果表「巡一輪最長」那行要小於 1000 毫秒，「超過 1 秒的 0 輪」。

要看別的程式塞磁碟時一輪還在不在 1.5 秒內（換掉資料檔什麼時候等磁碟之後），用 `FOREMAN_SWAP_KILL_SLOW_DISK=<最少>-<最多>`（毫秒）：測試用 `cc` 編一個小函式庫，只讓控制程式每次等磁碟多睡這麼久，每 30 秒裡有 10 秒這樣（工人與同一台機器上別的程式不受影響）。資料檔放在記憶體（`TMPDIR=/dev/shm`），結果才不會跟著當下別人寫不寫磁碟變：

```
TMPDIR=/dev/shm FOREMAN_SWAP_KILL_SLOW_DISK=100-300 FOREMAN_SWAP_KILL_MAX_TICK_MS=1500 cargo test --locked -p foreman --test swap_kill -- --ignored --nocapture thousand
```

開頭多印一行「磁碟慢：每 30 秒裡有 10 秒，控制程式每次等磁碟多等 100～300 毫秒」；結果表「巡一輪最長」要小於 1500 毫秒，最後一行 `test result: ok.`。結果表最後一行印寫入日誌還有幾頁沒搬回主檔，超過 1,000 頁代表搬日誌那條搬不動。沒真的拖慢到（例如機器上沒有 `cc`、小函式庫沒載入）時測試會紅，訊息寫「沒看到拖慢的小程式留下的記號」。

按 Ctrl-C 中斷過的話，照下面 `worker_kill` 那段最後的做法，用開場印的工人名字開頭收掉留下的工人。

每次執行的資料夾放在資料檔旁邊的 `<資料檔名>-runs/`，AI 的資料夾放在 `<資料檔名>-work/`。重建資料檔（刪掉再開）時舊的資料夾會留著，同名的資料夾不是這次執行寫的，起工人前會被搬到旁邊（`j1-r1.old-<時間>`），裡面舊的結果不算數。AI 的資料夾與對話編號紀錄檔也一樣：`<資料檔名>-work/` 裡每件工作旁邊有一個歸屬記號 `j<工作>.owner`，記這件工作在資料檔裡建立的時間；對不上（新的工作 1 不是舊的工作 1）時，舊的 `j1/`（不是空的才搬，空的直接用）搬成 `j1.old-<時間>`、舊的 `j1-talks.json` 搬成 `j1-talks.json.old-<時間>`，新的工作不會接回舊工作的對話、也看不到它的檔。工人在系統裡的名字從這個資料夾的位置算，要搬它或改名，先停掉 `foreman run`（裝成服務的話 `systemctl --user stop foreman`）、用下面「系統裡的工人」那段收掉所有 `foreman-` 開頭的工人。

多久回報一次、多久沒回報算卡住、請收之後多久強制砍、隔多久算控制程式自己停過，四個數字都在 `watch.rs` 的 `Config::new`，每個數字旁邊寫了為什麼是這個值。

試一次真的砍工人（要先照〈建置與測試〉裝好編譯器；資料都放 `/tmp`，不碰你平常用的資料檔）。在 repo 根目錄先編好、放一份一格 AI 的表，題目讓假 AI 做 4 秒：

```
cargo build --locked
FOREMAN="$PWD/target/debug/foreman"
D=/tmp/foreman-worker-demo
rm -rf "$D"
mkdir -p "$D/tables/p"
printf 'title = "一格 AI"\nname = "ai-once"\nformat = 1\n\n[[step]]\nid = "x"\nkind = "ai"\nprompt = "p/a.md"\n' > "$D/tables/ai-once.toml"
printf '請做一件事\nfake: work 4000\n' > "$D/tables/p/a.md"
"$FOREMAN" job new "$D/tables/ai-once.toml" --project foreman --title 會被砍 --now --db "$D/demo.db"
"$FOREMAN" run --ledger "$D/ledger.log" --tables "$D/tables" --db "$D/demo.db"
```

應該看到 `開好了：工作 1「會被砍」…`，接著巡查的開場兩行與 `第 1 輪：做了 1 筆、起了工人 1 個`。巡查開著，另開一個終端機在 4 秒內砍掉那個工人：

```
systemctl --user kill --signal=SIGKILL "$(systemctl --user list-units 'foreman-*-j1-r1.service' --no-legend --plain | awk '{print $1}')"
```

不印東西。巡查那邊 1～2 秒內印 `第 N 輪：工人不見 1 個`，下一輪 `做了 1 筆、起了工人 1 個`，再過約 4 秒 `收了結果 1 筆`。按 Ctrl-C 停掉巡查，再看那件工作：

```
"$FOREMAN" job show 1 --db "$D/demo.db"
```

第一行應該是 `工作 1「會被砍」：本週，走完了（第 3 版）`，歷史裡有 `第 1 格 x 的工人不見了（連續第 1 次，最多重派 3 次）`，下一筆是 `第 1 格 x 開始做（第 1 次進這一格，執行編號 2）`。每次執行的資料夾在 `$D/demo.db-runs/`（`j1-r1`、`j1-r2`）。

上面是手動砍一次。真的砍很多次的測試是 `crates/foreman/tests/worker_kill.rs`（要有使用者層 systemd，本機約 11 秒、GitHub 上約 16 秒）：開 30 件三格 AI 的工作，隨機砍工人 30 次、凍住 10 次，查每件工作做完或照規則停下、同一件工作從頭到尾沒有同時兩個 AI；另外兩個固定劇本守「舊工人還在系統裡收尾時不起新的」與「系統正在收的工人算活著」。在 repo 根目錄跑：

```
cargo test --locked -p foreman --test worker_kill -- --nocapture
```

應該看到第一行 `真的亂砍工人（亂數種子 <數字>；…）`、一張結果表，最後 `test result: ok. 3 passed`。不過時，用那個種子重放同一組挑誰、怎麼砍、隔多久（真的撞在哪一刻每次還是不同）：

```
SEED=1796872925   # 換成你那次第一行印的種子
FOREMAN_WORKER_KILL_SEED="$SEED" cargo test --locked -p foreman --test worker_kill -- --nocapture random
```

第一行應該印同一個種子。

按 Ctrl-C 中斷過的話，被凍住的工人會留在系統裡。每支測試開場印一行 `…：這支測試的工人名字開頭 foreman-<8 字>-`，照那個開頭收掉（別收全部 `foreman-` 開頭的，會連你正在跑的 `foreman run` 的工人一起收掉）：

```
PREFIX=foreman-350ba5e4-   # 換成你那次開場印的開頭
systemctl --user kill --signal=SIGKILL "${PREFIX}*"
```

不印東西；再照〈系統裡的工人〉那段列一次，那個開頭的應該都不在了。

## 巡查

工作每往下走一步，資料檔就記一筆「接下來要做的事」（`effects` 表）：叫 AI 做某一格、叫程式做某一格、開子工作、叫停。巡查（`crates/foreman/src/engine/`）每巡一輪把還沒做完的一筆筆領出來：

- 叫 AI 做某一格、叫停：交給看著工人的那一塊（見上面〈控制程式怎麼看著工人〉），它回「做完了」才標做完，「還不行」留著下一輪再交。
- 叫程式做某一格：巡查自己做，結果送回資料檔。
- 開子工作：照清單整批開，見下面「開子工作」。
- 領之前先比執行編號：工作之後被取消、或那一格換了新的執行編號，舊的那筆不做、直接標做完（叫停例外，照做）。
- 讀不回來的工作每一輪都跳過，不送任何事。

標做完只是記帳：只改 `effects`，工作的版本號不加，也不通知畫面。

領完之後再做兩件：

- 按過開始、還沒開始的工作：要等的都做完、最早時間也到了，送「開始」讓它走；要等的有一件被取消（放棄或併進別件），送「停下等你」，你核准就現在開始。資料檔寫入前用自己的時鐘再驗一次，條件不到不寫。工作存的狀態被手改到開始不了（例如執行編號用完），送開始被拒時記一次錯（畫面看得到原文），之後不再送，重開巡查才再試一次。
- 寫了 `timeout_min` 的格子做太久：AI 格子從交給工人那一刻算、程式格子從開始做那一刻算，滿了就判成沒做完、停下等你，並叫停那一個。巡查隔了 30 秒以上才回來（剛起來、機器睡眠）的那一輪起，起點最早算到回來那一刻。程式格子在巡查裡當場做，只有對外動作一直出錯、每輪重試的才會被判逾時。

程式格子做之前先查外面做過沒。鑰匙是「工作:格子名:第幾次進這一格」，例如 `1:push:1`（工作 1 的 push 格第 1 次）；格子用名字不用序號，工作換到步驟表新版、格子位置變了，同一個動作照樣認得出做過；沒做完再試時執行編號會換、第幾次進來不變，外面上一次可能其實做完了，所以鑰匙不用執行編號。被退回後再進這一格才是新的一把鑰匙。這樣在任何兩個步驟中間被砍掉再重開，同一件對外的事最多做一次；`engine_crash` 這支測試在三種交界各砍一遍驗這件事：

```
cargo test --locked -p foreman --test engine_crash -- --nocapture
```

最後兩行應該是 `砍在交界：3 種交界，各從第 1 次砍到最後一次（9、9、15 次），真的砍到 33 輪` 與 `每一輪：3 件工作都走到做完；…`，接著 `test result: ok.`。

每個對外動作查不查得到做過沒，照下表。「查得到」的被砍重來先查，做過就不做；「重做無妨」的直接再做一次。除了 `fake-external`、`fake-facts` 與四個 `upgrade-` 開頭的，其他動作還沒有程式，這張表是寫它們時的規格。一個動作一個檔，放在 `crates/foreman/src/engine/program/`；加動作＝加一個檔、在那裡的 `PROGRAMS` 加一列、`foreman-core` 的名單與這張表各加一列（`readme_actions` 對）。要放到背景做的動作，派工單與結果檔的長相在同一個資料夾的 `message.rs`，現在還沒有程式用。
最後一欄是舊工作換到步驟表新版時：換過去之後會讓這格再做一次（退回重做、或做過的這格被新版排到後面），擋不擋。只靠流水帳的鑰匙防重做的要擋：退回再進是新的一次、新鑰匙，會在外面多做一份（見「步驟表換版」）。

| 動作 | 做什麼 | 被砍重來怎麼辦 | 換版退回時擋不擋 |
|---|---|---|---|
| `fake-external` | 假的對外動作，只在測試用，寫流水帳 | 查得到：流水帳有這把鑰匙就不做 | 擋：只靠鑰匙防重做 |
| `fake-facts` | 假的，只在測試用，交回格子 `script` 指的 JSON 小檔裡寫的資料與子工作清單（`{"facts": {…}, "children": [{"table", "title", "facts"}]}`，兩個鍵都可以省略，沒寫 `script` 等於 `{}`） | 重做無妨：不碰外面 | 不擋 |
| `upgrade-wait` | 改版工作的第一格：一般改版直接過；補判等改版時在跑的那幾件停下，最多 24 小時，同表有新改版在排就不等 | 重做無妨：只讀、不寫資料檔 | 不擋 |
| `upgrade-list` | 改版工作的第二格：列出還沒做完的舊工作、各停在哪、哪些換法做得到，寫成給 AI 的題目檔（見「步驟表改版：讓 AI 逐件判斷舊工作」） | 重做無妨：已列的那幾件不重列，題目檔重寫 | 不擋 |
| `upgrade-check` | 檢查 AI 交的每個判斷做不做得到，做不到的退回 AI 重判一次 | 重做無妨：讀過的答案檔先搬到旁邊，重做讀同一份；同一次進格不重算判錯次數 | 不擋 |
| `upgrade-apply` | 照 AI 的判斷把舊工作換到新版，列出時在跑、判斷後動過的開補判 | 重做無妨：換過的記在資料檔，不再換 | 不擋 |
| `open-workspace` | 開工作資料夾與分支 | 查得到：在就沿用 | 不擋 |
| `run-checks`、`wait-ci`、`collect-changes` | 跑檢查、等自動檢查、取回 AI 的改動 | 重做無妨：只讀，或只寫本機 | 不擋 |
| `push-branch` | 推分支 | 查得到：遠端已經是這一版就不推 | 不擋 |
| `open-pr` | 開 PR | 查得到：用分支名找，開過就沿用 | 不擋 |
| `merge` | 合併 | 查得到：PR 已經合併就跳過 | 不擋：但退回重做後走到合併會「已合併就跳過」，新改的東西不會合進去，寫合併的那一關要處理 |
| `cleanup` | 刪工作資料夾與分支 | 重做無妨：刪過的再刪一次沒事 | 不擋 |
| （還沒有）在 PR 貼留言 | GitHub 留言 | 查得到：留言裡藏一個看不見的記號寫鑰匙，找得到就不貼 | 不擋 |
| （還沒有）推播通知 | 送到手機，讀不回來 | 查不到：寧可多發還是寧可少發，寫推播的那一次先問清楚再寫 | 擋：查不到做過沒 |

程式的動作名單（`crates/foreman-core/src/actions.rs` 的 `ACTIONS`）加了動作、這張表沒寫，或最後一欄寫「擋」的動作跟名單裡標 `repeat_unsafe` 的對不上，`readme_actions` 這支測試會紅。加一個會碰外面的動作，也要在 `engine_crash` 的表加一格用它，讓它也在每種交界被砍過一遍。

### 在前景跑

`foreman run` 在終端機開著跑巡查：每秒巡一輪，有做事才印一行，按 Ctrl-C 停。它每一輪都會問使用者層 systemd 有哪些工人活著，所以要在登入的桌面或 SSH 裡跑（`systemctl --user list-units` 要能回東西）；問不到時印一次 `錯：問不到系統：…`（同一句不重複印），AI 格子不會派出去，問得到之後照常派。下面用三格程式格子的示範表走一遍，資料檔與流水帳都放 `/tmp`，不碰你平常用的那一份。在 repo 根目錄：

```
DB=/tmp/foreman-run-demo.db
LEDGER=/tmp/foreman-run-demo.log
rm -f "$DB" "$DB".lock "$DB"-wal "$DB"-shm "$LEDGER"
cargo run -q --locked -p foreman -- job new examples/tables/demo-program.toml --project foreman --title 跑巡查 --now --db "$DB"
cargo run -q --locked -p foreman -- run --ledger "$LEDGER" --tables examples/tables --db "$DB"
```

應該看到開場三行 `巡查開始：資料檔 /tmp/foreman-run-demo.db，每 1 秒一輪。…`、`AI 格子交給工人做（假 AI；要叫真的 Claude Code 加 --ai claude），每次執行的資料夾在 /tmp/foreman-run-demo.db-runs，AI 的資料夾在 /tmp/foreman-run-demo.db-work` 與 `指令通道：/tmp/foreman-run-demo.db.sock（控制程式開著時，job 的寫入指令從這裡送進來）`，接著每秒一行 `第 1 輪：做了 1 筆`、`第 2 輪：做了 1 筆`、`第 3 輪：做了 1 筆`，之後沒事做的輪不印。按一次 Ctrl-C，做完那一輪就停，最後一行是 `停了：共巡 N 輪、做了 3 筆、跑了 N 秒；一輪最長 N 毫秒、平均 N 毫秒；最慢那輪：系統指令 N 次 N 毫秒、寫資料檔 N 次 N 毫秒。`，結束碼 0。哪一輪花了 1 秒以上會當場多印一行 `慢：第 N 輪花了 N 毫秒：系統指令 N 次 N 毫秒、寫資料檔 N 次 N 毫秒、留到下一輪的待辦 N 件`，平常不會出現；一輪處理要做的事最多花 0.3 秒，做不完的留到下一輪接著做。這時 `job show 1` 的第一行是 `工作 1「跑巡查」：本週，走完了（第 4 版）`，`cat "$LEDGER"` 是三行，每格一把鑰匙。

- `--ledger`：假的對外動作（`fake-external`）寫在哪個檔，就是上面說的流水帳。現在程式格子能做的對外動作只有假的，所以一定要給；接上真的對外動作後拿掉。檔第一次記才建，放它的資料夾要先在。最後一行寫到一半（被砍、斷電）算那次沒寫，下次寫之前切掉；指到的檔最後一行看不出是流水帳寫的（例如打錯指到別的檔），每輪報錯、不動那個檔。
- `--tables`：開子工作時去哪個資料夾找表。
- `--db`：不給用跟 `job` 指令一樣的預設位置。資料檔還不在就不跑（先用 `job new` 開一件），免得打錯路徑時悄悄開一個空的。
- `--every <毫秒>`：每幾毫秒巡一輪，預設 1000，最多 10000（兩輪隔超過 30 秒，巡查會當成自己停過、把做太久的計時歸零）。測試用它跑快一點。
- `--ai fake|claude`：AI 格子交給誰做，預設 `fake`（假 AI）；`claude` 叫真的 Claude Code，見〈工人〉的「叫真的 Claude Code」。
- `--claude-every <毫秒>`：只有 `--ai claude` 收。開著時每幾毫秒看一次 Claude Code 的版本，預設與上限都是 600000（10 分鐘）；測試用它看快一點。

出錯時錯誤原文接在那一輪下面，開頭是 `  錯：`；同一個錯連著好幾輪只印第一次，換了內容才再印。有工作存的狀態讀不回來時，那一輪寫 `；跳過讀不回來的 N 件（工作 a、b）`。

巡查跑著的時候握著資料檔的寫入權（資料檔同時只有一支程式能寫），同時在資料檔旁邊開一個指令通道（`<資料檔>.sock`，本機的連接口，只有你這個帳號連得進去）。`job new`、`job start`、`job approve` 這類會改資料的指令在另一個終端機照常下：拿不到寫入權就從通道交給巡查寫，跟巡查排同一隊，印的字與結束碼跟巡查沒開時一樣。巡查那邊每收到一個就印一行，例如 `指令：核准 工作 1 → 照做了（第 4 版）`、`指令：核准 工作 2 → 沒照做：…`，指令拿到結束碼 4（不知道寫進去沒有）時回來這裡查；控制程式在寫完、印出那一行之前就被砍的話這裡沒有，以 `job show` 為準。`job show`、`job list` 照常能看。

保護跟巡查沒開時一樣：用你帳號跑的任何程式（包括 AI）都送得進核准。按 Ctrl-C 停下時通道跟著刪掉；被 `kill -9` 留下的舊通道，下次起巡查時自己清掉，中間指令照常直接寫。

某一輪卡住、按一次 Ctrl-C 停不下來時，再按一次就馬上停，跟被強制砍一樣，資料檔與流水帳都不會壞，下次起來接著走。

| 結束碼 | 什麼時候 |
|---|---|
| 0 | 按 Ctrl-C 或收到 SIGTERM，做完那一輪停下 |
| 2 | 參數打錯、資料檔還不在、`--tables` 不是資料夾、`--ledger` 放的資料夾不在、`--ai-path-prepend` 的資料夾不在、`--ai claude` 在 PATH 找不到 `claude`（幾個錯一起印），或讀不到它的版本又沒有驗過的舊版；指令通道開不了（資料檔路徑太長、連接口的路徑超過系統上限 107 個位元組，換短一點的路徑；或建不了檔） |
| 3 | 另一支程式正在寫同一個資料檔 |
| 75 | 跑到一半寫資料檔的那一支停了（暫時失敗，重起一次通常就好；裝成服務時系統會自己重起）；`--ai claude` 開場時另一個驗 Claude Code 的正在跑 |
| 78 | `--ai claude` 沒有驗過、能用的 Claude Code：開場先驗沒過或沒驗成、這一版之前沒過又沒有舊版，或跑著的時候正在用的那一份被刪掉、手動重驗沒過而且沒有上一個驗過的（見〈Claude Code 升版怎麼驗〉；重起會先驗、要用額度，所以交給人） |
| 130、143 | 第二次按 Ctrl-C（130）或第二次 SIGTERM（143），馬上停 |

被強制砍（`kill -9`）也不重做：`run_kill` 這支測試真的起 `foreman run`、隨機等一下就 `kill -9`，重複 30 次：

```
cargo test --locked -p foreman --test run_kill -- --nocapture
```

應該看到 `30 次都是被 kill -9 收掉的；…`、`…0 件因為被砍而停下`、`流水帳 N 行、N 把鑰匙各一行；要做的事全部標做完`，接著 `test result: ok.`。種子印在第一行，`FOREMAN_KILL_SEED=<種子>` 重放同一組等待時間。

### 裝成常駐服務

不想開著一個終端機顧巡查時，把它裝成你帳號底下的系統服務（使用者層 systemd，不用管理員密碼）：開機自己起；被砍掉或當掉，系統 1 秒後把它起回來，起回來那一輪核對還在跑的工人，印 `第 1 輪：接回工人 N 個`，工作不重做。

動手之前：

1. 資料檔要已經在（先用 `job new` 開過一件工作），終端機裡沒有別支 `foreman run` 開著（同一個資料檔只能有一支在寫）。
2. 裝一份不在建置資料夾的程式。服務檔記的是執行檔的完整路徑，`target/` 底下那份在你刪工作資料夾、`cargo clean` 之後就不在，服務會起不來（從 `target/` 裝也照裝，只多印一行提醒）。在 repo 根目錄：

```
cargo install --locked --path crates/foreman
```

應該看到 `Installed package` 開頭、提到 `foreman` 的那一行，之後 `~/.cargo/bin/foreman --version` 印得出版號。

裝。在 repo 根目錄（範例用示範表資料夾，換成你自己的就改 `TABLES`）：

```
LEDGER="$HOME/.local/share/foreman/outside.log"
TABLES="$PWD/examples/tables"
~/.cargo/bin/foreman service install --ledger "$LEDGER" --tables "$TABLES"
```

應該看到 `寫好服務檔：` 加上 `~/.config/systemd/user/foreman.service` 的完整路徑，接著執行檔、資料檔、步驟表、流水帳四行完整路徑，最後 `已設成開機自己起，也起好了（等了 3 秒還在跑）。…`，結束碼 0。裝的時候就把路徑都換成完整的寫進服務檔：系統起的服務拿不到你終端機目前在哪個資料夾、`XDG_DATA_HOME` 這類設定。裝之前跟 `run` 開頭查同樣的東西，有錯全部印出、不寫服務檔。

- `--db`：不給用跟 `run` 一樣的預設位置（裝的當下算好寫進去）。
- `--name <名字>`：換服務名字，預設 `foreman`；只准英數字、`-`、`_`。不准 `foreman-` 開頭：工人的名字都是 `foreman-` 開頭，〈系統裡的工人〉教的收掉所有工人會連它一起收。下面的指令把 `foreman` 換成你給的名字。
- `--runtime`：只裝到這次開機，重開機就不見（服務檔放 `/run/user/<帳號編號>/systemd/user/`），想先試用時用；拿掉時也要帶 `--runtime`。

日常要用的：

| 要做的事 | 指令 | 應該看到 |
|---|---|---|
| 看它在做什麼 | `journalctl --user -u foreman -f` | 巡查每輪印的那幾行，按 Ctrl-C 離開（服務照跑） |
| 看它還在不在 | `systemctl --user status foreman` | `Active: active (running)` |
| 下 `job new`、`job start` 這類改資料的指令 | 照常下，不用停服務（從指令通道交給服務裡的控制程式寫，見〈在前景跑〉） | 跟沒開服務時一樣的字與結束碼；紀錄裡多一行 `指令：…` |
| 換新版程式 | 照〈換新版之前先試跑〉四步：先編、試跑、過了才 `cargo install` 與 `systemctl --user restart foreman` | 試跑印 `過了：可以換成這一版`；重啟後紀錄有 `第 1 輪：接回工人 N 個` |
| 換流水帳、步驟表、資料檔的位置 | 換掉參數再跑一次 `service install` | 第一行變成 `換好服務檔：…`，控制程式換一支 |

什麼時候系統會把它起回來：被砍掉、當掉、寫資料檔的那一支停了（結束碼 75）都會，1 秒後起。這幾種不起：你用 `systemctl --user stop` 停的；結束碼 2（參數或檔案錯了，重起也一樣錯）；結束碼 3（另一支程式在寫同一個資料檔，例如你在終端機手動跑的 `foreman run`，服務不搶）。60 秒內起了 5 次就停下不再起，而且**不會通知你**，要自己看 `systemctl --user status foreman`。

拿掉：

```
~/.cargo/bin/foreman service remove
```

應該看到 `停了、取消開機自己起、刪掉服務檔：…` 與 `還在跑的工人不受影響，…`，結束碼 0。之後 `systemctl --user status foreman` 回 `Unit foreman.service could not be found.`。

服務檔第一行是 `# 由 foreman service install 寫的（指紋 …）`，指紋是其餘內容算出來的，改一個字就對不上。被手改過、或不是這支程式寫的同名服務檔，`install` 與 `remove` 都不動它、不停服務（結束碼 1），印出要你自己下的兩行指令。`systemctl --user edit foreman` 產生的補充設定（`foreman.service.d/`）不算在指紋裡，裝的時候會一起套用，拿掉時留著。

出錯時：

| 你看到的 | 怎麼辦 |
|---|---|
| `沒起來：控制程式起來後馬上結束了，結束碼 3（另一支程式正在寫同一個資料檔）` | 停掉另一支（例如終端機裡的 `foreman run`），再 `systemctl --user start foreman`；服務檔已經寫好，不必重裝 |
| `沒起來：…結束碼 2（參數或檔案錯了）` 或其他原因 | `journalctl --user -u foreman -n 20` 看原文，修好再跑一次 `service install` |
| `systemctl --user status foreman` 有 `Start request repeated too quickly.` | 60 秒內連當 5 次被系統停下。先照上一列看原因，修好後 `systemctl --user reset-failed foreman && systemctl --user start foreman` |
| `沒有照做：… 被手改過` 或 `不是 foreman service install 寫的` | 照它印的兩行（`systemctl --user disable --now …`、`rm …`）自己拿掉，再跑一次 `service install` |
| `另一處已經有同名的服務檔：…` | 兩份會打架。照它印的 `service remove`（加或拿掉 `--runtime`）拿掉那一份再裝 |

| `service` 的結束碼 | 什麼時候 |
|---|---|
| 0 | 照做了 |
| 1 | 沒照做：服務檔被手改過或不是它寫的、另一處有同名的、裝了但沒起來（服務檔留著）、要拿掉的服務檔不在 |
| 2 | 參數或檔案錯了（幾個錯一起印；同時有結束碼 1 的錯也回 2）；或叫系統的指令失敗、再問一次狀態也不對，印原文 |

真的裝一次、砍兩次、拿掉的測試（用 `--runtime` 與測試自己的名字，不碰你裝的那個）：

```
cargo test --locked -p foreman --test service_install -- --nocapture
```

應該看到劇本一印兩次 `第 1 輪：接回工人 1 個`，接著 `test result: ok. 4 passed`。

### 換新版之前先試跑

新版程式第一次開資料檔時，會把資料檔升到它的結構（跑還沒跑過的改版檔）；升過之後舊版就開不了。新版的改版檔寫壞、或新版讀不回現在的工作，要等它動到真的資料檔才知道就來不及了。所以換之前，先用還沒裝上去的新版拿資料檔的**副本**試一遍：複製、升級、把每件工作讀回來。原本的資料檔從頭到尾只被唯讀開過，控制程式開著也能試。

換新版的四步，在 repo 根目錄（已經切到要換的那一版；試跑與 `cargo install` 之間不要換 commit：`cargo install` 會照當下的程式碼再編一次，換了 commit 試的跟裝的就不是同一份程式）：

1. 先編、還不裝：

   ```
   cargo build --release --locked -p foreman
   ```

   應該看到最後一行 `Finished`。

2. 用編好的那支試跑。`--db` 要給跟服務一樣的資料檔（`systemctl --user cat foreman` 那行 `ExecStart` 裡 `--db` 後面那個；沒裝成服務、也沒給過 `--db` 的，不帶就是預設位置）：

   ```
   target/release/foreman selfcheck --db ~/.local/share/foreman/foreman.db
   ```

   過了的樣子（結束碼 0）：

   ```
   試跑：用這一版（懂到第 10 版）試資料檔的副本，原本的資料檔不動
     複製：…/foreman.db（第 9 版、1204 件工作）→ …/foreman.db.selfcheck/copy.db
     改版：第 9 版 → 第 10 版，跑了第 10 號改版檔
     讀回：1204 件工作都讀得回來（還沒結束的 37 件）；凍結的步驟表 7 份、還沒做的事 52 筆、執行紀錄都讀得回來
   過了：可以換成這一版（讀了 1204 件工作、7 份步驟表）。副本已刪掉。
   ```

   沒過的樣子（結束碼 1）：最後一行 `沒過：不要換成這一版。原本的資料檔沒動；副本留在 …/copy.db 給你查。`，上面幾行寫哪裡不過。**沒過就停在這一步**，舊的照跑，不要往下做。

3. 印 `過了` 才裝、重啟：

   ```
   cargo install --locked --path crates/foreman
   systemctl --user restart foreman
   ```

4. 看新版有沒有接回還在跑的工人：

   ```
   journalctl --user -u foreman -n 20
   ```

   應該看到 `第 1 輪：接回工人 N 個`（N 是換的當下還在跑的工人數，0 也正常），不該有 `對不上收掉`。

| `selfcheck` 的結束碼 | 什麼時候 | 再跑一次會不會不一樣 |
|---|---|---|
| 0 | 過了 | — |
| 1 | 這一版不能換：改版失敗、改版後工作變少、還沒結束的工作讀不回來、還沒做的事讀不懂、資料檔比這一版新 | 不會，要改程式或先處理那幾件 |
| 2 | 參數打錯、資料檔不在、`--db` 指到的不是 foreman 的資料檔、是空檔、路徑不是 UTF-8；這時旁邊不建任何東西 | 不會 |
| 75 | 副本寫不出來或改版時寫不進去（磁碟滿、資料夾建不了、權限）、另一個試跑正在跑 | 會，等一下再跑 |

- 已經做完、取消的工作，步驟表這一版讀不回來只印一行 `另有 N 份已結束工作的步驟表這一版讀不回，不擋`：它們不會再照表走。
- 副本放在資料檔旁邊的 `<資料檔>.selfcheck/` 資料夾（只有你讀得到，裡面是全部工作的內容）。過了就刪；沒過留著給你查，下一次試跑開始時清掉。過了但副本刪不掉時，最後一行是 `過了：…副本沒刪掉：` 加原因，判定照樣是過了，副本自己刪或等下一次試跑清。
- 試跑沒驗到的：試跑之後、真的換上去之前才開的工作。換的動作緊接在試跑後面做。

### 開子工作

大工作走到開子工作那一格時，巡查照前一格交回的清單開子工作。清單每件寫表名、標題、開工作時給的資料。表名發布過（見「發布步驟表與試用版」）就用登記的現行版，放表資料夾裡的檔改了沒發布也照舊用現行版；沒發布過才讀放表資料夾裡的 `<表名>.toml`（巡查啟動時給的資料夾），在開的那一刻凍結，不登記。

- 讀到現行版之後、寫進去之前剛好有人發布新版：這一輪記一筆錯，下一輪照新的現行版開。
- 表名只收小寫英文、數字、`-`，而且要跟表裡寫的 `name` 一樣；資料夾裡指到外面的連結不讀。清單可能是 AI 寫的，不讓它指到資料夾外面的檔。
- 一批在同一筆寫入裡全部開好，連「開子工作」那筆標做完：在任何一刻被砍掉，子工作要嘛一件都沒有、要嘛全部都在。子工作跟大工作同一個專案、主線，放本週、算按過開始，開出來就走。
- 有一件開不成（表找不到、表有錯、給的資料不對、標題空白），一件都不開，大工作停下等你，原因寫第幾件哪裡不對。修好表按再試會重新讀表再開；清單本身寫錯修不好，只能放棄重開。
- 子工作都結束（做完或取消）後巡查推大工作往下走；有取消的就停下等你，按核准才走。
- 大工作放棄時，巡查先放棄它開的、還沒結束的子工作（原因「跟著父工作 N 放棄」），孫工作下一輪跟著放。
- 大工作移出本週：子工作照跑，大工作不往下走；整批還沒開的先不開。拉回本週按開始才接著。
- 退回後再進開子工作那一格，照清單再開一批新的；上一批一定都結束了，不會兩批同時在跑（資料檔自己擋）。

```
cargo test --locked -p foreman --test engine_children -- --nocapture
```

應該看到 `第 2 輪：工作 1 開出 3 件子工作（本週、按過開始）：…`、`第 4 輪：子工作都做完了，工作 1 往下走`，以及 `砍在開子工作的交界：2 種交界（…），各從第 1 次砍到最後一次（3、3 次），共 6 輪`，接著 `test result: ok.`。

## 控制程式行數

```
bash scripts/control-lines.sh
```

印出兩行：`控制程式行數：` 加數字（各 crate 的 `src/`，不含測試、不含網頁後端）與 `網頁後端行數：` 加數字（哪幾個位置算網頁後端見腳本開頭的註解，還沒有時是 `0（還沒有網頁後端）`）。加 `--detail` 再列控制程式每一塊各幾行：

```
bash scripts/control-lines.sh --detail
```

應該看到上面兩行，接著每一塊一行（像 `  crates/foreman/src/worker/：4062`，由大到小），最後一行 `各塊合計：` 加的數字跟第一行一樣。

## 新首頁

新首頁的畫面在 `web/`，現在讀 `web/fixtures/` 的假資料。需要 Node 22.7 以上（`node --version` 看）。

打開：

```
node scripts/web-dev.mjs
```

應該看到第一行 `新首頁：http://127.0.0.1:7340/`，第二行列出情境名。瀏覽器開那個網址是平常那份；網址後面加 `?f=offline` 這類換一份，每份演什麼見 `web/format/README.md`「假資料」那節。7340 被佔用時加 `--port 7341`。

第三行是配對碼 `00000000`。打開 `?f=unpaired` 那份時頁頂下面有配對列，填這組按〔配對〕，會改東西的按鈕才按得動。假資料的開機編號固定，同一個瀏覽器配過一次後，之後打開 `?f=unpaired` 也顯示已配對；要回到沒配對，在瀏覽器的開發者工具（F12 →「Application」→「Local Storage」）清掉這個網址的資料再重新整理。

跑測試（不用瀏覽器，CI 也跑這行）：

```
node --test web/tests/*.test.mjs
```

最後幾行應該是 `ℹ fail 0`。

在真瀏覽器檢查每份假資料的寬螢幕與手機寬度（要 playwright 與它的 chromium；沒裝時這支會印裝法並結束）：

```
node scripts/web-check.mjs
node scripts/web-check.mjs --self-test
```

第一個指令印的最後一行應該每一項都是 0，截圖在 `target/web-shots/`；第二個指令應該印一行「自我檢查：」開頭，前三類各至少 1 處、合格那段 0 處。任一項不是 0 時，上面會逐條列出是哪份、哪個寬度、哪一段字。
