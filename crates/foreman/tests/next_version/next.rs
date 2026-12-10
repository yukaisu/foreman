//! 只給測試用的「下一版」foreman：比正式版多一號（或兩號）改版檔，其他指令一模一樣（叫同一個 `foreman::cli::main`）。
//! 換新版的測試拿它當新版；試跑的測試拿它演改版檔寫壞、改版把工作弄丟。改版檔清單與模式見 `steps.rs`。
//!
//! 在 Cargo.toml 登記成 example（`foreman-next`）：`cargo install` 不會裝它，不會跑到使用者的 PATH 上；
//! 不在 `src/`，不算控制程式行數。檔名不叫 `main.rs`：cargo 會把 `tests/<資料夾>/main.rs` 多認成一支測試。

#[path = "steps.rs"]
mod next_steps;

use std::process::ExitCode;

fn main() -> ExitCode {
    let mode = std::env::var("FOREMAN_NEXT").ok();
    match next_steps::steps_for(mode.as_deref()) {
        Ok(list) => foreman::store::schema::set_steps(list),
        Err(why) => {
            eprintln!("{why}");
            return ExitCode::from(foreman::exit::BAD_INPUT);
        }
    }
    ExitCode::from(foreman::cli::main(std::env::args_os().skip(1).collect()))
}
