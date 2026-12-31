//! 決定舊看板上每一條怎麼處理：搬不搬、照哪張步驟表、放哪、等誰、說明寫什麼。
//! 不碰磁碟與資料檔：看板（`read`）、資料檔那邊的現況（`Known`）、現在幾點都由呼叫的一方給。
//!
//! 「看過的那張表」算成一串碼（`code`）：只由看板、`--no-repo`、`--keep`、「搬不搬得了」與每件掛哪條主線算，
//! 不放 foreman 的編號、搬過沒、現在幾點，所以搬到一半再下同一句，碼不會變；登記了主線、主線欄變了，碼跟著變。
//!
//! 登記過主線的資料檔，每件照這個先後找主線（`stream_of`）：最上層那條的舊代號登記過就用它；不然看專案；
//! 再不然看最上層那條的名字是不是登記過的名字或舊名字。都沒有的那件不搬、寫怎麼補，其他照搬：
//! 不然要到寫的時候才被擋下，整批停在那一件。一條都沒登記過的照舊用最上層那條的標題。

use super::read::{Board, Line, On, filled, present};
use crate::cmd_job::args::{NotBefore, not_before};
use crate::store::probe::{self, ProjectCheck};
use crate::store::{JobId, MOVED_HEAD, Millis, Project, Shelf, risk};
use foreman_core::decide::{self, Refusal};
use foreman_core::snapshot::{self, Frozen, Snapshot};
use foreman_core::table::{self, Table, Value};
use std::collections::{BTreeMap, BTreeSet};

/// 離現在不到這麼久的日期當成到了：不然寫到一半剛好到點，搬的當下就有 AI 起來。
const SOON: Millis = 3_600_000;

/// 會搬的種類與是不是小改：`table_for` 認得的全部。
pub const KINDS: [(&str, bool); 5] = [
    ("code", false),
    ("code", true),
    ("topic", false),
    ("measure", false),
    ("plan", false),
];

/// 種類對步驟表：（表名、對照表上的字、工作類型）。種類與表的對應只寫在這裡。
/// 類型只有量測與文件要寫：兩種共用一張表，從表看不出來；其他用表寫的。
pub fn table_for(
    kind: &str,
    trivial: bool,
) -> Option<(&'static str, &'static str, Option<&'static str>)> {
    Some(match (kind, trivial) {
        ("code", true) => ("small-fix", "小修", None),
        ("code", false) => ("code-change", "程式", None),
        ("topic", _) => ("topic", "討論", None),
        ("measure", _) => ("report", "量測", Some("measure")),
        ("plan", _) => ("report", "文件", Some("document")),
        _ => return None,
    })
}

/// 資料檔那邊的現況。
#[derive(Debug, Clone, Default)]
pub struct Known {
    /// 發布過的步驟表的現行版。
    pub tables: BTreeMap<String, (Snapshot, Frozen)>,
    pub projects: BTreeMap<String, (Project, ProjectCheck)>,
    /// 舊代號 → 搬來的那件；整批退掉的不在裡面。
    pub moved: BTreeMap<String, Moved>,
    /// 登記過的主線：舊看板代號 → 主線、專案 → 主線、名字與舊名字 → 主線。
    pub olds: BTreeMap<String, String>,
    pub lines: BTreeMap<String, String>,
    pub names: BTreeMap<String, String>,
    /// 有登記過任何一條主線。沒有的照舊：主線用最上層那條的標題，什麼都收。
    pub any_line: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Moved {
    pub job: JobId,
    /// 這支程式搬的；`false` 是使用者自己用 `job new --moved-from` 開的。
    pub ours: bool,
    pub now: MovedNow,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MovedNow {
    /// 開好了、還沒移到該放的地方就斷掉：只補移動。
    Half,
    Open,
    Done,
    Dropped,
}

/// 使用者在指令上給的，與現在幾點。
#[derive(Debug, Clone, Default)]
pub struct Want {
    /// 沒有程式庫的工作用哪個專案名。
    pub no_repo: Option<String>,
    /// 點名留在舊流程的舊代號。
    pub keep: BTreeSet<String>,
    pub now: Millis,
}

/// 不搬的原因。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Stay {
    /// `--keep` 點名的。
    Kept,
    /// 最上層的主線，變成底下每件的標籤（一條主線都還沒登記時）。
    Mainline(Option<String>),
    /// 最上層的主線，登記過主線之後：現在算哪條（認不出來是 `None`）。
    MainlineIs(Option<String>),
    /// 看不出該掛哪條登記過的主線：最上層那條（舊代號, 原本的名字），沒有最上層時看專案。
    NoMainline {
        top: Option<(String, String)>,
        project: String,
    },
    /// 有對話正拿著它在做。
    Held,
    /// 有分支、工作資料夾或 PR。
    HalfDone {
        pr: Option<i64>,
    },
    Control,
    /// 歸還沒收的指揮線管。
    Under(String),
    /// 讀不出來、種類或狀態不認得、標題空白。
    Odd(String),
    /// 這張表沒發布過。
    NoTable(&'static str),
    /// 照這張表開不成工作，原因。
    BadTable(&'static str, String),
    NoProject(String),
    NotReady {
        project: String,
        why: String,
    },
    /// 跟這幾條互相等。
    Circle(Vec<String>),
    /// 使用者自己用 `job new --moved-from` 開過了。
    ByHand(JobId),
}

/// 搬過去放哪。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Put {
    /// 本週，到那時自己開始。
    At(Millis),
    Shelf(Shelf),
}

/// 等的那一件現在在哪。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Dep {
    /// 這次一起搬（舊代號）。
    Row(String),
    /// 之前搬過、還沒結束。
    Job(JobId),
}

/// 要搬的一條。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Row {
    pub id: String,
    pub title: String,
    pub table: &'static str,
    /// 對照表上的種類。
    pub word: &'static str,
    /// 開好要標哪一種工作；`None` 用步驟表寫的。
    pub work_type: Option<&'static str>,
    pub project: String,
    pub stream: Option<String>,
    pub given: BTreeMap<String, Value>,
    pub put: Put,
    /// 看板上寫的日期，原文；`put` 有沒有照它，看 `dated`。
    pub date: Option<String>,
    pub dated: bool,
    /// 擱著的原因。
    pub paused_for: Option<String>,
    /// 在 foreman 要等的。
    pub after: Vec<Dep>,
    /// 還在等、但留在舊看板的（foreman 擋不了）。
    pub still: Vec<String>,
    /// 原本在等、搬過去之後在 foreman 放棄了的。
    pub given_up: Vec<String>,
    pub about: String,
    /// 看板上寫的 GitHub 工作單號碼。
    pub issue: Option<i64>,
    /// 之前搬過的那件。
    pub was: Option<Moved>,
}

impl Row {
    /// 這次還要不要寫。
    pub fn todo(&self) -> bool {
        self.was.is_none_or(|m| m.now == MovedNow::Half)
    }
}

/// 整張對照表。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Plan {
    /// 照開的順序：被等的在前。
    pub rows: Vec<Row>,
    /// 不搬的：代號、標題、原因。
    pub stays: Vec<(String, String, Stay)>,
    pub code: String,
}

/// 代號照號碼排，號碼一樣才看字母。
fn order(id: &str) -> (u64, &str) {
    let digits = id.trim_start_matches(|c: char| !c.is_ascii_digit());
    (digits.parse().unwrap_or(u64::MAX), id)
}

/// 算整張表。回 `Err` 是指令給得不對（少 `--no-repo`、`--keep` 點錯），什麼都不該做。
pub fn decide(board: &Board, known: &Known, want: &Want) -> Result<Plan, String> {
    check_keep(board, known, &want.keep)?;
    let mut stays: BTreeMap<&str, Stay> = (board.broken.iter())
        .map(|(id, why)| (id.as_str(), Stay::Odd(why.clone())))
        .collect();
    let mut go: BTreeMap<&str, Ready> = BTreeMap::new();
    let mut homeless = Vec::new();
    for (id, line) in board.lines.iter().filter(|(_, l)| !l.is_done()) {
        match ready(line, board, known, want) {
            Ok(Some(r)) => {
                go.insert(id, r);
            }
            Ok(None) => homeless.push(id.as_str()),
            Err(stay) => {
                stays.insert(id, stay);
            }
        }
    }
    if !homeless.is_empty() {
        return Err(format!(
            "{} 沒有寫專案，要給 --no-repo <專案名>（例如 --no-repo 不分專案）",
            homeless.join("、")
        ));
    }
    // 互相等的：從自己出發、只走要搬的，走得回自己。只是在等它們的不算，照搬。
    let waits: BTreeMap<&str, Vec<&str>> = (go.keys())
        .map(|id| (*id, waits_on(&board.lines[*id], board)))
        .collect();
    let circles: Vec<(&str, Vec<String>)> = (go.keys())
        .filter_map(|id| circle(id, &waits).map(|c| (*id, c)))
        .collect();
    for (id, with) in circles {
        go.remove(id);
        stays.insert(id, Stay::Circle(with));
    }
    let code = code(&go, &waits, board, want);
    let mut rows = Vec::new();
    for id in in_order(&go, &waits) {
        let deps = Deps::of(&waits[id], &go, known);
        let was = known.moved.get(id).copied();
        if let Some(m) = was.filter(|m| !m.ours) {
            stays.insert(id, Stay::ByHand(m.job));
        }
        let ready = go[id].clone();
        rows.push(row(&board.lines[id], ready, deps, board, was, want.now));
    }
    // 搬過的這次才變成不搬（例如專案的登記拿掉了），不列進「不搬」：它已經在 foreman 了。
    // 只開好、還沒移的照列：這次不會補移動，不說的話沒有人知道它停在「還沒決定」。
    stays.retain(|id, stay| {
        let moved = known.moved.get(*id);
        matches!(stay, Stay::ByHand(_)) || moved.is_none_or(|m| m.now == MovedNow::Half)
    });
    let title = |id: &str| board.lines.get(id).map_or("", Line::title).to_string();
    let mut stays: Vec<(String, String, Stay)> = (stays.into_iter())
        .map(|(id, stay)| (id.to_string(), title(id), stay))
        .collect();
    stays.sort_by(|a, b| order(&a.0).cmp(&order(&b.0)));
    Ok(Plan { rows, stays, code })
}

/// `--keep` 點的每一條都要還開著、還沒搬過：點錯時安靜放過的話，以為留下的那條會被搬走。
fn check_keep(board: &Board, known: &Known, keep: &BTreeSet<String>) -> Result<(), String> {
    let mut bad = Vec::new();
    for id in keep {
        if let Some(m) = known.moved.get(id) {
            bad.push(format!("{id} 已經搬過了（工作 {}）", m.job));
        } else if board.lines.get(id).is_some_and(Line::is_done) {
            bad.push(format!("{id} 在舊看板上已經做完了"));
        } else if !board.lines.contains_key(id) && !board.broken.contains_key(id) {
            bad.push(format!("看板上沒有 {id}"));
        }
    }
    if bad.is_empty() {
        return Ok(());
    }
    Err(format!("--keep 點的對不上：{}", bad.join("；")))
}

/// 過了每一關、要搬的一條：照哪張表、哪個專案、給表的資料。
#[derive(Debug, Clone)]
struct Ready {
    table: &'static str,
    word: &'static str,
    work_type: Option<&'static str>,
    project: String,
    given: BTreeMap<String, Value>,
    stream: Option<String>,
}

/// 由上往下看，第一個中的就是不搬的原因。`Ok(None)` 是沒寫專案、也沒給 `--no-repo`。
fn ready(line: &Line, board: &Board, known: &Known, want: &Want) -> Result<Option<Ready>, Stay> {
    if want.keep.contains(&line.id) {
        return Err(Stay::Kept);
    }
    if let Some(stay) = stays(line, board) {
        return Err(match stay {
            Stay::Mainline(said) if known.any_line => Stay::MainlineIs(top_now(line, known, said)),
            other => other,
        });
    }
    let kind = line.kind.as_deref().unwrap_or_default();
    let state = line.state.as_deref().unwrap_or_default();
    if state_word(state).is_none() {
        return Err(Stay::Odd(format!("狀態「{state}」不認得")));
    }
    let Some((name, word, work_type)) = table_for(kind, line.trivial == Some(true)) else {
        return Err(Stay::Odd(format!("種類「{kind}」不認得")));
    };
    if line.title().is_empty() {
        return Err(Stay::Odd("標題是空的".to_string()));
    }
    let Some((_, frozen)) = known.tables.get(name) else {
        return Err(Stay::NoTable(name));
    };
    let project = filled(line.repo.as_ref()).or(want.no_repo.as_deref());
    let registered = project.and_then(|p| known.projects.get(p));
    let given = risk::cautious(&frozen.table, registered.map(|(p, _)| p));
    fits(&frozen.table, &given).map_err(|why| Stay::BadTable(name, why))?;
    let Some(project) = project else {
        return Ok(None);
    };
    if probe::opens_workspace(&frozen.table) {
        let Some((_, check)) = registered else {
            return Err(Stay::NoProject(project.to_string()));
        };
        if let Some(why) = probe::not_ready(project, check, &frozen.table) {
            return Err(Stay::NotReady {
                project: project.to_string(),
                why,
            });
        }
    }
    let stream = stream_of(line, board, known, project)?;
    Ok(Some(Ready {
        table: name,
        word,
        work_type,
        project: project.to_string(),
        given,
        stream,
    }))
}

/// 這件要掛的主線，先後見檔頭。一條都沒登記過時照舊看板最上層那條的標題。
fn stream_of(
    line: &Line,
    board: &Board,
    known: &Known,
    project: &str,
) -> Result<Option<String>, Stay> {
    let top = mainline(line, &board.lines);
    if !known.any_line {
        return Ok(top.and_then(label));
    }
    let found = (top.and_then(|t| known.olds.get(&t.id)))
        .or_else(|| known.lines.get(project))
        .or_else(|| top.and_then(label).and_then(|l| known.names.get(&l)));
    match found {
        Some(name) => Ok(Some(name.clone())),
        None => Err(Stay::NoMainline {
            top: top.map(|t| {
                (
                    t.id.clone(),
                    label(t).unwrap_or_else(|| t.title().to_string()),
                )
            }),
            project: project.to_string(),
        }),
    }
}

/// 最上層那條自己現在算哪條登記過的主線：舊代號、再來名字。
fn top_now(top: &Line, known: &Known, said: Option<String>) -> Option<String> {
    let by_name = || said.and_then(|l| known.names.get(&l));
    known.olds.get(&top.id).or_else(by_name).cloned()
}

/// 留在舊流程的那幾種；順序就是優先順序。
fn stays(line: &Line, board: &Board) -> Option<Stay> {
    if filled(line.parent.as_ref()).is_none() && filled(line.stream.as_ref()).is_some() {
        return Some(Stay::Mainline(label(line)));
    }
    if present(line.owner.as_ref()) {
        return Some(Stay::Held);
    }
    let begun = [&line.branch, &line.worktree];
    if line.pr.is_some() || begun.into_iter().any(|x| filled(x.as_ref()).is_some()) {
        return Some(Stay::HalfDone { pr: line.pr });
    }
    if line.control == Some(true) {
        return Some(Stay::Control);
    }
    // 指揮線那份讀不出來時不知道它收了沒，當成還在管。
    let open = |b: &&str| match board.lines.get(*b) {
        Some(boss) => !boss.is_done(),
        None => board.broken.contains_key(*b),
    };
    (filled(line.commander.as_ref()).filter(open)).map(|b| Stay::Under(b.to_string()))
}

/// 照這張表開不開得成工作；開不成回原因。在印表時就查：等到搬的時候才發現，會停在一半。
fn fits(table: &Table, given: &BTreeMap<String, Value>) -> Result<(), String> {
    if !table::check_new(table).is_empty() {
        return Err("發布的那版過不了現在的規則，要先發布新版".to_string());
    }
    match decide::new_job(table, given.clone()) {
        Ok(_) => Ok(()),
        Err(Refusal::BadGiven { detail }) => Err(detail),
        Err(other) => Err(format!("{other:?}")),
    }
}

/// 主線的標籤：標題冒號後面那段。
fn label(top: &Line) -> Option<String> {
    let title = top.title();
    let after = title
        .split_once([':', '：'])
        .map_or(title, |(_, rest)| rest);
    filled(Some(&after.to_string())).map(str::to_string)
}

/// 沿 `parent` 走到最上層那條主線；中間隔著做完的照樣往上走，斷掉、繞圈、最上層不是主線的沒有。
fn mainline<'a>(line: &Line, all: &'a BTreeMap<String, Line>) -> Option<&'a Line> {
    let mut seen = BTreeSet::new();
    let mut at = all.get(filled(line.parent.as_ref())?)?;
    while let Some(up) = filled(at.parent.as_ref()) {
        if !seen.insert(at.id.as_str()) {
            return None;
        }
        at = all.get(up)?;
    }
    filled(at.stream.as_ref()).map(|_| at)
}

/// 這條在等的舊代號，去掉重複與舊看板上已經做完的。找不到的留著：寫進說明，不默默當成沒有。
fn waits_on<'a>(line: &'a Line, board: &Board) -> Vec<&'a str> {
    let by_line = line
        .on()
        .filter(|o| o.kind.as_deref() == Some("line"))
        .filter_map(|o| filled(o.id.as_ref()));
    let mut out: Vec<&str> = Vec::new();
    for id in (line.blocked_by.iter().flatten())
        .filter_map(|id| filled(Some(id)))
        .chain(by_line)
    {
        if !out.contains(&id) && !board.lines.get(id).is_some_and(Line::is_done) {
            out.push(id);
        }
    }
    out
}

/// 從 `id` 出發走得回自己就回圈裡的其他幾條（照走的順序）；走不回來是 `None`。
fn circle(id: &str, waits: &BTreeMap<&str, Vec<&str>>) -> Option<Vec<String>> {
    let reach = |from: &str| {
        let mut seen: BTreeSet<&str> = BTreeSet::new();
        let mut next: Vec<&str> = waits.get(from).cloned().unwrap_or_default();
        while let Some(x) = next.pop() {
            if waits.contains_key(x) && seen.insert(x) {
                next.extend(waits[x].iter().copied());
            }
        }
        seen
    };
    let mine = reach(id);
    mine.contains(id).then(|| {
        (mine.into_iter())
            .filter(|x| *x != id && reach(x).contains(id))
            .map(str::to_string)
            .collect()
    })
}

/// 開的順序：被等的在前，其他照代號。圈已經拿掉，一定排得完。
fn in_order<'a>(
    go: &BTreeMap<&'a str, Ready>,
    waits: &BTreeMap<&'a str, Vec<&'a str>>,
) -> Vec<&'a str> {
    let mut left: Vec<&str> = go.keys().copied().collect();
    left.sort_by(|a, b| order(a).cmp(&order(b)));
    let mut out: Vec<&str> = Vec::new();
    while !left.is_empty() {
        let free = |id: &&str| !waits[*id].iter().any(|w| left.contains(w));
        let at = left.iter().position(free).unwrap_or(0);
        out.push(left.remove(at));
    }
    out
}

/// 在等的那幾條各歸哪一種。先看 foreman 有沒有搬過，沒搬過才看舊看板。
struct Deps {
    after: Vec<Dep>,
    still: Vec<String>,
    given_up: Vec<String>,
}

impl Deps {
    fn of(waits: &[&str], go: &BTreeMap<&str, Ready>, known: &Known) -> Deps {
        let (mut after, mut still, mut given_up) = (Vec::new(), Vec::new(), Vec::new());
        for id in waits {
            match known.moved.get(*id) {
                Some(m) if m.now == MovedNow::Done => {}
                // 接上去的話，一按開始就會停下。
                Some(m) if m.now == MovedNow::Dropped => given_up.push(id.to_string()),
                Some(m) => after.push(Dep::Job(m.job)),
                None if go.contains_key(id) => after.push(Dep::Row(id.to_string())),
                None => still.push(id.to_string()),
            }
        }
        Deps {
            after,
            still,
            given_up,
        }
    }
}

/// 舊看板的狀態寫成中文；不認得回 `None`。
fn state_word(state: &str) -> Option<&'static str> {
    Some(match state {
        "idea" => "還沒開始",
        "planned" => "計畫好了、還沒開始",
        "active" => "開始過",
        "parked" => "擱著",
        _ => return None,
    })
}

/// 放哪，與有沒有照日期。寫了日期的照日期；還在等使用者做事的除外：日期到了事情也還沒好。
fn put(line: &Line, now: Millis) -> (Put, bool) {
    let on_you = line.on().any(|o| o.kind.as_deref() == Some("you"));
    if let Some(raw) = line.date().filter(|_| !on_you) {
        let put = match not_before(raw) {
            Ok(NotBefore::At(at)) if at > now.saturating_add(SOON) => Put::At(at),
            Ok(NotBefore::At(_)) => Put::Shelf(Shelf::ThisWeek),
            // 看不懂的日期：寧可停著，原文寫在說明。
            Ok(NotBefore::In(_)) | Err(_) => Put::Shelf(Shelf::Paused),
        };
        return (put, true);
    }
    let shelf = match line.state.as_deref() {
        Some("active") => Shelf::ThisWeek,
        Some("parked") if !present(line.later.as_ref()) => Shelf::Paused,
        _ => Shelf::Later,
    };
    (Put::Shelf(shelf), false)
}

fn row(
    line: &Line,
    ready: Ready,
    deps: Deps,
    board: &Board,
    was: Option<Moved>,
    now: Millis,
) -> Row {
    let (put, dated) = put(line, now);
    let top = mainline(line, &board.lines);
    let about = about(line, top, &deps, board);
    Row {
        id: line.id.clone(),
        title: line.title().to_string(),
        table: ready.table,
        word: ready.word,
        work_type: ready.work_type,
        project: ready.project,
        stream: ready.stream,
        given: ready.given,
        put,
        date: line.date().map(str::to_string),
        dated,
        paused_for: filled(line.resume_condition.as_ref()).map(str::to_string),
        after: deps.after,
        still: deps.still,
        given_up: deps.given_up,
        about,
        // 沒寫是哪個專案的，不知道是誰的單：不帶，免得關到別人的。
        issue: line.issue.filter(|_| filled(line.repo.as_ref()).is_some()),
        was,
    }
}

/// 看過的那張表的碼。說明不算進去：不然使用者一說話碼就變。
fn code(
    go: &BTreeMap<&str, Ready>,
    waits: &BTreeMap<&str, Vec<&str>>,
    board: &Board,
    want: &Want,
) -> String {
    let mut all: Vec<Vec<String>> = Vec::new();
    for (id, r) in go {
        let line = &board.lines[*id];
        let (put, dated) = put(line, want.now);
        let place = match put {
            _ if dated => "有日期".to_string(),
            other => format!("{other:?}"),
        };
        // 用寫進去的那條：代號改指別條時碼要跟著變，看過的表才不會被當成同一張。
        let stream = r.stream.clone();
        let mut cells = vec![
            id.to_string(),
            line.title().to_string(),
            r.table.to_string(),
            r.project.clone(),
            stream.unwrap_or_default(),
            place,
            line.date().unwrap_or_default().to_string(),
            format!("{:?}", r.given),
        ];
        cells.extend(waits[id].iter().map(ToString::to_string));
        all.push(cells);
    }
    all.push(want.keep.iter().cloned().collect());
    // `{:?}` 會把引號與換行跳脫，兩張不同的表不會接成同一串字。
    let mut print = snapshot::fingerprint(format!("{all:?}").as_bytes());
    print.truncate(8);
    print
}

/// 說過的話的歸類寫成中文；不認得的照原字。
fn said_word(kind: &str) -> &str {
    match kind {
        "unseen" => "改了你還沒看",
        "talking" => "還在談",
        "settled" => "定了",
        "dropped" => "不要了",
        "casual" => "隨口",
        "known" => "已經懂",
        "deep" => "要講透",
        "wording" => "用詞",
        "shelve" => "之後再說",
        other => other,
    }
}

/// 寫進工作的說明：以前的筆記在哪、原本的樣子、在等什麼、還沒回答的題、說過的話。
/// 會進每一格 AI 的題目；筆記的內容不抄，只寫位置（工作裡的 AI 用 `cat` 讀得到工作資料夾外的檔）。
fn about(line: &Line, top: Option<&Line>, deps: &Deps, board: &Board) -> String {
    let home = |id: &str| format!("{}/{id}", board.dir.display());
    let notes = if line.notes.is_empty() {
        "這條沒有筆記".to_string()
    } else {
        format!(
            "以前的筆記在 {}/，用 cat 看，開工先讀：{}",
            home(&line.id),
            line.notes.join("、")
        )
    };
    let mut out = vec![format!(
        "{MOVED_HEAD}{}。{notes}。這段只給你看，不要寫進 PR、issue、程式碼與註解。",
        line.id
    )];
    if (line.proposal.as_ref()).is_some_and(|p| p.state.as_deref() == Some("open")) {
        out.push("proposal.md 是寫過的初步看法，還在等使用者回。".to_string());
    }
    if let Some(top) = top {
        let name = label(top).unwrap_or_else(|| top.title().to_string());
        out.push(format!("原本的主線：{} {name}", top.id));
    }
    if let Some(top) = top.filter(|t| t.notes.contains(&"notes.md")) {
        out.push(format!("主線定下的事：{}/notes.md", home(&top.id)));
    }
    let above = filled(line.parent.as_ref()).filter(|p| top.is_none_or(|t| t.id != *p));
    if let Some(up) = above {
        let title = board.lines.get(up).map_or("", Line::title);
        out.push(format!("上一層：{up}「{title}」（{}/）", home(up)));
    }
    let state = line.state.as_deref().unwrap_or_default();
    let mut was = format!("在舊看板原本：{}", state_word(state).unwrap_or(state));
    if let Some(date) = line.date() {
        was.push_str(&format!("，等到 {date}"));
    }
    if present(line.later.as_ref()) {
        was.push_str("，標了有空再做");
    }
    out.push(was);
    if let Some(why) = filled(line.resume_condition.as_ref()) {
        out.push(format!("擱著的原因：{why}"));
    }
    if let Some(d) = &line.deadline {
        let both = [filled(d.date.as_ref()), filled(d.what.as_ref())];
        let both: Vec<&str> = both.into_iter().flatten().collect();
        if !both.is_empty() {
            out.push(format!("期限：{}", both.join(" ")));
        }
    }
    let other = line.on().filter_map(|o| waiting_words(o, line.date()));
    out.extend(other.map(|w| format!("在等：{w}")));
    if !deps.still.is_empty() {
        out.push(format!("還在等（留在舊看板）：{}", deps.still.join("、")));
    }
    if !deps.given_up.is_empty() {
        out.push(format!(
            "原本在等、搬過去之後放棄了的：{}",
            deps.given_up.join("、")
        ));
    }
    let asks: Vec<String> = (line.open_asks())
        .map(|q| {
            let default = filled(q.default.as_ref());
            let default = default
                .map(|d| format!("（預設：{d}）"))
                .unwrap_or_default();
            format!(
                "- {}{default}",
                filled(q.title.as_ref()).unwrap_or("（沒寫題目）")
            )
        })
        .collect();
    if !asks.is_empty() {
        out.push(format!("還沒回答的題：\n{}", asks.join("\n")));
    }
    let said: Vec<String> = (line.said.iter().flatten())
        .filter_map(|s| {
            let kind = said_word(filled(s.kind.as_ref()).unwrap_or("沒歸類"));
            filled(s.gist.as_ref()).map(|g| format!("- {kind}：{g}"))
        })
        .collect();
    if !said.is_empty() {
        out.push(format!(
            "使用者說過的話（摘要，原話在 {}/item.json 的 said）：\n{}",
            home(&line.id),
            said.join("\n")
        ));
    }
    out.join("\n")
}

/// 在等的一樣寫成一句：等別條線的另外列，已經當成日期的時間不重複寫。
fn waiting_words(on: &On, date: Option<&str>) -> Option<String> {
    let what = filled(on.what.as_ref());
    match on.kind.as_deref().unwrap_or_default() {
        "line" => None,
        "time" => filled(on.at.as_ref())
            .filter(|at| Some(*at) != date)
            .map(str::to_string),
        "you" => Some(format!("使用者{}", what.unwrap_or("（沒寫要做什麼）"))),
        other => Some(what.map_or_else(|| other.to_string(), |w| format!("{other}：{w}"))),
    }
}
