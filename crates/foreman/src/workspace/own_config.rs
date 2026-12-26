//! 控制程式那份的 git 設定（`.git/config`）：每次連外、還原之前先整理成 foreman 自己開的樣子。
//!
//! 專案的測試在那份裡跑，改得到這個檔：把網址換掉（`url.<別處>.insteadOf`、`pushurl`、`include.path` 引進來的）會讓推與抓都對著別處、
//! 結束碼還是 0；換掉連線程式會執行別的程式；改 `remote.origin.fetch` 會讓 foreman 自己抓一次就把記號移到別人的提交；
//! 改 `core.worktree` 會讓還原動到別的資料夾。正確的內容算得出來，所以直接改回，不是比對後停下
//! （跟 `guard/prints.rs` 盯著的別的檔不同，那些分不出是誰改的）。
//!
//! - 只留 `keeps` 認得的項目，網址照專案登記的、抓下來放哪寫固定值。`git clone` 新寫了一項卻沒加進來，
//!   `tests/workspace_origin.rs` 的「剛開好的一項都不少」會紅。
//!   `core.bare`、`core.filemode`、版本的值也固定；連版本那項都沒有的是整個檔被清掉了，編號用哪一種猜不出來，停下。
//! - 姓名信箱留著不改回：存提交不用這份的（`Cmd::signed_as`）。改回的話，檢查腳本每次都設姓名的專案每次重跑都算「有變」、永遠過不了。
//! - `.git/commondir`、`.git/config.worktree` 一律刪掉：前者讓 git 去別的資料夾讀設定與記號，foreman 開的那份兩個都沒有。
//! - 讀寫都用 `git config --file <那個檔> --no-includes`，不用 `--local`：那份壞到 git 不認得時，`--local` 會整個回錯。
//! - 那份、它的 `.git`、設定檔不是平常的資料夾與檔（捷徑、管道）就回錯：順著寫會改到別人的檔。
//! - 內容一樣就不寫（盯檔比的是內容）；不一樣就整份組好、寫暫存檔再改名，被砍在中間不會留半份。
//!
//! 使用者自己電腦上的 git 設定不動、照樣有效。

use super::git::{Git, clear_locks};
use super::{git_dir, remove_tree};
use std::path::{Path, PathBuf};

const URL: &str = "remote.origin.url";
const FETCH: &str = "remote.origin.fetch";

/// 抓下來放哪：`git clone` 寫的那一行。foreman 抓東西都自己寫要放哪，這行只是不讓它有別的作用。
const FETCH_ALL: &str = "+refs/heads/*:refs/remotes/origin/*";

/// `git clone`、`git init` 自己寫的 `core.` 項目（各平台合起來），另加 `core.hookspath`：foreman 的每個 git 指令都關掉 hooks，
/// 留著沒有作用；拿掉的話，檢查會裝 hooks 的專案（husky 這類）每次重跑都算「有變」、永遠過不了。
const CORE: [&str; 8] = [
    VERSION,
    "core.filemode",
    "core.bare",
    "core.logallrefupdates",
    "core.ignorecase",
    "core.precomposeunicode",
    "core.symlinks",
    "core.hookspath",
];

const VERSION: &str = "core.repositoryformatversion";

fn keeps(key: &str) -> bool {
    CORE.contains(&key)
        || key.starts_with("branch.")
        || [
            URL,
            FETCH,
            "extensions.objectformat",
            "user.name",
            "user.email",
        ]
        .contains(&key)
}

/// 設定檔放哪。
pub fn config_file(control: &Path) -> PathBuf {
    git_dir(control).join("config")
}

/// 每次整理都會看的那幾個檔（按重試不等於接受，`guard/prints.rs` 用它挑停下的那句）。
pub fn tidied_files(control: &Path) -> [PathBuf; 3] {
    let [a, b] = strays(control);
    [config_file(control), a, b]
}

/// foreman 開的那份不會有的兩個檔。
fn strays(control: &Path) -> [PathBuf; 2] {
    ["commondir", "config.worktree"].map(|name| git_dir(control).join(name))
}

fn cannot(control: &Path, why: &str) -> String {
    let file = config_file(control);
    format!(
        "控制程式那份的 git 設定（{}）整理不了：{why}",
        file.display()
    )
}

/// 整理設定；`url` 是專案登記的網址，沒給就留現在的（只在本機動、不連外的地方用）。做不到回錯，呼叫的一方不能再連外。
pub fn point_origin(control: &Path, url: Option<&str>) -> Result<(), String> {
    let cannot = |why: String| cannot(control, &why);
    for dir in [control.to_path_buf(), git_dir(control)] {
        if !std::fs::symlink_metadata(&dir).is_ok_and(|m| m.is_dir()) {
            return Err(cannot(format!("{} 不是資料夾", dir.display())));
        }
    }
    clear_locks(&git_dir(control)).map_err(cannot)?;
    for stray in strays(control) {
        remove_tree(&stray).map_err(cannot)?;
    }
    match settled(control, url).map_err(cannot)? {
        None => Ok(()),
        Some(rows) => replace(control, &rows).map_err(cannot),
    }
}

/// 設定被動過的話，是哪個檔：有認不得的項目、值不對，或多出那兩個檔。測試剛跑完要還原之前看（`rerun_mark::put_back`）。
pub fn touched(control: &Path) -> Result<Option<PathBuf>, String> {
    let extra = (strays(control).into_iter()).find(|p| std::fs::symlink_metadata(p).is_ok());
    if extra.is_some() {
        return Ok(extra);
    }
    let rows = settled(control, None).map_err(|why| cannot(control, &why))?;
    Ok(rows.map(|_| config_file(control)))
}

/// 整理完該有哪幾項；現在就對的回 `None`。
fn settled(control: &Path, url: Option<&str>) -> Result<Option<Vec<(String, String)>>, String> {
    let file = config_file(control);
    // 管道讀下去會一直等，捷徑會讀到別人的檔。
    if !std::fs::symlink_metadata(&file).is_ok_and(|m| m.is_file()) {
        return Err("它不見了，或不是一般的檔".to_string());
    }
    let out = config(control, &file)
        .args(["--no-includes", "--null", "--list"])
        .run()?;
    let mut rows = Vec::new();
    let mut dropped = false;
    let (mut urls, mut fetches) = (Vec::new(), Vec::new());
    for row in out.nul_split() {
        let row = String::from_utf8(row).map_err(|_| "裡面有不是 UTF-8 的字")?;
        // 沒有等號的項目後面沒有換行，foreman 自己開的不會有。
        match row.split_once('\n') {
            Some((URL, v)) => urls.push(v.to_string()),
            Some((FETCH, v)) => fetches.push(v.to_string()),
            Some((k, v)) if keeps(k) => rows.push((k.to_string(), v.to_string())),
            _ => dropped = true,
        }
    }
    if !rows.iter().any(|(k, _)| k == VERSION) {
        return Err("裡面原本的東西不見了".to_string());
    }
    let sha256 = rows.iter().any(|(k, _)| k == "extensions.objectformat");
    // 值也算得出來的，跟這個不同就是被動過。`bare`、版本被改掉時 git 什麼都做不了；`filemode` 關掉時，AI 把檔改成可執行會取不回來
    // （資料檔放在分不出能不能執行的磁碟，例如掛進來的 Windows 磁碟時，這一項要改）。
    let version = if sha256 { "1" } else { "0" };
    for (key, want) in [
        ("core.filemode", "true"),
        ("core.bare", "false"),
        (VERSION, version),
    ] {
        let has: Vec<&str> = (rows.iter().filter(|(k, _)| k == key))
            .map(|(_, v)| v.as_str())
            .collect();
        if has != [want] {
            dropped = true;
            rows.retain(|(k, _)| k != key);
            rows.insert(0, (key.to_string(), want.to_string()));
        }
    }
    let same_url = url.is_none_or(|u| urls == [u]);
    if !dropped && same_url && fetches == [FETCH_ALL] {
        return Ok(None);
    }
    let urls = url.map_or(urls, |u| vec![u.to_string()]);
    rows.extend(urls.into_iter().map(|u| (URL.to_string(), u)));
    rows.push((FETCH.to_string(), FETCH_ALL.to_string()));
    Ok(Some(rows))
}

/// 整份重寫：引號與跳脫交給 git。
fn replace(control: &Path, rows: &[(String, String)]) -> Result<(), String> {
    let tmp = git_dir(control).join("config.foreman-new");
    remove_tree(&tmp)?;
    for (key, value) in rows {
        config(control, &tmp)
            .args(["--add", "--", key, value])
            .run()?;
    }
    std::fs::File::open(&tmp)
        .and_then(|f| f.sync_all())
        .and_then(|()| std::fs::rename(&tmp, config_file(control)))
        .map_err(|e| format!("換不上去：{e}"))
}

/// 在那份的外面跑：裡面的設定壞掉時，git 連別的檔都不肯讀。
fn config(control: &Path, file: &Path) -> super::git::Cmd {
    Git::local(control.parent().unwrap_or(control))
        .args(["config", "--file"])
        .arg(file)
}
