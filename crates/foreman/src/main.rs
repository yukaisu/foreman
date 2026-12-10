use std::process::ExitCode;

const USAGE: &str = "用法：
  foreman table check <步驟表.toml>   查一份步驟表合不合格，合格就列出每一格
  foreman job new <步驟表.toml> --project <專案> --title <標題> [--stream <主線>]
                  [--moved-from <舊線代號>] [--now] [--given 名字=值]…
                  [--after <編號>]… [--not-before <+30m、+2h、+1d 或 2026-12-10T09:00+08:00>]
                                      開一件工作；開出來停著，還沒決定哪週做；帶 --now 直接放本週並開始。
                                      --after、--not-before 是開始前要等的：按過開始後等到了才真的開始
  foreman job start <編號> --seen <版本號>
                                      叫工作開始走（不在本週先移到本週）；版本號照 job show 印的抄
  foreman job approve <編號> --seen <版本號>
                                      在工作停著的關卡上核准
  foreman job reject <編號> --seen <版本號> --note <原因>
                                      在關卡上退回：退到關卡寫的那一格，沒寫就取消整件
  foreman job retry <編號> --seen <版本號>
                                      停在不過或沒做完時再試
  foreman job give <編號> --seen <版本號> 名字=值
                                      停在缺資料時補上那一筆
  foreman job drop <編號> --seen <版本號> --reason <原因>
                                      放棄這件工作，一定要寫原因
  foreman job show <編號>             看工作放在哪、停在哪、每一步的經過
  foreman job list                    全部工作一件一行：去處、停在哪、專案、標題、版本號
  foreman run --ledger <流水帳> --tables <步驟表資料夾> [--db <資料檔>] [--every <毫秒>] [--ai fake|claude]
                                      在前景每秒巡一輪，有做事才印一行；Ctrl-C 做完這一輪就停
                                      --ai claude：AI 格子叫真的 Claude Code（要先登入；預設 fake 是測試用的假 AI）
  foreman service install --ledger <流水帳> --tables <步驟表資料夾> [--db <資料檔>] [--name <名字>] [--runtime]
                                      把巡查裝成使用者層的常駐服務：開機自己起，被砍掉 1 秒後系統自己起回來
  foreman service remove [--name <名字>] [--runtime]
                                      停掉、取消開機自己起、刪掉服務檔；還在跑的工人不受影響
  foreman worker <執行資料夾>          照資料夾裡的派工單叫 AI 做一格，結果寫回同一個資料夾
  foreman fake-ai [--record <檔>]      測試用的假 AI：照輸入裡 fake: 開頭的行演，可另記起落紀錄
  foreman --version
job 底下的指令與 run 都收 --db <資料檔>；沒給用 $XDG_DATA_HOME/foreman/foreman.db，
沒設 XDG_DATA_HOME 用 ~/.local/share/foreman/foreman.db";

// 子指令還很少，參數自己讀，不為了它加一個套件；指令變多時再換。
fn main() -> ExitCode {
    // 不用 std::env::args：參數不是 UTF-8 時它會直接 panic。子指令用轉成文字的那份比對，
    // 檔名用原本的那份傳下去（檔名不一定是 UTF-8）。
    let raw: Vec<std::ffi::OsString> = std::env::args_os().skip(1).collect();
    let args: Vec<String> = raw
        .iter()
        .map(|a| a.to_string_lossy().into_owned())
        .collect();
    let args: Vec<&str> = args.iter().map(String::as_str).collect();
    match args.as_slice() {
        ["--version"] | ["-V"] => {
            foreman::cmd_table::say(concat!("foreman ", env!("CARGO_PKG_VERSION")));
            ExitCode::SUCCESS
        }
        ["table", "check", _] => ExitCode::from(foreman::cmd_table::run_check(raw[2].as_ref())),
        ["job", ..] => ExitCode::from(foreman::cmd_job::run(&raw[1..], USAGE)),
        ["run", ..] => ExitCode::from(foreman::cmd_run::main(&raw[1..], USAGE)),
        ["service", ..] => ExitCode::from(foreman::cmd_service::main(&raw[1..], USAGE)),
        ["worker", _] => ExitCode::from(foreman::worker::run::main(raw[1].as_ref())),
        ["fake-ai", ..] => ExitCode::from(foreman::worker::fake_ai::main(&raw[1..])),
        _ => {
            eprintln!("{USAGE}");
            ExitCode::from(2)
        }
    }
}
