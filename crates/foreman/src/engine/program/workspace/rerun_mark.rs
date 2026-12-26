//! 跑專案的測試之前，把控制程式那份的分支、提交與全部記號記下來；跑完、或跑到一半被砍的下一次接著做時，照它還原。
//!
//! 跑的是 AI 寫的測試，它碰得到控制程式那份：可能切到別條、多存提交、把分支移到別人推的提交上、改掉或刪掉記號。跑完就核對、還原；
//! 跑到一半被砍時沒人還原，紀錄留著。記與跑完的還原只在 `run_checks.rs` 的 `go`（跑專案測試的唯一入口，跑檢查與合併重跑都走它）。
//!
//! 紀錄放控制程式那份的旁邊（`note_of`：`<資料檔名>-repos/j<工作>.checking`），不放它的 `.git/` 裡：測試清資料夾會弄掉。
//! 擋不到存心翻到那份外面去改的：測試跟使用者同一個帳號。
//!
//! 每一個會讓分支或記號往前走的格子，開頭都要先叫 `undo`（開資料夾、開分支、取回、推分支、等檢查、合併、跑檢查、放棄收尾、
//! 工人起 AI 之前）：漏掉一格的話，那格存的新提交會在下一次被換回舊的。每格都叫，紀錄就不會活到 AI 交新的之後。
//! 拿掉任一處 `tests/github_rerun.rs` 的「從別格接著走」會紅。
//!
//! 紀錄在、卻讀不懂或裡面的提交不在了：停下、紀錄留著，不當成沒有。當成沒有的話，測試把分支與記號一起移走時，
//! 後面沒有一道認得出來。
//!
//! 被砍到下一次開頭之間，控制程式那份可能多了要留的東西，不照舊紀錄默默換掉：
//! - 「上次取回到哪」（`ai-head`）換了一顆：可能換回不認得紀錄的舊版 foreman 又做完一輪（取回、收別人的提交、壓成一顆、
//!   併主分支都會換它），也可能是測試動的。分不出來，一律停下，附兩行指令由使用者選（`stale`）。不見了、讀不懂的照還原：foreman 不會弄成那樣。
//! - 要換掉的那一版之後會沒有人指著（多半是使用者自己存的提交，也可能是測試存的）：先另存成 `kept-` 分支再還原、照樣往下走，
//!   寫在 `told_of` 那個檔，巡查收這一格的結果時開一則頁頂提醒。
//!
//! 舊格式（合併重跑記在 `.git/foreman-rerun`）：更新之前留下的照原本的做法換回一次。測試自己寫得出這個檔，所以每次還原完順手刪掉。

use super::super::github::{is_ancestor, short};
use super::branch::PREFIX;
use crate::cmd_job::shell_word;
use crate::guard::prints::AGAIN;
use crate::read_file::read_regular;
use crate::workspace::git::{Git, Out, clear_locks};
use crate::workspace::{
    REF_AI_HEAD, REF_HANDING, REF_PAUSED_WORK, branch, clear_under, drop_ref, git_dir, head,
    main_ref, own_config, pin, read_ref, remove_tree, reset_tracked,
};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};
use std::ffi::OsStr;
use std::io::Write;
use std::path::{Path, PathBuf};

/// 舊格式的檔名（控制程式那份的 `.git/` 底下）：工作分支、那一版、那時的 `REF_AI_HEAD`，各一行。
pub const RERUN_FILE: &str = "foreman-rerun";

/// 紀錄的檔名接在控制程式那份的名字後面。
pub const NOTE_SUFFIX: &str = ".checking";

/// 還原時另存過哪幾版，寫給使用者看的話。名字接在 `NOTE_SUFFIX` 後面，收資料夾時一起刪。
const TOLD_SUFFIX: &str = ".checking-kept";

/// 那個檔最多讀多大：一次還原約三百個字，正常只有一次。超過的是別人寫的，不拿來開提醒。
const TOLD_MAX: u64 = 64 * 1024;

const FORMAT: u32 = 1;

/// foreman 自己的記號都在這底下；`entry/` 是 AI 格子自己記的，不記也不還原。
const MARKS: &str = "refs/foreman/";
const ENTRIES: &str = "refs/foreman/entry/";

/// 跑測試之前的樣子。
#[derive(Debug, Serialize, Deserialize)]
struct Note {
    format: u32,
    /// 切在哪條分支；沒切在分支上是空的。
    branch: Option<String>,
    head: String,
    /// 記號與主分支上次抓到哪：名字 → 指到哪。
    refs: BTreeMap<String, String>,
}

/// 還原的結果。
enum Back {
    /// 還原好了（或沒有紀錄）。切走過的，那時切在哪。
    Done(Option<String>),
    /// 還原不了：原因，與沒按放棄時怎麼往下走。紀錄還留著。
    Cannot { why: String, then: String },
}

/// 紀錄放哪。
pub fn note_of(control: &Path) -> PathBuf {
    beside(control, NOTE_SUFFIX)
}

/// 還原時另存過的，寫在哪。
pub fn told_of(control: &Path) -> PathBuf {
    beside(control, TOLD_SUFFIX)
}

/// 還沒告訴使用者的那幾句；沒有回 `None`。告訴了就刪掉 `told_of`。
pub fn told(control: &Path) -> Option<String> {
    let (bytes, _) = read_regular(&told_of(control), TOLD_MAX).ok()?;
    String::from_utf8(bytes)
        .ok()
        .filter(|t| !t.trim().is_empty())
}

fn beside(control: &Path, suffix: &str) -> PathBuf {
    let mut name = control.file_name().unwrap_or_default().to_os_string();
    name.push(suffix);
    control.with_file_name(name)
}

/// 有沒有還沒用掉的紀錄。只看檔在不在：巡查那條執行緒用的，不在那裡還原。
pub fn has_note(control: &Path) -> bool {
    std::fs::symlink_metadata(note_of(control)).is_ok()
}

/// 跑測試之前記下現在的樣子。先寫暫存檔再改名：被砍在中間不會留半份。
pub fn write(control: &Path, main: Option<&str>) -> Result<(), String> {
    let main = main.map(main_ref);
    let refs = listed(control)?
        .into_iter()
        .filter(|(name, _)| ours(name) || Some(name) == main.as_ref())
        // 打開暫停的卡時另存的，不是這件的進度：抄進來，備份就非留它不可，太大時連還沒推的提交一起漏掉。還原時刪掉，下次開卡重算。
        .filter(|(name, _)| name != REF_PAUSED_WORK)
        .map(|(name, row)| (name, row.at))
        .collect();
    let note = Note {
        format: FORMAT,
        branch: branch(control)?,
        head: head(control)?,
        refs,
    };
    let text = serde_json::to_vec(&note).map_err(|e| e.to_string())?;
    put_file(&note_of(control), &text)
}

fn put_file(at: &Path, text: &[u8]) -> Result<(), String> {
    let mut tmp = at.as_os_str().to_os_string();
    tmp.push(".tmp");
    let tmp = PathBuf::from(tmp);
    remove_tree(&tmp)?;
    (std::fs::File::create_new(&tmp))
        .and_then(|mut f| f.write_all(text).and_then(|()| f.sync_all()))
        .and_then(|()| std::fs::rename(&tmp, at))
        .map_err(|e| format!("寫不進 {}：{e}", at.display()))
}

/// 上一次跑到一半被砍、沒人還原的，照紀錄還原；沒有紀錄就沒事。還原不了回原因（紀錄留著），呼叫的那格要停下。
/// 先整理 git 設定：測試可能讓 git 改看別的資料夾（`commondir`、`core.worktree`），照那樣還原會改到別處、這裡卻沒變。
pub fn undo(control: &Path) -> Result<Option<String>, String> {
    Ok(match undone(control)? {
        Back::Done(_) => None,
        Back::Cannot { why, .. } => Some(why),
    })
}

/// 同 `undo`，原因後面接上怎麼往下走：給還沒按放棄的那幾格用。
pub fn undo_or_say(control: &Path) -> Result<Option<String>, String> {
    Ok(match undone(control)? {
        Back::Done(_) => None,
        Back::Cannot { why, then } => Some(format!("{why}{then}")),
    })
}

fn undone(control: &Path) -> Result<Back, String> {
    own_config::point_origin(control, None)?;
    if !has_note(control) {
        undo_old(control)?;
        return Ok(Back::Done(None));
    }
    restore(control, false)
}

/// 還原不了，也沒有別的路時怎麼往下走。
const DROP_IT: &str = "沒有往下做。按〔放棄〕另開一件（資料夾會留著，那裡會寫怎麼留、怎麼刪）。";

fn cannot(why: String) -> Back {
    Back::Cannot {
        why,
        then: DROP_IT.to_string(),
    }
}

/// 剛跑完：照紀錄還原。測試切走過的，回那時切在哪。git 設定被動過就先不還原、紀錄留著：這裡先改回來的話，
/// 盯檔的那道比不出測試動過它；照被動過的設定還原又可能改到別的資料夾。下一次開頭整理完設定才照紀錄還原。
pub fn put_back(control: &Path) -> Result<Option<String>, String> {
    if let Some(file) = own_config::touched(control)? {
        return Err(format!(
            "檢查途中控制程式那份的 git 設定被改了（{}），這次結果不算",
            file.display()
        ));
    }
    match restore(control, true)? {
        Back::Done(away) => Ok(away),
        Back::Cannot { why, then } => Err(format!("{why}{then}")),
    }
}

/// 照紀錄還原，做完刪掉紀錄。鎖檔呼叫的一方清過了。中途再被砍，下一次從頭來：分支、記號、已追蹤的檔結果一樣；
/// 測試留下的沒追蹤的檔，只有分支或切在哪被動過才清；沒動到的、剛好砍在記號寫回之後切檔之前的，都會留著。
/// `just_ran`：記了之後一直是同一支 foreman 在跑，記號只可能是測試動的，不必看紀錄過期了沒。
fn restore(control: &Path, just_ran: bool) -> Result<Back, String> {
    let at = note_of(control);
    let Some(note) = read(control, &at)? else {
        return Ok(cannot(format!(
            "上一次檢查開始前留的紀錄（{}）讀不懂，沒辦法把控制程式那份還原成檢查之前的樣子，",
            at.display()
        )));
    };
    if let Some(gone) = missing(control, &note)? {
        return Ok(cannot(format!(
            "上一次檢查動過控制程式那份，檢查之前的那一版裡有東西不在了（{gone}），還原不了，",
        )));
    }
    if !just_ran && let Some(stop) = stale(control, &at, &note)? {
        return Ok(stop);
    }
    // 要在動任何記號之前看：記號寫回之後，分支看起來就像沒被動過，資料夾裡的檔卻還是測試那版。
    let work = note.branch.as_deref().filter(|b| b.starts_with(PREFIX));
    let was = branch(control)?;
    let moved = was != note.branch || head(control).ok().as_ref() != Some(&note.head);
    let mut want = note.refs.clone();
    if let Some(b) = work {
        want.insert(format!("refs/heads/{b}"), note.head.clone());
    }
    tell(control, &keep_lost(control, work, &want)?)?;
    // 先刪多出來的：`refs/foreman/base/x` 這種會擋住 `refs/foreman/base` 寫回。
    drop_extra(control, &want)?;
    let now = listed(control)?;
    for (name, to) in &want {
        put_ref(control, name, to, &now)?;
    }
    // 沒有開分支那格的步驟表：切在主分支上，只還原記號，不動分支。
    if let Some(b) = work {
        if moved {
            Git::local(control)
                .args(["checkout", "-q", "-f", "-B", b, &note.head])
                .run()?;
            Git::local(control).args(["clean", "-ffdq"]).run()?;
        } else {
            reset_tracked(control)?;
        }
    }
    remove_tree(&git_dir(control).join(RERUN_FILE))?;
    remove_tree(&at)?;
    Ok(Back::Done(
        (work.is_some() && was != note.branch).then(|| on(was)),
    ))
}

/// 紀錄之後「上次取回到哪」換了一顆：停下，由使用者選。沒換、不見了、讀不懂、指到別的 ref 的回 `None`。
fn stale(control: &Path, at: &Path, note: &Note) -> Result<Option<Back>, String> {
    let link = listed(control)?.get(REF_AI_HEAD).is_some_and(|r| r.link);
    let then = note.refs.get(REF_AI_HEAD);
    let Some(now) = read_ref(control, REF_AI_HEAD)?.filter(|n| !link && Some(n) != then) else {
        return Ok(None);
    };
    let git = format!("git -C {}", shell_word(&control.to_string_lossy()));
    let back = then.map_or(format!("-d {REF_AI_HEAD}"), |t| {
        format!("{REF_AI_HEAD} {t}")
    });
    Ok(Some(Back::Cannot {
        why: format!(
            "上一次檢查跑到一半被停掉，留的紀錄寫那時是 {}；現在「上次取回到哪」換成了 {}，分不出是之後又做完一輪，還是測試動的，",
            said(control, &note.head)?,
            said(control, &now)?
        ),
        then: format!(
            "沒有還原，也沒有往下做。選一個貼到終端機，再{AGAIN}。\n\
             後面那一版是這件工作自己做的，照它走：\n\
             rm -f {}\n\
             不是，或看不出來，回到檢查之前（現在的提交先另存成分支，不會丟）：\n\
             {git} update-ref {back}",
            shell_word(&at.to_string_lossy())
        ),
    }))
}

/// 給人看的一個提交：編號、標題、什麼時候存的（同一件工作每一輪的標題都一樣，靠時間分）。
fn said(control: &Path, commit: &str) -> Result<String, String> {
    let subject = Git::local(control)
        .args([
            "log",
            "-1",
            "--format=%s」（%cd",
            "--date=format:%m/%d %H:%M",
            commit,
        ])
        .output()?
        .line();
    Ok(format!("{}「{subject} 存的）", short(commit)))
}

/// 照 `want` 寫回之後會沒有人指著的提交：現在這一版、工作分支上那一版。先各另存成一條分支，回分支名。
/// 之後還在的分支、標籤、遠端記號指得到的不用。
fn keep_lost(
    control: &Path,
    work: Option<&str>,
    want: &BTreeMap<String, String>,
) -> Result<Vec<String>, String> {
    let Some(work) = work.map(|b| format!("refs/heads/{b}")) else {
        return Ok(Vec::new());
    };
    let under = |a: &str, b: &str| a.strip_prefix(b).is_some_and(|rest| rest.starts_with('/'));
    // 會被寫回別的值的、占住要寫回的名字（上層或下層）而被刪掉的，都不算還在。捷徑會跟著指到的那個走，看那個就好。
    let stays = |name: &str, row: &Row| {
        let kind = ["refs/heads/", "refs/tags/", "refs/remotes/"];
        !row.link
            && kind.iter().any(|k| name.starts_with(k))
            && match want.get(name) {
                Some(to) => *to == row.at,
                None => !want.keys().any(|w| under(w, name) || under(name, w)),
            }
    };
    let mut kept = Vec::new();
    for at in ["HEAD", &work] {
        let Some(c) = read_ref(control, &format!("{at}^{{commit}}"))? else {
            continue;
        };
        if let Some(to) = want.get(&work)
            && is_ancestor(control, &c, to)?
        {
            continue;
        }
        // 同名的已經有了、又不是這一版：用整個編號。
        let short = format!("kept-{}", short(&c));
        let taken = read_ref(control, &format!("refs/heads/{short}"))?;
        let name = match taken {
            Some(t) if t != c => format!("kept-{c}"),
            _ => short,
        };
        let own = format!("refs/heads/{name}");
        let holds = Git::local(control)
            .args(["for-each-ref", REF_ROWS, "--contains", &c])
            .output()?;
        // 問不出來（有記號指到不在的提交）當成沒有人指著：多存一條不會壞事。
        // 另存的那條自己不算：上一次可能存好、還沒寫下來就被砍，這次要補講。
        if holds.code == 0 && rows(&holds).iter().any(|(n, r)| *n != own && stays(n, r)) {
            continue;
        }
        pin(control, &own, &c)?;
        if !kept.contains(&name) {
            kept.push(name);
        }
    }
    Ok(kept)
}

/// 另存過的寫下來，巡查收結果時開提醒。要在還原之前寫：還原到一半被砍，下一次已經看不出換掉過什麼。
/// 只寫存在哪、怎麼抓：那時還不知道還原得完、之後往不往下做，由告訴使用者的那邊接。
/// 寫過、還沒告訴使用者的不再寫一次（還原到一半被砍、從頭來的那種）。
fn tell(control: &Path, kept: &[String]) -> Result<(), String> {
    let before = told(control).map_or(String::new(), |t| format!("{t}\n"));
    if kept.iter().all(|k| before.contains(&format!(" {k}:{k}"))) {
        return Ok(());
    }
    let fetch: String = (kept.iter()).map(|k| format!(" {k}:{k}")).collect();
    let text = format!(
        "{before}另存成分支 {}，在你的 repo 裡貼這行抓得回去：git fetch {}{fetch}",
        kept.join("、"),
        shell_word(&control.to_string_lossy())
    );
    put_file(&told_of(control), text.as_bytes())
}

/// 只讀不還原的那兩支看的紀錄（`backup_work.rs`、`paused_work.rs`）。
#[derive(PartialEq, Eq)]
pub struct Noted {
    pub text: Vec<u8>,
    /// 測試之前切在哪一版、記號與主分支各指到哪；讀不懂是 `None`。
    pub was: Option<(String, BTreeMap<String, String>)>,
    /// 測試之前切在哪條分支（短的名字）；沒切在分支上、讀不懂是 `None`。
    pub branch: Option<String>,
}

/// 現在有沒有紀錄。只讀，不還原：專案的測試可能正在跑，所以只讀一次、不走 `read`（檔剛好被換成管道時它會一直等）。
pub fn noted(control: &Path, max: u64) -> Result<Option<Noted>, String> {
    let at = note_of(control);
    if !has_note(control) {
        return Ok(None);
    }
    let (text, _) = read_regular(&at, max).map_err(|e| format!("讀不了 {}：{e}", at.display()))?;
    let (was, branch) = match parse(control, &text)? {
        Some(note) => (Some((note.head, note.refs)), note.branch),
        None => (None, None),
    };
    Ok(Some(Noted { text, was, branch }))
}

/// 讀紀錄；讀不懂、欄位的樣子不對回 `None`。讀不了（權限、磁碟）是錯，不當成讀不懂。
fn read(control: &Path, at: &Path) -> Result<Option<Note>, String> {
    // 只讀一般的檔：被換成管道時，讀會一直等下去。
    if !std::fs::symlink_metadata(at).is_ok_and(|m| m.is_file()) {
        return Ok(None);
    }
    let bytes = std::fs::read(at).map_err(|e| format!("讀不了 {}：{e}", at.display()))?;
    parse(control, &bytes)
}

fn parse(control: &Path, bytes: &[u8]) -> Result<Option<Note>, String> {
    let Ok(note) = serde_json::from_slice::<Note>(bytes) else {
        return Ok(None);
    };
    let sha = |s: &String| matches!(s.len(), 40 | 64) && s.bytes().all(|b| b.is_ascii_hexdigit());
    let named = |n: &String| n.starts_with(MARKS) || n.starts_with("refs/remotes/origin/");
    if note.format != FORMAT
        || !sha(&note.head)
        || !note.refs.iter().all(|(n, to)| named(n) && sha(to))
    {
        return Ok(None);
    }
    if let Some(b) = &note.branch {
        let fits = Git::local(control)
            .args(["check-ref-format", "--branch", b])
            .output()?;
        if fits.code != 0 {
            return Ok(None);
        }
    }
    Ok(Some(note))
}

/// 紀錄指到的東西有哪個不在了；都在回 `None`。git 自己做不下去（設定檔壞掉之類）是錯，不當成不在：當成不在會叫人放棄。
fn missing(control: &Path, note: &Note) -> Result<Option<String>, String> {
    let gone = absent(control, note.refs.values().chain([&note.head]))?;
    Ok(gone.first().map(|s| s[..s.len().min(7)].to_string()))
}

/// 這幾個編號裡，那份沒有的。
fn absent<'a>(
    control: &Path,
    ids: impl Iterator<Item = &'a String>,
) -> Result<BTreeSet<String>, String> {
    let all: BTreeSet<&String> = ids.collect();
    let input: String = all.iter().map(|s| format!("{s}\n")).collect();
    let out = Git::local(control)
        .args(["cat-file", "--batch-check"])
        .input(input.into_bytes())
        .run()?;
    Ok(String::from_utf8_lossy(&out.stdout)
        .lines()
        .filter_map(|l| l.strip_suffix(" missing"))
        .map(str::to_string)
        .collect())
}

/// 壞掉的 ref（內容讀不懂，或指到不存在的提交）裡的第一個；都好的回 `None`。有一個壞掉，那份抓什麼都失敗，看起來像連不上。
/// 指到別的 ref 的捷徑不算：`refs/remotes/origin/HEAD` 指向主分支，主分支壞了要說主分支。
pub(super) fn broken_ref(control: &Path) -> Result<Option<String>, String> {
    let out = each_ref(control)?;
    let unread = (out.stderr.lines())
        .find_map(|l| l.split_once("ignoring broken ref "))
        .map(|(_, name)| name.trim().to_string());
    if unread.is_some() {
        return Ok(unread);
    }
    let mut rows = rows(&out);
    rows.retain(|_, r| !r.link);
    let gone = absent(control, rows.values().map(|r| &r.at))?;
    Ok(rows
        .into_iter()
        .find(|(_, r)| gone.contains(&r.at))
        .map(|(name, _)| name))
}

/// 這個名字是要記、要還原的記號。
fn ours(name: &str) -> bool {
    name.starts_with(MARKS) && !name.starts_with(ENTRIES)
}

/// `rows` 讀得懂的樣子。
const REF_ROWS: &str = "--format=%(refname) %(objectname) %(symref)";

struct Row {
    at: String,
    /// 指到別的 ref。
    link: bool,
}

/// git 認得的全部 ref。寫成亂字的它不列。
fn listed(control: &Path) -> Result<BTreeMap<String, Row>, String> {
    Ok(rows(&each_ref(control)?))
}

fn each_ref(control: &Path) -> Result<Out, String> {
    Git::local(control).args(["for-each-ref", REF_ROWS]).run()
}

fn rows(out: &Out) -> BTreeMap<String, Row> {
    String::from_utf8_lossy(&out.stdout)
        .lines()
        .filter_map(|l| {
            let mut parts = l.splitn(3, ' ');
            let (name, at) = (parts.next()?, parts.next()?);
            let link = parts.next().is_some_and(|s| !s.is_empty());
            let at = at.to_string();
            Some((name.to_string(), Row { at, link }))
        })
        .collect()
}

/// 刪掉紀錄裡沒有、現在卻有的記號，與占住 `want` 上層名字的 ref（`refs/heads/foreman` 會擋住 `refs/heads/foreman/…`）。
/// 先刪檔再問 git：寫成亂字的 git 不列，`update-ref` 也刪不掉。
fn drop_extra(control: &Path, want: &BTreeMap<String, String>) -> Result<(), String> {
    let git = git_dir(control);
    for name in want.keys() {
        for root in [git.clone(), git.join("logs")] {
            // 上層是捷徑或一般的檔：拿掉它自己，不順著進去。
            let mut above = root.clone();
            let parts: Vec<&str> = name.split('/').collect();
            for part in &parts[..parts.len() - 1] {
                above.push(part);
                if std::fs::symlink_metadata(&above).is_ok_and(|m| !m.is_dir()) {
                    remove_tree(&above)?;
                }
            }
        }
    }
    let marks = git.join("refs").join("foreman");
    let mut todo = vec![marks.clone()];
    while let Some(dir) = todo.pop() {
        for entry in std::fs::read_dir(&dir).into_iter().flatten().flatten() {
            let path = entry.path();
            if path.parent() == Some(&marks) && entry.file_name() == OsStr::new("entry") {
                continue;
            }
            if entry.file_type().is_ok_and(|t| t.is_dir()) {
                todo.push(path);
                continue;
            }
            let name = path.strip_prefix(&git).ok().and_then(Path::to_str);
            if !name.is_some_and(|n| want.contains_key(n)) {
                remove_tree(&path)?;
            }
        }
    }
    let blocks = |name: &str| {
        let under = format!("{name}/");
        want.keys().any(|w| w.starts_with(&under))
    };
    for name in listed(control)?.keys() {
        if !want.contains_key(name) && (ours(name) || blocks(name)) {
            drop_ref(control, name)?;
        }
    }
    Ok(())
}

/// 一個 ref 寫回 `to`；本來就對的不動。寫成亂字的 `update-ref` 會失敗，所以先把檔刪掉。
fn put_ref(
    control: &Path,
    name: &str,
    to: &str,
    now: &BTreeMap<String, Row>,
) -> Result<(), String> {
    // 要在 `clear_under` 前面看：它會把捷徑刪掉，後面看就像本來沒有檔、`now` 又說值是對的，記號就不見了。
    let file = git_dir(control).join(name);
    let there = std::fs::symlink_metadata(&file).ok();
    clear_under(control, name)?;
    let plain = there.as_ref().is_none_or(std::fs::Metadata::is_file);
    if plain && now.get(name).is_some_and(|r| !r.link && r.at == to) {
        return Ok(());
    }
    remove_tree(&file)?;
    pin(control, name, to)
}

/// 舊格式：合併重跑檢查跑到一半被砍的，照跑之前記的換回去。之後 AI 又交過新的（`REF_AI_HEAD` 變了）就不照舊的換，只刪記號。
/// 記號不見、內容不對、分支名不合格、那個提交不存在，都當沒有它。
fn undo_old(control: &Path) -> Result<(), String> {
    let note = git_dir(control).join(RERUN_FILE);
    // 只讀一般的檔：被換成管道時，讀會一直等下去。
    let there = std::fs::symlink_metadata(&note);
    if there.is_err() {
        return Ok(());
    }
    drop_ref(control, REF_HANDING)?;
    let plain = there.is_ok_and(|m| m.is_file());
    let Some(text) = plain.then(|| std::fs::read_to_string(&note).ok()).flatten() else {
        return remove_tree(&note);
    };
    let ai = read_ref(control, REF_AI_HEAD)?.unwrap_or_default();
    // 要是工作分支的名字：記號被改成 `main` 時，`checkout -B main` 會動到本機的主分支。
    if let [b, from, then] = text.split('\n').take(3).collect::<Vec<_>>()[..]
        && then == ai
        && b.starts_with(PREFIX)
        && (Git::local(control).args(["check-ref-format", "--branch", b]))
            .output()?
            .code
            == 0
        && read_ref(control, &format!("{from}^{{commit}}"))?.is_some()
        && (branch(control)?.as_deref() != Some(b) || head(control)? != from)
    {
        clear_locks(&git_dir(control))?;
        let want = BTreeMap::from([(format!("refs/heads/{b}"), from.to_string())]);
        tell(control, &keep_lost(control, Some(b), &want)?)?;
        Git::local(control)
            .args(["checkout", "-q", "-f", "-B", b, from])
            .run()?;
        Git::local(control).args(["clean", "-ffdq"]).run()?;
    }
    remove_tree(&note)
}

/// 不在工作分支上時停下的原因。
pub fn not_on_work_branch(control: &Path) -> Result<String, String> {
    Ok(format!(
        "{}，沒有往下：照這樣會存錯、推錯分支。多半是上一次檢查跑到一半被中斷，測試切走了。\
         在那個資料夾切回 {PREFIX} 開頭的那條分支，再按〔放行重跑〕。",
        off_branch(control)?
    ))
}

/// 沒切在工作分支上的那半句：資料夾在哪、現在切在哪。
pub(super) fn off_branch(control: &Path) -> Result<String, String> {
    Ok(format!(
        "控制程式那份（{}）沒有切在工作分支上（現在{}）",
        control.display(),
        on(branch(control)?)
    ))
}

fn on(branch: Option<String>) -> String {
    branch.map_or("不在任何分支上".to_string(), |b| format!("切在 {b}"))
}
