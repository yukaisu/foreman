use std::process::ExitCode;

fn main() -> ExitCode {
    // 不用 std::env::args：參數不是 UTF-8 時它會直接 panic。用法與分派在 `foreman::cli`。
    ExitCode::from(foreman::cli::main(std::env::args_os().skip(1).collect()))
}
