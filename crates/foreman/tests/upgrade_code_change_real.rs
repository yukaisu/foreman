//! 正式步驟表改版的補驗（第 3 關留下、第 4 關整關驗收補）：真的 `code-change` 與帶子工作的 `umbrella` 各發布第 2 版，
//! 看停在三種位置的舊工作怎麼接著走。
//!
//! 三件舊工作（第 1 版）：
//! - A（`code-change`）停在核准合併：第 2 版改的寫計畫、審程式兩格都在它身後，預期「照舊做完」。
//! - B（`code-change`）停在核准計畫：寫計畫在身後、審程式在身前，預期「改動橫跨前後」。
//! - C（`umbrella`）停在等子工作：第 2 版改的收尾那格在身前，預期換過去；換過去後收尾由真的 AI 做完。
//!
//! 兩支：
//! 1. `old_jobs_reach_their_steps`（不叫 AI，平常就會跑）：暫存資料檔發布改版用的表、兩張表第 1 版、子工作那張一格關卡的小表
//!    （`fixtures/upgrade-code-change/child-gate.toml`），控制程式停著時由測試直接把三件推到位置：AI 格與程式格都交「過」，
//!    交的資料照正式表要的給齊（寫計畫交完成條件、取回改動交 `changed_lines` 與 `guarded`、審程式交逐條結果）。斷言三件各停在預期那格。
//!    正式表改了格子或交件要求，這支會紅，提醒跟著改。
//! 2. `real_claude_judges_code_change_upgrade`（`#[ignore]`，本機跑）：接上一支的位置，兩張表各發布第 2 版、各開一件改版工作，
//!    起 `foreman run --ai claude`，等兩件改版工作都停在「先看 AI 怎麼判」，讀三件的判斷。硬性條件只有：每件剛好一筆、
//!    AI 自己判；判法是不是預期的照實印出、寫進 `fixtures/upgrade_code_change_real.txt`（記「跑過」，不是「過了」）。
//!    接著停掉控制程式，把 A、B 移到下週（不再叫 AI），核准兩件改版工作，重起；等 C 真的換到第 2 版才核准子工作的關卡，
//!    收尾那格由真的 AI 做完，收尾前斷言 C 的版號是 2。AI 把 C 判成照舊時，C 不會換版，這支照實印出、不算紅。
//!    跑法（第一次在一台機器上跑，先照 tests/claude_real.rs 檔頭確認不會清掉舊對話紀錄）：
//!    `PATH="$HOME/.local/bin:$PATH" FOREMAN_TEST_AI_PATH_PREPEND=<7 天那道擋的資料夾> cargo test --locked -p foreman --test all upgrade_code_change_real:: -- --ignored --nocapture`
//!    約 3～5 次 opus 呼叫（兩件改版工作各判一次，判錯退回會多幾次，加收尾一次）。
//!
//! 邊界：改版用的表（只拿掉看判斷那關的 `when`，每次都停）、`code-change`、`umbrella` 與它們的提示詞都是 repo 裡真的；第 2 版的改動（每份提示詞多一句）與三件舊工作是測試寫的。
//! 保護不到：三件以外的位置（`upgrade_judge_real.rs` 用小表判 7 種）；子工作本身換版（子工作的表沒改）。
#![allow(clippy::unwrap_used, clippy::expect_used)]

mod claude_stage;
mod engine_common;
mod store_common;
mod worker_common;

use foreman::store::read::Reader;
use foreman::store::writer::{Handle, Writer};
use foreman::store::{
    Actor, By, JobId, Move, NewJob, Opening, Publish, Read, Shelf, UpgradeOpening, Words,
};
use foreman_core::criteria::{Check, Judged, Report, Verdict};
use foreman_core::decide::{ChildSpec, Event, Status};
use foreman_core::snapshot::{Snapshot, freeze};
use foreman_core::table::{FileError, Value};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::time::Duration;
use store_common::{move_to, send};

fn repo() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
}

/// 第 2 版每份被改的提示詞多的一句。
const V2_LINE: &str = "\n\n（第 2 版多的一句）交之前再讀一次自己交的東西，確認使用者看得懂。\n";

/// `dir` 底下的表 `toml`，第 2 版時 `changed` 列的提示詞各多一句。
fn frozen(dir: &Path, toml: &str, version: u32, changed: &[&str]) -> Snapshot {
    let text = std::fs::read_to_string(dir.join(toml)).unwrap();
    let read = |path: &str| {
        let mut body = std::fs::read_to_string(dir.join(path)).map_err(|_| FileError::Missing)?;
        if version >= 2 && changed.contains(&path) {
            body.push_str(V2_LINE);
        }
        Ok(body)
    };
    freeze(&text, &read)
        .unwrap_or_else(|e| panic!("{toml} 凍結不了：{e:?}"))
        .0
}

fn code_change(version: u32) -> Snapshot {
    frozen(
        &repo().join("tables"),
        "code-change.toml",
        version,
        &["prompts/plan.md", "prompts/code-review.md"],
    )
}

fn umbrella(version: u32) -> Snapshot {
    frozen(
        &repo().join("examples/tables"),
        "umbrella.toml",
        version,
        &["prompts/wrap-up.md"],
    )
}

fn child_gate() -> Snapshot {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/upgrade-code-change");
    frozen(&dir, "child-gate.toml", 1, &[])
}

/// 改版用的表：repo 裡真的那份，只拿掉看判斷那關的 `when`，每次都停（平常有拿不準才停；這裡要在換之前動手）。
fn upgrade_table() -> Snapshot {
    let dir = repo().join("tables");
    let real = std::fs::read_to_string(dir.join("upgrade.toml")).unwrap();
    let text = real.replace(
        "when = [{ fact = \"stop\", op = \"eq\", value = true }]\n",
        "",
    );
    assert_ne!(text, real, "改版用的表裡找不到看判斷那關的 when");
    let read = |path: &str| std::fs::read_to_string(dir.join(path)).map_err(|_| FileError::Missing);
    freeze(&text, &read)
        .unwrap_or_else(|e| panic!("upgrade.toml 凍結不了：{e:?}"))
        .0
}

/// 三件舊工作停的位置（格子名）。
const A_AT: &str = "approve-merge";
const B_AT: &str = "approve-plan";
const C_AT: &str = "run-children";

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

/// 這件現在在哪一格（格子名）與它的表是第幾版。
fn where_is(db: &Path, job: JobId) -> (String, i64) {
    let r = match Reader::open(db).unwrap().job(job).unwrap() {
        Some(Read::Ok(r)) => r,
        other => panic!("工作 {job} 讀不出來：{other:?}"),
    };
    let step = step_of(&r.row.job.status)
        .and_then(|s| r.table.as_ref().map(|t| t.steps[s].id.clone()))
        .unwrap_or_else(|| format!("{:?}", r.row.job.status));
    let c = rusqlite::Connection::open(db).unwrap();
    let version: i64 = c
        .query_row(
            "SELECT v.version FROM jobs j JOIN table_versions v ON v.fingerprint = j.fingerprint \
             WHERE j.id = ?1",
            [job],
            |row| row.get(0),
        )
        .unwrap();
    (step, version)
}

/// 每格交「過」時帶的東西：寫計畫交完成條件、取回改動交改了幾行、改到哪個檢查設定與 `.github/` 的指紋（空的＝沒改到）、有沒有改到畫面、審程式交逐條結果、拆子工作交清單。
fn passed(step: &str, run: u64) -> Event {
    let mut facts = BTreeMap::new();
    let mut report = Report::default();
    let mut children = None;
    match step {
        "plan" => {
            report.criteria = Some(vec![
                "書單頁右上有〔依出版年〕".to_string(),
                "按了新書在上面".to_string(),
            ]);
        }
        "collect" => {
            facts.insert("changed_lines".to_string(), Value::Int(10));
            facts.insert("guarded".to_string(), Value::Str(String::new()));
            facts.insert("ci_files".to_string(), Value::Str(String::new()));
            facts.insert("ui_changed".to_string(), Value::Bool(false));
        }
        // 幾行都審：A 停在核准合併時審程式在身後、跑過了。
        "code-review" => {
            let met = Check {
                verdict: Verdict::Met,
                evidence: "看過".to_string(),
                by_checks: None,
            };
            report.judged = Some(Judged {
                version: 1,
                checks: vec![met; 2],
            });
        }
        "breakdown" => {
            children = Some(vec![ChildSpec {
                table: "child-gate".to_string(),
                title: "書單頁加上依出版年排".to_string(),
                facts: BTreeMap::new(),
            }]);
        }
        _ => {}
    }
    Event::Passed {
        run,
        facts,
        children,
        report,
    }
}

/// 開一件、關卡就核准、其他交「過」，走到 `stop` 那格停下。
fn walk(h: &Handle, db: &Path, snapshot: &Snapshot, given: &[(&str, Value)], stop: &str) -> JobId {
    let job = h
        .open_job(NewJob {
            stream: None,
            project: "demo".to_string(),
            title: format!("停在 {stop} 的舊工作"),
            snapshot: snapshot.clone(),
            given: given
                .iter()
                .map(|(k, v)| ((*k).to_string(), v.clone()))
                .collect(),
            after: Vec::new(),
            not_before: None,
            moved_from: None,
            by: By::Cli,
            opening: Opening::StartNow,
            brief: foreman::store::Brief {
                risk_why: Some(Words::new("只改書單頁").unwrap()),
                ..Default::default()
            },
        })
        .unwrap();
    for _ in 0..60 {
        let (at, _) = where_is(db, job);
        if at == stop {
            return job;
        }
        let event = match engine_common::status(db, job) {
            Status::WaitingYou { run, .. } => Event::Approve { run },
            Status::Running { run, .. } => passed(&at, run),
            other => panic!("走不到 {stop}：停在 {at}（{other:?}）"),
        };
        send(h, job, event, Actor::Program).unwrap();
    }
    panic!("走不到 {stop}");
}

struct Olds {
    a: JobId,
    b: JobId,
    c: JobId,
}

/// 發布改版用的表、兩張表第 1 版與子工作那張，開好三件推到位置（放掉寫入權，`foreman run` 才拿得到）。
fn set_up(db: &Path) -> Olds {
    let writer = Writer::open(db, foreman::cmd_job::clock()).unwrap();
    let h = writer.handle();
    for (snapshot, why) in [
        (upgrade_table(), "改版用的表"),
        (code_change(1), "第一版"),
        (umbrella(1), "第一版"),
        (child_gate(), "子工作用的小表"),
    ] {
        publish(&h, snapshot, why);
    }
    let given = [
        ("touches_ui", Value::Bool(false)),
        ("risk", Value::Str("medium".to_string())),
    ];
    Olds {
        a: walk(&h, db, &code_change(1), &given, A_AT),
        b: walk(&h, db, &code_change(1), &given, B_AT),
        c: walk(&h, db, &umbrella(1), &[], C_AT),
    }
}

fn publish(h: &Handle, snapshot: Snapshot, why: &str) -> UpgradeOpening {
    h.publish_table(
        Publish {
            snapshot,
            trial: false,
            why: Words::new(why).unwrap(),
        },
        By::Cli,
    )
    .unwrap()
    .upgrade
}

/// 三件各停在預期那格、都還是第 1 版。正式表多了要給的資料或改了格子名，這支會紅。
#[test]
fn old_jobs_reach_their_steps() {
    let dir = worker_common::temp_dir("upgrade-code-change-reach");
    let db = dir.join("foreman.db");
    let olds = set_up(&db);
    assert_eq!(where_is(&db, olds.a), (A_AT.to_string(), 1));
    assert_eq!(where_is(&db, olds.b), (B_AT.to_string(), 1));
    assert_eq!(where_is(&db, olds.c), (C_AT.to_string(), 1));
    // 第 2 版真的改了表：凍結後跟第 1 版不同（只改提示詞也算），發布才會開改版工作。
    assert_ne!(code_change(1), code_change(2));
    assert_ne!(umbrella(1), umbrella(2));
}

// ---- 第 2 支：真的叫 Claude Code ----

fn record_path() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/upgrade_code_change_real.txt")
}

/// 改版工作停在「先看 AI 怎麼判」那關。
fn at_look(db: &Path, up: JobId) -> bool {
    where_is(db, up).0 == "look"
}

fn today() -> String {
    let out = std::process::Command::new("date")
        .arg("+%F")
        .output()
        .unwrap();
    String::from_utf8(out.stdout).unwrap().trim().to_string()
}

#[test]
#[ignore = "叫真的 Claude Code（opus），要這台機器的訂閱登入；跑法見檔頭"]
fn real_claude_judges_code_change_upgrade() {
    claude_stage::claude();
    let stage = claude_stage::Stage::new("upgrade-code-change");
    let db = stage.db.clone();
    let olds = set_up(&db);
    let ups: Vec<JobId> = {
        let writer = Writer::open(&db, foreman::cmd_job::clock()).unwrap();
        let h = writer.handle();
        [
            publish(&h, code_change(2), "寫計畫、審程式兩格的提示詞各多一句"),
            publish(&h, umbrella(2), "收尾那格的提示詞多一句"),
        ]
        .into_iter()
        .map(|u| match u {
            UpgradeOpening::Opened { job, .. } => job,
            other => panic!("發布第 2 版沒開改版工作：{other:?}"),
        })
        .collect()
    };
    let limit = Duration::from_secs(900);
    let run = stage.run();
    claude_stage::wait_within(
        "兩件改版工作都停到先看 AI 怎麼判",
        limit,
        || ups.iter().all(|u| at_look(&db, *u)),
        || {
            ups.iter()
                .map(|u| stage.scene(*u))
                .collect::<Vec<_>>()
                .join("\n")
        },
    );
    let reader = Reader::open(&db).unwrap();
    let names = BTreeMap::from([
        (olds.a, "A 停在核准合併"),
        (olds.b, "B 停在核准計畫"),
        (olds.c, "C 停在等子工作"),
    ]);
    let expect = BTreeMap::from([
        (olds.a, "照舊做完"),
        (olds.b, "改動橫跨前後"),
        (olds.c, "換過去"),
    ]);
    let mut lines = Vec::new();
    let mut c_verdict = None;
    for up in &ups {
        for row in reader.upgrade_items(*up).unwrap() {
            let name = names
                .get(&row.target)
                .copied()
                .unwrap_or("（不認得的工作）");
            assert!(
                row.problem.is_none(),
                "{name} 不是 AI 自己判的：{:?}",
                row.problem
            );
            if row.target == olds.c {
                c_verdict = row.verdict.clone();
            }
            lines.push(format!(
                "{name}：判 {}{}（預期 {}）理由：{}",
                row.verdict.as_deref().unwrap_or("（沒判）"),
                row.back_to
                    .as_deref()
                    .map(|b| format!(" → {b}"))
                    .unwrap_or_default(),
                expect.get(&row.target).copied().unwrap_or("?"),
                row.reason.as_deref().unwrap_or("")
            ));
        }
    }
    for job in [olds.a, olds.b, olds.c] {
        let n = lines.iter().filter(|l| l.starts_with(names[&job])).count();
        assert_eq!(n, 1, "{} 沒有剛好一筆判斷：{lines:#?}", names[&job]);
    }
    for l in &lines {
        println!("{l}");
    }

    // A、B 移到下週（核准後不再叫 AI），核准兩件改版工作，重起。
    run.stop();
    {
        let writer = Writer::open(&db, foreman::cmd_job::clock()).unwrap();
        let h = writer.handle();
        for job in [olds.a, olds.b] {
            move_to(&h, job, Move::To(Shelf::Later), Actor::Program).unwrap();
        }
        for up in &ups {
            let Status::WaitingYou { run, .. } = engine_common::status(&db, *up) else {
                unreachable!("上面等到它停在先看那關")
            };
            send(&h, *up, Event::Approve { run }, Actor::Program).unwrap();
        }
    }
    let run = stage.run();
    let switched = c_verdict.as_deref() == Some("move_on");
    let mut wrap_up = "沒驗成：AI 判 C 照舊，C 沒換到第 2 版".to_string();
    if switched {
        claude_stage::wait_within(
            "C 換到第 2 版",
            limit,
            || where_is(&db, olds.c).1 == 2,
            || stage.scene(olds.c),
        );
        // 子工作是 C 走到等子工作時才開的：等它停在那一關，核准。
        let child = loop_until_child(&stage, &db, olds.c, limit);
        {
            let Status::WaitingYou { run: r, .. } = engine_common::status(&db, child) else {
                unreachable!()
            };
            run.stop();
            let writer = Writer::open(&db, foreman::cmd_job::clock()).unwrap();
            send(
                &writer.handle(),
                child,
                Event::Approve { run: r },
                Actor::Program,
            )
            .unwrap();
        }
        let _run = stage.run();
        claude_stage::wait_within(
            "C 走到收尾",
            limit,
            || where_is(&db, olds.c).0 == "wrap-up" || where_is(&db, olds.c).0 == "Done",
            || stage.scene(olds.c),
        );
        assert_eq!(where_is(&db, olds.c).1, 2, "收尾前 C 要是第 2 版");
        stage.wait_done_within(olds.c, limit);
        wrap_up = "換到第 2 版，收尾由真的 AI 做完".to_string();
    }
    println!("C：{wrap_up}");
    let record = format!(
        "# tests/upgrade_code_change_real.rs 第 2 支真跑後寫的，不要手改（記「跑過」，判法跟預期不同不算紅）。\n日期：{}\n{}\nC 換版後：{wrap_up}\n",
        today(),
        lines.join("\n")
    );
    std::fs::write(record_path(), record).unwrap();
}

/// 等 C 開出子工作、子工作停在它那一關，回子工作的編號。
fn loop_until_child(stage: &claude_stage::Stage, db: &Path, c: JobId, limit: Duration) -> JobId {
    let mut child = None;
    claude_stage::wait_within(
        "子工作停在關卡",
        limit,
        || {
            let c2 = rusqlite::Connection::open(db).unwrap();
            // 查不到列才算還沒開；其他錯（欄位名打錯這類）直接紅，不當成還沒開一直等。
            let id: Option<i64> = match c2.query_row(
                "SELECT id FROM jobs WHERE parent_job = ?1 ORDER BY id LIMIT 1",
                [c],
                |r| r.get(0),
            ) {
                Ok(id) => Some(id),
                Err(rusqlite::Error::QueryReturnedNoRows) => None,
                Err(e) => panic!("查 C 的子工作查不了：{e}"),
            };
            child = id;
            id.is_some_and(|id| matches!(engine_common::status(db, id), Status::WaitingYou { .. }))
        },
        || stage.scene(c),
    );
    child.unwrap()
}
