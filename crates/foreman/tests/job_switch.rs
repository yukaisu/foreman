//! 舊工作換到步驟表另一版（`job switch`）與換回（`job switch-back`）的寫入端。
//!
//! 邊界：直接對寫入的執行緒送（`Handle`），在暫存資料夾開真的資料檔；要走程式格子、開子工作的那幾支起真的巡查
//! （`Engine`，同一個行程、AI 格子沒人做、對外動作寫暫存的流水帳）。指令那一支起編好的執行檔，
//! 用 repo 裡的 `examples/tables/demo-gates.toml` 與它的下一版 `next-mockup/demo-gates.toml`（README 示範的同一串）。
//! 1. 換過去：照新版接著走、退回重做各一支，狀態的格子序號照名字搬、指紋換成新版、記一筆換版紀錄與一筆歷史。
//! 2. 做不到的換法：修改次數不對、沒登記的版號、同一版、退到後面、新版沒有那格、AI 在跑、已經結束、
//!    等子工作時要退回、巡查還沒開完子工作、會再做一次做過的對外動作，每種都不收、資料檔每張表每一列都不變。
//!    拿掉 `apply.rs` `switch_table` 裡呼叫 `switch::plan` 那段，這支紅。
//! 3. 換回：還沒動過的原樣還原（狀態、指紋、從何時開始等你、每次執行的格子序號、子工作的 `parent_step`），
//!    連按兩次第二次不收；換過去之後按過核准、退回 AI 格後巡查還沒領、退回開子工作那格子工作開出來了，都不收、資料檔不變。
//!    拿掉 `switch_back` 查每次執行（`runs`）那一句，「退回 AI 格後馬上換回」那段紅（進 AI 格那次寫入就開了一列執行）。
//! 4. 舊版才有的格子讓開：舊版 draft 與新版 sketch 同序號，draft 做到一半被停掉後換過去，那一列改成 10000 加原序號，
//!    換回改回；sketch 開的那次前面沒有同序號、同一次進格的上一筆（拿掉 `renumber` 換過去讓開那段，這支紅）。
//! 5. 等子工作的大工作照新版接著走：子工作的 `parent_step` 改成新序號；換回後每次執行與子工作的序號原樣改回
//!    （拿掉 `switch_back` 改回那兩段，這支紅），再換一次，子工作做完後大工作照新版往下。
//! 6. `table diff` 每件工作那一行：停的那格改了或拿掉、走過的改了、會跳過、會再走一次、不行的原因，加上發布前開的那幾件。
//! 7. 指令：README 那串（`table diff`、`job switch`、`job show` 的歷史、`job switch-back`、不收時的說明與結束碼）。
//!
//! 保護不到：換法規則本身逐條（`foreman-core/tests/switch_rules.rs`）；控制程式開著時走通道
//! （`cli_job_inbox.rs` 的「switch_commands」那支）；被停掉的 AI 格換版後再開始，派工單照樣說上次被中斷、
//! 同一次進格不加一（`watch_tick.rs` 第 51 列）；40 件一起換的情境（`switch_forty.rs`）。
#![allow(clippy::unwrap_used, clippy::expect_used)]

mod engine_common;
mod store_common;

use engine_common::{at, log_path, status, tables_dir};
use foreman::engine::outside::AppendLog;
use foreman::engine::{Engine, NoHand};
use foreman::store::read::Reader;
use foreman::store::writer::{Handle, Writer};
use foreman::store::{
    Actor, Applied, By, JobId, JobRow, Move, NewJob, Opening, Publish, Read, Shelf, StoreError,
    SwitchAct, SwitchBack, SwitchHow, Words,
};
use foreman_core::criteria::Report;
use foreman_core::decide::{Event, Feedback, Note, Status, Why};
use foreman_core::snapshot::Snapshot;
use foreman_core::switch::SwitchProblem;
use rusqlite::Connection;
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::process::Command;
use store_common::{bring_in_and_start, clock, dump, move_to, send, temp_dir};

const P: Actor = Actor::Program;

/// 三個關卡，最後一關退回第一關。
const G1: &str = r#"title = "三關"
name = "g"
format = 1

[[step]]
id = "look"
kind = "gate"
title = "先看一下"

[[step]]
id = "check"
kind = "gate"
title = "多看一次"

[[step]]
id = "final"
kind = "gate"
title = "最後確認"
reject_to = "look"
"#;

/// G1 的下一版：look 後面插一關 mockup。
const G2: &str = r#"title = "三關"
name = "g"
format = 1

[[step]]
id = "look"
kind = "gate"
title = "先看一下"

[[step]]
id = "mockup"
kind = "gate"
title = "看示意圖"

[[step]]
id = "check"
kind = "gate"
title = "多看一次"

[[step]]
id = "final"
kind = "gate"
title = "最後確認"
reject_to = "look"
"#;

/// AI 寫 → 關卡（退回 AI）。
const A1: &str = r#"title = "AI 加關卡"
name = "a"
format = 1

[[step]]
id = "x"
kind = "ai"
prompt = "p/a.md"

[[step]]
id = "ok"
kind = "gate"
title = "核准"
reject_to = "x"
"#;

/// A1 的下一版：最前面插一關，AI 那格從第 0 格變第 1 格。
const A2: &str = r#"title = "AI 加關卡"
name = "a"
format = 1

[[step]]
id = "pre"
kind = "gate"
title = "先看需求"

[[step]]
id = "x"
kind = "ai"
prompt = "p/a.md"

[[step]]
id = "ok"
kind = "gate"
title = "核准"
reject_to = "x"
"#;

/// AI 夾在兩個關卡中間：a（關卡）→ draft（AI）→ c（關卡）。
const D1: &str = r#"title = "同位置換一格 AI"
name = "d"
format = 1

[[step]]
id = "a"
kind = "gate"
title = "先看需求"

[[step]]
id = "draft"
kind = "ai"
prompt = "p/a.md"

[[step]]
id = "c"
kind = "gate"
title = "核准"
"#;

/// D1 的下一版：draft 拿掉、同位置換成 sketch（程式裡都是序號 1）。
const D2: &str = r#"title = "同位置換一格 AI"
name = "d"
format = 1

[[step]]
id = "a"
kind = "gate"
title = "先看需求"

[[step]]
id = "sketch"
kind = "ai"
prompt = "p/a.md"

[[step]]
id = "c"
kind = "gate"
title = "核准"
"#;

/// 假對外動作 → 關卡。
const E1: &str = r#"title = "對外"
name = "e"
format = 1

[[step]]
id = "ext"
kind = "program"
action = "fake-external"

[[step]]
id = "ok"
kind = "gate"
title = "核准"
"#;

/// E1 的下一版：關卡挪到前面，做過的對外動作被排到它後面。
const E2: &str = r#"title = "對外"
name = "e"
format = 1

[[step]]
id = "ok"
kind = "gate"
title = "核准"

[[step]]
id = "ext"
kind = "program"
action = "fake-external"
"#;

/// 交子工作清單 → 開子工作 → 收尾關卡。
const K1: &str = r#"title = "大工作"
name = "k"
format = 1

[[step]]
id = "list"
kind = "program"
action = "fake-facts"
script = "kids.json"

[[step]]
id = "kids"
kind = "children"
from = "list"

[[step]]
id = "end"
kind = "gate"
title = "收尾"
"#;

/// K1 的下一版：最前面插一關、子工作後面再插一關，開子工作那格從第 1 格變第 2 格。
const K2: &str = r#"title = "大工作"
name = "k"
format = 1

[[step]]
id = "pre"
kind = "gate"
title = "先看需求"

[[step]]
id = "list"
kind = "program"
action = "fake-facts"
script = "kids.json"

[[step]]
id = "kids"
kind = "children"
from = "list"

[[step]]
id = "after-kids"
kind = "gate"
title = "子工作看一遍"

[[step]]
id = "end"
kind = "gate"
title = "收尾"
"#;

const KIDS_JSON: &str = r#"{"children":[{"table":"kid","title":"子一","facts":{}},{"table":"kid","title":"子二","facts":{}}]}"#;

fn snap(table: &str) -> Snapshot {
    store_common::snapshot_with_kids(table, KIDS_JSON)
}

fn words(s: &str) -> Words {
    Words::new(s).unwrap()
}

type TestEngine = Engine<Handle, NoHand, AppendLog>;

/// 一筆換版紀錄：（how, back_to, why, actor, seen_before, seen_after, 被換回了沒）。
type SwitchLine = (String, Option<String>, String, String, i64, i64, bool);

struct Rig {
    db: PathBuf,
    _writer: Writer,
    h: Handle,
}

fn rig(name: &str) -> Rig {
    let db = temp_dir(&format!("switch-{name}")).join("foreman.db");
    let dir = tables_dir(&db);
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("kid.toml"), store_common::KID).unwrap();
    let writer = Writer::open(&db, clock()).unwrap();
    let h = writer.handle();
    Rig {
        db,
        _writer: writer,
        h,
    }
}

impl Rig {
    /// 發布成現行版，回第幾版。
    fn publish(&self, table: &str) -> i64 {
        let p = Publish {
            snapshot: snap(table),
            trial: false,
            why: words("測試"),
        };
        self.h.publish_table(p, By::Cli).unwrap().version
    }

    /// 開一件、直接在本週開始走。
    fn open(&self, table: &str) -> JobId {
        self.h
            .open_job(NewJob {
                stream: None,
                project: "foreman".to_string(),
                title: "試".to_string(),
                snapshot: snap(table),
                given: BTreeMap::new(),
                after: Vec::new(),
                not_before: None,
                moved_from: None,
                by: By::Program,
                opening: Opening::StartNow,
                brief: Default::default(),
            })
            .unwrap()
    }

    fn row(&self, job: JobId) -> JobRow {
        match Reader::open(&self.db).unwrap().job(job).unwrap().unwrap() {
            Read::Ok(r) => r.row,
            Read::Unreadable(u) => panic!("工作 {job} 讀不出來：{}", u.error),
        }
    }

    /// 在停著的關卡（或子工作被取消）上核准。
    fn approve(&self, job: JobId) {
        let Status::WaitingYou { run, .. } = status(&self.db, job) else {
            panic!("工作 {job} 沒停著等你：{:?}", status(&self.db, job));
        };
        send(&self.h, job, Event::Approve { run }, P).unwrap();
    }

    /// 用現在的修改次數換。
    fn switch(&self, job: JobId, to: i64, how: SwitchHow) -> Result<Applied, StoreError> {
        let seen = self.row(job).version;
        self.switch_seen(job, seen, to, how)
    }

    fn switch_seen(
        &self,
        job: JobId,
        seen: i64,
        to: i64,
        how: SwitchHow,
    ) -> Result<Applied, StoreError> {
        self.h.switch_table(SwitchAct {
            job,
            to,
            how,
            why: words("換版的原因"),
            seen,
            by: By::Cli,
        })
    }

    fn back(&self, job: JobId) -> Result<Applied, StoreError> {
        let seen = self.row(job).version;
        self.h.switch_back(SwitchBack {
            job,
            why: words("換錯了"),
            seen,
            by: By::Cli,
        })
    }

    fn engine(&self) -> TestEngine {
        // 一輪處理要做的事不設上限：這支測的是改版換法的寫入與指令、不是一輪上限；上限與輪流起頭由 engine_claim 第 9～11 列專門測。
        // 設了上限的話機器忙時一輪做不完、留到下一輪，「巡固定幾輪就要全部到位」的列會偶爾紅（2026-12-15 switch_forty 實測）。
        Engine::new(
            self.h.clone(),
            Reader::open(&self.db).unwrap(),
            NoHand,
            AppendLog::new(log_path(&self.db)),
            tables_dir(&self.db),
        )
        .with_claim_budget(std::time::Duration::MAX)
    }

    /// 巡 `n` 輪。
    fn ticks(&self, e: &mut TestEngine, n: i64) {
        for i in 0..n {
            e.tick(at(i)).unwrap();
        }
    }

    /// 這件工作的每筆換版紀錄：（how, back_to, why, actor, seen_before, seen_after, undone_by 有沒有）。
    fn switches(&self, job: JobId) -> Vec<SwitchLine> {
        Connection::open(&self.db)
            .unwrap()
            .prepare(
                "SELECT how, back_to, why, actor, seen_before, seen_after, undone_by IS NOT NULL \
                 FROM job_switches WHERE job_id = ?1 ORDER BY id",
            )
            .unwrap()
            .query_map([job], |r| {
                Ok((
                    r.get(0)?,
                    r.get(1)?,
                    r.get(2)?,
                    r.get(3)?,
                    r.get(4)?,
                    r.get(5)?,
                    r.get(6)?,
                ))
            })
            .unwrap()
            .collect::<Result<_, _>>()
            .unwrap()
    }

    /// 歷史裡最後一筆換版。
    fn last_switch_note(&self, job: JobId) -> Note {
        Reader::open(&self.db)
            .unwrap()
            .history(job)
            .unwrap()
            .into_iter()
            .rev()
            .find_map(|h| match h.note {
                n @ Note::TableSwitched { .. } => Some(n),
                _ => None,
            })
            .expect("歷史裡沒有換版")
    }

    /// 這件工作那一列換版要原樣還原的欄位與每次執行的格子序號，加上它開的子工作的 `parent_step`。
    fn snapshot_of_job(&self, job: JobId) -> String {
        let conn = Connection::open(&self.db).unwrap();
        let one: (String, String, Option<i64>) = conn
            .query_row(
                "SELECT state, fingerprint, waiting_since FROM jobs WHERE id = ?1",
                [job],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
            )
            .unwrap();
        let runs: Vec<(i64, i64)> = conn
            .prepare("SELECT run, step FROM runs WHERE job_id = ?1 ORDER BY run")
            .unwrap()
            .query_map([job], |r| Ok((r.get(0)?, r.get(1)?)))
            .unwrap()
            .collect::<Result<_, _>>()
            .unwrap();
        let kids: Vec<(i64, Option<i64>)> = conn
            .prepare("SELECT id, parent_step FROM jobs WHERE parent_job = ?1 ORDER BY id")
            .unwrap()
            .query_map([job], |r| Ok((r.get(0)?, r.get(1)?)))
            .unwrap()
            .collect::<Result<_, _>>()
            .unwrap();
        format!("{one:?}\n{runs:?}\n{kids:?}")
    }

    fn fingerprint(&self, table: &str) -> String {
        snap(table).fingerprint.clone()
    }
}

fn back_to(step: &str) -> SwitchHow {
    SwitchHow::MoveBack {
        to: step.to_string(),
    }
}

fn gate_at(step: usize) -> impl Fn(&Status) -> bool {
    move |s| matches!(s, Status::WaitingYou { step: at, why: Why::Gate, .. } if *at == step)
}

#[test]
fn moving_on_renumbers_by_name_and_records_the_switch() {
    let r = rig("move-on");
    r.publish(G1);
    let job = r.open(G1);
    r.approve(job); // 停在 check（第 1 格）
    let before = r.row(job);
    assert_eq!(r.publish(G2), 2);

    let a = r.switch(job, 2, SwitchHow::MoveOn).unwrap();
    // check 在新版是第 2 格；做過幾次照名字搬（look 0→0、check 1→2）。
    assert!(gate_at(2)(&a.job.status), "{:?}", a.job.status);
    assert_eq!(a.job.entries, BTreeMap::from([(0, 1), (2, 1)]));
    let row = r.row(job);
    assert_eq!(row.version, before.version + 1);
    assert_eq!(row.fingerprint, r.fingerprint(G2));
    assert_eq!(
        row.waiting_since, before.waiting_since,
        "照新版接著走，從何時開始等你不動"
    );
    assert_eq!(
        r.switches(job),
        vec![(
            "move_on".to_string(),
            None,
            "換版的原因".to_string(),
            "cli".to_string(),
            before.version,
            row.version,
            false
        )]
    );
    assert_eq!(
        r.last_switch_note(job),
        Note::TableSwitched {
            from: r.fingerprint(G1),
            to: r.fingerprint(G2),
            how: "move_on".to_string(),
            step: None,
            why: "換版的原因".to_string(),
        }
    );
    // 照新版往下：check → final → 做完，mockup 排在它前面、不會再走。
    r.approve(job);
    assert!(gate_at(3)(&status(&r.db, job)));
    r.approve(job);
    assert_eq!(status(&r.db, job), Status::Done);
}

#[test]
fn moving_back_stops_at_the_gate_with_the_reason_and_resets_go_backs() {
    let r = rig("move-back");
    r.publish(G1);
    let job = r.open(G1);
    r.approve(job);
    r.approve(job); // 停在 final（第 2 格）
    r.publish(G2);

    let a = r.switch(job, 2, back_to("mockup")).unwrap();
    assert!(
        gate_at(1)(&a.job.status),
        "退回關卡停在那關：{:?}",
        a.job.status
    );
    // 退回原因掛在停的那格（final 新序號 3），走過 final 才丟。
    assert_eq!(
        a.job.feedback,
        vec![Feedback {
            from: 3,
            reason: "換版的原因".to_string(),
            by_you: true
        }]
    );
    let sw = r.switches(job);
    assert_eq!(
        (sw[0].0.as_str(), sw[0].1.as_deref()),
        ("move_back", Some("mockup"))
    );
    assert!(matches!(
        r.last_switch_note(job),
        Note::TableSwitched { step: Some(1), .. }
    ));
    // 退回的跟關卡退回一樣連走：從何時開始等你換成換版那一刻（不是原本的）。
    for _ in 0..3 {
        r.approve(job);
    }
    assert_eq!(status(&r.db, job), Status::Done);
}

/// 試一個換法，一定不收、資料檔一列都不變；回錯誤。
fn refused(r: &Rig, job: JobId, seen: Option<i64>, to: i64, how: SwitchHow) -> StoreError {
    let before = dump(&r.db);
    let seen = seen.unwrap_or_else(|| r.row(job).version);
    let e = r
        .switch_seen(job, seen, to, how.clone())
        .expect_err(&format!("工作 {job} 用 {how:?} 換到第 {to} 版應該不收"));
    assert_eq!(dump(&r.db), before, "不收的換版寫了東西：{e}");
    e
}

/// 不收的原因；比的是 `SwitchProblem` 自己印的句子，句子只在 `switch.rs` 寫一份。
fn problems(e: &StoreError) -> Vec<String> {
    match e {
        StoreError::SwitchRefused { problems, .. } => problems.clone(),
        other => panic!("應該是換法做不到，拿到 {other:?}"),
    }
}

fn says(p: SwitchProblem) -> Vec<String> {
    vec![p.to_string()]
}

fn redo_ext() -> SwitchProblem {
    SwitchProblem::RedoOutside {
        step: "ext".to_string(),
        action: "fake-external".to_string(),
    }
}

#[test]
fn switches_that_cannot_happen_write_nothing() {
    let r = rig("refused");
    r.publish(G1);
    let at_look = r.open(G1);
    let done = r.open(G1);
    for _ in 0..3 {
        r.approve(done);
    }
    r.publish(G2);

    // 修改次數不對。
    let e = refused(&r, at_look, Some(99), 2, SwitchHow::MoveOn);
    assert!(matches!(e, StoreError::Stale { seen: 99, .. }), "{e:?}");
    // 沒登記的版號。
    let e = refused(&r, at_look, None, 9, SwitchHow::MoveOn);
    assert!(
        matches!(e, StoreError::NoSuchVersion { version: 9, .. }),
        "{e:?}"
    );
    // 就是現在這版。
    let e = refused(&r, at_look, None, 1, SwitchHow::MoveOn);
    assert_eq!(problems(&e), says(SwitchProblem::SameVersion));
    // 退到後面、新版沒有的格子。
    let e = refused(&r, at_look, None, 2, back_to("mockup"));
    let (step, look) = ("mockup".to_string(), Some("look".to_string()));
    let behind = SwitchProblem::NotBehind { step, at: look };
    assert_eq!(problems(&e), says(behind));
    let e = refused(&r, at_look, None, 2, back_to("nope"));
    let step = "nope".to_string();
    assert_eq!(problems(&e), says(SwitchProblem::NoSuchStep { step }));
    // 已經結束。
    let e = refused(&r, done, None, 2, SwitchHow::MoveOn);
    assert_eq!(problems(&e), says(SwitchProblem::Finished));

    // AI 在跑。
    r.publish(A1);
    let running = r.open(A1);
    assert!(matches!(
        status(&r.db, running),
        Status::Running { step: 0, .. }
    ));
    r.publish(A2);
    let e = refused(&r, running, None, 2, SwitchHow::MoveOn);
    let step = "x".to_string();
    assert_eq!(problems(&e), says(SwitchProblem::Running { step }));

    // 會再做一次做過的對外動作：舊版 ext 做過，新版排到停的關卡後面。
    r.publish(E1);
    let ext = r.open(E1);
    let mut e1 = r.engine();
    r.ticks(&mut e1, 3);
    assert!(gate_at(1)(&status(&r.db, ext)));
    r.publish(E2);
    let e = refused(&r, ext, None, 2, SwitchHow::MoveOn);
    assert_eq!(problems(&e), says(redo_ext()));

    // 等子工作：巡查還沒開完這一批不收；開完之後要退回也不收。
    r.publish(K1);
    let big = r.open(K1);
    let mut e2 = r.engine();
    e2.tick(at(10)).unwrap(); // 交清單、走到開子工作那格，那筆要做的事還沒做
    assert!(matches!(status(&r.db, big), Status::WaitingChildren { .. }));
    r.publish(K2);
    let e = refused(&r, big, None, 2, SwitchHow::MoveOn);
    assert_eq!(problems(&e), ["巡查還沒開完這一批子工作，等它開好再換"]);
    e2.tick(at(11)).unwrap();
    let e = refused(&r, big, None, 2, back_to("pre"));
    assert_eq!(problems(&e), says(SwitchProblem::ChildrenOpen));
}

#[test]
fn switching_back_restores_exactly_once() {
    let r = rig("back");
    r.publish(G1);
    let job = r.open(G1);
    r.approve(job);
    r.approve(job);
    r.publish(G2);
    let before = r.snapshot_of_job(job);
    let v = r.row(job).version;

    r.switch(job, 2, back_to("mockup")).unwrap();
    assert_ne!(r.snapshot_of_job(job), before);
    let a = r.back(job).unwrap();
    assert_eq!(r.snapshot_of_job(job), before, "換回沒有原樣還原");
    assert_eq!(a.version, v + 2);
    let sw = r.switches(job);
    assert_eq!(sw.len(), 2);
    assert!(sw[0].6, "被換回的那筆要指到換回那筆");
    assert_eq!(sw[1].0, "undo");
    assert!(matches!(
        r.last_switch_note(job),
        Note::TableSwitched { how, .. } if how == "undo"
    ));

    // 連按兩次：第二次沒有可換回的。
    let d = dump(&r.db);
    assert!(matches!(r.back(job), Err(StoreError::NoSwitch { .. })));
    assert_eq!(dump(&r.db), d);

    // 換回後照舊版走完。
    r.approve(job);
    assert_eq!(status(&r.db, job), Status::Done);
}

/// 這件每次執行的（執行編號、第幾格、第幾次進格、結果）。
fn runs_of(r: &Rig, job: JobId) -> Vec<(i64, i64, i64, Option<String>)> {
    Connection::open(&r.db)
        .unwrap()
        .prepare("SELECT run, step, entry, result FROM runs WHERE job_id = ?1 ORDER BY run")
        .unwrap()
        .query_map([job], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)))
        .unwrap()
        .collect::<Result<_, _>>()
        .unwrap()
}

/// 同上，不帶執行編號（關卡也佔執行編號，這裡只看格子）。
fn steps_of(r: &Rig, job: JobId) -> Vec<(i64, i64, Option<String>)> {
    runs_of(r, job)
        .into_iter()
        .map(|(_, s, e, res)| (s, e, res))
        .collect()
}

#[test]
fn steps_only_the_old_version_has_get_out_of_the_way() {
    // 舊版的 draft 與新版的 sketch 都是序號 1。draft 做到一半被停掉（`halted`）後換到新版：
    // 那一列不能留在序號 1，不然新版 sketch 那格同一次進格的 AI 會被 `worker/watch.rs` 的 `seen`
    // 當成「上一次做到一半」。拿掉 `renumber` 換過去也讓開那段，這支紅。
    let r = rig("gone-step");
    r.publish(D1);
    let job = r.open(D1);
    r.approve(job); // 進 draft：開一列執行
    move_to(&r.h, job, Move::To(Shelf::Paused), P).unwrap();
    assert_eq!(
        steps_of(&r, job),
        vec![(1, 1, Some("halted".to_string()))],
        "draft 做到一半被停掉"
    );
    assert_eq!(r.publish(D2), 2);

    r.switch(job, 2, back_to("sketch")).unwrap();
    assert_eq!(
        steps_of(&r, job),
        vec![(10_001, 1, Some("halted".to_string()))],
        "舊版才有的 draft 讓開成 10000 加原序號"
    );

    // 換回：照換版紀錄改回 draft 的序號。
    r.back(job).unwrap();
    assert_eq!(
        steps_of(&r, job),
        vec![(1, 1, Some("halted".to_string()))],
        "換回後 draft 的紀錄回到第 2 格"
    );

    // 再換過去、放回本週開始：sketch 開的那次前面沒有「同一格、同一次進格」的紀錄。
    r.switch(job, 2, back_to("sketch")).unwrap();
    bring_in_and_start(&r.h, job);
    let runs = runs_of(&r, job);
    let (last, step, entry, _) = runs.last().cloned().unwrap();
    assert_eq!((step, entry), (1, 1), "sketch 開了一次執行：{runs:?}");
    assert!(
        !runs
            .iter()
            .any(|(run, s, e, _)| *run < last && *s == step && *e == entry),
        "sketch 前面不該有同序號、同一次進格的上一筆：{runs:?}"
    );
}

#[test]
fn switching_back_after_anything_happened_is_refused() {
    let r = rig("moved");
    // 換過去之後按過核准：修改次數變了。
    r.publish(G1);
    let job = r.open(G1);
    r.publish(G2);
    r.switch(job, 2, SwitchHow::MoveOn).unwrap();
    r.approve(job);
    let d = dump(&r.db);
    let e = r.back(job).unwrap_err();
    assert_eq!(e, StoreError::SwitchMoved { job, old: Some(1) });
    assert_eq!(dump(&r.db), d);

    // 退回 AI 格後馬上換回：修改次數沒變，巡查也還沒領，但進 AI 格那次寫入已經開了一列執行。
    r.publish(A1);
    let ai = r.open(A1);
    send(
        &r.h,
        ai,
        Event::Passed {
            run: 1,
            facts: BTreeMap::new(),
            children: None,
            report: Report::default(),
        },
        P,
    )
    .unwrap();
    assert!(gate_at(1)(&status(&r.db, ai)));
    r.publish(A2);
    let a = r.switch(ai, 2, back_to("x")).unwrap();
    assert!(matches!(a.job.status, Status::Running { step: 1, .. }));
    let d = dump(&r.db);
    assert!(matches!(r.back(ai), Err(StoreError::SwitchMoved { .. })));
    assert_eq!(dump(&r.db), d);

    // 退回開子工作那格，子工作開出來之後換回。
    r.publish(K1);
    let big = r.open(K1);
    let mut e = r.engine();
    r.ticks(&mut e, 3);
    let kids = kids_of(&r, big);
    assert_eq!(kids.len(), 2);
    for k in &kids {
        r.approve(*k);
    }
    r.ticks(&mut e, 3);
    assert!(gate_at(2)(&status(&r.db, big)), "{:?}", status(&r.db, big));
    r.publish(K2);
    r.switch(big, 2, back_to("kids")).unwrap();
    e.tick(at(20)).unwrap();
    assert_eq!(kids_of(&r, big).len(), 4, "第二批子工作開出來了");
    let d = dump(&r.db);
    assert!(matches!(r.back(big), Err(StoreError::SwitchMoved { .. })));
    assert_eq!(dump(&r.db), d);
}

fn kids_of(r: &Rig, parent: JobId) -> Vec<JobId> {
    let reader = Reader::open(&r.db).unwrap();
    reader
        .jobs()
        .unwrap()
        .into_iter()
        .filter_map(|x| match x {
            Read::Ok(x) if x.row.parent.map(|(p, _)| p) == Some(parent) => Some(x.row.id),
            _ => None,
        })
        .collect()
}

#[test]
fn a_parent_waiting_for_children_moves_on_under_the_new_version() {
    let r = rig("children");
    r.publish(K1);
    let big = r.open(K1);
    let mut e = r.engine();
    r.ticks(&mut e, 3);
    let kids = kids_of(&r, big);
    let parent_steps = |r: &Rig| -> Vec<Option<usize>> {
        kids_of(r, big)
            .into_iter()
            .map(|k| r.row(k).parent.map(|(_, s)| s))
            .collect()
    };
    assert_eq!(parent_steps(&r), vec![Some(1), Some(1)]);
    let kid_versions: Vec<i64> = kids.iter().map(|k| r.row(*k).version).collect();
    r.publish(K2);
    let before = r.snapshot_of_job(big);

    let a = r.switch(big, 2, SwitchHow::MoveOn).unwrap();
    assert!(matches!(
        a.job.status,
        Status::WaitingChildren { step: 2, .. }
    ));
    assert_eq!(parent_steps(&r), vec![Some(2), Some(2)]);
    for (k, v) in kids.iter().zip(&kid_versions) {
        assert_eq!(
            r.row(*k).version,
            v + 1,
            "改 parent_step 要加子工作的修改次數"
        );
    }
    // 換回：每次執行的格子序號（交清單 1→0、開子工作 2→1）與子工作的 parent_step 都改回舊版的；
    // 拿掉 `switch_back` 改回 runs 或 parent_step 那兩段，這裡紅。之後再換一次，照新版往下。
    r.back(big).unwrap();
    assert_eq!(r.snapshot_of_job(big), before, "換回沒有原樣還原");
    r.switch(big, 2, SwitchHow::MoveOn).unwrap();
    // 子工作做完：大工作照新版走到 after-kids（新加的那關），再到 end。
    for k in &kids {
        r.approve(*k);
    }
    r.ticks(&mut e, 3);
    assert!(gate_at(3)(&status(&r.db, big)), "{:?}", status(&r.db, big));
    r.approve(big);
    r.approve(big);
    assert_eq!(status(&r.db, big), Status::Done);
    // 換過去、換回、再換過去之後，資料檔每次執行的格子序號都是新版的。
    let runs = Reader::open(&r.db).unwrap().runs(big).unwrap();
    let steps: Vec<usize> = runs.iter().map(|x| x.step).collect();
    assert_eq!(steps, vec![1, 2], "交清單 1、開子工作 2（新版序號）");
}

// ───────────── 指令 ─────────────

fn examples() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples/tables")
}

/// 跑一道指令；`line` 用空白切成參數（這裡的參數都沒有空白）。
fn foreman(db: &Path, line: &str) -> (Option<i32>, String) {
    let o = Command::new(env!("CARGO_BIN_EXE_foreman"))
        .args(line.split(' '))
        .arg("--db")
        .arg(db)
        .current_dir(examples())
        .output()
        .unwrap();
    let mut text = String::from_utf8(o.stdout).unwrap();
    text.push_str(&String::from_utf8(o.stderr).unwrap());
    (o.status.code(), text)
}

/// `d` 表的一版，`order` 是空白隔開的格子名（都是關卡）；`titles` 給要改的標題，沒給的標題就是格子名。`table diff` 那支用。
fn d_table(order: &str, titles: &[(&str, &str)]) -> String {
    let mut t = "title = \"三格\"\nname = \"d\"\nformat = 1\n".to_string();
    for id in order.split(' ') {
        let title = titles.iter().find(|(i, _)| *i == id).map_or(id, |(_, x)| x);
        t.push_str(&format!(
            "\n[[step]]\nid = \"{id}\"\nkind = \"gate\"\ntitle = \"{title}\"\n"
        ));
    }
    t
}

#[test]
fn table_diff_says_how_each_job_relates_to_the_change() {
    let r = rig("diff");
    // 發布之前開的：同一張表、沒登記的那份。
    r.open(&d_table("a b c", &[("c", "發布前的 c")]));
    let d1 = d_table("a b c", &[]);
    r.publish(&d1);
    let job = r.open(&d1);
    r.approve(job); // 停在 b
    let retitled = [("a", "新 a"), ("b", "新 b")];
    r.publish(&d_table("a b c", &retitled)); // 第 2 版：a、b 改標題
    r.publish(&d_table("a c b", &[])); // 第 3 版：只換順序
    r.publish(&d_table("a c", &[])); // 第 4 版：拿掉 b
    r.publish(E1);
    r.open(E1);
    r.ticks(&mut r.engine(), 3); // ext 做過、停在 ok
    r.publish(E2);

    let gone = SwitchProblem::StepGone {
        step: "b".to_string(),
    };
    let cases = [
        (
            "d",
            "2",
            "a、b 改了，其他 1 格沒改",
            "它停的那格改了；走過的 a 改了　照新版接著走：可以".to_string(),
        ),
        (
            "d",
            "3",
            "每一格都沒改，順序也換了",
            "照新版接著走會跳過 c".to_string(),
        ),
        (
            "d",
            "4",
            "b 拿掉，其他 2 格沒改",
            format!("它停的那格新版拿掉了　照新版接著走：不行（{gone}）"),
        ),
        (
            "e",
            "2",
            "每一格都沒改，順序也換了",
            format!(
                "會再走一次 ext（走過了、新版排在它後面）　照新版接著走：不行（{}）",
                redo_ext()
            ),
        ),
    ];
    for (table, to, summary, line) in cases {
        let (code, out) = foreman(&r.db, &format!("table diff {table} 1 {to}"));
        assert_eq!(code, Some(0), "{out}");
        let lines: Vec<&str> = out.lines().collect();
        assert!(lines[0].ends_with(&format!("：{summary}")), "{out}");
        assert!(lines[2].contains(&line), "{out}");
        let before_publish = lines
            .last()
            .unwrap()
            .starts_with("另有 1 件用的是發布之前的 d 表");
        assert_eq!(before_publish, table == "d", "{out}");
    }
}

#[test]
fn the_readme_commands_print_what_they_say() {
    let db = temp_dir("switch-cli").join("f.db");
    let run = |line: &str| foreman(&db, line);
    let ok = |line: &str| {
        let (code, out) = run(line);
        assert_eq!(code, Some(0), "{line}：{out}");
        out
    };
    ok("table publish demo-gates.toml --why 第一版");
    for title in ["舊工作", "快做完的"] {
        ok(&format!(
            "job new demo-gates --project foreman --title {title} --given extra=true --now"
        ));
    }
    ok("job approve 2 --seen 1");
    ok("job approve 2 --seen 2");
    ok("table publish next-mockup/demo-gates.toml --why 加一關看示意圖");

    let out = ok("table diff demo-gates 1 2");
    let want = [
        "demo-gates 表第 1 版 → 第 2 版：mockup 新加，其他 3 格沒改",
        "還沒結束、用第 1 版的工作 2 件：",
        "  工作 1「舊工作」停在第 1 格 look「先看一下」等你：關卡；改動都在它後面　照新版接著走：可以",
        "  工作 2「快做完的」停在第 3 格 final「最後確認」等你：關卡；照新版接著走會跳過 mockup（排在它前面、它沒走過）　照新版接著走：可以",
    ];
    assert_eq!(out.lines().collect::<Vec<_>>(), want, "{out}");
    let (code, out) = run("table diff demo-gates 1 7");
    assert_eq!(code, Some(1), "{out}");
    assert!(out.contains("沒有登記第 7 版"), "{out}");
    let before = dump(&db);

    let out = ok("job switch 2 --seen 3 --to 2 --back-to mockup --why 新加的示意圖關要補看");
    assert!(
        out.starts_with(
            "換好了：工作 2 換到 demo-gates 表第 2 版，退回 mockup 重做，停在第 2 格 mockup「看示意圖」等你：關卡（第 4 版）\n換錯了要換回：foreman job switch-back 2 --seen 4 --why <原因>"
        ),
        "{out}"
    );
    let out = ok("job show 2");
    // 換版之前那幾筆照舊版印（final 是第 3 格），之後照新版（mockup 是第 2 格）。
    assert!(out.contains("第 3 格 final 停下等你：關卡"), "{out}");
    assert!(
        out.contains("換到 demo-gates 表第 2 版（原本 demo-gates 表第 1 版），退回第 2 格 mockup 重做：新加的示意圖關要補看"),
        "{out}"
    );
    assert!(out.contains("第 2 格 mockup 停下等你：關卡"), "{out}");
    assert!(
        out.contains("步驟表 demo-gates 表第 2 版（現行版）"),
        "{out}"
    );

    let out = ok("job switch-back 2 --seen 4 --why 判錯了");
    assert!(
        out.starts_with("換回去了：工作 2 回到 demo-gates 表第 1 版，停在第 3 格 final「最後確認」等你：關卡（第 5 版）"),
        "{out}"
    );
    let (code, out) = run("job switch-back 2 --seen 5 --why 再按");
    assert_eq!(code, Some(1), "{out}");
    assert!(out.contains("沒有可以換回的換版"), "{out}");
    // 換回之後，歷史裡換回那一筆之後的格子又照第 1 版印。
    let after_back = ok("job show 2");
    assert!(
        after_back.contains("步驟表 demo-gates 表第 1 版"),
        "{after_back}"
    );

    // 退到後面：不收、說原因、資料檔不變。
    let mid = dump(&db);
    let (code, out) = run("job switch 1 --seen 1 --to 2 --back-to mockup --why …");
    assert_eq!(code, Some(1), "{out}");
    assert!(
        out.contains("mockup 在它停的位置（新版的 look）後面，退回只能往前；資料檔沒有改"),
        "{out}"
    );
    assert_eq!(dump(&db), mid);
    assert_ne!(mid, before);
    // 參數打錯：結束碼 2。
    let (code, out) = run("job switch 1 --seen 1 --why 沒給版號");
    assert_eq!(code, Some(2), "{out}");
}
