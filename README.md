# foreman
常駐的開發流程控制程式（Rust）

## 建置與測試

需要 [rustup](https://rustup.rs)；編譯器版本寫在 `rust-toolchain.toml`，第一次跑 `cargo` 時會自動裝。

```
cargo build
cargo test
```

`cargo build` 成功時最後一行是 `Finished`；`cargo test` 每一組最後一行是 `test result: ok.`。

要加外部套件，先在 `deps-allowlist.toml` 補一項並寫理由，不在清單上的套件建置會失敗，錯誤訊息會印出要補的那幾行。

`bash scripts/control-lines.sh` 印出控制程式（`src/`，不含測試）現在幾行。
