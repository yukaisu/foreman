# foreman
常駐的開發流程控制程式（Rust）

| 你要做的事 | 照哪一節做 |
|---|---|
| 把程式編起來、跑測試 | 建置與測試 |
| 查一份步驟表寫得對不對 | 查一份步驟表 |
| 寫一份新的步驟表 | 步驟表怎麼寫 |
| 加一個外部套件 | 加外部套件 |
| 替資料檔加欄位或加表 | 資料檔 |
| 手動跑一次工人、看假 AI 會演什麼 | 工人 |
| 看控制程式現在幾行 | 控制程式行數 |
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

合格的表最後可能多一行 `提醒：`，列出表裡用到、但現在只有名字還沒有程式的動作；這不算錯。

## 步驟表怎麼寫

格式說明只有一份，就是範例檔本身的註解：

- `examples/tables/code-change.toml`：改一段程式的流程，每個欄位第一次出現的地方有說明。
- `examples/tables/umbrella.toml`：一件工作開幾件子工作並等它們做完。

抄一份範例去改，改完照上一節查。表裡寫的提示詞檔與腳本檔，路徑是從表所在的資料夾算起，所以表要跟它用到的 `prompts/`、`checks/` 放在一起；只把表複製到別處，查表會說找不到那些檔。提示詞與腳本要是表的資料夾底下的文字檔；用連結指到資料夾外面會被擋（`FileOutside`）。

格式加了欄位卻沒寫進範例，測試會紅。

## 加外部套件

先在 `deps-allowlist.toml` 補一項並寫理由，再改 `Cargo.toml`。不在清單上的套件建置會失敗，錯誤訊息會印出要補的那幾行；清單上有、卻沒有任何 `Cargo.toml` 在用的，建置也會失敗。

`crates/foreman-core` 能用的套件另有一份更短的名單，在 `crates/foreman/tests/core_deps.rs`。

## 資料檔

所有工作的狀態存在一個 SQLite 檔。它的結構（有哪些表、哪些欄位）寫在 `crates/foreman/migrations/`，一個編號一個檔；程式開資料檔時會把還沒跑過的編號照順序跑完。已經合併的檔不能改，要改結構就加下一號：

1. 在 `crates/foreman/migrations/` 加 `NNN_名字.sql`（NNN 接著現有的最大號，例如現在最大是 `006_runs_fill.sql`，下一個就是 `007_…`），並在 `crates/foreman/src/store/schema.rs` 的 `MIGRATIONS` 照順序加一列。
2. 產一份這一版的樣本資料：

   ```
   cargo test --locked -p foreman --test store_migrations -- --ignored write_sample_for_latest
   ```

   應該印出 `寫好 …/tests/fixtures/db/vNNN.sql`，並多出那個檔。它的內容是用現在的程式開出來、走出來的工作，不要手改。
3. 跑 `cargo test --locked -p foreman --test store_migrations`。第一次會紅，訊息寫「NNN_名字 的指紋是 …」；把這個名字和指紋照順序加進同一個測試檔的 `PINNED`。再紅一次、訊息寫「PLACES 沒寫第 N 版樣本的答案」時，在同一個檔的 `PLACES` 加一列（新樣本跟上一版同一支程式造的就寫 `(N, BUILT)`）。
4. 再跑一次，最後一行是 `test result: ok.`；加 `-- --nocapture` 會看到「驗了 N 份樣本資料檔…都升到最新的第 N 版」。

改結構和補舊資料分成兩號：加欄位、建表一號，把舊資料補進新欄位另一號。改版檔只寫升上去的方向；升級失敗時整筆退回，資料檔停在原本的版本。

整個 repo 只有 `crates/foreman/src/store/writer.rs` 會開可以寫的連線，寫入的指令只在它和 `store/apply.rs` 兩個檔，其他地方都用只能讀的方式開；`store_single_writer` 這支測試守著。

版本號什麼時候加一：`jobs` 那一列每改一次加 1，一件事連走幾格只加一次。不該讓版本號動的資料（工人還活著、要做的事做完的時間、使用者看過沒）放別張表，不寫進 `jobs`。資料檔自己擋：改 `jobs` 卻沒把版本號剛好加 1 的指令會被拒絕。之後的改版檔要補舊資料、會改到 `jobs` 時，同一句加 `version = version + 1`；要整張重建 `jobs`，在同一個檔把 `jobs_write_bumps_version`、`jobs_place_rules_update`、`jobs_place_rules_insert` 三個觸發器建回來，漏了 `store_apply`、`store_place` 的測試會紅。

去處與按過開始：每件工作在 `jobs` 上有 `place`（去處：還沒決定、以後、本週、暫停、做完、放棄）、`place_since`（什麼時候換到這個去處）、`started`（這次進本週後按過〔開始〕沒有）。只有放在本週、而且按過開始的工作才會往下走（判斷寫在 `foreman-core` 的 `place::may_go`，派工、巡查也問它）。改去處、按開始走 `Handle::move_job`；外面直接送開始、下一格、停下一律不收。移出本週時在跑的 AI 會被叫停，狀態記成 `halted`，拉回本週再按開始從那一格重做。被取消的工作去處一律是放棄。去處、按過開始、狀態三樣對不上（例如 AI 在跑卻不在本週）的寫入，資料檔自己擋。


每次執行：AI 或程式每開始做一格，`runs` 表記一列（工作、執行編號、第幾格、第幾次進這一格、開始時間），離開那一格時同一筆寫入填上結束時間與結果。結果有七種：`passed`（過）、`failed`（不過）、`broken`（沒做完）、`children_done`（子工作都結束）、`cancelled`（取消）、`lost`（工人不見了）、`halted`（被移出本週叫停），還沒結束的是空的。審查第幾輪看 `entry`，結論看 `result`。同一列的 `worker`（借給哪個工人）、`lease_until`（幾點前要回報）、`beat_at`、`last_output_at`（AI 最後一次有輸出）、`present`（工人在不在）、`present_changed_at` 是記帳：走 `Handle::ledger`，只改還沒結束的那一列，不碰 `jobs`、版本號不加、不發通知。工人連續不見的那一格最多重派 3 次，第 4 次停下等你。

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
| `beat.json` | 工人（每隔一段時間整檔換掉） | 控制程式 | 回報：第幾次、AI 還在不在、AI 最後一次有輸出是幾點 |
| `result.json` | 工人（只寫一次） | 控制程式 | 結果：過、不過（帶原因）、沒做完（帶原因） |
| `ai-stderr.log` | AI 的錯誤輸出 | 人 | 查問題用，接在後面寫 |

過不過只看 AI 交的結果行，不看 AI 的結束碼。AI 被訊號砍掉時工人不寫結果、結束碼 3；`result.json` 已經在時工人不再叫 AI。欄位與規則的正本在 `crates/foreman/src/worker/` 各檔的檔頭。

手動跑一次（用假 AI，不叫真的 Claude Code；要先照〈建置與測試〉裝好編譯器）。在 repo 根目錄先編好，再放一份派工單：

```
cargo build --locked
FOREMAN="$PWD/target/debug/foreman"
RUN="$(mktemp -d)/j7-r2"
mkdir -p "$RUN"
cat > "$RUN/order.json" <<JSON
{"format":1,"job":7,"run":2,"step":1,"step_name":"審查","entry":1,
 "prompt":"請審查\nfake: work 300\nfake: result failed 少了測試",
 "feedback":[],"model":null,"conversation":null,"beat_every_ms":100,
 "ai":{"argv":["$FOREMAN","fake-ai"]}}
JSON
"$FOREMAN" worker "$RUN"; echo "結束碼 $?"
```

應該看到 `工人結束：工作 7、執行編號 2、結果 failed、AI 結束碼 0、花了 0.3 秒` 和 `結束碼 0`（秒數每次略有不同）。接著：

```
cat "$RUN/result.json"
```

應該印 `{"format":1,"run":2,"outcome":{"kind":"failed","reason":"少了測試"}}`。同一個資料夾再跑一次 `"$FOREMAN" worker "$RUN"`，會印「結果本來就在、沒叫 AI」、結束碼 0，結果檔不變。

假 AI 照題目裡 `fake:` 開頭的行演（做多久、印不印維持連線、交什麼結果、結束碼幾號）。指令表只寫在 `crates/foreman/src/worker/fake_ai.rs` 的檔頭，要演別的情況就改 `prompt`：一行一個指令，例如要它交「過」但結束碼是 1，`prompt` 寫 `"fake: result passed\nfake: exit 1"`。

## 控制程式行數

```
bash scripts/control-lines.sh
```

印出一行 `控制程式行數：` 加數字，算的是兩個 crate 的 `src/`，不含測試。

## 新首頁

新首頁的畫面在 `web/`，現在讀 `web/fixtures/` 的假資料。需要 Node 22.7 以上（`node --version` 看）。

打開：

```
node scripts/web-dev.mjs
```

應該看到第一行 `新首頁：http://127.0.0.1:7340/`，第二行列出情境名。瀏覽器開那個網址是平常那份；網址後面加 `?f=offline` 這類換一份，每份演什麼見 `web/format/README.md`「假資料」那節。7340 被佔用時加 `--port 7341`。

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
