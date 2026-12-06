# foreman
常駐的開發流程控制程式（Rust）

| 你要做的事 | 照哪一節做 |
|---|---|
| 把程式編起來、跑測試 | 建置與測試 |
| 查一份步驟表寫得對不對 | 查一份步驟表 |
| 寫一份新的步驟表 | 步驟表怎麼寫 |
| 加一個外部套件 | 加外部套件 |
| 看控制程式現在幾行 | 控制程式行數 |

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

## 控制程式行數

```
bash scripts/control-lines.sh
```

印出一行 `控制程式行數：` 加數字，算的是兩個 crate 的 `src/`，不含測試。
