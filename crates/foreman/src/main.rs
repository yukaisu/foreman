use std::process::ExitCode;

const USAGE: &str = "用法：
  foreman table check <步驟表.toml>   查一份步驟表合不合格，合格就列出每一格
  foreman --version";

// 子指令還很少，參數自己讀，不為了它加一個套件；指令變多時再換。
fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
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
