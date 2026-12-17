//! 跟 GitHub 講話的一層：叫 `gh` 的唯一出口（`gh.rs`）與測試、`--github fake` 用的假 GitHub（`fake.rs`）。
//! 推分支、開 PR、等 CI、合併這四個動作本身在 `engine/program/github/`。

pub mod fake;
pub mod gh;
