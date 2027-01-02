//! 一件工作的數字：要你按幾次、AI 重做幾次、有沒有靠人救、從哪天到哪天。只看歷史與執行結果算，不碰檔案與時鐘；
//! 讀資料檔、分週、印字在 `cmd_stats.rs`。每個數字怎麼算、哪些不算，給人看的說法在 README〈每週的數字〉。

use crate::engine::program::github::{MERGE, NOT_PRESSED};
use crate::store::said::REPLIED;
use crate::store::{By, HistoryRow, Millis, SWITCH_HOWS};
use foreman_core::decide::{Note, Skip, Why};
use foreman_core::table::{Body, Table};
use std::collections::BTreeMap;

/// 步驟表的一格，只留算數字要的。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StepIs {
    pub id: String,
    /// 給人看的名字。
    pub name: String,
    pub ai: bool,
    pub merge: bool,
}

/// 一份步驟表的每一格，照序號。
pub fn steps_of(table: &Table) -> Vec<StepIs> {
    let one = |s: &foreman_core::table::Step| StepIs {
        id: s.id.clone(),
        name: s.shown_name().to_string(),
        ai: matches!(s.body, Body::Ai { .. }),
        merge: matches!(&s.body, Body::Program { action, .. } if action == MERGE),
    };
    table.steps.iter().map(one).collect()
}

/// AI 做的次數：重做幾次、共幾次。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Times {
    pub again: u32,
    pub all: u32,
}

/// 一件工作的數字。
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Counted {
    /// 你按的，核准這類。
    pub gates: u32,
    /// 你按的，其他。
    pub others: u32,
    /// 從指令按的，分不出是你還是編輯器裡的 AI。
    pub unsure: u32,
    /// 停下要人救：你按的、從指令按的。
    pub rescued_by_you: u32,
    pub rescued_by_cli: u32,
    /// 不是前一次不對、接著做的 AI 次數；不在 `ai` 裡。
    pub went_on: u32,
    /// 每個 AI 格子（給人看的名字），照第一次做到的先後。
    pub ai: Vec<(String, Times)>,
    /// 算進上面三種的每一次按是什麼時候。
    pub pressed_at: Vec<Millis>,
    pub started: Option<Millis>,
    /// 合併那格第一次過；表裡沒有合併那格的是 `None`。
    pub merged: Option<Millis>,
    pub finished: Option<Millis>,
    pub cancelled: Option<Millis>,
}

impl Counted {
    /// 子工作的次數併進最上層那件；時間照最上層那件自己的。
    pub fn add(&mut self, child: &Counted) {
        self.gates += child.gates;
        self.others += child.others;
        self.unsure += child.unsure;
        self.rescued_by_you += child.rescued_by_you;
        self.rescued_by_cli += child.rescued_by_cli;
        self.went_on += child.went_on;
        self.pressed_at.extend(&child.pressed_at);
        add_steps(&mut self.ai, &child.ai);
    }

    pub fn yours(&self) -> u32 {
        self.gates + self.others
    }

    pub fn rescued(&self) -> u32 {
        self.rescued_by_you + self.rescued_by_cli
    }

    pub fn ai_all(&self) -> Times {
        let mut sum = Times::default();
        for (_, t) in &self.ai {
            sum.again += t.again;
            sum.all += t.all;
        }
        sum
    }
}

/// 同名的格子加在一起，沒有的接在後面。
pub fn add_steps(to: &mut Vec<(String, Times)>, more: &[(String, Times)]) {
    for (name, t) in more {
        let at = to.iter().position(|(n, _)| n == name).unwrap_or_else(|| {
            to.push((name.clone(), Times::default()));
            to.len() - 1
        });
        to[at].1.again += t.again;
        to[at].1.all += t.all;
    }
}

/// 停在哪種。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Held {
    /// 排好的關卡。
    Gate,
    /// 合併那格缺你按〔合併〕：歷史記成重試，按的是同意。
    MergePress,
    /// 收尾關卡：等剩下的事處理完。
    WrapUp,
    /// 不過、沒做完、缺資料、前面的或子工作被取消：程式自己走不下去。
    Stuck,
}

/// 換表之前的樣子。
#[derive(Default)]
struct Before {
    held: Option<Held>,
    moved_back: bool,
    /// 這次換表算過一次救。
    rescued: bool,
}

fn held(why: &Why, step: Option<&StepIs>) -> Held {
    match why {
        Why::Gate => Held::Gate,
        Why::WrapUp => Held::WrapUp,
        // 舊寫法還在：這裡比對原因文字，新程式不要模仿，要分情況就用 enum 分種類（見 CLAUDE.md〈寫 Rust 時〉）。
        Why::Broken { reason, .. }
            if reason.starts_with(NOT_PRESSED) && step.is_some_and(|s| s.merge) =>
        {
            Held::MergePress
        }
        Why::Failed { .. }
        | Why::Broken { .. }
        | Why::MissingFact { .. }
        | Why::ChildCancelled { .. }
        | Why::AfterCancelled { .. } => Held::Stuck,
    }
}

/// 一筆紀錄對「按」是什麼意思。`match` 寫滿、不寫 `_ =>`：多一種紀錄時這裡編不過，不會悄悄漏算。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Press {
    /// 按了，也會讓停住的工作往前。
    Moves,
    /// 按了，不會讓停住的工作往前。
    Only,
    /// 換步驟表：按了；同一次寫入離開了停住才算往前。
    Switch,
    /// 改要等誰：停在要等的被取消時才算按了、也讓它往前；本來就在排隊時改的不算，跟改標題一樣。
    Unsticks,
    /// 不是要你按的：程式記的，或你自己想改的（標題、排到哪週、完成條件、風險、放棄）。
    No,
}

fn press(note: &Note) -> Press {
    match note {
        Note::Approved { .. }
        | Note::Rejected { .. }
        | Note::Retried { .. }
        | Note::FactGiven { .. }
        | Note::Skipped {
            why: Skip::ByYou, ..
        } => Press::Moves,
        Note::StartPressed | Note::Started => Press::Only,
        Note::Granted { on, .. } if *on => Press::Only,
        Note::QuestionAnswered { how, .. } if how == "chosen" => Press::Only,
        Note::TableSwitched { .. } => Press::Switch,
        Note::WaitsChanged { .. } => Press::Unsticks,
        Note::WaitSet { .. } | Note::WaitOver { .. } => Press::Only,
        Note::Granted { .. }
        | Note::QuestionAnswered { .. }
        | Note::Skipped {
            why:
                Skip::CondFalse { .. } | Skip::NoChildren | Skip::ApprovedBefore | Skip::CiFiles { .. },
            ..
        }
        | Note::Opened
        // 程式照查到的答案重跑：不是你按的。
        | Note::Recovered { .. }
        // 改選後回到那一格：你按的那下已由同一筆的 `QuestionAnswered`（`chosen`）算過。
        | Note::Redone { .. }
        | Note::Entered { .. }
        | Note::Passed { .. }
        | Note::WentBack { .. }
        | Note::Stopped { .. }
        | Note::Finished
        | Note::Cancelled
        | Note::Halted { .. }
        | Note::Moved { .. }
        | Note::WorkerLost { .. }
        | Note::QuotaHit { .. }
        // 看到卡住停掉重做：程式做的。
        | Note::Stalled { .. }
        | Note::Dropped { .. }
        | Note::Reopened { .. }
        // 改選另開：開新工作那筆裡的 `Started` 已經算一次按。
        | Note::RepickedLater { .. }
        | Note::Retitled { .. }
        | Note::StreamChanged { .. }
        | Note::BriefChanged { .. }
        | Note::DigestJoined { .. }
        | Note::TypeChanged { .. }
        | Note::ChildAdded { .. }
        | Note::AddRefused { .. }
        | Note::Attached { .. }
        | Note::ChildAttached { .. }
        | Note::Detached { .. }
        | Note::ChildDetached { .. }
        | Note::ChildWaitsChanged { .. }
        | Note::ChildPlanPassed { .. }
        | Note::WakeStarted { .. }
        | Note::WakeResumed { .. }
        | Note::WakeDone { .. }
        | Note::WakeFailed { .. }
        | Note::CriteriaGiven { .. }
        | Note::CriteriaLocked { .. }
        | Note::NoCriteria { .. }
        | Note::CriteriaChanged { .. }
        | Note::Judged { .. }
        | Note::RiskSet { .. }
        | Note::PlanLookSet { .. }
        | Note::PlanLookCleared { .. }
        | Note::GrantPassed { .. }
        | Note::AgreedPassed { .. }
        | Note::AgreedReviewed { .. }
        // 程式自己退回：不是你按的。
        | Note::AutoReturned { .. }
        | Note::WrapUpPassed { .. }
        | Note::AutoStarted { .. }
        | Note::ByEditor { .. }
        // 他親口說了、AI 替他按的：同一筆的核准或退回照算他按的（`count` 不跳過它）。
        | Note::PressedForYou { .. }
        | Note::EditorPicked { .. }
        | Note::CriteriaDraftEdited { .. }
        | Note::Asked { .. }
        | Note::Answered { .. }
        // 拿到編輯器改、交還、不改了：你自己想改的，跟排到哪週一樣不算要你按。
        | Note::TakenToEditor { .. }
        | Note::HandedBack { .. }
        | Note::EditorDropped { .. } => Press::No,
    }
}

/// 算一件。`results` 是執行編號 → 怎麼結束的；`current` 是工作現在那份表的指紋；`tables` 是指紋 → 每一格，
/// 歷史裡換過的每一份都要有，少了回錯誤（這件讀不出來，不猜）。
#[expect(
    clippy::too_many_lines,
    reason = "把一件工作的歷史從頭數到尾，一種紀錄一段，數到哪裡記在同一組變數"
)]
pub fn count(
    history: &[HistoryRow],
    results: &BTreeMap<u64, String>,
    current: &str,
    tables: &BTreeMap<String, Vec<StepIs>>,
) -> Result<Counted, String> {
    if history.is_empty() {
        return Err("沒有歷史".to_string());
    }
    let table = |fp: &str| tables.get(fp).ok_or_else(|| format!("少了步驟表 {fp}"));
    // 開頭用的那份：換過表的是第一次換之前那份。
    let first = history.iter().find_map(|h| match &h.note {
        Note::TableSwitched { from, .. } => Some(from.as_str()),
        _ => None,
    });
    let mut steps = table(first.unwrap_or(current))?;
    let mut out = Counted::default();
    let mut now: Option<Held> = None;
    // 每次換表之前的樣子；換回時還原（換回不另寫 `Stopped`）。
    let mut before_switch: Vec<Before> = Vec::new();
    // 換表退回了、還沒重新進格：不在本週時換的，要等按〔開始〕那次寫入才進格。
    let mut moved_back = false;
    // 每一格（照 id）最後一次進格：第幾次、執行編號。
    let mut last: BTreeMap<&str, (u32, u64)> = BTreeMap::new();

    // 同一次按下去寫的幾筆帶同一個版本號。
    for write in history.chunk_by(|a, b| a.version == b.version) {
        let at = write[0].at;
        let was = now;
        let switched = write.iter().any(|h| press(&h.note) == Press::Switch);
        let mut left = false;
        for h in write {
            match &h.note {
                Note::TableSwitched { to, how, .. } => {
                    steps = table(to)?;
                    if how == SWITCH_HOWS[2] {
                        let before = before_switch.pop().unwrap_or_default();
                        // 換回後沒停著、又不在本週：等按〔開始〕才再做，也是換表引起的。
                        (now, moved_back) =
                            (before.held, before.moved_back || before.held.is_none());
                        // 回到走不下去的地方：那次換表沒有救成。
                        out.rescued_by_you -= u32::from(before.rescued);
                    } else {
                        before_switch.push(Before {
                            held: now,
                            moved_back,
                            rescued: false,
                        });
                        if how == SWITCH_HOWS[1] {
                            (now, left, moved_back) = (None, true, true);
                        }
                    }
                }
                Note::Stopped { step, why, .. } => {
                    let stop = held(why, steps.get(*step));
                    // 換表退回後停在關卡：離開了原本走不下去的地方。
                    (now, left) = (Some(stop), stop != Held::Stuck);
                    // 停在關卡：之後再做是你退回或核准引起的，不是換表。
                    moved_back &= stop == Held::Stuck;
                }
                Note::Entered { step, run, entry } => {
                    (now, left) = (None, true);
                    let after_switch = std::mem::take(&mut moved_back) || switched;
                    let step = steps
                        .get(*step)
                        .ok_or_else(|| format!("歷史第 {} 筆的格子不在步驟表裡", h.seq))?;
                    if !step.ai {
                        continue;
                    }
                    let earlier = last.insert(&step.id, (*entry, *run));
                    let again = match earlier {
                        None => *entry > 1,
                        // 表改了才再做，不是前一次做錯。
                        Some(_) if after_switch => {
                            out.went_on += 1;
                            continue;
                        }
                        Some((n, _)) if n != *entry => true,
                        Some((_, run)) => {
                            let wrong = results
                                .get(&run)
                                .is_some_and(|r| r == "failed" || r == "broken");
                            if !wrong {
                                out.went_on += 1;
                                continue;
                            }
                            true
                        }
                    };
                    let one = Times {
                        again: u32::from(again),
                        all: 1,
                    };
                    add_steps(&mut out.ai, &[(step.name.clone(), one)]);
                }
                Note::Passed { step, .. } => {
                    if steps.get(*step).is_some_and(|s| s.merge) {
                        out.merged.get_or_insert(h.at);
                    }
                }
                Note::StartPressed | Note::Started => {
                    out.started.get_or_insert(h.at);
                }
                Note::Finished => {
                    (now, left) = (None, true);
                    out.finished.get_or_insert(h.at);
                }
                Note::Cancelled => {
                    (now, left) = (None, true);
                    out.cancelled.get_or_insert(h.at);
                }
                Note::Skipped { .. }
                | Note::Approved { .. }
                | Note::Retried { .. }
                | Note::Recovered { .. }
                | Note::Rejected { .. }
                | Note::AutoReturned { .. }
                | Note::FactGiven { .. }
                | Note::WaitsChanged { .. }
                | Note::Halted { .. }
                // 交還：離開了原本停的地方，從寫程式或取回那格接著走。
                | Note::HandedBack { .. } => (now, left) = (None, true),
                _ => {}
            }
        }
        if write[0].actor == By::Program.as_str() {
            continue;
        }
        let has = |f: &dyn Fn(&Note) -> bool| write.iter().any(|h| f(&h.note));
        let unsticks = was == Some(Held::Stuck) && has(&|n| press(n) == Press::Unsticks);
        if !unsticks && !has(&|n| !matches!(press(n), Press::No | Press::Unsticks)) {
            continue;
        }
        // 重新開啟不算；放回的等待跟它同一次寫入，不是另外按的。
        if has(&|n| matches!(n, Note::Reopened { .. })) {
            continue;
        }
        // 編輯器裡的 AI 代按的不算你按；只有代選（`EditorPicked`）而核准的是你，照算你按。
        if has(&|n| matches!(n, Note::ByEditor { .. })) {
            continue;
        }
        out.pressed_at.push(at);
        let web = write[0].actor == By::Web.as_str();
        // 從指令下的，只有這幾種只收你本人（改版那關編輯器裡的 AI 代按的，上面已經跳過）；〔沒做完〕時的退回編輯器裡的 AI 也下得了，歷史寫法一樣，靠停在哪分。
        let only_you = switched
            || has(&|n| matches!(n, Note::Approved { .. }))
            || (was == Some(Held::Gate) && has(&|n| matches!(n, Note::Rejected { .. })));
        // 討論、寫文件的〔回一句〕也停在關卡、也記成退回，不是核准。
        let at_gate = was == Some(Held::Gate)
            && has(&|n| match n {
                Note::Approved { .. } => true,
                Note::Rejected { note, .. } => note != REPLIED,
                _ => false,
            });
        let moves = has(&|n| press(n) == Press::Moves);
        // 停在等你按〔合併〕時按〔開始〕、換步驟表不是同意合併。
        let agrees = at_gate
            || (was == Some(Held::MergePress) && moves)
            || has(&|n| matches!(n, Note::Granted { .. }));
        match (web || only_you, agrees) {
            (false, _) => out.unsure += 1,
            (true, true) => out.gates += 1,
            (true, false) => out.others += 1,
        }
        if was == Some(Held::Stuck) && (moves || unsticks || (switched && left)) {
            if web || only_you {
                out.rescued_by_you += 1;
                // 換回那次的紀錄已經拿掉，最後一個是更早那次換表的，不能標。
                let undone =
                    has(&|n| matches!(n, Note::TableSwitched { how, .. } if how == SWITCH_HOWS[2]));
                if let Some(b) = before_switch.last_mut().filter(|_| switched && !undone) {
                    b.rescued = true;
                }
            } else {
                out.rescued_by_cli += 1;
            }
        }
    }
    // 走完了、合併那格卻沒有「過」（換表時跳過去的）：用走完的時間。
    if steps.iter().any(|s| s.merge) {
        out.merged = out.merged.or(out.finished);
    }
    Ok(out)
}
