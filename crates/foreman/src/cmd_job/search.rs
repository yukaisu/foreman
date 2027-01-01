//! `foreman job search <詞>… [--all] [--project <專案>]`、`foreman job search --read <位置>`：搜以前做過什麼。
//!
//! 搜四個來源：資料檔（每件工作的目標、交的文字、經過、對話、談到哪、說過的話、問的題、剩下的事、被擋下的，
//! 與小事清單、回報）、每一步的紀錄（執行資料夾的改檔清單與指令）、產出資料夾第一層、舊看板每條線第一層的 `.md`。
//! 已結束的、封存的都搜。切段、比對、排法在 `crate::search`。不改任何檔；只有資料檔結構是舊的時，
//! 開資料檔那一步會先替它升級一次（`open_reader`，同 `job show`）。
//!
//! 舊看板在哪：`foreman run` 起來時把 `--board` 寫進資料檔旁的 `<資料檔>.board-at`（`write_board_at`）。
//!
//! 結束碼：0 有找到（`--read` 印出來了）；1 沒找到（`--read` 的位置不在，或那個檔超過大小上限）；2 參數打錯；5 有來源讀不到，照樣印找到的。

use super::text::place as place_text;
use super::{Ctx, open_reader};
use crate::cmd_table::say;
use crate::search::files::{self, Listed, OUTPUT_EXTS};
use crate::search::{self, Doc, Hit, Owner, fold};
use crate::store::JobId;
use crate::store::codes::label;
use crate::store::search::{JobBrief, Row};
use crate::worker::parts::thousands;
use foreman_core::place::Place;
use foreman_core::said::label as said_label;
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::time::Instant;

/// 有來源讀不到：找到的照樣印，但可能漏了。
pub const UNREAD: u8 = 5;

/// 輸出最後寫明刻意不搜的。
pub const NOT_SEARCHED: &str =
    "沒搜的：子資料夾、.json、截圖、「上傳」資料夾、產出 lines/ 更深的原始紀錄";

/// 讀好的參數。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Ask {
    Find {
        terms: Vec<String>,
        all: bool,
        project: Option<String>,
    },
    Read(String),
}

/// 舊看板位置那個旁檔：`<資料檔>.board-at`。
pub fn board_at(db: &Path) -> PathBuf {
    let mut name = db.file_name().unwrap_or_default().to_os_string();
    name.push(".board-at");
    db.with_file_name(name)
}

/// `foreman run` 起來時寫：有 `--board` 寫它的完整路徑，沒有就拿掉舊的（不然會搜到上次的看板）。
/// 先寫暫存檔再換名：搜尋剛好在讀也不會讀到一半。
pub fn write_board_at(db: &Path, board: Option<&Path>) -> std::io::Result<()> {
    let at = board_at(db);
    let Some(board) = board else {
        return match std::fs::remove_file(&at) {
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
            other => other,
        };
    };
    let mut tmp = at.as_os_str().to_os_string();
    tmp.push(".tmp");
    std::fs::write(&tmp, board.as_os_str().as_encoded_bytes())?;
    std::fs::rename(&tmp, &at)
}

/// 搜一次收集到的：每一件、每一份、數目與讀不到的。
#[derive(Default)]
struct Pile {
    owners: BTreeMap<String, Owner>,
    docs: Vec<Doc>,
    listed: Listed,
    /// 資料檔那邊整個讀不到的原因（資料檔、產出位置的表）。
    broken: Vec<String>,
    /// 舊看板整個讀不到的原因；分開放，`--read` 資料檔的位置時不受它影響。
    board_broken: Vec<String>,
    foreman_jobs: usize,
    board_lines: usize,
    /// `--project` 時舊看板沒寫 repo、沒搜的。
    board_unknown: usize,
    board: Option<PathBuf>,
    /// 各專案設的產出位置（專案, 資料夾）。
    homes: Vec<(String, String)>,
}

pub fn run(ctx: &Ctx, ask: &Ask) -> u8 {
    match ask {
        Ask::Read(place) => read(ctx, place),
        Ask::Find {
            terms,
            all,
            project,
        } => find(ctx, terms, *all, project.as_deref()),
    }
}

fn find(ctx: &Ctx, terms: &[String], all: bool, project: Option<&str>) -> u8 {
    let started = Instant::now();
    let said: Vec<String> = terms.iter().map(|t| t.trim().to_string()).collect();
    let terms: Vec<String> = said.iter().map(|t| fold(t)).collect();
    let mut pile = gather(ctx, project);
    let keep = |d: &Doc| {
        let low = fold(&d.text);
        let owner = fold(&d.owner);
        terms
            .iter()
            .any(|t| low.contains(t.as_str()) || *t == owner)
    };
    pile.docs.retain(|d| keep(d));
    let (read, unread) = files::read_all(&pile.listed.want, &keep);
    pile.docs.extend(read);
    pile.listed.unread.extend(unread);
    let found = search::find(&pile.docs, &terms);
    name_board_owners(&mut pile, &found);
    let mut out = Vec::new();
    head(&mut out, &pile, &found, &said, all);
    list(&mut out, &pile, &found.full, &terms, all);
    if all && !found.partial.is_empty() {
        out.push(String::new());
        out.push(format!(
            "只中一部分詞的 {} 件：",
            search::owners(&found.partial, &pile.docs).len()
        ));
        list(&mut out, &pile, &found.partial, &terms, all);
    }
    let unread = tail(&mut out, &pile, &found, &said, started);
    for line in out {
        say(&line);
    }
    if unread {
        UNREAD
    } else if found.full.is_empty() && !(all && !found.partial.is_empty()) {
        1
    } else {
        0
    }
}

/// 第一段：幾件、全部編號、只中一部分的有幾件。
fn head(out: &mut Vec<String>, pile: &Pile, found: &search::Found, terms: &[String], all: bool) {
    let quoted: Vec<String> = terms.iter().map(|t| format!("「{t}」")).collect();
    let full = search::owners(&found.full, &pile.docs);
    let partial = search::owners(&found.partial, &pile.docs);
    let what = if terms.len() == 1 {
        format!("{}出現在", quoted.join(""))
    } else {
        format!("{}在同一段都有的", quoted.join(""))
    };
    if full.is_empty() {
        out.push(format!(
            "沒有找到：沒有一段有{}",
            if terms.len() == 1 {
                quoted.join("")
            } else {
                format!("全部 {} 個詞", terms.len())
            }
        ));
    } else {
        let shown = search::pick(&found.full, &pile.docs, all).0.len();
        let first = if all {
            "全部列出".to_string()
        } else {
            format!("先列最相關的 {shown} 段")
        };
        out.push(format!(
            "{what} {} 件，{first}；全部編號：{}",
            thousands(full.len()),
            full.join("、")
        ));
    }
    let more: Vec<&String> = partial.iter().filter(|o| !full.contains(o)).collect();
    if !more.is_empty() && !all {
        out.push(format!(
            "只中一部分詞的另有 {} 件，加 --all 才列",
            thousands(more.len())
        ));
    }
}

/// 照件分組印挑中的段。
fn list(out: &mut Vec<String>, pile: &Pile, hits: &[Hit], terms: &[String], all: bool) {
    let (picked, left) = search::pick(hits, &pile.docs, all);
    let mut order: Vec<&str> = Vec::new();
    let mut by: BTreeMap<&str, Vec<&Hit>> = BTreeMap::new();
    for h in picked {
        let o = pile.docs[h.doc].owner.as_str();
        if !by.contains_key(o) {
            order.push(o);
        }
        by.entry(o).or_default().push(h);
    }
    for o in order {
        out.push(String::new());
        out.push(match pile.owners.get(o) {
            Some(w) => format!("{} {}（{}）", w.name, w.title, w.state),
            None => o.to_string(),
        });
        for h in &by[o] {
            let d = &pile.docs[h.doc];
            let at = if h.from == h.to {
                format!("第 {} 行", h.from)
            } else {
                format!("第 {}–{} 行", h.from, h.to)
            };
            out.push(format!("  {} {at}：{}", d.kind, d.place));
            for line in search::excerpt(d, h, terms) {
                out.push(format!("    {line}"));
            }
        }
        if let Some(n) = left.get(o) {
            out.push(format!("  這件另有 {n} 段也中，加 --all 全列"));
        }
    }
}

/// 最後幾行：搜了多少、沒中的詞、讀不到的、沒搜的。回有沒有讀不到的。
fn tail(
    out: &mut Vec<String>,
    pile: &Pile,
    found: &search::Found,
    terms: &[String],
    started: Instant,
) -> bool {
    out.push(String::new());
    let board = match &pile.board {
        Some(_) => format!("、舊看板 {} 件", thousands(pile.board_lines)),
        None => String::new(),
    };
    let secs = started.elapsed().as_secs_f64();
    // 第一次讀、電腦忙時舊看板光讀檔就要十幾秒，不算錯；平常也超過 5 秒才要考慮建索引。
    let slow = if secs > 10.0 {
        "（多半是第一次讀或電腦忙，再搜一次會快）"
    } else {
        ""
    };
    out.push(format!(
        "搜了 foreman {} 件{board}，花了 {secs:.1} 秒{slow}",
        thousands(pile.foreman_jobs),
    ));
    if pile.board_unknown > 0 {
        out.push(format!(
            "舊看板另有 {} 件沒寫專案，--project 時沒搜",
            thousands(pile.board_unknown)
        ));
    }
    let missing: Vec<String> = (terms.iter().zip(&found.seen))
        .filter(|(_, n)| **n == 0)
        .map(|(t, _)| format!("「{t}」"))
        .collect();
    if !missing.is_empty() && terms.len() > 1 {
        out.push(format!("一段都沒中的詞：{}", missing.join("")));
    }
    for why in pile.broken.iter().chain(&pile.board_broken) {
        out.push(format!("讀不到：{why}"));
    }
    let unread = &pile.listed.unread;
    if !unread.is_empty() {
        out.push(format!("讀不到的檔或資料夾 {} 個：", unread.len()));
        for (p, why) in unread.iter().take(5) {
            out.push(format!("  {}：{why}", p.display()));
        }
        if unread.len() > 5 {
            out.push(format!("  其餘 {} 個沒列", unread.len() - 5));
        }
    }
    let big = &pile.listed.too_big;
    if !big.is_empty() {
        let names: Vec<String> = big
            .iter()
            .take(5)
            .map(|(p, max)| format!("{}（上限 {} MB）", p.display(), max >> 20))
            .collect();
        out.push(format!(
            "超過大小上限沒搜的 {} 個：{}",
            big.len(),
            names.join("、")
        ));
    }
    out.push(NOT_SEARCHED.to_string());
    out.push("看一份全文：foreman job search --read <位置>".to_string());
    !pile.broken.is_empty() || !pile.board_broken.is_empty() || !unread.is_empty()
}

/// 收集四個來源要搜的：資料檔讀成一份一份，檔案先列出來（`Listed`），讀交給 `files::read_all`。
fn gather(ctx: &Ctx, project: Option<&str>) -> Pile {
    let mut pile = Pile::default();
    let mut codes: BTreeMap<String, (String, String)> = BTreeMap::new();
    let jobs = from_db(ctx, project, &mut pile, &mut codes);
    // 印出來的位置要能照抄給 `--read`：`--db` 給相對路徑時先轉成完整路徑。
    let runs =
        crate::cmd_run::runs_dir(&std::path::absolute(&ctx.db).unwrap_or_else(|_| ctx.db.clone()));
    pile.listed
        .runs(&runs, |id| jobs.get(&id).map(|j| j.0.clone()));
    from_board(ctx, project, &mut pile);
    from_outputs(project, &mut pile, &codes);
    pile
}

/// 資料檔那一份。回（內部數字 → （名字, 專案））給後面認執行資料夾；`codes` 填（編號 → （名字, 專案）），
/// 含 `--project` 篩掉的，給產出資料夾認是哪一件、哪個專案。
fn from_db(
    ctx: &Ctx,
    project: Option<&str>,
    pile: &mut Pile,
    codes: &mut BTreeMap<String, (String, String)>,
) -> BTreeMap<JobId, (String, String)> {
    let mut jobs = BTreeMap::new();
    let reader = match open_reader(&ctx.db) {
        Ok(Some(r)) => r,
        Ok(None) => {
            pile.broken
                .push(format!("資料檔還沒建（{}）", ctx.db.display()));
            return jobs;
        }
        Err(e) => {
            pile.broken.push(format!("資料檔（{e}）"));
            return jobs;
        }
    };
    let (briefs, rows) = match reader.search_rows() {
        Ok(got) => got,
        Err(e) => {
            pile.broken.push(format!("資料檔（{e}）"));
            return jobs;
        }
    };
    for b in &briefs {
        let name = label(b.id, b.code.as_deref());
        if let Some(c) = &b.code {
            codes.insert(c.clone(), (name.clone(), b.project.clone()));
        }
        if project.is_some_and(|p| p != b.project) {
            continue;
        }
        pile.owners.insert(name.clone(), owner(b, &name));
        jobs.insert(b.id, (name, b.project.clone()));
    }
    pile.foreman_jobs = jobs.len();
    for r in rows {
        if let Some(d) = row_doc(&r, &jobs, project) {
            pile.docs.push(d);
        }
    }
    match reader.project_outputs() {
        Ok(homes) => pile.homes = homes,
        Err(e) => pile.broken.push(format!("各專案的產出位置（{e}）")),
    }
    match reader.outputs_all() {
        Ok(dirs) => {
            for (job, dir, _) in dirs {
                if let Some((name, _)) = jobs.get(&job) {
                    pile.listed
                        .first_level(Path::new(&dir), name, "產出", &OUTPUT_EXTS);
                }
            }
        }
        Err(e) => pile.broken.push(format!("每件工作的產出資料夾（{e}）")),
    }
    jobs
}

fn owner(b: &JobBrief, name: &str) -> Owner {
    let place =
        Place::parse(&b.place).map_or_else(|| b.place.clone(), |p| place_text(p).to_string());
    Owner {
        name: name.to_string(),
        title: b.title.clone(),
        state: format!("foreman，{place}"),
    }
}

/// 資料檔的一筆轉成一份；`--project` 篩掉的回 `None`。
fn row_doc(
    r: &Row,
    jobs: &BTreeMap<JobId, (String, String)>,
    project: Option<&str>,
) -> Option<Doc> {
    let (owner, place) = match r.job {
        Some(job) => {
            let (name, _) = jobs.get(&job)?;
            let place = if r.key.is_empty() {
                format!("{name}/{}", r.kind)
            } else {
                format!("{name}/{}/{}", r.kind, r.key)
            };
            (name.clone(), place)
        }
        None if r.kind == "chore" => {
            if project.is_some_and(|p| p != r.sub) {
                return None;
            }
            ("小事清單".to_string(), format!("chore/{}", r.key))
        }
        None if project.is_some() => return None,
        None => (
            "沒掛工作的回報".to_string(),
            format!("{}/{}", r.kind, r.key),
        ),
    };
    Some(Doc {
        owner,
        kind: kind_name(r),
        place,
        text: r.text.clone(),
    })
}

/// 給人看的種類。
fn kind_name(r: &Row) -> String {
    let run = r.key.split_once('-').map(|(n, _)| n).unwrap_or("");
    match r.kind {
        "card" => "標題、目標與說明".into(),
        "text" | "line" => format!("{}（第 {run} 次執行）", said_label(&r.sub)),
        "history" => "經過".into(),
        "chat" if r.sub == "you" => "對話（使用者說的）".into(),
        "chat" => "對話（AI 說的）".into(),
        "talk" => "談到哪".into(),
        "said" => "說過的話".into(),
        "question" => "問的題".into(),
        "leftover" => "剩下的事".into(),
        "chore" => format!("小事清單（{}）", r.sub),
        "report" => "回報".into(),
        "denial" => format!("被擋下的（第 {run} 次執行）"),
        other => other.into(),
    }
}

/// 產出：各專案設的產出位置底下 `lines/` 每個資料夾第一層。資料夾名字開頭的編號認是哪一件。
/// 幾個專案可以共用同一個產出位置：`--project` 時編號是別的專案的 foreman 工作、或 `repo` 寫別的專案的舊看板線就不搜；
/// 認不出的（沒有編號、舊看板線沒寫 repo）算那個產出位置的專案。要在 `from_board` 之後跑（用它找到的看板位置）。
fn from_outputs(
    project: Option<&str>,
    pile: &mut Pile,
    codes: &BTreeMap<String, (String, String)>,
) {
    for (p, dir) in std::mem::take(&mut pile.homes) {
        if project.is_some_and(|want| want != p) {
            continue;
        }
        for (sub, name) in pile.listed.subdirs(&Path::new(&dir).join("lines")) {
            let code = files::leading_code(&name).unwrap_or(&name);
            let who = match codes.get(code) {
                Some((_, of)) if project.is_some_and(|want| want != of) => continue,
                Some((name, _)) => name.clone(),
                None if project.is_some_and(|want| old_line_of_other(pile, code, want)) => {
                    continue;
                }
                None => code.to_string(),
            };
            pile.listed.first_level(&sub, &who, "產出", &OUTPUT_EXTS);
        }
    }
}

/// 舊看板有這個編號的線、它的 `repo` 寫的不是 `want`。沒有這條線、沒寫 repo、讀不到都回 false（照產出位置的專案算）。
fn old_line_of_other(pile: &Pile, code: &str, want: &str) -> bool {
    let Some(board) = &pile.board else {
        return false;
    };
    [board.join(code), board.join("archive").join(code)]
        .iter()
        .find(|d| d.join("item.json").exists())
        .and_then(|d| files::board_item(d).ok())
        .and_then(|(_, _, repo)| repo)
        .is_some_and(|repo| repo != want)
}

/// 舊看板：`<看板>/<編號>/` 與 `archive/<編號>/` 第一層的 `.md`。不知道在哪就記一筆讀不到。
fn from_board(ctx: &Ctx, project: Option<&str>, pile: &mut Pile) {
    let at = board_at(&ctx.db);
    let board = match std::fs::read(&at) {
        Ok(b) => PathBuf::from(String::from_utf8_lossy(&b).trim()),
        Err(_) => {
            pile.board_broken
                .push("舊看板：不知道在哪（控制程式沒帶 --board 起來過），這次沒搜".to_string());
            return;
        }
    };
    if let Err(e) = std::fs::read_dir(&board) {
        pile.board_broken
            .push(format!("舊看板 {}（{e}）", board.display()));
        return;
    }
    for top in [board.clone(), board.join("archive")] {
        for (dir, name) in pile.listed.subdirs(&top) {
            // 有 `item.json` 的資料夾就是一條線，名字不一定是編號（`X6.1`）；全是數字的不是舊看板的線。
            if name.chars().all(|c| c.is_ascii_digit()) || !dir.join("item.json").exists() {
                continue;
            }
            if let Some(p) = project {
                match files::board_item(&dir) {
                    Ok((_, _, Some(repo))) if repo == p => {}
                    Ok((_, _, Some(_))) => continue,
                    Ok((_, _, None)) => {
                        pile.board_unknown += 1;
                        continue;
                    }
                    // 讀不出是哪個專案：可能漏了，照實記。
                    Err(why) => {
                        pile.listed.unread.insert(dir.join("item.json"), why);
                        continue;
                    }
                }
            }
            pile.board_lines += 1;
            pile.listed.first_level(&dir, &name, "舊看板", &["md"]);
        }
    }
    pile.board = Some(board);
}

/// 結果裡出現的舊看板線補上標題與狀態（只讀用得到的那幾份 `item.json`）。
fn name_board_owners(pile: &mut Pile, found: &search::Found) {
    let Some(board) = pile.board.clone() else {
        return;
    };
    let names = search::owners(&found.full, &pile.docs);
    let more = search::owners(&found.partial, &pile.docs);
    for name in names.into_iter().chain(more) {
        if pile.owners.contains_key(&name) {
            continue;
        }
        let dir = [board.join(&name), board.join("archive").join(&name)]
            .into_iter()
            .find(|d| d.join("item.json").exists());
        let (title, state) = match dir.as_deref().map(files::board_item) {
            Some(Ok((title, state, _))) if state.is_empty() => (title, "舊看板".to_string()),
            Some(Ok((title, state, _))) => (title, format!("舊看板，{state}")),
            // 標題讀不出來照實寫在名字後面；內容照樣搜到了，不算漏。
            Some(Err(why)) => (String::new(), format!("舊看板，{why}")),
            None => continue,
        };
        pile.owners
            .insert(name.clone(), Owner { name, title, state });
    }
}

/// `--read <位置>`：印那一份全文，每行前面寫第幾行。
fn read(ctx: &Ctx, place: &str) -> u8 {
    let pile = gather(ctx, None);
    let doc = if place.starts_with('/') {
        let want = (pile.listed.want.iter()).find(|w| w.path == Path::new(place));
        match want.map(files::read) {
            Some(Ok(d)) => Some(d),
            Some(Err(why)) => {
                eprintln!("讀不到 {place}：{why}");
                return UNREAD;
            }
            None => None,
        }
    } else {
        pile.docs.iter().find(|d| d.place == place).cloned()
    };
    let Some(doc) = doc else {
        // 找不到可能是來源讀不到（資料檔壞了、那個檔或上層資料夾讀不到、超過上限），照實寫，不說成「範圍裡沒有」。
        let at = Path::new(place);
        // 讀不到的那個路徑後面剩下的有 `..` 就不算在它底下（`捷徑/../別的`）；路徑前段本來就有 `..`
        // （`--db ../copy.db` 印出來的位置）照樣比得到。
        let under = |p: &Path| {
            at.strip_prefix(p).is_ok_and(|rest| {
                !rest
                    .components()
                    .any(|c| c == std::path::Component::ParentDir)
            })
        };
        let unread = (pile.listed.unread.iter()).find(|(p, _)| under(p));
        if let Some((p, why)) = unread {
            eprintln!("讀不到 {}：{why}", p.display());
            return UNREAD;
        }
        if let Some((_, max)) = (pile.listed.too_big.iter()).find(|(p, _)| p == at) {
            say(&format!(
                "沒有照做：{place} 超過大小上限 {} MB，沒搜也不印",
                max >> 20
            ));
            return 1;
        }
        let mut broken: Vec<&String> = pile.broken.iter().collect();
        if place.starts_with('/') {
            broken.extend(&pile.board_broken);
        }
        if !broken.is_empty() {
            for why in broken {
                eprintln!("讀不到：{why}");
            }
            eprintln!("沒有找到 {place}，可能在讀不到的來源裡");
            return UNREAD;
        }
        say(&format!(
            "沒有照做：搜尋的範圍裡沒有 {place}；位置照 foreman job search 印的抄（資料檔的像 C1031/text/3-plan，檔案寫完整路徑）"
        ));
        return 1;
    };
    let title = pile
        .owners
        .get(&doc.owner)
        .map_or(String::new(), |o| format!(" {}", o.title));
    say(&format!(
        "{}{title}：{}（{}）",
        doc.owner, doc.kind, doc.place
    ));
    for (n, line) in (1..).zip(doc.text.split('\n')) {
        say(&format!("{n:>5}  {line}"));
    }
    0
}
