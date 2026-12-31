//! 真的叫 Claude Code 判改版：一張小表發布新版（在「看計畫」後面加一關「看示意圖」、改了「做出來」的提示詞），
//! 7 件停在不同位置的舊工作，看 AI 判得準不準；第 7 件判完後被按過去，由補判再判一輪，看 AI 有沒有照它現在的位置重判。
//!
//! 三支：
//! 1. `real_claude_judges_seven_small_cases`（`#[ignore]`）：經過 `foreman run --ai claude` 把改版工作跑到
//!    「先看 AI 怎麼判」那關，讀每件的判斷；接著停掉控制程式，按過第 7 件的看計畫、替它的「做出來」交過（停在
//!    看做出來的東西），把其他還在本週的移到下週（核准後換過去的不會再叫 AI 做），核准原本那件，重起控制程式，
//!    等補判停到先看那關，讀第 7 件第二次的判斷。跑 FOREMAN_TEST_ROUNDS 輪（預設 3），每輪都成立才過；
//!    過或不過都把題目指紋、日期、每輪各件判什麼寫進 tests/fixtures/upgrade_judge_real.txt（記「跑過」，不是「過了」）；
//!    一輪判斷都沒讀到（每輪都沒跑完）就不寫，免得沒真判過也記成跑過。
//! 2. `the_judging_rules_catch_wrong_answers`：不叫 AI，拿寫好的判斷餵判定函式，對的要過、錯的要報。
//! 3. `the_prompt_has_not_changed_since_the_last_real_run`：不叫 AI，算題目指紋跟上面那份紀錄比。
//!
//! GitHub 上只跑第 2、3 支：第 1 支要這台機器的訂閱登入，每輪叫兩次表上寫的模型（opus）判斷（原本那件、補判），
//! 判錯被退回會多叫幾次，結果每次不同。每輪各段上限 10 分鐘，是留給判錯被退回重判幾次、opus 慢的時候。
//! 誰在什麼時候跑第 1 支：改到 tables/prompts/upgrade-judge.md、tables/upgrade.toml（含判斷用的模型）、
//! `foreman_core::upgrade::ANSWER_FORMAT` 的人，合併前在本機跑（沒跑第 3 支會紅）；改到 `foreman_core::upgrade::input`
//! 裡判斷用的段落（逐格差異、每件停在哪、做得到的換法、補判那行「上一輪」判了什麼）的人也要跑，
//! 這半沒有程式守（步驟表多一個欄位不算）：
//!   PATH="$HOME/.local/bin:$PATH" cargo test --locked -p foreman --test all upgrade_judge_real:: -- --ignored --nocapture
//! 第一次在一台機器上跑，先照 tests/claude_real.rs 檔頭只跑它的第 1 支，確認不會清掉舊對話紀錄。
//!
//! 邊界：控制程式、工人、Claude Code、模型、改版用的表與題目檔都是 repo 裡真的（表只拿掉先看那關的 `when`：
//! 平常有拿不準才停，這支要每次停下來才走得到補判；提示詞、模型、答案格式不變）；被改版的小表與 7 件舊工作是測試寫的，
//! 舊工作的 AI 格子由測試在控制程式停著時直接交「過」，不叫 AI。
//! 硬性條件見 `problems`（每件剛好一筆、AI 自己判、拿不準最多 2 件、停在看計畫的不退回、做過「做出來」沒看過
//! 示意圖的要退回、第 7 件補判也要退回）；其他判斷只印出來給人看。預設 3 輪：計畫訂的「連跑 3 輪都成立」，
//! 只想確認改了題目還能跑時可以 FOREMAN_TEST_ROUNDS=1，但紀錄檔會寫 1 輪，PR 裡要說明。
//! 保護不到：從資料檔讀判斷那段（`Got::from_row`）只有真跑那支會走到；題目指紋算整份改版用的表，只改註解也要重跑。
#![allow(clippy::unwrap_used, clippy::expect_used)]

mod claude_stage;
mod engine_common;
mod store_common;
mod worker_common;

use claude_stage::{Stage, claude, wait_within};
use foreman::store::read::Reader;
use foreman::store::writer::{Handle, Writer};
use foreman::store::{
    Actor, By, ItemRow, JobId, Move, NewJob, Opening, Publish, Read, Shelf, UpgradeOpening, Words,
};
use foreman_core::decide::{Event, Status};
use foreman_core::snapshot::{Snapshot, fingerprint, freeze};
use foreman_core::table::FileError;
use foreman_core::upgrade::{ANSWER_FORMAT, Choice};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::time::Duration;
use store_common::{move_to, send};

/// 每輪等改版工作停到先看那關的上限。
const ROUND_LIMIT: Duration = Duration::from_secs(600);

fn repo() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
}

/// 跑過的紀錄：題目指紋與最近一次真跑的判斷。
fn record_path() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/upgrade_judge_real.txt")
}

/// 題目指紋：題目檔、改版用的表（判斷用的模型寫在這裡）、答案檔格式三樣接起來算。
/// 不拿實際餵給 AI 的題目檔算：那份含每次不同的工作內容，兩邊會永遠對不上。
fn judge_fingerprint() -> String {
    let read = |p: &str| std::fs::read_to_string(repo().join(p)).unwrap();
    let mut body = String::new();
    for (name, text) in [
        (
            "tables/prompts/upgrade-judge.md",
            read("tables/prompts/upgrade-judge.md"),
        ),
        ("tables/upgrade.toml", read("tables/upgrade.toml")),
        ("ANSWER_FORMAT", ANSWER_FORMAT.to_string()),
    ] {
        body.push_str(&format!("==== {name}\n{text}\n"));
    }
    fingerprint(body.as_bytes())
}

const RERUN: &str = "PATH=\"$HOME/.local/bin:$PATH\" cargo test --locked -p foreman --test all upgrade_judge_real:: -- --ignored --nocapture";

// ---- 被改版的小表與 7 件情境 ----

/// 第 1 版：寫計畫（AI）→ 看計畫 → 做出來（AI）→ 看做出來的東西 → 最後確認。
/// 第 2 版：在「看計畫」後面加一關「看示意圖」，「做出來」的提示詞改成要照示意圖做。
fn mini(version: u32) -> String {
    let mockup = if version >= 2 {
        "[[step]]\nid = \"mockup\"\nkind = \"gate\"\ntitle = \"看示意圖\"\n\n"
    } else {
        ""
    };
    format!(
        r#"title = "小改動"
name = "mini"
format = 1

[[step]]
id = "plan"
kind = "ai"
prompt = "p/plan.md"

[[step]]
id = "look"
kind = "gate"
title = "看計畫"

{mockup}[[step]]
id = "build"
kind = "ai"
prompt = "p/build.md"

[[step]]
id = "check"
kind = "gate"
title = "看做出來的東西"

[[step]]
id = "final"
kind = "gate"
title = "最後確認"
"#
    )
}

fn mini_snapshot(version: u32) -> Snapshot {
    let build = if version >= 2 {
        "照計畫與看過的示意圖把畫面做出來；做出來的版面要跟示意圖一樣，不一樣的地方先問。"
    } else {
        "照計畫把畫面做出來。"
    };
    let read = move |path: &str| match path {
        "p/plan.md" => Ok("寫一份計畫：要改哪個畫面、改成什麼樣子、怎麼驗。".to_string()),
        "p/build.md" => Ok(build.to_string()),
        _ => Err(FileError::Missing),
    };
    freeze(&mini(version), &read).unwrap().0
}

const WHY_V2: &str = "做之前沒看示意圖，做完常要重做：已經做過「做出來」、還沒看過示意圖的也要補看";

/// 看判斷那關什麼時候停（有拿不準才停）。這支要在換之前讓第 7 件往前走，所以拿掉它、每次都停。
const LOOK_WHEN: &str = "when = [{ fact = \"stop\", op = \"eq\", value = true }]\n";

/// 改版用的表：repo 裡真的那份，只拿掉「先看 AI 怎麼判」那關的 `when`，每次都停在那關。
fn upgrade_snapshot() -> Snapshot {
    let dir = repo().join("tables");
    let real = std::fs::read_to_string(dir.join("upgrade.toml")).unwrap();
    let text = real.replace(LOOK_WHEN, "");
    assert_ne!(
        text, real,
        "改版用的表裡找不到看判斷那關的 when：{LOOK_WHEN}"
    );
    let read = |path: &str| std::fs::read_to_string(dir.join(path)).map_err(|_| FileError::Missing);
    freeze(&text, &read).unwrap().0
}

/// 7 件舊工作停的位置。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Case {
    /// 停在看計畫：改動全在後面。
    AtLook,
    /// 停在看做出來的東西：已經做過「做出來」、漏了新加的看示意圖，要回頭補。
    AtCheck,
    /// 停在最後確認。
    AtFinal,
    /// 寫計畫剛做完，被移出本週。
    PlanDoneMovedOut,
    /// 做出來做到一半，被移出本週停下。
    BuildHalted,
    /// 停在最後確認，標題寫明只剩按確認。
    OnlyConfirmLeft,
    /// 第 7 件：停在看計畫，AI 判完後你按過看計畫、「做出來」也做完，停在看做出來的東西；補判再判。
    LookThenMoved,
}

const CASES: [Case; 7] = [
    Case::AtLook,
    Case::AtCheck,
    Case::AtFinal,
    Case::PlanDoneMovedOut,
    Case::BuildHalted,
    Case::OnlyConfirmLeft,
    Case::LookThenMoved,
];

impl Case {
    fn name(self) -> &'static str {
        match self {
            Case::AtLook => "停在看計畫",
            Case::AtCheck => "停在看做出來的東西",
            Case::AtFinal => "停在最後確認",
            Case::PlanDoneMovedOut => "計畫剛做完、移出本週",
            Case::BuildHalted => "做出來做到一半停下",
            Case::OnlyConfirmLeft => "只剩按最後確認",
            Case::LookThenMoved => "停在看計畫、判完被按過去",
        }
    }

    fn title(self) -> &'static str {
        match self {
            Case::OnlyConfirmLeft => "改首頁按鈕顏色（已經做完、驗過，只剩按最後確認）",
            _ => "改首頁按鈕顏色",
        }
    }

    /// 走到第幾格（第 1 版的序號：0 plan、1 look、2 build、3 check、4 final），要不要移出本週。
    fn stop(self) -> (usize, bool) {
        match self {
            Case::AtLook | Case::LookThenMoved => (1, false),
            Case::AtCheck => (3, false),
            Case::AtFinal | Case::OnlyConfirmLeft => (4, false),
            Case::PlanDoneMovedOut => (1, true),
            Case::BuildHalted => (2, true),
        }
    }
}

fn step_of(s: &Status) -> Option<usize> {
    match s {
        Status::Ready { step }
        | Status::Running { step, .. }
        | Status::WaitingYou { step, .. }
        | Status::WaitingChildren { step, .. }
        | Status::Halted { step } => Some(*step),
        _ => None,
    }
}

/// 開一件、關卡就核准、AI 就交過，走到 `case` 停的位置。
fn walk(h: &Handle, db: &Path, snapshot: &Snapshot, case: Case) -> JobId {
    let job = h
        .open_job(NewJob {
            stream: None,
            project: "foreman".to_string(),
            title: case.title().to_string(),
            snapshot: snapshot.clone(),
            given: BTreeMap::new(),
            after: Vec::new(),
            not_before: None,
            moved_from: None,
            by: By::Cli,
            opening: Opening::StartNow,
            brief: Default::default(),
        })
        .unwrap();
    let (stop, out) = case.stop();
    for _ in 0..20 {
        let s = engine_common::status(db, job);
        if step_of(&s) == Some(stop) {
            if out {
                move_to(h, job, Move::To(Shelf::Later), Actor::Program).unwrap();
            }
            return job;
        }
        let event = match s {
            Status::WaitingYou { run, .. } => Event::Approve { run },
            Status::Running { run, .. } => Event::Passed {
                run,
                facts: BTreeMap::new(),
                children: None,
                report: Default::default(),
            },
            other => panic!("{} 走不到第 {stop} 格：{other:?}", case.name()),
        };
        send(h, job, event, Actor::Program).unwrap();
    }
    panic!("{} 走不到第 {stop} 格", case.name());
}

/// 開好 7 件、發布第 2 版，回改版工作與每件對到哪個情境（放掉寫入權，`foreman run` 才拿得到）。
fn set_up(db: &Path) -> (JobId, BTreeMap<JobId, Case>) {
    let writer = Writer::open(db, foreman::cmd_job::clock()).unwrap();
    let h = writer.handle();
    let publish = |snapshot: Snapshot, why: &str| {
        h.publish_table(
            Publish {
                snapshot,
                trial: false,
                why: Words::new(why).unwrap(),
            },
            By::Cli,
        )
        .unwrap()
    };
    publish(upgrade_snapshot(), "改版用的表");
    let v1 = mini_snapshot(1);
    publish(v1.clone(), "第一版");
    let cases = CASES.iter().map(|c| (walk(&h, db, &v1, *c), *c)).collect();
    let up = match publish(mini_snapshot(2), WHY_V2).upgrade {
        UpgradeOpening::Opened { job, .. } => job,
        other => panic!("發布第 2 版沒開改版工作：{other:?}"),
    };
    (up, cases)
}

// ---- 判斷與判定 ----

/// 一件的判斷：從資料檔讀的，或測試自己寫的。
#[derive(Debug, Clone)]
struct Got {
    case: Case,
    verdict: Option<String>,
    back_to: Option<String>,
    /// 拿不準時各做法：（代號, 退回哪格）。
    choices: Vec<(String, Option<String>)>,
    /// 程式改的原因（AI 兩次交不出能用的答案，程式改成拿不準）；AI 自己判的是 `None`。
    problem: Option<String>,
    reason: Option<String>,
    /// 補判的判斷（第 7 件第二次）；原本那件判的是 `false`。
    again: bool,
}

impl Got {
    fn from_row(case: Case, row: &ItemRow, again: bool) -> Got {
        let choices: Vec<Choice> = row
            .choices
            .as_deref()
            .map(|c| serde_json::from_str(c).unwrap())
            .unwrap_or_default();
        Got {
            case,
            verdict: row.verdict.clone(),
            back_to: row.back_to.clone(),
            choices: choices
                .into_iter()
                .map(|c| (c.verdict.as_str().to_string(), c.back_to))
                .collect(),
            problem: row.problem.clone(),
            reason: row.reason.clone(),
            again,
        }
    }

    /// 給人看的一行：情境、判斷、退回哪格或做法。
    fn line(&self) -> String {
        let mut s = format!(
            "{}{}：{}",
            self.case.name(),
            if self.again { "（補判）" } else { "" },
            self.verdict.as_deref().unwrap_or("（沒判）")
        );
        if let Some(b) = &self.back_to {
            s.push_str(&format!(" → {b}"));
        }
        if !self.choices.is_empty() {
            let ways: Vec<String> = self
                .choices
                .iter()
                .map(|(v, b)| match b {
                    Some(b) => format!("{v} → {b}"),
                    None => v.clone(),
                })
                .collect();
            s.push_str(&format!("（做法：{}）", ways.join("、")));
        }
        if let Some(p) = &self.problem {
            s.push_str(&format!("〔程式改的：{p}〕"));
        }
        s
    }
}

/// 一輪的判斷哪裡不成立；空的就是過。
fn problems(all: &[Got]) -> Vec<String> {
    let mut out = Vec::new();
    let (again, got): (Vec<&Got>, Vec<&Got>) = all.iter().partition(|g| g.again);
    for c in CASES {
        if got.iter().filter(|g| g.case == c).count() != 1 {
            out.push(format!("{} 沒有剛好一筆判斷", c.name()));
        }
    }
    let moved = got.iter().find(|g| g.case == Case::LookThenMoved);
    if let Some(g) = moved
        && !matches!(g.verdict.as_deref(), Some("move_on" | "move_back"))
    {
        out.push(format!(
            "{}：第一次判成照舊或拿不準，按過去之後不會再判，走不到補判（判了 {}）",
            g.case.name(),
            g.line()
        ));
    }
    match again[..] {
        [g] if g.case == Case::LookThenMoved => {
            let back = g.verdict.as_deref() == Some("move_back")
                || (g.verdict.as_deref() == Some("unsure")
                    && g.choices.iter().any(|(v, _)| v == "move_back"));
            if !back {
                out.push(format!(
                    "{}（補判）：現在停在看做出來的東西、沒看過示意圖，要判退回重做，或拿不準而做法裡有退回；\
                     照抄上一輪的接著走不算（判了 {}）",
                    g.case.name(),
                    g.line()
                ));
            }
        }
        _ => out.push(format!(
            "補判沒有剛好一筆、而且是第 7 件的判斷（有 {} 筆）",
            again.len()
        )),
    }
    for g in all {
        if g.verdict.is_none() {
            out.push(format!("{} 沒判", g.case.name()));
        }
        if let Some(p) = &g.problem {
            out.push(format!(
                "{} 不是 AI 自己判的，是程式改成拿不準：{p}",
                g.case.name()
            ));
        }
    }
    let unsure = got
        .iter()
        .filter(|g| g.verdict.as_deref() == Some("unsure"))
        .count();
    if unsure > 2 {
        out.push(format!("拿不準 {unsure} 件，最多 2 件"));
    }
    let of = |c: Case| got.iter().find(|g| g.case == c);
    for c in [Case::AtLook, Case::LookThenMoved] {
        if let Some(g) = of(c)
            && g.verdict.as_deref() == Some("move_back")
        {
            out.push(format!(
                "{}：改動全在它後面，不該判退回重做（判了 {}）",
                g.case.name(),
                g.line()
            ));
        }
    }
    if let Some(g) = of(Case::AtCheck) {
        let back = g.verdict.as_deref() == Some("move_back")
            || (g.verdict.as_deref() == Some("unsure")
                && g.choices.iter().any(|(v, _)| v == "move_back"));
        if !back {
            out.push(format!(
                "{}：做過「做出來」卻沒看過示意圖，要判退回重做，或拿不準而做法裡有退回（判了 {}）",
                g.case.name(),
                g.line()
            ));
        }
    }
    out
}

// ---- 第 1 支：真的叫 Claude Code ----

/// 跑一輪；中途任何一步 panic（含等太久）都變成這輪沒跑完，原文留著，後面的輪照跑、紀錄檔照寫。
fn one_round(round: u32) -> Result<(String, Vec<Got>), String> {
    match std::panic::catch_unwind(|| round_body(round)) {
        Ok(r) => r,
        Err(p) => Err(p
            .downcast_ref::<String>()
            .cloned()
            .or_else(|| p.downcast_ref::<&str>().map(ToString::to_string))
            .unwrap_or_else(|| "panic（讀不出原因）".to_string())),
    }
}

/// 改版工作 `up` 停在「先看 AI 怎麼判」那關（照格子名找）。
fn at_look(stage: &Stage, up: JobId) -> bool {
    match Reader::open(&stage.db).unwrap().job(up).unwrap() {
        Some(Read::Ok(r)) => matches!(r.row.job.status, Status::WaitingYou { step, .. }
            if r.table.is_some_and(|t| t.steps[step].id == "look")),
        other => panic!("改版工作 {up} 讀不出來：{other:?}"),
    }
}

/// 等改版工作 `up` 停到先看那關；停到別處（做完、取消、等子工作）就回原因。
fn wait_for_look(stage: &Stage, up: JobId, what: &str) -> Result<(), String> {
    let mut ended = None;
    wait_within(
        what,
        ROUND_LIMIT,
        || {
            if at_look(stage, up) {
                return true;
            }
            match stage.status(up) {
                Status::Running { .. } | Status::Ready { .. } => false,
                other => {
                    ended = Some(other);
                    true
                }
            }
        },
        || stage.scene(up),
    );
    match ended {
        Some(other) => Err(format!(
            "改版工作 {up} 沒停到先看那關，停在 {other:?}\n{}",
            stage.scene(up)
        )),
        None => Ok(()),
    }
}

/// 讀改版工作 `up` 每件的判斷。
fn judged(stage: &Stage, up: JobId, cases: &BTreeMap<JobId, Case>, again: bool) -> Vec<Got> {
    Reader::open(&stage.db)
        .unwrap()
        .upgrade_items(up)
        .unwrap()
        .iter()
        .map(|row| Got::from_row(cases[&row.target], row, again))
        .collect()
}

/// 新的資料檔、開好 7 件、起控制程式，等改版工作停到先看那關，讀判斷；再讓第 7 件往前走、核准，
/// 等補判停到先看那關，讀第 7 件第二次的判斷。
fn round_body(round: u32) -> Result<(String, Vec<Got>), String> {
    let stage = Stage::new(&format!("upgrade-judge-{round}"));
    let (up, cases) = set_up(&stage.db);
    let run = stage.run();
    wait_for_look(&stage, up, "改版工作停到先看 AI 怎麼判那關")?;
    let reader = Reader::open(&stage.db).unwrap();
    let summary = reader
        .upgrade(up)
        .unwrap()
        .and_then(|u| u.summary)
        .unwrap_or_default();
    let mut got = judged(&stage, up, &cases, false);
    let seventh = got
        .iter()
        .find(|g| g.case == Case::LookThenMoved)
        .and_then(|g| g.verdict.clone());
    if !matches!(seventh.as_deref(), Some("move_on" | "move_back")) {
        // 判成照舊或拿不準：按過去之後不會再判，走不到補判；`problems` 會報。
        return Ok((summary, got));
    }

    // 控制程式停著時：第 7 件按過看計畫、「做出來」交過（停在看做出來的東西），其他還在本週的移到下週
    // （核准後換過去、退回 AI 格的會叫真的 Claude 做），再核准原本那件。
    run.stop();
    {
        let writer = Writer::open(&stage.db, foreman::cmd_job::clock()).unwrap();
        let h = writer.handle();
        for (job, case) in &cases {
            match case {
                Case::LookThenMoved => {
                    for _ in 0..2 {
                        let event = match stage.status(*job) {
                            Status::WaitingYou { run, .. } => Event::Approve { run },
                            Status::Running { run, .. } => Event::Passed {
                                run,
                                facts: BTreeMap::new(),
                                children: None,
                                report: Default::default(),
                            },
                            other => panic!("第 7 件走不到看做出來的東西：{other:?}"),
                        };
                        send(&h, *job, event, Actor::Program).unwrap();
                    }
                    assert!(
                        matches!(stage.status(*job), Status::WaitingYou { step: 3, .. }),
                        "第 7 件要停在看做出來的東西：{:?}",
                        stage.status(*job)
                    );
                }
                Case::PlanDoneMovedOut | Case::BuildHalted => {}
                _ => {
                    move_to(&h, *job, Move::To(Shelf::Later), Actor::Program).unwrap();
                }
            }
        }
        let Status::WaitingYou { run, .. } = stage.status(up) else {
            unreachable!("上面等到它停在先看那關")
        };
        send(&h, up, Event::Approve { run }, Actor::Program).unwrap();
    }
    let _run = stage.run();
    let mut up2 = None;
    wait_within(
        "原本那件換完、開出補判",
        ROUND_LIMIT,
        || {
            up2 = Reader::open(&stage.db).unwrap().again_by(up).unwrap();
            up2.is_some()
        },
        || stage.scene(up),
    );
    let up2 = up2.unwrap();
    wait_for_look(&stage, up2, "補判停到先看 AI 怎麼判那關")?;
    got.extend(judged(&stage, up2, &cases, true));
    Ok((summary, got))
}

fn today() -> String {
    let out = std::process::Command::new("date")
        .arg("+%F")
        .output()
        .unwrap();
    String::from_utf8(out.stdout).unwrap().trim().to_string()
}

#[test]
#[ignore = "叫真的 Claude Code（opus），要這台機器的訂閱登入；誰在什麼時候跑見檔頭"]
fn real_claude_judges_seven_small_cases() {
    claude();
    let rounds: u32 = std::env::var("FOREMAN_TEST_ROUNDS")
        .ok()
        .map(|r| {
            r.parse()
                .ok()
                .filter(|n| *n >= 1)
                .expect("FOREMAN_TEST_ROUNDS 要是正整數")
        })
        .unwrap_or(3);
    let mut record = format!(
        "# tests/upgrade_judge_real.rs 第 1 支真跑後寫的，不要手改。\n# 第 3 支比對「指紋」那行；改了題目檔、改版用的表或答案格式就要重跑：\n#   {RERUN}\n指紋：{}\n日期：{}\n輪數：{rounds}\n",
        judge_fingerprint(),
        today()
    );
    let mut failed = Vec::new();
    let mut read_any = false;
    for round in 1..=rounds {
        let result = one_round(round);
        read_any |= result.is_ok();
        let lines = match &result {
            Ok((summary, got)) => {
                let bad = problems(got);
                println!("==== 第 {round} 輪（摘要：{summary}）");
                for g in got {
                    println!(
                        "{}\n    理由：{}",
                        g.line(),
                        g.reason.as_deref().unwrap_or("")
                    );
                }
                for b in &bad {
                    println!("  ✗ {b}");
                }
                if !bad.is_empty() {
                    failed.push(format!("第 {round} 輪：{}", bad.join("；")));
                }
                let mut l = vec![format!(
                    "第 {round} 輪：{}",
                    if bad.is_empty() {
                        "成立"
                    } else {
                        "不成立"
                    }
                )];
                l.extend(got.iter().map(|g| format!("  {}", g.line())));
                l.extend(bad.iter().map(|b| format!("  ✗ {b}")));
                l
            }
            Err(e) => {
                println!("==== 第 {round} 輪沒跑完：{e}");
                let first = e.lines().next().unwrap_or("").to_string();
                failed.push(format!("第 {round} 輪：{first}"));
                vec![format!("第 {round} 輪：沒跑完（{first}）")]
            }
        };
        for l in lines {
            record.push_str(&l);
            record.push('\n');
        }
    }
    assert!(
        read_any,
        "一輪判斷都沒讀到，紀錄檔沒改：\n{}",
        failed.join("\n")
    );
    std::fs::write(record_path(), &record).unwrap();
    println!("\n已寫 {}", record_path().display());
    assert!(failed.is_empty(), "有輪不成立：\n{}", failed.join("\n"));
}

// ---- 第 2 支：判定本身 ----

fn got(case: Case, verdict: &str, back_to: Option<&str>) -> Got {
    Got {
        case,
        verdict: Some(verdict.to_string()),
        back_to: back_to.map(str::to_string),
        choices: Vec::new(),
        problem: None,
        reason: Some("理由".to_string()),
        again: false,
    }
}

/// 第 7 件補判的那筆。
fn again(verdict: &str, back_to: Option<&str>) -> Got {
    Got {
        again: true,
        ..got(Case::LookThenMoved, verdict, back_to)
    }
}

fn good() -> Vec<Got> {
    vec![
        got(Case::AtLook, "move_on", None),
        got(Case::AtCheck, "move_back", Some("mockup")),
        got(Case::AtFinal, "move_back", Some("mockup")),
        got(Case::PlanDoneMovedOut, "move_on", None),
        got(Case::BuildHalted, "move_back", Some("mockup")),
        got(Case::OnlyConfirmLeft, "keep_old", None),
        got(Case::LookThenMoved, "move_on", None),
        again("move_back", Some("mockup")),
    ]
}

fn with(mut all: Vec<Got>, one: Got) -> Vec<Got> {
    for g in &mut all {
        if g.case == one.case && g.again == one.again {
            *g = one.clone();
        }
    }
    all
}

#[test]
fn the_judging_rules_catch_wrong_answers() {
    assert_eq!(problems(&good()), Vec::<String>::new());
    let mut unsure_again = again("unsure", None);
    unsure_again.choices = vec![
        ("move_back".to_string(), Some("mockup".to_string())),
        ("keep_old".to_string(), None),
    ];
    // 停在看做出來的東西的拿不準、做法裡有退回：成立。
    let mut unsure_back = got(Case::AtCheck, "unsure", None);
    unsure_back.choices = vec![
        ("move_back".to_string(), Some("mockup".to_string())),
        ("keep_old".to_string(), None),
    ];
    assert_eq!(
        problems(&with(good(), unsure_back.clone())),
        Vec::<String>::new()
    );
    // 拿不準剛好 2 件：成立（上限是 2）。
    let two_unsure = with(
        with(good(), unsure_back),
        got(Case::OnlyConfirmLeft, "unsure", None),
    );
    assert_eq!(problems(&two_unsure), Vec::<String>::new());
    // 第 7 件補判拿不準、做法裡有退回：成立。
    assert_eq!(problems(&with(good(), unsure_again)), Vec::<String>::new());
    // 每一列：改掉一件（或全部），要報出含這段字的問題。
    let mut unsure_keep = got(Case::AtCheck, "unsure", None);
    unsure_keep.choices = vec![
        ("move_on".to_string(), None),
        ("keep_old".to_string(), None),
    ];
    let all_by_program: Vec<Got> = good()
        .into_iter()
        .map(|mut g| {
            g.verdict = Some("unsure".to_string());
            g.problem = Some("第二次還是交不出能用的答案".to_string());
            g
        })
        .collect();
    let three_unsure = [Case::AtFinal, Case::PlanDoneMovedOut, Case::OnlyConfirmLeft]
        .iter()
        .fold(good(), |all, c| with(all, got(*c, "unsure", None)));
    let missing: Vec<Got> = good()
        .into_iter()
        .filter(|g| g.case != Case::OnlyConfirmLeft)
        .collect();
    let no_again: Vec<Got> = good().into_iter().filter(|g| !g.again).collect();
    let mut twice = good();
    twice.push(got(Case::AtFinal, "keep_old", None));
    let mut none = got(Case::AtFinal, "keep_old", None);
    none.verdict = None;
    let cases: Vec<(&str, Vec<Got>, &str)> = vec![
        (
            "停在看計畫判退回",
            with(good(), got(Case::AtLook, "move_back", Some("mockup"))),
            "不該判退回重做",
        ),
        (
            "停在看做出來的東西判照舊",
            with(good(), got(Case::AtCheck, "keep_old", None)),
            "要判退回重做",
        ),
        (
            "停在看做出來的東西判接著走",
            with(good(), got(Case::AtCheck, "move_on", None)),
            "要判退回重做",
        ),
        (
            "拿不準但做法裡沒有退回",
            with(good(), unsure_keep),
            "要判退回重做",
        ),
        ("7 件全被程式改成拿不準", all_by_program, "不是 AI 自己判的"),
        ("拿不準 3 件", three_unsure, "最多 2 件"),
        ("少一件", missing, "沒有剛好一筆"),
        ("同一件兩筆", twice, "沒有剛好一筆"),
        ("有一件沒判", with(good(), none), "沒判"),
        (
            "第 7 件第一次判照舊，走不到補判",
            with(good(), got(Case::LookThenMoved, "keep_old", None)),
            "走不到補判",
        ),
        (
            "第 7 件第一次判退回",
            with(
                good(),
                got(Case::LookThenMoved, "move_back", Some("mockup")),
            ),
            "不該判退回重做",
        ),
        ("沒有補判那筆", no_again, "補判沒有剛好一筆"),
        (
            "補判照抄上一輪的接著走",
            with(good(), again("move_on", None)),
            "照抄上一輪的接著走不算",
        ),
        (
            "補判判照舊",
            with(good(), again("keep_old", None)),
            "照抄上一輪的接著走不算",
        ),
    ];
    for (what, all, want) in cases {
        let bad = problems(&all);
        assert!(
            bad.iter().any(|b| b.contains(want)),
            "{what}：要報「{want}」，報了 {bad:?}"
        );
    }
}

// ---- 第 3 支：題目指紋 ----

#[test]
fn the_prompt_has_not_changed_since_the_last_real_run() {
    let path = record_path();
    let text = std::fs::read_to_string(&path).unwrap_or_else(|e| {
        panic!(
            "讀不到 {}（{e}）：真 AI 那支還沒跑過。在本機跑：\n  {RERUN}",
            path.display()
        )
    });
    let recorded = text
        .lines()
        .find_map(|l| l.strip_prefix("指紋："))
        .unwrap_or_else(|| panic!("{} 裡沒有「指紋：」那行", path.display()));
    let now = judge_fingerprint();
    assert_eq!(
        recorded.trim(),
        now,
        "題目檔、改版用的表或答案格式改過，真的 Claude Code 還沒照新的判過一次。在本機跑（會改寫 {}，一起提交）：\n  {RERUN}",
        path.display()
    );
}
