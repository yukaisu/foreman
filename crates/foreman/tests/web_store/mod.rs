//! 組網頁資料那兩支測試共用：開一個真的暫存資料檔，把格式說明對照表標「有」的每一種情況各做出一件工作，
//! 加上有 PR、有示意圖兩版、有產出檔、有完成條件、有子工作、併進來的、附帶資料壞掉的。
//!
//! 工作、狀態、歷史都由寫入端真的走出來；還沒有程式寫的那些表（短句、文字、示意圖、PR、提醒…）直接下 SQL 塞。
//! 時鐘由測試撥：每件事發生在 `NOW` 前幾分鐘寫死，同樣的程式每次做出一模一樣的資料檔。
#![allow(clippy::unwrap_used, clippy::expect_used, dead_code)]

use super::store_common::{self, NOW, new_job, passed, readable, send, snapshot_of, temp_dir};
use foreman::engine::program::github::NOT_PRESSED;
use foreman::engine::program::workspace::ci::{CiFile, CiHot, CiNote};
use foreman::store::read::Reader;
use foreman::store::said::{Gave, GaveSettled, Said, SaidLeftover};
use foreman::store::writer::{Handle, Writer};
use foreman::store::{
    Act, Actor, By, CheckResult, Edit, EditAct, GrantAct, GrantWhat, ItemVerdict, JobId, Ledger,
    LedgerAct, LeftoverDone, LeftoverWrite, Millis, Move, MoveAct, NewChild, NewItem, NewJob,
    OpenChildren, Opening, Publish, Read, SeenWrite, Shelf, Skipped, UpgradeOpening, UpgradeWrite,
    WaitOn, WaitWrite, Words,
};
use foreman_core::criteria::{Check, Judged, Report, Verdict};
use foreman_core::decide::{Effect, Event, Status};
use foreman_core::snapshot::freeze;
use foreman_core::table::FileError;
use foreman_core::table::Value as Fact;
use rusqlite::Connection;
use serde_json::{Value, json};
use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicI64, Ordering};
use std::time::{Duration, UNIX_EPOCH};

pub const PHONE: &[u8] = include_bytes!("phone.png");
pub const DESKTOP: &[u8] = include_bytes!("desktop.png");

const P: Actor = Actor::Program;

/// 一般改程式的流程：計畫（交完成條件）→ 核准計畫 → 有標 `hold` 的停下等按開始 → 寫程式 → 逐條審 → 合併。
pub const FLOW: &str = r#"format = 4
name = "flow"
title = "改程式"

[facts.touches_ui]
type = "bool"
given = true

[facts.hold]
type = "bool"
given = true

[facts.risk]
type = "string"
given = true

[[step]]
id = "plan"
kind = "ai"
prompt = "p/a.md"
progress = "plan"
gives_criteria = true

[[step]]
id = "ok"
kind = "gate"
title = "核准計畫"
ask = "approve_plan"
progress = "approve"
reject_to = "plan"
locks_criteria = true

[[step]]
id = "go"
kind = "gate"
title = "等你按開始"
ask = "start"
when = [{ fact = "hold", op = "eq", value = true }]

[[step]]
id = "code"
kind = "ai"
prompt = "p/a.md"
progress = "implement"
gives = ["pr"]

[[step]]
id = "review"
kind = "ai"
prompt = "p/a.md"
progress = "review"
gives = ["review"]
checks_criteria = true
on_fail = { back_to = "code", max = 1 }

[[step]]
id = "merge"
kind = "gate"
title = "合併"
ask = "merge"
progress = "merge"
reject_to = "code"
"#;

/// 先確認方向、計畫寫好只在風險不是低時停下給你核准：方向確認那一關改得了風險（〔計畫完成後由我檢視〕）。
pub const DIR_RISK: &str = r#"format = 4
name = "dir-risk"
title = "先確認方向"

[facts.risk]
type = "string"
given = true

[[step]]
id = "say"
kind = "ai"
prompt = "p/a.md"
gives = ["direction"]

[[step]]
id = "dir"
kind = "gate"
title = "方向確認"
ask = "confirm_direction"
reject_to = "say"

[[step]]
id = "plan"
kind = "ai"
prompt = "p/a.md"
gives = ["plan"]

[[step]]
id = "ok"
kind = "gate"
title = "核准計畫"
ask = "approve_plan"
reject_to = "plan"
when = [{ fact = "risk", op = "ne", value = "low" }]

[[step]]
id = "code"
kind = "ai"
prompt = "p/a.md"
"#;

/// 開著〔做到好〕走到合併的：確認方向 → 實作 → 審程式 → 合併。有沒有改到檢查設定那兩樣直接給，不走真的收回改動。
const THROUGH_FLOW: &str = r#"format = 8
name = "through"
title = "做到好"

[facts.guarded]
type = "string"
given = true

[facts.outside]
type = "bool"
given = true

[[step]]
id = "brief"
kind = "ai"
prompt = "p/a.md"
gives = ["direction"]
gives_criteria = true

[[step]]
id = "ok"
kind = "gate"
title = "方向確認"
ask = "confirm_direction"
reject_to = "brief"
locks_criteria = true

[[step]]
id = "code"
kind = "ai"
prompt = "p/a.md"
gives = ["pr"]

[[step]]
id = "review"
kind = "ai"
prompt = "p/a.md"
gives = ["review"]
checks_criteria = true

[[step]]
id = "merge"
kind = "gate"
title = "合併"
ask = "merge"
reject_to = "code"
"#;

/// 第一步就是方向確認、而且沒寫退回到哪一步：照表退回會取消整件，〔修改方向〕要畫成按不動。
pub const NO_REJECT_TO: &str = include_str!("../../../../examples/tables/next/demo-gates.toml");

/// 改版那一塊用的表（格式 4，每格有給人看的中文名）：寫程式 → 核准 → 審查。
const TWEAK: &str = r#"format = 4
name = "tweak"
title = "改程式：寫程式、核准、審查"

[[step]]
id = "code"
kind = "ai"
prompt = "p/a.md"
label = "寫程式"

[[step]]
id = "ok"
kind = "gate"
title = "核准"
ask = "approve_plan"
reject_to = "code"

[[step]]
id = "review"
kind = "ai"
prompt = "p/a.md"
label = "審查"
"#;

/// 第 2 版：寫程式之後多一格跑測試，審查改名。
fn tweak_two() -> String {
    TWEAK
        .replace(
            "[[step]]\nid = \"ok\"",
            "[[step]]\nid = \"test\"\nkind = \"ai\"\nprompt = \"p/a.md\"\nlabel = \"跑測試\"\n\n[[step]]\nid = \"ok\"",
        )
        .replace("label = \"審查\"", "label = \"審程式\"")
}

/// 凍結 repo 裡真的改版用的表。
fn upgrade_snapshot() -> foreman_core::snapshot::Snapshot {
    let dir = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../tables");
    let text = std::fs::read_to_string(dir.join("upgrade.toml")).unwrap();
    let read = |path: &str| std::fs::read_to_string(dir.join(path)).map_err(|_| FileError::Missing);
    freeze(&text, &read).unwrap().0
}

/// 寫程式再跑檢查：檢查那格是程式格子、表裡寫了不過退回寫程式那格（停在那格沒做完時能〔送回修正〕）。
pub const BACK: &str = r#"format = 4
name = "send-back"
title = "寫程式再檢查"

[[step]]
id = "code"
kind = "ai"
prompt = "p/a.md"

[[step]]
id = "checks"
kind = "program"
action = "fake-facts"
on_fail = { back_to = "code", max = 2 }
"#;

/// 走到真的合併那一格：寫程式 → 等檢查 → 等你按合併 → 合併（「停在合併那格」的那幾件用）。
pub const MERGE_FLOW: &str = r#"format = 4
name = "merge-flow"
title = "寫程式到合併"

[[step]]
id = "code"
kind = "ai"
prompt = "p/a.md"

[[step]]
id = "wait-ci"
kind = "program"
action = "wait-ci"
on_fail = { back_to = "code", max = 3 }

[[step]]
id = "ok"
kind = "gate"
title = "合併"
ask = "merge"
reject_to = "code"

[[step]]
id = "merge"
kind = "program"
action = "merge"
on_fail = { back_to = "wait-ci", max = 3 }
"#;

/// 交接時交剩下的事、都處理完才結束。
pub const WRAP_FLOW: &str = r#"format = 7
name = "wrap-flow"
title = "交接到收尾"

[[step]]
id = "handoff"
kind = "ai"
prompt = "p/a.md"
gives = ["leftovers"]

[[step]]
id = "wrap-up"
kind = "gate"
title = "收尾"
ask = "wrap_up"
"#;

/// 統籌工作：只有一格開著的子工作格，底下有事時叫 AI 起來看（`tables/lead.toml` 的樣子）。
const LEAD_FLOW: &str = r#"format = 15
name = "lead-flow"
title = "統籌"

[[step]]
id = "run"
label = "管著底下的工作"
kind = "children"
open = true
prompt = "p/a.md"
"#;

/// 合併 → 交接 → 清資料夾 → 收尾。
const AFTER_FLOW: &str = r#"format = 7
name = "after-flow"
title = "合併到收尾"

[[step]]
id = "merge"
label = "合併"
kind = "program"
action = "merge"

[[step]]
id = "handoff"
label = "交接"
kind = "ai"
prompt = "p/a.md"
gives = ["leftovers"]

[[step]]
id = "cleanup"
label = "清資料夾"
kind = "program"
action = "cleanup"

[[step]]
id = "wrap-up"
kind = "gate"
title = "收尾"
ask = "wrap_up"
"#;

/// 舊版的：合併、交接就結束，沒有收尾那關。
const AFTER_OLD: &str = r#"format = 4
name = "after-old"
title = "合併到交接"

[[step]]
id = "merge"
kind = "program"
action = "merge"

[[step]]
id = "handoff"
kind = "ai"
prompt = "p/a.md"
"#;

/// 小修的〔開始〕：寫要改什麼、怎樣算做完 → 等你按開始（鎖住完成條件）→ 寫程式。
pub const START_FLOW: &str = r#"format = 8
name = "start-flow"
title = "小修到開始"

[[step]]
id = "brief"
kind = "ai"
prompt = "p/a.md"
gives = ["direction"]
gives_criteria = true

[[step]]
id = "start-ok"
kind = "gate"
title = "開始"
ask = "confirm_start"
reject_to = "brief"
locks_criteria = true

[[step]]
id = "code"
kind = "ai"
prompt = "p/a.md"
"#;

/// 小修改完之後查有沒有超出範圍：寫程式 → 收回改動 → 改到不能改的地方就停 → 改太多行就停 → 審查。
const SCOPE_FLOW: &str = r#"format = 8
name = "scope-flow"
title = "小修查範圍"

[facts.changed_lines]
type = "int"
set_by = "collect"

[facts.outside]
type = "bool"
set_by = "collect"

[facts.scope_note]
type = "string"
set_by = "collect"

[[step]]
id = "code"
kind = "ai"
prompt = "p/a.md"

[[step]]
id = "collect"
kind = "program"
action = "fake-facts"
sets = ["changed_lines", "outside", "scope_note"]

[[step]]
id = "outside"
kind = "gate"
title = "改到小修不能改的地方"
ask = "outside"
when = [{ fact = "outside", op = "eq", value = true }]

[[step]]
id = "over-size"
kind = "gate"
title = "改超過 150 行"
ask = "over_size"
when = [{ fact = "changed_lines", op = "gt", value = 150 }]

[[step]]
id = "review"
kind = "ai"
prompt = "p/a.md"
"#;

/// 一般工作推上去前看改到 `.github/` 的內容：寫程式 → 收回改動 → 看一眼 → 推上去。
const LOOK_FLOW: &str = r#"format = 10
name = "look-flow"
title = "推上去前看一眼"

[facts.ci_files]
type = "string"
set_by = "collect"

[[step]]
id = "code"
kind = "ai"
prompt = "p/a.md"

[[step]]
id = "collect"
kind = "program"
action = "fake-facts"
sets = ["ci_files"]

[[step]]
id = "ci-ok"
kind = "gate"
title = "推上去前看一眼"
ask = "ci_files"
reject_to = "code"

[[step]]
id = "push"
kind = "program"
action = "push-branch"
"#;

/// 收掉前看結論：寫結論 → 停下給你看 → 後面還有一格。
pub const SEE_FLOW: &str = r#"format = 17
name = "see-flow"
title = "收掉前看結論"

[[step]]
id = "conclude"
kind = "ai"
prompt = "p/a.md"
gives = ["handoff"]
progress = "conclude"

[[step]]
id = "see"
kind = "gate"
title = "看結論"
ask = "conclusion"
reject_to = "conclude"
progress = "conclude"

[[step]]
id = "after"
kind = "ai"
prompt = "p/a.md"
"#;

/// 想一想 → 看看法 → 寫結論 → 看結論 → 收尾。
pub const TOPIC_SEEN: &str = r#"format = 17
name = "topic-seen"
title = "討論一件事"
no_changes = true

[[step]]
id = "talk"
kind = "ai"
prompt = "p/a.md"
gives = ["take"]

[[step]]
id = "look"
kind = "gate"
title = "看 AI 的看法"
ask = "first_take"
reject_to = "talk"

[[step]]
id = "conclude"
kind = "ai"
prompt = "p/a.md"
gives = ["handoff", "leftovers"]

[[step]]
id = "see"
kind = "gate"
title = "看結論"
ask = "conclusion"
reject_to = "conclude"

[[step]]
id = "wrap-up"
kind = "gate"
title = "收尾"
ask = "wrap_up"
"#;

/// 少一項資料的流程：改不改畫面由程式算，但那格這次被跳過（開工作時 `look` 給否），下一格要用就停下問你。
const NEEDS_UI: &str = r#"format = 2
name = "needs-ui"
title = "先問改不改畫面"

[facts.look]
type = "bool"
given = true

[facts.touches_ui]
type = "bool"
set_by = "guess"

[[step]]
id = "a"
kind = "ai"
prompt = "p/a.md"

[[step]]
id = "guess"
kind = "program"
action = "fake-facts"
sets = ["touches_ui"]
when = [{ fact = "look", op = "eq", value = true }]

[[step]]
id = "draw"
kind = "ai"
prompt = "p/a.md"
when = [{ fact = "touches_ui", op = "eq", value = true }]
"#;

/// 先做一格、停在一關、再做一格；`ask` 是那一關問什麼，空字串是沒標。
fn one_gate(name: &str, ask: &str) -> String {
    let ask = match ask {
        "" => String::new(),
        a => format!("ask = \"{a}\"\n"),
    };
    format!(
        "format = 2\nname = \"{name}\"\ntitle = \"一關\"\n\n\
         [[step]]\nid = \"a\"\nkind = \"ai\"\nprompt = \"p/a.md\"\n\n\
         [[step]]\nid = \"stop\"\nkind = \"gate\"\ntitle = \"停一下\"\nreject_to = \"a\"\n{ask}\n\
         [[step]]\nid = \"b\"\nkind = \"ai\"\nprompt = \"p/a.md\"\n"
    )
}

pub struct World {
    pub dir: PathBuf,
    pub db: PathBuf,
    pub h: Handle,
    pub reader: Reader,
    /// 直接下 SQL 的連線。
    pub sql: Connection,
    /// 這件在演什麼 → 編號。
    pub ids: BTreeMap<&'static str, JobId>,
    clock: Arc<AtomicI64>,
    _writer: Writer,
}

/// `NOW` 之前幾分鐘。
pub fn ago(minutes: i64) -> Millis {
    NOW - minutes * 60_000
}

fn fact_bool(k: &str, v: bool) -> (String, Fact) {
    (k.to_string(), Fact::Bool(v))
}

/// AI 交的一件剩下的事。
pub fn left(what: &str, kind: &str, advice: &str) -> SaidLeftover {
    SaidLeftover {
        what: what.to_string(),
        why: "照舊的會看錯".to_string(),
        kind: kind.to_string(),
        kind_why: "看過現在的畫面".to_string(),
        advice: advice.to_string(),
        drop_as: None,
        by_job: None,
        wait_job: None,
        look_on: None,
        block: None,
        block_why: None,
        join_block: None,
        same_as: None,
        other_project: None,
    }
}

impl World {
    pub fn empty(test: &str) -> World {
        let dir = temp_dir(test);
        let db = dir.join("foreman.db");
        let clock = Arc::new(AtomicI64::new(ago(3_000)));
        let c = Arc::clone(&clock);
        let writer = Writer::open(&db, Box::new(move || c.load(Ordering::SeqCst))).unwrap();
        World {
            h: writer.handle(),
            reader: Reader::open(&db).unwrap(),
            sql: Connection::open(&db).unwrap(),
            ids: BTreeMap::new(),
            clock,
            _writer: writer,
            dir,
            db,
        }
    }

    /// 起網頁後端要的那支寫入的執行緒。
    pub fn writer(&self) -> &Writer {
        &self._writer
    }

    /// 之後發生的事都在 `NOW` 前 `minutes` 分鐘。
    pub fn at(&self, minutes: i64) {
        self.clock.store(ago(minutes), Ordering::SeqCst);
    }

    fn time(&self) -> Millis {
        self.clock.load(Ordering::SeqCst)
    }

    pub fn open(&mut self, key: &'static str, title: &str, table: &str, start: bool) -> JobId {
        self.open_with(key, title, table, start, |_| {})
    }

    pub fn open_with(
        &mut self,
        key: &'static str,
        title: &str,
        table: &str,
        start: bool,
        edit: impl FnOnce(&mut NewJob),
    ) -> JobId {
        let given = if table == FLOW {
            BTreeMap::from([
                fact_bool("touches_ui", false),
                fact_bool("hold", false),
                ("risk".to_string(), Fact::Str("low".to_string())),
            ])
        } else if table == NEEDS_UI {
            BTreeMap::from([fact_bool("look", false)])
        } else {
            BTreeMap::new()
        };
        let mut job = NewJob {
            snapshot: snapshot_of(table, "做一件事"),
            given,
            stream: Words::new("工具與流程"),
            opening: if start {
                Opening::StartNow
            } else {
                Opening::Undecided
            },
            ..new_job(title)
        };
        edit(&mut job);
        let id = self.h.open_job(job).unwrap();
        assert!(self.ids.insert(key, id).is_none(), "{key} 開了兩次");
        id
    }

    pub fn run(&self, job: JobId) -> u64 {
        let r = readable(self.reader.job(job).unwrap().unwrap());
        r.row.job.status.run().unwrap()
    }

    /// 另一個 AI 查完這件現在停著的那一次：先記在查、再記查完（判斷「要你決定」），同巡查寫的順序。
    fn checked(&self, job: JobId, found: &str, advice: &str) {
        use foreman::store::checkup::{CheckupWrite, To};
        let run = self.run(job);
        for (to, verdict) in [
            (To::Sent, None),
            (To::Done, Some(foreman::worker::checkup::Verdict::You)),
        ] {
            let done = to == To::Done;
            let w = CheckupWrite {
                job,
                run,
                to,
                verdict,
                found: done.then(|| found.to_string()),
                advice: done.then(|| advice.to_string()),
                why: None,
                now: self.time(),
            };
            assert!(
                self.h.checkup(w).unwrap(),
                "工作 {job} 這次停下沒排進查原因"
            );
        }
        // 巡查接著照答案判：要你決定 → 等你，失敗卡多一行為什麼沒自己動手。
        self.h.checkup_act(job, run).unwrap();
    }

    /// 另一個 AI 看過這件現在在跑的那次有沒有卡住：35 分鐘前起沒動作、20 分鐘前派、看完判「沒卡住」，同巡查寫的順序。
    fn stall_seen(&self, job: JobId) {
        use foreman::store::stall::{Key, Ring, StallWrite, State};
        let key = Key {
            job,
            run: self.run(job),
            ring: Ring::Quiet,
            mark: ago(35),
        };
        assert!(
            self.h
                .stall(StallWrite::Queue {
                    detail: None,
                    key,
                    now: ago(20)
                })
                .unwrap()
        );
        for (state, now) in [(State::Running, ago(19)), (State::Done, ago(17))] {
            let done = state == State::Done;
            let w = StallWrite::Set {
                key,
                state,
                look: done.then_some(foreman::worker::stall::Look::Fine),
                found: done.then(|| {
                    "它在一個一個讀分享頁的樣板，\n每個檔都很大，讀得慢但有在往前。".to_string()
                }),
                advice: done.then(|| "不用動它。".to_string()),
                why: None,
                no_fault: false,
                now,
            };
            assert!(self.h.stall(w).unwrap());
        }
    }

    pub fn event(&self, job: JobId, event: Event, actor: Actor) {
        send(&self.h, job, event, actor).unwrap();
    }

    /// 在跑的那一格交回「過」，同時交這幾句。
    pub fn pass(&self, job: JobId, report: Report, says: Value) {
        let run = self.run(job);
        let event = Event::Passed {
            run,
            facts: BTreeMap::new(),
            children: None,
            report,
        };
        self.event(job, event, P);
        self.say(job, run, says);
    }

    /// 在跑的那格交回「過」，帶一份文字與剩下的事。
    pub fn give(&self, job: JobId, kind: &str, body: &str, list: Vec<SaidLeftover>) {
        self.give_texts(job, &[(kind, body)], list);
    }

    /// 同一次交好幾份文字（例：討論交看法時的全文 `take` 與結論加題 `opinion`）。
    pub fn give_texts(&self, job: JobId, texts: &[(&str, &str)], list: Vec<SaidLeftover>) {
        let event = Event::Passed {
            run: self.run(job),
            facts: BTreeMap::new(),
            children: None,
            report: Report::default(),
        };
        // 交剩下的事那格也要答以後怎麼防，沒答資料檔不收。
        let gave = Gave {
            texts: texts
                .iter()
                .map(|(k, b)| (k.to_string(), b.to_string()))
                .collect(),
            leftovers: Some(list),
            prevent: Some(Box::new(super::store_common::no_lesson())),
            ..Gave::default()
        };
        let act = Act {
            said: Some(Said::Gave(gave)),
            ..Act::new(job, event, P)
        };
        self.h.apply(act).unwrap();
    }

    /// 寫結論那格交「過」：結論全文、`rest` 件剩下的事、這份談定的事去處（S 幾與那條交件時的最後一列）。
    pub fn conclude(&self, job: JobId, body: &str, settled: Vec<GaveSettled>, rest: usize) {
        let event = Event::Passed {
            run: self.run(job),
            facts: BTreeMap::new(),
            children: None,
            report: Report::default(),
        };
        let gave = Gave {
            texts: vec![("handoff".to_string(), body.to_string())],
            leftovers: Some(
                (0..rest)
                    .map(|i| left(&format!("通知倉庫 {i}"), "you", "寄一封信"))
                    .collect(),
            ),
            settled,
            prevent: Some(Box::new(super::store_common::no_lesson())),
            ..Gave::default()
        };
        let act = Act {
            said: Some(Said::Gave(gave)),
            ..Act::new(job, event, P)
        };
        self.h.apply(act).unwrap();
    }

    /// 停在看結論：記下給他看過，再照網頁按〔收掉〕（帶他看到的那一份）。
    pub fn close_conclusion(&self, job: JobId) {
        let n = self.reader.conclusion(job).unwrap().unwrap().n;
        let said = "可以".to_string();
        self.h.conclusion_seen(SeenWrite { job, n, said }).unwrap();
        let shown = self.reader.texts_shown(&[job]).unwrap();
        let sha = (shown[&job].iter().find(|t| t.kind == "handoff")).map(|t| t.sha.clone());
        let seen = readable(self.reader.job(job).unwrap().unwrap()).row.version;
        let act = Act {
            check: Some(foreman::store::Check::Texts(vec![("handoff".into(), sha)])),
            ..Act::new(
                job,
                Event::Approve { run: self.run(job) },
                Actor::Web { seen },
            )
        };
        self.h.apply(act).unwrap();
    }

    pub fn say(&self, job: JobId, run: u64, says: Value) {
        for (name, value) in says.as_object().unwrap() {
            self.put("lines", json!({"job_id": job, "run": run, "name": name, "value": value.to_string(), "at": self.time()}));
        }
    }

    /// 你在〔對話〕說一句，還沒有 AI 讀到。
    pub fn you_said(&self, job: JobId, text: &str) {
        let row = json!({"job_id": job, "who": "you", "text": text, "at": self.time()});
        self.put("chat", row);
    }

    /// 你說過的每一句 AI 都讀到了。
    pub fn all_heard(&self, job: JobId) {
        let sql = "UPDATE chat SET run = 1, delivered_at = at WHERE job_id = ?1 AND who = 'you'";
        self.exec(sql, [job]);
    }

    /// 你說過的每一句都有人分過類（隨口）。
    pub fn all_sorted(&self, job: JobId) {
        store_common::sort_the_rest(&self.sql, &self.reader, job);
    }

    /// 你在網頁按核准。
    pub fn approve(&self, job: JobId) {
        let r = readable(self.reader.job(job).unwrap().unwrap());
        let run = r.row.job.status.run().unwrap();
        let seen = r.row.version;
        self.event(job, Event::Approve { run }, Actor::Web { seen });
    }

    pub fn shelve(&self, job: JobId, to: Shelf) {
        self.mv(job, Move::To(to));
    }

    pub fn mv(&self, job: JobId, mv: Move) {
        let seen = match self.reader.job(job).unwrap().unwrap() {
            Read::Ok(r) => r.row.version,
            Read::Unreadable(u) => u.version,
        };
        let actor = Actor::Web { seen };
        self.h
            .move_job(MoveAct {
                job,
                mv,
                actor,
                grasp: None,
            })
            .unwrap();
    }

    pub fn text(&self, job: JobId, run: i64, kind: &str, body: &str) {
        // 指紋只要長得像（64 字）、每份不一樣；真的由寫它的程式算。
        let sha = format!("{:0>64}", format!("{job}{run}{}", body.len()));
        self.put("texts", json!({
            "job_id": job, "run": run, "kind": kind, "step": "plan", "entry": 1, "body": body, "sha": sha,
            "at": self.time(),
        }));
    }

    /// 直接塞一列：鍵是欄位名。已經有的不動（產出資料夾會登記好幾次）。
    pub fn put(&self, table: &str, row: Value) {
        let row = row.as_object().unwrap();
        let names: Vec<&str> = row.keys().map(String::as_str).collect();
        let values = row.values().map(|v| match v {
            Value::String(s) => rusqlite::types::Value::Text(s.clone()),
            Value::Null => rusqlite::types::Value::Null,
            n => rusqlite::types::Value::Integer(n.as_i64().unwrap()),
        });
        let sql = format!(
            "INSERT INTO {table} ({}) VALUES ({}) ON CONFLICT DO NOTHING",
            names.join(", "),
            vec!["?"; names.len()].join(", ")
        );
        self.sql
            .execute(&sql, rusqlite::params_from_iter(values))
            .unwrap();
    }

    fn pr(&self, job: JobId, n: i64, state: &str, minutes: i64) {
        let url = format!("https://github.com/example/shop/pull/{n}");
        self.put("prs", json!({"job_id": job, "number": n, "url": url, "head": "a1b2c3", "state": state, "updated_at": ago(minutes)}));
    }

    /// 這件 PR 的檢查是靠這台電腦的結果判過的。
    fn local_only(&self, job: JobId) {
        self.exec("UPDATE prs SET local_only = 1 WHERE job_id = ?1", [job]);
    }

    pub fn exec(&self, sql: &str, args: impl rusqlite::Params) {
        assert!(
            self.sql.execute(sql, args).unwrap() > 0,
            "一列都沒動：{sql}"
        );
    }

    /// 現在的資料檔另存一份：在副本上跑會改資料的指令，這份不變。
    pub fn exec_copy(&self, to: &std::path::Path) {
        let to = to.to_str().unwrap();
        self.sql.execute("VACUUM INTO ?1", [to]).unwrap();
    }

    /// 這件的產出資料夾（建好、登記好）。
    pub fn output_dir(&self, job: JobId) -> PathBuf {
        let dir = self.dir.join("outputs").join(job.to_string());
        std::fs::create_dir_all(&dir).unwrap();
        self.put(
            "outputs",
            json!({"job_id": job, "dir": dir.to_str().unwrap(), "at": self.time()}),
        );
        dir
    }

    /// 放一個檔，檔案時間也寫死。
    pub fn file(&self, job: JobId, name: &str, body: &[u8]) {
        let path = self.output_dir(job).join(name);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(&path, body).unwrap();
        let at = UNIX_EPOCH + Duration::from_millis(self.time() as u64);
        let file = std::fs::File::options().write(true).open(&path).unwrap();
        file.set_modified(at).unwrap();
    }

    /// 第 `n` 版示意圖：手機、桌機各一張（圖檔也放好）。
    pub fn mockup(&self, job: JobId, n: i64, names: [&str; 2]) {
        let sha = "0".repeat(64);
        let images = json!([
            {"name": names[0], "sha": sha, "w": 240, "h": 400},
            {"name": names[1], "sha": sha, "w": 640, "h": 400},
        ]);
        self.put("mockups", json!({"job_id": job, "n": n, "run": 1, "images": images.to_string(), "sha": sha, "at": self.time()}));
        for (name, body) in names.into_iter().zip([PHONE, DESKTOP]) {
            self.file(job, &format!("mockups/{n}/{name}"), body);
        }
    }

    pub fn question(&self, job: JobId, run: u64, text: &str, options: Value, due: Option<Millis>) {
        let default = options[0]["key"].as_str().unwrap_or("a").to_string();
        self.put("questions", json!({
            "job_id": job, "run": run, "question": text, "default_answer": default, "undoable": 1, "due_at": due,
            "asked_at": self.time(), "options": options.to_string(), "context": "兩種都做得到，差在誰要用。",
        }));
    }

    /// 借給一個工人；期限在 `NOW` 之後。
    pub fn lend(&self, job: JobId) {
        self.ledger(
            job,
            Ledger::Lend {
                worker: format!("foreman-job-{job}.service"),
                lease_until: NOW + 60_000,
                proc: None,
            },
        );
    }

    pub fn ledger(&self, job: JobId, write: Ledger) {
        let run = self.run(job);
        assert!(self.h.ledger(LedgerAct { job, run, write }).unwrap());
    }

    /// 開一件大工作，走到開子工作那格、開出這幾件（每件一個關卡，核准就做完）。
    pub fn parent(&mut self, key: &'static str, title: &str, kids: &[&str]) -> (JobId, Vec<JobId>) {
        use super::store_common::{KID, WALK, child};
        let walk = WALK
            .replace("[facts.ui]", "[facts.touches_ui]")
            .replace("fact = \"ui\"", "fact = \"touches_ui\"");
        let job = self.open_with(key, title, &walk, true, |j| {
            j.given = BTreeMap::from([fact_bool("touches_ui", false)]);
        });
        let list = kids.iter().map(|k| child(k)).collect();
        self.event(job, passed(self.run(job), Some(list)), P);
        self.approve(job);
        let effect = self
            .reader
            .open_effects()
            .unwrap()
            .into_iter()
            .find(|e| e.job == job && matches!(e.effect, Ok(Effect::OpenChildren { .. })))
            .unwrap()
            .id;
        let children = kids
            .iter()
            .map(|k| NewChild {
                title: Words::new(k).unwrap(),
                snapshot: snapshot_of(KID, "做一件事"),
                given: BTreeMap::new(),
            })
            .collect();
        let run = self.run(job);
        let opened = self
            .h
            .open_children(OpenChildren {
                effect,
                parent: job,
                run,
                children,
            })
            .unwrap();
        let foreman::store::Opened::Opened(ids) = opened else {
            panic!("子工作沒開成：{opened:?}");
        };
        (job, ids)
    }

    /// 小事清單上的一件：交剩下的事的那件工作照樣走完。專案登記過才收得進清單，所以另外放一個專案。
    fn small_things(&mut self) {
        self.at(470);
        let list = vec![left("說明頁的連結少一個字", "ai", "補上")];
        let name = "docs".to_string();
        let project = foreman::store::Project {
            name: name.clone(),
            path: "/work/docs".to_string(),
            remote: None,
            branch: "main".to_string(),
            checks: None,
            ui_paths: None,
            lessons: None,
            pick: None,
            pr_title: None,
            keep_running: None,
            only_you: None,
            merge_behind: false,
        };
        self.h.set_project(project, By::Cli).unwrap();
        let id = self.wrap_in("small_thing", "說明頁換成新的網址", list, |job| {
            job.project = name;
        });
        let item = self.reader.leftovers(id).unwrap()[0].id;
        let done = self.h.leftover(LeftoverWrite::Open { item }).unwrap();
        assert!(matches!(done, LeftoverDone::Listed { .. }), "{done:?}");
    }

    /// 每一種情況各一件。
    pub fn full(test: &str) -> World {
        let mut w = World::empty(test);
        w.gates();
        w.stuck();
        w.going();
        w.resting();
        w.pressing();
        w.upgrading();
        w.page();
        w.merging();
        w.wrapping();
        w.small_fix();
        w.after_merge();
        w.through();
        w.look_at_ci();
        w.leads();
        w.publish_lead();
        w.waiting_outside();
        w.small_things();
        w.see_conclusion();
        w
    }

    /// 統籌的步驟表：〔升級成子專案〕另開的那件照它走。
    fn publish_lead(&self) {
        let table = "format = 12\nname = \"lead\"\ntitle = \"統籌\"\n\n[[step]]\nid = \"run\"\nkind = \"children\"\nopen = true\n";
        self.publish(snapshot_of(table, "做一件事"));
    }

    /// 按過〔做到好〕的一件，停在合併：審的 AI 說要先給你看。跟 `merging` 一樣開在最後面。
    fn through(&mut self) {
        self.at(310);
        let id = self.open_with(
            "through_merge",
            "登入頁多一顆記住我",
            THROUGH_FLOW,
            true,
            |j| {
                j.given.extend([
                    ("guarded".to_string(), Fact::Str(String::new())),
                    fact_bool("outside", false),
                ]);
            },
        );
        let items = ["下次打開不用再登入", "登出之後就不記得"];
        self.pass(
            id,
            criteria(&items),
            json!({"want": "登入頁多一顆〔記住我〕"}),
        );
        self.at(300);
        let seen = readable(self.reader.job(id).unwrap().unwrap()).row.version;
        let act = GrantAct {
            job: id,
            what: GrantWhat::Through,
            on: true,
            head: None,
            actor: Actor::Web { seen },
            check: None,
        };
        self.h.grant(act).unwrap();
        self.approve(id);
        self.at(200);
        self.pass(id, Report::default(), json!({}));
        self.pr(id, 67, "mergeable", 60);
        self.exec("UPDATE prs SET latest = 1 WHERE job_id = ?1", [id]);
        self.at(5);
        let said = json!({"look_first": "改到登入檢查"});
        self.pass(id, judged(&[Verdict::Met, Verdict::Met]), said);
    }

    /// 合併那一段的三件：缺的只是你按〔合併〕、等檢查時有人在 GitHub 上先合了、停在合併但原因是別的。
    /// 開在最後面：前面幾件的編號別處寫死了（`web-check.mjs`、`web_fixtures_shape.rs`）。
    fn merging(&mut self) {
        self.at(460);
        for (key, title, pr, state, stuck) in [
            (
                "merge_unpressed",
                "書目頁的封面改成點得開",
                62,
                "mergeable",
                Some(format!(
                    "{NOT_PRESSED}，不知道你看過的是哪一版，所以先不合：在新首頁這件的面板按〔合併〕就會接著合；PR #62"
                )),
            ),
            ("merge_outside", "搜尋框記得上次打的字", 63, "merged", None),
            (
                "merge_other",
                "門市頁的地圖改成靜態圖",
                64,
                "mergeable",
                Some(
                    "PR #64 在 GitHub 上被關掉了，沒有合併；要接著做請在 GitHub 上重新打開再按重試"
                        .to_string(),
                ),
            ),
        ] {
            let id = self.open(key, title, MERGE_FLOW, true);
            self.pass(id, Report::default(), json!({}));
            self.pass(id, Report::default(), json!({}));
            if let Some(reason) = stuck {
                // 還沒有 PR 那一列時核准才走得到合併那格（有了就要帶看到哪一版）。
                self.approve(id);
                let run = self.run(id);
                self.event(id, Event::Broken { run, reason }, P);
            }
            self.pr(id, pr, state, 455);
            if key == "merge_unpressed" {
                self.local_only(id);
            }
        }
    }

    /// 程式合併了、停在收尾：交了兩件剩下的事，都還沒處理。跟 `merging` 一樣開在最後面。
    fn wrapping(&mut self) {
        self.at(440);
        let list = vec![
            left("示意圖要不要換成新的", "you", "換，照現在的畫面重畫"),
            left("存檔被擋下時的提示寫錯", "ai", "照畫面上剩下什麼寫"),
        ];
        self.wrap("wrap_up", "後台店內配置頁改版", list);
    }

    /// 一件程式合併了、交了 `list` 這幾件剩下的事、停在收尾的。
    pub fn wrap(&mut self, key: &'static str, title: &str, list: Vec<SaidLeftover>) -> JobId {
        self.wrap_in(key, title, list, |_| {})
    }

    fn wrap_in(
        &mut self,
        key: &'static str,
        title: &str,
        list: Vec<SaidLeftover>,
        edit: impl FnOnce(&mut NewJob),
    ) -> JobId {
        let id = self.open_with(key, title, WRAP_FLOW, true, edit);
        let said = Some(Said::Gave(Gave {
            leftovers: Some(list),
            prevent: Some(Box::new(super::store_common::no_lesson())),
            ..Gave::default()
        }));
        let event = passed(self.run(id), None);
        self.h
            .apply(Act {
                said,
                ..Act::new(id, event, P)
            })
            .unwrap();
        id
    }

    /// 停下的原因與〔跳過〕〔暫停〕〔放棄〕各種該有不該有的。跟 `merging` 一樣開在最後面。
    fn after_merge(&mut self) {
        self.at(420);
        for (key, title, table) in [
            ("merging_now", "搜尋結果記得捲到哪", AFTER_FLOW),
            ("handing_off", "書封載入前先放灰底", AFTER_FLOW),
            ("handoff_stuck", "活動頁的倒數改成整點換", AFTER_FLOW),
            ("cleanup_stuck", "會員頁的生日可以改一次", AFTER_FLOW),
            ("old_stuck", "訂單編號可以整串複製", AFTER_OLD),
            ("cleanup_unmerged", "會員頁的電話可以改", AFTER_FLOW),
            ("cleanup_unmerged_bare", "會員頁的暱稱可以改", AFTER_FLOW),
            ("cleanup_unseen", "會員頁的地址可以改", AFTER_FLOW),
        ] {
            let id = self.open(key, title, table, true);
            if key == "merging_now" {
                continue;
            }
            self.pass(id, Report::default(), json!({}));
            if key.starts_with("cleanup_") && key != "cleanup_unmerged_bare" {
                let said = Some(Said::Gave(Gave {
                    leftovers: Some(vec![left("說明頁的截圖要重拍", "you", "照新畫面重拍")]),
                    prevent: Some(Box::new(super::store_common::no_lesson())),
                    ..Gave::default()
                }));
                let event = passed(self.run(id), None);
                let act = Act::new(id, event, P);
                self.h.apply(Act { said, ..act }).unwrap();
            }
            if key != "handing_off" {
                let reason = match key {
                    "cleanup_stuck" => "GitHub 上的分支刪不掉：分支設了保護",
                    // 照收尾程式真的寫的那幾句（`cleanup.rs`）。
                    "cleanup_unmerged" => {
                        "GitHub 上還沒合併：紀錄寫 PR #41 已經合併，GitHub 上卻還開著。分支和資料夾都沒有刪。\n到 GitHub 看這張 PR：要合就在那裡合併，再按重試；不要了就按放棄。"
                    }
                    "cleanup_unmerged_bare" => {
                        "GitHub 上還沒合併：GitHub 上找不到 PR #42。分支和資料夾都沒有刪。\n按放棄、另開一件；還沒推的改動會推到這件的分支，推不了就留在資料夾裡，找得回來。"
                    }
                    "cleanup_unseen" => {
                        "問不到 GitHub 合併了沒：gh 沒登入：在這台機器的終端機跑 gh auth login，登入後按重試。分支和資料夾都沒有刪。"
                    }
                    _ => "逾時：這一格跑了 60 分鐘沒交回",
                };
                let (run, reason) = (self.run(id), reason.to_string());
                self.event(id, Event::Broken { run, reason }, P);
            }
        }
        // 審程式只有看不出來：沒退回過，直接停下。
        let id = self.open("cant_tell", "手機上的書單改成兩欄", FLOW, true);
        let items = ["書單頁桌機寬度排成兩欄", "手機上看起來不擠"];
        self.pass(id, criteria(&items), json!({}));
        self.approve(id);
        self.pass(id, Report::default(), json!({}));
        let unsure = judged(&[Verdict::Met, Verdict::CantTell]);
        self.pass(id, unsure, json!({}));
        // 還在做、停著的，PR 已經在 GitHub 上被合掉。
        for (key, title, n) in [
            ("working_merged", "書單封面改用小圖", 65),
            ("paused_merged", "結帳頁的備註欄加長", 66),
        ] {
            let id = self.open(key, title, FLOW, true);
            self.pr(id, n, "merged", 415);
            if key == "paused_merged" {
                self.shelve(id, Shelf::Paused);
            }
        }
        // 做到一半移到「暫停」、又拉回本週，還沒按開始。
        let id = self.open("halted", "通知信改成每天一封", FLOW, true);
        self.shelve(id, Shelf::Paused);
        self.shelve(id, Shelf::ThisWeek);
    }

    /// 小修流程的四件：等你按開始、改太多行、改到畫面、改到 GitHub 自動檢查設定後按過〔移交編輯器〕。跟 `merging` 一樣開在最後面。
    fn small_fix(&mut self) {
        self.at(430);
        let id = self.open("confirm_start", "匯出的欄名寫錯", START_FLOW, true);
        self.pass(
            id,
            criteria(&["匯出一次，第三欄標題是「完成日」", "測試 test_export 會過"]),
            json!({
                "want": "匯出的檔第三欄寫成「完成曰」，改成「完成日」",
                "not_doing": "不動欄的順序，不改舊的匯出檔",
                "outcome": "重新匯出，第三欄的標題是「完成日」",
            }),
        );
        self.text(
            id,
            1,
            "direction",
            "你要的：匯出的檔第三欄寫成「完成曰」，改成「完成日」。\n",
        );
        for (key, title, lines, outside, why) in [
            (
                "over_size",
                "訂單匯出加上門市電話",
                214,
                false,
                "這次共改了 214 行（加的與刪的都算）",
            ),
            (
                "outside",
                "搜尋沒結果時的那句話改清楚",
                12,
                true,
                "改到畫面：web/search.html。還沒推上 GitHub",
            ),
            (
                "outside_paused",
                "自動檢查多跑一支測試",
                6,
                true,
                "改到 GitHub 自動檢查的設定：.github/workflows/ci.yml。推上去 GitHub 就可能照新的跑，所以還沒推",
            ),
        ] {
            self.at(420);
            let id = self.open(key, title, SCOPE_FLOW, true);
            // 收回改動是程式算的，AI 最後那句問的是別的事：卡上不能拿來當「在問什麼」。
            self.pass(
                id,
                Report::default(),
                json!({"asks": "要不要順便改檔名？", "did": "改好了"}),
            );
            let run = self.run(id);
            let b = format!("foreman/1209-{id}");
            let dir = format!("/srv/foreman/foreman.db-repos/j{id}");
            let note = format!("{why}\n分支 {b}，在 {dir}\ngit -C /srv/repo fetch {dir} {b}:{b}");
            let facts = BTreeMap::from([
                ("changed_lines".to_string(), Fact::Int(lines)),
                fact_bool("outside", outside),
                ("scope_note".to_string(), Fact::Str(note)),
            ]);
            self.event(
                id,
                Event::Passed {
                    run,
                    facts,
                    children: None,
                    report: Report::default(),
                },
                P,
            );
            if key == "outside_paused" {
                self.shelve(id, Shelf::Paused);
            }
        }
    }

    /// 兩件統籌工作：底下全部結束的（AI 看過，最後一件在它看的途中才結束），與底下還有在做的（AI 排了下次幾點再看）。
    /// 跟 `merging` 一樣開在最後面。
    fn leads(&mut self) {
        for (key, title, all) in [
            ("lead_done", "門市庫存上線", true),
            ("lead_going", "會員中心改版", false),
        ] {
            self.at(405);
            let lead = self.open(key, title, LEAD_FLOW, true);
            let kids = ["書目頁", "搜尋結果", "每小時抓一次"].map(|k| {
                let kid = NewJob {
                    snapshot: snapshot_of(super::store_common::KID, "做一件事"),
                    given: BTreeMap::new(),
                    opening: Opening::StartNow,
                    ..new_job(&format!("{title}：{k}"))
                };
                self.h.open_job_under(kid, Some(lead)).unwrap()
            });
            self.at(300);
            self.approve(kids[0]);
            self.event(lead, Event::Wake { why: Vec::new() }, P);
            let row = readable(self.reader.job(lead).unwrap().unwrap()).row;
            let seen = self.reader.wake_facts(ago(300), &row).unwrap().seen;
            self.at(125);
            if all {
                self.approve(kids[1]);
                let reason = Words::new("先不做").unwrap();
                self.mv(kids[2], Move::Drop { reason });
            }
            self.at(120);
            let look = Event::WakeDone {
                run: row.job.wake.run.unwrap(),
                seen,
                judged: "書目頁合併了，其他兩件照排的走。".to_string(),
                memo: String::new(),
                cut: false,
                next_at: (!all).then_some(NOW + 60 * 60_000),
                next_bad: None,
                add: Vec::new(),
                may_add: false,
            };
            self.event(lead, look, P);
        }
    }

    /// 一般工作改到 `.github/`，停在推上去前看一眼：改了一個、新加一個，全文比卡上放得下的長。開在最後面。
    fn look_at_ci(&mut self) {
        self.at(410);
        let id = self.open("ci_files", "測試沒過時通知群組", LOOK_FLOW, true);
        self.pass(
            id,
            Report::default(),
            json!({
                "want": "測試沒過時，群組裡馬上看得到",
                "asks": "要不要順便改檔名？",
                "changes": "測試那份多一步：沒過時發一則通知到群組，要用到群組的金鑰。另外新加一份每天半夜跑的測試。",
            }),
        );
        let run = self.run(id);
        let night: Vec<String> = (1..=48)
            .map(|n| match n {
                1 => "name: 每天半夜跑一次".to_string(),
                2 => "on:".to_string(),
                3 => "  schedule:".to_string(),
                4 => "    - cron: '0 18 * * *'".to_string(),
                5 => "permissions: write-all".to_string(),
                6 => "jobs:".to_string(),
                _ => format!("  # 第 {n} 行 <b>原字</b>"),
            })
            .collect();
        let (test, nightly) = (
            ".github/workflows/test.yml",
            ".github/workflows/nightly.yml",
        );
        let diff = format!(
            "diff --git a/{nightly} b/{nightly}\nnew file mode 100644\n--- /dev/null\n+++ b/{nightly}\n@@ -0,0 +1,48 @@\n+{}\n\
             diff --git a/{test} b/{test}\n--- a/{test}\n+++ b/{test}\n@@ -29,3 +29,5 @@ jobs:\n       - run: npm test\n\
             -        timeout-minutes: 5\n+        env:\n+          CHAT_WEBHOOK: ${{{{ secrets.CHAT_WEBHOOK }}}}\n+        timeout-minutes: 9\n       - run: npm run build\n",
            night.join("\n+"),
        );
        let file = |path: &str, what: &str, add, del| CiFile {
            path: path.to_string(),
            what: what.to_string(),
            add,
            del,
            main_too: false,
            binary: false,
        };
        let hot = |path: &str, line, text: &str| CiHot {
            path: path.to_string(),
            line,
            text: text.to_string(),
            gone: false,
        };
        let note = CiNote {
            print: "ab".to_string(),
            files: vec![file(nightly, "added", 48, 0), file(test, "changed", 3, 1)],
            hot: vec![
                hot(nightly, 5, "permissions: write-all"),
                hot(
                    test,
                    31,
                    "          CHAT_WEBHOOK: ${{ secrets.CHAT_WEBHOOK }}",
                ),
            ],
            hot_more: 0,
            diff,
            cut_lines: 0,
        };
        self.event(
            id,
            Event::Passed {
                run,
                facts: BTreeMap::from([("ci_files".to_string(), Fact::Str("ab".to_string()))]),
                children: None,
                report: Report::default(),
            },
            P,
        );
        let body = serde_json::to_string(&note).unwrap();
        self.text(id, i64::try_from(run).unwrap(), "ci_files", &body);
    }

    /// 討論寫好結論，停下等你看過才收：一件還沒看過，一件在編輯器裡看過了。開在最後面。
    fn see_conclusion(&mut self) {
        self.concluded("conclusion", "搜尋要不要換引擎");
        let id = self.concluded("conclusion_seen", "首頁要不要放暢銷榜");
        self.at(380);
        let seen = foreman::store::SeenWrite {
            job: id,
            n: 1,
            said: "可以，就這樣".to_string(),
        };
        self.h.conclusion_seen(seen).unwrap();
    }

    fn concluded(&mut self, key: &'static str, title: &str) -> JobId {
        self.at(400);
        let id = self.open(key, title, SEE_FLOW, true);
        self.pass(
            id,
            Report::default(),
            json!({"want": "決定搜尋要不要換引擎", "delivered": "先不換，把排序改好就夠"}),
        );
        self.text(
            id,
            1,
            "handoff",
            "先不換引擎：慢的是排序那段，改好就夠快。\n",
        );
        id
    }

    /// 停在各種關卡的。
    fn gates(&mut self) {
        self.at(2_000);
        let id = self.open("approve_plan", "待辦清單加匯出指令", FLOW, true);
        self.at(95);
        self.pass(
            id,
            criteria(&[
                "匯出的表格打得開",
                "中文不會變亂碼",
                "沒有待辦時也匯得出空表格",
            ]),
            json!({
                "asks": "匯出指令的計畫寫好了：只加 CSV 一種，要核准嗎？",
                "want": "待辦清單能帶走，給沒裝這個工具的人看",
                "how": ["加一個匯出指令", "照畫面上的順序寫成 CSV", "補一支打開匯出檔的測試"],
                "not_doing": "不做 Excel 格式，也不做排程寄信",
                "review_note": "審了一輪，沒有剩下的問題",
                "outcome": "打一行指令，資料夾裡多一個表格檔",
                "did": "寫好計畫，列了三條完成條件",
            }),
        );
        self.text(id, 1, "plan", "# 計畫\n\n- 加一個匯出指令\n- 只做 CSV\n\n| 欄 | 放什麼 |\n|---|---|\n| 標題 | 原字 |\n\n測試資料裡有一筆書名是 <script>alert(1)</script>，要照原字顯示。\n");
        self.text(
            id,
            1,
            "review",
            "審了一輪。\n\n1. 檔名撞到時會不會蓋掉：計畫寫了加編號。\n",
        );
        self.exec("UPDATE jobs SET risk_why = '只加一個指令，不動既有的', version = version + 1 WHERE id = ?1", [id]);
        self.put("seen", json!({"job_id": id, "at": ago(90)}));

        self.at(1_900);
        let id = self.open("snoozed", "匯入時先檢查重複的", FLOW, true);
        self.at(300);
        self.pass(
            id,
            criteria(&["重複的不會匯進兩次"]),
            json!({"asks": "匯入前先比對標題，重複的先問你，要核准嗎？"}),
        );
        self.put("snoozes", json!({"job_id": id, "until": NOW + 5 * 3_600_000, "on_news": 0, "pressed_at": ago(60)}));

        // 選「有新動靜再說」收著的：按下之後這件沒變過，照樣收著。只有不擋 AI 的類別能這樣收，所以停在合併。
        self.at(1_850);
        let id = self.open("snoozed_news", "匯入完寄一封通知信", FLOW, true);
        self.pass(
            id,
            criteria(&["匯入完收得到信"]),
            json!({"asks": "計畫寫好了：匯入完寄一封信，要核准嗎？"}),
        );
        self.at(800);
        self.approve(id);
        self.pass(id, Report::default(), json!({}));
        self.at(310);
        self.pass(
            id,
            judged(&[Verdict::Met]),
            json!({"asks": "完成條件做到了，要合併嗎？", "delivered": "匯入完會寄一封信"}),
        );
        self.put(
            "snoozes",
            json!({"job_id": id, "until": null, "on_news": 1, "pressed_at": ago(50)}),
        );

        self.at(1_800);
        let id = self.open("merge", "首頁的圖延後載入", FLOW, true);
        self.pass(
            id,
            criteria(&["首頁第一屏在 2 秒內出現", "往下捲時圖會補上"]),
            json!({
                "asks": "計畫寫好了：第一屏以外的圖捲到才載，要核准嗎？",
                "intended": "首頁一打開就看得到第一屏，不用等下面的圖",
            }),
        );
        self.text(id, 1, "plan", "# 計畫\n\n第一屏以外的圖，捲到附近才載。\n");
        self.at(1_700);
        self.approve(id);
        self.at(1_000);
        self.pass(id, Report::default(), json!({}));
        self.mockup(id, 1, ["phone.png", "desktop.png"]);
        self.at(600);
        self.mockup(id, 2, ["phone-v2.png", "desktop-v2.png"]);
        self.at(50);
        let run = self.run(id) as i64;
        self.pass(
            id,
            judged(&[Verdict::Met, Verdict::Met]),
            json!({
                "asks": "兩條完成條件都做到了，檢查也過了，要合併嗎？",
                "changes": "首頁的圖改成捲到才載，其他頁不動",
                "checks": "本機 214 個測試都過，量了三次第一屏 1.6 秒",
                "delivered": "第一屏從 2.8 秒變 1.6 秒，往下捲時圖會補上",
                "did": "照兩條完成條件逐條看過，都做到了",
            }),
        );
        self.text(id, run, "review", "審了一輪，沒有剩下的問題。\n");
        self.pr(id, 58, "mergeable", 48);
        self.local_only(id);
        self.put(
            "grants",
            json!({"job_id": id, "what": "plan", "given": 1, "actor": "web", "at": ago(1_700)}),
        );
        for (run, skipped, at) in [(run - 1, "[]", 400), (run, r#"["home::slow_network"]"#, 49)] {
            self.put("checks", json!({
                "job_id": id, "run": run, "place": "local", "total": 214, "red": "[]", "skipped": skipped,
                "flaky": "[\"home::scroll_twice\"]", "at": ago(at),
                "head": "abc123", "full": 1, "script_changed": 0, "outcome": "passed",
            }));
        }
        self.at(45);
        self.file(
            id,
            "README.md",
            "# 量到的\n\n- 改前 2.8 秒\n- 改後 1.6 秒\n".as_bytes(),
        );
        self.file(
            id,
            "載入時間.csv",
            "頁面,改前秒數,改後秒數\n首頁,2.8,1.6\n書目頁,3.1,3.1\n".as_bytes(),
        );
        self.file(id, "before-after.png", DESKTOP);

        // 合併頁、完成條件逐條判過之後你又改了一版：逐條結果是照第 1 版判的，面板要說。
        self.at(1_750);
        let id = self.open("merge_edited", "書目頁的價格改成含稅", FLOW, true);
        self.pass(
            id,
            criteria(&["書目頁的價格含稅", "購物車的總價不變"]),
            json!({"asks": "計畫寫好了：書目頁價格改成含稅，要核准嗎？"}),
        );
        self.approve(id);
        self.at(1_200);
        self.pass(id, Report::default(), json!({}));
        self.at(400);
        self.pass(
            id,
            judged(&[Verdict::Met, Verdict::Met]),
            json!({"asks": "兩條都做到了，要合併嗎？", "delivered": "書目頁的價格含稅了"}),
        );
        self.pr(id, 59, "mergeable", 300);
        self.at(60);
        let seen = readable(self.reader.job(id).unwrap().unwrap()).row.version;
        let event = Event::SetCriteria {
            items: vec![
                "書目頁與搜尋結果的價格都含稅".to_string(),
                "購物車的總價不變".to_string(),
            ],
            why: "搜尋結果也有價格".to_string(),
        };
        self.event(id, event, Actor::Web { seen });

        self.at(1_600);
        let id = self.open_with("start", "搜尋結果加上庫存", FLOW, true, |j| {
            j.given
                .extend([fact_bool("hold", true), fact_bool("touches_ui", true)]);
            j.stream = Words::new("找書");
            j.project = "findmybook".to_string();
        });
        self.pass(
            id,
            criteria(&["每一列都看得到有沒有庫存"]),
            json!({"intended": "找書時直接看得到哪家店有"}),
        );
        self.at(500);
        self.approve(id);

        for (key, title, ask, says) in [
            (
                "mockup",
                "會員頁換新版面",
                "mockup",
                "示意圖畫好了：點數放最上面，這樣可以嗎？",
            ),
            (
                "first_take",
                "量搜尋一次要幾秒",
                "first_take",
                "量好了，中位數 1.2 秒，這樣可以嗎？",
            ),
            (
                "confirm_direction",
                "書評匯入改成每天一次",
                "confirm_direction",
                "我讀成：每天半夜匯入一次就好，不用即時，對嗎？",
            ),
            (
                "gate_unknown",
                "整理舊的設定檔",
                "",
                "設定檔整理好了，要接著刪掉舊的嗎？",
            ),
        ] {
            self.at(1_500);
            let table = one_gate(&format!("stop-{key}").replace('_', "-"), ask);
            let id = self.open_with(key, title, &table, true, |j| {
                if key == "first_take" {
                    j.brief.about = Words::new("量三次取中位數，用正式環境的書目。");
                }
            });
            self.at(240);
            self.pass(
                id,
                Report::default(),
                json!({
                    "asks": says,
                    "want": "照你說的那樣做",
                    "outcome": "做完看得到新的樣子",
                }),
            );
            if key == "mockup" {
                self.mockup(id, 1, ["phone.png", "desktop.png"]);
            }
            if key == "first_take" {
                let take =
                    "三次是 1.2、1.3、1.2 秒，中位數 1.2 秒。\n\n表在產出資料夾的 搜尋秒數.csv。";
                self.text(id, 1, "take", take);
            }
        }
    }

    /// 卡住的：失敗、缺資料、子工作被取消、等的被取消、AI 不見了、讀不出來、附帶資料壞了。
    fn stuck(&mut self) {
        self.at(1_400);
        let id = self.open("failed", "價格欄位改成整數", FLOW, true);
        self.pass(
            id,
            criteria(&["舊的價格都換得過來", "畫面上的金額不變"]),
            json!({"asks": "價格改存整數，要核准嗎？"}),
        );
        self.at(1_300);
        self.approve(id);
        for at in [900, 200] {
            self.at(at);
            self.pass(id, Report::default(), json!({}));
            self.pass(
                id,
                judged(&[Verdict::NotMet, Verdict::CantTell]),
                json!({
                    "asks": "有兩筆舊的價格是空的，換不過來，要怎麼算？",
                    "did": "逐條看過，第一條沒做到",
                }),
            );
        }
        self.pr(id, 61, "draft", 210);
        // 另一個 AI 查過這次停下（失敗卡與 `job show` 的「另一個 AI」）；其他停下的照舊只排著（等著查）。
        self.at(195);
        self.checked(
            id,
            "兩筆舊價格本來就是空的，換整數時沒有規則可算；這次改動沒有弄丟資料。",
            "決定空的價格要算 0 還是先不上架，寫進完成條件再按〔重試〕。",
        );

        let id = self.open("broken", "每週報表改用新資料", FLOW, true);
        self.at(150);
        let run = self.run(id);
        self.event(
            id,
            Event::Broken {
                run,
                reason: "逾時：這一格跑了 60 分鐘沒交回".to_string(),
            },
            P,
        );

        // 控制程式自己停下（檢查那格沒做完），表裡寫了退回寫程式那格：能〔送回修正〕。
        self.at(145);
        let id = self.open("send_back", "書單匯出加上排序", BACK, true);
        self.pass(id, Report::default(), json!({}));
        let run = self.run(id);
        self.event(
            id,
            Event::Broken {
                run,
                reason: "第 2 格 checks：去背_同時十張 時好時壞\n第二次跑過了，第一次紅"
                    .to_string(),
            },
            P,
        );

        // 剛停下、另一個 AI 還在排隊查：查完可能由程式自己重跑，先放在做組、不算等你（`checking`）。
        // 上面幾件停得早，過了「最晚」還沒結果，照常列給你。
        self.at(8);
        let id = self.open("checking", "書單頁的封面改用小圖", FLOW, true);
        let run = self.run(id);
        self.at(5);
        self.event(
            id,
            Event::Broken {
                run,
                reason: "逾時：這一格跑了 60 分鐘沒交回".to_string(),
            },
            P,
        );

        self.at(1_200);
        let id = self.open("missing_fact", "結帳頁加發票欄", NEEDS_UI, true);
        self.at(220);
        self.pass(
            id,
            Report::default(),
            json!({"asks": "要不要先畫示意圖，看這件改不改畫面：發票欄會出現在結帳頁嗎？"}),
        );

        self.at(1_100);
        let (id, kids) = self.parent(
            "child_cancelled",
            "會員等級上線",
            &["會員等級的頁面", "會員等級的通知信", "會員等級的徽章"],
        );
        self.ids.insert("cancelled_child", kids[2]);
        self.at(700);
        self.approve(kids[0]);
        self.approve(kids[1]);
        self.at(120);
        self.mv(
            kids[2],
            Move::Drop {
                reason: Words::new("先不要，等會員系統上線再說").unwrap(),
            },
        );
        let run = self.run(id);
        self.event(id, Event::ChildrenDone { run, cancelled: 1 }, P);

        self.at(1_000);
        let gone = self.open("dropped", "舊首頁補暗色", FLOW, false);
        let id = self.open_with(
            "after_cancelled",
            "舊首頁的暗色圖示",
            FLOW,
            false,
            |j| j.after = vec![gone],
        );
        self.mv(id, Move::To(Shelf::ThisWeek));
        self.mv(id, Move::Start);
        self.at(110);
        self.mv(
            gone,
            Move::Drop {
                reason: Words::new("舊首頁要拿掉了").unwrap(),
            },
        );
        self.event(id, Event::AfterCancelled { count: 1 }, P);

        self.at(800);
        let id = self.open("ai_gone", "記錄檔自動清掉舊的", FLOW, true);
        self.lend(id);
        self.ledger(
            id,
            Ledger::Renew {
                lease_until: NOW + 60_000,
                last_output_at: Some(ago(70)),
                retry: None,
            },
        );
        self.at(40);
        self.ledger(id, Ledger::Gone);

        self.at(780);
        let id = self.open("unreadable", "通知信改版", FLOW, true);
        self.exec(
            "UPDATE jobs SET state = json_set(state, '$.status.kind', 'paused_by_hand'), version = version + 1 WHERE id = ?1",
            [id],
        );

        self.at(760);
        let id = self.open("bad_side", "門市頁加上營業時間", FLOW, true);
        self.at(130);
        self.pass(
            id,
            criteria(&["每家店都看得到今天開到幾點"]),
            json!({
                "asks": "營業時間從門市系統抓，要核准嗎？",
                "want": "出門前就知道那家店開到幾點",
                "how": 3,
            }),
        );
        self.put("mockups", json!({"job_id": id, "n": 1, "run": 1, "images": "{}", "sha": "0".repeat(64), "at": ago(130)}));
    }

    /// 在走的：在問你、在做、等子工作、等別件、做完。
    fn going(&mut self) {
        self.at(740);
        let id = self.open("choose", "待辦清單能匯出給別人", FLOW, true);
        self.lend(id);
        self.at(30);
        self.ledger(
            id,
            Ledger::Renew {
                lease_until: NOW + 60_000,
                last_output_at: Some(ago(30)),
                retry: None,
            },
        );
        let run = self.run(id);
        let both = json!([
            {"key": "csv", "text": "表格檔", "outcome": "Excel 打得開，對方不用裝東西", "recommended": true},
            {"key": "json", "text": "程式讀的格式", "outcome": null, "recommended": false},
        ]);
        self.question(id, run, "匯出成哪一種？", both, Some(NOW + 20 * 3_600_000));
        self.question(
            id,
            run,
            "做完的要不要一起匯出？",
            json!([
                {"key": "no", "text": "只匯還沒做的", "outcome": null, "recommended": true},
                {"key": "yes", "text": "全部匯出", "outcome": null, "recommended": false},
            ]),
            None,
        );
        self.say(id, run, json!({"asks": "有兩件事要你選"}));

        self.at(720);
        let id = self.open("working", "書單分享連結", FLOW, true);
        self.lend(id);
        self.ledger(
            id,
            Ledger::Renew {
                lease_until: NOW + 60_000,
                last_output_at: Some(ago(2)),
                retry: None,
            },
        );
        self.exec(
            "UPDATE runs SET doing = '在看現在的分享頁怎麼組網址' WHERE job_id = ?1",
            [id],
        );
        // AI 被擋下兩次：清單擋的、模型判斷擋的各一。
        self.put("denials", json!({
            "job_id": id, "run": self.run(id), "n": 3, "at": ago(700), "tool": "Bash", "what": "git push origin main",
            "layer": "list", "by": null, "rule": "push", "why": "推送由控制程式做"}));
        self.put(
            "denials",
            json!({
            "job_id": id, "run": self.run(id), "n": 8, "at": ago(5), "tool": "WebFetch", "what": "",
            "layer": "claude_code", "by": "auto_mode", "rule": null, "why": "會把書單送到外面"}),
        );
        self.stall_seen(id);
        let first = id;

        // 在做、已經有 PR（還在跑檢查）：卡上有〔檢查通過後自動合併〕。
        self.at(710);
        let id = self.open("going_pr", "購物車照加入時間排", FLOW, true);
        self.pass(
            id,
            criteria(&["剛加的那本在最上面"]),
            json!({"asks": "計畫寫好了：購物車照加入時間排，要核准嗎？"}),
        );
        self.approve(id);
        self.lend(id);
        self.pr(id, 61, "checking", 20);

        let (_, kids) = self.parent(
            "waiting_children",
            "門市庫存整批更新",
            &["北區門市", "南區門市"],
        );
        self.ids.insert("child", kids[1]);
        self.at(500);
        self.approve(kids[0]);

        self.at(700);
        let id = self.open_with("waiting", "分享連結加上到期日", FLOW, false, |j| {
            j.after = vec![first];
            j.not_before = Some(NOW + 86_400_000);
            j.brief.about = Words::new("等會員頁上線後再做，免得兩邊一起改到分享那段。");
        });
        self.mv(id, Move::To(Shelf::ThisWeek));
        self.mv(id, Move::Start);

        self.at(680);
        let id = self.open(
            "finished",
            "搜尋記得上次的條件",
            &one_gate("short", "approve_plan"),
            true,
        );
        self.pass(
            id,
            Report::default(),
            json!({"intended": "回來找書時不用重打一次條件"}),
        );
        self.approve(id);
        self.at(350);
        self.pass(
            id,
            Report::default(),
            json!({"delivered": "關掉再開，上次選的分類和排序都還在"}),
        );
    }

    /// 沒在走的：還沒按開始、還沒決定、以後、暫停、併進別件。
    /// 使用者放著等外部的：按〔結束等待〕才回來。
    fn waiting_outside(&mut self) {
        self.at(30);
        let id = self.open("waits_outside", "換一種定位器", FLOW, true);
        let on = WaitOn::Outside("設備到貨".to_string());
        let seen = self.version_of(id);
        self.h.wait(WaitWrite::Set { job: id, seen, on }).unwrap();
    }

    fn version_of(&self, id: JobId) -> i64 {
        match self.reader.job(id).unwrap().unwrap() {
            Read::Ok(r) => r.row.version,
            Read::Unreadable(u) => u.version,
        }
    }

    fn resting(&mut self) {
        self.at(660);
        let id = self.open(
            "not_started",
            "購物車顯示運費 <script>alert(1)</script>",
            FLOW,
            false,
        );
        self.mv(id, Move::To(Shelf::ThisWeek));
        self.open("undecided", "推薦書單每天換", FLOW, false);
        // 新工作按了〔併入…〕、還在等 10 秒（還能按〔復原〕）。
        let into = self.ids["finished"];
        let id = self.open("merge_held", "書單頁加上分享鈕", FLOW, false);
        let press = json!({"format": 4, "button": "B31", "action": "job_merge_into", "job": id, "version": 1,
            "check": null, "input": {"into": into, "know": "some", "depth": "gist"}});
        self.put(
            "held",
            json!({"job_id": id, "slot": format!("merge:{id}"), "press": press.to_string(),
            "at": NOW - 4_000, "due_at": NOW + 6_000}),
        );
        let id = self.open("later", "作者頁加上得獎紀錄", FLOW, false);
        self.mv(id, Move::To(Shelf::Later));
        let id = self.open("paused", "換掉舊的寄信服務", FLOW, true);
        self.mv(id, Move::To(Shelf::Paused));
        let into = self.ids["finished"];
        let id = self.open_with("merged", "搜尋條件不見了", FLOW, false, |j| {
            j.moved_from = Words::new("B-203");
        });
        self.exec(
            "UPDATE jobs SET about = '每次回來都要重選分類', version = version + 1 WHERE id = ?1",
            [id],
        );
        self.at(640);
        let title = Edit::Title(Words::new("搜尋條件要留著").unwrap());
        self.h.edit_job(EditAct::new(id, title, P)).unwrap();
        self.at(620);
        self.mv(id, Move::MergeInto { into });
    }

    /// 按鈕那幾支要的：方向確認那一關改得了風險、合併時檢查還在跑、停在沒寫退回到哪一步的關卡。
    fn pressing(&mut self) {
        self.at(600);
        let id = self.open_with("risk_low", "購物車頁改排法", DIR_RISK, true, |j| {
            j.given = BTreeMap::from([("risk".to_string(), Fact::Str("low".to_string()))]);
            j.brief.risk_why = Words::new("只改購物車頁的排法，不動結帳與付款");
        });
        self.at(590);
        self.pass(
            id,
            Report::default(),
            json!({
                "asks": "我讀成：購物車頁照加入的時間排，新的在上面，對嗎？",
                "want": "剛加的東西不用往下捲就看得到",
            }),
        );
        self.text(
            id,
            1,
            "direction",
            "# 方向\n\n購物車照加入時間排，新的在上面。\n",
        );

        self.at(580);
        let id = self.open("merge_checking", "書目頁的書封放大", FLOW, true);
        self.pass(
            id,
            criteria(&["書封點了會放大"]),
            json!({"asks": "計畫寫好了：書封點了放大，要核准嗎？"}),
        );
        self.approve(id);
        self.at(570);
        self.pass(id, Report::default(), json!({}));
        self.pass(
            id,
            judged(&[Verdict::Met]),
            json!({"asks": "做到了，要合併嗎？"}),
        );
        self.pr(id, 64, "checking", 560);

        // 選一個：第一題按了〔選項〕、還在等 10 秒（能按〔復原〕），第二題還能選。
        self.at(560);
        let id = self.open("choose_held", "匯出的檔名加上日期", FLOW, true);
        self.lend(id);
        let run = self.run(id);
        let pick = json!([
            {"key": "front", "text": "放檔名前面", "outcome": "照日期排得整齊", "recommended": true},
            {"key": "back", "text": "放檔名後面", "outcome": null, "recommended": false},
        ]);
        self.question(id, run, "日期放哪？", pick, Some(NOW + 20 * 3_600_000));
        let pick = json!([
            {"key": "dash", "text": "2026-12-18", "outcome": null, "recommended": true},
            {"key": "plain", "text": "20261218", "outcome": null, "recommended": false},
        ]);
        self.question(id, run, "日期怎麼寫？", pick, Some(NOW + 20 * 3_600_000));
        let first: i64 = self
            .sql
            .query_row(
                "SELECT min(id) FROM questions WHERE job_id = ?1",
                [id],
                |r| r.get(0),
            )
            .unwrap();
        let version = readable(self.reader.job(id).unwrap().unwrap()).row.version;
        let press = json!({"format": 4, "button": "B12", "action": "question_answer", "job": id, "version": version,
            "check": {"question": first, "text": "日期放哪？"}, "input": {"key": "front"}});
        self.put(
            "held",
            json!({"job_id": id, "slot": format!("question:{first}"), "press": press.to_string(),
            "at": NOW - 4_000, "due_at": NOW + 6_000}),
        );

        self.at(550);
        self.open_with(
            "no_reject_to",
            "先看一下就好",
            NO_REJECT_TO,
            true,
            |j| {
                j.given = BTreeMap::from([fact_bool("extra", false)]);
            },
        );

        // 開工作時就標高：同一顆畫成勾著的，取消勾是改成低。
        self.at(545);
        let id = self.open_with(
            "risk_high",
            "結帳頁的金額改排法",
            DIR_RISK,
            true,
            |j| {
                j.given = BTreeMap::from([("risk".to_string(), Fact::Str("high".to_string()))]);
                j.brief.risk_why = Words::new("會改到結帳頁的金額，算錯顧客會付錯錢");
            },
        );
        self.pass(
            id,
            Report::default(),
            json!({
                "asks": "我讀成：結帳頁的折扣移到總額上面，對嗎？",
                "want": "付錢前看得懂折扣扣在哪",
            }),
        );
        self.text(
            id,
            1,
            "direction",
            "# 方向\n\n結帳頁的折扣移到總額上面，算法不動。\n",
        );
    }

    pub fn publish(&self, snapshot: foreman_core::snapshot::Snapshot) -> foreman::store::Published {
        let p = Publish {
            snapshot,
            trial: false,
            why: Words::new("加一關").unwrap(),
        };
        self.h.publish_table(p, By::Cli).unwrap()
    }

    /// 發布一張小修的表：收完的工作拿回剩事時另開的那件照它走。
    pub fn publish_small_fix(&self) {
        let table = START_FLOW.replace("start-flow", "small-fix");
        self.publish(snapshot_of(&table, "做一件事"));
    }

    /// 改版：一張表發布第 2 版，改版工作停在先看那關（一件換新版接著走、一件退回重寫、一件拿不準、
    /// 一件存的狀態讀不出來被跳過）；另有一則沒看過、一則看過的系統通知。
    pub fn upgrading(&mut self) {
        self.at(500);
        self.publish(snapshot_of(TWEAK, "做一件事"));
        let mut olds = Vec::new();
        for (key, title) in [
            ("upgrade_on", "書目頁的作者連結改成可點"),
            ("upgrade_back", "搜尋頁加上庫存篩選"),
            ("upgrade_unsure", "新首頁分七件做完"),
            ("upgrade_skipped", "每週備份檢查"),
        ] {
            let id = self.open(key, title, TWEAK, true);
            self.pass(id, Report::default(), json!({"asks": "寫好了，要核准嗎？"}));
            olds.push(id);
        }
        let spoiled = olds.pop().unwrap();
        self.exec(
            r#"UPDATE jobs SET state = '{"x":1}', version = version + 1 WHERE id = ?1"#,
            [spoiled],
        );
        let raw = match self.reader.job(spoiled).unwrap().unwrap() {
            Read::Unreadable(u) => u.error.to_string(),
            Read::Ok(_) => panic!("工作 {spoiled} 弄壞了還讀得出來"),
        };
        self.publish(upgrade_snapshot());
        self.at(480);
        let up = match self.publish(snapshot_of(&tweak_two(), "做一件事")).upgrade {
            UpgradeOpening::Opened { job, .. } => job,
            other => panic!("沒開改版工作：{other:?}"),
        };
        self.ids.insert("upgrade", up);
        self.pass(up, Report::default(), json!({})); // wait 那格（一般改版一進就過）
        let items = olds
            .iter()
            .map(|&id| {
                let r = readable(self.reader.job(id).unwrap().unwrap());
                NewItem {
                    target: id,
                    from_version: 1,
                    from_fp: r.row.fingerprint,
                    cell: Some("ok".to_string()),
                    listed: r.row.job,
                    running: false,
                    problem: None,
                }
            })
            .collect();
        let list = UpgradeWrite::List {
            job: up,
            run: self.run(up),
            items,
            skipped: vec![Skipped {
                job: spoiled,
                title: "每週備份檢查".to_string(),
                raw,
            }],
            summary: None,
            judge: 3,
        };
        self.h.upgrade(list).unwrap();
        self.at(470);
        self.pass(up, Report::default(), json!({})); // judge 那格
        let said =
            |target, verdict, back_to: Option<&str>, reason: &str, choices: Option<Value>| {
                ItemVerdict {
                    target,
                    verdict,
                    back_to: back_to.map(str::to_string),
                    reason: reason.to_string(),
                    choices: choices.map(|c| c.to_string()),
                    problem: None,
                }
            };
        let entry = {
            let job = readable(self.reader.job(up).unwrap().unwrap()).row.job;
            let Status::Running { step, .. } = job.status else {
                panic!("改版工作沒停在 check：{:?}", job.status)
            };
            job.entries[&step]
        };
        let check = UpgradeWrite::Check {
            job: up,
            run: self.run(up),
            entry,
            failed: Vec::new(),
            verdicts: vec![
                said(
                    olds[0],
                    "move_on",
                    None,
                    "核准那關沒變，換過去接著等你核准。",
                    None,
                ),
                said(
                    olds[1],
                    "move_back",
                    Some("code"),
                    "新版寫程式要先跑測試，退回去重寫一次。",
                    None,
                ),
                said(
                    olds[2],
                    "unsure",
                    None,
                    "新版多一輪審查，這件已經寫好：要退回重寫，還是照舊版走完？",
                    Some(json!([
                        {"key": "again", "verdict": "move_back", "back_to": "code", "text": "退回重寫一次"},
                        {"key": "old", "verdict": "keep_old", "text": "照舊版走完"}
                    ])),
                ),
            ],
            summary: Some("寫程式之後多一格跑測試，審查改叫「審程式」".to_string()),
            result: CheckResult::Pass { stop: true },
        };
        self.h.upgrade(check).unwrap();

        // 系統通知（沒有所屬工作）：改版換完寫的那種；寫入那條由 `job_upgrade.rs` 測，這裡直接塞。
        self.put("reports", json!({
            "title": "步驟表「改程式」第 6 版換好了：2 件換過去、1 件照舊版",
            "gist": "審查前先跑測試。這次 AI 判完直接換、沒停下等你；換錯了，還沒做完也還沒合併的可以換回。",
            "body": "步驟表「改程式」第 5 版 → 第 6 版：審查前先跑測試。\n\n換過去的：\n- 工作 7「首頁輪播換圖」：換新版接著走\n\n換錯了要換回舊版：在終端機打 foreman upgrade show 41（41 是這次改版工作的編號）。",
            "at": ago(300),
        }));
        self.put(
            "reports",
            json!({
                "title": "步驟表「改程式」第 5 版換好了：1 件換過去",
                "gist": "合併前多看一次示意圖。",
                "body": "步驟表「改程式」第 4 版 → 第 5 版：合併前多看一次示意圖。",
                "at": ago(2_000),
                "seen_at": ago(1_900),
            }),
        );
    }

    /// 頁面層的：帳號、系統提醒、上次按全部看過。
    fn page(&self) {
        self.sql
            .execute_batch(&format!(
                "INSERT INTO accounts VALUES ('main', NULL, NULL, NULL, {read});
                 INSERT INTO accounts VALUES ('spare', {stop}, {until}, '5 小時的額度用完了', {read});
                 INSERT INTO account_usage VALUES ('main', 'seven_day', 61, {week});
                 INSERT INTO account_usage VALUES ('main', 'five_hour', 23, {until});
                 INSERT INTO alerts (kind, subject, raw, since) VALUES ('account', 'spare', '帳號 spare 的 5 小時額度用完了，08:40 放開', {stop});
                 INSERT INTO alerts (kind, raw, since) VALUES ('upgrade', '新版起不來，照舊版跑：少了一個資料夾', {stop});
                 INSERT INTO alerts (kind, subject, raw, since, cleared_at) VALUES ('account', 'main', '已經放開的', 1, 2);
                 INSERT INTO web_state VALUES (1, 1, {stop}, {seen});",
                read = ago(5),
                stop = ago(55),
                until = NOW + 40 * 60_000,
                week = NOW + 3 * 86_400_000,
                seen = ago(400),
            ))
            .unwrap();
    }
}

pub fn criteria(items: &[&str]) -> Report {
    Report {
        criteria: Some(items.iter().map(ToString::to_string).collect()),
        judged: None,
    }
}

/// 照第 1 版逐條判。
fn judged(verdicts: &[Verdict]) -> Report {
    let checks = verdicts
        .iter()
        .map(|v| Check {
            verdict: *v,
            evidence: match v {
                Verdict::Met => "照著操作一次，看到了".to_string(),
                Verdict::NotMet => "有兩筆是空的，換不過來".to_string(),
                Verdict::CantTell => "前一條沒做到，這條還看不出來".to_string(),
            },
            by_checks: None,
        })
        .collect();
    Report {
        criteria: None,
        judged: Some(Judged { version: 1, checks }),
    }
}
