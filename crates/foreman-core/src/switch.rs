//! 換版：一件還沒結束的工作從步驟表的一版換到另一版。只看輸入算答案，不讀檔、不碰資料檔。
//!
//! - `diff`：照格子名比兩版，每格是沒改、改了、新加、拿掉。
//! - `position`：一件工作停在哪、它停的那格改了沒、照新版接著走會跳過哪些它沒走過的格子、會再走哪些走過的格子。
//!   只列出來給判斷的一方看，不擋。
//! - `plan`：照外面給的換法（照新版接著走、退回新版某一格重做）檢查做不做得到，做得到就算出換過去的狀態。
//! - `undo`：換過去之後又換回時的狀態：回到換之前停的地方，但執行編號、進格次數不往回。
//!
//! 刻意這樣，改之前先讀：
//! - 格子靠名字對應：兩版同名的格子算同一格，`Job` 裡用序號記的（`entries`、`backs`、`lost`、`lists`、
//!   退回原因的 `from`、狀態裡的 `step`）照「舊序號→名字→新序號」改；新版沒有的丟掉。改名就當成拿掉一格、加一格。
//! - 該不該換、退到哪格是判斷，這裡不做：只檢查與執行。跳過一道新關卡算不算可以，由判斷的一方看 `position` 決定。
//! - AI 或程式在跑的不收：正在跑的那格照的是舊版說明，交回的結果算在哪一版會對不上。
//! - 會在外面多做一份的對外動作（`actions::Action::repeat_unsafe`）換過去之後會再做一次就不收：
//!   「做過了沒」只認「工作＋格子名＋第幾次進格」，退回再進或被排到後面都是新的一次。
//! - 換完要走得動：照新狀態送一件「往下走」的事給 `decide`，被拒絕就不收（保險，前面幾條多半先擋下）。

use crate::actions;
use crate::decide::{self, Event, Feedback, Job, Refusal, Status, Why};
use crate::needs_you::ask_at;
use crate::snapshot::Frozen;
use crate::table::{Body, OUTSIDE, Step, Table, WRAP_UP};
use std::collections::BTreeMap;
use std::fmt;

/// 外面給的換法。`MoveBack` 的 `to` 是新版的格子名，`why` 會變成那段路上每一格看得到的退回原因。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum How {
    /// 照新版、從同名的格子接著走。
    MoveOn,
    /// 換到新版、退回 `to` 那格重做。
    MoveBack { to: String, why: String },
}

/// 一格在兩版之間怎麼了。只換了位置的是 `Same`。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Mark {
    Same,
    Changed,
    Added,
    Removed,
}

/// 兩版逐格的比較：`old` 照舊版順序（只會是沒改、改了、拿掉），`new` 照新版順序（只會是沒改、改了、新加）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Diff {
    pub old: Vec<(String, Mark)>,
    pub new: Vec<(String, Mark)>,
}

/// 一件工作相對新版的位置。格子都用名字。
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Position {
    /// 它停的格子（舊版的名字）；還沒進過任何一格的是 `None`。
    pub at: Option<String>,
    /// 新版裡當成「停的位置」的序號：停的格子新版有就是它；拿掉了是舊版排在它後面、新版也有的第一格
    /// （都沒有了是新版格數）；還沒開始的是 0。
    pub boundary: usize,
    /// 停的這格改了或拿掉。
    pub at_changed: bool,
    /// 它進過（停的那格以外）、改了或拿掉的格子，照舊版順序。
    pub changed_before: Vec<String>,
    /// 新版排在停的位置前面、它一次都沒進過的格子（新加的、只換了位置的、當初被條件跳過的都算），照新版順序。
    pub skipped: Vec<String>,
    /// 它進過、新版排在停的位置後面的格子，照新版順序。
    pub repeated: Vec<String>,
    /// 新版排在停的位置後面、改了或新加的格子，照新版順序。
    pub after: Vec<String>,
}

impl Position {
    /// 停的位置前後都有改動：前面有它沒走過或走過但改了的，後面有改了或會再走的。
    pub fn straddles(&self) -> bool {
        let before = !self.changed_before.is_empty() || !self.skipped.is_empty();
        let later = !self.after.is_empty() || !self.repeated.is_empty();
        before && later
    }
}

/// 換不了的原因。帶格子名與動作名，畫面與指令自己組句子；`Display` 是指令印的那句。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SwitchProblem {
    /// 兩版不是同一張表。
    OtherTable { from: String, to: String },
    /// 要換去的就是現在這一版。
    SameVersion,
    /// 工作已經做完或取消。
    Finished,
    /// AI 或程式正在跑 `step` 這格。
    Running { step: String },
    /// 照新版接著走，但它停的格子新版沒有。
    StepGone { step: String },
    /// 照新版接著走，但它停的格子新版換了種類（例如關卡變成 AI 格）。
    KindChanged { step: String },
    /// 停著等補的資料新版沒有了。
    FactGone { fact: String },
    /// 要退回的格子新版沒有。
    NoSuchStep { step: String },
    /// 要退回的格子在它停的位置後面（或它還沒開始）；退回只能往前。`at` 是停的位置（新版的名字，沒有是 `None`）。
    NotBehind { step: String, at: Option<String> },
    /// 等子工作時不能退回：這一批子工作還沒結束。
    ChildrenOpen,
    /// 停在開著的子工作格（或停在照清單開的那格、新版把它改成開著的）：往前往後都不能換，離開這格才行。
    OpenStep,
    /// 換過去之後會再做一次只靠紀錄防重做的對外動作。
    RedoOutside { step: String, action: String },
    /// 工作已經走過做了就回不去的格子（合併），換過去的位置不在它後面（或新版沒有這種格子）。
    PastOneWay { step: String },
    /// 它有值的資料，新版宣告成別的型別。
    FactType { fact: String },
    /// 換完照新版走不動下一步。
    Stuck { refusal: Refusal },
}

impl fmt::Display for SwitchProblem {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            SwitchProblem::OtherTable { from, to } => {
                write!(f, "工作用的是 {from} 表，要換去的是 {to} 表，不是同一張")
            }
            SwitchProblem::SameVersion => write!(f, "要換去的就是工作現在用的那一版"),
            SwitchProblem::Finished => write!(f, "工作已經做完或取消"),
            SwitchProblem::Running { step } => write!(
                f,
                "{step} 正在跑，等它跑完這一格或停下等你再換（正在跑的那格照的是舊版說明）"
            ),
            SwitchProblem::StepGone { step } => write!(
                f,
                "它停在 {step}，新版沒有這格，不能照新版接著走；要換就指定 --back-to 退到新版的哪一格"
            ),
            SwitchProblem::KindChanged { step } => write!(
                f,
                "它停在 {step}，新版這格換了種類，不能照新版接著走；要換就指定 --back-to 退到哪一格"
            ),
            SwitchProblem::FactGone { fact } => {
                write!(f, "它停著等補 {fact}，新版沒有這筆資料")
            }
            SwitchProblem::NoSuchStep { step } => write!(f, "新版沒有 {step} 這一格"),
            SwitchProblem::NotBehind { step, at: Some(at) } => {
                write!(f, "{step} 在它停的位置（新版的 {at}）後面，退回只能往前")
            }
            SwitchProblem::NotBehind { step, at: None } => {
                write!(f, "它還沒開始走，沒有可以退回的地方（{step}）")
            }
            SwitchProblem::ChildrenOpen => write!(
                f,
                "它在等子工作，這一批還沒結束，不能退回；可以照新版接著走，或等子工作結束後再退"
            ),
            SwitchProblem::OpenStep => write!(
                f,
                "它停在開子工作的格子，這格在舊版或新版寫成開著的（底下的工作隨時能加），停在這格時不能換版；離開這格之後才能換"
            ),
            SwitchProblem::PastOneWay { step } => write!(
                f,
                "已經走到 {step}（合併，做了就退不回來），不能換回舊版、不能退回它前面；要再改請另開一件"
            ),
            SwitchProblem::RedoOutside { step, action } => write!(
                f,
                "換過去之後 {step}（{action}）會再做一次，這個動作只靠紀錄防重做、會在外面多做一份；\
                 可以照舊版走完，或改成退到 {step} 之後的格子"
            ),
            SwitchProblem::FactType { fact } => {
                write!(f, "資料 {fact} 在新版宣告成別的型別")
            }
            SwitchProblem::Stuck { refusal } => {
                write!(f, "換過去之後照新版走不動：{refusal}")
            }
        }
    }
}

/// 換得過去時的結果：新的狀態，與「舊序號→新序號」對照（新版沒有的格子不在裡面），給寫入端改每次執行那幾列用。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Plan {
    pub job: Job,
    pub steps: BTreeMap<usize, usize>,
}

/// 照格子名比兩版。「改了」＝格子本身中文名與看板欄（`label`、`column`）以外的欄位不同，或它指到的提示詞、腳本檔內容不同。
pub fn diff(old: &Frozen, new: &Frozen) -> Diff {
    let mark_of = |step: &Step| match new.table.steps.iter().find(|s| s.id == step.id) {
        None => Mark::Removed,
        Some(other) if same_step(step, old, other, new) => Mark::Same,
        Some(_) => Mark::Changed,
    };
    let old_marks: Vec<(String, Mark)> = old
        .table
        .steps
        .iter()
        .map(|s| (s.id.clone(), mark_of(s)))
        .collect();
    let new_marks = new
        .table
        .steps
        .iter()
        .map(|s| {
            let mark = old_marks
                .iter()
                .find(|(id, _)| *id == s.id)
                .map_or(Mark::Added, |(_, m)| *m);
            (s.id.clone(), mark)
        })
        .collect();
    Diff {
        old: old_marks,
        new: new_marks,
    }
}

/// 兩格一樣：中文名與看板欄（`label`、`column`）以外的欄位全同，指到的檔內容也同。
/// 這兩樣只給人看、不影響怎麼走，補上或改字不算改了：不然替表補一次中文名，每件舊工作都要重判一次。
/// 要不要寫說明卡（`card`）照樣算改了：那格的 AI 要交的東西不一樣。
fn same_step(a: &Step, fa: &Frozen, b: &Step, fb: &Frozen) -> bool {
    let unnamed = |s: &Step| Step {
        label: None,
        column: None,
        ..s.clone()
    };
    unnamed(a) == unnamed(b)
        && file_of(a).map(|p| fa.files.get(p)) == file_of(b).map(|p| fb.files.get(p))
}

/// 格子指到的提示詞或腳本檔路徑。
fn file_of(step: &Step) -> Option<&str> {
    match &step.body {
        Body::Ai { prompt, .. } => Some(prompt),
        Body::Program { script, .. } => script.as_deref(),
        Body::Children { wake, .. } => wake.as_ref().map(|w| w.prompt.as_str()),
        Body::Gate { .. } => None,
    }
}

fn kind_of(step: &Step) -> u8 {
    match step.body {
        Body::Ai { .. } => 0,
        Body::Program { .. } => 1,
        Body::Gate { .. } => 2,
        Body::Children { .. } => 3,
    }
}

/// 狀態裡停的格子（舊序號）；還沒進過任何一格、已經結束的是 `None`。
fn stopped_at(status: &Status) -> Option<usize> {
    match status {
        Status::Ready { step }
        | Status::Running { step, .. }
        | Status::WaitingChildren { step, .. }
        | Status::Halted { step } => Some(*step),
        Status::WaitingYou {
            why: Why::AfterCancelled { was: None, .. },
            ..
        } => None,
        Status::WaitingYou { step, .. } => Some(*step),
        Status::Pending | Status::Done | Status::Cancelled => None,
    }
}

fn index_of(table: &Table, id: &str) -> Option<usize> {
    table.steps.iter().position(|s| s.id == id)
}

/// 停的位置在新版的序號（規則見 `Position::boundary`）。
fn boundary(stopped: Option<usize>, old: &Table, new: &Table) -> usize {
    let Some(s) = stopped else { return 0 };
    old.steps
        .iter()
        .skip(s)
        .find_map(|st| index_of(new, &st.id))
        .unwrap_or(new.steps.len())
}

fn entered(job: &Job, old: &Table, id: &str) -> bool {
    index_of(old, id).is_some_and(|i| job.entries.get(&i).copied().unwrap_or(0) > 0)
}

/// 一件工作相對新版的位置。只列出來，不擋。
pub fn position(job: &Job, old: &Table, new: &Table, diff: &Diff) -> Position {
    let stopped = stopped_at(&job.status);
    let at = stopped.and_then(|s| old.steps.get(s)).map(|s| s.id.clone());
    let edge = boundary(stopped, old, new);
    let changed = |m: Mark| matches!(m, Mark::Changed | Mark::Removed | Mark::Added);
    let at_changed = at
        .as_ref()
        .is_some_and(|id| diff.old.iter().any(|(n, m)| n == id && changed(*m)));
    let changed_before = diff
        .old
        .iter()
        .filter(|(n, m)| Some(n) != at.as_ref() && changed(*m) && entered(job, old, n))
        .map(|(n, _)| n.clone())
        .collect();
    let (mut skipped, mut repeated, mut after) = (Vec::new(), Vec::new(), Vec::new());
    for (i, (n, m)) in diff.new.iter().enumerate() {
        let been = entered(job, old, n);
        if i < edge && !been {
            skipped.push(n.clone());
        }
        if i > edge && been {
            repeated.push(n.clone());
        }
        if i > edge && changed(*m) {
            after.push(n.clone());
        }
    }
    Position {
        at,
        boundary: edge,
        at_changed,
        changed_before,
        skipped,
        repeated,
        after,
    }
}

/// 照換法檢查做不做得到；做得到回換過去的狀態與序號對照，做不到一次回全部原因。
#[expect(
    clippy::too_many_lines,
    reason = "換表的檢查一條接一條，都過了才拿同一份對照表試走；拆開要把整組中間結果傳來傳去"
)]
pub fn plan(job: &Job, old: &Frozen, new: &Frozen, how: &How) -> Result<Plan, Vec<SwitchProblem>> {
    let (ot, nt) = (&old.table, &new.table);
    let mut problems = Vec::new();
    if ot.name != nt.name {
        problems.push(SwitchProblem::OtherTable {
            from: ot.name.clone(),
            to: nt.name.clone(),
        });
    }
    if old == new {
        problems.push(SwitchProblem::SameVersion);
    }
    if matches!(job.status, Status::Done | Status::Cancelled) {
        problems.push(SwitchProblem::Finished);
    }
    if !problems.is_empty() {
        return Err(problems);
    }
    let stopped = stopped_at(&job.status);
    let stopped_name = stopped.and_then(|s| ot.steps.get(s)).map(|s| s.id.clone());
    // 開著的格子不能照「子工作都結束了」試走；狀態裡的 `open` 是進格時定的，兩版寫的不一樣時換過去會跟新表對不上。
    // 往前往後都不收，所以在這裡就回、不跟別的一起列：別的會叫人改用另一種也不收的換法。
    if let Status::WaitingChildren { open, .. } = job.status {
        let same = |s: &&Step| Some(&s.id) == stopped_name.as_ref();
        let new_step = nt.steps.iter().find(same).map(|s| &s.body);
        if open || matches!(new_step, Some(Body::Children { open: true, .. })) {
            return Err(vec![SwitchProblem::OpenStep]);
        }
    }
    let edge = boundary(stopped, ot, nt);
    let edge_name = nt.steps.get(edge).map(|s| s.id.clone());
    let running = matches!(job.status, Status::Running { .. });
    if running {
        problems.push(SwitchProblem::Running {
            step: stopped_name.clone().unwrap_or_default(),
        });
    }
    // 舊序號 → 新序號。
    let map: BTreeMap<usize, usize> = ot
        .steps
        .iter()
        .enumerate()
        .filter_map(|(i, s)| index_of(nt, &s.id).map(|j| (i, j)))
        .collect();
    match how {
        How::MoveOn => {
            if let (Some(s), Some(name)) = (stopped, &stopped_name) {
                match map.get(&s) {
                    None => problems.push(SwitchProblem::StepGone { step: name.clone() }),
                    Some(&j) if kind_of(&ot.steps[s]) != kind_of(&nt.steps[j]) => {
                        problems.push(SwitchProblem::KindChanged { step: name.clone() })
                    }
                    Some(_) => {}
                }
            }
            if let Status::WaitingYou {
                why: Why::MissingFact { fact },
                ..
            } = &job.status
                && !nt.facts.contains_key(fact)
            {
                problems.push(SwitchProblem::FactGone { fact: fact.clone() });
            }
        }
        How::MoveBack { to, .. } => match index_of(nt, to) {
            None => problems.push(SwitchProblem::NoSuchStep { step: to.clone() }),
            Some(t) if stopped.is_none() || t > edge => problems.push(SwitchProblem::NotBehind {
                step: to.clone(),
                at: stopped.and(edge_name),
            }),
            Some(_) => {}
        },
    }
    if matches!(how, How::MoveBack { .. }) && matches!(job.status, Status::WaitingChildren { .. }) {
        problems.push(SwitchProblem::ChildrenOpen);
    }
    for (name, value) in &job.facts {
        if let Some(decl) = nt.facts.get(name)
            && decl.ty != value.ty()
        {
            problems.push(SwitchProblem::FactType { fact: name.clone() });
        }
    }
    if !problems.is_empty() {
        return Err(problems);
    }
    let moved = convert(job, nt, &map, how, edge);
    // 換完走得動：照新狀態送一件「往下走」的事試一次（只算，不留）。
    let trial = match probe(&moved.status, nt) {
        None => None,
        Some(event) => match decide::decide(nt, &moved, &event) {
            Ok(d) => Some(d.job),
            Err(refusal) => {
                problems.push(SwitchProblem::Stuck { refusal });
                None
            }
        },
    };
    // 「接著會再進的第一格」：退回的從退到的那格；其他照試走的結果（規則見 `first_again`）。
    let from = match how {
        How::MoveBack { to, .. } => index_of(nt, to).unwrap_or(0),
        How::MoveOn => first_again(&moved, trial.as_ref(), nt.steps.len()),
    };
    for (j, st) in nt.steps.iter().enumerate().skip(from) {
        let Some(action) = unsafe_action(st) else {
            continue;
        };
        let Some(i) = index_of(ot, &st.id) else {
            continue;
        };
        if unsafe_action(&ot.steps[i]).is_some() && job.entries.get(&i).copied().unwrap_or(0) > 0 {
            problems.push(SwitchProblem::RedoOutside {
                step: nt.steps[j].id.clone(),
                action: action.to_string(),
            });
        }
    }
    // 合併過的：換過去的位置要仍在新版合併那格後面（`passed_one_way` 照新版也成立），退回、接著走都一樣。
    if let Some(step) = passed_one_way(job, ot)
        && passed_one_way(&moved, nt).is_none()
    {
        problems.push(SwitchProblem::PastOneWay {
            step: step.to_string(),
        });
    }
    if !problems.is_empty() {
        return Err(problems);
    }
    Ok(Plan {
        job: moved,
        steps: map,
    })
}

/// 換回：回到換之前停的地方。編號與進格次數不往回（退小了，晚到的結果收得進來、對外動作的鑰匙會撞）；
/// 完成條件、你看過哪一份 `.github/` 改動留現在的（講的是工作本身，換版也不改它）。另回新版才有的格子做過幾次（照名字），記進換回紀錄，
/// 之後再換到有同名格子的版本時接著算。`before` 是換之前的整份狀態（舊版序號），`now` 是現在的（新版序號）。
pub fn undo(before: &Job, now: &Job, old: &Table, new: &Table) -> (Job, BTreeMap<String, u32>) {
    let mut out = before.clone();
    let mut only_new = BTreeMap::new();
    out.last_run = now.last_run.max(before.last_run);
    for (j, n) in &now.entries {
        let Some(step) = new.steps.get(*j) else {
            continue;
        };
        match index_of(old, &step.id) {
            Some(i) => {
                let e = out.entries.entry(i).or_default();
                *e = (*e).max(*n);
            }
            None => {
                only_new.insert(step.id.clone(), *n);
            }
        }
    }
    out.criteria = now.criteria.clone();
    out.looked = now.looked.clone();
    (out, only_new)
}

/// 工作走過哪一格做了就回不去的格子（動作標了 `actions::Action::one_way`，現在只有合併）：回那格的名字。
/// 算走過：那格進過（`entries`），而且工作停在它後面的格子（等開始、在跑、等你、等子工作、被停掉都算）、做完了，
/// 或正在跑那一格（正在合）。停在那格等你不算：程式查過 GitHub 上沒合才會停在那裡；合併不過退回等 CI 後位置在它前面，也不算。
pub fn passed_one_way<'a>(job: &Job, table: &'a Table) -> Option<&'a str> {
    let (at, running) = match &job.status {
        Status::Done => (usize::MAX, false),
        Status::Running { step, .. } => (*step, true),
        Status::Ready { step }
        | Status::WaitingYou { step, .. }
        | Status::WaitingChildren { step, .. }
        | Status::Halted { step } => (*step, false),
        Status::Pending | Status::Cancelled => return None,
    };
    table.steps.iter().enumerate().find_map(|(k, s)| {
        let one_way = matches!(&s.body, Body::Program { action, .. }
            if actions::find(action).is_some_and(|a| a.one_way));
        let entered = job.entries.get(&k).copied().unwrap_or(0) > 0;
        let past = at > k || (at == k && running);
        (one_way && entered && past).then_some(s.id.as_str())
    })
}

/// 格子是只靠紀錄防重做的對外動作就回動作名。
pub fn unsafe_action(step: &Step) -> Option<&str> {
    match &step.body {
        Body::Program { action, .. } => actions::find(action)
            .filter(|a| a.repeat_unsafe)
            .map(|a| a.name),
        _ => None,
    }
}

/// 換過去的狀態要送哪一件「往下走」的事試；等補資料、還沒開始的不送。
/// 停在改到不能改的地方那一關也不送：它本來就不收核准，試了會被當成換過去走不動。
fn probe(status: &Status, new: &Table) -> Option<Event> {
    match status {
        Status::WaitingYou {
            step,
            why: Why::Gate,
            ..
        } if ask_at(new, *step) == Some(OUTSIDE) => None,
        Status::WaitingYou { run, why, .. } => match why {
            Why::Gate | Why::WrapUp | Why::ChildCancelled { .. } | Why::AfterCancelled { .. } => {
                Some(Event::Approve { run: *run })
            }
            Why::Failed { .. } | Why::Broken { .. } => Some(Event::Retry { run: *run }),
            Why::MissingFact { .. } => None,
        },
        Status::Ready { .. } => Some(Event::Next),
        Status::Halted { .. } => Some(Event::Start),
        Status::WaitingChildren { run, .. } => Some(Event::ChildrenDone {
            run: *run,
            cancelled: 0,
        }),
        Status::Pending | Status::Running { .. } | Status::Done | Status::Cancelled => None,
    }
}

/// 照新版接著走時，「接著會再進的第一格」（新序號）：
/// - 該走下一格、等補資料、還沒試走：停的那格自己（含它）；
/// - 試走後該走第 k 格（關卡核准、不過按再試、子工作都結束）：k；
/// - 試走後在同一格、同一次進格重做（被停掉後開始、沒做完再試）：停的那格的下一格；
/// - 試走後做完：沒有；其他一律從停的那格自己算起。
fn first_again(moved: &Job, trial: Option<&Job>, len: usize) -> usize {
    let Some(s) = stopped_at(&moved.status) else {
        return 0;
    };
    if matches!(moved.status, Status::Ready { .. }) {
        return s;
    }
    let Some(t) = trial else { return s };
    match t.status {
        Status::Ready { step } => step,
        Status::Done => len,
        Status::Running { step, .. } | Status::WaitingChildren { step, .. }
            if step == s && t.entries.get(&s) == moved.entries.get(&s) =>
        {
            s + 1
        }
        _ => s,
    }
}

/// 停在關卡的原因照新版那一格重算：同名的關卡可能這一版是收尾、另一版不是。照搬的話，一般關卡會被當成收尾由程式
/// 自己過，收尾會被當成一般關卡、從首頁消失又退回得了。
fn gate_why(new: &Table, step: usize) -> Why {
    match new.steps.get(step).map(|s| &s.body) {
        Some(Body::Gate { ask: Some(a), .. }) if a == WRAP_UP => Why::WrapUp,
        _ => Why::Gate,
    }
}

/// 照對照把序號改成新版的；`MoveBack` 另外改成「該走 `to`」並留退回原因、清掉那段的退回次數。
fn convert(job: &Job, new: &Table, map: &BTreeMap<usize, usize>, how: &How, edge: usize) -> Job {
    let keys = |m: &BTreeMap<usize, u32>| -> BTreeMap<usize, u32> {
        m.iter()
            .filter_map(|(k, v)| map.get(k).map(|j| (*j, *v)))
            .collect()
    };
    let at = |s: usize| map.get(&s).copied().unwrap_or(s);
    let status = match &job.status {
        Status::Ready { step } => Status::Ready { step: at(*step) },
        Status::Running { step, run } => Status::Running {
            step: at(*step),
            run: *run,
        },
        Status::WaitingYou { step, run, why } => Status::WaitingYou {
            step: if matches!(why, Why::AfterCancelled { was: None, .. }) {
                0
            } else {
                at(*step)
            },
            run: *run,
            why: match why {
                Why::Gate | Why::WrapUp => gate_why(new, at(*step)),
                other => other.clone(),
            },
        },
        Status::WaitingChildren { step, run, open } => Status::WaitingChildren {
            step: at(*step),
            run: *run,
            open: *open,
        },
        Status::Halted { step } => Status::Halted { step: at(*step) },
        other => other.clone(),
    };
    let mut out = Job {
        status,
        facts: job
            .facts
            .iter()
            .filter(|(k, _)| new.facts.contains_key(*k))
            .map(|(k, v)| (k.clone(), v.clone()))
            .collect(),
        lists: job
            .lists
            .iter()
            .filter_map(|(k, v)| map.get(k).map(|j| (*j, v.clone())))
            .collect(),
        // 正在看的時候不收換版（停在開著的格子），這裡只帶看過什麼。
        wake: job.wake.clone(),
        entries: keys(&job.entries),
        backs: keys(&job.backs),
        feedback: job
            .feedback
            .iter()
            .filter_map(|f| {
                map.get(&f.from).map(|j| Feedback {
                    from: *j,
                    reason: f.reason.clone(),
                    by_you: f.by_you,
                })
            })
            .collect(),
        last_run: job.last_run,
        lost: keys(&job.lost),
        stalled: keys(&job.stalled),
        // 完成條件原樣帶過去：裡面沒有格子序號，換版不改它（新版沒寫檢查格就用不到）。
        criteria: job.criteria.clone(),
        conflicts: keys(&job.conflicts),
        looked: job.looked.clone(),
        plan_held: job.plan_held,
    };
    if let How::MoveBack { to, why } = how
        && let Some(t) = index_of(new, to)
    {
        // 比照關卡退回：原因記在停的那格（拿掉了就是界線那格）名下，走過它才丟掉；那段的退回次數重新算。
        let from = edge.min(new.steps.len().saturating_sub(1));
        out.feedback.retain(|f| f.from != from);
        out.feedback.push(Feedback {
            from,
            reason: why.clone(),
            by_you: true,
        });
        out.backs.retain(|k, _| !(t..=from).contains(k));
        out.conflicts.retain(|k, _| !(t..=from).contains(k));
        out.status = Status::Ready { step: t };
    }
    out
}
