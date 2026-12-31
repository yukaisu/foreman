//! foreman：常駐的開發流程控制程式（執行檔這一半；只看輸入算答案的部分在 foreman-core）。
//! 讀檔、資料檔（`store`）這類碰外面的事放這一半。
//!
//! `src/` 裡不寫測試（測試一律放 `tests/`），各 crate `src/` 的行數就是控制程式本身的行數（網頁後端那兩個位置另算，見腳本），
//! 由 `scripts/control-lines.sh` 計算、`tests/src_has_no_inline_tests.rs` 守。

pub mod access;
pub mod backup;
pub mod backup_daily;
pub mod backup_put_back;
pub mod backup_work;
pub mod batch_watch;
pub mod build_sweep;
pub mod card_view;
pub mod checks_queue;
pub mod claude_keeper;
pub mod claude_versions;
pub mod cli;
pub mod cmd_access;
pub mod cmd_account;
pub mod cmd_backup;
pub mod cmd_board;
pub mod cmd_claude_check;
pub mod cmd_job;
pub mod cmd_mainline;
pub mod cmd_notify;
pub mod cmd_outputs;
pub mod cmd_outputs_move;
pub mod cmd_program;
pub mod cmd_project;
pub mod cmd_run;
pub mod cmd_selfcheck;
pub mod cmd_service;
pub mod cmd_small;
pub mod cmd_stage;
pub mod cmd_stats;
pub mod cmd_table;
pub mod cmd_upgrade;
pub mod cmd_versions;
pub mod cmd_walk;
pub mod cmd_web;
pub mod digest;
pub mod engine;
pub mod exit;
pub mod github;
pub mod guard;
pub mod inbox;
pub mod load;
pub mod local_repo;
pub mod notify;
pub mod only_you;
pub mod outbound;
pub mod pace_watch;
pub mod paused_work;
pub mod read_file;
pub mod run_limited;
mod scratch;
pub mod shipped;
pub mod stats;
pub mod store;
pub mod taipei;
pub mod timer_watch;
pub mod typed;
pub mod upgrade_view;
pub mod web;
pub mod who;
pub mod worker;
pub mod workspace;
