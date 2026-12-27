//! 改到就一定要使用者本人按〔合併〕的檔：比對、同一個 repo 的清單合起來算、這次登記會少掉哪幾項。只算，不碰外面。
//!
//! 清單登記在專案上（`Project::only_you`，`foreman project set --only-you`）。用的地方：
//! 登記（`cmd_project.rs`）、不是本人不能讓它變短（`store/writer.rs` 的 `set_project`）、合併前那道與等檢查判綠時（`engine/program/github/merge.rs` 的 `only_you_in`）、
//! 合併卡要不要說「改到你指定的檔除外」（`store/facts.rs`）。
//!
//! 認合到哪個 repo，不認登記的名字：同一個 repo 用兩個名字登記，兩份清單合起來算，換名字、換大小寫、換一份資料夾都繞不過。
//! 認不出來的：GitHub 上改過名的 repo，新舊網址算兩個。
//!
//! 這裡的 `only_you` 是檔案清單；`inbox/door.rs`、`who.rs` 的 `only_you` 是「這個指令只收你本人」，兩回事。

use crate::engine::program::github::issue;
use crate::store::Project;
use foreman_core::table::is_repo_path;

/// 停下的原因與合併卡最多列幾個檔名，其餘只寫總數：會進資料檔與卡片，幾百個全列太長。
pub const SHOWN: usize = 5;

/// 一項的寫法對不對：相對於 repo 的資料夾（`/` 結尾）或檔，`*` 代表一段裡的任何字（不跨 `/`）。
/// 不收 `**`：看起來像「底下每一層」，這裡沒有這個意思。
pub fn good(item: &str) -> bool {
    !item.contains("**") && is_repo_path(&item.replace('*', "x"))
}

/// `item` 對不對得到 `path`。資料夾也對得到同名的檔：`hooks/` 被換成一個捷徑或別的 repo 時，改到的路徑就叫 `hooks`。
pub fn covers(item: &str, path: &str) -> bool {
    let (body, folder) = match item.strip_suffix('/') {
        Some(body) => (body, true),
        None => (item, false),
    };
    let want: Vec<&str> = body.split('/').collect();
    let got: Vec<&str> = path.split('/').collect();
    (got.len() == want.len() || (folder && got.len() > want.len()))
        && want.iter().zip(&got).all(|(w, g)| fits(w, g))
}

/// 一段的比對：第一個 `*` 之前要是開頭、最後一個之後要是結尾，中間幾塊照順序找得到。
fn fits(want: &str, got: &str) -> bool {
    let Some((head, rest)) = want.split_once('*') else {
        return want == got;
    };
    let (middle, tail) = rest.rsplit_once('*').unwrap_or(("", rest));
    let Some(mut left) = got.strip_prefix(head).and_then(|g| g.strip_suffix(tail)) else {
        return false;
    };
    middle.split('*').all(|part| match left.find(part) {
        Some(at) => {
            left = &left[at + part.len()..];
            true
        }
        None => false,
    })
}

/// 改到的檔裡，清單對得到的那幾個。
pub fn hit(list: &[String], paths: &[String]) -> Vec<String> {
    (paths.iter())
        .filter(|p| list.iter().any(|item| covers(item, p)))
        .cloned()
        .collect()
}

/// 幾個檔名寫成一句：`files` 是列出來的那幾個，全部有 `total` 個；沒列完的寫總數。
pub fn some(files: &[String], total: usize) -> String {
    let shown = files.join("、");
    if total > files.len() {
        format!("{shown} 等 {total} 個")
    } else {
        shown
    }
}

/// 這份登記的工作合到哪裡：GitHub 的 repo（不分大小寫）、別的遠端網址、只用本機的看資料夾。
pub fn place(project: &Project) -> String {
    match issue::repo_on_github(Some(project)) {
        Some(repo) => format!("github {}", repo.to_lowercase()),
        None => (project.remote.as_ref()).map_or_else(
            || format!("path {}", project.path),
            |url| format!("remote {url}"),
        ),
    }
}

/// `project` 要用的清單：合到同一個地方的每一份登記合起來。`all` 裡要有它自己那份才算得到。
pub fn list_for(all: &[Project], project: &Project) -> Vec<String> {
    let here = place(project);
    let mut out: Vec<String> = Vec::new();
    for item in (all.iter())
        .filter(|p| place(p) == here)
        .flat_map(|p| p.only_you.iter().flatten())
    {
        if !out.contains(item) {
            out.push(item.clone());
        }
    }
    out
}

/// 把 `new` 登記進去（同名的換掉）之後，原本每個地方的清單少了哪幾項；清空、改短、換到別的 repo 都算得到。
/// 逐字比，不判「更寬的蓋得住」：換成更寬的寫法也算少。
pub fn lost(before: &[Project], new: &Project) -> Vec<String> {
    let mut after: Vec<Project> = (before.iter())
        .filter(|p| p.name != new.name)
        .cloned()
        .collect();
    after.push(new.clone());
    let mut out: Vec<String> = Vec::new();
    for old in before {
        let left = list_for(&after, old);
        for item in list_for(before, old) {
            if !left.contains(&item) && !out.contains(&item) {
                out.push(item);
            }
        }
    }
    out
}
