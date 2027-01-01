//! 避免再犯那幾支共用的起手：真的資料檔加巡查、沒有工人，工作往下走由測試直接送結果；補答打開了。
//! 步驟表是縮小版：名字跟正式的一樣（開工作照名字找現行版），格子只留測試要看的那幾個。
#![allow(clippy::unwrap_used, clippy::expect_used, dead_code)]

use super::leftovers_common::{self, T, engine, words};
use super::store_common::{self, passed, readable, snapshot_of};
use foreman::store::prevent_rows::{AnswerRow, Evidence, ItemRow, OwedRow, Prevented, SeenNew};
use foreman::store::said::{Gave, Said};
use foreman::store::{
    Act, Actor, By, JobId, Move, MoveAct, NewJob, Opening, PreventAct, PreventDone, PreventWrite,
    RuleAt, StoreError, Words,
};
use foreman_core::criteria::{Check, Judged, Report, Verdict};
use foreman_core::decide::{Event, Status};
use std::collections::BTreeMap;

/// 做一格 → 看過 → 交接 → 收尾。
pub const FLOW: &str = r#"format = 7
name = "flow"
title = "走一遍"
[[step]]
id = "work"
kind = "ai"
label = "實作"
prompt = "p/a.md"
[[step]]
id = "look"
kind = "gate"
title = "看一眼"
reject_to = "work"
[[step]]
id = "handoff"
kind = "ai"
label = "交接"
prompt = "p/a.md"
gives = ["handoff", "leftovers"]
[[step]]
id = "wrap-up"
kind = "gate"
title = "收尾"
ask = "wrap_up"
"#;

/// 只有一關、沒有交接那格的自訂步驟表；名字換成 `name`。
pub fn gate_only(name: &str) -> String {
    format!(
        "format = 4\nname = \"{name}\"\ntitle = \"一關\"\n[[step]]\nid = \"look\"\nkind = \"gate\"\ntitle = \"看\"\n"
    )
}

pub const LEAD: &str = r#"format = 12
name = "lead"
title = "統籌"
[[step]]
id = "run"
kind = "children"
open = true
"#;

/// 改程式的縮小版：交條件 → 核准（鎖條件）→ 審程式（逐條判）→ 交接 → 收尾。
pub const CODE: &str = r#"format = 7
name = "code-change"
title = "改程式"
[[step]]
id = "plan"
kind = "ai"
label = "寫計畫"
prompt = "p/a.md"
gives = ["plan"]
gives_criteria = true
[[step]]
id = "approve-plan"
kind = "gate"
title = "核准計畫"
ask = "approve_plan"
reject_to = "plan"
locks_criteria = true
[[step]]
id = "code-review"
kind = "ai"
label = "審程式"
prompt = "p/a.md"
gives = ["review"]
checks_criteria = true
[[step]]
id = "handoff"
kind = "ai"
label = "交接"
prompt = "p/a.md"
gives = ["handoff", "leftovers"]
[[step]]
id = "wrap-up"
kind = "gate"
title = "收尾"
ask = "wrap_up"
"#;

/// 小修的縮小版：格子跟 `CODE` 一樣，名字不同。
pub fn small() -> String {
    CODE.replace("\"code-change\"", "\"small-fix\"")
}

/// 補答打開的一套，專案 `foreman` 登記好、查過跑得起來。
pub fn rig(name: &str) -> T {
    let mut t = leftovers_common::bare(&format!("prevent-{name}"));
    let ask = foreman::shipped::freeze_ask().unwrap();
    t.engine = engine(&t.dir, &t.h, None).with_asking(ask);
    t.h.set_project(leftovers_common::project(), By::Cli)
        .unwrap();
    t
}

/// 合格的一筆。
pub fn seen(title: &str) -> SeenNew {
    SeenNew {
        title: title.to_string(),
        happened: format!("{title}：重畫那支測試在慢的機器上紅了"),
        again: "任何新寫的測試，只要用幾秒內做完來判對錯".to_string(),
        proposal: "測試檔裡出現拿秒數比大小的寫法就紅".to_string(),
        make: "check".to_string(),
        scope: "project".to_string(),
        evidence: vec![Evidence::Link {
            url: "https://github.com/o/p/pull/562".to_string(),
            say: "PR #562".to_string(),
        }],
        same_as: None,
        project: None,
        from: None,
        at: None,
    }
}

pub fn same(id: i64, title: &str) -> SeenNew {
    SeenNew {
        same_as: Some(id),
        ..seen(title)
    }
}

pub fn answers(items: Vec<SeenNew>) -> Prevented {
    Prevented {
        items,
        ..Prevented::default()
    }
}

/// 對「避免再犯」做事的幾個簡寫，與把工作走到底的幾步。
pub trait More {
    fn open(&self, table: &str, title: &str) -> JobId;
    fn open_as(&self, table: &str, title: &str, opening: Opening) -> JobId;
    fn run(&self, job: JobId) -> u64;
    fn pass(&self, job: JobId, gave: Gave) -> Result<(), StoreError>;
    fn drop_why(&self, job: JobId, why: &str);
    fn merge(&self, job: JobId, into: JobId);
    fn approve(&self, job: JobId);
    /// 走到交接那格停在跑。
    fn to_handoff(&self, job: JobId);
    /// 交接交 `said`、沒有剩下的事：走完。
    fn hand_over_lesson(&self, job: JobId, said: Prevented);
    /// 開一件照 `FLOW` 的，走完並交這幾筆。
    fn done_with(&self, title: &str, items: Vec<SeenNew>) -> JobId;
    fn items(&self) -> Vec<ItemRow>;
    fn item(&self, id: i64) -> ItemRow;
    fn owed(&self) -> Vec<OwedRow>;
    fn answer(&self, job: JobId) -> Option<AnswerRow>;
    fn act(&self, what: PreventWrite) -> Result<PreventDone, StoreError>;
    fn check(&self, id: i64) -> Result<PreventDone, StoreError>;
    fn rule(&self, id: i64, text: &str, at: RuleAt) -> Result<PreventDone, StoreError>;
    fn no(&self, id: i64, why: &str) -> Result<PreventDone, StoreError>;
    fn back(&self, id: i64) -> Result<PreventDone, StoreError>;
    /// 開成的工作（`CODE`、`small()`）走完：計畫交這幾條，審程式每條照 `verdict` 判。
    fn walk_became(&self, job: JobId, criteria: &[String], verdict: Verdict);
    fn reviewed(&self, job: JobId, criteria: &[String], verdict: Verdict);
}

impl More for T {
    fn open(&self, table: &str, title: &str) -> JobId {
        self.open_as(table, title, Opening::StartNow)
    }

    fn open_as(&self, table: &str, title: &str, opening: Opening) -> JobId {
        let new = NewJob {
            snapshot: snapshot_of(table, "做一件事"),
            given: BTreeMap::new(),
            opening,
            ..store_common::new_job(title)
        };
        self.h.open_job(new).unwrap()
    }

    fn run(&self, job: JobId) -> u64 {
        self.status(job).run().expect("沒有執行編號")
    }

    fn pass(&self, job: JobId, gave: Gave) -> Result<(), StoreError> {
        let act = Act::new(job, passed(self.run(job), None), Actor::Program);
        let said = Some(Said::Gave(gave));
        self.h.apply(Act { said, ..act }).map(|_| ())
    }

    fn drop_why(&self, job: JobId, why: &str) {
        let actor = Actor::Cli {
            seen: self.row(job).version,
        };
        store_common::drop_job(&self.h, job, why, actor).unwrap();
    }

    fn merge(&self, job: JobId, into: JobId) {
        let act = MoveAct {
            job,
            mv: Move::MergeInto { into },
            actor: Actor::Cli {
                seen: self.row(job).version,
            },
            grasp: None,
        };
        self.h.move_job(act).unwrap();
    }

    fn approve(&self, job: JobId) {
        let seen = self.row(job).version;
        let event = Event::Approve { run: self.run(job) };
        store_common::send(&self.h, job, event, Actor::Cli { seen }).unwrap();
    }

    fn to_handoff(&self, job: JobId) {
        self.pass(job, Gave::default()).unwrap();
        self.approve(job);
        assert!(matches!(self.status(job), Status::Running { step: 2, .. }));
    }

    fn hand_over_lesson(&self, job: JobId, said: Prevented) {
        let gave = Gave {
            leftovers: Some(Vec::new()),
            prevent: Some(Box::new(said)),
            ..Gave::default()
        };
        self.pass(job, gave).unwrap();
        assert_eq!(self.status(job), Status::Done);
    }

    fn done_with(&self, title: &str, items: Vec<SeenNew>) -> JobId {
        let job = self.open(FLOW, title);
        self.to_handoff(job);
        self.hand_over_lesson(job, answers(items));
        job
    }

    fn items(&self) -> Vec<ItemRow> {
        self.reader().prevent_items().unwrap()
    }

    fn item(&self, id: i64) -> ItemRow {
        let found = self.items().into_iter().find(|i| i.id == id);
        found.unwrap_or_else(|| panic!("沒有第 {id} 筆"))
    }

    fn owed(&self) -> Vec<OwedRow> {
        self.reader().prevent_owed().unwrap()
    }

    fn answer(&self, job: JobId) -> Option<AnswerRow> {
        self.reader().prevent_answer(job).unwrap()
    }

    fn act(&self, what: PreventWrite) -> Result<PreventDone, StoreError> {
        self.h.prevent(PreventAct {
            what,
            said: None,
            by: By::Web,
            editor: false,
        })
    }

    fn check(&self, item: i64) -> Result<PreventDone, StoreError> {
        self.act(PreventWrite::Check {
            mainline: None,
            item,
            rev: None,
            project: None,
        })
    }

    fn rule(&self, item: i64, text: &str, at: RuleAt) -> Result<PreventDone, StoreError> {
        self.act(PreventWrite::Rule {
            mainline: None,
            item,
            rev: None,
            text: text.to_string(),
            at,
        })
    }

    fn no(&self, item: i64, why: &str) -> Result<PreventDone, StoreError> {
        let why = why.to_string();
        self.act(PreventWrite::No {
            item,
            rev: None,
            why,
        })
    }

    fn back(&self, item: i64) -> Result<PreventDone, StoreError> {
        self.act(PreventWrite::Back { item, rev: None })
    }

    fn walk_became(&self, job: JobId, criteria: &[String], verdict: Verdict) {
        self.reviewed(job, criteria, verdict);
        self.hand_over_lesson(job, store_common::no_lesson());
    }

    fn reviewed(&self, job: JobId, criteria: &[String], verdict: Verdict) {
        let report = |report| Event::Passed {
            run: self.run(job),
            facts: BTreeMap::new(),
            children: None,
            report,
        };
        let plan = report(Report {
            criteria: Some(criteria.to_vec()),
            judged: None,
        });
        store_common::send(&self.h, job, plan, Actor::Program).unwrap();
        self.approve(job);
        let checks = |_: &String| Check {
            verdict,
            evidence: "放了 12px 的字，檢查紅在 a.css".to_string(),
            by_checks: None,
        };
        let judged = report(Report {
            criteria: None,
            judged: Some(Judged {
                version: 1,
                checks: criteria.iter().map(checks).collect(),
            }),
        });
        store_common::send(&self.h, job, judged, Actor::Program).unwrap();
    }
}

/// 不收時印的那句。
pub fn refused(r: Result<PreventDone, StoreError>) -> String {
    match r {
        Err(e @ StoreError::PreventRefused(_)) => e.to_string(),
        other => panic!("該不收：{other:?}"),
    }
}

pub fn title_of(t: &T, job: JobId) -> String {
    readable(t.reader().job(job).unwrap().unwrap()).row.title
}

pub fn said(s: &str) -> Words {
    words(s)
}
