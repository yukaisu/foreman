//! 拿一份指令清單逐條問這一版的擋法准不准：讀標準輸入（一行一筆 `{"cmd","cwd"}`），同樣的順序印
//! `{"rule","why","cmd"}`（准的 `rule` 是空的）。`scripts/guard-compare.mjs` 把它放進兩個版本各編一支來比，
//! 所以只用舊版也有的介面；清單裡的 `/AIDIR` 是 AI 自己的資料夾，判的時候換成真的路徑。
//! 只看路徑、不寫任何東西。有一條讀不懂，整支結束碼 2 並說是第幾條。

use foreman::guard::machine::{Machine, for_run, of_machine};
use foreman::guard::rules::RULES;
use foreman::guard::{Ask, Context, Place, PlaceKind, Verdict, answer, home_dir, local, mask};
use std::path::{Path, PathBuf};
use std::process::ExitCode;

const AI_DIR: &str = "/AIDIR";

/// 保護位置照這台電腦算得出來的部分組（照 `worker/watch.rs` 的 `guard_places` 與 `cmd_run.rs` 的 `own_places`）。
/// 沒算進去的：登記的專案與教訓檔（要讀資料檔）；流水帳、備份、誘餌登入資料夾、改過位置的 gitleaks 與
/// Claude 設定資料夾、`--ai-path-prepend` 給而你自己的 PATH 沒有的資料夾（位置在服務檔裡、或舊版沒有）。
/// 只跟這幾處有關的規則變化，比不出來。回傳的另一個是 AI 資料夾：正式資料檔旁邊一個不存在的資料夾。
fn context() -> Result<(Context, PathBuf), String> {
    let home = home_dir();
    let xdg = |name: &str| (std::env::var_os(name).map(PathBuf::from)).filter(|d| d.is_absolute());
    let data = xdg("XDG_DATA_HOME").unwrap_or_else(|| home.join(".local/share"));
    let db = data.join("foreman/foreman.db");
    let work = data.join("foreman/foreman.db-work/j0");
    // 沒給的話空路徑會接成家目錄，整個家目錄都變成不准寫、比出來全是假的：直接停。
    let tables = std::env::var_os("GUARD_TABLES").ok_or("沒設 GUARD_TABLES（步驟表的資料夾）")?;
    let mut own = of_machine(&Machine {
        home: home.clone(),
        exe: home.join(".cargo/bin/foreman"),
        tables: tables.into(),
        path_env: std::env::var("PATH").unwrap_or_default(),
        claude_dir: home.join(".claude"),
        config_home: xdg("XDG_CONFIG_HOME"),
        data_home: xdg("XDG_DATA_HOME"),
        db,
        ..Machine::default()
    });
    let file = local::default_file(
        std::env::var_os("XDG_CONFIG_HOME"),
        std::env::var_os("HOME"),
    );
    if let Some(file) = file {
        if let Some(dir) = file.parent() {
            own.push(Place::write_only(
                dir,
                "控制程式的本機設定，只有使用者改",
                PlaceKind::Control,
                true,
            ));
        }
        own.extend(local::load(&file, &home)?.unwrap_or_default());
    }
    let places = for_run(&home, &own, Some(&work));
    Ok((Context { home, places }, work))
}

fn one(line: &str, ctx: &Context, work: &Path) -> Result<String, String> {
    let v: serde_json::Value = serde_json::from_str(line).map_err(|e| e.to_string())?;
    let get = |k: &str| {
        let s = v[k].as_str().ok_or(format!("少了 {k}"))?;
        Ok::<_, String>(s.replace(AI_DIR, &work.to_string_lossy()))
    };
    let ask = Ask {
        tool: "Bash".into(),
        input: serde_json::json!({ "command": get("cmd")? }),
        agent: None,
        cwd: get("cwd")?.into(),
        tool_use_id: String::new(),
    };
    let (rule, why) = match answer(RULES, &ask, ctx) {
        Verdict::Deny { rule, why, .. } => (rule, why),
        Verdict::Pass => Default::default(),
    };
    let shown = mask(v["cmd"].as_str().unwrap_or_default());
    Ok(serde_json::json!({ "rule": rule, "why": mask(&why), "cmd": shown }).to_string())
}

fn run() -> Result<(), String> {
    let (ctx, work) = context()?;
    let text = std::io::read_to_string(std::io::stdin()).map_err(|e| e.to_string())?;
    // 空行跳過（手寫清單常有）；編號照原本的行。
    let lines: Vec<(usize, &str)> = (text.lines().enumerate())
        .filter(|(_, l)| !l.trim().is_empty())
        .collect();
    let threads = std::thread::available_parallelism().map_or(1, |n| n.get().min(8));
    let size = lines.len().div_ceil(threads).max(1);
    let parts: Vec<Result<Vec<String>, String>> = std::thread::scope(|s| {
        #[expect(
            clippy::needless_collect,
            reason = "先全部開起來再一起等；拿掉 collect 會變成一條做完才開下一條"
        )]
        let jobs: Vec<_> = (lines.chunks(size))
            .map(|part| {
                s.spawn(|| {
                    (part.iter())
                        .map(|(i, line)| {
                            one(line, &ctx, &work).map_err(|e| format!("清單第 {} 條：{e}", i + 1))
                        })
                        .collect()
                })
            })
            .collect();
        (jobs.into_iter())
            .map(|j| j.join().unwrap_or_else(|_| Err("判到一半當掉".into())))
            .collect()
    });
    // 全部判完、都沒錯才印：印到一半停下的話，外面看到的筆數會像是少了幾條。
    let done = parts.into_iter().collect::<Result<Vec<_>, _>>()?;
    for line in done.into_iter().flatten() {
        println!("{line}");
    }
    Ok(())
}

fn main() -> ExitCode {
    match run() {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("{e}");
            ExitCode::from(2)
        }
    }
}
