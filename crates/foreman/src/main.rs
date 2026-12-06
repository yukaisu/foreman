use std::process::ExitCode;

const USAGE: &str = "用法：
  foreman table check <步驟表.toml>   查一份步驟表合不合格，合格就列出每一格
  foreman --version";

// 子指令還很少，參數自己讀，不為了它加一個套件；指令變多時再換。
fn main() -> ExitCode {
    // 不用 std::env::args：參數不是 UTF-8 時它會直接 panic，這裡要的是照用法錯處理。
    let args = std::env::args_os().skip(1);
    let args: Vec<String> = args.map(|a| a.to_string_lossy().into_owned()).collect();
    let args: Vec<&str> = args.iter().map(String::as_str).collect();
    match args.as_slice() {
        ["--version"] | ["-V"] => {
            println!("foreman {}", env!("CARGO_PKG_VERSION"));
            ExitCode::SUCCESS
        }
        ["table", "check", path] => ExitCode::from(foreman::cmd_table::run_check(path)),
        _ => {
            eprintln!("{USAGE}");
            ExitCode::from(2)
        }
    }
}
